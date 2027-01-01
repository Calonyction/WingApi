//! 快捷键只保存本机覆盖项。命令面板、菜单提示和按键处理共用同一份绑定。
use super::*;
use commands::{Action, COMMANDS};
use cpui::KeyCode;
use std::collections::BTreeMap;

pub(super) fn matches_name(name: &str, query: &str) -> bool {
    query.is_empty()
        || name.to_ascii_lowercase().contains(query)
        || crate::language::english_label(name)
            .to_ascii_lowercase()
            .contains(query)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Scope {
    #[default]
    Request,
    Response,
    Sidebar,
    Changes,
    Message,
    Diff,
    Log,
    Filter,
}

pub(super) fn clicked_in(ui: &Ui<'_>, area: &cpui::Response) -> bool {
    ui.input().pressed
        && ui
            .input()
            .pointer
            .is_some_and(|(x, y)| area.rect().contains(x, y))
}

fn scopes(action: Action) -> &'static [Scope] {
    use Action::*;
    match action {
        Send => &[Scope::Request],
        Commit => &[Scope::Message],
        Diff => &[Scope::Changes, Scope::Log],
        Source | HistoryFile => &[Scope::Changes, Scope::Diff],
        Rollback => &[Scope::Changes],
        Hunk(_) | DiffFile(_) => &[Scope::Diff],
        RefreshLog => &[Scope::Log],
        _ => &[],
    }
}
pub(super) fn available(action: Action, focus: Scope) -> bool {
    scopes(action).is_empty() || scopes(action).contains(&focus)
}

fn overlap(a: Action, b: Action) -> bool {
    scopes(a).is_empty() || scopes(a).iter().any(|s| available(b, *s))
}
fn range(action: Action) -> &'static str {
    use Action::*;
    tr(match action {
        Send => "请求编辑区",
        Commit => "提交说明",
        Diff => "变更与日志",
        Rollback => "变更列表",
        Hunk(_) | DiffFile(_) => "差异区",
        RefreshLog => "Git 日志",
        Source | HistoryFile => "变更与差异",
        Find => "当前区域",
        _ => "全局",
    })
}

const GROUPS: [&str; 10] = [
    "全部",
    "常用",
    "项目与环境",
    "请求与响应",
    "标签页",
    "侧边栏",
    "Git",
    "应用设置",
    "已修改",
    "未设置",
];
fn group(row: &Binding) -> usize {
    use Action::*;
    if row.id.starts_with("git-") {
        return 6;
    }
    match row.action {
        Open
        | Form(Popup::NewProject | Popup::Settings)
        | RecentProjects
        | Environment
        | SwitchEnv
        | Reload => 2,
        Close | CloseTabs(_) | Reopen | Tab(_) | Cycle(_) | Pin => 4,
        Sidebar | View(_) => 5,
        Settings | Commands | Theme | Layout(_) | Form(Popup::Ai) => 7,
        _ => 3,
    }
}

#[derive(Clone)]
struct Binding {
    id: &'static str,
    name: &'static str,
    action: Action,
    default: Option<Shortcut>,
    key: Option<Shortcut>,
    extra: Option<Shortcut>,
    default_extra: Option<Shortcut>,
    label: String,
}

impl Binding {
    fn set(&mut self, key: Option<Shortcut>) {
        self.key = key;
        self.label = key
            .or(self.extra)
            .map_or_else(String::new, |key| key.to_string().replace('↩', "Enter"));
    }
}

#[derive(Default)]
pub(super) struct Shortcuts {
    rows: Vec<Binding>,
    load_error: bool,
    pub(super) menu_open: std::cell::Cell<bool>,
}

fn defaults() -> Vec<Binding> {
    let mut rows: Vec<_> = COMMANDS
        .iter()
        .map(|&(id, name, text, action)| {
            let default = Shortcut::parse(text);
            let default_extra = (action == Action::Source && cfg!(target_os = "macos"))
                .then(|| Shortcut::new(Key::F4));
            let mut row = Binding {
                id,
                name,
                action,
                default,
                key: None,
                extra: default_extra,
                default_extra,
                label: String::new(),
            };
            row.set(default);
            row
        })
        .collect();
    rows.sort_by_key(|r| r.default.is_none());
    rows
}

fn allowed(key: Shortcut, action: Action) -> Result<()> {
    let m = key.mods;
    match key.key {
        KeyCode::Named(
            Key::F1
            | Key::F2
            | Key::F3
            | Key::F4
            | Key::F5
            | Key::F6
            | Key::F7
            | Key::F8
            | Key::F9
            | Key::F10
            | Key::F11
            | Key::F12,
        ) => return Ok(()),
        KeyCode::Char(c) if c.is_ascii_graphic() && (m.cmd || m.ctrl || m.alt) => {
            let primary = if cfg!(target_os = "macos") {
                m.cmd
            } else {
                m.ctrl
            };
            if primary
                && ((!m.shift
                    && !m.alt
                    && matches!(c, 'a' | 'c' | 'v' | 'x' | 'y' | 'z' | 'q' | 'h' | 'm'))
                    || (matches!(c, 'v' | 'z')
                        && !(c == 'z' && m.alt && !m.shift && action == Action::Rollback))
                    || (m.alt && c == 'h'))
            {
                return Err(tr("此组合已保留给系统或文本编辑").into());
            }
        }
        KeyCode::Named(Key::Enter) if m.cmd || m.ctrl => {}
        KeyCode::Named(Key::Tab | Key::Left | Key::Right | Key::Down | Key::Up)
            if m.cmd || m.ctrl || m.alt => {}
        _ => return Err(tr("请使用 ⌘、Ctrl 或 Option 加字符，⌘ 或 Ctrl 加回车，或 F1–F12").into()),
    }
    Ok(())
}

fn validate(rows: &[Binding]) -> Result<()> {
    for (i, row) in rows.iter().enumerate() {
        for key in [row.key, row.extra].into_iter().flatten() {
            allowed(key, row.action)?;
            if row.key == row.extra {
                return Err(tr("重复的快捷键").into());
            }
            if let Some(other) = rows[..i].iter().find(|o| {
                (o.key == Some(key) || o.extra == Some(key)) && overlap(row.action, o.action)
            }) {
                return Err(translated!(
                    "快捷键冲突 · {} / {}",
                    "Shortcut conflict · {} / {}",
                    tr(other.name),
                    tr(row.name)
                ));
            }
        }
    }
    Ok(())
}

impl Shortcuts {
    pub(super) fn load(dir: &Path) -> Self {
        let path = dir.join("shortcuts.json");
        let mut rows = defaults();
        if path.exists() {
            let read = || -> Result<Vec<Binding>> {
                let mut overrides: BTreeMap<String, String> =
                    serde_json::from_str(&read_text(&path)?).map_err(|e| e.to_string())?;
                let mut values = rows.clone();
                // 只保存覆盖项。旧版搜索备用键迁到同一命令，用户明确指定的键优先于新增默认键。
                if let Some(alt) = overrides.remove("search-alt") {
                    if !overrides.contains_key("search") {
                        overrides.insert("search".into(), alt);
                    } else if !alt.is_empty() {
                        overrides.entry("search.alt".into()).or_insert(alt);
                    }
                }
                let mut custom = Vec::new();
                for row in &mut values {
                    for (id, slot) in [
                        (row.id.to_string(), &mut row.key),
                        (format!("{}.alt", row.id), &mut row.extra),
                    ] {
                        if let Some(text) = overrides.get(&id) {
                            *slot = if text.is_empty() {
                                None
                            } else {
                                Some(Shortcut::parse(text).ok_or_else(|| text.clone())?)
                            };
                            if let Some(k) = *slot {
                                custom.push((row.action, k));
                            }
                        }
                    }
                }
                for row in &mut values {
                    for (id, slot) in [
                        (row.id.to_string(), &mut row.key),
                        (format!("{}.alt", row.id), &mut row.extra),
                    ] {
                        if !overrides.contains_key(&id)
                            && slot.is_some_and(|k| {
                                custom
                                    .iter()
                                    .any(|&(a, c)| k == c && overlap(a, row.action))
                            })
                        {
                            *slot = None;
                        }
                    }
                    row.set(row.key);
                }
                validate(&values)?;
                Ok(values)
            };
            match read() {
                Ok(values) => rows = values,
                Err(_) => {
                    return Self {
                        rows,
                        load_error: true,
                        menu_open: Default::default(),
                    };
                }
            }
        }
        Self {
            rows,
            load_error: false,
            menu_open: Default::default(),
        }
    }

    fn save(
        &mut self,
        dir: &Path,
        change: Option<(usize, Option<Shortcut>)>,
        extra: bool,
        replace: bool,
    ) -> Result<()> {
        let mut rows = if change.is_some() {
            self.rows.clone()
        } else {
            defaults()
        };
        if let Some((i, key)) = change {
            if let Some(k) = key {
                allowed(k, rows[i].action)?;
                if replace {
                    let action = rows[i].action;
                    for (j, row) in rows.iter_mut().enumerate() {
                        if j != i && overlap(action, row.action) {
                            if row.extra == key {
                                row.extra = None;
                            }
                            row.set(if row.key == key { None } else { row.key });
                        }
                    }
                }
            }
            let row = &mut rows[i];
            if extra {
                row.extra = key;
                row.set(row.key);
            } else {
                row.set(key);
            }
        }
        validate(&rows)?;
        let mut data = BTreeMap::new();
        for row in &rows {
            for (id, key, default) in [
                (row.id.to_string(), row.key, row.default),
                (format!("{}.alt", row.id), row.extra, row.default_extra),
            ] {
                if key != default {
                    data.insert(id, key.and_then(Shortcut::to_text).unwrap_or_default());
                }
            }
        }
        let text = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
        atomic(&dir.join("shortcuts.json"), &text)
            .map_err(|e| format!("{} · {e}", tr("设置保存失败")))?;
        self.rows = rows;
        self.load_error = false;
        Ok(())
    }

    pub(super) fn key(&self, action: Action) -> Option<Shortcut> {
        self.rows
            .iter()
            .find(|r| r.action == action)
            .and_then(|r| r.key.or(r.extra))
    }

    pub(super) fn label(&self, action: Action) -> &str {
        self.rows
            .iter()
            .find(|r| r.action == action)
            .map_or("", |r| r.label.as_str())
    }

    pub(super) fn menu<'u, 'a>(
        &self,
        ui: &'u mut Ui<'a>,
        action: Action,
        name: &str,
    ) -> cpui::Element<'u, 'a, cpui::MenuItem> {
        self.menu_open.set(true);
        let item = ui.menu_item(tr(name));
        if let Some(key) = self.key(action) {
            item.shortcut(key)
        } else {
            item
        }
    }

    pub(super) fn hint(&self, action: Action, name: &str) -> String {
        let label = self.label(action);
        if label.is_empty() {
            tr(name).into()
        } else {
            format!("{}  {label}", tr(name))
        }
    }

    pub(super) fn take(&self, ui: &mut Ui<'_>, action: Action) -> bool {
        self.rows
            .iter()
            .find(|r| r.action == action)
            .is_some_and(|r| {
                [r.key, r.extra]
                    .into_iter()
                    .flatten()
                    .any(|key| ui.input().shortcuts.contains(&key) && Self::take_key(ui, key))
            })
    }

    fn take_key(ui: &mut Ui<'_>, key: Shortcut) -> bool {
        if key.key == KeyCode::Named(Key::Enter) {
            if !ui.input().text.is_empty() {
                return false;
            }
            ui.take_key(Key::Enter);
            return true;
        }
        // macOS 会同时把 Option 字符交给输入框（例如 ⌥R 产生 ®）。
        if key.mods.alt && !key.mods.cmd && !key.mods.ctrl && matches!(key.key, KeyCode::Char(_)) {
            ui.clear_focus();
            return true;
        }
        if let KeyCode::Named(named) = key.key {
            ui.take_key(named);
            return true;
        }
        ui.shortcut_pressed(key)
    }

    pub(super) fn pressed(&self, ui: &mut Ui<'_>, focus: Scope) -> Option<Action> {
        for i in 0..ui.input().shortcuts.len() {
            let key = ui.input().shortcuts[i];
            if !key.mods.cmd
                && !key.mods.ctrl
                && !key.mods.alt
                && matches!(key.key, KeyCode::Char(_))
            {
                continue;
            }
            let action = self
                .rows
                .iter()
                .find(|r| {
                    (r.key == Some(key) || r.extra == Some(key)) && available(r.action, focus)
                })
                .map(|r| r.action);
            if let Some(action) = action
                && Self::take_key(ui, key)
            {
                return Some(action);
            }
        }
        None
    }
}

#[derive(Default)]
pub(super) struct Editor {
    query: String,
    recording: Option<usize>,
    group: usize,
    extra: bool,
    conflict: Option<(usize, Shortcut)>,
    error: String,
    composing: bool,
}

impl Editor {
    pub(super) fn search(&mut self, query: &str) {
        self.query = query.to_owned();
    }

    pub(super) fn recording(&self) -> bool {
        self.recording.is_some()
    }

    fn apply(
        &mut self,
        keys: &mut Shortcuts,
        dir: &Path,
        change: Option<(usize, Option<Shortcut>)>,
    ) {
        self.conflict = None;
        match keys.save(dir, change, self.extra, false) {
            Ok(()) => {
                self.recording = None;
                self.error.clear();
            }
            Err(e) => {
                self.error = e;
                if let Some((i, Some(k))) = change
                    && allowed(k, keys.rows[i].action).is_ok()
                    && keys.rows.iter().enumerate().any(|(j, r)| {
                        i != j
                            && overlap(keys.rows[i].action, r.action)
                            && (r.key == Some(k) || r.extra == Some(k))
                    })
                {
                    self.conflict = Some((i, k));
                }
            }
        }
    }

    pub(super) fn capture(&mut self, ui: &mut Ui<'_>, keys: &mut Shortcuts, dir: &Path) {
        let composing = !ui.input().preedit.is_empty();
        let typing = composing || self.composing;
        self.composing = composing;
        let Some(i) = self.recording else { return };
        if typing {
            return;
        }
        if ui.take_key(Key::Escape) {
            self.recording = None;
            self.conflict = None;
            self.error.clear();
        } else if let Some(key) = ui.input().shortcuts.first().copied() {
            if let KeyCode::Named(named) = key.key {
                ui.take_key(named);
            }
            self.apply(keys, dir, Some((i, Some(key))));
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, keys: &mut Shortcuts, dir: &Path) {
        let t = ui.theme();
        let height = (ui.window_size().1 - 162.).max(80.);
        let mut changed = false;
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            let filter = ui
                .text_input(&mut self.query)
                .placeholder(tr("搜索操作或快捷键"))
                .aria_label(tr("搜索操作或快捷键"))
                .w_fill()
                .response();
            changed = filter.changed();
            if filter.focused() || changed {
                self.recording = None;
                self.conflict = None;
                self.error.clear();
            }
            let b = ui
                .button(tr(GROUPS[self.group]))
                .icon_end(I::ChevronDown)
                .small()
                .response();
            ui.dropdown_menu(&b).children(|ui| {
                for (i, name) in GROUPS.iter().enumerate() {
                    if ui.menu_item(tr(name)).checked(self.group == i).clicked() {
                        self.group = i;
                        changed = true;
                        self.recording = None;
                        self.conflict = None;
                        self.error.clear();
                    }
                }
            });
        });
        let query = self.query.trim().to_ascii_lowercase();
        let query_key = Shortcut::parse(
            &query
                .replace(' ', "")
                .replace('+', "-")
                .replace("command-", "cmd-")
                .replace("option-", "alt-")
                .replace("control-", "ctrl-"),
        );
        let rows: Vec<_> = keys
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                let in_group = match self.group {
                    0 => true,
                    1 => matches!(
                        row.action,
                        Action::New
                            | Action::Search
                            | Action::Send
                            | Action::FocusUrl
                            | Action::SwitchEnv
                            | Action::RecentProjects
                            | Action::ShowCommit
                            | Action::Commands
                            | Action::Settings
                    ),
                    8 => row.key != row.default || row.extra != row.default_extra,
                    9 => row.key.is_none() && row.extra.is_none(),
                    g => group(row) == g,
                };
                in_group
                    && (matches_name(row.name, &query)
                        || row.label.to_ascii_lowercase().contains(&query)
                        || row
                            .extra
                            .is_some_and(|k| k.to_string().to_ascii_lowercase().contains(&query))
                        || (query_key.is_some()
                            && (query_key == row.key || query_key == row.extra)))
            })
            .collect();
        let mut change = None;
        if rows.is_empty() {
            ui.column().w_fill().h(height).center().children(|ui| {
                ui.text(tr("没有匹配的命令")).muted();
            });
        } else {
            let list = ui
                .list(rows.len())
                .row_height(46)
                .h(height.min(rows.len() as f32 * 46.))
                .rounded_md();
            let list = list.show(|ui, n| {
                let (i, row) = rows[n];
                let recording = self.recording == Some(i);
                let name = tr(row.name);
                let label = if recording && !self.extra {
                    tr("按下快捷键…")
                } else if row.key.is_none() {
                    tr("未设置")
                } else {
                    &row.label
                };
                ui.key(row.id, |ui| {
                    ui.row()
                        .h(46)
                        .w_fill()
                        .items_center()
                        .px(12)
                        .gap(4)
                        .bg(if recording {
                            selected(t)
                        } else {
                            super::preferences::card_color(t)
                        })
                        .hover(|s| s.bg(t.muted))
                        .children(|ui| {
                            ui.column().w_fill().children(|ui| {
                                ui.text(name).w_fill().truncate().tooltip(name);
                                ui.text(range(row.action))
                                    .text_sm()
                                    .muted()
                                    .truncate()
                                    .w_fill();
                            });
                            let key = ui.button(label).small().w(91).aria_label(translated!(
                                "设置快捷键 · {name}",
                                "Set shortcut · {name}"
                            ));
                            let key = if recording && !self.extra {
                                key.primary()
                            } else if row.key.is_some() {
                                key.outline()
                            } else {
                                key.ghost()
                            };
                            if key.clicked() {
                                self.recording = (!recording || self.extra).then_some(i);
                                self.extra = false;
                                self.conflict = None;
                                self.error.clear();
                                ui.clear_focus();
                            }
                            let alt = if recording && self.extra {
                                "…".into()
                            } else {
                                row.extra.map_or_else(|| "+".into(), |k| k.to_string())
                            };
                            let label =
                                translated!("备用快捷键 · {name}", "Alternate shortcut · {name}");
                            if ui
                                .button(alt)
                                .w(if row.extra.is_some() { 74 } else { 24 })
                                .small()
                                .ghost()
                                .aria_label(&label)
                                .tooltip(&label)
                                .clicked()
                            {
                                self.recording = (!recording || !self.extra).then_some(i);
                                self.extra = true;
                                self.conflict = None;
                                self.error.clear();
                                ui.clear_focus();
                            }
                            let clear =
                                translated!("清除快捷键 · {name}", "Clear shortcut · {name}");
                            if ui
                                .button(&clear)
                                .icon(I::Close)
                                .icon_only()
                                .ghost()
                                .small()
                                .tooltip(&clear)
                                .disabled(row.key.is_none() && row.extra.is_none())
                                .clicked()
                            {
                                self.extra = row.extra.is_some()
                                    && (row.key.is_none() || recording && self.extra);
                                change = Some((i, None));
                            }
                            let reset =
                                translated!("恢复快捷键 · {name}", "Reset shortcut · {name}");
                            if ui
                                .button(&reset)
                                .icon(I::RotateCcw)
                                .icon_only()
                                .ghost()
                                .small()
                                .tooltip(&reset)
                                .disabled(row.key == row.default && row.extra == row.default_extra)
                                .clicked()
                            {
                                self.extra = row.extra != row.default_extra
                                    && (row.key == row.default || recording && self.extra);
                                change = Some((
                                    i,
                                    if self.extra {
                                        row.default_extra
                                    } else {
                                        row.default
                                    },
                                ));
                            }
                        });
                });
            });
            if changed {
                ui.scroll_to_row(&list, 0);
            }
        }
        if let Some(edit) = change {
            self.apply(keys, dir, Some(edit));
        }
        let (hint, color) = if !self.error.is_empty() {
            (self.error.as_str(), t.danger)
        } else if keys.load_error {
            (tr("快捷键配置异常，已使用默认值"), t.warning)
        } else if self.recording.is_some() {
            (tr("按下组合键即可保存，Esc 取消录制"), blue(t))
        } else {
            (tr("点击按键修改，所有项目共用"), t.muted_foreground)
        };
        let mut replace = false;
        ui.row().w_fill().items_center().children(|ui| {
            ui.text(hint)
                .text_sm()
                .text_color(color)
                .w_fill()
                .truncate()
                .tooltip(hint);
            if self.conflict.is_some() {
                replace = ui.button(tr("替换绑定")).small().clicked();
            }
        });
        if replace && let Some((i, k)) = self.conflict.take() {
            match keys.save(dir, Some((i, Some(k))), self.extra, true) {
                Ok(()) => {
                    self.error.clear();
                    self.recording = None;
                }
                Err(e) => self.error = e,
            }
        }
    }

    pub(super) fn reset(&mut self, keys: &mut Shortcuts, dir: &Path) {
        self.apply(keys, dir, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_defaults_and_migrate_overrides() {
        validate(&defaults()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("shortcuts.json");
        let before = r#"{"search":"mod-j","search-alt":"mod-u","favorite":"mod-n","git-push":"mod-t","recent-projects":""}"#;
        std::fs::write(&file, before).unwrap();
        let keys = Shortcuts::load(dir.path());
        assert!(!keys.load_error);
        assert_eq!(keys.key(Action::New), None);
        assert_eq!(keys.key(Action::Star), Some(Shortcut::command('n')));
        assert_eq!(keys.key(Action::Push), Some(Shortcut::command('t')));
        assert_eq!(keys.key(Action::Pull), None);
        assert_eq!(keys.key(Action::RecentProjects), None);
        assert_eq!(keys.key(Action::Search), Some(Shortcut::command('j')));
        assert_eq!(
            keys.rows
                .iter()
                .find(|r| r.action == Action::Search)
                .unwrap()
                .extra,
            Some(Shortcut::command('u'))
        );
        assert_eq!(read_text(&file).unwrap(), before);
    }

    #[test]
    fn shortcut_replace_changes_only_overlapping_bindings() {
        let dir = tempfile::tempdir().unwrap();
        let mut keys = Shortcuts::load(dir.path());
        let i = keys
            .rows
            .iter()
            .position(|r| r.action == Action::New)
            .unwrap();
        let s = Some((i, Some(Shortcut::command('s'))));
        assert!(keys.save(dir.path(), s, true, false).is_err());
        keys.save(dir.path(), s, true, true).unwrap();
        let keys = Shortcuts::load(dir.path());
        assert_eq!(keys.key(Action::Form(Popup::Save)), None);
        assert_eq!(keys.rows[i].extra, Some(Shortcut::command('s')));
        assert_eq!(keys.key(Action::New), Some(Shortcut::command('n')));
        assert!(!overlap(Action::Send, Action::Commit));
        assert!(overlap(Action::Source, Action::Diff));
        assert!(overlap(Action::Send, Action::Search));
    }
}
