//! 命令行和 MCP 共用的有序变更。预览只读，应用时必须匹配项目版本与全部输入。
use super::{Fault, INVALID, MISSING, Result, STALE};
use crate::api::{Collection, Item, Manifest, Scope, Vars, Workspace, atomic, id, read_text};
use ring::digest;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use wingapi_workspace::project::Transaction;
const BAD: Fault = Fault("INVALID_CHANGE", "请检查资源、字段、引用、重名及凭据占位符");
const STORAGE: Fault = Fault("STORAGE_ERROR", "本地操作记录不可用，请检查状态目录权限");
const LIMIT: usize = 2000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Edit {
    resource: String,
    action: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    collection_id: String,
    #[serde(default)]
    new_id: String,
    #[serde(default)]
    patch: Option<Value>,
    script: Option<super::scripts::Conversion>,
}
pub(super) fn merge(doc: &mut Value, patch: &Value) {
    if let Some(map) = patch.as_object() {
        if !doc.is_object() {
            *doc = json!({})
        }
        for (key, value) in map {
            if value.is_null() {
                doc.as_object_mut().unwrap().remove(key);
            } else {
                merge(&mut doc[key], value)
            }
        }
    } else {
        *doc = patch.clone()
    }
}
// 预览只列字段路径，数组作为整体替换，不暴露请求值或脚本。
fn changed_fields(value: &Value, prefix: &str, fields: &mut Vec<String>) {
    if fields.len() >= 48 {
        return;
    }
    if let Some(obj) = value.as_object().filter(|obj| !obj.is_empty()) {
        for (key, v) in obj {
            if fields.len() == 48 {
                break;
            }
            let name = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            changed_fields(v, &name, fields);
        }
    } else if !prefix.is_empty() {
        fields.push(prefix.to_owned());
    }
}
fn recognized(patch: &Value, parsed: &Value) -> bool {
    match patch {
        Value::Object(fields) => fields
            .iter()
            .all(|(k, v)| v.is_null() || parsed.get(k).is_some_and(|x| recognized(v, x))),
        Value::Array(a) => a.iter().enumerate().all(|(i, v)| recognized(v, &parsed[i])),
        _ => true,
    }
}
pub(super) fn update<T: Serialize + DeserializeOwned>(
    value: &mut T,
    patch: &Value,
    exclude: &[&str],
) -> Result<()> {
    if patch
        .as_object()
        .is_none_or(|m| m.keys().any(|k| exclude.contains(&k.as_str())))
    {
        return Err(INVALID);
    }
    let mut doc = json!(value);
    merge(&mut doc, patch);
    let next: T = serde_json::from_value(doc).map_err(|_| BAD)?;
    if !recognized(patch, &json!(next)) {
        return Err(BAD);
    }
    *value = next;
    Ok(())
}
pub(super) struct Plan {
    pub id: String,
    pub deletes: bool,
    import: Option<Value>,
    revision: String,
    tx: Transaction,
    summary: Vec<Value>,
}
struct Editor<'a> {
    ws: &'a Workspace,
    manifest: Manifest,
    items: BTreeMap<String, Item>,
    models: BTreeMap<String, Option<Value>>,
    model_source: Option<BTreeMap<String, Value>>,
    positions: BTreeMap<&'a str, usize>,
    scanner: crate::compat::Scanner,
    summary: Vec<Value>,
}
fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}
fn valid_folder(s: &str) -> bool {
    s.split('/')
        .all(|s| valid_name(s) && !matches!(s, "." | ".."))
}
fn child(s: &str, parent: &str) -> bool {
    s == parent
        || s.strip_prefix(parent)
            .is_some_and(|tail| tail.starts_with('/'))
}
fn verify_hooks(h: &crate::api::Hooks) -> Result<()> {
    let mut ids = BTreeSet::new();
    for s in h.before.iter().chain(&h.after) {
        if !valid_name(&s.id)
            || !ids.insert(&s.id)
            || !matches!(
                s.kind.as_str(),
                "set" | "unset" | "header" | "query" | "extract" | "assert" | "sign" | "script"
            )
        {
            return Err(BAD);
        }
    }
    h.check_values().map_err(|_| BAD)
}
impl Editor<'_> {
    fn get(&self, id: &str) -> Result<Item> {
        if let Some(item) = self.items.get(id) {
            return Ok(item.clone());
        }
        if !self.positions.contains_key(id) {
            return Err(MISSING);
        }
        self.ws.read_item(id).map_err(|_| STALE)
    }
    fn all(&self) -> impl Iterator<Item = &Item> {
        self.ws
            .items
            .iter()
            .filter(|d| !self.items.contains_key(&d.id))
            .chain(self.items.values())
    }
    fn edit(&mut self, change: Edit, generated: &str) -> Result<()> {
        let Edit {
            resource,
            action,
            id: key,
            collection_id: cid,
            new_id,
            patch,
            script,
        } = change;
        let mut conversion = None;
        let patch = if let Some(script) = script {
            if patch.is_some() || action != "update" {
                return Err(INVALID);
            }
            let item;
            let hooks = match resource.as_str() {
                "project" => &self.manifest.hooks,
                "collection" => {
                    &self
                        .manifest
                        .services
                        .iter()
                        .find(|c| c.id == key)
                        .ok_or(MISSING)?
                        .hooks
                }
                "folder" => {
                    &self
                        .manifest
                        .services
                        .iter()
                        .find(|c| c.id == cid)
                        .and_then(|c| c.folders.get(&key))
                        .ok_or(MISSING)?
                        .hooks
                }
                "api" | "case" => {
                    item = self.get(&key)?;
                    &item.hooks
                }
                _ => return Err(INVALID),
            };
            let (patch, summary) = script.patch(hooks, &mut self.scanner)?;
            conversion = Some(summary);
            patch
        } else {
            patch.unwrap_or_else(|| json!({}))
        };
        let fields = patch.as_object().ok_or(INVALID)?;
        let action = action.as_str();
        let create = action == "create";
        let copy = action == "copy";
        let delete = action == "delete";
        if !matches!(action, "create" | "update" | "copy" | "delete" | "restore")
            || (!copy && !new_id.is_empty())
            || (matches!(action, "delete" | "restore") && !fields.is_empty())
        {
            return Err(INVALID);
        }
        if !matches!(resource.as_str(), "api" | "case") && matches!(action, "copy" | "restore") {
            return Err(INVALID);
        }
        if resource != "folder" && !cid.is_empty() {
            return Err(INVALID);
        }
        let mut dest = if copy { new_id } else { key.clone() };
        if (create || copy)
            && dest.is_empty()
            && matches!(resource.as_str(), "api" | "case" | "model" | "collection")
        {
            dest = format!("{resource}_{generated}")
        }
        if !valid_name(&dest) && resource != "project" {
            return Err(INVALID);
        }
        let mut affected = 1;
        match resource.as_str() {
            "project" if action == "update" => {
                if !key.is_empty() && key != self.manifest.id {
                    return Err(MISSING);
                }
                dest = self.manifest.id.clone();
                update(
                    &mut self.manifest,
                    &patch,
                    &[
                        "id",
                        "kind",
                        "format",
                        "minWriter",
                        "services",
                        "environments",
                    ],
                )?;
                verify_hooks(&self.manifest.hooks)?;
            }
            "collection" => {
                let services = &mut self.manifest.services;
                let pos = services.iter().position(|c| c.id == dest);
                let index = if create {
                    if pos.is_some() {
                        return Err(BAD);
                    }
                    let mut c = Collection::new("");
                    c.id = dest.clone();
                    services.push(c);
                    services.len() - 1
                } else {
                    pos.ok_or(MISSING)?
                };
                if delete {
                    if !services[index].folders.is_empty() {
                        return Err(BAD);
                    }
                    services.remove(index);
                } else {
                    let c = &mut services[index];
                    update(c, &patch, &["id", "folders", "protocol"])?;
                    if !valid_name(&c.name) {
                        return Err(BAD);
                    }
                    verify_hooks(&c.hooks)?;
                }
            }
            "environment" => {
                let envs = &mut self.manifest.environments;
                if create == envs.contains_key(&dest) {
                    return Err(BAD);
                }
                let mut values = envs.remove(&dest).unwrap_or_default();
                if !delete {
                    if fields
                        .keys()
                        .any(|k| !matches!(k.as_str(), "variables" | "name"))
                    {
                        return Err(INVALID);
                    }
                    if let Some(v) = fields.get("variables") {
                        update::<Vars>(&mut values, v, &[])?
                    }
                    if let Some(name) = fields.get("name") {
                        dest = name.as_str().ok_or(BAD)?.into()
                    }
                    if !valid_name(&dest) || envs.insert(dest.clone(), values).is_some() {
                        return Err(BAD);
                    }
                }
            }
            "folder" => {
                if !valid_folder(&key) {
                    return Err(BAD);
                }
                let index = self
                    .manifest
                    .services
                    .iter()
                    .position(|c| c.id == cid)
                    .ok_or(MISSING)?;
                let dirs = &self.manifest.services[index].folders;
                let exists = dirs.keys().any(|d| child(d, &key))
                    || self
                        .all()
                        .any(|it| it.service == cid && child(&it.folder, &key));
                if create == exists {
                    return Err(BAD);
                }
                let mut data = patch.clone();
                if let Some(name) = data.as_object_mut().unwrap().remove("name") {
                    dest = name.as_str().filter(|s| valid_folder(s)).ok_or(BAD)?.into();
                }
                if dest != key
                    && (child(&dest, &key)
                        || dirs.keys().any(|d| child(d, &dest))
                        || self
                            .all()
                            .any(|it| it.service == cid && child(&it.folder, &dest)))
                {
                    return Err(BAD);
                }
                let moving: Vec<_> = self
                    .all()
                    .filter(|d| d.service == cid && child(&d.folder, &key))
                    .map(|d| d.id.clone())
                    .collect();
                if delete
                    && (!moving.is_empty() || dirs.keys().any(|d| d != &key && child(d, &key)))
                {
                    return Err(BAD);
                }
                if dest != key {
                    affected += moving.len();
                    for id in moving {
                        let mut d = self.get(&id)?;
                        d.folder = dest.clone() + &d.folder[key.len()..];
                        self.items.insert(id, d);
                    }
                }
                let dirs = &mut self.manifest.services[index].folders;
                let mut dir = dirs.remove(&key).unwrap_or_default();
                if !delete {
                    update::<Scope>(&mut dir, &data, &[])?;
                    verify_hooks(&dir.hooks)?;
                    if dest != key {
                        for d in dirs
                            .keys()
                            .filter(|d| child(d, &key))
                            .cloned()
                            .collect::<Vec<_>>()
                        {
                            let nested = dirs.remove(&d).unwrap();
                            dirs.insert(dest.clone() + &d[key.len()..], nested);
                        }
                    }
                    dirs.insert(dest.clone(), dir);
                }
            }
            "model" => {
                if self.model_source.is_none() {
                    self.model_source = Some(self.ws.models().map_err(|_| BAD)?)
                }
                let old = self
                    .models
                    .get(&dest)
                    .cloned()
                    .unwrap_or_else(|| self.model_source.as_ref().unwrap().get(&dest).cloned());
                if create == old.is_some() {
                    return Err(BAD);
                }
                if delete {
                    self.models.insert(dest.clone(), None);
                } else {
                    let mut schema = old.unwrap_or_else(|| json!({}));
                    merge(&mut schema, &patch);
                    self.models.insert(dest.clone(), Some(schema));
                }
            }
            "api" | "case" => {
                if (create || copy)
                    && (self.positions.contains_key(dest.as_str())
                        || self.items.contains_key(&dest))
                {
                    return Err(BAD);
                }
                let mut it = if create && resource == "case" {
                    let parent = self.get(patch["operationRef"].as_str().ok_or(INVALID)?)?;
                    if parent.kind != "Operation" || parent.deleted {
                        return Err(BAD);
                    }
                    let mut case = parent.as_case(patch["snapshot"].as_bool().unwrap_or(false));
                    if !case.snapshot {
                        case.hooks = Default::default()
                    }
                    case
                } else if create {
                    let mut d = Item::new("", "GET", "");
                    if let [only] = self.manifest.services.as_slice() {
                        d.service = only.id.clone()
                    }
                    d
                } else {
                    self.get(&key)?
                };
                if (resource == "api") != (it.kind == "Operation") {
                    return Err(BAD);
                }
                if it.deleted != (action == "restore") {
                    return Err(BAD);
                }
                it.id = dest.clone();
                it.deleted = delete;
                if copy {
                    it.name.push_str(" · 副本");
                    it.source_path.clear();
                }
                if (it.kind == "Operation"
                    && (fields.contains_key("operationRef") || fields.contains_key("snapshot")))
                    || (!create && fields.contains_key("snapshot"))
                {
                    return Err(BAD);
                }
                update(
                    &mut it,
                    &patch,
                    &["id", "format", "kind", "deleted", "sourcePath", "protocol"],
                )?;
                if it.kind == "Case" && !it.snapshot && fields.contains_key("request") {
                    return Err(BAD);
                }
                let h = &it.request;
                if !valid_name(&it.name)
                    || (!it.folder.is_empty() && !valid_folder(&it.folder))
                    || h.method.trim().is_empty()
                    || h.timeout_ms > 3_600_000
                    || !matches!(
                        h.mode.as_str(),
                        "" | "json" | "xml" | "text" | "raw" | "form" | "file" | "multipart"
                    )
                    || !matches!(
                        h.auth.kind.as_str(),
                        "" | "none" | "bearer" | "basic" | "apikey"
                    )
                {
                    return Err(BAD);
                }
                verify_hooks(&it.hooks)?;
                self.items.insert(dest.clone(), it);
            }
            _ => return Err(INVALID),
        }
        let mut paths = Vec::new();
        changed_fields(&patch, "", &mut paths);
        let collection = self
            .items
            .get(&dest)
            .filter(|_| matches!(resource.as_str(), "api" | "case"))
            .map(|d| &d.service)
            .unwrap_or(&cid);
        let mut summary = json!({"resource":resource,"action":action,"id":dest,"previousId":(key!=dest&&!key.is_empty()).then_some(key),"collectionId":collection,"affected":affected,"fields":paths});
        if let Some(info) = conversion {
            summary["script"] = info;
        }
        self.summary.push(summary);
        Ok(())
    }
    fn validate(&self) -> Result<()> {
        let mut names = BTreeSet::new();
        let mut ops = BTreeMap::new();
        let services = self
            .manifest
            .services
            .iter()
            .map(|c| c.id.as_str())
            .collect::<BTreeSet<_>>();
        for d in self.all() {
            if !services.contains(d.service.as_str()) {
                return Err(BAD);
            }
            if d.kind == "Operation" {
                ops.insert(&d.id, d);
            }
            if !d.deleted
                && !names.insert((&d.service, &d.folder, &d.kind, &d.name, &d.request.method))
            {
                return Err(BAD);
            }
        }
        let deleted = self
            .models
            .iter()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.as_str())
            .collect::<BTreeSet<_>>();
        for it in self.all() {
            if it.kind == "Case" && !it.snapshot {
                let parent = ops.get(&it.operation_ref).ok_or(BAD)?;
                if !it.deleted
                    && (parent.deleted || parent.service != it.service)
                    && (self.items.contains_key(&it.id)
                        || self.items.contains_key(&it.operation_ref))
                {
                    return Err(BAD);
                }
            }
            if !deleted.is_empty()
                && self
                    .get(&it.id)?
                    .responses
                    .iter()
                    .any(|r| r["modelRef"].as_str().is_some_and(|k| deleted.contains(k)))
            {
                return Err(BAD);
            }
        }
        Ok(())
    }
}
fn digest(bytes: &[u8]) -> String {
    digest::digest(&digest::SHA256, bytes).as_ref()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
#[derive(Serialize, Deserialize)]
struct Backup {
    project: String,
    branch: Option<String>,
    undo: String,
    unchanged: String,
    tx: Transaction,
}
fn undo_path(dir: &Path, ws: &Workspace) -> Result<PathBuf> {
    if !dir.is_absolute() || dir.starts_with(&ws.root) {
        return Err(STORAGE);
    }
    Ok(dir.join(format!("undo-{}.json", ws.local_key())))
}
fn conflict(message: String) -> Fault {
    match message.as_str() {
        "项目正在写入" => Fault("PROJECT_BUSY", "写入尚未完成，请刷新后重试"),
        "回退时存在外部变更，请核对文件" => Fault(
            "RECOVERY_REQUIRED",
            "外部修改与回退冲突，请先核对受影响文件",
        ),
        "撤销记录写入失败" => STORAGE,
        _ => STALE,
    }
}
impl Plan {
    pub fn new(ws: &Workspace, input: &Value) -> Result<Self> {
        let changes = input
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= LIMIT)
            .ok_or(INVALID)?;
        let revision = ws.revision().map_err(|_| STALE)?;
        let hash = digest(&serde_json::to_vec(input).map_err(|_| INVALID)?);
        let id = format!("edit_{revision}_{hash}");
        let mut editor = Editor {
            ws,
            manifest: ws.manifest.clone(),
            items: BTreeMap::new(),
            models: BTreeMap::new(),
            model_source: None,
            scanner: Default::default(),
            positions: ws
                .items
                .iter()
                .enumerate()
                .map(|(i, d)| (d.id.as_str(), i))
                .collect(),
            summary: Vec::with_capacity(changes.len()),
        };
        for (i, raw) in changes.iter().enumerate() {
            let edit: Edit = serde_json::from_value(raw.clone()).map_err(|_| BAD)?;
            editor.edit(edit, &format!("{}_{i}", &hash[..16]))?;
        }
        editor.validate()?;
        let tx = ws
            .transaction(&editor.manifest, &editor.items, &editor.models)
            .map_err(|_| BAD)?;
        if tx.count() == 0 {
            return Err(Fault("NO_CHANGES", "变更未改变任何文件"));
        }
        Ok(Self {
            id,
            revision,
            tx,
            deletes: changes.iter().any(|c| c["action"] == "delete"),
            import: None,
            summary: editor.summary,
        })
    }
    pub fn import(ws: &Workspace, args: &Value) -> Result<Self> {
        let source = args["text"].as_str().ok_or(INVALID)?;
        let steps = args["includeSteps"] == true;
        let collection = args["collectionId"].as_str();
        let (batch, compatibility) =
            crate::api::inspect_import(source, steps).map_err(|_| {
                Fault(
                    "INVALID_IMPORT",
                    "请核对 cURL、Postman、Apifox 或 OpenAPI 文档内容",
                )
            })?;
        let revision = ws.revision().map_err(|_| STALE)?;
        let hash = digest(
            &serde_json::to_vec(&(&revision, source, steps, collection)).map_err(|_| INVALID)?,
        );
        Self::from_batch(ws, batch, compatibility, revision, hash, collection, steps)
    }
    pub(super) fn capture(
        ws: &Workspace,
        batch: crate::api::Batch,
        kind: &str,
        title: &str,
    ) -> Result<Self> {
        let revision = ws.revision().map_err(|_| STALE)?;
        let mut hash = digest::Context::new(&digest::SHA256);
        hash.update(
            &serde_json::to_vec(&(&revision, "capture", kind, title)).map_err(|_| INVALID)?,
        );
        for item in &batch.items {
            hash.update(
                &serde_json::to_vec(&(&item.request, &item.assert, &item.responses))
                    .map_err(|_| INVALID)?,
            );
        }
        Self::from_batch(
            ws,
            batch,
            Default::default(),
            revision,
            digest(hash.finish().as_ref()),
            None,
            false,
        )
    }
    fn from_batch(
        ws: &Workspace,
        mut batch: crate::api::Batch,
        compatibility: crate::compat::Report,
        revision: String,
        hash: String,
        collection: Option<&str>,
        steps: bool,
    ) -> Result<Self> {
        let mut summary = Vec::new();
        if batch.items.len() + batch.environments.len() > LIMIT {
            return Err(Fault(
                "CHANGE_TOO_LARGE",
                "单次导入上限为 2000 条，请拆分批次",
            ));
        }
        let prefix = &hash[..16];
        let dest = if let Some(c) = collection {
            if batch.source != "cURL" || !ws.manifest.services.iter().any(|d| d.id == c) {
                return Err(INVALID);
            }
            batch.collection = None;
            Some(c.to_owned())
        } else {
            batch.collection.as_mut().map(|c| {
                c.id = format!("collection_{prefix}");
                c.id.clone()
            })
        };
        // 固定新资源 ID，使 CLI 分两次运行时能精确复用预览给用户的引用。
        let mut ids = BTreeMap::new();
        for (i, d) in batch.items.iter_mut().enumerate() {
            d.service = dest.clone().ok_or(BAD)?;
            let new = format!(
                "{}_{}_{}",
                if d.kind == "Case" { "case" } else { "op" },
                prefix,
                i
            );
            ids.insert(std::mem::replace(&mut d.id, new.clone()), new);
        }
        for d in &mut batch.items {
            if !d.operation_ref.is_empty() {
                d.operation_ref = ids.get(&d.operation_ref).ok_or(BAD)?.clone()
            }
        }
        let ops = batch.items.iter().filter(|i| i.kind == "Operation").count();
        let info = json!({"compatibility":compatibility,"source":batch.source,"collectionId":dest,"operations":ops,"cases":batch.items.len()-ops,
            "environments":batch.environments.len(),"warnings":batch.notes.len(),"includeSteps":steps});
        for id in batch.environments.keys() {
            summary.push(json!({"resource":"environment","action":"create","id":id}));
        }
        let (manifest, items, _) = ws.prepare_import(batch).map_err(|_| BAD)?;
        // 与桌面端的导入规则一致，但不替用户改写项目中原有的未脱敏配置。
        let manifest = ws.manifest_for_write(&manifest,false);
        let mut records = BTreeMap::new();
        for item in items {
            let d = crate::api::sanitize(&item);
            summary.push(json!({"resource":if d.kind=="Case"{"case"}else{"api"},"action":"create","id":d.id,"collectionId":d.service,"method":d.request.method}));
            records.insert(d.id.clone(), d);
        }
        let tx = ws
            .transaction(&manifest, &records, &BTreeMap::new())
            .map_err(|_| BAD)?;
        if tx.count() == 0 {
            return Err(Fault("NO_CHANGES", "未找到可导入内容"));
        }
        Ok(Self {
            id: format!("import_{revision}_{hash}"),
            revision,
            tx,
            summary,
            import: Some(info),
            deletes: false,
        })
    }
    pub fn preview(&self, args: &Value) -> Value {
        let mut out = super::view::page(args, self.summary.iter().cloned());
        out["planId"] = json!(self.id);
        out["revision"] = json!(self.revision);
        out["files"] = json!(self.tx.count());
        out["changes"] = json!(self.summary.len());
        out["written"] = json!(false);
        out["requiresDelete"] = json!(self.deletes);
        if let Some(info) = &self.import {
            out["import"] = info.clone();
        }
        out
    }
    pub fn apply(self, ws: &Workspace, dir: &Path) -> Result<Value> {
        let file = undo_path(dir, ws)?;
        let undo = id("undo");
        let n = self.tx.count();
        let unchanged = self.tx.unchanged_revision(ws).map_err(|_| STALE)?;
        let record = serde_json::to_string(
            &json!({"project":ws.local_key(),"branch":ws.branch(),"undo":undo,"unchanged":unchanged,"tx":self.tx}),
        )
        .map_err(|_| STORAGE)?;
        if record.len() > 32 * 1024 * 1024 {
            return Err(Fault("CHANGE_TOO_LARGE", "撤销记录超过 32 MiB，请拆分批次"));
        }
        self.tx
            .apply(ws, &self.revision, || {
                atomic(&file, &record).map_err(|_| "撤销记录写入失败".to_owned())
            })
            .map_err(conflict)?;
        Ok(json!({"written":true,"planId":self.id,"undoId":undo,"files":n}))
    }
}
pub(super) fn undo(ws: &Workspace, dir: &Path, key: &str) -> Result<Value> {
    let file = undo_path(dir, ws)?;
    let mut backup: Backup =
        serde_json::from_str(&read_text(&file).map_err(|_| MISSING)?).map_err(|_| STORAGE)?;
    if backup.undo != key
        || backup.project != ws.local_key()
        || backup.branch.as_deref() != ws.branch()
        || backup.tx.unchanged_revision(ws).map_err(|_| STALE)? != backup.unchanged
    {
        return Err(STALE);
    }
    backup.tx.reverse();
    backup
        .tx
        .apply(ws, &ws.revision().map_err(|_| STALE)?, || Ok(()))
        .map_err(conflict)?;
    Ok(json!({"written":true,"restored":true,"files":backup.tx.count(),"undoId":key}))
}
