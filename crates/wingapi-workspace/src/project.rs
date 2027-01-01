//! 每条接口和用例独立保存。写入前比较打开时的原文，保留外部修改。
use crate::import::Batch;
#[path = "catalog.rs"]
mod catalog;
pub use catalog::Catalog;
#[path = "document_source.rs"]
pub mod document_source;
#[path = "index.rs"]
mod index;
#[path = "transaction.rs"]
mod transaction;
#[path = "yaml_edit.rs"]
mod yaml_edit;
use index::{Stamp, stamp};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};
pub use transaction::{Transaction, acquire as acquire_file_lock};
use wingapi_domain::api::*;

pub fn read_text(path: &Path) -> Result<String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{} {e}", path.display()))?;
    if !meta.is_file() || meta.len() > 32 * 1024 * 1024 {
        return Err(format!("只支持 32 MiB 以内的普通文件 {}", path.display()));
    }
    fs::read_to_string(path).map_err(|e| e.to_string())
}
fn decode<T: DeserializeOwned>(path: &Path, raw: &str) -> Result<T> {
    serde_yaml_ng::from_str(raw).map_err(|e| format!("{} {e}", path.display()))
}
pub fn yaml(v: &impl Serialize) -> Result<String> {
    let text = serde_yaml_ng::to_string(v).map_err(|e| e.to_string())?;
    if !text.contains("$serde_json::private::Number") {
        return Ok(text);
    }
    // arbitrary_precision 的数字在通用序列化器中表现为私有结构，按 JSON 数字写回。
    let json = serde_json::to_string(v).map_err(|e| e.to_string())?;
    let value: oneyaml::Value = oneyaml::from_str(&json).map_err(|e| e.to_string())?;
    oneyaml::to_string(&value).map_err(|e| e.to_string())
}
fn safe_id(s: &str) -> Result<()> {
    if s.is_empty()
        || s.len() > 140
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        Err(format!("无效资源 ID {s}"))
    } else {
        Ok(())
    }
}
pub fn atomic(path: &Path, data: &str) -> Result<()> {
    atomic_inner(path, data, true)
}
// 项目数据始终同步落盘。可重建的目录缓存只需原子替换。
fn atomic_inner(path: &Path, data: &str, sync: bool) -> Result<()> {
    let dir = path.parent().ok_or("缺少目录")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(id(".saving"));
    let mut opts = File::options();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp).map_err(|e| e.to_string())?;
    let write = (|| {
        file.write_all(data.as_bytes())?;
        if sync {
            file.sync_data()?;
        }
        fs::rename(&tmp, path)
    })();
    if write.is_err() {
        let _ = fs::remove_file(tmp);
    }
    write.map_err(|e: std::io::Error| e.to_string())
}
// 保留模式里字段的名称和类型，只清理敏感字段的示例值。
fn clean_schema(v: &mut serde_json::Value, private: bool) {
    use serde_json::Value;
    match v {
        Value::Object(map) => {
            for (key, val) in map {
                if key == "properties"
                    && let Some(props) = val.as_object_mut()
                {
                    for (k, schema) in props {
                        clean_schema(schema, private || secret(k))
                    }
                } else if matches!(
                    key.as_str(),
                    "example" | "examples" | "default" | "const" | "enum"
                ) {
                    if private {
                        *val = Value::Null
                    } else {
                        clean_json(val)
                    }
                } else {
                    clean_schema(val, private)
                }
            }
        }
        Value::Array(list) => {
            for child in list {
                clean_schema(child, private)
            }
        }
        _ => {}
    }
}
pub fn sanitize(item: &Item) -> Item {
    let mut it = item.clone();

    it.request = item.request.sanitized();
    clean_schema(&mut it.request_schema, false);
    let q = Http {
        query: item.query.clone(),
        ..Default::default()
    }
    .sanitized();
    it.query = q.query;
    for e in it.responses.iter_mut().chain(&mut it.examples) {
        let schema = e.as_object_mut().and_then(|o| o.remove("jsonSchema"));
        clean_json(e);
        if let Some(mut schema) = schema {
            clean_schema(&mut schema, false);
            e["jsonSchema"] = schema;
        }
        for key in ["body", "example"] {
            if let Some(val) = e.get_mut(key)
                && let Some(text) = val.as_str()
                && let Ok(mut data) = serde_json::from_str::<serde_json::Value>(text)
            {
                let original = data.clone();
                clean_json(&mut data);
                if data != original {
                    *val = serde_json::Value::String(data.to_string());
                }
            }
        }
    }
    it
}
pub fn safe_manifest(manifest: &Manifest) -> Manifest {
    let mut m = manifest.clone();
    clean_vars(&mut m.variables);
    for v in m.environments.values_mut() {
        clean_vars(v)
    }
    for col in &mut m.services {
        clean_auth(&mut col.auth);
        clean_vars(&mut col.variables);
        for d in col.folders.values_mut() {
            clean_auth(&mut d.auth);
            clean_vars(&mut d.variables);
        }
    }
    m
}
fn collect(path: &Path, files: &mut Vec<PathBuf>, depth: u8) -> Result<()> {
    if depth > 32 || files.len() > 50000 {
        return Err("工作区目录过深或过大".into());
    }
    if !path.exists() {
        return Ok(());
    }
    if path.is_symlink() {
        return Err("工作区目录不支持符号链接".into());
    }
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_symlink() {
            return Err(format!("不加载符号链接 {}", path.display()));
        }
        if path.is_dir() {
            collect(&path, files, depth + 1)?
        } else if path.extension().is_some_and(|x| x == "yaml" || x == "yml") {
            files.push(path)
        }
    }
    Ok(())
}
pub struct SavedRequest {
    version: u64,
    view: Workspace,
    created: bool,
}
#[derive(Clone)]
pub struct Workspace {
    pub root: PathBuf,
    pub manifest: Manifest,
    pub items: Catalog,
    catalog_version: u64,
    saved: BTreeMap<String, (PathBuf, Arc<String>)>,
    versions: BTreeMap<String, Stamp>,
    head: Option<(PathBuf, String)>,
}
// 只在进程内标识目录快照。克隆沿用原版本，保存或重新打开后分配新版本。
fn next_catalog_version() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
fn git_head(root: &Path) -> Option<(PathBuf, String)> {
    let entry = root
        .ancestors()
        .map(|p| p.join(".git"))
        .find(|p| p.exists())?;
    let dir = if entry.is_dir() {
        entry
    } else {
        let out = Command::new("git")
            .current_dir(root)
            .args(["--no-optional-locks", "rev-parse", "--absolute-git-dir"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        PathBuf::from(std::str::from_utf8(&out.stdout).ok()?.trim_end())
    };
    let file = dir.join("HEAD");
    let text = read_text(&file).ok()?;
    Some((file, text))
}
fn validate(m: &Manifest) -> Result<()> {
    if m.kind != "Project" || m.format != 1 {
        return Err("仅支持工作区格式 v1".into());
    }
    let parts = m
        .min_writer
        .split('.')
        .map(str::parse::<u32>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| "无效 minWriter")?;
    if parts.len() != 3 || parts.as_slice() > [0, 1, 0].as_slice() {
        return Err("请升级后再编辑此项目".into());
    }
    safe_id(&m.id)?;
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for c in &m.services {
        safe_id(&c.id)?;
        if c.name.trim().is_empty() && !c.name.is_empty() {
            return Err("Collection 名称不能为空".into());
        }
        if !ids.insert(&c.id) || !names.insert(if c.name.is_empty() { &c.id } else { &c.name }) {
            return Err("Collection 名称或 ID 重复".into());
        }
    }
    Ok(())
}
impl Workspace {
    pub fn create(path: &Path, name: &str) -> Result<Self> {
        fs::create_dir_all(path).map_err(|e| e.to_string())?;
        let mut manifest = Manifest::new(name);
        manifest.services.push(Collection::new("我的接口"));
        let f = path.join("wingapi.yaml");
        let mut file = File::options()
            .create_new(true)
            .write(true)
            .open(&f)
            .map_err(|e| format!("无法新建项目 {e}"))?;
        file.write_all(yaml(&manifest)?.as_bytes())
            .map_err(|e| e.to_string())?;
        Self::open(path)
    }
    pub fn open(path: &Path) -> Result<Self> {
        Self::load(path, None)
    }
    pub fn open_indexed(path: &Path, dir: &Path) -> Result<Self> {
        Self::load(path, Some(dir))
    }
    /// 只取已加载的相对路径，Git 侧栏无需再解析文件。
    pub fn item_path(&self, id: &str) -> Option<&Path> {
        self.saved.get(id)?.0.strip_prefix(&self.root).ok()
    }
    // Git 的路径分隔符在所有平台上都是正斜杠。
    pub fn git_item_path(&self, id: &str) -> Option<String> {
        let path = self.item_path(id)?.to_str()?;
        Some(path.replace(std::path::MAIN_SEPARATOR, "/"))
    }
    pub fn git_file(&self) -> Option<&Path> {
        self.head.as_ref().map(|(p, _)| p.as_path())
    }
    pub fn catalog_version(&self) -> u64 {
        self.catalog_version
    }
    pub fn head_changed(&self) -> bool {
        self.head
            .as_ref()
            .is_some_and(|(p, text)| read_text(p).as_ref() != Ok(text))
    }
    pub fn branch(&self) -> Option<&str> {
        self.head
            .as_ref()
            .map(|(_, s)| s.trim().trim_start_matches("ref: refs/heads/"))
    }
    fn load(path: &Path, cache: Option<&Path>) -> Result<Self> {
        let root = path.canonicalize().map_err(|e| e.to_string())?;
        // 仅在加载快照时持共享锁，防止读到批量写入的中间状态。
        let snapshot = transaction::project_lock(&root, true, 500)?;
        let manifest_path = root.join("wingapi.yaml");
        let head = git_head(&root);
        let mut versions = BTreeMap::new();
        versions.insert(String::new(), stamp(&manifest_path)?);
        let raw = read_text(&manifest_path)?;
        let mut manifest: Manifest = decode(&manifest_path, &raw)?;
        validate(&manifest)?;
        for col in &mut manifest.services {
            if col.name.is_empty() {
                col.name = col.id.clone()
            }
        }
        let mut saved = BTreeMap::new();
        saved.insert(String::new(), (manifest_path, Arc::new(raw)));
        let mut files = vec![];
        for dir in ["services", "cases"] {
            collect(&root.join(dir), &mut files, 0)?
        }
        files.sort();
        let count = if cache.is_some() {
            index::parts(files.len())
        } else {
            1
        };
        let mut dirty = vec![false; count];
        let mut groups = vec![Vec::new(); count];
        let mut ordered = vec![None; files.len()];
        for (i, file) in files.into_iter().enumerate() {
            groups[index::part(&file, count)].push((i, file));
        }
        // 按分片读取，仅保留当前分片的解析中间数据。最终仍按原文件名顺序排列。
        let empty = Arc::new(String::new());
        for (n, group) in groups.into_iter().enumerate() {
            let mut cached = cache
                .map(|dir| index::read(dir, &root, n, count))
                .unwrap_or_default();
            for (i, f) in group {
                let ver = stamp(&f)?;
                let (mut d, raw) = match cached.remove(&f) {
                    Some((v, d)) if v == ver => (d, empty.clone()),
                    _ => {
                        let raw = read_text(&f)?;
                        let d: Item = decode(&f, &raw)?;
                        if ver != stamp(&f)? {
                            return Err("读取时文件已变化，请重试".into());
                        }
                        dirty[n] = true;
                        if cache.is_some() {
                            (d, empty.clone())
                        } else {
                            (d, Arc::new(raw))
                        }
                    }
                };
                versions.insert(d.id.clone(), ver);
                if d.format != 1 || !matches!(d.kind.as_str(), "Operation" | "Case") {
                    return Err(format!("不支持的资源 {}", f.display()));
                }
                safe_id(&d.id)?;
                if saved.insert(d.id.clone(), (f, raw)).is_some() {
                    return Err(format!("重复 ID {}", d.id));
                }
                if d.name.is_empty() {
                    d.name = d.id.clone()
                }
                ordered[i] = Some(Arc::new(d));
            }
            dirty[n] |= !cached.is_empty();
        }
        let mut items = Catalog::ordered(ordered);
        let ops: BTreeMap<_, _> = items
            .iter()
            .filter(|i| i.kind == "Operation")
            .map(|i| (i.id.clone(), i.service.clone()))
            .collect();
        for i in 0..items.len() {
            let d = &mut items[i];
            if d.kind == "Case" && !d.snapshot {
                let sid = ops
                    .get(&d.operation_ref)
                    .ok_or_else(|| format!("用例引用不存在 {}", d.operation_ref))?;
                if d.service.is_empty() {
                    d.service = sid.clone()
                }
            }
            if !manifest.services.iter().any(|c| c.id == d.service) {
                return Err(format!("找不到 Collection {}", d.service));
            }
        }
        let ws = Self {
            catalog_version: next_catalog_version(),
            root,
            manifest,
            items,
            saved,
            versions,
            head,
        };
        ws.current("")?;
        drop(snapshot);
        if let Some(dir) = cache
            && dirty.iter().any(|x| *x)
        {
            let _ = ws.write_parts(dir, &dirty);
        }
        Ok(ws)
    }
    /// 只从项目的 models 目录读取 v1 模型，不按外部输入拼接路径。
    pub fn models(&self) -> Result<BTreeMap<String, serde_json::Value>> {
        Ok(self
            .model_files()?
            .into_iter()
            .map(|(id, (_, mut doc))| (id, doc["schema"].take()))
            .collect())
    }
    fn model_files(&self) -> Result<BTreeMap<String, (PathBuf, serde_json::Value)>> {
        Self::model_files_at(&self.root)
    }
    fn model_files_at(root: &Path) -> Result<BTreeMap<String, (PathBuf, serde_json::Value)>> {
        let dir = root.join("models");
        let mut models = BTreeMap::new();
        if !dir.exists() {
            return Ok(models);
        }
        if dir.is_symlink() || !dir.is_dir() {
            return Err("模型目录无效".into());
        }
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let doc: serde_json::Value =
                serde_json::from_str(&read_text(&path)?).map_err(|e| e.to_string())?;
            let key = doc["id"].as_str().ok_or("缺少模型 ID")?.to_owned();
            safe_id(&key)?;
            if doc["kind"] != "Model"
                || doc["format"] != 1
                || !doc["schema"].is_object()
                || models.insert(key, (path, doc)).is_some()
            {
                return Err("模型格式无效或 ID 重复".into());
            }
        }
        Ok(models)
    }
    pub fn find(&self, key: &str) -> Result<&Item> {
        if let Some(i) = self.items.iter().find(|v| v.id == key) {
            return Ok(i);
        }
        let mut candidates = self
            .items
            .iter()
            .filter(|v| !v.deleted && (v.name == key || v.request.path == key));
        let first = candidates.next().ok_or("没有匹配的接口或用例")?;
        if candidates.next().is_some() {
            return Err("匹配多条记录，请使用 ID".into());
        }
        Ok(first)
    }
    pub fn resolve(&self, item: &Item) -> Result<Item> {
        if item.deleted {
            return Err("请先恢复回收站中的接口".into());
        }
        let mut it = item.clone();
        if it.kind == "Case" && !it.snapshot {
            let parent = self.read_item(&it.operation_ref)?;
            if parent.deleted || parent.kind != "Operation" {
                return Err("引用的接口已删除或无效".into());
            }
            it.request = parent.request.clone();
            if it.hooks.is_empty() {
                it.hooks = parent.hooks.clone();
            }
            if !it.query.is_empty() {
                it.request.query = it.query.clone()
            }
        }
        Ok(it)
    }
    pub fn current(&self, key: &str) -> Result<()> {
        if key.is_empty()
            && let Some((file, text)) = &self.head
            && read_text(file).as_ref() != Ok(text)
        {
            return Err("Git 已切换分支，请重新加载".into());
        }
        if let Some((path, raw)) = self.saved.get(key)
            && (if raw.is_empty() {
                stamp(path).ok().as_ref() != self.versions.get(key)
            } else {
                read_text(path).as_ref() != Ok(raw.as_ref())
            })
        {
            return Err(format!(
                "外部修改冲突，请重新加载或另存。{}",
                path.display()
            ));
        }
        Ok(())
    }
    fn write<T: Serialize>(
        &mut self,
        key: &str,
        path: PathBuf,
        value: &T,
        edit: impl FnOnce(&Self, &str, &T) -> Result<String>,
    ) -> Result<()> {
        let _lock = self.lock_writes(8)?;
        self.current("")?;
        self.current(key)?;
        let (dest, data) = if let Some((existing, raw)) = self.saved.get(key) {
            let loaded;
            let raw = if raw.is_empty() {
                loaded = self.lazy_text(key, existing)?;
                &loaded
            } else {
                raw.as_ref()
            };
            let data = edit(self, raw, value)?;
            if *raw == data {
                return Ok(());
            }
            (existing.clone(), data)
        } else {
            if path.exists() || path.is_symlink() {
                return Err("目标已存在，请重新加载".into());
            }
            (path, yaml(value)?)
        };
        for d in dest.ancestors().skip(1).take_while(|p| *p != self.root) {
            if d.is_symlink() {
                return Err("不能写入符号链接".into());
            }
        }
        atomic(&dest, &data)?;
        self.versions.insert(key.into(), stamp(&dest)?);
        self.saved.insert(key.into(), (dest, Arc::new(data)));
        self.catalog_version = next_catalog_version();
        Ok(())
    }
    // 常规保存只保留已有的共享变量，避免保存其他设置时把用户选择共享的值重置为占位符。
    pub fn manifest_for_write(&self, m: &Manifest, share: bool) -> Manifest {
        let mut clean = safe_manifest(m);
        let restore = |out: &mut Vars, input: &Vars, old: Option<&Vars>| {
            for (key, val) in out {
                if *val != input[key]
                    && (share || old.and_then(|v| v.get(key)) == Some(&input[key]))
                {
                    val.clone_from(&input[key]);
                }
            }
        };
        restore(
            &mut clean.variables,
            &m.variables,
            Some(&self.manifest.variables),
        );
        for (env, vars) in &mut clean.environments {
            restore(
                vars,
                &m.environments[env],
                self.manifest.environments.get(env),
            );
        }
        let old: BTreeMap<_, _> = self.manifest.services.iter().map(|c| (&c.id, c)).collect();
        for (col, src) in clean.services.iter_mut().zip(&m.services) {
            let prev = old.get(&col.id);
            restore(
                &mut col.variables,
                &src.variables,
                prev.map(|v| &v.variables),
            );
            for (dir, folder) in &mut col.folders {
                restore(
                    &mut folder.variables,
                    &src.folders[dir].variables,
                    prev.and_then(|c| c.folders.get(dir)).map(|v| &v.variables),
                );
            }
        }
        clean
    }
    pub fn update(&mut self, manifest: Manifest) -> Result<()> {
        self.update_variables(manifest, false)
    }
    // 只有变量编辑器和明确选择共享的导入才允许新增明文共享值。
    pub fn update_variables(&mut self, manifest: Manifest, share: bool) -> Result<()> {
        validate(&manifest)?;
        manifest.hooks.check_values()?;
        for service in &manifest.services {
            service.hooks.check_values()?;
            for dir in service.folders.values() {
                dir.hooks.check_values()?;
            }
        }
        if self
            .items
            .iter()
            .any(|d| !manifest.services.iter().any(|c| c.id == d.service))
        {
            return Err("Collection 仍有接口或用例".into());
        }
        let clean = self.manifest_for_write(&manifest, share);
        self.write("", self.root.join("wingapi.yaml"), &clean, |_, raw, m| {
            yaml_edit::manifest(raw, m)
        })?;
        self.manifest = clean;
        Ok(())
    }
    fn check_request_name(&self, doc: &Item) -> Result<()> {
        if !doc.deleted
            && self.items.iter().any(|d| {
                d.id != doc.id
                    && !d.deleted
                    && d.name == doc.name
                    && d.folder == doc.folder
                    && d.service == doc.service
                    && d.request.method == doc.request.method
                    && d.kind == doc.kind
                    && (d.kind != "Case" || d.operation_ref == doc.operation_ref)
            })
        {
            return Err("此目录有同名请求，请改名后保存".into());
        }
        Ok(())
    }

    /// 后台保存只携带目标文件和绑定接口的版本，不克隆整个项目的请求和正文。
    pub fn prepare_save(
        &self,
        doc: Item,
        create: Option<Collection>,
    ) -> Result<impl FnOnce() -> Result<SavedRequest> + Send + use<>> {
        self.check_request_name(&doc)?;
        let version = self.catalog_version;
        let mut view = Workspace {
            root: self.root.clone(),
            head: self.head.clone(),
            manifest: self.manifest.clone(),
            items: Catalog::default(),
            saved: BTreeMap::new(),
            versions: BTreeMap::new(),
            catalog_version: version,
        };
        for key in ["", &doc.id, &doc.operation_ref] {
            if let Some((file, _)) = self.saved.get(key) {
                view.saved
                    .insert(key.to_owned(), (file.clone(), Arc::default()));
                view.versions
                    .insert(key.to_owned(), self.versions[key].clone());
            }
        }
        if doc.kind == "Case" && !doc.snapshot {
            view.items.push(self.find(&doc.operation_ref)?.clone());
        }
        Ok(move || {
            // 编辑中不完整的 JSON 只留在草稿中，避免覆盖最后一次可用版本。
            if doc.request.mode == "json"
                && !doc.request.body.trim().is_empty()
                && !jsonc::valid(&doc.request.body)
            {
                return Err("请检查 JSON 正文".into());
            }
            if !doc.operation_ref.is_empty() && !doc.snapshot {
                view.current(&doc.operation_ref)?;
            }
            let created = create.is_some();
            if let Some(c) = create {
                let mut manifest = view.manifest.clone();
                manifest.services.push(c);
                view.update(manifest)?;
            }
            view.save(&doc)?;
            Ok(SavedRequest {
                version,
                view,
                created,
            })
        })
    }

    pub fn apply_save(&mut self, saved: SavedRequest) -> Result<()> {
        let SavedRequest {
            version,
            mut view,
            created,
        } = saved;
        if version != self.catalog_version || self.root != view.root {
            return Err("项目已变更，请重新加载".into());
        }
        let item = view.items.pop().ok_or("保存结果缺少请求")?;
        for key in [Some(item.id.as_str()), created.then_some("")]
            .into_iter()
            .flatten()
        {
            self.saved
                .insert(key.into(), view.saved.remove(key).unwrap());
            self.versions
                .insert(key.into(), view.versions.remove(key).unwrap());
        }
        if created {
            self.manifest = view.manifest;
        }
        self.catalog_version = view.catalog_version;
        self.replace_item(item);
        Ok(())
    }
    fn replace_item(&mut self, item: Item) {
        let pos = self.items.iter().position(|d| d.id == item.id);
        if let Some(i) = pos {
            self.items.replace(i, item)
        } else {
            self.items.push(item)
        }
    }

    pub fn save(&mut self, doc: &Item) -> Result<()> {
        safe_id(&doc.id)?;
        safe_id(&doc.service)?;
        doc.hooks.check_values()?;
        if doc.name.trim().is_empty()
            || doc.format != 1
            || !matches!(doc.kind.as_str(), "Operation" | "Case")
        {
            return Err("名称、类型或格式无效".into());
        }
        if !self.manifest.services.iter().any(|c| c.id == doc.service) {
            return Err("请先新建或选择 Collection".into());
        }
        self.check_request_name(doc)?;
        if !doc.deleted {
            self.resolve(doc)?;
        }
        let clean = sanitize(doc);
        let f = if doc.kind == "Case" {
            self.root.join("cases")
        } else {
            self.root.join("services").join(&doc.service)
        }
        .join(format!("{}.yaml", doc.id));
        self.write(&doc.id, f, &clean, yaml_edit::item)?;
        self.replace_item(clean);
        Ok(())
    }
    /// 桌面导入与自动化预览共用命名、引用检查及环境合并逻辑。
    pub fn prepare_import(
        &self,
        mut batch: Batch,
    ) -> Result<(Manifest, Vec<Item>, Option<String>)> {
        let mut manifest = self.manifest.clone();
        let collection_id = batch.collection.as_ref().map(|c| c.id.clone());
        if let Some(mut c) = batch.collection.take() {
            let base = c.name.clone();
            let mut n = 2;
            while manifest.collection(&c.name).is_some() {
                c.name = format!("{base} ({n})");
                n += 1
            }
            manifest.services.push(c);
        }
        for (name, vars) in batch.environments {
            if manifest.environments.contains_key(&name) {
                return Err(format!("环境 {name} 已存在，请改名"));
            }
            manifest.environments.insert(name, vars);
        }
        // 仅需检查本批次涉及的集合，导入新集合时不复制其他集合的命名信息。
        let targets: BTreeSet<_> = batch.items.iter().map(|d| d.service.as_str()).collect();
        let mut seen: BTreeSet<_> = self
            .items
            .iter()
            .filter(|d| !d.deleted && targets.contains(d.service.as_str()))
            .map(|d| {
                (
                    d.service.clone(),
                    d.folder.clone(),
                    d.operation_ref.clone(),
                    d.name.clone(),
                    d.request.method.clone(),
                )
            })
            .collect();
        let mut ids = BTreeSet::new();
        let parents: BTreeSet<_> = batch
            .items
            .iter()
            .filter(|d| d.kind == "Operation")
            .map(|d| d.id.clone())
            .collect();
        for d in &mut batch.items {
            safe_id(&d.id)?;
            if !ids.insert(d.id.clone())
                || self.saved.contains_key(&d.id)
                || !(d.kind == "Operation"
                    || (collection_id.is_some()
                        && d.kind == "Case"
                        && d.snapshot
                        && parents.contains(&d.operation_ref)))
                || d.format != 1
                || !manifest.services.iter().any(|c| c.id == d.service)
            {
                return Err("无效或重复的导入条目".into());
            }
            if d.name.trim().is_empty() {
                d.name = "导入请求".into()
            }
            let orig = d.name.clone();
            let mut i = 2;
            while !seen.insert((
                d.service.clone(),
                d.folder.clone(),
                d.operation_ref.clone(),
                d.name.clone(),
                d.request.method.clone(),
            )) {
                d.name = format!("{orig} ({i})");
                i += 1
            }
        }
        Ok((manifest, batch.items, collection_id))
    }
    pub fn import(&mut self, batch: Batch) -> Result<usize> {
        self.import_variables(batch, false)
    }
    pub fn import_variables(&mut self, batch: Batch, share: bool) -> Result<usize> {
        let share = share && batch.supports_variable_storage();
        let (manifest, items, collection_id) = self.prepare_import(batch)?;
        if let Some(cid) = collection_id
            && !items.is_empty()
        {
            if items.iter().any(|d| d.service != cid) {
                return Err("导入条目的集合不一致".into());
            }
            return self.publish_collection(manifest, &cid, items, share);
        }
        // 新记录仅允许写入新文件。出现冲突时只清理由这次导入创建且未被外部修改的文件。
        let previous = self.manifest.clone();
        let first = self.items.len();
        self.update_variables(manifest, share)?;
        for d in &items {
            if let Err(e) = self.save(d) {
                let mut clean = true;
                while self.items.len() > first {
                    let item = self.items.iter().next_back().unwrap();
                    let (file, _) = &self.saved[&item.id];
                    if self.current(&item.id).is_err() || fs::remove_file(file).is_err() {
                        clean = false;
                        break;
                    }
                    self.versions.remove(&item.id);
                    self.saved.remove(&item.id);
                    self.items.pop();
                }
                if clean && self.update(previous).is_ok() {
                    return Err(format!("导入已撤销 · {e}"));
                }
                return Err(format!("导入发生冲突，请检查工作区后重新加载 · {e}"));
            }
        }
        Ok(items.len())
    }
    // 新集合先在工作区同一卷准备完整目录，避免逐条改写项目和重复扫描已导入的接口。
    fn publish_collection(
        &mut self,
        manifest: Manifest,
        cid: &str,
        items: Vec<Item>,
        share: bool,
    ) -> Result<usize> {
        validate(&manifest)?;
        self.current("")?;
        let services = self.root.join("services");
        if services.is_symlink() {
            return Err("services 不能是符号链接".into());
        }
        fs::create_dir_all(&services).map_err(|e| e.to_string())?;
        let dest = services.join(cid);
        if dest.try_exists().map_err(|e| e.to_string())? || dest.is_symlink() {
            return Err("集合目录已存在，请重新加载".into());
        }
        let stage = self.root.join(id(".wingapi-import"));
        fs::create_dir(&stage).map_err(|e| e.to_string())?;
        let mut created = vec![];
        let result = (|| -> Result<()> {
            for item in items {
                let item = sanitize(&item);
                let data = yaml(&item)?;
                let name = format!("{}.yaml", item.id);
                let mut opts = File::options();
                opts.create_new(true).write(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                let mut file = opts.open(stage.join(&name)).map_err(|e| e.to_string())?;
                if let Err(e) = file.write_all(data.as_bytes()) {
                    drop(file);
                    let _ = fs::remove_file(stage.join(&name));
                    return Err(e.to_string());
                }
                created.push((item, name, data));
                // macOS 的 sync_data 每次都要求设备刷盘。此处逐文件 fsync，最后由清单统一做完整同步。
                #[cfg(unix)]
                rustix::fs::fsync(&file).map_err(|e| e.to_string())?;
                #[cfg(not(unix))]
                file.sync_data().map_err(|e| e.to_string())?;
            }
            #[cfg(unix)]
            rustix::fs::fsync(File::open(&stage).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let previous = self.manifest.clone();
            self.update_variables(manifest, share)?;
            if let Err(e) = publish(&stage, &dest) {
                self.update(previous)
                    .map_err(|err| format!("导入中断，清单已变化，请重新加载 · {err}"))?;
                return Err(format!("发布集合失败 · {e}"));
            }
            Ok(())
        })();
        if let Err(e) = result {
            for (_, name, data) in created {
                let file = stage.join(name);
                if read_text(&file).as_ref() == Ok(&data) {
                    let _ = fs::remove_file(file);
                }
            }
            let _ = fs::remove_dir(stage);
            return Err(e);
        }
        let count = created.len();
        for (doc, name, data) in created {
            // 目录已发布；若文件此时又被其他进程移动，下次扫描会重建索引。
            if let Ok(v) = stamp(&dest.join(&name)) {
                self.versions.insert(doc.id.clone(), v);
            }
            self.saved
                .insert(doc.id.clone(), (dest.join(name), Arc::new(data)));
            self.items.push(doc)
        }
        Ok(count)
    }
    pub fn git(&self) -> Result<String> {
        let run = |args: &[&str]| -> Result<String> {
            let out = Command::new("git")
                .current_dir(&self.root)
                .args([
                    "--no-optional-locks",
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "core.quotePath=false",
                    "-c",
                    "color.ui=false",
                ])
                .args(args)
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err("工作区未加入 Git 或 Git 无法读取".into());
            }
            Ok(String::from_utf8_lossy(&out.stdout)
                .chars()
                .take(65536)
                .collect())
        };
        Ok(format!(
            "{}\n{}\n未暂存\n{}\n已暂存\n{}",
            self.branch().unwrap_or("工作树"),
            run(&[
                "status",
                "--short",
                "--untracked-files=all",
                "--",
                "wingapi.yaml",
                "services",
                "cases",
                "models",
                ":(glob)docs/api/*.md",":(glob)docs/en/api/*.md",":(glob)docs/guides/*.md",":(glob)docs/en/guides/*.md",":(glob)docs/sites/*.json"
            ])?,
            run(&[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--",
                "wingapi.yaml",
                "services",
                "cases",
                "models",
                ":(glob)docs/api/*.md",":(glob)docs/en/api/*.md",":(glob)docs/guides/*.md",":(glob)docs/en/guides/*.md",":(glob)docs/sites/*.json"
            ])?,
            run(&[
                "diff",
                "--cached",
                "--no-ext-diff",
                "--no-textconv",
                "--",
                "wingapi.yaml",
                "services",
                "cases",
                "models",
                ":(glob)docs/api/*.md",":(glob)docs/en/api/*.md",":(glob)docs/guides/*.md",":(glob)docs/en/guides/*.md",":(glob)docs/sites/*.json"
            ])?
        ))
    }
}
// 同卷、互斥发布。若另一个进程先创建了目标，即使空目录也不覆盖。
#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
fn publish(stage: &Path, dest: &Path) -> std::io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, stage, CWD, dest, RenameFlags::NOREPLACE)?;
    Ok(())
}
#[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "android")))]
fn publish(stage: &Path, dest: &Path) -> std::io::Result<()> {
    if dest.try_exists()? {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(stage, dest)
}
