//! 跨文件变更先准备完整计划。写回沿用桌面的格式、脱敏及版本检查。
use super::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Serialize, Deserialize)]
struct Change {
    path: PathBuf,
    before: Option<String>,
    after: Option<String>,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Transaction {
    files: Vec<Change>,
}
fn checked(root: &Path, rel: &Path) -> Result<PathBuf> {
    use std::path::Component;
    if !rel.components().all(|c| matches!(c, Component::Normal(_)))
        || !(rel == Path::new("wingapi.yaml")
            || (rel.starts_with("services") || rel.starts_with("cases"))
                && rel.extension().is_some_and(|x| x == "yaml" || x == "yml")
            || rel.starts_with("models") && rel.extension().is_some_and(|x| x == "json"))
    {
        return Err("变更路径不属于项目".into());
    }
    let path = root.join(rel);
    for entry in path.ancestors().take_while(|p| *p != root) {
        if entry.is_symlink() {
            return Err("项目路径不支持符号链接".into());
        }
    }
    Ok(path)
}
fn matches(path: &Path, data: &Option<String>) -> bool {
    match data {
        Some(old) => read_text(path).is_ok_and(|s| s == *old),
        None => !path.is_symlink() && matches!(path.try_exists(), Ok(false)),
    }
}
// 只在锁竞争时退避。等待期间不持有其他锁，取锁后仍需核对版本。
pub fn acquire(file: &File, shared: bool, wait_ms: u64) -> Result<()> {
    use std::{
        fs::TryLockError,
        time::{Duration, Instant},
    };
    let until = Instant::now() + Duration::from_millis(wait_ms);
    let mut delay = Duration::from_millis(1);
    loop {
        let attempt = if shared {
            file.try_lock_shared()
        } else {
            file.try_lock()
        };
        match attempt {
            Ok(()) => return Ok(()),
            Err(TryLockError::Error(e)) => return Err(e.to_string()),
            Err(TryLockError::WouldBlock) => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err("项目正在写入".into());
                }
                std::thread::sleep(delay.min(left));
                delay = (delay * 2).min(Duration::from_millis(12));
            }
        }
    }
}
// 同一用户的桌面、CLI 与 MCP 共用系统锁。Windows 的强制锁不能直接锁定要读取和替换的清单。
pub(super) fn project_lock(root: &Path, shared: bool, wait_ms: u64) -> Result<File> {
    #[cfg(unix)]
    let handle = File::open(root);
    #[cfg(windows)]
    let handle = {
        let dir = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("WingApi/locks");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(index::key(root)))
    };
    let lock = handle.map_err(|e| e.to_string())?;
    acquire(&lock, shared, wait_ms)?;
    Ok(lock)
}
impl Workspace {
    pub(super) fn lock_writes(&self, wait_ms: u64) -> Result<File> {
        project_lock(&self.root, false, wait_ms)
    }
    /// 版本包括分支、资源增删及磁盘文件身份。预览、写回和命令行跨进程核对均使用同一规则。
    pub fn revision(&self) -> Result<String> {
        self.revision_except(&BTreeSet::new())
    }
    fn revision_except(&self, exclude: &BTreeSet<PathBuf>) -> Result<String> {
        let mut h = DefaultHasher::new();
        self.root.hash(&mut h);
        self.head.hash(&mut h);
        for (key, (file, _)) in &self.saved {
            if exclude.contains(file) {
                continue;
            }
            self.versions.get(key).hash(&mut h);
            key.hash(&mut h);
            file.hash(&mut h);
        }
        let dir = self.root.join("models");
        if dir.is_symlink() {
            return Err("模型目录不支持符号链接".into());
        }
        if dir.is_dir() {
            let mut paths = BTreeSet::new();
            for f in fs::read_dir(dir).map_err(|e| e.to_string())? {
                let p = f.map_err(|e| e.to_string())?.path();
                if p.extension().is_some_and(|e| e == "json") {
                    paths.insert(p);
                }
            }
            for p in paths {
                if exclude.contains(&p) {
                    continue;
                }
                p.hash(&mut h);
                stamp(&p)?.hash(&mut h);
            }
        }
        Ok(format!("{:016x}", h.finish()))
    }
    pub fn unchanged(&self) -> bool {
        if git_head(&self.root) != self.head {
            return false;
        }
        let mut files = vec![];
        for dir in ["services", "cases"] {
            if collect(&self.root.join(dir), &mut files, 0).is_err() {
                return false;
            }
        }
        files.len() + 1 == self.saved.len()
            && self
                .saved
                .iter()
                .all(|(k, (path, _))| stamp(path).ok().as_ref() == self.versions.get(k))
    }
    pub fn transaction(
        &self,
        m: &Manifest,
        items: &BTreeMap<String, Item>,
        models: &BTreeMap<String, Option<Value>>,
    ) -> Result<Transaction> {
        validate(m)?;
        let mut tx = Transaction::default();
        if m != &self.manifest {
            m.hooks.check_values()?;
            for c in &m.services {
                c.hooks.check_values()?;
                for d in c.folders.values() {
                    d.hooks.check_values()?;
                }
            }
            if self.manifest_for_write(m, false) != *m {
                return Err("敏感值需使用变量".into());
            }
            let (_, raw) = &self.saved[""];
            tx.add(
                "wingapi.yaml".into(),
                Some(raw.as_ref().clone()),
                Some(yaml_edit::manifest(raw, m)?),
            )?;
        }
        for (k, item) in items {
            safe_id(k)?;
            safe_id(&item.service)?;
            if item.id != *k
                || item.format != 1
                || !matches!(item.kind.as_str(), "Operation" | "Case")
                || item.name.trim().is_empty()
                || !m.services.iter().any(|c| c.id == item.service)
            {
                return Err("资源定义不正确".into());
            }
            item.hooks.check_values()?;
            let clean = sanitize(item);
            if clean.request != item.request || clean.query != item.query {
                return Err("凭据请引用变量，上传文件路径仅在运行时指定".into());
            }
            let old = if let Some((p, raw)) = self.saved.get(k) {
                let text = if raw.is_empty() {
                    self.lazy_text(k, p)?
                } else {
                    raw.as_ref().clone()
                };
                Some(text)
            } else {
                None
            };
            let data = match &old {
                Some(text) => yaml_edit::item(self, text, &clean)?,
                None => yaml(&clean)?,
            };
            let dest = if let Some(p) = self.item_path(k) {
                p.to_owned()
            } else if item.kind == "Case" {
                PathBuf::from("cases").join(format!("{k}.yaml"))
            } else {
                PathBuf::from("services")
                    .join(&item.service)
                    .join(format!("{k}.yaml"))
            };
            tx.add(dest, old, Some(data))?;
        }
        if !models.is_empty() {
            let mut existing = self.model_files()?;
            for (k, schema) in models {
                safe_id(k)?;
                let (path, mut doc, old) = if let Some((p, v)) = existing.remove(k) {
                    let text = read_text(&p)?;
                    (
                        p.strip_prefix(&self.root)
                            .map_err(|_| "模型路径错误")?
                            .to_owned(),
                        v,
                        Some(text),
                    )
                } else {
                    (
                        PathBuf::from("models").join(format!("{k}.json")),
                        json!({"kind":"Model","format":1,"id":k}),
                        None,
                    )
                };
                let next = if let Some(value) = schema {
                    if !value.is_object() {
                        return Err("模型必须为对象".into());
                    }
                    let mut v = value.clone();
                    clean_schema(&mut v, false);
                    doc["schema"] = v;
                    Some(serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n")
                } else {
                    None
                };
                tx.add(path, old, next)?;
            }
        }
        Ok(tx)
    }
}
impl Transaction {
    fn add(&mut self, path: PathBuf, before: Option<String>, after: Option<String>) -> Result<()> {
        if before != after {
            if after.as_ref().is_some_and(|s| s.len() > 32 * 1024 * 1024) {
                return Err("文件超出限制".into());
            }
            self.files.push(Change {
                path,
                before,
                after,
            });
        }
        Ok(())
    }
    pub fn count(&self) -> usize {
        self.files.len()
    }
    /// 目标文件逐个比较原文。其余文件也要校验，防止撤销后遗留新的悬空引用。
    pub fn unchanged_revision(&self, ws: &Workspace) -> Result<String> {
        let paths = self.files.iter().map(|c| ws.root.join(&c.path)).collect();
        ws.revision_except(&paths)
    }
    pub fn reverse(&mut self) {
        for change in &mut self.files {
            std::mem::swap(&mut change.before, &mut change.after)
        }
    }
    pub fn apply(
        &self,
        ws: &Workspace,
        revision: &str,
        save_undo: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let _lock = ws.lock_writes(500)?;
        if ws.revision()? != revision || !ws.unchanged() {
            return Err("项目已变化".into());
        }
        let mut unique = BTreeSet::new();
        let mut staged = Staged(Vec::new(), Vec::new());
        for change in &self.files {
            let dest = checked(&ws.root, &change.path)?;
            if !unique.insert(dest.clone()) || !matches(&dest, &change.before) {
                return Err("目标文件有冲突".into());
            }
            let tmp = if let Some(data) = &change.after {
                let dir = dest.parent().ok_or("缺少目录")?;
                fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                let tmp = dir.join(id(".saving"));
                let mut opts = File::options();
                opts.create_new(true).write(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                let mut f = opts.open(&tmp).map_err(|e| e.to_string())?;
                staged.0.push(tmp.clone());
                f.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                rustix::fs::fsync(&f).map_err(|e| e.to_string())?;
                #[cfg(not(unix))]
                f.sync_data().map_err(|e| e.to_string())?;
                Some(tmp)
            } else {
                None
            };
            staged.1.push((dest, tmp));
        }
        if ws.head_changed() {
            return Err("分支已变化".into());
        }
        save_undo()?;
        for (i, (c, (p, t))) in self.files.iter().zip(&staged.1).enumerate() {
            let published = checked(&ws.root, &c.path).is_ok()
                && matches(p, &c.before)
                && match t {
                    Some(tmp) if c.before.is_none() => publish(tmp, p).is_ok(),
                    Some(tmp) => fs::rename(tmp, p).is_ok(),
                    None => fs::remove_file(p).is_ok(),
                };
            if !published {
                let mut ok = true;
                for prev in self.files[..i].iter().rev() {
                    let Ok(path) = checked(&ws.root, &prev.path) else {
                        ok = false;
                        continue;
                    };
                    ok &= matches(&path, &prev.after)
                        && match &prev.before {
                            Some(text) => atomic(&path, text).is_ok(),
                            None => fs::remove_file(path).is_ok(),
                        };
                }
                return Err(if ok {
                    "发布失败，已回退"
                } else {
                    "回退时存在外部变更，请核对文件"
                }
                .into());
            }
        }
        Ok(())
    }
}
struct Staged(Vec<PathBuf>, Vec<(PathBuf, Option<PathBuf>)>);
impl Drop for Staged {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}
