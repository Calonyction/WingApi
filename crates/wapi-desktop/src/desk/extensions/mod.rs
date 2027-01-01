//! 本地 Mock、性能压测和抓包按需启用。
mod capture;
mod load;
use super::*;
use forms::input;

const TOOLS: [(&str, I); 3] = [("本地 Mock", I::Server), ("性能压测", I::Zap), ("抓包", I::Globe)];

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(super) enum CaptureView {
    #[default]
    Closed,
    Background,
    Tab,
    Split,
}

#[derive(Default)]
pub(super) struct Extensions {
    pub open: bool,
    pub managing: bool,
    tab: usize,
    capture: Option<Box<capture::Panel>>,
    pub capture_view: CaptureView,
    load: Option<Box<load::Panel>>,
    pub mock: Option<Box<mock::Panel>>,
}
impl Extensions {
    pub(super) fn close_load(&mut self) {
        self.load = None;
    }
    pub fn active(&self) -> bool {
        self.capturing() || self.mock.as_deref().is_some_and(mock::Panel::active)
    }
    fn navigation(&mut self, ui: &mut Ui<'_>, tools: [bool; 3]) {
        let mut t = ui.theme();
        let width = (ui.window_size().0 * 0.19).clamp(166., 216.);
        let previous = self.tab;
        if !tools[self.tab] {
            self.tab = tools.iter().position(|v| *v).unwrap_or_default();
        }
        t.row_height = if ui.window_size().1 < 600. { 30. } else { 36. };
        t.radius_sm = 8.;
        t.muted = selected(t);
        ui.column()
            .w(width)
            .h_fill()
            .bg(preferences::card_color(t))
            .px(12)
            .pb(12)
            .children(|ui| {
                ui.row().w_fill().h(36).drag_window().children(|_| {});
                ui.row()
                    .w_fill()
                    .h(52)
                    .px(8)
                    .gap(9)
                    .items_center()
                    .drag_window()
                    .children(|ui| {
                        ui.icon(I::Package).size(20).text_color(blue(t));
                        ui.heading(tr("扩展"));
                    });
                ui.scroll().fill().children(|ui| {
                    ui.column().w_fill().gap(4).py(4).children(|ui| {
                        for (i, (name, icon)) in TOOLS.into_iter().enumerate() {
                            if !tools[i] {
                                continue;
                            }
                            let mut row = t;
                            if self.tab == i {
                                row.foreground = blue(t);
                            }
                            ui.key(i, |ui| {
                                ui.with_theme(row, |ui| {
                                    ui.sidebar_item(&mut self.tab, i, tr(name)).icon(icon);
                                })
                            });
                        }
                    });
                });
                line(ui);
                ui.row().w_fill().pt(10).children(|ui| {
                    if ui
                        .button(tr("管理扩展"))
                        .icon(I::Gear)
                        .small()
                        .ghost()
                        .w_fill()
                        .clicked()
                    {
                        self.managing = true;
                    }
                });
            });
        ui.column().w(1).h_fill().bg(t.border).children(|_| {});
        if previous != self.tab {
            self.close_load();
        }
    }

    fn open_tool(&mut self) {
        if self.tab == 2 {
            self.show_capture();
        } else {
            self.open = true;
        }
    }

    pub fn render(
        &mut self,
        ui: &mut Ui<'_>,
        ws: &Workspace,
        ctx: &Context,
        vault: &variables::Vault,
        enabled: Enabled,
        page: &mut Page,
    ) {
        let env = ctx.environment.as_str();
        let t = ui.theme();
        let inset = ui.title_bar_insets();
        let pad = if ui.window_size().0 < 900. { 16. } else { 24. };
        ui.row().fill().bg(t.surface).children(|ui| {
            self.navigation(ui, enabled.tools());
            if self.tab == 2 {
                self.show_capture();
                ui.request_repaint();
                return;
            }
            ui.column().fill().children(|ui| {
                ui.row()
                    .w_fill()
                    .h(52)
                    .pl(pad)
                    .pr(inset.right + pad)
                    .drag_window()
                    .items_center()
                    .gap(10)
                    .children(|ui| {
                        ui.icon(I::Folder).size(16).text_color(t.muted_foreground);
                        let project = if ws.manifest.name == "本地工作区" {
                            tr("本地工作区")
                        } else {
                            &ws.manifest.name
                        };
                        let environment = if env.is_empty() { tr("无环境") } else { env };
                        ui.text(format_args!("{project}  /  {environment}"))
                            .muted()
                            .truncate()
                            .w_fill();
                        if ui
                            .button(tr("返回工作区"))
                            .icon(I::ArrowLeft)
                            .ghost()
                            .clicked()
                            || ui.key_pressed(Key::Escape)
                        {
                            self.open = false;
                            self.close_load();
                        }
                    });
                if !self.open {
                    return;
                }
                line(ui);
                ui.column().fill().gap(10).p(pad).children(|ui| {
                    ui.key(("extension", self.tab), |ui| match self.tab {
                        0 => self.mock.get_or_insert_default().render(ui, page, true),
                        _ => self
                            .load
                            .get_or_insert_default()
                            .render(ui, ws, ctx, page, vault),
                    });
                });
            });
        });
    }
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Enabled {
    pub mock: bool,
    pub load: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capture: bool,
}
impl Enabled {
    fn tools(self) -> [bool; 3] {
        [self.mock, self.load, self.capture]
    }
}

impl Extensions {
    pub fn manage(&mut self, ui: &mut Ui<'_>, enabled: &mut Enabled, filter: &str) -> bool {
        let mut close = false;
        ui.text(translated!(
            "适用于本机所有项目。关闭扩展会停止正在运行的任务。",
            "Applies to all local projects. Disabling an extension stops its running tasks."
        ))
        .text_sm()
        .muted()
        .w_fill();
        let query = filter.trim().to_ascii_lowercase();
        let all = shortcuts::matches_name("扩展", &query);
        preferences::group(ui, "", |ui| {
            let mut first = true;
            for (tab, (name, desc, on)) in settings(enabled) {
                if !all
                    && !shortcuts::matches_name(name, &query)
                    && !shortcuts::matches_name(desc, &query)
                {
                    continue;
                }
                if !first {
                    line(ui);
                }
                first = false;
                ui.row()
                    .w_fill()
                    .h(54)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        ui.column().w_fill().gap(3).children(|ui| {
                            ui.text(tr(name)).font_medium();
                            ui.text(tr(desc))
                                .text_sm()
                                .muted()
                                .w_fill()
                                .truncate()
                                .tooltip(tr(desc));
                        });
                        if ui
                            .button(translated!("打开", "Open"))
                            .small()
                            .ghost()
                            .aria_label(translated!("打开{}", "Open {}", tr(name)))
                            .disabled(!*on)
                            .clicked()
                        {
                            self.close_load();
                            self.tab = tab;
                            self.open_tool();
                            close = true;
                        }
                        ui.switch(on, "")
                            .aria_label(translated!("启用{}", "Enable {}", tr(name)));
                    });
            }
        });
        close
    }
    pub fn disable(&mut self, enabled: Enabled) {
        if !enabled.capture {
            if let Some(log) = self.recording() { log.stop_writers(); }
            self.capture = None;
            self.capture_view = CaptureView::Closed;
        }
        if !enabled.load {
            self.close_load();
        }
        if !enabled.mock {
            self.mock = None
        }
        if !enabled.tools()[self.tab] {
            self.open = false
        }
    }
    pub fn enter(&mut self, enabled: Enabled) {
        let tools = enabled.tools();
        if let Some(first) = tools.iter().position(|v| *v) {
            if !tools[self.tab] || self.tab == 2 {
                self.tab = first;
            }
            self.open_tool();
        } else {
            self.managing = true;
        }
    }
}

fn settings(
    enabled: &mut Enabled,
) -> impl Iterator<Item = (usize, (&'static str, &'static str, &mut bool))> {
    [
        (
            TOOLS[0].0,
            "模拟接口响应和延迟，手动启动",
            &mut enabled.mock,
        ),
        (
            TOOLS[1].0,
            "限速重复请求，统计吞吐量、错误和延迟分位数",
            &mut enabled.load,
        ),
        (TOOLS[2].0, "记录和对比 HTTP 请求，导入 HAR，转为用例或 Mock", &mut enabled.capture),
    ]
    .into_iter()
    .enumerate()
}

pub(super) fn matches_setting(query: &str) -> bool {
    settings(&mut Enabled::default()).any(|(_, (name, desc, _))| {
        shortcuts::matches_name(name, query) || shortcuts::matches_name(desc, query)
    })
}
