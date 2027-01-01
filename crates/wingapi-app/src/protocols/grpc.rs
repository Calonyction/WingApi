//! 使用 HTTP/2 原生流和窗口控制。每次调用只创建一个流，发送结束仍能继续接收。
use super::{
    native::{self, Command, Events, LIMIT},
    protobuf::Codec,
};
use crate::api::Result;
use bytes::{Buf, BufMut, Bytes, BytesMut};
use h2::{RecvStream, SendStream, client::ResponseFuture};
use http::{HeaderMap, HeaderName, HeaderValue, Request};
use std::{future::poll_fn, path::Path, time::Duration};
use tokio::{
    sync::mpsc,
    time::{sleep, timeout},
};
use url::Url;

#[derive(Default)]
pub struct Config {
    pub method: Option<protox::prost_reflect::MethodDescriptor>,
    pub metadata: String,
    pub proto: String,
    pub input: String,
    pub output: String,
}

pub(super) fn request(url: &Url, metadata: &str, network: &native::Network) -> Result<Request<()>> {
    let mut parts = url.path().split('/');
    parts.next();
    if !matches!(url.scheme(), "http" | "https")
        || url.query().is_some()
        || !(0..2).all(|_| {
            parts.next().is_some_and(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._".contains(&b))
            })
        })
        || parts.next().is_some()
    {
        return Err("地址格式 https://host:port/package.Service/Method".into());
    }
    let mut req = Request::post(url.as_str())
        .version(http::Version::HTTP_2)
        .header("content-type", "application/grpc")
        .header("te", "trailers")
        .body(())
        .map_err(|_| "gRPC 地址无效")?;
    if !metadata.trim().is_empty() {
        if metadata.len() > 16384 {
            return Err("Metadata 超过 16 KiB".into());
        }
        let values: std::collections::BTreeMap<String, String> =
            serde_json::from_str(metadata).map_err(|_| "Metadata 需要字符串键值的 JSON 对象")?;
        let mut total = 0;
        for (k, v) in values {
            if !k
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
                || k.starts_with("grpc-")
                || k.starts_with("content-")
                || matches!(
                    k.as_str(),
                    "te" | "host"
                        | "connection"
                        | "upgrade"
                        | "keep-alive"
                        | "transfer-encoding"
                        | "proxy-connection"
                        | "proxy-authorization"
                )
            {
                return Err("请检查 Metadata 键名或保留字段".into());
            }
            let name = HeaderName::from_lowercase(k.as_bytes()).map_err(|_| "Metadata 键名无效")?;
            let v = crate::api::expand_protocol(&v, &network.vars)?;
            total += k.len() + v.len();
            if total > 16384 {
                return Err("Metadata 超过 16 KiB".into());
            }
            let mut value = HeaderValue::from_str(&v).map_err(|_| "Metadata 值无效")?;
            value.set_sensitive(true);
            req.headers_mut().insert(name, value);
        }
    }
    Ok(req)
}

pub(super) async fn call(
    url: Url,
    cfg: Config,
    commands: mpsc::Receiver<Command>,
    events: &Events,
    network: &native::Network,
) -> Result<String> {
    let request = request(&url, &cfg.metadata, network)?;
    let codec = if let Some(method) = cfg.method {
        if url.path() != format!("/{}/{}", method.parent_service().full_name(), method.name()) {
            return Err("方法地址已改变，请重新选择方法".into());
        }
        Codec::reflected(method)
    } else if cfg.proto.is_empty() {
        Codec::default()
    } else {
        tokio::task::spawn_blocking(move || {
            Codec::load(Path::new(&cfg.proto), &cfg.input, &cfg.output)
        })
        .await
        .map_err(|_| "解析 .proto 中断")??
    };
    let (mut client, conn) = open(&url, network).await?;
    let (response, send) = client
        .send_request(request, false)
        .map_err(|_| "无法发起 gRPC 请求")?;
    let exchange = exchange(response, send, commands, events, codec, network);
    tokio::pin!(exchange);
    tokio::select! {
        biased;
        result=&mut exchange=>result,
        _=conn=>exchange.await,
    }
}

pub(super) async fn open(
    url: &Url,
    network: &native::Network,
) -> Result<(
    h2::client::SendRequest<Bytes>,
    h2::client::Connection<Box<dyn native::Io>, Bytes>,
)> {
    timeout(Duration::from_secs(15), async {
        let stream = native::connect(url, true, network).await?;
        h2::client::Builder::new()
            .enable_push(false)
            .max_header_list_size(32768)
            .max_send_buffer_size(LIMIT + 5)
            .handshake::<_, Bytes>(stream)
            .await
            .map_err(|_| String::from("HTTP/2 握手失败"))
    })
    .await
    .map_err(|_| "连接超时")?
}

pub(super) fn status(headers: &HeaderMap) -> Option<u8> {
    headers
        .get("grpc-status")?
        .to_str()
        .ok()?
        .parse::<u8>()
        .ok()
        .filter(|v| *v <= 16)
}
async fn metadata(events: &Events, headers: &HeaderMap) {
    if matches!(events, Events::Observe(_)) {
        return;
    }
    let mut values = serde_json::Map::new();
    for (name, value) in headers {
        let key = name.as_str();
        if key.starts_with("grpc-") || key == "content-type" {
            continue;
        }
        let text = if key.ends_with("-bin")
            || [
                "cookie",
                "token",
                "secret",
                "authorization",
                "api-key",
                "password",
            ]
            .iter()
            .any(|k| key.contains(k))
        {
            "***"
        } else {
            value.to_str().unwrap_or("[binary]")
        };
        values.insert(key.into(), text.into());
    }
    if !values.is_empty() {
        events
            .log("← Metadata", &serde_json::Value::Object(values).to_string())
            .await
    }
}

async fn exchange(
    mut response: ResponseFuture,
    mut send: SendStream<Bytes>,
    mut commands: mpsc::Receiver<Command>,
    events: &Events,
    codec: Codec,
    network: &native::Network,
) -> Result<String> {
    events.log("●", "已连接 HTTP/2").await;
    let mut stream: Option<RecvStream> = None;
    let mut buffer = BytesMut::new();
    let mut pending = Bytes::new();
    let mut ended = false;
    let mut code = None;
    loop {
        tokio::select! {
            _=sleep(Duration::from_secs(60))=>return Err("空闲超时".into()),
            // 等待发送窗口期间继续读取对端数据，避免双向大消息相互阻塞。
            ready = poll_fn(|cx| send.poll_capacity(cx)), if !pending.is_empty() => {
                let room = ready.ok_or("发送流已关闭")?.map_err(|_|"流量控制失败")?;
                let chunk = pending.split_to(room.min(pending.len()));
                send.send_data(chunk, ended && pending.is_empty()).map_err(|_|"消息发送失败")?;
                if ended && pending.is_empty() { events.log("·","已结束发送").await; }
            }
            cmd=commands.recv(), if !ended && pending.is_empty()=>{
                match cmd {
                    Some(Command::Data{text,end,..})=>{
                        let expanded=crate::api::expand_protocol(&text,&network.vars)?;
                        if expanded.len()>LIMIT {return Err("消息超过 1 MiB".into());}
                        let data=codec.encode(&expanded)?;
                        let mut frame=BytesMut::with_capacity(data.len()+5);
                        frame.put_u8(0);
                        frame.put_u32(data.len() as u32);
                        frame.extend_from_slice(&data);
                        pending=frame.freeze();
                        send.reserve_capacity(pending.len());
                        events.message(true,false,&text).await;
                        ended=end;
                    }
                    Some(Command::End)=>{
                        send.send_data(Bytes::new(),true).map_err(|_|"无法结束发送")?;
                        ended=true;
                    }
                    None=>return Ok("已断开".into())
                }
                if ended && pending.is_empty() {events.log("·","已结束发送").await}
            }
            result=&mut response, if stream.is_none()=>{
                let res=result.map_err(|_|"HTTP/2 请求失败")?;
                if res.status()!=200 {return Err(format!("HTTP {}",res.status()))}
                let mime=res.headers().get("content-type").and_then(|v|v.to_str().ok()).unwrap_or("").split(';').next().unwrap_or("").trim();
                if !matches!(mime,"application/grpc"|"application/grpc+proto") {return Err("服务端未返回 gRPC 响应".into())}
                code=status(res.headers());
                metadata(events,res.headers()).await;
                stream=Some(res.into_body());
            }
            incoming=async {stream.as_mut().unwrap().data().await}, if stream.is_some()=>{
                let recv=stream.as_mut().unwrap();
                let Some(data)=incoming else{
                    if !buffer.is_empty(){return Err("gRPC 响应不完整".into())}
                    if let Some(t)=recv.trailers().await.map_err(|_|"读取尾部元数据失败")?{
                        code=status(&t);
                        metadata(events,&t).await;
                    }
                    return Ok(format!("grpc-status {}",code.ok_or("缺少有效的 grpc-status")?))
                };
                let data=data.map_err(|_|"接收流中断")?;
                buffer.extend_from_slice(&data);
                while buffer.len()>=5 {
                    let n=(&buffer[1..5]).get_u32() as usize;
                    if buffer[0]!=0 || n>LIMIT {return Err("不支持压缩帧或超过 1 MiB 的消息".into())}
                    if buffer.len()<n+5 {break}
                    buffer.advance(5);
                    let msg=codec.decode(buffer.split_to(n).freeze())?;
                    match events {
                        Events::Observe(observe) => observe(false, codec.is_hex(), &msg),
                        Events::Desktop(..) => events.log("←", &msg).await,
                    }
                }
                recv.flow_control().release_capacity(data.len()).map_err(|_|"接收流量控制失败")?;
            }
        }
    }
}
