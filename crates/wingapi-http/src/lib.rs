//! 单次回环探针，服务端和客户端生命周期都绑定到同一个运行任务。
use reqwest::{Client, Url, redirect::Policy};
use serde_json::json;
use std::error::Error;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::sleep;
use wingapi_domain::{LARGE, LARGE_BYTES, PAGE, PREVIEW_LIMIT, PROFILE, Request, STREAM};

type Failure = Box<dyn Error + Send + Sync>;

#[derive(Debug, Clone)]
pub struct Output {
    pub status: u16,
    pub bytes: usize,
    pub first: Duration,
    pub elapsed: Duration,
    pub preview: String,
    pub content_type: String,
}

pub fn example(req: &Request) -> String {
    let param = |k: &str, fallback: &'static str| {
        req.params
            .iter()
            .find(|(name, _)| name == k)
            .map(|(_, v)| v.as_str())
            .unwrap_or(fallback)
    };
    let body = match req.path.as_str() {
        PAGE => json!({
            "code": 200,
            "message": "success",
            "data": {
                "libraryId": param("libraryId","10001"),
                "editionCount": 1,
                "binding": param("binding","Art"),
                "enabled": true,
                "formats": ["print", "audio"]
            }
        }),
        PROFILE => json!({
            "code": 200,
            "data": {
                "libraryId": param("libraryId","10001"),
                "name": "示例图书",
                "status": "active"
            }
        }),
        LARGE => json!({"bytes":LARGE_BYTES,"previewLimit":PREVIEW_LIMIT}),
        STREAM => return "event: pulse\ndata: 1\n\nevent: pulse\ndata: 2".to_string(),
        _ => json!({"path":req.path,"params":req.params}),
    };
    serde_json::to_string_pretty(&body).expect("示例可序列化")
}

async fn serve(listener: TcpListener) -> Result<(), Failure> {
    let (mut io, _) = listener.accept().await?;
    let mut header = Vec::new();
    let mut buf = [0u8; 2048];
    while !header.ends_with(b"\r\n\r\n") {
        let n = io.read(&mut buf).await?;
        if n == 0 || header.len() + n > 32768 {
            return Err("无效的测试请求".into());
        }
        header.extend_from_slice(&buf[..n]);
    }
    let raw = std::str::from_utf8(&header)?
        .split_ascii_whitespace()
        .nth(1)
        .ok_or("缺少路径")?;
    let url = Url::parse(&format!("http://127.0.0.1{raw}"))?;
    let req = Request {
        path: url.path().to_owned(),
        params: url.query_pairs().into_owned().collect(),
    };
    req.validate()?;
    let kind = if req.path == STREAM {
        "text/event-stream"
    } else {
        "application/json"
    };
    io.write_all(
        format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .await?;
    match req.path.as_str() {
        LARGE => {
            // 生成合法的单行 JSON 字符串，避免测试服务自身分配整份正文。
            let block = vec![b'x'; 64 * 1024];
            io.write_all(b"\"").await?;
            let mut left = LARGE_BYTES - 2;
            while left > 0 {
                let n = left.min(block.len());
                io.write_all(&block[..n]).await?;
                left -= n;
            }
            io.write_all(b"\"").await?;
        }
        STREAM => {
            for number in 1..=120 {
                io.write_all(format!("event: pulse\ndata: {number}\n\n").as_bytes())
                    .await?;
                sleep(Duration::from_millis(250)).await;
            }
        }
        _ => io.write_all(example(&req).as_bytes()).await?,
    }
    io.shutdown().await?;
    Ok(())
}

fn url_for(req: &Request, base: &str) -> Result<Url, Failure> {
    req.validate()?;
    let mut url = Url::parse(base)?;
    url.set_path(&req.path);
    for (k, v) in &req.params {
        url.query_pairs_mut().append_pair(k, v);
    }
    if url.as_str().len() > 30000 {
        return Err("参数编码后过长".into());
    }
    Ok(url)
}

pub fn preview(req: &Request) -> Result<String, String> {
    url_for(req, "http://127.0.0.1")
        .map(|url| {
            format!(
                "GET {} HTTP/1.1\nHost: 127.0.0.1:<临时端口>",
                url.as_str().trim_start_matches("http://127.0.0.1")
            )
        })
        .map_err(|e| e.to_string())
}

// 回环服务只产生 UTF-8，分块或达到预览上限时丢弃末尾不完整的字符。
fn text_prefix(bytes: &[u8]) -> &str {
    match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap_or_default(),
    }
}

pub async fn probe(req: &Request, mut progress: impl FnMut(&Output)) -> Result<Output, Failure> {
    req.validate()?;
    let start = Instant::now();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let url = url_for(req, &format!("http://{}", listener.local_addr()?))?;
    let client = Client::builder()
        .tls_built_in_native_certs(false)
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(45))
        .build()?;
    let receive = async {
        let mut res = client.get(url).send().await?;
        let mut out = Output {
            status: res.status().as_u16(),
            bytes: 0,
            first: Duration::ZERO,
            elapsed: Duration::ZERO,
            preview: String::new(),
            content_type: res.headers()["content-type"].to_str()?.into(),
        };
        let mut buf = Vec::new();
        let mut last = None;
        while let Some(chunk) = res.chunk().await? {
            if out.bytes == 0 {
                out.first = start.elapsed()
            }
            out.bytes += chunk.len();
            let space = PREVIEW_LIMIT - buf.len();
            buf.extend_from_slice(&chunk[..space.min(chunk.len())]);
            if last.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(80)) {
                out.elapsed = start.elapsed();
                out.preview = text_prefix(&buf).to_owned();
                progress(&out);
                last = Some(Instant::now());
            }
        }
        out.elapsed = start.elapsed();
        out.preview = text_prefix(&buf).to_owned();
        Ok::<_, Failure>(out)
    };
    let (_, out) = tokio::try_join!(serve(listener), receive)?;
    if req.path == LARGE && out.bytes != LARGE_BYTES {
        return Err("大响应提前结束".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_respects_utf8_boundary() {
        let text = "图书🚀";
        for n in 0..=text.len() {
            assert_eq!(
                text_prefix(&text.as_bytes()[..n]),
                &text[..text.floor_char_boundary(n)]
            );
        }
    }
}

pub mod capture;
pub mod certificates;
pub mod client;
pub mod mock;
pub mod proxy;
pub mod session;
