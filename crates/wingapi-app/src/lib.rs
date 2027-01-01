//! GUI 与 CLI 共同使用的执行入口。取消会同时释放回环监听、请求和计时器。
use std::time::Duration;
use tokio::sync::oneshot;
use wingapi_domain::Request;
pub use wingapi_http::{Output, example, preview};
pub use wingapi_workspace::{inspect, verify};

pub struct Cancel(oneshot::Sender<()>);
pub struct Token(oneshot::Receiver<()>);

pub fn cancellation() -> (Cancel, Token) {
    let (tx, rx) = oneshot::channel();
    (Cancel(tx), Token(rx))
}

impl Cancel {
    pub fn stop(self) {
        let _ = self.0.send(());
    }
}

// 连接池依赖持续运行的 I/O 驱动，首次发送时再启动，纯查询不占用网络线程。
pub fn http_runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    use std::sync::OnceLock;
    use tokio::runtime::{Builder, Runtime};
    static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("wingapi-io")
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub fn execute(
    req: &Request,
    token: Token,
    progress: impl FnMut(&Output),
) -> Result<Output, String> {
    req.validate()?;
    let rt = http_runtime()?;
    rt.block_on(async {
        tokio::select!{
            biased;
            _ = token.0 => Err("已取消".into()),
            result = tokio::time::timeout(Duration::from_secs(50), wingapi_http::probe(req, progress)) => {
                result.map_err(|_| "本机测试超时")?.map_err(|e| e.to_string())
            }
        }
    })
}

pub fn run(path: &str) -> Result<Output, String> {
    let (_cancel, token) = cancellation();
    execute(&Request::new(path), token, |_| {})
}

#[cfg(test)]
mod tests {
    use super::*;
    use wingapi_domain::{ECHO, LARGE, LARGE_BYTES, PREVIEW_LIMIT, STREAM};

    #[test]
    fn closed_destination() {
        for s in [
            "https://example.invalid",
            "//host",
            "/lab/echo?x=2",
            "/lab/echo/../large",
        ] {
            assert!(run(s).unwrap_err().contains("本机"));
        }
    }

    #[test]
    fn round_trip() {
        let mut request = Request::new(ECHO);
        request.params = vec![
            ("名称".into(), "中文🚀 &=".into()),
            ("名称".into(), "2".into()),
        ];
        let (_c, t) = cancellation();
        let out = execute(&request, t, |_| {}).unwrap();
        assert_eq!(out.preview, example(&request));
        assert_eq!(out.status, 200);
    }

    #[test]
    fn bounded() {
        let out = run(LARGE).unwrap();
        assert_eq!(out.bytes, LARGE_BYTES);
        assert_eq!(out.preview.len(), PREVIEW_LIMIT);
    }

    #[test]
    fn cancel_after_first_chunk() {
        let (c, t) = cancellation();
        let mut c = Some(c);
        let result = execute(&Request::new(STREAM), t, |_| {
            if let Some(cancel) = c.take() {
                cancel.stop()
            }
        });
        assert!(c.is_none());
        assert_eq!(result.unwrap_err(), "已取消");
    }
}

pub mod api;
pub mod response_diff;
pub mod protocols;
pub mod automation;
pub mod capture;
pub mod compat;
pub mod curl;
pub mod docs;

pub mod hooks;
pub mod storage;
pub mod postman;
pub mod mock;
pub mod scripts;
pub mod pkce;
pub mod load;
