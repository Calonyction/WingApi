//! 压测只接受进程启动时指定的测试步骤和参数，一次预览仅能启动一次。
use super::{DENIED, Fault, Result, STALE, Session, tool, view};
use crate::{
    api::id,
    load::{Config, Plan, Profile, Run},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub(super) struct Permit {
    ids: Vec<String>,
    origin: String,
    post: bool,
    profile: Profile,
    expires: Instant,
    planned: Option<(String, Plan)>,
    run: Option<Run>,
}

impl Session {
    pub fn enable_load(
        &mut self,
        item: String,
        origin: String,
        post: bool,
        config: Config,
    ) -> Result<()> {
        let profile = Profile {
            config,
            ..Profile::default()
        };
        self.enable_load_steps(vec![item], origin, post, profile)
    }
    pub fn enable_load_steps(
        &mut self,
        ids: Vec<String>,
        origin: String,
        post: bool,
        profile: Profile,
    ) -> Result<()> {
        if self.write || self.desktop.is_some() || self.execution.is_some() || self.load.is_some() {
            return Err(DENIED);
        }
        profile.validate().map_err(|_| super::INVALID)?;
        crate::scripts::origin(&origin, true).map_err(|_| super::INVALID)?;
        if !(1..=100).contains(&ids.len()) {
            return Err(super::INVALID);
        }
        for id in &ids {
            view::item(&self.ws, id)?;
        }
        self.load = Some(Box::new(Permit {
            ids,
            origin,
            post,
            profile,
            expires: Instant::now() + Duration::from_secs(300),
            planned: None,
            run: None,
        }));
        self.tools.extend([
            tool("load_plan","只预览启动者指定的压测目标和固定参数。核对测试环境、请求上限及重复发送的影响后再启动。",json!({}),&[]),
            tool("load_start","使用最新预览的 planId 启动一次限流压测。只用于已获授权的测试环境。",json!({"planId":{"type":"string","minLength":1,"maxLength":128}}),&["planId"]),
            tool("load_status","查看本次压测的进度、状态码和延迟分位数，不含正文。",json!({}),&[]),
            tool("load_stop","立即停止本次压测，已发出的请求无法撤回。",json!({}),&[]),
        ]);
        Ok(())
    }
    pub(super) fn load_call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let permit = self.load.as_mut().ok_or(DENIED)?;
        if matches!(name, "load_status" | "load_stop") {
            let run = permit
                .run
                .as_mut()
                .ok_or(Fault("NOT_RUNNING", "尚未开始压测"))?;
            if name == "load_stop" {
                run.stop()
            }
            return Ok(run.snapshot());
        }
        if permit.run.is_some() || Instant::now() >= permit.expires {
            return Err(DENIED);
        }
        if Self::changed(&self.ws, &self.revision) {
            permit.planned = None;
            return Err(STALE);
        }
        if name == "load_plan" {
            permit.planned = None;
            let items = permit
                .ids
                .iter()
                .map(|id| view::item(&self.ws, id))
                .collect::<Result<Vec<_>>>()?;
            let plan = Plan::batch(&self.ws.manifest, items, &self.ctx, permit.profile.clone())
                .map_err(|_| Fault("NOT_READY", "请核对测试环境、参数、前后置操作或文件"))?;
            plan.authorize(&permit.origin, permit.post)
                .map_err(|_| DENIED)?;
            let key = id("load");
            let mut out = plan.preview();
            out["planId"] = json!(key);
            permit.planned = Some((key, plan));
            return Ok(out);
        }
        let (key, plan) = permit.planned.take().ok_or(DENIED)?;
        if args["planId"] != key {
            return Err(DENIED);
        }
        let run = plan
            .start(&permit.origin, permit.post)
            .map_err(|_| Fault("RUN_FAILED", "压测启动失败"))?;
        let result = run.snapshot();
        permit.run = Some(run);
        Ok(result)
    }
}
