//! 只允许一次启动者指定的协议调用。工具参数不能替换地址、消息、元数据或文件。
use super::{DENIED, Fault, INVALID, Result, STALE, Session, tool, view};
use crate::{
    api::{id, protocol_variables},
    protocols::{Plan, Progress, native::Network},
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(super) struct Permit {
    plan: Option<Plan>,
    key: Option<String>,
    expires: Instant,
    task: Option<tokio::task::JoinHandle<()>>,
    result: Arc<Mutex<Option<Value>>>,
    progress: Arc<Mutex<Progress>>,
}
impl Drop for Permit {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
impl Session {
    pub fn enable_protocol(&mut self, text: &str, origin: &str, show: bool) -> Result<()> {
        if self.desktop.is_some()
            || self.protocol.is_some()
            || self.write
            || self.execution.is_some()
            || self.load.is_some()
        {
            return Err(DENIED);
        }
        let network = Network {
            vars: protocol_variables(&self.ws.manifest, &self.ctx).map_err(|_| INVALID)?,
            proxy: self.ctx.proxy(),
            ..Default::default()
        };
        let plan = Plan::new(text, network, Some(origin), show).map_err(|_| INVALID)?;
        self.protocol = Some(Box::new(Permit {
            plan: Some(plan),
            expires: Instant::now() + Duration::from_secs(300),
            key: None,
            task: None,
            result: Default::default(),
            progress: Default::default(),
        }));
        self.tools.extend([
            tool("protocol_plan","预览固定的 WebSocket、gRPC 或服务发现任务，不连接服务器",json!({}),&[]),
            tool("protocol_start","执行启动者指定的协议任务一次，可能触发远端业务操作",json!({"planId":{"type":"string","minLength":1,"maxLength":128}}),&["planId"]),
            tool("protocol_status","查询进度、消息摘要或反射服务列表，offset 和 limit 用于服务或方法分页",json!({"offset":{"type":"integer","minimum":0,"maximum":1024},"limit":{"type":"integer","minimum":1,"maximum":100}}),&[]),
            tool("protocol_stop","停止协议任务，已发送的消息无法撤回",json!({}),&[]),
        ]);
        Ok(())
    }
    pub(super) fn protocol_call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let p = self.protocol.as_mut().ok_or(DENIED)?;
        if matches!(name, "protocol_status" | "protocol_stop") {
            if p.plan.is_some() {
                return Err(Fault("NOT_RUNNING", "尚未开始协议调用"));
            }
            let mut result = p.result.lock().unwrap();
            if name == "protocol_stop" && result.is_none() {
                if let Some(task) = p.task.take() {
                    task.abort();
                }
                *result = Some(json!({"state":"cancelled","remoteOutcome":"unknown"}));
            }
            if let Some(done) = result.as_ref() {
                for k in ["services", "methods"] {
                    if let Some(items) = done[k].as_array() {
                        let mut page = view::page(args, items.iter().cloned());
                        page["state"] = done["state"].clone();
                        page["kind"] = json!(k);
                        page["service"] = done["service"].clone();
                        page["elapsedMs"] = done["elapsedMs"].clone();
                        return Ok(page);
                    }
                }
                return Ok(done.clone());
            }
            let mut out = json!({"state":"running"});
            p.progress.lock().unwrap().fill(&mut out);
            return Ok(out);
        }
        if Instant::now() >= p.expires || p.plan.is_none() {
            return Err(DENIED);
        }
        if Self::changed(&self.ws, &self.revision) {
            return Err(STALE);
        }
        if name == "protocol_plan" {
            let mut info = p.plan.as_ref().unwrap().preview();
            p.key = Some(id("protocol"));
            info["planId"] = json!(p.key);
            return Ok(info);
        }
        if name != "protocol_start"
            || p.key.is_none()
            || p.key.as_deref() != args["planId"].as_str()
        {
            return Err(DENIED);
        }
        let rt = crate::http_runtime().map_err(|_| INVALID)?;
        let plan = p.plan.take().unwrap();
        let progress = p.progress.clone();
        let output = p.result.clone();
        p.task = Some(rt.spawn(async move {
            let done = plan.execute(progress).await.unwrap_or_else(
                |_| json!({"state":"failed","code":"PROTOCOL_FAILED","remoteOutcome":"unknown"}),
            );
            output.lock().unwrap().get_or_insert(done);
        }));
        Ok(json!({"state":"running"}))
    }
}
