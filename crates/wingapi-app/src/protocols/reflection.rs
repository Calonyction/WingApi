//! 只在用户点击时查询反射服务。服务选择后再取描述符，不写文件、不调用业务方法。
use super::{
    grpc, native,
    native::{LIMIT, Network},
};
use crate::api::Result;
use bytes::{Buf, BufMut, Bytes, BytesMut};
pub use protox::prost_reflect::MethodDescriptor;
use protox::{
    prost::Message,
    prost_reflect::{DescriptorPool, prost_types::FileDescriptorProto},
};
use url::Url;

#[derive(Message)]
#[prost(prost_path = "protox::prost")]
struct Query {
    #[prost(string, optional, tag = "3")]
    filename: Option<String>,
    #[prost(string, optional, tag = "4")]
    symbol: Option<String>,
    #[prost(string, optional, tag = "7")]
    list: Option<String>,
}
#[derive(Message)]
#[prost(prost_path = "protox::prost")]
struct Reply {
    #[prost(message, optional, tag = "4")]
    files: Option<Files>,
    #[prost(message, optional, tag = "6")]
    services: Option<Services>,
    #[prost(message, optional, tag = "7")]
    error: Option<i32>,
}
#[derive(Message)]
#[prost(prost_path = "protox::prost")]
struct Files {
    #[prost(bytes = "bytes", repeated, tag = "1")]
    items: Vec<Bytes>,
}
#[derive(Message)]
#[prost(prost_path = "protox::prost")]
struct Services {
    #[prost(message, repeated, tag = "1")]
    names: Vec<String>,
}

const INVALID: &str = "反射服务响应无效";
const UNSUPPORTED: &str = "服务端未开启 gRPC 反射，请选择 .proto";
const LIMIT_ERR: &str = "反射描述符超过限制";
struct Reflection<'a> {
    client: h2::client::SendRequest<Bytes>,
    url: Url,
    metadata: &'a str,
    network: &'a Network,
    budget: usize,
}
impl Reflection<'_> {
    async fn query(&mut self, query: Query) -> Result<Reply> {
        let req = grpc::request(&self.url, self.metadata, self.network)?;
        let mut client = self.client.clone().ready().await.map_err(|_| INVALID)?;
        let (res, mut send) = client.send_request(req, false).map_err(|_| INVALID)?;
        let mut data = BytesMut::with_capacity(query.encoded_len() + 5);
        data.put_u8(0);
        data.put_u32(query.encoded_len() as u32);
        query.encode(&mut data).map_err(|_| INVALID)?;
        send.send_data(data.freeze(), true).map_err(|_| INVALID)?;
        let res = res.await.map_err(|_| INVALID)?;
        if res.status() == 404 {
            return Err(UNSUPPORTED.into());
        }
        if res.status() != 200 {
            return Err(format!("HTTP {}", res.status()));
        }
        let mut code = grpc::status(res.headers());
        if code != Some(12)
            && !res
                .headers()
                .get("content-type")
                .and_then(|h| h.to_str().ok())
                .is_some_and(|s| {
                    matches!(
                        s.split(';').next().unwrap_or("").trim(),
                        "application/grpc" | "application/grpc+proto"
                    )
                })
        {
            return Err(INVALID.into());
        }
        let mut body = res.into_body();
        let mut buf = BytesMut::new();
        while let Some(data) = body.data().await {
            let chunk = data.map_err(|_| INVALID)?;
            self.budget = self.budget.checked_sub(chunk.len()).ok_or(LIMIT_ERR)?;
            buf.extend_from_slice(&chunk);
            body.flow_control()
                .release_capacity(chunk.len())
                .map_err(|_| INVALID)?;
        }
        if let Some(t) = body.trailers().await.map_err(|_| INVALID)? {
            code = grpc::status(&t);
        }
        match code {
            Some(12) => return Err(UNSUPPORTED.into()),
            Some(0) => {}
            Some(n) => return Err(format!("grpc-status {n}")),
            None => return Err(INVALID.into()),
        }
        if buf.len() < 5 || buf.get_u8() != 0 || buf.get_u32() as usize != buf.len() {
            return Err(INVALID.into());
        }
        let reply = Reply::decode(buf.freeze()).map_err(|_| INVALID)?;
        if let Some(code) = reply.error {
            return Err(format!("gRPC reflection · {code}"));
        }
        Ok(reply)
    }

    async fn fetch(mut self, service: Option<String>) -> Result<Discovery> {
        if service.is_none() {
            let query = || Query {
                list: Some(String::new()),
                ..Default::default()
            };
            let reply = match self.query(query()).await {
                Err(e) if e == UNSUPPORTED => {
                    self.url
                        .set_path("/grpc.reflection.v1alpha.ServerReflection/ServerReflectionInfo");
                    self.query(query()).await?
                }
                other => other?,
            };
            let mut names = reply.services.ok_or(INVALID)?.names;
            names.retain(|s| {
                !s.starts_with("grpc.reflection.")
                    && !s.is_empty()
                    && s.len() <= 512
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._".contains(&b))
            });
            names.sort();
            names.dedup();
            if names.is_empty() {
                return Err("未发现可用的服务".into());
            }
            if names.len() > 1024 {
                return Err(LIMIT_ERR.into());
            }
            return Ok(Discovery::Services(names, self.url.path().into()));
        }
        let name = service.unwrap();
        let mut query = Query {
            symbol: Some(name.clone()),
            ..Default::default()
        };
        let mut files = std::collections::BTreeMap::new();
        loop {
            let before = files.len();
            let reply = self.query(query).await?;
            for data in reply.files.ok_or(INVALID)?.items {
                if data.len() > LIMIT {
                    return Err(LIMIT_ERR.into());
                }
                let file = FileDescriptorProto::decode(data).map_err(|_| INVALID)?;
                if file.name().is_empty() || file.name().len() > 512 {
                    return Err(INVALID.into());
                }
                files.entry(file.name().to_owned()).or_insert(file);
                if files.len() > 64 {
                    return Err(LIMIT_ERR.into());
                }
            }
            if before == files.len() {
                return Err(INVALID.into());
            }
            let Some(next) = files
                .values()
                .flat_map(|f| &f.dependency)
                .find(|k| !files.contains_key(*k))
            else {
                break;
            };
            if next.len() > 512 {
                return Err(INVALID.into());
            }
            query = Query {
                filename: Some(next.clone()),
                ..Default::default()
            };
        }
        tokio::task::spawn_blocking(move || {
            let mut pool = DescriptorPool::new();
            pool.add_file_descriptor_protos(files.into_values())
                .map_err(|_| INVALID)?;
            let svc = pool.get_service_by_name(&name).ok_or(INVALID)?;
            let methods: Vec<_> = svc.methods().take(1025).collect();
            if methods.is_empty() || methods.len() > 1024 {
                return Err(INVALID.into());
            }
            Ok(Discovery::Methods(name, methods))
        })
        .await
        .map_err(|_| INVALID)?
    }
}

pub const V1: &str = "/grpc.reflection.v1.ServerReflection/ServerReflectionInfo";
pub enum Discovery {
    Services(Vec<String>, String),
    Methods(String, Vec<MethodDescriptor>),
}
pub async fn discover(
    raw: &str,
    metadata: &str,
    network: &Network,
    path: &str,
    name: Option<String>,
) -> Result<Discovery> {
    let mut url = native::address(raw, network)?;
    if !matches!(url.scheme(), "http" | "https") || url.query().is_some() {
        return Err("请输入 HTTP 或 HTTPS 服务地址".into());
    }
    url.set_path(path);
    grpc::request(&url, metadata, network)?;
    let (client, conn) = grpc::open(&url, network).await?;
    let work = Reflection {
        client,
        url,
        metadata,
        network,
        budget: 4 * LIMIT,
    }
    .fetch(name);
    tokio::pin!(work);
    tokio::select! {
        biased;
        result=&mut work=>result,
        _=conn=>work.await,
    }
}

#[cfg(test)]
#[tokio::test]
async fn list_and_resolve_method_over_h2() {
    use crate::api::Vars;
    use protox::prost_reflect::prost_types::{
        DescriptorProto, MethodDescriptorProto, ServiceDescriptorProto,
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = tokio::spawn(async move {
        for turn in 0..2 {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut conn = h2::server::handshake(tcp).await.unwrap();
            let (request, mut send) = conn.accept().await.unwrap().unwrap();
            let task = tokio::spawn(async move {
                assert_eq!(request.uri().path(), V1);
                assert_eq!(request.headers()["authorization"], "Bearer example");
                let mut body = request.into_body();
                let frame = body.data().await.unwrap().unwrap();
                let q = Query::decode(&frame[5..]).unwrap();
                let mut reply = Reply::default();
                if turn == 0 {
                    assert_eq!(q.list.as_deref(), Some(""));
                    reply.services = Some(Services {
                        names: vec!["demo.Echo".into()],
                    });
                } else {
                    assert_eq!(q.symbol.as_deref(), Some("demo.Echo"));
                    let file = FileDescriptorProto {
                        name: Some("echo.proto".into()),
                        package: Some("demo".into()),
                        syntax: Some("proto3".into()),
                        message_type: vec![DescriptorProto {
                            name: Some("Msg".into()),
                            ..Default::default()
                        }],
                        service: vec![ServiceDescriptorProto {
                            name: Some("Echo".into()),
                            method: vec![MethodDescriptorProto {
                                name: Some("Run".into()),
                                input_type: Some(".demo.Msg".into()),
                                output_type: Some(".demo.Msg".into()),
                                client_streaming: Some(true),
                                ..Default::default()
                            }],
                            ..Default::default()
                        }],
                        ..Default::default()
                    };
                    reply.files = Some(Files {
                        items: vec![file.encode_to_vec().into()],
                    });
                }
                let head = http::Response::builder()
                    .header("content-type", "application/grpc")
                    .body(())
                    .unwrap();
                let mut out = send.send_response(head, false).unwrap();
                let mut buf = BytesMut::new();
                buf.put_u8(0);
                buf.put_u32(reply.encoded_len() as u32);
                reply.encode(&mut buf).unwrap();
                out.send_data(buf.split_to(3).freeze(), false).unwrap();
                out.send_data(buf.freeze(), false).unwrap();
                let mut trailers = http::HeaderMap::new();
                trailers.insert("grpc-status", "0".parse().unwrap());
                out.send_trailers(trailers).unwrap();
            });
            while conn.accept().await.is_some() {}
            task.await.unwrap();
        }
    });
    let network = Network {
        vars: Vars::from([
            ("host".into(), addr.to_string()),
            ("token".into(), "example".into()),
        ]),
        ..Default::default()
    };
    let raw = "http://{{host}}";
    let meta = r#"{"authorization":"Bearer {{token}}"}"#;
    let Discovery::Services(names, path) = discover(raw, meta, &network, V1, None).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(names, ["demo.Echo"]);
    let Discovery::Methods(_, methods) =
        discover(raw, meta, &network, &path, Some(names[0].clone()))
            .await
            .unwrap()
    else {
        panic!()
    };
    assert_eq!(methods[0].input().full_name(), "demo.Msg");
    assert!(methods[0].is_client_streaming());
    service.await.unwrap();
}
