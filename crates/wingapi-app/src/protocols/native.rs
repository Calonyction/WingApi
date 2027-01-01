//! 连接仅在点击后创建。任务和有界队列跟随面板释放，网络事件按批次交给界面。
use crate::api::{Result, Vars, certificates, expand_protocol, proxy};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::mpsc,
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, pki_types::ServerName},
};
use tokio_tungstenite::{
    client_async_with_config,
    tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig},
};
use url::Url;

#[derive(Clone, Default)]
pub struct Network {
    pub proxy: Option<Arc<proxy::Route>>,
    pub certs: Option<certificates::Bindings>,
    pub vars: Vars,
}

pub const LIMIT: usize = 1024 * 1024;
pub(super) const CONNECT: Duration = Duration::from_secs(15);
pub(super) const LOG: usize = 8192;

pub enum Target {
    WebSocket(String),
    Grpc(super::grpc::Config),
}
pub enum Command {
    Data { text: String, hex: bool, end: bool },
    End,
}
pub struct Worker {
    pub send: mpsc::Sender<Command>,
    pub receive: mpsc::Receiver<String>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type Observer = Box<dyn Fn(bool, bool, &str) + Send + Sync>;
pub(super) enum Events {
    Desktop(
        mpsc::Sender<String>,
        Box<dyn Fn() + Send + Sync>,
        Option<crate::capture::Log>,
    ),
    Observe(Observer),
}
impl Events {
    pub async fn message(&self, sent: bool, hex: bool, text: &str) {
        if let Self::Observe(observe) = self {
            observe(sent, hex, text);
        } else {
            let label = match (sent, hex) {
                (true, false) => "→",
                (true, true) => "→ HEX",
                (false, false) => "←",
                (false, true) => "← HEX",
            };
            self.log(label, text).await;
        }
    }
    pub async fn log(&self, kind: &str, text: &str) {
        let (send, wake) = match self {
            Self::Observe(_) => return,
            Self::Desktop(send, wake, _) => (send, wake),
        };
        let mut line = format!(
            "{kind}  {}",
            &text[..text.floor_char_boundary(LOG.min(text.len()))]
        );
        if text.len() > LOG {
            line.push_str("… [截断]")
        }
        if send.send(line).await.is_ok() {
            wake();
        }
    }
}

pub fn launch_with(
    url: String,
    target: Target,
    network: Network,
    wake: impl Fn() + Send + Sync + 'static,
) -> Result<Worker> {
    launch_captured(url, target, network, None, wake)
}

pub fn launch_captured(
    url: String,
    target: Target,
    network: Network,
    capture: Option<crate::capture::Log>,
    wake: impl Fn() + Send + Sync + 'static,
) -> Result<Worker> {
    let (send, commands) = mpsc::channel(8);
    let (output, receive) = mpsc::channel(64);
    let task = crate::http_runtime()?.spawn(async move {
        let events = Events::Desktop(
            output,
            Box::new(wake),
            capture.filter(|_| !url.contains("{{")),
        );
        let result = run(&url, target, commands, &events, &network).await;
        events
            .log("■", &result.unwrap_or_else(|e| format!("错误 · {e}")))
            .await;
        if let Events::Desktop(send, wake, _) = events {
            drop(send);
            wake();
        }
    });
    Ok(Worker {
        send,
        receive,
        task,
    })
}

pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

fn tls(
    h2: bool,
    profile: Option<(&certificates::Profile, &certificates::Bindings)>,
) -> Result<Arc<ClientConfig>> {
    use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
    static CONFIGS: [OnceLock<Result<Arc<ClientConfig>>>; 2] = [OnceLock::new(), OnceLock::new()];
    static ROOTS: OnceLock<RootCertStore> = OnceLock::new();
    let build = || {
        let mut roots = ROOTS
            .get_or_init(|| {
                let mut roots = RootCertStore::empty();
                roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
                roots
            })
            .clone();
        let mut identity = None;
        if let Some((p, b)) = profile {
            p.check_time()?;
            let (ca, chain) = p.pem();
            for cert in CertificateDer::pem_slice_iter(ca.as_bytes()) {
                roots
                    .add(cert.map_err(|_| "CA 证书格式错误")?)
                    .map_err(|_| "CA 证书无效")?;
            }
            if !chain.is_empty() {
                let key = (b.load_key)(p.key_id.as_deref().ok_or("缺少客户端私钥")?)?;
                identity = Some((
                    CertificateDer::pem_slice_iter(chain.as_bytes())
                        .collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|_| "证书格式错误")?,
                    PrivateKeyDer::from_pem_slice(&key).map_err(|_| "私钥格式错误")?,
                ));
            }
        }
        if roots.is_empty() {
            return Err("无法加载系统根证书".into());
        }
        #[allow(deprecated)]
        let provider = tokio_rustls::rustls::crypto::ring::default_provider();
        let builder = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .map_err(|_| "TLS 配置无效")?
            .with_root_certificates(roots);
        let mut config = match identity {
            Some((chain, key)) => builder
                .with_client_auth_cert(chain, key)
                .map_err(|_| "客户端证书或私钥无效")?,
            None => builder.with_no_client_auth(),
        };
        if h2 {
            config.alpn_protocols = vec![b"h2".to_vec()]
        }
        Ok(Arc::new(config))
    };
    if profile.is_some() {
        build()
    } else {
        CONFIGS[h2 as usize].get_or_init(build).clone()
    }
}

pub(super) async fn tls_config(
    url: &Url,
    h2: bool,
    certs: Option<certificates::Bindings>,
) -> Result<Arc<ClientConfig>> {
    let url = url.clone();
    tokio::task::spawn_blocking(move || {
        let profile = certs.as_ref().and_then(|b| {
            certificates::lookup(&b.rules, &url)
                .filter(|(_, p)| p.enabled)
                .map(|(_, p)| (p, b))
        });
        tls(h2, profile)
    })
    .await
    .map_err(|_| "加载证书中断")?
}

async fn secure(
    socket: Box<dyn Io>,
    url: &Url,
    h2: bool,
    certs: Option<certificates::Bindings>,
) -> Result<Box<dyn Io>> {
    let host = url.host_str().ok_or("缺少主机")?.trim_matches(['[', ']']);
    let name = ServerName::try_from(host.to_owned()).map_err(|_| "TLS 主机名无效")?;
    let config = tls_config(url, h2, certs).await?;
    let stream = TlsConnector::from(config)
        .connect(name, socket)
        .await
        .map_err(|_| "TLS 握手失败，请检查证书和主机名")?;
    if h2 && stream.get_ref().1.alpn_protocol() != Some(b"h2") {
        return Err("服务端未协商 HTTP/2".into());
    }
    Ok(Box::new(stream))
}

pub async fn connect(url: &Url, h2: bool, network: &Network) -> Result<Box<dyn Io>> {
    let mut target = url.clone();
    let scheme = match url.scheme() {
        "wss" => "https",
        "ws" => "http",
        s => s,
    };
    target.set_scheme(scheme).map_err(|_| "协议无效")?;
    let via = network
        .proxy
        .as_ref()
        .map(|r| r.endpoint(&target))
        .transpose()?
        .flatten();
    let dest = via.as_ref().map_or(&target, |(proxy, _)| proxy);
    let host = dest.host_str().ok_or("缺少主机")?.trim_matches(['[', ']']);
    let port = dest.port_or_known_default().ok_or("缺少端口")?;
    let tcp = TcpStream::connect((host, port))
        .await
        .map_err(|_| "连接失败，请检查主机和端口")?;
    let _ = tcp.set_nodelay(true);
    let mut socket: Box<dyn Io> = Box::new(tcp);
    if let Some((proxy, auth)) = via {
        // 代理层只信任系统证书，认证头只写入 CONNECT。
        if proxy.scheme() == "https" {
            socket = secure(socket, &proxy, false, None).await?;
        }
        let addr = format!(
            "{}:{}",
            target.host_str().ok_or("缺少主机")?,
            target.port_or_known_default().ok_or("缺少端口")?
        );
        let mut request = format!("CONNECT {addr} HTTP/1.1\r\nHost: {addr}\r\n");
        if let Some(auth) = auth {
            request.push_str("Proxy-Authorization: ");
            request.push_str(auth.to_str().map_err(|_| "代理认证无效")?);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");
        socket
            .write_all(request.as_bytes())
            .await
            .map_err(|_| "代理连接失败")?;
        let mut reply = Vec::with_capacity(1024);
        let mut chunk = [0; 1024];
        while !reply.ends_with(b"\r\n\r\n") {
            let n = socket.read(&mut chunk).await.map_err(|_| "代理握手失败")?;
            if n == 0 || reply.len() + n > 16384 {
                return Err("代理响应无效".into());
            }
            reply.extend_from_slice(&chunk[..n]);
        }
        if !reply.starts_with(b"HTTP/1.1 200 ") && !reply.starts_with(b"HTTP/1.0 200 ") {
            return Err("代理拒绝 CONNECT，请检查认证与目标端口".into());
        }
    }
    if scheme == "https" {
        secure(socket, &target, h2, network.certs.clone()).await
    } else {
        Ok(socket)
    }
}

pub(super) fn address(raw: &str, network: &Network) -> Result<Url> {
    let raw = expand_protocol(raw, &network.vars)?;
    if raw.len() > 16384 {
        return Err("连接地址过长".into());
    }
    let url = Url::parse(raw.trim()).map_err(|_| "请输入完整连接地址")?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !url.has_host()
    {
        return Err("连接地址不能包含用户信息或片段".into());
    }
    Ok(url)
}

pub(super) async fn run(
    raw: &str,
    target: Target,
    commands: mpsc::Receiver<Command>,
    events: &Events,
    network: &Network,
) -> Result<String> {
    let url = address(raw, network)?;
    match target {
        Target::Grpc(config) => super::grpc::call(url, config, commands, events, network).await,
        Target::WebSocket(protocol) => {
            websocket(
                url,
                expand_protocol(&protocol, &network.vars)?,
                commands,
                events,
                network,
            )
            .await
        }
    }
}
pub(super) fn unhex(text: &str) -> Result<Bytes> {
    let mut bytes = Vec::with_capacity(text.len() / 2);
    let mut high = None;
    for c in text.chars().filter(|c| !c.is_ascii_whitespace()) {
        let n = c.to_digit(16).ok_or("请输入十六进制数据")? as u8;
        if let Some(h) = high.take() {
            bytes.push(h | n)
        } else {
            high = Some(n << 4)
        }
    }
    if high.is_some() {
        return Err("需要偶数位十六进制数据".into());
    }
    Ok(bytes.into())
}
pub(super) fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len().min(LOG / 2 + 1) * 2);
    for b in bytes.iter().take(LOG / 2 + 1) {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 15) as usize] as char);
    }
    out
}

pub(super) type Socket = tokio_tungstenite::WebSocketStream<Box<dyn Io>>;

pub(super) async fn open_websocket(
    url: &Url,
    request: http::Request<()>,
    network: &Network,
) -> Result<Socket> {
    let limits = WebSocketConfig::default()
        .max_message_size(Some(LIMIT))
        .max_frame_size(Some(LIMIT))
        .read_buffer_size(16384)
        .write_buffer_size(16384)
        .max_write_buffer_size(LIMIT + 32768);
    timeout(CONNECT, async {
        let stream = connect(url, false, network).await?;
        client_async_with_config(request, stream, Some(limits))
            .await
            .map_err(|_| String::from("WebSocket 握手失败，请检查地址和子协议"))
            .map(|(socket, _)| socket)
    })
    .await
    .map_err(|_| "握手超时")?
}

async fn websocket(
    url: Url,
    protocol: String,
    mut commands: mpsc::Receiver<Command>,
    events: &Events,
    network: &Network,
) -> Result<String> {
    if !matches!(url.scheme(), "ws" | "wss") {
        return Err("请输入 ws:// 或 wss:// 地址".into());
    }
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| "WebSocket 地址无效")?;
    if !protocol.is_empty() {
        if protocol.len() > 255 || http::HeaderName::from_bytes(protocol.as_bytes()).is_err() {
            return Err("请输入单个有效子协议".into());
        }
        request.headers_mut().insert(
            "sec-websocket-protocol",
            protocol.parse().map_err(|_| "子协议无效")?,
        );
    }
    let start = std::time::Instant::now();
    let mut socket = open_websocket(&url, request, network).await?;
    let mut timeline = match events {
        Events::Desktop(_, _, Some(log)) => {
            crate::capture::Timeline::new(log, "WingApi", url.as_str(), 101)
        }
        _ => None,
    };
    let mut record = |sent, msg: &Message| {
        if let Some(log) = &mut timeline {
            let data = if let Message::Text(text) = msg {
                Some(text.as_bytes())
            } else {
                None
            };
            log.websocket(sent, start.elapsed().as_millis() as u64, data, msg.len());
        }
    };
    events.log("●", "已连接 WebSocket").await;
    loop {
        tokio::select! {
            cmd=commands.recv()=>{
                let Some(Command::Data{text,hex,..})=cmd else{break};
                let preview=text[..text.floor_char_boundary(text.len().min(LOG+4))].to_owned();
                let templated=text.contains("{{");
                let text=expand_protocol(&text,&network.vars)?;
                if text.len()>LIMIT {return Err("消息超过 1 MiB".into());}
                let msg=if hex {
                    match unhex(&text){Ok(b)=>Message::Binary(b),Err(e)=>{events.log("错误",&e).await;continue}}
                }else{Message::Text(text.into())};
                let captured = (!templated && matches!(events, Events::Desktop(_, _, Some(_)))).then(|| msg.clone());
                timeout(CONNECT,socket.send(msg)).await.map_err(|_|"发送超时")?.map_err(|_|"WebSocket 发送失败")?;
                if let Some(msg) = captured { record(true, &msg); }
                events.message(true,hex,&preview).await;
            },
            incoming=socket.next()=>match incoming {
                Some(Ok(msg @ (Message::Text(_) | Message::Binary(_)))) => {
                    record(false, &msg);
                    match msg {
                        Message::Text(t) => events.message(false,false,&t).await,
                        Message::Binary(b) => events.message(false,true,&hex(&b)).await,
                        _ => unreachable!(),
                    }
                },
                Some(Ok(Message::Close(frame)))=>{
                    let _=socket.flush().await;
                    return Ok(frame.map_or("连接已关闭".into(),|f|format!("连接已关闭 {f}")));
                },
                Some(Ok(_))=>{},
                Some(Err(_))=>return Err("WebSocket 连接异常或消息超过 1 MiB".into()),
                None=>break
            }
        }
    }
    Ok("连接已关闭".into())
}
