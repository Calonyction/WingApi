//! 项目与 Git 元数据分别通知。暂存区的变化不触发整个项目重载。
use super::*;
use notify::{EventKind, RecursiveMode, Watcher};

pub(super) struct Changes {
    _watcher: notify::RecommendedWatcher,
    rx: Receiver<()>,
    git_rx: Receiver<()>,
}
impl Changes {
    fn start(ws: &Workspace, wake: Waker) -> notify::Result<Self> {
        let root = ws.root.clone();
        let head = ws.git_file().map(Path::to_path_buf);
        let (tx, rx) = mpsc::sync_channel(1);
        let (git_tx, git_rx) = mpsc::sync_channel(1);
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if let Ok(e) = &event
                    && !matches!(e.kind, EventKind::Access(_))
                    && let Some(dir) = head.as_deref().and_then(Path::parent)
                    && e.paths.iter().any(|file| {
                        file.strip_prefix(dir).ok().is_some_and(|p| {
                            p == Path::new("index")
                                || p == Path::new("config")
                                || p == Path::new("packed-refs")
                                || p == Path::new("MERGE_HEAD")
                                || p.starts_with("refs")
                        })
                    })
                    && git_tx.try_send(()).is_ok()
                {
                    wake.wake()
                }
                if let Ok(e) = &event && !matches!(e.kind, EventKind::Access(_))
                    && e.paths.iter().any(|file| file.starts_with(root.join("docs")))
                    && git_tx.try_send(()).is_ok() {
                    wake.wake();
                }
                let changed = match event {
                    Err(_) => true,
                    Ok(event) => {
                        !matches!(event.kind, EventKind::Access(_))
                            && event.paths.iter().any(|path| {
                                head.as_ref() == Some(path)
                                    || path == &root
                                    || path.strip_prefix(&root).ok().is_some_and(|p| {
                                        p == Path::new("wingapi.yaml")
                                            || p.starts_with("services")
                                            || p.starts_with("cases")
                                            || p.starts_with("models")
                                            || p == Path::new(".git/HEAD")
                                    })
                            })
                    }
                };
                if changed && tx.try_send(()).is_ok() {
                    wake.wake()
                }
            })?;
        watcher.watch(&ws.root, RecursiveMode::Recursive)?;
        if let Some(dir) = ws.git_file().and_then(Path::parent)
            && !dir.starts_with(&ws.root)
        {
            watcher.watch(dir, RecursiveMode::NonRecursive)?;
            if dir.join("refs").is_dir() {
                let _ = watcher.watch(&dir.join("refs"), RecursiveMode::Recursive);
            }
        }
        Ok(Self {
            _watcher: watcher,
            rx,
            git_rx,
        })
    }
}
impl Page {
    pub(super) fn detach(&mut self) {
        self.detach_doc();
        self.item.id = id("op");
        self.item.kind = "Operation".into();
        self.item.operation_ref.clear();
        self.item.query.clear();
        self.item.snapshot = false;
        self.item.name.push_str(" · 本地副本");
        self.dirty = true;
        self.schedule = Schedule::Manual;
    }
}
impl Desk {
    pub(super) fn check_changes(&mut self, ui: &mut Ui<'_>) {
        if self.watcher.is_none() {
            self.watcher = Some(Changes::start(&self.ws, ui.waker()).ok());
        }
        let focused = ui.window_focused();
        self.scan_pending |= focused && !self.focused;
        self.focused = focused;
        if self
            .watcher
            .as_ref()
            .and_then(Option::as_ref)
            .is_some_and(|w| w.rx.try_recv().is_ok())
        {
            self.scan_pending = true
        }
        // 防止系统漏报 CLI 写入。活跃时每秒最多检查一次分支、清单、当前请求和绑定的接口。
        let now = ui.input().time.unwrap_or_else(std::time::Instant::now);
        if !self.scan_pending
            && self.scan.is_none()
            && self.head_check.is_none_or(|then| {
                now.saturating_duration_since(then) >= std::time::Duration::from_secs(1)
            })
        {
            self.head_check = Some(now);
            let item = &self.current().item;
            self.scan_pending = self.ws.head_changed()
                || self.ws.file_changed("")
                || self.ws.file_changed(&item.id)
                || (!item.snapshot
                    && !item.operation_ref.is_empty()
                    && self.ws.file_changed(&item.operation_ref));
        }
        if self
            .watcher
            .as_ref()
            .and_then(Option::as_ref)
            .is_some_and(|w| w.git_rx.try_recv().is_ok())
        {
            self.git.changed();
            self.library.refresh = true;
            ui.request_repaint();
        }
        if self.git.writing()
            || self.git.modal()
            || self.importing.is_some()
            || self.saving.is_some()
            || self.preparing.is_some()
            || self.tool.is_some()
            || (self.mock.is_some() && ui.is_dialog_open("mock"))
            || self.dialog.kind != Popup::None
            || self.composing
            || !ui.input().preedit.is_empty()
        {
            return;
        }
        if let Some(rx) = &self.scan {
            let result = match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err(tr("项目读取任务中断").into()),
                Ok(v) => v,
            };
            self.scan = None;
            if !self.scan_pending {
                if let Err(e) = result.and_then(|ws| self.accept_workspace(ws, false)) {
                    self.external_error = e;
                    self.message =
                        tr("磁盘项目暂时不可用，已保留编辑内容。解决冲突后重新加载。").into()
                }
                return;
            }
        }
        if std::mem::take(&mut self.scan_pending) {
            self.git.changed();
            ui.request_repaint();
            let (tx, rx) = mpsc::channel();
            let root = self.ws.root.clone();
            let dir = self.dir.clone();
            let wake = ui.waker();
            match std::thread::Builder::new()
                .name("wingapi-reload".into())
                .spawn(move || {
                    let _ = tx.send(Workspace::open_indexed(&root, &dir));
                    wake.wake()
                }) {
                Ok(_) => self.scan = Some(rx),
                Err(e) => self.external_error = e.to_string(),
            }
        }
    }
    pub(super) fn reload(&mut self) -> Result<()> {
        if self.importing.is_some() || self.saving.is_some() || self.git.writing() {
            return Err(tr("请等待后台操作完成").into());
        }
        self.scan = None;
        let next = Workspace::open_indexed(&self.ws.root, &self.dir)?;
        self.git.changed();
        self.accept_workspace(next, true)
    }
    fn accept_workspace(&mut self, mut next: Workspace, force: bool) -> Result<()> {
        Self::normalize_temporary(&mut next);
        self.external_error.clear();
        if !force && self.ws.same_files(&next) {
            return Ok(());
        }
        let switched = self.ws.branch() != next.branch();
        let different = self.ws.manifest.id != next.manifest.id;
        let old_active = self.current().item.id.clone();
        let mut detached = 0;
        let mut pages = Vec::new();
        let mut active = 0;
        for mut p in std::mem::take(&mut self.pages) {
            let key = p.item.id.clone();
            let stored = self.ws.items.iter().any(|i| i.id == key);
            let changed = (force && !p.dirty && p.job.is_none())
                || switched
                || different
                || !self.ws.version_matches(&next, &key)
                || (!p.item.snapshot
                    && !p.item.operation_ref.is_empty()
                    && !self.ws.version_matches(&next, &p.item.operation_ref));
            if !stored && p.dirty && (different || switched) {
                p.schedule = Schedule::Manual;
            }
            if stored && changed {
                if p.has_edits() || p.job.is_some() {
                    p.detach();
                    if self.state.pins.remove(&key) {
                        self.state.pins.insert(p.item.id.clone());
                    }
                    detached += 1;
                } else {
                    let Ok(raw) = next.find(&key) else { continue };
                    if raw.deleted {
                        continue;
                    }
                    if key == old_active {
                        match next.resolve_saved(&key) {
                            Ok(d) => p = Page::new(d),
                            Err(_) => continue,
                        }
                    } else {
                        p = Page::deferred(raw.clone())
                    }
                }
            }
            if key == old_active {
                active = pages.len()
            }
            pages.push(p)
        }
        // 已关闭的旧标签只能恢复为独立草稿，不能把旧版本写回新分支。
        self.closed.retain_mut(|p| {
            if !p.dirty {
                return false;
            }
            if self.ws.items.iter().any(|i| i.id == p.item.id) {
                p.detach()
            }
            true
        });
        if different {
            self.mock = None;
            self.local_mock = false;
            self.session_path = self.dir.join(format!("session-{}.json", next.local_key()));
            self.state = read_text(&self.session_path)
                .ok()
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default();
            self.ctx = Context { proxies: proxy_settings::load(&self.dir, &next), ..Default::default() };
            self.documentation = Default::default();
            self.protocols = None;
            self.extensions = Default::default();
            self.sessions = tools::Sessions::restore(&self.state.disabled_cookie_envs);
            self.tool = None;
            self.certs = None;
            self.vault = super::variables::Vault::open(&next, &self.dir);
        }
        self.sessions.clear_removed_cookies(&next.manifest);
        if !next
            .manifest
            .environments
            .contains_key(&self.ctx.environment)
        {
            self.ctx.environment.clear()
        }
        if pages.is_empty() {
            pages.push(Page::new(Self::blank(&next, self.preferences.timeout_ms)))
        }
        active = self.state.restore_pins(&mut pages, active);
        self.library.refresh = true;
        self.ws = next;
        self.pages = pages;
        self.go(active);
        self.message = if detached > 0 {
            translated!(
                "磁盘有变化，已将 {detached} 个编辑中的请求保留为本地副本",
                "Files changed. Saved {detached} edited requests as local copies."
            )
        } else if switched {
            translated!(
                "分支已更新 · {}",
                "Branch updated · {}",
                self.ws.branch().unwrap_or(tr("本地工作区"))
            )
        } else {
            tr("已重新加载磁盘变更").into()
        };
        Ok(())
    }
}
