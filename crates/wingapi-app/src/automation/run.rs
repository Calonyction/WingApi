//! 发送权限只能由启动进程授予。计划绑定项目快照、资源、最终来源和请求额度。
use super::{DENIED, Fault, INVALID, MISSING, Result, STALE, view};
use crate::{
    Cancel,
    api::{
        Context, Event, Field, Item, Manifest, Plan, Response, Vars, Workspace, body_json,
        execute_run_view, id, lookup, prepare_interactive, secret, session, timing,
    },
    cancellation,
    hooks::{LocalValues, pipeline},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use url::Url;
const FAILED: Fault = Fault("RUN_FAILED", "无法启动本机任务");
const NOT_READY: Fault = Fault("NOT_READY", "请先检查目标、环境、脚本权限与参数");

pub struct RunAccess {
    pub ids: Vec<String>,
    pub collection: Option<String>,
    pub origin: String,
    pub quota: usize,
    pub ttl: u64,
    pub inputs: bool,
    pub scripts: bool,
    pub cookies: bool,
    pub events: bool,
    pub body_diff: bool,
    pub results: Vec<String>,
    pub uploads: BTreeMap<String, PathBuf>,
}
impl RunAccess {
    pub fn single(id: &str, origin: &str) -> Self {
        Self {
            ids: vec![id.into()],
            collection: None,
            origin: origin.into(),
            quota: 1,
            ttl: 300,
            inputs: false,
            scripts: false,
            cookies: false,
            events: false,
            body_diff: false,
            results: vec![],
            uploads: BTreeMap::new(),
        }
    }
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Input {
    vars: Vars,
    params: Vars,
    headers: Vars,
    query: Vars,
    cookies: Vars,
    body: Option<String>,
}
struct Request {
    item: Item,
    vars: Vars,
}
struct Ticket {
    data: Vec<Vars>,
    timing: bool,
    id: String,
    calls: Vec<Request>,
    parallel: usize,
    stop: bool,
    batch: bool,
}
impl Ticket {
    fn count(&self) -> usize {
        self.calls.len() * self.data.len().max(1)
    }
}
pub(super) struct Execution {
    scope: Arc<RunAccess>,
    allowed: BTreeSet<String>,
    remaining: usize,
    expires: Instant,
    pending: Option<Ticket>,
    job: Option<Job>,
    history: VecDeque<Finished>,
    local: Option<LocalValues>,
    revoked: bool,
}
fn script(m: &Manifest, d: &Item) -> bool {
    let s = pipeline(m, d);
    s.before
        .iter()
        .chain(&s.after)
        .any(|step| step.kind == "script")
}
fn set(fields: &mut Vec<Field>, values: Vars, headers: bool) -> Result<()> {
    for (k, v) in values {
        if k.is_empty()
            || headers
                && matches!(
                    k.to_ascii_lowercase().as_str(),
                    "host"
                        | "content-length"
                        | "transfer-encoding"
                        | "connection"
                        | "proxy-authorization"
                )
        {
            return Err(INVALID);
        }
        let same = |f: &Field| {
            if headers {
                f.name.eq_ignore_ascii_case(&k)
            } else {
                f.name == k
            }
        };
        let mut field = fields
            .iter()
            .find(|f| same(f))
            .cloned()
            .unwrap_or_else(|| Field::new(&k, ""));
        field.value = v;
        field.enabled = true;
        fields.retain(|f| !same(f));
        fields.push(field);
    }
    Ok(())
}
fn request(mut item: Item, args: &Value, access: Option<&RunAccess>) -> Result<Request> {
    let mut vars = Vars::new();
    let h = &mut item.request;
    if let Some(v) = args.get("input") {
        if !access.is_some_and(|a| a.inputs) {
            return Err(DENIED);
        }
        let input: Input = serde_json::from_value(v.clone()).map_err(|_| INVALID)?;
        vars = input.vars;
        h.params.extend(input.params);
        set(&mut h.headers, input.headers, true)?;
        set(&mut h.query, input.query, false)?;
        set(&mut h.cookies, input.cookies, false)?;
        if let Some(body) = input.body {
            if h.has_files() {
                return Err(INVALID);
            }
            h.body = body
        }
    }
    if h.has_files() {
        let access = access.ok_or(DENIED)?;
        let file = |field: &str| {
            access
                .uploads
                .get(field)
                .and_then(|p| p.to_str())
                .map(String::from)
                .ok_or(DENIED)
        };
        if h.mode == "file" {
            h.body = file("@body")?;
        }
        for part in h.parts.iter_mut().filter(|p| p.enabled && p.kind == "file") {
            part.value = file(&part.name)?;
        }
    }
    Ok(Request { item, vars })
}
fn verify(plan: &mut Plan, access: &RunAccess) -> Result<()> {
    let h = &mut plan.http;
    if Url::parse(&h.path)
        .map_err(|_| INVALID)?
        .origin()
        .ascii_serialization()
        != access.origin
    {
        return Err(Fault("ORIGIN_DENIED", "最终目标未授权"));
    }
    h.follow = false;
    let check = |key: &str, path: &str| {
        access
            .uploads
            .get(key)
            .is_some_and(|p| p.to_str() == Some(path) && !p.is_symlink() && p.is_file())
    };
    if h.mode == "file" && !check("@body", &h.body)
        || h.parts
            .iter()
            .any(|p| p.enabled && p.kind == "file" && !check(&p.name, &p.value))
    {
        return Err(DENIED);
    }
    Ok(())
}

pub(super) fn preview(
    ws: &Workspace,
    ctx: &Context,
    it: &Item,
    mut grant: Option<&mut Execution>,
    args: &Value,
) -> Result<Value> {
    let mut out = view::request(it);
    out["ready"] = json!(false);
    out["canSend"] = json!(false);
    if let Some(g) = grant.as_deref_mut() {
        g.collect(false);
        g.pending = None;
    }
    let mut context = ctx.clone();
    let granted = grant
        .as_ref()
        .is_some_and(|g| g.permits(&it.id) && g.available(1));
    let access = grant.as_ref().filter(|_| granted).map(|g| g.scope.as_ref());
    if let Some(local) = grant.as_ref().and_then(|g| g.local.as_ref()) {
        context.local = local.clone()
    }
    if it.request.has_files() && access.is_none_or(|a| a.uploads.is_empty()) {
        out["reason"] = json!("UPLOAD_BLOCKED");
        return Ok(out);
    }
    let req = request(it.clone(), args, access)?;
    context.runtime.extend(req.vars.clone());
    if script(&ws.manifest, it) {
        if !access.is_some_and(|a| a.scripts) {
            out["reason"] = json!("SCRIPT_PERMISSION_REQUIRED");
            return Ok(out);
        }
        // 预览不会启动脚本，脚本和最终 URL 校验都在确认执行后完成。
        out["deferred"] = json!(true);
    } else {
        let mut missing = vec![];
        let Ok(mut plan) = prepare_interactive(
            &ws.manifest,
            &req.item,
            &context,
            false,
            Default::default(),
            Some(&mut missing),
        ) else {
            if !missing.is_empty() {
                out["missingVariables"] = json!(missing);
            }
            out["reason"] = json!("CHECK_ENVIRONMENT_OR_PARAMETERS");
            return Ok(out);
        };
        out["timeoutMs"] = json!(plan.http.timeout_ms);
        if let Some(a) = access
            && let Err(f) = verify(&mut plan, a)
        {
            out["reason"] = json!(f.0);
            return Ok(out);
        }
    }
    out["ready"] = json!(true);
    out["followRedirects"] = json!(false);
    if let Some(g) = grant
        && granted
    {
        let handle = id("plan");
        out["planId"] = json!(handle);
        out["canSend"] = json!(true);
        out["origin"] = json!(g.scope.origin);
        g.pending = Some(Ticket {
            id: handle,
            calls: vec![req],
            data: Vec::new(),
            parallel: 1,
            stop: true,
            timing: true,
            batch: false,
        });
    }
    Ok(out)
}

impl Execution {
    pub(super) fn new(ws: &Workspace, mut a: RunAccess) -> Result<Self> {
        let url = Url::parse(&a.origin).map_err(|_| INVALID)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !(1..=2000).contains(&a.quota)
            || !(1..=3600).contains(&a.ttl)
            || a.results.len() > 32
            || a.uploads.len() > 32
        {
            return Err(INVALID);
        }
        for k in &a.results {
            if k.len() > 256
                || !(k.starts_with("$.")
                    || k.starts_with("$[")
                    || k.starts_with('/')
                    || k.starts_with("header."))
                || k.split(['.', '/', '[', ']']).any(secret)
            {
                return Err(INVALID);
            }
        }
        for path in a.uploads.values_mut() {
            if path.is_symlink() || !path.is_file() {
                return Err(INVALID);
            }
            *path = path.canonicalize().map_err(|_| INVALID)?;
        }
        let mut allowed = BTreeSet::new();
        if let Some(col) = &a.collection {
            if !ws.manifest.services.iter().any(|c| c.id == *col) {
                return Err(MISSING);
            }
            allowed.extend(
                ws.items
                    .iter()
                    .filter(|d| !d.deleted && d.service == *col)
                    .map(|d| d.id.clone()),
            )
        }
        for key in &a.ids {
            if !ws.items.iter().any(|d| !d.deleted && d.id == *key) {
                return Err(MISSING);
            }
            allowed.insert(key.clone());
        }
        if allowed.is_empty() {
            return Err(INVALID);
        }
        if allowed.len() == 1
            && a.uploads.is_empty()
            && view::item(ws, allowed.first().unwrap())?
                .request
                .has_files()
        {
            return Err(DENIED);
        }
        a.origin = url.origin().ascii_serialization();
        Ok(Self {
            remaining: a.quota,
            expires: Instant::now() + Duration::from_secs(a.ttl),
            scope: Arc::new(a),
            allowed,
            pending: None,
            job: None,
            history: VecDeque::new(),
            local: None,
            revoked: false,
        })
    }
    pub(super) fn revoke(&mut self) {
        self.pending = None;
        self.revoked = true;
        for done in &mut self.history {
            done.body = None;
            done.events.clear();
        }
        self.local = None;
        if let Some(job) = &self.job {
            job.control.stop()
        }
    }
    fn permits(&self, key: &str) -> bool {
        self.allowed.contains(key)
    }
    fn available(&self, n: usize) -> bool {
        !self.revoked && self.job.is_none() && self.remaining >= n && Instant::now() < self.expires
    }
    pub(super) fn running(&mut self) -> bool {
        self.collect(false);
        self.job.is_some()
    }
    pub(super) fn has_uploads(&self) -> bool {
        !self.scope.uploads.is_empty()
    }
    pub(super) fn scope(&self) -> Value {
        json!({"id":self.scope.ids.first(),"collectionId":self.scope.collection,"resources":self.allowed.len(),"origin":self.scope.origin,
            "remaining":if !self.revoked&&Instant::now()<self.expires{self.remaining}else{0},"expiresInSeconds":self.expires.saturating_duration_since(Instant::now()).as_secs(),
            "inputs":self.scope.inputs,"scripts":self.scope.scripts,"cookies":self.scope.cookies,"events":self.scope.events,"bodyDiff":self.scope.body_diff,"results":self.scope.results,"uploads":self.scope.uploads.keys().collect::<Vec<_>>(),"revoked":self.revoked})
    }
    fn batch(&mut self, ws: &Workspace, args: &Value) -> Result<Value> {
        self.pending = None;
        let kind = args["kind"].as_str().unwrap_or("Operation");
        if args.get("kind").is_some() && args.get("collectionId").is_none() {
            return Err(INVALID);
        }
        let list = match (args["requests"].as_array(), args["collectionId"].as_str()) {
            (Some(list), None) => list.clone(),
            (None, Some(c)) if self.scope.collection.as_deref() == Some(c) => ws
                .items
                .iter()
                .filter(|it| !it.deleted && it.kind == kind && it.service == c)
                .map(|it| json!({"id":it.id}))
                .collect(),
            _ => return Err(INVALID),
        };
        if list.is_empty() {
            return Err(INVALID);
        }
        let data: Vec<Vars> = if let Some(rows) = args.get("data") {
            if !self.scope.inputs { return Err(DENIED); }
            if args.get("iterations").is_some() { return Err(INVALID); }
            Vec::deserialize(rows).map_err(|_| INVALID)?
        } else {
            vec![Vars::new(); args["iterations"].as_u64().unwrap_or(0) as usize]
        };
        let total = list.len() * data.len().max(1);
        if !self.available(total) {
            return Err(DENIED);
        }
        let parallel = args["parallel"].as_u64().unwrap_or(1) as usize;
        if self.scope.cookies && parallel != 1 {
            return Err(Fault("INVALID_ARGUMENT", "自动回传 Cookie 只支持串行批次"));
        }
        let stop = args["stopOnFailure"].as_bool().unwrap_or(true);
        let mut calls = Vec::with_capacity(list.len());
        let mut bytes = 0;
        // 只缓存本次计划中重复出现的定义，输入覆盖始终在独立副本上执行。
        let mut seen = BTreeSet::new();
        let repeated: BTreeSet<_> = list
            .iter()
            .filter_map(|v| v["id"].as_str())
            .filter(|k| !seen.insert(*k))
            .collect();
        let mut definitions = BTreeMap::<&str, (Item, usize)>::new();
        for row in &list {
            if row
                .as_object()
                .is_none_or(|v| v.keys().any(|k| k != "input" && k != "id"))
            {
                return Err(INVALID);
            }
            let key = row["id"].as_str().ok_or(INVALID)?;
            if !self.permits(key) {
                return Err(DENIED);
            }
            let (it, size) = if let Some(saved) = definitions.get(key) {
                saved.clone()
            } else {
                let it = view::item(ws, key)?;
                if !self.scope.scripts && script(&ws.manifest, &it) {
                    return Err(DENIED);
                }
                let size = serde_json::to_vec(&it).map_err(|_| INVALID)?.len();
                if repeated.contains(key) {
                    definitions.insert(key, (it.clone(), size));
                }
                (it, size)
            };
            bytes += size;
            if bytes > 32 * 1024 * 1024 {
                return Err(Fault("BATCH_TOO_LARGE", "请求快照超过 32 MiB，请拆分执行"));
            }
            calls.push(request(it, row, Some(&self.scope))?);
        }
        let handle = id("plan");
        let steps = calls.iter().take(100).enumerate().map(|(index, req)| {
            let it = &req.item;
            json!({"index":index,"id":it.id,"kind":it.kind,"method":it.request.method,
                "assertions":it.assert.len(),"scripts":script(&ws.manifest,it)})
        }).collect::<Vec<_>>();
        let out = json!({"ready":true,"canSend":true,"steps":steps,"truncated":calls.len()>100,"planId":handle,"count":total,"iterations":data.len().max(1),"parallel":parallel,"stopOnFailure":stop,
            "origin":self.scope.origin,"sharedVariables":parallel==1,"cookies":self.scope.cookies,"deferred":true,"ids":calls.iter().take(100).map(|r|&r.item.id).collect::<Vec<_>>()});
        self.pending = Some(Ticket {
            id: handle,
            calls,
            data,
            parallel,
            stop,
            timing: args["timing"] == true,
            batch: true,
        });
        Ok(out)
    }
    fn collect(&mut self, wait: bool) {
        if self
            .job
            .as_ref()
            .is_some_and(|j| wait || j.handle.as_ref().is_some_and(JoinHandle::is_finished))
        {
            let mut job = self.job.take().unwrap();
            let (data, local) = job.handle.take().unwrap().join().unwrap_or_else(|_| {
                (
                    Finished {
                        id: job.id.clone(),
                        summary: json!({"runId":job.id,"state":"failed","remoteOutcome":"unknown"}),
                        rows: vec![],
                        body: None,
                        events: Default::default(),
                    },
                    None,
                )
            });
            if !self.revoked && local.is_some() {
                self.local = local;
            }
            // 原文仅用于显式授权的单条对比，最多保留最近两次。
            if let Some(older) = self.history.get_mut(1) {
                older.body = None;
            }
            self.history.push_front(data);
            self.history.truncate(8);
        }
    }
    pub(super) fn call(
        &mut self,
        ws: &Workspace,
        ctx: &Context,
        name: &str,
        args: &Value,
        claim: impl FnOnce() -> Result<()>,
    ) -> Result<Value> {
        self.collect(false);
        match name {
            "run_batch_plan" => return self.batch(ws, args),
            "run_start" => {
                if self.revoked {
                    return Err(STALE);
                }
                let ticket = self
                    .pending
                    .as_ref()
                    .filter(|t| t.id == args["planId"])
                    .ok_or(DENIED)?;
                if !self.available(ticket.count()) {
                    return Err(DENIED);
                }
                ws.current("").map_err(|_| STALE)?;
                let mut checked = BTreeSet::new();
                for req in &ticket.calls {
                    if checked.insert(&req.item.id) {
                        ws.current(&req.item.id).map_err(|_| STALE)?;
                    }
                    if !req.item.snapshot
                        && !req.item.operation_ref.is_empty()
                        && checked.insert(&req.item.operation_ref)
                    {
                        ws.current(&req.item.operation_ref).map_err(|_| STALE)?
                    }
                }
                let mut ctx = ctx.clone();
                if let Some(local) = &self.local {
                    ctx.local = local.clone()
                }
                // 参数和项目版本均通过检查后，才跨进程领取桌面的单次授权。
                claim()?;
                let ticket = self.pending.take().unwrap();
                self.remaining -= ticket.count();
                let job = Job::start(
                    ticket,
                    ws.manifest.clone(),
                    ctx,
                    Arc::clone(&self.scope),
                    self.expires,
                )?;
                let result = job.status();
                self.job = Some(job);
                return Ok(result);
            }
            "run_diff" => {
                let find = |key: &Value| self.history.iter().find(|r| key == &r.id).ok_or(MISSING);
                return Ok(find(&args["before"])?.compare(find(&args["after"])?, args));
            }
            "run_list" => {
                return Ok(view::page(
                    args,
                    self.job
                        .iter()
                        .map(Job::status)
                        .chain(self.history.iter().map(|d| d.summary.clone())),
                ));
            }
            _ => {}
        }
        if let Some(job) = &self.job
            && job.id == args["runId"]
        {
            if name != "run_cancel" {
                let mut out = job.status();
                events(&mut out, &job.control.events.lock().unwrap(), args);
                return Ok(out);
            }
            job.control.stop();
            self.collect(true);
        }
        let done = self
            .history
            .iter()
            .find(|item| item.id == args["runId"])
            .ok_or(MISSING)?;
        let mut result = done.summary.clone();
        events(&mut result, &done.events, args);
        if !done.rows.is_empty() {
            let page = view::page(args, done.rows.iter().cloned());
            result["items"] = page["items"].clone();
            result["nextOffset"] = page["nextOffset"].clone()
        }
        Ok(result)
    }
    pub(super) fn wait(&mut self) -> Result<Value> {
        self.collect(true);
        let done = self.history.front().ok_or(MISSING)?;
        let mut out = done.summary.clone();
        if !done.rows.is_empty() {
            out["items"] = json!(done.rows)
        }
        Ok(out)
    }
}
#[derive(Default)]
struct Control {
    cancelled: AtomicBool,
    done: AtomicUsize,
    tokens: Mutex<BTreeMap<usize, Cancel>>,
    events: Mutex<VecDeque<Arc<Event>>>,
    body: Mutex<Option<String>>,
}
impl Control {
    fn stop(&self) {
        self.cancelled.store(true, Ordering::Release);
        for token in std::mem::take(&mut *self.tokens.lock().unwrap()).into_values() {
            token.stop()
        }
    }
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}
struct Finished {
    id: String,
    summary: Value,
    rows: Vec<Value>,
    events: VecDeque<Arc<Event>>,
    body: Option<String>,
}
fn events(out: &mut Value, queue: &VecDeque<Arc<Event>>, args: &Value) {
    if queue.is_empty() {
        return;
    }
    let after = args["afterEvent"].as_u64().unwrap_or(0);
    let first = queue.front().unwrap().seq;
    out["eventsDropped"] = json!(first.saturating_sub(after.saturating_add(1)));
    let mut bytes = 0;
    let items: Vec<Value> = queue
        .iter()
        .filter(|e| e.seq > after)
        .take(20)
        .map(|e| json!(e.as_ref()))
        .take_while(|v| {
            bytes += v.to_string().len();
            bytes <= 96 * 1024
        })
        .collect();
    out["redacted"] = json!(false);
    out["events"] = Value::Array(items);
}
impl Finished {
    fn records(&self) -> &[Value] {
        if self.rows.is_empty() && self.summary.get("total").is_none() {
            std::slice::from_ref(&self.summary)
        } else {
            &self.rows
        }
    }
    fn compare(&self, other: &Self, args: &Value) -> Value {
        let (a, b) = (self.records(), other.records());
        let parts = |v: &Value| {
            json!({"id":v["id"],"state":v["state"],"httpStatus":v["httpStatus"],"expectedStatus":v["expectedStatus"],
            "assertions":v["assertions"],"bytes":v["bytes"],"elapsedMs":v["elapsedMs"]})
        };
        let mut result=view::page(args,(0..a.len().max(b.len())).map(|i|{
            let x=a.get(i).unwrap_or(&Value::Null);
            let y=b.get(i).unwrap_or(&Value::Null);
            let difference=|key:&str|y[key].as_f64().zip(x[key].as_f64()).map(|(n,m)|n-m);
            let mut delta=json!({"index":i,"before":parts(x),"after":parts(y),"elapsedDeltaMs":difference("elapsedMs"),
                "bytesDelta":difference("bytes"),"outcomeChanged":(["id","state","httpStatus","expectedStatus","assertions","code"].iter().any(|k|x[*k]!=y[*k]))});
            if let (Some(a),Some(b))=(x["result"].as_object(),y["result"].as_object()){
                delta["changedFields"]=json!(a.keys().chain(b.keys().filter(|k| !a.contains_key(*k)))
                    .filter(|k|a.get(*k)!=b.get(*k)).collect::<Vec<_>>());
            }
            delta
        }));
        if let (Some(x), Some(y)) = (&self.body, &other.body) {
            let report = crate::response_diff::report(x, y, args["ignoreVolatile"] == true);
            // 只暴露字段路径，原值仍需 --allow-result 单独授权。
            let paths = report["changes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["path"].clone());
            result["body"] = view::page(args, paths);
            result["body"]["kind"] = report["kind"].clone();
            result["body"]["truncated"] = report["truncated"].clone();
        }
        result["before"] = json!(self.id);
        result["after"] = json!(other.id);
        result
    }
}
struct Job {
    id: String,
    count: usize,
    control: Arc<Control>,
    handle: Option<JoinHandle<(Finished, Option<LocalValues>)>>,
}
struct Worker {
    single: bool,
    timing: bool,
    cookies: Option<session::Jar>,
    manifest: Manifest,
    access: Arc<RunAccess>,
    control: Arc<Control>,
    expires: Instant,
}
// 只返回明确指定的标量。对象和数组只给出结构，避免把内嵌凭据带入报告。
fn scalar(value: Option<&Value>, remaining: usize) -> std::result::Result<Value, Value> {
    match value {
        None => Err(json!({"status":"missing"})),
        Some(Value::Array(a)) => Err(json!({"status":"array","length":a.len()})),
        Some(Value::Object(_)) => Err(json!({"status":"object"})),
        Some(Value::String(s)) if s.len() > remaining => Err(json!({"status":"limit"})),
        Some(v) => Ok(v.clone()),
    }
}

fn selected(body: &Value, key: &str, remaining: usize) -> std::result::Result<Value, Value> {
    let Some((path, field)) = key.strip_prefix('$').and_then(|k| k.split_once("[*]")) else {
        return scalar(lookup(body, key), remaining);
    };
    let Some(list) = lookup(body, &format!("${path}")) else {
        return Err(json!({"status":"missing"}));
    };
    let Some(list) = list.as_array() else {
        return Err(json!({"status":"not_array"}));
    };
    // 保持原下标。任一元素无法取值时报告位置，不返回易被误读的部分列表。
    let field = format!("${field}");
    let mut values = Vec::new();
    let mut size = 2;
    for (i, item) in list.iter().enumerate() {
        let value =
            scalar(lookup(item, &field), remaining.saturating_sub(size)).map_err(|mut e| {
                e["index"] = json!(i);
                e
            })?;
        size += usize::from(i > 0) + value.to_string().len();
        if size > remaining {
            return Err(json!({"status":"limit"}));
        }
        values.push(value);
    }
    Ok(Value::Array(values))
}

fn outputs(r: &Response, select: &[String], parsed: Option<Value>) -> (Value, Value) {
    let mut result = json!({});
    let mut info = json!({});
    let body = std::cell::LazyCell::new(|| parsed.or_else(|| body_json(&r.body)));
    let mut remaining = 4096;
    for key in select {
        let got = if let Some(header) = key.strip_prefix("header.") {
            r.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(header))
                .map(|(_, s)| json!(s))
                .ok_or_else(|| json!({"status":"missing"}))
        } else if r.binary {
            Err(json!({"status":"binary"}))
        } else if r.truncated {
            Err(json!({"status":"truncated"}))
        } else if let Some(value) = body.as_ref() {
            selected(value, key, remaining)
        } else {
            Err(json!({"status":"unparsed"}))
        };
        match got {
            Ok(v) => {
                let size = v.to_string().len();
                if size <= remaining {
                    remaining -= size;
                    result[key] = v;
                    continue;
                }
                info[key] = json!({"status":"limit"});
            }
            Err(reason) => info[key] = reason,
        }
        if info[key]["status"] == "limit" {
            result["truncated"] = json!(true);
        }
    }
    (result, info)
}
impl Worker {
    fn send(
        &self,
        index: usize,
        req: &Request,
        ctx: &mut Context,
        missing: &mut Vec<String>,
    ) -> Result<Value> {
        if self.control.stopped() || Instant::now() >= self.expires {
            return Err(DENIED);
        }
        let result = if req.vars.is_empty() {
            prepare_interactive(
                &self.manifest,
                &req.item,
                ctx,
                self.access.scripts,
                Default::default(),
                Some(missing),
            )
        } else {
            let runtime = ctx.runtime.clone();
            ctx.runtime.extend(req.vars.clone());
            let result = prepare_interactive(
                &self.manifest,
                &req.item,
                ctx,
                self.access.scripts,
                Default::default(),
                Some(missing),
            );
            ctx.runtime = runtime;
            result
        };
        let mut plan = result.map_err(|_| NOT_READY)?;
        verify(&mut plan, &self.access)?;
        if let Some(jar) = &self.cookies {
            plan.attach(session::Session {
                cookies: Some(jar.clone()),
                ..Default::default()
            });
        }
        if Instant::now() >= self.expires {
            return Err(DENIED);
        }
        let (cancel, token) = cancellation();
        {
            let mut tokens = self.control.tokens.lock().unwrap();
            if self.control.stopped() {
                return Err(DENIED);
            }
            tokens.insert(index, cancel);
        }
        let count = plan.checks.len();
        let response = execute_run_view(plan, token, !self.access.uploads.is_empty(), None, |r| {
            if self.single
                && self.access.events
                && let Some(stream) = &r.stream
            {
                self.control
                    .events
                    .lock()
                    .unwrap()
                    .clone_from(&stream.events);
            }
        });
        self.control.tokens.lock().unwrap().remove(&index);
        let (r, mut report, parsed) =
            response.map_err(|_| Fault("TRANSPORT_FAILED", "请求未完成"))?;
        let steps = report
            .lines
            .iter()
            .filter(|s| s.starts_with("通过"))
            .count();
        let checks = report
            .lines
            .iter()
            .filter(|s| s.starts_with("通过") && s.contains("断言"))
            .count();
        let failures = r.failures.len();
        let failed_checks = r.failures.iter().filter(|s| s.starts_with('[')).count();
        let changed = !self.control.stopped()
            && report
                .commit(&mut ctx.local, &self.manifest)
                .map_err(|_| STALE)?;
        let mut row = json!({"state":"completed","httpStatus":r.status,"bytes":r.bytes,"elapsedMs":r.elapsed_ms,"firstMs":r.first_ms,"truncated":r.truncated,
            "assertions":{"passed":count.saturating_sub(failed_checks)+checks,"failed":failures},"stepsPassed":steps,"variablesUpdated":changed});
        if self.timing {
            row["timing"] = timing(&r);
            row["protocol"] = json!(r.protocol);
            row["redirects"] = json!(r.redirects);
        }
        if let Some(stream) = &r.stream {
            row["firstEventMs"] = json!(stream.first_ms);
            row["eventCount"] = json!(stream.events.back().map_or(0, |e| e.seq));
        }
        if failures > 0 {
            // 仅输出断言序号，不把响应或脚本输出写入 AI 报告。
            row["failedAssertions"] = json!(r.failures.iter().filter_map(|s| {
                s.strip_prefix('[')?.split_once(']')?.0.parse::<usize>().ok()
            }).collect::<Vec<_>>());
        }
        if report.unexpected_http_status(r.status) {
            row["state"] = json!("failed");
            row["code"] = json!("UNEXPECTED_HTTP_STATUS");
        } else if r.status >= 400 {
            row["expectedStatus"] = json!(true);
        }
        if !self.access.results.is_empty() {
            let (result, info) = outputs(&r, &self.access.results, parsed);
            row["result"] = result;
            if info.as_object().is_some_and(|m| !m.is_empty()) {
                row["resultInfo"] = info;
            }
        }
        if self.single && self.access.body_diff && !r.binary && !r.truncated && r.stream.is_none() {
            *self.control.body.lock().unwrap() = Some(r.body);
        }
        if self.single
            && self.access.events
            && let Some(stream) = r.stream
        {
            *self.control.events.lock().unwrap() = stream.events;
        }
        Ok(row)
    }
    fn one(&self, index: usize, req: &Request, ctx: &mut Context) -> Value {
        let mut missing = vec![];
        let mut row = match self.send(index, req, ctx, &mut missing) {
            Ok(row) => row,
            Err(e) => {
                json!({"state":"failed","code":e.0,"remoteOutcome":if e.0=="TRANSPORT_FAILED"{"unknown"}else{"not_sent"}})
            }
        };
        if !missing.is_empty() {
            row["missingVariables"] = json!(missing);
        }
        row["id"] = json!(req.item.id);
        row["index"] = json!(index);
        self.control.done.fetch_add(1, Ordering::Relaxed);
        row
    }
    fn run(mut self, key: String, t: Ticket, mut ctx: Context) -> (Finished, Option<LocalValues>) {
        let failed_row = |row: &Value| {
            row["state"] != "completed"
                || row["assertions"]["failed"].as_u64().is_some_and(|n| n > 0)
        };
        let mut rows = Vec::with_capacity(t.count());
        let active = || !self.control.stopped() && Instant::now() < self.expires;
        if t.parallel == 1 {
            // 数据行复用已核对的步骤，每轮从同一初始环境开始。
            let base = (!t.data.is_empty()).then(|| ctx.clone());
            for i in 0..t.count() {
                let step = i % t.calls.len();
                let req = &t.calls[step];
                if step == 0 && let Some(base) = &base {
                    ctx.clone_from(base);
                    ctx.data.extend(t.data[i / t.calls.len()].clone());
                    self.cookies = self.access.cookies.then(session::Jar::default);
                }
                if !active() {
                    break;
                }
                let row = self.one(i, req, &mut ctx);
                let stop = t.stop && failed_row(&row);
                rows.push(row);
                if stop {
                    break;
                }
            }
        } else {
            // 空出的线程立即领下一项。失败只停止派发，已发送的请求仍返回真实结果。
            let next = AtomicUsize::new(0);
            thread::scope(|scope| {
                let mut workers = Vec::new();
                for _ in 0..t.parallel.min(t.count()) {
                    workers.push(scope.spawn(|| {
                        let mut done = Vec::new();
                        while active() {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            if i >= t.count() { break; }
                            let mut local = ctx.clone();
                            if let Some(data) = t.data.get(i / t.calls.len()) {
                                local.data.extend(data.clone());
                            }
                            let row = self.one(i, &t.calls[i % t.calls.len()], &mut local);
                            if t.stop && failed_row(&row) {
                                next.store(t.count(), Ordering::Relaxed);
                            }
                            done.push(row);
                        }
                        done
                    }));
                }
                for worker in workers {
                    rows.extend(worker.join().unwrap());
                }
            });
            rows.sort_unstable_by_key(|r| r["index"].as_u64());
        }
        let mut failed = 0;
        let mut assertions = 0;
        let mut passed = 0;
        for row in &mut rows {
            if !t.data.is_empty() {
                let index = row["index"].as_u64().unwrap_or_default() as usize;
                row["iteration"] = json!(index / t.calls.len());
                row["step"] = json!(index % t.calls.len());
            }
            passed += row["assertions"]["passed"].as_u64().unwrap_or(0);
            assertions += row["assertions"]["failed"].as_u64().unwrap_or(0);
            failed += usize::from(failed_row(row));
        }
        let stopped = self.control.stopped();
        let mut summary = if t.batch {
            json!({"state":if failed>0||rows.len()<t.count(){"failed"}else{"completed"},
                "total":t.count(),"finished":rows.len(),"failed":failed,"skipped":t.count()-rows.len(),
                "assertions":{"passed":passed,"failed":assertions}})
        } else {
            rows.pop()
                .unwrap_or_else(|| json!({"state":"failed","code":"EXPIRED"}))
        };
        if stopped {
            summary = json!({"state":"cancelled","remoteOutcome":"unknown"});
            rows.clear()
        }
        summary["runId"] = json!(key);
        summary["redacted"] = json!(true);
        (
            Finished {
                id: key,
                summary,
                body: if stopped {
                    None
                } else {
                    self.control.body.lock().unwrap().take()
                },
                events: if stopped {
                    Default::default()
                } else {
                    std::mem::take(&mut *self.control.events.lock().unwrap())
                },
                rows,
            },
            (!stopped && t.parallel == 1 && t.data.is_empty()).then_some(ctx.local),
        )
    }
}
impl Job {
    fn start(
        ticket: Ticket,
        manifest: Manifest,
        ctx: Context,
        scope: Arc<RunAccess>,
        expires: Instant,
    ) -> Result<Self> {
        let control = Arc::new(Control::default());
        let id = id("run");
        let key = id.clone();
        let count = ticket.count();
        let worker = Worker {
            single: !ticket.batch,
            timing: ticket.timing,
            cookies: (ticket.batch && scope.cookies).then(session::Jar::default),
            manifest,
            access: scope,
            control: control.clone(),
            expires,
        };
        let handle = thread::Builder::new()
            .spawn(move || worker.run(key, ticket, ctx))
            .map_err(|_| FAILED)?;
        Ok(Self {
            id,
            count,
            control,
            handle: Some(handle),
        })
    }
    fn status(&self) -> Value {
        json!({"runId":self.id,"state":"running","total":self.count,"finished":self.control.done.load(Ordering::Relaxed)})
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            self.control.stop();
            let _ = h.join();
        }
    }
}
