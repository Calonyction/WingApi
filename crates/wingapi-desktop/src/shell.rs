//! 窗口骨架、项目树、标签和验证面板。
use super::*;
use crate::language::tr;
use cpui::{Appearance, IconName as I};
use wingapi_domain::STREAM;

impl Studio {
    pub(super) fn sidebar(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let inset = ui.title_bar_insets().left;
        ui.row()
            .w_fill()
            .h(BAR)
            .pl(inset.max(10.))
            .gap(10)
            .items_center()
            .drag_window()
            .children(|ui| {
                if tool(ui, I::Sidebar, tr("收起侧栏  ⌘B")) {
                    self.side = false
                }
                ui.segmented(&mut self.view)
                    .small()
                    .aria_label(tr("侧栏视图"))
                    .children(|bar| {
                        bar.item(View::Files, tr("接口"))
                            .icon(I::Files)
                            .icon_only()
                            .tooltip(tr("接口"));
                        bar.item(View::Search, tr("搜索"))
                            .icon(I::Search)
                            .icon_only()
                            .tooltip(tr("搜索接口  ⌘K"));
                        bar.item(View::Recent, tr("最近发送"))
                            .icon(I::History)
                            .icon_only()
                            .tooltip(tr("最近发送"));
                    });
            });
        ui.row()
            .w_fill()
            .h(32)
            .px(8)
            .items_center()
            .gap(2)
            .children(|ui| {
                let button = ui
                    .button(tr(self.projects[self.project].name))
                    .ghost()
                    .icon_end(I::ChevronDown)
                    .tooltip(tr("切换本地项目"))
                    .response();
                ui.dropdown_menu(&button).children(|ui| {
                    ui.menu_label(tr("本地项目"));
                    for (i, p) in self.projects.iter().enumerate() {
                        if ui
                            .menu_item(tr(p.name))
                            .icon(I::Folder)
                            .checked(self.project == i)
                            .clicked()
                        {
                            self.project = i;
                            self.view = View::Files;
                        }
                    }
                });
                ui.spacer();
                if tool(ui, I::FilePlus, tr("新建回显请求  ⌘T")) {
                    self.view = View::Files;
                    self.projects[self.project].scratch();
                }
                if tool(ui, I::CollapseAll, tr("折叠或展开全部")) {
                    let open = &mut self.projects[self.project].expanded;
                    let all_closed = !open.iter().any(|v| *v);
                    open.fill(all_closed);
                }
            });
        let project = &mut self.projects[self.project];
        let mut search_submitted = false;
        if self.view == View::Search {
            ui.row().w_fill().px(10).py(5).children(|ui| {
                let r = ui
                    .text_input(&mut project.query)
                    .w_fill()
                    .icon(I::Search)
                    .clearable()
                    .placeholder(tr("名称或路径"))
                    .aria_label(tr("搜索接口"))
                    .response();
                search_submitted =
                    r.submitted() && ui.input().preedit.is_empty() && ui.input().text.is_empty();
                if self.focus_search {
                    ui.focus(&r);
                    self.focus_search = false;
                }
            });
        }
        ui.key((self.project, self.view as u8), |ui| {
            ui.scroll().fill().children(|ui| {
                ui.column()
                    .w_fill()
                    .px(8)
                    .pt(4)
                    .children(|ui| match self.view {
                        View::Files => {
                            if project.builtins > 0 {
                                folder(ui, project, 0, tr("图书管理"), 0..2);
                                folder(ui, project, 1, tr("本机验证"), 2..project.builtins);
                            }
                            if project.docs.len() > project.builtins {
                                folder(
                                    ui,
                                    project,
                                    2,
                                    tr("临时请求"),
                                    project.builtins..project.docs.len(),
                                );
                            }
                            if project.docs.is_empty() {
                                ui.text(tr("暂无接口")).muted();
                            }
                        }
                        View::Search => {
                            let q = project.query.trim().to_lowercase();
                            let mut first = None;
                            for i in 0..project.docs.len() {
                                let doc = &project.docs[i];
                                if tr(&doc.name).to_lowercase().contains(&q)
                                    || doc.path.to_lowercase().contains(&q)
                                {
                                    first.get_or_insert(i);
                                    if endpoint(ui, project, i) {
                                        project.open(i)
                                    }
                                }
                            }
                            if let Some(id) = first {
                                if search_submitted {
                                    project.open(id);
                                }
                            } else {
                                ui.text(tr("没有匹配的接口")).muted();
                            }
                        }
                        View::Recent => {
                            if project.recent.is_empty() {
                                ui.text(tr("本次会话尚未发送请求")).muted();
                            }
                            for i in 0..project.recent.len() {
                                let id = project.recent[i];
                                if endpoint(ui, project, id) {
                                    project.open(id)
                                }
                            }
                        }
                    });
            });
        });
        ui.column().w_fill().p(9).children(|ui| {
            line(ui);
            ui.row()
                .w_fill()
                .items_center()
                .gap(6)
                .pt(6)
                .children(|ui| {
                    if ui
                        .button(tr("兼容样本"))
                        .ghost()
                        .small()
                        .icon(I::FileTest)
                        .tooltip(tr("查看三份合成样本校验结果"))
                        .clicked()
                    {
                        ui.open_dialog("samples")
                    }
                    ui.spacer();
                    if ui.button(tr("工作区")).small().ghost().clicked() {
                        self.back = true;
                    }
                    if self.samples.is_ok() {
                        ui.icon(I::Check).text_color(t.success).size(14);
                        ui.text("3 / 3").text_sm().text_color(t.success);
                    } else {
                        ui.text(tr("未通过")).text_color(t.danger);
                    }
                });
        });
    }

    pub(super) fn tabs(&mut self, ui: &mut Ui<'_>, visible: f32) {
        let t = ui.theme();
        let inset = ui.title_bar_insets().left;
        let collapsed = visible < 1.;
        let project = &mut self.projects[self.project];
        let right = ui.title_bar_insets().right;
        let space = ui.window_size().0 - right - visible - if collapsed { inset + 185. } else { 170. };
        let count = (space / 125.).floor().max(1.) as usize;
        let pos = project
            .tabs
            .iter()
            .position(|&i| Some(i) == project.active)
            .unwrap_or(0);
        let start = (pos + 1).saturating_sub(count);
        let multi = project.tabs.len() > count;
        let mut change = None;
        let mut close = None;
        ui.row()
            .w_fill()
            .h(BAR)
            .pl((inset - visible).max(7.))
            .pr(right + 9.)
            .items_center()
            .gap(4)
            .drag_window()
            .children(|ui| {
                if collapsed && tool(ui, I::SidebarCollapsed, tr("展开侧栏  ⌘B")) {
                    self.side = true;
                }
                for (slot, &idx) in project.tabs.iter().skip(start).take(count).enumerate() {
                    let doc = &project.docs[idx];
                    let on = Some(idx) == project.active;
                    // CPUI 按目标差值缩放时长，移动一个标签位才对应完整的 150 毫秒。
                    let x = slot as f32;
                    let shift = (ui.animate_with(("tab", self.project, idx), x, motion(SLIDE_MS))
                        - x)
                        * 125.;
                    ui.key((self.project, idx), |ui| {
                        let (remove, r) = ui
                            .row()
                            .w(121)
                            .h(TAB)
                            .px(6)
                            .rounded(8)
                            .gap(4)
                            .items_center()
                            .bg(if on { selected(t) } else { t.surface })
                            .hover(|s| s.bg(if on { selected(t) } else { t.muted }))
                            .translate(shift, 0)
                            .children_with_response(|ui| {
                                ui.icon(if doc.running() { I::Clock } else { I::Globe })
                                    .size(14)
                                    .text_color(if on { blue(t) } else { t.muted_foreground });
                                ui.text(tr(&doc.name))
                                    .text_sm()
                                    .text_color(if on { t.foreground } else { t.muted_foreground })
                                    .w_fill()
                                    .truncate();
                                tool(ui, I::Close, tr("关闭标签  ⌘W"))
                            });
                        if remove || r.middle_clicked() {
                            close = Some(idx)
                        } else if r.clicked() {
                            change = Some(idx)
                        }
                    });
                }
                if multi {
                    let b = ui
                        .button(tr("全部标签"))
                        .small()
                        .ghost()
                        .icon(I::ChevronDown)
                        .icon_only()
                        .tooltip(tr("全部标签"))
                        .response();
                    ui.dropdown_menu(&b).children(|ui| {
                        for &idx in &project.tabs {
                            if ui
                                .menu_item(tr(&project.docs[idx].name))
                                .checked(Some(idx) == project.active)
                                .clicked()
                            {
                                change = Some(idx);
                            }
                        }
                    });
                }
                if tool(ui, I::Plus, tr("新建回显请求  ⌘T")) {
                    project.scratch();
                }
                ui.spacer();
                if tool(
                    ui,
                    if self.vertical {
                        I::PanelRight
                    } else {
                        I::PanelBottom
                    },
                    tr("切换左右或上下分屏，窄窗口自动上下分屏"),
                ) {
                    self.vertical = !self.vertical;
                }
                if tool(
                    ui,
                    if t.is_dark() { I::Sun } else { I::Moon },
                    tr("切换晴昼 / 夜航"),
                ) {
                    ui.set_appearance(if t.is_dark() {
                        Appearance::Light
                    } else {
                        Appearance::Dark
                    });
                }
            });
        if let Some(i) = close {
            project.close(i)
        }
        if let Some(i) = change {
            project.open(i)
        }
    }

    pub(super) fn request_bar(&mut self, ui: &mut Ui<'_>, id: usize, narrow: bool) {
        let project = &mut self.projects[self.project];
        let doc = &mut project.docs[id];
        let t = ui.theme();
        let mut send = false;
        ui.row()
            .w_fill()
            .px(14)
            .pt(9)
            .pb(15)
            .items_center()
            .gap(9)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(36)
                    .items_center()
                    .px(11)
                    .gap(8)
                    .bg(t.muted)
                    .rounded(8)
                    .children(|ui| {
                        ui.text("GET").font_semibold().text_color(t.success);
                        ui.column().w(1).h(15).bg(t.border_strong).children(|_| {});
                        if !narrow {
                            ui.text("{{baseUrl}}").text_color(blue(t));
                        }
                        if ui
                            .text_input(&mut doc.path)
                            .unframed()
                            .w_fill()
                            .aria_label(tr("本机请求路径"))
                            .changed()
                        {
                            doc.stale = true;
                        }
                    });
                if doc.running() {
                    send = ui.button(tr("取消")).icon(I::Stop).danger().w(90).clicked();
                } else {
                    send = ui
                        .button(tr("发送"))
                        .icon(I::Send)
                        .primary()
                        .w(90)
                        .tooltip(tr("发送到临时回环服务  ⌘Enter"))
                        .clicked();
                }
            });
        if send {
            project.run_active(ui.waker());
        }
        line(ui);
    }

    pub(super) fn empty(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        ui.column().fill().gap(12).center().children(|ui| {
            ui.icon(I::Braces).size(44).text_color(blue(t));
            ui.heading(tr("本地工作区"));
            ui.text(tr("从侧栏选择接口，或新建一个临时回显请求。"))
                .muted();
            if ui.button(tr("新建请求")).icon(I::Plus).primary().clicked() {
                self.projects[self.project].scratch();
            }
            if self.project == 1 && ui.button(tr("查看示例项目")).ghost().clicked() {
                self.project = 0;
                self.side = true;
            }
        });
    }

    pub(super) fn status(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let p = &self.projects[self.project];
        ui.row()
            .h(26)
            .w_fill()
            .px(14)
            .items_center()
            .gap(7)
            .text_size(12)
            .text_color(t.muted_foreground)
            .children(|ui| {
                ui.icon(I::ShieldCheck).size(14).text_color(t.success);
                ui.text(tr("本机回环"));
                ui.text("127.0.0.1").mono();
                ui.text(" / ").text_color(dim(t));
                ui.text(tr(p.name));
                if let Some(id) = p.active {
                    ui.icon(I::ChevronRight).size(12);
                    ui.text(tr(&p.docs[id].name));
                }
                ui.spacer();
                let running = self
                    .projects
                    .iter()
                    .flat_map(|p| &p.docs)
                    .filter(|d| d.running())
                    .count();
                if running > 0 {
                    ui.text(translated!("{running} 个运行中", "{running} running"))
                        .text_color(blue(t));
                }
                ui.text("UTF-8");
                ui.text("  ");
                ui.text(if p.active.is_some_and(|i| p.docs[i].path == STREAM) {
                    "SSE"
                } else {
                    "JSON"
                });
                ui.text("  ");
                ui.text("WingApi  M0");
            });
    }

    pub(super) fn dialogs(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        ui.dialog("samples")
            .title(tr("兼容样本检查"))
            .children(|ui| {
                ui.column().gap(12).w_fill().children(|ui| {
                    ui.text(tr("对比合成文件的接口名称、方法与路径。不会读取个人项目。"))
                        .muted();
                    match &self.samples {
                        Ok(samples) => {
                            for label in [tr("Apifox 项目"), "Postman v2.1", "OpenAPI 3.1"] {
                                ui.row().w_fill().gap(9).items_center().children(|ui| {
                                    ui.icon(I::Check).size(16).text_color(t.success);
                                    ui.text(label);
                                    ui.spacer();
                                    ui.text(translated!("{} 条一致", "{} matches", samples.len()))
                                        .text_color(t.success);
                                });
                            }
                            line(ui);
                            for op in samples {
                                ui.text(format_args!("{} {}", op.method, op.path))
                                    .mono()
                                    .text_sm();
                            }
                        }
                        Err(e) => {
                            ui.text(e).text_color(t.danger);
                        }
                    }
                    ui.row().w_fill().justify_end().gap(10).children(|ui| {
                        if ui.button(tr("重新校验")).icon(I::Refresh).clicked() {
                            self.samples = wingapi_app::verify();
                        }
                        if ui.button("完成").primary().clicked() {
                            ui.close_dialog("samples");
                        }
                    });
                });
            });
        if let Some((index, id)) = self.restore {
            let decision = ui
                .dialog("restore")
                .title(tr("上次未正常退出"))
                .children(|ui| {
                    ui.text(tr(
                        "可恢复项目和内置标签的位置。临时参数与响应不会写入磁盘。",
                    ));
                    ui.row()
                        .w_fill()
                        .pt(12)
                        .gap(8)
                        .justify_end()
                        .children(|ui| {
                            if ui.button(tr("跳过")).clicked() {
                                return Some(false);
                            }
                            ui.button(tr("恢复位置"))
                                .primary()
                                .clicked()
                                .then_some(true)
                        })
                })
                .flatten();
            if decision.is_some() || ui.dialog_dismissed("restore") {
                self.restore = None;
                if decision == Some(true) {
                    self.project = index;
                    if let Some(id) = id.filter(|&d| d < self.projects[index].builtins) {
                        self.projects[index].open(id);
                    }
                }
                ui.close_dialog("restore");
            }
        }
    }
}

fn folder(
    ui: &mut Ui<'_>,
    project: &mut Project,
    group: usize,
    name: &str,
    items: std::ops::Range<usize>,
) {
    let t = ui.theme();
    let open = project.expanded[group];
    let (_, r) = ui
        .row()
        .h(ROW)
        .w_fill()
        .gap(6)
        .px(5)
        .rounded(6)
        .items_center()
        .hover(|s| s.bg(t.muted))
        .children_with_response(|ui| {
            ui.icon(if open {
                I::ChevronDown
            } else {
                I::ChevronRight
            })
            .size(12)
            .text_color(t.muted_foreground);
            ui.icon(if open { I::FolderOpen } else { I::Folder })
                .size(16)
                .text_color(blue(t));
            ui.text(name).font_medium();
            ui.spacer();
            ui.text(items.len()).text_sm().text_color(dim(t));
        });
    if r.clicked() {
        project.expanded[group] = !open;
    }
    let shown = ui.animate_with(
        ("folder", group),
        if project.expanded[group] { 1. } else { 0. },
        motion(FOLDER_MS),
    );
    if shown > 0. {
        ui.column()
            .h(items.len() as f32 * ROW * shown)
            .w_fill()
            .overflow_hidden()
            .children(|ui| {
                for i in items {
                    if endpoint(ui, project, i) {
                        project.open(i)
                    }
                }
            });
    }
}

fn endpoint(ui: &mut Ui<'_>, project: &Project, id: usize) -> bool {
    let t = ui.theme();
    let active = project.active == Some(id);
    let doc = &project.docs[id];
    let (_, r) = ui
        .row()
        .w_fill()
        .h(ROW)
        .rounded(6)
        .pl(24)
        .pr(6)
        .gap(8)
        .items_center()
        .bg(if active { selected(t) } else { t.surface })
        .hover(|s| s.bg(if active { selected(t) } else { t.muted }))
        .children_with_response(|ui| {
            ui.text("GET")
                .mono()
                .text_size(11)
                .font_semibold()
                .text_color(t.success);
            ui.text(tr(&doc.name)).truncate().w_fill();
            if doc.running() {
                ui.icon(I::Clock).size(13).text_color(blue(t));
            }
        });
    ui.tooltip(&r, &doc.path);
    r.clicked()
}
