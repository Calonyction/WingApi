//! 仅为显式指定的设备和测试来源提供正向代理。HTTPS 只转发密文。
use super::*;
use crate::capture::Timeline;
use futures_util::{SinkExt, StreamExt};
use std::net::{IpAddr, UdpSocket};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message as FrameMessage,
        protocol::{Role, WebSocketConfig},
    },
};

pub(super) fn bind_ip(peer: Ipv4Addr) -> Result<Ipv4Addr> {
    if peer == Ipv4Addr::LOCALHOST {
        return Ok(peer);
    }
    if !peer.is_private() {
        return Err("请填写手机在当前 Wi-Fi 下的私网 IPv4".into());
    }
    // 只查询系统路由，不向设备发送探测数据。
    let route = || -> std::io::Result<IpAddr> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.connect((peer, 9))?;
        Ok(socket.local_addr()?.ip())
    };
    match route() {
        Ok(IpAddr::V4(ip)) if ip.is_private() && ip != peer => Ok(ip),
        _ => Err("请检查手机 IP，并确认电脑和手机连接同一局域网".into()),
    }
}

pub(super) struct Destination {
    pub peer: Ipv4Addr,
    authority: String,
    explicit: String,
    tls: bool,
}
impl Destination {
    pub fn new(origin: &str, peer: Ipv4Addr) -> Result<Self> {
        let url = Url::parse(origin).map_err(|_| "地址无效")?;
        let host = url.host_str().ok_or("请填写测试服务主机")?;
        let port = url
            .port_or_known_default()
            .filter(|p| *p != 0)
            .ok_or("端口无效")?;
        Ok(Self {
            peer,
            authority: origin[url.scheme().len() + 3..].into(),
            explicit: format!("{host}:{port}"),
            tls: url.scheme() == "https",
        })
    }
    pub fn allows(&self, req: &Request<Incoming>) -> bool {
        let matches = |v: &str| {
            v.eq_ignore_ascii_case(&self.explicit) || v.eq_ignore_ascii_case(&self.authority)
        };
        let uri = req.uri();
        if !req
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .is_some_and(matches)
        {
            return false;
        }
        if self.tls {
            return req.method() == Method::CONNECT
                && uri.scheme().is_none()
                && uri
                    .authority()
                    .is_some_and(|a| a.as_str().eq_ignore_ascii_case(&self.explicit))
                && req.body().is_end_stream();
        }
        req.method() != Method::CONNECT
            && uri.scheme_str() == Some("http")
            && uri.authority().is_some_and(|a| matches(a.as_str()))
    }
    pub async fn connect(
        &self,
        mut req: Request<Incoming>,
        state: &State,
        slot: &Slot,
    ) -> Response<Stream> {
        let start = Instant::now();
        let result =
            tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(&self.explicit)).await;
        let status = if result.as_ref().is_ok_and(|r| r.is_ok()) {
            StatusCode::OK
        } else {
            StatusCode::BAD_GATEWAY
        };
        if let Ok(entry) = Entry::new(
            state.source(),
            "TLS",
            &state.origin,
            status.as_u16(),
            start.elapsed().as_millis() as u64,
            Message::default(),
            Message::default(),
        ) {
            state.log.push(entry);
        }
        if let Ok(Ok(socket)) = result {
            let _ = socket.set_nodelay(true);
            *slot.lock().unwrap() = Some(Upgrade::Tunnel(hyper::upgrade::on(&mut req), socket));
        }
        error(status)
    }
}

// 升级后的连接仍由原来的连接任务负责。停止会话会一起关闭它们。
pub(super) type Slot = Mutex<Option<Upgrade>>;
pub(super) enum Upgrade {
    Tunnel(hyper::upgrade::OnUpgrade, TcpStream),
    Socket(
        hyper::upgrade::OnUpgrade,
        Box<reqwest::Response>,
        Box<Timeline>,
        Instant,
    ),
}
impl Upgrade {
    pub async fn run(self) {
        match self {
            Self::Tunnel(downstream, mut server) => {
                if let Ok(client) = downstream.await {
                    let _ =
                        tokio::io::copy_bidirectional(&mut TokioIo::new(client), &mut server).await;
                }
            }
            Self::Socket(downstream, upstream, mut timeline, start) => {
                let (Ok(client), Ok(server)) = tokio::join!(downstream, upstream.upgrade()) else {
                    return;
                };
                let config = WebSocketConfig::default()
                    .read_buffer_size(16384)
                    .write_buffer_size(16384)
                    .max_message_size(Some(16 << 20))
                    .max_frame_size(Some(16 << 20));
                let mut client = WebSocketStream::from_raw_socket(
                    TokioIo::new(client),
                    Role::Server,
                    Some(config),
                )
                .await;
                let mut server =
                    WebSocketStream::from_raw_socket(server, Role::Client, Some(config)).await;
                loop {
                    let (sent, item) = tokio::select! {
                        m = client.next() => (true, m),
                        m = server.next() => (false, m),
                    };
                    let Some(Ok(msg)) = item else {
                        break;
                    };
                    match &msg {
                        FrameMessage::Text(s) => timeline.websocket(
                            sent,
                            start.elapsed().as_millis() as u64,
                            Some(s.as_bytes()),
                            s.len(),
                        ),
                        FrameMessage::Binary(b) => timeline.websocket(
                            sent,
                            start.elapsed().as_millis() as u64,
                            None,
                            b.len(),
                        ),
                        FrameMessage::Ping(_) | FrameMessage::Pong(_) => continue,
                        _ => {}
                    }
                    let closing = msg.is_close();
                    let result = if sent {
                        server.send(msg).await
                    } else {
                        client.send(msg).await
                    };
                    if closing || result.is_err() {
                        break;
                    }
                }
            }
        }
    }
}
