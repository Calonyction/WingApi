//! 使用真实回环连接测试原生协议，测试进程不调用任何外部服务或协议工具。
use super::{
    grpc::Config,
    native::{Command, Target, Worker, launch_with},
    protobuf::Codec,
};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use futures_util::{SinkExt, StreamExt};
use std::{fs, time::Duration};
use tokio::{net::TcpListener, time::timeout};
use tokio_tungstenite::tungstenite::{
    Message,
    handshake::server::{Request, Response},
};

fn launch(
    url: String,
    target: Target,
    wake: impl Fn() + Send + Sync + 'static,
) -> Result<Worker, String> {
    launch_with(url, target, Default::default(), wake)
}
async fn event(worker: &mut Worker, prefix: &str) -> String {
    timeout(Duration::from_secs(5), async {
        loop {
            let line = worker.receive.recv().await.expect("连接提前断开");
            if line.starts_with(prefix) {
                return line;
            }
            assert!(!line.starts_with('■'), "{line}");
        }
    })
    .await
    .expect("未收到预期消息")
}
fn send(worker: &Worker, text: &str, hex: bool, end: bool) {
    worker
        .send
        .try_send(Command::Data {
            text: text.into(),
            hex,
            end,
        })
        .unwrap()
}

#[tokio::test]
async fn websocket_echo_cancel() {
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = local.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (tcp, _) = local.accept().await.unwrap();
        let mut ws =
            tokio_tungstenite::accept_hdr_async(tcp, |r: &Request, mut response: Response| {
                assert_eq!(r.headers()["sec-websocket-protocol"], "echo");
                assert_eq!(r.uri().query(), Some("x=1"));
                response
                    .headers_mut()
                    .insert("sec-websocket-protocol", "echo".parse().unwrap());
                Ok(response)
            })
            .await
            .unwrap();
        for _ in 0..2 {
            let data = ws.next().await.unwrap().unwrap();
            ws.send(data).await.unwrap();
        }
        assert!(!matches!(ws.next().await, Some(Ok(Message::Text(_)))));
    });
    let mut worker = launch(
        format!("ws://{addr}/api?x=1"),
        Target::WebSocket("echo".into()),
        || {},
    )
    .unwrap();
    event(&mut worker, "●").await;
    send(&worker, "你好", false, false);
    assert_eq!(event(&mut worker, "←").await, "←  你好");
    send(&worker, "aa 37", true, false);
    assert_eq!(event(&mut worker, "←").await, "← HEX  aa37");
    drop(worker);
    timeout(Duration::from_secs(2), server)
        .await
        .unwrap()
        .unwrap();
}

async fn grpc_roundtrip(requests: usize, replies: usize, proto: bool) {
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = local.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (tcp, _) = local.accept().await.unwrap();
        let mut conn = h2::server::handshake(tcp).await.unwrap();
        let (request, mut response) = conn.accept().await.unwrap().unwrap();
        let task = tokio::spawn(async move {
            assert_eq!(request.uri().path(), "/demo.Echo/Run");
            assert_eq!(request.headers()["x-demo"], "local");
            let mut body = request.into_body();
            let head = http::Response::builder()
                .header("content-type", "application/grpc")
                .header("set-cookie", "private")
                .body(())
                .unwrap();
            let mut out = response.send_response(head, false).unwrap();
            let mut buf = BytesMut::new();
            let mut count = 0;
            while let Some(chunk) = body.data().await {
                let chunk = chunk.unwrap();
                body.flow_control().release_capacity(chunk.len()).unwrap();
                buf.extend_from_slice(&chunk);
                while buf.len() >= 5 {
                    let n = (&buf[1..5]).get_u32() as usize;
                    if buf.len() < 5 + n {
                        break;
                    }
                    let data = buf.split_to(5 + n).freeze();
                    assert_eq!(&data[5..], b"\x0a\x02ok");
                    if count == 0 || replies > 1 {
                        for _ in 0..if requests == 1 { replies } else { 1 } {
                            out.send_data(data.slice(..2), false).unwrap();
                            out.send_data(data.slice(2..), false).unwrap();
                        }
                    }
                    count += 1;
                }
            }
            assert_eq!(count, requests);
            let mut trailer = http::HeaderMap::new();
            trailer.insert("grpc-status", "0".parse().unwrap());
            out.send_trailers(trailer).unwrap();
        });
        while conn.accept().await.is_some() {}
        task.await.unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("echo.proto");
    fs::write(
        &file,
        "syntax=\"proto3\"; package demo; message EchoMsg { string name=1; }",
    )
    .unwrap();
    let mut worker = launch(
        format!("http://{addr}/demo.Echo/Run"),
        Target::Grpc(Config {
            method: None,
            proto: if proto {
                file.display().to_string()
            } else {
                String::new()
            },
            input: "demo.EchoMsg".into(),
            output: "demo.EchoMsg".into(),
            metadata: r#"{"x-demo":"local"}"#.into(),
        }),
        || {},
    )
    .unwrap();
    event(&mut worker, "●").await;
    fs::remove_file(file).unwrap();
    for _ in 0..requests {
        send(
            &worker,
            if proto { r#"name: "ok""# } else { "0a026f6b" },
            false,
            requests == 1,
        );
    }
    if requests > 1 {
        worker.send.try_send(Command::End).unwrap()
    }
    assert!(!event(&mut worker, "← Metadata").await.contains("private"));
    for _ in 0..replies {
        let text = event(&mut worker, "←").await;
        if proto {
            assert!(text.contains("\"ok\""), "{text}")
        } else {
            assert_eq!(text, "←  0a026f6b")
        }
    }
    assert_eq!(event(&mut worker, "■").await, "■  grpc-status 0");
    drop(worker);
    timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
}
#[tokio::test]
async fn grpc_four_modes() {
    for (requests, replies) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
        grpc_roundtrip(requests, replies, requests > 1).await;
    }
}

#[test]
fn proto_imports_and_invalid_input() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("schema");
    fs::create_dir(&root).unwrap();
    let file = root.join("a.proto");
    fs::write(
        root.join("b.proto"),
        "syntax=\"proto3\"; message B {string name=1;}",
    )
    .unwrap();
    fs::write(
        &file,
        "syntax=\"proto3\"; import \"b.proto\"; message A {B child=1;}",
    )
    .unwrap();
    let codec = Codec::load(&file, "A", "A").unwrap();
    assert!(codec.encode("bad: 1").is_err());
    assert!(codec.encode("child {name:\"ok\"}").is_ok());
    fs::rename(root.join("b.proto"), dir.path().join("b.proto")).unwrap();
    fs::write(
        &file,
        "syntax=\"proto3\"; import \"../b.proto\"; message A {B child=1;}",
    )
    .unwrap();
    assert!(Codec::load(&file, "A", "A").is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("b.proto"), root.join("b.proto")).unwrap();
        fs::write(
            &file,
            "syntax=\"proto3\"; import \"b.proto\"; message A {B child=1;}",
        )
        .unwrap();
        assert!(Codec::load(&file, "A", "A").is_err());
    }
}

#[tokio::test]
async fn grpc_duplex_beyond_window() {
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = local.local_addr().unwrap();
    const N: usize = 192 * 1024;
    let server = tokio::spawn(async move {
        let (tcp, _) = local.accept().await.unwrap();
        let mut conn = h2::server::handshake(tcp).await.unwrap();
        let (req, mut response) = conn.accept().await.unwrap().unwrap();
        let task = tokio::spawn(async move {
            let head = http::Response::builder()
                .header("content-type", "application/grpc")
                .body(())
                .unwrap();
            let mut sender = response.send_response(head, false).unwrap();
            let mut frame = BytesMut::new();
            frame.put_u8(0);
            frame.put_u32(N as u32);
            frame.resize(N + 5, 0x42);
            // 服务器先完整写入大消息，再读取请求，验证双向窗口能独立推进。
            let mut frame = frame.freeze();
            sender.reserve_capacity(frame.len());
            while !frame.is_empty() {
                let n = std::future::poll_fn(|cx| sender.poll_capacity(cx))
                    .await
                    .unwrap()
                    .unwrap();
                let chunk = frame.split_to(frame.len().min(n));
                sender.send_data(chunk, false).unwrap();
            }
            let mut body = req.into_body();
            let mut total = 0;
            while let Some(chunk) = body.data().await {
                let chunk = chunk.unwrap();
                total += chunk.len();
                body.flow_control().release_capacity(chunk.len()).unwrap();
            }
            assert_eq!(total, N + 5);
            let mut trailers = http::HeaderMap::new();
            trailers.insert("grpc-status", "0".parse().unwrap());
            sender.send_trailers(trailers).unwrap();
        });
        while conn.accept().await.is_some() {}
        task.await.unwrap()
    });
    let mut worker = launch(
        format!("http://{addr}/demo.Echo/Run"),
        Target::Grpc(Config::default()),
        || {},
    )
    .unwrap();
    send(&worker, &"12".repeat(N), false, true);
    let msg = event(&mut worker, "←").await;
    assert!(msg.starts_with("←  4242") && msg.ends_with("[截断]"));
    assert_eq!(event(&mut worker, "■").await, "■  grpc-status 0");
    timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn invalid_targets_and_metadata() {
    for (url, target) in [
        (
            "ws://user:password@localhost/",
            Target::WebSocket(String::new()),
        ),
        ("ws://127.0.0.1/", Target::WebSocket("bad\r\nvalue".into())),
        (
            "http://127.0.0.1/a/b",
            Target::Grpc(Config {
                metadata: r#"{"grpc-status":"0"}"#.into(),
                ..Default::default()
            }),
        ),
        (
            "http://127.0.0.1/a/b",
            Target::Grpc(Config {
                metadata: r#"{"te":"x"}"#.into(),
                ..Default::default()
            }),
        ),
    ] {
        let mut worker = launch(url.into(), target, || {}).unwrap();
        let line = event(&mut worker, "■").await;
        assert!(
            line.contains("错误") && !line.contains("password") && !line.contains("连接失败"),
            "{line}"
        );
    }
}

#[tokio::test]
async fn grpc_rejects_large_frame_before_body() {
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = local.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (tcp, _) = local.accept().await.unwrap();
        let mut conn = h2::server::handshake(tcp).await.unwrap();
        let (_req, mut response) = conn.accept().await.unwrap().unwrap();
        let head = http::Response::builder()
            .header("content-type", "application/grpc")
            .body(())
            .unwrap();
        let mut out = response.send_response(head, false).unwrap();
        out.send_data(Bytes::from_static(&[0, 0, 16, 0, 1]), true)
            .unwrap();
        while conn.accept().await.is_some() {}
    });
    let mut worker = launch(
        format!("http://{addr}/demo.Echo/Run"),
        Target::Grpc(Config::default()),
        || {},
    )
    .unwrap();
    assert!(event(&mut worker, "■").await.contains("1 MiB"));
    timeout(Duration::from_secs(2), server)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn websocket_uses_proxy_and_variables_without_forwarding_proxy_auth() {
    use super::native::{Network, launch_with};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use wingapi_app::api::{Vars, proxy};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let network = Network {
        vars: Vars::from([
            ("host".into(), "test.invalid".into()),
            ("msg".into(), "hello".into()),
        ]),
        proxy: Some(std::sync::Arc::new(proxy::Route::new(proxy::Config {
            mode: proxy::Mode::Custom,
            server: format!("http://{}", listener.local_addr().unwrap()),
            auth: true,
            username: "user".into(),
            password: "pass".into(),
            ..Default::default()
        }))),
        ..Default::default()
    };
    let server = tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut raw = Vec::new();
        while !raw.ends_with(b"\r\n\r\n") {
            raw.push(tcp.read_u8().await.unwrap());
        }
        let head = String::from_utf8(raw).unwrap();
        assert!(head.starts_with("CONNECT test.invalid:80 HTTP/1.1\r\n"));
        assert!(head.contains("Proxy-Authorization: Basic dXNlcjpwYXNz"));
        tcp.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
        let mut ws = tokio_tungstenite::accept_hdr_async(tcp, |r: &Request, response: Response| {
            assert!(!r.headers().contains_key("proxy-authorization"));
            Ok(response)
        })
        .await
        .unwrap();
        assert_eq!(
            ws.next().await.unwrap().unwrap().into_text().unwrap(),
            "hello"
        );
    });
    let mut worker = launch_with(
        "ws://{{host}}/".into(),
        Target::WebSocket(String::new()),
        network,
        || {},
    )
    .unwrap();
    event(&mut worker, "●").await;
    send(&worker, "{{msg}}", false, false);
    assert_eq!(event(&mut worker, "→").await, "→  {{msg}}");
    server.await.unwrap();
}

#[tokio::test]
async fn wss_uses_target_ca_and_client_identity() {
    use super::native::{Network, connect};
    use std::sync::Arc;
    use tokio_rustls::{
        TlsAcceptor,
        rustls::{
            RootCertStore, ServerConfig,
            pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
            server::WebPkiClientVerifier,
        },
    };
    use wingapi_app::api::certificates::Bindings;
    let dir = tempfile::tempdir().unwrap();
    let mut files = super::super::certs::test_identity(dir.path());
    files.ca = files.cert.clone();
    let (mut profile, secret) = files.import().unwrap();
    let secret = secret.unwrap();
    let fixture = dir.path().join("test.pem");
    fs::write(&fixture, &*secret).unwrap();
    profile.key_id = Some(fixture.to_string_lossy().into_owned());
    profile.set_enabled(true);
    let leaf = CertificateDer::from_pem_slice(profile.pem().1.as_bytes()).unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(leaf.clone()).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .unwrap();
    let tls = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![leaf], PrivateKeyDer::from_pem_slice(&secret).unwrap())
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let stream = TlsAcceptor::from(Arc::new(tls)).accept(tcp).await.unwrap();
        assert_eq!(stream.get_ref().1.peer_certificates().unwrap().len(), 1);
    });
    let network = Network {
        certs: Some(Bindings {
            rules: Arc::new([(addr.to_string(), profile)].into()),
            load_key: |id| Ok(fs::read(id).unwrap().into()),
        }),
        ..Default::default()
    };
    let url = url::Url::parse(&format!("wss://{addr}/echo")).unwrap();
    let _client = connect(&url, false, &network).await.unwrap();
    server.await.unwrap();
}
