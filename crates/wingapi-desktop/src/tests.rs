//! 使用 CPUI 内存画布重放交互，不驱动用户的桌面或真实业务环境。
use super::*;
use cpui::{Context, Offscreen, TitleBarInsets};
use std::time::{Duration, Instant};

struct Window {
    app: Studio,
    ctx: Context,
    target: Offscreen,
    time: Instant,
}
impl Window {
    fn new(w: f32, h: f32, dpi: f32, dark: bool) -> Self {
        let mut ctx = Context::new(theme(dark));
        ctx.set_title_bar_insets(TitleBarInsets::new(78., 0., 28.));
        ctx.set_window_focused(true);
        Self {
            app: Studio::new(None),
            ctx,
            target: Offscreen::new(w, h, dpi).unwrap(),
            time: Instant::now(),
        }
    }
    fn tick(&mut self, ms: u64) {
        self.time += Duration::from_millis(ms);
        self.ctx.input.time = Some(self.time);
        self.ctx.frame(&mut self.target, &mut self.app);
    }
    fn ready(&mut self) {
        for _ in 0..7 {
            self.tick(40);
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

#[test]
#[ignore = "生成本地预览图"]
fn screenshots() {
    for (name, width, height, dpi, dark) in [
        ("light", 1190., 762., 1., false),
        ("dark", 1190., 762., 1., true),
        ("narrow", 730., 540., 1., false),
        ("retina", 1100., 740., 2., false),
    ] {
        let mut win = Window::new(width, height, dpi, dark);
        win.ready();
        win.shot(name);
        if name == "light" || name == "dark" {
            win.click_label("发送");
            win.settle_request();
            win.ctx.input.pointer = None;
            win.ready();
            win.shot(&format!("sent-{name}"));
        }
        if name == "light" {
            win.app.projects[0].open(5);
            win.ready();
            win.shot("grid");
            win.app.side = false;
            win.ready();
            win.shot("hidden");
        }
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
    fn key(&mut self, key: Key) {
        self.ctx.input.push_key(key);
        self.tick(18);
    }
    fn shortcut(&mut self, shortcut: Shortcut) {
        self.ctx.input.push_shortcut(shortcut);
        self.tick(16);
    }
    fn active(&self) -> &model::Draft {
        let p = &self.app.projects[self.app.project];
        &p.docs[p.active.unwrap()]
    }
    fn settle_request(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(4);
        while self.active().running() {
            std::thread::sleep(Duration::from_millis(5));
            self.tick(15);
            assert!(Instant::now() < deadline, "本机请求没有结束");
        }
    }
}

#[test]
fn chinese_input_undo_and_ime_guard() {
    let mut w = Window::desktop();
    w.click_label("参数值 1");
    w.key(Key::SelectAll);
    w.ctx.input.preedit = "tushu".into();
    w.shortcut(Shortcut::command(Key::Enter));
    assert_eq!(w.active().generation, 0);
    w.ctx.input.preedit.clear();
    w.ctx.input.text = "图书🚀".into();
    w.tick(16);
    assert_eq!(w.active().rows[0].value, "图书🚀");
    w.key(Key::Undo);
    assert_eq!(w.active().rows[0].value, "10001");
    w.key(Key::Redo);
    assert_eq!(w.active().rows[0].value, "图书🚀");
    w.shortcut(Shortcut::command(Key::Enter));
    w.settle_request();
    assert!(
        w.active()
            .response
            .as_ref()
            .unwrap()
            .preview
            .contains("图书🚀")
    );
    assert_eq!(w.active().generation, 1);
}

#[test]
fn sidebar_tabs_and_splitter() {
    let mut w = Window::desktop();
    w.click(94., 142.);
    assert_eq!(w.active().path, wingapi_domain::PROFILE);
    w.click(360., 25.);
    assert_eq!(w.active().path, wingapi_domain::PAGE);
    w.click(412., 25.);
    assert_eq!(w.app.projects[0].tabs, vec![1]);
    w.click_label("收起侧栏  ⌘B");
    w.ready();
    assert!(!w.app.side);
    w.click_label("展开侧栏  ⌘B");
    w.ready();
    assert!(w.app.side);
    let split = w.app.split[0];
    w.ctx.input.pointer = Some((706., 340.));
    w.tick(16);
    w.ctx.input.down = true;
    w.ctx.input.pressed = true;
    w.tick(16);
    w.ctx.input.pointer = Some((758., 340.));
    w.tick(16);
    w.ctx.input.down = false;
    w.ctx.input.released = true;
    w.tick(16);
    assert!((w.app.split[0] - split - 52.).abs() < 2.);
}

#[test]
fn large_grid_edit_and_navigation() {
    let mut w = Window::desktop();
    w.click(103., 261.);
    w.ready();
    assert_eq!(w.active().rows.len(), 10_000);
    w.click_label("参数值 1");
    w.key(Key::SelectAll);
    w.ctx.input.text = "第一行".into();
    w.tick(16);
    w.click_label("跳到末行");
    w.ready();
    w.click_label("参数值 10000");
    w.key(Key::SelectAll);
    w.ctx.input.text = "末行".into();
    w.tick(16);
    assert_eq!(w.active().rows[9999].value, "末行");
    w.click_label("跳到首行");
    w.ready();
    assert_eq!(w.active().rows[0].value, "第一行");
    let n = w.ctx.accessibility().nodes.len();
    assert!(n < 500, "可访问性节点应限制在可视区，实测 {n}");
    w.center("参数值 1");
}

#[test]
fn window_sizes_and_accessible_controls() {
    for (width, height, scale) in [(730., 540., 1.), (1100., 740., 2.)] {
        let mut w = Window::new(width, height, scale, true);
        w.ready();
        for label in [
            "本机请求路径",
            "发送",
            "参数名 1",
            "兼容样本",
            "关闭标签  ⌘W",
        ] {
            let (x, y) = w.center(label);
            assert!(x > 0. && x < width * scale && y > 0. && y < height * scale);
        }
        let snap = w.target.snapshot();
        assert_eq!(snap.width, (width * scale) as u32);
        assert_eq!(snap.height, (height * scale) as u32);
    }
}

#[test]
fn button_executes_and_cancels_stream() {
    let mut w = Window::desktop();
    w.click(106., 214.);
    assert_eq!(w.active().path, wingapi_domain::STREAM);
    w.click_label("发送");
    assert!(w.active().running());
    let start = Instant::now();
    while w.active().response.is_none() {
        w.tick(25);
        assert!(start.elapsed() < Duration::from_secs(2));
    }
    w.click_label("取消");
    w.settle_request();
    assert_eq!(w.active().failure.as_deref(), Some("已取消"));
    assert!(w.active().response.as_ref().unwrap().bytes > 0);
}

#[test]
fn buttons_and_shortcuts_respect_local_scope() {
    let mut w = Window::desktop();
    w.click_label("本机请求路径");
    w.key(Key::SelectAll);
    w.ctx.input.text = "https://example.invalid".into();
    w.tick(15);
    w.click_label("发送");
    assert!(!w.active().running());
    assert!(w.active().failure.as_ref().unwrap().contains("本机"));
    w.shortcut(Shortcut::command('t'));
    assert_eq!(w.active().path, wingapi_domain::ECHO);
    w.click_label("发送");
    w.settle_request();
    let reference = wingapi_app::example(&w.active().request());
    assert_eq!(w.active().response.as_ref().unwrap().preview, reference);
    w.shortcut(Shortcut::command('w'));
    assert_eq!(w.app.projects[0].tabs.len(), 2);
}

#[test]
fn grid_retains_selection_after_scroll() {
    let mut w = Window::desktop();
    w.app.projects[0].open(5);
    w.ready();
    w.click_label("参数值 1");
    w.key(Key::SelectAll);
    w.ctx.input.scroll = 2040.;
    w.ready();
    w.center("参数值 61");
    w.ctx.input.scroll = -2040.;
    w.ready();
    w.center("参数值 1");
    w.ctx.input.text = "替换选区".into();
    w.tick(16);
    assert_eq!(w.active().rows[0].value, "替换选区");
}

#[test]
fn motion_and_dialog() {
    let mut w = Window::desktop();
    let before = w.center("本机请求路径").0;
    assert!((motion(SLIDE_MS).easing.at(0.5) - 0.875).abs() < 0.001);
    w.shortcut(Shortcut::command('b'));
    w.tick(32);
    let during = w.center("本机请求路径").0;
    w.ready();
    let after = w.center("本机请求路径").0;
    assert!(
        before > during && during > after,
        "{before} {during} {after}"
    );
    w.shortcut(Shortcut::command('b'));
    w.ready();
    w.click_label("兼容样本");
    w.ready();
    w.shortcut(Shortcut::command(Key::Enter));
    assert_eq!(w.active().generation, 0);
    w.click_label("重新校验");
    assert!(w.app.samples.is_ok());
    w.click_label("完成");
}

#[test]
fn restore_and_empty_project() {
    let mut w = Window::desktop();
    w.app.restore = Some((1, None));
    w.ready();
    w.click_label("恢复位置");
    w.ready();
    assert_eq!(w.app.project, 1);
    assert!(w.app.projects[1].active.is_none());
    w.click_label("新建请求");
    assert_eq!(w.active().path, wingapi_domain::ECHO);
}

#[test]
fn large_response_preview() {
    let mut w = Window::desktop();
    w.app.projects[0].open(4);
    w.ready();
    w.click_label("发送");
    w.settle_request();
    w.ready();
    let out = w.active().response.as_ref().unwrap();
    assert_eq!(out.bytes, wingapi_domain::LARGE_BYTES);
    assert_eq!(out.preview.len(), wingapi_domain::PREVIEW_LIMIT);
    assert!(w.ctx.accessibility().nodes.len() < 500);
}

#[test]
#[ignore = "在发布配置下采样帧耗时"]
fn frame_baseline() {
    for dpi in [1., 2.] {
        let mut w = Window::new(1190., 762., dpi, false);
        w.app.projects[0].open(5);
        w.ready();
        w.ctx.input.pointer = Some((548., 320.));
        let mut times = Vec::new();
        for _ in 0..200 {
            w.ctx.input.scroll = 34.;
            let start = Instant::now();
            w.tick(16);
            times.push(start.elapsed().as_micros());
        }
        w.center("参数值 201");
        println!("scale={dpi} frames_us={times:?}");
        times.sort_unstable();
        println!(
            "scale={dpi} p50_us={} p95_us={} max_us={}",
            times[99], times[189], times[199]
        );
    }
}

#[test]
fn search_by_path() {
    let mut w = Window::desktop();
    w.shortcut(Shortcut::command('k'));
    w.ready();
    w.ctx.input.text = "/demo/library/profile".into();
    w.tick(16);
    assert_eq!(w.app.projects[0].query, "/demo/library/profile");
    w.key(Key::Enter);
    assert_eq!(w.active().path, wingapi_domain::PROFILE);
    w.key(Key::Escape);
    assert!(w.app.view == View::Files);
}
