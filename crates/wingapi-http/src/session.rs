//! 显式启用。各项目、环境和串行批次持有独立实例，不写入工作区或连接池。
use crate::certificates::Bindings;
use reqwest::{Url, header::SET_COOKIE};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use wingapi_domain::api::{Http, Result};

#[derive(Clone, Default)]
pub struct Session {
    pub page_file: Option<fn() -> std::io::Result<std::fs::File>>,
    pub capture: Option<crate::capture::Log>,
    pub proxy: Option<Arc<crate::proxy::Route>>,
    pub cookies: Option<Jar>,
    pub oauth: Option<OAuth>,
    pub certificates: Option<Bindings>,
}

#[derive(Clone, Default)]
pub struct Jar(Arc<Mutex<Vec<Cookie>>>);

struct Cookie {
    origin: String,
    path: String,
    name: String,
    value: String,
    expires: Option<SystemTime>,
}

impl Cookie {
    fn active(&self) -> bool {
        self.expires.is_none_or(|t| t > SystemTime::now())
    }
    fn matches(&self, origin: &str, url: &Url) -> bool {
        origin == self.origin
            && url.path().strip_prefix(&self.path).is_some_and(|tail| {
                tail.is_empty() || self.path.ends_with('/') || tail.starts_with('/')
            })
    }
}

// 接受常用的 GMT 日期格式。无法解析的到期时间不延长为会话有效期。
fn expires(s: &str) -> Option<SystemTime> {
    let mut parts = s
        .split_once(',')?
        .1
        .split([' ', '-', ':'])
        .filter(|p| !p.is_empty());
    let day = parts.next()?.parse().ok()?;
    let month_name = parts.next()?;
    let month = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec"
        .split_whitespace()
        .position(|m| m.eq_ignore_ascii_case(month_name))? as u8
        + 1;
    let year = parts.next()?.parse().ok()?;
    let hour = parts.next()?.parse().ok()?;
    let min = parts.next()?.parse().ok()?;
    let sec = parts.next()?.parse().ok()?;
    let date = der::DateTime::new(year, month, day, hour, min, sec).ok()?;
    UNIX_EPOCH.checked_add(date.unix_duration())
}

impl Jar {
    pub fn entries(&self) -> Vec<(String, String, String)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.active())
            .map(|c| (c.origin.clone(), c.path.clone(), c.name.clone()))
            .collect()
    }
    pub fn remove(&self, origin: &str, path: &str, name: &str) {
        self.0
            .lock()
            .unwrap()
            .retain(|c| c.origin != origin || c.path != path || c.name != name)
    }
    pub(crate) fn header(&self, url: &Url) -> Option<String> {
        let mut all = self.0.lock().unwrap();
        all.retain(Cookie::active);
        let origin = url.origin().ascii_serialization();
        let mut cookies: Vec<_> = all.iter().filter(|c| c.matches(&origin, url)).collect();
        cookies.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        if cookies.is_empty() {
            return None;
        }
        Some(
            cookies
                .into_iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }
    pub(crate) fn receive(&self, response: &reqwest::Response) {
        for raw in response.headers().get_all(SET_COOKIE) {
            if let Ok(s) = raw.to_str() {
                self.store(response.url(), s);
            }
        }
    }
    fn store(&self, url: &Url, raw: &str) {
        if raw.len() > 4096 {
            return;
        }
        let mut parts = raw.split(';').map(str::trim);
        let Some((name, value)) = parts.next().and_then(|s| s.split_once('=')) else {
            return;
        };
        if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err() {
            return;
        }
        let mut path = url
            .path()
            .rsplit_once('/')
            .map(|p| p.0)
            .filter(|p| !p.is_empty())
            .unwrap_or("/");
        let (mut expiry, mut age, mut secure, mut domain, mut root) =
            (None, None, false, false, false);
        for attr in parts {
            let (key, v) = attr.split_once('=').unwrap_or((attr, ""));
            match key.trim().to_ascii_lowercase().as_str() {
                "secure" => secure = true,
                "domain" => {
                    domain = true;
                    if !v
                        .trim_start_matches('.')
                        .eq_ignore_ascii_case(url.host_str().unwrap_or_default())
                    {
                        return;
                    }
                }
                "path" if v.starts_with('/') => {
                    path = v;
                    root = v == "/"
                }
                "max-age" => age = v.parse::<i64>().ok(),
                "expires" => expiry = Some(expires(v).unwrap_or(UNIX_EPOCH)),
                _ => {}
            }
        }
        if secure && url.scheme() != "https"
            || name.starts_with("__Secure-") && !secure
            || name.starts_with("__Host-") && (!secure || domain || !root)
        {
            return;
        }
        if let Some(n) = age {
            expiry = Some(SystemTime::now() + Duration::from_secs(n.clamp(0, 34560000) as u64))
        }
        let cookie = Cookie {
            origin: url.origin().ascii_serialization(),
            path: path.into(),
            name: name.into(),
            value: value.into(),
            expires: expiry,
        };
        let mut all = self.0.lock().unwrap();
        all.retain(|c| {
            c.active() && (c.origin != cookie.origin || c.name != name || c.path != path)
        });
        if cookie.active() {
            if all.len() >= 256 {
                all.remove(0);
            }
            all.push(cookie);
        }
    }
}

#[derive(Default)]
pub struct Credentials {
    pub origin: String,
    pub endpoint: String,
    pub client_id: String,
    pub secret: String,
    pub scope: String,
    pub refresh: String,
    pub code: Option<(String, String, String)>,
}

pub fn secure_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| "请填写完整地址")?;
    if url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https"
            || url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
    {
        return Err("OAuth 仅允许 HTTPS 或本机回环 HTTP 地址".into());
    }
    Ok(url)
}

#[derive(Clone)]
pub struct OAuth {
    origin: String,
    state: Arc<tokio::sync::Mutex<State>>,
}
struct State {
    config: Credentials,
    token: String,
    expiry: Option<Instant>,
    interactive: bool,
}

impl OAuth {
    pub fn new(config: Credentials) -> Result<Self> {
        let origin = secure_url(&config.origin)?;
        if origin.path() != "/" || origin.query().is_some() {
            return Err("API 来源只填写协议、主机和端口".into());
        }
        secure_url(&config.endpoint)?;
        if config.client_id.trim().is_empty() {
            return Err("请填写 Client ID".into());
        }
        let interactive = config.code.is_some() || !config.refresh.is_empty();
        if !interactive && config.secret.is_empty() {
            return Err("请填写 Client Secret".into());
        }
        Ok(Self {
            origin: origin.origin().ascii_serialization(),
            state: Arc::new(tokio::sync::Mutex::new(State {
                config,
                token: String::new(),
                expiry: None,
                interactive,
            })),
        })
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub(crate) async fn bearer(&self, h: &Http, session: &Session) -> Result<Option<String>> {
        if h.headers
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case("authorization"))
            || Url::parse(&h.path)
                .map_err(|_| "地址无效")?
                .origin()
                .ascii_serialization()
                != self.origin
        {
            return Ok(None);
        }
        // 同一会话并发发送时只交换一次令牌，等待者仍可取消。
        let mut state = self.state.lock().await;
        if state.token.is_empty() || state.expiry.is_some_and(|t| Instant::now() >= t) {
            state.exchange(session).await?;
        }
        Ok(Some(format!("Bearer {}", state.token)))
    }
}

impl State {
    async fn exchange(&mut self, session: &Session) -> Result<()> {
        let c = &mut self.config;
        let url = secure_url(&c.endpoint)?;
        let mut request = session.client(&url).await?.post(url);
        let mut form = Vec::new();
        if !c.refresh.is_empty() {
            form.extend([
                ("grant_type", "refresh_token"),
                ("refresh_token", c.refresh.as_str()),
            ]);
        } else if let Some((code, redirect, verifier)) = &c.code {
            form.extend([
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect),
                ("code_verifier", verifier),
            ]);
        } else if self.interactive {
            return Err("登录已过期，请重新授权".into());
        } else {
            form.push(("grant_type", "client_credentials"));
            if !c.scope.is_empty() {
                form.push(("scope", &c.scope))
            }
        }
        if c.secret.is_empty() {
            form.push(("client_id", &c.client_id))
        } else {
            let encode =
                |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
            request = request.basic_auth(encode(&c.client_id), Some(encode(&c.secret)));
        }
        let mut response = request
            .form(&form)
            .send()
            .await
            .map_err(|_| "OAuth 连接失败")?;
        if !response.status().is_success() {
            return Err(format!(
                "OAuth 授权失败 · HTTP {}",
                response.status().as_u16()
            ));
        }
        let mut buf = Vec::new();
        while let Some(data) = response.chunk().await.map_err(|_| "OAuth 响应读取失败")? {
            if buf.len() + data.len() > 65536 {
                return Err("OAuth 响应过大".into());
            }
            buf.extend_from_slice(&data);
        }
        let v: serde_json::Value =
            serde_json::from_slice(&buf).map_err(|_| "OAuth 响应不是 JSON")?;
        if v["token_type"]
            .as_str()
            .is_some_and(|s| !s.eq_ignore_ascii_case("bearer"))
        {
            return Err("仅支持 Bearer 令牌".into());
        }
        let access = v["access_token"]
            .as_str()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or("OAuth 缺少有效 access_token")?;
        let ttl = v["expires_in"]
            .as_u64()
            .or_else(|| v["expires_in"].as_str()?.parse().ok())
            .unwrap_or(3600);
        self.expiry = Instant::now()
            .checked_add(Duration::from_secs(ttl.min(86400 * 365) - 30.min(ttl / 10)));
        self.token = access.into();
        c.code = None;
        if let Some(refresh) = v["refresh_token"].as_str().filter(|s| !s.is_empty()) {
            c.refresh = refresh.into()
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jar_is_scoped_and_expires() {
        let jar = Jar::default();
        let url = Url::parse("https://example.org/a/login").unwrap();
        jar.store(&url, "id=1; Secure; HttpOnly");
        jar.store(&url, "id=2; Path=/; Expires=Wed, 09 Jun 2099 10:18:14 GMT");
        jar.store(&url, "bad=1; Domain=evil.test");
        assert_eq!(jar.header(&url).unwrap(), "id=1; id=2");
        assert_eq!(jar.header(&url.join("/abc").unwrap()).unwrap(), "id=2");
        assert_eq!(
            jar.header(&Url::parse("http://example.org/a").unwrap()),
            None
        );
        jar.store(&url, "id=x; Max-Age=0");
        jar.store(&url, "id=x; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(jar.header(&url), None);
    }
}

#[cfg(test)]
#[tokio::test]
async fn login_redirect_and_refresh() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use wingapi_domain::api::Field;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let auth = OAuth::new(Credentials {
        origin: origin.clone(),
        endpoint: format!("{origin}/token"),
        client_id: "demo".into(),
        secret: "secret".into(),
        ..Default::default()
    })
    .unwrap();
    let session = Session {
        oauth: Some(auth.clone()),
        cookies: Some(Jar::default()),
        ..Default::default()
    };
    let mut h = Http {
        path: format!("{origin}/login"),
        follow: true,
        ..Default::default()
    };
    let server = tokio::spawn(async move {
        for i in 0..6 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut req = String::new();
            let mut buf = [0; 4096];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                assert_ne!(n, 0);
                req.push_str(&String::from_utf8_lossy(&buf[..n]));
                if let Some((head, body)) = req.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .unwrap_or("0")
                        .parse::<usize>()
                        .unwrap();
                    if body.len() >= length {
                        break;
                    }
                }
            }
            let mut status = "200 OK";
            let mut headers = "";
            let mut body = "ok";
            match i {
                0 => {
                    assert!(req.contains("grant_type=client_credentials"));
                    body = r#"{"access_token":"first","refresh_token":"rotate","expires_in":600}"#
                }
                1 => {
                    assert!(req.contains("authorization: Bearer first"));
                    status = "302 Found";
                    headers = "Location: /home\r\nSet-Cookie: sid=test; Path=/; HttpOnly\r\n"
                }
                2 => {
                    assert!(req.contains("cookie: sid=test"));
                    assert!(req.starts_with("GET /home"))
                }
                3 => {
                    assert!(req.contains("refresh_token=rotate"));
                    assert!(!req.contains("cookie:"));
                    body = r#"{"access_token":"second","expires_in":600}"#
                }
                4 => {
                    assert!(req.contains("authorization: Bearer second"));
                    assert!(req.contains("cookie: sid=test"))
                }
                _ => {
                    assert!(req.contains("authorization: manual"));
                    assert!(req.contains("cookie: sid=manual"));
                    assert!(!req.contains("sid=test"))
                }
            }
            socket.write_all(format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
    });
    let send = |request| crate::client::run_session(request, None, |_| {}, session.clone());
    assert_eq!(send(h.clone()).await.unwrap().redirects, 1);
    auth.state.lock().await.expiry = Some(Instant::now());
    let (first, second) = tokio::join!(auth.bearer(&h, &session), auth.bearer(&h, &session));
    assert_eq!(first.unwrap().unwrap(), "Bearer second");
    assert_eq!(second.unwrap().unwrap(), "Bearer second");
    assert_eq!(send(h.clone()).await.unwrap().status, 200);
    h.headers = vec![
        Field::new("Cookie", "sid=manual"),
        Field::new("Authorization", "manual"),
    ];
    assert_eq!(send(h).await.unwrap().status, 200);
    server.await.unwrap();
}
