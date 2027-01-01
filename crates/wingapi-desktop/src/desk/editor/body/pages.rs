//! 大响应只加载当前分段。跨段搜索在后台按块运行，末尾与下一段重叠一个关键词。
use super::*;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    sync::Mutex,
};
const PAGE: usize = 128 * 1024;
type FileRef = Arc<Mutex<File>>;
type Segment = (usize, String, Option<usize>);

fn read(
    file: &FileRef,
    total: usize,
    from: usize,
    query: &str,
) -> std::io::Result<Option<Segment>> {
    let mut f = file
        .lock()
        .map_err(|_| std::io::Error::other("缓存不可用"))?;
    let mut data = vec![0; PAGE + query.len() + 6];
    let mut pos = from;
    while pos < total {
        let offset = pos.saturating_sub(3);
        f.seek(SeekFrom::Start(offset as u64))?;
        let n = data.len().min(total - offset);
        f.read_exact(&mut data[..n])?;
        let boundary = |mut i: usize| {
            while i > 0 && i < n && data[i] & 0xc0 == 0x80 {
                i -= 1
            }
            i
        };
        let start = boundary(pos - offset);
        let end = boundary((pos - offset + PAGE + query.len()).min(n));
        let text = std::str::from_utf8(&data[start..end]).map_err(std::io::Error::other)?;
        if query.is_empty() {
            return Ok(Some((offset + start, text.into(), None)));
        }
        if let Some((hit, _)) = text
            .match_indices(query)
            .find(|(i, _)| offset + start + i >= pos)
        {
            return Ok(Some((offset + start, text.into(), Some(hit))));
        }
        pos += PAGE;
    }
    Ok(None)
}
#[derive(Default)]
pub(super) struct Pages {
    rx: Option<Receiver<std::io::Result<Option<Segment>>>>,
    start: usize,
    text: String,
    hit: Option<usize>,
    query: String,
    note: &'static str,
}
pub(super) fn show(
    ui: &mut Ui<'_>,
    r: &Response,
    v: &mut View,
    query: &mut String,
    focus: bool,
    room: f32,
) -> bool {
    let p = &mut v.pages;
    let total = r.bytes as usize;
    if let Some(rx) = &p.rx {
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            answer => {
                p.rx = None;
                match answer {
                    Ok(Ok(Some((start, text, hit)))) => {
                        p.start = start;
                        p.text = text;
                        p.hit = hit;
                        p.note = "";
                        v.index = Index::default();
                    }
                    Ok(Ok(None)) => {
                        p.note = "未找到更多匹配";
                        p.hit = None;
                    }
                    _ => p.note = "无法读取缓存，请下载完整文件",
                }
            }
        }
    }
    let p = &mut v.pages;
    let busy = p.rx.is_some();
    let mut focused = false;
    let mut load = None;
    let mut search = String::new();
    ui.row()
        .w_fill()
        .h(32)
        .items_center()
        .gap(5)
        .children(|ui| {
            if ui
                .button(tr("上一段"))
                .small()
                .ghost()
                .disabled(busy || p.start == 0)
                .clicked()
            {
                load = Some(p.start.saturating_sub(PAGE - 4));
            }
            let end = p.start + p.text.len();
            ui.text(format!("{} / {}", panels::bytes(end), panels::bytes(total)))
                .text_sm()
                .muted();
            if ui
                .button(tr("下一段"))
                .small()
                .ghost()
                .disabled(busy || end >= total)
                .clicked()
            {
                load = Some(end);
            }
            focused = response_search(ui, query, focus);
            if ui
                .button(tr("下一个匹配"))
                .small()
                .disabled(busy || query.is_empty() || query.len() > 4096)
                .clicked()
            {
                search = query.clone();
                load = Some(if p.query == search {
                    p.hit.map_or(0, |hit| p.start + hit + search.len())
                } else {
                    0
                });
            }
            if busy {
                ui.spinner().size(16);
            }
        });
    if !p.note.is_empty() {
        ui.text(tr(p.note)).muted().text_sm();
    }
    if let Some(from) =
        load.or_else(|| (p.text.is_empty() && !busy && p.note.is_empty()).then_some(0))
    {
        let file = r.pages.as_ref().unwrap().clone();
        let (tx, rx) = mpsc::channel();
        p.rx = Some(rx);
        p.query = search.clone();
        let wake = ui.waker();
        std::thread::spawn(move || {
            if tx.send(read(&file, total, from, &search)).is_ok() {
                wake.wake();
            }
        });
    }
    if !p.text.is_empty() {
        let idx = &mut v.index;
        idx.update(1, &p.text, query);
        if let Some(hit) = p.hit
            && query == &p.query
            && idx.jump
        {
            idx.cursor = idx.hits.binary_search(&(hit as u32)).unwrap_or(0);
        }
        preferences::with_editor(ui, |ui| idx.large(ui, &p.text, room, None));
    }
    focused
}

#[test]
fn search_across_utf8_page_boundary() {
    use std::io::Write;
    let mut f = tempfile::tempfile().unwrap();
    let text = format!("{}你好世界尾部", "x".repeat(PAGE - 2));
    f.write_all(text.as_bytes()).unwrap();
    let file = Arc::new(Mutex::new(f));
    let (_, s, hit) = read(&file, text.len(), 0, "你好世界").unwrap().unwrap();
    assert!(s.contains("你好世界"));
    assert_eq!(hit, Some(PAGE - 2));
    let (_, s, _) = read(&file, text.len(), PAGE, "").unwrap().unwrap();
    assert_eq!(s, "你好世界尾部");
    assert!(read(&file, text.len(), 0, "无结果").unwrap().is_none());
}

#[test]
fn anonymous_file_contains_all_response_chunks() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let size = BODY_LIMIT + 13;
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = vec![];
        while !request.ends_with(b"\r\n\r\n") {
            let mut b = [0];
            socket.read_exact(&mut b).unwrap();
            request.push(b[0]);
        }
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        socket.write_all(&vec![b'x'; size - 6]).unwrap();
        socket.write_all("尾部".as_bytes()).unwrap();
    });
    let mut plan = wingapi_app::api::prepare(
        &Manifest::new("分页"),
        &Item::new("分页", "GET", &url),
        &Default::default(),
    )
    .unwrap();
    plan.page_large_text(tempfile::tempfile);
    let (_stop, t) = wingapi_app::cancellation();
    let response = wingapi_app::api::execute(plan, t, false, None, |_| {}).unwrap();
    assert!(response.truncated && response.body.len() <= 65536);
    let (offset, _, hit) = read(response.pages.as_ref().unwrap(), size, 0, "尾部")
        .unwrap()
        .unwrap();
    assert_eq!(offset + hit.unwrap(), size - 6);
    server.join().unwrap();
}
