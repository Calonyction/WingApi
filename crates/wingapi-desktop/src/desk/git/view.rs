use super::*;
use commands::Action as Cmd;
use cpui::{Color, Theme};

impl Panel {
    pub(in crate::desk) fn sidebar(&mut self, ui: &mut Ui<'_>, keys: &shortcuts::Shortcuts) {
        let t = ui.theme();
        let inset = ui.title_bar_insets().left.max(8.);
        ui.row()
            .w_fill()
            .h(BAR)
            .pl(inset)
            .pr(8)
            .gap(4)
            .drag_window()
            .items_center()
            .children(|ui| {
                if tool(
                    ui,
                    I::ArrowLeft,
                    &keys.hint(Cmd::View(0), "返回集合"),
                ) {
                    self.toggle()
                }
                ui.text(tr("提交"))
                    .font_semibold()
                    .tooltip(keys.hint(Cmd::ShowCommit, "Git 提交"));
                ui.spacer();
                if tool(ui, I::History, &keys.hint(Cmd::Log, "Git 日志")) {
                    self.toggle_log()
                }
                if self.active_task.is_some() {
                    ui.spinner().size(16);
                } else if tool(ui, I::Refresh, tr("刷新变更")) {
                    self.refresh()
                }
                let btn = ui
                    .button(tr("Git 操作"))
                    .icon(I::More)
                    .icon_only()
                    .tooltip(keys.hint(Cmd::GitMenu, "Git 操作"))
                    .small()
                    .ghost()
                    .response();
                ui.dropdown_menu(&btn).children(|ui| {
                    if keys
                        .menu(ui, Cmd::Branch, "分支…")
                        .icon(I::GitBranch)
                        .clicked()
                    {
                        self.ask(Prompt::Branch)
                    }
                    if keys
                        .menu(ui, Cmd::Stash, "储藏与恢复…")
                        .icon(I::Archive)
                        .clicked()
                    {
                        self.ask(Prompt::Stashes)
                    }
                    if keys.menu(ui, Cmd::Remote, "添加远端…").clicked() {
                        self.ask(Prompt::Remote)
                    }
                    for r in &self.refs.remotes {
                        if ui
                            .menu_item(translated!("远端 · {r}", "Remote · {r}"))
                            .checked(self.remote == *r)
                            .clicked()
                        {
                            self.remote = r.clone()
                        }
                    }
                    if keys.menu(ui, Cmd::Fetch, "获取  Fetch…").clicked() {
                        self.queue(Task::Review(Action::Fetch(self.remote.clone())))
                    }
                    if keys.menu(ui, Cmd::Pull, "拉取  Pull…").clicked() {
                        self.pull()
                    }
                    if keys.menu(ui, Cmd::Push, "推送…").clicked() {
                        self.push()
                    }
                    if keys.menu(ui, Cmd::CloneRepo, "克隆仓库…").clicked() {
                        self.ask(Prompt::Clone)
                    }
                });
            });
        if !self.ready || !self.found {
            if self.ready {
                self.focus_message = false;
            }
            ui.column().fill().px(16).center().gap(10).children(|ui| {
                ui.icon(I::GitBranch).size(28).text_color(dim(t));
                if !self.ready {
                    ui.text(tr("正在读取工作树…")).muted();
                } else {
                    ui.text(tr("当前项目未加入 Git")).font_semibold();
                    ui.text(tr("在本机管理版本，或克隆现有项目。"))
                        .text_sm()
                        .muted();
                    if ui.button(tr("初始化仓库")).primary().clicked() {
                        self.ask(Prompt::Init)
                    }
                    if ui.button(tr("克隆仓库…")).ghost().clicked() {
                        self.ask(Prompt::Clone)
                    }
                }
            });
            return;
        }
        ui.row()
            .w_fill()
            .h(28)
            .px(9)
            .gap(3)
            .items_center()
            .children(|ui| {
                if branches::button(ui, &self.status.branch, I::ChevronDown).clicked() {
                    self.ask(Prompt::Branch)
                }
                ui.spacer();
                if ui
                    .button(format!("{}", self.status.behind))
                    .small()
                    .ghost()
                    .icon(I::ArrowDownLeft)
                    .tooltip(keys.hint(Cmd::Pull, "拉取"))
                    .clicked()
                {
                    self.pull()
                }
                if ui
                    .button(format!("{}", self.status.ahead))
                    .small()
                    .ghost()
                    .icon(I::ArrowUpRight)
                    .tooltip(keys.hint(Cmd::Push, "推送"))
                    .clicked()
                {
                    self.push()
                }
            });
        if !self.status.operation.is_empty() {
            ui.row()
                .w_fill()
                .h(30)
                .bg(t.muted)
                .px(8)
                .gap(4)
                .items_center()
                .children(|ui| {
                    ui.text(translated!("{} 暂停", "{} paused", self.status.operation))
                        .text_sm()
                        .text_color(t.warning)
                        .w_fill();
                    if ui.button(tr("中止")).small().ghost().clicked() {
                        self.queue(Task::Review(Action::Abort))
                    }
                    if ui.button(tr("继续")).small().clicked() {
                        self.queue(Task::Review(Action::Continue))
                    }
                });
        }
        line(ui);
        self.filter_bar(ui, Scope::Changes);
        if self.rows.is_empty() {
            ui.column().fill().center().gap(7).children(|ui| {
                ui.icon(I::Check).size(22).text_color(t.success);
                ui.text(tr("工作区没有变更")).muted();
                if ui.button(tr("查看提交历史")).small().ghost().clicked() {
                    self.history(None)
                }
            });
        } else {
            ui.column()
                .fill()
                .pt(6)
                .px(6)
                .children(|ui| self.entries(ui, t));
        }
        let height = 140.
            * ui.animate_with(
                "git-message",
                (self.message.lines().count() as f32 * 20. + 16.).clamp(64., 140.) / 140.,
                motion(SLIDE_MS),
            );
        ui.column().w_fill().px(8).pb(8).gap(6).children(|ui| {
            ui.row().w_fill().h(24).items_center().children(|ui| {
                if ui
                    .button(tr("储藏"))
                    .small()
                    .ghost()
                    .icon(I::Archive)
                    .clicked()
                {
                    self.ask(Prompt::Stashes)
                }
                ui.spacer();
                if tool(ui, I::Sparkle, tr("使用本机 AI 生成提交说明")) {
                    self.ask(Prompt::Generate)
                }
            });
            let message = ui
                .textarea(&mut self.message)
                .placeholder(tr("提交说明"))
                .aria_label(tr("提交说明"))
                .h(height)
                .w_fill()
                .response();
            if std::mem::take(&mut self.focus_message) && !self.rows.is_empty() {
                ui.focus(&message);
                self.focus = Scope::Message;
            } else if message.focused() {
                self.focus = Scope::Message;
            } else if self.focus == Scope::Message {
                self.focus = Scope::Changes;
            }
            ui.row().w_fill().gap(4).items_center().children(|ui| {
                let n = self.status.staged.len().saturating_sub(self.skip.len());
                if ui
                    .button(translated!("提交 {n} 个文件", "Commit files ({n})"))
                    .primary()
                    .w_fill()
                    .tooltip(keys.hint(Cmd::Commit, "Git 预览提交"))
                    .disabled(n == 0 || self.writing())
                    .clicked()
                {
                    self.commit(false)
                }
                let b = ui
                    .button(tr("其他提交方式"))
                    .primary()
                    .icon(I::ChevronDown)
                    .icon_only()
                    .tooltip(tr("其他提交方式"))
                    .response();
                ui.dropdown_menu(&b).children(|ui| {
                    if ui.menu_item(tr("提交并推送…")).clicked() {
                        self.commit(true)
                    }
                });
            });
        });
    }
    fn entries(&mut self, ui: &mut Ui<'_>, t: Theme) {
        let mut collapse = None;
        let mut inspect = None;
        let range = self.selection();
        let mut stage = None;
        let mut history = None;
        let groups = [
            &self.status.conflicts,
            &self.status.staged,
            &self.status.changes,
        ];
        let rows = &self.rows;
        let titles = [tr("冲突"), tr("已暂存"), tr("更改")];
        let list = ui.list(rows.len()).row_height(ROW).fill().show(|ui, i| {
            let (group, idx) = rows[i];
            let entries = groups[group];
            let Some(idx) = idx else {
                let closed = self.hidden.contains(&group);
                let active = self.focus == Scope::Changes && self.cursor == i;
                let (all, r) = ui
                    .row()
                    .h(ROW)
                    .w_fill()
                    .px(4)
                    .gap(5)
                    .rounded(4)
                    .bg(if active { selected(t) } else { t.surface })
                    .hover(|s| s.bg(t.muted))
                    .items_center()
                    .children_with_response(|ui| {
                        ui.icon(if closed {
                            I::ChevronRight
                        } else {
                            I::ChevronDown
                        })
                        .size(14)
                        .text_color(dim(t));
                        ui.text(titles[group]).font_semibold().text_sm();
                        ui.text(entries.len()).text_sm().muted();
                        ui.spacer();
                        group != 0
                            && tool(
                                ui,
                                if group == 1 { I::Minus } else { I::Plus },
                                if group == 1 {
                                    tr("全部取消暂存")
                                } else {
                                    tr("全部暂存")
                                },
                            )
                    });
                if all {
                    stage = Some((entries.iter().map(|e| e.path.clone()).collect(), group == 2))
                } else if r.clicked() {
                    self.cursor = i;
                    self.focus = Scope::Changes;
                    collapse = Some(group)
                }
                return;
            };
            let e = &entries[idx];
            let path = &e.path;
            let side = match group {
                0 => Side::Conflict,
                1 => Side::Staged,
                _ => Side::Working,
            };
            let active = if self.focus == Scope::Changes {
                range.contains(&i)
            } else {
                self.active
                    && self
                        .compare
                        .as_ref()
                        .is_some_and(|v| v.path == *path && v.side == side)
            };
            let color = match e.code {
                'A' | '?' => t.success,
                'D' | 'U' => t.danger,
                _ => blue(t),
            };
            let name = self
                .names
                .get(path)
                .map(String::as_str)
                .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
            let (handled, row) = ui
                .row()
                .h(ROW)
                .w_fill()
                .pl(14)
                .pr(3)
                .gap(4)
                .items_center()
                .rounded(5)
                .bg(if active { selected(t) } else { t.surface })
                .hover(|s| s.bg(if active { selected(t) } else { t.muted }))
                .children_with_response(|ui| {
                    if group == 1 {
                        let mut picked = !self.skip.contains(path);
                        if ui
                            .checkbox(&mut picked, "")
                            .aria_label(translated!("选择提交 {path}", "Include {path} in commit"))
                            .changed()
                        {
                            if picked {
                                self.skip.remove(path);
                            } else {
                                self.skip.insert(path.clone());
                            }
                        }
                    }
                    ui.icon(I::FileGit).size(14).text_color(color);
                    ui.text(name).w_fill().truncate().tooltip(path);
                    ui.text(e.code).text_sm().mono().text_color(color);
                    if tool(ui, I::History, tr("文件历史")) {
                        history = Some(path.clone());
                        return true;
                    }
                    if group != 0
                        && tool(
                            ui,
                            if group == 1 { I::Minus } else { I::Plus },
                            if group == 1 {
                                tr("取消暂存")
                            } else {
                                tr("暂存")
                            },
                        )
                    {
                        stage = Some((vec![path.clone()], group == 2));
                        return true;
                    }
                    false
                });
            if !handled && row.clicked() {
                inspect = Some(i)
            }
        });
        if std::mem::take(&mut self.reveal) {
            ui.scroll_to_row(&list, self.cursor);
        }
        if let Some(i) = collapse {
            if !self.hidden.remove(&i) {
                self.hidden.insert(i);
            }
            self.rebuild()
        }
        if let Some((paths, add)) = stage {
            self.queue(Task::Stage(paths, add))
        }
        if let Some(i) = inspect {
            self.select_file(i, ui.input().shift)
        }
        if let Some(p) = history {
            self.history(Some(p))
        }
    }
    pub(super) fn inspect(&mut self, path: String, side: Side) {
        self.ignore_inspect = false;
        if self.conflict_edited() {
            if self
                .compare
                .as_ref()
                .is_some_and(|c| c.path == path && c.side == side)
            {
                self.active = true
            } else {
                self.fail(tr("请先保存当前冲突解决结果，或还原编辑"))
            }
            return;
        }
        self.full = false;
        self.queue(Task::Inspect(path, side))
    }
    pub(in crate::desk) fn compare(
        &mut self,
        ui: &mut Ui<'_>,
        visible: f32,
        keys: &shortcuts::Shortcuts,
    ) {
        let t = ui.theme();
        let inset = (ui.title_bar_insets().left - visible).max(8.);
        let right = crate::desk::shell::title_right(ui, 430.);
        self.filter_bar(ui, Scope::Diff);
        let Some(c) = &mut self.compare else { return };
        let jump_key = self.jump.take();
        if jump_key.is_some() || self.filter == Some(Scope::Diff) {
            c.tab = 0;
        }
        let mut action = None;
        let mut jump = None;
        let mut history = false;
        let conflict = c.side == Side::Conflict;
        let title = self
            .names
            .get(&c.path)
            .map(String::as_str)
            .unwrap_or_else(|| c.path.rsplit('/').next().unwrap_or(&c.path));
        let (a, b) = match c.side {
            Side::Staged => ("HEAD", tr("暂存区")),
            Side::Working => (tr("暂存区"), tr("工作区")),
            Side::Conflict => (tr("当前版本"), tr("合入版本")),
            Side::History(_) => (tr("上一次提交"), tr("此提交")),
        };
        ui.row()
            .h(BAR)
            .w_fill()
            .items_center()
            .pl(inset)
            .pr(right + 8.)
            .gap(5)
            .drag_window()
            .children(|ui| {
                if tool(ui, I::Sidebar, &keys.hint(Cmd::Sidebar, "侧边栏")) {
                    self.open = true
                }
                ui.icon(I::GitCompare).size(16).text_color(blue(t));
                ui.text(title)
                    .font_medium()
                    .truncate()
                    .w_fill()
                    .tooltip(&c.path);
                if c.tab == 0 && !c.hunks.is_empty() {
                    ui.text(format!("+{}", c.added))
                        .text_sm()
                        .text_color(t.success);
                    ui.text(format!("−{}", c.removed))
                        .text_sm()
                        .text_color(t.danger);
                    for (label, icon, next) in [
                        (tr("上一处差异"), I::ChevronUp, false),
                        (tr("下一处差异"), I::ChevronDown, true),
                    ] {
                        if tool(ui, icon, &keys.hint(Cmd::Hunk(next), label))
                            || jump_key == Some(next)
                        {
                            let len = c.hunks.len();
                            let i = if next {
                                c.hunk.map_or(0, |i| (i + 1) % len)
                            } else {
                                (c.hunk.unwrap_or(0) + len - 1) % len
                            };
                            c.hunk = Some(i);
                            jump = Some(c.hunks[i].saturating_sub(3));
                        }
                    }
                }
                if tool(ui, I::History, tr("文件历史")) {
                    history = true
                }
                if let Side::History(hash) = &c.side
                    && ui.button(tr("恢复此版本")).small().ghost().clicked()
                {
                    action = Some(Action::Restore(c.path.clone(), hash.clone()))
                }
                if tool(ui, I::Close, &keys.hint(Cmd::Close, "关闭差异")) {
                    self.active = false;
                    self.focus = Scope::Changes;
                }
            });
        line(ui);
        ui.row()
            .h(34)
            .w_fill()
            .px(10)
            .items_center()
            .gap(4)
            .children(|ui| {
                let names = if conflict {
                    &[
                        tr("并排差异"),
                        tr("接口变化"),
                        tr("解决冲突"),
                        tr("共同祖先"),
                    ][..]
                } else if c.path.ends_with(".md") {
                    c.tab = 0;
                    &[tr("并排差异")][..]
                } else {
                    &[tr("并排差异"), tr("接口变化")][..]
                };
                super::super::editor::tabs(ui, &mut c.tab, names, names.len());
                ui.spacer();
                let risks = c.diff.fields.iter().filter(|r| r.risk).count();
                if risks > 0 {
                    ui.text(translated!("{risks} 项需检查", "Review {risks} changes"))
                        .text_color(t.warning)
                        .text_sm();
                }
            });
        line(ui);
        match c.tab {
            1 => {
                ui.row()
                    .h(30)
                    .w_fill()
                    .items_center()
                    .px(12)
                    .bg(t.muted)
                    .children(|ui| {
                        for name in [tr("字段"), a, b] {
                            ui.text(name).text_sm().muted().w_fill();
                        }
                    });
                if c.diff.fields.is_empty() {
                    ui.text(tr("未检测到结构变化，原文请查看并排差异。"))
                        .muted();
                }
                ui.list(c.diff.fields.len())
                    .row_height(30)
                    .fill()
                    .show(|ui, i| {
                        let row = &c.diff.fields[i];
                        ui.row()
                            .fill()
                            .items_center()
                            .gap(5)
                            .px(12)
                            .bg(if i % 2 == 0 { t.surface } else { t.muted })
                            .children(|ui| {
                                for (s, color) in [
                                    (&row.field, if row.risk { t.warning } else { t.foreground }),
                                    (&row.before, t.danger),
                                    (&row.after, t.success),
                                ] {
                                    ui.text(s)
                                        .text_sm()
                                        .text_color(color)
                                        .w_fill()
                                        .truncate()
                                        .tooltip(s)
                                        .selectable();
                                }
                            });
                    });
            }
            2 => {
                ui.row()
                    .w_fill()
                    .h(34)
                    .items_center()
                    .px(8)
                    .gap(4)
                    .children(|ui| {
                        let markers = c.merged.contains("<<<<<<< ");
                        let has_markers = c.diff.merged.contains("<<<<<<< ");
                        for (label, pick) in [(tr("采用当前"), true), (tr("采用对方"), false)]
                        {
                            if ui
                                .button(label)
                                .disabled(!markers && has_markers)
                                .small()
                                .clicked()
                                && !wingapi_git::resolve_next(&mut c.merged, pick)
                                && !has_markers
                            {
                                c.merged = if pick {
                                    c.diff.left.clone()
                                } else {
                                    c.diff.right.clone()
                                }
                            }
                        }
                        if tool(ui, I::RotateCcw, tr("还原编辑")) {
                            c.merged = c.diff.merged.clone()
                        }
                        ui.spacer();
                        if ui.button(tr("标记已解决")).small().primary().clicked() {
                            action = Some(Action::Resolve {
                                path: c.path.clone(),
                                source: c.diff.merged.clone(),
                                result: c.merged.clone(),
                            })
                        }
                    });
                if let Some((_, tail)) = c.merged.split_once("<<<<<<< ")
                    && let Some((_, body)) = tail.split_once('\n')
                    && let Some((first, other)) = body.split_once("=======")
                    && let Some((right, _)) = other.split_once(">>>>>>> ")
                {
                    let (left, ancestor) = first
                        .split_once("||||||| ")
                        .map_or((first, None), |(a, tail)| {
                            (a, tail.split_once('\n').map(|(_, s)| s))
                        });
                    ui.row().w_fill().h(94).gap(3).children(|ui| {
                        for (name, s, color) in [
                            (tr("当前版本"), Some(left), blue(t)),
                            (tr("共同祖先"), ancestor, dim(t)),
                            (
                                tr("合入版本"),
                                Some(right.trim_start_matches(['\n', '\r'])),
                                t.success,
                            ),
                        ] {
                            if let Some(text) = s {
                                ui.column()
                                    .w_fill()
                                    .h_fill()
                                    .p(6)
                                    .bg(t.surface.mix(color, 0.09))
                                    .children(|ui| {
                                        ui.text(name).text_sm().font_medium().text_color(color);
                                        let lines = text.lines().collect::<Vec<_>>();
                                        ui.list(lines.len()).row_height(19).fill().show(|ui, i| {
                                            ui.text(lines[i])
                                                .mono()
                                                .text_sm()
                                                .w_fill()
                                                .truncate()
                                                .tooltip(lines[i])
                                                .selectable();
                                        });
                                    });
                            }
                        }
                    });
                }
                ui.text(if c.merged.is_empty() {
                    tr("保存空内容会接受文件删除，请核对后确认。")
                } else {
                    tr("每次处理下一处冲突。变基时当前侧是基线，对方是正在重放的提交。")
                })
                .muted()
                .text_sm()
                .truncate()
                .w_fill();
                ui.textarea(&mut c.merged)
                    .mono()
                    .w_fill()
                    .h_fill()
                    .aria_label(tr("合并结果"));
            }
            3 => panels::code(ui, &c.diff.base, ui.window_size().0 - visible - 40., false),
            _ => {
                ui.row()
                    .h(27)
                    .w_fill()
                    .items_center()
                    .bg(t.muted)
                    .children(|ui| {
                        for label in [a, b] {
                            ui.column().w_fill().pl(12).children(|ui| {
                                ui.text(label).muted().text_sm();
                            });
                        }
                    });
                ui.key((&c.path, "lines"), |ui| {
                    let matches = if self.filter == Some(Scope::Diff) && !self.query.is_empty() {
                        let q = self.query.to_lowercase();
                        Some(
                            c.diff
                                .rows
                                .iter()
                                .enumerate()
                                .filter_map(|(i, line)| {
                                    (line
                                        .a
                                        .is_some_and(|j| c.left[j].to_lowercase().contains(&q))
                                        || line.b.is_some_and(|j| {
                                            c.right[j].to_lowercase().contains(&q)
                                        }))
                                    .then_some(i)
                                })
                                .collect::<Vec<_>>(),
                        )
                    } else {
                        None
                    };
                    let list = ui
                        .list(matches.as_ref().map_or(c.diff.rows.len(), Vec::len))
                        .row_height(21)
                        .fill()
                        .show(|ui, i| {
                            let row = &c.diff.rows[matches.as_ref().map_or(i, |v| v[i])];
                            ui.row().fill().items_center().children(|ui| {
                                for (lines, idx, color) in
                                    [(&c.left, row.a, t.danger), (&c.right, row.b, t.success)]
                                {
                                    let bg = if idx.is_none() {
                                        t.muted
                                    } else if row.changed {
                                        t.surface.mix(color, 0.13)
                                    } else {
                                        t.surface
                                    };
                                    ui.row()
                                        .w_fill()
                                        .h(21)
                                        .items_center()
                                        .bg(bg)
                                        .gap(6)
                                        .children(|ui| {
                                            if let Some(j) = idx {
                                                ui.text(j + 1)
                                                    .w(40)
                                                    .mono()
                                                    .text_sm()
                                                    .text_align(cpui::Align::End)
                                                    .text_color(dim(t));
                                                ui.text(&lines[j])
                                                    .mono()
                                                    .w_fill()
                                                    .truncate()
                                                    .tooltip(&lines[j])
                                                    .selectable();
                                            }
                                        });
                                }
                            });
                        });
                    if let Some(row) = jump {
                        ui.set_top_row(
                            &list,
                            matches.as_ref().map_or(row, |v| {
                                v.partition_point(|&i| i < row)
                                    .min(v.len().saturating_sub(1))
                            }),
                            0.,
                        )
                    }
                });
            }
        }
        if history {
            let path = c.path.clone();
            self.history(Some(path))
        }
        if let Some(a) = action {
            self.queue(Task::Review(a))
        }
    }
    pub(in crate::desk) fn bottom(
        &mut self,
        ui: &mut Ui<'_>,
        keys: &shortcuts::Shortcuts,
        busy: bool,
    ) {
        let t = ui.theme();
        let inset = if self.full { ui.title_bar_insets() } else { Default::default() };
        let max = ui.window_size().1 - 38.;
        let height = if self.full {
            max
        } else {
            if self.drag_height == 0. {
                340.
            } else {
                self.drag_height
            }
            .clamp(200., (max - 320.).max(200.))
        };
        let h = height
            * ui.animate_with(
                "git-log-height",
                if self.log_open { 1. } else { 0. },
                motion(SIDEBAR_MS),
            );
        if h < 1. {
            return;
        }
        let (_, area) = ui
            .column()
            .h(h)
            .w_fill()
            .px(MARGIN)
            .overflow_hidden()
            .children_with_response(|ui| {
                let (_, handle) = ui
                    .row()
                    .w_fill()
                    .h(6)
                    .hover(|s| s.bg(t.accent))
                    .children_with_response(|_| {});
                if let Some((_, y)) = ui.input().pointer {
                    if handle.hovered() && ui.input().pressed && !self.full {
                        self.drag = Some((y, height))
                    }
                    if let Some((from, base)) = self.drag {
                        self.drag_height = (base + from - y).clamp(200., max.max(200.))
                    }
                }
                if !ui.input().down {
                    self.drag = None
                }
                ui.column()
                    .w_fill()
                    .h((height - 6.).max(1.))
                    .rounded(RADIUS)
                    .overflow_hidden()
                    .bg(t.surface)
                    .children(|ui| {
                        ui.row()
                            .h(32)
                            .w_fill()
                            .pl(inset.left + 9.)
                            .pr(inset.right + 9.)
                            .gap(5)
                            .items_center()
                            .children(|ui| {
                                ui.icon(I::GitBranch).size(15).text_color(blue(t));
                                if ui.button(tr("Git 日志")).ghost().small().clicked() {
                                    self.history(None)
                                }
                                if let Some(p) = &self.log_path {
                                    ui.text(p).muted().text_sm().truncate().w_fill();
                                } else {
                                    ui.spacer()
                                }
                                if tool(ui, I::Refresh, &keys.hint(Cmd::RefreshLog, "刷新日志"))
                                {
                                    self.refresh_log()
                                }
                                if tool(
                                    ui,
                                    if self.full { I::Shrink } else { I::Expand },
                                    tr("最大化或还原"),
                                ) {
                                    self.full = !self.full
                                }
                                if tool(ui, I::Close, tr("隐藏 Git 日志")) {
                                    self.toggle_log()
                                }
                            });
                        line(ui);
                        self.filter_bar(ui, Scope::Log);
                        self.graph(ui, t);
                    });
            });
        if !busy && self.log_open && shortcuts::clicked_in(ui, &area) {
            self.focus = Scope::Log;
        }
    }
    fn graph(&mut self, ui: &mut Ui<'_>, t: Theme) {
        let mut file = None;
        let mut pick = None;
        let mut more = false;
        ui.row().fill().children(|ui| {
            let filtered;
            let rows = if self.filter == Some(Scope::Log) && !self.query.is_empty() {
                filtered = self
                    .log
                    .rows
                    .iter()
                    .filter(|r| self.log_matches(r))
                    .cloned()
                    .collect::<Vec<_>>();
                &filtered
            } else {
                &self.log.rows
            };
            if rows.is_empty() {
                ui.column().fill().center().children(|ui| {
                    ui.text(if self.active_task.is_some() {
                        tr("正在读取提交…")
                    } else {
                        tr("暂无提交")
                    })
                    .muted();
                });
            } else {
                let list = ui
                    .list(rows.len() + usize::from(self.log.more))
                    .row_height(24)
                    .fill()
                    .show(|ui, i| {
                        if i == rows.len() {
                            more = ui.button(tr("加载更多提交")).small().ghost().clicked();
                            return;
                        }
                        let row = &rows[i];
                        let picked = !row.hash.is_empty() && row.hash == self.selected;
                        let (_, r) = ui
                            .row()
                            .fill()
                            .pl(10)
                            .pr(10)
                            .items_center()
                            .gap(8)
                            .bg(if picked { selected(t) } else { t.surface })
                            .hover(|s| s.bg(t.muted))
                            .children_with_response(|ui| {
                                paint_graph(ui, &row.graph, t);
                                if row.hash.is_empty() {
                                    return;
                                }
                                if !row.refs.is_empty() {
                                    ui.text(row.refs.chars().take(24).collect::<String>())
                                        .text_color(blue(t))
                                        .text_sm()
                                        .tooltip(&row.refs);
                                }
                                ui.text(&row.title).w_fill().truncate().tooltip(&row.title);
                                ui.text(&row.author).w(88).truncate().text_sm().muted();
                                ui.text(&row.date).w(80).text_sm().muted();
                                ui.text(&row.hash[..8]).mono().text_sm().muted();
                            });
                        if r.clicked() && !row.hash.is_empty() {
                            pick = Some(row.hash.clone())
                        }
                    });
                if self.reveal_log
                    && let Some(i) = rows.iter().position(|r| r.hash == self.selected)
                {
                    ui.scroll_to_row(&list, i);
                }
            }
            if !self.selected.is_empty() {
                ui.column().h_fill().w(1).bg(t.border).children(|_| {});
                ui.column().h_fill().w(248).px(8).children(|ui| {
                    ui.row().w_fill().h(28).items_center().children(|ui| {
                        ui.text(translated!("项目文件 · {}", "Files · {}", self.files.len()))
                            .font_medium()
                            .text_sm();
                        ui.spacer();
                        if tool(ui, I::Copy, tr("复制提交 ID")) {
                            ui.copy_text(&self.selected)
                        }
                        if tool(ui, I::Close, tr("关闭文件列表")) {
                            self.clear_commit();
                        }
                    });
                    let list = ui
                        .list(self.files.len())
                        .row_height(24)
                        .fill()
                        .show(|ui, i| {
                            let p = &self.files[i];
                            if ui
                                .button(p.rsplit('/').next().unwrap_or(p))
                                .small()
                                .ghost()
                                .icon(if self.log_files && self.file_cursor == i {
                                    I::ChevronRight
                                } else {
                                    I::FileGit
                                })
                                .tooltip(p)
                                .clicked()
                            {
                                file = Some(i)
                            }
                        });
                    if self.reveal_log && !self.files.is_empty() {
                        ui.scroll_to_row(&list, self.file_cursor);
                    }
                });
            }
        });
        self.reveal_log = false;
        if more {
            self.limit += 100;
            self.queue(Task::Log(self.log_path.clone(), self.limit))
        }
        if let Some(h) = pick {
            self.pick_commit(h);
        }
        if let Some(i) = file {
            self.log_files = true;
            self.file_cursor = i;
            self.show_log_diff();
        }
    }
}
fn paint_graph(ui: &mut Ui<'_>, graph: &str, t: Theme) {
    let colors: [Color; 4] = [blue(t), t.success, t.warning, t.danger];
    ui.canvas((graph.len().min(24) as f32 * 8.).max(20.), 24.)
        .paint(|p| {
            for (i, c) in graph.chars().take(24).enumerate() {
                let x = 8. + i as f32 * 8.;
                let color = colors[i / 2 % 4];
                match c {
                    '*' | '|' => {
                        p.line((x, 0.), (x, 24.), 1.6, color);
                        if c == '*' {
                            p.circle((x, 12.), 3.2, 3.5, color)
                        }
                    }
                    '/' => p.line((x + 8., 0.), (x - 8., 24.), 1.6, color),
                    '\\' => p.line((x - 8., 0.), (x + 8., 24.), 1.6, color),
                    '-' | '_' => p.line((x - 4., 12.), (x + 4., 12.), 1.6, color),
                    _ => {}
                }
            }
        });
}
