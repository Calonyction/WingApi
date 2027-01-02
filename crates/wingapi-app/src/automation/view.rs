//! 仅输出定义中的结构。搜索也只匹配可见信息，避免用搜索结果探测参数值。
use super::{Fault, MISSING, Result, STALE};
use crate::api::{Field, Item, Workspace};
use serde_json::{Value, json};
use std::collections::HashMap;

pub(super) fn item(ws: &Workspace, id: &str) -> Result<Item> {
    let saved = ws
        .items
        .iter()
        .find(|i| i.id == id && !i.deleted)
        .ok_or(MISSING)?;
    ws.current("")
        .and_then(|_| ws.current(id))
        .map_err(|_| STALE)?;
    if saved.kind == "Case" && !saved.snapshot {
        ws.current(&saved.operation_ref).map_err(|_| STALE)?;
    }
    ws.resolve_saved(id).map_err(|_| MISSING)
}

fn label(raw: &str) -> String {
    raw.split(['?', '#'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect()
}

fn path(raw: &str) -> String {
    let s = raw.trim().split(['?', '#']).next().unwrap_or("");
    let rest = if let Some((_, suffix)) = s
        .split_once("://")
        .or_else(|| s.strip_prefix("//").map(|v| ("", v)))
    {
        suffix.find('/').map_or("/", |i| &suffix[i..])
    } else if s.starts_with("{{") {
        s.split_once("}}").map_or("", |(_, v)| v)
    } else if s.starts_with('/') {
        s
    } else {
        ""
    };
    label(rest)
}

fn summary(it: &Item, source: &Item) -> Value {
    json!({"id":it.id,"name":label(&it.name),"kind":it.kind,"collectionId":it.service,
        "method":label(&source.request.method),"path":path(&source.request.path),"operationRef":it.operation_ref})
}

pub(super) fn page(args: &Value, values: impl Iterator<Item = Value>) -> Value {
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let limit = args["limit"].as_u64().unwrap_or(20) as usize;
    let mut items: Vec<_> = values.skip(offset).take(limit + 1).collect();
    let more = items.len() > limit;
    items.truncate(limit);
    json!({"items":items,"nextOffset":more.then_some(offset+limit)})
}

pub(super) fn list(ws: &Workspace, name: &str, args: &Value) -> Result<Value> {
    let query = args["query"].as_str().unwrap_or_default().to_lowercase();
    match name {
        "collection_list" => Ok(page(
            args,
            ws.manifest
                .services
                .iter()
                .map(|c| json!({"id":c.id,"name":label(&c.name)})),
        )),
        _ => {
            let models = ws
                .models()
                .map_err(|_| Fault("INVALID_MODEL", "无法读取工作区模型"))?;
            if name == "model_search" {
                Ok(page(
                    args,
                    models
                        .keys()
                        .filter(|k| k.to_lowercase().contains(&query))
                        .map(|k| json!({"id":k})),
                ))
            } else {
                let key = args["id"].as_str().unwrap();
                Ok(json!({"id":key,"schema":shape(models.get(key).ok_or(MISSING)?,0)}))
            }
        }
    }
}

fn shape(schema: &Value, depth: usize) -> Value {
    if !schema.is_object() {
        return Value::Null;
    }
    if depth >= 12 {
        return json!({"truncated":true});
    }
    let mut out = json!({});
    if let Some(t @ ("string" | "boolean" | "object" | "array" | "number" | "integer" | "null")) =
        schema["type"].as_str()
    {
        out["type"] = json!(t)
    }
    if let Some(fields) = schema["properties"].as_object() {
        let mut props = json!({});
        for (name, spec) in fields.iter().take(128) {
            props[name] = shape(spec, depth + 1)
        }
        if fields.len() > 128 {
            out["truncated"] = json!(true)
        }
        if let Some(required) = schema["required"].as_array() {
            out["required"] = json!(
                required
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|name| props.get(*name).is_some())
                    .collect::<Vec<_>>()
            );
        }
        out["properties"] = props
    }
    if schema["items"].is_object() {
        out["items"] = shape(&schema["items"], depth + 1)
    }
    out
}

fn fields(fields: &[Field]) -> Value {
    json!(fields.iter().take(128).map(|f|json!({"name":label(&f.name),"enabled":f.enabled,"required":f.required,"type":label(&f.kind)})).collect::<Vec<_>>())
}

pub(super) fn request(it: &Item) -> Value {
    let mut data = summary(it, it);
    let h = &it.request;
    data["query"] = fields(&h.query);
    data["headers"] = fields(&h.headers);
    data["parts"] = fields(&h.parts);
    data["cookies"] = fields(&h.cookies);
    data["authType"] = json!(label(&h.auth.kind));
    data["bodyMode"] = json!(label(&h.mode));
    data["pathParameters"] = json!(h.params.keys().take(128).collect::<Vec<_>>());
    data["assertions"] = json!(it.assert.len());
    data["redacted"] = json!(true);
    data
}

// 示例只提取字段名和类型，不把原始值、请求头或脚本带入生成提示。
fn example_shape(value: &Value, depth: usize) -> Value {
    if depth >= 12 {
        return json!({"truncated":true});
    }
    match value {
        Value::Object(obj) => {
            let fields: serde_json::Map<_, _> = obj
                .iter()
                .take(128)
                .map(|(k, v)| (k.clone(), example_shape(v, depth + 1)))
                .collect();
            json!({"type":"object","properties":fields})
        }
        Value::Array(a) => {
            json!({"type":"array","items":a.first().map(|v| example_shape(v, depth + 1))})
        }
        Value::Number(n) if n.is_i64() || n.is_u64() => json!({"type":"integer"}),
        Value::Number(_) => json!({"type":"number"}),
        Value::Bool(_) => json!({"type":"boolean"}),
        Value::String(_) => json!({"type":"string"}),
        Value::Null => json!({"type":"null"}),
    }
}

/// 仅提供生成静态响应所需的结构，优先使用接口声明的成功响应。
pub fn mock_context(it: &Item) -> Value {
    let mut out = summary(it, it);
    let status = |r: &Value| {
        r["status"]
            .as_u64()
            .or_else(|| r["status"].as_str()?.parse().ok())
            .unwrap_or(200)
    };
    let selected = it
        .responses
        .iter()
        .filter(|r| r["mock"] != true)
        .min_by_key(|r| !(200..300).contains(&status(r)))
        .or_else(|| it.responses.first());
    let mut code = 200;
    let mut schema = Value::Null;
    if let Some(r) = selected {
        code = status(r);
        let json = &r["content"]["application/json"];
        if let Some(spec) = [r.get("jsonSchema"), r.get("schema"), json.get("schema")]
            .into_iter()
            .flatten()
            .find(|v| v.is_object())
        {
            schema = shape(spec, 0);
        } else if let Some(body) = r
            .get("body")
            .or_else(|| r.get("example"))
            .or_else(|| r["examples"][0].get("body"))
            .or_else(|| json.get("example"))
        {
            let parsed = body
                .as_str()
                .and_then(|s| serde_json::from_str::<Value>(s).ok());
            schema = example_shape(parsed.as_ref().unwrap_or(body), 0);
        }
    }
    out["status"] = json!(code);
    out["schema"] = schema;
    out
}

pub(super) fn detail(ws: &Workspace, it: &Item) -> Value {
    let mut out = request(it);
    let parent;
    let definition = if it.kind == "Case" && !it.snapshot {
        parent = ws.read_item(&it.operation_ref).ok();
        parent.as_ref().unwrap_or(it)
    } else {
        it
    };
    out["requestSchema"] = shape(&definition.request_schema, 0);
    out["responses"] =
        json!(definition.responses.iter().take(32).map(|r|json!({
        "status":r["status"].as_u64().or_else(||r["status"].as_str()?.parse::<u64>().ok()),
        "modelRef":r["modelRef"].as_str().map(label),
        "schema":shape(&r["jsonSchema"],0)
    })).collect::<Vec<_>>());
    if let Some(r) = it.responses.iter().find(|r| r["mock"] == true) {
        out["mock"] = json!({"status": r["status"].as_u64(), "delayMs": r["delayMs"].as_u64()});
    }
    out["caseIds"] = json!(
        ws.items
            .iter()
            .filter(|i| !i.deleted && i.operation_ref == it.id)
            .take(100)
            .map(|i| &i.id)
            .collect::<Vec<_>>()
    );
    out
}
/// 搜索只缓存可见的信息。过滤完再生成当前页的 JSON。
pub(super) struct Search(Vec<(usize, usize, String)>);
impl Search {
    pub fn new(ws: &Workspace) -> Self {
        let parents: HashMap<_, _> = ws
            .items
            .iter()
            .enumerate()
            .filter(|(_, d)| d.kind == "Operation")
            .map(|(i, d)| (d.id.as_str(), i))
            .collect();
        Self(
            ws.items
                .iter()
                .enumerate()
                .filter_map(|(i, d)| {
                    let source = if d.kind == "Case" && !d.snapshot {
                        *parents.get(d.operation_ref.as_str())?
                    } else {
                        i
                    };
                    let req = &ws.items[source].request;
                    Some((
                        i,
                        source,
                        format!(
                            "{} {} {} {} {} {}",
                            d.id,
                            label(&d.name),
                            label(&req.method),
                            path(&req.path),
                            label(&d.folder),
                            d.tags
                                .iter()
                                .map(|t| label(t))
                                .collect::<Vec<_>>()
                                .join(" ")
                        )
                        .to_lowercase(),
                    ))
                })
                .collect(),
        )
    }
    pub fn search(&self, ws: &Workspace, args: &Value) -> Value {
        let q = args["query"].as_str().unwrap_or_default().to_lowercase();
        let terms: Vec<_> = q.split_whitespace().collect();
        let deleted = args["deleted"] == true;
        let collection = args["collectionId"].as_str();
        let kind = args["kind"].as_str();
        let method = args["method"].as_str();
        let folder = args["folder"].as_str();
        page(
            args,
            self.0
                .iter()
                .filter_map(|(i, j, text)| {
                    let d = &ws.items[*i];
                    let src = &ws.items[*j];
                    if d.deleted != deleted
                        || !deleted && src.deleted
                        || collection.is_some_and(|v| v != d.service)
                        || kind.is_some_and(|v| v != d.kind)
                        || method.is_some_and(|v| !src.request.method.eq_ignore_ascii_case(v))
                        || folder.is_some_and(|v| {
                            v != d.folder
                                && !d
                                    .folder
                                    .strip_prefix(v)
                                    .is_some_and(|suffix| suffix.starts_with('/'))
                        })
                        || terms.iter().any(|t| !text.contains(t))
                    {
                        return None;
                    }
                    Some((d, src))
                })
                .map(|(d, src)| {
                    let mut entry = summary(d, src);
                    entry["folder"] = json!(label(&d.folder));
                    entry["deleted"] = json!(deleted);
                    entry
                }),
        )
    }
}
pub(super) fn select(mut out: Value, args: &Value) -> Result<Value> {
    if let Some(fields) = args["fields"].as_array() {
        let project = |row: &mut Value| -> Result<()> {
            if let Some(map) = row.as_object_mut() {
                if !fields
                    .iter()
                    .all(|k| k.as_str().is_some_and(|k| map.contains_key(k)))
                {
                    return Err(super::INVALID);
                }
                map.retain(|k, _| fields.iter().any(|v| v == k));
            }
            Ok(())
        };
        if let Some(items) = out.get_mut("items").and_then(Value::as_array_mut) {
            for row in items {
                project(row)?
            }
        } else {
            project(&mut out)?
        }
    }
    Ok(out)
}

pub(super) fn resources(ws: &Workspace, args: &Value, values: bool) -> Result<Value> {
    use crate::api::{Vars, sanitize};
    let kind = args["resource"].as_str().ok_or(super::INVALID)?;
    let key = args["id"].as_str().unwrap_or_default();
    let vars = |v: &Vars| {
        if values {
            let mut v = v.clone();
            crate::api::clean_vars(&mut v);
            json!(v)
        } else {
            json!(v.keys().collect::<Vec<_>>())
        }
    };
    let hooks = |h: &crate::api::Hooks| {
        let summary = |s: &crate::api::Step| json!({"id":s.id,"kind":s.kind,"enabled":s.enabled,"scope":s.scope});
        json!({"before":h.before.iter().map(summary).collect::<Vec<_>>(),"after":h.after.iter().map(summary).collect::<Vec<_>>()})
    };
    let m = &ws.manifest;
    let mut out = match kind {
        "project" => {
            json!({"id":m.id,"name":label(&m.name),"branch":ws.branch(),"variables":vars(&m.variables),"hooks":hooks(&m.hooks),"items":ws.items.len(),"collections":m.services.len()})
        }
        "environment" if key.is_empty() => page(
            args,
            m.environments
                .iter()
                .map(|(name, v)| json!({"id":name,"count":v.len()})),
        ),
        "environment" => {
            json!({"id":key,"variables":vars(m.environments.get(key).ok_or(MISSING)?)})
        }
        "collection" | "folder" => {
            let id = if kind == "folder" {
                args["collectionId"].as_str().ok_or(super::INVALID)?
            } else {
                key
            };
            let c = m.services.iter().find(|c| c.id == id).ok_or(MISSING)?;
            if kind == "collection" {
                if values {
                    let mut data = wingapi_workspace::project::safe_manifest(m)
                        .collection(id)
                        .cloned()
                        .ok_or(MISSING)?;
                    data.folders.clear();
                    json!(data)
                } else {
                    json!({"id":id,"name":label(&c.name),"authType":c.auth.kind,"variables":vars(&c.variables),"hooks":hooks(&c.hooks),"folders":c.folders.len()})
                }
            } else if key.is_empty() {
                let mut names = c
                    .folders
                    .keys()
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>();
                for d in ws.items.iter().filter(|d| d.service == id && !d.deleted) {
                    let mut path = d.folder.as_str();
                    while !path.is_empty() {
                        names.insert(path.to_owned());
                        path = path.rsplit_once('/').map_or("", |(s, _)| s)
                    }
                }
                page(
                    args,
                    names
                        .iter()
                        .map(|name| json!({"id":name,"configured":c.folders.contains_key(name)})),
                )
            } else {
                let scope = c.folders.get(key).ok_or(MISSING)?;
                if values {
                    let mut s = scope.clone();
                    crate::api::clean_auth(&mut s.auth);
                    crate::api::clean_vars(&mut s.variables);
                    json!({"id":key,"scope":s})
                } else {
                    json!({"id":key,"authType":scope.auth.kind,"variables":vars(&scope.variables),"hooks":hooks(&scope.hooks)})
                }
            }
        }
        "api" | "case" => {
            let item = item(ws, key)?;
            if (kind == "api") != (item.kind == "Operation") {
                return Err(MISSING);
            }
            if values {
                json!(sanitize(&ws.read_item(key).map_err(|_| STALE)?))
            } else {
                let mut d = detail(ws, &item);
                d["hooks"] = hooks(&item.hooks);
                d["folder"] = json!(label(&item.folder));
                d
            }
        }
        "model" if values => {
            json!({"id":key,"schema":ws.models().map_err(|_|MISSING)?.get(key).ok_or(MISSING)?})
        }
        "model" => list(ws, "model_get", args)?,
        _ => return Err(super::INVALID),
    };
    if values && kind == "project" {
        out["hooks"] = json!(m.hooks);
    }
    Ok(out)
}

pub(super) fn git(ws: &Workspace, name: &str, args: &Value) -> Result<Value> {
    use wingapi_git::{Repo, Side};
    let err = Fault("GIT_ERROR", "请检查本地 Git 仓库和文件状态");
    let repo = Repo::open(&ws.root).map_err(|_| err)?;
    let file = if let Some(id) = args["id"].as_str() {
        Some(ws.git_item_path(id).ok_or(MISSING)?)
    } else {
        None
    };
    match name {
        "git_status" => {
            let s = repo.status().map_err(|_| err)?;
            let mut out = page(
                args,
                [
                    ("staged", s.staged),
                    ("changes", s.changes),
                    ("conflicts", s.conflicts),
                ]
                .into_iter()
                .flat_map(|(group, entries)| {
                    entries
                        .into_iter()
                        .map(move |e| json!({"group":group,"code":e.code,"file":e.path}))
                }),
            );
            out["branch"] = json!(s.branch);
            out["head"] = json!(s.head);
            out["ahead"] = json!(s.ahead);
            out["behind"] = json!(s.behind);
            Ok(out)
        }
        "git_history" => {
            let n = (args["offset"].as_u64().unwrap_or(0)
                + args["limit"].as_u64().unwrap_or(20)
                + 1) as usize;
            let log = repo.log(file.as_deref(), n).map_err(|_| err)?;
            Ok(page(
                args,
                log.rows
                    .into_iter()
                    .filter(|r| !r.hash.is_empty())
                    .map(|r| json!({"hash":r.hash,"date":r.date,"title":label(&r.title)})),
            ))
        }
        _ => {
            let side = if let Some(hash) = args["commit"].as_str() {
                Side::History(hash.into())
            } else if args["staged"] == true {
                Side::Staged
            } else {
                Side::Working
            };
            let diff = repo
                .diff(file.as_deref().unwrap_or("wingapi.yaml"), &side)
                .map_err(|_| err)?;
            Ok(page(
                args,
                diff.fields
                    .into_iter()
                    .map(|f| json!({"field":f.field,"risk":f.risk})),
            ))
        }
    }
}
/// 只核对本地定义和引用，避免把未提供的会话密钥当成项目错误。
pub(super) fn lint(ws: &Workspace, args: &Value) -> Result<Value> {
    let models = ws
        .models()
        .map_err(|_| Fault("INVALID_MODEL", "无法读取工作区模型"))?;
    let mut issues = Vec::new();
    let mut count = 0;
    for item in ws.items.iter().filter(|d| !d.deleted) {
        count += 1;
        let mut issue = |code: &str| issues.push(json!({"id":item.id,"code":code}));
        let Ok(it) = ws.resolve_saved(&item.id) else {
            issue("INVALID_REFERENCE");
            continue;
        };
        if it.request.path.trim().is_empty() {
            issue("EMPTY_PATH");
        }
        if it.request.method.trim().is_empty() {
            issue("EMPTY_METHOD");
        }
        if it.hooks.check_values().is_err() {
            issue("INVALID_HOOK");
        }
        if it.responses.iter().any(|r| {
            r["modelRef"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && !models.contains_key(id))
        }) {
            issue("MISSING_MODEL")
        }
    }
    if !ws.unchanged() {
        return Err(STALE);
    }
    let n = issues.len();
    let mut result = page(args, issues.into_iter());
    result["checked"] = json!(count);
    result["issues"] = json!(n);
    result["valid"] = json!(n == 0);
    Ok(result)
}
