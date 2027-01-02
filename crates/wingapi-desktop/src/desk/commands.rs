use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct RecentProject {
    pub(super) name: String,
    pub(super) path: String,
}

impl RecentProject {
    pub(super) fn needs_path(&self, ws: &Workspace, projects: &[Self]) -> bool {
        self.name == ws.manifest.name || projects.iter().filter(|p| p.name == self.name).count() > 1
    }
}

fn project_path(ui: &mut Ui<'_>, path: &str) {
    // 同名项目通常只有末尾几级目录不同，优先显示路径末尾。
    let width = ui.available_width();
    let font = cpui::Font::ui(ui.theme().font_size_sm);
    let fonts = ui.font_system();
    let overflow = fonts.measure(font, path) - width;
    let label = if overflow > 0. {
        let start = fonts.index_at(
            font,
            path,
            cpui::TextDirection::Ltr,
            overflow + font.size * 2.,
        );
        format!("…{}", &path[start..])
    } else {
        path.to_owned()
    };
    ui.text(label)
        .text_sm()
        .muted()
        .w_fill()
        .truncate()
        .tooltip(path);
}

fn recent_projects(dir: &Path) -> Vec<RecentProject> {
    read_text(&dir.join("recent-projects.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub(super) fn remember_project(dir: &Path, ws: &Workspace) -> Result<()> {
    let path = ws.root.to_string_lossy().into_owned();
    let mut projects = recent_projects(dir);
    projects.retain(|p| p.path != path);
    projects.insert(
        0,
        RecentProject {
            name: ws.manifest.name.clone(),
            path,
        },
    );
    projects.truncate(20);
    let data = serde_json::to_string(&projects).map_err(|e| e.to_string())?;
    atomic(&dir.join("recent-projects.json"), &data)
}

#[derive(Default)]
pub(super) struct Palette {
    query: String,
    selected: usize,
    focus: bool,
    projects: Option<Vec<RecentProject>>,
    mode: Option<Action>,
    search: sidebar::Sidebar,
    tabs: Vec<Option<usize>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum TabRange {
    Others,
    Left,
    Right,
    Saved,
    All,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Commands,
    Close,
    CloseTabs(TabRange),
    SwitchEnv,
    ChooseEnv(usize),
    ChooseMock,
    ChooseRequest(usize),
    ChooseTab(Option<usize>),
    Tab(bool),
    Cycle(bool),
    Find,
    ShowCommit,
    Pull,
    GitMenu,
    Branch,
    Stash,
    Fetch,
    Remote,
    CloneRepo,
    HistoryFile,
    Diff,
    Source,
    Rollback,
    Hunk(bool),
    DiffFile(bool),
    RefreshLog,
    Commit,
    New,
    Search,
    Form(Popup),
    Open,
    RecentProjects,
    OpenRecent(usize),
    FocusUrl,
    Settings,
    Environment,
    CopyCurl,
    PasteCurl,
    Download,
    Reload,
    Pin,
    Star,
    Layout(bool),
    Push,
    Request(usize),
    View(usize),
    Git,
    Log,
    Sidebar,
    Reopen,
    Theme,
    Send,
    Preview,
}
use Action::*;

const fn platform(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

// 每项依次为本机配置标识、界面名称、默认快捷键和操作。标识独立于界面语言和列表顺序。
pub(super) const COMMANDS: &[(&str, &str, &str, Action)] = &[
    ("new", "新请求", "mod-n", New),
    ("search", "搜索接口", "mod-p", Search),
    ("focus-url", "定位到 URL 栏", "mod-l", FocusUrl),
    ("import", "导入文件或粘贴", "mod-i", Form(Popup::Import)),
    ("collection", "新建 Collection", "", Form(Popup::Collection)),
    ("environments", "管理环境与变量", "", Environment),
    ("copy-curl", "复制脱敏 cURL", "", CopyCurl),
    ("save", "保存", "mod-s", Form(Popup::Save)),
    (
        "save-case",
        "另存为用例",
        "mod-shift-s",
        Form(Popup::SaveCase),
    ),
    ("metadata", "接口信息与示例", "", Form(Popup::Metadata)),
    ("preview", "预览请求", "", Request(8)),
    ("send", "发送请求", "mod-enter", Send),
    ("paste-curl", "粘贴 cURL", "", PasteCurl),
    ("download", "发送并下载到新文件…", "", Download),
    ("favorite", "切换收藏", "", Star),
    ("pin", "切换固定标签", "", Pin),
    ("before", "脚本 · 前置操作", "", Request(9)),
    ("after", "脚本 · 后置操作", "", Request(10)),
    ("run-before", "运行前置预览", "", Preview),
    ("params", "参数", "", Request(0)),
    ("headers", "请求头", "", Request(1)),
    ("body", "请求正文", "", Request(2)),
    ("auth", "认证", "", Request(3)),
    ("cookies", "Cookie", "", Request(4)),
    ("path-params", "路径参数", "", Request(5)),
    ("assertions", "断言", "", Request(6)),
    ("request-settings", "请求设置", "", Request(7)),
    ("project-settings", "项目设置", "", Form(Popup::Settings)),
    ("git-changes", "Git 变更", platform("mod-0", "alt-0"), Git),
    ("git-log", "Git 日志", platform("mod-9", "alt-9"), Log),
    ("git-push", "Git 预览推送", "mod-shift-k", Push),
    ("collections", "集合", "mod-1", View(0)),
    ("favorites", "收藏", "mod-2", View(1)),
    ("recent", "最近", "mod-3", View(2)),
    ("history", "历史", "mod-4", View(3)),
    ("trash", "回收站", "", View(4)),
    ("sidebar", "切换侧边栏", "mod-b", Sidebar),
    ("reopen", "重新打开已关闭标签", "mod-shift-t", Reopen),
    (
        "new-project",
        "新建项目",
        "mod-shift-n",
        Form(Popup::NewProject),
    ),
    ("open-project", "打开项目文件夹…", "mod-o", Open),
    ("recent-projects", "最近项目", "alt-r", RecentProjects),
    ("reload", "重新加载磁盘文件", "", Reload),
    ("stack", "切换为上下分屏", "", Layout(true)),
    ("side-by-side", "切换为左右分屏", "", Layout(false)),
    ("theme", "切换主题", "", Theme),
    ("settings", "应用设置", "mod-,", Settings),
    ("ai", "AI 接入", "", Form(Popup::Ai)),
    ("palette", "命令面板", "mod-shift-p", Commands),
    ("close", "关闭标签或差异", "mod-w", Close),
    (
        "close-others",
        "关闭其他标签页",
        "",
        CloseTabs(TabRange::Others),
    ),
    (
        "close-left",
        "关闭左侧标签页",
        "",
        CloseTabs(TabRange::Left),
    ),
    (
        "close-right",
        "关闭右侧标签页",
        "",
        CloseTabs(TabRange::Right),
    ),
    (
        "close-saved",
        "关闭已保存的标签页",
        "",
        CloseTabs(TabRange::Saved),
    ),
    (
        "close-all",
        "关闭所有标签页",
        "mod-shift-w",
        CloseTabs(TabRange::All),
    ),
    ("switch-env", "切换环境", "mod-shift-e", SwitchEnv),
    ("find", "查找当前内容", "mod-f", Find),
    ("prev-tab", "上一个标签", "mod-shift-[", Tab(false)),
    ("next-tab", "下一个标签", "mod-shift-]", Tab(true)),
    ("switch-tab", "最近使用的标签", "ctrl-tab", Cycle(true)),
    (
        "switch-tab-back",
        "反向切换最近标签",
        "ctrl-shift-tab",
        Cycle(false),
    ),
    ("git-show-commit", "Git 提交", "mod-k", ShowCommit),
    ("git-pull", "更新项目", "mod-t", Pull),
    ("git-menu", "Git 操作", platform("ctrl-v", "alt-`"), GitMenu),
    ("git-branch", "分支…", "", Branch),
    ("git-stash", "储藏与恢复…", "", Stash),
    ("git-fetch", "获取  Fetch…", "", Fetch),
    ("git-remote", "添加远端…", "", Remote),
    ("git-clone", "克隆仓库…", "", CloneRepo),
    ("git-file-history", "文件历史", "", HistoryFile),
    ("git-diff", "查看差异", "mod-d", Diff),
    (
        "git-source",
        "打开源文件",
        platform("mod-down", "f4"),
        Source,
    ),
    ("git-rollback", "回滚选中修改", "mod-alt-z", Rollback),
    ("git-next", "下一处差异", "f7", Hunk(true)),
    ("git-prev", "上一处差异", "shift-f7", Hunk(false)),
    (
        "git-next-file",
        "下一个差异文件",
        platform("ctrl-shift-right", "alt-shift-right"),
        DiffFile(true),
    ),
    (
        "git-prev-file",
        "上一个差异文件",
        platform("ctrl-shift-left", "alt-shift-left"),
        DiffFile(false),
    ),
    (
        "git-refresh-log",
        "刷新日志",
        platform("mod-r", "f5"),
        RefreshLog,
    ),
    ("git-commit", "Git 预览提交", "mod-enter", Commit),
];

impl Desk {
    pub(super) fn other_projects(&self) -> Vec<RecentProject> {
        recent_projects(&self.dir)
            .into_iter()
            .filter(|p| {
                let root = Path::new(&p.path);
                root != self.ws.root && root.join("wingapi.yaml").is_file()
            })
            .collect()
    }

    pub(super) fn project_menu(&mut self, ui: &mut Ui<'_>) {
        let projects = ui.local(("recent-projects", &self.ws.root), || self.other_projects());
        for project in projects.iter().take(3) {
            let mut row = ui.menu_item(&project.name).icon(I::Folder);
            if project.needs_path(&self.ws, &projects) {
                row = row.description(&project.path);
            }
            if row.clicked() {
                let result = self.switch(Path::new(&project.path), None);
                self.report(result);
                return;
            }
        }
        for (action, label, icon) in [
            (RecentProjects, "最近项目…", I::History),
            (Open, "打开项目…", I::Folder),
            (Form(Popup::NewProject), "新建项目…", I::Plus),
            (Form(Popup::Settings), "项目设置", I::Gear),
        ] {
            if action == Open {
                ui.menu_separator();
            }
            if self.shortcuts.menu(ui, action, label).icon(icon).clicked() {
                self.run_command(ui, action);
            }
        }
    }

    pub(super) fn new_request(&mut self, location: Option<(String, String)>) {
        let mut item = Self::blank(&self.ws, self.preferences.timeout_ms);
        if let Some((service, folder)) = location {
            item.service = service;
            item.folder = folder;
        }
        self.git.full = false;
        self.git.leave_diff();
        // 显式新建时保留已有空白标签，避免被 open 当作占位页替换。
        self.pages.push(Page::new(item));
        self.go(self.pages.len() - 1);
    }

    pub(super) fn open_saved(&mut self, index: usize) {
        match self.ws.resolve_saved(&self.ws.items[index].id) {
            Ok(doc) => {
                self.git.leave_diff();
                self.git.focus = shortcuts::Scope::Request;
                self.open(doc, false)
            }
            Err(e) => self.message = e,
        }
    }

    pub(super) fn open_source(&mut self, ui: &mut Ui<'_>, path: &str) {
        let doc = path.strip_prefix("docs/api/").and_then(|file| file.strip_suffix(".md"));
        if doc.is_none() && api_docs::managed(path) {
            match self.library.open_file(&self.ws,path) {
                Ok(()) => self.git.leave_diff(),
                Err(e) => self.message = notice(&e).into_owned(),
            }
            return;
        }
        let index = self.ws.items.iter().position(|d| {
            !d.deleted && match doc {
                Some(id) => d.kind == "Operation" && d.id == id,
                None => self.ws.item_path(&d.id) == Some(Path::new(path)),
            }
        });
        if let Some(index) = index {
            self.open_saved(index);
            if doc == Some(self.current().item.id.as_str()) {
                self.page().panel = docs::TAB;
            }
        } else if path == "wingapi.yaml" {
            self.git.leave_diff();
            self.popup(ui, Popup::Settings);
        } else {
            self.message = tr("当前项目中没有对应的接口").into();
        }
    }

    pub(super) fn open_commands(&mut self, ui: &mut Ui<'_>) {
        self.commands = Palette {
            focus: true,
            ..Default::default()
        };
        ui.open_dialog("commands");
    }

    pub(super) fn command_palette(&mut self, ui: &mut Ui<'_>, typing: bool) {
        if !ui.is_dialog_open("commands") {
            if self.commands.mode.is_some() {
                self.commands = Palette::default();
            }
            return;
        }
        let mut run = None;
        let p = &mut self.commands;
        let cycling = matches!(p.mode, Some(Cycle(_)));
        let (title, search, empty) = if p.mode == Some(Search) {
            ("搜索接口", "搜索接口、路径、标签", "没有匹配的接口")
        } else if p.mode == Some(SwitchEnv) {
            ("切换环境", "搜索环境", "没有匹配的环境")
        } else if p.mode == Some(GitMenu) {
            ("Git 操作", "搜索命令", "没有匹配的命令")
        } else if cycling {
            ("最近使用的标签", "搜索标签", "没有匹配的标签")
        } else if p.projects.is_some() {
            ("最近项目", "搜索项目名称或路径", "没有匹配的项目")
        } else {
            ("命令面板", "搜索命令", "没有匹配的命令")
        };
        ui.dialog("commands").title(tr(title)).children(|ui| {
            let t = ui.theme();
            let focus = std::mem::take(&mut p.focus);
            let next = p.projects.is_some()
                && !focus
                && !typing
                && self.shortcuts.take(ui, RecentProjects);
            let cycle = if cycling && !typing && !focus {
                if self.shortcuts.take(ui, Cycle(true)) {
                    Some(true)
                } else if self.shortcuts.take(ui, Cycle(false)) {
                    Some(false)
                } else {
                    None
                }
            } else {
                None
            };
            let input = ui
                .text_input(&mut p.query)
                .placeholder(tr(search))
                .aria_label(tr(search))
                .w_fill()
                .response();
            if focus || next || cycle.is_some() {
                ui.focus(&input)
            }
            let query = p.query.trim().to_ascii_lowercase();
            let mut submit = input.submitted() && !typing && !next && ui.input().text.is_empty();
            let matches: Vec<_> = if p.mode == Some(Search) {
                p.search
                    .update(&self.ws, &self.state, 0, &p.query, &BTreeSet::new());
                if p.search.searching() {
                    p.search.enter_pending |= submit;
                    ui.text(tr("正在搜索…")).muted();
                    ui.request_repaint_after(std::time::Duration::from_millis(8));
                    return;
                }
                submit |= std::mem::take(&mut p.search.enter_pending);
                p.search
                    .matches
                    .iter()
                    .map(|&i| {
                        let d = &self.ws.items[i];
                        (d.name.as_str(), d.request.path.as_str(), ChooseRequest(i))
                    })
                    .collect()
            } else if p.mode == Some(SwitchEnv) {
                std::iter::once("")
                    .chain(self.ws.manifest.environments.keys().map(String::as_str))
                    .enumerate()
                    .map(|(i, k)| {
                        (
                            if k.is_empty() { tr("无环境") } else { k },
                            if !self.local_mock && k == self.ctx.environment { "✓" } else { "" },
                            ChooseEnv(i),
                        )
                    })
                    .chain(self.mock.as_ref().filter(|panel| panel.active()).map(|_| {
                        (tr("本地 Mock"), if self.local_mock { "✓" } else { "" }, ChooseMock)
                    }))
                    .chain(std::iter::once((
                        tr("管理环境与变量"),
                        self.shortcuts.label(Environment),
                        Environment,
                    )))
                    .filter(|(k, _, _)| k.to_lowercase().contains(&query))
                    .collect()
            } else if cycling {
                p.tabs
                    .iter()
                    .map(|&tab| {
                        let Some(i) = tab else {
                            return (tr("抓包"), tr("扩展"), ChooseTab(None));
                        };
                        let page = &self.pages[i];
                        (
                            if page.item.name == "新请求" {
                                tr("新请求")
                            } else {
                                page.item.name.as_str()
                            },
                            page.item.request.path.as_str(),
                            ChooseTab(tab),
                        )
                    })
                    .filter(|(n, path, _)| {
                        n.to_lowercase().contains(&query) || path.to_lowercase().contains(&query)
                    })
                    .collect()
            } else if let Some(projects) = &p.projects {
                projects
                    .iter()
                    .enumerate()
                    .filter(|(_, project)| {
                        project.name.to_ascii_lowercase().contains(&query)
                            || project.path.to_ascii_lowercase().contains(&query)
                    })
                    .map(|(i, project)| {
                        (project.name.as_str(), project.path.as_str(), OpenRecent(i))
                    })
                    .collect()
            } else {
                COMMANDS
                    .iter()
                    .copied()
                    .filter(|(id, name, _, action)| {
                        (p.mode != Some(GitMenu) || (id.starts_with("git-") && *action != GitMenu))
                            && !matches!(action, Commands | Commit)
                            && shortcuts::available(*action, self.git.focus)
                            && shortcuts::matches_name(name, &query)
                    })
                    .map(|(_, name, _, action)| (tr(name), self.shortcuts.label(action), action))
                    .collect()
            };
            if input.changed() {
                p.selected = 0;
            }
            let details = p.projects.is_some() || p.mode == Some(Search) || cycling;
            let height_per_row = if details { 50 } else { 32 };
            let mut height = (ui.window_size().1 - 190.).clamp(96., 320.);
            let count = match p.mode {
                Some(Search) => Some(self.ws.items.len()),
                Some(SwitchEnv) => Some(self.ws.manifest.environments.len() + 2),
                Some(Cycle(_)) => Some(p.tabs.len()),
                _ => p.projects.as_ref().map(Vec::len),
            };
            if let Some(count) = count {
                height = height.min(count.max(2) as f32 * height_per_row as f32);
            }
            if matches.is_empty() {
                ui.column().w_fill().h(height).center().children(|ui| {
                    if p.projects.as_ref().is_some_and(Vec::is_empty) {
                        ui.text(tr("暂无其他最近项目")).muted();
                        if ui.button(tr("打开项目文件夹…")).clicked() {
                            run = Some(Open);
                        }
                    } else {
                        ui.text(tr(empty)).muted();
                    }
                });
                return;
            }
            let previous = p.selected;
            if !typing {
                if next || ui.key_pressed_on(&input, Key::Down) {
                    p.selected += 1
                }
                if ui.key_pressed_on(&input, Key::Up) {
                    p.selected = p.selected.saturating_sub(1)
                }
            }
            p.selected = p.selected.min(matches.len() - 1);
            if let Some(forward) = cycle {
                p.selected =
                    (p.selected + if forward { 1 } else { matches.len() - 1 }) % matches.len();
            }
            if cycling && !focus && !typing && !ui.input().keys.contains(&Key::Escape) {
                #[cfg(target_os = "macos")]
                let held = super::app_menu::control_held();
                #[cfg(not(target_os = "macos"))]
                let held = ui.input().command;
                if !held && p.query.is_empty() && !ui.dialog_dismissed("commands") {
                    submit = true;
                }
                ui.request_repaint_after(std::time::Duration::from_millis(25));
            }
            if submit {
                run = Some(matches[p.selected].2);
            }
            let list = ui
                .list(matches.len())
                .row_height(height_per_row)
                .h(height)
                .show(|ui, i| {
                    let (label, detail, action) = matches[i];
                    let (_, row) = ui
                        .row()
                        .w_fill()
                        .h(height_per_row - 2)
                        .px(10)
                        .rounded(6)
                        .items_center()
                        .bg(if i == p.selected {
                            selected(t)
                        } else {
                            t.surface
                        })
                        .hover(|s| s.bg(t.muted))
                        .children_with_response(|ui| {
                            if details {
                                ui.column().w_fill().gap(2).children(|ui| {
                                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                                        if let ChooseRequest(index) = action {
                                            shell::method_label(
                                                ui,
                                                &self.ws.items[index].request.method,
                                            );
                                        }
                                        ui.text(label).font_medium().w_fill().truncate();
                                    });
                                    project_path(ui, detail);
                                });
                            } else {
                                ui.text(label).w_fill().truncate();
                                ui.text(detail).text_sm().muted();
                            }
                        });
                    if row.clicked() {
                        run = Some(action);
                    }
                });
            if focus || input.changed() || p.selected != previous {
                ui.scroll_to_row(&list, p.selected)
            }
        });
        if let Some(action) = run {
            ui.close_dialog("commands");
            self.run_command(ui, action)
        }
    }

    pub(super) fn run_command(&mut self, ui: &mut Ui<'_>, action: Action) {
        use extensions::CaptureView;
        if self.testing.is_some() && !self.git.active {
            match action {
                Close => { self.testing = None; return; }
                Send | Preview | CopyCurl | Download | Pin | Star | CloseTabs(_)
                | Form(Popup::Save | Popup::SaveCase | Popup::Metadata) => return,
                FocusUrl | Request(_) | PasteCurl | Layout(_) => self.testing = None,
                _ => {}
            }
        }
        if self.extensions.capture_view == CaptureView::Tab && !self.git.active {
            match action {
                Close => {
                    self.extensions.capture_view = CaptureView::Closed;
                    return;
                }
                Tab(forward) => {
                    self.go(if forward { 0 } else { self.pages.len() - 1 });
                    return;
                }
                // 抓包标签没有对应的接口，不能向隐藏的请求发送快捷键。
                Send
                | Preview
                | CopyCurl
                | Download
                | Pin
                | Star
                | CloseTabs(_)
                | Form(Popup::Save | Popup::SaveCase | Popup::Metadata) => return,
                FocusUrl | Request(_) | PasteCurl | Layout(_) => self.extensions.leave_capture(),
                _ => {}
            }
        }
        match action {
            Tab(_)
            | ChooseTab(_)
            | ChooseRequest(_)
            | FocusUrl
            | Reopen
            | Request(_)
            | Preview
            | Send
            | CopyCurl
            | PasteCurl
            | Layout(_)
            | Pin
            | Star
            | Download
            | Form(Popup::Save | Popup::SaveCase | Popup::Metadata) => {
                self.git.full = false;
                self.git.leave_diff();
                self.git.focus = shortcuts::Scope::Request;
            }
            _ => {}
        }
        match action {
            Commands => self.open_commands(ui),
            RecentProjects | SwitchEnv | Search | GitMenu | Cycle(_) => {
                self.open_commands(ui);
                self.commands.mode = Some(action);
                if action == RecentProjects {
                    self.commands.projects = Some(self.other_projects());
                }
                if let Cycle(forward) = action {
                    let mut tabs: Vec<_> = (0..self.pages.len()).collect();
                    tabs.sort_by_key(|&i| {
                        if i == self.active {
                            0
                        } else {
                            self.state
                                .recent
                                .iter()
                                .position(|s| s == &self.pages[i].item.id)
                                .unwrap_or(self.state.recent.len())
                                + 1
                        }
                    });
                    let mut tabs: Vec<_> = tabs.into_iter().map(Some).collect();
                    match self.extensions.capture_view {
                        CaptureView::Tab => tabs.insert(0, None),
                        CaptureView::Background | CaptureView::Split => tabs.insert(1, None),
                        CaptureView::Closed => {}
                    }
                    self.commands.selected = if forward {
                        1 % tabs.len()
                    } else {
                        tabs.len() - 1
                    };
                    self.commands.tabs = tabs;
                }
            }
            ChooseRequest(i) => self.open_saved(i),
            ChooseTab(Some(i)) => self.go(i),
            ChooseTab(None) => self.extensions.show_capture(),
            ChooseMock => self.local_mock = true,
            ChooseEnv(i) => {
                self.local_mock = false;
                self.ctx.environment = if i == 0 {
                    String::new()
                } else if let Some(k) = self.ws.manifest.environments.keys().nth(i - 1) {
                    k.clone()
                } else {
                    return;
                };
                self.saved_dirty = true;
            }
            Tab(forward) => {
                let n = self.pages.len();
                if self.extensions.capture_view == CaptureView::Background
                    && ((forward && self.active + 1 == n) || (!forward && self.active == 0))
                {
                    self.extensions.show_capture();
                } else {
                    self.go((self.active + if forward { 1 } else { n - 1 }) % n);
                }
            }
            Find => self.find_content(ui),
            OpenRecent(i) => {
                if let Some(project) = self.commands.projects.as_ref().and_then(|v| v.get(i)) {
                    let root = PathBuf::from(&project.path);
                    let result = self.switch(&root, None);
                    self.report(result);
                }
            }
            FocusUrl => self.focus_url = true,
            Close => {
                if self.git.active {
                    self.git.leave_diff()
                } else {
                    self.close(self.active)
                }
            }
            CloseTabs(range) => self.close_tabs(self.active, range),
            Commit => self.git.commit(false),
            New => self.new_request(None),
            Reopen => self.undo_close(),
            Request(5) => {
                let p = self.page();
                p.panel = 0;
                p.paths_open = true;
            }
            Request(6) => {
                let p = self.page();
                p.panel = 10;
                p.checks_open = true;
            }
            Request(panel) => self.page().panel = panel,
            Preview => {
                let r = self.prepare_steps(ui, None, true);
                self.report(r)
            }
            Send => {
                let r = self.send(ui, None);
                self.report(r)
            }
            CopyCurl => self.copy(ui, true),
            PasteCurl => self.paste(ui),
            Download => ui.show_file_dialog("download", FileDialog::save_file()),
            Layout(vertical) => self.set_layout(ui, vertical),
            Pin => self.change_tab(shell::TabChange::Pin(self.active)),
            Star => {
                let id = &self.pages[self.active].item.id;
                shell::toggle(&mut self.state.stars, id);
                self.saved_dirty = true;
            }
            Reload => {
                let r = self.reload();
                self.report(r)
            }
            View(index) => {
                self.git.full = false;
                self.side = true;
                if self.git.open {
                    self.git.toggle();
                }
                self.view = index;
                self.query.clear();
                self.selection = 0;
                self.git.focus = shortcuts::Scope::Sidebar;
            }
            Git | ShowCommit | Pull | Push | Log | Branch | Stash | Fetch | Remote | CloneRepo
            | HistoryFile | Diff | Source | Rollback | Hunk(_) | DiffFile(_) | RefreshLog => {
                if matches!(
                    action,
                    Git | ShowCommit | Pull | Push | Branch | Stash | Fetch | Remote | CloneRepo
                ) {
                    self.side = true;
                }
                if let Some(path) = self.git.command(ui, action) {
                    self.open_source(ui, &path);
                }
            }
            Sidebar => self.side = !self.side,
            Environment => self.environments(),
            Open => ui.show_file_dialog("project", FileDialog::open_folder()),
            Settings => self.open_settings(ui),
            Form(kind) => self.popup(ui, kind),
            Theme => self.toggle_theme(ui.theme().is_dark()),
        }
    }
}
