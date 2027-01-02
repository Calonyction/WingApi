use super::*;
use commands::Action as Cmd;
use extensions::CaptureView;
use shortcuts::Scope;

#[cfg(target_os = "macos")]
use app_menu::open_terminal;

#[cfg(windows)]
fn open_terminal(dir: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    // 新控制台由系统默认终端承载，目录不参与命令行解析。
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let shell = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
    // 项目根目录经过 canonicalize，普通盘符路径去掉 cmd 不识别的扩展前缀。
    let dir = dir.to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .unwrap_or(dir);
    std::process::Command::new(shell)
        .current_dir(dir)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .is_ok()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn open_terminal(dir: &Path) -> bool {
    use std::process::Command;
    let mut option = std::ffi::OsString::from("--dir=");
    option.push(dir);
    let mut launcher = Command::new("xdg-terminal-exec");
    launcher.arg(option);
    let preferred = std::env::var_os("TERMINAL")
        .filter(|s| !s.is_empty())
        .map(Command::new);
    let choices = [
        Some(launcher),
        preferred,
        Some(Command::new("x-terminal-emulator")),
    ];
    for mut cmd in choices.into_iter().flatten() {
        match cmd.current_dir(dir).spawn() {
            Ok(mut child) => {
                // 启动器可能一直运行到终端关闭，等待退出时不阻塞窗口。
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return true;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return false,
        }
    }
    false
}

impl State {
    // 旧会话可能只记录了固定状态。正常顺序下只检查最左侧的固定标签。
    pub(super) fn restore_pins(&mut self, pages: &mut [Page], active: usize) -> usize {
        let leading = pages
            .iter()
            .take_while(|p| self.pins.contains(&p.item.id))
            .count();
        if leading == self.pins.len() {
            return active;
        }
        let pinned = |p: &Page| self.pins.contains(&p.item.id);
        let selected = pages[active].item.id.clone();
        pages.sort_by_key(|p| !pinned(p));
        self.pins = pages
            .iter()
            .take_while(|p| pinned(p))
            .map(|p| p.item.id.clone())
            .collect();
        pages.iter().position(|p| p.item.id == selected).unwrap()
    }
}

pub(super) enum TabChange {
    Pin(usize),
    Move(usize, usize),
}

impl TabChange {
    pub(super) fn apply<T>(
        self,
        tabs: &mut [T],
        pins: &mut BTreeSet<String>,
        key: impl Fn(&T) -> &str,
    ) -> (usize, usize) {
        let (from, to) = match self {
            Self::Pin(i) => {
                let end = pins.len();
                toggle(pins, key(&tabs[i]));
                (i, if i < end { end - 1 } else { end })
            }
            Self::Move(from, to) => (from, to),
        };
        if from < to {
            tabs[from..=to].rotate_left(1);
        } else if from > to {
            tabs[to..=from].rotate_right(1);
        }
        (from, to)
    }
}

pub(super) struct TabPosition {
    width: f32,
    dx: f32,
    enter: f32,
    pub pinned: bool,
}

pub(super) struct TabBar {
    pub available: f32,
    pub compact: bool,
    pub active: usize,
}

// 窗口按钮位于右侧时预留其实际宽度，窄面板将工具栏移到按钮下方。
pub(super) fn title_right(ui: &mut Ui<'_>, min_width: f32) -> f32 {
    let inset = ui.title_bar_insets();
    if inset.right > 0. && ui.available_width() - inset.right < min_width {
        ui.row().w_fill().h(inset.height).drag_window().children(|_| {});
        0.
    } else {
        inset.right
    }
}

impl TabBar {
    pub(super) fn show<T>(
        self,
        ui: &mut Ui<'_>,
        tabs: &[T],
        pinned: usize,
        key: impl Fn(&T) -> &str,
        mut draw: impl FnMut(&mut Ui<'_>, usize, &cpui::Response, TabPosition) -> bool,
    ) -> Option<TabChange> {
        let width = if self.compact {
            104.
        } else if english() {
            150.
        } else {
            128.
        };
        let count = ((self.available / (width + 4.)).floor() as usize).max(1);
        // 固定区始终靠左，空间不足时为当前标签留出一格。
        let left = pinned.min(count - usize::from(self.active >= pinned));
        let tail = count - left;
        // 只在当前标签超出可见范围时滚动，拖动后保持落点不变。
        let mut visible = |fixed, base: usize, end: usize, size: usize| {
            let len = size.min(end - base);
            let start = ui.local_mut(
                ("tab-start", fixed),
                || base,
                |start| {
                    *start = (*start).clamp(base, end - len);
                    if (base..end).contains(&self.active) && len > 0 {
                        *start = (*start).clamp((self.active + 1).saturating_sub(len), self.active);
                    }
                    *start
                },
            );
            start..start + len
        };
        let mut groups = [
            (true, visible(true, 0, pinned, left)),
            (false, visible(false, pinned, tabs.len(), tail)),
        ];
        // 固定时跨组滑动，组内拖动和落位交给 CPUI，避免叠加两次位移。
        let mut theme = ui.theme();
        let progress = if theme.motion_enabled(cpui::MotionEffect::Reorder) {
            ui.animate_with("pin-count", pinned as f32, motion(SLIDE_MS))
        } else {
            pinned as f32
        };
        let count_shift = change_motion(ui, "tab-count", tabs.len(), cpui::MotionEffect::Reorder);
        let pinning = (progress - pinned as f32).abs().min(1.);
        let remaining = pinning.max(count_shift.abs());
        if remaining > 0. {
            theme.motion_effects.reorder = false;
        }
        let mut change = None;
        // 只准备可见标签的索引和偏移，松手后才移动实际页面。
        let mut slots = ui.local_mut("tab-slots", Vec::<(usize, f32)>::new, std::mem::take);
        // 切换固定状态时，跨区移动的标签显示在上层。
        if progress < pinned as f32 {
            groups.reverse();
        }
        ui.with_theme(theme, |ui| {
            ui.stack().children(|ui| {
                for (fixed, range) in groups {
                    if range.is_empty() {
                        continue;
                    }
                    let base = range.start;
                    let inset = if fixed {
                        0.
                    } else {
                        left as f32 * (width + 4.)
                    };
                    slots.clear();
                    for i in range {
                        let x = inset + (i - base) as f32 * (width + 4.);
                        let dx = ui.local_mut(
                            ("tab-x", key(&tabs[i])),
                            || x,
                            |prev| {
                                if remaining == 0. {
                                    *prev = x;
                                    return 0.;
                                }
                                let distance = *prev - x;
                                // 批量关闭时最多移动一个标签宽度，避免整排从屏幕外滑入。
                                if pinning > 0. {
                                    distance * remaining
                                } else {
                                    distance.clamp(-width - 4., width + 4.) * remaining
                                }
                            },
                        );
                        slots.push((i, dx));
                    }
                    let moved = ui.key(("tabs", fixed), |ui| {
                        ui.row().pl(inset).children(|ui| {
                            ui.reorderable(&mut slots, |(i, _)| key(&tabs[*i]))
                                .row()
                                .gap(4)
                                .show(|ui, &mut (i, dx), r| {
                                    let pos = TabPosition {
                                        width,
                                        dx,
                                        enter: if i == self.active {
                                            count_shift.max(0.)
                                        } else {
                                            0.
                                        },
                                        pinned: fixed,
                                    };
                                    if draw(ui, i, r, pos) {
                                        change = Some(TabChange::Pin(i));
                                    }
                                })
                        })
                    });
                    if let Some((from, to)) = moved {
                        change = Some(TabChange::Move(base + from, base + to));
                    }
                }
            })
        });
        ui.local_mut("tab-slots", Vec::<(usize, f32)>::new, |v| *v = slots);
        change
    }
}

pub(super) struct Tab<'a> {
    pub label: &'a str,
    pub icon: Option<I>,
    pub active: bool,
    pub dirty: bool,
    pub close: Option<&'a str>,
}

impl Tab<'_> {
    pub(super) fn show(self, ui: &mut Ui<'_>, r: &cpui::Response, position: TabPosition) -> bool {
        let t = ui.theme();
        let TabPosition {
            width, dx, enter, ..
        } = position;
        let active = u8::from(self.active) as f32;
        let active = if t.motion_enabled(cpui::MotionEffect::Feedback) {
            ui.animate("selected", active)
        } else {
            active
        };
        let base = if r.hovered() { t.muted } else { t.surface };
        ui.row()
            .w(width)
            .h(TAB)
            .px(6)
            .gap(5)
            .rounded(7)
            .items_center()
            .offset(dx, (4. * enter).round())
            .opacity(1. - 0.65 * enter)
            .bg(base.mix(selected(t), active))
            .children(|ui| {
                if let Some(icon) = self.icon {
                    ui.icon(icon)
                        .size(13)
                        .text_color(dim(t).mix(blue(t), active));
                } else {
                    ui.icon(I::Pin).size(13).text_color(blue(t));
                }
                ui.text(self.label).w_fill().truncate();
                if self.dirty {
                    ui.text("•").text_color(blue(t));
                }
                self.icon.is_some() && self.close.is_some_and(|hint| tool(ui, I::Close, hint))
            })
    }
}

fn tree_arrow(ui: &mut Ui<'_>, closed: bool, remaining: f32) -> bool {
    let mut t = ui.theme();
    t.foreground = dim(t);
    t.font_size_sm -= 2.;
    let icon = if closed {
        I::ChevronRight
    } else {
        I::ChevronDown
    };
    let label = tr("展开或折叠");
    ui.stack().children(|ui| {
        if remaining == 0. {
            return ui.with_theme(t, |ui| tool(ui, icon, label));
        }
        // CPUI 按钮保留原来的点击区域、焦点和提示，只在旋转期间绘制两段折线。
        let clicked = ui
            .button(label)
            .small()
            .ghost()
            .icon(icon)
            .icon_size(0)
            .icon_only()
            .tooltip(label)
            .clicked();
        let size = t.control_height_sm;
        ui.canvas(size, size).pointer_events_none().paint(|p| {
            let turn = if closed { remaining } else { 1. - remaining };
            let (sin, cos) = (turn * std::f32::consts::FRAC_PI_2).sin_cos();
            let center = size * 0.5;
            let point = |x: f32, y: f32| (center + x * cos - y * sin, center + x * sin + y * cos);
            let tip = point(1.5, 0.);
            for y in [-3., 3.] {
                p.line(point(-1.5, y), tip, 1.4, t.foreground);
            }
        });
        clicked
    })
}

pub(super) fn method_label(ui: &mut Ui<'_>, method: &str) {
    let t = ui.theme();
    ui.text(method)
        .mono()
        .font_semibold()
        .text_size(11)
        .text_color(method_color(t, method));
}

pub(super) fn toggle(set: &mut BTreeSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.into());
    }
}
impl Desk {
    // 独立面板只接收自身支持的命令，避免误操作被遮住的请求。
    pub(super) fn panel_command(&mut self, ui: &mut Ui<'_>, cmd: Cmd, enabled: bool) -> bool {
        #[cfg(target_os = "macos")]
        {
            let scope = if enabled { app_menu::Scope::Only(cmd) } else { app_menu::Scope::Disabled };
            if self.menu_action(ui, scope) == Some(cmd) {
                return true;
            }
        }
        enabled && self.shortcuts.take(ui, cmd)
    }

    pub(super) fn render(&mut self, ui: &mut Ui<'_>) {
        self.preferences.activate_editor();
        self.poll_save(false);
        let mut completed = false;
        for p in &mut self.pages {
            if let Some((record, mut report)) = p.poll() {
                completed = true;
                if !self.vault.unavailable && !self.vault.loading {
                    match report.commit(&mut self.ctx.local, &self.ws.manifest) {
                        Ok(true) => {
                            self.vault.save(&self.ctx.local);
                            report.lines.push(tr("已更新本机变量").into())
                        }
                        Ok(false) => {}
                        Err(e) => report.lines.push(e),
                    }
                }
                p.visual = report.visual.unwrap_or_default();
                if let Some(console) = &mut p.console {
                    console.append(report.lines);
                } else {
                    p.console = editor::Console::new(report.lines);
                }
                self.state.history.insert(0, record);
                self.state.history.truncate(50);
                self.saved_dirty = true
            }
        }
        if completed { self.trim_responses(); }
        self.vault.poll(&mut self.ctx, &mut self.message, ui);
        self.sync_certificates(ui);
        let composing = !ui.input().preedit.is_empty();
        let typing = composing || self.composing;
        self.composing = composing;
        let accepted = self.settings_panel.is_none() && self.completion.keys(ui, typing);
        let before = self.preferences;
        if self.settings_panel.is_none()
            && (self.protocols.is_some() || self.documentation.open || self.shared.is_some() || self.variables.is_some())
        {
            let enabled = self.tool.is_none() && !typing && !ui.is_dialog_open("desk");
            if self.panel_command(ui, Cmd::Settings, enabled) {
                self.open_settings(ui);
            }
            if self.variables.is_some() {
                self.variables_view(ui);
            } else if self.documentation.open {
                self.documentation.render(ui, &self.ws);
            } else if let Some(mut panel) = self.protocols.take() {
                if panel.render(ui, self) {
                    self.protocols = Some(panel);
                }
            } else {
                self.shared_view(ui);
            }
            if ui.is_dialog_open("desk") {
                self.dialogs(ui);
            }
            self.apply_preferences(ui, before);
            return;
        }
        let _ = ui.animate_with("environments", 0., motion(SIDEBAR_MS));
        let input = ui.input();
        let edit = accepted
            || input.released
            || !input.text.is_empty()
            || !input.keys.is_empty()
            || !input.shortcuts.is_empty();
        let now = input.time.unwrap_or_else(std::time::Instant::now);
        self.poll_import();
        self.git.poll(
            ui,
            Some(&self.ws),
            self.importing.is_some() || self.saving.is_some(),
        );
        if self.git.changes_pending {
            self.git.changes_pending = false;
            self.watcher = None;
            self.scan_pending = true;
        }
        if let Some(path) = self.git.clone_path.take() {
            if path.join("wingapi.yaml").is_file() {
                let r = self.switch(&path, None);
                self.report(r)
            } else {
                self.message = translated!(
                    "已克隆到 {}，请打开含 wingapi.yaml 的子目录",
                    "Cloned to {}. Open the subfolder containing wingapi.yaml.",
                    path.display()
                )
            }
        }
        if !self.git.toast.is_empty() {
            self.message = std::mem::take(&mut self.git.toast)
        }
        self.check_changes(ui);
        self.files(ui);
        if self.settings_panel.is_some() {
            ui.key("preferences", |ui| self.show_settings(ui, typing));
            self.apply_preferences(ui, before);
            self.finish_frame(ui, now, false);
            return;
        }
        if self.library.open {
            let save = self.panel_command(ui, Cmd::Form(Popup::Save), !typing);
            let writable = self.writable();
            self.library.auto_save = self.preferences.auto_save;
            ui.key("docs-studio", |ui| {
                if self.library.render(ui, &self.ws, save, writable, &mut self.documentation) {
                    self.git.changed();
                }
            });
            self.finish_frame(ui, now, false);
            return;
        }
        let busy = self.shortcuts.menu_open.replace(false)
            || typing
            || accepted
            || ui.is_dialog_open("close-failed")
            || ui.is_dialog_open("commands")
            || self.git.modal()
            || self.preparing.is_some()
            || self.missing.is_some()
            || self.tool.is_some()
            || ui.is_dialog_open("desk")
            || (self.mock.is_some() && ui.is_dialog_open("mock"))
            || ui.is_dialog_open("quit");
        if !typing
            && self.preparing.as_ref().is_some_and(|run| run.direct)
            && self.shortcuts.take(ui, Cmd::Send)
        {
            self.preparing = None;
        }
        #[cfg(target_os = "macos")]
        let menu = self.menu_action(ui, if busy {
            app_menu::Scope::Disabled
        } else {
            app_menu::Scope::Workspace
        });
        #[cfg(not(target_os = "macos"))]
        let menu = None;
        if !busy {
            if self.git.full && !matches!(self.git.focus, Scope::Log | Scope::Filter) {
                self.git.focus = Scope::Log;
            }
            if matches!(self.git.focus, Scope::Changes | Scope::Message)
                && (!self.side || !self.git.open)
            {
                self.git.focus = if self.git.active {
                    Scope::Diff
                } else {
                    Scope::Request
                };
            }
            if self.git.focus == Scope::Diff && !self.git.active && !self.git.has_pending_diff() {
                self.git.focus = if self.git.open {
                    Scope::Changes
                } else {
                    Scope::Request
                };
            }
            if let Some(action) = menu.or_else(|| self.shortcuts.pressed(ui, self.git.focus)) {
                if !(matches!(action, Cmd::Form(Popup::Save)) && self.git.active) {
                    self.run_command(ui, action);
                }
            } else if ui.key_pressed(Key::Escape) {
                if self.git.filter.is_some() {
                    self.git.close_filter();
                } else if !self.git.escape() {
                    if self.git.focus == Scope::Response {
                        self.page().find.clear();
                    } else {
                        self.query.clear();
                    }
                }
                ui.clear_focus();
            } else if let Some(path) = self.git.navigate(ui) {
                self.open_source(ui, &path);
            }
        }
        let shown = ui.animate_with(
            "collections",
            if self.side { 1. } else { 0. },
            motion(SIDEBAR_MS),
        );
        let reveal = ui.animate_with(
            "git-sidebar",
            if self.git.open { 1. } else { 0. },
            motion(SIDEBAR_MS),
        );
        let t = ui.theme();
        ui.column().fill().bg(t.background).children(|ui| {
            if !self.git.full {
                ui.row().fill().px(MARGIN).pt(MARGIN).children(|ui| {
                    if shown <= 0. {
                        self.workspace(ui, busy);
                        return;
                    }
                    let max =
                        ui.window_size().0 - 2. * MARGIN - preferences::SIDEBAR_DIVIDER - 420.;
                    let width = self.preferences.sidebar_width.clamp(240., max.max(240.));
                    let mut visible = width * shown;
                    let offset = visible - width;
                    ui.resizable(&mut visible)
                        .min(240. * shown)
                        .max(max)
                        .first(|ui| {
                            let slide = if self.git.open { reveal - 1. } else { -reveal };
                            let panel = ui.column().h_fill();
                            let panel = if shown < 1. {
                                panel.w(width)
                            } else {
                                panel.w_fill()
                            };
                            let (_, side_area) = panel
                                .bg(t.surface)
                                .rounded(RADIUS)
                                .overflow_hidden()
                                .translate(offset + slide * width, 0.)
                                .children_with_response(|ui| {
                                    if self.git.open {
                                        self.git.sidebar(ui, &self.shortcuts)
                                    } else {
                                        self.sidebar(ui, busy)
                                    }
                                });
                            if shortcuts::clicked_in(ui, &side_area) && !busy {
                                self.git.focus = if self.git.open {
                                    Scope::Changes
                                } else {
                                    Scope::Sidebar
                                };
                            }
                        })
                        .second(|ui| self.workspace(ui, busy));
                    if shown == 1. && visible != width {
                        self.preferences.sidebar_width = visible;
                    }
                });
            }
            self.git.bottom(ui, &self.shortcuts, busy);
            let status_height = 26.;
            ui.set_toast_insets(cpui::Edges {
                bottom: status_height,
                ..Default::default()
            });
            ui.row()
                .w_fill()
                .h(status_height)
                .items_center()
                .gap(7)
                .px(12)
                .children(|ui| {
                    ui.icon(I::Folder).size(13).text_color(dim(t));
                    let note = if !self.external_error.is_empty() {
                        self.external_error.clone()
                    } else if let Some(task) = &self.importing {
                        translated!(
                            "正在后台导入 {} 条请求，可继续编辑草稿",
                            "Importing {} requests. You can keep editing drafts.",
                            task.count
                        )
                    } else if self.saving.is_some() {
                        tr("正在保存接口").into()
                    } else if self.message.is_empty() {
                        self.ws.root.display().to_string()
                    } else {
                        self.message.clone()
                    };
                    ui.text(notice(&note)).text_sm().muted().truncate().w_fill();
                    if !self.external_error.is_empty()
                        && ui.button(tr("重新加载")).small().ghost().clicked()
                    {
                        self.scan_pending = true
                    }
                    if let Some(branch) = self.ws.branch() {
                        self.git.status_branch(ui, branch, &self.shortcuts);
                    }
                    if ui.button(tr("接口文档")).small().ghost().icon(if self.documentation.active() { I::Globe } else { I::FileText }).clicked() {
                        self.library.open = true;
                        self.library.refresh = true;
                    }
                    let label = if self.extensions.active() {
                        "扩展 · 已启用"
                    } else {
                        "扩展"
                    };
                    if ui.button(tr(label)).small().ghost().clicked() {
                        self.extensions.enter(self.preferences.extensions);
                    }
                    if self.preferences.extensions.capture && self.extensions.capture_status(ui) {
                        self.git.leave_diff();
                        self.git.full = false;
                        self.extensions.show_capture();
                    }
                    if self.mock_status(ui) {
                        self.open_mock_project(ui);
                    }
                    if ui.button(tr("AI 接入")).small().ghost().clicked() {
                        self.popup(ui, Popup::Ai)
                    }
                    if ui
                        .button(tr("Git 变更"))
                        .icon(I::GitBranch)
                        .small()
                        .ghost()
                        .tooltip(self.shortcuts.hint(Cmd::Git, "Git 变更"))
                        .clicked()
                    {
                        self.side = true;
                        self.git.toggle()
                    }
                    if tool(ui, I::History, &self.shortcuts.hint(Cmd::Log, "Git 日志")) {
                        self.git.toggle_log()
                    }
                    if tool(ui, I::Terminal, tr("在终端中打开"))
                        && (!self.ws.root.is_dir() || !open_terminal(&self.ws.root))
                    {
                        ui.toast(tr("无法在终端中打开项目目录")).danger();
                    }
                    if cfg!(debug_assertions) && ui.button(tr("M0 验证")).small().ghost().clicked()
                    {
                        self.lab = self.importing.is_none()
                    }
                });
        });
        self.capture_action(ui);
        self.command_palette(ui, typing);
        self.dialogs(ui);
        self.mock_dialog(ui);
        self.tool_dialog(ui);
        self.review_steps(ui);
        self.missing_dialog(ui);
        self.ssl_curl_dialog(ui);
        self.git.dialog(ui);
        self.apply_preferences(ui, before);
        if let Some((ids, prompt)) = &self.close_failed {
            if !ui.is_dialog_open("close-failed") && !ui.dialog_dismissed("close-failed") {
                ui.open_dialog("close-failed");
            }
            if ui
                .alert_dialog("close-failed", prompt)
                .confirm(tr("不保存并关闭"))
                .danger()
                .confirmed()
            {
                let indices: Vec<_> = self
                    .pages
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| ids.contains(&p.item.id).then_some(i))
                    .collect();
                self.close_pages(&indices);
            }
            if !ui.is_dialog_open("close-failed") {
                self.close_failed = None
            }
        }
        self.finish_frame(ui, now, edit);
    }
    fn finish_frame(&mut self, ui: &mut Ui<'_>, now: std::time::Instant, edit: bool) {
        self.autosave(ui, now, edit);
        if edit && self.current().dirty {
            self.checkpoint = Some(now + std::time::Duration::from_millis(750))
        }
        if let Some(deadline) = self.checkpoint {
            if deadline <= now {
                // 写入结束后会更新会话，避免对同一正文重复脱敏和写盘。
                if self.saving.is_none() {
                    self.saved_dirty = true
                }
            } else {
                ui.request_repaint_after(deadline - now)
            }
        }
        if self.saved_dirty {
            self.persist()
        }
    }
    fn workspace(&mut self, ui: &mut Ui<'_>, busy: bool) {
        let t = ui.theme();
        ui.key("workspace", |ui| {
            let mut response_pressed = false;
            let (_, area) = ui
                .column()
                .fill()
                .bg(t.surface)
                .rounded(RADIUS)
                .overflow_hidden()
                .children_with_response(|ui| {
                    let width = ui.available_width();
                    let visible = (ui.window_size().0 - width - 2. * MARGIN).max(0.);
                    if self.git.active {
                        self.git.compare(ui, visible, &self.shortcuts);
                        return;
                    }
                    if self.extensions.capture_view == CaptureView::Tab { self.testing = None; }
                    self.tabs(ui, width, visible);
                    if let Some(panel) = &mut self.testing {
                        ui.key("testing", |ui| panel.render(ui, &self.ws, &self.ctx, &self.vault, self.local_mock));
                        return;
                    }
                    if self.extensions.capture_view == CaptureView::Tab {
                        ui.key("capture", |ui| self.extensions.capture_page(ui));
                        return;
                    }
                    let key = self.current().item.id.clone();
                    ui.key(&key, |ui| {
                        self.address(ui, width);
                        if self.current().panel == docs::TAB {
                            self.request(ui);
                            return;
                        }
                        let vertical = self.preferences.vertical || width < MIN_SIDE_BY_SIDE;
                        let mut split = self.preferences.split[vertical as usize];
                        let area = ui.resizable(&mut split);
                        let area = if vertical {
                            area.vertical().min(152).min_rest(140)
                        } else {
                            area.min(330).min_rest(338)
                        };
                        area.first(|ui| self.request(ui)).second(|ui| {
                            response_pressed = self.response(ui, vertical);
                        });
                        self.preferences.split[vertical as usize] = split;
                    });
                    if self.extensions.capture_view == CaptureView::Split {
                        line(ui);
                        ui.key("capture-split", |ui| self.extensions.capture_split(ui));
                    }
                });
            if !busy && shortcuts::clicked_in(ui, &area) {
                self.git.focus = if self.git.active {
                    Scope::Diff
                } else if response_pressed {
                    Scope::Response
                } else {
                    Scope::Request
                };
            }
        });
    }
    fn sidebar(&mut self, ui: &mut Ui<'_>, busy: bool) {
        // 目录展开或退出筛选后，虚拟列表需要先按新行数完成一次布局。
        let reveal = std::mem::take(&mut self.reveal);
        let t = ui.theme();
        let inset = ui.title_bar_insets().left;
        ui.row()
            .w_fill()
            .h(BAR)
            .pl(inset.max(12.))
            .pr(9)
            .gap(4)
            .items_center()
            .drag_window()
            .children(|ui| {
                let btn = ui
                    .button(if self.ws.manifest.name == "本地工作区" {
                        tr("本地工作区")
                    } else {
                        &self.ws.manifest.name
                    })
                    .small()
                    .ghost()
                    .icon_end(I::ChevronDown)
                    .response();
                ui.dropdown_menu(&btn).children(|ui| self.project_menu(ui));
                ui.spacer();
                if tool(
                    ui,
                    I::Keyboard,
                    &self.shortcuts.hint(Cmd::Commands, "命令面板"),
                ) {
                    self.open_commands(ui)
                }
            });
        ui.column().fill().px(9).pb(8).gap(6).children(|ui| {
            let mut enter = false;
            ui.row()
                .w_fill()
                .h(30)
                .px(9)
                .gap(5)
                .items_center()
                .bg(t.muted)
                .rounded(7)
                .children(|ui| {
                    ui.icon(I::Search).size(14).text_color(dim(t));
                    let s = ui
                        .text_input(&mut self.query)
                        .small()
                        .w_fill()
                        .unframed()
                        .aria_label(tr("搜索接口"))
                        .placeholder(tr("搜索接口、路径、标签"))
                        .response();
                    if std::mem::take(&mut self.focus) {
                        ui.focus(&s)
                    }
                    if s.changed() {
                        self.selection = 0;
                        if self.view == 3 {
                            self.view = 0
                        }
                    }
                    if s.focused() && !busy {
                        self.git.focus = Scope::Sidebar;
                        if ui.key_pressed(Key::Down) {
                            self.selection += 1
                        }
                        if ui.key_pressed(Key::Up) {
                            self.selection = self.selection.saturating_sub(1)
                        }
                    }
                    enter = s.submitted() && !busy;
                    if self.query.is_empty() {
                        ui.text(self.shortcuts.label(Cmd::Search)).text_sm().muted();
                    } else if tool(ui, I::Close, tr("清空")) {
                        self.query.clear()
                    }
                });
            ui.row()
                .w_fill()
                .h(29)
                .items_center()
                .gap(3)
                .children(|ui| {
                    let views = [
                        tr("集合"),
                        tr("收藏"),
                        tr("最近"),
                        tr("历史"),
                        tr("回收站"),
                    ];
                    let b = ui
                        .button(views[self.view])
                        .small()
                        .ghost()
                        .icon_end(I::ChevronDown)
                        .response();
                    ui.dropdown_menu(&b).children(|ui| {
                        for (i, label) in views.iter().enumerate() {
                            if self
                                .shortcuts
                                .menu(ui, Cmd::View(i), label)
                                .checked(i == self.view)
                                .clicked()
                            {
                                self.run_command(ui, Cmd::View(i));
                            }
                        }
                    });
                    ui.spacer();
                    if self.view == 0 {
                        if tool(ui, I::CollapseAll, tr("全部折叠")) {
                            self.collapse_all();
                        }
                        if tool(ui, I::ExpandAll, tr("全部展开")) {
                            self.show_collections();
                            self.collapsed.clear();
                        }
                    }
                    if tool(ui, I::Locate, tr("定位当前接口")) {
                        self.locate();
                        ui.request_repaint();
                    }
                    if self.view == 3 {
                        if ui.button(tr("清空历史")).small().ghost().clicked() {
                            self.state.history.clear();
                            self.saved_dirty = true
                        }
                    } else {
                        let add = ui
                            .button(tr("新建或导入"))
                            .small()
                            .ghost()
                            .icon(I::Plus)
                            .icon_only()
                            .tooltip(tr("新建或导入"))
                            .response();
                        ui.dropdown_menu(&add).children(|ui| {
                            if self
                                .shortcuts
                                .menu(ui, Cmd::New, "新请求")
                                .icon(I::FilePlus)
                                .clicked()
                            {
                                self.run_command(ui, Cmd::New);
                            }
                            self.protocol_menu(ui);
                            ui.menu_separator();
                            if self
                                .shortcuts
                                .menu(ui, Cmd::Form(Popup::Collection), "新建 Collection")
                                .icon(I::Cube)
                                .clicked()
                            {
                                self.popup(ui, Popup::Collection)
                            }
                            if self
                                .shortcuts
                                .menu(ui, Cmd::Form(Popup::Import), "导入文件或粘贴")
                                .clicked()
                            {
                                self.popup(ui, Popup::Import)
                            }
                        });
                    }
                });
            if self.view == 3 {
                let mut replay = None;
                ui.list(self.state.history.len())
                    .fill()
                    .row_height(32)
                    .show(|ui, i| {
                        let v = &self.state.history[i];
                        let s = format!(
                            "{}  {}  {}",
                            v["run"]["status"],
                            v["request"]["request"]["method"].as_str().unwrap_or(""),
                            v["request"]["name"].as_str().unwrap_or("")
                        );
                        if ui
                            .button(s)
                            .small()
                            .ghost()
                            .tooltip(v["run"].to_string())
                            .clicked()
                        {
                            replay = Some(v["request"].clone())
                        }
                    });
                if let Some(d) = replay
                    && let Ok(mut d) = serde_json::from_value::<Item>(d)
                {
                    d.id = id("op");
                    d.kind = "Operation".into();
                    d.operation_ref.clear();
                    self.open(d, true);
                    self.page().schedule = Schedule::Manual;
                    self.message = tr("历史不保存请求正文和凭据，发送前请补全并核对").into()
                }
                return;
            }
            if self.external_error.is_empty() {
                self.tree(ui, enter, reveal)
            } else {
                ui.text(tr("磁盘文件有冲突，已暂停加载接口")).muted();
            }
        });
    }
    fn show_collections(&mut self) {
        self.view = 0;
        self.query.clear();
        self.selection = 0;
    }
    pub(super) fn collapse_all(&mut self) {
        self.show_collections();
        self.collapsed
            .extend(self.ws.manifest.services.iter().map(|c| c.id.clone()));
    }
    pub(super) fn locate(&mut self) {
        let item = &self.pages[self.active].item;
        if self.ws.item_path(&item.id).is_none() {
            self.message = tr("当前请求尚未保存").into();
            return;
        }
        self.collapsed.remove(&item.service);
        let mut path = item.folder.as_str();
        while !path.is_empty() {
            self.collapsed.remove(&format!("{}/{path}", item.service));
            path = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
        if item.kind == "Case" {
            self.collapsed
                .remove(&format!("case:{}", item.operation_ref));
        }
        self.show_collections();
        self.reveal = true;
    }
    fn tree(&mut self, ui: &mut Ui<'_>, enter: bool, reveal: bool) {
        let t = ui.theme();
        let tree = self.view == 0 && self.query.is_empty();
        self.sidebar.update(
            &self.ws,
            &self.state,
            self.view,
            &self.query,
            &self.collapsed,
        );
        if self.sidebar.searching() {
            self.sidebar.enter_pending |= enter;
            ui.text(translated!("正在搜索…", "Searching…"))
                .text_sm()
                .muted();
            ui.request_repaint_after(std::time::Duration::from_millis(8));
            return;
        }
        let enter = std::mem::take(&mut self.sidebar.enter_pending) || enter;
        let rows = &self.sidebar.rows;
        let matches = &self.sidebar.matches;
        self.selection = self.selection.min(matches.len().saturating_sub(1));
        let selected_id = matches.get(self.selection).copied();
        let mut load = if enter { selected_id } else { None };
        let mut edit = None;
        let mut add = None;
        let mut restore = None;
        if rows.is_empty() {
            ui.text(tr("暂无匹配的请求")).text_sm().muted();
        }
        // 仅记录最近一次手动展开的行。整棵树共用一个进度，不改变虚拟列表的行高。
        let (pivot, closing, phase) = ui.local("tree-toggle", || (0usize, false, false));
        let target = u8::from(phase) as f32;
        let remaining = if tree && t.motion_enabled(cpui::MotionEffect::Feedback) {
            (target - ui.animate_with("tree-toggle", target, motion(FOLDER_MS))).abs()
        } else {
            0.
        };
        let affected = if remaining > 0. && pivot < rows.len() {
            rows[pivot + 1..]
                .iter()
                .take(8)
                .take_while(|next| closing || next.depth > rows[pivot].depth)
                .count()
        } else {
            0
        };
        let mut changed = None;
        let list = ui
            .list(rows.len())
            .fill()
            .row_height(if tree { 28 } else { 44 })
            .scroll_smooth()
            .show(|ui, index| {
                let row = &rows[index];
                let turn = if index == pivot { remaining } else { 0. };
                let reveal = if index > pivot && index - pivot <= affected {
                    remaining * (1. - (index - pivot - 1) as f32 / 8.)
                } else {
                    0.
                };
                let offset = (4. * reveal).round();
                let (dx, dy) = if closing { (0., offset) } else { (-offset, 0.) };
                let folder = &row.folder;
                let indent = row.depth.min(8) * 14;
                let c = &self.ws.manifest.services[row.collection];
                if let Some(i) = row.item {
                    let d = &self.ws.items[i];
                    let h = &d.request;
                    let parent = row.parent.map(|p| &self.ws.items[p]);
                    // 旧版自动生成的用例名只在侧栏省略接口前缀。
                    let label = parent
                        .and_then(|p| d.name.strip_prefix(&p.name))
                        .and_then(|s| s.strip_prefix(" · "))
                        .filter(|s| matches!(*s, "用例" | "Test case"))
                        .unwrap_or(&d.name);
                    let active = if !self.query.is_empty() {
                        selected_id == Some(i)
                    } else {
                        self.pages[self.active].item.id == d.id
                    };
                    let bg = if active { selected(t) } else { t.surface };
                    let mut toggled = false;
                    let (_, r) = ui
                        .row()
                        .w_fill()
                        .h(if tree { 26 } else { 42 })
                        .offset(dx, dy)
                        .opacity(1. - 0.45 * reveal)
                        .pl(if !tree {
                            6
                        } else if row.count > 0 {
                            indent - 7
                        } else {
                            indent + t.control_height_sm as usize
                        })
                        .pr(5)
                        .rounded(6)
                        .items_center()
                        .gap(7)
                        .bg(bg)
                        .hover(|s| s.bg(if active { bg } else { t.muted }))
                        .children_with_response(|ui| {
                            if row.count > 0 {
                                let key = format!("case:{}", d.id);
                                if tree_arrow(ui, self.collapsed.contains(&key), turn) {
                                    toggle(&mut self.collapsed, &key);
                                    changed = Some((index, self.collapsed.contains(&key), !phase));
                                    toggled = true;
                                }
                            }
                            if d.kind == "Case" {
                                ui.icon(I::Flask).size(14).text_color(if active {
                                    blue(t)
                                } else {
                                    t.muted_foreground
                                });
                            } else {
                                method_label(ui, &h.method);
                            }
                            ui.column().w_fill().children(|ui| {
                                ui.text(label).truncate().w_fill();
                                if !tree {
                                    let context = if let Some(op) = parent {
                                        format!("{}  {}  ·  {}", op.request.method, op.name, c.name)
                                    } else {
                                        format!("{}  ·  {}  {}", c.name, d.folder, h.path)
                                    };
                                    ui.text(context).text_sm().muted().truncate().w_fill();
                                }
                            });
                            if row.count > 0 {
                                ui.text(row.count.to_string()).text_sm().muted();
                            }
                            if self.state.stars.contains(&d.id) {
                                ui.text("★").text_color(t.warning);
                            }
                            if d.deleted && ui.button(tr("恢复")).ghost().small().clicked() {
                                restore = Some(i)
                            }
                        });
                    if let Some(op) = parent {
                        ui.tooltip(&r, format!("{}  {}", op.request.method, op.name));
                    } else {
                        ui.tooltip(&r, &h.path);
                    }
                    if r.clicked() && !toggled && !d.deleted {
                        load = Some(i)
                    }
                } else {
                    let key = folder
                        .as_ref()
                        .map_or_else(|| c.id.clone(), |f| format!("{}/{f}", c.id));
                    let current = folder.is_none() && self.pages[self.active].item.service == c.id;
                    let active = ui.local(("tree-actions", &key), || false);
                    let mut turn_requested = false;
                    let (more, row) = ui
                        .row()
                        .w_fill()
                        .h(26)
                        .offset(dx, dy)
                        .opacity(1. - 0.45 * reveal)
                        .pl(indent)
                        .items_center()
                        .gap(2)
                        .rounded(6)
                        .bg(if active { t.muted } else { t.surface })
                        .children_with_response(|ui| {
                            if folder.is_none()
                                && !self.sidebar.collection_has_children(row.collection)
                            {
                                ui.row().w(t.control_height_sm).children(|_| {});
                            } else {
                                turn_requested =
                                    tree_arrow(ui, self.collapsed.contains(&key), turn);
                            }
                            ui.row()
                                .w_fill()
                                .h(26)
                                .gap(6)
                                .items_center()
                                .children(|ui| {
                                    let (icon, label, weight) = if let Some(path) = folder {
                                        (
                                            I::Folder,
                                            path.rsplit('/').next().unwrap_or(path),
                                            cpui::FontWeight::NORMAL,
                                        )
                                    } else {
                                        let label = if c.name == "我的接口" {
                                            tr("我的接口")
                                        } else {
                                            &c.name
                                        };
                                        let weight = if current {
                                            cpui::FontWeight::SEMIBOLD
                                        } else {
                                            cpui::FontWeight::MEDIUM
                                        };
                                        (I::Cube, label, weight)
                                    };
                                    ui.icon(icon)
                                        .size(if folder.is_some() { 15 } else { 16 })
                                        .text_color(if current {
                                            blue(t)
                                        } else {
                                            t.muted_foreground
                                        });
                                    ui.row().w_fill().items_center().children(|ui| {
                                        let clipped = active
                                            && ui.available_width()
                                                < ui.font_system().measure(
                                                    cpui::Font::ui(t.font_size).weight(weight),
                                                    label,
                                                );
                                        ui.text(label)
                                            .font_weight(weight)
                                            .truncate()
                                            .w_fill()
                                            .when(clipped, |text| {
                                                text.tooltip(folder.as_deref().unwrap_or(label))
                                            });
                                    });
                                });
                            // 保留按钮宽度，避免悬停时名称跳动。
                            ui.row()
                                .opacity(if active { 1. } else { 0. })
                                .focus_within(|s| s.opacity(1.))
                                .children(|ui| {
                                    ui.button("•••")
                                        .small()
                                        .ghost()
                                        .tooltip(tr("更多"))
                                        .aria_label(format!(
                                            "{} · {}",
                                            tr("更多"),
                                            folder.as_ref().unwrap_or(&c.name)
                                        ))
                                        .response()
                                })
                        });
                    if row.clicked() || turn_requested {
                        toggle(&mut self.collapsed, &key);
                        changed = Some((index, self.collapsed.contains(&key), !phase));
                    }
                    let mut actions = |ui: &mut Ui<'_>| {
                        if ui.menu_item(tr("新建请求")).icon(I::FilePlus).clicked() {
                            add = Some((c.id.clone(), folder.clone().unwrap_or_default()))
                        }
                        if folder.is_none() && ui.menu_item(tr("自动化测试")).icon(I::Play).clicked() {
                            self.extensions.leave_capture();
                            self.testing = Some(Box::new(testing::Panel::collection(&self.ws, &c.id, &c.name)));
                        }
                        if folder.is_none() && ui.menu_item(tr("运行集合")).icon(I::Play).clicked() {
                            self.tool = Some(Box::new(tools::Dialog::run(&c.id)));
                            ui.open_dialog("workspace-tool");
                        }
                        if folder.is_none()
                            && ui.menu_item(tr("导出接口文档")).icon(I::FileText).clicked()
                        {
                            self.documentation.show(Some(&c.id));
                            ui.request_repaint();
                        }
                        let settings = if folder.is_some() {
                            tr("目录设置")
                        } else {
                            tr("集合设置")
                        };
                        if ui.menu_item(settings).icon(I::Gear).clicked() {
                            edit = Some((c.id.clone(), folder.clone()))
                        }
                    };
                    let dropdown = ui.dropdown_menu(&more).children(&mut actions);
                    let context = ui.context_menu(&row).children(actions);
                    let show = row.hovered() || dropdown.is_some() || context.is_some();
                    if active != show {
                        ui.local_mut(("tree-actions", &key), || false, |v| *v = show);
                        ui.request_repaint();
                    }
                }
            });
        if let Some(change) = changed {
            ui.local_mut("tree-toggle", || change, |state| *state = change);
            ui.request_repaint();
        }
        if reveal {
            let key = &self.current().item.id;
            if let Some(row) = rows
                .iter()
                .position(|r| r.item.is_some_and(|i| &self.ws.items[i].id == key))
            {
                ui.scroll_to_row(&list, row);
            }
        }
        if !tree && selected_id.is_some() && (ui.key_pressed(Key::Down) || ui.key_pressed(Key::Up))
        {
            ui.scroll_to_row(&list, self.selection)
        }
        if let Some((key, folder)) = edit {
            if let Some(path) = folder {
                self.folder(ui, &key, &path)
            } else {
                self.collection(ui, &key)
            }
        }
        if add.is_some() {
            self.new_request(add)
        }
        if let Some(i) = restore {
            let mut d = match self.ws.read_item(&self.ws.items[i].id) {
                Ok(d) => d,
                Err(e) => {
                    self.message = e;
                    return;
                }
            };
            d.deleted = false;
            let result = self.writable().and_then(|_| self.ws.save(&d));
            if result.is_ok() {
                self.view = 0;
                self.message = tr("已恢复").into()
            }
            self.report(result)
        }
        if let Some(i) = load {
            self.open_saved(i);
        }
    }
    fn tab_label<'a>(&self, p: &'a Page) -> &'a str {
        if p.item.name == "新请求" && self.ws.item_path(&p.item.id).is_none() {
            tr("新请求")
        } else {
            &p.item.name
        }
    }
    pub(super) fn change_tab(&mut self, change: TabChange) {
        let (from, to) = change.apply(&mut self.pages, &mut self.state.pins, |p| &p.item.id);
        self.active = match self.active {
            i if i == from => to,
            i if from < i && i <= to => i - 1,
            i if to <= i && i < from => i + 1,
            i => i,
        };
        self.saved_dirty = true;
    }
    fn tabs(&mut self, ui: &mut Ui<'_>, width: f32, visible: f32) {
        let t = ui.theme();
        let inset = (ui.title_bar_insets().left - visible).max(7.);
        let capture = self.extensions.capture_view != CaptureView::Closed;
        let right = title_right(ui, if capture { 530. } else { 430. });
        let tab_space = width - inset - right - if self.testing.is_some() { 138. } else { 0. } - if capture { 104. } else { 0. };
        let compact = tab_space < 490.;
        let bar = TabBar {
            available: tab_space - 332.,
            compact,
            active: self.active,
        };
        let mut go = None;
        let mut close = None;
        ui.row()
            .w_fill()
            .h(BAR)
            .pl(inset)
            .pr(right + 9.)
            .gap(4)
            .items_center()
            .drag_window()
            .children(|ui| {
                if tool(ui, I::Sidebar, &self.shortcuts.hint(Cmd::Sidebar, "侧边栏")) {
                    self.side = !self.side
                }
                let close_hint = self.shortcuts.hint(Cmd::Close, "关闭");
                let change = bar.show(
                    ui,
                    &self.pages,
                    self.state.pins.len(),
                    |p| &p.item.id,
                    |ui, i, r, pos| {
                        let pinned = pos.pinned;
                        let p = &self.pages[i];
                        let active =
                            self.testing.is_none() && self.active == i && self.extensions.capture_view != CaptureView::Tab;
                        let x = Tab {
                            label: self.tab_label(p),
                            icon: (!pinned).then_some(if p.job.is_some() {
                                I::Clock
                            } else {
                                I::Globe
                            }),
                            active,
                            dirty: p.has_edits(),
                            close: Some(&close_hint),
                        }
                        .show(ui, r, pos);
                        let pin = ui.context_menu(r).children(|ui| {
                            if self
                                .shortcuts
                                .menu(ui, Cmd::Close, "关闭")
                                .disabled(pinned)
                                .clicked()
                            {
                                close = Some((i, None));
                            }
                            for &(_, name, _, action) in commands::COMMANDS {
                                if let Cmd::CloseTabs(range) = action
                                    && self
                                        .shortcuts
                                        .menu(ui, action, name)
                                        .disabled(self.tabs_to_close(i, range).next().is_none())
                                        .clicked()
                                {
                                    close = Some((i, Some(range)));
                                }
                            }
                            ui.menu_separator();
                            let label = if pinned {
                                "取消固定"
                            } else {
                                "固定标签"
                            };
                            self.shortcuts.menu(ui, Cmd::Pin, label).clicked()
                        });
                        if x {
                            close = Some((i, None))
                        } else if r.clicked() {
                            go = Some(i)
                        }
                        pin == Some(true)
                    },
                );
                if let Some(change) = change {
                    self.change_tab(change);
                    ui.request_repaint();
                }
                if let Some(panel) = &self.testing {
                    let close = ui.row().h(TAB).px(7).gap(5).items_center().rounded(7).bg(selected(t)).children(|ui| {
                        ui.icon(I::Zap).size(14).text_color(blue(t));
                        ui.text(panel.title()).text_color(blue(t));
                        tool(ui, I::Close, tr("返回工作区"))
                    });
                    if close { self.testing = None; }
                }
                if capture {
                    self.extensions.capture_tab(ui, compact);
                }
                if tool(ui, I::Plus, &self.shortcuts.hint(Cmd::New, "新请求")) {
                    self.run_command(ui, Cmd::New);
                }
                let b = ui
                    .button(tr("标签"))
                    .small()
                    .ghost()
                    .icon(I::ChevronDown)
                    .icon_only()
                    .tooltip(tr("所有标签"))
                    .response();
                ui.dropdown_menu(&b).children(|ui| {
                    if self
                        .shortcuts
                        .menu(ui, Cmd::Reopen, "重新打开已关闭标签")
                        .clicked()
                    {
                        self.undo_close()
                    }
                    for (i, p) in self.pages.iter().enumerate() {
                        if ui
                            .menu_item(self.tab_label(p))
                            .checked(i == self.active && self.extensions.capture_view != CaptureView::Tab)
                            .clicked()
                        {
                            go = Some(i)
                        }
                    }
                    if capture
                        && ui.menu_item(tr("抓包"))
                            .checked(self.extensions.capture_view == CaptureView::Tab)
                            .clicked()
                    {
                        self.extensions.show_capture();
                    }
                });
                ui.spacer();
                self.environment_menu(ui, compact);
                if tool(
                    ui,
                    if t.is_dark() { I::Sun } else { I::Moon },
                    tr("切换主题"),
                ) {
                    self.toggle_theme(t.is_dark());
                }
                if ui
                    .button(tr("应用设置"))
                    .small()
                    .ghost()
                    .icon(I::Gear)
                    .icon_only()
                    .tooltip(self.shortcuts.hint(Cmd::Settings, "应用设置"))
                    .clicked()
                {
                    self.open_settings(ui);
                }
            });
        if let Some((i, range)) = close {
            match range {
                Some(range) => self.close_tabs(i, range),
                None => self.close(i),
            }
        } else if let Some(i) = go {
            self.go(i)
        }
        line(ui)
    }
    fn environment_menu(&mut self, ui: &mut Ui<'_>, compact: bool) {
        let name = if self.local_mock && self.mock.as_ref().is_none_or(|p| !p.active()) {
            tr("Mock 已停止")
        } else if self.local_mock {
            tr("本地 Mock")
        } else if self.ctx.environment.is_empty() {
            tr("无环境")
        } else {
            &self.ctx.environment
        };
        let limit = match (compact, name.is_ascii()) {
            (true, false) => 6,
            (false, false) => 10,
            (true, true) => 14,
            (false, true) => 18,
        };
        let label = if name.chars().count() > limit {
            format!("{}…", name.chars().take(limit - 1).collect::<String>())
        } else {
            name.to_owned()
        };
        let b = ui
            .button(label)
            .small()
            .ghost()
            .icon(if self.local_mock { I::Server } else { I::Globe })
            .icon_end(I::ChevronDown)
            .tooltip(self.shortcuts.hint(Cmd::SwitchEnv, name))
            .response();
        ui.dropdown_menu(&b).children(|ui| {
            if self.mock.as_ref().is_some_and(|panel| panel.active())
                && ui.menu_item(tr("本地 Mock"))
                    .icon(I::Server)
                    .checked(self.local_mock)
                    .keep_open(false)
                    .clicked()
            {
                self.local_mock = true;
            }
            if ui
                .menu_item(tr("无环境"))
                .checked(!self.local_mock && self.ctx.environment.is_empty())
                .keep_open(false)
                .clicked()
            {
                self.local_mock = false;
                self.ctx.environment.clear();
                self.saved_dirty = true
            }
            for k in self.ws.manifest.environments.keys() {
                if ui
                    .menu_item(k)
                    .checked(!self.local_mock && *k == self.ctx.environment)
                    .keep_open(false)
                    .clicked()
                {
                    self.local_mock = false;
                    self.ctx.environment = k.clone();
                    self.saved_dirty = true
                }
            }
            ui.menu_separator();
            if self
                .shortcuts
                .menu(ui, Cmd::Environment, "管理环境与变量")
                .icon(I::Globe)
                .clicked()
            {
                self.environments()
            }
        });
    }
    pub(super) fn paste(&mut self, ui: &mut Ui<'_>) {
        match ui.clipboard_text().filter(|s| curl::looks_like(s)) {
            Some(text) => {
                let r = self.paste_curl(&text);
                self.report(r)
            }
            None => self.popup(ui, Popup::Import),
        }
    }
    fn address(&mut self, ui: &mut Ui<'_>, width: f32) {
        let focus_url = std::mem::take(&mut self.focus_url);
        let t = ui.theme();
        let compact = width < 500.;
        let mut jump = None;
        let mut paste = None;
        ui.row()
            .w_fill()
            .h(54)
            .px(12)
            .gap(if compact { 4 } else { 8 })
            .items_center()
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(35)
                    .items_center()
                    .gap(6)
                    .px(8)
                    .bg(t.muted)
                    .rounded(8)
                    .children(|ui| {
                        let p = &mut self.pages[self.active];
                        let mut hover = trace::Hover::new(
                            &self.ws,
                            &self.ctx,
                            &self.vault,
                            &mut self.completion,
                            self.preferences.trace,
                            &p.item,
                        );
                        let method_theme = |method: &str| {
                            let color = method_color(t, method);
                            cpui::Theme {
                                foreground: color,
                                accent: color,
                                ..t
                            }
                        };
                        let b = ui.with_theme(method_theme(&p.item.request.method), |ui| {
                            ui.button(&p.item.request.method)
                                .small()
                                .ghost()
                                .icon_end(I::ChevronDown)
                                .response()
                        });
                        ui.dropdown_menu(&b).children(|ui| {
                            for m in [
                                "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS",
                                "TRACE", "CONNECT",
                            ] {
                                if ui.with_theme(method_theme(m), |ui| {
                                    ui.menu_item(m)
                                        .checked(m == p.item.request.method)
                                        .clicked()
                                }) {
                                    p.item.request.method = m.into();
                                    p.dirty = true
                                }
                            }
                            ui.menu_separator();
                            if ui.menu_item(tr("自定义…")).clicked() {
                                p.panel = 7
                            }
                        });
                        ui.column().w(1).h(16).bg(t.border_strong).children(|_| {});
                        // 显示发送时隐式使用的地址变量，项目中仍保存相对路径。
                        const BASE: &str = "{{baseUrl}}";
                        let relative = |s: &str| s.starts_with('/') && !s.starts_with("//");
                        let path = &mut p.item.request.path;
                        let local = self.mock.as_ref().filter(|_| self.local_mock).and_then(|p| p.url());
                        let implicit = local.is_none() && !p.editing_relative_path && relative(path);
                        let mut url = if let Some(base) = local {
                            ui.text(base).text_color(t.success).text_sm().tooltip(tr("本地 Mock"));
                            mock::split_address(path).1.to_owned()
                        } else if implicit {
                            format!("{BASE}{path}")
                        } else {
                            path.clone()
                        };
                        let input = ui.input().text.clone();
                        let r = hover.input(
                            ui,
                            &mut url,
                            trace::Input::Address,
                            tr("请求地址"),
                            tr("输入 URL 或粘贴 cURL"),
                        );
                        jump = hover.show(ui, true);
                        if r.focused() {
                            self.git.focus = Scope::Request;
                        }
                        if focus_url {
                            ui.focus(&r);
                            ui.select_text(&r, 0..url.len());
                        }
                        // 手动输入相对路径时等到失焦再补前缀，避免打断光标和撤销。
                        if p.editing_relative_path && !r.focused() {
                            ui.request_repaint();
                        }
                        p.editing_relative_path = r.focused() && relative(&url);
                        if r.changed() {
                            if r.pasted() && curl::looks_like(&input) {
                                paste = Some(input);
                            } else if r.pasted()
                                && input.is_empty()
                                && let Some(text) =
                                    ui.clipboard_text().filter(|s| curl::looks_like(s))
                            {
                                paste = Some(text);
                            } else if r.pasted() && curl::looks_like(&url) {
                                paste = Some(url)
                            } else {
                                if local.is_some() && relative(&url) {
                                    url.insert_str(0, mock::split_address(path).0);
                                } else if implicit && url.strip_prefix(BASE).is_some_and(relative) {
                                    url.drain(..BASE.len());
                                }
                                *path = url;
                                p.dirty = true
                            }
                        }
                        if ui
                            .button(tr("复制完整 cURL（含凭据）"))
                            .small()
                            .ghost()
                            .icon(I::Copy)
                            .icon_only()
                            .tooltip(tr("复制完整 cURL（含凭据）"))
                            .clicked()
                        {
                            self.copy(ui, false)
                        }
                    });
                let running = self.current().job.is_some()
                    || self.preparing.as_ref().is_some_and(|run| run.direct);
                let send = if running {
                    ui.button(tr("取消"))
                        .icon(I::Stop)
                        .tooltip(self.shortcuts.hint(Cmd::Send, "取消"))
                        .danger()
                        .clicked()
                } else {
                    ui.button(tr("发送"))
                        .icon(I::Send)
                        .primary()
                        .w(if compact { 72 } else { 86 })
                        .tooltip(self.shortcuts.hint(Cmd::Send, "发送请求"))
                        .clicked()
                };
                if send {
                    let r = self.send(ui, None);
                    self.report(r)
                }
                let save = ui.button(tr("保存")).ghost().tooltip(
                    self.shortcuts
                        .hint(Cmd::Form(Popup::Save), "保存到 Collection"),
                );
                let save = if compact {
                    save.icon(I::Save).icon_only()
                } else {
                    save
                };
                if save.clicked() {
                    self.popup(ui, Popup::Save)
                }
                self.request_menu(ui);
            });
        if let Some(jump) = jump {
            self.jump_variable(ui, jump);
        }
        if let Some(text) = paste {
            let r = self.paste_curl(&text);
            self.report(r)
        }
        line(ui)
    }
    fn request_menu(&mut self, ui: &mut Ui<'_>) {
        let item = &self.current().item;
        let col = self
            .ws
            .manifest
            .collection(&item.service)
            .map_or(tr("临时请求"), |c| {
                if c.name == "我的接口" {
                    tr("我的接口")
                } else {
                    &c.name
                }
            });
        let b = ui
            .button(tr("更多"))
            .small()
            .ghost()
            .icon(I::More)
            .icon_only()
            .tooltip(format!("{} · {col}", tr("更多")))
            .response();
        ui.dropdown_menu(&b).children(|ui| {
            let key = self.current().item.id.clone();
            let starred = self.state.stars.contains(&key);
            if self
                .shortcuts
                .menu(ui, Cmd::Star, "收藏")
                .checked(starred)
                .clicked()
            {
                toggle(&mut self.state.stars, &key);
                self.saved_dirty = true
            }
            if self
                .shortcuts
                .menu(ui, Cmd::Form(Popup::SaveCase), "另存为用例")
                .clicked()
            {
                self.popup(ui, Popup::SaveCase)
            }
            if self
                .shortcuts
                .menu(ui, Cmd::Form(Popup::Metadata), "接口信息与示例")
                .clicked()
            {
                self.popup(ui, Popup::Metadata)
            }
            if ui.menu_item(tr("性能测试")).icon(I::Zap).clicked() {
                match self.current().edits() {
                    Ok(item) => self.testing = Some(Box::new(testing::Panel::single(item))),
                    Err(e) => self.message = e,
                }
            }
            if ui.menu_item(tr("复制带 SSL 证书的完整 cURL")).clicked() {
                if let Err(e) = self.open_ssl_curl(ui) {
                    self.finish_copy(ui, Err(e), false);
                }
            }
            if self.shortcuts.menu(ui, Cmd::CopyCurl, "复制脱敏 cURL").clicked() {
                self.copy(ui, true)
            }
            if self
                .shortcuts
                .menu(ui, Cmd::Download, "发送并下载到新文件…")
                .clicked()
            {
                ui.show_file_dialog("download", FileDialog::save_file())
            }
            if self.ws.item_path(&key).is_some() && ui.menu_item(tr("移到回收站")).clicked() {
                if self.current().dirty || self.current().job.is_some() {
                    self.message = tr("请先保存并结束请求").into()
                } else if let Ok(mut d) = self.ws.read_item(&key) {
                    d.deleted = true;
                    match self.writable().and_then(|_| self.ws.save(&d)) {
                        Ok(()) => {
                            self.state.pins.remove(&key);
                            self.close(self.active);
                            self.closed.pop();
                            self.message = tr("已移到回收站").into()
                        }
                        Err(e) => self.message = e,
                    }
                }
            }
        });
    }
    pub(super) fn copy(&mut self, ui: &mut Ui<'_>, safe: bool) {
        let result = if self.local_mock {
            self.mock_plan().and_then(|plan| plan.curl(safe))
        } else {
            self.current().edits()
                .and_then(|doc| export_curl(&self.ws.manifest, &doc, &self.ctx, safe))
        };
        self.finish_copy(ui, result, safe);
    }
    pub(super) fn finish_copy(&mut self, ui: &mut Ui<'_>, result: Result<String>, safe: bool) {
        match result {
            Ok(text) => {
                ui.copy_text(&text);
                self.message = if safe {
                    tr("已复制 cURL · 已隐藏常见凭据，分享前请检查正文")
                } else {
                    tr("已复制完整 cURL，可能包含凭据")
                }
                .into();
                let toast = ui.toast(&self.message).key("copy-curl");
                if wingapi_app::hooks::pipeline(&self.ws.manifest, &self.current().item)
                    .before
                    .is_empty()
                {
                    toast.success();
                } else {
                    toast
                        .description(tr("未运行前置操作，命令可能与实际发送的请求不同。"))
                        .warning();
                }
            }
            Err(e) => {
                ui.toast(tr("复制 cURL 失败"))
                    .key("copy-curl")
                    .description(notice(&e))
                    .danger();
                self.message = e;
            }
        }
    }
}
