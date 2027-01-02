//! 本地项目桌面。草稿与已保存的接口独立，后台结果按标签归属回传。
mod ai;
#[cfg(target_os = "macos")]
mod app_menu;
mod autosave;
mod certs;
mod changes;
mod commands;
mod dialogs;
mod docs;
mod editor;
mod extensions;
mod testing;
mod imports;
mod tools;
mod forms;
mod git;
mod mock;
mod missing;
mod preferences;
mod protocols;
mod proxy_settings;
mod runner;
use crate::language::{english, notice, tr};
use autosave::Schedule;
use preferences::{MIN_SIDE_BY_SIDE, Preferences};
mod shell;
mod shortcuts;
mod sidebar;
mod steps;
#[cfg(test)]
mod tests;
mod trace;
mod updates;
mod variables;
use super::{App, Key, Session, Shortcut, Studio, Ui, panels, theme::*};
use cpui::{Appearance, FileDialog, IconName as I, Waker};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};
use wingapi_app::{Cancel, api::*, curl};

pub(super) struct Desktop {
    lab: Studio,
    desk: Result<Desk>,
    recovery: Option<Box<git::Panel>>,
    failed_root: Option<PathBuf>,
    laboratory: bool,
    quit: bool,
}
impl Desktop {
    pub(super) fn new(lab: Studio) -> Self {
        let mut failed_root = None;
        let desk = Session::directory()
            .ok_or_else(|| tr("找不到用户目录").to_string())
            .and_then(|dir| {
                let last = std::fs::read_to_string(dir.join("last-folder"))
                    .ok()
                    .map(PathBuf::from)
                    .filter(|p| p.join("wingapi.yaml").is_file());
                let root = last.unwrap_or_else(|| dir.join("Projects/Default"));
                let workspace = if root.join("wingapi.yaml").exists() {
                    Workspace::open_indexed(&root, &dir)
                        .inspect_err(|_| failed_root = Some(root.clone()))?
                } else {
                    Workspace::create(&root, "本地工作区")?
                };
                Ok(Desk::load(workspace, dir))
            });
        let laboratory = cfg!(debug_assertions) && lab.restore.is_some();
        Self {
            lab,
            desk,
            failed_root,
            recovery: None,
            laboratory,
            quit: false,
        }
    }
}
impl App for Desktop {
    fn close_requested(&mut self, _: cpui::Window) -> bool {
        if self
            .recovery
            .as_ref()
            .is_some_and(|r| r.writing() || r.conflict_edited())
        {
            return false;
        }
        if self.desk.as_ref().is_ok_and(|d| {
            d.importing.is_some() || d.git.writing() || d.vault.busy() || d.cert_busy()
        }) {
            return false;
        }
        if let Ok(d) = &mut self.desk {
            d.flush_saves(None);
            if d.preferences.auto_save
                && d.writable().is_ok()
                && d.library.flush(&d.ws)
            {
                d.git.changed();
            }
            if d.saved_dirty {
                d.persist()
            }
        }
        self.quit = self.desk.as_ref().is_ok_and(|s| {
            s.shared.as_ref().is_some_and(|v| v.dirty)
                || s.variables.as_ref().is_some_and(|v| v.dirty)
                || s.git.conflict_edited()
                || s.library.dirty()
                || s.pages.iter().any(|p| p.has_edits() || p.job.is_some())
        });
        !self.quit
    }
    fn ui(&mut self, ui: &mut Ui<'_>) {
        #[cfg(target_os = "macos")]
        if ui.shortcut_pressed(Shortcut::command('m')) {
            ui.minimize_window();
        }
        if std::mem::take(&mut self.quit) {
            ui.open_dialog("quit")
        }
        if ui
            .alert_dialog("quit", tr("有未保存的请求或运行任务，仍要退出吗？"))
            .confirm(tr("放弃并退出"))
            .danger()
            .confirmed()
        {
            if let Ok(d) = &mut self.desk {
                d.library = Default::default();
                for p in &mut d.pages {
                    p.doc = None;
                    p.dirty = false
                }
                d.persist()
            }
            ui.quit();
            return;
        }
        if self.laboratory {
            ui.key("lab", |ui| self.lab.ui(ui));
            if std::mem::take(&mut self.lab.back) {
                self.laboratory = false
            }
            return;
        }
        match &mut self.desk {
            Ok(d) => {
                ui.key("personal", |ui| d.render(ui));
                self.laboratory = std::mem::take(&mut d.lab);
                if d.updates.poll(ui, d.preferences.check_updates) {
                    self.install_update(ui);
                }
            }
            Err(err) => {
                if let Some(panel) = &mut self.recovery {
                    if panel.recovering(ui) && !panel.writing() && !panel.conflict_edited() {
                        self.recovery = None;
                        if let Some(path) = &self.failed_root
                            && let Some(dir) = Session::directory()
                        {
                            self.desk =
                                Workspace::open_indexed(path, &dir).map(|ws| Desk::load(ws, dir));
                        }
                    }
                    return;
                }
                let mut retry = false;
                ui.column().fill().center().gap(14).children(|ui| {
                    ui.heading(tr("项目打开失败"));
                    ui.text(notice(&*err));
                    retry = ui.button(tr("重试")).clicked();
                    if let Some(path) = &self.failed_root
                        && ui.button(tr("处理 Git 冲突")).clicked()
                    {
                        self.recovery = Some(Box::new(git::Panel::recovery(path.clone())))
                    }
                    if ui.button(tr("选择其他工作区")).clicked() {
                        ui.show_file_dialog("another", FileDialog::open_folder())
                    }
                });
                if retry {
                    self.desk = Desktop::new(Studio::new(None)).desk
                }
                if let Some([path]) = ui.file_dialog_result("another")
                    && let Some(dir) = Session::directory()
                {
                    self.failed_root = Some(path.clone());
                    self.desk = Workspace::open_indexed(path, &dir).map(|ws| Desk::load(ws, dir));
                }
            }
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    tabs: Vec<String>,
    active: String,
    stars: BTreeSet<String>,
    pins: BTreeSet<String>,
    recent: Vec<String>,
    history: Vec<Value>,
    drafts: Vec<Item>,
    environment: String,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    disabled_cookie_envs: BTreeSet<String>,
}
enum Update {
    Chunk(Response),
    End(Result<(Response, Box<wingapi_app::hooks::Report>, editor::body::Parsed)>),
}
struct Job {
    cancel: Option<Cancel>,
    rx: Receiver<Update>,
    snapshot: Item,
}
struct Page {
    capture_draft: bool,
    deferred: bool,
    item: Item,
    dirty: bool,
    schedule: Schedule,
    job: Option<Job>,
    res: Option<Response>,
    error: String,
    doc: Option<Box<docs::Editor>>,
    panel: usize,
    mock_draft: Option<Box<mock::Draft>>,
    after: bool,
    output: usize,
    body_mode: usize,
    editing_relative_path: bool,
    paths_open: bool,
    checks_open: bool,
    rule_json: bool,
    invalid_checks: std::collections::BTreeMap<usize, String>,
    rule_text: String,
    time: String,
    find: String,
    pretty: String,
    tree: Option<Arc<Value>>,
    view: Box<editor::body::View>,
    base: Option<editor::body::Base>,
    folded: BTreeSet<String>,
    chosen_files: BTreeSet<String>,
    sent: bool,
    console: Option<Box<editor::Console>>,
    visual: String,
    step_open: [Option<usize>; 2],
}
impl Page {
    fn has_edits(&self) -> bool {
        self.dirty || self.doc_dirty() || self.mock_dirty()
    }
    fn deferred(item: Item) -> Self {
        let mut p = Self::new(item);
        p.deferred = true;
        p
    }
    fn new(item: Item) -> Self {
        let rule_text = serde_json::to_string_pretty(&item.assert).unwrap_or_default();
        let time = item.request.timeout_ms.to_string();
        let panel = if !item.request.body.is_empty() || !item.request.mode.is_empty() {
            2
        } else {
            0
        };
        Self {
            editing_relative_path: false,
            paths_open: !item.request.params.is_empty(),
            checks_open: false,
            rule_json: false,
            invalid_checks: Default::default(),
            item,
            capture_draft: false,
            deferred: false,
            dirty: false,
            schedule: Schedule::Idle,
            job: None,
            res: None,
            error: String::new(),
            doc: None,
            panel,
            mock_draft: None,
            after: false,
            output: 0,
            body_mode: 0,
            rule_text,
            time,
            find: String::new(),
            pretty: String::new(),
            tree: None,
            view: Box::default(),
            base: None,
            folded: BTreeSet::new(),
            chosen_files: BTreeSet::new(),
            sent: false,
            console: None,
            visual: String::new(),
            step_open: [None, None],
        }
    }
    fn edits(&self) -> Result<Item> {
        if self.deferred {
            return Err(tr("未能读取标签，请重新加载项目").into());
        }
        if !self.invalid_checks.is_empty() {
            return Err(tr("请检查断言值的类型").into());
        }
        let mut d = self.item.clone();
        d.assert = serde_json::from_str(&self.rule_text)
            .map_err(|e| translated!("断言格式错误 {e}", "Invalid assertion · {e}"))?;
        d.request.timeout_ms = self.time.parse().map_err(|_| tr("超时请填写毫秒数"))?;
        Ok(d)
    }
    fn start(&mut self, mut plan: Plan, wake: Waker, output: Option<PathBuf>) -> Result<()> {
        if self.job.is_some() {
            return Err(tr("该请求正在运行").into());
        }
        let h = &plan.http;
        if h.mode == "file" && !self.chosen_files.contains(&h.body)
            || h.parts
                .iter()
                .any(|f| f.enabled && f.kind == "file" && !self.chosen_files.contains(&f.value))
        {
            return Err(tr("需在当前标签重新选择上传文件").into());
        }
        let mut snapshot = sanitize(&self.edits()?);
        snapshot.hooks = Hooks::default();
        snapshot.responses.clear();
        snapshot.examples.clear();
        snapshot.request_schema = Value::Null;
        snapshot.assert.clear();
        snapshot.description.clear();
        snapshot.query.clear();
        snapshot.request.body.clear();
        snapshot.request.parts.clear();
        snapshot.request.headers.retain(|f| !secret(&f.name));
        snapshot.request.cookies.clear();
        plan.page_large_text(tempfile::tempfile);
        let mode = self.output;
        let (tx, rx) = mpsc::sync_channel(2);
        let (cancel, token) = wingapi_app::cancellation();
        std::thread::Builder::new()
            .name("wingapi-http".into())
            .spawn(move || {
                let result = execute_run_view(plan, token, true, output, |out| {
                    if tx.try_send(Update::Chunk(out.clone())).is_ok() {
                        wake.wake();
                    }
                })
                .map(|(out, report, parsed)| {
                    let data = editor::body::Parsed::new(&out, parsed.map(Arc::new), mode);
                    (out, Box::new(report), data)
                });
                if tx.send(Update::End(result)).is_ok() {
                    wake.wake();
                }
            })
            .map_err(|e| e.to_string())?;
        self.job = Some(Job {
            cancel: Some(cancel),
            rx,
            snapshot,
        });
        self.res = None;
        self.error.clear();
        self.pretty = String::new();
        self.tree = None;
        *self.view = Default::default();
        self.folded.clear();
        self.console = None;
        self.visual = String::new();
        self.sent = true;
        Ok(())
    }
    fn stop(&mut self) {
        if let Some(cancel) = self.job.as_mut().and_then(|j| j.cancel.take()) {
            cancel.stop()
        }
    }
    fn poll(&mut self) -> Option<(Value, wingapi_app::hooks::Report)> {
        loop {
            let msg = self.job.as_ref()?.rx.try_recv();
            match msg {
                Ok(Update::Chunk(res)) => {
                    self.view.invalidate();
                    self.res = Some(res);
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    self.error = tr("后台请求中断").into();
                    self.job = None;
                    return None;
                }
                Ok(Update::End(result)) => {
                    let job = self.job.take()?;
                    let mut status = wingapi_app::hooks::Report::default();
                    let record = match result {
                        Ok((out, report, data)) => {
                            if job.cancel.is_some() && job.snapshot.id == self.item.id {
                                status = *report;
                            } else {
                                status
                                    .lines
                                    .push(tr("请求已取消或已切换，保留原变量").into());
                            }
                            let info = summary(&out);
                            self.view.install(data, &mut self.pretty, &mut self.tree);
                            self.res = Some(out);
                            info
                        }
                        Err(e) => {
                            self.error = e;
                            json!({"id":id("run"),"status":"失败"})
                        }
                    };
                    return Some((json!({"run":record,"request":job.snapshot}), status));
                }
            }
        }
    }
}

#[derive(PartialEq, Clone, Copy, Default)]
enum Popup {
    #[default]
    None,
    Import,
    Collection,
    Save,
    Settings,
    Ai,
    Confirm,
    SaveCase,
    EditCollection,
    EditFolder,
    NewProject,
    Metadata,
}
enum Preview {
    Curl(String),
    Report(String, Box<Batch>),
}
#[derive(Default)]
struct Form {
    parsing: Option<Receiver<Result<Preview>>>,
    kind: Popup,
    fields: Option<forms::Fields>,
    vars: Option<variables::Scoped>,
    ai: ai::Setup,
    cli_command: String,
    text: String,
    name: String,
    folder: String,
    col: String,
    info: String,
    error: String,
    batch: Option<Batch>,
    bound: bool,
    include_steps: bool,
    imports: imports::Options,
    case_parent: Option<(String, String)>,
    focus_name: bool,
}
struct ImportTask {
    local: wingapi_app::hooks::LocalValues,
    rx: Receiver<Result<Workspace>>,
    count: usize,
    origin: String,
}
struct Desk {
    shared: Option<steps::Shared>,
    preparing: Option<runner::Prepare>,
    missing: Option<Box<missing::Prompt>>,
    variables: Option<variables::Editor>,
    vault: variables::Vault,
    git: git::Panel,
    watcher: Option<Option<changes::Changes>>,
    head_check: Option<std::time::Instant>,
    checkpoint: Option<std::time::Instant>,
    scan_pending: bool,
    scan: Option<Receiver<Result<Workspace>>>,
    external_error: String,
    focused: bool,
    importing: Option<ImportTask>,
    saving: Option<autosave::Task>,
    close_failed: Option<(BTreeSet<String>, String)>,
    ws: Workspace,
    dir: PathBuf,
    session_path: PathBuf,
    state: State,
    ctx: Context,
    protocols: Option<Box<protocols::Panel>>,
    library: docs::Library,
    documentation: docs::Panel,
    extensions: extensions::Extensions,
    testing: Option<Box<testing::Panel>>,
    mock: Option<Box<mock::Panel>>,
    local_mock: bool,
    sessions: tools::Sessions,
    tool: Option<Box<tools::Dialog>>,
    pages: Vec<Page>,
    active: usize,
    closed: Vec<Page>,
    saved_dirty: bool,
    dialog: Form,
    commands: commands::Palette,
    focus_url: bool,
    focus_response: bool,
    completion: trace::Completion,
    shortcuts: shortcuts::Shortcuts,
    settings_panel: Option<preferences::Panel>,
    query: String,
    focus: bool,
    view: usize,
    selection: usize,
    collapsed: BTreeSet<String>,
    sidebar: sidebar::Sidebar,
    reveal: bool,
    side: bool,
    certs: Option<Box<certs::Manager>>,
    ssl_curl: Option<Box<certs::SslCurl>>,
    preferences: Preferences,
    updates: updates::Updates,
    preferences_dirty: bool,
    message: String,
    lab: bool,
    composing: bool,
    pending: Option<(Plan, Option<PathBuf>, String)>,
    file_field: Option<(String, Option<usize>)>,
}
impl Desk {
    fn load(mut ws: Workspace, dir: PathBuf) -> Self {
        Self::normalize_temporary(&mut ws);
        let preferences = Preferences::load(&dir);
        let shortcuts = shortcuts::Shortcuts::load(&dir);
        let session_path = dir.join(format!("session-{}.json", ws.local_key()));
        let legacy = dir.join(format!("session-{}.json", ws.manifest.id));
        let mut state: State = read_text(
            if !session_path.exists() && dir.join("Projects/Default") == ws.root {
                &legacy
            } else {
                &session_path
            },
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
        let mut pages = vec![];
        let mut active = 0;
        for key in &state.tabs {
            if let Ok(it) = ws.find(key)
                && !it.deleted
            {
                if *key == state.active {
                    active = pages.len()
                }
                pages.push(Page::deferred(it.clone()))
            }
        }
        if let Some(p) = pages.get_mut(active) {
            match ws.resolve_saved(&p.item.id) {
                Ok(it) => *p = Page::new(it),
                Err(e) => p.error = e,
            }
        }
        let mut restored = 0;
        for mut draft in std::mem::take(&mut state.drafts) {
            if draft.service == autosave::LEGACY_TEMP {
                draft.service = Self::temporary(&ws);
            }
            let selected = draft.id == state.active;
            draft.id = id("op");
            draft.kind = "Operation".into();
            draft.operation_ref.clear();
            draft.snapshot = false;
            draft.query.clear();
            if !draft.name.ends_with(" · 恢复") {
                draft.name.push_str(" · 恢复")
            }
            let mut p = Page::new(draft);
            p.dirty = true;
            p.schedule = Schedule::Manual;
            if selected {
                active = pages.len()
            }
            pages.push(p);
            restored += 1;
        }
        if pages.is_empty() {
            pages.push(Page::new(Self::blank(&ws, preferences.timeout_ms)))
        }
        active = state.restore_pins(&mut pages, active);
        if !ws.manifest.environments.contains_key(&state.environment) {
            state.environment.clear()
        }
        let ctx = Context {
            proxies: proxy_settings::load(&dir, &ws),
            environment: state.environment.clone(),
            ..Default::default()
        };
        let mut collapsed = BTreeSet::new();
        sidebar::collapse_cases(&ws, 0, &mut collapsed);
        let message = atomic(&dir.join("last-folder"), &ws.root.to_string_lossy())
            .and_then(|_| commands::remember_project(&dir, &ws))
            .err()
            .unwrap_or_default();
        Self {
            shared: None,
            preparing: None,
            missing: None,
            variables: None,
            vault: variables::Vault::open(&ws, &dir),
            ws,
            git: git::Panel::default(),
            watcher: None,
            scan_pending: false,
            scan: None,
            focused: true,
            external_error: String::new(),
            head_check: None,
            checkpoint: None,
            importing: None,
            saving: None,
            close_failed: None,
            dir,
            session_path,
            sessions: tools::Sessions::restore(&state.disabled_cookie_envs),
            state,
            ctx,
            protocols: None,
            library: Default::default(),
            documentation: Default::default(),
            extensions: Default::default(),
            testing: None,
            mock: None,
            local_mock: false,
            tool: None,
            pages,
            active,
            closed: vec![],
            saved_dirty: false,
            dialog: Form::default(),
            query: String::new(),
            focus: false,
            commands: commands::Palette::default(),
            focus_url: false,
            focus_response: false,
            completion: trace::Completion::default(),
            shortcuts,
            settings_panel: None,
            view: 0,
            selection: 0,
            collapsed,
            sidebar: sidebar::Sidebar::default(),
            reveal: false,
            side: true,
            preferences,
            updates: Default::default(),
            certs: None,
            ssl_curl: None,
            preferences_dirty: false,
            message: if restored > 0 {
                translated!(
                    "已恢复 {restored} 条脱敏草稿，请核对正文和凭据",
                    "Recovered {restored} redacted drafts. Check bodies and credentials."
                )
            } else {
                message
            },
            lab: false,
            composing: false,
            pending: None,
            file_field: None,
        }
    }
    fn writable(&self) -> Result<()> {
        if self.saving.is_some() {
            return Err(tr("正在保存接口").into());
        }
        if self.git.writing() {
            return Err(tr("请等待 Git 完成写入").into());
        }
        if !self.external_error.is_empty() {
            return Err(self.external_error.clone());
        }
        if self.importing.is_some() {
            Err(tr("正在导入，请完成后再修改项目文件").into())
        } else {
            Ok(())
        }
    }
    fn start_import(
        &mut self,
        batch: Batch,
        local: wingapi_app::hooks::LocalValues,
        storage: wingapi_app::storage::Storage,
        wake: Waker,
    ) -> Result<()> {
        self.writable()?;
        let count = batch.items.len();
        let (tx, rx) = mpsc::channel();
        // 批量写入和同步文件由后台完成，编辑草稿和查找接口仍可用。
        let mut ws = self.ws.clone();
        let dir = self.dir.clone();
        let check_local =
            !local.values.is_empty() && storage == wingapi_app::storage::Storage::Project;
        std::thread::Builder::new()
            .name("wingapi-import".into())
            .spawn(move || {
                let result = (|| {
                    if check_local {
                        wingapi_app::storage::Store::new(&ws, &dir).prepare_dir()?;
                    }
                    ws.import_variables(batch, storage == wingapi_app::storage::Storage::Shared)
                })()
                .map(|_| {
                    let _ = ws.write_index(&dir);
                    ws
                });
                if tx.send(result).is_ok() {
                    wake.wake()
                }
            })
            .map_err(|e| e.to_string())?;
        self.importing = Some(ImportTask {
            local,
            rx,
            count,
            origin: self.current().item.id.clone(),
        });
        Ok(())
    }
    fn poll_import(&mut self) {
        let Some(task) = self.importing.as_ref() else {
            return;
        };
        let result = match task.rx.try_recv() {
            Ok(v) => v,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(tr("导入任务中断，请重新加载项目").into()),
        };
        let task = self.importing.take().unwrap();
        match result {
            Err(e) => self.message = e,
            Ok(ws) => {
                let first = self.ws.items.len();
                sidebar::collapse_cases(&ws, first, &mut self.collapsed);
                self.scan = None;
                self.ws = ws;
                if !task.local.values.is_empty() {
                    self.ctx.local.overlay(task.local);
                    self.vault.save(&self.ctx.local);
                }
                if task.origin == self.current().item.id
                    && self.query.is_empty()
                    && self.dialog.kind == Popup::None
                    && let Some(d) = self.ws.items.get(first)
                {
                    self.open(d.clone(), false);
                    self.view = 0
                }
                self.message =
                    translated!("导入完成 · {} 条请求", "Imported {} requests", task.count);
            }
        }
    }
    fn blank(ws: &Workspace, timeout_ms: u64) -> Item {
        let mut d = Item::new("新请求", "GET", "");
        d.service = Self::temporary(ws);
        d.request.timeout_ms = timeout_ms;
        d
    }
    fn current(&self) -> &Page {
        &self.pages[self.active]
    }
    fn page(&mut self) -> &mut Page {
        &mut self.pages[self.active]
    }
    fn persist(&mut self) {
        self.checkpoint = None;
        self.state.drafts = self
            .pages
            .iter()
            .filter(|p| p.dirty && !p.capture_draft)
            .map(|p| {
                let mut draft = sanitize(&p.item);
                draft.hooks = Hooks::default();
                draft.description.clear();
                draft.responses.clear();
                draft.examples.clear();
                draft.request_schema = Value::Null;
                draft.assert.clear();
                draft.query.clear();
                if let Ok(ms) = p.time.parse() {
                    draft.request.timeout_ms = ms
                }
                if !draft.request.body.is_empty()
                    && if draft.request.mode == "json" {
                        !jsonc::valid(&draft.request.body)
                    } else {
                        serde_json::from_str::<Value>(&draft.request.body).is_err()
                    }
                {
                    draft.request.body.clear();
                }
                draft
            })
            .collect();
        self.state.active = self.current().item.id.clone();
        self.state.tabs = self.pages.iter().map(|p| p.item.id.clone()).collect();
        self.state.environment = self.ctx.environment.clone();
        self.state.disabled_cookie_envs = self.sessions.disabled_cookie_envs();
        if let Err(e) = atomic(
            &self.session_path,
            &serde_json::to_string(&self.state).unwrap(),
        ) {
            self.message = e
        }
        self.saved_dirty = false
    }
    // 只在切换或请求结束时回收后台响应。固定基准、草稿和仍在接收的响应不受影响。
    fn trim_responses(&mut self) {
        let mut retained = 0;
        let mut candidates = vec![];
        for (i, p) in self.pages.iter_mut().enumerate() {
            if i == self.active || p.job.is_some() {
                continue;
            }
            let Some(r) = &p.res else { continue };
            if p.pretty.len() > 65536 || r.body.len() > 65536 || p.pretty.is_empty() {
                p.pretty = String::new();
                p.tree = None;
                p.view.release();
            }
            let size = (if r.pages.is_some() {
                r.bytes as usize
            } else {
                r.body.capacity()
            }) + p.pretty.capacity()
                + p.visual.capacity()
                + r.stream.as_ref().map_or(0, |s| {
                    s.events
                        .iter()
                        .map(|e| e.data.capacity() + e.id.capacity() + e.name.capacity())
                        .sum::<usize>()
                });
            retained += size;
            candidates.push((i, size));
        }
        const BUDGET: usize = 32 * 1024 * 1024;
        if retained <= BUDGET {
            return;
        }
        candidates.sort_by_key(|&(i, _)| {
            std::cmp::Reverse(
                self.state
                    .recent
                    .iter()
                    .position(|k| k == &self.pages[i].item.id)
                    .unwrap_or(usize::MAX),
            )
        });
        for (i, size) in candidates {
            let page = &mut self.pages[i];
            page.res = None;
            page.tree = None;
            page.pretty = String::new();
            page.visual = String::new();
            *page.view = Default::default();
            page.error = tr("已释放后台响应，重新发送可查看").into();
            retained -= size;
            if retained <= BUDGET {
                break;
            }
        }
    }
    fn go(&mut self, i: usize) {
        self.testing = None;
        self.extensions.leave_capture();
        self.git.close_filter();
        self.git.focus = shortcuts::Scope::Request;
        if i != self.active
            && let Some(previous) = self.pages.get_mut(self.active)
        {
            previous.view.release();
        }
        self.active = i;
        self.trim_responses();
        self.message.clear();
        self.saved_dirty = true;
        let key = self.current().item.id.clone();
        if self.pages[i].deferred {
            match self.ws.resolve_saved(&key) {
                Ok(d) => self.pages[i] = Page::new(d),
                Err(e) => self.pages[i].error = e,
            }
        }
        self.state.recent.retain(|k| k != &key);
        self.state.recent.insert(0, key);
        self.state.recent.truncate(60);
    }
    fn open(&mut self, d: Item, dirty: bool) {
        if let Some(i) = self.pages.iter().position(|p| p.item.id == d.id) {
            self.go(i);
            return;
        }
        let mut p = Page::new(d);
        p.dirty = dirty;
        if self.pages.len() == 1
            && !self.state.pins.contains(&self.current().item.id)
            && !self.current().has_edits()
            && self.current().item.request.path.is_empty()
            && self.current().job.is_none()
        {
            self.pages[0] = p
        } else {
            self.pages.push(p)
        }
        self.go(self.pages.len() - 1)
    }
    fn close(&mut self, i: usize) {
        if self.state.pins.contains(&self.pages[i].item.id) {
            self.message = tr("请先取消固定").into();
            return;
        }
        self.flush_saves(Some(i));
        let p = &self.pages[i];
        let prompt = if p.mock_dirty() {
            tr("Mock 尚未保存，仍要关闭标签吗？")
        } else if p.doc_dirty() {
            tr("文档尚未保存，仍要关闭标签吗？")
        } else if self.preferences.auto_save && p.dirty && p.schedule == Schedule::Failed {
            tr("自动保存失败，仍要关闭标签吗？")
        } else {
            return self.close_pages(&[i]);
        };
        self.close_failed = Some((BTreeSet::from([p.item.id.clone()]), prompt.into()));
    }
    fn tabs_to_close(&self, at: usize, range: commands::TabRange) -> impl Iterator<Item = usize> {
        use commands::TabRange::*;
        self.pages.iter().enumerate().filter_map(move |(i, p)| {
            let matches = match range {
                Others => i != at,
                Left => i < at,
                Right => i > at,
                Saved => !p.has_edits(),
                All => true,
            };
            (matches && !self.state.pins.contains(&p.item.id)).then_some(i)
        })
    }
    fn close_tabs(&mut self, at: usize, range: commands::TabRange) {
        let indices: Vec<_> = self.tabs_to_close(at, range).collect();
        // 先检查整批标签，取消确认时保留所有标签。
        let mut unsaved = 0;
        for &i in &indices {
            if self.pages[i].dirty {
                self.flush_saves(Some(i));
            }
            if self.pages[i].has_edits() {
                unsaved += 1;
            }
        }
        if unsaved == 0 {
            return self.close_pages(&indices);
        }
        let total = indices.len();
        let prompt = if total == 1 {
            translated!(
                "有未保存的更改，仍要关闭标签页吗？",
                "Close this tab and discard unsaved changes?"
            )
        } else {
            translated!(
                "有 {unsaved} 个标签页尚未保存，仍要关闭这 {total} 个标签页吗？",
                "Unsaved changes in {unsaved} of {total} tabs. Close these tabs anyway?"
            )
        };
        // 确认期间项目可能重载，按 ID 找回原来的标签。
        let ids = indices
            .iter()
            .map(|&i| self.pages[i].item.id.clone())
            .collect();
        self.close_failed = Some((ids, prompt));
    }
    fn close_pages(&mut self, indices: &[usize]) {
        if indices.is_empty() {
            return;
        }
        // 从右向左移除，最后只激活一次，避免逐个加载即将关闭的标签。
        for &i in indices.iter().rev() {
            let mut page = self.pages.remove(i);
            page.stop();
            page.console = None;
            self.closed.push(page);
            if i < self.active {
                self.active -= 1;
            }
        }
        self.closed.drain(..self.closed.len().saturating_sub(12));
        if self.pages.is_empty() {
            self.pages.push(Page::new(Self::blank(&self.ws, self.preferences.timeout_ms)))
        }
        self.go(self.active.min(self.pages.len() - 1))
    }
    fn undo_close(&mut self) {
        if let Some(p) = self.closed.pop() {
            if let Some(i) = self.pages.iter().position(|tab| tab.item.id == p.item.id) {
                self.go(i)
            } else {
                self.pages.push(p);
                self.go(self.pages.len() - 1)
            }
        }
    }
    fn paste_curl(&mut self, text: &str) -> Result<()> {
        let mut doc = curl::parse(text)?;
        if self.current().item.request.path.is_empty() && !self.current().dirty {
            doc.service = self.current().item.service.clone();
            doc.folder = self.current().item.folder.clone();
        } else {
            doc.service = Self::temporary(&self.ws);
        }
        if doc.request.auth.kind.is_empty() {
            doc.request.auth.kind = "none".into()
        }
        self.open(doc, true);
        self.message = self.shortcuts.hint(
            commands::Action::Form(Popup::Save),
            "cURL 已解析，尚未发送 · 保存到 Collection",
        );
        Ok(())
    }
    fn plan(&self) -> Result<Plan> {
        if self.local_mock {
            return self.mock_plan();
        }
        let doc = self.current().edits()?;
        prepare(&self.ws.manifest, &doc, &self.ctx)
    }
    fn start_request(&mut self, mut plan: Plan, wake: Waker, out: Option<PathBuf>) -> Result<()> {
        if self.local_mock {
            return Err(tr("环境已切换，请重新发送").into());
        }
        self.sessions.attach(
            &self.ctx.environment,
            &mut plan,
            self.certs.as_deref(),
        )?;
        if let Some(log) = self.extensions.recording() {
            plan.capture(log);
        }
        self.page().start(plan, wake, out)
    }
    fn send(&mut self, ui: &mut Ui<'_>, out: Option<PathBuf>) -> Result<()> {
        if self.preparing.as_ref().is_some_and(|run| run.direct) {
            self.preparing = None;
            return Ok(());
        }
        if self.current().job.is_some() {
            self.page().stop();
            return Ok(());
        }
        self.writable()?;
        self.ws.current("")?;
        self.ws.current(&self.current().item.id)?;
        let active = &self.current().item;
        if active.kind == "Case" && !active.snapshot {
            self.ws.current(&active.operation_ref)?;
            if self.ws.find(&active.operation_ref)?.deleted {
                return Err(tr("绑定接口已移入回收站").into());
            }
        }
        if self.local_mock {
            let plan = self.mock_plan()?;
            return self.page().start(plan, ui.waker(), out);
        }
        if self.vault.unavailable {
            return Err(tr("本地变量不可用，请检查本地文件和钥匙串后重新打开项目").into());
        }
        if self.vault.loading {
            return Err(tr("请等待本地变量加载").into());
        }
        if wingapi_app::hooks::pipeline(&self.ws.manifest, active).active()
            || wingapi_app::postman::vault::referenced(&active.request)
        {
            return self.prepare_steps(ui, out, false);
        }
        let mut missing = vec![];
        let plan = match prepare_interactive(
            &self.ws.manifest,
            &self.current().edits()?,
            &self.ctx,
            false,
            Default::default(),
            Some(&mut missing),
        ) {
            Err(e) if e.starts_with("缺少变量 vault:") => {
                return self.prepare_steps(ui, out, false);
            }
            Err(_) if !missing.is_empty() => {
                return self.prompt_missing(ui, out, missing, false);
            }
            result => result?,
        };
        if plan.http.has_files() {
            let what = tr("包含文件上传，");
            let desc = translated!(
                "{} {}\n{what}请确认实际目标与请求内容。",
                "{} {}\n{what}Check the destination and request before sending.",
                plan.http.method,
                plan.http.path
            );
            self.pending = Some((plan, out, self.current().item.id.clone()));
            self.popup(ui, Popup::Confirm);
            self.dialog.info = desc;
            Ok(())
        } else {
            self.start_request(plan, ui.waker(), out)
        }
    }
    fn report(&mut self, res: Result<()>) {
        if let Err(e) = res {
            self.message = e.clone();
            self.page().error = e
        }
    }
}
