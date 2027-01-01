//! 长连接的控制指令与预览分离。界面卡顿只淘汰预览，不阻塞协议心跳和确认。
use super::{
    mqtt,
    native::{self, Network},
    socketio,
};
use crate::api::Result;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;
use url::Url;

pub enum Target {
    SocketIo(socketio::Config),
    Mqtt(mqtt::Config),
}

pub enum Command {
    Emit {
        event: String,
        data: String,
        ack: bool,
    },
    Subscribe {
        topic: String,
        qos: u8,
    },
    Unsubscribe(String),
    Publish {
        topic: String,
        qos: u8,
        retain: bool,
        text: String,
        hex: bool,
    },
}

pub const HISTORY: usize = 200;
const PREVIEW_BYTES: usize = 64 * native::LOG;

#[derive(Default)]
pub struct Batch {
    bytes: usize,
    pub lines: VecDeque<String>,
    pub skipped: u64,
    pub connected: bool,
    pub finished: bool,
    pub subscriptions: Option<Vec<(String, u8)>>,
}

pub(super) struct Feed {
    batch: Mutex<Batch>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Feed {
    pub fn log(&self, kind: &str, text: &str) {
        let mut line = String::with_capacity((kind.len() + text.len() + 2).min(native::LOG + 32));
        for part in [kind, "  ", text] {
            let max = native::LOG - line.len();
            if part.len() > max {
                line.push_str(&part[..part.floor_char_boundary(max)]);
                line.push('…');
                break;
            }
            line.push_str(part);
        }
        let mut state = self.batch.lock().unwrap();
        let wake = state.lines.is_empty();
        if kind == "■" {
            state.finished = true;
            state.connected = false;
        }
        // 短消息可装满整屏历史，长消息仍受同一个字节上限约束。
        while state.lines.len() >= HISTORY || state.bytes + line.len() > PREVIEW_BYTES {
            let Some(old) = state.lines.pop_front() else {
                break;
            };
            state.bytes -= old.len();
            state.skipped += 1;
        }
        state.bytes += line.len();
        state.lines.push_back(line);
        drop(state);
        if wake {
            (self.wake)();
        }
    }

    pub fn subscriptions(&self, topics: &std::collections::BTreeMap<String, u8>) {
        self.batch.lock().unwrap().subscriptions =
            Some(topics.iter().map(|(k, v)| (k.clone(), *v)).collect());
        (self.wake)();
    }

    pub fn connected(&self, protocol: &str) {
        self.batch.lock().unwrap().connected = true;
        self.log("●", protocol);
    }
}

pub struct Worker {
    pub send: mpsc::Sender<Command>,
    feed: Arc<Feed>,
    task: tokio::task::JoinHandle<()>,
}

impl Worker {
    pub fn drain(&self) -> Batch {
        let mut state = self.feed.batch.lock().unwrap();
        let batch = std::mem::take(&mut *state);
        state.connected = batch.connected;
        state.finished = batch.finished;
        batch
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn launch(
    raw: &str,
    target: Target,
    network: Network,
    wake: impl Fn() + Send + Sync + 'static,
) -> Result<Worker> {
    let url = native::address(raw, &network)?;
    let (send, commands) = mpsc::channel(8);
    let feed = Arc::new(Feed {
        batch: Mutex::default(),
        wake: Box::new(wake),
    });
    let output = feed.clone();
    let task = crate::http_runtime()?.spawn(async move {
        let result = run(url, target, network, commands, &output).await;
        output.log("■", &result.unwrap_or_else(|e| e));
    });
    Ok(Worker { send, feed, task })
}

async fn run(
    url: Url,
    target: Target,
    network: Network,
    mut commands: mpsc::Receiver<Command>,
    feed: &Feed,
) -> Result<String> {
    let mut subscriptions = std::collections::BTreeMap::new();
    let mut retries = 0;
    let mut established = false;
    loop {
        let start = tokio::time::Instant::now();
        let result = match &target {
            Target::Mqtt(cfg) => {
                mqtt::session(&url, cfg, &network, &mut commands, feed, &mut subscriptions).await
            }
            Target::SocketIo(cfg) => {
                socketio::session(url.clone(), cfg, &network, &mut commands, feed).await
            }
        };
        let Err(error) = result else { return result };
        let connected = std::mem::take(&mut feed.batch.lock().unwrap().connected);
        established |= connected;
        if connected && start.elapsed() > Duration::from_secs(30) {
            retries = 0;
        }
        if !established || retries >= 5 {
            return Err(error);
        }
        let seconds = 1 << retries;
        retries += 1;
        feed.log("↻", &format!("{error} · {seconds}s"));
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        // 重连只恢复订阅，绝不自动重发用户提交的事件和发布消息。
        while commands.try_recv().is_ok() {
            feed.log("×", "连接中断，已取消尚未发送的操作");
        }
    }
}

#[test]
fn large_previews_obey_byte_limit_and_wake_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    let feed = Feed {
        batch: Mutex::default(),
        wake: Box::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        }),
    };
    let text = "中文".repeat(2000);
    for _ in 0..100 {
        feed.log("←", &text);
    }
    let batch = feed.batch.lock().unwrap();
    assert!(batch.bytes <= PREVIEW_BYTES);
    assert_eq!(
        batch.bytes,
        batch.lines.iter().map(String::len).sum::<usize>()
    );
    assert_eq!(batch.lines.len() as u64 + batch.skipped, 100);
    assert!(batch.skipped > 0);
    assert!(batch.lines.back().unwrap().ends_with('…'));
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
}
