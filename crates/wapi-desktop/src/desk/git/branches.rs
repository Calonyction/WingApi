//! 状态栏的分支选择器独立于变更侧栏，操作沿用同一套预览和确认流程。
use super::*;
use commands::Action as Cmd;

#[derive(Default)]
pub(super) struct Picker {
    pub(super) open: bool,
    focus: bool,
    query: String,
    cursor: Option<usize>,
    collapsed: [bool; 2],
}

#[derive(Clone, Copy)]
enum Row<'a> {
    Group(usize, usize),
    Branch(&'a str, bool),
    Create(&'a str),
}

pub(super) fn button<'u, 'a>(
    ui: &'u mut Ui<'a>,
    branch: &str,
    arrow: I,
) -> cpui::Element<'u, 'a, cpui::Button> {
    let name = if branch.chars().count() > 19 {
        format!("{}…", branch.chars().take(17).collect::<String>())
    } else {
        branch.to_owned()
    };
    ui.button(name)
        .small()
        .ghost()
        .icon(I::GitBranch)
        .icon_end(arrow)
        .aria_label(branch)
        .tooltip(branch)
}

impl Panel {
    pub(in crate::desk) fn status_branch(
        &mut self,
        ui: &mut Ui<'_>,
        branch: &str,
        keys: &shortcuts::Shortcuts,
    ) {
        let trigger = button(ui, branch, I::ChevronUp)
            .loading(self.writing())
            .response();
        if trigger.clicked() && !self.picker.open {
            self.picker = Picker {
                focus: true,
                collapsed: [false, true],
                ..Default::default()
            };
            self.queue(Task::Refresh);
        }
        self.picker.open = ui
            .popover(&trigger)
            .side(cpui::Side::Top)
            .align(cpui::Align::Center)
            .w(336)
            .children(|ui| self.branch_menu(ui, keys))
            .is_some();
        if self.picker.open {
            keys.menu_open.set(true);
        }
    }

    fn branch_menu(&mut self, ui: &mut Ui<'_>, keys: &shortcuts::Shortcuts) {
        if self.modal() {
            ui.close_popover();
            return;
        }
        let input = ui
            .text_input(&mut self.picker.query)
            .w_fill()
            .placeholder(tr("搜索或新建分支"))
            .aria_label(tr("搜索或新建分支"))
            .response();
        if std::mem::take(&mut self.picker.focus) {
            ui.focus(&input);
        }
        if input.changed() {
            self.picker.collapsed = [false, self.picker.query.trim().is_empty()];
            self.picker.cursor = None;
        }
        if !self.ready || self.active_task.is_some() || !self.queue.is_empty() {
            ui.row().w_fill().h(40).center().gap(8).children(|ui| {
                ui.spinner().size(14);
                ui.text(tr("正在读取工作树…")).muted();
            });
            return;
        }
        if !self.found {
            ui.text(tr("当前项目未加入 Git")).muted();
            return;
        }

        ui.row().w_fill().gap(4).children(|ui| {
            let tracking = self
                .status
                .upstream
                .starts_with(&format!("{}/", self.remote));
            for (cmd, icon, label, count) in [
                (Cmd::Pull, I::ArrowDownLeft, "拉取", self.status.behind),
                (Cmd::Push, I::ArrowUpRight, "推送", self.status.ahead),
                (Cmd::Fetch, I::Refresh, "获取", 0),
            ] {
                let title = if tracking && count > 0 {
                    format!("{}  {count}", tr(label))
                } else {
                    tr(label).into()
                };
                if ui
                    .button(title)
                    .w_fill()
                    .small()
                    .ghost()
                    .icon(icon)
                    .aria_label(tr(label))
                    .tooltip(keys.hint(cmd, label))
                    .disabled(self.remote.is_empty())
                    .clicked()
                {
                    ui.close_popover();
                    self.sync(cmd);
                }
            }
        });
        line(ui);
        if let Some(action) = self
            .picker
            .list(ui, &input, &self.refs, &self.status.branch)
        {
            self.queue(Task::Review(action));
        }
        line(ui);
        ui.row().w_fill().items_center().gap(4).children(|ui| {
            if self.refs.remotes.is_empty() {
                if ui
                    .button(tr("添加远端…"))
                    .small()
                    .ghost()
                    .icon(I::Globe)
                    .clicked()
                {
                    ui.close_popover();
                    self.ask(Prompt::Remote);
                }
            } else {
                ui.icon(I::Globe).size(14);
                let options: Vec<_> = self.refs.remotes.iter().map(|r| (r.clone(), r)).collect();
                ui.select(&mut self.remote, &options)
                    .small()
                    .w(106)
                    .aria_label(tr("远端名称"));
            }
            ui.spacer();
            if tool(ui, I::Archive, tr("储藏与恢复…")) {
                ui.close_popover();
                self.ask(Prompt::Stashes);
            }
            if ui
                .button(tr("管理分支…"))
                .small()
                .ghost()
                .icon(I::GitBranch)
                .clicked()
            {
                ui.close_popover();
                self.ask(Prompt::Branch);
            }
        });
    }
}

impl Picker {
    fn list(
        &mut self,
        ui: &mut Ui<'_>,
        input: &cpui::Response,
        refs: &Refs,
        current: &str,
    ) -> Option<Action> {
        let name = self.query.trim();
        let query = name.to_lowercase();
        let mut rows = Vec::new();
        for (group, names) in [&refs.local, &refs.remote].into_iter().enumerate() {
            let mut matches: Vec<_> = names
                .iter()
                .filter(|s| query.is_empty() || s.to_lowercase().contains(&query))
                .collect();
            if matches.is_empty() {
                continue;
            }
            rows.push(Row::Group(group, matches.len()));
            if !self.collapsed[group] {
                if group == 0
                    && let Some(i) = matches.iter().position(|s| *s == current)
                {
                    matches[..=i].rotate_right(1);
                }
                rows.extend(matches.into_iter().map(|s| Row::Branch(s, group == 1)));
            }
        }
        if !name.is_empty() && !refs.local.iter().any(|s| s == name) {
            rows.push(Row::Create(name));
        }
        if rows.is_empty() {
            ui.text(tr("请先完成首次提交")).text_sm().muted();
            return None;
        }

        let mut cursor = self.cursor.unwrap_or_else(|| {
            rows.iter()
                .position(|r| !matches!(r, Row::Group(..)))
                .unwrap_or(0)
        });
        if ui.key_pressed_on(input, Key::Down) {
            cursor += 1;
        }
        if ui.key_pressed_on(input, Key::Up) {
            cursor = cursor.saturating_sub(1);
        }
        cursor = cursor.min(rows.len() - 1);
        let mut pick = input.submitted().then_some(cursor);
        let list = ui
            .list(rows.len())
            .row_height(28)
            .h(rows.len().min(10) as f32 * 28.)
            .show(|ui, i| {
                let mut selected = cursor;
                let item = match rows[i] {
                    Row::Group(group, count) => {
                        let label = if group == 0 {
                            tr("本地分支")
                        } else {
                            tr("远端分支")
                        };
                        let icon = if self.collapsed[group] {
                            I::ChevronRight
                        } else {
                            I::ChevronDown
                        };
                        ui.sidebar_item(&mut selected, i, label)
                            .icon(icon)
                            .badge(count)
                    }
                    Row::Branch(branch, remote) => {
                        let icon = if remote {
                            I::Globe
                        } else if branch == current {
                            I::Check
                        } else {
                            I::GitBranch
                        };
                        ui.sidebar_item(&mut selected, i, branch)
                            .icon(icon)
                            .tooltip(branch)
                    }
                    Row::Create(s) => ui
                        .sidebar_item(&mut selected, i, format!("{}  {s}", tr("创建并切换")))
                        .icon(I::Plus),
                };
                let response = item.response();
                if response.clicked() || response.changed() {
                    pick = Some(i);
                }
            });
        if self.cursor.replace(cursor) != Some(cursor) {
            ui.scroll_to_row(&list, cursor);
        }
        let index = pick?;
        match rows[index] {
            Row::Group(group, _) => {
                self.collapsed[group] = !self.collapsed[group];
                self.cursor = Some(index);
                ui.focus(input);
                ui.request_repaint();
                None
            }
            Row::Branch(branch, remote) => {
                // 已有同名本地分支时直接切换，避免再次创建跟踪分支。
                let target = branch
                    .split_once('/')
                    .map(|(_, local)| local)
                    .filter(|local| remote && refs.local.iter().any(|s| s == local))
                    .unwrap_or(branch);
                ui.close_popover();
                (target != current).then(|| Action::Switch(target.into()))
            }
            Row::Create(s) => {
                ui.close_popover();
                Some(Action::Create(s.into()))
            }
        }
    }
}
