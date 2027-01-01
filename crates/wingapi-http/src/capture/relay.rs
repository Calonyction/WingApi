//! 所有转发固定到用户选定的测试服务，采样上限不限制实际 HTTP 传输。
mod proxy;
use super::{BODY_LIMIT, Entry, Log, Message};
use super::{Timeline, events::EventReader};
use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Body, Frame, Incoming, SizeHint},
    header,
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use proxy::{Destination, Slot, Upgrade};
use reqwest::{Client, Url};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use std::{
    convert::Infallible,
    net::{Ipv4Addr, TcpListener},
    path::Path,
    pin::Pin,
    sync::{Arc, Mutex, mpsc},
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::oneshot,
    task::JoinSet,
};
use tokio_rustls::{TlsAcceptor, rustls::ServerConfig};
use wingapi_domain::api::Result;

pub fn origin(raw: &str) -> Result<String> {
    let url = Url::parse(raw.trim()).map_err(|_| "请输入完整的 HTTP 或 HTTPS 来源")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("上游只填写协议、主机和端口".into());
    }
    Ok(url.origin().ascii_serialization())
}

fn tls(cert: &Path, key: &Path) -> Result<TlsAcceptor> {
    let certs = CertificateDer::pem_file_iter(cert)
        .map_err(|_| "无法读取服务证书")?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| "PEM 证书无效")?;
    let key = PrivateKeyDer::from_pem_file(key).map_err(|_| "请提供 PEM 服务私钥")?;
    #[allow(deprecated)]
    let provider = tokio_rustls::rustls::crypto::ring::default_provider();
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|_| "TLS 协议不可用")?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|_| "请检查服务证书与私钥")?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}

#[derive(Default)]
struct Sample {
    bytes: u64,
    first: Bytes,
    buf: Vec<u8>,
    complete: bool,
    skip: bool,
}
impl Sample {
    fn add(&mut self, chunk: &Bytes) {
        if chunk.is_empty() {
            return;
        }
        self.bytes += chunk.len() as u64;
        if self.skip {
            return;
        }
        if self.bytes > BODY_LIMIT as u64 {
            self.skip = true;
            self.first = Bytes::new();
            self.buf = Vec::new();
            return;
        }
        // 单帧正文直接借用网络缓冲区，多帧才分配连续空间。
        if self.bytes == chunk.len() as u64 {
            self.first = chunk.clone();
            return;
        }
        if !self.first.is_empty() {
            self.buf.reserve(self.bytes as usize);
            self.buf.extend_from_slice(&self.first);
            self.first = Bytes::new();
        }
        self.buf.extend_from_slice(chunk);
    }
    fn finish(&self, msg: &mut Message) {
        let data = if self.buf.is_empty() {
            self.first.as_ref()
        } else {
            &self.buf[..]
        };
        msg.set_body(
            "",
            (self.complete && !self.skip).then_some(data),
            self.bytes,
        );
    }
}
fn headers(h: &HeaderMap) -> Message {
    Message::from_headers(
        h.iter()
            .filter_map(|(k, v)| Some((k.as_str(), v.to_str().ok()?))),
    )
}

#[derive(Clone, Copy, Default)]
pub enum Mode {
    #[default]
    Local,
    Mobile(Ipv4Addr),
    Forward(Ipv4Addr),
    Browser,
}
struct State {
    log: Log,
    origin: String,
    host: String,
    local: String,
    client: Option<Client>,
    prefix: String,
    proxy: Option<Destination>,
}
struct Record {
    state: Arc<State>,
    start: Instant,
    method: Method,
    url: Option<Url>,
    request: Message,
    upload: Option<Arc<Mutex<Sample>>>,
    status: u16,
    response: Message,
    download: Sample,
    expected: Option<u64>,
    events: Option<Box<EventReader>>,
}
impl Drop for Record {
    fn drop(&mut self) {
        if self.expected == Some(self.download.bytes) {
            self.download.complete = true
        }
        let elapsed_ms = self.start.elapsed().as_millis() as u64;
        if let Some(upload) = &self.upload {
            upload.lock().unwrap().finish(&mut self.request);
        }
        self.download.finish(&mut self.response);
        let Some(url) = self.url.take() else { return };
        if let Ok(entry) = Entry::from_url(
            self.state.source(),
            self.method.as_str(),
            url,
            self.status,
            elapsed_ms,
            std::mem::take(&mut self.request),
            std::mem::take(&mut self.response),
        ) {
            self.state.log.push(entry)
        }
    }
}
struct Stream {
    body: reqwest::Body,
    record: Option<Box<Record>>,
}
impl Body for Stream {
    type Data = Bytes;
    type Error = reqwest::Error;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<std::result::Result<Frame<Bytes>, Self::Error>>> {
        let frame = Pin::new(&mut self.body).poll_frame(cx);
        if let Some(record) = &mut self.record {
            match &frame {
                Poll::Ready(Some(Ok(f))) => {
                    if let Some(bytes) = f.data_ref() {
                        if let Some(reader) = &mut record.events {
                            reader.feed(bytes, record.start.elapsed().as_millis() as u64);
                        }
                        record.download.add(bytes)
                    }
                }
                Poll::Ready(None) => record.download.complete = true,
                _ => {}
            }
        }
        frame
    }
    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }
    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}
fn strip_hop(h: &mut HeaderMap) {
    let names: Vec<_> = h
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|s| !s.eq_ignore_ascii_case("close") && !s.eq_ignore_ascii_case("keep-alive"))
        .map(str::to_owned)
        .collect();
    for key in names {
        h.remove(key);
    }
    for name in [
        header::CONNECTION,
        header::HeaderName::from_static("keep-alive"),
        header::PROXY_AUTHENTICATE,
        header::PROXY_AUTHORIZATION,
        header::HeaderName::from_static("proxy-connection"),
        header::TE,
        header::TRAILER,
        header::TRANSFER_ENCODING,
        header::UPGRADE,
    ] {
        h.remove(name);
    }
}
fn error(status: StatusCode) -> Response<Stream> {
    let mut r = Response::new(Stream {
        body: reqwest::Body::default(),
        record: None,
    });
    *r.status_mut() = status;
    r
}
impl State {
    async fn browser(&self, req: Request<Incoming>) -> Response<Stream> {
        if req.method() != Method::POST
            || req.uri().path() != self.prefix
            || req
                .headers()
                .get(header::CONTENT_TYPE)
                .is_none_or(|h| h != "application/json")
        {
            return error(StatusCode::FORBIDDEN);
        }
        let read = http_body_util::Limited::new(req.into_body(), 256 * 1024).collect();
        let Ok(Ok(data)) = tokio::time::timeout(Duration::from_secs(5), read).await else {
            return error(StatusCode::PAYLOAD_TOO_LARGE);
        };
        let entry = serde_json::from_slice(&data.to_bytes())
            .ok()
            .and_then(|row| super::har::parse(&row, "Browser").ok());
        let Some(entry) = entry.filter(|e| {
            e.url
                .strip_prefix(&self.origin)
                .is_some_and(|s| s.starts_with('/'))
        }) else {
            return error(StatusCode::BAD_REQUEST);
        };
        self.log.push(entry);
        error(StatusCode::NO_CONTENT)
    }
    fn source(&self) -> &'static str {
        match &self.proxy {
            Some(p) if p.peer.is_loopback() => "Proxy",
            Some(_) => "Mobile",
            None if self.prefix.is_empty() => "Live",
            None => "Mobile",
        }
    }
    async fn forward(self: Arc<Self>, mut req: Request<Incoming>, slot: &Slot) -> Response<Stream> {
        let Some(client) = &self.client else {
            return self.browser(req).await;
        };
        if let Some(proxy) = &self.proxy {
            if !proxy.allows(&req) {
                return error(StatusCode::FORBIDDEN);
            }
            if req.method() == Method::CONNECT {
                return proxy.connect(req, &self, slot).await;
            }
        }
        let ws = if let Some(protocol) = req.headers().get(header::UPGRADE) {
            if !protocol.as_bytes().eq_ignore_ascii_case(b"websocket")
                || req.method() != Method::GET
                || !req.body().is_end_stream()
                || !req.headers().contains_key(header::SEC_WEBSOCKET_KEY)
                || req
                    .headers()
                    .get(header::SEC_WEBSOCKET_VERSION)
                    .is_none_or(|v| v != "13")
            {
                return error(StatusCode::FORBIDDEN);
            }
            Some(hyper::upgrade::on(&mut req))
        } else {
            None
        };
        let (mut parts, body) = req.into_parts();
        let valid = |h: &str| h == self.host || h.eq_ignore_ascii_case(&self.local);
        if self.proxy.is_none()
            && (!parts
                .headers
                .get(header::HOST)
                .and_then(|h| h.to_str().ok())
                .is_some_and(valid)
                || parts.uri.authority().is_some()
                || parts.method == Method::CONNECT
                || parts.headers.contains_key(header::ORIGIN)
                    && !parts.headers[header::ORIGIN]
                        .to_str()
                        .is_ok_and(|v| v.split_once("://").is_some_and(|(_, host)| valid(host))))
        {
            return error(StatusCode::FORBIDDEN);
        }
        let path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
        let Some(path) = path.strip_prefix(&self.prefix) else {
            return error(StatusCode::FORBIDDEN);
        };
        if !self.prefix.is_empty() {
            parts.headers.remove(header::REFERER);
        }
        if !path.starts_with('/') || path.contains('\\') {
            return error(StatusCode::BAD_REQUEST);
        }
        let mut target = String::with_capacity(self.origin.len() + path.len());
        target.push_str(&self.origin);
        target.push_str(path);
        let Ok(url) = Url::parse(&target) else {
            return error(StatusCode::BAD_REQUEST);
        };
        strip_hop(&mut parts.headers);
        parts.headers.remove(header::HOST);
        parts.headers.insert(
            header::ACCEPT_ENCODING,
            header::HeaderValue::from_static("identity"),
        );
        let mut captured = headers(&parts.headers);
        let encoded = parts.headers.contains_key(header::CONTENT_ENCODING);
        if ws.is_some() {
            parts.headers.insert(
                header::CONNECTION,
                header::HeaderValue::from_static("Upgrade"),
            );
            parts.headers.insert(
                header::UPGRADE,
                header::HeaderValue::from_static("websocket"),
            );
            parts.headers.remove(header::SEC_WEBSOCKET_EXTENSIONS);
        }
        let mut request = reqwest::Request::new(parts.method.clone(), url.clone());
        *request.headers_mut() = parts.headers;
        let upload = if body.is_end_stream() {
            captured.omitted = encoded;
            None
        } else {
            let len = body.size_hint().exact();
            let upload = Arc::new(Mutex::new(Sample {
                skip: encoded || len.is_some_and(|n| n > BODY_LIMIT as u64),
                ..Default::default()
            }));
            let sample = upload.clone();
            *request.body_mut() = Some(reqwest::Body::wrap(body.map_frame(move |f| {
                if let Some(data) = f.data_ref() {
                    let mut s = sample.lock().unwrap();
                    s.add(data);
                    s.complete = len.is_none_or(|n| n == s.bytes);
                }
                f
            })));
            Some(upload)
        };
        let mut record = Box::new(Record {
            state: self.clone(),
            start: Instant::now(),
            method: parts.method,
            url: Some(url),
            request: captured,
            upload,
            status: 502,
            response: Message::default(),
            download: Sample::default(),
            expected: None,
            events: None,
        });
        let Ok(res) = client.execute(request).await else {
            return error(StatusCode::BAD_GATEWAY);
        };
        if res.status() == StatusCode::SWITCHING_PROTOCOLS {
            let Some(downstream) = ws else {
                return error(StatusCode::BAD_GATEWAY);
            };
            if res.headers().contains_key(header::SEC_WEBSOCKET_EXTENSIONS)
                || res
                    .headers()
                    .get(header::UPGRADE)
                    .is_none_or(|v| !v.as_bytes().eq_ignore_ascii_case(b"websocket"))
                || !res.headers().contains_key(header::SEC_WEBSOCKET_ACCEPT)
            {
                return error(StatusCode::BAD_GATEWAY);
            }
            let Some(timeline) = Timeline::new(&self.log, self.source(), res.url().as_str(), 101)
            else {
                return error(StatusCode::BAD_GATEWAY);
            };
            let mut reply = error(StatusCode::SWITCHING_PROTOCOLS);
            *reply.headers_mut() = res.headers().clone();
            strip_hop(reply.headers_mut());
            reply.headers_mut().remove(header::CONTENT_LENGTH);
            reply.headers_mut().insert(
                header::CONNECTION,
                header::HeaderValue::from_static("Upgrade"),
            );
            reply.headers_mut().insert(
                header::UPGRADE,
                header::HeaderValue::from_static("websocket"),
            );
            record.status = 101;
            record.response = headers(reply.headers());
            *slot.lock().unwrap() = Some(Upgrade::Socket(
                downstream,
                Box::new(res),
                Box::new(timeline),
                record.start,
            ));
            return reply;
        }
        if !res.headers().contains_key(header::CONTENT_ENCODING)
            && res
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| {
                    v.split(';')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .eq_ignore_ascii_case("text/event-stream")
                })
            && let Some(timeline) = Timeline::new(
                &self.log,
                self.source(),
                res.url().as_str(),
                res.status().as_u16(),
            )
        {
            record.events = Some(Box::new(EventReader::new(timeline)));
        }
        let (mut parts, body) = Response::<reqwest::Body>::from(res).into_parts();
        strip_hop(&mut parts.headers);
        record.status = parts.status.as_u16();
        record.response = headers(&parts.headers);
        record.expected = body.size_hint().exact();
        record.download.skip = record.events.is_some()
            || parts.headers.contains_key(header::CONTENT_ENCODING)
            || record.expected.is_some_and(|n| n > BODY_LIMIT as u64);
        Response::from_parts(
            parts,
            Stream {
                body,
                record: Some(record),
            },
        )
    }
    async fn serve(self: Arc<Self>, io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {
        let upgrade = Slot::default();
        let service = service_fn(|req| {
            let slot = &upgrade;
            let state = self.clone();
            async move { Ok::<_, Infallible>(state.forward(req, slot).await) }
        });
        let _ = http1::Builder::new()
            .timer(TokioTimer::new())
            .max_buf_size(32768)
            .header_read_timeout(Duration::from_secs(20))
            .serve_connection(TokioIo::new(io), service)
            .with_upgrades()
            .await;
        if let Some(upgrade) = upgrade.into_inner().unwrap() {
            upgrade.run().await;
        }
    }
}
pub struct Server {
    pub url: String,
    pub upstream: String,
    stop: Option<oneshot::Sender<()>>,
    ended: mpsc::Receiver<()>,
}
impl Server {
    pub fn start(
        rt: &tokio::runtime::Runtime,
        log: Log,
        upstream: &str,
        port: u16,
        mode: Mode,
        identity: Option<(&Path, &Path)>,
    ) -> Result<Self> {
        let upstream = origin(upstream)?;
        let proxy = if let Mode::Forward(peer) = mode {
            if identity.is_some() {
                return Err("正向代理不使用服务证书".into());
            }
            Some(Destination::new(&upstream, peer)?)
        } else {
            None
        };
        let accept = identity.map(|(cert, key)| tls(cert, key)).transpose()?;
        let ip = match mode {
            Mode::Forward(peer) => proxy::bind_ip(peer)?,
            Mode::Mobile(ip) if ip.is_private() => ip,
            Mode::Mobile(_) => return Err("请选择电脑的局域网 IPv4 地址".into()),
            _ => Ipv4Addr::LOCALHOST,
        };
        let prefix = if matches!(mode, Mode::Local | Mode::Forward(_)) {
            String::new()
        } else {
            format!("/{}", wingapi_domain::api::id("pair"))
        };
        let listener = TcpListener::bind((ip, port)).map_err(|_| "本机端口不可用")?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let local = format!("localhost:{}", addr.port());
        let scheme = if accept.is_some() { "https" } else { "http" };
        let url = format!("{scheme}://{addr}");
        if upstream == url
            || upstream == format!("{scheme}://{local}")
            || proxy.is_some()
                && (upstream == format!("https://{addr}") || upstream == format!("https://{local}"))
        {
            return Err("上游不能指向抓包端口".into());
        }
        let url = if matches!(mode, Mode::Browser) {
            format!("{url}{prefix}#{upstream}")
        } else {
            format!("{url}{prefix}")
        };
        let client = if matches!(mode, Mode::Browser) {
            None
        } else {
            Some(
                Client::builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .no_gzip()
                    .no_brotli()
                    .no_deflate()
                    .tls_built_in_native_certs(upstream.starts_with("https:"))
                    .connect_timeout(Duration::from_secs(10))
                    .read_timeout(Duration::from_secs(120))
                    .retry(reqwest::retry::never())
                    .build()
                    .map_err(|_| "无法初始化上游连接池")?,
            )
        };
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let _guard = rt.enter();
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let state = Arc::new(State {
            log,
            origin: upstream.clone(),
            host: addr.to_string(),
            local,
            client,
            prefix,
            proxy,
        });
        let (tx, mut rx) = oneshot::channel();
        let (done, ended) = mpsc::channel();
        rt.spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    _ = &mut rx => break,
                    _ = clients.join_next(), if !clients.is_empty() => {},
                    conn = listener.accept(), if clients.len() < 128 => {
                        let Ok((socket, remote)) = conn else {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            continue;
                        };
                        if let Some(p) = &state.proxy && remote.ip() != p.peer {
                            continue;
                        }
                        let _ = socket.set_nodelay(true);
                        let state = state.clone();
                        let tls = accept.clone();
                        clients.spawn(async move {
                            if let Some(tls) = tls {
                                let handshake = tokio::time::timeout(Duration::from_secs(10), tls.accept(socket));
                                if let Ok(Ok(io)) = handshake.await {
                                    state.serve(io).await;
                                }
                            } else {
                                state.serve(socket).await;
                            }
                        });
                    }
                }
            }
            drop(listener);
            clients.shutdown().await;
            let _ = done.send(());
        });
        Ok(Self {
            url,
            upstream,
            stop: Some(tx),
            ended,
        })
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        drop(self.stop.take());
        let _ = self.ended.recv_timeout(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_single_and_split_frames_obey_the_same_rules() {
        let raw = Bytes::from_static(br#"{"token":"private","id":3}"#);
        for split in 0..=raw.len() {
            let mut sample = Sample::default();
            sample.add(&raw.slice(..split));
            sample.add(&raw.slice(split..));
            sample.complete = true;
            let mut msg = Message::default();
            sample.finish(&mut msg);
            assert!(!msg.omitted);
            assert_eq!(msg.bytes, raw.len() as u64);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&msg.body).unwrap(),
                serde_json::json!({"id":3,"token":"[redacted]"})
            );
        }
        let mut sample = Sample::default();
        sample.add(&raw);
        assert!(sample.buf.is_empty());
        assert_eq!(sample.first.as_ptr(), raw.as_ptr());
        let mut msg = Message::default();
        sample.finish(&mut msg);
        assert!(msg.omitted);
        sample.add(&Bytes::from(vec![0; BODY_LIMIT]));
        sample.complete = true;
        let mut msg = Message::default();
        sample.finish(&mut msg);
        assert!(msg.omitted && msg.body.is_empty());
        assert_eq!(msg.bytes, (BODY_LIMIT + raw.len()) as u64);
    }
}
