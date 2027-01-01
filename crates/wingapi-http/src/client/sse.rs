//! 按字节拼接跨包的行，只在每个事件结束时发布一次。原始下载流不受预览上限影响。
use std::{collections::VecDeque, sync::Arc};

const PREVIEW: usize = 8192;

#[derive(Debug, serde::Serialize)]
pub struct Event {
    pub seq: u64,
    pub ms: u64,
    pub name: String,
    pub id: String,
    pub data: String,
    pub clipped: bool,
}

#[derive(Clone, Default, Debug)]
pub struct Stream {
    pub first_ms: Option<u64>,
    pub events: VecDeque<Arc<Event>>,
}

#[derive(Default)]
pub(crate) struct Parser {
    line: Vec<u8>,
    cr: bool,
    started: bool,
    name: String,
    id: String,
    data: Vec<u8>,
    clipped: bool,
    seq: u64,
}

impl Parser {
    #[cfg(test)]
    fn push(&mut self, bytes: &[u8], ms: u64, stream: &mut Stream) {
        self.publish(bytes, ms, stream, &mut |_| {});
    }
    pub(crate) fn publish(
        &mut self,
        bytes: &[u8],
        ms: u64,
        stream: &mut Stream,
        notify: &mut impl FnMut(&Arc<Event>),
    ) {
        for &b in bytes {
            let skip = self.cr && b == b'\n';
            self.cr = b == b'\r';
            if skip {
                continue;
            }
            if !matches!(b, b'\n' | b'\r') {
                if self.line.len() < PREVIEW + 8 {
                    self.line.push(b);
                } else if self.line.starts_with(b"data:") {
                    self.clipped = true;
                }
                continue;
            }
            let mut line = self.line.as_slice();
            if !self.started {
                line = line.strip_prefix(&[239, 187, 191]).unwrap_or(line);
                self.started = true;
            }
            if line.is_empty() {
                if !self.data.is_empty() {
                    self.seq += 1;
                    stream.first_ms.get_or_insert(ms);
                    if stream.events.len() >= 200 {
                        stream.events.pop_front();
                    }
                    self.data.pop();
                    stream.events.push_back(Arc::new(Event {
                        seq: self.seq,
                        ms,
                        name: std::mem::take(&mut self.name),
                        id: self.id.clone(),
                        data: String::from_utf8_lossy(&self.data).into_owned(),
                        clipped: self.clipped,
                    }));
                    notify(stream.events.back().unwrap());
                    self.data.clear();
                }
                self.name.clear();
                self.clipped = false;
            } else {
                let (field, value) = match line.iter().position(|&b| b == b':') {
                    Some(i) => (
                        &line[..i],
                        line[i + 1..].strip_prefix(b" ").unwrap_or(&line[i + 1..]),
                    ),
                    None => (line, &[][..]),
                };
                match field {
                    b"data" => {
                        let room = PREVIEW.saturating_sub(self.data.len());
                        self.clipped |= room < value.len() || room == 0;
                        if room > 0 {
                            self.data.extend_from_slice(&value[..room.min(value.len())]);
                            self.data.push(b'\n');
                        }
                    }
                    b"event" => {
                        self.name =
                            String::from_utf8_lossy(&value[..value.len().min(256)]).into_owned()
                    }
                    b"id" if !value.contains(&0) => {
                        self.id =
                            String::from_utf8_lossy(&value[..value.len().min(256)]).into_owned()
                    }
                    _ => {}
                }
            }
            self.line.clear();
        }
    }
}

#[test]
fn split_lines_and_bound_memory() {
    let mut p = Parser::default();
    let mut s = Stream::default();
    for b in "\u{feff}:ping\r\nid: 9\revent: delta\ndata: 中\r\ndata: 文\r\n\r\n".bytes() {
        p.push(&[b], 12, &mut s);
    }
    assert_eq!(s.events.len(), 1);
    assert_eq!(s.events[0].data, "中\n文");
    assert_eq!(s.events[0].name, "delta");
    for _ in 0..210 {
        p.push(b"data:\n\n", 99, &mut s);
    }
    p.push(
        format!("data: {}\n\n", "a".repeat(20000)).as_bytes(),
        120,
        &mut s,
    );
    assert_eq!(s.events.len(), 200);
    assert_eq!(s.first_ms, Some(12));
    let e = s.events.back().unwrap();
    assert_eq!(
        (e.seq, e.id.as_str(), e.data.len(), e.clipped),
        (212, "9", PREVIEW, true)
    );
}
