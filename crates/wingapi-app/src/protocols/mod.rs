//! 桌面与自动化共用协议传输、编解码和反射实现。
pub mod grpc;
pub mod live;
pub mod mqtt;
pub mod socketio;
pub mod native;
pub mod protobuf;
pub mod reflection;

use crate::api::Result;
use native::{Command, Events, Network, Target};
use reflection::{Discovery, V1, discover};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Notify, mpsc};

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default, rename_all = "camelCase")]
struct Spec {
    kind: String,
    url: String,
    messages: Vec<String>,
    hex: bool,
    subprotocol: String,
    receive: Option<usize>,
    timeout_ms: Option<u64>,
    metadata: std::collections::BTreeMap<String, String>,
    service: String,
    reflect: bool,
    proto: String,
    input: String,
    output: String,
}
pub struct Plan {
    spec: Spec,
    net: Network,
    origin: String,
    show: bool,
}
impl Plan {
    pub fn new(text: &str, net: Network, origin: Option<&str>, show: bool) -> Result<Self> {
        if text.len() > 2 * 1024 * 1024 {
            return Err("协议配置上限 2 MiB".into());
        }
        let spec: Spec = serde_json::from_str(text).map_err(|_| "协议配置格式不正确")?;
        let url = native::address(&spec.url, &net)?;
        let actual = url.origin().ascii_serialization();
        if let Some(expected) = origin
            && (actual != expected || !spec.proto.is_empty())
        {
            return Err("请核对授权来源，MCP 不读取本地 proto 文件".into());
        }
        let ws = spec.kind == "ws";
        let discovery = spec.kind == "grpc-discover";
        if !(ws && matches!(url.scheme(), "ws" | "wss")
            || (discovery || spec.kind == "grpc") && matches!(url.scheme(), "http" | "https"))
            || !(1..=60000).contains(&spec.timeout_ms.unwrap_or(15000))
            || !(1..=200).contains(&spec.receive.unwrap_or(1))
            || spec.messages.len() > 32
            || spec.messages.iter().any(|s| s.len() > native::LIMIT)
            || (discovery && !spec.messages.is_empty())
            || (spec.kind == "grpc" && spec.messages.is_empty())
            || (spec.reflect && !spec.proto.is_empty())
            || (!ws && (spec.receive.is_some() || !spec.subprotocol.is_empty() || spec.hex))
            || (ws && (!spec.metadata.is_empty() || spec.reflect || !spec.proto.is_empty()))
        {
            return Err("请检查协议、地址、消息数量和超时时间".into());
        }
        if spec.hex {
            for message in &spec.messages {
                native::unhex(&crate::api::expand_protocol(message, &net.vars)?)?;
            }
        }
        Ok(Self {
            spec,
            net,
            origin: actual,
            show,
        })
    }
    pub fn preview(&self) -> Value {
        json!({"origin":self.origin,"kind":self.spec.kind,"messages":self.spec.messages.len(),"timeoutMs":self.spec.timeout_ms.unwrap_or(15000),"showMessages":self.show,"reflection":self.spec.reflect||self.spec.kind=="grpc-discover"})
    }
    pub async fn execute(self, state: Arc<Mutex<Progress>>) -> Result<Value> {
        let start = Instant::now();
        let timeout = Duration::from_millis(self.spec.timeout_ms.unwrap_or(15000));
        let mut out = tokio::time::timeout(timeout, self.call(state.clone()))
            .await
            .map_err(|_| "协议调用超时")??;
        out["elapsedMs"] = json!(start.elapsed().as_millis());
        out["state"] = json!(if out["grpcStatus"].as_u64().is_some_and(|n| n != 0) {
            "failed"
        } else {
            "completed"
        });
        state.lock().unwrap().fill(&mut out);
        Ok(out)
    }
    async fn call(self, state: Arc<Mutex<Progress>>) -> Result<Value> {
        let Self {
            spec, net, show, ..
        } = self;
        let meta = json!(spec.metadata).to_string();
        let ws = spec.kind == "ws";
        let addr = native::address(&spec.url, &net)?;
        let mut method = None;
        if spec.kind == "grpc-discover" || spec.reflect {
            let Discovery::Services(names, path) =
                discover(&spec.url, &meta, &net, V1, None).await?
            else {
                return Err("未发现服务".into());
            };
            let (service, selected) = if spec.kind == "grpc-discover" {
                if spec.service.is_empty() {
                    return Ok(json!({"services":names}));
                }
                (spec.service.as_str(), "")
            } else {
                addr.path()
                    .trim_start_matches('/')
                    .split_once('/')
                    .ok_or("请指定服务和方法")?
            };
            if !names.iter().any(|n| n == service) {
                return Err("未发现指定服务".into());
            }
            let Discovery::Methods(_, methods) =
                discover(&spec.url, &meta, &net, &path, Some(service.into())).await?
            else {
                return Err("方法发现失败".into());
            };
            if spec.kind == "grpc-discover" {
                let list=methods.iter().map(|m|json!({"name":m.name(),"input":m.input().full_name(),"output":m.output().full_name(),"clientStreaming":m.is_client_streaming(),"serverStreaming":m.is_server_streaming()})).collect::<Vec<_>>();
                return Ok(json!({"service":service,"methods":list}));
            }
            let found = methods
                .into_iter()
                .find(|m| m.name() == selected)
                .ok_or("未发现指定方法")?;
            if !found.is_client_streaming() && spec.messages.len() != 1 {
                return Err("该方法只接受一条消息".into());
            }
            method = Some(found);
        }
        let target = if ws {
            Target::WebSocket(spec.subprotocol)
        } else {
            Target::Grpc(grpc::Config {
                method,
                metadata: meta,
                proto: spec.proto,
                input: spec.input,
                output: spec.output,
            })
        };
        let count = spec.messages.len();
        let (tx, rx) = mpsc::channel(count.max(1));
        for (i, text) in spec.messages.into_iter().enumerate() {
            tx.try_send(Command::Data {
                text,
                hex: spec.hex,
                end: i + 1 == count,
            })
            .map_err(|_| "消息队列已满")?;
        }
        // 保留发送端直到响应结束，避免空队列被当作主动断开。
        let ready = Arc::new(Notify::new());
        let signal = ready.clone();
        let needed = spec.receive.unwrap_or(1);
        let current = state.clone();
        let events = Events::Observe(Box::new(move |sent, hex, text| {
            let mut p = state.lock().unwrap();
            if sent {
                p.sent += 1;
            } else {
                p.received += 1;
                if show && !p.truncated {
                    let limit = text.floor_char_boundary(text.len().min(8192));
                    let msg = json!({"data":&text[..limit],"hex":hex,"clipped":limit<text.len()});
                    p.bytes += msg.to_string().len();
                    if p.bytes <= 96 * 1024 && p.messages.len() < 200 {
                        p.messages.push(msg)
                    } else {
                        p.truncated = true;
                    }
                }
            }
            if ws && p.sent == count && p.received >= needed {
                signal.notify_one();
            }
        }));
        let result = tokio::select! {
            biased;
            _=ready.notified(),if ws=>return Ok(json!({})),
            result=native::run(&spec.url,target,rx,&events,&net)=>result?,
        };
        if ws {
            let p = current.lock().unwrap();
            if p.sent == count && p.received >= needed {
                return Ok(json!({}));
            }
            return Err("连接在收齐消息前关闭".into());
        }
        let status = result
            .strip_prefix("grpc-status ")
            .and_then(|v| v.parse::<u8>().ok())
            .ok_or("缺少 gRPC 状态码")?;
        Ok(json!({"grpcStatus":status}))
    }
}

#[derive(Default)]
pub struct Progress {
    sent: usize,
    received: usize,
    messages: Vec<Value>,
    truncated: bool,
    bytes: usize,
}
impl Progress {
    pub fn fill(&self, out: &mut Value) {
        out["sent"] = json!(self.sent);
        out["received"] = json!(self.received);
        if !self.messages.is_empty() {
            out["messages"] = json!(self.messages);
        }
        if self.truncated {
            out["truncated"] = json!(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    #[tokio::test]
    async fn automation_grpc_bounded_and_scoped() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let config=json!({"kind":"grpc","url":format!("{origin}/demo.Echo/Run"),"messages":["0a026f6b","0a026f6b"]}).to_string();
        assert!(
            Plan::new(
                &config,
                Network::default(),
                Some("http://example.invalid"),
                false
            )
            .is_err()
        );
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut conn = h2::server::handshake(socket).await.unwrap();
            let (req, mut sender) = conn.accept().await.unwrap().unwrap();
            let task = tokio::spawn(async move {
                let mut input = req.into_body();
                let mut data = vec![];
                while let Some(frame) = input.data().await {
                    data.extend_from_slice(&frame.unwrap());
                }
                assert_eq!(data, b"\0\0\0\0\x04\x0a\x02ok".repeat(2));
                let head = http::Response::builder()
                    .header("x-note", "not-a-message")
                    .header("content-type", "application/grpc")
                    .body(())
                    .unwrap();
                let mut output = sender.send_response(head, false).unwrap();
                output.send_data(data.into(), false).unwrap();
                let mut trailer = http::HeaderMap::new();
                trailer.insert("grpc-status", "0".parse().unwrap());
                output.send_trailers(trailer).unwrap();
            });
            while conn.accept().await.is_some() {}
            task.await.unwrap();
        });
        let plan = Plan::new(&config, Network::default(), Some(&origin), false).unwrap();
        let out = plan.execute(Default::default()).await.unwrap();
        assert_eq!(out["received"], 2);
        assert_eq!(out["grpcStatus"], 0);
        assert!(out.get("messages").is_none());
        server.await.unwrap();
    }
}
