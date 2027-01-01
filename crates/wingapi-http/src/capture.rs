//! 所有入口先清洗再入队。队列只保存不可变的会话记录，读取时只复制 Arc。
mod events;
pub mod har;
pub use events::{EventInfo, Timeline};
mod relay;
pub use relay::{Mode, Server, origin};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use url::Url;
use wingapi_domain::api::{Http, Result, secret};

pub const BODY_LIMIT: usize = 32 * 1024;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 1000;

fn sensitive(name: &str) -> bool {
    secret(name)
        || [
            "sign",
            "pin",
            "otp",
            "cvv",
            "cvc",
            "cardnumber",
            "card_number",
            "refresh",
            "x-auth",
        ]
        .iter()
        .any(|key| name.eq_ignore_ascii_case(key))
}

fn scrub(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(scrub),
        Value::Object(fields) => {
            for (name, v) in fields {
                if sensitive(name) {
                    *v = json!("[redacted]");
                } else {
                    scrub(v)
                }
            }
        }
        _ => {}
    }
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub omitted: bool,
    pub bytes: u64,
}

impl Message {
    pub fn new<'a>(
        headers: impl Iterator<Item = (&'a str, &'a str)>,
        mime: &str,
        data: Option<&[u8]>,
        bytes: u64,
    ) -> Self {
        let mut msg = Self::from_headers(headers);
        msg.set_body(mime, data, bytes);
        msg
    }
    fn from_headers<'a>(headers: impl Iterator<Item = (&'a str, &'a str)>) -> Self {
        let mut msg = Self::default();
        let mut size = 0;
        for (key, value) in headers {
            if key.len() > 128 || value.len() > 2048 || key.starts_with(':') {
                continue;
            }
            let lower;
            let key = if key.bytes().any(|b| b.is_ascii_uppercase()) {
                lower = key.to_ascii_lowercase();
                lower.as_str()
            } else {
                key
            };
            if matches!(
                key,
                "host"
                    | "content-length"
                    | "transfer-encoding"
                    | "connection"
                    | "upgrade"
                    | "keep-alive"
                    | "te"
                    | "trailer"
                    | "origin"
                    | "referer"
                    | "location"
                    | "content-encoding"
                    | "accept-encoding"
                    | "proxy-authenticate"
            ) || key.starts_with("sec-")
                || key.starts_with("proxy-")
                || sensitive(key)
            {
                continue;
            }
            size += key.len() + value.len();
            if size > 8192 || msg.headers.len() >= 64 {
                break;
            }
            msg.headers.push((key.into(), value.into()));
        }
        msg
    }
    fn set_body(&mut self, mime: &str, data: Option<&[u8]>, bytes: u64) {
        self.bytes = bytes;
        let Some(raw) = data.filter(|v| v.len() <= BODY_LIMIT) else {
            self.omitted = true;
            return;
        };
        if raw.is_empty() {
            return;
        }
        let mime = self
            .headers
            .iter()
            .find(|(k, _)| k == "content-type")
            .map_or(mime, |(_, v)| v.as_str());
        let mime = mime.split(';').next().unwrap_or("").trim();
        if mime.eq_ignore_ascii_case("application/x-www-form-urlencoded") {
            self.body = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(url::form_urlencoded::parse(raw).filter(|(k, _)| !sensitive(k)))
                .finish();
        } else if let Ok(mut doc) = serde_json::from_slice::<Value>(raw)
            && (doc.is_object() || doc.is_array())
        {
            scrub(&mut doc);
            self.body = doc.to_string();
        } else {
            // 不能可靠地按字段脱敏时只记录长度，不显示二进制、纯文本和残缺的 JSON。
            self.omitted = true;
        }
        if self.body.len() > BODY_LIMIT {
            self.body = String::new();
            self.omitted = true;
        }
    }
    fn size(&self) -> usize {
        self.body.capacity()
            + self.headers.capacity() * std::mem::size_of::<(String, String)>()
            + self
                .headers
                .iter()
                .map(|(k, v)| k.capacity() + v.capacity())
                .sum::<usize>()
    }
}

#[derive(Clone)]
enum Start {
    Live(std::time::Duration),
    Imported(Box<str>),
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: u64,
    #[serde(skip)]
    started: Start,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<Box<EventInfo>>,
    pub source: &'static str,
    pub method: String,
    pub url: String,
    pub status: u16,
    pub elapsed_ms: u64,
    pub request: Message,
    pub response: Message,
    #[serde(skip)]
    search: std::sync::OnceLock<Box<str>>,
}
impl Entry {
    pub fn new(
        source: &'static str,
        method: &str,
        raw: &str,
        status: u16,
        elapsed_ms: u64,
        request: Message,
        response: Message,
    ) -> Result<Self> {
        if raw.len() > 8192 {
            return Err("请求格式无效".into());
        }
        let url = Url::parse(raw).map_err(|_| "地址无效")?;
        Self::from_url(source, method, url, status, elapsed_ms, request, response)
    }
    fn from_url(
        source: &'static str,
        method: &str,
        mut url: Url,
        status: u16,
        elapsed_ms: u64,
        request: Message,
        response: Message,
    ) -> Result<Self> {
        if url.as_str().len() > 8192
            || method.len() > 32
            || reqwest::Method::from_bytes(method.as_bytes()).is_err()
            || method.eq_ignore_ascii_case("CONNECT")
            || !(status == 0 || (100..600).contains(&status))
        {
            return Err("请求格式无效".into());
        }
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("仅支持不含凭据的 HTTP/HTTPS 地址".into());
        }
        url.set_fragment(None);
        if url.query().is_some() {
            let query = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(url.query_pairs().filter(|(k, _)| !sensitive(k)))
                .finish();
            url.set_query((!query.is_empty()).then_some(&query));
        }
        Ok(Self {
            id: 0,
            started: Start::Live(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .saturating_sub(std::time::Duration::from_millis(elapsed_ms)),
            ),
            source,
            event: None,
            method: method.into(),
            url: url.into(),
            status,
            elapsed_ms,
            request,
            response,
            search: Default::default(),
        })
    }
    pub fn is_observation(&self) -> bool {
        matches!(self.method.as_str(), "SSE" | "WS-IN" | "WS-OUT" | "TLS")
    }
    pub fn matches(&self, filter: &str) -> bool {
        let search = self.search.get_or_init(|| {
            let mut key = format!(
                "{} {} {} {}",
                self.source,
                self.method,
                self.target(),
                self.status
            );
            if let Some(e) = &self.event {
                key.push_str(&format!(" @{} {}", e.stream, e.name));
            }
            key.make_ascii_lowercase();
            key.into_boxed_str()
        });
        filter.split_whitespace().all(|term| {
            if let Some(id) = term.strip_prefix('@').and_then(|s| s.parse::<u64>().ok()) {
                self.event.as_ref().is_some_and(|e| e.stream == id)
            } else {
                search.contains(term)
            }
        })
    }
    pub fn target(&self) -> &str {
        self.url.split('?').next().unwrap_or("")
    }
    pub fn summary(&self) -> Value {
        json!(self.summary_ref())
    }
    pub fn summary_ref(&self) -> impl Serialize + '_ {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Summary<'a> {
            id: u64,
            source: &'a str,
            method: &'a str,
            url: &'a str,
            status: u16,
            elapsed_ms: u64,
            bytes: u64,
            request_omitted: bool,
            response_omitted: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            stream: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            seq: Option<u64>,
        }
        Summary {
            id: self.id,
            source: self.source,
            method: &self.method,
            url: self.target(),
            status: self.status,
            elapsed_ms: self.elapsed_ms,
            bytes: self.response.bytes,
            request_omitted: self.request.omitted,
            response_omitted: self.response.omitted,
            stream: self.event.as_ref().map(|e| e.stream),
            seq: self.event.as_ref().map(|e| e.seq),
        }
    }
    fn size(&self) -> usize {
        std::mem::size_of::<Self>()
            + match &self.started {
                Start::Imported(date) => date.len(),
                Start::Live(_) => 0,
            }
            + self.event.as_ref().map_or(0, |e| std::mem::size_of::<EventInfo>() + 32 + 2 * e.name.capacity())
            + self.method.capacity()
            + self.url.capacity()
            // 预留首次筛选时才生成的检索文本，避免入队与淘汰时的计费不同。
            + self.source.len()
            + self.method.len()
            + self.url.len()
            + 6
            + self.request.size()
            + self.response.size()
    }
}

#[derive(Default)]
struct Queue {
    rows: VecDeque<Arc<Entry>>,
    bytes: usize,
    next: u64,
    evicted: usize,
    notify_at: u64,
    generation: u64,
}
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Queue>>, Arc<std::sync::Condvar>, Option<u64>);
impl Log {
    // 让停止前建立的长连接无法写入下一次抓包。
    pub fn writer(&self) -> Self {
        Self(
            self.0.clone(),
            self.1.clone(),
            Some(self.0.lock().unwrap().generation),
        )
    }
    pub fn stop_writers(&self) {
        self.0.lock().unwrap().generation += 1;
    }
    pub fn push(&self, mut entry: Entry) {
        let size = entry.size();
        let mut removed = None;
        let mut q = self.0.lock().unwrap();
        if self.2.is_some_and(|g| g != q.generation) {
            return;
        }
        q.next += 1;
        entry.id = q.next;
        q.bytes += size;
        q.rows.push_back(Arc::new(entry));
        while q.rows.len() > MAX_ROWS || q.bytes > MAX_BYTES {
            if let Some(first) = q.rows.pop_front() {
                q.bytes -= first.size();
                q.evicted += 1;
                removed = Some(first);
            }
        }
        let notify = q.next == q.notify_at;
        drop(q);
        // 常见的一进一出在锁外释放正文和请求头。
        drop(removed);
        if notify {
            self.1.notify_one();
        }
    }
    // 仅 CLI 前台有一个实时消费者。空闲时首条立即唤醒，连续到达时最多合并 1 ms。
    pub fn wait_batch(&self, last: u64, end: u64, rows: &mut Vec<Arc<Entry>>) {
        rows.clear();
        let mut q = self.0.lock().unwrap();
        if q.next <= last {
            q.notify_at = last + 1;
            q = self.1.wait_while(q, |q| q.next <= last).unwrap();
        }
        let target = last.saturating_add(32).min(end);
        if q.next > last + 1 && q.next < target {
            q.notify_at = target;
            (q, _) = self
                .1
                .wait_timeout_while(q, std::time::Duration::from_millis(1), |q| q.next < target)
                .unwrap();
        }
        q.notify_at = 0;
        let start = q.rows.len().saturating_sub((q.next - last) as usize);
        rows.extend(q.rows.range(start..).cloned());
    }
    pub fn append(&self, other: Self) {
        let rows = {
            let mut q = other.0.lock().unwrap();
            q.bytes = 0;
            std::mem::take(&mut q.rows)
        };
        for row in rows {
            self.push(Arc::unwrap_or_clone(row));
        }
    }
    pub fn clear(&self) {
        let mut q = self.0.lock().unwrap();
        q.rows.clear();
        q.bytes = 0;
        q.evicted = 0;
    }
    pub fn stats(&self) -> (u64, usize, usize) {
        let q = self.0.lock().unwrap();
        (q.next, q.rows.len(), q.evicted)
    }
    pub fn rows(&self, query: &str) -> Vec<Arc<Entry>> {
        let rows = self
            .0
            .lock()
            .unwrap()
            .rows
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        if query.trim().is_empty() {
            return rows;
        }
        let filter = query.to_lowercase();
        rows.into_iter().filter(|e| e.matches(&filter)).collect()
    }
    // 只取上一帧之后的新记录，在锁外淘汰旧行并匹配筛选条件。
    pub fn refresh_rows(&self, last: u64, filter: &str, rows: &mut Vec<Arc<Entry>>) -> u64 {
        let q = self.0.lock().unwrap();
        let latest = q.next;
        let first = q.rows.front().map_or(latest + 1, |e| e.id);
        let start = q
            .rows
            .len()
            .saturating_sub(latest.saturating_sub(last) as usize);
        let old_len = rows.len();
        rows.extend(q.rows.range(start..).cloned());
        drop(q);
        if !filter.is_empty() {
            let mut i = 0;
            rows.retain(|e| {
                i += 1;
                e.id >= first && (i <= old_len || e.matches(filter))
            });
        } else {
            let expired = rows.partition_point(|e| e.id < first);
            rows.drain(..expired);
        }
        latest
    }
    pub fn get(&self, id: u64) -> Result<Arc<Entry>> {
        let q = self.0.lock().unwrap();
        q.rows
            .back()
            .and_then(|last| last.id.checked_sub(id))
            .and_then(|offset| q.rows.iter().rev().nth(offset as usize))
            .cloned()
            .ok_or("找不到记录，请刷新列表".into())
    }
    pub(crate) fn trace(&self, h: &Http, r: &crate::client::Response) {
        let req = Message::new(
            h.headers
                .iter()
                .map(|f| (f.name.as_str(), f.value.as_str())),
            "",
            (!h.has_files() && h.mode != "multipart").then_some(h.body.as_bytes()),
            if h.has_files() {
                0
            } else {
                h.body.len() as u64
            },
        );
        let res = Message::new(
            r.headers.iter().map(|(k, v)| (k.as_str(), v.as_str())),
            "",
            (!r.truncated && !r.binary).then_some(r.body.as_bytes()),
            r.bytes,
        );
        if let Ok(e) = Entry::new("WingApi", &h.method, &h.path, r.status, r.elapsed_ms, req, res) {
            self.push(e)
        }
    }
}
