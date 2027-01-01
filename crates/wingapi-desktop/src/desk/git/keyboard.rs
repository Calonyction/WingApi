//! 变更列表、提交说明和日志共用侧栏，但按键只交给当前区域。
use super::*;
use commands::Action as Cmd;

impl Panel {
    pub(in crate::desk) fn has_pending_diff(&self) -> bool {
        self.active_task.is_some()
            || self
                .queue
                .iter()
                .any(|task| matches!(task, Task::Inspect(..)))
    }

    pub(in crate::desk) fn escape(&mut self) -> bool {
        match self.focus {
            Scope::Changes if self.anchor.take().is_some() => {}
            Scope::Diff => self.leave_diff(),
            Scope::Changes | Scope::Message if self.open => self.toggle(),
            Scope::Log if self.log_open => self.toggle_log(),
            _ => return false,
        }
        true
    }

    fn entry(&self, i: usize) -> Option<(String, Side)> {
        let &(group, idx) = self.rows.get(i)?;
        let (items, side) = match group {
            0 => (&self.status.conflicts, Side::Conflict),
            1 => (&self.status.staged, Side::Staged),
            _ => (&self.status.changes, Side::Working),
        };
        Some((items.get(idx?)?.path.clone(), side))
    }
    pub(super) fn selection(&self) -> std::ops::RangeInclusive<usize> {
        let other = self.anchor.unwrap_or(self.cursor);
        self.cursor.min(other)..=self.cursor.max(other)
    }
    pub(in crate::desk) fn filter_bar(&mut self, ui: &mut Ui<'_>, scope: Scope) {
        if self.filter != Some(scope) {
            return;
        }
        let mut close = false;
        ui.row()
            .w_fill()
            .h(32)
            .px(8)
            .items_center()
            .gap(4)
            .children(|ui| {
                let field = ui
                    .text_input(&mut self.query)
                    .small()
                    .placeholder(tr("查找当前内容"))
                    .aria_label(tr("查找当前内容"))
                    .w_fill()
                    .response();
                if std::mem::take(&mut self.focus_filter) {
                    ui.focus(&field);
                    ui.select_text(&field, 0..self.query.len());
                }
                if field.focused() {
                    self.focus = Scope::Filter;
                }
                if field.changed() {
                    match scope {
                        Scope::Changes => self.rebuild(),
                        Scope::Log
                            if !self
                                .log
                                .rows
                                .iter()
                                .any(|r| r.hash == self.selected && self.log_matches(r)) =>
                        {
                            self.clear_commit();
                        }
                        _ => {}
                    }
                }
                if field.submitted() {
                    self.focus = scope;
                    ui.clear_focus();
                }
                close = tool(ui, I::Close, tr("关闭"));
            });
        if close {
            self.close_filter();
        }
    }
    pub(in crate::desk) fn close_filter(&mut self) {
        if let Some(scope) = self.filter.take() {
            if self.focus == Scope::Filter {
                self.focus = scope;
            }
            self.query.clear();
            self.focus_filter = false;
            if scope == Scope::Changes {
                self.rebuild();
            }
        }
    }
    pub(super) fn select_file(&mut self, i: usize, extend: bool) {
        self.anchor = if extend {
            self.anchor.or(Some(self.cursor))
        } else {
            None
        };
        self.cursor = i;
        self.reveal = true;
        self.focus = Scope::Changes;
        if let Some((p, s)) = self.entry(i) {
            self.inspect(p, s);
        }
    }
    fn jump_file(&mut self, forward: bool) {
        let Some(c) = &self.compare else { return };
        if let Side::History(hash) = &c.side {
            if *hash != self.selected || self.files.is_empty() {
                return;
            }
            let n = self.files.len();
            let at = self.files.iter().position(|p| *p == c.path).unwrap_or(0);
            self.file_cursor = (at + if forward { 1 } else { n - 1 }) % n;
            self.show_log_diff();
        } else {
            let n = self.rows.len();
            let at = (0..n)
                .find(|&i| {
                    self.entry(i)
                        .is_some_and(|(p, s)| p == c.path && s == c.side)
                })
                .unwrap_or(self.cursor);
            if let Some(i) = (1..=n)
                .map(|offset| (at + if forward { offset } else { n - offset }) % n)
                .find(|&i| self.rows[i].1.is_some())
            {
                self.select_file(i, false);
                self.focus = Scope::Diff;
            }
        }
    }
    pub(in crate::desk) fn command(&mut self, ui: &mut Ui<'_>, cmd: Cmd) -> Option<String> {
        if matches!(
            cmd,
            Cmd::Git
                | Cmd::ShowCommit
                | Cmd::Pull
                | Cmd::Push
                | Cmd::Branch
                | Cmd::Stash
                | Cmd::Fetch
                | Cmd::Remote
                | Cmd::CloneRepo
        ) {
            self.full = false;
            if !self.open {
                self.toggle();
            }
        }
        match cmd {
            Cmd::Git | Cmd::ShowCommit => {
                self.close_filter();
                ui.clear_focus();
                self.focus_message = cmd == Cmd::ShowCommit;
                self.focus = Scope::Changes;
                self.reveal = true;
                self.refresh();
            }
            Cmd::Pull | Cmd::Push | Cmd::Fetch => self.sync(cmd),
            Cmd::Log => {
                ui.clear_focus();
                self.toggle_log();
            }
            Cmd::Branch => self.ask(Prompt::Branch),
            Cmd::Remote => self.ask(Prompt::Remote),
            Cmd::Stash => self.ask(Prompt::Stashes),
            Cmd::CloneRepo => self.ask(Prompt::Clone),
            Cmd::RefreshLog => self.refresh_log(),
            Cmd::Diff if self.focus == Scope::Log => self.show_log_diff(),
            Cmd::Diff => {
                if let Some((p, s)) = self.entry(self.cursor) {
                    self.inspect(p, s);
                    self.focus = Scope::Diff;
                }
            }
            Cmd::HistoryFile | Cmd::Source => {
                let path = if self.focus == Scope::Diff {
                    self.compare.as_ref().map(|c| c.path.clone())
                } else {
                    self.entry(self.cursor).map(|e| e.0)
                };
                if cmd == Cmd::Source {
                    return path;
                }
                if path.is_some() {
                    self.history(path)
                }
            }
            Cmd::Rollback => {
                let paths: BTreeSet<_> = self
                    .selection()
                    .filter_map(|i| self.entry(i).map(|e| e.0))
                    .collect();
                if !paths.is_empty() {
                    self.queue(Task::Review(Action::Rollback(paths.into_iter().collect())));
                }
            }
            Cmd::Hunk(next) => self.jump = Some(next),
            Cmd::DiffFile(next) => self.jump_file(next),
            _ => {}
        }
        None
    }

    pub(super) fn refresh_log(&mut self) {
        self.refresh();
        self.queue(Task::Log(self.log_path.clone(), self.limit));
    }

    pub(super) fn log_matches(&self, row: &wingapi_git::Commit) -> bool {
        if self.filter != Some(Scope::Log) || self.query.is_empty() {
            return true;
        }
        let query = self.query.to_lowercase();
        [&row.hash, &row.refs, &row.title, &row.author, &row.date]
            .iter()
            .any(|s| s.to_lowercase().contains(&query))
    }
    pub(super) fn clear_commit(&mut self) {
        self.selected.clear();
        self.files.clear();
        self.file_cursor = 0;
        self.log_files = false;
        self.pending_diff = false;
    }
    pub(super) fn pick_commit(&mut self, hash: String) {
        self.clear_commit();
        self.selected = hash.clone();
        self.reveal_log = true;
        self.queue(Task::Files(hash));
    }
    pub(super) fn show_log_diff(&mut self) {
        if self.selected.is_empty() {
            if let Some(c) = self
                .log
                .rows
                .iter()
                .find(|r| !r.hash.is_empty() && self.log_matches(r))
            {
                self.pick_commit(c.hash.clone());
                self.pending_diff = true;
            }
        } else if let Some(file) = self.files.get(self.file_cursor) {
            self.inspect(file.clone(), Side::History(self.selected.clone()));
            self.focus = Scope::Diff;
        } else if self.active_task.is_some() || !self.queue.is_empty() {
            self.pending_diff = true;
        }
    }
    fn log_key(&mut self, key: Key) {
        let rows = &self.log.rows;
        let i = rows
            .iter()
            .position(|c| c.hash == self.selected && !c.hash.is_empty());
        let valid = |r: &&wingapi_git::Commit| !r.hash.is_empty() && self.log_matches(r);
        let target = match key {
            Key::Tab if !self.files.is_empty() => {
                self.log_files = !self.log_files;
                return;
            }
            Key::Enter => {
                self.show_log_diff();
                return;
            }
            Key::Down | Key::Up if self.log_files => {
                self.file_cursor = self
                    .file_cursor
                    .saturating_add_signed(if key == Key::Down { 1 } else { -1 })
                    .min(self.files.len().saturating_sub(1));
                self.reveal_log = true;
                return;
            }
            Key::Down => rows.iter().skip(i.map_or(0, |i| i + 1)).find(valid),
            Key::Up => rows[..i.unwrap_or(rows.len())].iter().rev().find(valid),
            Key::Right => i.and_then(|i| {
                rows.iter()
                    .filter(valid)
                    .find(|p| rows[i].parents.contains(&p.hash))
            }),
            Key::Left => i.and_then(|i| {
                rows[..i]
                    .iter()
                    .rev()
                    .filter(valid)
                    .find(|c| c.parents.contains(&self.selected))
            }),
            _ => None,
        };
        if let Some(target) = target {
            self.pick_commit(target.hash.clone());
        }
    }
    pub(in crate::desk) fn navigate(&mut self, ui: &mut Ui<'_>) -> Option<String> {
        // 未绑定的组合键不能降级成普通回车、方向键或 Tab。
        if ui
            .input()
            .shortcuts
            .iter()
            .any(|s| s.mods.cmd || s.mods.ctrl || s.mods.alt)
        {
            return None;
        }
        if self.focus == Scope::Message && ui.take_key(Key::Tab) {
            self.focus = Scope::Changes;
            ui.clear_focus();
            self.reveal = true;
            return None;
        }
        if !matches!(self.focus, Scope::Changes | Scope::Log) {
            return None;
        }
        let key = [
            Key::Down,
            Key::Up,
            Key::Left,
            Key::Right,
            Key::Tab,
            Key::Enter,
            Key::Space,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
        ]
        .into_iter()
        .find(|&key| ui.key_pressed(key) && ui.take_key(key))?;
        if self.focus == Scope::Log {
            self.log_key(key);
            return None;
        }
        if key == Key::Tab {
            self.focus_message = true;
            return None;
        }
        let &(group, idx) = self.rows.get(self.cursor)?;
        let last = self.rows.len() - 1;
        match key {
            Key::Left | Key::Right => {
                if key == Key::Left {
                    self.hidden.insert(group);
                } else {
                    self.hidden.remove(&group);
                }
                self.rebuild();
                self.cursor = self.rows.iter().position(|r| r.0 == group).unwrap_or(0);
                self.reveal = true;
            }
            Key::Space => {
                let selected: Vec<_> = self
                    .selection()
                    .filter_map(|i| self.entry(i))
                    .filter(|(_, s)| *s == Side::Staged)
                    .collect();
                let skip = selected.iter().any(|(p, _)| !self.skip.contains(p));
                for (p, _) in selected {
                    if skip {
                        self.skip.insert(p);
                    } else {
                        self.skip.remove(&p);
                    }
                }
            }
            Key::Enter if idx.is_some() => return self.entry(self.cursor).map(|e| e.0),
            Key::Enter => {
                if !self.hidden.remove(&group) {
                    self.hidden.insert(group);
                }
                self.rebuild();
            }
            _ => {
                let i = match key {
                    Key::Down => (self.cursor + 1..=last)
                        .find(|&i| {
                            self.rows[i].1.is_some() || self.hidden.contains(&self.rows[i].0)
                        })
                        .unwrap_or(self.cursor),
                    Key::Up => (0..self.cursor)
                        .rev()
                        .find(|&i| {
                            self.rows[i].1.is_some() || self.hidden.contains(&self.rows[i].0)
                        })
                        .unwrap_or(self.cursor),
                    Key::Home => 0,
                    Key::End => last,
                    Key::PageUp => self.cursor.saturating_sub(10),
                    _ => (self.cursor + 10).min(last),
                };
                self.select_file(
                    i,
                    ui.input().shift || ui.input().shortcuts.iter().any(|s| s.mods.shift),
                );
            }
        }
        None
    }
}
