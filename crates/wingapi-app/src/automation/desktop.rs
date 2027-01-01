//! 桌面预设按项目保存在本机。启动参数只引用用户已确认的授权，重启进程不重置额度。
use super::{Access, RunAccess, Session};
use crate::api::{Context, Result, Workspace, atomic, id};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Grant {
    pub key: String,
    project: String,
    pub mode: Mode,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Mode {
    Edit,
    Test {
        environment: String,
        item: String,
        origin: String,
        revision: String,
        expires: u64,
    },
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn test_origin(ws: &Workspace, environment: &str, item: &str) -> Result<String> {
    let saved = ws.find(item).map_err(|_| "请先保存接口并选择测试环境")?;
    if saved.deleted || environment.is_empty() {
        return Err("请先保存接口并选择测试环境".into());
    }
    let vars = ws
        .manifest
        .environments
        .get(environment)
        .ok_or("请选择测试环境")?;
    let address = vars
        .get(&format!("baseUrl.{}", saved.service))
        .or_else(|| vars.get("baseUrl"));
    let url = address
        .and_then(|s| url::Url::parse(s).ok())
        .filter(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
        })
        .ok_or("请在测试环境中设置共享服务地址")?;
    Ok(url.origin().ascii_serialization())
}

fn file(dir: &Path, ws: &Workspace) -> Result<PathBuf> {
    let key = ws.local_key();
    if !dir.is_absolute() || key.contains(['/', '\\']) || dir.starts_with(&ws.root) {
        return Err("AI 授权必须保存在项目外".into());
    }
    Ok(dir.join(format!("grant-{key}.json")))
}

impl Grant {
    pub fn edit(ws: &Workspace) -> Self {
        Self {
            key: id("grant"),
            project: ws.local_key(),
            mode: Mode::Edit,
        }
    }
    pub fn test(ws: &Workspace, environment: &str, item: &str) -> Result<Self> {
        Ok(Self {
            mode: Mode::Test {
                environment: environment.into(),
                item: item.into(),
                origin: test_origin(ws, environment, item)?,
                revision: ws.revision()?,
                expires: now() + 300,
            },
            ..Self::edit(ws)
        })
    }
    pub fn active(dir: &Path, ws: &Workspace) -> Option<Self> {
        let bytes = fs::read(file(dir, ws).ok()?).ok()?;
        let g: Self = serde_json::from_slice(&bytes).ok()?;
        if g.project != ws.local_key()
            || !g.key.starts_with("grant_")
            || !g.key[6..].bytes().all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        if let Mode::Test { expires, .. } = &g.mode
            && *expires <= now()
        {
            return None;
        }
        Some(g)
    }
    pub fn replace(
        dir: &Path,
        ws: &Workspace,
        previous: Option<&Self>,
        next: Option<&Self>,
    ) -> Result<()> {
        let path = file(dir, ws)?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        // 保存、撤销和领取唯一一次发送机会共用同一把本机锁。
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "授权已改变，请重新打开 AI 接入")?;
        if Self::active(dir, ws).as_ref() != previous {
            return Err("授权已改变，请重新打开 AI 接入".into());
        }
        atomic(
            &path,
            &serde_json::to_string(&next).map_err(|e| e.to_string())?,
        )
    }
}

impl Session {
    pub fn desktop(ws: Workspace, state: PathBuf, key: &str) -> super::Result<Self> {
        let grant = Grant::active(&state, &ws).filter(|g| g.key == key);
        let mut ctx = Context::default();
        let mut access = Access {
            state: Some(state),
            ..Default::default()
        };
        match grant.as_ref().map(|g| &g.mode) {
            Some(Mode::Edit) => access.write = true,
            Some(Mode::Test {
                environment,
                item,
                origin,
                revision,
                expires,
            }) if ws.revision().as_ref() == Ok(revision)
                && test_origin(&ws, environment, item).as_ref() == Ok(origin) =>
            {
                ctx.environment = environment.clone();
                let mut run = RunAccess::single(item, origin);
                run.ttl = expires.saturating_sub(now()).clamp(1, 300);
                access.run = Some(run);
            }
            _ => {}
        }
        let mut session = Self::configured(ws, ctx, access)?;
        session.desktop = grant;
        Ok(session)
    }

    pub fn check_desktop(&mut self) {
        if let Some(grant) = &self.desktop
            && self
                .state
                .as_deref()
                .and_then(|dir| Grant::active(dir, &self.ws))
                .as_ref()
                != Some(grant)
        {
            self.write = false;
            if let Some(exec) = &mut self.execution {
                exec.revoke();
            }
            self.tools = super::read_only_tools();
            self.desktop = None;
        }
    }
}
