//! 只在明确启动后监听 IPv4 回环地址。每个连接复用解析器，每个路由复用已编码的响应。
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Body, Incoming},
    header::{CACHE_CONTROL, CONNECTION, CONTENT_TYPE, HOST, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::{
    collections::HashMap,
    convert::Infallible,
    net::{Ipv4Addr, TcpListener},
    sync::{
        Arc, RwLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};
use tokio::{
    sync::oneshot,
    task::JoinSet,
    time::{sleep, timeout},
};
use wingapi_domain::api::Result;

const MAX_UPLOAD: usize = 4 * 1024 * 1024;
const MAX_CLIENTS: usize = 512;
#[derive(Clone)]
struct Reply {
    status: StatusCode,
    mime: HeaderValue,
    delay: Duration,
    body: Bytes,
}

#[derive(Default)]
struct Node {
    fixed: HashMap<String, Node>,
    parameter: Option<Box<Node>>,
    reply: Option<Box<Reply>>,
}
impl Node {
    fn find(&self, mut parts: std::str::Split<'_, char>) -> Option<&Reply> {
        let Some(part) = parts.next() else {
            return self.reply.as_deref();
        };
        if let Some(node) = self.fixed.get(part)
            && let Some(reply) = node.find(parts.clone())
        {
            return Some(reply);
        }
        if part.is_empty() {
            return None;
        }
        self.parameter.as_ref()?.find(parts)
    }
}

#[derive(Default)]
pub struct Router {
    methods: HashMap<Method, Node>,
    count: usize,
    bytes: usize,
}
impl Router {
    pub fn insert(
        &mut self,
        method: &str,
        path: &str,
        status: u16,
        media: &str,
        delay_ms: u64,
        body: Vec<u8>,
    ) -> Result<()> {
        self.insert_bytes(method, path, status, media, delay_ms, body.into())
    }
    pub fn insert_bytes(
        &mut self,
        method: &str,
        path: &str,
        status: u16,
        media: &str,
        delay_ms: u64,
        body: Bytes,
    ) -> Result<()> {
        if self.count >= 10_000 || self.bytes + body.len() > 32 * 1024 * 1024 {
            return Err("最多支持 10000 条 Mock，响应合计不超过 32 MiB".into());
        }
        if !(200..=599).contains(&status) || delay_ms > 60_000 || body.len() > crate::client::LIMIT
        {
            return Err("状态码需为 200–599，延迟 0–60000 毫秒，响应最多 1 MiB".into());
        }
        let method = Method::from_bytes(method.to_ascii_uppercase().as_bytes())
            .map_err(|_| "无效的 HTTP 方法")?;
        if method == Method::CONNECT || method == Method::TRACE || method.as_str().len() > 32 {
            return Err("不支持该 HTTP 方法".into());
        }
        if !path.starts_with('/')
            || path.len() > 4096
            || path.bytes().any(|b| b <= 32 || b == 127)
            || path.contains(['?', '#'])
            || path.split('/').count() > 65
        {
            return Err("请填写以 / 开头且不含查询串的路径".into());
        }
        let mime = HeaderValue::from_str(media).map_err(|_| "无效的响应类型")?;
        let mut node = self.methods.entry(method).or_default();
        for segment in path[1..].split('/') {
            if (segment.starts_with('{') && segment.ends_with('}') && segment.len() > 2)
                || (segment.starts_with(':') && segment.len() > 1)
            {
                node = node.parameter.get_or_insert_with(Default::default);
            } else {
                node = node.fixed.entry(segment.into()).or_default();
            }
        }
        if node.reply.is_some() {
            return Err("Mock 方法和路径重复，请移除冲突的规则".into());
        }
        self.count += 1;
        self.bytes += body.len();
        node.reply = Some(Box::new(Reply {
            status: StatusCode::from_u16(status).map_err(|_| "无效的状态码")?,
            mime,
            delay: Duration::from_millis(delay_ms),
            body: if matches!(status, 204 | 205 | 304) {
                Bytes::new()
            } else {
                body
            },
        }));
        Ok(())
    }
    fn lookup(&self, method: &Method, path: &str) -> Option<Reply> {
        let parts = path.strip_prefix('/')?.split('/');
        let get = |m: &Method| self.methods.get(m)?.find(parts.clone()).cloned();
        get(method).or_else(|| {
            if method == Method::HEAD {
                get(&Method::GET)
            } else {
                None
            }
        })
    }
}

struct Shared {
    routes: RwLock<Router>,
    hits: AtomicU64,
    misses: AtomicU64,
    host: String,
    localhost: String,
}
type Answer = Response<Full<Bytes>>;

fn failure(status: StatusCode, message: &'static str) -> Answer {
    let mut response = Response::new(Full::new(Bytes::from_static(message.as_bytes())));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    if status != StatusCode::NOT_FOUND {
        response
            .headers_mut()
            .insert(CONNECTION, HeaderValue::from_static("close"));
    }
    response
}

impl Shared {
    async fn reply(&self, request: Request<Incoming>) -> Answer {
        let (parts, mut body) = request.into_parts();
        let valid = |h: &str| h == self.host || h.eq_ignore_ascii_case(&self.localhost);
        if !parts
            .headers
            .get(HOST)
            .and_then(|h| h.to_str().ok())
            .is_some_and(valid)
            || parts.uri.authority().is_some_and(|h| !valid(h.as_str()))
        {
            return failure(StatusCode::FORBIDDEN, r#"{"error":"LOCAL_ONLY"}"#);
        }
        if body.size_hint().lower() > MAX_UPLOAD as u64 {
            return failure(StatusCode::PAYLOAD_TOO_LARGE, r#"{"error":"BODY_LIMIT"}"#);
        }
        if !body.is_end_stream() {
            // 只消费请求体以便复用连接，不收集、不记录客户端内容。
            let drain = async {
                let mut size = 0;
                while let Some(frame) = body.frame().await {
                    let Ok(frame) = frame else { return false };
                    size += frame.data_ref().map_or(0, Bytes::len);
                    if size > MAX_UPLOAD {
                        return false;
                    }
                }
                true
            };
            match timeout(Duration::from_secs(10), drain).await {
                Ok(true) => (),
                Ok(false) => {
                    return failure(StatusCode::PAYLOAD_TOO_LARGE, r#"{"error":"BODY_LIMIT"}"#);
                }
                Err(_) => return failure(StatusCode::REQUEST_TIMEOUT, r#"{"error":"TIMEOUT"}"#),
            }
        }
        let reply = self
            .routes
            .read()
            .unwrap()
            .lookup(&parts.method, parts.uri.path());
        let Some(reply) = reply else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            return failure(StatusCode::NOT_FOUND, r#"{"error":"MOCK_NOT_FOUND"}"#);
        };
        self.hits.fetch_add(1, Ordering::Relaxed);
        if !reply.delay.is_zero() {
            sleep(reply.delay).await
        }
        let mut response = Response::new(Full::new(reply.body));
        *response.status_mut() = reply.status;
        let h = response.headers_mut();
        h.insert(CONTENT_TYPE, reply.mime);
        h.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        h.insert(
            "x-content-type-options",
            HeaderValue::from_static("nosniff"),
        );
        response
    }
}

pub struct Server {
    shared: Arc<Shared>,
    stop: Option<oneshot::Sender<()>>,
    ended: mpsc::Receiver<()>,
}

impl Server {
    pub fn start(runtime: &tokio::runtime::Runtime, routes: Router, port: u16) -> Result<Self> {
        if routes.count == 0 {
            return Err("请先配置 Mock 响应".into());
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .map_err(|e| format!("无法监听本机端口 {port}，请检查端口是否被占用 · {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let _enter = runtime.enter();
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let shared = Arc::new(Shared {
            routes: RwLock::new(routes),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            host: addr.to_string(),
            localhost: format!("localhost:{}", addr.port()),
        });
        let state = shared.clone();
        let (tx, mut rx) = oneshot::channel();
        let (done, ended) = mpsc::channel();
        runtime.spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    _ = &mut rx => break,
                    _ = clients.join_next(), if !clients.is_empty() => {},
                    socket = listener.accept(), if clients.len() < MAX_CLIENTS => {
                        let Ok((stream,_)) = socket else {
                            sleep(Duration::from_millis(50)).await;
                            continue;
                        };
                        let _ = stream.set_nodelay(true);
                        let state = state.clone();
                        clients.spawn(async move {
                            let service = service_fn(move |request| {
                                let state = state.clone();
                                async move { Ok::<_,Infallible>(state.reply(request).await) }
                            });
                            let _ = http1::Builder::new()
                                .timer(TokioTimer::new())
                                .max_buf_size(32768)
                                .header_read_timeout(Duration::from_secs(30))
                                .serve_connection(TokioIo::new(stream), service).await;
                        });
                    }
                }
            }
            drop(listener);
            clients.shutdown().await;
            let _ = done.send(());
        });
        Ok(Self {
            shared,
            stop: Some(tx),
            ended,
        })
    }
    pub fn url(&self) -> String {
        format!("http://{}", self.shared.host)
    }
    pub fn counts(&self) -> (usize, u64, u64) {
        (
            self.shared.routes.read().unwrap().count,
            self.shared.hits.load(Ordering::Relaxed),
            self.shared.misses.load(Ordering::Relaxed),
        )
    }
    pub fn replace(&self, routes: Router) -> Result<()> {
        if routes.count == 0 {
            return Err("请先配置 Mock 响应".into());
        }
        let old = std::mem::replace(&mut *self.shared.routes.write().unwrap(), routes);
        drop(old);
        Ok(())
    }
    pub fn stop(mut self) {
        drop(self.stop.take());
        let _ = self.ended.recv_timeout(Duration::from_secs(1));
    }
}
