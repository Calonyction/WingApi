//! 所有上游和测试客户端均为临时回环服务，不修改系统代理。
use futures_util::{SinkExt, StreamExt};
use std::{net::Ipv4Addr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use wingapi_app::{
    capture::{self, Log, Mode},
    protocols::native::{self, Command, Target},
};

fn proxy(log: &Log, url: &str) -> capture::Server {
    capture::start(
        log.clone(),
        url,
        0,
        Mode::Forward(Ipv4Addr::LOCALHOST),
        None,
    )
    .unwrap()
}

async fn headers(socket: &mut TcpStream) -> String {
    let mut data = vec![];
    while !data.ends_with(b"\r\n\r\n") {
        assert!(data.len() < 16384);
        data.push(socket.read_u8().await.unwrap());
    }
    String::from_utf8(data).unwrap()
}

#[tokio::test]
async fn capture_forward_scopes_origin_and_publishes_sse_before_close() {
    timeout(Duration::from_secs(5), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}",listener.local_addr().unwrap());
        let log = Log::default();
        let server = proxy(&log, &url);
        let client = reqwest::Client::builder().proxy(reqwest::Proxy::all(&server.url).unwrap()).build().unwrap();
        let blocked = client.get("http://other.invalid/").send().await.unwrap();
        assert_eq!(blocked.status(), 403);
        let (done,finish)=tokio::sync::oneshot::channel();
        let upstream = tokio::spawn(async move {
            let (mut stream,_) = listener.accept().await.unwrap();
            let request = headers(&mut stream).await;
            assert!(request.starts_with("GET /stream HTTP/1.1"));
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\n\r\nevent: delta\r\ndata: {\"token\":\"hidden\",").await.unwrap();
            tokio::time::sleep(Duration::from_millis(16)).await;
            stream.write_all(b"\"ok\":true}\r\n\r\ndata: [DONE]\n\n").await.unwrap();
            finish.await.unwrap();
        });
        let mut response = client.get(format!("{url}/stream")).send().await.unwrap();
        assert_eq!(response.status(),200);
        while log.stats().0 < 2 { tokio::time::sleep(Duration::from_millis(2)).await; }
        let e = log.get(1).unwrap();
        assert_eq!(e.method, "SSE");
        assert_eq!(e.event.as_ref().unwrap().name, "delta");
        assert!(!e.response.body.contains("hidden"));
        assert!(e.response.body.contains("[redacted]"));
        assert_eq!(log.get(2).unwrap().response.body, "[DONE]");
        assert!(capture::item(&e, "api").is_err());
        let path = std::env::temp_dir().join(format!("{}.har", wingapi_app::api::id("streams")));
        capture::har::save(&path,&log.rows("sse")).unwrap();
        let archive = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let (loaded,_) = capture::har::read(&archive).unwrap();
        let imported=loaded.get(1).unwrap();
        let stream=imported.event.as_ref().unwrap().stream;
        assert_ne!(stream, e.event.as_ref().unwrap().stream);
        assert_eq!(loaded.rows(&format!("@{stream}")).len(), 2);
        assert!(loaded.rows(&format!("@{stream}0")).is_empty());
        done.send(()).unwrap();
        let mut bytes = vec![];
        while let Some(b) = response.chunk().await.unwrap() { bytes.extend_from_slice(&b); }
        assert!(String::from_utf8(bytes).unwrap().contains("hidden"));
        upstream.await.unwrap();
        assert_eq!(log.get(3).unwrap().method,"GET");
    }).await.unwrap();
}

#[tokio::test]
async fn capture_connect_only_for_selected_endpoint_and_stops() {
    timeout(Duration::from_secs(5), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap();
        let log = Log::default();
        let server = proxy(&log, &format!("https://{host}"));
        let connect = |name: String| {
            let addr = server.url[7..].to_string();
            async move {
                let mut stream = TcpStream::connect(addr).await.unwrap();
                stream
                    .write_all(
                        format!("CONNECT {name} HTTP/1.1\r\nHost: {name}\r\n\r\n").as_bytes(),
                    )
                    .await
                    .unwrap();
                let response = headers(&mut stream).await;
                (stream, response)
            }
        };
        assert!(
            connect("other.invalid:443".into())
                .await
                .1
                .starts_with("HTTP/1.1 403")
        );
        let (mut client, reply) = connect(host.to_string()).await;
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        let (mut remote, _) = listener.accept().await.unwrap();
        client.write_all(b"opaque").await.unwrap();
        let mut buf = [0; 6];
        remote.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"opaque");
        remote.write_all(b"return").await.unwrap();
        client.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"return");
        let e = log.get(1).unwrap();
        assert_eq!(e.method, "TLS");
        assert!(e.response.body.is_empty());
        drop(server);
        assert_eq!(remote.read(&mut buf).await.unwrap(), 0);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn capture_websocket_native_and_relay_track_both_directions() {
    timeout(Duration::from_secs(6), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap();
        let upstream = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            for _ in 0..3 {
                let msg = ws.next().await.unwrap().unwrap();
                ws.send(msg).await.unwrap();
            }
        });
        let relay = Log::default();
        let server = capture::start(
            relay.clone(),
            &format!("http://{host}"),
            0,
            Mode::Local,
            None,
        )
        .unwrap();
        let log = Log::default();
        let mut worker = native::launch_captured(
            format!("ws://{}/chat", &server.url[7..]),
            Target::WebSocket(String::new()),
            Default::default(),
            Some(log.writer()),
            || {},
        )
        .unwrap();
        let ready = worker.receive.recv().await.unwrap();
        assert!(ready.starts_with('●'), "{ready}");
        for (i, (value, binary)) in [
            (r#"{"id":7,"token":"hidden"}"#, false),
            ("aa bb", true),
            ("end", false),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 2 {
                log.stop_writers();
            }
            worker
                .send
                .send(Command::Data {
                    text: value.into(),
                    hex: binary,
                    end: false,
                })
                .await
                .unwrap();
            assert!(worker.receive.recv().await.unwrap().starts_with('→'));
            assert!(worker.receive.recv().await.unwrap().starts_with('←'));
        }
        upstream.await.unwrap();
        for (journal, count) in [(&log, 4), (&relay, 6)] {
            let rows = journal.rows("ws");
            assert_eq!(rows.len(), count);
            assert_eq!(rows[0].method, "WS-OUT");
            assert_eq!(rows[1].method, "WS-IN");
            assert_eq!(rows[1].event.as_ref().unwrap().seq, 2);
            assert!(rows[1].response.body.contains("[redacted]"));
            assert!(!rows[1].response.body.contains("hidden"));
            assert!(rows[3].response.omitted);
            assert_eq!(rows[3].response.bytes, 2);
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn capture_forward_websocket_keeps_original_url() {
    use tokio_tungstenite::{
        WebSocketStream,
        tungstenite::{Message, protocol::Role},
    };
    timeout(Duration::from_secs(5), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap();
        let origin = format!("http://{host}");
        let log = Log::default();
        let server = proxy(&log, &origin);
        let echo = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let msg = ws.next().await.unwrap().unwrap();
            ws.send(msg).await.unwrap();
        });
        let mut stream = TcpStream::connect(&server.url[7..]).await.unwrap();
        let request = format!(
            "GET {origin}/chat HTTP/1.1\r\nHost: {host}\r\nConnection: Upgrade\r\n\
             Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        assert!(headers(&mut stream).await.starts_with("HTTP/1.1 101"));
        let mut ws = WebSocketStream::from_raw_socket(stream, Role::Client, None).await;
        let data = Message::text(r#"{"id":8,"token":"hidden"}"#);
        ws.send(data.clone()).await.unwrap();
        assert_eq!(ws.next().await.unwrap().unwrap(), data);
        echo.await.unwrap();
        let rows = log.rows("WS");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].url, format!("{origin}/chat"));
        assert_eq!(rows[0].method, "WS-OUT");
        assert_eq!(rows[1].method, "WS-IN");
        assert!(rows.iter().all(|e| e.response.body.contains("[redacted]")));
    })
    .await
    .unwrap();
}
