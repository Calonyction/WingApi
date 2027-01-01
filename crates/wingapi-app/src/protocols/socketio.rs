//! Socket.IO v3/v4，直接使用 Engine.IO 4 的 WebSocket 传输。每个调试会话一个命名空间。
use super::{
    live::{Command, Feed},
    native::{self, CONNECT, LIMIT, Network, Socket},
};
use crate::api::{Result, expand_protocol};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::Value;
use std::time::Duration;
use tokio::{
    sync::mpsc,
    time::{Instant, timeout, timeout_at},
};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
use url::Url;

#[derive(Clone)]
pub struct Config {
    pub path: String,
    pub namespace: String,
    pub auth: String,
    pub headers: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            path: "/socket.io/".into(),
            namespace: "/".into(),
            auth: String::new(),
            headers: String::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Open {
    sid: String,
    ping_interval: u32,
    ping_timeout: u32,
}

async fn write(ws: &mut Socket, data: String) -> Result<()> {
    if data.len() > LIMIT {
        return Err("消息超过 1 MiB".into());
    }
    timeout(CONNECT, ws.send(Message::Text(data.into())))
        .await
        .map_err(|_| "Socket.IO 发送超时")?
        .map_err(|_| "Socket.IO 发送失败".into())
}

async fn read(
    ws: &mut Socket,
    deadline: Instant,
) -> Result<tokio_tungstenite::tungstenite::Utf8Bytes> {
    loop {
        match timeout_at(deadline, ws.next())
            .await
            .map_err(|_| "Socket.IO 握手或心跳超时")?
        {
            Some(Ok(Message::Text(t))) => return Ok(t),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(Message::Binary(_))) => return Err("暂不支持二进制 Socket.IO 事件".into()),
            _ => return Err("Socket.IO 连接中断".into()),
        }
    }
}

fn emit(event: &str, data: &str, prefix: &str, id: &str, net: &Network) -> Result<String> {
    let event = expand_protocol(event, &net.vars)?;
    if event.is_empty()
        || event.len() > 256
        || matches!(
            event.as_str(),
            "connect"
                | "disconnect"
                | "connect_error"
                | "disconnecting"
                | "newListener"
                | "removeListener"
        )
    {
        return Err("请检查事件名称".into());
    }
    let name = serde_json::to_string(&event).map_err(|_| "事件名称无效")?;
    let mut frame = format!("42{prefix}{id}[{name}");
    if !data.is_empty() {
        let data = expand_protocol(data, &net.vars)?;
        frame.push(',');
        if serde_json::from_str::<Value>(&data).is_ok() {
            frame.push_str(&data);
        } else if data.trim_start().starts_with(['{', '[', '"']) {
            return Err("事件 JSON 格式错误".into());
        } else {
            frame.push_str(&serde_json::to_string(&data).map_err(|_| "消息格式错误")?);
        }
    }
    frame.push(']');
    if frame.len() > LIMIT {
        return Err("消息超过 1 MiB".into());
    }
    Ok(frame)
}

pub(super) async fn session(
    mut url: Url,
    cfg: &Config,
    net: &Network,
    commands: &mut mpsc::Receiver<Command>,
    feed: &Feed,
) -> Result<String> {
    let scheme = match url.scheme() {
        "ws" | "http" => "ws",
        "wss" | "https" => "wss",
        _ => return Ok("请输入 HTTP 或 WebSocket 地址".into()),
    };
    url.set_scheme(scheme).map_err(|_| "Socket.IO 地址无效")?;
    let path = expand_protocol(&cfg.path, &net.vars)?;
    let ns = expand_protocol(&cfg.namespace, &net.vars)?;
    if !path.starts_with('/')
        || path.contains(['?', '#'])
        || !ns.starts_with('/')
        || ns.contains([',', '?', '#'])
        || ns.len() > 1024
    {
        return Ok("请检查 Socket.IO Path 和 Namespace".into());
    }
    let prefix = if ns == "/" {
        String::new()
    } else {
        format!("{ns},")
    };
    if url.path() != "/" && url.path() != path {
        return Ok("请在 Path 中设置连接路径，在 Namespace 中设置命名空间".into());
    }
    url.set_path(&path);
    if url
        .query_pairs()
        .any(|(k, _)| matches!(&*k, "transport" | "EIO" | "sid"))
    {
        return Ok("请移除保留的 Engine.IO 参数".into());
    }
    url.query_pairs_mut()
        .append_pair("EIO", "4")
        .append_pair("transport", "websocket");
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| "Socket.IO 地址无效")?;
    if !cfg.headers.trim().is_empty() {
        let headers: std::collections::BTreeMap<String, String> =
            serde_json::from_str(&cfg.headers).map_err(|_| "请求头必须是 JSON 字符串对象")?;
        for (name, value) in headers {
            let key = http::HeaderName::from_bytes(name.as_bytes()).map_err(|_| "请求头无效")?;
            if request.headers().contains_key(&key)
                || key.as_str().starts_with("sec-websocket-")
                || matches!(
                    key.as_str(),
                    "content-length" | "transfer-encoding" | "proxy-authorization"
                )
            {
                return Ok("不能覆盖握手保留请求头".into());
            }
            request.headers_mut().insert(
                key,
                expand_protocol(&value, &net.vars)?
                    .parse()
                    .map_err(|_| "请求头无效")?,
            );
        }
    }
    let auth = expand_protocol(cfg.auth.trim(), &net.vars)?;
    if !auth.is_empty() && !matches!(serde_json::from_str::<Value>(&auth), Ok(Value::Object(_))) {
        return Ok("Auth 必须是 JSON 对象".into());
    }
    let mut ws = native::open_websocket(&url, request, net).await?;
    let handshake = Instant::now() + CONNECT;
    let first = read(&mut ws, handshake).await?;
    let open: Open = serde_json::from_str(first.strip_prefix('0').ok_or("需要 Engine.IO 4 握手")?)
        .map_err(|_| "Engine.IO 握手无效")?;
    if open.sid.is_empty() || open.ping_interval == 0 || open.ping_timeout == 0 {
        return Ok("Engine.IO 握手无效".into());
    }
    let interval =
        Duration::from_millis(u64::from(open.ping_interval) + u64::from(open.ping_timeout));
    write(&mut ws, format!("40{prefix}{auth}")).await?;
    let mut deadline = Instant::now() + interval;
    let mut ready = false;
    let mut seq = 0u64;
    loop {
        let until = if ready {
            deadline
        } else {
            deadline.min(handshake)
        };
        let frame = tokio::select! {
            cmd = commands.recv(), if ready => {
                let Some(Command::Emit { event, data, ack }) = cmd else {
                    return Ok("已断开".into());
                };
                let id = if ack {
                    seq += 1;
                    seq.to_string()
                } else {
                    String::new()
                };
                match emit(&event, &data, &prefix, &id, net) {
                    Ok(packet) => {
                        write(&mut ws, packet).await?;
                        feed.log(&format!("→ {event} {id}"), &data);
                    }
                    Err(err) => feed.log("×", &err),
                }
                continue;
            }
            incoming = read(&mut ws, until) => incoming?,
        };
        if let Some(ping) = frame.strip_prefix('2') {
            deadline = Instant::now() + interval;
            write(&mut ws, format!("3{ping}")).await?;
            continue;
        }
        if frame == "1" {
            return Err("Engine.IO 已关闭".into());
        }
        let Some(packet) = frame.strip_prefix('4') else {
            continue;
        };
        let Some((kind, body)) = packet.split_at_checked(1) else {
            continue;
        };
        let Some(body) = body.strip_prefix(&prefix) else {
            continue;
        };
        if body.starts_with('/') {
            continue;
        }
        match kind {
            "0" if !ready => {
                if !serde_json::from_str::<Value>(body)
                    .ok()
                    .is_some_and(|v| v["sid"].is_string())
                {
                    return Ok("Socket.IO 握手无效".into());
                }
                ready = true;
                feed.connected("Socket.IO");
            }
            "1" => return Ok("Socket.IO 已断开".into()),
            "4" => return Ok("Socket.IO 连接被拒绝，请检查命名空间及认证".into()),
            "2" | "3" if ready => {
                let id_len = body.bytes().take_while(u8::is_ascii_digit).count();
                let (id, data) = body.split_at(id_len);
                if id_len > 20 || !data.starts_with('[') {
                    continue;
                }
                if kind == "3" {
                    feed.log(&format!("← ACK {id}"), data);
                } else {
                    feed.log("←", data);
                    if !id.is_empty() {
                        write(&mut ws, format!("43{prefix}{id}[]")).await?;
                        feed.log("→ ACK", id);
                    }
                }
            }
            "5" | "6" => return Ok("暂不支持二进制 Socket.IO 事件".into()),
            _ => {}
        }
    }
}
