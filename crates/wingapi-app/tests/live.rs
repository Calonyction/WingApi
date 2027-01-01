//! 本地回环协议验证，不依赖外部服务。
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::tungstenite::{
    Message,
    handshake::server::{Request, Response},
};
use wingapi_app::protocols::{
    live::{self, Command, Target, Worker},
    mqtt, socketio,
};

async fn wait(w: &Worker, prefix: &str) {
    timeout(Duration::from_secs(6), async {
        loop {
            let batch = w.drain();
            if batch.lines.iter().any(|line| line.starts_with(prefix)) {
                return;
            }
            assert!(!batch.finished, "{prefix}: {:?}", batch.lines);
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("等待协议响应超时");
}

#[tokio::test]
async fn socket_io_namespace_ack_and_ping_under_load() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}?x=1", listener.local_addr().unwrap());
    let cfg = socketio::Config {
        namespace: "/chat".into(),
        auth: r#"{"token":"demo"}"#.into(),
        headers: r#"{"x-client":"demo"}"#.into(),
        ..Default::default()
    };
    let w = live::launch(&url, Target::SocketIo(cfg), Default::default(), || {}).unwrap();
    let (tcp, _) = listener.accept().await.unwrap();
    let mut ws = tokio_tungstenite::accept_hdr_async(tcp, |r: &Request, resp: Response| {
        assert_eq!(r.uri().path(), "/socket.io/");
        assert_eq!(r.uri().query(), Some("x=1&EIO=4&transport=websocket"));
        assert_eq!(r.headers()["x-client"], "demo");
        Ok(resp)
    })
    .await
    .unwrap();
    ws.send(Message::text(
        r#"0{"sid":"abc","pingInterval":25000,"pingTimeout":20000}"#,
    ))
    .await
    .unwrap();
    assert_eq!(
        ws.next().await.unwrap().unwrap(),
        Message::text(r#"40/chat,{"token":"demo"}"#)
    );
    ws.send(Message::text(r#"40/chat,{"sid":"c"}"#))
        .await
        .unwrap();
    wait(&w, "●").await;
    w.send
        .send(Command::Emit {
            event: "join".into(),
            data: "true".into(),
            ack: true,
        })
        .await
        .unwrap();
    assert_eq!(
        ws.next().await.unwrap().unwrap(),
        Message::text(r#"42/chat,1["join",true]"#)
    );
    ws.send(Message::text("43/chat,1[true]")).await.unwrap();
    wait(&w, "← ACK 1").await;
    ws.send(Message::text(r#"42/chat,3["response",1]"#))
        .await
        .unwrap();
    assert_eq!(
        ws.next().await.unwrap().unwrap(),
        Message::text("43/chat,3[]")
    );
    wait(&w, "→ ACK").await;
    for _ in 0..10000 {
        ws.feed(Message::text(r#"42/chat,["hello",1]"#))
            .await
            .unwrap();
    }
    ws.send(Message::text("2")).await.unwrap();
    assert_eq!(
        timeout(Duration::from_secs(5), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
        Message::text("3")
    );
    let batch = w.drain();
    assert_eq!(batch.lines.len(), 200);
    assert_eq!(batch.skipped, 9800);
    drop(w);
    assert!(!matches!(
        timeout(Duration::from_secs(2), ws.next()).await.unwrap(),
        Some(Ok(Message::Text(_)))
    ));
}

async fn packet(stream: &mut TcpStream, header: u8) -> Vec<u8> {
    let mut head = [0; 2];
    timeout(Duration::from_secs(4), stream.read_exact(&mut head))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(head[0], header);
    assert!(head[1] < 128);
    let mut data = vec![0; head[1] as usize];
    stream.read_exact(&mut data).await.unwrap();
    data
}

#[tokio::test]
async fn mqtt_versions_subscribe_reconnect_publish_unsubscribe() {
    for v5 in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("mqtt://{}", listener.local_addr().unwrap());
        let w = live::launch(
            &url,
            Target::Mqtt(mqtt::Config {
                v5,
                ..Default::default()
            }),
            Default::default(),
            || {},
        )
        .unwrap();
        for attempt in 0..2 {
            let (mut tcp, _) = timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let hello = packet(&mut tcp, 16).await;
            assert_eq!(hello[6], if v5 { 5 } else { 4 });
            tcp.write_all(if v5 {
                &[32, 3, 0, 0, 0]
            } else {
                &[32, 2, 0, 0]
            })
            .await
            .unwrap();
            wait(&w, "●").await;
            if attempt == 0 {
                w.send
                    .send(Command::Subscribe {
                        topic: "a/+".into(),
                        qos: 1,
                    })
                    .await
                    .unwrap();
            }
            let sub = packet(&mut tcp, 0x82).await;
            assert!(sub.ends_with(b"a/+\x01"));
            let [a, b] = [sub[0], sub[1]];
            let ack = if v5 {
                vec![0x90, 4, a, b, 0, 1]
            } else {
                vec![0x90, 3, a, b, 1]
            };
            tcp.write_all(&ack).await.unwrap();
            wait(&w, "← SUBACK").await;
            if attempt == 0 {
                continue;
            }
            w.send
                .send(Command::Publish {
                    topic: "a/b".into(),
                    qos: 1,
                    retain: true,
                    text: "aa 02".into(),
                    hex: true,
                })
                .await
                .unwrap();
            let data = packet(&mut tcp, 0x33).await;
            assert!(data.ends_with(&[0xaa, 2]));
            tcp.write_all(&[0x40, 2, data[5], data[6]]).await.unwrap();
            wait(&w, "← PUBACK").await;
            w.send
                .send(Command::Unsubscribe("a/+".into()))
                .await
                .unwrap();
            let unsub = packet(&mut tcp, 0xa2).await;
            let [a, b] = [unsub[0], unsub[1]];
            let ack = if v5 {
                vec![0xb0, 4, a, b, 0, 0]
            } else {
                vec![0xb0, 2, a, b]
            };
            tcp.write_all(&ack).await.unwrap();
            wait(&w, "← UNSUBACK").await;
        }
    }
}
