//! 派生数据只属于当前响应，换请求时丢弃接收端，旧任务不能回写新页面。
use super::*;

mod pages;
const COMPARE: usize = 8;

// 深度嵌套的数组可能把不到 1 MiB 的原文放大上百倍。
#[derive(Default)]
struct Limited(Vec<u8>);
impl std::io::Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + bytes.len() > 8 * 1024 * 1024 {
            return Err(std::io::Error::other("格式化超出预览限制"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
pub(in crate::desk) struct Parsed {
    value: Option<Arc<Value>>,
    pretty: String,
    invalid: bool,
    rows: Vec<Node>,
    diff: Option<Vec<Change>>,
}

impl Parsed {
    pub(in crate::desk) fn new(r: &Response, mut value: Option<Arc<Value>>, mode: usize) -> Self {
        let mut data = Self::default();
        if r.truncated || r.binary || r.stream.is_some() {
            data.invalid = true;
        } else if matches!(mode, 0 | 2 | COMPARE) {
            if value.is_none() {
                value = body_json(&r.body).map(Arc::new);
            }
            if let Some(root) = &value {
                if mode == 0 {
                    let mut out = Limited::default();
                    if serde_json::to_writer_pretty(&mut out, root.as_ref()).is_ok() {
                        data.pretty = String::from_utf8(out.0).unwrap_or_default();
                    } else {
                        data.invalid = true;
                    }
                } else if mode == 2 {
                    flatten(root, 0, String::new(), &mut data.rows);
                }
            } else {
                data.invalid = true;
            }
        }
        data.value = value;
        data
    }
}

#[derive(Default)]
pub(in crate::desk) struct View {
    rx: Option<Receiver<Parsed>>,
    invalid: bool,
    rows: Vec<Node>,
    visible: Vec<usize>,
    index: Index,
    compare: bool,
    diff: Option<Vec<Change>>,
    ignore: bool,
    raw_stream: bool,
    pages: pages::Pages,
    selected: Option<u64>,
    cleared: u64,
}

impl View {
    pub(in crate::desk) fn invalidate(&mut self) {
        self.index = Index::default();
    }
    pub(in crate::desk) fn release(&mut self) {
        self.invalidate();
        self.diff = None;
        self.pages = Default::default();
        self.rows = vec![];
        self.visible = vec![];
        self.rx = None;
    }
    pub(in crate::desk) fn install(
        &mut self,
        data: Parsed,
        pretty: &mut String,
        tree: &mut Option<Arc<Value>>,
    ) {
        self.invalidate();
        self.invalid = data.invalid;
        *tree = data.value;
        if !data.pretty.is_empty() {
            *pretty = data.pretty;
        }
        if !data.rows.is_empty() {
            self.rows = data.rows;
            self.visible.clear();
        }
        if data.diff.is_some() {
            self.diff = data.diff;
        }
    }
    pub(super) fn poll(&mut self, pretty: &mut String, tree: &mut Option<Arc<Value>>) {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(data) => self.install(data, pretty, tree),
                Err(TryRecvError::Empty) => return,
                Err(_) => self.invalid = true,
            }
            self.rx = None;
        }
    }

    fn request(
        &mut self,
        ui: &Ui<'_>,
        r: &Response,
        root: &Option<Arc<Value>>,
        mode: usize,
        base: Option<&Base>,
    ) {
        if self.rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let wake = ui.waker();
        let raw = Response {
            body: if root.is_none() || mode == COMPARE {
                r.body.clone()
            } else {
                String::new()
            },
            ..Default::default()
        };
        let root = root.clone();
        let old = base.cloned();
        let ignore = self.ignore;
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let mut data = Parsed::new(&raw, root, mode);
            if let Some(old) = old {
                data.diff = Some(compare(&old, &raw.body, data.value.as_deref(), ignore));
            }
            if tx.send(data).is_ok() {
                wake.wake();
            }
        });
    }
}

#[derive(Default)]
pub(super) struct Index {
    mode: Option<usize>,
    pub lines: Vec<u32>,
    query: String,
    hits: Vec<u32>,
    count: usize,
    stride: usize,
    current: Option<usize>,
    search: Option<Receiver<(String, Vec<u32>, usize)>>,
    cursor: usize,
    jump: bool,
    parts: Vec<(u32, u32)>,
    width: usize,
    pub pointer: Option<String>,
    pub action: Option<Action>,
}

#[test]
fn dense_matches_keep_only_sparse_offsets() {
    let (hits, count) = Index::matches(&"中".repeat(1_000_000), "中", 256);
    assert_eq!(count, 1_000_000);
    assert_eq!(hits.len(), count.div_ceil(256));
    assert_eq!(hits[1], 256 * 3);
}

impl Index {
    // 长文本只保存每 256 个匹配的起点，跳转时最多再扫描一组。
    fn matches(text: &str, q: &str, stride: usize) -> (Vec<u32>, usize) {
        let mut hits = vec![];
        let mut count = 0;
        if !q.is_empty() {
            for (at, _) in text.match_indices(q) {
                if count % stride == 0 {
                    hits.push(at as u32);
                }
                count += 1;
            }
        }
        (hits, count)
    }
    fn search(&mut self, ui: &Ui<'_>, mode: usize, text: &str, q: &str) {
        if text.len() <= 256 * 1024 || q.is_empty() {
            self.search = None;
            self.update(mode, text, q);
            return;
        }
        if self.mode != Some(mode) {
            self.search = None;
            self.update(mode, text, "");
        }
        if let Some(rx) = &self.search {
            match rx.try_recv() {
                Ok((query, hits, count)) if query == q => {
                    self.search = None;
                    self.query = query;
                    self.hits = hits;
                    self.count = count;
                    self.cursor = 0;
                    self.jump = true;
                    return;
                }
                Err(TryRecvError::Empty) => return,
                _ => self.search = None,
            }
        }
        if self.query == q {
            return;
        }
        self.update(mode, text, "");
        let (tx, rx) = mpsc::channel();
        let text = text.to_owned();
        let query = q.to_owned();
        let wake = ui.waker();
        self.search = Some(rx);
        self.stride = 256;
        std::thread::spawn(move || {
            let (hits, count) = Self::matches(&text, &query, 256);
            if tx.send((query, hits, count)).is_ok() {
                wake.wake();
            }
        });
    }
    fn update(&mut self, mode: usize, text: &str, query: &str) {
        let changed = self.mode != Some(mode);
        if changed {
            self.mode = Some(mode);
            self.parts.clear();
            self.lines.clear();
            self.lines.push(0);
            self.lines
                .extend(text.match_indices('\n').map(|(i, _)| (i + 1) as u32));
            self.pointer = None;
        }
        if changed || self.query != query {
            self.query = query.into();
            self.cursor = 0;
            self.current = None;
            self.stride = 1;
            (self.hits, self.count) = Self::matches(text, query, 1);
            self.jump = true;
        }
    }

    // 对大响应只布局屏幕附近的行。长行按 UTF-8 边界分片，避免原文模式布局整段压缩 JSON。
    fn large(&mut self, ui: &mut Ui<'_>, text: &str, room: f32, root: Option<&Value>) {
        let font = Font::mono(ui.theme().font_size);
        let advance = ui.font_system().measure(font, "0").ceil().max(1.);
        let width = ((room - 78.) / advance).clamp(4., 300.) as usize;
        if self.width != width || self.parts.is_empty() {
            self.width = width;
            self.parts.clear();
            for (i, &offset) in self.lines.iter().enumerate() {
                let mut start = offset as usize;
                let end = self
                    .lines
                    .get(i + 1)
                    .map_or(text.len(), |&n| n as usize - 1);
                self.parts.push((offset, i as u32));
                while start + width < end {
                    let mut next = text.floor_char_boundary(start + width);
                    if !text[start..next].is_ascii() {
                        let mut cells = 0;
                        for (offset, c) in text[start..next].char_indices() {
                            cells += if c.is_ascii() { 1 } else { 2 };
                            if cells > width {
                                next = start + offset;
                                break;
                            }
                        }
                    }
                    start = next;
                    self.parts.push((start as u32, i as u32));
                }
            }
            self.jump = true;
        }
        let t = ui.theme();
        let [key, string, number, literal] = json_colors(t);
        if self.jump {
            self.current = self
                .hits
                .get(self.cursor / self.stride.max(1))
                .and_then(|&start| {
                    let start = start as usize;
                    text[start..]
                        .match_indices(&self.query)
                        .nth(self.cursor % self.stride.max(1))
                        .map(|(n, _)| start + n)
                });
        }
        let current = self.current;
        let list = ui
            .list(self.parts.len())
            .row_height((t.font_size * 1.5).ceil().max(21.))
            .fill()
            .show(|ui, i| {
                let (start, row) = self.parts[i];
                let start = start as usize;
                let end = self
                    .parts
                    .get(i + 1)
                    .map_or(text.len(), |&(n, _)| n as usize);
                let part = text[start..end].trim_end_matches(['\r', '\n']);
                let active = current.is_some_and(|n| n >= start && n < end);
                let (_, target) = ui
                    .row()
                    .fill()
                    .items_center()
                    .gap(9)
                    .bg(if active { selected(t) } else { t.surface })
                    .children_with_response(|ui| {
                        let label = if self.lines[row as usize] as usize == start {
                            (row + 1).to_string()
                        } else {
                            String::new()
                        };
                        ui.text(label).mono().text_sm().muted().w(48);
                        ui.rich_text::<()>(|r| {
                            if !self.query.is_empty() {
                                let mut prev = 0;
                                for (idx, hit) in part.match_indices(&self.query) {
                                    r.text(&part[prev..idx]).mono();
                                    r.text(hit).mono().font_bold().text_color(t.accent);
                                    prev = idx + hit.len();
                                }
                                r.text(&part[prev..]).mono();
                            } else if root.is_some() {
                                let (k, v) =
                                    part.split_once("\": ").map_or(("", part), |(_, v)| {
                                        part.split_at(part.len() - v.len())
                                    });
                                let color = match v.trim_start().chars().next() {
                                    Some('"') => string,
                                    Some('0'..='9' | '-') => number,
                                    Some('t' | 'f' | 'n') => literal,
                                    _ => t.foreground,
                                };
                                r.text(k).mono().text_color(key);
                                r.text(v).mono().text_color(color);
                            } else {
                                r.text(part).mono();
                            }
                        })
                        .text_sm()
                        .w_fill()
                        .truncate()
                        .selectable();
                    });
                ui.context_menu(&target).children(|ui| {
                    if ui.menu_item(tr("复制当前行")).clicked() {
                        let a = self.lines[row as usize] as usize;
                        let b = self
                            .lines
                            .get(row as usize + 1)
                            .map_or(text.len(), |&n| n as usize - 1);
                        ui.copy_text(&text[a..b]);
                    }
                    if let Some(root) = root
                        && let Some(pointer) = at_line(root, &mut (row as usize))
                    {
                        actions(ui, &pointer, &mut self.action);
                    }
                });
            });
        if std::mem::take(&mut self.jump)
            && let Some(n) = current
        {
            ui.scroll_to_row(
                &list,
                self.parts
                    .partition_point(|&(s, _)| s as usize <= n)
                    .saturating_sub(1),
            );
        }
    }

    fn navigation(&mut self, ui: &mut Ui<'_>) {
        if self.search.is_some() {
            ui.spinner().size(14);
            return;
        }
        let n = self.count;
        if self.query.is_empty() {
            return;
        }
        if n == 0 {
            ui.text("0").muted().text_sm();
            return;
        }
        ui.text(format!("{} / {n}", self.cursor + 1))
            .muted()
            .text_sm();
        if tool(ui, I::ChevronUp, tr("上一个匹配")) {
            self.cursor = (self.cursor + n - 1) % n;
            self.jump = true;
        }
        if tool(ui, I::ChevronDown, tr("下一个匹配")) {
            self.cursor = (self.cursor + 1) % n;
            self.jump = true;
        }
    }
    pub fn select(&mut self, ui: &mut Ui<'_>, input: &cpui::Response) {
        if std::mem::take(&mut self.jump)
            && let Some(&i) = self.hits.get(self.cursor)
        {
            ui.select_text(input, i as usize..i as usize + self.query.len());
        }
    }
}

pub(in crate::desk) fn show(ui: &mut Ui<'_>, p: &mut Page, focus: bool, room: f32) -> bool {
    let r = p.res.as_mut().unwrap();
    let v = &mut p.view;
    let done = p.job.is_none();
    if p.output <= 2 && done && !r.binary && r.pages.is_some() {
        return pages::show(ui, r, v, &mut p.find, focus, room);
    }
    if p.output <= 2 && r.stream.is_some() && (!v.raw_stream || !done) {
        return events(ui, v, r, &mut p.find, focus, done);
    }
    if p.output <= 2
        && done
        && v.compare
        && let Some(base) = &p.base
    {
        changes(ui, v, base, r, &p.tree);
        return false;
    }
    let json = done
        && !v.invalid
        && !r.truncated
        && !r.binary
        && r.stream.is_none()
        && (p.tree.is_some()
            || !p.pretty.is_empty()
            || r.body.trim_start().starts_with([
                '{', '[', '"', '-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 't', 'f', 'n',
            ]));
    if v.invalid && p.tree.is_some() && p.output <= 2 {
        ui.text(tr("格式化预览过大，已显示原文")).text_sm().muted();
    }
    let mut focused = false;
    let mut other = String::new();
    if p.output == 3 {
        other = r
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\n");
    } else if p.output == 4 {
        other = serde_json::to_string_pretty(&summary(r)).unwrap_or_default();
    }
    let mut mode = p.output;
    ui.row()
        .w_fill()
        .h(32)
        .items_center()
        .gap(5)
        .children(|ui| {
            if mode <= 2 && json {
                let modes = [tr("格式化"), tr("原文"), tr("树")];
                let b = ui
                    .button(modes[mode])
                    .aria_label(tr("响应显示格式"))
                    .ghost()
                    .small()
                    .icon_end(I::ChevronDown)
                    .response();
                ui.dropdown_menu(&b).children(|ui| {
                    for (i, label) in modes.iter().enumerate() {
                        if ui.menu_item(*label).checked(mode == i).clicked() {
                            mode = i;
                            p.body_mode = i;
                            p.output = i;
                        }
                    }
                });
            } else if mode <= 2
                && r.stream.is_some()
                && ui.button(tr("事件")).small().ghost().clicked()
            {
                v.raw_stream = false;
            }
            focused = response_search(ui, &mut p.find, focus);
            let source = match mode {
                0 if json => &p.pretty,
                3 | 4 => &other,
                6 => &p.visual,
                _ => &r.body,
            };
            if mode != 2 || !p.find.is_empty() {
                v.index.search(ui, mode, source, &p.find);
                v.index.navigation(ui);
            }
            if tool(ui, I::Copy, tr("复制当前内容")) {
                ui.copy_text(source)
            }
        });
    line(ui);
    if json
        && ((mode == 0 && (p.pretty.is_empty() || p.tree.is_none()))
            || (mode == 2 && v.rows.is_empty() && p.find.is_empty()))
    {
        if r.body.len() <= 8192 && v.rx.is_none() {
            v.install(
                Parsed::new(r, p.tree.clone(), mode),
                &mut p.pretty,
                &mut p.tree,
            );
            ui.request_repaint();
        } else {
            v.request(ui, r, &p.tree, mode, None);
            ui.spinner().size(18);
        }
        return focused;
    }
    if mode == 2
        && p.find.is_empty()
        && let Some(root) = &p.tree
    {
        preferences::with_editor(ui, |ui| tree(ui, root, v, &mut p.folded));
    } else {
        let text = match mode {
            0 if json => &mut p.pretty,
            3 | 4 => &mut other,
            6 => &mut p.visual,
            _ => &mut r.body,
        };
        ui.key((mode, &r.id), |ui| preferences::with_editor(ui, |ui| {
            if text.len() > 65536 {
                let root = if mode == 0 { p.tree.as_deref() } else { None };
                v.index.large(ui, text, room, root);
            } else if mode <= 2 && json {
                indexed_editor(
                    ui,
                    text,
                    None,
                    Some((
                        &mut v.index,
                        if mode == 0 { p.tree.as_deref() } else { None },
                    )),
                    None,
                );
            } else if !p.find.is_empty() {
                let input = ui
                    .textarea(text)
                    .mono()
                    .read_only()
                    .w_fill()
                    .h_fill()
                    .response();
                v.index.select(ui, &input);
            } else {
                panels::code(ui, text, room, false);
            }
        }));
    }
    if let Some(action) = v.index.action.take() {
        apply(p, action);
    }
    focused
}

fn events(
    ui: &mut Ui<'_>,
    v: &mut View,
    r: &Response,
    find: &mut String,
    focus: bool,
    done: bool,
) -> bool {
    let stream = r.stream.as_ref().unwrap();
    let last = stream.events.back().map_or(0, |e| e.seq);
    let first = stream.first_ms.map_or("—".into(), |ms| format!("{ms} ms"));
    let mut focused = false;
    ui.row()
        .w_fill()
        .h(32)
        .items_center()
        .gap(6)
        .children(|ui| {
            ui.text(translated!(
                "SSE · 首事件 {first} · {last} 条",
                "SSE · First {first} · {last}"
            ))
            .text_sm()
            .muted();
            focused = response_search(ui, find, focus);
            if done && !r.body.is_empty() && ui.button(tr("原文")).ghost().small().clicked() {
                v.raw_stream = true;
            }
            if ui.button(tr("清空")).ghost().small().clicked() {
                v.cleared = last;
                v.selected = None;
            }
        });
    line(ui);
    if last.saturating_sub(v.cleared) > 200 {
        ui.text(tr("仅显示最近 200 条事件")).muted().text_sm();
    }
    let rows: Vec<_> = stream
        .events
        .iter()
        .filter(|e| {
            e.seq > v.cleared
                && (find.is_empty()
                    || e.data.contains(&*find)
                    || e.name.contains(&*find)
                    || e.id.contains(&*find))
        })
        .collect();
    let t = ui.theme();
    ui.list(rows.len())
        .fill()
        .stick_to_end()
        .row_height(29)
        .show(|ui, i| {
            let e = rows[i];
            ui.row().fill().items_center().gap(8).children(|ui| {
                ui.text(format!("+{} ms", e.ms)).text_sm().muted().w(82);
                ui.text(if e.name.is_empty() {
                    "message"
                } else {
                    &e.name
                })
                .text_color(t.accent)
                .w(76)
                .truncate();
                if ui
                    .button(e.data.replace('\n', " "))
                    .small()
                    .ghost()
                    .w_fill()
                    .clicked()
                {
                    v.selected = if v.selected == Some(e.seq) {
                        None
                    } else {
                        Some(e.seq)
                    };
                }
                if e.clipped {
                    ui.text(tr("已截断")).text_sm().text_color(t.warning);
                }
                if tool(ui, I::Copy, tr("复制当前内容")) {
                    ui.copy_text(&e.data)
                }
            });
        });
    if let Some(e) = rows.iter().find(|e| Some(e.seq) == v.selected) {
        line(ui);
        ui.scroll().w_fill().h(84).children(|ui| {
            let size = preferences::editor_theme(ui.theme()).font_size;
            ui.text(format!("#{}  ID {}\n{}", e.seq, e.id, e.data))
                .mono()
                .text_size(size)
                .w_fill()
                .selectable();
        });
    }
    focused
}

// 树索引只保存父节点和当前键，避免为每个节点重复存储完整路径。
struct Node {
    parent: usize,
    key: String,
    end: usize,
}
fn flatten(value: &Value, parent: usize, key: String, rows: &mut Vec<Node>) {
    let idx = rows.len();
    rows.push(Node {
        parent,
        key,
        end: 0,
    });
    match value {
        Value::Array(a) => {
            for (i, child) in a.iter().enumerate() {
                flatten(child, idx, i.to_string(), rows);
            }
        }
        Value::Object(o) => {
            for (k, child) in o {
                flatten(child, idx, k.clone(), rows);
            }
        }
        _ => {}
    }
    rows[idx].end = rows.len();
}
fn token(k: &str) -> String {
    k.replace('~', "~0").replace('/', "~1")
}
fn path(rows: &[Node], i: usize, out: &mut String) -> usize {
    if i == 0 {
        return 0;
    }
    let depth = path(rows, rows[i].parent, out);
    out.push('/');
    out.push_str(&token(&rows[i].key));
    depth + 1
}
fn tree(ui: &mut Ui<'_>, root: &Value, view: &mut View, folded: &mut BTreeSet<String>) {
    let rows = &view.rows;
    if view.visible.is_empty() {
        let mut i = 0;
        while i < rows.len() {
            view.visible.push(i);
            let mut pointer = String::new();
            if !folded.is_empty() && rows[i].end > i + 1 {
                path(rows, i, &mut pointer);
                if folded.contains(&pointer) {
                    i = rows[i].end;
                    continue;
                }
            }
            i += 1;
        }
    }
    let mut toggle = None;
    let height = (ui.theme().font_size * 1.5).ceil().max(25.);
    ui.list(view.visible.len())
        .row_height(height)
        .fill()
        .show(|ui, n| {
            let i = view.visible[n];
            let mut pointer = String::new();
            let depth = path(rows, i, &mut pointer);
            let Some(v) = root.pointer(&pointer) else {
                return;
            };
            let name = if i == 0 { "$" } else { &rows[i].key };
            let (_, row) = ui
                .row()
                .w_fill()
                .h(height)
                .items_center()
                .pl((depth.min(12) * 12) as f32)
                .gap(4)
                .children_with_response(|ui| {
                    if rows[i].end > i + 1
                        && tool(
                            ui,
                            if folded.contains(&pointer) {
                                I::ChevronRight
                            } else {
                                I::ChevronDown
                            },
                            tr("折叠或展开"),
                        )
                    {
                        toggle = Some(pointer.clone());
                    }
                    let t = ui.theme();
                    let [key, string, number, literal] = json_colors(t);
                    let (value, color) = match v {
                        Value::Array(a) => (format!("[{}]", a.len()), t.foreground),
                        Value::Object(o) => (format!("{{ {} }}", o.len()), t.foreground),
                        Value::String(s) if s.len() > 1024 => {
                            let preview = &s[..s.floor_char_boundary(1024)];
                            (format!("{}…", json!(preview)), string)
                        }
                        Value::String(_) => (v.to_string(), string),
                        Value::Number(_) => (v.to_string(), number),
                        _ => (v.to_string(), literal),
                    };
                    ui.rich_text::<()>(|r| {
                        r.text(name)
                            .mono()
                            .text_color(if depth == 0 { t.foreground } else { key });
                        r.text(format!("  {value}")).mono().text_color(color);
                    })
                    .text_sm()
                    .w_fill()
                    .truncate();
                    if tool(ui, I::Copy, tr("复制 JSON Pointer")) {
                        ui.copy_text(&pointer)
                    }
                });
            ui.context_menu(&row)
                .children(|ui| actions(ui, &pointer, &mut view.index.action));
        });
    if let Some(key) = toggle {
        if !folded.remove(&key) {
            folded.insert(key);
        }
        view.visible.clear();
        ui.request_repaint();
    }
}

// serde_json 的标准缩进每个元素占一行，非空容器多一行闭括号。仅右键时定位。
pub(super) fn at_line(v: &Value, line: &mut usize) -> Option<String> {
    if *line == 0 {
        return Some(String::new());
    }
    *line -= 1;
    match v {
        Value::Array(a) if !a.is_empty() => {
            for (i, child) in a.iter().enumerate() {
                if let Some(tail) = at_line(child, line) {
                    return Some(format!("/{i}{tail}"));
                }
            }
        }
        Value::Object(o) if !o.is_empty() => {
            for (k, child) in o {
                if let Some(tail) = at_line(child, line) {
                    return Some(format!("/{}{tail}", token(k)));
                }
            }
        }
        _ => return None,
    }
    if *line == 0 {
        return Some(String::new());
    }
    *line -= 1;
    None
}
pub(super) enum Action {
    Extract(String),
    Assert(String),
}
pub(super) fn actions(ui: &mut Ui<'_>, pointer: &str, action: &mut Option<Action>) {
    if ui.menu_item(tr("复制 JSON Pointer")).clicked() {
        ui.copy_text(pointer)
    }
    if pointer.is_empty() {
        return;
    }
    if ui.menu_item(tr("提取为变量")).clicked() {
        *action = Some(Action::Extract(pointer.into()))
    }
    if ui.menu_item(tr("添加断言")).clicked() {
        *action = Some(Action::Assert(pointer.into()))
    }
}

fn apply(p: &mut Page, action: Action) {
    let Some(root) = p.tree.as_deref() else {
        return;
    };
    match action {
        Action::Extract(target) => {
            let name = target
                .rsplit('/')
                .next()
                .unwrap_or("")
                .replace("~1", "/")
                .replace("~0", "~");
            let name = if name.trim().is_empty()
                || name.len() > 256
                || name.starts_with(['$', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9'])
                || name.contains(['{', '}', '\r', '\n'])
            {
                "value".into()
            } else {
                name
            };
            p.step_open[1] = Some(p.item.hooks.after.len());
            p.item.hooks.after.push(Step {
                kind: "extract".into(),
                scope: "env".into(),
                name,
                target,
                ..Default::default()
            });
            p.checks_open = false;
        }
        Action::Assert(target) => {
            let Some(value) = root.pointer(&target) else {
                return;
            };
            let Ok(mut rules) = serde_json::from_str::<Vec<Value>>(&p.rule_text) else {
                p.error = tr("请检查断言值的类型").into();
                return;
            };
            // 敏感字段和容器只检查存在性，避免响应里的密钥随请求保存。
            let rule = if target.split('/').any(secret)
                || value.is_array()
                || value.is_object()
                || value.as_str().is_some_and(|s| s.len() > 1024)
            {
                json!({"target":target,"exists":true})
            } else {
                json!({"target":target,"equals":value})
            };
            if !rules.contains(&rule) {
                rules.push(rule);
            }
            p.item.assert = rules;
            p.rule_text = dialogs::pretty(&p.item.assert);
            p.checks_open = true;
        }
    }
    p.after = true;
    p.panel = 10;
    p.dirty = true;
}

#[derive(Clone)]
pub(in crate::desk) struct Base {
    id: String,
    status: u16,
    ms: u64,
    value: Option<Arc<Value>>,
    raw: Arc<str>,
}

pub(super) fn pin(
    ui: &mut Ui<'_>,
    base: &mut Option<Base>,
    view: &mut View,
    r: &Response,
    value: Option<&Arc<Value>>,
) {
    if let Some(old) = base {
        if old.id != r.id
            && ui
                .button(if view.compare {
                    tr("查看正文")
                } else {
                    tr("对比")
                })
                .small()
                .ghost()
                .icon(I::GitCompare)
                .clicked()
        {
            view.compare = !view.compare;
        }
        if old.id == r.id {
            ui.text(tr("已固定")).muted().text_sm();
        }
        if tool(ui, I::Close, tr("取消固定响应")) {
            *base = None;
            view.compare = false;
            view.diff = None;
            view.rx = None;
        }
    } else if tool(ui, I::GitCompare, tr("固定响应以便对比")) {
        *base = Some(Base {
            id: r.id.clone(),
            status: r.status,
            ms: r.elapsed_ms,
            value: value.filter(|_| r.body.len() <= 65536).cloned(),
            raw: Arc::from(r.body.as_str()),
        });
    }
}

use wingapi_app::response_diff::Change;
fn compare(old: &Base, raw: &str, value: Option<&Value>, ignore: bool) -> Vec<Change> {
    let previous = old
        .value
        .clone()
        .or_else(|| body_json(&old.raw).map(Arc::new));
    wingapi_app::response_diff::compare(&old.raw, previous.as_deref(), raw, value, ignore)
}
fn changes(ui: &mut Ui<'_>, v: &mut View, base: &Base, r: &Response, root: &Option<Arc<Value>>) {
    let delta = r.elapsed_ms as i128 - base.ms as i128;
    ui.row()
        .w_fill()
        .h(30)
        .items_center()
        .gap(7)
        .children(|ui| {
            ui.text(format!(
                "{} → {}   {} → {} ms ({delta:+})",
                base.status, r.status, base.ms, r.elapsed_ms
            ))
            .mono()
            .text_sm();
            ui.spacer();
            if ui
                .checkbox(&mut v.ignore, tr("忽略 timestamp、traceId"))
                .changed()
            {
                v.diff = None;
                v.rx = None;
            }
        });
    let Some(rows) = &v.diff else {
        v.request(ui, r, root, COMPARE, Some(base));
        ui.spinner().size(18);
        return;
    };
    if rows.is_empty() {
        ui.text(tr("正文相同")).muted();
        return;
    }
    if rows.len() > 500 {
        ui.text(tr("仅显示前 500 项差异")).muted();
    }
    let t = ui.theme();
    ui.row()
        .w_fill()
        .gap(6)
        .h(25)
        .items_center()
        .children(|ui| {
            ui.text(tr("字段")).text_sm().muted().w_fill();
            ui.text(tr("固定响应")).text_sm().muted().w_fill();
            ui.text("→").text_color(t.surface);
            ui.text(tr("本次响应")).text_sm().muted().w_fill();
        });
    line(ui);
    ui.list(rows.len().min(500))
        .fill()
        .row_height(30)
        .show(|ui, i| {
            let row = &rows[i];
            ui.row().fill().gap(6).items_center().children(|ui| {
                ui.text(&row.path)
                    .mono()
                    .text_sm()
                    .w_fill()
                    .truncate()
                    .selectable();
                ui.text(&row.before)
                    .mono()
                    .text_sm()
                    .text_color(t.danger)
                    .w_fill()
                    .truncate()
                    .selectable();
                ui.text("→").muted();
                ui.text(&row.after)
                    .mono()
                    .text_sm()
                    .text_color(t.success)
                    .w_fill()
                    .truncate()
                    .selectable();
            });
        });
}

#[test]
fn lazy_body_reuses_parsed_values_and_index() {
    let r = Response {
        body: r#"{"a/b":[{"~key":"中文"}],"empty":{}}"#.into(),
        ..Default::default()
    };
    for mode in [1, 3, 4, 7] {
        let data = Parsed::new(&r, None, mode);
        assert!(data.pretty.is_empty() && data.value.is_none());
    }
    let value = Arc::new(serde_json::from_str::<Value>(&r.body).unwrap());
    let data = Parsed::new(&r, Some(value.clone()), 0);
    assert!(Arc::ptr_eq(data.value.as_ref().unwrap(), &value));
    assert_eq!(at_line(&value, &mut 3).as_deref(), Some("/a~1b/0/~0key"));
    let mut index = Index::default();
    index.update(0, &data.pretty, "中文");
    assert_eq!(index.hits.len(), 1);
    let hits = index.hits.as_ptr();
    index.update(0, &data.pretty, "中文");
    assert_eq!(hits, index.hits.as_ptr());
    index.update(1, &r.body, "empty");
    assert_eq!(index.hits, [r.body.find("empty").unwrap() as u32]);
    let tree = Parsed::new(&r, Some(value), 2);
    assert!(tree.pretty.is_empty());
    let mut pointer = String::new();
    assert_eq!(path(&tree.rows, 3, &mut pointer), 3);
    assert_eq!(pointer, "/a~1b/0/~0key");
}

#[test]
fn compare_exact_json_and_skip_only_requested_keys() {
    let old = Base {
        id: String::new(),
        status: 200,
        ms: 10,
        value: None,
        raw: Arc::from(r#"{"data":{"timestamp":1,"traceId":"id","n":2},"old":true}"#),
    };
    let next = json!({"data":{"timestamp":2,"traceId":"next","n":"2"},"new":false});
    assert_eq!(compare(&old, "", Some(&next), false).len(), 5);
    let diff = compare(&old, "", Some(&next), true);
    assert_eq!(diff.len(), 3);
    assert!(
        diff.iter()
            .any(|d| d.path == "/data/n" && d.before == "2" && d.after == "\"2\"")
    );
}
