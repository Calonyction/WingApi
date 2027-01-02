//! 桌面、CLI 和 MCP 共用静态 Mock。响应跟随接口保存，不执行脚本或解析环境密钥。
mod generate;
pub use generate::generate;
use crate::api::{Item, Response, Result, clean_json};
use serde::Deserialize;
use serde_json::{Value, json};
pub use wingapi_http::mock::{Router, Server};

fn ok_status() -> u16 {
    200
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Route {
    pub method: String,
    pub path: String,
    #[serde(default = "ok_status")]
    pub status: u16,
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(default)]
    pub media_type: String,
    pub body: Value,
}

pub fn request_path(raw: &str) -> &str {
    let path = raw.trim().split(['?', '#']).next().unwrap_or("");
    if let Some(rest) = path.strip_prefix("{{")
        && let Some((_, tail)) = rest.split_once("}}")
    {
        return if tail.is_empty() { "/" } else { tail };
    }
    if let Some((scheme, rest)) = path.split_once("://")
        && (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
    {
        return rest.find('/').map_or("/", |i| &rest[i..]);
    }
    path
}

impl Route {
    pub fn new(item: &Item, status: u16, body: Value) -> Self {
        Self {
            method: item.request.method.to_ascii_uppercase(),
            path: request_path(&item.request.path).to_owned(),
            status,
            delay_ms: 0,
            media_type: String::new(),
            body,
        }
    }
    pub fn capture(item: &Item, response: &Response) -> Result<Self> {
        if response.binary || response.truncated {
            return Err("只支持完整的文本响应".into());
        }
        let mut route = Self::new(item, response.status, Value::Null);
        if let Ok(mut body) = serde_json::from_str(&response.body) {
            clean_json(&mut body);
            route.media_type = "application/json".into();
            route.body = body;
        } else {
            route.media_type = "text/plain".into();
            route.body = Value::String(response.body.clone());
        }
        Ok(route)
    }
    pub fn is_json(&self) -> bool {
        !self.body.is_string() || matches!(self.media_type.as_str(), "application/json" | "json")
    }
    pub fn text(&self) -> String {
        if self.is_json() {
            self.body.to_string()
        } else {
            self.body.as_str().unwrap().to_owned()
        }
    }
    fn media(&self) -> Result<&'static str> {
        Ok(match self.media_type.as_str() {
            "" if self.body.is_string() => "text/plain; charset=utf-8",
            "" | "json" | "application/json" => "application/json; charset=utf-8",
            "text/plain" | "text" if self.body.is_string() => "text/plain; charset=utf-8",
            _ => return Err("Mock 仅支持 JSON 或纯文本".into()),
        })
    }
    pub fn encode(self) -> Result<EncodedRoute> {
        Ok(EncodedRoute {
            media: self.media()?,
            body: self.text().into(),
            method: self.method,
            path: self.path,
            status: self.status,
            delay_ms: self.delay_ms,
        })
    }
    pub fn add(&self, table: &mut Router) -> Result<()> {
        table.insert(
            &self.method,
            &self.path,
            self.status,
            self.media()?,
            self.delay_ms,
            self.text().into_bytes(),
        )
    }
    pub fn info(&self) -> Value {
        json!({"method":self.method,"path":self.path,"status":self.status,"delayMs":self.delay_ms})
    }
    pub fn save(&self, item: &mut Item) -> Result<()> {
        self.add(&mut Router::default())?;
        let mut body = self.body.clone();
        clean_json(&mut body);
        let response = json!({"mock":true,"mediaType": if self.is_json() { "application/json" } else { "text/plain" },
                              "status":self.status,"delayMs":self.delay_ms,"body":body});
        if let Some(old) = item.responses.iter_mut().find(|r| r["mock"] == true) {
            *old = response;
        } else {
            item.responses.push(response);
        }
        Ok(())
    }
    pub fn saved(item: &Item) -> Result<Option<Self>> {
        let Some(r) = item.responses.iter().find(|r| r["mock"] == true) else {
            return Ok(None);
        };
        let mut route = Self::new(item, 200, r.get("body").ok_or("Mock 缺少响应正文")?.clone());
        if let Some(n) = r.get("status") {
            route.status = n
                .as_u64()
                .and_then(|v| u16::try_from(v).ok())
                .ok_or("Mock 状态码无效")?;
        }
        if let Some(n) = r.get("delayMs") {
            route.delay_ms = n.as_u64().ok_or("Mock 延迟无效")?
        }
        route.media_type = r["mediaType"].as_str().unwrap_or_default().to_owned();
        Ok(Some(route))
    }
    pub fn example(item: &Item) -> Option<Self> {
        item.responses.iter().find_map(|r| {
            let mut body = r
                .get("body")
                .or_else(|| r.get("example"))
                .or_else(|| r["examples"][0].get("body"))
                .or_else(|| r["content"]["application/json"].get("example"))?
                .clone();
            if let Some(text) = body.as_str()
                && let Ok(value) = serde_json::from_str(text)
            {
                body = value;
            }
            clean_json(&mut body);
            let status = r["status"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .or_else(|| r["status"].as_str()?.parse().ok())
                .unwrap_or(200);
            Some(Self::new(item, status, body))
        })
    }
}

/// 只保留已编码的正文，热更新时与运行中的路由共享相同的字节。
pub struct EncodedRoute {
    pub method: String,
    pub path: String,
    pub status: u16,
    pub delay_ms: u64,
    media: &'static str,
    body: bytes::Bytes,
}
impl EncodedRoute {
    pub fn add(&self, table: &mut Router) -> Result<()> {
        table.insert_bytes(
            &self.method,
            &self.path,
            self.status,
            self.media,
            self.delay_ms,
            self.body.clone(),
        )
    }
}

pub fn compile(routes: Vec<Route>) -> Result<Router> {
    if routes.is_empty() {
        return Err("没有可启动的 Mock，请先保存响应或提供路由".into());
    }
    let mut table = Router::default();
    for route in routes {
        route.add(&mut table)?
    }
    Ok(table)
}
pub fn start(table: Router, port: u16) -> Result<Server> {
    Server::start(crate::http_runtime()?, table, port)
}
pub fn status(server: Option<&Server>) -> Value {
    let Some(server) = server else {
        return json!({"running":false});
    };
    let (routes, hits, misses) = server.counts();
    json!({"running":true,"url":server.url(),"routes":routes,"hits":hits,"misses":misses})
}
