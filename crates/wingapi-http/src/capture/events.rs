//! 每个连接独立计时。只保留脱敏后的结构化内容，原始字节不进入记录队列。
use super::{Entry, Log, Message};
use crate::client::sse;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use url::Url;

#[derive(Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventInfo {
    pub stream: u64,
    pub seq: u64,
    pub first_ms: u64,
    pub gap_ms: u64,
    pub name: String,
}

pub(super) fn next_stream() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

pub struct Timeline {
    log: Log,
    base: Entry,
    stream: u64,
    seq: u64,
    first: u64,
    last: u64,
}

impl Timeline {
    pub fn new(log: &Log, source: &'static str, raw: &str, status: u16) -> Option<Self> {
        let mut url = Url::parse(raw).ok()?;
        // 消息只关联端点，忽略握手参数，HAR 使用对应的 HTTP 来源。
        url.set_query(None);
        match url.scheme() {
            "ws" => url.set_scheme("http").ok()?,
            "wss" => url.set_scheme("https").ok()?,
            _ => {}
        }
        let base = Entry::from_url(
            source,
            "GET",
            url,
            status,
            0,
            Message::default(),
            Message::default(),
        )
        .ok()?;
        Some(Self {
            log: log.clone(),
            base,
            stream: next_stream(),
            seq: 0,
            first: 0,
            last: 0,
        })
    }

    pub(crate) fn sse(&mut self, e: &sse::Event) {
        let name = if !valid_name(&e.name) {
            "message"
        } else {
            &e.name
        };
        self.publish(
            "SSE",
            name,
            e.ms,
            (!e.clipped).then_some(e.data.as_bytes()),
            e.data.len(),
        );
    }

    pub fn websocket(&mut self, sent: bool, ms: u64, data: Option<&[u8]>, bytes: usize) {
        self.publish(
            if sent { "WS-OUT" } else { "WS-IN" },
            if data.is_some() { "text" } else { "binary" },
            ms,
            data,
            bytes,
        );
    }

    fn publish(&mut self, method: &str, name: &str, ms: u64, data: Option<&[u8]>, bytes: usize) {
        self.seq += 1;
        if self.seq == 1 {
            self.first = ms;
            self.last = ms;
        }
        let mut row = self.base.clone();
        row.method = method.into();
        row.elapsed_ms = ms;
        row.event = Some(Box::new(EventInfo {
            stream: self.stream,
            seq: self.seq,
            first_ms: self.first,
            gap_ms: ms.saturating_sub(self.last),
            name: name.into(),
        }));
        self.last = ms;
        row.response
            .set_body("application/json", data, bytes as u64);
        if method == "SSE" && data == Some(b"[DONE]".as_slice()) {
            row.response.body = "[DONE]".into();
            row.response.omitted = false;
        }
        self.log.push(row);
    }
}

pub(super) struct EventReader {
    pub timeline: Timeline,
    parser: sse::Parser,
    stream: sse::Stream,
}

impl EventReader {
    pub fn new(timeline: Timeline) -> Self {
        Self {
            timeline,
            parser: Default::default(),
            stream: Default::default(),
        }
    }
    pub fn feed(&mut self, bytes: &[u8], ms: u64) {
        self.parser
            .publish(bytes, ms, &mut self.stream, &mut |e| self.timeline.sse(e));
        self.stream.events.clear();
    }
}
