use super::*;
use cpui::{Offscreen, TitleBarInsets};
use std::time::{Duration, Instant};

impl App for Desk {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.key("personal", |ui| self.render(ui));
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.app.dir);
    }
}
struct Window {
    app: Desk,
    ctx: cpui::Context,
    target: Offscreen,
    time: Instant,
    file_dialog: Option<(cpui::Id, FileDialog)>,
    clipboard: Option<String>,
}
impl Window {
    fn new(w: f32, h: f32, dpi: f32, dark: bool) -> Self {
        let mut ctx = cpui::Context::new(theme(dark));
        ctx.set_title_bar_insets(TitleBarInsets::new(78., 0., 28.));
        ctx.set_window_focused(true);
        Self {
            app: {
                let dir = std::env::temp_dir().join(id("wingapi_ui"));
                Desk::load(
                    Workspace::create(&dir.join("project"), "本地工作区").unwrap(),
                    dir,
                )
            },
            ctx,
            target: Offscreen::new(w, h, dpi).unwrap(),
            time: Instant::now(),
            file_dialog: None,
            clipboard: None,
        }
    }
    fn tick(&mut self, ms: u64) {
        self.time += Duration::from_millis(ms);
        self.ctx.input.time = Some(self.time);
        let output = self.ctx.frame(&mut self.target, &mut self.app);
        if output.clipboard.is_some() {
            self.clipboard = output.clipboard;
        }
        if let Some(f) = output.file_dialog {
            self.file_dialog = Some(f)
        }
    }
    fn ready(&mut self) {
        for _ in 0..7 {
            self.tick(40);
        }
    }
    // 离屏帧推进的是模拟时间，后台线程需要真实时间才能完成。
    fn wait_for(&mut self, condition: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !condition(self) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            self.tick(16);
        }
    }
    fn shot(&self, name: &str) {
        let snap = self.target.snapshot();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/validation");
        std::fs::create_dir_all(&dir).unwrap();
        let file = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), snap.width, snap.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let pixels: Vec<u8> = snap
            .pixels
            .iter()
            .flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8])
            .collect();
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
    }
}

impl Window {
    fn desktop() -> Self {
        let mut w = Self::new(1190., 762., 1., false);
        w.ready();
        w
    }
    fn center(&self, label: &str) -> (f32, f32) {
        let tree = self.ctx.accessibility();
        let r = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .and_then(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("找不到控件 {label}"));
        (((r.x0 + r.x1) * 0.5) as f32, ((r.y0 + r.y1) * 0.5) as f32)
    }
    fn click_label(&mut self, label: &str) {
        let (x, y) = self.center(label);
        self.click(x, y);
    }
    fn tab_center(&self, name: &str) -> (f32, f32) {
        let tree = self.ctx.accessibility();
        let r = tree
            .nodes
            .iter()
            .find(|(_, n)| n.value() == Some(name) && n.bounds().is_some_and(|r| r.y0 < 48.))
            .and_then(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("找不到标签页 {name}"));
        (((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32)
    }
    fn tab_menu(&mut self, name: &str) {
        self.ready();
        self.ctx.input.pointer = Some(self.tab_center(name));
        self.tick(16);
        self.ctx.input.secondary = true;
        self.ready();
    }
    fn click(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.tick(15);
        self.ctx.input.down = true;
        self.ctx.input.pressed = true;
        self.tick(15);
        self.ctx.input.down = false;
        self.ctx.input.released = true;
        self.tick(16);
        self.tick(16);
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.ctx.input.pointer = Some(from);
        self.tick(16);
        self.ctx.input.pressed = true;
        self.ctx.input.down = true;
        self.tick(16);
        self.ctx.input.pointer = Some(to);
        self.tick(16);
        self.ctx.input.down = false;
        self.ctx.input.released = true;
        self.tick(16);
        self.ready();
    }
    fn key(&mut self, key: Key) {
        self.ctx.input.push_key(key);
        self.tick(18);
    }
    fn bound_key(&mut self, action: commands::Action) {
        self.shortcut(self.app.shortcuts.key(action).unwrap());
    }
    fn shortcut(&mut self, shortcut: Shortcut) {
        self.ctx.input.push_shortcut(shortcut);
        self.tick(16);
    }
}
const SAMPLE: &str = r#"curl 'http://127.0.0.1:8080/api/shelves' \
 -H 'Content-Type: application/json' \
 -H 'Authorization: Bearer wingapi-sensitive' \
 --data-raw '{"name":"中文","page":1}'"#;
#[test]
fn paste_save_reopen() {
    let mut w = Window::desktop();
    w.shot("empty");
    w.click_label("请求地址");
    w.ctx.input.text = SAMPLE.into();
    w.shortcut(Shortcut::command('v'));
    w.ready();
    assert_eq!(w.app.current().item.request.method, "POST");
    assert_eq!(
        w.app.current().item.request.body,
        r#"{"name":"中文","page":1}"#
    );
    assert!(!w.app.current().sent);
    w.shortcut(Shortcut::command('s'));
    w.ready();
    assert!(w.app.dialog.kind == Popup::Save);
    w.app.dialog.folder = "会员/查询".into();
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.dialog.kind == Popup::None);
    w.click_label("保存");
    w.ready();
    w.app.dialog.name = "创建书单".into();
    w.app.dialog.folder = "书单".into();
    w.ready();
    w.click_label("确认保存");
    w.ready();
    assert_eq!(w.app.ws.items.len(), 1, "{}", w.app.dialog.error);
    let key = w.app.current().item.id.clone();
    w.shortcut(Shortcut::command('n'));
    w.shortcut(Shortcut::command('w'));
    w.ready();
    assert_eq!(w.app.current().item.id, key);
    w.shortcut(Shortcut::command('t').shift());
    w.ready();
    assert_eq!(w.app.pages.len(), 2);
    w.app.go(0);
    w.ready();
    w.shot("request");
    w.app.reload().unwrap();
    w.ready();
    assert_eq!(w.app.current().item.id, key);
    assert_eq!(w.app.current().item.folder, "书单");
    assert!(
        !serde_json::to_string(&w.app.current().item)
            .unwrap()
            .contains("wingapi-sensitive")
    );
    assert!(w.app.plan().is_err());
    w.shortcut(Shortcut::command('p'));
    w.ready();
    w.ctx.input.text = "/api/shelves".into();
    w.tick(20);
    w.key(Key::Enter);
    assert_eq!(w.app.current().item.id, key)
}
#[test]
fn request_method_menu_in_both_themes() {
    for (dark, name) in [(false, "method-menu"), (true, "method-menu-dark")] {
        let mut w = Window::new(920., 600., 2., dark);
        w.ready();
        w.click_label("GET");
        w.ready();
        w.click_label("POST");
        w.ready();
        assert_eq!(w.app.current().item.request.method, "POST");
        assert!(w.app.current().dirty);
        w.shot(name);
        w.click_label("自定义…");
        w.ready();
        w.center("自定义方法");
        assert_eq!(w.app.current().item.request.method, "POST");
    }
}

#[test]
fn new_request_keeps_the_only_blank_tab() {
    for shortcut in [true, false] {
        let mut w = Window::desktop();
        let first = w.app.current().item.id.clone();
        if shortcut {
            w.shortcut(Shortcut::command('n'));
        } else {
            w.click_label(&w.app.shortcuts.hint(commands::Action::New, "新请求"));
        }
        w.ready();
        assert_eq!(w.app.pages.len(), 2);
        assert_eq!(w.app.pages[0].item.id, first);
        assert_eq!(w.app.active, 1);
        assert_ne!(w.app.current().item.id, first);
        assert!(w.app.current().item.request.path.is_empty());
    }
}

#[test]
fn tab_context_menu_pins_the_clicked_tab() {
    let mut w = Window::desktop();
    w.app.paste_curl(SAMPLE).unwrap();
    let id = w.app.current().item.id.clone();
    w.shortcut(Shortcut::command('n'));
    w.ready();
    let active = w.app.current().item.id.clone();
    assert_ne!(active, id);

    for (label, pinned) in [("固定标签", true), ("取消固定", false)] {
        // 右键点击第一个标签的标题，第二个标签保持选中。
        w.ctx.input.pointer = Some((397., 26.));
        w.tick(16);
        w.ctx.input.secondary = true;
        w.ready();
        w.click_label(label);
        w.ready();
        assert_eq!(w.app.state.pins.contains(&id), pinned);
        assert!(!w.app.state.pins.contains(&active));
        assert_eq!(w.app.current().item.id, active);
    }
}

#[test]
fn tab_restore_groups_legacy_pins_and_preserves_selection() {
    let mut w = Window::desktop();
    for name in ["A", "B", "C", "D"] {
        let mut item = Item::new(name, "GET", "/test");
        item.service = w.app.ws.manifest.services[0].id.clone();
        w.app.ws.save(&item).unwrap();
        w.app.open(item, false);
    }
    w.app.go(2);
    for i in [1, 3] {
        w.app.state.pins.insert(w.app.pages[i].item.id.clone());
    }
    w.app.persist();
    w.app = Desk::load(Workspace::open(&w.app.ws.root).unwrap(), w.app.dir.clone());
    assert_eq!(w.app.current().item.name, "C");
    assert_eq!(w.app.pages[0].item.name, "B");
    assert_eq!(w.app.pages[1].item.name, "D");
    w.app.change_tab(shell::TabChange::Pin(w.app.active));
    assert_eq!(w.app.active, 2);
    assert_eq!(w.app.current().item.name, "C");
}

#[test]
fn tab_drag_with_overflow_keeps_the_drop_position() {
    let mut w = Window::desktop();
    for name in ["A", "B", "C", "D", "E", "F", "G", "H"] {
        w.app.open(Item::new(name, "GET", "/test"), false);
    }
    w.app.change_tab(shell::TabChange::Pin(0));
    w.ready();
    let first = w.tab_center("A");
    let target = w.tab_center("G");
    w.drag(w.tab_center("H"), target);
    assert_eq!(w.tab_center("A"), first);
    assert_eq!(w.tab_center("H"), target);
    assert_eq!(w.app.current().item.name, "H");
}

#[test]
fn tab_drag_and_pin_preserve_the_active_request() {
    let mut w = Window::desktop();
    for name in ["A", "B", "C", "D"] {
        w.app.open(Item::new(name, "GET", "/test"), false);
    }
    let order = |w: &Window| {
        assert_eq!(w.app.current().item.name, "D");
        w.app
            .pages
            .iter()
            .map(|p| p.item.name.as_str())
            .collect::<String>()
    };
    w.ready();
    w.drag(w.tab_center("D"), w.tab_center("B"));
    assert_eq!(order(&w), "ADBC");
    for name in ["C", "B"] {
        w.tab_menu(name);
        w.click_label("固定标签");
        w.ready();
    }
    assert_eq!(order(&w), "CBAD");
    w.drag(w.tab_center("B"), w.tab_center("C"));
    assert_eq!(order(&w), "BCAD");
    w.drag(w.tab_center("D"), w.tab_center("B"));
    assert_eq!(order(&w), "BCDA");
    w.tab_menu("B");
    w.click_label("取消固定");
    w.ready();
    assert_eq!(order(&w), "CBDA");
}

#[test]
fn tab_context_menu_closes_relative_to_clicked_tab() {
    for (label, expected, active) in [
        ("Close", "ABDE", "E"),
        ("Close Other Tabs", "AC", "C"),
        ("Close Tabs to the Left", "ACDE", "E"),
        ("Close Tabs to the Right", "ABC", "C"),
        ("Close All Tabs", "A", "A"),
    ] {
        let mut w = Window::new(1440., 762., 1., false);
        crate::language::Language::English.activate();
        for name in ["A", "B", "C", "D", "E"] {
            w.app.open(Item::new(name, "GET", "/test"), false);
        }
        w.app.state.pins.insert(w.app.pages[0].item.id.clone());
        w.tab_menu("C");
        if label == "Close" {
            w.shot("tab-context-menu");
        }
        w.click_label(label);
        w.ready();
        let names: String = w.app.pages.iter().map(|p| p.item.name.as_str()).collect();
        assert_eq!(names, expected, "{label}");
        assert_eq!(w.app.current().item.name, active, "{label}");
    }
}

#[test]
fn tab_context_menu_close_saved_keeps_edits_and_pins() {
    let mut w = Window::desktop();
    w.app.preferences.auto_save = false;
    w.app.side = false;
    for name in ["固定", "已保存", "请求草稿", "文档草稿"] {
        let mut item = Item::new(name, "GET", "/test");
        item.service = w.app.ws.manifest.services[0].id.clone();
        w.app.ws.save(&item).unwrap();
        w.app.open(item, false);
    }
    w.app.state.pins.insert(w.app.pages[0].item.id.clone());
    w.app.pages[2].dirty = true;
    w.app.page().panel = docs::TAB;
    w.ready();
    w.app.page().doc.as_mut().unwrap().dirty = true;
    w.tab_menu("已保存");
    assert!(
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("关闭左侧标签页") && n.is_disabled())
    );
    w.click_label("关闭已保存的标签页");
    w.ready();
    assert_eq!(w.app.pages.len(), 3);
    assert_eq!(w.app.pages[0].item.name, "固定");
    assert!(w.app.pages[1].dirty);
    assert!(w.app.current().doc_dirty());
}

#[test]
fn close_all_shortcut_confirms_before_closing_and_supports_reopen() {
    let mut w = Window::desktop();
    w.app.paste_curl(SAMPLE).unwrap();
    let saved = w.app.current().item.id.clone();
    w.app.open(Item::new("手动保存", "GET", "/manual"), true);
    w.app.page().schedule = Schedule::Manual;
    w.app.open(Item::new("保存失败", "GET", "/invalid"), true);
    w.app.page().time = "invalid".into();
    w.shortcut(Shortcut::command('w').shift());
    w.ready();
    assert!(w.app.ws.item_path(&saved).is_some());
    assert!(w.app.pages[2].schedule == Schedule::Failed);
    w.key(Key::Escape);
    w.ready();
    assert_eq!(w.app.pages.len(), 3);
    assert!(w.app.closed.is_empty());
    w.shortcut(Shortcut::command('w').shift());
    w.ready();
    w.click_label("不保存并关闭");
    w.ready();
    assert_eq!(w.app.pages.len(), 1);
    assert!(w.app.current().item.request.path.is_empty());
    assert_eq!(w.app.closed.len(), 3);
    w.shortcut(Shortcut::command('t').shift());
    assert_eq!(w.app.pages.len(), 2);
}

#[test]
fn composition_and_dialog() {
    let mut w = Window::new(730., 540., 1., true);
    w.ready();
    w.click_label("请求地址");
    w.ctx.input.preedit = "tushu".into();
    w.shortcut(Shortcut::command(Key::Enter));
    w.ctx.input.preedit.clear();
    w.ctx.input.text = "图书".into();
    w.shortcut(Shortcut::command(Key::Enter));
    assert!(w.app.current().error.is_empty() && !w.app.current().sent);
    w.shortcut(Shortcut::command('i'));
    w.ready();
    w.shot("import");
    w.app.dialog.text=r#"{"info":{"name":"图书项目"},"item":[{"name":"查询图书","request":{"method":"GET","url":"http://127.0.0.2:0/api"}}]}"#.into();
    w.ready();
    w.click_label("预览导入");
    w.ready();
    assert!(w.app.dialog.batch.is_some());
    assert_eq!(w.app.ws.items.len(), 0);
    w.click_label("确认导入");
    for _ in 0..100 {
        w.tick(20);
        if w.app.importing.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    w.ready();
    assert_eq!(w.app.ws.items.len(), 1);
    assert_eq!(w.app.current().item.name, "查询图书");
    w.shot("compact");
    w.shortcut(Shortcut::command(Key::Enter));
    w.ready();
    assert!(w.app.dialog.kind == Popup::None);
    assert!(w.app.current().sent)
}

#[test]
fn json_editor_typing_and_scrolling() {
    let mut w = Window::desktop();
    w.ctx.set_locale(cpui::Locale::zh_cn());
    w.app.side = false;
    w.app.preferences.vertical = true;
    w.app.page().panel = 2;
    let body = r#"{"library_type":"1","size":15,"start_date":"2026-12-01","end_date":"2026-12-31","reading_status":2}"#;
    let request = &mut w.app.page().item.request;
    request.mode = "json".into();
    request.body = body.into();
    request.path = "http://localhost/list".into();
    request.method = "POST".into();
    w.ready();
    w.shot("json-single-line");
    w.click(156., 194.);
    w.key(Key::Home);
    w.key(Key::Right);
    w.ctx.input.preedit = "ming".into();
    w.tick(16);
    w.ctx.input.preedit.clear();
    w.ctx.input.text = "名".into();
    w.ready();
    assert!(w.app.current().item.request.body.starts_with("{名"));
    w.key(Key::Undo);
    assert_eq!(w.app.current().item.request.body, body);
    w.key(Key::SelectAll);
    w.ctx.input.secondary = true;
    w.ready();
    w.shot("json-menu");
    w.click_label(cpui::Locale::zh_cn().cut);
    w.ready();
    assert!(w.app.current().item.request.body.is_empty());
    w.key(Key::Undo);
    assert_eq!(w.app.current().item.request.body, body);
    w.app.preferences.vertical = false;
    w.ready();
    w.click(156., 194.);
    w.key(Key::End);
    w.ready();
    w.shot("json-scrolled");
    w.key(Key::Backspace);
    assert_eq!(w.app.current().item.request.body, &body[..body.len() - 1]);
}

#[test]
fn curl_json_body_highlights_and_direct_send() {
    let mut w = Window::desktop();
    let body = r#"{"size":15,"name":"中文\"示例","items":[true,false,null,-1.5e+2]}"#;
    let curl = format!(
        "curl --url 'http://127.0.0.2:0/list' -H 'content-type: application/json' --data-raw '{body}'"
    );
    w.app.paste_curl(&curl).unwrap();
    w.ready();
    w.click_label("请求正文");
    w.ready();
    assert_eq!(w.app.current().item.request.mode, "json");
    assert_eq!(w.app.current().item.request.body, body);
    w.shot("json-compact");
    w.click_label("格式化");
    w.ready();
    let pretty = &w.app.current().item.request.body;
    assert!(pretty.contains('\n'));
    assert_eq!(
        serde_json::from_str::<Value>(pretty).unwrap(),
        serde_json::from_str::<Value>(body).unwrap()
    );
    for text in [body, pretty.as_str()] {
        let marks: Vec<_> = editor::json_highlights(text, theme(false), &mut false).collect();
        assert_eq!(marks.len(), 9);
        assert_ne!(marks[0].1, marks[1].1);
        assert!(marks.iter().all(|(_, color)| color.a == 1.));
        assert!(
            marks
                .iter()
                .any(|(range, _)| &text[range.clone()] == "-1.5e+2")
        );
    }
    w.shot("json-formatted");
    assert!(!w.app.current().sent);
    w.click_label("发送");
    assert!(w.app.dialog.kind == Popup::None);
    assert!(w.app.current().sent);
}
#[test]
fn local_mock_orbit_books_from_index_without_environment() {
    let mut w = Window::new(1400., 866., 1., true);
    let dir = w.app.dir.clone();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/orbit-books");
    let ws = Workspace::open_indexed(&root, &dir).unwrap();
    w.app = Desk::load(ws, dir);
    w.app.open(w.app.ws.resolve_saved("list_books").unwrap(), false);
    w.app.message = "Orbit Books API".into();
    w.ready();
    w.click_label("Mock");
    w.wait_for(|w| w.app.mock.as_ref().is_some_and(|p| p.route_count() == 64));
    assert_eq!(w.app.mock.as_ref().unwrap().route_count(), 64);
    w.ready();
    w.click_label("Mock 端口");
    w.key(Key::SelectAll);
    w.ctx.input.text = "0".into();
    w.ready();
    w.click_label("启动 Mock");
    w.ready();
    w.shot("mock-project-orbit");
    w.click_label("关闭");
    w.ready();
    w.click_label("无环境");
    w.ready();
    w.click_label("本地 Mock");
    w.ready();
    w.click_label("接口 Mock");
    w.ready();
    assert_eq!(w.app.current().panel, mock::TAB);
    w.click_label("发送");
    w.wait_for(|w| w.app.current().res.is_some());
    let res = w.app.current().res.as_ref().unwrap();
    assert_eq!(res.status, 200);
    assert!(res.body.contains("The Quiet Orbit"));
    w.ready();
    w.shot("mock-editor-orbit");
    w.app.open(w.app.ws.resolve_saved("get_books").unwrap(), false);
    w.ready();
    assert!(w.app.plan().unwrap().http.path.ends_with("/v1/books/bk_103"));
    w.click_label("发送");
    w.wait_for(|w| w.app.current().res.is_some());
    assert_eq!(w.app.current().res.as_ref().unwrap().status, 200);
    assert!(w.app.ctx.environment.is_empty());
}

#[test]
fn local_mock_is_builtin_and_releases_the_port_on_stop() {
    use std::net::{TcpListener, TcpStream};
    let mut w = Window::new(1060., 740., 1., true);
    w.ready();
    let m = &mut w.app.ws.manifest;
    m.services[0].base_url = "{{baseUrl}}".into();
    let service = m.services[0].id.clone();
    m.environments.insert(
        "Development".into(),
        Vars::from([("baseUrl".into(), "http://127.0.0.1:8787".into())]),
    );
    w.app.ctx.environment = "Development".into();
    let mut item = Item::new("List reading lists", "GET", "/v1/lists");
    item.service = service;
    item.responses.push(json!({"mock":true,"status":200,"body":{
        "data":[{"id":"list_101","name":"Night sky"}],"nextCursor":null
    }}));
    w.app.ws.save(&item).unwrap();
    let mut other = Item::new("Books", "GET", "https://example.invalid/v1/books");
    other.service = item.service.clone();
    other.responses.push(json!({"mock":true,"status":201,"body":{"books":[]}}));
    w.app.ws.save(&other).unwrap();
    w.app.open(item, false);
    w.ready();
    assert!(w.app.mock.is_none());
    w.click_label("Mock");
    w.ready();
    assert!(!w.app.mock.as_ref().unwrap().active());
    let close = w.center("关闭");
    assert!(close.0 > w.center("启动 Mock").0 && close.1 < w.center("Mock 端口").1);
    w.shot("mock-builtin");
    w.click_label("Mock 端口");
    w.key(Key::SelectAll);
    w.ctx.input.text = "0".into();
    w.ready();
    w.click_label("启动 Mock");
    w.ready();
    let url = w.app.mock.as_ref().unwrap().url().unwrap().to_owned();
    let addr: std::net::SocketAddr = url.strip_prefix("http://").unwrap().parse().unwrap();
    assert!(addr.ip().is_loopback());
    w.shot("mock-builtin-running");
    w.click_label("复制地址");
    assert_eq!(w.clipboard.as_deref(), Some(url.as_str()));
    assert!(!w.app.local_mock);
    w.click_label("搜索 Mock");
    w.ctx.input.text = "books".into();
    w.ready();
    w.click_label("Books");
    w.ready();
    assert_eq!(w.app.current().item.id, other.id);
    assert_eq!(w.app.current().panel, mock::TAB);
    w.center("扩展");
    assert!(!w.app.extensions.active());
    drop(TcpStream::connect(addr).unwrap());
    w.click_label("Development");
    w.ready();
    w.click_label("本地 Mock");
    w.ready();
    assert!(w.app.local_mock);
    assert_eq!(w.app.plan().unwrap().http.path, format!("{url}/v1/books"));
    w.click_label("发送");
    w.wait_for(|w| w.app.current().job.is_none());
    assert!(w.app.current().res.is_some(), "{} · {}", w.app.current().error, w.app.message);
    assert_eq!(w.app.current().res.as_ref().unwrap().status, 201);
    assert_eq!(w.app.current().item.request.path, other.request.path);
    w.click_label("Mock 状态码");
    w.key(Key::SelectAll);
    w.ctx.input.text = "202".into();
    w.ready();
    w.click_label("保存 Mock");
    w.ready();
    w.wait_for(|w| w.app.saving.is_none());
    w.ready();
    assert_eq!(w.app.mock.as_ref().unwrap().url(), Some(url.as_str()));
    w.click_label("发送");
    w.wait_for(|w| w.app.current().job.is_none());
    assert_eq!(w.app.current().res.as_ref().unwrap().status, 202);
    w.shot("mock-endpoint");
    w.click_label("Mock 运行中");
    w.ready();
    w.click_label("停止");
    w.ready();
    let _rebound = TcpListener::bind(addr).unwrap();
    w.click_label("关闭");
    w.ready();
    assert!(w.app.mock.is_none());
    assert!(w.app.plan().is_err());
    w.click_label("Mock 已停止");
    w.ready();
    w.click_label("Development");
    w.ready();
    assert!(!w.app.local_mock);
    assert_eq!(w.app.plan().unwrap().http.path, other.request.path);
    assert!(!w.app.current().dirty);
    let saved = w.app.ws.read_item(&other.id).unwrap();
    assert_eq!(saved.responses[0]["status"], 202);
}

#[test]
fn local_mock_case_uses_parent_response_and_local_port() {
    let mut w = Window::new(760., 530., 1., true);
    w.ready();
    crate::language::Language::English.activate();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut op = Item::new("List reading lists", "GET", "/v1/lists");
    op.service = w.app.ws.manifest.services[0].id.clone();
    w.app.ws.manifest.services[0].base_url = format!("http://127.0.0.1:{port}");
    op.responses.push(json!({"mock":true,"status":200,"body":{"name":"Night sky"}}));
    w.app.ws.save(&op).unwrap();
    let case = w.app.ws.resolve(&op.as_case(false)).unwrap();
    w.app.open(case, false);
    w.ready();
    w.click_label("Mock");
    w.ready();
    assert!(w.center("Start Mock").1 < 530.);
    w.click_label("Start Mock");
    w.ready();
    assert_eq!(w.app.mock.as_ref().unwrap().url().unwrap(), format!("http://127.0.0.1:{port}"));
    w.shot("mock-compact-en");
    w.click_label("Close");
    w.ready();
    w.click_label("Send");
    w.wait_for(|w| w.app.current().res.is_some());
    let res = w.app.current().res.as_ref().unwrap();
    assert_eq!(res.status, 200);
    assert!(res.body.contains("Night sky"));
    assert!(w.app.current().item.responses.is_empty());
    w.app.open(op, false);
    w.ready();
    w.click_label("Mock active");
    w.ready();
    w.center("Stop");
    w.click_label("Close");
    w.ready();
    w.click_label("Mock active");
    w.ready();
    w.click_label("Stop");
    w.ready();
    assert!(!w.app.mock.as_ref().unwrap().active());
}

#[test]
fn local_mock_capture_edit_and_remove() {
    let mut w = Window::desktop();
    let p = w.app.page();
    p.item.request.path = "{{baseUrl}}/shelves/{id}?page=1".into();
    p.item
        .responses
        .push(json!({"status": 400, "example":"test"}));
    p.res = Some(Response {
        status: 201,
        body: r#"{"code":0,"token":"mock-private","data":{"id":8}}"#.into(),
        ..Default::default()
    });
    w.ready();
    assert!(w.app.mock.is_none());
    w.click_label("Mock");
    w.ready();
    w.center("启动 Mock");
    assert!(!w.app.extensions.active());
    w.click_label("关闭");
    w.ready();
    assert!(w.app.mock.is_none());
    w.click_label("存为 Mock");
    w.ready();
    assert_eq!(w.app.current().panel, mock::TAB);
    assert!(w.app.mock.is_none());
    assert!(w.app.current().mock_dirty());
    w.shortcut(Shortcut::command('s'));
    w.ready();
    w.wait_for(|w| w.app.saving.is_none());
    let item = &w.app.current().item;
    assert_eq!(item.responses.len(), 2);
    assert!(!item.responses[1].to_string().contains("mock-private"));
    w.shot("mock-editor");
    w.click_label("Mock 响应正文");
    w.key(Key::SelectAll);
    w.ctx.input.text = r#"{"data":123}"#.into();
    w.ready();
    w.click_label("格式化");
    w.ready();
    w.click_label("Mock 状态码");
    w.key(Key::SelectAll);
    w.ctx.input.text = "403".into();
    w.tick(30);
    w.click_label("保存 Mock");
    w.ready();
    w.wait_for(|w| w.app.saving.is_none());
    assert_eq!(w.app.current().item.responses.len(), 2);
    assert_eq!(w.app.current().item.responses[1]["status"], 403);
    assert_eq!(w.app.current().item.responses[1]["body"]["data"], 123);
    w.click_label("移除 Mock");
    w.ready();
    w.wait_for(|w| w.app.saving.is_none());
    assert_eq!(w.app.current().item.responses.len(), 1);
    w.click_label("参数");
    w.ready();
    assert_eq!(w.app.current().panel, 0);
    assert!(!w.app.current().sent);
    assert!(w.app.ctx.environment.is_empty());
}

#[test]
fn json_response_is_highlighted_and_read_only() {
    let mut w = Window::desktop();
    w.app.side = false;
    w.ctx.set_locale(cpui::Locale::zh_cn());
    let body = r#"{"code":0,"data":{"id":123,"name":"中文","ok":true,"note":null}}"#;
    let pretty =
        serde_json::to_string_pretty(&serde_json::from_str::<Value>(body).unwrap()).unwrap();
    let page = w.app.page();
    page.panel = 2;
    page.item.request.mode = "json".into();
    page.item.request.body = pretty.clone();
    page.pretty = pretty.clone();
    page.res = Some(Response {
        status: 200,
        bytes: body.len() as u64,
        body: body.into(),
        ..Default::default()
    });
    for (mode, shot) in [(0, "json-response"), (1, "json-response-raw")] {
        w.app.page().output = mode;
        w.ready();
        w.shot(shot);
        w.click_label("JSON 响应正文");
        w.key(Key::SelectAll);
        w.ctx.input.text = "不可修改".into();
        w.key(Key::Backspace);
        assert_eq!(w.app.current().pretty, pretty);
        assert_eq!(w.app.current().res.as_ref().unwrap().body, body);
        assert!(!w.app.current().dirty);
    }
    w.app.page().output = 0;
    w.shortcut(Shortcut::command('f'));
    w.ready();
    w.ctx.input.text = "name".into();
    w.tick(24);
    assert_eq!(w.app.current().find, "name");
    w.center("JSON 响应正文");
    w.shortcut(Shortcut::command(Key::Enter));
    assert!(!w.app.current().sent);
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.current().find.is_empty());
    w.app.page().output = 2;
    w.ready();
    w.shot("json-response-tree");
    assert_eq!(w.app.current().tree.as_ref().unwrap()["data"]["id"], 123);
    w.click_label("折叠或展开");
    assert!(w.app.current().folded.contains(""));
    w.app.page().output = 1;
    w.ready();
    assert!(w.app.current().tree.is_some());
}

#[test]
fn send_and_history() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let local = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = local.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut s, _) = local.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        let mut bytes = [0; 4096];
        let n = s.read(&mut bytes).unwrap();
        assert!(String::from_utf8_lossy(&bytes[..n]).contains("POST /api/shelves"));
        let body = r#"{"code":0,"data":{"id":12345678901234567890123,"status":"created","name":"中文"},"message":"创建成功"}"#;
        write!(s,"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",body.len(),body).unwrap();
    });
    let mut w = Window::desktop();
    w.app
        .paste_curl(&SAMPLE.replace("127.0.0.1:8080", &addr.to_string()))
        .unwrap();
    let f = Form {
        kind: Popup::Save,
        col: w.app.current().item.service.clone(),
        name: "创建书单".into(),
        folder: "书单管理".into(),
        ..Default::default()
    };
    w.app.save(&f).unwrap();
    w.ready();
    w.click_label("发送");
    for _ in 0..200 {
        w.tick(16);
        if w.app.current().job.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10))
    }
    assert!(
        w.app.current().pretty.contains("12345678901234567890123"),
        "{}",
        w.app.current().error
    );
    server.join().unwrap();
    w.ready();
    w.shot("workbench");
    w.click_label("响应显示格式");
    w.ready();
    w.click_label("树");
    w.ready();
    assert_eq!(w.app.current().output, 2);
    w.click_label("响应头");
    w.ready();
    assert_eq!(w.app.current().output, 3);
    w.click_label("响应正文");
    w.ready();
    assert_eq!(w.app.current().output, 2);
    assert_eq!(w.app.state.history.len(), 1);
    let state = read_text(&w.app.session_path).unwrap();
    assert!(!state.contains("wingapi-sensitive") && !state.contains("中文"));
    for i in 0..9 {
        w.app.page().panel = i;
        w.app.page().output = i % 5;
        w.tick(32);
        w.tick(30)
    }
}
#[test]
#[ignore = "单独测量每种工作区 30 次离屏首帧与首次输入"]
fn workspace_baseline() {
    for sample in [false, true] {
        let mut first = vec![];
        let mut typed = vec![];
        for _ in 0..30 {
            let mut w = Window::new(1190., 762., 1., false);
            if sample {
                w.app
                    .ws
                    .import(import(include_str!("../../../../fixtures/postman.json")).unwrap())
                    .unwrap();
            }
            let start = Instant::now();
            w.app.reload().unwrap();
            w.tick(16);
            first.push(start.elapsed().as_micros());
            w.click_label("请求地址");
            w.ctx.input.text = "中文".into();
            w.tick(16);
            assert_eq!(w.app.current().item.request.path, "中文");
            typed.push(start.elapsed().as_micros());
        }
        first.sort();
        typed.sort();
        println!(
            "sample={sample} first_us p50={} p95={} typed_us p50={} p95={}",
            first[14], first[28], typed[14], typed[28]
        );
    }
}
#[test]
#[ignore = "写入千条合成接口，单独测量后台导入时的交互"]
fn import_while_editing() {
    let mut w = Window::desktop();
    w.shortcut(Shortcut::command('i'));
    w.ready();
    let items=(0..1000).map(|i|json!({"name":format!("书单 {i}"),"request":{"method":"GET","url":format!("http://127.0.0.1/api/shelf/{i}")}})).collect::<Vec<_>>();
    let batch = import(&json!({"info":{"name":"千条请求"},"item":items}).to_string()).unwrap();
    w.app.dialog.text = batch.summary();
    w.app.dialog.batch = Some(batch);
    w.ready();
    let now = Instant::now();
    w.click_label("确认导入");
    assert!(w.app.importing.is_some());
    w.shortcut(Shortcut::command('n'));
    w.ready();
    w.click_label("请求地址");
    w.ctx.input.text = "http://localhost/test".into();
    w.tick(16);
    assert_eq!(w.app.current().item.request.path, "http://localhost/test");
    let typed = now.elapsed();
    while w.app.importing.is_some() && now.elapsed() < Duration::from_secs(90) {
        std::thread::sleep(Duration::from_millis(25));
        w.tick(25)
    }
    assert_eq!(w.app.ws.items.len(), 1000, "{}", w.app.message);
    assert_eq!(w.app.current().item.request.path, "http://localhost/test");
    println!(
        "typed_ms={} done_ms={}",
        typed.as_millis(),
        now.elapsed().as_millis()
    );
}
fn project_git(root: &Path) -> impl Fn(&[&str]) + '_ {
    move |args| {
        let out = std::process::Command::new("git")
            .current_dir(root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "user.name=WingApi",
                "-c",
                "user.email=wingapi@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        )
    }
}
#[test]
fn branch_switch_keeps_local_draft() {
    let mut w = Window::new(1000., 650., 1., false);
    let root = w.app.ws.root.clone();
    let git = project_git(&root);
    git(&["init", "--quiet", "-b", "main"]);
    let mut d = Item::new("切换测试", "GET", "http://localhost/first");
    d.service = w.app.ws.manifest.services[0].id.clone();
    w.app.ws.save(&d).unwrap();
    git(&["add", "wingapi.yaml", "services"]);
    git(&["commit", "-qm", "创建测试接口"]);
    git(&["switch", "-qc", "feature"]);
    let mut other = Workspace::open(&root).unwrap();
    let first = d.clone();
    d.request.path = "http://localhost/second".into();
    other.save(&d).unwrap();
    assert!(other.git().unwrap().contains("/second"));
    git(&["add", "services"]);
    git(&["commit", "-qm", "修改测试路径"]);
    git(&["switch", "-q", "main"]);
    w.app.reload().unwrap();
    w.app.open(first.clone(), false);
    w.ready();
    assert_eq!(w.app.ws.branch(), Some("main"));
    w.app.page().item.request.path = "http://localhost/edited".into();
    w.app.page().dirty = true;
    git(&["switch", "-q", "feature"]);
    assert!(w.app.ws.save(&first).is_err());
    for _ in 0..120 {
        w.tick(20);
        if w.app.ws.branch() == Some("feature") {
            break;
        }
        std::thread::sleep(Duration::from_millis(30))
    }
    assert_eq!(w.app.ws.branch(), Some("feature"), "{}", w.app.message);
    assert_eq!(w.app.current().item.request.path, "http://localhost/edited");
    assert_ne!(w.app.current().item.id, d.id);
    assert_eq!(
        w.app.ws.resolve_saved(&d.id).unwrap().request.path,
        "http://localhost/second"
    );
    let mut external = Workspace::open(&root).unwrap();
    d.request.path = "http://localhost/edit".into();
    external.save(&d).unwrap();
    w.app.reload().unwrap();
    assert_eq!(
        w.app.ws.resolve_saved(&d.id).unwrap().request.path,
        "http://localhost/edit"
    );
    assert!(w.app.current().dirty);
}
#[test]
fn reopen_only_loads_active_request() {
    let mut w = Window::desktop();
    for i in 0..2 {
        let mut d = Item::new(&format!("测试 {i}"), "POST", "http://localhost");
        d.request.body = format!("private-body-{i}");
        d.service = w.app.ws.manifest.services[0].id.clone();
        w.app.ws.save(&d).unwrap();
        w.app.open(d, false)
    }
    w.app.persist();
    let dir = w.app.dir.clone();
    w.app.ws.write_index(&dir).unwrap();
    w.app = Desk::load(Workspace::open_indexed(&w.app.ws.root, &dir).unwrap(), dir);
    assert_eq!(w.app.pages.len(), 2);
    assert!(w.app.pages[0].deferred && w.app.pages[0].item.request.body.is_empty());
    assert_eq!(w.app.current().item.request.body, "private-body-1");
    w.app.go(0);
    assert_eq!(w.app.current().item.request.body, "private-body-0");
    let mut d = w.app.current().item.clone();
    d.name = "已更新".into();
    w.app.ws.save(&d).unwrap();
    assert_eq!(
        Workspace::open(&w.app.ws.root)
            .unwrap()
            .find(&d.id)
            .unwrap(),
        &d
    )
}
#[test]
fn crash_snapshot_recovers_without_credentials() {
    let mut w = Window::desktop();
    w.app.paste_curl(r#"curl 'https://example.org/path?token=private-text' -H 'Authorization: Bearer private-text' --json '{"token":"private-text","page":7}'"#).unwrap();
    w.app.persist();
    let raw = read_text(&w.app.session_path).unwrap();
    assert!(!raw.contains("private-text"));
    let key = w.app.current().item.id.clone();
    let dir = w.app.dir.clone();
    w.app = Desk::load(Workspace::open_indexed(&w.app.ws.root, &dir).unwrap(), dir);
    assert!(w.app.current().dirty);
    assert_ne!(w.app.current().item.id, key);
    assert!(w.app.current().item.request.body.contains("page"));
    assert!(w.app.ws.items.is_empty());
    assert!(w.app.plan().is_err())
}
#[test]
fn file_preview_can_be_cancelled() {
    let mut w = Window::desktop();
    w.shortcut(Shortcut::command('i'));
    w.ready();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/postman.json");
    w.app.dialog.import_file(path, Waker::new(|| {}));
    for _ in 0..100 {
        w.tick(16);
        if w.app.dialog.parsing.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5))
    }
    assert_eq!(w.app.dialog.batch.as_ref().unwrap().items.len(), 2);
    w.ready();
    w.click_label("取消");
    w.ready();
    assert!(w.app.ws.items.is_empty());
    assert_eq!(
        Workspace::open(&w.app.ws.root)
            .unwrap()
            .manifest
            .services
            .len(),
        1
    )
}
#[test]
fn simple_parameters_and_post_checks_keep_request_data() {
    let mut w = Window::desktop();
    let mut item = Item::new("查询书单", "GET", "/shelves/{id}");
    item.request.params.insert("id".into(), "123".into());
    item.request
        .param_types
        .insert("id".into(), "integer".into());
    item.request.query.push(Field::new("page", "1"));
    item.assert = vec![
        json!({"target":"status","equals":200}),
        json!({"target":"$.code","equals":"0"}),
    ];
    item.hooks.after.push(Step {
        kind: "assert".into(),
        target: "$.status".into(),
        ..Default::default()
    });
    w.app.open(item.clone(), false);
    w.ready();
    w.center("路径参数值");
    w.center("参数值 1");
    w.shot("simple-params");
    w.click_label("路径参数");
    w.ready();
    assert!(!w.app.current().paths_open);
    w.click_label("脚本");
    w.ready();
    w.click_label("后置操作");
    w.ready();
    w.click_label("用例断言 · 2");
    w.ready();
    w.shot("simple-checks");
    w.click_label("期望值");
    w.shortcut(Shortcut::command('a'));
    w.ctx.input.text = "bad".into();
    w.tick(16);
    assert!(w.app.current().edits().is_err());
    w.shortcut(Shortcut::command('a'));
    w.ctx.input.text = "200".into();
    w.tick(16);
    w.click_label("高级 JSON");
    w.ready();
    assert_eq!(w.app.current().edits().unwrap(), item);
    w.click_label("表单");
    w.ready();
    w.click_label("+ 状态 200");
    w.ready();
    let edited = w.app.current().edits().unwrap();
    assert_eq!(edited.assert.len(), 3);
    assert_eq!(edited.assert[..2], item.assert[..]);
    assert_eq!(edited.hooks, item.hooks);
    assert_eq!(edited.request, item.request);
    w.click_label("返回后置操作");
    w.ready();
    w.center("添加后置操作");
}

#[test]
fn simple_variable_scopes_and_form_roundtrip() {
    let mut w = Window::desktop();
    w.app.environments();
    w.ready();
    let visible = |w: &Window, name: &str| {
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
    };
    assert!(!visible(&w, "全局变量"));
    assert!(!visible(&w, "高级作用域"));
    w.click_label("取消");
    w.ready();
    w.shortcut(Shortcut::command('p').shift());
    w.ready();
    w.ctx.input.text = "项目设置".into();
    w.tick(20);
    w.ready();
    w.key(Key::Enter);
    w.ready();
    assert!(visible(&w, "全局变量"));
    let path = w.app.ws.root.join("wingapi.yaml");
    let before = read_text(&path).unwrap();
    w.click_label("变量名 1");
    w.ctx.input.text = "customer".into();
    w.tick(20);
    w.click_label("本地值 1");
    w.ctx.input.text = "demo".into();
    w.tick(20);
    w.shot("simple-variables");
    w.click_label("高级 JSON");
    w.ready();
    assert_eq!(
        serde_json::from_str::<Value>(&w.app.dialog.text).unwrap(),
        json!({"variables":{}})
    );
    w.click_label("编辑 Git 值");
    w.ready();
    w.app.dialog.text = "{".into();
    w.click_label("表单");
    w.ready();
    assert!(!w.app.dialog.error.is_empty());
    w.app.dialog.text = r#"{"variables":{}}"#.into();
    w.click_label("表单");
    w.ready();
    w.click_label("应用");
    w.ready();
    assert_eq!(w.app.ctx.local.values[""]["customer"], "demo");
    assert_eq!(read_text(&path).unwrap(), before);
    w.shortcut(Shortcut::command('p').shift());
    w.ready();
    w.ctx.input.text = "项目设置".into();
    w.ready();
    w.key(Key::Enter);
    w.ready();
    w.click_label("编辑 Git 值");
    w.ready();
    w.click_label("变量操作 1");
    w.ready();
    w.click_label("仅将名称保存到 Git");
    w.ready();
    w.click_label("应用");
    w.ready();
    assert_eq!(w.app.ws.manifest.variables["customer"], "");
    assert_eq!(w.app.ctx.local.values[""]["customer"], "demo");
    assert!(!read_text(&path).unwrap().contains("demo"));
    for (kind, doc) in [
        (
            Popup::Settings,
            json!({"variables":{"x":"1"},"environments":{"测试":{"y":"2"}}}),
        ),
        (
            Popup::Metadata,
            json!({"tags":["a,b","c"],"description":"中文","status":"ok","owner":"user","requestSchema":{"type":"object"},"responses":[{"code":200}],"examples":[{}]}),
        ),
        (
            Popup::EditCollection,
            json!({"auth":Auth::default(),"variables":{"region":"cn"},"folders":{"a":{"variables":{"x":"a"}}}}),
        ),
    ] {
        let form = forms::Fields::load(kind, &doc.to_string()).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&form.json(None).unwrap()).unwrap(),
            doc
        );
    }
}

#[test]
fn simple_ai_presets_need_explicit_authorization() {
    use wingapi_app::automation::desktop::Grant;
    let mut w = Window::desktop();
    let mut m = w.app.ws.manifest.clone();
    m.environments.insert(
        "测试".into(),
        Vars::from([("baseUrl".into(), "https://sandbox.example.org".into())]),
    );
    w.app.ws.update(m).unwrap();
    let mut item = Item::new("查询", "GET", "/shelves");
    item.service = w.app.ws.manifest.services[0].id.clone();
    w.app.ws.save(&item).unwrap();
    w.app.ctx.environment = "测试".into();
    w.app.open(item, false);
    w.ready();
    let state = w.app.dir.join("automation");
    w.click_label("AI 接入");
    w.ready();
    w.click_label("测试环境执行");
    w.ready();
    w.shot("simple-ai-test");
    assert!(Grant::active(&state, &w.app.ws).is_none());
    w.click_label("确认这是测试环境");
    w.ready();
    w.click_label("应用授权");
    w.ready();
    let grant = Grant::active(&state, &w.app.ws).unwrap();
    assert!(w.app.dialog.text.contains(&grant.key));
    w.click_label("撤销授权");
    w.ready();
    assert!(Grant::active(&state, &w.app.ws).is_none());
    w.click_label("允许编辑");
    w.ready();
    w.click_label("应用授权");
    w.ready();
    assert!(Grant::active(&state, &w.app.ws).is_some());
    w.click_label("只读");
    w.ready();
    w.click_label("应用授权");
    w.ready();
    assert!(Grant::active(&state, &w.app.ws).is_none());
    assert!(!w.app.dialog.text.contains("desktop-grant"));
    assert!(!w.app.current().sent);
}

#[test]
fn ai_settings_search_and_copy_project_config() {
    let mut w = Window::desktop();
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("搜索设置");
    w.ctx.input.text = "mcp".into();
    w.tick(20);
    w.ready();
    w.center("AI 接入");
    w.center("安装 MCP 到 Codex");
    w.center("检测连接");
    w.shot("settings-ai");
    w.center("安装到 Codex");
    w.center("安装到 Claude Code");
    w.click_label("复制示例");
    let prompt = w.clipboard.as_deref().unwrap();
    assert!(prompt.contains(w.app.ws.root.to_str().unwrap()));
    assert!(prompt.contains("ai capabilities_get") && !prompt.contains("desktop-grant"));
    w.click_label("手动配置");
    w.ready();
    w.click_label("复制 MCP 配置");
    let config: Value = serde_json::from_str(w.clipboard.as_deref().unwrap()).unwrap();
    assert_eq!(
        config["mcpServers"]["wingapi"]["args"],
        json!(["--project", w.app.ws.root, "mcp"])
    );
    w.click_label("复制 CLI 命令");
    assert!(w.clipboard.as_deref().unwrap().contains(w.app.ws.root.to_str().unwrap()));
    w.click_label("完成");
    w.ready();
    assert!(w.app.settings_panel.is_none());
    assert!(!w.app.current().sent);
}

#[test]
fn ai_dialog_is_bound_to_current_project() {
    let mut w = Window::desktop();
    w.click_label("AI 接入");
    w.ready();
    let f = &w.app.dialog;
    assert!(f.kind == Popup::Ai);
    let config: Value = serde_json::from_str(&f.text).unwrap();
    assert_eq!(
        config["mcpServers"]["wingapi"]["args"],
        json!(["--project", w.app.ws.root, "mcp"])
    );
    assert!(f.cli_command.contains(w.app.ws.root.to_str().unwrap()));
    w.shot("ai");
    w.click_label("关闭");
    w.ready();
    assert!(w.app.dialog.kind == Popup::None);
    assert!(!w.app.current().sent);
}
impl Window {
    fn wait_git(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            self.tick(24);
            if self.app.git.settled() {
                self.ready();
                if self.app.git.settled() {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        panic!("Git 任务未结束");
    }
    fn git_fixture(&mut self) {
        let root = self.app.ws.root.clone();
        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            )
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "WingApi"]);
        run(&["config", "user.email", "wingapi@example.invalid"]);
        let mut d = Item::new("版本列表", "GET", "/demo/catalog/editions");
        d.id = "editions".into();
        d.service = self.app.ws.manifest.services[0].id.clone();
        d.request.query.push(Field::new("libraryId", "10001"));
        self.app.ws.save(&d).unwrap();
        run(&["add", "wingapi.yaml", "services"]);
        run(&["commit", "-qm", "添加馆藏版本接口"]);
        run(&["switch", "-c", "feature/binding"]);
        let mut other = Item::new("图书信息", "GET", "/demo/library/profile");
        other.id = "profile".into();
        other.service = d.service.clone();
        self.app.ws.save(&other).unwrap();
        run(&["add", "services"]);
        run(&["commit", "-qm", "新增图书资料查询"]);
        other.request.method = "POST".into();
        self.app.ws.save(&other).unwrap();
        run(&["add", "services"]);
        d.request.method = "POST".into();
        let mut f = Field::new("binding", "New");
        f.required = true;
        d.request.query.push(f);
        self.app.ws.save(&d).unwrap();
        self.app.reload().unwrap();
        self.bound_key(commands::Action::Git);
        self.wait_git();
        assert!(self.app.git.open);
    }
}

#[test]
fn status_terminal_in_compact_window() {
    let mut w = Window::new(730., 540., 1., true);
    w.ready();
    let (x, y) = w.center("在终端中打开");
    assert!(x > 0. && x < 730. && y > 514.);
    w.shot("status-terminal");
    w.app.ws.root = w.app.dir.join("missing");
    w.click_label("在终端中打开");
    w.ready();
    w.center("无法在终端中打开项目目录");
}

#[test]
fn status_branch_switch_and_pull() {
    let mut w = Window::desktop();
    let root = w.app.ws.root.clone();
    let git = project_git(&root);
    let team = w.app.dir.join("team");
    let remote = project_git(&team);
    git(&["init", "-b", "main"]);
    git(&["add", "wingapi.yaml"]);
    git(&["commit", "-qm", "创建测试项目"]);
    git(&["clone", ".", team.to_str().unwrap()]);
    remote(&["switch", "-c", "feature/libraries"]);
    git(&["remote", "add", "origin", root.to_str().unwrap()]);
    git(&["remote", "add", "team", team.to_str().unwrap()]);
    git(&["fetch", "team"]);
    w.app.reload().unwrap();
    w.ready();

    w.click_label("main");
    w.wait_git();
    w.shot("git-status-branches");
    w.center("本地分支");
    w.center("远端分支");
    w.center("获取");
    w.center("推送");
    w.ctx.input.text = "LIB".into();
    w.ready();
    w.shot("git-status-search");
    w.center("team/feature/libraries");
    w.key(Key::Enter);
    w.wait_git();
    w.click_label("确认切换");
    w.wait_git();
    assert_eq!(w.app.ws.branch(), Some("feature/libraries"));
    assert!(!w.app.git.open);

    let mut other = Workspace::open(&team).unwrap();
    let mut item = Item::new("远端请求", "GET", "/libraries");
    item.service = other.manifest.services[0].id.clone();
    other.save(&item).unwrap();
    remote(&["add", "services"]);
    remote(&["commit", "-qm", "添加远端接口"]);
    w.click_label("feature/libraries");
    w.wait_git();
    w.click_label("获取");
    w.wait_git();
    w.click_label("确认获取");
    w.wait_git();
    let repo = wingapi_git::Repo::open(&root).unwrap();
    assert_eq!(repo.status().unwrap().behind, 1);
    assert!(w.app.ws.items.is_empty());
    w.click_label("feature/libraries");
    w.wait_git();
    w.shot("git-status-tracking");
    w.click_label("拉取");
    w.wait_git();
    w.click_label("获取并预览");
    w.wait_git();
    assert!(w.app.ws.items.is_empty());
    w.click_label("确认合并");
    w.wait_git();
    assert_eq!(
        w.app.ws.resolve_saved(&item.id).unwrap().request.path,
        "/libraries"
    );

    w.click_label("feature/libraries");
    w.wait_git();
    w.click_label("main");
    w.wait_git();
    w.click_label("确认切换");
    w.wait_git();
    assert_eq!(w.app.ws.branch(), Some("main"));
    assert!(w.app.ws.items.is_empty());
    assert!(!w.app.git.open);
}

#[test]
fn status_branch_create_and_protect_changes() {
    let mut w = Window::new(730., 540., 1., true);
    let root = w.app.ws.root.clone();
    let git = project_git(&root);
    git(&["init", "-b", "main"]);
    git(&["add", "wingapi.yaml"]);
    git(&["commit", "-qm", "创建测试项目"]);
    w.app.reload().unwrap();
    crate::language::Language::English.activate();
    w.ready();

    w.click_label("main");
    w.wait_git();
    w.center("Add remote…");
    w.center("Manage branches…");
    w.click_label("Pull");
    assert!(!w.app.git.modal());
    w.click_label("Search or create a branch");
    let branch = "feature/checkout/long-branch-name";
    w.ctx.input.text = branch.into();
    w.ready();
    w.key(Key::Enter);
    w.wait_git();
    w.click_label("Confirm");
    w.wait_git();
    assert_eq!(w.app.ws.branch(), Some(branch));

    let file = root.join("notes.txt");
    std::fs::write(&file, "保留修改").unwrap();
    w.click_label(branch);
    w.wait_git();
    w.shot("git-status-compact");
    w.key(Key::Down);
    w.key(Key::Enter);
    w.wait_git();
    assert!(w.app.git.modal());
    w.center("Close");
    w.key(Key::Escape);
    w.ready();
    assert!(!w.app.git.modal() && !w.app.git.open);
    assert_eq!(w.app.ws.branch(), Some(branch));
    assert_eq!(std::fs::read_to_string(file).unwrap(), "保留修改");
}

#[test]
fn git_panel_shortcuts() {
    let mut w = Window::desktop();
    w.git_fixture();
    w.bound_key(commands::Action::Git);
    assert!(w.app.git.open && w.app.git.focus == shortcuts::Scope::Changes);

    w.bound_key(commands::Action::Git);
    w.wait_git();
    w.shortcut(Shortcut::command('b'));
    assert!(!w.app.side);
    w.bound_key(commands::Action::Git);
    w.ready();
    assert!(w.app.side && w.app.git.open);

    w.click_label("feature/binding");
    w.ready();
    assert!(w.app.git.modal());
    w.key(Key::Escape);
    w.ready();
    assert!(!w.app.git.modal() && w.app.git.open);

    w.click_label("提交说明");
    w.key(Key::Escape);
    assert!(!w.app.git.open);
}

#[test]
fn git_panel_diff_log_and_commit() {
    let mut w = Window::desktop();
    w.git_fixture();
    w.shot("git-sidebar");
    w.click(98., 165.);
    w.wait_git();
    assert!(w.app.git.active);
    w.shot("git-working");
    w.click(417., 64.);
    w.ready();
    w.bound_key(commands::Action::Log);
    w.wait_git();
    assert!(w.app.git.log_open);
    let (_, y) = w.center("Git 日志");
    assert!(y > 370. && y < 480., "日志标题纵坐标 {y}");
    w.shot("git-fields");
    w.click_label("暂存");
    w.wait_git();
    assert_eq!(
        wingapi_git::Repo::open(&w.app.ws.root)
            .unwrap()
            .status()
            .unwrap()
            .staged
            .len(),
        2
    );
    w.click_label("提交说明");
    w.ctx.input.text = "调整版本列表请求参数".into();
    w.tick(20);
    w.click_label("提交 2 个文件");
    w.wait_git();
    assert!(w.app.git.modal());
    w.shot("git-review");
    w.click_label("确认提交");
    w.wait_git();
    assert!(
        wingapi_git::Repo::open(&w.app.ws.root)
            .unwrap()
            .status()
            .unwrap()
            .staged
            .is_empty()
    );
    assert!(!w.app.current().sent);
    w.shortcut(Shortcut::command('1'));
    assert!(!w.app.git.open);
}
#[test]
fn git_panel_small_dark() {
    let mut w = Window::new(900., 620., 1., true);
    w.ready();
    w.git_fixture();
    w.click(98., 165.);
    w.wait_git();
    w.bound_key(commands::Action::Log);
    w.wait_git();
    w.shot("git-dark");
}
#[test]
#[ignore = "生成千条项目文件并测量 Git 和桌面耗时"]
fn git_thousand() {
    use wingapi_git::{Action, Repo, Side};
    let mut w = Window::desktop();
    let root = w.app.ws.root.clone();
    let items=(0..1000).map(|i|json!({"name":format!("查询书单 {i}"),"request":{"method":"GET","url":format!("http://127.0.0.1/api/shelves/{i}")}})).collect::<Vec<_>>();
    let batch = import(&json!({"info":{"name":"书单服务"},"item":items}).to_string()).unwrap();
    w.app.ws.import(batch).unwrap();
    let r = Repo::init(&root).unwrap();
    for (k, v) in [
        ("user.name", "WingApi"),
        ("user.email", "wingapi@example.invalid"),
    ] {
        assert!(
            std::process::Command::new("git")
                .current_dir(&root)
                .args(["config", k, v])
                .status()
                .unwrap()
                .success()
        )
    }
    let paths = r
        .status()
        .unwrap()
        .changes
        .into_iter()
        .map(|e| e.path)
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 1001);
    w.app.reload().unwrap();
    w.bound_key(commands::Action::Git);
    w.wait_git();
    let mut frame = Vec::new();
    for _ in 0..120 {
        let t = Instant::now();
        w.tick(16);
        frame.push(t.elapsed().as_micros());
    }
    frame.sort_unstable();
    let mut refresh = vec![];
    for _ in 0..7 {
        let t = Instant::now();
        let repo = Repo::open(&root).unwrap();
        assert_eq!(repo.status().unwrap().changes.len(), 1001);
        repo.refs().unwrap();
        refresh.push(t.elapsed().as_micros());
    }
    refresh.sort();
    let t = Instant::now();
    r.stage(&paths, true).unwrap();
    let stage = t.elapsed().as_micros();
    let t = Instant::now();
    let d = r.diff(&paths[42], &Side::Staged).unwrap();
    assert!(!d.rows.is_empty());
    let diff = t.elapsed().as_micros();
    let t = Instant::now();
    let review = r
        .review(Action::Commit {
            paths,
            message: "批量导入书单接口".into(),
            push: false,
        })
        .unwrap();
    let scan = t.elapsed().as_micros();
    let t = Instant::now();
    r.apply(review).unwrap();
    let commit = t.elapsed().as_micros();
    assert!(r.status().unwrap().staged.is_empty());
    println!(
        "git_thousand_us refresh_p50={} frame_p50={} frame_p95={} stage={} diff={} scan={} commit={}",
        refresh[3], frame[60], frame[113], stage, diff, scan, commit
    );
}
#[test]
fn git_panel_resolve_and_continue() {
    let mut w = Window::desktop();
    w.git_fixture();
    let root = w.app.ws.root.clone();
    let repo = wingapi_git::Repo::open(&root).unwrap();
    let run = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        )
    };
    run(&["add", "services"]);
    run(&["commit", "-qm", "调整请求参数"]);
    run(&["switch", "main"]);
    let mut old = Workspace::open(&root).unwrap();
    let mut d = old.read_item("editions").unwrap();
    d.request.method = "PATCH".into();
    old.save(&d).unwrap();
    run(&["add", "services"]);
    run(&["commit", "-qm", "更新请求方式"]);
    let merge = repo
        .review(wingapi_git::Action::Merge("feature/binding".into()))
        .unwrap();
    assert!(repo.apply(merge).is_err());
    assert!(Workspace::open(&root).is_err());
    w.app.git = git::Panel::recovery(root.clone());
    w.wait_git();
    w.shot("git-conflicts");
    w.click(91., 147.);
    w.wait_git();
    w.shot("git-resolve");
    assert!(w.app.git.active);
    w.click_label("采用对方");
    w.ready();
    w.click_label("标记已解决");
    w.wait_git();
    w.click_label("保存并暂存");
    w.wait_git();
    assert!(repo.status().unwrap().conflicts.is_empty());
    w.click_label("继续");
    w.wait_git();
    w.click_label("确认执行");
    w.wait_git();
    assert!(repo.status().unwrap().operation.is_empty());
    assert_eq!(
        Workspace::open(&root)
            .unwrap()
            .find("editions")
            .unwrap()
            .request
            .method,
        "POST"
    );
}

#[test]
fn git_panel_branches_and_history() {
    let mut w = Window::desktop();
    w.git_fixture();
    w.click_label("feature/binding");
    w.ready();
    w.shot("git-branches");
    w.click_label("取消");
    w.ready();
    w.bound_key(commands::Action::Log);
    w.wait_git();
    w.click(217., 446.);
    w.wait_git();
    w.shot("git-history");
    w.click_label("profile.yaml");
    w.wait_git();
    assert!(w.app.git.active);
    w.center("恢复此版本");
    w.click_label("最大化或还原");
    w.ready();
    w.shot("git-full");
    assert!(w.app.git.full);
    w.click_label("最大化或还原");
    w.ready();
    assert!(!w.app.git.full);
}
#[test]
#[ignore = "构建有分叉和合并历史的本地示例，检查日志与接口差异"]
fn git_panel_merge_graph() {
    let mut w = Window::desktop();
    w.git_fixture();
    let root = w.app.ws.root.clone();
    let git = |args: &[&str]| {
        let r = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr))
    };
    git(&["add", "services"]);
    git(&["commit", "-qm", "增加版本装帧参数"]);
    git(&["branch", "feature/loans"]);
    let mut ws = Workspace::open(&root).unwrap();
    for (i, name) in [
        "书单详情",
        "书单列表",
        "取消书单",
        "借阅申请",
        "借阅详情",
        "借阅记录",
        "书单汇总",
    ]
    .iter()
    .enumerate()
    {
        if i == 3 {
            git(&["switch", "feature/loans"])
        }
        if i == 6 {
            git(&["switch", "feature/binding"]);
            git(&["merge", "--no-ff", "-m", "合并借阅接口", "feature/loans"])
        }
        let mut op = Item::new(name, "GET", &format!("/example/{i}"));
        op.id = format!("demo_{i}");
        op.service = ws.manifest.services[0].id.clone();
        ws = Workspace::open(&root).unwrap();
        ws.save(&op).unwrap();
        git(&["add", "services"]);
        git(&["commit", "-qm", &format!("新增{name}接口")]);
    }
    git(&["switch", "-c", "feature/shelves"]);
    let mut ws = Workspace::open(&root).unwrap();
    let mut op = ws.read_item("demo_1").unwrap();
    op.request.path = "/api/shelves".into();
    op.request.method = "POST".into();
    let mut f = Field::new("page", "1");
    f.kind = "integer".into();
    f.required = true;
    op.request.query = vec![f, Field::new("binding", "Art")];
    op.request.timeout_ms = 5000;
    ws.save(&op).unwrap();
    for i in [0, 4, 6] {
        let mut op = ws.read_item(&format!("demo_{i}")).unwrap();
        op.request.timeout_ms = 8000;
        ws.save(&op).unwrap();
        if i == 0 {
            git(&["add", "services"]);
            git(&[
                "restore",
                "--staged",
                "--",
                &ws.item_path("demo_1").unwrap().to_string_lossy(),
            ])
        }
    }
    w.app.reload().unwrap();
    w.app.git.refresh();
    w.wait_git();
    w.click(92., 165.);
    w.wait_git();
    assert!(w.app.git.active);
    w.click(416., 64.);
    w.ready();
    w.bound_key(commands::Action::Log);
    w.wait_git();
    w.click_label("提交说明");
    w.ctx.input.text = "调整书单详情的请求超时".into();
    w.tick(20);
    w.ready();
    w.shot("git-overview");
}
#[test]
fn typed_params_and_file_picker() {
    let mut w = Window::desktop();
    let mut doc = Item::new("上传材料", "POST", "https://example.org/v1/documents");
    let h = &mut doc.request;
    h.mode = "multipart".into();
    h.parts = vec![
        Field::new("libraryId", "10001"),
        Field::new("verified", "true"),
        Field::new("attachments", "待替换"),
    ];
    h.parts[0].kind = "integer".into();
    h.parts[0].required = true;
    h.parts[1].kind = "boolean".into();
    w.app.open(doc, true);
    w.ready();
    w.click_label("参数类型 3");
    w.ready();
    w.shot("form-types");
    w.click_label("文件 · file");
    w.ready();
    assert_eq!(w.app.current().item.request.parts[2].kind, "file");
    assert!(w.app.current().item.request.parts[2].value.is_empty());
    assert!(w.app.plan().is_err());
    w.click_label("必填参数 3");
    w.ready();
    w.click_label("选择文件 3");
    let (key, _) = w.file_dialog.take().expect("应调起文件选择器");
    w.ctx.input.file_dialog = Some((
        key,
        vec![
            PathBuf::from("/sample/合同.pdf"),
            PathBuf::from("/sample/receipt.png"),
        ],
    ));
    w.ready();
    w.shot("form-files");
    let plan = w.app.plan().unwrap();
    assert_eq!(plan.http.parts.len(), 4);
    assert_eq!(plan.http.parts[2].name, plan.http.parts[3].name);
    assert!(plan.http.parts[2].required && !plan.http.parts[3].required);
    assert!(plan.http.has_files());
    assert!(
        !plan
            .redacted
            .parts
            .iter()
            .any(|f| f.value.contains("/sample/"))
    );
    assert_eq!(w.app.current().chosen_files.len(), 2);
    w.shortcut(Shortcut::command(Key::Enter));
    w.ready();
    assert!(w.app.dialog.kind == Popup::Confirm);
    assert!(!w.app.current().sent);
    w.key(Key::Escape);
    w.ready();
    w.click_label("参数类型 3");
    w.ready();
    w.click_label("文本 · string");
    w.ready();
    assert_eq!(w.app.current().item.request.parts[2].kind, "string");
    assert!(w.app.current().item.request.parts[2].value.is_empty());
}
#[test]
fn variable_overrides_in_settings() {
    let mut w = Window::desktop();
    let mut m = w.app.ws.manifest.clone();
    let c = &mut m.services[0];
    c.name = "书库服务".into();
    c.base_url = "https://api.example.org".into();
    c.variables = Vars::from([
        ("binding".into(), "New".into()),
        ("libraryId".into(), "10001".into()),
        ("region".into(), "CN".into()),
        ("version".into(), "v2".into()),
    ]);
    let id = c.id.clone();
    let mut item = Item::new("书架查询", "POST", "{{baseUrl}}/shelves");
    item.service = id.clone();
    item.folder = "账户/查询".into();
    c.folders
        .entry(item.folder.clone())
        .or_default()
        .variables
        .insert("region".into(), "SG".into());
    m.environments.insert(
        "测试环境".into(),
        Vars::from([
            ("libraryId".into(), "90001".into()),
            ("version".into(), "v3".into()),
        ]),
    );
    w.app.ws.update(m).unwrap();
    w.app.ws.save(&item).unwrap();
    w.app.open(item, false);
    w.app.ctx.environment = "测试环境".into();
    w.app.ctx.local.values.insert(
        wingapi_app::hooks::collection_key(&id),
        Vars::from([
            ("binding".into(), "Art".into()),
            ("libraryId".into(), "8802".into()),
        ]),
    );
    w.app
        .ctx
        .local
        .disabled
        .entry("env:测试环境".into())
        .or_default()
        .insert("version".into());
    w.ready();
    w.click_label("更多 · 书库服务");
    w.ready();
    w.click_label("集合设置");
    w.ready();
    w.shot("variable-overrides");
    let count = |w: &Window, name: &str| {
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
            .count()
    };
    assert_eq!(count(&w, "环境 · 测试环境"), 1);
    assert_eq!(count(&w, "当前请求 · 目录 · 账户/查询"), 1);
    assert_eq!(count(&w, "Git 值已被本地值覆盖"), 1);
    assert_eq!(count(&w, "90001"), 0);
    w.click_label("变量操作 2");
    w.ready();
    w.click_label("在本地停用");
    w.ready();
    assert_eq!(count(&w, "环境 · 测试环境"), 0);
    w.click_label("变量操作 1");
    w.ready();
    w.click_label("清空本地值");
    w.ready();
    assert_eq!(count(&w, "Git 值已被本地值覆盖"), 0);
    w.click_label("添加变量");
    w.ready();
    w.click_label("变量名 1");
    w.ctx.input.text = "baseUrl".into();
    w.ready();
    w.click_label("本地值 1");
    w.ctx.input.text = "http://localhost".into();
    w.ready();
    assert_eq!(count(&w, "Collection · baseUrl"), 1);
}

#[test]
fn variable_service_url_tracks_environment_draft() {
    let mut w = Window::new(730., 540., 1., true);
    w.ready();
    let mut m = w.app.ws.manifest.clone();
    let c = &mut m.services[0];
    c.name = "书库服务".into();
    let id = c.id.clone();
    let base = Vars::from([("baseUrl".into(), "https://api.example.org".into())]);
    m.environments.insert("开发".into(), base.clone());
    m.environments.insert("测试".into(), base);
    w.app.ws.update(m).unwrap();
    w.app.ctx.environment = "测试".into();
    w.app.ctx.local.values.insert(
        "env:测试".into(),
        Vars::from([(format!("baseUrl.{id}"), "http://localhost".into())]),
    );
    w.app.page().item.service = id;
    w.app.environments();
    w.ready();
    let covered = |w: &Window| {
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some("服务地址 · 书库服务"))
    };
    assert!(covered(&w));
    w.shot("variable-overrides-dark");
    let switch = |w: &mut Window, name: &str| {
        let r = w
            .ctx
            .accessibility()
            .nodes
            .iter()
            .find(|(_, n)| n.value() == Some(name))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        w.click(r.x0 as f32 + 5., r.y0 as f32 + 5.);
        w.ready();
    };
    switch(&mut w, "开发");
    assert!(!covered(&w));
    switch(&mut w, "测试");
    assert!(covered(&w));
    w.click_label("变量操作 2");
    w.ready();
    w.click_label("在本地停用");
    w.ready();
    assert!(!covered(&w));
}

#[test]
fn environment_table_and_actions() {
    let mut w = Window::desktop();
    let mut m = w.app.ws.manifest.clone();
    for (name, url) in [
        ("开发环境", "http://localhost:8080"),
        ("测试环境", "https://sandbox.example.org"),
        ("生产环境", "https://api.example.org"),
    ] {
        m.environments.insert(
            name.into(),
            Vars::from([
                ("baseUrl".into(), url.into()),
                ("binding".into(), "Art".into()),
                ("libraryId".into(), "10001".into()),
            ]),
        );
    }
    m.variables.insert("language".into(), "zh-CN".into());
    w.app.ws.update(m).unwrap();
    w.app.ctx.environment = "测试环境".into();
    w.app.ctx.local.values.insert(
        "env:测试环境".into(),
        Vars::from([
            ("libraryId".into(), "8802".into()),
            ("token".into(), "mock-private-value".into()),
            ("signKey".into(), "mock-signing-key".into()),
        ]),
    );
    w.ready();
    w.click_label("测试环境");
    w.ready();
    w.click_label("管理环境与变量");
    w.ready();
    assert!(w.app.variables.is_some());
    w.shot("environments");
    let path = w.app.ws.root.join("wingapi.yaml");
    let before = read_text(&path).unwrap();
    w.click_label("变量操作 3");
    w.ready();
    w.click_label("清空本地值");
    w.ready();
    w.click_label("保存并切换");
    w.ready();
    assert_eq!(read_text(&path).unwrap(), before);
    assert_eq!(
        w.app.ctx.environment_vars(&w.app.ws.manifest).unwrap()["libraryId"],
        "10001"
    );
    w.app.environments();
    w.ready();
    w.click_label("添加变量");
    w.ready();
    w.click_label("变量名 1");
    w.ctx.input.text = "tenant".into();
    w.tick(20);
    w.click_label("编辑 Git 值");
    w.ready();
    w.click_label("Git 值 1");
    w.ctx.input.text = "shop".into();
    w.tick(20);
    w.click_label("保存并切换");
    w.ready();
    assert!(w.app.variables.is_none());
    assert_eq!(w.app.ws.manifest.environments["测试环境"]["tenant"], "shop");
    let text = read_text(&w.app.ws.root.join("wingapi.yaml")).unwrap();
    assert!(!text.contains("mock-private-value") && !text.contains("mock-signing-key"));
    let mut d = Item::new("创建书单", "POST", "{{baseUrl}}/v1/shelves");
    d.service = w.app.ws.manifest.services[0].id.clone();
    d.request.mode = "json".into();
    d.request.body = r#"{"leaves":1200}"#.into();
    w.app.open(d, true);
    w.ready();
    w.shot("actions-empty");
    w.click_label("脚本");
    w.ready();
    assert_eq!(w.app.current().panel, 9);
    for title in ["设置变量", "生成签名", "设置请求头"] {
        w.click_label("添加前置操作");
        w.ready();
        w.click_label(title);
        w.ready();
    }
    assert_eq!(w.app.current().item.hooks.before.len(), 3);
    w.click_label("展开步骤 2");
    w.ready();
    w.shot("actions-before");
    assert!(w.center("展开步骤 3").1 > w.center("展开步骤 2").1 + 130.);
    w.click_label("后置操作");
    w.ready();
    assert_eq!(w.app.current().panel, 10);
    for title in ["断言", "提取变量", "自定义脚本"] {
        w.click_label("添加后置操作");
        w.ready();
        w.click_label(title);
        w.ready();
    }
    w.shot("actions-script");
    w.click_label("展开步骤 2");
    w.ready();
    w.shot("actions-after");
    assert_eq!(w.app.current().item.hooks.after.len(), 3);
    w.click_label("运行前置预览");
    w.ready();
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(5));
        w.tick(20);
        if w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("没有发送请求，变量修改不会保留。"))
        {
            break;
        }
    }
    w.shot("actions-preview");
    assert!(!w.app.current().sent);
    w.key(Key::Escape);
    w.ready();

    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    w.app.ctx.runtime.insert(
        "baseUrl".into(),
        format!("http://{}", server.local_addr().unwrap()),
    );
    w.click_label("发送");
    let until = Instant::now() + Duration::from_secs(5);
    // 保持连接，核对无需确认即可发送，且发送后仍可取消。
    let _connection = loop {
        if let Ok((stream, _)) = server.accept() {
            break stream;
        }
        assert!(Instant::now() < until, "{}", w.app.current().error);
        w.tick(16);
        std::thread::sleep(Duration::from_millis(4));
    };
    assert!(w.app.preparing.is_none());
    assert!(w.app.current().sent);
    w.ready();
    w.click_label("取消");
    assert!(
        w.app
            .current()
            .job
            .as_ref()
            .is_none_or(|job| job.cancel.is_none())
    );
}

#[test]
fn variables_small_dark() {
    let mut w = Window::new(730., 540., 1., true);
    w.ready();
    w.app.environments();
    w.ready();
    w.click_label("新建环境");
    w.ready();
    w.shot("variables-compact");
    w.click_label("取消");
    w.ready();
    assert!(w.app.ws.manifest.environments.is_empty());
}
#[test]
fn login_extract_and_reuse() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let task = std::thread::spawn(move || {
        let start = Instant::now();
        let mut headers = Vec::new();
        for _ in 0..2 {
            let mut stream = loop {
                if let Ok((stream, _)) = server.accept() {
                    break stream;
                }
                assert!(start.elapsed() < Duration::from_secs(15));
                std::thread::sleep(Duration::from_millis(5))
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut buf = [0; 4096];
            let n = stream.read(&mut buf).unwrap();
            headers.push(String::from_utf8_lossy(&buf[..n]).to_lowercase());
            let reply = r#"{"code":0,"data":{"token":"test-session-77"}}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            )
            .unwrap();
        }
        headers
    });
    let mut w = Window::desktop();
    let mut m = w.app.ws.manifest.clone();
    m.environments.insert(
        "开发".into(),
        Vars::from([("baseUrl".into(), base.clone())]),
    );
    m.environments
        .insert("测试".into(), Vars::from([("baseUrl".into(), base)]));
    w.app.ws.update(m).unwrap();
    w.app.ctx.environment = "开发".into();
    let mut login = Item::new("登录", "POST", "/login");
    login.service = w.app.ws.manifest.services[0].id.clone();
    login.hooks.after = vec![
        Step {
            kind: "assert".into(),
            op: "eq".into(),
            target: "$.code".into(),
            value: "0".into(),
            ..Step::default()
        },
        Step {
            kind: "extract".into(),
            name: "token".into(),
            scope: "env".into(),
            target: "$.data.token".into(),
            ..Step::default()
        },
    ];
    w.app.ws.save(&login).unwrap();
    w.app.open(w.app.ws.read_item(&login.id).unwrap(), false);
    w.app.page().panel = 10;
    w.app.page().step_open[1] = Some(1);
    w.ready();
    w.shortcut(Shortcut::command(Key::Enter));
    for _ in 0..180 {
        w.tick(20);
        std::thread::sleep(Duration::from_millis(4));
        if w.app.current().res.is_some() && w.app.current().job.is_none() {
            break;
        }
    }
    assert_eq!(
        w.app.ctx.local.values["env:开发"]["token"],
        "test-session-77"
    );
    w.app.page().output = 5;
    w.ready();
    w.shot("login-result");
    w.app.persist();
    assert!(
        !read_text(&w.app.session_path)
            .unwrap()
            .contains("test-session-77")
    );
    assert!(
        !read_text(&w.app.ws.root.join("wingapi.yaml"))
            .unwrap()
            .contains("test-session-77")
    );
    for _ in 0..100 {
        if !w.app.vault.busy() {
            break;
        }
        std::thread::sleep(Duration::from_millis(3));
        w.tick(20);
    }
    assert!(!w.app.vault.busy());
    w.app.ctx.local = Default::default();
    w.app.vault = super::variables::Vault::open(&w.app.ws, &w.app.dir);
    for _ in 0..100 {
        if !w.app.vault.loading {
            break;
        }
        std::thread::sleep(Duration::from_millis(3));
        w.tick(20);
    }
    assert_eq!(
        w.app.ctx.local.values["env:开发"]["token"],
        "test-session-77"
    );
    let mut shelves = Item::new("书单", "GET", "/shelves");
    shelves.request.auth.kind = "bearer".into();
    shelves.request.auth.value = "{{token}}".into();
    w.app.open(shelves, true);
    w.app.ctx.environment = "测试".into();
    assert!(w.app.plan().is_err());
    w.app.ctx.environment = "开发".into();
    w.ready();
    w.shortcut(Shortcut::command(Key::Enter));
    for _ in 0..180 {
        w.tick(20);
        std::thread::sleep(Duration::from_millis(4));
        if w.app.current().res.is_some() && w.app.current().job.is_none() {
            break;
        }
    }
    let raw = task.join().unwrap();
    assert!(raw[0].starts_with("post /login ") && raw[1].starts_with("get /shelves "));
    assert!(raw[1].contains("authorization: bearer test-session-77"));
}
#[test]
fn default_appearance_is_dark_and_preserves_saved_modes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preferences.json");
    let mode = || serde_json::to_value(Preferences::load(dir.path())).unwrap()["mode"].clone();
    assert_eq!(mode(), "dark");
    std::fs::write(&path, "{}").unwrap();
    assert_eq!(mode(), "dark");
    for saved in ["light", "system", "dark"] {
        std::fs::write(&path, json!({"mode": saved}).to_string()).unwrap();
        assert_eq!(mode(), saved);
    }
}

#[test]
fn appearance_language_and_split() {
    let mut w = Window::desktop();
    assert!(w.ctx.theme().accent == cpui::Color::hex(0xce3f17));
    assert!(w.center("切换为上下分屏").0 > w.center("参数名 1").0 + 250.);
    let controls = w.ctx.accessibility();
    let visible = |name: &str| controls.nodes.iter().any(|(_, n)| n.label() == Some(name));
    assert!(visible("AI 接入") && visible("Git 变更") && visible("复制完整 cURL（含凭据）"));
    assert_eq!(visible("M0 验证"), cfg!(debug_assertions));
    assert!(!visible("粘贴 cURL") && !visible("导入") && !visible("操作结果"));
    assert!(w.center("无环境").1 < w.center("请求地址").1);
    w.shot("default-sides");
    w.click_label("切换为上下分屏");
    w.ready();
    assert!(w.app.preferences.vertical);
    assert!(w.center("切换为左右分屏").1 > w.center("参数名 1").1 + 65.);
    w.shot("default-stacked");
    w.click_label("应用设置");
    w.ready();
    w.shot("settings-zh");
    w.click_label("外观");
    w.ready();
    w.shot("settings-appearance");
    w.click_label("紫色");
    w.ready();
    assert!(w.ctx.theme().accent == cpui::Color::hex(0x7955cb));
    w.click_label("浅色");
    w.ready();
    assert!(!w.ctx.theme().is_dark());
    w.click_label("深色");
    w.ready();
    assert!(w.ctx.theme().is_dark());
    w.click_label("常规");
    w.ready();
    w.click_label("English");
    w.ready();
    w.shot("settings-en");
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| { matches!(node.label(), Some("Side by side" | "Stacked")) })
    );
    w.click_label("Done");
    w.ready();
    assert!(w.app.preferences.vertical);
    w.click_label("Place request and response side by side");
    w.ready();
    assert!(!w.app.preferences.vertical);
    w.shot("english-dark");
    assert!(w.center("Stack request and response").0 > w.center("Parameter name 1").0 + 250.);
    assert!(w.app.preferences == Preferences::load(&w.app.dir));
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("Reset to defaults");
    w.ready();
    assert!(w.ctx.theme().is_dark());
    assert!(w.ctx.theme().accent == cpui::Color::hex(0x7955cb));
    w.click_label("外观");
    w.ready();
    w.click_label("浅色");
    w.ready();
    w.click_label("恢复默认");
    w.ready();
    assert!(w.ctx.theme().is_dark());
    w.click_label("完成");
    w.ready();
    assert!(w.app.preferences == Preferences::default());
    assert!(w.app.preferences == Preferences::load(&w.app.dir));
    assert!(w.ctx.theme().accent == cpui::Color::hex(0xce3f17));
}

#[test]
fn settings_request_defaults_and_fonts_are_independent() {
    let mut w = Window::new(730., 540., 1., true);
    w.ready();
    assert_eq!(w.app.current().time, "0");
    w.click_label("应用设置");
    w.ready();
    w.click_label("默认请求超时");
    w.shortcut(Shortcut::command('a'));
    w.ctx.input.text = "12345".into();
    w.ready();
    w.click_label("外观");
    w.ready();
    w.shot("settings-fonts-compact");
    for (label, size) in [("界面字号", "15"), ("编辑器字号", "20")] {
        w.click_label(label);
        w.shortcut(Shortcut::command('a'));
        w.ctx.input.text = size.into();
        w.ready();
    }
    assert_eq!(w.ctx.theme().font_size, 15.);
    let prefs = Preferences::load(&w.app.dir);
    assert_eq!(prefs.timeout_ms, 12345);
    assert_eq!(json!(prefs)["fonts"]["editor_size"], 20);
    if let Some(font) = cpui_render::installed_fonts().iter().find(|f| f.monospaced) {
        w.click_label("编辑器字体");
        w.shortcut(Shortcut::command('a'));
        w.ctx.input.text = font.name.clone();
        w.ready();
        w.key(Key::Enter);
        w.ready();
        w.shot("settings-font-preview");
        assert_eq!(json!(Preferences::load(&w.app.dir))["fonts"]["editor"], font.name);
    }
    w.click_label("恢复默认");
    w.ready();
    assert_eq!(w.ctx.theme().font_size, 13.);
    assert_eq!(w.app.preferences.timeout_ms, 12345);
    w.click_label("完成");
    w.ready();
    assert_eq!(w.app.current().time, "0");
    w.bound_key(commands::Action::New);
    w.ready();
    assert_eq!(w.app.current().time, "12345");
    w.click_label("应用设置");
    w.ready();
    w.click_label("恢复默认");
    w.ready();
    assert_eq!(w.app.preferences.timeout_ms, 0);
    assert_eq!(w.app.current().time, "12345");
}

#[test]
fn compact_request_can_be_placed_next_to_response() {
    let mut w = Window::new(730., 540., 1., false);
    w.ready();
    w.click_label("切换为左右分屏");
    w.ready();
    assert!(!w.app.side);
    assert!(w.center("切换为上下分屏").0 > w.center("参数名 1").0 + 250.);
    w.shot("compact-sides");
    w.click_label("切换为上下分屏");
    w.ready();
    assert!(w.app.preferences.vertical);
}
#[test]
fn sidebar_resize_survives_toggle_and_narrow_windows() {
    let mut w = Window::desktop();
    let label = w.app.shortcuts.hint(commands::Action::Sidebar, "侧边栏");
    let start = w.center(&label).0;
    let handle = MARGIN + SIDE + 2.;
    w.drag((handle, 300.), (handle + 200., 300.));
    assert_eq!(w.center(&label).0, start + 200.);
    assert_eq!(Preferences::load(&w.app.dir).sidebar_width, SIDE + 200.);
    assert!(!w.app.preferences.vertical);
    w.click_label("切换为左右分屏");
    w.ready();
    assert!(!w.app.side);
    w.shortcut(Shortcut::command('b'));
    w.ready();
    assert_eq!(w.center(&label).0, start + 200.);
    w.shot("sidebar-wide");

    w.target = Offscreen::new(730., 540., 1.).unwrap();
    w.ready();
    assert!(w.center(&label).0 < 330.);
    assert_eq!(w.app.preferences.sidebar_width, SIDE + 200.);
    w.shot("sidebar-compact");
    w.target = Offscreen::new(1190., 762., 1.).unwrap();
    w.ready();
    assert_eq!(w.center(&label).0, start + 200.);
    w.drag((handle + 200., 300.), (10., 300.));
    assert_eq!(w.app.preferences.sidebar_width, 240.);
    w.shot("sidebar-min");
}

#[test]
fn split_sizes_are_saved_independently() {
    let mut w = Window::desktop();
    let original = w.app.preferences.split;
    w.drag((732., 300.), (780., 300.));
    w.click_label("切换为上下分屏");
    w.ready();
    w.drag((650., 358.), (650., 387.));
    let sizes = w.app.preferences.split;
    assert_eq!(sizes, [original[0] + 48., original[1] + 29.]);
    w.click_label("应用设置");
    w.ready();
    w.click_label("恢复默认");
    w.ready();
    w.click_label("完成");
    w.ready();
    assert!(w.app.preferences.vertical);
    assert_eq!(w.app.preferences.split, sizes);
    let next = Desk::load(w.app.ws.clone(), w.app.dir.clone());
    assert_eq!(next.preferences.split, sizes);
    assert!(next.preferences.vertical);
    assert!(!next.ws.root.join("preferences.json").exists());
}

#[test]
fn default_orange_and_original_blue_in_both_modes() {
    let mut w = Window::desktop();
    let [light, dark] = w.app.preferences.themes();
    assert!(light.accent == cpui::Color::hex(0xce3f17));
    assert!(dark.accent == light.accent);
    assert!(blue(light) == cpui::Color::hex(0xb23511));
    assert!(blue(dark) == cpui::Color::hex(0xff936c));
    w.ctx.set_themes(light, dark);
    w.ctx.set_appearance(Appearance::Dark);
    w.ready();
    w.click_label("应用设置");
    w.ready();
    w.click_label("外观");
    w.ready();
    w.click_label("浅色");
    w.ready();
    assert!(!w.ctx.theme().is_dark());
    w.click_label("蓝色");
    w.ready();
    assert!(Preferences::load(&w.app.dir).themes()[0].accent == cpui::Color::hex(0x2b66d2));
    w.click_label("完成");
    w.ready();
    w.click_label("切换主题");
    w.ready();
    assert!(w.ctx.theme().accent == cpui::Color::hex(0x3d6fc4));
    assert!(blue(*w.ctx.theme()) == cpui::Color::hex(0x78aef2));
    w.click_label("切换主题");
    w.ready();
    assert!(w.ctx.theme().accent == cpui::Color::hex(0x2b66d2));
    w.click_label("应用设置");
    w.ready();
    w.click_label("外观");
    w.ready();
    w.click_label("深橙红");
    w.ready();
    assert!(w.ctx.theme().accent == light.accent);
    assert!(Preferences::load(&w.app.dir).themes()[0].accent == light.accent);
}
#[test]
fn m3_apply_refreshes_desktop_and_preserves_unsaved_edits() {
    use wingapi_app::automation::{Access, Session};
    let mut w = Window::desktop();
    let mut d = Item::new("桌面与 MCP", "GET", "/one");
    d.service = w.app.ws.manifest.services[0].id.clone();
    w.app.ws.save(&d).unwrap();
    w.app.open(d.clone(), false);
    w.ready();
    let mut ai = Session::configured(
        Workspace::open(&w.app.ws.root).unwrap(),
        Context::default(),
        Access {
            state: Some(w.app.dir.join("ai")),
            write: true,
            ..Default::default()
        },
    )
    .unwrap();
    for next in ["/two", "/three"] {
        if next == "/three" {
            w.app.page().item.request.path = "/unsaved".into();
            w.app.page().dirty = true
        }
        let plan=ai.call("change_preview",&json!({"changes":[{"resource":"api","action":"update","id":d.id,"patch":{"request":{"path":next}}}]})).unwrap();
        ai.call("change_apply", &json!({"planId":plan["planId"]}))
            .unwrap();
        for _ in 0..120 {
            w.tick(20);
            if w.app
                .ws
                .resolve_saved(&d.id)
                .is_ok_and(|p| p.request.path == next)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(25))
        }
        assert_eq!(w.app.ws.resolve_saved(&d.id).unwrap().request.path, next);
        if next == "/two" {
            assert_eq!(w.app.current().item.request.path, next)
        } else {
            assert_ne!(w.app.current().item.id, d.id);
            assert_eq!(w.app.current().item.request.path, "/unsaved");
            assert!(w.app.current().dirty)
        }
    }
}
#[test]
fn command_palette_and_compact_controls() {
    let mut w = Window::desktop();
    let open = Shortcut::command('p').shift();
    w.shortcut(open);
    w.ready();
    w.shot("commands");
    let position = w.center("搜索命令");
    w.ctx.input.preedit = "jiao".into();
    w.key(Key::Enter);
    w.ctx.input.preedit.clear();
    assert_eq!(w.app.pages.len(), 1);
    w.ctx.input.text = "脚本".into();
    w.tick(20);
    w.ready();
    assert_eq!(position, w.center("搜索命令"));
    w.key(Key::Down);
    w.key(Key::Enter);
    w.ready();
    assert_eq!(w.app.current().panel, 10);
    assert!(w.app.query.is_empty());
    assert!(!w.app.current().sent);
    w.click_label("认证");
    w.ready();
    w.click_label("脚本");
    w.ready();
    assert_eq!(w.app.current().panel, 10);
    w.shortcut(open);
    w.ready();
    w.ctx.input.text = "Import".into();
    w.tick(20);
    w.ready();
    w.key(Key::Enter);
    w.ready();
    assert!(w.app.dialog.kind == Popup::Import);
    w.key(Key::Escape);
    w.ready();
    w.click_label("新建或导入");
    w.ready();
    w.click_label("新建 Collection");
    w.ready();
    assert!(w.app.dialog.kind == Popup::Collection);
    w.key(Key::Escape);
    w.ready();
    let label = w.app.shortcuts.hint(commands::Action::Commands, "命令面板");
    w.click_label(&label);
    w.ready();
    w.key(Key::Escape);
    w.ready();
    w.shortcut(Shortcut::command('p'));
    w.ready();
    w.ctx.input.text = "users".into();
    w.tick(20);
    assert!(w.app.query.is_empty());
    w.center("搜索接口、路径、标签");
    assert!(!w.app.current().sent);
}
#[test]
fn recent_projects_shortcut_switches_and_filters() {
    let mut w = Window::desktop();
    let recent = Shortcut::new('r').alt();
    w.shortcut(recent);
    w.ready();
    w.center("打开项目文件夹…");
    w.key(Key::Escape);
    w.ready();
    let first = w.app.ws.root.clone();
    let second = w.app.dir.join("shelves");
    let third = w.app.dir.join("lib");
    w.app.switch(&second, Some("书单")).unwrap();
    w.app.switch(&third, Some("书库")).unwrap();
    w.ready();
    w.click_label("请求地址");
    w.ctx.input.text = "®".into();
    w.shortcut(recent);
    w.ready();
    w.center("搜索项目名称或路径");
    assert!(w.app.current().item.request.path.is_empty());
    w.shot("recent-projects");
    w.ctx.input.text = "®".into();
    w.shortcut(recent);
    w.key(Key::Enter);
    w.ready();
    assert_eq!(w.app.ws.root, first);
    w.shortcut(recent);
    w.ready();
    w.key(Key::Enter);
    w.ready();
    assert_eq!(w.app.ws.manifest.name, "书库");
    w.shortcut(Shortcut::command('p').shift());
    w.ready();
    w.ctx.input.text = "Recent Projects".into();
    w.tick(16);
    w.key(Key::Enter);
    w.ready();
    w.center("搜索项目名称或路径");
    w.ctx.input.text = "SHELVES".into();
    w.tick(16);
    w.key(Key::Enter);
    w.ready();
    assert_eq!(w.app.ws.manifest.name, "书单");
}

#[test]
fn shortcuts_focus_url_and_remap_recent_projects() {
    use commands::Action;
    let mut w = Window::desktop();
    w.app.page().item.request.path = "https://example.org/old".into();
    w.click_label("搜索接口");
    w.ready();
    w.shortcut(Shortcut::command('l'));
    w.ctx.input.text = "/new".into();
    w.tick(16);
    assert_eq!(w.app.current().item.request.path, "/new");
    assert!(w.app.query.is_empty());
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("快捷键");
    w.ready();
    w.click_label("搜索操作或快捷键");
    w.ctx.input.text = "Option+R".into();
    w.tick(16);
    w.ready();
    w.click_label("设置快捷键 · 最近项目");
    let new = Shortcut::new('j').alt();
    w.shortcut(new);
    w.ready();
    w.click_label("完成");
    w.ready();
    let keys = shortcuts::Shortcuts::load(&w.app.dir);
    assert_eq!(keys.key(Action::RecentProjects), Some(new));
    w.shortcut(Shortcut::new('r').alt());
    w.ready();
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("搜索项目名称或路径"))
    );
    w.shortcut(new);
    w.ready();
    w.center("搜索项目名称或路径");
    std::fs::write(w.app.dir.join("shortcuts.json"), r#"{"new":"mod-l"}"#).unwrap();
    let keys = shortcuts::Shortcuts::load(&w.app.dir);
    assert_eq!(keys.key(Action::New), Some(Shortcut::command('l')));
    assert_eq!(keys.key(Action::FocusUrl), None);
}

#[test]
fn shortcuts_record_conflict_clear_and_restore() {
    use commands::Action;
    let mut w = Window::desktop();
    let prefs = w.app.preferences;
    w.app.page().item.request.path = "https://example.org/users".into();
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("快捷键");
    w.ready();
    w.shot("shortcuts");
    let record = "设置快捷键 · 新请求";
    w.click_label(record);
    w.ready();
    w.shortcut(Shortcut::command('s'));
    w.ready();
    w.shot("shortcuts-conflict");
    assert_eq!(
        w.app.shortcuts.key(Action::New),
        Some(Shortcut::command('n'))
    );
    assert!(w.app.dialog.kind == Popup::None);
    assert!(!w.app.dir.join("shortcuts.json").exists());
    w.shortcut(Shortcut::command('j'));
    w.ready();
    assert_eq!(
        w.app.shortcuts.key(Action::New),
        Some(Shortcut::command('j'))
    );
    assert!(!w.app.ws.root.join("shortcuts.json").exists());
    let next = Desk::load(w.app.ws.clone(), w.app.dir.clone());
    assert_eq!(
        next.shortcuts.key(Action::New),
        Some(Shortcut::command('j'))
    );
    w.click_label("完成");
    w.ready();
    w.shortcut(Shortcut::command('n'));
    w.ready();
    assert_eq!(w.app.pages.len(), 1);
    w.shortcut(Shortcut::command('j'));
    w.ready();
    assert_eq!(w.app.pages.len(), 2);
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("快捷键");
    w.ready();
    w.click_label("清除快捷键 · 新请求");
    w.ready();
    assert_eq!(w.app.shortcuts.key(Action::New), None);
    assert_eq!(
        shortcuts::Shortcuts::load(&w.app.dir).key(Action::New),
        None
    );
    w.click_label("恢复快捷键 · 新请求");
    w.ready();
    assert_eq!(
        w.app.shortcuts.key(Action::New),
        Some(Shortcut::command('n'))
    );
    w.click_label(record);
    w.ready();
    w.shortcut(Shortcut::command('v'));
    w.ready();
    w.key(Key::Escape);
    w.ready();
    assert_eq!(
        w.app.shortcuts.key(Action::New),
        Some(Shortcut::command('n'))
    );
    w.click_label("设置快捷键 · 发送请求");
    w.ready();
    w.shortcut(Shortcut::new(Key::F5));
    w.ready();
    assert!(!w.app.current().sent);
    assert_eq!(
        w.app.shortcuts.key(Action::Send),
        Some(Shortcut::new(Key::F5))
    );
    assert_eq!(
        w.app.shortcuts.key(Action::Commit),
        Some(Shortcut::command(Key::Enter))
    );
    w.click_label("恢复所有快捷键");
    w.ready();
    assert_eq!(
        w.app.shortcuts.key(Action::Send),
        Some(Shortcut::command(Key::Enter))
    );
    assert_eq!(read_text(&w.app.dir.join("shortcuts.json")).unwrap(), "{}");
    assert!(w.app.preferences == prefs);
}

#[test]
fn shortcuts_bind_command_in_compact_window() {
    let mut w = Window::new(730., 540., 1., true);
    w.ready();
    w.click_label("应用设置");
    w.ready();
    w.click_label("English");
    w.ready();
    w.click_label("Keyboard shortcuts");
    w.ready();
    w.shot("shortcuts-compact");
    w.click_label("Search actions or shortcuts");
    w.ctx.input.text = "后置操作".into();
    w.tick(20);
    w.ready();
    w.click_label("Set shortcut · Scripts · Post-response");
    w.ready();
    w.shortcut(Shortcut::command('l').shift());
    w.ready();
    w.shot("shortcuts-filter");
    w.click_label("Done");
    w.ready();
    w.shortcut(Shortcut::command('l').shift());
    w.ready();
    assert_eq!(w.app.current().panel, 10);
    w.shortcut(Shortcut::command('p').shift());
    w.ready();
    w.ctx.input.text = "scripts".into();
    w.tick(20);
    w.ready();
    w.shot("shortcuts-palette");
}
#[test]
fn shortcuts_settings_hotkey_and_invalid_file() {
    use commands::Action;
    let mut w = Window::desktop();
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("快捷键");
    w.ready();
    w.click_label("搜索操作或快捷键");
    w.ctx.input.text = "Mod+,".into();
    w.tick(20);
    w.ready();
    w.click_label("设置快捷键 · 应用设置");
    w.ready();
    let new = Shortcut::command(',').shift();
    w.shortcut(new);
    w.ready();
    w.click_label("完成");
    w.ready();
    w.shortcut(Shortcut::command(','));
    w.ready();
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("快捷键"))
    );
    w.shortcut(new);
    w.ready();
    w.click_label("快捷键");
    w.ready();
    assert_eq!(w.app.shortcuts.key(Action::Settings), Some(new));
    let file = w.app.dir.join("shortcuts.json");
    for invalid in [
        r#"{"new":"mod-s","save":"mod-s"}"#,
        r#"{"send":"a"}"#,
        "invalid",
    ] {
        std::fs::write(&file, invalid).unwrap();
        let keys = shortcuts::Shortcuts::load(&w.app.dir);
        assert_eq!(keys.key(Action::Settings), Some(Shortcut::command(',')));
        assert_eq!(keys.key(Action::New), Some(Shortcut::command('n')));
        assert_eq!(keys.key(Action::Send), Some(Shortcut::command(Key::Enter)));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), invalid);
    }
}
#[test]
#[ignore = "手动测量三千条接口的 CPUI 离屏帧耗时"]
fn m35_sidebar() {
    let mut w = Window::desktop();
    let mut m = w.app.ws.manifest.clone();
    m.services.clear();
    for i in 0..10 {
        let mut c = Collection::new(&format!("集合 {i}"));
        c.id = format!("col_{i}");
        m.services.push(c);
    }
    w.app.ws.update(m).unwrap();
    for i in 0..3000 {
        let mut d = Item::new(&format!("查询书单 {i}"), "GET", &format!("/v1/shelves/{i}"));
        d.id = format!("api_{i}");
        d.service = format!("col_{}", i % 10);
        d.folder = format!("目录 {}", i / 100);
        w.app.ws.items.push(d);
    }
    w.app.scan_pending = false;
    w.app.scan = None;
    w.app.watcher = Some(None);
    for mode in ["tree", "toggle", "search", "typing"] {
        let tree = matches!(mode, "tree" | "toggle");
        w.app.query = if tree { "" } else { "/v1/shelves/29" }.into();
        w.ready();
        let mut samples = Vec::new();
        for i in 0..120 {
            if mode == "typing" {
                w.app.query = format!("/v1/shelves/{}", 28 + i % 2);
            }
            let start = Instant::now();
            if mode == "toggle" {
                if i % 2 == 0 {
                    w.app.collapse_all()
                } else {
                    w.app.collapsed.clear()
                }
            }
            w.tick(16);
            samples.push(start.elapsed().as_nanos());
        }
        assert_eq!(w.app.ws.items.len(), 3000);
        assert_eq!(w.app.query.is_empty(), tree);
        samples.sort_unstable();
        println!(
            "m35_sidebar {mode} p50={}ns p95={}ns",
            samples[59], samples[113]
        );
    }
}
#[test]
fn sidebar_save_case_and_natural_order() {
    let mut w = Window::desktop();
    let mut op = Item::new("1 初始化运行参数", "GET", "/init");
    op.service = w.app.ws.manifest.services[0].id.clone();
    op.folder = "01-Auto".into();
    w.app.ws.save(&op).unwrap();
    for (name, method) in [
        ("10 轮询回调投递", "GET"),
        ("2 查已有工作流", "GET"),
        ("11 验签", "GET"),
        ("3 创建工作流（已存在则跳过）", "POST"),
    ] {
        let mut other = Item::new(name, method, "/workflow");
        other.service = op.service.clone();
        other.folder = op.folder.clone();
        w.app.ws.save(&other).unwrap();
    }
    for name in ["用例 10", "用例 2", "用例 1"] {
        let mut case = op.as_case(true);
        case.name = name.into();
        w.app.ws.save(&case).unwrap();
    }
    w.app.open(op.clone(), false);
    sidebar::collapse_cases(&w.app.ws, 0, &mut w.app.collapsed);
    w.ready();
    assert_eq!(w.app.sidebar.matches, [0, 2, 4, 1, 3]);
    w.click_label("更多");
    w.ready();
    w.click_label("另存为用例");
    w.ready();
    assert_eq!(w.app.dialog.name, "用例 3");
    assert!(!w.app.dialog.bound);
    w.center("用例名称");
    w.shot("case-save");
    w.ctx.input.text = "缺少必要参数".into();
    w.ready();
    assert_eq!(w.app.dialog.name, "缺少必要参数");
    w.click_label("关联接口");
    w.ready();
    assert!(w.app.dialog.bound);
    w.app
        .collapsed
        .insert(format!("{}/{}", op.service, op.folder));
    w.app.query = "查已有工作流".into();
    w.click_label("确认保存");
    w.ready();
    let saved = &w.app.current().item;
    assert_eq!(saved.operation_ref, op.id);
    assert_eq!(saved.folder, op.folder);
    assert_eq!(saved.service, op.service);
    assert!(!saved.snapshot);
    assert!(w.app.query.is_empty());
    assert_eq!(w.app.sidebar.matches, [0, 7, 6, 5, 8, 2, 4, 1, 3]);
    w.shot("case-tree");
    w.app.query = "缺少必要参数".into();
    w.ready();
    assert_eq!(w.app.sidebar.matches, [8]);
    assert_eq!(w.app.sidebar.rows[0].parent, Some(0));
    w.click_label("更多");
    w.ready();
    w.click_label("另存为用例");
    w.ready();
    w.key(Key::Enter);
    w.ready();
    let copy = &w.app.current().item;
    assert_eq!(copy.operation_ref, op.id);
    assert_eq!(copy.name, "用例 3");
    assert!(copy.snapshot);
    assert!(w.app.sidebar.matches.contains(&9));
}

#[test]
fn sidebar_tracks_edits_filters_and_external_reloads() {
    let mut w = Window::desktop();
    let app = &mut w.app;
    let collection = app.ws.manifest.services[0].id.clone();
    let mut a = Item::new("B", "GET", "/demo/one");
    a.service = collection.clone();
    a.folder = "书单".into();
    let mut b = Item::new("A", "POST", "/demo/two");
    b.service = collection.clone();
    b.folder = a.folder.clone();
    app.ws.save(&a).unwrap();
    app.ws.save(&b).unwrap();
    fn check(app: &mut Desk, view: usize, query: &str, expected: &[&String]) {
        app.sidebar
            .update(&app.ws, &app.state, view, query, &app.collapsed);
        let ids = app
            .sidebar
            .matches
            .iter()
            .map(|&i| &app.ws.items[i].id)
            .collect::<Vec<_>>();
        assert_eq!(ids, expected, "视图 {view} 搜索 {query}");
    }
    check(app, 0, "", &[&b.id, &a.id]);
    app.collapsed.insert(format!("{collection}/书单"));
    check(app, 0, "", &[]);
    check(app, 0, "https://example.org/demo/one?q=1", &[&a.id]);
    check(app, 0, "书单 post", &[&b.id]);
    check(app, 1, "", &[]);
    app.state.stars.insert(a.id.clone());
    check(app, 1, "", &[&a.id]);
    app.state.recent = vec![a.id.clone(), b.id.clone()];
    check(app, 2, "", &[&a.id, &b.id]);
    app.state.recent.reverse();
    check(app, 2, "", &[&b.id, &a.id]);
    check(app, 0, "改名", &[]);
    b.name = "改名".into();
    app.ws.save(&b).unwrap();
    check(app, 0, "改名", &[&b.id]);
    let mut other = Workspace::open(&app.ws.root).unwrap();
    b.deleted = true;
    other.save(&b).unwrap();
    app.ws = Workspace::open(&app.ws.root).unwrap();
    check(app, 0, "改名", &[]);
    check(app, 4, "改名", &[&b.id]);
    app.collapsed.clear();
    check(app, 0, "", &[&a.id]);
}

#[test]
fn json_comments_format_restore_and_send() {
    use std::io::{BufRead, BufReader, Read, Write};
    let mut w = Window::desktop();
    w.app.side = false;
    w.app.preferences.vertical = true;
    let raw = r#"{"size":15,"end_date":"2026-12-31",// 结束日期
"status":2,
  /* 暂停过滤
     "other": {{missing}} */
"url":"https://example.org/x//y"}"#;
    w.app
        .paste_curl(&format!("curl 'http://localhost/shelves' --json '{raw}'"))
        .unwrap();
    w.ready();
    w.click_label("请求正文");
    w.ready();
    w.click_label("格式化");
    w.ready();
    let body = w.app.current().item.request.body.clone();
    assert!(
        body.contains(r#""end_date": "2026-12-31", // 结束日期"#),
        "{body}"
    );
    let marks: Vec<_> = editor::json_highlights(&body, theme(false), &mut false).collect();
    assert!(marks.iter().any(|(r, _)| &body[r.clone()] == "// 结束日期"));
    w.shot("json-comments");
    w.app.persist();
    let dir = w.app.dir.clone();
    w.app = Desk::load(Workspace::open_indexed(&w.app.ws.root, &dir).unwrap(), dir);
    assert_eq!(w.app.current().item.request.body, body);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    w.app.page().item.request.path = format!("http://{}/shelves", listener.local_addr().unwrap());
    w.app
        .save(&Form {
            kind: Popup::Save,
            col: w.app.current().item.service.clone(),
            name: "查询书单".into(),
            ..Default::default()
        })
        .unwrap();
    let saved = Workspace::open(&w.app.ws.root).unwrap();
    assert_eq!(saved.items[0].request.body, body);
    let plan = w.app.plan().unwrap();
    assert!(!plan.preview().contains("结束日期"));
    assert!(!plan.curl(true).unwrap().contains("暂停过滤"));
    w.ready();
    w.click_label("发送");
    let until = Instant::now() + Duration::from_secs(5);
    let mut stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(Instant::now() < until, "{}", w.app.current().error);
        w.tick(16);
        std::thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut headers).unwrap() > 0);
    }
    let len = headers
        .to_ascii_lowercase()
        .lines()
        .find_map(|s| {
            s.strip_prefix("content-length:")?
                .trim()
                .parse::<usize>()
                .ok()
        })
        .unwrap();
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).unwrap();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    assert_eq!(bytes, plan.http.body.as_bytes());
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({"size":15,"end_date":"2026-12-31","status":2,"url":"https://example.org/x//y"})
    );
    assert_eq!(w.app.current().item.request.body, body);
}

#[test]
fn collection_docs_menu_exports_the_clicked_collection() {
    let mut w = Window::desktop();
    let before = w.app.preferences;
    let mut manifest = w.app.ws.manifest.clone();
    let collection = Collection::new("Shelves");
    let mut item = Item::new("List shelves", "GET", "/shelves");
    item.service = collection.id.clone();
    item.folder = "Public".into();
    let mut other = Item::new("List users", "GET", "/users");
    other.service = manifest.services[0].id.clone();
    manifest.services.push(collection);
    w.app.ws.update(manifest).unwrap();
    w.app.ws.save(&item).unwrap();
    w.app.ws.save(&other).unwrap();
    w.ready();
    w.click_label("更多 · Shelves");
    w.ready();
    w.click_label("导出接口文档");
    w.ready();
    w.center("生成本机预览");
    w.center("导出站点");
    w.center("导出 HTML");
    w.click_label("返回工作区");
    w.ready();

    crate::language::Language::English.activate();
    w.ready();
    let row = w
        .ctx
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| n.value() == Some("Shelves"))
        .and_then(|(_, n)| n.bounds())
        .unwrap();
    w.ctx.input.pointer = Some((row.x0 as f32 + 8., row.y0 as f32 + 8.));
    w.tick(16);
    w.ctx.input.secondary = true;
    w.ready();
    w.shot("collection-docs-menu");
    w.click_label("Export API docs");
    w.ready();
    w.shot("collection-docs");
    w.center("Start local preview");
    w.center("Export site");
    w.click_label("Export HTML");
    let (dialog, _) = w.file_dialog.take().unwrap();
    let path = w.app.dir.join("shelves.html");
    w.ctx.input.file_dialog = Some((dialog, vec![path.clone()]));
    w.ready();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() && Instant::now() < deadline {
        w.tick(16);
    }
    let html = std::fs::read_to_string(path).unwrap();
    assert!(html.contains("/shelves") && html.contains("Public") && !html.contains("/users"));
    assert!(html.contains("Request parameters") && !html.contains("请求参数"));
    assert!(html.contains("Local workspace") && !html.contains("本地工作区"));
    w.ready();
    w.click_label("Back to workspace");
    w.ready();
    assert!(w.app.preferences == before);
    assert!(w.app.testing.is_none());
}

#[test]
fn builtin_document_actions() {
    let mut w = Window::desktop();
    w.click_label("接口文档");
    w.ready();
    assert!(w.app.library.open);
    w.click_label("预览与导出");
    w.ready();
    w.shot("docs-publish");
    w.click_label("全部集合");
    w.ready();
    assert!(w.app.documentation.open);
    assert!(w.center("导出站点").1 < w.center("导出 HTML").1);
    w.shot("project-docs");
    w.click_label("生成本机预览");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !w
        .ctx
        .accessibility()
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some("复制预览地址"))
    {
        assert!(Instant::now() < deadline);
        w.tick(20);
    }
    w.ready();
    w.shot("project-docs-preview");
    w.click_label("复制预览地址");
    assert!(
        w.clipboard
            .as_deref()
            .unwrap()
            .starts_with("http://127.0.0.1:")
    );
    w.click_label("停止服务并释放缓存");
    w.ready();
    assert!(!w.app.extensions.active());
    w.ctx = cpui::Context::new(theme(true));
    w.ctx
        .set_title_bar_insets(TitleBarInsets::new(78., 0., 28.));
    w.ctx.set_window_focused(true);
    w.target = Offscreen::new(730., 540., 1.).unwrap();
    crate::language::Language::English.activate();
    w.ready();
    w.shot("project-docs-compact");
    assert!(w.center("Export HTML").1 < 540.);
    w.click_label("Export site");
    assert!(w.file_dialog.is_some());
}

#[test]
fn extensions_can_be_managed_and_reopened() {
    let mut w = Window::desktop();
    let original = w.app.preferences;
    w.click_label("应用设置");
    w.ready();
    w.click_label("扩展");
    w.ready();
    w.shot("extensions");
    for name in ["Postman 导入", "Apifox 导入", "OAuth 2.0", "Cookie", "变量来源追踪"] {
        assert!(!extensions::matches_setting(name));
    }
    assert!(!extensions::matches_setting("本地 Mock"));
    assert!(!extensions::matches_setting("性能压测"));
    w.click_label("启用抓包");
    w.ready();
    assert!(w.app.preferences == Preferences::load(&w.app.dir));
    w.click_label("恢复扩展默认值");
    w.ready();
    assert!(w.app.testing.is_none());
    assert!(original == Preferences::load(&w.app.dir));
}

#[test]
fn request_session_controls_are_local() {
    let mut w = Window::desktop();
    w.click_label("Cookie");
    w.ready();
    assert!(w.app.sessions.enabled("", true));
    w.shot("cookie-tab");
    w.click_label("Cookie 管理");
    w.ready();
    assert!(w.app.sessions.enabled("dev", true));
    w.shot("cookie-session");
    w.click_label("完成");
    w.ready();
    w.click_label("认证");
    w.ready();
    w.shot("oauth-tab");
    w.click_label("OAuth 2.0");
    w.ready();
    w.shot("oauth-session");
    for (name, value) in [
        ("API 来源", "https://example.org"),
        ("Token URL", "https://example.org/token"),
        ("Client ID", "demo"),
        ("Client Secret", "local-example"),
    ] {
        w.click_label(name);
        w.ctx.input.text = value.into();
        w.ready();
    }
    w.click_label("启用自动认证");
    w.ready();
    assert!(w.app.sessions.enabled("", false));
    assert!(!w.app.sessions.enabled("dev", false));
    w.click_label("停用并清除令牌");
    w.ready();
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.tool.is_none());
    assert!(!w.app.sessions.enabled("", false));
    assert!(w.app.sessions.enabled("", true));
    w.app.page().panel = 4;
    w.ready();
    w.click_label("Cookie 管理");
    w.ready();
    w.click_label("自动保存并回传同源 Cookie");
    w.ready();
    assert!(!w.app.sessions.enabled("", true));
    assert!(!w.app.current().dirty);
}

#[test]
fn cookie_manager_replays_and_clears_same_origin() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };
    let mut w = Window::desktop();
    w.click_label("Cookie");
    w.ready();

    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    w.app.page().item.request.path = format!("http://{}/api", server.local_addr().unwrap());
    w.app
        .ws
        .manifest
        .environments
        .insert("other".into(), Default::default());
    let send = |desk: &mut Desk, env: &str, expected: Option<&str>, value: Option<&str>| {
        let server = server.try_clone().unwrap();
        let set = value.map_or_else(String::new, |v| {
            format!("Set-Cookie: sid={v}; Path=/; HttpOnly\r\n")
        });
        let task = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let cookies: Vec<_> = BufReader::new(&stream)
                .lines()
                .map(|line| line.unwrap().to_ascii_lowercase())
                .take_while(|line| !line.is_empty())
                .filter(|line| line.starts_with("cookie:"))
                .collect();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\n{set}Content-Length: 2\r\nConnection: close\r\n\r\nok"
            )
            .unwrap();
            cookies
        });
        let mut plan = desk.plan().unwrap();
        desk.sessions.attach(env, &mut plan, None).unwrap();
        let (_cancel, token) = wingapi_app::cancellation();
        assert_eq!(
            execute(plan, token, false, None, |_| {}).unwrap().body,
            "ok"
        );
        let cookies = task.join().unwrap();
        match expected {
            Some(v) => assert_eq!(cookies, [format!("cookie: sid={v}")]),
            None => assert!(cookies.is_empty()),
        }
    };
    send(&mut w.app, "", None, Some("local-session"));
    send(&mut w.app, "other", None, Some("other-session"));
    send(&mut w.app, "", Some("local-session"), None);
    w.app
        .page()
        .item
        .request
        .cookies
        .push(Field::new("sid", "manual"));
    send(&mut w.app, "", Some("manual"), None);
    w.app.page().item.request.cookies.clear();
    w.click_label("Cookie 管理");
    w.ready();
    w.shot("cookie-saved");
    assert!(
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some("sid"))
    );
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.value().is_some_and(|s| s.contains("local-session")))
    );
    w.app.persist();
    let saved = read_text(&w.app.session_path).unwrap();
    assert!(!saved.contains("local-session") && !saved.contains("other-session"));
    let mut reopened = Desk::load(w.app.ws.clone(), w.app.dir.clone());
    reopened.page().item.request.path = w.app.current().item.request.path.clone();
    send(&mut reopened, "", None, None);

    w.click_label("完成");
    w.ready();
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("Cookie");
    w.ready();
    w.shot("cookie-settings");
    w.click_label("清空 Cookie");
    w.ready();
    assert!(w.app.sessions.enabled("", true));
    send(&mut w.app, "", None, Some("new-session"));
    send(&mut w.app, "other", Some("other-session"), None);
    w.click_label("自动保存并回传同源 Cookie");
    w.ready();
    send(&mut w.app, "", None, Some("ignored"));
    w.click_label("自动保存并回传同源 Cookie");
    w.ready();
    send(&mut w.app, "", None, None);
    w.app.reload().unwrap();
    assert!(!w.app.ws.manifest.environments.contains_key("other"));
    w.app
        .ws
        .manifest
        .environments
        .insert("other".into(), Default::default());
    send(&mut w.app, "other", None, None);
}

#[test]
fn cookie_settings_persist_by_project_and_environment() {
    let mut w = Window::desktop();
    w.app.ws.manifest.name = "Example API".into();
    w.click_label("Cookie");
    w.ready();
    for env in ["dev", "test"] {
        w.app
            .ws
            .manifest
            .environments
            .insert(env.into(), Default::default());
    }
    w.app.ctx.environment = "dev".into();
    crate::language::Language::English.activate();
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("Cookies");
    w.ready();
    w.shot("cookie-settings-en");
    w.click_label("Save and reuse same-origin cookies");
    w.ready();
    assert!(!w.app.sessions.enabled("dev", true));
    assert!(w.app.sessions.enabled("test", true));
    assert!(w.app.sessions.enabled("", true));
    w.click_label("Cookie environment");
    w.ready();
    w.click_label("test");
    w.ready();
    w.click_label("Save and reuse same-origin cookies");
    w.ready();
    assert_eq!(w.app.ctx.environment, "dev");
    assert!(!w.app.sessions.enabled("test", true));
    w.click_label("Done");
    w.ready();
    w.click_label("Manage cookies");
    w.ready();
    w.click_label("Save and reuse same-origin cookies");
    w.ready();
    let reopened = Desk::load(w.app.ws.clone(), w.app.dir.clone());
    assert!(reopened.sessions.enabled("dev", true));
    assert!(!reopened.sessions.enabled("test", true));
    assert!(reopened.sessions.enabled("", true));

    let mut other = w.app.ws.clone();
    other.root = w.app.dir.join("copy");
    let separate = Desk::load(other, w.app.dir.clone());
    assert!(separate.sessions.enabled("test", true));
}

#[test]
fn title_bar_keeps_window_controls_clear() {
    for width in [730., 1190.] {
        let mut w = Window::new(width, 600., 1., false);
        w.ctx.set_title_bar_insets(TitleBarInsets::new(0., 142., 32.));
        w.ready();
        let (x, y) = w.center("应用设置");
        assert!(x + 14. <= width - 142. || y >= 46., "{width}: {x}, {y}");
        w.click_label("应用设置");
        w.ready();
        assert!(w.app.settings_panel.is_some());
    }
}

#[test]
fn built_in_protocols_are_lazy() {
    let mut w = Window::desktop();
    assert!(w.app.protocols.is_none());
    for name in ["WebSocket", "GraphQL", "gRPC"] {
        assert!(!extensions::matches_setting(name));
    }
    w.open_protocol("WebSocket");
    w.center("连接地址");
    w.shot("websocket");
    w.click_label("gRPC");
    w.ready();
    w.center("开始调用");
    w.shot("grpc");
    w.click_label("GraphQL");
    w.ready();
    w.center("GraphQL 地址");
    w.click_label("返回工作区");
    w.ready();
    assert!(w.app.protocols.is_none());
    w.open_protocol("gRPC");
    w.center("选择 .proto");
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.protocols.is_none());
}

impl Window {
    fn open_protocol(&mut self, name: &str) {
        self.click_label("新建或导入");
        self.ready();
        self.shot("new-protocol");
        self.click_label(name);
        self.ready();
        assert!(self.app.protocols.is_some());
    }

    fn hover_field(&mut self, label: &str, x: f32) {
        let tree = self.ctx.accessibility();
        let bounds = tree
            .nodes
            .iter()
            .rev()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap_or_else(|| panic!("找不到输入框 {label}"))
            .1
            .bounds()
            .unwrap();
        self.ctx.input.pointer = Some((bounds.x0 as f32 + x, bounds.y0 as f32 + 10.));
        self.ready();
        self.tick(250);
        self.ready();
    }
}

#[test]
fn copy_curl_with_response_script() {
    let mut w = Window::desktop();
    crate::language::Language::English.activate();
    let col = &mut w.app.ws.manifest.services[0];
    col.variables
        .insert("orbitBaseUrl".into(), "https://sandbox.example.org".into());
    let mut item = Item::new("List books", "GET", "{{orbitBaseUrl}}/books");
    item.service = col.id.clone();
    item.request.query.push(Field::new("limit", "1"));
    item.request
        .headers
        .push(Field::new("x-api-key", "{{orbitApiKey}}"));
    w.app
        .ctx
        .personal
        .insert("orbitApiKey".into(), "sample-only".into());
    w.app.open(item, false);
    w.ready();
    w.click_label("Copy full cURL with credentials");
    let full = w.clipboard.take().unwrap();
    assert!(full.contains("https://sandbox.example.org/books?limit=1"));
    assert!(full.contains("x-api-key: sample-only"));

    w.app.page().item.hooks.after.push(Step {
        kind: "script".into(),
        value: "throw new Error('unexpected run')".into(),
        ..Default::default()
    });
    w.ready();
    w.click_label("Copy full cURL with credentials");
    assert_eq!(w.clipboard.take(), Some(full), "{}", w.app.message);
    w.click_label("More");
    w.ready();
    w.click_label("Copy redacted cURL");
    let redacted = w.clipboard.take().unwrap();
    assert!(redacted.contains("x-api-key: {{orbitApiKey}}") && !redacted.contains("sample-only"));
    assert!(w.app.preparing.is_none() && !w.app.current().sent);
}

#[test]
fn copy_curl_with_ssl_uses_file_paths_only() {
    let mut w = Window::desktop();
    crate::language::Language::English.activate();
    let request = &mut w.app.page().item.request;
    request.path = "https://{{host}}/sessions".into();
    request.follow = true;
    request.headers.push(Field::new("x-api-key", "sample-only"));
    w.app.ctx.personal.insert("host".into(), "api.example.org:8443".into());
    w.ready();
    w.click_label("More");
    w.ready();
    w.click_label("Copy full cURL with SSL");
    w.ready();
    w.shot("copy-ssl-curl-empty");
    assert!(w.app.ssl_curl.is_some(), "{}", w.app.message);
    let files = certs::test_identity(&w.app.dir);
    for (label, path) in [
        ("Select CA certificate", files.cert.clone()),
        ("Select Client certificate", files.cert),
        ("Select Client key", files.key),
    ] {
        w.click_label(label);
        let (id, _) = w.file_dialog.take().unwrap();
        w.ctx.input.file_dialog = Some((id, vec![path.unwrap()]));
        w.ready();
    }
    w.shot("copy-ssl-curl");
    w.click_label("Copy cURL");
    w.ready();
    let ssl = w.clipboard.take().unwrap();
    for arg in ["https://api.example.org:8443/sessions", "--cacert ", "--cert ", "--key ", "x-api-key: sample-only", "client.key"] {
        assert!(ssl.contains(arg), "{arg}");
    }
    assert!(!ssl.contains("PRIVATE KEY") && !ssl.contains(" -L"));
    w.click_label("Copy full cURL with credentials");
    let full = w.clipboard.take().unwrap();
    assert!(full.contains(" -L") && full.contains("x-api-key: sample-only"));
    assert!(!full.contains("--cert") && !full.contains("client.key"));
    w.click_label("More");
    w.ready();
    w.click_label("Copy full cURL with SSL");
    w.ready();
    w.click_label("Cancel");
    w.ready();
    assert!(w.clipboard.is_none() && w.app.ssl_curl.is_none());
    w.app.page().item.request.path = "http://example.org/".into();
    w.ready();
    w.click_label("More");
    w.ready();
    w.click_label("Copy full cURL with SSL");
    w.ready();
    assert!(w.clipboard.is_none() && w.app.ssl_curl.is_none());
    assert!(w.app.message.contains("HTTPS"));
}

#[test]
fn copy_curl_skips_inherited_steps_and_reports_errors() {
    let mut w = Window::desktop();
    w.app.ws.manifest.hooks.before.push(Step {
        kind: "header".into(),
        name: "X-Generated".into(),
        value: "from-step".into(),
        ..Default::default()
    });
    w.app.page().item.request.path = "https://example.org/sessions".into();
    w.ready();
    w.click_label("复制完整 cURL（含凭据）");
    w.ready();
    let copied = w.clipboard.clone().unwrap();
    assert!(!copied.contains("X-Generated"));
    assert!(w.ctx.accessibility().nodes.iter().any(|(_, node)| {
        node.description()
            .is_some_and(|d| d.contains("未运行前置操作"))
    }));

    w.app.page().item.request.path = "{{missing}}/sessions".into();
    w.click_label("复制完整 cURL（含凭据）");
    w.ready();
    assert_eq!(w.clipboard, Some(copied));
    assert!(w.ctx.accessibility().nodes.iter().any(|(_, node)| {
        node.label() == Some("复制 cURL 失败") && node.description() == Some("缺少变量 missing")
    }));
    assert!(w.app.preparing.is_none() && !w.app.current().sent);
}

#[test]
fn variable_in_collection_without_environment() {
    let mut w = Window::desktop();
    crate::language::Language::English.activate();
    let col = &mut w.app.ws.manifest.services[0];
    col.name = "Orbit Books".into();
    col.variables
        .insert("orbitBaseUrl".into(), "https://sandbox.example.org".into());
    let id = col.id.clone();
    let p = w.app.page();
    p.item.service = id;
    p.item.request.path = "{{orbitBaseUrl}}/books".into();
    p.item.request.query.push(Field::new("limit", "1"));
    w.ready();
    w.hover_field("Request URL", 48.);
    w.shot("trace-collection");
    w.click_label("Copy variable value");
    assert_eq!(w.clipboard.as_deref(), Some("https://sandbox.example.org"));
    w.click_label("Edit variable");
    w.ready();
    assert!(w.app.dialog.kind == Popup::EditCollection);
    w.shot("collection-variables");
    assert!(
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some("orbitBaseUrl"))
    );
}

#[test]
fn graphql_variable_cards_only_on_templates() {
    let mut w = Window::desktop();
    w.app
        .ctx
        .personal
        .insert("host".into(), "graphql.example.org".into());
    w.open_protocol("GraphQL");
    w.ready();
    w.click_label("GraphQL 地址");
    w.ctx.input.text = "https://{{hos".into();
    w.tick(16);
    w.key(Key::Enter);
    w.ctx.input.text = "/graphql".into();
    w.ready();
    // 字体宽度随平台变化，在模板文字范围内寻找实际悬停位置。
    let hover_template = |w: &mut Window, label: &str| {
        for x in [88., 76., 100., 64.] {
            w.hover_field(label, x);
            if w.ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some("复制变量值")) {
                return;
            }
        }
        panic!("未显示变量卡片 · {label}");
    };
    hover_template(&mut w, "GraphQL 地址");
    w.click_label("复制变量值");
    assert_eq!(w.clipboard.take().as_deref(), Some("graphql.example.org"));
    w.click_label("Variables JSON");
    w.ctx.input.text = r#"{"id":"{{host}}"}"#.into();
    w.ready();
    w.hover_field("Variables JSON", 87.);
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("复制变量值"))
    );
    w.click_label("请求头");
    w.ready();
    w.click_label("请求头 JSON");
    w.ctx.input.text = r#"{"id":"{{host}}"}"#.into();
    w.ready();
    hover_template(&mut w, "请求头 JSON");
    w.click_label("复制变量值");
    assert_eq!(w.clipboard.as_deref(), Some("graphql.example.org"));
}

#[test]
fn variable_cards_across_request_inputs() {
    let mut w = Window::new(1190., 762., 1., true);
    w.app
        .ctx
        .local
        .values
        .entry(String::new())
        .or_default()
        .insert("token".into(), "value-123".into());
    w.app.ctx.personal.insert("empty".into(), String::new());
    let p = w.app.page();
    let h = &mut p.item.request;
    h.path = "{{token}}/{{empty}}/{{$guid}}/{{missing}}".into();
    h.headers
        .push(Field::new("Authorization", "Bearer {{token}}"));
    h.query.push(Field::new("{{token}}", "{{token}}"));
    h.cookies.push(Field::new("key", "{{token}}"));
    h.parts.push(Field::new("key", "{{token}}"));
    h.params.insert("id".into(), "{{token}}".into());
    h.auth.kind = "bearer".into();
    h.auth.value = "{{token}}".into();
    p.paths_open = true;
    p.item.hooks.before.push(Step {
        value: "{{token}}".into(),
        ..Default::default()
    });
    p.step_open[0] = Some(0);
    for (panel, label, x, mode) in [
        (0, "路径参数值", 22., ""),
        (0, "参数名 1", 18., ""),
        (0, "参数值 1", 18., ""),
        (1, "参数值 1", 70., ""),
        (4, "参数值 1", 18., ""),
        (3, "认证值", 24., ""),
        (2, "参数值 1", 18., "multipart"),
        (2, "请求正文", 26., "raw"),
        (2, "请求正文", 91., "json"),
        (9, "变量值", 24., ""),
    ] {
        w.ctx.input.pointer = None;
        let p = w.app.page();
        p.panel = panel;
        p.item.request.mode = mode.into();
        p.item.request.body = match mode {
            "json" => r#"{"user":"{{token}}","id":{{$timestamp}}}"#,
            "raw" => "{{token}}",
            _ => "",
        }
        .into();
        w.ready();
        w.hover_field(label, x);
        if mode == "json" {
            w.shot("trace-json");
        }
        assert!(
            w.ctx
                .accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.value() == Some("value-123") || n.label() == Some("value-123")),
            "{panel} {mode} {label}"
        );
    }
    assert!(!w.app.current().dirty);
    w.click_label("编辑变量");
    w.ready();
    assert!(w.app.dialog.kind == Popup::Settings);
}

#[test]
fn variable_after_horizontal_scroll_copies_full_nested_value() {
    let mut w = Window::desktop();
    let request = format!("https://example.org/{}/{{{{auth}}}}", "prefix".repeat(24));
    let value = "long-value".repeat(40);
    w.app.ctx.personal.insert("token".into(), value.clone());
    w.app
        .ctx
        .personal
        .insert("auth".into(), "Bearer {{token}}".into());
    w.app.page().item.request.path = request.clone();
    w.shortcut(Shortcut::command('l'));
    w.key(Key::End);
    w.ready();
    let tree = w.ctx.accessibility();
    let bounds = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("请求地址"))
        .unwrap()
        .1
        .bounds()
        .unwrap();
    w.ctx.input.pointer = Some((bounds.x1 as f32 - 28., (bounds.y0 + bounds.y1) as f32 / 2.));
    w.ready();
    w.tick(250);
    w.ready();
    w.shot("trace-scrolled");
    w.click_label("复制变量值");
    assert_eq!(
        w.clipboard.take().unwrap_or_default(),
        format!("Bearer {value}")
    );
    assert_eq!(w.app.current().item.request.path, request);
}

#[test]
fn hover_describes_only_the_pointed_variable() {
    let mut w = Window::desktop();
    w.app.page().item.request.path = "{{token}}/{{missing}}".into();
    w.app
        .ctx
        .local
        .values
        .entry(String::new())
        .or_default()
        .insert("token".into(), "local-secret".into());
    w.app
        .ws
        .manifest
        .variables
        .insert("token".into(), "shared".into());
    w.ready();
    let bounds = w
        .ctx
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("请求地址"))
        .unwrap()
        .1
        .bounds()
        .unwrap();
    let tip = |w: &mut Window, offset: f32| {
        w.ctx.input.pointer = Some((
            bounds.x0 as f32 + offset,
            (bounds.y0 + bounds.y1) as f32 / 2.,
        ));
        w.ready();
        w.tick(800);
        w.ready();
    };
    let visible = |w: &Window, label: &str| {
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some(label) || node.value() == Some(label))
    };
    tip(&mut w, 24.);
    w.shot("trace");
    assert!(visible(&w, "local-secret"));
    assert!(visible(&w, "已被覆盖"));
    assert!(visible(&w, "编辑变量"));
    w.click_label("复制变量值");
    assert_eq!(w.clipboard.as_deref(), Some("local-secret"));
    tip(&mut w, 110.);
    assert!(visible(&w, "未定义"));
    assert!(!visible(&w, "local-secret"));
    w.click_label("新建变量");
    w.ready();
    assert!(visible(&w, "missing"));
    w.click_label("取消");
    w.ready();
    w.app.preferences.trace = false;
    tip(&mut w, 24.);
    assert!(!visible(&w, "local-secret"));
}

#[test]
fn settings_vertical_navigation_in_compact_window() {
    let mut w = Window::new(810., 530., 1., true);
    w.ready();
    w.shortcut(Shortcut::command(','));
    w.ready();
    let (x, y) = w.center("常规");
    let (sx, sy) = w.center("快捷键");
    let (ex, ey) = w.center("扩展");
    assert!((sx - x).abs() < 2. && (ex - x).abs() < 2. && y < sy && sy < ey);
    w.click_label("快捷键");
    w.ready();
    assert!(w.center("搜索操作或快捷键").0 > sx);
    w.click_label("扩展");
    w.ready();
    assert!(w.center("启用抓包").0 > ex);
    assert!(w.center("完成").1 < 530.);
    w.shot("settings-compact");
}
#[test]
fn collection_scripts_share_settings_and_keep_the_current_draft() {
    let mut w = Window::desktop();
    let draft = w.app.current().item.service.clone();
    let mut m = w.app.ws.manifest.clone();
    let mut target = Collection::new("书单服务");
    let id = target.id.clone();
    target.variables.insert("region".into(), "cn".into());
    target.postman = true;
    m.services.push(target);
    w.app.ws.update(m).unwrap();
    w.ready();
    w.click_label("全部折叠");
    w.ready();
    let row = w
        .ctx
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| n.value() == Some("书单服务"))
        .and_then(|(_, n)| n.bounds())
        .unwrap();
    w.click(row.x0 as f32 + 10., row.y0 as f32 + 8.);
    w.ready();
    assert!(w.app.dialog.kind == Popup::None);
    assert!(!w.app.collapsed.contains(&id));
    w.click(row.x0 as f32 + 10., row.y0 as f32 + 8.);
    w.ready();
    assert!(w.app.dialog.kind == Popup::None);
    assert!(w.app.collapsed.contains(&id));
    w.click_label("更多 · 书单服务");
    w.ready();
    w.click_label("集合设置");
    w.ready();
    assert!(w.app.dialog.kind == Popup::EditCollection);
    assert!(w.app.collapsed.contains(&id));
    w.click_label("脚本");
    w.ready();
    w.click_label("添加前置操作");
    w.ready();
    w.click_label("自定义脚本");
    w.ready();
    w.click_label("脚本内容");
    w.shortcut(Shortcut::command('a'));
    w.ctx.input.text = "pm.variables.set('binding', 'Art');".into();
    w.ready();
    w.shot("collection-scripts");
    w.click_label("后置操作");
    w.ready();
    w.click_label("添加后置操作");
    w.ready();
    w.click_label("断言");
    w.ready();
    w.click_label("启用步骤 1");
    w.click_label("高级 JSON");
    w.ready();
    w.click_label("表单");
    w.ready();
    w.click_label("应用");
    w.ready();
    assert!(w.app.dialog.kind == Popup::None, "{}", w.app.dialog.error);
    assert_eq!(w.app.current().item.service, draft);
    let disk = Workspace::open(&w.app.ws.root).unwrap();
    let c = disk.manifest.collection(&id).unwrap();
    assert!(c.postman);
    assert_eq!(c.variables["region"], "cn");
    assert_eq!(c.hooks.before[0].kind, "script");
    assert_eq!(
        c.hooks.before[0].value,
        "pm.variables.set('binding', 'Art');"
    );
    assert_eq!(c.hooks.after[0].kind, "assert");
    assert!(!c.hooks.after[0].enabled);
    w.click_label("更多 · 书单服务");
    w.ready();
    w.click_label("集合设置");
    w.ready();
    w.click_label("脚本");
    w.ready();
    w.click_label("启用步骤 1");
    w.click_label("取消");
    w.ready();
    assert_eq!(w.app.ws.manifest.collection(&id).unwrap().hooks, c.hooks);

    let mut item = Item::new("查询书单", "GET", "/shelves");
    item.service = id;
    w.app.open(item, false);
    w.ready();
    w.click_label("脚本");
    w.ready();
    w.click_label("已继承 1 项");
    w.ready();
    w.shot("collection-inherited");
    w.click_label("集合 · 书单服务 (1)");
    w.ready();
    assert!(w.app.shared.is_some());
    w.click_label("取消");
    w.ready();
    w.click_label("后置操作");
    w.ready();
    w.center("公共操作");
}

#[test]
fn folder_settings_inherit_without_copying_parent_steps() {
    let mut w = Window::desktop();
    let mut m = w.app.ws.manifest.clone();
    let c = &mut m.services[0];
    c.name = "书库服务".into();
    c.auth.kind = "bearer".into();
    c.auth.value = "{{token}}".into();
    c.variables.insert("binding".into(), "New".into());
    let step = |name: &str| Step {
        name: name.into(),
        value: "1".into(),
        ..Step::default()
    };
    c.hooks.before.push(step("collection"));
    let parent = c.folders.entry("馆藏".into()).or_default();
    parent.hooks.before.push(step("parent"));
    let mut item = Item::new("查书单", "GET", "https://example.org/{{binding}}");
    item.service = c.id.clone();
    item.folder = "馆藏/书单".into();
    w.app.ws.update(m).unwrap();
    w.app.ws.save(&item).unwrap();
    w.ready();
    let row = w
        .ctx
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| n.value() == Some("书单"))
        .and_then(|(_, n)| n.bounds())
        .unwrap();
    w.click(row.x0 as f32 + 8., row.y0 as f32 + 8.);
    w.ready();
    assert!(w.app.dialog.kind == Popup::None);
    assert!(w.app.sidebar.matches.is_empty());
    w.click(row.x0 as f32 + 8., row.y0 as f32 + 8.);
    w.ready();
    assert!(w.app.dialog.kind == Popup::None);
    assert_eq!(w.app.sidebar.matches.len(), 1);
    let open = |w: &mut Window| {
        w.click_label("更多 · 馆藏/书单");
        w.ready();
        w.click_label("目录设置");
        w.ready();
        assert!(w.app.dialog.kind == Popup::EditFolder);
        assert_eq!(w.app.dialog.folder, item.folder);
        assert!(w.app.collapsed.is_empty());
    };
    let path = w.app.ws.root.join("wingapi.yaml");
    let before = read_text(&path).unwrap();
    open(&mut w);
    w.click_label("变量名 1");
    w.ctx.input.text = "binding".into();
    w.ready();
    w.click_label("本地值 1");
    w.ctx.input.text = "New".into();
    w.ready();
    w.click_label("应用");
    w.ready();
    assert_eq!(read_text(&path).unwrap(), before);
    let value = variable_info(
        &w.app.ws.manifest,
        (&item.service, &item.folder),
        &w.app.ctx,
        "binding",
    );
    assert_eq!(value.value.unwrap().as_deref(), Some("New"));
    assert_eq!(value.sources[0], ("目录 馆藏/书单".into(), true));
    open(&mut w);
    w.click_label("本地值 1");
    w.shortcut(Shortcut::command('a'));
    w.key(Key::Backspace);
    w.ready();
    w.click_label("编辑 Git 值");
    w.ready();
    w.click_label("Git 值 1");
    w.ctx.input.text = "Art".into();
    w.ready();
    w.click_label("认证");
    w.ready();
    w.center("继承 Collection 或目录");
    w.click_label("脚本");
    w.ready();
    w.click_label("添加前置操作");
    w.ready();
    w.click_label("设置变量");
    w.ready();
    let inherited = w
        .ctx
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| n.value() == Some("已继承 2 项"))
        .and_then(|(_, n)| n.bounds())
        .unwrap();
    w.ctx.input.pointer = Some((inherited.x0 as f32 + 8., inherited.y0 as f32 + 8.));
    w.ready();
    w.tick(800);
    w.ready();
    w.shot("folder-scripts");
    w.click_label("后置操作");
    w.ready();
    w.click_label("添加后置操作");
    w.ready();
    w.click_label("自定义脚本");
    w.ready();
    w.click_label("应用");
    w.ready();
    assert!(w.app.dialog.kind == Popup::None, "{}", w.app.dialog.error);
    let disk = Workspace::open(&w.app.ws.root).unwrap();
    let c = &disk.manifest.services[0];
    let folder = &c.folders[&item.folder];
    assert_eq!(folder.hooks.before.len(), 1);
    assert_eq!(folder.hooks.after[0].kind, "script");
    assert_eq!(c.variables["binding"], "New");
    let hooks = wingapi_app::hooks::pipeline(&disk.manifest, &item);
    assert_eq!(
        hooks
            .before
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["collection", "parent", "timestamp"]
    );
    w.app.ctx.personal.insert("token".into(), "demo".into());
    let plan = prepare_run(&disk.manifest, &item, &w.app.ctx, true).unwrap();
    assert_eq!(plan.http.path, "https://example.org/Art");
    assert!(
        plan.http
            .headers
            .iter()
            .any(|h| h.name == "Authorization" && h.value == "Bearer demo")
    );
    open(&mut w);
    w.click_label("脚本");
    w.ready();
    w.click_label("启用步骤 1");
    w.click_label("取消");
    w.ready();
    assert_eq!(w.app.ws.manifest.services[0].folders[&item.folder], *folder);
    w.ctx.input.pointer = Some((row.x0 as f32 + 8., row.y0 as f32 + 8.));
    w.ready();
    w.ctx.input.secondary = true;
    w.ready();
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("导出接口文档"))
    );
    w.click_label("新建请求");
    w.ready();
    assert_eq!(w.app.current().item.service, item.service);
    assert_eq!(w.app.current().item.folder, item.folder);
    assert!(w.app.collapsed.is_empty());
}

#[test]
fn collections_toolbar_reveals_a_hidden_request() {
    let mut w = Window::desktop();
    let mut m = w.app.ws.manifest.clone();
    let other = m.services[0].id.clone();
    let target = Collection::new("定位目标");
    let key = target.id.clone();
    m.services.push(target);
    w.app.ws.update(m).unwrap();
    let mut last = Item::new("最后一个接口", "GET", "/last");
    last.service = key.clone();
    last.folder = "书库/查询".into();
    w.app.ws.save(&last).unwrap();
    for n in 0..200 {
        let mut d = Item::new(&format!("列表 {n:03}"), "GET", "/example");
        d.service = key.clone();
        w.app.ws.items.push(d);
    }
    w.app.open(last, false);
    w.ready();
    w.click_label("全部折叠");
    assert_eq!(w.app.sidebar.rows.len(), 2);
    w.click_label("全部展开");
    assert_eq!(w.app.sidebar.matches.len(), 201);
    w.click_label("全部折叠");
    w.app.collapsed.insert(format!("{key}/书库/查询"));
    w.app.query = "其他".into();
    w.app.view = 1;
    w.ready();
    w.click_label("定位当前接口");
    w.ready();
    assert_eq!(w.app.view, 0);
    assert!(w.app.query.is_empty());
    assert_eq!(w.app.collapsed, BTreeSet::from([other]));
    assert_eq!(w.app.sidebar.matches.len(), 201);
    w.shot("collection-toolbar");
    // 打开空白标签，再点击侧栏可见的最后一行，确认滚动后的命中位置。
    w.shortcut(Shortcut::command('n'));
    w.ready();
    w.click(100., 711.);
    assert_eq!(w.app.current().item.name, "最后一个接口");
}

#[test]
fn autosave_debounces_and_remembers_the_preference() {
    let mut w = Window::desktop();
    w.tick(2000);
    assert!(w.app.preferences.auto_save);
    assert_eq!(w.app.ws.manifest.services.len(), 1);
    assert!(w.app.ws.items.is_empty());
    w.click_label("请求地址");
    w.ctx.input.text = "https://example.org".into();
    w.tick(16);
    w.tick(600);
    w.ctx.input.text = "/items".into();
    w.tick(16);
    w.tick(500);
    assert!(w.app.ws.items.is_empty() && w.app.saving.is_none());
    w.tick(300);
    w.app.poll_save(true);
    assert!(!w.app.current().dirty, "{}", w.app.message);
    let id = w.app.current().item.id.clone();
    let disk = Workspace::open(&w.app.ws.root).unwrap();
    let doc = disk.read_item(&id).unwrap();
    assert_eq!(doc.request.path, "https://example.org/items");
    assert_eq!(
        doc.service,
        disk.manifest.collection(autosave::TEMP).unwrap().id
    );
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.shot("auto-save-preference");
    w.click_label("停止编辑后自动保存接口、用例和文档");
    w.ready();
    w.click_label("完成");
    w.ready();
    assert!(!Preferences::load(&w.app.dir).auto_save);
    w.app.page().item.request.path = "/manual".into();
    w.app.page().dirty = true;
    w.tick(5);
    w.tick(2000);
    assert!(w.app.current().dirty && w.app.saving.is_none());
    assert_eq!(
        Workspace::open(&w.app.ws.root)
            .unwrap()
            .read_item(&id)
            .unwrap(),
        doc
    );
}

#[test]
fn autosave_preserves_credentials_context_and_concurrent_edits() {
    let mut w = Window::desktop();
    w.app.paste_curl(SAMPLE).unwrap();
    w.tick(5);
    w.tick(760);
    let a = &mut w.app;
    let key = a.current().item.id.clone();
    assert!(a.saving.is_some(), "{}", a.message);
    a.page().item.request.path = "/later".into();
    a.page().schedule = Schedule::Due(w.time);
    a.poll_save(true);
    assert!(a.current().dirty);
    assert!(
        !a.ws
            .read_item(&key)
            .unwrap()
            .request
            .path
            .ends_with("/later")
    );
    a.flush_saves(None);
    assert!(!a.current().dirty, "{}", a.message);
    assert_eq!(a.ws.read_item(&key).unwrap().request.path, "/later");
    assert!(
        !read_text(&a.ws.root.join(a.ws.item_path(&key).unwrap()))
            .unwrap()
            .contains("wingapi-sensitive")
    );
    assert!(
        serde_json::to_string(&a.current().item)
            .unwrap()
            .contains("wingapi-sensitive")
    );
    a.paste_curl(SAMPLE).unwrap();
    a.close(1);
    assert_eq!(a.ws.items.len(), 2);
    assert_ne!(a.ws.items[0].name, a.ws.items[1].name);
    assert_eq!(a.ws.items[0].service, a.ws.items[1].service);
    let mut d = Item::new("目录内", "GET", "/folder");
    d.service = a.ws.manifest.services[0].id.clone();
    d.folder = "明确选择".into();
    a.open(d.clone(), true);
    a.flush_saves(None);
    assert_eq!(a.ws.read_item(&d.id).unwrap(), d);
    let mut ext = Workspace::open(&a.ws.root).unwrap();
    d.request.path = "/external".into();
    ext.save(&d).unwrap();
    a.page().item.request.path = "/draft".into();
    a.page().dirty = true;
    a.flush_saves(None);
    assert!(a.current().dirty);
    a.reload().unwrap();
    a.flush_saves(None);
    assert_eq!(a.current().item.request.path, "/draft");
    assert_eq!(a.ws.read_item(&d.id).unwrap().request.path, "/external");
    assert!(a.current().dirty);
    assert_eq!(a.ws.items.len(), 3);
}
#[test]
fn autosave_keeps_valid_json_and_bound_case() {
    let mut w = Window::desktop();
    let mut doc = Item::new("提交", "POST", "/submit");
    doc.service = w.app.ws.manifest.services[0].id.clone();
    doc.request.mode = "json".into();
    doc.request.body = "{}".into();
    w.app.ws.save(&doc).unwrap();
    let case = doc.as_case(false);
    w.app.ws.save(&case).unwrap();
    w.app.open(w.app.ws.resolve(&case).unwrap(), false);
    w.app
        .page()
        .item
        .request
        .query
        .push(Field::new("page", "3"));
    w.app.page().dirty = true;
    w.app.flush_saves(None);
    let disk = Workspace::open(&w.app.ws.root).unwrap();
    assert_eq!(disk.read_item(&doc.id).unwrap(), doc);
    assert_eq!(
        disk.read_item(&case.id).unwrap().query,
        vec![Field::new("page", "3")]
    );
    assert_eq!(
        disk.resolve_saved(&case.id).unwrap().request.path,
        "/submit"
    );
    w.app.open(doc.clone(), false);
    w.app.page().item.request.body = "{".into();
    w.app.page().dirty = true;
    w.shortcut(Shortcut::command('w'));
    w.ready();
    assert_eq!(w.app.current().item.id, doc.id);
    assert!(w.app.current().dirty);
    assert_eq!(
        Workspace::open(&w.app.ws.root)
            .unwrap()
            .read_item(&doc.id)
            .unwrap(),
        doc
    );
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.close_failed.is_none());
    w.shortcut(Shortcut::command('w'));
    w.ready();
    w.click_label("不保存并关闭");
    w.ready();
    assert_eq!(w.app.current().item.id, case.id);
}

#[test]
fn certificate_preferences_migrate_from_extensions() {
    let dir = tempfile::tempdir().unwrap();
    for on in [false, true] {
        let old = json!({"extensions":{"load":on,"mock":on,"certs":on,"docs":on,"oauth":true,"trace":on,"apifox":false,"postman":false}});
        atomic(&dir.path().join("preferences.json"), &old.to_string()).unwrap();
        let prefs = Preferences::load(dir.path());
        assert_eq!(prefs.certificates, on);
        let new = serde_json::to_value(prefs).unwrap();
        assert!(new["extensions"].get("certs").is_none());
        assert!(new["extensions"].get("docs").is_none());
        assert_eq!(new["extensions"], json!({}));
        assert_eq!(new["trace"], on);
        assert_eq!(new["certificates"], on);
    }
    assert!(!extensions::matches_setting("证书管理"));
}

#[test]
fn certificate_settings_lifecycle() {
    fn settle(w: &mut Window) {
        w.ready();
        for _ in 0..150 {
            if !w.app.cert_busy() {
                w.ready();
                return;
            }
            std::thread::sleep(Duration::from_millis(8));
            w.tick(30);
        }
        panic!("证书操作超时");
    }
    let mut w = Window::desktop();
    let original = w.app.preferences;
    assert!(!w.app.dir.join("certificates").exists());
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("证书");
    settle(&mut w);
    assert!(w.app.testing.is_none());
    w.shot("certificate-settings");
    w.click_label("添加证书…");
    w.ready();
    w.shot("certificate-import");
    let files = certs::test_identity(&w.app.dir);
    w.click_label("证书主机");
    w.ctx.input.text = "localhost".into();
    w.ready();
    for (label, path) in [
        ("选择客户端证书", files.cert),
        ("选择客户端私钥", files.key),
    ] {
        w.click_label(label);
        let (id, _) = w.file_dialog.take().unwrap();
        w.ctx.input.file_dialog = Some((id, vec![path.unwrap()]));
        w.ready();
    }
    w.click_label("导入证书");
    settle(&mut w);
    w.shot("certificates");
    assert!(w.app.certs.as_ref().unwrap().active(""));
    assert!(!w.app.certs.as_ref().unwrap().active("dev"));
    w.app.ctx.environment = "dev".into();
    settle(&mut w);
    assert!(!w.app.certs.as_ref().unwrap().active("dev"));
    w.app.ctx.environment.clear();
    settle(&mut w);
    assert!(w.app.certs.as_ref().unwrap().active(""));
    w.click_label("启用证书 localhost:443");
    settle(&mut w);
    assert!(!w.app.certs.as_ref().unwrap().active(""));
    w.click_label("启用证书 localhost:443");
    settle(&mut w);
    assert!(!w.app.extensions.active());
    w.click_label("使用自定义证书");
    settle(&mut w);
    assert!(w.app.certs.is_none());
    assert!(!Preferences::load(&w.app.dir).certificates);
    w.click_label("使用自定义证书");
    settle(&mut w);
    assert!(w.app.certs.as_ref().unwrap().active(""));
    assert!(Preferences::load(&w.app.dir) == original);
    w.click_label("替换");
    w.ready();
    w.center("替换整条规则");
    w.click_label("代理");
    w.ready();
    w.click_label("证书");
    w.ready();
    w.center("添加证书…");
    w.click_label("删除");
    w.ready();
    w.click_label("确认删除");
    settle(&mut w);
    assert!(!w.app.certs.as_ref().unwrap().active(""));
}

#[test]
fn graphql_local_schema_in_compact_window() {
    let mut w = Window::desktop();
    w.open_protocol("GraphQL");
    w.target = Offscreen::new(730., 540., 1.).unwrap();
    w.ready();
    w.click_label("Schema");
    w.ready();
    w.click_label("导入 JSON");
    let (dialog, _) = w.file_dialog.take().unwrap();
    let path = w.app.dir.join("schema.json");
    std::fs::write(
        &path,
        r#"{"types":[{"name":"Query","fields":[{"name":"viewer","type":{"name":"User"}}]}]}"#,
    )
    .unwrap();
    w.ctx.input.file_dialog = Some((dialog, vec![path]));
    w.ready();
    w.click_label("GraphQL 地址");
    w.ctx.input.text = "https://example.com/graphql".into();
    w.ready();
    w.center("补全 viewer");
    w.shot("graphql-compact");
    w.click_label("返回工作区");
    w.ready();
    w.app.ctx.environment = "dev".into();
    w.open_protocol("GraphQL");
    w.click_label("Schema");
    w.ready();
    w.center("导入 JSON");
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("补全 viewer"))
    );
}

#[test]
fn graphql_builtin_round_trip() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    let local = TcpListener::bind("127.0.0.1:0").unwrap();
    local.set_nonblocking(true).unwrap();
    let mut w = Window::desktop();
    let original = w.app.preferences;
    w.open_protocol("GraphQL");
    w.ready();
    w.app
        .ctx
        .personal
        .insert("token".into(), "test-value".into());
    w.click_label("GraphQL 地址");
    w.ctx.input.text = format!("http://{}/graphql", local.local_addr().unwrap());
    w.ready();
    w.click_label("请求头");
    w.ready();
    w.click_label("请求头 JSON");
    w.ctx.input.text = r#"{"Authorization":"Bearer {{tok"#.into();
    w.tick(16);
    w.key(Key::Enter);
    w.ctx.input.text = r#""}"#.into();
    w.ready();
    w.click_label("GraphQL 文档");
    w.shortcut(Shortcut::command('a'));
    w.ctx.input.text = "query { vi".into();
    w.ready();

    let send = |w: &mut Window, label: &str, body: &str| {
        w.click_label(label);
        let start = Instant::now();
        let mut socket = loop {
            if let Ok((s, _)) = local.accept() {
                break s;
            }
            assert!(start.elapsed() < Duration::from_secs(4), "{label} 超时");
            std::thread::sleep(Duration::from_millis(10));
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut reader = BufReader::new(&socket);
        let headers: Vec<_> = reader
            .by_ref()
            .lines()
            .map(|s| s.unwrap().to_ascii_lowercase())
            .take_while(|s| !s.is_empty())
            .collect();
        assert_eq!(headers[0], "post /graphql http/1.1");
        assert!(
            headers
                .iter()
                .any(|s| s == "authorization: bearer test-value")
        );
        assert!(
            headers
                .iter()
                .any(|s| s == "content-type: application/json")
        );
        let len = headers
            .iter()
            .find_map(|s| s.strip_prefix("content-length: ")?.parse().ok())
            .unwrap();
        let mut data = vec![0; len];
        reader.read_exact(&mut data).unwrap();
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        for _ in 0..100 {
            w.tick(20);
            if w.ctx
                .accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("发送请求"))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        w.ready();
        serde_json::from_slice::<Value>(&data).unwrap()
    };
    let schema = r#"{"data":{"__schema":{"queryType":{"name":"Query"},"types":[{"name":"Query","fields":[{"name":"viewer","type":{"name":"User"}}]}]}}}"#;
    let introspection = send(&mut w, "内省 Schema", schema);
    assert!(
        introspection["query"]
            .as_str()
            .unwrap()
            .contains("__schema")
    );
    w.shot("graphql-schema");
    w.click_label("补全 viewer");
    w.ready();
    w.ctx.input.text = " { name } }".into();
    w.ready();
    w.click_label("Variables");
    w.ready();
    let request = send(
        &mut w,
        "发送请求",
        r#"{"data":{"viewer":null},"errors":[{"message":"无权限","path":["viewer"]}]}"#,
    );
    w.shot("graphql-response");
    assert_eq!(
        request,
        json!({"query":"query { viewer { name } }", "variables":{}})
    );
    w.center("JSON 响应正文");
    assert!(w.app.state.history.is_empty());
    assert!(!w.app.current().sent);
    w.click_label("返回工作区");
    w.ready();
    assert!(w.app.protocols.is_none());
    assert!(original == Preferences::load(&w.app.dir));
}

#[test]
fn large_search_discards_stale_queries_and_versions() {
    let mut w = Window::desktop();
    let app = &mut w.app;
    let mut d = Item::new("查询", "GET", "/items/123");
    d.service = app.ws.manifest.services[0].id.clone();
    d.description = "x".repeat(512 * 1024) + "借阅 ÄBC";
    app.ws.save(&d).unwrap();
    let update = |app: &mut Desk, q: &str| {
        app.sidebar
            .update(&app.ws, &app.state, 0, q, &app.collapsed);
    };
    let wait = |app: &mut Desk, q: &str| {
        let deadline = Instant::now() + Duration::from_secs(5);
        update(app, q);
        while app.sidebar.searching() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
            update(app, q);
        }
    };
    update(app, "不存在");
    assert!(app.sidebar.searching());
    wait(app, "GET 借阅");
    assert_eq!(app.sidebar.matches, [0]);
    wait(app, "GET 借阅 äbc");
    assert_eq!(app.sidebar.matches, [0]);
    wait(app, "GET 借阅 äbcd");
    assert!(app.sidebar.matches.is_empty());
    update(app, "借阅");
    update(app, "");
    assert!(!app.sidebar.searching());
    assert_eq!(app.sidebar.matches, [0]);
    update(app, "借阅");
    d.description = "已修改".into();
    app.ws.save(&d).unwrap();
    wait(app, "借阅");
    assert!(app.sidebar.matches.is_empty());
    wait(app, "已修改");
    assert_eq!(app.sidebar.matches, [0]);
}

#[test]
fn postman_default_stores_all_variables_in_project_local_file() {
    let mut w = Window::desktop();
    w.shortcut(Shortcut::command('i'));
    w.ready();
    w.app.dialog.text = r#"{"info":{"name":"本地导入"},"variable":[{"key":"token","value":"mock-token"},{"key":"region","value":"mock-region"}],"item":[{"name":"读","request":"https://example.org"}]}"#.into();
    w.ready();
    w.click_label("预览导入");
    w.ready();
    w.click_label("确认导入");
    for _ in 0..200 {
        w.tick(16);
        if w.app.importing.is_none() && !w.app.vault.busy() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let ws = &w.app.ws;
    let c = ws.manifest.collection("本地导入").unwrap();
    let key = wingapi_app::hooks::collection_key(&c.id);
    let raw = std::fs::read_to_string(ws.root.join("wingapi.yaml")).unwrap();
    assert!(!raw.contains("mock-token") && !raw.contains("mock-region"));
    let mut store = wingapi_app::storage::Store::new(ws, &ws.root);
    let local = store.load(|_| panic!("不应访问钥匙串")).unwrap();
    assert_eq!(local.values[&key]["region"], "mock-region");
    assert_eq!(local.values[&key]["token"], "mock-token");
}

#[test]
fn postman_import_requires_script_consent() {
    let doc = r#"{"info":{"name":"脚本"},"variable":[{"key":"token","value":"local-demo"}],"event":[{"listen":"test","script":{"exec":"pm.test('正常',()=>{})"}}],"item":[{"name":"读","request":"https://example.org"}]}"#;
    assert!(!imports::preview(doc, true).unwrap().1.postman_events.is_empty());
    assert!(imports::preview(r#"{"openapi":"3.0.0","paths":{}}"#, true).is_ok());
    let mut w = Window::desktop();
    w.shortcut(Shortcut::command('i'));
    w.ready();
    w.app.dialog.text = doc.into();
    w.app.dialog.include_steps = true;
    w.ready();
    w.click_label("预览导入");
    w.ready();
    assert!(w.app.dialog.imports.storage == wingapi_app::storage::Storage::Project);
    w.shot("postman-storage");
    w.click_label("信任来源，启用原集合中已开启的脚本");
    w.ready();
    w.click_label("变量存储方式");
    w.ready();
    w.click_label("本地");
    w.ready();
    w.click_label("确认导入");
    for _ in 0..100 {
        w.tick(16);
        if w.app.importing.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5))
    }
    let c = w.app.ws.manifest.collection("脚本").unwrap();
    assert!(c.hooks.active());
    assert_eq!(c.variables["token"], "{{TOKEN}}");
    assert_eq!(
        w.app.ctx.local.values[&wingapi_app::hooks::collection_key(&c.id)]["token"],
        "local-demo"
    );
}

#[test]
fn autosave_reuses_legacy_temporary_collection() {
    let mut w = Window::desktop();
    let ws = &mut w.app.ws;
    let old = Collection::new(autosave::LEGACY_TEMP);
    let id = old.id.clone();
    ws.manifest.services.push(old);
    Desk::normalize_temporary(ws);
    assert_eq!(ws.manifest.collection("Temporary").unwrap().id, id);
    assert_eq!(Desk::temporary(ws), id);
    ws.manifest
        .services
        .push(Collection::new(autosave::LEGACY_TEMP));
    Desk::normalize_temporary(ws);
    assert!(ws.manifest.collection(autosave::LEGACY_TEMP).is_some());
    assert_eq!(Desk::temporary(ws), id);
}

#[test]
fn sidebar_collection_alignment_and_disclosure() {
    for dark in [false, true] {
        let mut w = Window::new(1000., 630., 1., dark);
        let mut m = w.app.ws.manifest.clone();
        m.services[0].name = "01 图书馆".into();
        m.services.push(Collection::new("02 天文台"));
        m.services.push(Collection::new("03 植物园"));
        m.services
            .push(Collection::new("04 博物馆 · 展览与数字馆藏开放服务接口"));
        w.app.ws.update(m).unwrap();
        let mut book = Item::new("查找图书", "GET", "/books");
        book.service = w.app.ws.manifest.services[0].id.clone();
        w.app.ws.save(&book).unwrap();
        w.app.collapsed.insert(book.service);
        let mut star = Item::new("星图查询", "GET", "/stars");
        star.service = w.app.ws.manifest.services[1].id.clone();
        star.folder = "观测数据".into();
        w.app.ws.save(&star).unwrap();
        w.app.open(star, false);
        w.ready();
        let tree = w.ctx.accessibility();
        let arrows = tree
            .nodes
            .iter()
            .filter(|(_, n)| n.label() == Some("展开或折叠"));
        assert_eq!(arrows.count(), 3);
        let bounds = |name| {
            tree.nodes
                .iter()
                .find(|(_, n)| n.value() == Some(name))
                .and_then(|(_, n)| n.bounds())
                .unwrap()
        };
        let empty = bounds("03 植物园");
        assert_eq!(empty.x0, bounds("01 图书馆").x0);
        let long = bounds("04 博物馆 · 展览与数字馆藏开放服务接口");
        let theme = if dark { "dark" } else { "light" };
        for (rect, name) in [(empty, "box"), (long, "box-long")] {
            w.ctx.input.pointer = Some((rect.x0 as f32 + 10., rect.y0 as f32 + 6.));
            w.ready();
            w.tick(800);
            w.ready();
            w.shot(&format!("{name}-{theme}"));
        }
    }
}

#[test]
fn sidebar_nested_folders_and_apifox_cases() {
    let mut w = Window::desktop();
    let service = w.app.ws.manifest.services[0].id.clone();
    let mut op = Item::new("获取授权链接", "POST", "/authorize");
    op.folder = "默认模块/AB/续借".into();
    op.service = service.clone();
    let mut old = op.as_case(true);
    old.name = "旧版用例".into();
    old.folder = format!("{}/{} · 用例", op.folder, op.name);
    op.name.push_str(" (2)");
    let mut other = Item::new("另一个模块", "GET", "/other");
    other.folder = "默认模块 (2)".into();
    other.service = service.clone();
    let mut new = op.as_case(true);
    new.name = "新版用例".into();
    for d in [&op, &old, &new, &other] {
        w.app.ws.save(d).unwrap();
    }
    w.ready();
    let rows = &w.app.sidebar.rows;
    assert_eq!(rows.iter().filter(|r| r.folder.is_some()).count(), 4);
    assert_eq!(rows[1].count, 1);
    assert_eq!(rows[4].count, 2);
    assert_eq!((rows[4].depth, rows[5].depth), (4, 5));
    w.shot("apifox-tree");
    w.click_label("展开或折叠");
    w.ready();
    assert!(w.app.collapsed.contains(&service));
    w.click_label("展开或折叠");
    w.ready();
    w.click_label("更多 · 默认模块/AB");
    w.ready();
    w.ctx.input.pointer = Some(w.center("目录设置"));
    w.ready();
    w.shot("folder-menu");
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.collapsed.is_empty());
    w.app.collapsed.insert(format!("case:{}", op.id));
    w.ready();
    assert_eq!(w.app.sidebar.matches.len(), 2);
    w.app.collapsed.insert(format!("{service}/默认模块"));
    w.ready();
    assert_eq!(w.app.sidebar.matches.len(), 1);
    assert_eq!(w.app.ws.items[w.app.sidebar.matches[0]].id, other.id);
    w.app.query = "旧版用例".into();
    w.ready();
    assert_eq!(w.app.sidebar.matches.len(), 1);
    w.app.open(old.clone(), false);
    w.click_label("定位当前接口");
    w.ready();
    assert_eq!(w.app.sidebar.matches.len(), 4);
    assert!(w.app.collapsed.is_empty());
}

#[test]
fn address_shows_implicit_base_url_without_rewriting_the_request() {
    let mut w = Window::new(1190., 762., 1., true);
    w.ready();
    let m = &mut w.app.ws.manifest;
    m.services[0].base_url = "{{baseUrl}}".into();
    let service = m.services[0].id.clone();
    let base = "http://127.0.0.1:8787/";
    m.environments.insert(
        "Development".into(),
        Vars::from([("baseUrl".into(), base.into())]),
    );
    w.app.ctx.environment = "Development".into();
    let p = w.app.page();
    p.item.service = service;
    p.item.request.path = "/v1/lists".into();
    w.ready();
    w.shot("implicit-base-url");
    w.hover_field("请求地址", 24.);
    w.click_label("复制变量值");
    assert_eq!(w.clipboard.as_deref(), Some(base));
    w.shortcut(Shortcut::command('l'));
    w.ready();
    w.key(Key::Copy);
    assert_eq!(w.clipboard.as_deref(), Some("{{baseUrl}}/v1/lists"));
    assert!(!w.app.current().dirty);
    assert_eq!(w.app.current().item.request.path, "/v1/lists");
    w.key(Key::End);
    w.ctx.input.text = "/123".into();
    w.ready();
    assert_eq!(w.app.current().item.request.path, "/v1/lists/123");
    let plan = prepare(&w.app.ws.manifest, &w.app.current().item, &w.app.ctx).unwrap();
    assert_eq!(plan.http.path, "http://127.0.0.1:8787/v1/lists/123");

    w.key(Key::SelectAll);
    for part in ["/", "books"] {
        w.ctx.input.text = part.into();
        w.tick(16);
    }
    assert_eq!(w.app.current().item.request.path, "/books");
    w.key(Key::Tab);
    w.ready();
    w.shortcut(Shortcut::command('l'));
    w.ready();
    w.key(Key::Copy);
    assert_eq!(w.clipboard.as_deref(), Some("{{baseUrl}}/books"));
}

#[test]
fn variable_completion_url_search_and_undo() {
    let mut w = Window::desktop();
    let col = &mut w.app.ws.manifest.services[0];
    col.name = "Orbit Books".into();
    col.variables
        .insert("orbitBaseUrl".into(), "https://example.org".into());
    let id = col.id.clone();
    w.app.ctx.personal.insert("orbitToken".into(), "abc".into());
    let p = w.app.page();
    p.item.service = id;
    p.item.request.path = "/books".into();
    w.ready();
    w.click_label("请求地址");
    w.key(Key::Home);
    w.ctx.input.shift = true;
    for _ in "{{baseUrl}}".chars() {
        w.ctx.input.push_key(Key::Right);
    }
    w.tick(16);
    w.ctx.input.shift = false;
    w.ctx.input.text = "{".into();
    w.tick(16);
    w.ctx.input.text = "{".into();
    w.ready();
    w.shot("variable-completion");
    w.ctx.input.text = "RBIT".into();
    w.tick(16);
    w.key(Key::Up);
    w.key(Key::Down);
    w.key(Key::Down);
    w.shot("variable-completion-filtered");
    w.key(Key::Enter);
    assert_eq!(w.app.current().item.request.path, "{{orbitToken}}/books");
    assert!(w.app.current().dirty && !w.app.current().sent);
    w.key(Key::Undo);
    assert_eq!(w.app.current().item.request.path, "{{RBIT/books");
    w.key(Key::Escape);
    w.ctx.input.text = "B".into();
    w.tick(16);
    w.key(Key::Enter);
    assert_eq!(
        w.app.current().item.request.path,
        "{{orbitBaseUrl}}/books"
    );
}

#[test]
fn variable_completion_multiline_and_ime() {
    let mut w = Window::desktop();
    w.app.side = false;
    w.app.preferences.vertical = true;
    w.app.ctx.runtime.insert("图书编号".into(), "1".into());
    w.app.ctx.runtime.insert("图书名称".into(), "2".into());
    w.app.page().panel = 2;
    let h = &mut w.app.page().item.request;
    h.mode = "json".into();
    h.body = "{\n  \"id\": \"}}\"\n}".into();
    w.ready();
    w.click(156., 194.);
    w.key(Key::Home);
    w.key(Key::Down);
    w.key(Key::End);
    for _ in 0..3 {
        w.key(Key::Left);
    }
    w.ctx.input.text = "{{".into();
    w.tick(16);
    w.ctx.input.preedit = "tushu".into();
    w.tick(16);
    w.ctx.input.preedit.clear();
    w.ctx.input.text = "图书".into();
    w.ready();
    w.key(Key::Down);
    w.key(Key::Enter);
    assert_eq!(
        w.app.current().item.request.body,
        "{\n  \"id\": \"{{图书编号}}\"\n}"
    );
}

#[test]
fn variable_completion_table_and_auth() {
    let mut w = Window::desktop();
    w.app.preferences.trace = false;
    w.app
        .ctx
        .personal
        .insert("sessionToken".into(), "test".into());
    let h = &mut w.app.page().item.request;
    h.query.push(Field::new("token", ""));
    h.auth.kind = "bearer".into();
    w.ready();
    w.click_label("参数值 1");
    w.ctx.input.text = "{{session".into();
    w.tick(16);
    w.key(Key::Enter);
    assert_eq!(
        w.app.current().item.request.query[0].value,
        "{{sessionToken}}"
    );
    w.app.page().panel = 3;
    w.ready();
    w.click_label("认证值");
    w.ctx.input.text = "{{session".into();
    w.ready();
    w.key(Key::Enter);
    assert_eq!(w.app.current().item.request.auth.value, "{{sessionToken}}");
}

#[test]
fn variable_completion_click_and_escape_in_dialog() {
    let mut w = Window::desktop();
    w.app
        .ctx
        .runtime
        .insert("demoHost".into(), "example.org".into());
    w.shortcut(Shortcut::command('p').shift());
    w.ready();
    w.ctx.input.text = "项目设置".into();
    w.tick(16);
    w.key(Key::Enter);
    w.ready();
    w.click_label("变量名 1");
    w.ctx.input.text = "url".into();
    w.tick(16);
    w.click_label("本地值 1");
    w.ctx.input.text = "https://{{".into();
    w.ready();
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.dialog.kind == Popup::Settings);
    w.ctx.input.text = "demo".into();
    w.ready();
    let tree = w.ctx.accessibility();
    let r = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("demoHost") || n.value() == Some("demoHost"))
        .unwrap()
        .1
        .bounds()
        .unwrap();
    w.click(r.x0 as f32 + 8., r.y0 as f32 + 5.);
    w.ctx.input.text = "/path".into();
    w.ready();
    w.click_label("应用");
    w.ready();
    assert_eq!(
        w.app.ctx.local.values[""]["url"],
        "https://{{demoHost}}/path"
    );
}

#[test]
fn script_packages_and_variable_controls() {
    let mut w = Window::new(810., 530., 1., true);
    w.ready();
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("脚本");
    w.ready();
    w.center("本机安装…");
    w.shot("script-packages");
    w.click_label("完成");
    w.ready();
    w.app.environments();
    w.ready();
    w.shot("variable-tools");
    assert!(w.app.preferences.trace);
    w.click_label("变量来源追踪");
    w.ready();
    assert!(!Preferences::load(&w.app.dir).trace);
    w.click_label("私密变量");
    w.ready();
    w.center("保存到本地");
    w.click_label("键名");
    w.ctx.input.text = "api_token".into();
    w.ready();
    w.click_label("新值");
    w.ctx.input.text = "sample-only".into();
    w.ready();
    w.click_label("复制引用");
    w.ready();
    assert_eq!(w.clipboard.as_deref(), Some("{{vault:api_token}}"));
    w.shot("variable-vault");
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.tool.is_none());
    assert!(w.app.variables.is_some());
}

#[test]
fn send_reviews_changed_origin_and_explicit_script_permissions() {
    let mut w = Window::desktop();
    w.app
        .ctx
        .runtime
        .insert("baseUrl".into(), "http://127.0.0.1:1".into());
    let item = &mut w.app.page().item;
    item.request.path = "/list".into();
    item.hooks.before.push(Step {
        name: "baseUrl".into(),
        value: "http://127.0.0.1:2".into(),
        ..Default::default()
    });
    w.ready();
    w.click_label("发送");
    let until = Instant::now() + Duration::from_secs(5);
    while !w
        .ctx
        .accessibility()
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some("确认发送"))
    {
        assert!(Instant::now() < until, "{}", w.app.current().error);
        w.tick(16);
        std::thread::sleep(Duration::from_millis(4));
    }
    w.ready();
    w.click_label("取消");
    w.ready();
    assert!(w.app.preparing.is_none());
    assert!(!w.app.current().sent);
    for source in [
        "await pm.vault.get('token')",
        "await pm.sendRequest(pm.request.url)",
    ] {
        w.app.page().item.hooks.before[0] = Step {
            kind: "script".into(),
            value: source.into(),
            ..Default::default()
        };
        w.click_label("发送");
        w.ready();
        w.center("仅本次运行");
        w.key(Key::Escape);
        w.ready();
        assert!(w.app.preparing.is_none());
        assert!(!w.app.current().sent);
    }
}

#[test]
fn vault_send_explains_key_without_script_prompt() {
    let mut w = Window::desktop();
    let request = &mut w.app.page().item.request;
    request.path = "https://example.org".into();
    request.headers.push(Field::new("Authorization", "Bearer {{vault:api_token}}"));
    w.ready();
    w.click_label("发送");
    w.ready();
    assert!(w.app.preparing.is_some());
    w.center("仅本次运行");
    w.shot("vault-access");
    let tree = w.ctx.accessibility();
    assert!(tree.nodes.iter().any(|(_, node)| {
        node.value() == Some("api_token")
    }));
    assert!(!tree.nodes.iter().any(|(_, node)| {
        node.label() == Some("确认运行 JavaScript") || node.value() == Some("确认运行 JavaScript")
    }));
    w.click_label("取消");
    w.ready();
    assert!(!w.app.current().sent);
}

#[test]
fn variable_completion_scrolls_and_resets_selection() {
    let mut w = Window::desktop();
    for i in 0..20 {
        w.app
            .ctx
            .data
            .insert(format!("library{i:02}"), String::new());
    }
    w.click_label("请求地址");
    w.key(Key::SelectAll);
    w.ctx.input.text = "{{library".into();
    w.tick(16);
    w.key(Key::Up);
    w.ready();
    assert!(
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some("library19"))
    );
    w.ctx.input.text = "0".into();
    w.tick(16);
    w.key(Key::Enter);
    assert_eq!(w.app.current().item.request.path, "{{library00}}");
}

#[test]
fn apifox_preview_import_and_offline_check() {
    let mut w = Window::desktop();
    w.shortcut(Shortcut::command('i'));
    w.ready();
    assert!(w.app.dialog.info.contains("Apifox") && w.app.dialog.info.contains("Postman"));
    assert!(w.app.dialog.kind == Popup::Import);
    let raw = r#"{"info":{"name":"验收项目"},"globalVariables":[{"variables":[{"name":"x","value":"private-demo"}]}],"apiCollection":[{"name":"查询","api":{"method":"get","path":"/{{x}}"}}]}"#;
    w.app.dialog.text = raw.into();
    w.ready();
    w.click_label("预览导入");
    w.ready();
    assert!(!w.app.dialog.text.contains("private-demo"));
    assert!(w.app.dialog.text.contains("baseUrl"));
    w.center("变量存储方式");
    w.shot("apifox-import");
    w.click_label("确认导入");
    for _ in 0..200 {
        w.tick(16);
        if w.app.importing.is_none() && !w.app.vault.busy() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let c = w.app.ws.manifest.collection("验收项目").unwrap();
    assert_eq!(
        w.app.ctx.local.values[&wingapi_app::hooks::collection_key(&c.id)]["x"],
        "private-demo"
    );
    assert!(
        !std::fs::read_to_string(w.app.ws.root.join("wingapi.yaml"))
            .unwrap()
            .contains("private-demo")
    );
    w.ready();
    w.click_label("更多 · 验收项目");
    w.ready();
    w.click_label("运行集合");
    w.ready();
    w.shot("collection-runner");
    w.ready();
    w.click_label("离线检查");
    w.ready();
    w.wait_for(|w| w.ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.value().is_some_and(|text| text.contains("条请求可组装"))
    }));
    w.shot("apifox-offline");
    assert!(
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| { n.value() == Some("0 / 1 条请求可组装\n缺少 baseUrl  ·  1") })
    );
    w.click_label("完成");
    w.ready();
    assert!(w.app.tool.is_none());
    assert!(w.app.ws.find("查询").is_ok());
}

#[test]
fn project_menu_and_keyboard_navigation() {
    let mut w = Window::desktop();
    let first = w.app.ws.root.clone();
    for title in ["书单", "书库", "后台", "网关"] {
        let path = w.app.dir.join(title);
        w.app.switch(&path, Some(title)).unwrap();
    }
    w.ready();
    w.click_label("网关");
    w.ready();
    w.shot("project-quick-menu");
    w.center("最近项目…");
    w.center("打开项目…");
    w.center("新建项目…");
    w.center("书单");
    w.center("书库");
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("本地工作区"))
    );
    w.click_label("后台");
    w.ready();
    assert_eq!(w.app.ws.manifest.name, "后台");
    assert_ne!(w.app.ws.root, first);
    w.shortcut(Shortcut::command('o'));
    assert!(w.file_dialog.is_some());
    w.shortcut(Shortcut::command('n').shift());
    assert!(w.app.dialog.kind == Popup::NewProject);
    w.key(Key::Escape);
    w.ready();
    for (k, v) in [('2', 1), ('3', 2), ('4', 3), ('1', 0)] {
        w.shortcut(Shortcut::command(k));
        assert_eq!(w.app.view, v);
    }
}

#[test]
fn keyboard_request_switchers_and_search() {
    let mut w = Window::desktop();
    let mut item = Item::new("书单查询", "GET", "/v1/shelf");
    item.service = w.app.ws.manifest.services[0].id.clone();
    w.app.ws.save(&item).unwrap();
    w.app.ctx.environment.clear();
    w.app
        .ws
        .manifest
        .environments
        .insert("Stage".into(), Default::default());
    w.shortcut(Shortcut::command('e').shift());
    w.ready();
    w.ctx.input.text = "stage".into();
    w.tick(24);
    w.key(Key::Enter);
    w.ready();
    assert_eq!(w.app.ctx.environment, "Stage");
    w.shortcut(Shortcut::command('p'));
    w.ready();
    w.ctx.input.text = "shelf".into();
    w.tick(24);
    w.ready();
    w.shot("request-switcher");
    w.key(Key::Enter);
    w.ready();
    assert_eq!(w.app.current().item.id, item.id);
    assert!(w.app.query.is_empty());
    w.shortcut(Shortcut::command('n'));
    let new = w.app.current().item.id.clone();
    w.shortcut(Shortcut::command('[').shift());
    assert_eq!(w.app.current().item.id, item.id);
    w.shortcut(Shortcut::command(']').shift());
    assert_eq!(w.app.current().item.id, new);
    w.shortcut(Shortcut::new(Key::Tab).ctrl());
    w.ready();
    assert_eq!(w.app.current().item.id, item.id);
    assert!(!w.app.current().sent);
    w.shortcut(Shortcut::command('f'));
    w.ready();
    w.ctx.input.text = "shelf".into();
    w.tick(24);
    assert_eq!(w.app.git.query, "shelf");
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.git.filter.is_none());
    assert_eq!(w.app.current().item.request.path, "/v1/shelf");
}

#[test]
fn keyboard_git_focus_and_commands() {
    use shortcuts::Scope;
    let mut w = Window::desktop();
    w.git_fixture();
    w.shortcut(Shortcut::command('k'));
    w.wait_git();
    assert!(w.app.git.focus == Scope::Message);
    w.key(Key::Tab);
    w.ready();
    assert!(w.app.git.focus == Scope::Changes);
    w.key(Key::Tab);
    w.ready();
    assert!(w.app.git.focus == Scope::Message);
    w.ctx.input.text = "调整测试接口".into();
    w.tick(18);
    w.shortcut(Shortcut::command(Key::Enter));
    w.wait_git();
    w.center("确认提交");
    assert!(!w.app.current().sent);
    w.key(Key::Escape);
    w.ready();
    w.click_label("请求地址");
    w.ready();
    assert!(w.app.git.focus == Scope::Request && w.app.git.open);
    w.bound_key(commands::Action::Git);
    w.wait_git();
    assert!(w.app.git.focus == Scope::Changes);
    w.shortcut(Shortcut::command('d'));
    w.wait_git();
    assert!(w.app.git.active && w.app.git.focus == Scope::Diff);
    w.shortcut(Shortcut::new(Key::F7));
    w.bound_key(commands::Action::DiffFile(true));
    w.wait_git();
    w.bound_key(commands::Action::Source);
    w.ready();
    assert!(!w.app.git.active);
    assert_eq!(w.app.current().item.id, "editions");
    w.bound_key(commands::Action::Git);
    w.wait_git();
    w.shortcut(Shortcut::command('z').alt());
    w.wait_git();
    w.center("确认回滚");
    w.key(Key::Escape);
    w.ready();
    w.bound_key(commands::Action::Log);
    w.wait_git();
    w.bound_key(commands::Action::RefreshLog);
    w.wait_git();
    w.key(Key::Down);
    w.wait_git();
    w.center("复制提交 ID");
    w.key(Key::Right);
    w.wait_git();
    w.shortcut(Shortcut::command('d'));
    w.wait_git();
    assert!(w.app.git.active);
    w.bound_key(commands::Action::GitMenu);
    w.ready();
    w.center("搜索命令");
    w.key(Key::Escape);
    w.ready();
    let n = w.app.pages.len();
    w.shortcut(Shortcut::command('t'));
    w.wait_git();
    assert_eq!(w.app.pages.len(), n);
    assert!(w.app.git.modal());
}

#[test]
fn settings_search_about_and_escape() {
    let mut w = Window::desktop();
    w.app.page().item.request.path = "/pending".into();
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("关于");
    w.ready();
    w.shot("settings-about");
    w.center("检查更新");
    assert!(w.app.preferences.check_updates);
    w.click_label("启动时自动检查更新");
    w.ready();
    assert!(!Preferences::load(&w.app.dir).check_updates);
    w.click_label("复制设置目录");
    assert_eq!(w.clipboard.as_deref(), w.app.dir.to_str());
    w.shortcut(Shortcut::command('f'));
    w.ready();
    w.ctx.input.text = "抓包".into();
    w.tick(20);
    w.ready();
    w.center("启用抓包");
    w.shot("settings-search");
    w.key(Key::Escape);
    w.ready();
    w.center("常规");
    w.click_label("搜索设置");
    w.ctx.input.text = "git".into();
    w.tick(20);
    w.ready();
    w.click_label("快捷键");
    w.ready();
    w.center("设置快捷键 · Git 变更");
    w.click_label("清除搜索");
    w.ready();
    w.center("设置快捷键 · 新请求");
    w.key(Key::Escape);
    w.ready();
    assert!(w.app.settings_panel.is_none());
    assert_eq!(w.app.current().item.request.path, "/pending");
}

#[test]
fn workspace_load_requires_preview_and_stops_on_exit() {
    let mut routes = wingapi_app::mock::Router::default();
    routes.insert("GET", "/demo", 200, "text/plain", 0, vec![]).unwrap();
    let server = wingapi_app::mock::start(routes, 0).unwrap();
    let mut w = Window::desktop();
    w.app.page().item.request.path = format!("{}/demo", server.url());
    w.ready();
    w.click_label("更多");
    w.ready();
    w.click_label("性能测试");
    w.ready();
    assert!(w.app.testing.is_some());
    w.shot("load-settings");
    w.click_label("预览压测");
    w.ready();
    assert_eq!(server.counts().1, 0);
    w.click_label("已核对目标，仅用于已授权的测试环境");
    w.ready();
    w.click_label("开始压测");
    w.ready();
    w.center("停止压测");
    let start = Instant::now();
    while server.counts().1 == 0 {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(310));
    w.ready();
    w.shot("load-running");
    w.click_label("返回工作区");
    w.ready();
    std::thread::sleep(Duration::from_millis(100));
    let hits = server.counts().1;
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(server.counts().1, hits);
}

#[test]
fn proxy_settings_apply_and_isolate_environment() {
    let mut w = Window::desktop();
    w.app.ws.manifest.environments.insert("dev".into(), Default::default());
    w.shortcut(Shortcut::command(','));
    w.ready();
    w.click_label("代理");
    w.ready();
    w.shot("proxy-default");
    w.click_label("代理范围");
    w.ready();
    w.click_label("dev");
    w.ready();
    w.click_label("继承全局设置");
    w.ready();
    w.click_label("自定义代理");
    w.ready();
    w.click_label("代理认证");
    w.ready();
    for (label, value) in [
        ("代理服务器", "http://127.0.0.1:8080"),
        ("绕过代理", "localhost, *.example.com"),
        ("代理用户名", "demo"),
        ("代理密码", "only-in-memory"),
    ] {
        w.click_label(label);
        w.ctx.input.text = value.into();
        w.tick(30);
        w.ready();
    }
    w.click_label("应用代理");
    w.ready();
    w.shot("proxy-settings");
    w.click_label("完成");
    w.ready();
    assert!(w.app.settings_panel.is_none());
    let rules = &w.app.ctx.proxies;
    assert!(rules[""].config().mode == proxy::Mode::Direct);
    assert_eq!(rules["dev"].config().password, "only-in-memory");
    let raw = read_text(&w.app.dir.join("proxy.json")).unwrap();
    assert!(!raw.contains("only-in-memory"));
    let loaded = proxy_settings::load(&w.app.dir, &w.app.ws);
    assert!(loaded["dev"].config().mode == proxy::Mode::Custom);
    assert!(loaded["dev"].config().password.is_empty());
    let other = Workspace::create(&w.app.dir.join("other"), "other").unwrap();
    assert!(!proxy_settings::load(&w.app.dir, &other).contains_key("dev"));
}

#[test]
fn docs_edit_preview_and_save_independently() {
    let mut w = Window::desktop();
    let mut item = Item::new("发布恒星", "PATCH", "/v1/observatory/stars/{id}");
    item.service = w.app.ws.manifest.services[0].id.clone();
    item.request.mode = "json".into();
    item.request.body = r#"{"published":true}"#.into();
    item.description = "设置恒星在公开星图中的可见状态。".into();
    w.app.ws.save(&item).unwrap();
    let file = w.app.ws.root.join(w.app.ws.item_path(&item.id).unwrap());
    let original = std::fs::read(&file).unwrap();
    let path = w.app.ws.root.join(format!("docs/api/{}.md", item.id));
    w.app.open(item.clone(), false);
    w.ready();
    w.click_label("文档");
    w.ready();
    assert!(!path.exists());
    w.center("保存文档");
    w.click_label("文档源码");
    w.shortcut(Shortcut::command('a'));
    let md = "## 接口说明\n\n设置恒星在公开星图中的可见状态。\n\n> 仅项目管理员可以发布。\n\n## 请求正文\n\n```jsonc\n{\n  // 是否公开展示 @required\n  \"published\": true\n}\n```\n\n## 响应结果\n\n```jsonc\n{\n  // 更新结果\n  \"success\": true\n}\n```\n";
    w.ctx.input.text = md.into();
    w.ready();
    w.shot("api-docs-editor");
    assert!(w.app.current().doc_dirty());
    assert!(
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some("是否公开展示"))
    );
    w.shortcut(Shortcut::command('s'));
    w.ready();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), md);
    assert_eq!(std::fs::read(&file).unwrap(), original);
    assert!(!w.app.current().doc_dirty());
    w.click_label("AI");
    w.ready();
    w.click_label("复制 AI 指令");
    w.ready();
    let prompt = w.clipboard.as_ref().unwrap();
    assert!(prompt.contains(&item.id) && prompt.contains("--if-match VERSION --dry-run"));
    assert!(prompt.contains(&w.app.ws.root.display().to_string()));
    w.click_label("AI");
    w.ready();
    w.click_label("重新生成");
    w.ready();
    w.center("应用到编辑器");
    w.click_label("取消");
    w.ready();
    assert!(!w.app.current().doc_dirty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), md);
    w.click_label("请求正文");
    w.ready();
    assert_eq!(w.app.current().item.request.body, item.request.body);
    crate::language::Language::English.activate();
    w.ready();
    w.shot("api-docs-entry");
    w.click_label("Docs");
    w.ready();
    w.center("Save docs");
    w.click_label("Code");
    w.ready();
    w.click_label("Documentation source");
    w.ctx.input.text = "External".into();
    w.ready();
    std::fs::write(&path, "# Updated in CLI").unwrap();
    w.click_label("Save docs");
    w.ready();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Updated in CLI");
    assert!(w.app.current().doc_dirty());
    w.app.page().detach();
    w.ready();
    w.center("Copy source");
    assert!(w.app.current().doc_dirty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Updated in CLI");
}

#[test]
fn docs_studio_autosave_debounces_and_flushes_translation() {
    let mut w = Window::desktop();
    w.click_label("接口文档");
    w.ready();
    let root = w.app.ws.root.clone();
    let path = root.join("docs/guides/index.md");
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("保存"))
    );
    w.click_label("文档源码");
    w.shortcut(Shortcut::command('a'));
    w.ctx.input.text = "# 指南".into();
    w.tick(16);
    w.tick(600);
    w.ctx.input.text = "更新".into();
    w.tick(16);
    w.tick(600);
    assert!(w.app.library.dirty() && !path.exists());
    w.tick(151);
    assert!(!w.app.library.dirty());
    assert_eq!(read_text(&path).unwrap(), "# 指南更新");
    w.ctx.input.text = "完成".into();
    w.tick(16);
    w.shortcut(Shortcut::command('s'));
    assert_eq!(read_text(&path).unwrap(), "# 指南更新完成");
    w.click_label("翻译对照");
    w.ready();
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("保存译文"))
    );
    w.click_label("英文译文");
    w.shortcut(Shortcut::command('a'));
    w.ctx.input.text = "# Guide".into();
    w.tick(16);
    w.click_label("返回接口");
    w.ready();
    assert!(!w.app.library.open);
    assert!(
        read_text(&root.join("docs/en/guides/index.md"))
            .unwrap()
            .ends_with("# Guide")
    );
}

#[test]
fn docs_studio_autosave_preserves_conflicting_draft() {
    let mut w = Window::desktop();
    w.click_label("接口文档");
    w.ready();
    w.click_label("文档源码");
    w.ctx.input.text = "草稿".into();
    w.tick(16);
    let path = w.app.ws.root.join("docs/guides/index.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "外部修改").unwrap();
    w.tick(800);
    w.click_label("返回接口");
    w.ready();
    assert!(w.app.library.open && w.app.library.dirty());
    assert_eq!(read_text(&path).unwrap(), "外部修改");
}

#[test]
fn docs_studio_select_translate_and_save() {
    let mut w = Window::new(1390., 855., 1., false);
    w.app.preferences = serde_json::from_value(json!({"accent":"blue"})).unwrap();
    let [light, dark] = w.app.preferences.themes();
    w.ctx.set_themes(light, dark);
    w.app.preferences.auto_save = false;
    w.ready();
    let mut item = Item::new("创建书单", "POST", "/v1/shelves");
    item.service = w.app.ws.manifest.services[0].id.clone();
    w.app.ws.save(&item).unwrap();
    w.ready();
    w.shot("docs-entry");
    w.click_label("接口文档");
    w.ready();
    w.shot("docs-workspace");
    w.click_label("选择集合和接口");
    w.ready();
    w.shot("docs-picker");
    w.click_label("POST  创建书单");
    w.click_label("完成");
    w.ready();
    let root = w.app.ws.root.clone();
    assert!(
        read_text(&root.join("docs/sites/main.json"))
            .unwrap()
            .contains(&item.id)
    );
    w.click_label("文档源码");
    w.shortcut(Shortcut::command('a'));
    let md = format!(
        "# API 简介\n\n使用书库 API 创建书单、查询书库状态和查询借阅记录。\n\n> 首次接入时，请先在沙箱环境搜索一本书。\n\n## 常用接口\n\n<Api ref=\"{}\" />",
        item.id
    );
    w.ctx.input.text = md.clone();
    w.ready();
    assert!(w.app.library.dirty());
    w.click_label("翻译对照");
    w.ready();
    assert!(w.app.library.dirty());
    w.shortcut(Shortcut::command('s'));
    w.ready();
    assert_eq!(read_text(&root.join("docs/guides/index.md")).unwrap(), md);
    w.click_label("翻译对照");
    w.ready();
    w.click_label("英文译文");
    w.shortcut(Shortcut::command('a'));
    w.ctx.input.text = format!(
        "# API reference\n\nUse the catalog API to find books, explore authors and save reading lists.\n\n> Start by searching for a book.\n\n## Common endpoints\n\n<Api ref=\"{}\" />",
        item.id
    );
    w.ready();
    w.shot("docs-translate");
    w.tick(800);
    assert!(w.app.library.dirty());
    w.click_label("保存译文");
    w.ready();
    assert!(
        read_text(&root.join("docs/en/guides/index.md"))
            .unwrap()
            .contains("Common endpoints")
    );
    w.click_label("AI 翻译");
    w.ready();
    w.click_label("复制 AI 指令（CLI）");
    w.ready();
    assert!(
        w.clipboard
            .as_deref()
            .unwrap()
            .contains("docs get index --site main --lang en")
    );
    w.click_label("预览与导出");
    w.ready();
    w.click_label("生成本机预览");
    for _ in 0..100 {
        w.tick(15);
        if w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("复制预览地址"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    w.ready();
    w.click_label("复制预览地址");
    let url = w
        .clipboard
        .as_deref()
        .unwrap()
        .strip_prefix("http://")
        .unwrap();
    let (host, path) = url.split_once('/').unwrap();
    assert!(host.starts_with("127.0.0.1:"));
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    use std::io::{Read, Write};
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let mut html = String::new();
    stream.read_to_string(&mut html).unwrap();
    assert!(
        html.starts_with("HTTP/1.1 200")
            && !html.contains("Common endpoints")
            && html.contains("创建书单")
    );
    let raw = html
        .split_once(r#"<script id="catalog" type="application/json">"#)
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    let data: Value = serde_json::from_str(raw).unwrap();
    let key = data["pages"][0]["key"].as_str().unwrap();
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    write!(
        stream,
        "GET /{path}details/{key}.json HTTP/1.1\r\nHost: {host}\r\n\r\n"
    )
    .unwrap();
    let mut body = String::new();
    stream.read_to_string(&mut body).unwrap();
    assert!(body.contains("Common endpoints"));
    w.click_label("停止服务并释放缓存");
    w.ready();
    w.click_label("返回文档");
    w.ready();
    w.click_label("新建章节或文档");
    w.ready();
    w.click_label("新建文档");
    w.ready();
    w.click_label("中文标题");
    w.ctx.input.text = "错误处理".into();
    w.ready();
    w.click_label("英文标题");
    w.ctx.input.text = "Error handling".into();
    w.ready();
    w.click_label("完成");
    w.ready();
    let outline = read_text(&root.join("docs/sites/main.json")).unwrap();
    assert!(outline.contains("错误处理") && outline.contains("Error handling"));
    w.click_label("返回接口");
    w.ready();
    assert!(!w.app.library.open);
}

#[test]
fn docs_studio_tabs_keep_open_order_and_close_to_the_right() {
    use wingapi_app::docs::book::{Entry, Outline};

    let mut w = Window::new(1390., 855., 1., false);
    let mut tree = Outline::new("main", "使用指南");
    for i in 1..=3 {
        tree.entries.push(Entry {
            id: format!("guide_{i}"),
            kind: "page".into(),
            title: format!("指南 {i}"),
            en: String::new(),
        });
    }
    tree.save(&w.app.ws).unwrap();
    for i in 1..=3 {
        w.app
            .library
            .open_file(&w.app.ws, &format!("docs/guides/guide_{i}.md"))
            .unwrap();
    }
    w.ready();
    let tabs = |w: &Window| {
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| {
                let r = n.bounds()?;
                let title = n.value()?;
                (r.y0 < 48. && title.starts_with("指南")).then_some((title.to_owned(), r.x0 as f32))
            })
            .collect::<Vec<_>>()
    };
    let order = tabs(&w);
    assert_eq!(
        order.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(),
        ["指南 1", "指南 2", "指南 3"]
    );
    let (_, y) = w.center("关闭文档");
    w.click(order[0].1 + 5., y);
    w.ready();
    assert_eq!(tabs(&w), order);
    let (x, _) = w.center("关闭文档");
    w.click(x + order[1].1 - order[0].1, y);
    w.ready();
    assert_eq!(tabs(&w)[0].0, "指南 2");

    w.drag(w.tab_center("指南 2"), w.tab_center("指南 3"));
    assert!(w.tab_center("指南 3").0 < w.tab_center("指南 2").0);
    w.tab_menu("指南 3");
    w.click_label("固定标签");
    w.ready();
    assert!(w.tab_center("指南 3").0 < w.tab_center("简介").0);
    w.tab_menu("指南 3");
    w.click_label("取消固定");
    w.ready();
    w.drag(w.tab_center("指南 3"), w.tab_center("指南 2"));
    assert!(w.tab_center("指南 3").0 > w.tab_center("指南 2").0);
    assert!(w.ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.value() == Some("指南 2") && n.bounds().is_some_and(|r| r.y0 >= 48. && r.y0 < 94.)
    }));
}

#[test]
fn docs_studio_toolbar_reveals_a_hidden_page() {
    use wingapi_app::docs::book::{Entry, Outline};

    let mut w = Window::desktop();
    let mut tree = Outline::new("main", "使用指南");
    for i in 0..=80 {
        tree.entries.push(Entry {
            id: format!("guide_{i}"),
            kind: if i == 0 { "chapter" } else { "page" }.into(),
            title: format!("指南 {i}"),
            en: String::new(),
        });
    }
    tree.save(&w.app.ws).unwrap();
    w.app
        .library
        .open_file(&w.app.ws, "docs/guides/guide_80.md")
        .unwrap();
    w.ready();
    w.center("更多 · 指南 1");
    w.click_label("全部折叠");
    w.ready();
    w.center("更多 · 简介");
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("更多 · 指南 1"))
    );
    w.click_label("全部展开");
    w.ready();
    w.center("更多 · 指南 1");
    w.click_label("全部折叠");
    w.click_label("搜索文档或接口");
    w.ctx.input.text = "简介".into();
    w.ready();
    w.click_label("定位当前文档");
    w.ready();
    w.center("更多 · 指南 79");
    w.center("更多 · 指南 80");
}

#[test]
fn docs_picker_only_draws_visible_rows() {
    let mut w = Window::desktop();
    let service = w.app.ws.manifest.services[0].id.clone();
    for i in 0..10000 {
        let mut d = Item::new(&format!("示例{i}"), "GET", &format!("/test/{i}"));
        d.service = service.clone();
        w.app.ws.items.push(d);
    }
    w.click_label("接口文档");
    w.ready();
    w.click_label("选择集合和接口");
    w.ready();
    let count = w
        .ctx
        .accessibility()
        .nodes
        .iter()
        .filter(|(_, n)| n.label().is_some_and(|s| s.starts_with("GET  示例")))
        .count();
    assert!((1..50).contains(&count), "{count}");
    w.click_label("搜索文档或接口");
    w.ctx.input.text = "/test/9999".into();
    w.ready();
    w.center("GET  示例9999");
    w.click_label("取消");
    w.ready();
    w.click_label("返回接口");
    w.ready();
    assert!(!w.app.library.open);
}

#[test]
fn docs_studio_compact_english() {
    let mut w = Window::new(936., 625., 1., true);
    crate::language::Language::English.activate();
    w.ready();
    w.click_label("API docs");
    w.ready();
    w.click_label("Translate");
    w.ready();
    w.shot("docs-dark-english");
    w.center("English translation");
    w.click_label("Choose collections and APIs");
    w.ready();
    w.click_label("Cancel");
    w.ready();
    assert!(!w.app.ws.root.join("docs").exists());
}

#[test]
fn response_timing_tab_is_direct_and_keeps_details() {
    let mut w = Window::desktop();
    let mut response = Response {
        status: 200,
        bytes: 41984,
        protocol: "HTTP/2.0".into(),
        elapsed_ms: 523,
        ..Default::default()
    };
    let times = &mut response.timing;
    times.prepare_us = 3000;
    times.dns_us = Some(19000);
    times.connect_us = Some(76000);
    times.https = true;
    times.wait_us = 388000;
    times.body_us = 37000;
    w.app.page().res = Some(response.clone());
    w.ready();
    w.click_label("耗时");
    w.ready();
    assert_eq!(w.app.current().output, 7);
    w.shot("response-timing");
    w.click_label("详情");
    w.ready();
    assert_eq!(w.app.current().output, 4);
    w.click_label("切换为上下分屏");
    crate::language::Language::English.activate();
    w.ready();
    w.click_label("Timing");
    w.ready();
    w.shot("response-timing-en");
    assert_eq!(w.app.current().output, 7);
    let mut w = Window::new(730., 540., 1., true);
    response.timing.connect_us = None;
    response.timing.dns_us = None;
    response.redirects = 1;
    response.timing.redirect_us = 95000;
    w.app.page().res = Some(response);
    w.ready();
    w.click_label("耗时");
    w.ready();
    assert_eq!(w.app.current().output, 7);
    w.shot("response-timing-compact");
}

#[test]
fn missing_once_then_send_and_show_events() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let local = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = local.local_addr().unwrap();
    let mut w = Window::desktop();
    let mut m = w.app.ws.manifest.clone();
    m.environments.insert("Test".into(), Vars::new());
    w.app.ws.update(m).unwrap();
    w.app.ctx.environment = "Test".into();
    let h = &mut w.app.page().item.request;
    h.path = "{{baseUrl}}/events?user={{userId}}".into();
    h.headers
        .push(Field::new("Authorization", "Bearer {{token}}"));
    h.headers.push(Field::new("X-User", "{{userId}}"));
    w.ready();
    w.click_label("发送");
    w.ready();
    assert!(w.app.missing.is_some(), "{}", w.app.message);
    w.click_label("允许填写 Git 值（团队共享）");
    w.ready();
    w.shot("missing-variables");
    for (label, value) in [
        ("Git · baseUrl", format!("http://{addr}")),
        ("本地值 · userId", "alice".into()),
        ("本地值 · token", "test-key".into()),
    ] {
        w.click_label(label);
        w.ctx.input.text = value;
        w.tick(16);
    }
    let server = std::thread::spawn(move || {
        let (mut s, _) = local.accept().unwrap();
        let mut buf = [0; 4096];
        let n = s.read(&mut buf).unwrap();
        let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
        assert!(req.contains("user=alice") && req.contains("bearer test-key"));
        write!(s,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\n\r\nid: 1\nevent: delta\ndata: 你好\n\n").unwrap();
        std::thread::sleep(Duration::from_millis(160));
        write!(s, "data: [DONE]\n\n").unwrap();
    });
    w.click_label("保存并发送");
    assert!(w.app.missing.is_none(), "{}", w.app.message);
    let mut live = false;
    for _ in 0..150 {
        w.tick(16);
        if w.app.current().job.is_none() {
            break;
        }
        live |= w
            .app
            .current()
            .res
            .as_ref()
            .is_some_and(|r| r.stream.is_some());
        std::thread::sleep(Duration::from_millis(8));
    }
    let p = w.app.current();
    assert_eq!(p.error, "");
    assert!(live);
    assert_eq!(
        p.res
            .as_ref()
            .unwrap()
            .stream
            .as_ref()
            .unwrap()
            .events
            .len(),
        2
    );
    assert_eq!(w.app.ws.manifest.environments["Test"].len(), 1);
    assert_eq!(w.app.ctx.local.values["env:Test"]["token"], "test-key");
    assert!(
        !std::fs::read_to_string(w.app.ws.root.join("wingapi.yaml"))
            .unwrap()
            .contains("test-key")
    );
    server.join().unwrap();
    w.ready();
    w.shot("response-sse");
}

#[test]
fn response_context_actions_and_compare() {
    let mut w = Window::desktop();
    w.app.side = false;
    let value = json!({"code":0,"data":{"id":123,"token":"sensitive"}});
    let p = w.app.page();
    p.res = Some(Response {
        id: "one".into(),
        body: value.to_string(),
        status: 200,
        elapsed_ms: 55,
        ..Default::default()
    });
    p.pretty = serde_json::to_string_pretty(&value).unwrap();
    p.tree = Some(Arc::new(value));
    w.ready();
    let r = w
        .ctx
        .accessibility()
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("JSON 响应正文"))
        .and_then(|(_, n)| n.bounds())
        .unwrap();
    let pos = (r.x0 as f32 + 50., r.y0 as f32);
    for (y, label) in [(31., "添加断言"), (94., "提取为变量")] {
        w.ctx.input.pointer = Some((pos.0, pos.1 + y));
        w.tick(16);
        w.ctx.input.secondary = true;
        w.ready();
        w.shot("response-actions");
        w.click_label(label);
        w.ready();
    }
    let p = w.app.current();
    assert_eq!(p.item.assert, vec![json!({"target":"/code","equals":0})]);
    assert_eq!(p.item.hooks.after[0].target, "/data/token");
    assert_eq!(p.item.hooks.after[0].name, "token");
    assert!(
        !serde_json::to_string(&p.item)
            .unwrap()
            .contains("sensitive")
    );
    w.click_label("固定响应以便对比");
    let p = w.app.page();
    assert!(p.base.is_some());
    let next = json!({"code":1,"data":{"id":456,"token":"sensitive"}});
    p.res = Some(Response {
        id: "two".into(),
        body: next.to_string(),
        status: 201,
        elapsed_ms: 32,
        ..Default::default()
    });
    p.tree = Some(Arc::new(next));
    *p.view = Default::default();
    w.ready();
    w.click_label("对比");
    w.ready();
    w.shot("response-changes");
    w.center("忽略 timestamp、traceId");
}

#[test]
fn response_large_search_keeps_visible_rows_bounded() {
    let mut w = Window::desktop();
    w.app.side = false;
    let page = w.app.page();
    let row = r#"{"id":102012,"binding":"New","leaves":234,"status":"SUCCESS"},"#;
    let raw = format!("[{}{{}}]", row.repeat((1024 * 1024 - 4) / row.len()));
    let value = serde_json::from_str::<Value>(&raw).unwrap();
    page.pretty = serde_json::to_string_pretty(&value).unwrap();
    page.tree = Some(Arc::new(value));
    page.res = Some(Response {
        id: "large".into(),
        status: 200,
        bytes: raw.len() as u64,
        body: raw,
        ..Default::default()
    });
    page.find = "SUCCESS".into();
    w.ready();
    w.wait_for(|w| w.ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.label() == Some("上一个匹配")
    }));
    w.click_label("上一个匹配");
    w.ready();
    w.shot("response-large-search");
    assert!(w.ctx.accessibility().nodes.len() < 500);
    w.click_label("下一个匹配");
    w.ready();
    w.app.page().find.clear();
    w.app.page().output = 2;
    for _ in 0..100 {
        w.tick(16);
        if w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("折叠或展开"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    w.center("折叠或展开");
    assert!(w.ctx.accessibility().nodes.len() < 500);
}

#[test]
fn capture_compact_tab_can_stop_and_open_a_request() {
    use wingapi_app::capture::{Entry, Message};
    let mut w = Window::new(850., 656., 1., true);
    w.app.preferences.extensions.capture = true;
    w.ready();
    w.click_label("打开抓包");
    w.ready();
    w.click_label("开始抓包");
    w.ready();
    let log = w.app.extensions.recording().unwrap();
    log.push(
        Entry::new(
            "WingApi",
            "GET",
            "https://api.example.org/v1/shelves/8",
            200,
            25,
            Message::default(),
            Message::default(),
        )
        .unwrap(),
    );
    w.ready();
    w.shot("capture-compact");
    w.click_label("停止抓包");
    w.ready();
    assert!(!w.app.extensions.active());
    w.click_label("打开请求");
    w.ready();
    assert!(w.app.current().capture_draft);
}

#[test]
fn capture_tab_keeps_the_editor_and_filters_in_split_view() {
    use wingapi_app::capture::{Entry, Message};
    let mut w = Window::new(1440., 868., 1., false);
    let mut order = Item::new(
        "确认书单",
        "POST",
        "https://api.example.org/v1/shelves/8/confirm",
    );
    order.request.mode = "json".into();
    order.request.body = r#"{
  "shelfId": 8,
  "binding": "Art",
  "version": 2
}"#
    .into();
    let response = r#"{"shelfId":8,"state":"confirmed","total":128,"binding":"Art"}"#;
    w.app.open(order, false);
    w.app.page().res = Some(Response {
        status: 200,
        elapsed_ms: 46,
        bytes: response.len() as u64,
        body: response.into(),
        ..Default::default()
    });
    w.app.preferences.extensions.capture = true;
    w.ready();
    w.click_label("打开抓包");
    w.ready();
    w.click_label("浏览器");
    w.ready();
    w.shot("capture-browser-guide");
    w.click_label("手机");
    w.ready();
    w.shot("capture-mobile-guide");
    let path = std::mem::take(&mut w.app.page().item.request.path);
    w.bound_key(commands::Action::Send);
    w.ready();
    assert!(w.app.current().job.is_none() && !w.app.current().sent);
    w.app.page().item.request.path = path;
    w.click_label("WingApi");
    w.ready();
    w.click_label("开始抓包");
    w.ready();
    let log = w.app.extensions.recording().unwrap();
    let body = |v: &str| {
        Message::new(
            std::iter::once(("content-type", "application/json")),
            "",
            Some(v.as_bytes()),
            v.len() as u64,
        )
    };
    for (path, method, code, ms) in [
        ("profile", "GET", 200, 32),
        ("shelves", "GET", 200, 21),
        ("shelves/8", "GET", 200, 18),
        ("shelves/8/confirm", "POST", 409, 74),
        ("shelves/8", "GET", 200, 25),
        ("shelves/8/confirm", "POST", 200, 46),
    ] {
        log.push(
            Entry::new(
                "WingApi",
                method,
                &format!("https://api.example.org/v1/{path}"),
                code,
                ms,
                if method == "POST" {
                    body(&w.app.current().item.request.body)
                } else {
                    Message::default()
                },
                if code == 409 {
                    body(r#"{"error":"version_conflict"}"#)
                } else {
                    body(response)
                },
            )
            .unwrap(),
        );
    }
    w.ready();
    w.click_label("响应");
    w.ready();
    w.shot("capture-tab");
    w.bound_key(commands::Action::Tab(false));
    w.ready();
    w.center("请求地址");
    w.bound_key(commands::Action::Tab(true));
    w.ready();
    w.click_label("底部分屏");
    w.ready();
    w.shot("capture-workbench");
    w.center("请求地址");
    w.click_label("筛选抓包");
    w.ctx.input.text = "POST 409".into();
    w.ready();
    w.click_label("展开抓包");
    w.ready();
    w.center("重置筛选");
    w.click_label("重置筛选");
    w.ready();
    w.bound_key(commands::Action::Close);
    w.ready();
    assert_eq!(w.app.current().item.name, "确认书单");
    assert!(w.app.extensions.capturing());
    assert!(w.app.extensions.capture_view == extensions::CaptureView::Closed);
}

#[test]
fn capture_extension_opens_a_manual_draft_without_writing_the_project() {
    use wingapi_app::capture::{Entry, Message};
    let mut w = Window::desktop();
    assert!(!w.app.preferences.extensions.capture);
    assert!(w.app.extensions.recording().is_none());
    w.click_label("扩展");
    w.ready();
    w.click_label("启用抓包");
    w.ready();
    assert!(Preferences::load(&w.app.dir).extensions.capture);
    w.click_label("打开抓包");
    w.ready();
    w.shot("capture-empty");
    w.click_label("开始抓包");
    w.ready();
    let log = w.app.extensions.recording().unwrap();
    for (path, method, status) in [
        ("shelves", "GET", 200),
        ("shelves/8", "GET", 200),
        ("shelves/8/confirm", "POST", 409),
    ] {
        let body = br#"{"shelfId":8,"binding":"Art","token":"should-not-save"}"#;
        let req = Message::new(
            std::iter::once(("content-type", "application/json")),
            "",
            Some(body),
            body.len() as u64,
        );
        log.push(
            Entry::new(
                "WingApi",
                method,
                &format!("https://api.example.org/{path}"),
                status,
                25,
                req,
                Message::default(),
            )
            .unwrap(),
        );
    }
    w.ready();
    w.shot("capture-running");
    assert_eq!(w.app.extensions.recording().unwrap().stats().1, 3);
    w.click_label("抓包指南");
    w.ready();
    w.click_label("返回记录");
    w.ready();
    w.click_label("底部分屏");
    w.ready();
    assert!(w.app.extensions.capture_view == extensions::CaptureView::Split);
    w.shot("capture-split");
    w.click_label("收起分屏");
    w.ready();
    assert!(w.app.extensions.capture_view == extensions::CaptureView::Background);
    w.click_label("关闭抓包标签");
    w.ready();
    assert!(w.app.extensions.capture_view == extensions::CaptureView::Closed);
    assert!(w.app.extensions.capturing());
    w.click_label("抓包中");
    w.ready();
    assert!(w.app.extensions.capture_view == extensions::CaptureView::Tab);
    w.click_label("设为基准");
    w.ready();
    w.click_label("停止抓包");
    w.ready();
    assert!(!w.app.extensions.active());
    w.click_label("打开请求");
    w.ready();
    w.tick(1500);
    assert!(w.app.current().capture_draft);
    assert!(w.app.current().schedule == Schedule::Manual);
    assert!(w.app.current().item.request.body.contains("shelfId"));
    w.app.persist();
    assert!(!read_text(&w.app.session_path).unwrap().contains("shelfId"));
    assert!(w.app.ws.items.is_empty());
    w.click_label("扩展");
    w.ready();
    w.click_label("转为集合");
    for _ in 0..50 {
        w.tick(20);
        if w.app.dialog.batch.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(w.app.dialog.batch.as_ref().unwrap().items.len(), 3);
    assert!(w.app.ws.items.is_empty());
    w.ready();
    w.click_label("取消");
    w.ready();
    w.click_label("扩展");
    w.ready();
    w.click_label("管理扩展");
    w.ready();
    w.click_label("启用抓包");
    w.ready();
    assert!(w.app.testing.is_none());
    assert!(!w.app.preferences.extensions.capture);
}

#[test]
fn inactive_response_budget_preserves_active_and_drafts() {
    let mut w = Window::desktop();
    let active = w.app.active;
    for i in 0..5 {
        let mut page = Page::new(Item::new(&format!("请求 {i}"), "GET", "http://localhost/"));
        page.dirty = true;
        page.res = Some(Response {
            body: "x".repeat(8 * 1024 * 1024),
            ..Default::default()
        });
        w.app.pages.push(page);
    }
    w.app.pages[active].res = Some(Response {
        body: "active".into(),
        ..Default::default()
    });
    w.app.trim_responses();
    assert_eq!(w.app.pages[active].res.as_ref().unwrap().body, "active");
    let extra = &w.app.pages[w.app.pages.len() - 5..];
    assert!(extra.iter().all(|p| p.dirty));
    assert_eq!(extra.iter().filter(|p| p.res.is_some()).count(), 4);
}

#[test]
fn capture_streams_and_proxy_guide() {
    use wingapi_app::capture::Timeline;
    let mut w = Window::new(1320., 808., 1., false);
    let mut routes = wingapi_app::mock::Router::default();
    let data = (1..=6).map(|n| format!("event: progress\ndata: {{\"shelfId\":8,\"step\":{n},\"state\":\"processing\",\"token\":\"hidden\"}}\n\n")).collect::<String>();
    routes
        .insert(
            "GET",
            "/v1/shelves/8/events",
            200,
            "text/event-stream",
            0,
            data.into_bytes(),
        )
        .unwrap();
    let server = wingapi_app::mock::start(routes, 0).unwrap();
    w.app.open(
        Item::new(
            "书单进度",
            "GET",
            &format!("{}/v1/shelves/8/events", server.url()),
        ),
        false,
    );
    w.app.preferences.extensions.capture = true;
    w.ready();
    w.click_label("打开抓包");
    w.ready();
    w.click_label("手机");
    w.ready();
    w.click_label("上游来源");
    w.ctx.input.text = "https://api.example.org".into();
    w.ready();
    w.click_label("手机 Wi-Fi IP");
    w.ctx.input.text = "192.0.2.35".into();
    w.ready();
    w.shot("capture-p0-mobile");
    w.click_label("桌面代理");
    w.ready();
    w.click_label("开始抓包");
    for _ in 0..100 {
        w.tick(20);
        if w.ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some("复制地址")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    w.ready();
    w.center("复制地址");
    w.shot("capture-p0-proxy");
    w.click_label("停止抓包");
    w.ready();
    w.click_label("WingApi");
    w.ready();
    w.click_label("开始抓包");
    w.ready();
    let log = w.app.extensions.recording().unwrap();
    w.bound_key(commands::Action::Tab(false));
    w.ready();
    w.click_label("发送");
    for _ in 0..150 {
        w.tick(25);
        if log.stats().0 >= 7 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(log.rows("sse").len(), 6);
    w.click_label("抓包中");
    w.ready();
    w.click_label("筛选抓包");
    w.ctx.input.text = "SSE".into();
    w.ready();
    w.center("同一连接");
    w.shot("capture-p0-sse");
    w.click_label("重置筛选");
    w.ready();
    let mut ws =
        Timeline::new(&log, "WingApi", "wss://api.example.org/v1/notifications", 101).unwrap();
    for (sent, ms, text) in [
        (true, 17, r#"{"subscribe":"shelves"}"#),
        (false, 29, r#"{"subscribed":true}"#),
        (false, 117, r#"{"shelfId":8,"state":"open"}"#),
        (true, 126, r#"{"ack":8}"#),
        (
            false,
            163,
            r#"{"shelfId":8,"state":"confirmed","binding":"Art","leaves":128}"#,
        ),
    ] {
        ws.websocket(sent, ms, Some(text.as_bytes()), text.len());
    }
    w.click_label("筛选抓包");
    w.ctx.input.text = "WS".into();
    w.ready();
    w.click_label("同一连接");
    w.ready();
    w.shot("capture-p0-ws");
    w.click_label("暂停跟随");
    w.ready();
    w.click_label("跟随最新");
    w.ready();
    w.center("暂停跟随");
    w.click_label("停止抓包");
    w.ready();
    ws.websocket(true, 180, Some(b"{}"), 2);
    assert_eq!(log.rows("ws").len(), 5);
    server.stop();
}

#[test]
fn request_console_keeps_only_the_current_tab_and_filters_visible_rows() {
    let mut w = Window::desktop();
    let page = w.app.page();
    page.item.name = "创建书单".into();
    page.item.request.path = "https://example.test/shelves".into();
    page.item.request.method = "POST".into();
    page.item.hooks.before.push(Step {
        kind: "script".into(),
        value: "const leaves = 100;\nconsole.log('leaves =', leaves);".into(),
        ..Default::default()
    });
    page.step_open[0] = Some(0);
    w.click_label("脚本");
    w.ready();
    let lines = vec![
        "LOG  leaves = 100".into(),
        "通过  前置 1 · 自定义脚本".into(),
        "INFO  shelf created".into(),
        "WARN  mock response".into(),
        "ERROR  invalid status".into(),
        "失败  后置 1 · 断言 · status 断言不通过".into(),
    ];
    w.app.page().console = editor::Console::new(lines);
    w.click_label("控制台");
    w.ready();
    assert_eq!(w.app.current().output, 5);
    w.shot("request-console");
    let lines = (0..190).map(|i| format!("DEBUG  item-{i}")).collect();
    w.app.page().console.as_mut().unwrap().append(lines);
    w.ready();
    let count = w.ctx.accessibility().nodes.iter()
        .filter(|(_, n)| n.label().or(n.value()).is_some_and(|s| s.starts_with("DEBUG")))
        .count();
    assert!((1..40).contains(&count), "可见日志行数 {count}");
    w.app.page().find = "leaves".into();
    w.ready();
    w.click_label("复制控制台内容");
    assert_eq!(w.clipboard.as_deref(), Some("LOG  leaves = 100"));
    w.app.page().console.as_mut().unwrap().append(vec!["INFO  leaves = 200".into()]);
    w.ready();
    w.click_label("复制控制台内容");
    assert_eq!(w.clipboard.as_deref(), Some("LOG  leaves = 100\nINFO  leaves = 200"));
    w.app.open(Item::new("另一接口", "GET", "/other"), true);
    assert!(w.app.current().console.is_none());
    w.app.go(0);
    assert!(w.app.current().console.is_some());
    w.ready();
    w.click_label("清空控制台");
    assert!(w.app.current().console.is_none());
    w.app.page().console = editor::Console::new(vec!["LOG  关闭后释放".into()]);
    w.app.close_pages(&[0]);
    assert!(w.app.closed.last().unwrap().console.is_none());
}

#[test]
fn console_shows_preparation_failure_without_sending_or_committing() {
    let mut w = Window::desktop();
    let item = &mut w.app.page().item;
    item.request.path = "http://127.0.0.1:1/shelves".into();
    item.hooks.before = vec![
        Step {
            name: "leaves".into(),
            scope: "global".into(),
            value: "100".into(),
            ..Default::default()
        },
        Step {
            kind: "header".into(),
            name: "X-Shelf".into(),
            value: "{{missing_shelf}}".into(),
            ..Default::default()
        },
    ];
    w.ready();
    w.click_label("发送");
    let until = Instant::now() + Duration::from_secs(5);
    while w.app.preparing.is_some() {
        assert!(Instant::now() < until);
        w.tick(16);
    }
    w.ready();
    assert!(!w.app.current().sent);
    assert!(!w.app.ctx.local.values.contains_key(""));
    w.click_label("控制台");
    w.ready();
    w.click_label("复制控制台内容");
    let lines = w.clipboard.as_deref().unwrap();
    assert!(lines.contains("通过  前置 1") && lines.contains("失败  前置 2"), "{lines}");
    assert!(!serde_json::to_string(&w.app.state.history).unwrap().contains("前置 1"));
}

#[test]
#[ignore = "手动对比不同渲染版本的工作区帧耗时"]
fn workspace_render_sample() {
    let mut w = Window::desktop();
    w.app.page().res = Some(Response {
        status: 200,
        protocol: "HTTP/2".into(),
        ..Default::default()
    });
    w.ready();
    let mut samples = Vec::with_capacity(300);
    for frame in 0..330 {
        w.app.page().res.as_mut().unwrap().elapsed_ms = frame;
        let start = Instant::now();
        w.tick(16);
        if frame >= 30 {
            samples.push(start.elapsed().as_micros());
        }
    }
    samples.sort_unstable();
    println!("300 帧，P50 {} µs，P95 {} µs", samples[149], samples[284]);
}

#[test]
fn live_protocol_panels_switch_and_close() {
    let mut w = Window::desktop();
    w.open_protocol("SSE");
    w.center("SSE 地址");
    w.shot("sse");
    for (name, control) in [("Socket.IO", "事件名称"), ("MQTT", "订阅主题")] {
        w.click_label(name);
        w.ready();
        w.center(control);
        w.shot(name);
    }
    w.click_label("返回工作区");
    w.ready();
    assert!(w.app.protocols.is_none());
    let mut w = Window::new(730., 540., 1., true);
    w.ctx.set_title_bar_insets(TitleBarInsets::new(0., 142., 32.));
    w.ready();
    w.open_protocol("MQTT");
    w.center("发布主题");
    let (x, _) = w.center("返回工作区");
    assert!(x < 730. - 142.);
    w.shot("mqtt-compact");
}

#[test]
fn sse_panel_receives_before_eof_and_cancels_without_history() {
    use std::{
        io::{ErrorKind, Read, Write},
        net::TcpListener,
    };
    let local = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = local.local_addr().unwrap();
    let mut w = Window::desktop();
    w.open_protocol("SSE");
    w.click_label("SSE 地址");
    w.ctx.input.text = format!("http://{addr}/events");
    w.tick(16);
    let server = std::thread::spawn(move || {
        let (mut stream, _) = local.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = [0; 4096];
        let mut n = 0;
        while !buf[..n].ends_with(b"\r\n\r\n") {
            let read = stream.read(&mut buf[n..]).unwrap();
            assert!(read > 0);
            n += read;
        }
        assert!(String::from_utf8_lossy(&buf[..n])
            .to_ascii_lowercase()
            .contains("accept: text/event-stream"));
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nevent: update\ndata: hello\n\n").unwrap();
        match stream.read(&mut buf) {
            Ok(0) => {}
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted) => {}
            other => panic!("事件流未断开 {other:?}"),
        }
    });
    w.click_label("连接");
    for _ in 0..150 {
        w.tick(16);
        if w.ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some("hello")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    w.center("hello");
    w.click_label("断开");
    w.ready();
    w.center("连接");
    server.join().unwrap();
    assert!(w.app.state.history.is_empty());
}

#[test]
fn tab_motion_settles_and_respects_disabled_motion() {
    for enabled in [true, false] {
        let mut w = Window::desktop();
        if !enabled {
            let mut t = *w.ctx.theme();
            t.motion = 0.;
            w.ctx.set_theme(t);
            w.ready();
        }
        w.app.open(Item::new("A", "GET", "/a"), false);
        w.ready();
        w.app.open(Item::new("B", "GET", "/b"), false);
        w.tick(16);
        let start = w.tab_center("B");
        w.ready();
        let end = w.tab_center("B");
        assert_eq!(start.1 > end.1, enabled, "{start:?} {end:?}");
        w.app.close(0);
        w.tick(16);
        let moving = w.tab_center("B");
        w.ready();
        let settled = w.tab_center("B");
        assert_eq!(moving.0 > settled.0, enabled, "{moving:?} {settled:?}");
        assert_eq!(w.app.current().item.name, "B");
        w.tick(16);
        assert_eq!(w.tab_center("B"), settled);
    }
}

#[test]
fn rapid_folder_toggle_keeps_one_target_and_stops_repainting() {
    let mut w = Window::desktop();
    let mut item = Item::new("查找书籍", "GET", "/books");
    item.service = w.app.ws.manifest.services[0].id.clone();
    w.app.ws.save(&item).unwrap();
    w.ready();
    let arrow = w.center("展开或折叠");
    for closed in [true, false, true, false] {
        w.click(arrow.0, arrow.1);
        assert_eq!(w.app.collapsed.contains(&item.service), closed);
        assert_eq!(w.center("展开或折叠"), arrow);
    }
    w.ctx.input.pointer = None;
    w.ready();
    assert_eq!(w.app.sidebar.matches, [0]);
    w.ctx.input.time = Some(w.time + Duration::from_millis(16));
    assert!(!w.ctx.frame(&mut w.target, &mut w.app).repaint);
}

#[test]
fn workspace_testing_shares_explicit_steps_and_previews() {
    let mut w = Window::desktop();
    let mut routes = wingapi_app::mock::Router::default();
    routes.insert("GET", "/orders", 200, "application/json", 0, b"{}".to_vec()).unwrap();
    let server = wingapi_app::mock::start(routes, 0).unwrap();
    let mut manifest = w.app.ws.manifest.clone();
    let collection = Collection::new("订单服务");
    let id = collection.id.clone();
    manifest.services.push(collection);
    w.app.ws.update(manifest).unwrap();
    for (name, method, path) in [
        ("查询订单列表","GET","/orders"),
        ("查询订单详情","GET","/orders/{id}"),
        ("查询物流信息","GET","/orders/{id}/shipping"),
        ("创建订单","POST","/orders"),
        ("取消订单","POST","/orders/{id}/cancel"),
    ] {
        let mut item = Item::new(name,method,&format!("{}{path}", server.url()));
        item.service = id.clone();
        w.app.ws.save(&item).unwrap();
    }
    w.ready();
    w.click_label("更多 · 订单服务");
    w.ready();
    w.click_label("自动化测试");
    w.ready();
    w.click_label("查询订单列表");
    w.ready();
    w.shot("testing-functional");
    w.click_label("复制 CLI 命令");
    w.ready();
    assert!(w.clipboard.as_deref().unwrap().contains("--max-runs 1 "));
    w.click_label("性能测试");
    w.ready();
    w.click_label("阶梯加压");
    w.ready();
    w.shot("testing-stages");
    w.click_label("复制 CLI 命令");
    w.ready();
    let cmd = w.clipboard.as_deref().unwrap();
    assert!(cmd.contains("load --plan -") && cmd.contains("--stages"));
    assert!(!cmd.contains("--confirm-test"));
    w.click_label("预览压测");
    w.ready();
    w.center("开始压测");
    assert_eq!(server.counts().1, 0);
    w.click_label("修改参数");
    w.ready();
    w.click_label("功能测试");
    w.ready();
    w.click_label("预览测试");
    w.ready();
    assert_eq!(server.counts().1, 0);
    w.click_label("已核对目标，仅用于已授权的测试环境");
    w.ready();
    w.click_label("开始测试");
    w.wait_for(|_| server.counts().1 > 0);
    assert_eq!(server.counts().1, 1);
}
