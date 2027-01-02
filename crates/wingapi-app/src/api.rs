//! 桌面和 CLI 共用的导入、变量解析、预览、执行与断言。
use super::{Token, curl};
use crate::hooks::{LocalValues, Report, Run, pipeline};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
pub use wingapi_domain::api::*;
pub use wingapi_http::{certificates, client::{Response, sse::Event, BODY_LIMIT}, proxy, session};
pub use wingapi_workspace::{
    import::{Batch, ImportFormats},
    project::{SavedRequest, Workspace, atomic, document_source, read_text, sanitize},
};

pub fn import(text: &str) -> Result<Batch> {
    import_with_steps(text, false)
}
pub fn import_with_steps(text: &str, include_steps: bool) -> Result<Batch> {
    inspect_import(text, include_steps).map(|(batch, _)| batch)
}
pub fn inspect_import(text: &str, include_steps: bool) -> Result<(Batch, crate::compat::Report)> {
    inspect_import_enabled(text, include_steps, true)
}
pub fn inspect_postman_directory(
    path: &std::path::Path,
    include_steps: bool,
) -> Result<(Batch, crate::compat::Report)> {
    let mut data = wingapi_workspace::import::directory(path, include_steps)?;
    let report = crate::compat::batch(&mut data)?;
    Ok((data, report))
}
pub fn inspect_import_enabled(
    text: &str,
    include_steps: bool,
    formats: impl Into<ImportFormats>,
) -> Result<(Batch, crate::compat::Report)> {
    let mut data = parse_import(text, include_steps, formats.into())?;
    let report = crate::compat::batch(&mut data)?;
    Ok((data, report))
}

fn parse_import(text: &str, include_steps: bool, formats: ImportFormats) -> Result<Batch> {
    if !curl::looks_like(text) {
        return wingapi_workspace::import::parse_enabled(text, include_steps, formats);
    }
    let mut d = curl::parse(text)?;
    let col = Collection::new("cURL");
    d.service = col.id.clone();
    Ok(Batch {
        source: "cURL".into(),
        collection: Some(col),
        items: vec![d],
        ..Batch::default()
    })
}
#[derive(Default, Clone, PartialEq)]
pub struct Context {
    pub proxies: proxy::Routes,
    pub local: LocalValues,
    pub environment: String,
    pub personal: Vars,
    pub data: Vars,
    pub runtime: Vars,
}
impl Context {
    pub fn proxy(&self) -> Option<std::sync::Arc<proxy::Route>> {
        self.proxies.get(&self.environment).or_else(|| self.proxies.get(""))
            .filter(|route| route.config().mode != proxy::Mode::Direct).cloned()
    }
}
pub struct Plan {
    pub(crate) run: Option<Box<Run>>,
    login: session::Session,
    uses_vault: bool,
    inherit_auth: bool,
    pub http: Http,
    pub checks: Vec<Value>,
    pub origins: Vars,
    pub redacted: Http,
}
impl Plan {
    pub fn page_large_text(&mut self, create: fn() -> std::io::Result<std::fs::File>) {
        self.login.page_file = Some(create);
    }
    pub fn capture(&mut self, log: crate::capture::Log) {
        // Vault 值可能出现在任意业务字段，不对授权过 Vault 的请求取样。
        if !self.uses_vault {
            self.login.capture = Some(log);
        }
    }
    pub fn skipped(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.report.skipped)
    }
    pub fn certificates(&mut self, bindings: certificates::Bindings) {
        self.login.certificates = Some(bindings);
    }
    pub fn attach(&mut self, login: session::Session) {
        self.login.cookies = login.cookies;
        if self.inherit_auth {
            self.login.oauth = login.oauth;
        }
    }
    pub fn curl(&self, redact: bool) -> Result<String> {
        curl::export(if redact { &self.redacted } else { &self.http })
    }
    pub fn preview(&self) -> String {
        let h = &self.http;
        let mut s = format!("{} {}\n", h.method, h.path);
        for k in &h.headers {
            s.push_str(&format!("\n{}: {}", k.name, k.value))
        }
        s.push_str("\n\n");
        s.push_str(&h.body);
        for f in h.parts.iter().filter(|x| x.enabled) {
            s.push_str(&format!("{} = {}\n", f.name, f.value))
        }
        if !self.origins.is_empty() {
            s.push_str("\n\n变量来源\n");
            for (k, v) in &self.origins {
                s.push_str(&format!("{k} · {v}\n"));
            }
        }
        s
    }
}
pub(crate) fn expand(input: &str, vars: &Vars) -> Result<String> {
    expand_with(input, true, |key| {
        vars.get(key)
            .map(String::as_str)
            .ok_or_else(|| format!("缺少变量 {key}"))
    })
}

fn expand_with<'a>(
    input: &str,
    generate: bool,
    mut lookup: impl FnMut(&str) -> Result<&'a str>,
) -> Result<String> {
    let mut text = input.to_owned();
    for _ in 0..16 {
        if !text.contains("{{") {
            return Ok(text);
        }
        let mut src = &text[..];
        let mut result = String::new();
        while let Some((before, tail)) = src.split_once("{{") {
            let (key, rest) = tail.split_once("}}").ok_or("变量缺少右花括号")?;
            let key = key.trim();
            result.push_str(before);
            if generate
                && key.starts_with("$random")
                && let Some(value) = crate::postman::generate(key)
            {
                result.push_str(&value);
            } else {
                result.push_str(lookup(key)?);
            }
            if result.len() > 16 * 1024 * 1024 {
                return Err("变量展开过大".into());
            }
            src = rest;
        }
        result.push_str(src);
        text = result
    }
    Err("变量循环引用或嵌套过深".into())
}
// 对展开变量后的真实值做检查。保留原文，避免大整数、前导零或小数精度被改写。
fn validate_field(name: &str, value: &str, kind: &str, multipart: bool) -> Result<()> {
    let v = value.trim();
    let digits = v.strip_prefix('-').unwrap_or(v);
    let expected = match kind {
        "file" if !multipart => {
            return Err(format!("参数 {name} 需要使用正文中的 form-data 上传文件"));
        }
        "file" if name.trim().is_empty() => return Err("请填写上传文件的参数名".into()),
        "file" if v.is_empty() => return Err(format!("请为参数 {name} 选择文件")),
        _ if value.is_empty() => return Ok(()),
        "integer" if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) => "整数",
        "number" if serde_json::from_str::<serde_json::Number>(v).is_err() => "数字",
        "boolean" if !matches!(v, "true" | "false") => "true 或 false",
        "array" if !serde_json::from_str::<Value>(v).is_ok_and(|j| j.is_array()) => "JSON 数组",
        "object" if !serde_json::from_str::<Value>(v).is_ok_and(|j| j.is_object()) => "JSON 对象",
        _ => return Ok(()),
    };
    Err(format!("参数 {name} 需要填写{expected}"))
}
pub fn prepare(m: &Manifest, item: &Item, ctx: &Context) -> Result<Plan> {
    prepare_preview(m,item,ctx,None)
}
pub fn prepare_preview(m: &Manifest, item: &Item, ctx: &Context, missing: Option<&mut Vec<String>>) -> Result<Plan> {
    if pipeline(m, item).active() {
        return Err("包含前后置操作，静态预览和 AI 不会执行。请使用发送前预览。".into());
    }
    build(m, item, ctx, None, None, missing)
}

/// 只导出编辑器中的请求，不执行前后置操作，也不返回可发送的计划。
pub fn export_curl(m: &Manifest, item: &Item, ctx: &Context, redact: bool) -> Result<String> {
    build(m, item, ctx, None, None, None)?.curl(redact)
}

/// 证书匹配和命令使用同一次变量展开，避免动态地址发生变化。
pub fn export_https_curl(m: &Manifest, item: &Item, ctx: &Context) -> Result<(url::Url, String)> {
    let mut http = build(m, item, ctx, None, None, None)?.http;
    let url = url::Url::parse(&http.path)
        .ok()
        .filter(|u| u.scheme() == "https" && u.has_host())
        .ok_or("带证书的 cURL 仅支持 HTTPS 地址")?;
    // cURL 的证书参数对整个命令生效，不能随重定向带到其他主机。
    http.follow = false;
    Ok((url, curl::export(&http)?))
}

pub fn prepare_run(m: &Manifest, item: &Item, ctx: &Context, allow_js: bool) -> Result<Plan> {
    prepare_with_permissions(m, item, ctx, allow_js, Default::default())
}

pub fn prepare_with_permissions(
    m: &Manifest,
    item: &Item,
    ctx: &Context,
    allow_js: bool,
    permissions: crate::scripts::Permissions,
) -> Result<Plan> {
    prepare_interactive(m, item, ctx, allow_js, permissions, None)
}

/// 桌面发送失败时可取回实际缺失的键，避免为了提示而重复执行脚本。
pub fn prepare_interactive(
    m: &Manifest,
    item: &Item,
    ctx: &Context,
    allow_js: bool,
    permissions: crate::scripts::Permissions,
    missing: Option<&mut Vec<String>>,
) -> Result<Plan> {
    prepare_steps(m, item, ctx, allow_js, permissions, missing, None)
}

/// 桌面单次发送可以在前置操作失败或网络中断时保留已产生的日志。
pub fn prepare_steps(
    m: &Manifest,
    item: &Item,
    ctx: &Context,
    allow_js: bool,
    permissions: crate::scripts::Permissions,
    missing: Option<&mut Vec<String>>,
    console: Option<&mut Vec<String>>,
) -> Result<Plan> {
    let steps = pipeline(m, item);
    if !steps.active() {
        return build(m, item, ctx, None, Some(&permissions), missing);
    }
    let mut run = Run::new(steps, m, m.collection(&item.service), ctx, allow_js)?;
    run.engine.console = console.is_some() && permissions.vault.is_empty();
    run.engine.permissions = permissions;
    run.engine.permissions.proxy = ctx.proxy();
    run.request_id = if item.postman_id.is_empty() {
        item.id.clone()
    } else {
        item.postman_id.clone()
    };
    run.request_name = item.name.clone();
    let mut run = Box::new(run);
    let result = build(m, item, ctx, Some(&mut run), None, missing);
    if let Some(lines) = console {
        *lines = std::mem::take(&mut run.report.lines);
    }
    let mut plan = result?;
    plan.run = Some(run);
    Ok(plan)
}

// 发送、悬停和设置表共用解析顺序。设置表只查编辑层级之后的来源。
fn layers<'a>(
    m: &'a Manifest,
    (service, folder): (&str, &str),
    ctx: &'a Context,
    key: Option<&str>,
    mut after: Option<&str>,
    mut add: impl FnMut(&str, &'a str, &str, bool),
) -> Result<Option<&'a Auth>> {
    let mut auth = None;

    let mut layer =
        |map: Option<&'a Vars>, label: &str, scope: Option<&str>, base: Option<(&'a str, bool)>| {
            if after.is_some() {
                if after == scope {
                    after = None;
                }
                return;
            }
            if let Some((v, local)) = base
                && !v.is_empty()
                && key.is_none_or(|k| k == "baseUrl")
            {
                add("baseUrl", v, label, local);
            }
            let disabled = scope.and_then(|s| ctx.local.disabled.get(s));
            let mut visit = |k: &str, v: &'a str, local| {
                if !disabled.is_some_and(|d| d.contains(k)) {
                    add(k, v, label, local);
                }
            };
            for (values, local) in [
                (map, false),
                (scope.and_then(|s| ctx.local.values.get(s)), true),
            ] {
                if let Some(values) = values {
                    if let Some(k) = key {
                        if let Some(v) = values.get(k) {
                            visit(k, v, local)
                        }
                    } else {
                        for (k, v) in values {
                            visit(k, v, local)
                        }
                    }
                }
            }
        };

    layer(Some(&m.variables), "项目", Some(""), None);
    let col = m.collection(service);
    if let Some(c) = col {
        layer(None, "服务", None, Some((&c.base_url, false)));
        layer(
            Some(&c.variables),
            "Collection",
            Some(&crate::hooks::collection_key(&c.id)),
            None,
        );
        auth = Some(&c.auth);
        let mut path = String::new();
        for part in folder.split('/').filter(|s| !s.is_empty()) {
            if !path.is_empty() {
                path.push('/')
            }
            path.push_str(part);
            // 只有本地变量的目录可能仅存在于请求路径中。
            let folder = c.folders.get(&path);
            layer(
                folder.map(|s| &s.variables),
                &format!("目录 {path}"),
                Some(&crate::hooks::folder_key(&c.id, &path)),
                None,
            );
            if let Some(s) = folder && !s.auth.kind.is_empty() {
                auth = Some(&s.auth)
            }
        }
    }
    let env = if ctx.environment.is_empty() {
        None
    } else {
        Some(m.environments.get(&ctx.environment).ok_or("环境不存在")?)
    };
    let scope = crate::hooks::env_key(&ctx.environment);
    layer(env, "环境", Some(&scope), None);
    if let Some(c) = col {
        let k = format!("baseUrl.{}", c.id);
        if !ctx
            .local
            .disabled
            .get(&scope)
            .is_some_and(|d| d.contains(&k))
        {
            let local = ctx.local.values.get(&scope).and_then(|v| v.get(&k));
            let shared = env.and_then(|v| v.get(&k));
            if let Some(url) = local.or(shared) {
                layer(None, "环境服务地址", None, Some((url, local.is_some())));
            }
        }
    }
    layer(Some(&ctx.personal), "个人", None, None);
    layer(Some(&ctx.data), "数据行", None, None);
    layer(Some(&ctx.runtime), "运行", None, None);
    Ok(auth)
}

const DYNAMIC: &[&str] = &[
    "$timestamp",
    "$timestampMs",
    "$guid",
    "$randomUUID",
    "$randomInt",
];

fn dynamic(name: &str) -> bool {
    DYNAMIC.contains(&name) || crate::postman::DYNAMIC.contains(&name)
}

/// 查询会覆盖编辑行的最终来源。新建、改名的变量也可查询，不读取或展开它的值。
pub fn variable_override(
    m: &Manifest,
    scope: (&str, &str),
    ctx: &Context,
    edited: &str,
    name: &str,
) -> Option<(String, bool)> {
    if dynamic(name) {
        return Some(("内置动态变量".into(), false));
    }
    let mut source = None;
    layers(
        m,
        scope,
        ctx,
        Some(name),
        Some(edited),
        |_, _, label, local| {
            source = Some((label.to_owned(), local));
        },
    )
    .ok()?;
    source
}

/// 补全只列出有效定义及其最终来源，不展开变量或运行脚本。
pub fn variable_candidates(
    m: &Manifest,
    scope: (&str, &str),
    ctx: &Context,
) -> Result<std::collections::BTreeMap<String, (String, bool)>> {
    let mut names = std::collections::BTreeMap::new();
    layers(m, scope, ctx, None, None, |key, _, label, local| {
        if !key.is_empty() && key == key.trim() && !key.contains(['{', '}', '\n', '\r']) {
            names.insert(key.to_owned(), (label.to_owned(), local));
        }
    })?;
    for &key in DYNAMIC.iter().chain(crate::postman::DYNAMIC.iter()) {
        names.insert(key.into(), ("内置动态变量".into(), false));
    }
    Ok(names)
}

/// 按优先级从高到低列出来源。动态值只在真正运行请求时生成。
pub struct VariableInfo {
    pub sources: Vec<(String, bool)>,
    pub value: Result<Option<String>>,
}

pub fn variable_info(m: &Manifest, scope: (&str, &str), ctx: &Context, name: &str) -> VariableInfo {
    let mut sources = Vec::new();
    let mut generated = false;
    let mut first = true;
    let value = expand_with(&format!("{{{{{name}}}}}"), false, |key| {
        let mut found = None;
        layers(m, scope, ctx, Some(key), None, |_, v, label, local| {
            if first {
                sources.push((label.to_owned(), local));
            }
            found = Some(v);
        })?;
        if dynamic(key) {
            generated = true;
            if first {
                sources.push(("内置动态变量".into(), false));
            }
            found = Some("");
        }
        first = false;
        found.ok_or_else(|| format!("缺少变量 {key}"))
    })
    .map(|text| (!generated).then_some(text));
    sources.reverse();
    VariableInfo { sources, value }
}

// 仅在发送副本展开失败时扫描，复用前置脚本、继承认证和 Vault 授权处理后的结果。
fn missing_variables(h: &Http, vars: &Vars) -> Result<Vec<String>> {
    let mut missing = std::collections::BTreeSet::new();
    let mut scan = |s: &str| -> Result<()> {
        if !s.contains("{{") {
            return Ok(());
        }
        expand_with(s, false, |key| {
            if let Some(v) = vars.get(key) {
                return Ok(v.as_str());
            }
            if !key.starts_with('$')
                && !key.starts_with("vault:")
                && !key.is_empty()
                && key.len() <= 256
                && !key.contains(['{', '}', '\n', '\r'])
            {
                missing.insert(key.to_owned());
                if missing.len() > 512 {
                    return Err("缺失变量超过 512 个，请检查请求".into());
                }
            }
            Ok("")
        })?;
        Ok(())
    };
    let path = h.path.trim();
    if path.starts_with('/') && !path.starts_with("//") {
        scan("{{baseUrl}}")?;
    }
    scan(path)?;
    for v in h.params.values() {
        scan(v)?;
    }
    let form = matches!(h.mode.as_str(), "form" | "multipart");
    for f in h
        .query
        .iter()
        .chain(&h.headers)
        .chain(&h.cookies)
        .chain(h.parts.iter().filter(|_| form))
        .filter(|f| f.enabled)
    {
        scan(&f.name)?;
        scan(&f.value)?;
    }
    if !form || h.mode == "form" && h.parts.is_empty() {
        scan(&h.body)?;
    }
    let auth = &h.auth;
    scan(&auth.name)?;
    scan(&auth.value)?;
    Ok(missing.into_iter().collect())
}

/// 协议调试页共享项目、环境和本地变量，不隐式读取 Vault。
pub fn protocol_variables(m: &Manifest, ctx: &Context) -> Result<Vars> {
    let mut vars = Vars::new();
    layers(m, ("", ""), ctx, None, None, |k, v, _, _| {
        if !k.starts_with("vault:") {
            vars.insert(k.to_owned(), v.to_owned());
        }
    })?;
    add_dynamic(&mut vars, false);
    Ok(vars)
}

fn add_dynamic(vars: &mut Vars, postman: bool) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    vars.insert("$timestamp".into(), now.as_secs().to_string());
    let guid = id("guid");
    let uuid = &guid[5..];
    let uuid = format!(
        "{}-{}-{}-{}-{}",
        &uuid[..8],
        &uuid[8..12],
        &uuid[12..16],
        &uuid[16..20],
        &uuid[20..]
    );
    vars.insert("$randomUUID".into(), uuid.clone());
    vars.insert(
        "$guid".into(),
        if postman { uuid } else { guid[5..].into() },
    );
    vars.insert("$timestampMs".into(), now.as_millis().to_string());
    vars.insert(
        "$randomInt".into(),
        (u32::from_str_radix(&guid[5..13], 16).unwrap_or_default() % 1001).to_string(),
    );
}

pub fn expand_protocol(text: &str, vars: &Vars) -> Result<String> {
    expand(text, vars)
}

/// 只解析前置操作运行前的目标来源，路径和查询参数可以由脚本稍后填入。
pub fn request_origin(m: &Manifest, item: &Item, ctx: &Context) -> Option<String> {
    let path = item.request.path.trim();
    let address = if path.starts_with('/') && !path.starts_with("//") {
        "{{baseUrl}}"
    } else {
        let start = path
            .split_once("://")
            .filter(|(scheme, _)| !scheme.contains(['/', '?', '#']))
            .map_or(0, |(scheme, _)| scheme.len() + 3);
        let end = path[start..]
            .find(['/', '?', '#'])
            .map_or(path.len(), |i| start + i);
        &path[..end]
    };
    let scope = (item.service.as_str(), item.folder.as_str());
    let url = expand_with(address, false, |name| {
        let mut value = None;
        layers(m, scope, ctx, Some(name), None, |_, v, _, _| value = Some(v))?;
        value
            .filter(|_| !dynamic(name))
            .ok_or_else(|| format!("无法确定变量 {name}"))
    })
    .ok()?;
    crate::scripts::origin(&url, false).ok()
}

pub fn variable_trace(m: &Manifest, item: &Item, ctx: &Context, name: &str) -> String {
    let mut labels = Vec::new();
    let mut empty = false;
    let scope = (item.service.as_str(), item.folder.as_str());
    if let Err(e) = layers(m, scope, ctx, Some(name), None, |_, v, label, local| {
        let mut source = label.to_owned();
        if label.starts_with("环境") && !ctx.environment.is_empty() {
            source.push_str(&format!(" {}", ctx.environment));
        }
        if local {
            source.push_str("（本地）")
        }
        labels.push(source);
        empty = v.is_empty();
    }) {
        return e;
    }
    if dynamic(name) {
        labels.push("内置动态变量".into());
        empty = false;
    }
    let mut text = format!("{{{{{name}}}}} · ");
    if let Some(source) = labels.pop() {
        text.push_str(&source);
        if empty {
            text.push_str("（空值）")
        }
        if !labels.is_empty() {
            labels.reverse();
            text.push_str(&format!(" · 覆盖 {}", labels.join(" → ")));
        }
    } else {
        text.push_str("缺失")
    }
    text
}

fn expand_request(h: &mut Http, vars: &Vars) -> Result<()> {
    let expand = |s: &str| expand(s, vars);
    h.path = expand(h.path.trim())?;
    if h.path.starts_with('/') && !h.path.starts_with("//") {
        h.path = format!("{}{}", expand("{{baseUrl}}")?.trim_end_matches('/'), h.path)
    }
    let (path, query) = h
        .path
        .split_once('?')
        .map_or((h.path.as_str(), String::new()), |(p, q)| {
            (p, format!("?{q}"))
        });
    let mut path = path.to_owned();
    for (k, v) in &h.params {
        let val = expand(v)?;
        if let Some(kind) = h.param_types.get(k) {
            validate_field(k, &val, kind, false)?;
        }
        let encoded = url::form_urlencoded::byte_serialize(val.as_bytes())
            .collect::<String>()
            .replace('+', "%20");
        if encoded.is_empty()
            && (path.contains(&format!("{{{k}}}")) || path.contains(&format!("/:{k}")))
        {
            return Err(format!("缺少路径参数 {k}"));
        }
        path = path.replace(&format!("{{{k}}}"), &encoded);
        path = path
            .split('/')
            .map(|s| {
                if s.strip_prefix(':') == Some(k) {
                    encoded.as_str()
                } else {
                    s
                }
            })
            .collect::<Vec<_>>()
            .join("/");
    }
    if path.contains(['{', '}']) || path.split('/').skip(3).any(|x| x.starts_with(':')) {
        return Err("路径参数没有填写".into());
    }
    h.path = path + &query;
    h.method = h.method.trim().to_string();
    // 只处理当前正文模式，隐藏的表单草稿不参与编码和预览。
    if !matches!(h.mode.as_str(), "form" | "multipart") {
        h.parts.clear();
    } else if h.mode == "multipart" || !h.parts.is_empty() {
        h.body.clear();
    }
    for f in h
        .query
        .iter_mut()
        .chain(&mut h.headers)
        .chain(&mut h.cookies)
        .filter(|f| f.enabled)
    {
        f.name = expand(&f.name)?;
        f.value = expand(&f.value)?;
        validate_field(&f.name, &f.value, &f.kind, false)?;
    }
    for f in h.parts.iter_mut().filter(|f| f.enabled) {
        f.name = expand(&f.name)?;
        f.value = expand(&f.value)?;
        validate_field(&f.name, &f.value, &f.kind, h.mode == "multipart")?;
    }
    h.auth.value = expand(&h.auth.value)?;
    h.auth.name = expand(&h.auth.name)?;
    h.body = expand(&h.body)?;
    Ok(())
}

fn build(
    m: &Manifest,
    item: &Item,
    ctx: &Context,
    mut run: Option<&mut Run>,
    permissions: Option<&crate::scripts::Permissions>,
    missing: Option<&mut Vec<String>>,
) -> Result<Plan> {
    let mut h = item.request.clone();
    // 只处理发送副本，注释不参与脚本、签名和变量展开。
    h.strip_json_comments()?;
    let body_template = h.body.contains("{{");
    let mut vars = Vars::new();
    let mut origins = Vars::new();
    let auth = layers(
        m,
        (&item.service, &item.folder),
        ctx,
        None,
        None,
        |k, v, label, _| {
            vars.insert(k.to_owned(), v.to_owned());
            origins.insert(k.to_owned(), label.to_owned());
        },
    )?;
    add_dynamic(
        &mut vars,
        m.collection(&item.service).is_some_and(|c| c.postman),
    );
    if h.auth.kind.is_empty()
        && let Some(auth) = auth
    {
        h.auth = auth.clone()
    }
    if let Some(r) = &mut run {
        r.before(&mut h, &mut vars, &mut origins)?;
        if r.report.skipped {
            return Ok(Plan {
                run: None,
                login: Default::default(),
                uses_vault: false,
                inherit_auth: false,
                http: Http::default(),
                checks: vec![],
                origins,
                redacted: Http::default(),
            });
        }
    }
    // Vault 的值只在授权发送时读取，不作为普通环境变量预先传给脚本。
    let grants = run
        .as_ref()
        .map(|r| &r.engine.permissions)
        .or(permissions)
        .filter(|g| !g.disabled && !g.vault.is_empty());
    let uses_vault = grants.is_some();
    if let Some(grants) = grants {
        for name in &grants.vault {
            let key = format!("vault:{name}");
            if (crate::postman::vault::referenced(&h) || vars.values().any(|v| v.contains(&key)))
                && let Some(value) =
                    crate::postman::vault::access(&grants.project, name, "get", None)?
            {
                vars.insert(key, value);
            }
        }
    }
    if let Err(error) = expand_request(&mut h, &vars) {
        if let Some(keys) = missing
            && error.starts_with("缺少变量 ")
            && !error.starts_with("缺少变量 vault:")
        {
            *keys = missing_variables(&h, &vars)?;
        }
        return Err(error);
    }
    if let Some(r) = &mut run {
        r.presend(&mut h, &mut vars, &mut origins)?;
    }
    let mut safe = h.clone();
    // 复制时还原自定义参数中的变量引用，避免个人值进入剪贴板。
    for (f, orig) in safe
        .headers
        .iter_mut()
        .chain(&mut safe.query)
        .chain(&mut safe.parts)
        .zip(
            item.request
                .headers
                .iter()
                .chain(&item.request.query)
                .chain(&item.request.parts),
        )
    {
        if orig.value.contains("{{") {
            f.value = orig.value.clone()
        }
    }
    if safe.auth.kind == "apikey" {
        safe.auth.value = "{{API_KEY}}".into()
    }
    let inherit_auth = h.auth.kind.is_empty();
    wingapi_http::client::encode(&mut h)?;
    wingapi_http::client::encode(&mut safe)?;
    let mut redacted = safe.sanitized();
    if body_template {
        redacted.body = item.request.sanitized().body;
        redacted.strip_json_comments()?;
    }
    if let Some((_, query)) = item.request.path.split_once('?')
        && query.contains("{{")
    {
        let original = item.request.sanitized();
        let q = original.path.split_once('?').unwrap().1;
        let extra = redacted
            .path
            .split_once('?')
            .map(|(_, v)| {
                v.split('&')
                    .skip(query.split('&').count())
                    .collect::<Vec<_>>()
                    .join("&")
            })
            .unwrap_or_default();
        redacted.path = format!("{}?{q}", redacted.path.split('?').next().unwrap());
        if !extra.is_empty() {
            redacted.path.push('&');
            redacted.path.push_str(&extra)
        }
    }
    if let Some(r) = run {
        r.capture(&h);
    }
    Ok(Plan {
        login: session::Session { proxy: ctx.proxy(), ..Default::default() },
        uses_vault,
        inherit_auth,
        run: None,
        http: h,
        checks: item.assert.clone(),
        origins,
        redacted,
    })
}
pub fn lookup<'a>(mut v: &'a Value, path: &str) -> Option<&'a Value> {
    if path.starts_with('/') {
        return v.pointer(path);
    }
    let mut rest = path.strip_prefix('$')?;
    while !rest.is_empty() {
        if let Some(s) = rest.strip_prefix('.') {
            let end = s.find(['.', '[']).unwrap_or(s.len());
            v = v.get(&s[..end])?;
            rest = &s[end..]
        } else {
            let s = rest.strip_prefix('[')?;
            let (i, end) = s.split_once(']')?;
            v = v.get(i.parse::<usize>().ok()?)?;
            rest = end
        }
    }
    Some(v)
}
// 控制小字段密集数组展开成数百万个堆对象的风险，不把长字符串中的标点算作结构。
pub fn body_json(text: &str) -> Option<Value> {
    if text.len() > 1024 * 1024 {
        let (mut quoted, mut escaped, mut nodes) = (false, false, 0);
        for b in text.bytes() {
            if escaped {
                escaped = false;
            } else if quoted && b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                quoted = !quoted;
            } else if !quoted && matches!(b, b',' | b'{' | b'[') {
                nodes += 1;
                if nodes > 524288 {
                    return None;
                }
            }
        }
    }
    serde_json::from_str(text).ok()
}
pub fn assertions(res: &Response, checks: &[Value]) -> Vec<String> {
    let parsed = parse_body(res, checks, None);
    check_values(res, checks, parsed.as_ref())
}

// 只在需要访问 JSON 字段时解析一次，基础断言与后置步骤共用结果。
fn parse_body(res: &Response, checks: &[Value], run: Option<&Run>) -> Option<Value> {
    if res.truncated || res.binary {
        return None;
    }
    if run.is_some_and(Run::needs_json)
        || checks.iter().any(|c| {
            c["target"]
                .as_str()
                .is_some_and(|s| s.starts_with(['$', '/']))
        })
    {
        return body_json(&res.body);
    }
    None
}

pub(crate) fn check_values(res: &Response, checks: &[Value], json: Option<&Value>) -> Vec<String> {
    let mut errors = vec![];
    for (i, rule) in checks.iter().enumerate() {
        let key = rule["target"].as_str().unwrap_or("");
        use std::borrow::Cow;
        let actual = match key {
            "status" => Some(Cow::Owned(json!(res.status))),
            "elapsedMs" | "time" => Some(Cow::Owned(json!(res.elapsed_ms))),
            k if k.starts_with("header.") => res
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(&k[7..]))
                .map(|(_, v)| Cow::Owned(json!(v))),
            k if k.starts_with(['$', '/']) && json.is_some() => {
                json.and_then(|j| lookup(j, k)).map(Cow::Borrowed)
            }
            _ => {
                errors.push(format!("[{}] {key} 目标无效或正文不完整", i + 1));
                continue;
            }
        };
        let ok = if let Some(val) = rule.get("equals") {
            actual.as_deref() == Some(val)
        } else if let Some(flag) = rule["exists"].as_bool() {
            actual.is_some() == flag
        } else if let Some(limit) = rule["lte"].as_f64() {
            actual.and_then(|v| v.as_f64()).is_some_and(|n| n <= limit)
        } else {
            false
        };
        if !ok {
            errors.push(format!("[{}] {key} 断言失败", i + 1))
        }
    }
    errors
}
pub fn execute(
    plan: Plan,
    token: Token,
    upload: bool,
    output: Option<PathBuf>,
    progress: impl FnMut(&Response),
) -> Result<Response> {
    execute_run(plan, token, upload, output, progress).map(|(response, _)| response)
}
pub fn execute_run(
    plan: Plan,
    token: Token,
    upload: bool,
    output: Option<PathBuf>,
    progress: impl FnMut(&Response),
) -> Result<(Response, Report)> {
    execute_run_view(plan, token, upload, output, progress).map(|(r, report, _)| (r, report))
}

/// 桌面视图可直接接管断言与后置操作已解析的正文。
pub fn execute_run_view(
    plan: Plan,
    token: Token,
    upload: bool,
    output: Option<PathBuf>,
    progress: impl FnMut(&Response),
) -> Result<(Response, Report, Option<Value>)> {
    execute_observed(plan, token, upload, output, progress, |_| {})
}

pub fn execute_observed(
    plan: Plan,
    token: Token,
    upload: bool,
    output: Option<PathBuf>,
    progress: impl FnMut(&Response),
    event: impl FnMut(&std::sync::Arc<Event>),
) -> Result<(Response, Report, Option<Value>)> {
    if plan.skipped() {
        return Ok((Response::default(), plan.run.unwrap().report, None));
    }
    if plan.http.has_files() && !upload {
        return Err("请先确认上传文件".into());
    }
    if output.as_ref().is_some_and(|p| p.exists()) {
        return Err("下载文件已存在，请选择新文件名".into());
    }
    let rt = crate::http_runtime()?;
    let ms = Duration::from_millis(plan.http.timeout_ms);
    let mut response = rt.block_on(async {
        tokio::select! {
            biased;
            _ = token.0 => Err("已取消".into()),
            _ = tokio::time::sleep(ms), if !ms.is_zero() => Err("请求超时".into()),
            result = wingapi_http::client::run_observed(
                plan.http, output.as_deref(), progress, plan.login, BODY_LIMIT, event
            ) => result,
        }
    })?;
    let parsed = parse_body(&response, &plan.checks, plan.run.as_deref());
    response.failures = check_values(&response, &plan.checks, parsed.as_ref());
    let mut report = match plan.run {
        Some(run) => run.after(&mut response, parsed.as_ref()),
        None => Report::default(),
    };
    if response.status >= 400 {
        report.expected_status |= plan
            .checks
            .iter()
            .any(|c| c["target"] == "status" && c["equals"] == response.status);
    }
    Ok((response, report, parsed))
}
pub fn timing(r: &Response) -> Value {
    let mut t = json!(r.timing);
    t["totalUs"] = json!(r.timing.total_us());
    t["reused"] = json!(r.timing.connect_us.is_none());
    t
}
pub fn summary(r: &Response) -> Value {
    let mut out = json!({"id":r.id,"status":r.status,"bytes":r.bytes,"firstMs":r.first_ms,"elapsedMs":r.elapsed_ms,"protocol":r.protocol,"redirects":r.redirects,"timing":timing(r),"truncated":r.truncated,"failures":r.failures});
    if let Some(stream) = &r.stream {
        out["firstEventMs"] = json!(stream.first_ms);
        out["eventCount"] = json!(stream.events.back().map_or(0, |e| e.seq));
    }
    out
}

#[cfg(test)]
mod trace_tests {
    use super::*;
    #[test]
    fn variable_preview_expands_nested_values_without_running_steps() {
        let mut m = Manifest::new("T");
        let mut c = Collection::new("C");
        c.variables
            .insert("host".into(), "sandbox.example.org".into());
        c.variables
            .insert("orbitBaseUrl".into(), "https://{{host}}".into());
        m.variables.insert("host".into(), "example.org".into());
        m.variables.insert("empty".into(), String::new());
        m.variables.insert("cycle".into(), "{{cycle}}".into());
        m.variables.insert("random".into(), "id-{{$guid}}".into());
        m.services.push(c);
        let ctx = Context::default();
        let info = |key| variable_info(&m, ("C", ""), &ctx, key);
        assert_eq!(
            info("orbitBaseUrl").value.unwrap().as_deref(),
            Some("https://sandbox.example.org")
        );
        assert_eq!(
            info("host").sources,
            [("Collection".into(), false), ("项目".into(), false)]
        );
        assert_eq!(info("empty").value.unwrap().as_deref(), Some(""));
        assert!(info("cycle").value.is_err());
        assert!(info("missing").sources.is_empty());
        assert_eq!(info("random").value.unwrap(), None);
    }

    #[test]
    fn request_origin_uses_current_variables_without_running_steps() {
        let mut m = Manifest::new("T");
        m.variables
            .insert("baseUrl".into(), "https://{{host}}/v1".into());
        let mut ctx = Context::default();
        ctx.runtime
            .insert("host".into(), "local.example:8443".into());
        let mut item = Item::new("列表", "GET", "/items");
        for path in [
            "/items",
            "{{baseUrl}}/{{id}}",
            "https://{{host}}/items?q={{q}}",
        ] {
            item.request.path = path.into();
            assert_eq!(
                request_origin(&m, &item, &ctx).as_deref(),
                Some("https://local.example:8443")
            );
        }
        item.request.path = "{{missing}}/items".into();
        assert!(request_origin(&m, &item, &ctx).is_none());
    }

    #[test]
    fn variable_candidates_follow_active_scope() {
        let mut m = Manifest::new("T");
        let mut c = Collection::new("C");
        c.base_url = "https://example.org".into();
        c.folders
            .entry("a".into())
            .or_default()
            .variables
            .insert("parent".into(), String::new());
        m.services.push(c);
        m.variables.insert("token".into(), "default".into());
        m.environments.insert(
            "dev".into(),
            Vars::from([("token".into(), "dev".into()), ("off".into(), "off".into())]),
        );
        let mut ctx = Context {
            environment: "dev".into(),
            ..Default::default()
        };
        ctx.local
            .disabled
            .entry("env:dev".into())
            .or_default()
            .insert("off".into());
        ctx.local
            .values
            .entry("env:dev".into())
            .or_default()
            .insert("token".into(), String::new());
        let names = variable_candidates(&m, ("C", "a/b"), &ctx).unwrap();
        assert_eq!(names["token"], ("环境".into(), true));
        assert!(names.contains_key("baseUrl") && names.contains_key("parent"));
        assert!(names.contains_key("$guid") && names.contains_key("$randomEmail"));
        assert!(!names.contains_key("off") && !names.contains_key("$body"));
        assert!(
            !variable_candidates(&m, ("C", "other"), &ctx)
                .unwrap()
                .contains_key("parent")
        );
    }

    #[test]
    fn variable_override_follows_request_layers() {
        use crate::hooks::{collection_key, env_key, folder_key};
        let mut m = Manifest::new("项目");
        let mut c = Collection::new("书库");
        let id = c.id.clone();
        c.variables.insert("binding".into(), "Art".into());
        m.services.push(c);
        m.environments.insert(
            "测试".into(),
            Vars::from([
                ("binding".into(), "New".into()),
                (
                    format!("baseUrl.{id}"),
                    "https://sandbox.example.org".into(),
                ),
            ]),
        );
        let mut ctx = Context {
            environment: "测试".into(),
            ..Default::default()
        };
        let col = collection_key(&id);
        let child = folder_key(&id, "账户/查询");
        let env = env_key("测试");
        for scope in [&col, &child] {
            ctx.local
                .values
                .entry(scope.clone())
                .or_default()
                .insert("binding".into(), "Box".into());
        }
        let source = |ctx: &Context, edited: &str, key: &str| {
            variable_override(&m, (&id, "账户/查询"), ctx, edited, key)
        };
        assert_eq!(source(&ctx, &col, "binding"), Some(("环境".into(), false)));
        assert_eq!(
            source(&ctx, "", "baseUrl"),
            Some(("环境服务地址".into(), false))
        );
        assert_eq!(source(&ctx, &env, "binding"), None);
        ctx.local
            .disabled
            .entry(env)
            .or_default()
            .insert("binding".into());
        assert_eq!(
            source(&ctx, "", "binding"),
            Some(("目录 账户/查询".into(), true))
        );
        assert_eq!(
            source(&ctx, &folder_key(&id, "账户"), "binding"),
            source(&ctx, "", "binding")
        );
        assert_eq!(source(&ctx, &child, "binding"), None);
        assert_eq!(
            variable_override(&m, (&id, "其他"), &ctx, &col, "binding"),
            None
        );
        ctx.runtime.insert("binding".into(), "Set".into());
        assert_eq!(
            source(&ctx, &child, "binding"),
            Some(("运行".into(), false))
        );
    }

    #[test]
    fn trace_matches_send_and_hides_values() {
        let mut m = Manifest::new("T");
        let mut c = Collection::new("C");
        c.base_url = "http://localhost".into();
        let mut item = Item::new("T", "GET", "/{{token}}");
        item.service = c.id.clone();
        m.variables.insert("token".into(), "one".into());
        m.environments.insert(
            "dev".into(),
            Vars::from([
                ("token".into(), "two".into()),
                (format!("baseUrl.{}", c.id), "https://example.org".into()),
            ]),
        );
        m.services.push(c);
        let mut ctx = Context {
            environment: "dev".into(),
            ..Default::default()
        };
        ctx.local
            .values
            .entry("env:dev".into())
            .or_default()
            .insert("token".into(), "private".into());
        let trace = |ctx: &Context, name| variable_trace(&m, &item, ctx, name);
        assert_eq!(
            trace(&ctx, "token"),
            "{{token}} · 环境 dev（本地） · 覆盖 环境 dev → 项目"
        );
        assert!(trace(&ctx, "baseUrl").contains("环境服务地址"));
        assert_eq!(
            prepare(&m, &item, &ctx).unwrap().http.path,
            "https://example.org/private"
        );
        ctx.local
            .disabled
            .entry("env:dev".into())
            .or_default()
            .insert("token".into());
        assert_eq!(trace(&ctx, "token"), "{{token}} · 项目");
        assert!(trace(&ctx, "absent").contains("缺失"));
        assert!(trace(&ctx, "$guid").contains("内置"));
    }
}

#[test]
#[ignore = "单独测量一万变量下的悬停查询"]
fn trace_performance() {
    let mut m = Manifest::new("bench");
    let c = Collection::new("default");
    let mut item = Item::new("test", "GET", "/{{k9999}}");
    item.service = c.id.clone();
    m.services.push(c);
    let ctx = Context::default();
    for i in 0..10000 {
        m.variables.insert(format!("k{i}"), "sample".into());
    }
    let start = std::time::Instant::now();
    for _ in 0..10000 {
        std::hint::black_box(variable_trace(&m, &item, &ctx, "k9999"));
    }
    println!("trace_us = {:.3}", start.elapsed().as_secs_f64() * 100.);
}

#[test]
fn missing_uses_the_effective_request_and_keeps_vault_separate() {
    let mut m = Manifest::new("test");
    let mut col = Collection::new("shelves");
    col.auth.kind = "bearer".into();
    col.auth.value = "{{token}}".into();
    let mut doc = Item::new("create", "POST", "/shelves/{{user}}");
    doc.service = col.id.clone();
    m.services.push(col);
    m.variables
        .insert("nested".into(), "{{user}}:{{suffix}}".into());
    let h = &mut doc.request;
    h.mode = "json".into();
    h.body = "{\"id\":\"{{nested}}\",\"n\":\"{{$guid}}\"} // {{comment}}".into();
    h.headers.push(Field::new("X-A", "{{user}}"));
    h.cookies.push(Field::new("cookie", "{{session}}"));
    h.parts.push(Field::new("stale", "{{hidden}}"));
    let mut disabled = Field::new("ignore", "{{disabled}}");
    disabled.enabled = false;
    h.query.push(disabled);
    doc.hooks.before.push(Step {
        kind: "set".into(),
        name: "session".into(),
        value: "{{$guid}}".into(),
        ..Default::default()
    });
    let mut keys = vec![];
    let result = prepare_interactive(
        &m,
        &doc,
        &Context::default(),
        false,
        Default::default(),
        Some(&mut keys),
    );
    assert!(result.is_err());
    assert_eq!(keys, ["baseUrl", "suffix", "token", "user"]);
    assert!(
        !missing_variables(
            &Http {
                path: "https://{{vault:key}}".into(),
                ..Default::default()
            },
            &Vars::new()
        )
        .unwrap()
        .contains(&"vault:key".into())
    );
}
