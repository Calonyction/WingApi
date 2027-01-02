//! 应用偏好只保存在本机。拖动分隔线时只在松开后写入。
use super::*;
use crate::language::Language;
use cpui::{Color, Options};

mod fonts;
pub(super) use fonts::{editor_theme, with_editor};

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    System,
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Accent {
    #[default]
    Orange,
    Blue,
    Cyan,
    Green,
    Violet,
    Pink,
    Slate,
}
impl Accent {
    fn theme(self, dark: bool) -> cpui::Theme {
        let base = theme(dark);
        let color = match self {
            Self::Orange => return base,
            Self::Blue if dark => DARK_BLUE,
            Self::Blue => 0x2b66d2,
            Self::Cyan => 0x087e9b,
            Self::Green => 0x16805f,
            Self::Violet => 0x7955cb,
            Self::Pink => 0xcc416b,
            Self::Slate => 0x546378,
        };
        base.with_accent(Color::hex(color))
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    mode: Mode,
    accent: Accent,
    language: Language,
    pub auto_save: bool,
    pub check_updates: bool,
    pub timeout_ms: u64,
    fonts: fonts::Fonts,
    pub vertical: bool,
    pub trace: bool,
    pub extensions: extensions::Enabled,
    pub certificates: bool,
    pub sidebar_width: f32,
    pub split: [f32; 2],
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            accent: Accent::default(),
            language: Language::default(),
            auto_save: true,
            check_updates: true,
            timeout_ms: 0,
            fonts: Default::default(),
            trace: true,
            vertical: false,
            extensions: Default::default(),
            certificates: true,
            sidebar_width: SIDE,
            split: [428., 254.],
        }
    }
}
impl Preferences {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("preferences.json");
        let mut prefs: Self = read_text(&path)
            .ok()
            .and_then(|s| {
                // 沿用旧版扩展开关，防止升级时意外启用已停用的本机证书。
                let mut data: Value = serde_json::from_str(&s).ok()?;
                if data.get("certificates").is_none()
                    && let Some(on) = data["extensions"]["certs"].as_bool()
                {
                    data["certificates"] = json!(on);
                }
                if data.get("trace").is_none()
                    && let Some(on) = data["extensions"]["trace"].as_bool()
                {
                    data["trace"] = json!(on);
                }
                serde_json::from_value(data).ok()
            })
            .unwrap_or_else(|| Self {
                // 已有配置不可读时不自动启用自定义信任根或客户端身份。
                certificates: matches!(path.try_exists(), Ok(false)),
                ..Self::default()
            });
        prefs.timeout_ms = prefs.timeout_ms.min(3_600_000);
        prefs.fonts.normalize();
        prefs.language.activate();
        prefs
    }
    fn appearance(self) -> Appearance {
        match self.mode {
            Mode::System => Appearance::System,
            Mode::Light => Appearance::Light,
            Mode::Dark => Appearance::Dark,
        }
    }
    pub(super) fn themes(self) -> [cpui::Theme; 2] {
        [false, true].map(|dark| {
            self.accent.theme(dark).with_font_size(self.fonts.ui_size as f32)
        })
    }
}
impl Desktop {
    pub(crate) fn options(&self, options: Options) -> Options {
        let prefs = self
            .desk
            .as_ref()
            .map(|d| d.preferences)
            .unwrap_or_else(|_| {
                Session::directory()
                    .map_or_else(Preferences::default, |dir| Preferences::load(&dir))
            });
        let [light, dark] = prefs.themes();
        options
            .fonts(prefs.fonts.startup())
            .themes(light, dark)
            .appearance(prefs.appearance())
            .locale(prefs.language.locale())
    }
}

const HEADER: f32 = 46.;
const CONTENT: f32 = 680.;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Page {
    #[default]
    General,
    Appearance,
    Keys,
    Scripts,
    Extensions,
    Certificates,
    Proxy,
    Cookies,
    Ai,
    About,
}

#[derive(Default)]
pub(super) struct Panel {
    page: Page,
    query: String,
    editor: shortcuts::Editor,
    font_preview: fonts::Preview,
    proxy: Option<Box<proxy_settings::Editor>>,
    cookie_env: Option<String>,
    scripts: Option<Box<tools::Panel>>,
    ai: Option<Box<Form>>,
}

impl Page {
    const ALL: [Self; 10] = [
        Self::General,
        Self::Appearance,
        Self::Keys,
        Self::Scripts,
        Self::Certificates,
        Self::Proxy,
        Self::Cookies,
        Self::Ai,
        Self::Extensions,
        Self::About,
    ];

    fn label(self) -> &'static str {
        tr(match self {
            Self::General => "常规",
            Self::Appearance => "外观",
            Self::Keys => "快捷键",
            Self::Scripts => "脚本",
            Self::Extensions => "扩展",
            Self::Certificates => "证书",
            Self::Proxy => "代理",
            Self::Cookies => "Cookie",
            Self::Ai => "AI 接入",
            Self::About => "关于",
        })
    }

    fn matches(self, query: &str) -> bool {
        let terms: &[&str] = match self {
            Self::General => &[
                "常规",
                "界面",
                "请求与用例",
                "语言",
                "English",
                "简体中文",
                "自动保存",
                "默认请求超时",
                "永不超时",
                "停止编辑后自动保存接口、用例和文档",
            ],
            Self::Appearance => &[
                "外观",
                "主题",
                "主题色",
                "字体",
                "字号",
                "界面字号",
                "编辑器字号",
                "界面字体",
                "编辑器字体",
                "跟随系统",
                "浅色",
                "深色",
                "深橙红",
                "蓝色",
                "青色",
                "绿色",
                "紫色",
                "玫红",
                "灰蓝",
            ],
            Self::Keys => &["快捷键", "搜索操作或快捷键"],
            Self::Scripts => &["脚本", "脚本依赖", "依赖管理", "JS", "npm", "CommonJS", "UMD"],
            Self::Extensions => &["扩展"],
            Self::Ai => &["AI 接入", "安装 CLI", "命令行", "WingApi Skill", "安装到 Claude Code", "安装 MCP 到 Codex", "手动配置", "检测连接", "应用授权"],
            Self::Certificates => &["证书", "证书管理", "CA 证书", "客户端证书", "客户端私钥", "TLS", "mTLS", "P12", "PFX"],
            Self::Proxy => &["代理", "系统代理", "自定义代理", "绕过代理", "代理认证", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "环境变量", "直连"],
            Self::Cookies => &["Cookie", "Cookie 管理", "自动保存并回传同源 Cookie", "清空 Cookie"],
            Self::About => &["关于", "WingApi", "版本", "检查更新", "启动时自动检查更新", "项目目录", "设置目录"],
        };
        terms
            .iter()
            .any(|name| shortcuts::matches_name(name, query))
            || match self {
                Self::Extensions => extensions::matches_setting(query),
                Self::Keys => commands::COMMANDS
                    .iter()
                    .any(|(_, name, _, _)| shortcuts::matches_name(name, query)),
                _ => false,
            }
    }
}

pub(super) fn card_color(t: cpui::Theme) -> Color {
    t.surface
        .mix(t.foreground, if t.is_dark() { 0.052 } else { 0.042 })
}

pub(super) fn group(ui: &mut Ui<'_>, title: &str, body: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    ui.column().w_fill().gap(6).children(|ui| {
        if !title.is_empty() {
            ui.text(tr(title)).text_sm().text_color(dim(t));
        }
        ui.column()
            .w_fill()
            .rounded(12)
            .bg(card_color(t))
            .px(14)
            .children(body);
    });
}

pub(super) fn row(ui: &mut Ui<'_>, label: &str, detail: &str, controls: impl FnOnce(&mut Ui<'_>)) {
    ui.row()
        .w_fill()
        .h(if detail.is_empty() { 44 } else { 54 })
        .gap(10)
        .items_center()
        .children(|ui| {
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text(tr(label)).w_fill().truncate();
                if !detail.is_empty() {
                    ui.text(detail)
                        .text_sm()
                        .muted()
                        .w_fill()
                        .truncate()
                        .tooltip(detail);
                }
            });
            controls(ui);
        });
}

fn general(ui: &mut Ui<'_>, prefs: &mut Preferences) {
    group(ui, "界面", |ui| {
        row(ui, "语言", "", |ui| {
            ui.radio_group(&mut prefs.language)
                .horizontal()
                .aria_label(tr("语言"))
                .children(|s| {
                    s.item(Language::Chinese, "简体中文");
                    s.item(Language::English, "English");
                });
        });
    });
    group(ui, "请求与用例", |ui| {
        let desc = tr("停止编辑后自动保存接口、用例和文档");
        row(ui, "自动保存", desc, |ui| {
            ui.switch(&mut prefs.auto_save, "").aria_label(desc);
        });
        line(ui);
        row(ui, "默认请求超时", tr("仅用于新建的 HTTP 请求，0 表示永不超时"), |ui| {
            ui.number_input(&mut prefs.timeout_ms, 0..=3_600_000)
                .no_steppers()
                .w(108)
                .aria_label(tr("默认请求超时"));
            ui.text("ms").muted();
        });
    });
}

fn appearance(ui: &mut Ui<'_>, prefs: &mut Preferences, preview: &mut fonts::Preview) {
    group(ui, "主题", |ui| {
        row(ui, "外观模式", "", |ui| {
            ui.radio_group(&mut prefs.mode)
                .horizontal()
                .aria_label(tr("外观模式"))
                .children(|s| {
                    s.item(Mode::System, tr("跟随系统"));
                    s.item(Mode::Light, tr("浅色"));
                    s.item(Mode::Dark, tr("深色"));
                });
        });
        line(ui);
        row(ui, "主题色", "", |ui| {
            for (color, label) in [
                (Accent::Orange, tr("深橙红")),
                (Accent::Blue, tr("蓝色")),
                (Accent::Cyan, tr("青色")),
                (Accent::Green, tr("绿色")),
                (Accent::Violet, tr("紫色")),
                (Accent::Pink, tr("玫红")),
                (Accent::Slate, tr("灰蓝")),
            ] {
                let mut t = ui
                    .theme()
                    .with_accent(color.theme(ui.theme().is_dark()).accent);
                t.radius = 15.;
                if prefs.accent != color {
                    t.accent_foreground = t.accent;
                }
                ui.with_theme(t, |ui| {
                    if ui
                        .button(label)
                        .icon(I::Check)
                        .icon_only()
                        .primary()
                        .tooltip(label)
                        .clicked()
                    {
                        prefs.accent = color;
                    }
                });
            }
        });
    });
    prefs.fonts.show(ui, preview);
}

fn about(ui: &mut Ui<'_>, desk: &mut Desk) {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    };
    let version = format!("{} {} ({arch})", tr("版本"), env!("CARGO_PKG_VERSION"));
    group(ui, "", |ui| {
        ui.column().w_fill().h(164).center().gap(9).children(|ui| {
            // 使用应用图标 assets/WingApi.svg 的纸飞机路径，按逻辑像素绘制。
            ui.column()
                .w(58)
                .h(58)
                .rounded(14)
                .bg(Color::hex(0xffffff))
                .center()
                .children(|ui| {
                    ui.canvas(58, 58).paint(|p| {
                        let mut mark = cpui::Path::new();
                        mark.move_to(7.6, 27.9)
                            .quad_to(11.5, 24.5, 16., 25.)
                            .quad_to(27.9, 12.7, 47., 11.)
                            .line_to(30.1, 27.3)
                            .line_to(50.4, 34.)
                            .line_to(34., 34.)
                            .line_to(42.5, 45.9)
                            .cubic_to(30.7, 38., 17.7, 43.1, 12.1, 30.7)
                            .close();
                        p.fill_path(&mark, cpui::FillRule::NonZero, Color::hex(0xff4d28));
                    });
                });
            ui.text("WingApi").text_size(20);
            ui.text(&version).muted();
        });
    });
    group(ui, "", |ui| {
        row(ui, "启动时自动检查更新", "", |ui| {
            ui.switch(&mut desk.preferences.check_updates, "").aria_label(tr("启动时自动检查更新"));
        });
        line(ui);
        desk.updates.settings(ui);
    });
    let (dir, project) = (&desk.dir, &desk.ws.root);
    group(ui, "本机数据", |ui| {
        for (i, (label, path)) in [("设置目录", dir), ("项目目录", project)]
            .into_iter()
            .enumerate()
        {
            if i > 0 {
                line(ui);
            }
            let value = path.display().to_string();
            row(ui, label, &value, |ui| {
                if tool(ui, I::Copy, &translated!("复制{}", "Copy {}", tr(label))) {
                    ui.copy_text(&value);
                }
            });
        }
    });
}

impl Panel {
    fn navigation(&mut self, ui: &mut Ui<'_>, width: f32, find: bool, clear: bool) -> bool {
        let mut t = ui.theme();
        let background = card_color(t);
        t.row_height = 28.;
        t.radius_sm = 8.;
        t.muted = background.mix(t.foreground, if t.is_dark() { 0.08 } else { 0.05 });
        t.muted_foreground = t.foreground;
        let mut found = false;
        let mut changed = clear;
        if clear {
            self.query.clear();
        }
        ui.column()
            .w(width)
            .h_fill()
            .px(7)
            .bg(background)
            .children(|ui| {
                ui.row().w_fill().h(HEADER).drag_window().children(|_| {});
                ui.row()
                    .w_fill()
                    .h(28)
                    .px(7)
                    .gap(5)
                    .items_center()
                    .bg(t.muted)
                    .rounded(7)
                    .children(|ui| {
                        ui.icon(I::Search).size(15).text_color(dim(t));
                        let input = ui
                            .text_input(&mut self.query)
                            .w_fill()
                            .unframed()
                            .aria_label(tr("搜索设置"))
                            .placeholder(tr("搜索设置"))
                            .response();
                        changed |= input.changed();
                        if find {
                            ui.focus(&input);
                            ui.select_text(&input, 0..self.query.len());
                        }
                        if !self.query.is_empty() && tool(ui, I::Close, tr("清除搜索")) {
                            self.query.clear();
                            changed = true;
                            ui.focus(&input);
                        }
                    });
                let query = self.query.trim().to_ascii_lowercase();
                let previous = self.page;
                if !self.page.matches(&query)
                    && let Some(page) = Page::ALL.into_iter().find(|p| p.matches(&query))
                {
                    self.page = page;
                }
                ui.with_theme(t, |ui| {
                    ui.column().w_fill().pt(10).gap(3).children(|ui| {
                        for page in Page::ALL {
                            if !page.matches(&query) {
                                continue;
                            }
                            found = true;
                            let icon = match page {
                                Page::General => I::Settings,
                                Page::Appearance => I::Contrast,
                                Page::Keys => I::Keyboard,
                                Page::Scripts => I::Code,
                                Page::Extensions => I::Package,
                                Page::Certificates => I::ShieldCheck,
                                Page::Proxy => I::Globe,
                                Page::Cookies => I::Database,
                                Page::Ai => I::Sparkle,
                                Page::About => I::Info,
                            };
                            let title = if page == Page::Keys && english() {
                                "Shortcuts"
                            } else {
                                page.label()
                            };
                            ui.key(page, |ui| {
                                ui.sidebar_item(&mut self.page, page, title)
                                    .icon(icon)
                                    .aria_label(page.label());
                            });
                        }
                    });
                });
                if previous != self.page || changed {
                    self.editor = shortcuts::Editor::default();
                    if self.page == Page::Keys && !shortcuts::matches_name("快捷键", &query) {
                        self.editor.search(self.query.trim());
                    }
                }
            });
        found
    }
}

impl Desk {
    fn cookie_settings(&mut self, ui: &mut Ui<'_>, selected: &mut Option<String>) {
        let scope = selected.get_or_insert_with(|| self.ctx.environment.clone());
        let envs = &self.ws.manifest.environments;
        if !scope.is_empty() && !envs.contains_key(scope) {
            scope.clone_from(&self.ctx.environment);
        }
        let mut options = vec![(String::new(), tr("无环境").to_owned())];
        for name in envs.keys() {
            let label = if name == &self.ctx.environment {
                format!("{name} · {}", tr("当前环境"))
            } else {
                name.clone()
            };
            options.push((name.clone(), label));
        }
        group(ui, "适用范围", |ui| {
            row(ui, "当前项目", "", |ui| {
                ui.text(&self.ws.manifest.name)
                    .w(210)
                    .truncate()
                    .tooltip(&self.ws.manifest.name);
            });
            line(ui);
            row(ui, "环境", "", |ui| {
                ui.select(scope, &options)
                    .w(210)
                    .aria_label(tr("Cookie 环境"));
            });
        });
        group(ui, "Cookie 管理", |ui| {
            ui.column().w_fill().py(10).gap(8).children(|ui| {
                self.saved_dirty |= self.sessions.cookies(ui, scope);
            });
        });
    }

    pub(super) fn toggle_theme(&mut self, dark: bool) {
        self.preferences.mode = if dark { Mode::Light } else { Mode::Dark };
    }
    pub(super) fn set_layout(&mut self, ui: &Ui<'_>, vertical: bool) {
        self.preferences.vertical = vertical;
        if !vertical
            && ui.window_size().0 - self.preferences.sidebar_width - 2. * MARGIN - SIDEBAR_DIVIDER
                < MIN_SIDE_BY_SIDE
        {
            self.side = false;
        }
    }
    pub(super) fn open_settings(&mut self, ui: &mut Ui<'_>) {
        self.testing = None;
        if let Some(panel) = &mut self.protocols {
            panel.stop();
        }
        self.settings_panel = Some(Panel::default());
        ui.clear_focus();
        ui.request_repaint();
    }
    #[cfg(target_os = "macos")]
    pub(super) fn open_shortcuts(&mut self, ui: &mut Ui<'_>) {
        self.open_settings(ui);
        if let Some(panel) = &mut self.settings_panel {
            panel.page = Page::Keys;
        }
    }
    pub(super) fn show_settings(&mut self, ui: &mut Ui<'_>, typing: bool) {
        let Some(mut panel) = self.settings_panel.take() else {
            return;
        };
        let t = ui.theme();
        let width = ui.window_size().0;
        let nav = (width * 0.22).clamp(156., 196.);
        let inset = ui.title_bar_insets().right;
        let pad = ((width - nav - CONTENT - 1.) * 0.5).max(16.);
        let mut close = false;
        let recording = panel.editor.recording();
        panel.editor.capture(ui, &mut self.shortcuts, &self.dir);
        let find = self.panel_command(ui, commands::Action::Find, !typing && !recording);
        let escape = !typing && !recording && ui.key_pressed(Key::Escape);
        close |= escape && panel.query.is_empty();
        ui.row().fill().bg(t.surface).children(|ui| {
            let found = panel.navigation(ui, nav, find, escape);
            ui.column().w(1).h_fill().bg(t.border).children(|_| {});
            let page = panel.page;
            ui.column().fill().children(|ui| {
                ui.row()
                    .h(HEADER)
                    .w_fill()
                    .pl(20)
                    .pr(14. + inset)
                    .gap(6)
                    .items_center()
                    .drag_window()
                    .children(|ui| {
                        ui.text(tr("应用设置")).muted();
                        if found {
                            ui.icon(I::ChevronRight).size(12).text_color(dim(t));
                            ui.text(page.label());
                        }
                        ui.spacer();
                        if found && !matches!(page, Page::About | Page::Certificates | Page::Cookies | Page::Scripts | Page::Ai) {
                            let label = match page {
                                Page::Keys => tr("恢复所有快捷键"),
                                Page::Extensions => tr("恢复扩展默认值"),
                                _ => tr("恢复默认"),
                            };
                            if ui.button(label).ghost().small().clicked() {
                                match page {
                                    Page::Proxy => panel.proxy.get_or_insert_default().reset(),
                                    Page::Keys => {
                                        panel.editor.reset(&mut self.shortcuts, &self.dir)
                                    }
                                    Page::Extensions => {
                                        self.preferences.extensions = Default::default()
                                    }
                                    Page::General => {
                                        let defaults = Preferences::default();
                                        self.preferences.language = defaults.language;
                                        self.preferences.auto_save = defaults.auto_save;
                                        self.preferences.timeout_ms = defaults.timeout_ms;
                                    }
                                    Page::Appearance => {
                                        self.preferences.mode = Mode::default();
                                        self.preferences.accent = Accent::default();
                                        self.preferences.fonts = Default::default();
                                    }
                                    _ => {}
                                }
                            }
                        }
                        close |= ui.button(tr("完成")).small().clicked();
                    });
                if !found {
                    ui.column().fill().center().children(|ui| {
                        ui.text(tr("没有匹配的设置")).muted();
                    });
                    return;
                }
                let shift = change_motion(
                    ui,
                    "settings-page",
                    page as usize,
                    cpui::MotionEffect::Feedback,
                );
                let y = (5. * shift).round();
                ui.key(page, |ui| {
                    if page == Page::Keys {
                        ui.column()
                            .fill()
                            .px(pad)
                            .gap(10)
                            .translate(0, y)
                            .children(|ui| {
                                panel.editor.show(ui, &mut self.shortcuts, &self.dir);
                            });
                    } else {
                        ui.scroll().fill().children(|ui| {
                            ui.column()
                                .w_fill()
                                .px(pad)
                                .pb(24)
                                .translate(0, y)
                                .gap(20)
                                .children(|ui| match page {
                                    Page::General => general(ui, &mut self.preferences),
                                    Page::Appearance => appearance(ui, &mut self.preferences, &mut panel.font_preview),
                                    Page::Scripts => panel.scripts.get_or_insert_default().packages(ui),
                                    Page::Ai => {
                                        let form = panel.ai.get_or_insert_with(|| {
                                            let mut form = Box::<Form>::default();
                                            form.ai_open(&self.ws, &self.dir, &self.ctx.environment);
                                            form
                                        });
                                        form.ai_settings(ui, &self.ws, &self.dir, &self.current().item);
                                    }
                                    Page::Extensions => {
                                        close |= self.extensions.manage(
                                            ui,
                                            &mut self.preferences.extensions,
                                            &panel.query,
                                        )
                                    }
                                    Page::Certificates => self.certificate_settings(ui),
                                    Page::Cookies => self.cookie_settings(ui, &mut panel.cookie_env),
                                    Page::Proxy => panel.proxy.get_or_insert_with(|| Box::new(
                                        proxy_settings::Editor::open(&self.ctx, String::new())
                                    )).show(ui, self),
                                    Page::About => about(ui, self),
                                    Page::Keys => unreachable!(),
                                });
                        });
                    }
                });
            });
        });
        if close && !escape && let Some(proxy) = &mut panel.proxy && !proxy.apply(self) {
            panel.page = Page::Proxy;
            panel.query.clear();
            close = false;
        }
        if close || panel.page != Page::Certificates {
            self.clear_cert_form();
        }
        if close {
            ui.clear_focus();
            ui.request_repaint();
        } else {
            self.settings_panel = Some(panel);
        }
    }
    pub(super) fn apply_preferences(&mut self, ui: &mut Ui<'_>, before: Preferences) {
        if std::mem::take(&mut self.extensions.managing) {
            self.open_settings(ui);
            if let Some(panel) = &mut self.settings_panel {
                panel.page = Page::Extensions;
            }
        }
        let prefs = self.preferences;
        if prefs.extensions != before.extensions {
            self.extensions.disable(prefs.extensions)
        }
        if prefs != before {
            if prefs.mode != before.mode {
                ui.set_appearance(prefs.appearance());
            }
            if prefs.accent != before.accent || prefs.fonts.ui_size != before.fonts.ui_size {
                let [light, dark] = prefs.themes();
                ui.set_themes(light, dark);
            }
            if prefs.language != before.language {
                prefs.language.activate();
                ui.set_locale(prefs.language.locale());
            }
            ui.request_repaint();
            self.preferences_dirty = true;
        }
        if self.preferences_dirty && !ui.input().down {
            self.preferences_dirty = false;
            if let Err(e) = serde_json::to_string_pretty(&prefs)
                .map_err(|e| e.to_string())
                .and_then(|s| atomic(&self.dir.join("preferences.json"), &s))
            {
                self.message = format!("{} · {e}", tr("设置保存失败"));
            }
        }
    }
}
// CPUI 的分隔线包含两侧的拖动区域，共占 5 个逻辑像素。
pub(super) const SIDEBAR_DIVIDER: f32 = 5.;
pub(super) const MIN_SIDE_BY_SIDE: f32 = 710.;
