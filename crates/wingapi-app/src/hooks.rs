//! 请求前后置操作。每次发送使用独立变量快照，成功后才提交本机变量的增量。
use crate::{api::*, scripts};
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalValues {
    // 运行时用同一份值解析请求，持久化时按作用域与变量名区分存储位置。
    #[serde(skip)]
    pub keychain: BTreeMap<String, BTreeSet<String>>,
    pub values: BTreeMap<String, Vars>,
    pub disabled: BTreeMap<String, BTreeSet<String>>,
}
impl LocalValues {
    pub fn merged(&self, scope: &str, shared: &Vars) -> Vars {
        let mut v = shared.clone();
        if let Some(local) = self.values.get(scope) {
            v.extend(local.clone())
        }
        if let Some(disabled) = self.disabled.get(scope) {
            v.retain(|k, _| !disabled.contains(k))
        }
        v
    }
}
pub fn env_key(name: &str) -> String {
    format!("env:{name}")
}
pub fn folder_key(id: &str, path: &str) -> String {
    format!("folder:{id}:{path}")
}
pub fn collection_key(id: &str) -> String {
    format!("collection:{id}")
}
impl Context {
    pub fn environment_vars(&self, m: &Manifest) -> Result<Vars> {
        let empty = Vars::new();
        let base = if self.environment.is_empty() {
            &empty
        } else {
            m.environments.get(&self.environment).ok_or("环境不存在")?
        };
        Ok(self.local.merged(&env_key(&self.environment), base))
    }
}

pub fn pipeline(m: &Manifest, it: &Item) -> Hooks {
    let mut all = Hooks::default();
    let collection = m.collection(&it.service);
    let postman = collection.is_some_and(|c| c.postman);
    let project_steps = m.hooks.after.iter().filter(|s| s.enabled).count();
    let mut add = |hooks: &Hooks| {
        if hooks.active() {
            all.before
                .extend(hooks.before.iter().filter(|s| s.enabled).cloned());
            // Postman 的两种脚本都按集合、目录、请求顺序运行，项目后置操作仍最后执行。
            let at = if postman {
                all.after.len().saturating_sub(project_steps)
            } else {
                0
            };
            let enabled = hooks.after.iter().filter(|s| s.enabled).cloned();
            all.after.splice(at..at, enabled);
        }
    };
    add(&m.hooks);
    if let Some(c) = collection {
        add(&c.hooks);
        if !c.folders.is_empty() {
            let mut path = String::new();
            for part in it.folder.split('/').filter(|n| !n.is_empty()) {
                if !path.is_empty() {
                    path.push('/')
                }
                path.push_str(part);
                if let Some(dir) = c.folders.get(&path) {
                    add(&dir.hooks)
                }
            }
        }
    }
    add(&it.hooks);
    // 保留同一阶段的原有继承顺序，签名步骤可选择在变量替换后执行。
    all.before.sort_by_key(|s| s.timing == "presend");
    all
}

#[derive(Default)]
pub struct Report {
    pub lines: Vec<String>,
    pub visual: Option<String>,
    pub next: Option<String>,
    pub skipped: bool,
    pub(crate) expected_status: bool,
    pub(crate) temporary: BTreeMap<String, Option<String>>,
    writes: BTreeMap<(String, String), (Option<String>, Option<String>)>,
}
impl Report {
    pub fn unexpected_http_status(&self, status: u16) -> bool {
        status >= 400 && !self.expected_status
    }

    pub fn commit(&mut self, local: &mut LocalValues, m: &Manifest) -> Result<bool> {
        for ((scope, name), (prev, _)) in &self.writes {
            if scope
                .strip_prefix("env:")
                .is_some_and(|n| !n.is_empty() && !m.environments.contains_key(n))
                || scope
                    .strip_prefix("collection:")
                    .is_some_and(|id| m.collection(id).is_none())
            {
                return Err("环境或集合已移除，保留原变量".into());
            }
            if local.values.get(scope).and_then(|v| v.get(name)) != prev.as_ref()
                || local.disabled.get(scope).is_some_and(|d| d.contains(name))
            {
                return Err("变量已更改或停用，未覆盖本地值".into());
            }
        }
        let changed = !self.writes.is_empty();
        for ((scope, name), (_, next)) in std::mem::take(&mut self.writes) {
            let values = local.values.entry(scope).or_default();
            if let Some(v) = next {
                values.insert(name, v);
            } else {
                values.remove(&name);
            }
        }
        Ok(changed)
    }
}

pub(crate) struct Run {
    steps: Hooks,
    pub(crate) request_name: String,
    pub(crate) request_id: String,
    pub(crate) engine: scripts::Session,
    vars: Vars,
    env: Vars,
    globals: Vars,
    collection: Vars,
    collection_id: Option<String>,
    old: LocalValues,
    iteration: Vars,
    env_id: String,
    request: Http,
    pub(crate) report: Report,
}
pub fn title(kind: &str) -> &'static str {
    match kind {
        "set" => "设置变量",
        "unset" => "清除变量",
        "header" => "设置请求头",
        "query" => "设置查询参数",
        "sign" => "生成签名",
        "extract" => "提取变量",
        "assert" => "断言",
        "script" => "自定义脚本",
        _ => "未知步骤",
    }
}
fn field_str(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
fn pattern(s: &str) -> Result<regex::Regex> {
    RegexBuilder::new(s)
        .size_limit(1024 * 1024)
        .dfa_size_limit(512 * 1024)
        .build()
        .map_err(|_| "正则表达式无效或过大".into())
}
fn actual(res: &Response, parsed: Option<&Value>, target: &str) -> Result<Option<String>> {
    let t = target.trim();
    let header = |k: &str| {
        res.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.clone())
    };
    let out = match t {
        "status" => Some(res.status.to_string()),
        "time" | "elapsedMs" => Some(res.elapsed_ms.to_string()),
        k if k.starts_with("header.") => header(&k[7..]),
        k if k.starts_with("cookie.") => res
            .headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("set-cookie"))
            .filter_map(|(_, v)| v.split(';').next()?.split_once('='))
            .find(|(n, _)| n.trim() == &k[7..])
            .map(|(_, v)| v.to_string()),
        _ if res.truncated || res.binary => return Err("响应不完整或为二进制，无法处理正文".into()),
        "body" => Some(res.body.clone()),
        k if k.starts_with("regex:") => pattern(&k[6..])?
            .captures(&res.body)
            .and_then(|c| c.get(1).or_else(|| c.get(0)).map(|v| v.as_str().to_owned())),
        k if k.starts_with(['$', '/']) => lookup(parsed.ok_or("响应不是 JSON")?, k).map(field_str),
        _ => return Err("请指定响应值，如 $.data.token、header.X-Id 或 status".into()),
    };
    Ok(out)
}

fn check(value: Option<&str>, op: &str, expected: &str) -> Result<bool> {
    if op == "exists" {
        return Ok(value.is_some());
    }
    if op == "missing" {
        return Ok(value.is_none());
    }
    let Some(v) = value else { return Ok(false) };
    Ok(match op {
        "eq" | "" => v == expected,
        "ne" => v != expected,
        "contains" => v.contains(expected),
        "notContains" => !v.contains(expected),
        "match" => pattern(expected)?.is_match(v),
        "lt" | "lte" | "gt" | "gte" => {
            let number = |s: &str| {
                s.parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .ok_or("比较值必须为数字")
            };
            let (a, b) = (number(v)?, number(expected)?);
            match op {
                "lt" => a < b,
                "lte" => a <= b,
                "gt" => a > b,
                _ => a >= b,
            }
        }
        _ => return Err("不支持的断言操作".into()),
    })
}
impl Run {
    pub(crate) fn new(
        steps: Hooks,
        m: &Manifest,
        c: Option<&Collection>,
        ctx: &Context,
        allow_js: bool,
    ) -> Result<Self> {
        steps.check_values()?;
        let all = steps.before.iter().chain(&steps.after);
        if all.clone().count() > 100 || all.clone().filter(|s| s.kind == "script").count() > 8 {
            return Err("每次最多运行 100 个步骤，其中脚本最多 8 个".into());
        }
        if !allow_js && all.clone().any(|s| s.kind == "script") {
            return Err("需要明确授权才能运行 JavaScript".into());
        }
        Ok(Self {
            steps,
            request_name: String::new(),
            request_id: String::new(),
            engine: Default::default(),
            vars: Vars::new(),
            globals: ctx.local.merged("", &m.variables),
            collection: c
                .map(|col| ctx.local.merged(&collection_key(&col.id), &col.variables))
                .unwrap_or_default(),
            collection_id: c.map(|col| collection_key(&col.id)),
            env: ctx.environment_vars(m)?,
            iteration: ctx.data.clone(),
            env_id: env_key(&ctx.environment),
            old: ctx.local.clone(),
            request: Http::default(),
            report: Report::default(),
        })
    }
    fn write(&mut self, scope: &str, k: &str, value: Option<String>) -> Result<()> {
        let key = k.trim();
        if key.is_empty()
            || key.len() > 256
            || key.contains(['{', '}', '\n', '\r'])
            || key.starts_with('$')
        {
            return Err("变量名无效".into());
        }
        if value.as_ref().is_some_and(|s| s.len() > 256 * 1024) {
            return Err("变量值超过 256 KiB".into());
        }
        let change = |v: &mut Vars| {
            if let Some(val) = &value {
                v.insert(key.to_string(), val.clone());
            } else {
                v.remove(key);
            }
        };
        change(&mut self.vars);
        let id = match scope {
            "env" => {
                change(&mut self.env);
                self.env_id.clone()
            }
            "collection" => {
                change(&mut self.collection);
                self.collection_id.clone().ok_or("请先选择 Collection")?
            }
            "global" => {
                change(&mut self.globals);
                String::new()
            }
            "temp" | "" => {
                if self.engine.permissions.count > 0 {
                    self.report.temporary.insert(key.into(), value);
                }
                return Ok(());
            }
            _ => return Err("变量作用域无效".into()),
        };
        let old = self
            .old
            .values
            .get(&id)
            .and_then(|vars| vars.get(key))
            .cloned();
        self.report.writes.insert((id, key.into()), (old, value));
        Ok(())
    }
    pub(crate) fn before(
        &mut self,
        h: &mut Http,
        vars: &mut Vars,
        origins: &mut Vars,
    ) -> Result<()> {
        let at = self.steps.before.partition_point(|s| s.timing != "presend");
        let later = self.steps.before.split_off(at);
        self.phase(h, vars, origins, "前置")?;
        self.steps.before = later;
        Ok(())
    }
    pub(crate) fn presend(
        &mut self,
        h: &mut Http,
        vars: &mut Vars,
        origins: &mut Vars,
    ) -> Result<()> {
        if !self.steps.before.is_empty() {
            self.phase(h, vars, origins, "发送前")?
        }
        if !self.steps.after.iter().any(|s| s.kind == "script") {
            self.engine = Default::default();
        }
        Ok(())
    }
    fn phase(
        &mut self,
        h: &mut Http,
        vars: &mut Vars,
        origins: &mut Vars,
        phase: &str,
    ) -> Result<()> {
        self.vars = std::mem::take(vars);
        self.request = std::mem::take(h);
        for (i, s) in std::mem::take(&mut self.steps.before).iter().enumerate() {
            let label = format!("{phase} {} · {}", i + 1, title(&s.kind));
            self.step(s, None, None)
                .map_err(|e| format!("{label} · {e}"))?;
            if self.report.skipped {
                break;
            }
            self.report.lines.push(format!("通过  {label}"));
        }
        for name in self.vars.keys() {
            if !name.starts_with('$') {
                origins.entry(name.clone()).or_insert_with(|| "前置".into());
            }
        }
        *h = std::mem::take(&mut self.request);
        *vars = if self.steps.after.is_empty() {
            std::mem::take(&mut self.vars)
        } else {
            self.vars.clone()
        };
        Ok(())
    }
    pub(crate) fn capture(&mut self, h: &Http) {
        if self.steps.after.iter().any(|s| s.kind == "script") {
            self.request = h.clone();
        } else {
            self.engine = Default::default();
        }
    }
    pub(crate) fn needs_json(&self) -> bool {
        self.steps.after.iter().any(|s| {
            matches!(s.kind.as_str(), "assert" | "extract")
                && s.target.trim().starts_with(['$', '/'])
        })
    }
    pub(crate) fn after(mut self, res: &mut Response, parsed: Option<&Value>) -> Report {
        for (i, s) in std::mem::take(&mut self.steps.after).iter().enumerate() {
            let label = format!("后置 {} · {}", i + 1, title(&s.kind));
            match self.step(s, Some(res), parsed) {
                Ok(()) => self.report.lines.push(format!("通过  {label}")),
                Err(e) => {
                    let reason = format!("{label} · {e}");
                    self.report.lines.push(format!("失败  {reason}"));
                    res.failures.push(reason);
                }
            }
        }
        if !res.failures.is_empty() || res.status >= 400 {
            self.report.temporary.clear();
        }
        if !self.report.writes.is_empty() && (!res.failures.is_empty() || res.status >= 400) {
            self.report.writes.clear();
            self.report.lines.push("请求或断言失败，保留原变量".into());
        }
        self.report
    }
    fn step(&mut self, s: &Step, res: Option<&Response>, json: Option<&Value>) -> Result<()> {
        let key = s.name.trim();
        match s.kind.as_str() {
            "set" => self.write(&s.scope, key, Some(expand(&s.value, &self.vars)?))?,
            "unset" => self.write(&s.scope, key, None)?,
            "header" | "query" if res.is_none() => {
                if key.is_empty() {
                    return Err("缺少参数名".into());
                }
                let v = expand(&s.value, &self.vars)?;
                let fields = if s.kind == "header" {
                    &mut self.request.headers
                } else {
                    &mut self.request.query
                };
                fields.retain(|f| {
                    if s.kind == "header" {
                        !f.name.eq_ignore_ascii_case(key)
                    } else {
                        f.name != key
                    }
                });
                fields.push(Field::new(key, v));
            }
            "sign" if res.is_none() => {
                let mut data = s.value.clone();
                if data.contains("{{$body}}") {
                    data = data.replace("{{$body}}", &self.request.body);
                }
                if data.contains("{{$path}}") {
                    data = data.replace("{{$path}}", &self.request.path);
                }
                let value = scripts::sign(
                    &s.op,
                    &expand(&data, &self.vars)?,
                    &expand(&s.key, &self.vars)?,
                    &s.format,
                )?;
                self.write(&s.scope, key, Some(value))?;
            }
            "extract" | "assert" => {
                let got = actual(res.ok_or("请放在后置操作中")?, json, &s.target)?;
                if s.kind == "extract" {
                    let value = got.filter(|v| v != "null").ok_or("未找到提取目标")?;
                    self.write(&s.scope, key, Some(value))?;
                } else if !check(got.as_deref(), &s.op, &expand(&s.value, &self.vars)?)? {
                    return Err(format!(
                        "{} 断言不通过",
                        s.target.chars().take(100).collect::<String>()
                    ));
                } else if s.target.trim() == "status" && matches!(s.op.as_str(), "eq" | "") {
                    self.report.expected_status = true;
                }
            }
            "script" => {
                let h = &self.request;
                if s.value.trim().is_empty() {
                    return Ok(());
                }
                let parts: Vec<_> = h.parts.iter().filter(|p| p.kind != "file").collect();
                let payload = json!({"source":s.value,"iteration":self.iteration,"index":self.engine.permissions.iteration,"count":self.engine.permissions.count.max(1),"id":self.request_id,"name":self.request_name,"vars":self.vars,"env":self.env,"globals":self.globals,"collection":self.collection,
                    "request":{"url":h.path,"method":h.method,"headers":h.headers,"query":h.query,"parts":parts,"mode":h.mode,
                        "body":if h.mode=="file"{""}else{&h.body}},
                    "response":res.map(|r|json!({"code":r.status,"size":r.bytes,"status":reqwest::StatusCode::from_u16(r.status).ok().and_then(|s|s.canonical_reason()),"body":r.body,"headers":r.headers,
                        "responseTime":r.elapsed_ms,"binary":r.binary,"incomplete":r.truncated||r.binary}))});
                let result = self.engine.evaluate(payload, &mut self.report.lines)?;
                self.report.expected_status |= result.expected_status && res.is_some();
                if result.skip {
                    if res.is_some() {
                        return Err("只能在前置脚本跳过请求".into());
                    }
                    self.report.skipped = true;
                }
                if result.next.is_some() {
                    self.report.next = result.next;
                }
                if result.visual.is_some() {
                    self.report.visual = result.visual;
                }
                for write in result.writes {
                    self.write(&write.scope, &write.key, write.value)?;
                }
                if res.is_none() {
                    if let Some(v) = result.url {
                        self.request.path = v
                    }
                    if let Some(v) = result.method {
                        self.request.method = v
                    }
                    if let Some(v) = result.body {
                        if self.request.mode == "file" {
                            return Err("脚本不能设置上传路径".into());
                        }
                        self.request.body = v;
                        self.request.strip_json_comments()?;
                    }
                    if let Some(parts) = result.parts {
                        if !matches!(self.request.mode.as_str(), "form" | "multipart")
                            || parts.iter().any(|p| p.kind == "file")
                        {
                            return Err("脚本不能设置文件或非表单正文".into());
                        }
                        // 文件路径不暴露给脚本，也不能由脚本新增或替换。
                        let mut fields = parts.into_iter();
                        self.request.parts.retain_mut(|p| {
                            if p.kind == "file" {
                                true
                            } else if let Some(field) = fields.next() {
                                *p = field;
                                true
                            } else {
                                false
                            }
                        });
                        self.request.parts.extend(fields);
                    }
                    if let Some(v) = result.headers {
                        self.request.headers = v
                    }
                    if let Some(v) = result.query {
                        self.request.query = v
                    }
                }
                for test in result.tests {
                    self.report.lines.push(format!("通过  脚本断言 · {test}"));
                }
            }
            _ => return Err("操作类型或所处阶段不支持".into()),
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_comments_are_removed_before_signing_and_expansion() {
        let mut it = Item::new("测试", "POST", "http://localhost/shelves");
        let m = Manifest::new("测试");
        let mut ctx = Context::default();
        ctx.runtime.insert("n".into(), "2".into());
        it.request.mode = "json".into();
        it.request.body = r#"{"n":{{n}}} // 忽略 {{未定义}}"#.into();
        it.hooks.before = vec![
            Step {
                kind: "sign".into(),
                name: "digest".into(),
                op: "SHA256".into(),
                value: "{{$body}}".into(),
                ..Default::default()
            },
            Step {
                kind: "header".into(),
                name: "X-Test".into(),
                value: "{{digest}}".into(),
                ..Default::default()
            },
        ];
        let plan = prepare_run(&m, &it, &ctx, false).unwrap();
        assert_eq!(plan.http.body.trim(), r#"{"n":2}"#);
        assert_eq!(
            plan.http
                .headers
                .iter()
                .find(|f| f.name == "X-Test")
                .unwrap()
                .value,
            scripts::sign("SHA256", &plan.http.body, "", "").unwrap()
        );
        let curl = plan.curl(true).unwrap();
        assert!(curl.contains("{{n}}") && !curl.contains("忽略"));
        it.hooks.before.clear();
        it.request.body = "/* 未结束".into();
        assert!(prepare(&m, &it, &ctx).is_err());
        it.request.mode = "raw".into();
        assert_eq!(prepare(&m, &it, &ctx).unwrap().http.body, it.request.body);
    }

    #[test]
    fn scope_order_and_disabled_steps() {
        fn both(name: &str) -> Hooks {
            let s = Step {
                name: name.into(),
                ..Default::default()
            };
            Hooks {
                before: vec![s.clone()],
                after: vec![s],
            }
        }
        let mut m = Manifest::new("测试");
        m.hooks = both("项目");
        let mut c = Collection::new("服务");
        c.hooks = both("集合");
        for dir in ["甲", "甲/乙", "丙"] {
            c.folders.insert(
                dir.into(),
                Scope {
                    hooks: both(dir),
                    ..Default::default()
                },
            );
        }
        let mut it = Item::new("请求", "GET", "/a");
        it.service = c.id.clone();
        it.folder = "甲/乙".into();
        it.hooks = both("接口");
        it.hooks.before.push(Step {
            kind: "script".into(),
            enabled: false,
            ..Default::default()
        });
        m.services.push(c);
        let steps = pipeline(&m, &it);
        let names = |v: Vec<Step>| v.into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(steps.before), ["项目", "集合", "甲", "甲/乙", "接口"]);
        assert_eq!(names(steps.after), ["接口", "甲/乙", "甲", "集合", "项目"]);
    }
    #[test]
    fn failed_response_or_concurrent_change_preserves_local_values() {
        let mut m = Manifest::new("测试");
        m.environments.insert("开发".into(), Vars::new());
        let mut ctx = Context {
            environment: "开发".into(),
            ..Default::default()
        };
        let scope = env_key("开发");
        ctx.local
            .values
            .insert(scope.clone(), Vars::from([("token".into(), "old".into())]));
        let mut hooks = Hooks::default();
        for (name, target) in [
            ("token", "$.data[0]"),
            ("id", "header.x-id"),
            ("sid", "cookie.sid"),
            ("match", "regex:([a-z]+)99"),
        ] {
            hooks.after.push(Step {
                kind: "extract".into(),
                scope: "env".into(),
                name: name.into(),
                target: target.into(),
                ..Default::default()
            });
        }
        hooks.after.push(Step {
            kind: "assert".into(),
            target: "elapsedMs".into(),
            op: "lt".into(),
            value: "500".into(),
            ..Default::default()
        });
        let run = |ctx: &Context, status, elapsed_ms| {
            let mut res = Response {
                status,
                elapsed_ms,
                body: r#"{"data":["new99"]}"#.into(),
                headers: vec![
                    ("X-Id".into(), "123".into()),
                    ("Set-Cookie".into(), "sid=abc; Secure".into()),
                ],
                ..Default::default()
            };
            let parsed = serde_json::from_str(&res.body).unwrap();
            Run::new(hooks.clone(), &m, None, ctx, false)
                .unwrap()
                .after(&mut res, Some(&parsed))
        };
        assert!(!run(&ctx, 401, 22).commit(&mut ctx.local, &m).unwrap());
        assert!(!run(&ctx, 200, 501).commit(&mut ctx.local, &m).unwrap());
        assert_eq!(ctx.local.values[&scope]["token"], "old");
        let mut stale = run(&ctx, 200, 22);
        let mut ok = run(&ctx, 200, 30);
        assert!(ok.commit(&mut ctx.local, &m).unwrap());
        assert!(stale.commit(&mut ctx.local, &m).is_err());
        let vars = &ctx.local.values[&scope];
        for (name, value) in [
            ("id", "123"),
            ("token", "new99"),
            ("sid", "abc"),
            ("match", "new"),
        ] {
            assert_eq!(vars[name], value);
        }
    }
    #[test]
    fn import_steps_requires_opt_in_and_leaves_them_disabled() {
        let src=json!({"environments":[{"name":"测试","baseUrl":"https://example.org","variables":[{"name":"custom","value":"local-test","isSecret":true}]}],
            "commonScripts":[{"id":40,"content":"pm.variables.set('x',1)"}],
            "apiCollection":[{"name":"登录","api":{"method":"POST","path":"/login",
                "preProcessors":[{"type":"commonScript","executionTiming":"presend","data":[40,41]}],
                "postProcessors":[{"type":"extractor","data":{"subject":"responseJson","expression":"$.data.token","variableName":"token","variableType":"environment"}},
                    {"type":"assertion","data":{"subject":"httpCode","comparison":"equal","value":200}}]}}]}).to_string();
        let plain = import(&src).unwrap();
        assert!(plain.items[0].hooks.is_empty() && plain.environments.is_empty());
        let batch = import_with_steps(&src, true).unwrap();
        let h = &batch.items[0].hooks;
        assert!(!h.active());
        assert_eq!(h.before[0].value, "pm.variables.set('x',1)");
        assert_eq!(h.before[0].timing, "presend");
        assert_eq!(h.after[0].scope, "env");
        assert_eq!(h.after[1].target, "status");
        assert_eq!(batch.environments["测试"]["custom"], "{{CUSTOM}}");
        assert!(batch.notes.iter().any(|s| s.contains("未找到引用")));
        let pm=import_with_steps(r#"{"item":[{"name":"登录","event":[{"listen":"test","script":{"exec":["let i=1;","i++;"]}}],"request":{"method":"GET","url":"https://example.org"}}]}"#,true).unwrap();
        let h = &pm.items[0].hooks;
        assert!(!h.active());
        assert_eq!(h.after[0].value, "let i=1;\ni++;");
    }
    #[test]
    fn collection_writes_only_apply_to_their_own_collection() {
        let mut m = Manifest::new("测试");
        m.services = vec![Collection::new("甲"), Collection::new("乙")];
        let mut ctx = Context::default();
        let mut run = Run::new(Hooks::default(), &m, Some(&m.services[0]), &ctx, false).unwrap();
        run.write("collection", "page", Some("100".into())).unwrap();
        let mut r = run.after(
            &mut Response {
                status: 200,
                ..Default::default()
            },
            None,
        );
        assert!(r.commit(&mut ctx.local, &m).unwrap());
        let mut it = Item::new("接口", "GET", "https://example.org/{{page}}");
        it.service = m.services[0].id.clone();
        assert_eq!(
            prepare(&m, &it, &ctx).unwrap().http.path,
            "https://example.org/100"
        );
        it.service = m.services[1].id.clone();
        assert!(prepare(&m, &it, &ctx).is_err());
    }
    #[test]
    fn prepare_thousand_variables_and_sign() {
        let mut m = Manifest::new("性能测试");
        let values = (0..1000)
            .map(|i| (format!("p{i}"), i.to_string()))
            .collect::<Vars>();
        m.environments.insert("测试".into(), values);
        let ctx = Context {
            environment: "测试".into(),
            ..Default::default()
        };
        let mut it = Item::new("测试", "POST", "https://example.org/{{p999}}");
        it.request.body = r#"{"id":{{p5}}}"#.into();
        it.request.mode = "json".into();
        it.hooks.before = vec![
            Step {
                name: "now".into(),
                value: "{{$timestampMs}}".into(),
                ..Default::default()
            },
            Step {
                kind: "sign".into(),
                name: "signature".into(),
                op: "HMAC-SHA256".into(),
                key: "{{p12}}".into(),
                value: "{{$body}}".into(),
                ..Default::default()
            },
            Step {
                kind: "header".into(),
                name: "X-Signature".into(),
                value: "{{signature}}".into(),
                ..Default::default()
            },
        ];
        let mut times = vec![];
        for _ in 0..50 {
            let now = std::time::Instant::now();
            let plan = prepare_run(&m, &it, &ctx, false).unwrap();
            times.push(now.elapsed().as_micros());
            assert!(plan.http.path.ends_with("/999"));
            assert_eq!(
                plan.http
                    .headers
                    .iter()
                    .find(|f| f.name == "X-Signature")
                    .unwrap()
                    .value
                    .len(),
                64
            );
        }
        times.sort_unstable();
        println!("hooks_prepare_1000_us p50={} p95={}", times[24], times[47]);
        it.hooks.before[1].key = "literal-secret".into();
        assert!(prepare_run(&m, &it, &ctx, false).is_err());
    }
}
