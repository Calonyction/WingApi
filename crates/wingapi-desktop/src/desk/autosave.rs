//! 仅在编辑结束后保存请求。多个标签共用串行写入，避免同时修改项目清单。
use super::*;
use std::time::{Duration, Instant};

pub(super) const TEMP: &str = "Temporary";
pub(super) const LEGACY_TEMP: &str = "临时 Collection";
pub(super) const DELAY: Duration = Duration::from_millis(750);

#[derive(Default, PartialEq)]
pub(super) enum Schedule {
    #[default]
    Idle,
    Due(Instant),
    Requested,
    Writing,
    Failed,
    // 恢复的草稿或冲突副本必须先由用户核对。
    Manual,
}
pub(super) struct Task {
    key: String,
    name: String,
    service: String,
    rx: Receiver<Result<SavedRequest>>,
}

impl Desk {
    // 沿用旧集合的 ID；新旧名称同时存在时保留两个集合。
    pub(super) fn normalize_temporary(ws: &mut Workspace) {
        if ws.manifest.collection(TEMP).is_none()
            && let Some(c) = ws
                .manifest
                .services
                .iter_mut()
                .find(|c| c.name == LEGACY_TEMP)
        {
            c.name = TEMP.into();
        }
    }

    pub(super) fn temporary(ws: &Workspace) -> String {
        ws.manifest
            .services
            .iter()
            .find(|c| c.name == TEMP)
            .map_or_else(|| TEMP.to_owned(), |c| c.id.clone())
    }

    // 空白标签使用尚未落盘的集合名称，第一次实际保存时再分配 ID。
    pub(super) fn destination(&self, d: &mut Item) -> Option<Collection> {
        if d.service != TEMP {
            return None;
        }
        d.service = Self::temporary(&self.ws);
        if d.service != TEMP {
            return None;
        }
        let c = Collection::new(TEMP);
        d.service = c.id.clone();
        Some(c)
    }

    fn submit_save(&mut self, i: usize, wake: Option<Waker>) -> Result<()> {
        self.writable()?;
        let mut d = self.pages[i].edits()?;
        self.prepare_case(&mut d)?;
        let create = self.destination(&mut d);
        if self.ws.item_path(&d.id).is_none() {
            let names: BTreeSet<_> = self
                .ws
                .items
                .iter()
                .filter(|it| {
                    !it.deleted
                        && it.service == d.service
                        && it.folder == d.folder
                        && it.kind == d.kind
                        && (d.kind != "Case" || it.operation_ref == d.operation_ref)
                        && it.request.method == d.request.method
                })
                .map(|it| it.name.as_str())
                .collect();
            if names.contains(d.name.as_str()) {
                let base = d.name;
                let mut n = 2;
                loop {
                    d.name = format!("{base} {n}");
                    if !names.contains(d.name.as_str()) {
                        break;
                    }
                    n += 1;
                }
            }
        }
        let (tx, rx) = mpsc::channel();
        let task = Task {
            key: d.id.clone(),
            name: d.name.clone(),
            service: d.service.clone(),
            rx,
        };
        let save = self.ws.prepare_save(d, create)?;
        if let Some(wake) = wake {
            std::thread::Builder::new()
                .name("wingapi-autosave".into())
                .spawn(move || {
                    let _ = tx.send(save());
                    wake.wake();
                })
                .map_err(|e| e.to_string())?;
        } else {
            let _ = tx.send(save());
        }
        self.pages[i].schedule = Schedule::Writing;
        self.saving = Some(task);
        Ok(())
    }

    pub(super) fn poll_save(&mut self, wait: bool) {
        let Some(task) = self.saving.as_ref() else {
            return;
        };
        let result = if wait {
            task.rx.recv().ok()
        } else {
            match task.rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => None,
            }
        };
        let task = self.saving.take().unwrap();
        let result = result
            .unwrap_or_else(|| Err(tr("保存任务中断").into()))
            .and_then(|saved| self.ws.apply_save(saved));
        let Some(i) = self.pages.iter().position(|p| p.item.id == task.key) else {
            return;
        };
        if let Err(e) = result {
            self.save_failed(i, tr(&e).into());
            return;
        }
        let p = &mut self.pages[i];
        p.item.service = task.service;
        p.item.name = task.name;
        // 写入期间再次编辑时，保留新内容和下一次保存的截止时间。
        if p.schedule == Schedule::Writing {
            p.schedule = Schedule::Idle;
            p.dirty = false;
            if self.active == i {
                self.message = tr("已自动保存").into()
            }
        }
        self.saved_dirty = true;
        self.git.changed();
    }

    fn save_failed(&mut self, i: usize, error: String) {
        self.pages[i].schedule = Schedule::Failed;
        self.message = format!("{} · {error}", tr("自动保存失败"));
        self.saved_dirty = true;
    }

    pub(super) fn autosave(&mut self, ui: &mut Ui<'_>, now: Instant, edit: bool) {
        if self.close_failed.is_some() {
            return;
        }
        let enabled = self.preferences.auto_save;
        let mut ready = None;
        let mut next = None;
        for (i, p) in self.pages.iter_mut().enumerate() {
            if !p.dirty || p.schedule == Schedule::Manual {
                continue;
            }
            // 显式保存与普通编辑共用队列，当帧的鼠标释放不再触发一次延迟保存。
            if p.schedule == Schedule::Requested {
                ready = Some(i);
                continue;
            }
            if !enabled {
                if p.schedule != Schedule::Writing || (i == self.active && edit) {
                    p.schedule = Schedule::Idle
                }
                continue;
            }
            if p.schedule == Schedule::Idle || (i == self.active && edit) {
                p.schedule = Schedule::Due(now + DELAY);
            }
            if let Schedule::Due(at) = p.schedule {
                if at <= now {
                    ready.get_or_insert(i);
                } else {
                    next = Some(next.map_or(at, |then: Instant| then.min(at)));
                }
            }
        }
        if let Some(at) = next {
            ui.request_repaint_after(at - now)
        }
        if let Some(i) = ready
            && self.saving.is_none()
            && self.importing.is_none()
            && !self.git.writing()
            && !self.git.modal()
            && !self.composing
            && self.dialog.kind == Popup::None
            && self.external_error.is_empty()
            && self.scan.is_none()
            && !self.scan_pending
            && !ui.is_dialog_open("quit")
            && let Err(e) = self.submit_save(i, Some(ui.waker()))
        {
            self.save_failed(i, e);
            ui.request_repaint();
        }
    }

    // 快速关标签、切换项目或退出时不能丢掉仍在防抖期内的改动。
    pub(super) fn flush_saves(&mut self, only: Option<usize>) {
        self.poll_save(true);
        if !self.preferences.auto_save {
            return;
        }
        for i in 0..self.pages.len() {
            let p = &self.pages[i];
            if only.is_some_and(|index| index != i)
                || !p.dirty
                || matches!(p.schedule, Schedule::Manual | Schedule::Failed)
            {
                continue;
            }
            if let Err(e) = self.submit_save(i, None) {
                self.save_failed(i, e)
            }
            self.poll_save(true);
        }
    }
}
