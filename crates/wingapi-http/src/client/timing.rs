//! 只记录本次发送的时间，不存储地址、请求头或凭据。
use hyper_util::client::legacy::connect::dns::GaiResolver;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::{cell::Cell, sync::Arc, time::Instant};
use tower::{Service, ServiceBuilder};

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    pub redirect_us: u64,
    pub prepare_us: u64,
    pub dns_us: Option<u64>,
    pub connect_us: Option<u64>,
    pub wait_us: u64,
    pub body_us: u64,
    pub https: bool,
}
impl Timing {
    pub fn total_us(&self) -> u64 {
        self.redirect_us
            + self.prepare_us
            + self.dns_us.unwrap_or(0)
            + self.connect_us.unwrap_or(0)
            + self.wait_us
            + self.body_us
    }
}

// 通过异步任务作用域隔离并发请求。连接池命中时不会调用连接器。
tokio::task_local! {
    static CONNECTION: Cell<Option<(Option<u64>, u64)>>;
    static DNS: Cell<Option<u64>>;
}

struct Resolver;
impl Resolve for Resolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let start = Instant::now();
            // 沿用 reqwest 默认的系统解析器，只在原有查询外计时。
            let addrs = GaiResolver::new().call(name.as_str().parse()?).await?;
            let _ = DNS.try_with(|d| d.set(Some(start.elapsed().as_micros() as u64)));
            Ok(Box::new(addrs) as Addrs)
        })
    }
}

async fn connect<T, E>(future: impl Future<Output = Result<T, E>>) -> Result<T, E> {
    let start = Instant::now();
    DNS.scope(Cell::new(None), async {
        let conn = future.await?;
        let elapsed = start.elapsed().as_micros() as u64;
        let _ = CONNECTION.try_with(|c| c.set(Some((DNS.with(Cell::get), elapsed))));
        Ok(conn)
    })
    .await
}

pub(super) fn instrument(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder
        .dns_resolver(Arc::new(Resolver))
        .connector_layer(ServiceBuilder::new().map_future(connect))
}

pub(super) async fn send(
    request: reqwest::RequestBuilder,
    start: Instant,
    timing: &mut Timing,
) -> Result<reqwest::Response, reqwest::Error> {
    let ready = start.elapsed().as_micros() as u64;
    timing.prepare_us = ready - timing.redirect_us;
    CONNECTION
        .scope(Cell::new(None), async {
            let response = request.send().await?;
            let elapsed = start.elapsed().as_micros() as u64 - ready;
            timing.https = response.url().scheme() == "https";
            timing.wait_us = elapsed;
            if let Some((dns, connected)) = CONNECTION.with(Cell::get) {
                timing.dns_us = dns;
                timing.connect_us = Some(connected.saturating_sub(dns.unwrap_or(0)));
                timing.wait_us = elapsed.saturating_sub(connected);
            }
            Ok(response)
        })
        .await
}

#[cfg(test)]
#[tokio::test]
async fn timing_follows_real_connections_and_redirects() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time::{Duration, sleep, timeout};
    use wingapi_domain::api::Http;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = Arc::new(tokio::sync::Notify::new());
    let first_byte = received.clone();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        for i in 0..3 {
            let mut request = vec![];
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            sleep(Duration::from_millis(12)).await;
            if i == 1 {
                stream
                    .write_all(
                        b"HTTP/1.1 302 Found\r\nLocation: /done\r\nContent-Length: 0\r\n\r\n",
                    )
                    .await
                    .unwrap();
            } else {
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\no")
                    .await
                    .unwrap();
                // 客户端收到首字节后再延迟发送剩余正文，避免调度延迟被计入等待响应头的时间。
                first_byte.notified().await;
                sleep(Duration::from_millis(12)).await;
                stream.write_all(b"k").await.unwrap();
            }
        }
    });
    for i in 0..2 {
        let request = Http {
            path: format!("http://localhost:{port}/"),
            follow: true,
            ..Default::default()
        };
        let progress = |r: &super::Response| {
            if r.bytes == 1 {
                received.notify_one();
            }
        };
        let response = timeout(Duration::from_secs(5), super::run(request, None, progress))
            .await
            .unwrap()
            .unwrap();
        let timing = response.timing;
        assert_eq!(response.redirects, i);
        assert_eq!(timing.total_us() / 1000, response.elapsed_ms);
        assert!(
            timing.wait_us >= 10_000 && timing.body_us >= 10_000,
            "{timing:?}"
        );
        assert_eq!(timing.dns_us.is_some(), i == 0);
        assert_eq!(timing.connect_us.is_some(), i == 0);
        assert_eq!(timing.redirect_us >= 10_000, i == 1);
    }
    server.await.unwrap();
}
