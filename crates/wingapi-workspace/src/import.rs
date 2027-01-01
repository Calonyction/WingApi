//! 导入分预览和落盘两步。外部引用、脚本与文件均不执行。
#[path = "apifox.rs"]
mod apifox;
#[path = "postman_v3.rs"]
mod postman_v3;
pub use postman_v3::directory;
use serde_json::{Value as V, json};
use std::collections::BTreeMap;
use wingapi_domain::api::*;
#[derive(Default)]
pub struct LocalKeys {
    scopes: BTreeMap<String, Vars>,
    environments: BTreeMap<String, Vars>,
}

#[derive(Clone, Copy)]
pub struct ImportFormats {
    pub postman: bool,
    pub apifox: bool,
}

impl Default for ImportFormats {
    fn default() -> Self {
        Self {
            postman: true,
            apifox: true,
        }
    }
}

// 兼容旧调用方只传 Postman 开关的用法。
impl From<bool> for ImportFormats {
    fn from(postman: bool) -> Self {
        Self {
            postman,
            ..Self::default()
        }
    }
}

impl std::fmt::Debug for LocalKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("LocalKeys")
            .field(&(self.scopes.len() + self.environments.len()))
            .finish()
    }
}
#[derive(Default, Debug)]
pub struct Batch {
    pub include_steps: bool,
    pub local_keys: LocalKeys,
    pub postman_events: std::collections::BTreeSet<String>,
    pub source: String,
    pub collection: Option<Collection>,
    pub environments: BTreeMap<String, Vars>,
    pub items: Vec<Item>,
    pub notes: Vec<String>,
}
impl Batch {
    pub fn local_count(&self) -> usize {
        self.local_keys
            .scopes
            .values()
            .chain(self.local_keys.environments.values())
            .map(Vars::len)
            .sum()
    }
    pub fn take_local(&mut self) -> Vars {
        self.take_local_for("")
    }
    pub fn take_local_for(&mut self, path: &str) -> Vars {
        self.local_keys.scopes.remove(path).unwrap_or_default()
    }
    pub fn take_environment_values(&mut self, name: &str) -> Vars {
        self.local_keys
            .environments
            .remove(name)
            .unwrap_or_default()
    }
    pub fn supports_variable_storage(&self) -> bool {
        matches!(
            self.source.as_str(),
            "Postman Collection" | "Postman Environment" | "Apifox"
        )
    }
    pub fn variable_count(&self) -> usize {
        self.collection.as_ref().map_or(0, |c| {
            c.variables.len() + c.folders.values().map(|f| f.variables.len()).sum::<usize>()
        }) + self.environments.values().map(Vars::len).sum::<usize>()
    }
    // 只恢复源文件中启用的事件，保留其他步骤的停用状态。
    pub fn enable_postman_events(&mut self) {
        let Some(c) = self.collection.as_mut().filter(|c| c.postman) else {
            return;
        };
        for hooks in std::iter::once(&mut c.hooks)
            .chain(c.folders.values_mut().map(|f| &mut f.hooks))
            .chain(self.items.iter_mut().map(|i| &mut i.hooks))
        {
            for step in hooks.before.iter_mut().chain(&mut hooks.after) {
                if self.postman_events.contains(&step.id) {
                    step.enabled = true;
                }
            }
        }
    }
    pub fn summary(&self) -> String {
        self.preview(usize::MAX)
    }
    pub fn preview(&self, limit: usize) -> String {
        use std::fmt::Write;
        let mut out = format!(
            "{} · {} 个接口 · {} 个用例 · {} 个环境\n",
            self.source,
            self.items.iter().filter(|d| d.kind == "Operation").count(),
            self.items.iter().filter(|d| d.kind == "Case").count(),
            self.environments.len()
        );
        for (i, note) in self.notes.iter().take(limit).enumerate() {
            if i != 0 {
                out.push('\n');
            }
            out.push_str(note);
        }
        for d in self.items.iter().take(limit) {
            let mut path = &d.request.path;
            let masked;
            if path.contains(['?', '@']) {
                masked = Http {
                    path: path.clone(),
                    ..Default::default()
                }
                .sanitized();
                path = &masked.path;
            }
            let _ = write!(
                out,
                "\n{}  {} › {}   {} {}",
                d.source_path, d.folder, d.name, d.request.method, path
            );
        }
        out
    }
}
fn txt(v: &V) -> String {
    match v {
        V::Null => String::new(),
        V::String(s) => s.clone(),
        _ => v.to_string(),
    }
}
fn pick(v: &V, k: &[&str]) -> String {
    k.iter()
        .map(|s| txt(&v[*s]))
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}
fn list(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn field_kind(schema: &V) -> String {
    if schema["format"] == "binary"
        || schema["type"] == "file"
        || schema["type"] == "array" && schema["items"]["format"] == "binary"
    {
        "file".into()
    } else {
        schema["type"].as_str().unwrap_or_default().into()
    }
}
fn fields(v: &V) -> Vec<Field> {
    if let Some(s) = v.as_str() {
        return s
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| Field::new(k.trim(), v.trim()))
            .collect();
    }
    list(v)
        .iter()
        .filter_map(|p| {
            let key = pick(p, &["key", "name", "relatedName"]);
            if key.is_empty() || p["isDelete"] == true {
                return None;
            }
            let mut f = Field::new(key, pick(p, &["value", "example", "default"]));
            f.enabled = p["disabled"] != true && p["enable"] != false && p["enabled"] != false;
            f.required = p["required"] == true;
            f.kind = field_kind(p);
            if f.kind.is_empty() || p["schema"]["format"] == "binary" {
                f.kind = field_kind(&p["schema"]);
            }
            Some(f)
        })
        .collect()
}
fn path_fields(h: &mut Http, v: &V) {
    h.params.clear();
    h.param_types.clear();
    for f in fields(v).into_iter().filter(|f| f.enabled) {
        put(h, "path", f)
    }
}
fn variables(v: &V) -> Vars {
    fields(v)
        .into_iter()
        .filter(|f| f.enabled)
        .map(|f| (f.name, f.value))
        .collect()
}
// 导入预览只显示占位符，用户确认存储位置之后才取回原值。
fn postman_vars(v: &V, path: &str, out: &mut Batch) -> Vars {
    let mut vars = variables(v);
    let mut original: Vars = vars
        .iter()
        .filter(|(key, _)| secret(key))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    clean_vars(&mut vars);
    for entry in list(v) {
        if entry["type"] == "secret"
            && let Some(key) = entry["key"].as_str()
            && let Some(value) = vars.get_mut(key)
            && !value.is_empty()
        {
            original.entry(key.into()).or_insert_with(|| value.clone());
            *value = placeholder(key);
        }
    }
    original.retain(|k, v| &vars[k] != v);
    if !original.is_empty() {
        out.local_keys.scopes.insert(path.into(), original);
    }
    vars
}
fn auth(v: &V, path: &str, out: &mut Batch) -> Auth {
    let typ = txt(&v["type"]).to_lowercase();
    let t = if v[&typ].is_object() { &v[&typ] } else { v };
    let vars = variables(&v[&typ]);
    let attr = |k: &str| vars.get(k).cloned().unwrap_or_else(|| txt(&t[k]));
    let mut a = Auth {
        kind: typ.clone(),
        ..Default::default()
    };
    match typ.as_str() {
        "" | "inherit" => a.kind.clear(),
        "noauth" | "none" => a.kind = "none".into(),
        "bearer" => a.value = attr("token"),
        "oauth2" => {
            let token = ["accessToken", "access_token", "token"]
                .into_iter()
                .map(attr)
                .find(|t| !t.is_empty());
            if let Some(token) = token
                && matches!(
                    attr("headerPrefix").to_ascii_lowercase().as_str(),
                    "" | "bearer"
                )
            {
                a.kind = "bearer".into();
                a.value = token;
                if attr("addTokenTo") == "queryParams" {
                    a.kind = "apikey".into();
                    a.location = "query".into();
                    a.name = "access_token".into();
                }
            } else {
                out.notes.push(format!(
                    "{path}.auth 请在 OAuth 2.0 扩展中配置授权并启用继承"
                ));
                a.kind = "unsupported".into();
            }
        }
        "jwt" if !attr("token").is_empty() => {
            a.kind = "bearer".into();
            a.value = attr("token");
        }
        "asap" if !attr("token").is_empty() => {
            a.kind = "bearer".into();
            a.value = attr("token");
        }
        "basic" => {
            a.name = attr("username");
            a.value = attr("password")
        }
        "apikey" => {
            a.name = attr("key");
            a.value = attr("value");
            a.location = attr("in")
        }
        _ => {
            out.notes
                .push(format!("{path}.auth 未支持 {typ}，需要重新设置认证"));
            a.kind = "unsupported".into()
        }
    }
    a
}
fn populated(v: &V) -> bool {
    match v {
        V::Null => false,
        V::String(s) => !s.is_empty(),
        V::Object(m) => !m.is_empty(),
        V::Array(a) => !a.is_empty(),
        _ => true,
    }
}
fn ignored(v: &V, path: &str, fields: &[&str], out: &mut Batch) {
    for k in fields {
        if out.include_steps
            && matches!(
                *k,
                "event"
                    | "preProcessors"
                    | "postProcessors"
                    | "preRequestScript"
                    | "postRequestScript"
            )
        {
            continue;
        }
        if populated(&v[*k]) {
            out.notes.push(format!("{path}.{k} 未导入"))
        }
    }
}
fn example_value(v: &V) -> V {
    v.as_str()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_else(|| v.clone())
}
fn api_body(h: &mut Http, body: &V, inherited_type: &V, at: &str, out: &mut Batch) {
    let kind = body["type"]
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| txt(inherited_type));
    h.body = pick(body, &["data", "example", "raw"]);
    if h.body.is_empty() && !body["data"].is_string() {
        h.body = pick(&body["examples"][0], &["value", "data"])
    }
    h.parts.clear();
    h.mode = match kind.as_str() {
        "multipart/form-data" | "application/x-www-form-urlencoded" => {
            h.parts = fields(&body["parameters"]);
            for f in &mut h.parts {
                if f.kind == "file" {
                    f.value.clear();
                    out.notes
                        .push(format!("{at}.requestBody.parameters 文件需重新选择"))
                }
            }
            if kind.starts_with("multipart") {
                "multipart"
            } else {
                "form"
            }
        }
        "application/octet-stream" => {
            h.body.clear();
            out.notes.push(format!("{at}.requestBody 文件需重新选择"));
            "file"
        }
        "application/json" => "json",
        "application/xml" | "text/xml" => "xml",
        "text/plain" => "text",
        "" | "none" => "",
        _ => "raw",
    }
    .into();
    if kind.contains('/')
        && !h
            .headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("content-type"))
    {
        h.headers.push(Field::new("Content-Type", kind))
    }
}
struct ImportContext<'a> {
    offset: usize,
    modules: BTreeMap<String, &'a V>,
    sources: BTreeMap<String, &'a str>,
    expanded: usize,
}
// 仅在明确勾选时保留受支持的操作，导入内容默认停用。
fn map_steps(
    source: &V,
    at: &str,
    hooks: &mut Hooks,
    scripts: &mut ImportContext<'_>,
    out: &mut Batch,
) {
    if !out.include_steps {
        return;
    }
    let mut count = 0;
    for event in list(&source["event"]) {
        let dst = match event["listen"].as_str() {
            Some("prerequest") => &mut hooks.before,
            Some("test") => &mut hooks.after,
            _ => {
                out.notes.push(format!("{at}.event 未识别事件"));
                continue;
            }
        };
        if event["script"]["type"].as_str().is_some_and(|kind| {
            !matches!(
                kind,
                "" | "text/javascript" | "application/javascript" | "javascript"
            )
        }) {
            out.notes
                .push(format!("{at}.event 非 JavaScript 脚本未导入"));
            continue;
        }
        let src = &event["script"]["exec"];
        if !populated(src) && populated(&event["script"]["src"]) {
            out.notes
                .push(format!("{at}.event 外部脚本未加载，请在导出前内联脚本"));
        }
        let value = src.as_str().map(String::from).unwrap_or_else(|| {
            list(src)
                .iter()
                .filter_map(V::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        });
        if !value.is_empty() {
            let step = Step {
                kind: "script".into(),
                enabled: false,
                value,
                ..Step::default()
            };
            if out.source == "Postman Collection"
                && event["disabled"] != true
                && event["script"]["disabled"] != true
            {
                out.postman_events.insert(step.id.clone());
            }
            dst.push(step);
            count += 1;
        }
    }
    for (dst, key, legacy) in [
        (&mut hooks.before, "preProcessors", "preRequestScript"),
        (&mut hooks.after, "postProcessors", "postRequestScript"),
    ] {
        if let Some(v) = source[legacy].as_str().filter(|s| !s.is_empty()) {
            dst.push(Step {
                kind: "script".into(),
                enabled: false,
                value: v.into(),
                ..Step::default()
            });
            count += 1;
        }
        for x in list(&source[key]) {
            let data = &x["data"];
            let mut step = Step {
                enabled: false,
                timing: if key == "preProcessors" && x["executionTiming"] == "presend" {
                    "presend".into()
                } else {
                    String::new()
                },
                ..Step::default()
            };
            match x["type"].as_str().unwrap_or_default() {
                "inheritProcessors" | "placeholder" => continue,
                "commonScript" if !list(data).is_empty() => {
                    for id in list(data) {
                        let Some(source) = scripts.sources.get(&txt(id)) else {
                            out.notes.push(format!("{at}.{key} 未找到引用的公共脚本"));
                            continue;
                        };
                        if scripts.expanded + source.len() > 32 * 1024 * 1024 {
                            out.notes
                                .push(format!("{at}.{key} 公共脚本展开超过 32 MiB，已跳过"));
                            break;
                        }
                        scripts.expanded += source.len();
                        dst.push(Step {
                            kind: "script".into(),
                            value: (*source).into(),
                            timing: step.timing.clone(),
                            enabled: false,
                            ..Step::default()
                        });
                        count += 1;
                    }
                    continue;
                }
                "customScript" if data.is_string() => {
                    step.kind = "script".into();
                    step.value = txt(data)
                }
                "assertion" | "extractor" => {
                    step.target = match data["subject"].as_str().unwrap_or_default() {
                        "httpCode" => "status".into(),
                        "responseTime" => "elapsedMs".into(),
                        "responseJson" => pick(data, &["expression", "path"]),
                        "responseHeader" => {
                            format!("header.{}", pick(data, &["expression", "path"]))
                        }
                        "responseBody" => "body".into(),
                        _ => {
                            out.notes.push(format!("{at}.{key} 无法映射响应目标"));
                            continue;
                        }
                    };
                    if x["type"] == "extractor" {
                        step.kind = "extract".into();
                        step.name = txt(&data["variableName"]);
                        step.scope = match data["variableType"].as_str() {
                            Some("global") => "global",
                            Some("environment") => "env",
                            _ => "temp",
                        }
                        .into()
                    } else {
                        step.kind = "assert".into();
                        step.value = txt(&data["value"]);
                        step.op = match data["comparison"].as_str() {
                            Some("equal") => "eq",
                            Some("notEqual") => "ne",
                            Some("contains") => "contains",
                            Some("exists") => "exists",
                            Some("lessThan") => "lt",
                            Some("greaterThan") => "gt",
                            _ => {
                                out.notes.push(format!("{at}.{key} 无法映射断言条件"));
                                continue;
                            }
                        }
                        .into()
                    }
                }
                _ => {
                    out.notes
                        .push(format!("{at}.{key} 暂不支持此操作，需手动核对"));
                    continue;
                }
            }
            dst.push(step);
            count += 1;
        }
    }
    if count > 0 && out.source != "Postman Collection" {
        out.notes.push(format!(
            "{at} 已识别 {count} 个前后置操作，默认停用，请核对脚本和变量"
        ))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Postman,
    Apifox,
    Quick,
}

fn visit(
    nodes: &V,
    col: &mut Collection,
    parent: &str,
    base: &str,
    source: Source,
    scripts: &mut ImportContext<'_>,
    out: &mut Batch,
) -> Result<()> {
    let apifox = source != Source::Postman;
    let quick = source == Source::Quick;
    for (i, node) in nodes
        .as_array()
        .ok_or_else(|| format!("{base} 需要数组"))?
        .iter()
        .enumerate()
    {
        let i = if base == "item" {
            scripts.offset + i
        } else {
            i
        };
        let at = format!("{base}[{i}]");
        let name = pick(node, &["name", "title"]);
        if source == Source::Apifox {
            ignored(
                node,
                &at,
                &["preProcessors", "postProcessors", "securityScheme"],
                out,
            )
        }
        if !out.include_steps && populated(&node["event"]) && out.notes.len() < 30 {
            out.notes.push(format!("{at}.event 脚本未执行"))
        }
        let kids = if apifox { "items" } else { "item" };
        if node[kids].is_array() && !node["api"].is_object() {
            let module = (base == "apiCollection")
                .then(|| scripts.modules.get(&txt(&node["moduleId"])).copied())
                .flatten();
            let name = if base == "requestCollection"
                && matches!(name.as_str(), "" | "根目录" | "Root")
            {
                "快捷请求".into()
            } else if matches!(name.as_str(), "" | "根目录" | "Root")
                && let Some(label) = module
                    .and_then(|m| m["name"].as_str())
                    .filter(|s| !s.trim().is_empty())
            {
                label.replace('/', "／")
            } else {
                name
            };
            let dir = if parent.is_empty() {
                name
            } else {
                format!("{parent}/{name}")
            };
            let root_dir = dir.clone();
            let mut dir = dir;
            let mut suffix = 2;
            while col.folders.contains_key(&dir) {
                dir = format!("{root_dir} ({suffix})");
                suffix += 1
            }
            if dir != root_dir {
                out.notes.push(format!("{at}.name 同名目录已加序号"))
            }
            let mut hooks = Hooks::default();
            map_steps(node, &at, &mut hooks, scripts, out);
            let vars = if apifox {
                apifox::scope(node, module, &dir, out)
            } else {
                postman_vars(&node["variable"], &dir, out)
            };
            col.folders.insert(
                dir.clone(),
                Scope {
                    hooks,
                    variables: vars,
                    auth: auth(&node["auth"], &at, out),
                },
            );
            visit(
                &node[kids],
                col,
                &dir,
                &format!("{at}.{kids}"),
                source,
                scripts,
                out,
            )?;
            if quick && node["children"].is_array() {
                visit(
                    &node["children"],
                    col,
                    &dir,
                    &format!("{at}.children"),
                    source,
                    scripts,
                    out,
                )?;
            }
            continue;
        }
        let r = if quick && node["method"].is_string() {
            node
        } else if apifox {
            &node["api"]
        } else {
            &node["request"]
        };
        if r.is_null() {
            out.notes.push(format!("{at} 缺少请求，已跳过"));
            continue;
        }
        let name = if name.is_empty() {
            pick(r, &["name", "title"])
        } else {
            name
        };
        let method = txt(&r["method"]);
        let url = &r["url"];
        let mut path = if apifox {
            pick(r, &["path", "url"])
        } else if r.is_string() {
            txt(r)
        } else if url.is_string() {
            txt(url)
        } else {
            txt(&url["raw"])
        };
        if path.is_empty() && (url["host"].is_array() || url["host"].is_string()) {
            let segments = |v: &V, sep: &str| {
                if v.is_array() {
                    list(v)
                        .iter()
                        .map(|s| {
                            if s.is_object() {
                                txt(&s["value"])
                            } else {
                                txt(s)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(sep)
                } else {
                    txt(v)
                }
            };
            let host = segments(&url["host"], ".");
            let suffix = segments(&url["path"], "/");
            let prefix = if url["protocol"].is_string() {
                format!("{}://", txt(&url["protocol"]))
            } else {
                String::new()
            };
            let port = if populated(&url["port"]) {
                format!(":{}", txt(&url["port"]))
            } else {
                String::new()
            };
            path = format!(
                "{prefix}{host}{port}/{}",
                suffix.strip_prefix('/').unwrap_or(&suffix)
            );
        }
        if path.trim().is_empty() {
            out.notes
                .push(format!("{at} 缺少路径，保留为草稿，发送前必须填写地址"));
            path.clear()
        }
        let mut d = Item::new(
            if name.is_empty() {
                path.split('?').next().unwrap_or("导入请求")
            } else {
                &name
            },
            if method.is_empty() { "GET" } else { &method },
            &path,
        );
        if !quick {
            map_steps(node, &at, &mut d.hooks, scripts, out);
        }
        map_steps(r, &at, &mut d.hooks, scripts, out);
        d.folder = parent.into();
        d.source_path = at.clone();
        if !apifox {
            d.postman_id = pick(node, &["id", "_postman_id"]);
            d.postman_order = Some(out.items.len() as u32);
        }
        d.status = if path.is_empty() {
            "draft".into()
        } else {
            txt(&r["status"])
        };
        d.service = col.id.clone();
        d.description = if r["description"].is_object() {
            txt(&r["description"]["content"])
        } else {
            txt(&r["description"])
        };
        d.tags = list(&r["tags"]).iter().map(txt).collect();
        let mut cases = Vec::new();
        let h = &mut d.request;
        h.auth = auth(&r["auth"], &at, out);
        if apifox {
            if let Some(obj) = r.as_object() {
                for (key, val) in obj {
                    if populated(val)
                        && !matches!(
                            key.as_str(),
                            "method"
                                | "name"
                                | "title"
                                | "path"
                                | "url"
                                | "parameters"
                                | "auth"
                                | "requestBody"
                                | "responses"
                                | "responseExamples"
                                | "description"
                                | "tags"
                                | "status"
                                | "operationId"
                                | "cases"
                                | "id"
                                | "moduleId"
                                | "type"
                                | "ordering"
                                | "preProcessors"
                                | "postProcessors"
                                | "preRequestScript"
                                | "postRequestScript"
                                | "mockScript"
                                | "mocks"
                                | "codeSamples"
                                | "securityScheme"
                                | "customApiFields"
                                | "oasExtensions"
                        )
                    {
                        out.notes.push(format!("{at}.api.{key} 未自动映射"))
                    }
                }
            }
            let p = &r["parameters"];
            h.headers = fields(&p["header"]);
            h.query = fields(&p["query"]);
            h.cookies = fields(&p["cookie"]);
            path_fields(h, &p["path"]);
            if p.is_array() {
                for f in list(p) {
                    if let Some(field) = fields(&json!([f])).pop() {
                        put(h, &txt(&f["in"]), field);
                    }
                }
            }
            let body = &r["requestBody"];
            api_body(h, body, &V::Null, &at, out);
            d.request_schema = body["jsonSchema"].clone();
            d.examples=list(&body["examples"]).iter().map(|v|json!({"name":v["name"],"mediaType":v["mediaType"],"body":example_value(&v["value"])})).collect();
            if let Some(symbol) = r["operationId"].as_str().filter(|s| !s.is_empty()) {
                d.tags.push(symbol.into())
            }
            ignored(
                r,
                &format!("{at}.api"),
                &[
                    "preProcessors",
                    "postProcessors",
                    "preRequestScript",
                    "postRequestScript",
                    "mockScript",
                    "mocks",
                    "codeSamples",
                    "securityScheme",
                    "customApiFields",
                    "oasExtensions",
                ],
                out,
            );
            for response in list(&r["responses"]) {
                let mut spec = response.clone();
                if let Some(obj) = spec.as_object_mut()
                    && let Some(code) = obj.remove("code")
                {
                    obj.insert("status".into(), code);
                }
                d.responses.push(spec);
            }
            for (idx, ex) in list(&r["responseExamples"]).iter().enumerate() {
                let example = json!({"name":ex["name"],"body":example_value(&ex["data"])});
                if let Some(resp) = d
                    .responses
                    .iter_mut()
                    .find(|s| s.is_object() && txt(&s["id"]) == txt(&ex["responseId"]))
                {
                    if !resp["examples"].is_array() {
                        resp["examples"] = json!([])
                    }
                    resp["examples"].as_array_mut().unwrap().push(example);
                } else {
                    d.responses.push(json!({"examples":[example]}));
                    out.notes.push(format!(
                        "{at}.api.responseExamples[{idx}] 未找到状态关联，单独保留示例"
                    ));
                }
            }
            for (idx, c) in list(&r["cases"]).iter().enumerate() {
                let at = format!("{at}.api.cases[{idx}]");
                let mut case = d.as_case(true);
                map_steps(c, &at, &mut case.hooks, scripts, out);
                let name = txt(&c["name"]);
                if !name.is_empty() {
                    case.name = name
                }
                case.source_path = at.clone();
                let req = &mut case.request;
                if let Some(p) = c["path"].as_str().filter(|s| !s.is_empty()) {
                    // Apifox 有时只在用例里重复接口地址的路径部分。
                    let absolute =
                        req.path.starts_with("https://") || req.path.starts_with("http://");
                    if !(absolute && p.starts_with('/') && req.path.ends_with(p)) {
                        req.path = p.into()
                    }
                }
                let cp = &c["parameters"];
                if cp["header"].is_array() {
                    req.headers = fields(&cp["header"])
                }
                if cp["path"].is_array() {
                    path_fields(req, &cp["path"])
                }
                if cp["query"].is_array() {
                    req.query = fields(&cp["query"])
                }
                if cp["cookie"].is_array() {
                    req.cookies = fields(&cp["cookie"])
                }
                if c["auth"]["type"].is_string() {
                    req.auth = auth(&c["auth"], &at, out)
                }
                if c["requestBody"].is_object() {
                    api_body(req, &c["requestBody"], &body["type"], &at, out)
                } else if !req
                    .headers
                    .iter()
                    .any(|h| h.name.eq_ignore_ascii_case("content-type"))
                    && let Some(h) = d
                        .request
                        .headers
                        .iter()
                        .find(|h| h.name.eq_ignore_ascii_case("content-type"))
                {
                    req.headers.push(h.clone())
                }
                ignored(
                    c,
                    &at,
                    &[
                        "preProcessors",
                        "postProcessors",
                        "requestResult",
                        "apiTestDataList",
                        "securityScheme",
                    ],
                    out,
                );
                cases.push(case);
            }
        } else {
            ignored(
                r,
                &format!("{at}.request"),
                &["proxy", "certificate", "event", "protocolProfileBehavior"],
                out,
            );
            h.headers = fields(&r["header"]);
            path_fields(h, &url["variable"]);
            if url["query"].is_array() {
                h.query = fields(&url["query"]);
                if !h.query.is_empty() {
                    h.path = h.path.split('?').next().unwrap_or("").to_owned()
                }
            }
            let b = &r["body"];
            if b["disabled"] == true {
                out.notes
                    .push(format!("{at}.request.body 已停用，未导入正文"));
            } else {
                match b["mode"].as_str().unwrap_or("") {
                    "graphql" => {
                        let gql = &b["graphql"];
                        let mut doc = json!({"query":txt(&gql["query"])});
                        if populated(&gql["operationName"]) {
                            doc["operationName"] = gql["operationName"].clone();
                        }
                        let vars = &gql["variables"];
                        if populated(vars) {
                            if let Some(raw) = vars.as_str() {
                                if let Ok(val) = serde_json::from_str::<V>(raw) {
                                    doc["variables"] = val;
                                } else if raw.contains("{{") {
                                    let mut body = doc.to_string();
                                    body.pop();
                                    h.body = format!(r#"{body},"variables":{raw}}}"#);
                                } else if !raw.trim().is_empty() {
                                    out.notes.push(format!(
                                        "{at}.request.body.graphql.variables 无效 JSON，请检查变量"
                                    ));
                                    h.mode = "unsupported".into();
                                }
                            } else {
                                doc["variables"] = vars.clone();
                            }
                        }
                        if h.mode != "unsupported" {
                            h.mode = "json".into();
                        }
                        if h.body.is_empty() {
                            h.body = doc.to_string();
                        }
                    }
                    "raw" => {
                        h.body = txt(&b["raw"]);
                        h.mode = pick(&b["options"]["raw"], &["language"]);
                        if !matches!(h.mode.as_str(), "json" | "xml" | "text") {
                            h.mode = "raw".into()
                        }
                    }
                    "file" => {
                        h.mode = "file".into();
                        out.notes
                            .push(format!("{at}.request.body.file 文件需重新选择"))
                    }
                    "urlencoded" => {
                        h.mode = "form".into();
                        h.parts = fields(&b["urlencoded"])
                    }
                    "formdata" => {
                        h.mode = "multipart".into();
                        h.parts = fields(&b["formdata"]);
                        for f in &mut h.parts {
                            if f.kind == "file" {
                                f.value.clear();
                                out.notes
                                    .push(format!("{at}.request.body.formdata 文件需重新选择"))
                            }
                        }
                    }
                    "" => {}
                    other => {
                        out.notes.push(format!(
                            "{at}.request.body.mode 未支持 {other}，请重新设置正文"
                        ));
                        h.mode = "unsupported".into()
                    }
                }
            }
            for ex in list(&node["response"]) {
                d.responses.push(json!({"status":ex["code"],"name":ex["name"],"mediaType":ex["_postman_previewlanguage"],"example":ex["body"]}))
            }
        }
        out.items.push(d);
        out.items.extend(cases);
    }
    Ok(())
}
fn put(h: &mut Http, place: &str, f: Field) {
    match place {
        "path" => {
            if !f.kind.is_empty() {
                h.param_types.insert(f.name.clone(), f.kind);
            } else {
                h.param_types.remove(&f.name);
            }
            h.params.insert(f.name, f.value);
        }
        "header" => h.headers.push(f),
        "cookie" => h.cookies.push(f),
        "formData" => {
            if f.kind == "file" {
                h.mode = "multipart".into();
            } else if h.mode != "multipart" {
                h.mode = "form".into();
            }
            h.parts.push(f)
        }
        "body" => {
            h.body = f.value;
            h.mode = "json".into()
        }
        _ => h.query.push(f),
    }
}
fn deref<'a>(root: &'a V, mut v: &'a V, path: &str, out: &mut Batch) -> Result<&'a V> {
    for _ in 0..32 {
        let Some(r) = v["$ref"].as_str() else {
            return Ok(v);
        };
        if !r.starts_with("#/") {
            out.notes.push(format!("{path} 外部引用未加载"));
            return Ok(&V::Null);
        }
        v = root
            .pointer(&r[1..])
            .ok_or_else(|| format!("{path} 未找到引用 {r}"))?;
    }
    Err(format!("{path} 引用循环或过深"))
}
fn openapi(root: &V, col: &mut Collection, out: &mut Batch) -> Result<()> {
    let swagger = root["swagger"] == "2.0";
    col.name = txt(&root["info"]["title"]);
    col.base_url = if swagger && root["host"].is_string() {
        format!(
            "{}://{}{}",
            root["schemes"][0].as_str().unwrap_or("https"),
            txt(&root["host"]),
            txt(&root["basePath"])
        )
    } else {
        txt(&root["servers"][0]["url"])
    };
    for (path, entry) in root["paths"].as_object().ok_or("缺少 paths")? {
        let loc = format!("paths.{path}");
        let item = deref(root, entry, &loc, out)?;
        let Some(obj) = item.as_object() else {
            continue;
        };
        for (m, op) in obj {
            if !matches!(
                m.as_str(),
                "get" | "post" | "put" | "delete" | "options" | "head" | "trace" | "patch"
            ) {
                continue;
            }
            let at = format!("{loc}.{m}");
            let name = pick(op, &["summary", "operationId"]);
            let mut d = Item::new(if name.is_empty() { path } else { &name }, m, path);
            d.service = col.id.clone();
            d.source_path = at.clone();
            d.folder = txt(&op["tags"][0]);
            d.tags = list(&op["tags"]).iter().map(txt).collect();
            d.description = txt(&op["description"]);
            if let Some(folder) = op["x-apifox-folder"].as_str() {
                d.folder = folder.into()
            }
            if let Some(symbol) = op["operationId"].as_str()
                && !d.tags.iter().any(|k| k == symbol)
            {
                d.tags.push(symbol.into())
            }
            if op["deprecated"] == true {
                d.status = "deprecated".into()
            }
            if op.get("security").is_some() || root.get("security").is_some() {
                out.notes.push(format!("{at}.security 请核对认证"))
            }
            for k in ["servers", "callbacks"] {
                if op.get(k).is_some() {
                    out.notes.push(format!("{at}.{k} 未自动映射"))
                }
            }
            for p in list(&item["parameters"])
                .iter()
                .chain(list(&op["parameters"]))
            {
                let p = deref(root, p, &at, out)?;
                if p.is_null() {
                    continue;
                }
                let schema = deref(root, &p["schema"], &at, out)?;
                let mut value = pick(p, &["example", "default"]);
                if value.is_empty() {
                    value = pick(schema, &["example", "default"])
                }
                let mut f = Field::new(txt(&p["name"]), value);
                f.kind = field_kind(if swagger { p } else { schema });
                if f.kind == "file" {
                    f.value.clear();
                    out.notes.push(format!("{at}.{} 文件需重新选择", f.name));
                }
                f.enabled = p["required"] == true || !f.value.is_empty();
                f.required = p["required"] == true;
                put(&mut d.request, &txt(&p["in"]), f)
            }
            let body = deref(root, &op["requestBody"], &at, out)?;
            if let Some(content) = body["content"].as_object()
                && let Some((mime, def)) = content.iter().next()
            {
                d.request.headers.push(Field::new("Content-Type", mime));
                let schema = deref(root, &def["schema"], &at, out)?;
                d.request_schema = schema.clone();
                d.request.body = pick(def, &["example"]);
                if d.request.body.is_empty() {
                    d.request.body = pick(schema, &["example", "default"])
                }
                let h = &mut d.request;
                if matches!(
                    mime.as_str(),
                    "multipart/form-data" | "application/x-www-form-urlencoded"
                ) && let Some(props) = schema["properties"].as_object()
                {
                    h.mode = if mime == "multipart/form-data" {
                        "multipart"
                    } else {
                        "form"
                    }
                    .into();
                    let example = def.get("example").unwrap_or(&schema["example"]);
                    h.body.clear();
                    for (key, property) in props {
                        let spec = deref(root, property, &at, out)?;
                        let mut f = Field::new(key, txt(&example[key]));
                        if f.value.is_empty() {
                            f.value = pick(spec, &["example", "default"]);
                        }
                        f.kind = field_kind(spec);
                        f.required = list(&schema["required"])
                            .iter()
                            .any(|v| v.as_str() == Some(key));
                        if f.kind == "file" {
                            f.value.clear();
                            out.notes
                                .push(format!("{at}.requestBody.{key} 文件需重新选择"));
                        }
                        f.enabled = f.required || !f.value.is_empty();
                        h.parts.push(f)
                    }
                } else if field_kind(schema) == "file" || mime == "application/octet-stream" {
                    h.mode = "file".into();
                    h.body.clear();
                    out.notes.push(format!("{at}.requestBody 文件需重新选择"));
                } else {
                    h.mode = if mime.contains("json") { "json" } else { "raw" }.into();
                }
                if content.len() > 1 {
                    out.notes
                        .push(format!("{at}.requestBody.content 采用 {mime}"))
                }
            }
            if let Some(map) = op["responses"].as_object() {
                for (code, v) in map {
                    let resp = deref(root, v, &at, out)?;
                    d.responses.push(json!({"status":code,"description":resp["description"],"content":resp["content"],"examples":resp["examples"]}))
                }
            }
            out.items.push(d)
        }
    }
    Ok(())
}
pub fn parse(text: &str) -> Result<Batch> {
    parse_with_steps(text, false)
}
pub fn parse_with_steps(text: &str, include_steps: bool) -> Result<Batch> {
    parse_enabled(text, include_steps, true)
}
pub fn parse_enabled(
    text: &str,
    include_steps: bool,
    formats: impl Into<ImportFormats>,
) -> Result<Batch> {
    let formats = formats.into();
    if text.len() > 32 * 1024 * 1024 {
        return Err("导入上限 32 MiB".into());
    }
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let (v, large_items) = if text.starts_with('{') {
        postman_json(text)?
    } else {
        (
            serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?,
            None,
        )
    };
    // Postman API 的集合外层还有一层 collection。借用原树，避免复制整个文件。
    let v = if v["collection"]["item"].is_array() {
        &v["collection"]
    } else {
        &v
    };
    let apifox = apifox::matches(v);
    if apifox && !formats.apifox {
        return Err("当前导入选项不支持 Apifox 格式".into());
    }
    if !apifox && !formats.postman && (v.get("item").is_some() || v["values"].is_array()) {
        return Err("当前导入选项不支持 Postman 格式".into());
    }
    if v["info"]["schema"]
        .as_str()
        .is_some_and(|s| s.contains("/v3."))
        || v["collection"]["schema"]
            .as_str()
            .is_some_and(|s| s.contains("3.0"))
    {
        return Err("Postman 3.0 请直接选择集合目录，单文件 JSON 支持 2.0 / 2.1".into());
    }
    if v.get("item").is_some() && !v["item"].is_array() && !apifox {
        return Err("Postman Collection 的 item 必须为数组".into());
    }
    let mut out = Batch {
        include_steps,
        ..Default::default()
    };
    if !apifox && v["values"].is_array() && v.get("item").is_none() {
        out.source = "Postman Environment".into();
        let vars = postman_vars(&v["values"], "", &mut out);
        out.environments
            .insert(v["name"].as_str().unwrap_or("导入环境").to_owned(), vars);
        return Ok(out);
    }
    let mut col = Collection::new("");
    if apifox || v.get("item").is_some() {
        out.source = if apifox {
            "Apifox"
        } else {
            "Postman Collection"
        }
        .into();
        col.postman = !apifox;
        col.name = pick(&v["info"], &["name", "title"]);
        if col.name.is_empty() {
            col.name = txt(&v["name"])
        }
        let mut scripts = ImportContext {
            offset: 0,
            modules: BTreeMap::new(),
            sources: BTreeMap::new(),
            expanded: 0,
        };
        if apifox {
            apifox::settings(v, &mut scripts, &mut out);
        }
        map_steps(v, "$", &mut col.hooks, &mut scripts, &mut out);
        col.variables = if apifox {
            apifox::scope(v, None, "", &mut out)
        } else {
            postman_vars(&v["variable"], "", &mut out)
        };
        col.auth = auth(&v["auth"], "$", &mut out);
        for k in [
            "commonScripts",
            "customFunctions",
            "databaseConnections",
            "apiTestCaseCollection",
            "securitySchemeCollection",
            "schemaCollection",
            "commonParameters",
            "event",
            "cookie",
            "protocolProfileBehavior",
            "environments",
            "schemas",
        ] {
            if k == "commonScripts" && include_steps && !scripts.sources.is_empty() {
                out.notes
                    .push("公共脚本按引用复制为停用的脚本步骤，未引用的脚本不导入".into());
                continue;
            }
            if k == "event" && include_steps {
                continue;
            }
            if k == "environments" && include_steps && apifox && v[k].is_array() {
                apifox::environments(&v[k], &mut out);
                continue;
            }
            if populated(&v[k]) {
                out.notes.push(format!("$.{k} 未导入"))
            }
        }
        if apifox {
            apifox::project(v, &mut col, &mut scripts, &mut out)?;
        } else if let Some(raw) = large_items {
            let mut de = serde_json::Deserializer::from_str(raw);
            serde::de::Deserializer::deserialize_seq(
                &mut de,
                PostmanItems(&mut col, &mut scripts, &mut out),
            )
            .map_err(|e| e.to_string())?;
        } else {
            visit(
                &v["item"],
                &mut col,
                "",
                "item",
                Source::Postman,
                &mut scripts,
                &mut out,
            )?;
        }
        if !out.postman_events.is_empty() {
            out.notes.insert(
                0,
                format!(
                    "原集合中启用的脚本 {} 个，默认停用，请核对来源",
                    out.postman_events.len()
                ),
            );
        }
    } else if matches!(v["openapi"].as_str(),Some(s) if s.starts_with("3.0")||s.starts_with("3.1"))
        || v["swagger"] == "2.0"
    {
        out.source = if v["swagger"] == "2.0" {
            "Swagger"
        } else {
            "OpenAPI"
        }
        .into();
        openapi(v, &mut col, &mut out)?;
    } else {
        return Err(
            "支持 Postman Collection 2.x、环境、Apifox、Swagger 2、OpenAPI 3 和 cURL".into(),
        );
    }
    if col.name.is_empty() {
        col.name = out.source.clone()
    }
    if out.items.is_empty() && out.notes.iter().any(|v| v.contains("跳过")) {
        return Err(out.notes.join("\n"));
    }
    out.collection = Some(col);
    Ok(out)
}

// 大集合只借用顶层数组的原文，解析完一项即释放中间 JSON 树。
fn postman_json(text: &str) -> Result<(V, Option<&str>)> {
    use serde_json::value::RawValue;
    if text.len() >= 512 * 1024 {
        let mut root: BTreeMap<String, &RawValue> =
            serde_json::from_str(text).map_err(|e| e.to_string())?;
        if let Some(wrapper) = root.get("collection")
            && wrapper.get().starts_with('{')
        {
            let nested: BTreeMap<String, &RawValue> =
                serde_json::from_str(wrapper.get()).map_err(|e| e.to_string())?;
            if nested.contains_key("item") {
                root = nested
            }
        }
        if !root.contains_key("apiCollection")
            && !root.contains_key("apifoxProject")
            && let Some(items) = root.remove("item").filter(|raw| raw.get().starts_with('['))
        {
            let mut header = json!({"item":[]});
            for (key, raw) in root {
                header[key] = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
            }
            return Ok((header, Some(items.get())));
        }
    }
    Ok((serde_json::from_str(text).map_err(|e| e.to_string())?, None))
}

struct PostmanItems<'a, 'b>(&'a mut Collection, &'a mut ImportContext<'b>, &'a mut Batch);
impl<'de> serde::de::Visitor<'de> for PostmanItems<'_, '_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Postman 请求数组")
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(
        self,
        mut seq: A,
    ) -> std::result::Result<(), A::Error> {
        let mut row = V::Array(Vec::with_capacity(1));
        while let Some(entry) = seq.next_element::<V>()? {
            row.as_array_mut().unwrap().push(entry);
            visit(&row, self.0, "", "item", Source::Postman, self.1, self.2)
                .map_err(serde::de::Error::custom)?;
            row.as_array_mut().unwrap().clear();
            self.1.offset += 1;
        }
        Ok(())
    }
}
