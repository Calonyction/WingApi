//! 工作区的可移植数据，不包含窗口或运行时对象。
#[path = "docs.rs"]
pub mod api_docs;
#[path = "jsonc.rs"]
pub mod jsonc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
pub type Vars = BTreeMap<String, String>;
pub type Result<T> = std::result::Result<T, String>;
pub fn id(kind: &str) -> String {
    format!("{}_{}", kind, uuid::Uuid::new_v4().simple())
}
fn yes() -> bool {
    true
}
fn get() -> String {
    "GET".into()
}
fn http() -> String {
    "http".into()
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Auth {
    pub kind: String,
    pub name: String,
    pub value: String,
    pub location: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Field {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub required: bool,
    #[serde(default, rename = "type")]
    pub kind: String,
}
impl Field {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: key.into(),
            value: value.into(),
            enabled: true,
            required: false,
            kind: String::new(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Http {
    #[serde(default = "get")]
    pub method: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub query: Vec<Field>,
    #[serde(default)]
    pub headers: Vec<Field>,
    #[serde(default)]
    pub cookies: Vec<Field>,
    #[serde(default)]
    pub params: Vars,
    #[serde(default, skip_serializing_if = "Vars::is_empty")]
    pub param_types: Vars,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub parts: Vec<Field>,
    #[serde(default)]
    pub auth: Auth,
    /// 0 表示不限制整个请求的等待时间。
    #[serde(default)]
    pub timeout_ms: u64,
    #[serde(default)]
    pub follow: bool,
}
impl Default for Http {
    fn default() -> Self {
        Self {
            method: get(),
            path: String::new(),
            query: vec![],
            headers: vec![],
            cookies: vec![],
            params: Vars::new(),
            param_types: Vars::new(),
            body: String::new(),
            mode: String::new(),
            parts: vec![],
            auth: Auth::default(),
            timeout_ms: 0,
            follow: false,
        }
    }
}
/// 前后置步骤按数组顺序执行，未配置的旧请求保持原格式。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Hooks {
    pub before: Vec<Step>,
    pub after: Vec<Step>,
}
impl Hooks {
    pub fn is_empty(&self) -> bool {
        self.before.is_empty() && self.after.is_empty()
    }
    pub fn check_values(&self) -> Result<()> {
        let reference = |value: &str| {
            value
                .trim()
                .strip_prefix("{{")
                .and_then(|v| v.strip_suffix("}}"))
                .is_some_and(|v| !v.trim().is_empty() && !v.contains(['{', '}']))
        };
        for step in self.before.iter().chain(&self.after) {
            if !step.key.trim().is_empty() && !reference(&step.key) {
                return Err(
                    "签名密钥请填写变量引用，例如 {{signKey}}，实际值填在环境的本地值".into(),
                );
            }
            if matches!(step.kind.as_str(), "set" | "header" | "query")
                && secret(&step.name)
                && !step.value.trim().is_empty()
                && !reference(
                    step.value
                        .strip_prefix("Bearer ")
                        .or_else(|| step.value.strip_prefix("Basic "))
                        .unwrap_or(&step.value),
                )
            {
                return Err("敏感值请使用变量引用，例如 {{token}}".into());
            }
        }
        Ok(())
    }
    pub fn active(&self) -> bool {
        self.before.iter().chain(&self.after).any(|s| s.enabled)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    pub kind: String,
    pub enabled: bool,
    pub name: String,
    pub scope: String,
    pub target: String,
    pub value: String,
    pub op: String,
    pub key: String,
    pub format: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub timing: String,
}
impl Default for Step {
    fn default() -> Self {
        Self {
            id: id("step"),
            kind: "set".into(),
            enabled: true,
            name: String::new(),
            scope: "temp".into(),
            target: String::new(),
            value: String::new(),
            op: String::new(),
            key: String::new(),
            format: String::new(),
            timing: String::new(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    #[serde(default, skip_serializing_if = "Hooks::is_empty")]
    pub hooks: Hooks,
    pub kind: String,
    pub format: u32,
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub service: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "http")]
    pub protocol: String,
    #[serde(default)]
    pub request: Http,
    #[serde(default)]
    pub operation_ref: String,
    #[serde(default)]
    pub snapshot: bool,
    #[serde(default)]
    pub query: Vec<Field>,
    #[serde(default)]
    pub assert: Vec<Value>,
    #[serde(default)]
    pub responses: Vec<Value>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub request_schema: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<Value>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub postman_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub postman_order: Option<u32>,
    #[serde(default)]
    pub deleted: bool,
}
impl Item {
    pub fn new(name: &str, method: &str, path: &str) -> Self {
        Self {
            hooks: Hooks::default(),
            kind: "Operation".into(),
            format: 1,
            id: id("op"),
            name: name.into(),
            service: String::new(),
            folder: String::new(),
            description: String::new(),
            owner: String::new(),
            status: String::new(),
            tags: vec![],
            protocol: http(),
            request: Http {
                path: path.into(),
                method: method.to_uppercase(),
                ..Http::default()
            },
            operation_ref: String::new(),
            snapshot: false,
            query: vec![],
            assert: vec![],
            responses: vec![],
            request_schema: Value::Null,
            examples: vec![],
            source_path: String::new(),
            postman_id: String::new(),
            postman_order: None,
            deleted: false,
        }
    }
    pub fn search_text(&self) -> String {
        self.search_fields(&self.description)
    }
    // 大目录逐条匹配时，避免把长描述与其他字段拼接后再整体转换大小写。
    pub fn matches_words(&self, words: &[&str]) -> bool {
        let fields = self.search_fields("");
        let mut lower = None;
        words.iter().all(|word| {
            fields.contains(word)
                || lower
                    .get_or_insert_with(|| {
                        if self.description.is_ascii() {
                            self.description.to_ascii_lowercase()
                        } else {
                            self.description.to_lowercase()
                        }
                    })
                    .contains(*word)
        })
    }
    fn search_fields(&self, description: &str) -> String {
        format!(
            "{} {} {} {} {} {} {} {} {} {}",
            self.name,
            self.request.method,
            self.request.path,
            self.folder,
            self.service,
            self.tags.join(" "),
            description,
            self.owner,
            self.status,
            self.id
        )
        .to_lowercase()
    }
    pub fn search_query(search: &str) -> String {
        url::Url::parse(search).map_or_else(|_| search.to_lowercase(), |u| u.path().to_lowercase())
    }
    pub fn matches(&self, search: &str) -> bool {
        let text = self.search_text();
        Self::search_query(search)
            .split_whitespace()
            .all(|word| text.contains(word))
    }
    pub fn as_case(&self, snapshot: bool) -> Self {
        let mut d = self.clone();
        d.kind = "Case".into();
        d.id = id("case");
        d.operation_ref = if self.kind == "Operation" {
            self.id.clone()
        } else {
            self.operation_ref.clone()
        };
        d.snapshot = snapshot;
        d.name.push_str(" · 用例");
        d.responses.clear();
        d.examples.clear();
        d.request_schema = Value::Null;
        d.source_path.clear();
        if !snapshot {
            d.query = self.request.query.clone();
            d.request = Http::default();
        }
        d
    }
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Scope {
    #[serde(default, skip_serializing_if = "Hooks::is_empty")]
    pub hooks: Hooks,
    pub auth: Auth,
    pub variables: Vars,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub postman: bool,
    #[serde(default, skip_serializing_if = "Hooks::is_empty")]
    pub hooks: Hooks,
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "http")]
    pub protocol: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub variables: Vars,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default)]
    pub folders: BTreeMap<String, Scope>,
}
impl Collection {
    pub fn new(name: &str) -> Self {
        Self {
            hooks: Hooks::default(),
            postman: false,
            id: id("col"),
            name: name.into(),
            protocol: http(),
            base_url: String::new(),
            variables: Vars::new(),
            auth: Auth::default(),
            folders: BTreeMap::new(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    #[serde(default, skip_serializing_if = "Hooks::is_empty")]
    pub hooks: Hooks,
    pub kind: String,
    pub format: u32,
    pub id: String,
    pub name: String,
    pub min_writer: String,
    pub services: Vec<Collection>,
    #[serde(default)]
    pub variables: Vars,
    #[serde(default)]
    pub environments: BTreeMap<String, Vars>,
}
impl Manifest {
    pub fn new(name: &str) -> Self {
        Self {
            hooks: Hooks::default(),
            kind: "Project".into(),
            format: 1,
            id: id("project"),
            name: name.into(),
            min_writer: "0.1.0".into(),
            services: vec![],
            variables: Vars::new(),
            environments: BTreeMap::new(),
        }
    }
    pub fn collection(&self, key: &str) -> Option<&Collection> {
        self.services.iter().find(|c| c.id == key || c.name == key)
    }
}
pub fn secret(name: &str) -> bool {
    // 常见字段直接在栈上归一化，长字段仍检查完整名称。
    let mut buf = [0; 64];
    let long;
    let k = if name.len() <= buf.len() {
        let mut n = 0;
        for b in name.bytes().filter(|b| !matches!(b, b'_' | b'-' | b' ')) {
            buf[n] = b.to_ascii_lowercase();
            n += 1;
        }
        std::str::from_utf8(&buf[..n]).expect("仅变换 ASCII 字节")
    } else {
        long = name.to_ascii_lowercase().replace(['_', '-', ' '], "");
        long.as_str()
    };
    [
        "authorization",
        "cookie",
        "token",
        "secret",
        "password",
        "apikey",
        "accesskey",
        "signature",
        "credential",
        "sessionid",
        "privatekey",
        "merchantkey",
        "aeskey",
        "signkey",
        "encryptionkey",
        "clientkey",
        "passwd",
    ]
    .iter()
    .any(|s| k.contains(s))
        || matches!(k, "key" | "auth" | "pwd" | "session" | "sig")
}
pub fn placeholder(name: &str) -> String {
    format!(
        "{{{{{}}}}}",
        name.chars()
            .map(|c| if c.is_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            })
            .collect::<String>()
    )
}
fn mask(name: &str, v: &mut String) {
    let val = v.trim();
    if val.is_empty()
        || val
            .strip_prefix("{{")
            .and_then(|s| s.strip_suffix("}}"))
            .is_some_and(|s| !s.contains(['{', '}']))
    {
        return;
    }
    *v = placeholder(name)
}
pub fn clean_auth(a: &mut Auth) {
    if !a.value.is_empty() {
        mask("AUTH_VALUE", &mut a.value)
    }
}
pub fn clean_vars(v: &mut Vars) {
    for (key, val) in v {
        if secret(key) {
            // 只保留明确的模式枚举，密钥和签名本身仍须隐藏。
            let name = key.to_ascii_lowercase().replace(['_', '-', ' '], "");
            if (name.ends_with("aeskeymode") && matches!(val.as_str(), "utf8" | "hex" | "base64"))
                || (name.ends_with("signaturetargetmode")
                    && matches!(val.as_str(), "plaintext" | "ciphertext"))
            {
                continue;
            }
            mask(key, val)
        }
    }
}
pub fn clean_json(v: &mut Value) {
    match v {
        Value::Array(a) => {
            for v in a {
                clean_json(v)
            }
        }
        Value::Object(m) => {
            for (k, v) in m {
                if secret(k) {
                    let mut t = v.as_str().unwrap_or("x").to_string();
                    mask(k, &mut t);
                    *v = Value::String(t)
                } else {
                    clean_json(v)
                }
            }
        }
        _ => {}
    }
}
impl Http {
    pub fn strip_json_comments(&mut self) -> Result<()> {
        if self.mode == "json"
            && let std::borrow::Cow::Owned(body) = jsonc::strip(&self.body)?
        {
            self.body = body;
        }
        Ok(())
    }
    pub fn has_files(&self) -> bool {
        self.mode == "file" || self.parts.iter().any(|p| p.enabled && p.kind == "file")
    }
    pub fn sanitized(&self) -> Self {
        let mut d = self.clone();
        for h in d.headers.iter_mut().chain(&mut d.query).chain(&mut d.parts) {
            if secret(&h.name) {
                mask(&h.name, &mut h.value)
            }
            if h.kind == "file" {
                h.value.clear()
            } else if matches!(h.kind.as_str(), "object" | "array")
                && let Ok(mut data) = serde_json::from_str::<Value>(&h.value)
            {
                let original = data.clone();
                clean_json(&mut data);
                if data != original {
                    h.value = data.to_string();
                }
            }
        }
        for h in &mut d.cookies {
            mask(&h.name, &mut h.value)
        }
        clean_auth(&mut d.auth);
        clean_vars(&mut d.params);
        if let Some((base, q)) = d.path.split_once('?') {
            let args = q
                .split('&')
                .map(|part| {
                    let (k, v) = part.split_once('=').unwrap_or((part, ""));
                    if secret(
                        &url::form_urlencoded::parse(k.as_bytes())
                            .next()
                            .map(|x| x.0)
                            .unwrap_or_default(),
                    ) {
                        let mut val = v.to_owned();
                        mask(k, &mut val);
                        format!("{k}={val}")
                    } else {
                        part.into()
                    }
                })
                .collect::<Vec<String>>();
            d.path = format!("{base}?{}", args.join("&"))
        }
        if let Some((scheme, rest)) = d.path.split_once("://")
            && let Some((_, suffix)) = rest
                .split(['/', '?', '#'])
                .next()
                .and_then(|authority| authority.rsplit_once('@'))
        {
            d.path = format!(
                "{scheme}://{suffix}{}",
                &rest[rest.split(['/', '?', '#']).next().unwrap().len()..]
            );
        }
        if d.mode == "file" {
            d.body.clear()
        } else if d.mode == "json"
            && (d.body.contains("//") || d.body.contains("/*") || d.body.contains("{{"))
        {
            d.body = jsonc::redact(&d.body);
        } else if let Ok(mut json) = serde_json::from_str::<Value>(&d.body) {
            let original = json.clone();
            clean_json(&mut json);
            if json != original {
                d.body = json.to_string()
            }
        } else if d.mode == "form"
            || d.headers
                .iter()
                .any(|v| v.value.starts_with("application/x-www-form-urlencoded"))
        {
            d.body = d
                .body
                .split('&')
                .map(|p| match p.split_once('=') {
                    Some((k, _)) if secret(k) => format!("{k}={}", placeholder(k)),
                    _ => p.into(),
                })
                .collect::<Vec<_>>()
                .join("&")
        }
        d
    }
}
