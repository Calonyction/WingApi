//! 每个工作区只有一个 Git 任务在执行。刷新合并，切换文件时丢弃过时的差异。
mod branches;
mod dialogs;
mod keyboard;
mod view;
use super::*;
use shortcuts::Scope;
use std::collections::VecDeque;
use wapi_git::{Action, Diff, Log, Refs, Repo, Review, Side, Status};

enum Task {
    Refresh,
    Init,
    Clone(String, PathBuf),
    Stage(Vec<String>, bool),
    Inspect(String, Side),
    Log(Option<String>, usize),
    Files(String),
    Review(Action),
    Apply(Box<Review>),
    Suggest(Vec<String>, String),
}
impl Task {
    fn writes(&self) -> bool {
        matches!(
            self,
            Self::Stage(..) | Self::Init | Self::Clone(..) | Self::Apply(_)
        )
    }
}
enum Answer {
    State(Option<(Status, Refs)>),
    Initialized,
    Updated,
    Cloned(PathBuf),
    Show(Box<Comparison>),
    Log(Log),
    Files(String, Vec<String>),
    Confirm(Box<Review>),
    Done(Action, String),
    Text(String),
}
struct Comparison {
    path: String,
    side: Side,
    diff: Diff,
    left: Vec<String>,
    right: Vec<String>,
    merged: String,
    tab: usize,
    hunks: Vec<usize>,
    hunk: Option<usize>,
    added: usize,
    removed: usize,
}
#[derive(PartialEq, Eq, Clone, Copy, Default)]
enum Prompt {
    #[default]
    None,
    Init,
    Clone,
    Remote,
    Branch,
    Stashes,
    Review,
    Generate,
    Error,
}
#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    pub(super) log_open: bool,
    pub(super) full: bool,
    pub(super) active: bool,
    pub(super) changes_pending: bool,
    pub(super) clone_path: Option<PathBuf>,
    pub(super) toast: String,
    root: PathBuf,
    ready: bool,
    found: bool,
    status: Status,
    refs: Refs,
    remote: String,
    picker: branches::Picker,
    hidden: BTreeSet<usize>,
    skip: BTreeSet<String>,
    names: std::collections::HashMap<String, String>,
    rows: Vec<(usize, Option<usize>)>,
    compare: Option<Box<Comparison>>,
    log: Log,
    log_path: Option<String>,
    limit: usize,
    files: Vec<String>,
    selected: String,
    prompt: Prompt,
    review: Option<Box<Review>>,
    text: String,
    extra: String,
    error: String,
    message: String,
    queue: VecDeque<Task>,
    active_task: Option<(bool, Receiver<Result<Answer>>)>,
    changed: bool,
    pending_sync: Option<commands::Action>,
    pub(super) focus: Scope,
    focus_message: bool,
    cursor: usize,
    anchor: Option<usize>,
    reveal: bool,
    reveal_log: bool,
    jump: Option<bool>,
    pub(super) filter: Option<Scope>,
    pub(super) query: String,
    pub(super) focus_filter: bool,
    file_cursor: usize,
    log_files: bool,
    pending_diff: bool,
    ignore_inspect: bool,
    drag_height: f32,
    drag: Option<(f32, f32)>,
}
fn work(root: &Path, task: Task) -> Result<Answer> {
    if let Task::Clone(remote, dest) = task {
        return Repo::clone_into(&remote, &dest).map(Answer::Cloned);
    }
    if matches!(task, Task::Init) {
        Repo::init(root)?;
        return Ok(Answer::Initialized);
    }
    if matches!(task, Task::Refresh) && !root.ancestors().any(|p| p.join(".git").exists()) {
        return Ok(Answer::State(None));
    }
    let r = Repo::open(root)?;
    match task {
        Task::Refresh => Ok(Answer::State(Some((r.status()?, r.refs()?)))),
        Task::Stage(paths, stage) => {
            r.stage(&paths, stage)?;
            Ok(Answer::Updated)
        }
        Task::Inspect(path, side) => {
            let diff = r.diff(&path, &side)?;
            let merged = diff.merged.clone();
            let left = diff.left.lines().map(str::to_owned).collect();
            let right = diff.right.lines().map(str::to_owned).collect();
            let tab = if matches!(side, Side::Conflict) { 2 } else { 0 };
            let mut hunks = Vec::new();
            let (mut added, mut removed) = (0, 0);
            for (i, row) in diff.rows.iter().enumerate() {
                if row.changed {
                    if i == 0 || !diff.rows[i - 1].changed {
                        hunks.push(i)
                    }
                    added += usize::from(row.b.is_some());
                    removed += usize::from(row.a.is_some());
                }
            }
            Ok(Answer::Show(Box::new(Comparison {
                hunks,
                hunk: None,
                added,
                removed,
                path,
                side,
                diff,
                left,
                right,
                merged,
                tab,
            })))
        }
        Task::Log(path, n) => r.log(path.as_deref(), n).map(Answer::Log),
        Task::Files(h) => Ok(Answer::Files(h.clone(), r.files(&h)?)),
        Task::Review(action) => r.review(action).map(|v| Answer::Confirm(Box::new(v))),
        Task::Apply(review) => {
            let action = review.action.clone();
            r.apply(*review).map(|s| Answer::Done(action, s))
        }
        Task::Suggest(paths, model) => suggest(&r, paths, &model, 11434).map(Answer::Text),
        _ => unreachable!(),
    }
}

// 只向回环模型提供文件类别、动作和数量。接口地址、文件名、正文和变量留在本机。
fn suggest(repo: &Repo, paths: Vec<String>, model: &str, port: u16) -> Result<String> {
    if model.to_ascii_lowercase().contains("cloud") {
        return Err("请指定已安装的本地 Ollama 模型".into());
    }
    let paths: BTreeSet<_> = paths.into_iter().collect();
    let mut counts = std::collections::BTreeMap::new();
    for entry in repo.status()?.staged {
        if paths.contains(&entry.path) {
            let kind = match entry.path.split('/').next() {
                Some("services") => "接口",
                Some("cases") => "用例",
                Some("models") => "模型",
                Some("docs") => "接口文档",
                _ => "项目配置",
            };
            *counts.entry(format!("{} {kind}", entry.code)).or_insert(0) += 1;
        }
    }
    if counts.is_empty() {
        return Err("请先选择暂存文件".into());
    }
    if model.trim().is_empty() {
        return Ok(counts
            .iter()
            .map(|(name, n)| {
                let (verb, kind) = name.split_once(' ').unwrap();
                let action = match verb {
                    "A" => "新增",
                    "D" => "删除",
                    _ => "修改",
                };
                format!("{action} {n} 个{kind}")
            })
            .collect::<Vec<_>>()
            .join("，"));
    }
    let mut d = Item::new(
        "提交说明",
        "POST",
        &format!("http://127.0.0.1:{port}/api/generate"),
    );
    d.request.mode = "json".into();
    d.request.body=json!({"model":model.trim(),"stream":false,"think":false,"prompt":format!("根据以下 Git 变更统计写一行准确的简体中文提交标题，只输出标题，不推测业务。{counts:?}")}).to_string();
    let plan = prepare(&Manifest::new("Wapi"), &d, &Context::default())?;
    let (_cancel, token) = wapi_app::cancellation();
    let reply = execute(plan, token, false, None, |_| {})
        .map_err(|_| "无法连接本机 Ollama，请检查服务或手动填写提交说明")?;
    let data: Value = serde_json::from_str(&reply.body).map_err(|_| "本机模型响应格式错误")?;
    let text = data["response"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("本机模型不可用，请核对模型名")?;
    Ok(text.lines().next().unwrap().chars().take(150).collect())
}

impl Panel {
    fn queue(&mut self, t: Task) {
        if matches!(
            t,
            Task::Refresh | Task::Inspect(..) | Task::Log(..) | Task::Files(..)
        ) {
            self.queue
                .retain(|old| std::mem::discriminant(old) != std::mem::discriminant(&t));
        }
        if self.conflict_edited()
            && matches!(&t,Task::Review(a) if !matches!(a,Action::Resolve{..}|Action::Abort))
        {
            self.fail(tr("请先保存当前冲突解决结果，或还原编辑"));
            return;
        }
        self.queue.push_back(t)
    }
    pub(super) fn recovery(root: PathBuf) -> Self {
        let mut panel = Self {
            root,
            ..Self::default()
        };
        panel.toggle();
        panel
    }
    pub(super) fn refresh(&mut self) {
        if self.open || self.log_open || self.active || self.picker.open {
            self.queue(Task::Refresh)
        }
    }
    pub(super) fn writing(&self) -> bool {
        self.active_task.as_ref().is_some_and(|a| a.0) || self.queue.iter().any(Task::writes)
    }
    pub(super) fn toggle(&mut self) {
        self.close_filter();
        self.open = !self.open;
        self.focus = if self.open {
            Scope::Changes
        } else {
            Scope::Request
        };
        self.focus_message = false;
        if self.open {
            self.refresh()
        } else {
            self.leave_diff();
        }
    }
    pub(super) fn toggle_log(&mut self) {
        if self.log_open {
            if self.filter == Some(Scope::Log) {
                self.close_filter();
            }
            self.pending_diff = false;
            self.log_open = false;
            self.focus = if self.active {
                Scope::Diff
            } else {
                Scope::Request
            };
            self.full = false
        } else {
            self.history(None)
        }
    }
    fn history(&mut self, path: Option<String>) {
        self.log_open = true;
        self.focus = Scope::Log;
        self.clear_commit();
        self.log_path = path;
        self.limit = 100;
        self.log = Log::default();
        if !self.ready {
            self.refresh()
        }
        self.queue(Task::Log(self.log_path.clone(), self.limit))
    }
    fn rebuild(&mut self) {
        self.rows.clear();
        let query = self.query.to_lowercase();
        for (group, items) in [
            &self.status.conflicts,
            &self.status.staged,
            &self.status.changes,
        ]
        .iter()
        .enumerate()
        {
            if !items.is_empty() {
                self.rows.push((group, None));
                if !self.hidden.contains(&group) {
                    self.rows.extend(
                        items
                            .iter()
                            .enumerate()
                            .filter(|(_, e)| {
                                self.filter != Some(Scope::Changes)
                                    || self.query.is_empty()
                                    || e.path.to_lowercase().contains(&query)
                                    || self
                                        .names
                                        .get(&e.path)
                                        .is_some_and(|n| n.to_lowercase().contains(&query))
                            })
                            .map(|(i, _)| (group, Some(i))),
                    )
                }
            }
        }
        self.anchor = None;
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
        if self.rows.get(self.cursor).is_some_and(|r| r.1.is_none()) {
            self.cursor = self.rows.iter().position(|r| r.1.is_some()).unwrap_or(0);
        }
        if !self.skip.is_empty() {
            let staged: BTreeSet<_> = self.status.staged.iter().map(|e| &e.path).collect();
            self.skip.retain(|p| staged.contains(p));
        }
    }
    fn fail(&mut self, e: impl Into<String>) {
        self.error = e.into();
        self.review = None;
        self.prompt = Prompt::Error;
    }
    fn after(&mut self) {
        self.changes_pending = true;
        self.queue(Task::Refresh);
        if self.log_open {
            self.queue(Task::Log(self.log_path.clone(), self.limit))
        }
    }
    fn received(&mut self, a: Answer, ws: Option<&Workspace>) {
        match a {
            Answer::State(data) => {
                self.ready = true;
                self.found = data.is_some();
                let (status, refs) = data.unwrap_or_default();
                if !refs.remotes.contains(&self.remote)
                    || (status.branch != self.status.branch && !status.upstream.is_empty())
                {
                    self.remote = refs
                        .remotes
                        .iter()
                        .find(|s| status.upstream.starts_with(&format!("{s}/")))
                        .or_else(|| refs.remotes.iter().find(|s| s.as_str() == "origin"))
                        .or_else(|| refs.remotes.first())
                        .cloned()
                        .unwrap_or_default()
                }
                if let Some(action) = self.pending_sync.take() {
                    self.sync(action);
                }
                let moved = status.head != self.status.head || status.branch != self.status.branch;
                if let Some(ws) = ws {
                    self.names = ws
                        .items
                        .iter()
                        .filter_map(|item| {
                            Some((
                                ws.item_path(&item.id)?.to_str()?.to_owned(),
                                item.name.clone(),
                            ))
                        })
                        .collect();
                    let docs: std::collections::HashMap<_, _> = status.changes.iter()
                        .chain(&status.staged)
                        .chain(&status.conflicts)
                        .filter_map(|change| {
                            let id = change.path.strip_prefix("docs/api/")?.strip_suffix(".md")?;
                            Some((id, &change.path))
                        })
                        .collect();
                    if !docs.is_empty() {
                        for item in &ws.items {
                            if let Some(&path) = docs.get(item.id.as_str()) {
                                self.names.insert(path.clone(), format!("{} · {}", item.name, tr("文档")));
                            }
                        }
                    }
                }
                self.status = status;
                self.refs = refs;
                self.rebuild();
                if moved {
                    self.skip.clear();
                    if self.log_open {
                        self.queue(Task::Log(self.log_path.clone(), self.limit))
                    }
                }
                if self.active
                    && let Some(c) = &self.compare
                    && !matches!(c.side, Side::History(_) | Side::Conflict)
                {
                    let group = if c.side == Side::Staged {
                        &self.status.staged
                    } else {
                        &self.status.changes
                    };
                    if group.iter().any(|e| e.path == c.path) {
                        self.queue(Task::Inspect(c.path.clone(), c.side.clone()))
                    } else {
                        self.active = false;
                        self.compare = None
                    }
                }
            }
            Answer::Initialized => self.after(),
            Answer::Updated => self.queue(Task::Refresh),
            Answer::Cloned(path) => self.clone_path = Some(path),
            Answer::Show(c) => {
                if !self.ignore_inspect
                    && !self.queue.iter().any(|t| matches!(t, Task::Inspect(..)))
                {
                    self.compare = Some(c);
                    self.active = true;
                }
            }
            Answer::Log(log) => {
                if !self.queue.iter().any(|t| matches!(t, Task::Log(..))) {
                    self.log = log
                }
            }
            Answer::Files(hash, files) => {
                if self.selected == hash {
                    self.files = files;
                    if std::mem::take(&mut self.pending_diff) {
                        self.show_log_diff();
                    }
                }
            }
            Answer::Confirm(review) => {
                self.review = Some(review);
                self.prompt = Prompt::Review
            }
            Answer::Done(action, result) => {
                self.toast = result.lines().next().unwrap_or(tr("操作完成")).to_string();
                self.active = false;
                self.compare = None;
                self.after();
                match action {
                    Action::Commit { push, message, .. } => {
                        if self.message == message {
                            self.message.clear();
                        }
                        self.skip.clear();
                        if push {
                            self.push()
                        }
                    }
                    Action::Pull(_) => self.queue(Task::Review(Action::Merge(result))),
                    Action::Remote(name, _) => self.remote = name,
                    _ => {}
                }
            }
            Answer::Text(s) => {
                if self.message.trim().is_empty() {
                    self.message = s
                } else {
                    self.message.push('\n');
                    self.message.push_str(&s)
                }
            }
        }
    }
    pub(super) fn poll(&mut self, ui: &mut Ui<'_>, ws: Option<&Workspace>, importing: bool) {
        if self.root.as_os_str().is_empty()
            && let Some(ws) = ws
        {
            self.root = ws.root.clone()
        }
        if let Some((writes, rx)) = &self.active_task {
            let writes = *writes;
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.fail(tr("Git 任务中断")),
                Ok(Ok(answer)) => self.received(answer, ws),
                Ok(Err(e)) => {
                    if writes {
                        self.after()
                    }
                    self.pending_sync = None;
                    self.fail(e)
                }
            }
            self.active_task = None;
        }
        if self.changed && self.prompt == Prompt::None {
            self.changed = false;
            self.refresh()
        }
        if importing || self.prompt != Prompt::None {
            return;
        }
        if let Some(task) = self.queue.pop_front() {
            let (tx, rx) = mpsc::channel();
            let root = self.root.clone();
            let wake = ui.waker();
            let writes = task.writes();
            let spawn = std::thread::Builder::new()
                .name("wapi-git".into())
                .spawn(move || {
                    let _ = tx.send(work(&root, task));
                    wake.wake()
                });
            match spawn {
                Ok(_) => self.active_task = Some((writes, rx)),
                Err(e) => self.fail(e.to_string()),
            }
        }
    }
    pub(super) fn recovering(&mut self, ui: &mut Ui<'_>) -> bool {
        self.poll(ui, None, false);
        let mut retry = false;
        let keys = shortcuts::Shortcuts::default();
        ui.column().fill().children(|ui| {
            ui.row().fill().gap(MARGIN).children(|ui| {
                self.open = true;
                ui.column()
                    .h_fill()
                    .w(SIDE)
                    .children(|ui| self.sidebar(ui, &keys));
                ui.column().fill().children(|ui| {
                    if self.active {
                        self.compare(ui, SIDE, &keys)
                    } else {
                        ui.heading(tr("Git 冲突恢复"));
                        ui.text(tr("选择左侧的冲突文件，完成合并或中止后重新加载项目。"))
                            .muted();
                        if ui
                            .button(tr("重新加载项目"))
                            .disabled(self.writing())
                            .clicked()
                        {
                            retry = true
                        }
                    }
                });
            });
            self.bottom(ui, &keys, self.modal());
        });
        self.dialog(ui);
        retry || !self.open
    }
    pub(super) fn changed(&mut self) {
        self.changed = true
    }
    fn chosen(&self) -> Vec<String> {
        self.status
            .staged
            .iter()
            .filter(|i| !self.skip.contains(&i.path))
            .map(|i| i.path.clone())
            .collect()
    }
    pub(super) fn commit(&mut self, push: bool) {
        if self.chosen().is_empty() {
            self.fail(tr("请先用 + 暂存文件，并勾选要提交的内容"));
            return;
        }
        self.queue(Task::Review(Action::Commit {
            paths: self.chosen(),
            message: self.message.clone(),
            push,
        }))
    }
    fn sync(&mut self, cmd: commands::Action) {
        if !self.ready {
            self.pending_sync = Some(cmd);
            self.refresh();
            return;
        }
        let remote = self.remote.clone();
        self.queue(Task::Review(match cmd {
            commands::Action::Pull => Action::Pull(remote),
            commands::Action::Fetch => Action::Fetch(remote),
            _ => Action::Push(remote),
        }))
    }
    pub(super) fn push(&mut self) {
        self.sync(commands::Action::Push)
    }
    fn pull(&mut self) {
        self.sync(commands::Action::Pull)
    }
    pub(super) fn modal(&self) -> bool {
        self.prompt != Prompt::None
    }
    pub(super) fn leave_diff(&mut self) {
        if self.filter == Some(Scope::Diff) {
            self.close_filter();
        }
        self.pending_diff = false;
        self.ignore_inspect = true;
        self.queue.retain(|task| !matches!(task, Task::Inspect(..)));
        if self.focus == Scope::Diff {
            self.focus = if self.open {
                Scope::Changes
            } else {
                Scope::Request
            };
        }
        self.active = false
    }
    pub(super) fn conflict_edited(&self) -> bool {
        self.compare
            .as_ref()
            .is_some_and(|c| c.side == Side::Conflict && c.merged != c.diff.merged)
    }
}
#[cfg(test)]
impl Panel {
    pub(super) fn settled(&self) -> bool {
        self.active_task.is_none() && (self.queue.is_empty() || self.modal())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    #[test]
    fn local_model_gets_counts_only() {
        let dir = std::env::temp_dir().join(id("wapi_commit"));
        let mut ws = Workspace::create(&dir, "示例").unwrap();
        let mut d = Item::new("私有请求", "GET", "/private-url");
        d.service = ws.manifest.services[0].id.clone();
        ws.save(&d).unwrap();
        let repo = Repo::init(&dir).unwrap();
        let path = ws.item_path(&d.id).unwrap().to_str().unwrap().to_owned();
        repo.stage(std::slice::from_ref(&path), true).unwrap();
        assert_eq!(
            suggest(&repo, vec![path.clone()], "", 0).unwrap(),
            "新增 1 个接口"
        );
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut body = vec![];
            let mut buf = [0; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap();
                assert!(n > 0);
                body.extend_from_slice(&buf[..n]);
                if body.last() == Some(&b'}') {
                    break;
                }
            }
            let content = String::from_utf8(body).unwrap();
            assert!(content.starts_with("POST /api/generate "));
            assert!(
                content.contains("A 接口")
                    && !content.contains("私有")
                    && !content.contains("private-url")
                    && !content.contains(&d.id)
            );
            let response = r#"{"response":"新增一个接口"}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        });
        assert_eq!(
            suggest(&repo, vec![path], "test-model", port).unwrap(),
            "新增一个接口"
        );
        handle.join().unwrap();
        assert!(repo.status().unwrap().head.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
