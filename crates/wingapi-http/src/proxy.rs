//! 按请求目的地匹配代理。每份生效配置独占连接池，配置更换后旧连接只供在途请求使用。
use hyper_util::client::proxy::matcher::Matcher;
use reqwest::{Client, Proxy, Url};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use tokio::sync::OnceCell;
use wingapi_domain::api::Result;

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Direct,
    System,
    Environment,
    Custom,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub mode: Mode,
    pub server: String,
    pub http: bool,
    pub https: bool,
    pub bypass: String,
    pub auth: bool,
    pub username: String,
    #[serde(skip)]
    pub password: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::Direct,
            server: String::new(),
            http: true,
            https: true,
            bypass: String::new(),
            auth: false,
            username: String::new(),
            password: String::new(),
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        if self.mode == Mode::Custom {
            self.custom()?;
            if self.auth
                && (self.username.trim().is_empty()
                    || self.username.contains(':')
                    || self.password.is_empty())
            {
                return Err("请填写代理用户名和密码，用户名不能包含冒号".into());
            }
        }
        Ok(())
    }
    fn custom(&self) -> Result<Matcher> {
        if !self.http && !self.https {
            return Err("请至少选择一种请求协议".into());
        }
        let invalid = "请输入 HTTP 或 HTTPS 代理地址，不含账号、路径和参数";
        let raw = self.server.trim();
        let url = Url::parse(raw).map_err(|_| invalid)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || url.port() == Some(0)
            || raw.contains(['@', '\\', '?', '#', '*'])
            || raw.chars().any(char::is_whitespace)
            || raw.split_once("://").is_none_or(|(_, s)| {
                s.strip_suffix('/').unwrap_or(s).contains('/') || s.ends_with(':')
            })
        {
            return Err(invalid.into());
        }
        let mut builder = Matcher::builder();
        if self.http {
            builder = builder.http(url.as_str());
        }
        if self.https {
            builder = builder.https(url.as_str());
        }
        let mut rules = Vec::new();
        for rule in self
            .bypass
            .split([',', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let rule = rule.strip_prefix("*.").unwrap_or(rule);
            let invalid = "绕过列表请填写域名、IP 或 CIDR，不含协议和端口";
            if let Some((ip, mask)) = rule.split_once('/') {
                let ip = ip.parse::<std::net::IpAddr>().map_err(|_| invalid)?;
                let bits = mask.parse::<u8>().map_err(|_| invalid)?;
                if bits > if ip.is_ipv4() { 32 } else { 128 } {
                    return Err(invalid.into());
                }
                rules.push(format!("{ip}/{bits}"));
            } else if rule.parse::<std::net::IpAddr>().is_ok() || rule == "*" {
                rules.push(rule.to_owned());
            } else {
                if rule.contains('*') || rule.trim_matches('.').is_empty() {
                    return Err(invalid.into());
                }
                let host = url::Host::parse(rule).map_err(|_| invalid)?;
                rules.push(host.to_string().trim_matches(['[', ']']).to_owned());
            }
        }
        builder
            .no(rules.join(","))
            .build_strict()
            .map_err(|_| invalid.into())
    }
}

type Pool = OnceCell<Client>;
#[derive(Default)]
struct Pools {
    matcher: OnceLock<Result<Matcher>>,
    clients: [OnceLock<Result<Client>>; 2],
    certs: Mutex<Vec<(Weak<Pool>, Arc<Pool>)>>,
}

pub struct Route {
    config: Config,
    pools: Pools,
}
impl PartialEq for Route {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
pub type Routes = Arc<std::collections::BTreeMap<String, Arc<Route>>>;
impl Route {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            pools: Default::default(),
        }
    }
    pub fn config(&self) -> &Config {
        &self.config
    }

    pub(crate) fn resolve(&self, url: &Url) -> Result<Option<(Proxy, bool)>> {
        let Some((via, auth)) = self.endpoint(url)? else {
            return Ok(None);
        };
        let mut proxy = Proxy::all(via.as_str()).map_err(|_| "代理地址无效")?;
        if let Some(auth) = auth {
            proxy = proxy.custom_http_auth(auth);
        }
        Ok(Some((proxy, via.scheme() == "https")))
    }

    /// 原生隧道与 HTTP 使用同一组目标、绕过和代理认证规则。
    pub fn endpoint(
        &self,
        url: &Url,
    ) -> Result<Option<(Url, Option<reqwest::header::HeaderValue>)>> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let c = &self.config;
        if c.mode == Mode::Direct {
            return Ok(None);
        }
        let matcher = self
            .pools
            .matcher
            .get_or_init(|| match c.mode {
                Mode::System => Ok(Matcher::from_system()),
                Mode::Environment => Ok(Matcher::from_env()),
                Mode::Custom => c.custom(),
                Mode::Direct => unreachable!(),
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let uri = url
            .origin()
            .ascii_serialization()
            .parse()
            .map_err(|_| "代理目标无效")?;
        let Some(via) = matcher.intercept(&uri) else {
            return Ok(None);
        };
        if !matches!(via.uri().scheme_str(), Some("http" | "https")) {
            return Err("仅支持 HTTP 和 HTTPS 代理".into());
        }
        let auth = if c.mode == Mode::Custom && c.auth {
            if c.password.is_empty() {
                return Err("请在应用设置中重新输入代理密码".into());
            }
            let data = STANDARD.encode(format!("{}:{}", c.username, c.password));
            let mut value = reqwest::header::HeaderValue::from_str(&format!("Basic {data}"))
                .map_err(|_| "代理认证无效")?;
            value.set_sensitive(true);
            Some(value)
        } else {via.basic_auth().cloned()};
        Ok(Some((Url::parse(&via.uri().to_string()).map_err(|_| "代理地址无效")?,auth)))
    }
    pub(crate) fn client(&self, url: &Url, proxy: Proxy, secure: bool) -> Result<Client> {
        self.pools.clients[usize::from(url.scheme() == "https")]
            .get_or_init(|| {
                crate::client::builder(secure || url.scheme() == "https")
                    .proxy(proxy)
                    .build()
                    .map_err(|_| "代理客户端初始化失败".into())
            })
            .clone()
    }
    // 代理与证书必须同时相同才可复用 TLS 身份，证书撤销后清理对应缓存。
    pub(crate) fn cert_pool(&self, direct: &Arc<Pool>) -> Arc<Pool> {
        let mut pools = self.pools.certs.lock().unwrap();
        pools.retain(|(k, _)| k.strong_count() != 0);
        let key = Arc::downgrade(direct);
        if let Some((_, pool)) = pools.iter().find(|(k, _)| k.ptr_eq(&key)) {
            return pool.clone();
        }
        let pool = Arc::new(Pool::new());
        pools.push((key, pool.clone()));
        pool
    }
}
