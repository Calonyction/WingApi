//! 仅在用户明确发送后创建网络请求。限制预览，文件和响应按块处理。
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{
    Client, Method, Url,
    header::{HeaderName, HeaderValue},
    multipart,
    redirect::Policy,
};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio::io::AsyncWriteExt;
use wingapi_domain::api::*;

pub mod sse;
mod timing;
pub use timing::Timing;

pub const BODY_LIMIT: usize = 10 * 1024 * 1024;
pub const LIMIT: usize = 1024 * 1024;
#[derive(Clone, Debug, Default)]
pub struct Response {
    pub id: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub bytes: u64,
    pub first_ms: u64,
    pub elapsed_ms: u64,
    pub protocol: String,
    pub truncated: bool,
    pub binary: bool,
    pub failures: Vec<String>,
    pub redirects: usize,
    pub timing: Timing,
    pub stream: Option<Box<sse::Stream>>,
    pub pages: Option<std::sync::Arc<std::sync::Mutex<std::fs::File>>>,
}
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn http_err(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "请求超时".into()
    } else if e.is_connect() {
        "连接失败，请检查地址、网络或证书".into()
    } else {
        e.without_url().to_string()
    }
}
pub(crate) fn builder(https: bool) -> reqwest::ClientBuilder {
    timing::instrument(base_builder(https))
}
fn base_builder(https: bool) -> reqwest::ClientBuilder {
    Client::builder()
        .tls_built_in_native_certs(https)
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(20))
        .pool_max_idle_per_host(8)
        .pool_idle_timeout(Duration::from_secs(60))
}
pub(crate) fn client(url: &Url) -> Result<&'static Client> {
    static HTTP: OnceLock<Result<Client>> = OnceLock::new();
    static HTTPS: OnceLock<Result<Client>> = OnceLock::new();
    // 明文请求无需加载系统证书库，HTTPS 使用独立客户端及原有的证书校验。
    let plain = url.scheme() == "http";
    let pool = if plain { &HTTP } else { &HTTPS };
    pool.get_or_init(|| builder(!plain).build().map_err(http_err))
        .as_ref()
        .map_err(Clone::clone)
}
pub fn encode(h: &mut Http) -> Result<()> {
    let mut url = Url::parse(&h.path).map_err(|_| "请输入完整的 HTTP 或 HTTPS 地址")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host().is_none()
    {
        return Err("仅允许 HTTP/HTTPS，认证请使用认证选项".into());
    }
    url.set_fragment(None);
    Method::from_bytes(h.method.as_bytes()).map_err(|_| "无效的 HTTP 方法")?;
    if h.timeout_ms > 3_600_000 {
        return Err("超时应为 0 至 3600000 毫秒".into());
    }
    for f in h
        .query
        .iter()
        .chain(&h.headers)
        .chain(&h.cookies)
        .chain(&h.parts)
    {
        if f.required && (!f.enabled || f.value.is_empty()) {
            return Err(format!("缺少必填参数 {}", f.name));
        }
    }
    if !matches!(
        h.mode.as_str(),
        "" | "raw" | "text" | "json" | "xml" | "form" | "file" | "multipart"
    ) {
        return Err("请先确认请求体类型".into());
    }
    let a = &h.auth;
    if !matches!(a.kind.as_str(), "" | "none") && a.value.is_empty() {
        return Err("缺少认证信息".into());
    }
    match a.kind.as_str() {
        "" | "none" => {}
        "basic" => h.headers.push(Field::new(
            "Authorization",
            format!(
                "Basic {}",
                STANDARD.encode(format!("{}:{}", a.name, a.value))
            ),
        )),
        "bearer" => h
            .headers
            .push(Field::new("Authorization", format!("Bearer {}", a.value))),
        "apikey" if !a.name.is_empty() => match a.location.as_str() {
            "query" => h.query.push(Field::new(&a.name, &a.value)),
            "cookie" => h.cookies.push(Field::new(&a.name, &a.value)),
            _ => h.headers.push(Field::new(&a.name, &a.value)),
        },
        _ => return Err("认证类型未知或 API Key 缺少名称".into()),
    }
    for f in h.query.iter().filter(|v| v.enabled) {
        url.query_pairs_mut().append_pair(&f.name, &f.value);
    }
    h.path = url.to_string();
    h.query.clear();
    let cookies = h
        .cookies
        .iter()
        .filter(|v| v.enabled)
        .map(|c| format!("{}={}", c.name, c.value))
        .collect::<Vec<_>>()
        .join("; ");
    if !cookies.is_empty() {
        h.headers.push(Field::new("Cookie", cookies))
    }
    h.cookies.clear();
    h.auth = Auth::default();
    if h.mode == "form" && !h.parts.is_empty() {
        h.body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(
                h.parts
                    .iter()
                    .filter(|v| v.enabled)
                    .map(|p| (&p.name, &p.value)),
            )
            .finish();
        h.parts.clear();
    }
    if h.mode == "multipart" {
        h.headers
            .retain(|f| !f.name.eq_ignore_ascii_case("content-type"))
    }
    if !h
        .headers
        .iter()
        .any(|v| v.enabled && v.name.eq_ignore_ascii_case("content-type"))
    {
        let mime = match h.mode.as_str() {
            "json" => "application/json",
            "text" => "text/plain; charset=utf-8",
            "xml" => "application/xml",
            "form" => "application/x-www-form-urlencoded",
            "file" => "application/octet-stream",
            _ => "",
        };
        if !mime.is_empty() {
            h.headers.push(Field::new("Content-Type", mime))
        }
    }
    h.headers.retain(|f| {
        f.enabled
            && !matches!(
                f.name.to_ascii_lowercase().as_str(),
                "content-length"
                    | "transfer-encoding"
                    | "host"
                    | "connection"
                    | "proxy-authorization"
            )
    });
    for f in &h.headers {
        HeaderName::from_bytes(f.name.as_bytes()).map_err(|_| "请求头名称无效")?;
        HeaderValue::from_str(&f.value).map_err(|_| format!("请求头 {} 含无效字符", f.name))?;
    }
    Ok(())
}
async fn file(path: &str) -> Result<tokio::fs::File> {
    if path.is_empty() {
        return Err("需重新选择本机文件".into());
    }
    let p = Path::new(path);
    if !p.is_file() || p.is_symlink() {
        return Err("请选择普通上传文件".into());
    }
    tokio::fs::File::open(p).await.map_err(error)
}
async fn send(
    h: &Http,
    session: &crate::session::Session,
    start: Instant,
    timing: &mut Timing,
) -> Result<reqwest::Response> {
    let url = Url::parse(&h.path).map_err(error)?;
    let mut b = session.client(&url).await?.request(
        Method::from_bytes(h.method.as_bytes()).map_err(error)?,
        url.clone(),
    );
    if let Some(jar) = &session.cookies
        && !h
            .headers
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case("cookie"))
        && let Some(value) = jar.header(&url)
    {
        b = b.header("Cookie", value);
    }
    if let Some(auth) = &session.oauth
        && let Some(value) = auth.bearer(h, session).await?
    {
        b = b.header("Authorization", value);
    }
    for f in &h.headers {
        b = b.header(&f.name, &f.value)
    }
    if h.mode == "multipart" {
        let mut form = multipart::Form::new();
        for f in h.parts.iter().filter(|p| p.enabled) {
            if f.kind == "file" {
                let src = file(&f.value).await?;
                let size = src.metadata().await.map_err(error)?.len();
                let name = Path::new(&f.value)
                    .file_name()
                    .ok_or("文件名无效")?
                    .to_string_lossy()
                    .to_string();
                form = form.part(
                    f.name.clone(),
                    multipart::Part::stream_with_length(src, size).file_name(name),
                )
            } else if matches!(f.kind.as_str(), "object" | "array") {
                form = form.part(
                    f.name.clone(),
                    multipart::Part::text(f.value.clone())
                        .mime_str("application/json")
                        .map_err(error)?,
                )
            } else {
                form = form.text(f.name.clone(), f.value.clone())
            }
        }
        b = b.multipart(form)
    } else if h.mode == "file" {
        b = b.body(file(&h.body).await?)
    } else if !h.body.is_empty() || !h.mode.is_empty() {
        b = b.body(h.body.clone())
    }
    timing::send(b, start, timing).await.map_err(http_err)
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub async fn run(
    h: Http,
    download: Option<&Path>,
    progress: impl FnMut(&Response),
) -> Result<Response> {
    run_session(h, download, progress, Default::default()).await
}
pub async fn run_session(
    h: Http,
    download: Option<&Path>,
    progress: impl FnMut(&Response),
    session: crate::session::Session,
) -> Result<Response> {
    run_observed(h, download, progress, session, LIMIT, |_| {}).await
}
pub async fn run_observed(
    mut h: Http,
    download: Option<&Path>,
    mut progress: impl FnMut(&Response),
    session: crate::session::Session,
    body_limit: usize,
    mut event: impl FnMut(&std::sync::Arc<sse::Event>),
) -> Result<Response> {
    let start = Instant::now();
    let mut out = Response {
        id: id("run"),
        ..Default::default()
    };
    let mut res = loop {
        if out.redirects > 0 {
            out.timing = Timing {
                redirect_us: start.elapsed().as_micros() as u64,
                ..Default::default()
            };
        }
        let r = send(&h, &session, start, &mut out.timing)
            .await
            .inspect_err(|_| {
                if let Some(log) = &session.capture {
                    log.trace(
                        &h,
                        &Response {
                            elapsed_ms: start.elapsed().as_millis() as u64,
                            truncated: true,
                            ..Default::default()
                        },
                    );
                }
            })?;
        if let Some(jar) = &session.cookies {
            jar.receive(&r)
        }
        let status = r.status().as_u16();
        if !h.follow || !matches!(status, 301 | 302 | 303 | 307 | 308) {
            break r;
        }
        let Some(raw) = r.headers().get("location") else {
            break r;
        };
        let url = r.url().join(raw.to_str().map_err(error)?).map_err(error)?;
        if url.origin() != r.url().origin()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("已停止跨来源重定向，请检查目标后新建请求".into());
        }
        if out.redirects >= 8 {
            return Err("重定向次数超过 8 次".into());
        }
        if let Some(log) = &session.capture {
            log.trace(
                &h,
                &Response {
                    status,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    truncated: true,
                    ..Default::default()
                },
            );
        }
        out.redirects += 1;
        if (status == 303 && h.method != "HEAD")
            || (matches!(status, 301 | 302) && h.method == "POST")
        {
            h.method = "GET".into();
            h.mode.clear();
            h.body.clear();
            h.parts.clear();
            h.headers
                .retain(|f| !f.name.eq_ignore_ascii_case("content-type"));
        }
        h.path = url.into();
    };
    let finish = |response: Response| {
        if let Some(log) = &session.capture {
            log.trace(&h, &response);
        }
        Ok(response)
    };
    let headers_us = out.timing.total_us();
    out.status = res.status().as_u16();
    out.protocol = format!("{:?}", res.version());
    out.headers = res
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                String::from_utf8_lossy(v.as_bytes()).to_string(),
            )
        })
        .collect();
    out.first_ms = start.elapsed().as_millis() as u64;
    let mut sink = if let Some(dest) = download {
        if dest.exists() {
            return Err("下载目标已存在，请另选文件名".into());
        }
        let temp = dest.with_file_name(id(".wingapi-part"));
        let mut options = tokio::fs::OpenOptions::new();
        #[cfg(unix)]
        options.mode(0o600);
        let f = options
            .write(true)
            .create_new(true)
            .open(&temp)
            .await
            .map_err(error)?;
        Some((Temp(temp), f, dest))
    } else {
        None
    };
    let mut buf = vec![];
    let mut last = None;
    let mut parser = sse::Parser::default();
    if out.headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("content-type")
            && v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("text/event-stream")
    }) {
        out.stream = Some(Box::default());
    }
    let mut timeline = out.stream.as_ref().and_then(|_| {
        crate::capture::Timeline::new(session.capture.as_ref()?, "WingApi", &h.path, out.status)
    });
    // 长连接和已知超限的响应只保留前缀，下载仍逐块写完整文件。
    const PAGED: u64 = 50 * 1024 * 1024;
    let mut page_file = session.page_file.filter(|_| {
        download.is_none()
            && out.stream.is_none()
            && res.content_length().is_none_or(|n| n <= PAGED)
    });
    let mut pages: Option<tokio::fs::File> = None;
    let limit = body_limit.min(BODY_LIMIT);
    let mut limit =
        if out.stream.is_some() || res.content_length().is_some_and(|n| n > limit as u64) {
            LIMIT.min(limit)
        } else {
            limit
        };
    let mut pending = None;
    loop {
        let chunk = if let Some(deadline) = pending.take() {
            match tokio::time::timeout_at(deadline, res.chunk()).await {
                Ok(chunk) => chunk,
                Err(_) => {
                    progress(&out);
                    last = Some(Instant::now());
                    continue;
                }
            }
        } else {
            res.chunk().await
        };
        let Some(chunk) = chunk.map_err(http_err)? else {
            break;
        };
        if out.bytes == 0 {
            out.first_ms = start.elapsed().as_millis() as u64
        }
        out.bytes += chunk.len() as u64;
        if let Some((_, f, _)) = &mut sink {
            f.write_all(&chunk).await.map_err(error)?
        }
        if buf.len() < LIMIT && chunk[..chunk.len().min(LIMIT - buf.len())].contains(&0) {
            limit = limit.min(LIMIT);
        }
        // 仅桌面文本超过内存预算时写匿名文件。缓存失败不影响原请求和显式下载。
        if out.bytes > PAGED || (page_file.is_some() || pages.is_some()) && chunk.contains(&0) {
            pages = None;
            page_file = None;
        }
        if out.bytes > limit as u64
            && let Some(create) = page_file.take()
            && let Ok(Ok(f)) = tokio::task::spawn_blocking(create).await
        {
            let mut file = tokio::fs::File::from_std(f);
            if file.write_all(&buf).await.is_ok() {
                pages = Some(file);
                buf.truncate(65536);
                buf.shrink_to_fit();
                limit = buf.len();
            }
        }
        if let Some(f) = &mut pages
            && f.write_all(&chunk).await.is_err()
        {
            pages = None;
        }
        let take = chunk.len().min(limit - buf.len());
        if buf.len() + take > buf.capacity() && buf.capacity() > limit / 2 {
            buf.reserve_exact(limit - buf.len());
        }
        buf.extend_from_slice(&chunk[..take]);
        out.truncated = out.bytes > limit as u64;
        if let Some(stream) = out.stream.as_mut() {
            let elapsed = start.elapsed().as_micros() as u64;
            parser.publish(&chunk, elapsed / 1000, stream, &mut |e| {
                if let Some(trace) = &mut timeline { trace.sse(e); }
                event(e);
            });
            out.timing.body_us = elapsed - headers_us;
            out.elapsed_ms = elapsed / 1000;
            if let Some(t) = last.filter(|t: &Instant| t.elapsed() < Duration::from_millis(50)) {
                pending = Some((t + Duration::from_millis(50)).into());
            } else {
                progress(&out);
                last = Some(Instant::now());
            }
        } else if last.is_none_or(|t: Instant| t.elapsed() > Duration::from_millis(160)) {
            let elapsed = start.elapsed().as_micros() as u64;
            out.timing.body_us = elapsed - headers_us;
            out.elapsed_ms = elapsed / 1000;
            out.body = String::from_utf8_lossy(&buf[..buf.len().min(16384)]).into_owned();
            progress(&out);
            last = Some(Instant::now())
        }
    }
    if let Some((temp, mut f, dest)) = sink {
        f.flush().await.map_err(error)?;
        drop(f);
        std::fs::hard_link(&temp.0, dest).map_err(error)?;
    }
    if let Some(mut f) = pages
        && f.flush().await.is_ok()
    {
        out.pages = Some(std::sync::Arc::new(std::sync::Mutex::new(
            f.into_std().await,
        )));
    }
    let total_us = start.elapsed().as_micros() as u64;
    out.timing.body_us = total_us - headers_us;
    out.elapsed_ms = total_us / 1000;
    // 文本直接接管接收缓冲区。仅当预览截在字符中间时保留有效前缀。
    if !buf.contains(&0) {
        match String::from_utf8(buf) {
            Ok(text) => {
                out.body = text;
                return finish(out);
            }
            Err(e) if out.truncated && e.utf8_error().error_len().is_none() => {
                out.body = super::text_prefix(e.as_bytes()).to_owned();
                return finish(out);
            }
            Err(e) => buf = e.into_bytes(),
        }
    }
    out.binary = true;
    {
        use std::fmt::Write;
        out.body.clear();
        for (i, b) in buf.iter().take(4096).enumerate() {
            if i % 16 == 0 {
                out.body.push('\n')
            }
            let _ = write!(out.body, "{b:02x} ");
        }
    }
    finish(out)
}

/// 压测独享连接池，只构建一次可重复发送的内存请求。禁止代理、重定向及隐式重试。
pub fn load_template(h: Http, concurrency: usize) -> Result<reqwest::RequestBuilder> {
    let client = load_client(&h.path, concurrency)?;
    load_request(&client, h)
}

/// 同一次压测的所有步骤共享连接池。
pub fn load_client(path: &str, concurrency: usize) -> Result<reqwest::Client> {
    let url = Url::parse(path).map_err(|_| "压测地址无效")?;
    base_builder(url.scheme() == "https")
        .retry(reqwest::retry::never())
        .pool_max_idle_per_host(concurrency)
        .build()
        .map_err(|_| "压测客户端初始化失败".into())
}

pub fn load_request(client: &reqwest::Client, h: Http) -> Result<reqwest::RequestBuilder> {
    let url = Url::parse(&h.path).map_err(|_| "压测地址无效")?;
    let method = Method::from_bytes(h.method.as_bytes()).map_err(|_| "请求方法无效")?;
    let mut request = client.request(method, url);
    for f in h.headers {
        request = request.header(f.name, f.value);
    }
    if !h.body.is_empty() || !h.mode.is_empty() {
        request = request.body(h.body);
    }
    request.try_clone().ok_or_else(|| "无法构建压测请求".into())
}
