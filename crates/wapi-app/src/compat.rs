//! 导入和 AI 共用的脚本静态检查。仅编译函数体，不运行导入代码。
use crate::api::{Batch, Hooks, Result, Step};
use regex::Regex;
use ring::digest::{SHA256, digest};
use rquickjs::{Context, Function, Runtime};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    sync::LazyLock,
};

#[derive(Clone, Serialize)]
pub(crate) struct Issue {
    code: &'static str,
    line: usize,
    api: String,
    review: bool,
}
#[derive(Clone, Serialize)]
pub(crate) struct Check {
    pub status: &'static str,
    issues: Vec<Issue>,
}
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub checked: bool,
    pub total: usize,
    pub unique: usize,
    pub unsupported: usize,
    pub review: usize,
    pub no_known_issues: usize,
    pub issues: BTreeMap<&'static str, usize>,
}
#[derive(Default)]
pub(crate) struct Scanner {
    ctx: Option<Context>,
    cache: HashMap<String, Check>,
    pub report: Report,
}

pub(crate) fn hash(source: &str) -> String {
    let mut hex = String::with_capacity(64);
    for &byte in digest(&SHA256, source.as_bytes()).as_ref() {
        const DIGITS: &[u8] = b"0123456789abcdef";
        hex.push(DIGITS[(byte >> 4) as usize] as char);
        hex.push(DIGITS[(byte & 15) as usize] as char);
    }
    hex
}

impl Scanner {
    fn syntax(&mut self, source: &str) -> Result<bool> {
        let error = |_| "无法创建脚本检查环境".to_owned();
        if self.ctx.is_none() {
            let rt = Runtime::new().map_err(error)?;
            rt.set_memory_limit(32 * 1024 * 1024);
            rt.set_max_stack_size(512 * 1024);
            self.ctx = Some(Context::full(&rt).map_err(error)?);
        }
        const COMPILE: &str = r#"(source)=>{
            const AsyncFunction = Object.getPrototypeOf(async function(){}).constructor;
            new AsyncFunction("pm","request",'"use strict";\n'+source);
        }"#;
        self.ctx.as_ref().unwrap().with(|ctx| {
            let compile: Function = ctx.eval(COMPILE).map_err(error)?;
            if compile.call::<_, ()>((source,)).is_err() {
                ctx.catch();
                return Ok(false);
            }
            Ok(true)
        })
    }

    pub fn inspect(&mut self, source: &str) -> Result<(String, Check)> {
        let key = hash(source);
        if !self.cache.contains_key(&key) {
            let mut issues = Vec::new();
            if source.len() > 256 * 1024 {
                issues.push(Issue {
                    code: "source_limit",
                    line: 0,
                    api: String::new(),
                    review: false,
                });
            } else {
                if !self.syntax(source)? {
                    issues.push(Issue {
                        code: "syntax",
                        line: 0,
                        api: String::new(),
                        review: false,
                    });
                }
                inspect_calls(source, &mut issues);
            }
            let status = if issues.is_empty() {
                "no_known_issues"
            } else if issues.iter().all(|i| i.review) {
                "review"
            } else {
                "unsupported"
            };
            self.cache.insert(key.clone(), Check { status, issues });
        }
        let check = &self.cache[&key];
        let r = &mut self.report;
        r.checked = true;
        r.total += 1;
        r.unique = self.cache.len();
        match check.status {
            "review" => r.review += 1,
            "unsupported" => r.unsupported += 1,
            _ => r.no_known_issues += 1,
        }
        for i in &check.issues {
            *r.issues.entry(i.code).or_default() += 1
        }
        Ok((key, check.clone()))
    }
}

// 跳过注释和字符串，规则只覆盖可静态识别的调用，不能保证运行时一定成功。
static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?x)
    //[^\n]*|/\*(?s:.*?)\*/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`
    |(?P<load>\b(?:pm\s*\.\s*)?require\s*\(\s*)(?:["'](?P<module>[^"'\r\n]*)["']\s*\))?
    |(?P<path>\b(?:pm|crypto|postman)(?:\s*\??\.\s*[a-zA-Z_$][a-zA-Z_$0-9]*){1,4})
    |(?P<dynamic>\bpm\s*\[)
    |(?P<global>\b(?:setTimeout|setInterval|fetch|XMLHttpRequest|WebSocket|DOMParser|URLSearchParams|FormData|eval|Function)\s*\()
"#).unwrap()
});

fn inspect_calls(source: &str, issues: &mut Vec<Issue>) {
    let mut line = 1;
    let mut last = 0;
    for c in TOKENS.captures_iter(source) {
        // 限制单段脚本的诊断开销，避免大量不同成员名挤满报告。
        if issues.len() >= 16 {
            break;
        }
        let start = c.get(0).unwrap().start();
        line += source.as_bytes()[last..start]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        last = start;
        // 例如 KJUR.crypto.Signature 属于库对象，不能按全局 crypto 判断。
        if let Some(parent) = source[..start].trim_end().strip_suffix('.')
            && !parent.trim_end().ends_with("globalThis")
        {
            continue;
        }
        let (code, api, review) = if c.name("load").is_some() {
            match c.name("module").map(|m| m.as_str()) {
                Some("buffer" | "crypto-js" | "jsrsasign" | "moment") => continue,
                Some("fs" | "net" | "child_process" | "http" | "path" | "os") => {
                    ("module", "require".into(), false)
                }
                Some(name) if name.starts_with("node:") => ("module", "require".into(), false),
                Some(name) => ("package", name.chars().take(80).collect(), true),
                None => ("dynamic_module", "require".into(), true),
            }
        } else if let Some(p) = c.name("path") {
            let path = p
                .as_str()
                .replace(|ch: char| ch.is_whitespace() || ch == '?', "");
            let parts: Vec<_> = path.split('.').collect();
            let Some((code, review)) = classify(&parts) else {
                continue;
            };
            (code, path.chars().take(80).collect(), review)
        } else if let Some(g) = c.name("global") {
            let name = g.as_str().trim_end_matches('(').trim();
            if matches!(name, "eval" | "Function") {
                ("dynamic_code", name.into(), true)
            } else {
                ("global", name.into(), false)
            }
        } else if c.name("dynamic").is_some() {
            ("dynamic_api", "pm".into(), true)
        } else {
            continue;
        };
        if !issues.iter().any(|i| i.code == code && i.api == api) {
            issues.push(Issue {
                code,
                line,
                api,
                review,
            });
        }
    }
}

fn classify(parts: &[&str]) -> Option<(&'static str, bool)> {
    let supported = match parts {
        ["crypto", "getRandomValues", ..] => true,
        [
            "crypto",
            "subtle",
            "importKey" | "encrypt" | "decrypt" | "sign" | "verify" | "digest",
        ] => true,
        ["pm", "visualizer", "set" | "clear"]
        | ["pm", "test", "skip"]
        | ["pm", "iterationData", "get" | "has" | "toObject"] => true,
        ["crypto", "subtle", ..] => return Some(("web_crypto", false)),
        ["pm", "execution", "setNextRequest" | "skipRequest"] | ["postman", "setNextRequest"] => {
            true
        }
        ["pm", "execution", "runRequest"] => return Some(("collection_permission", true)),
        ["pm", "vault", "get" | "set" | "unset"] => return Some(("vault_permission", true)),
        ["pm", "cookies", "get" | "has" | "toObject"] => true,
        ["pm", "sendRequest", ..] => return Some(("http_permission", true)),
        ["pm", "executeAsync", ..] => return Some(("native_crypto_only", true)),
        ["pm", "visualizer", ..] => return Some(("visualizer", false)),
        [
            "pm",
            "variables" | "environment" | "collectionVariables" | "globals",
            op,
            ..,
        ] => matches!(
            *op,
            "get" | "set" | "unset" | "has" | "replaceIn" | "toObject" | "clear"
        ),
        ["pm", "info", field, ..] => matches!(
            *field,
            "requestName" | "requestId" | "eventName" | "iteration" | "iterationCount"
        ),
        ["pm", "response", "to", "have", op] => matches!(*op, "status" | "header"),
        ["pm", "response", "to", "be", op] => matches!(
            *op,
            "success" | "ok" | "clientError" | "serverError" | "json"
        ),
        ["pm", "response", "to", op, ..] => matches!(*op, "have" | "be"),
        ["pm", "request" | "response", "headers", op, ..]
        | ["pm", "request", "body", "formdata" | "urlencoded", op]
        | ["pm", "request", "url", "query", op] => matches!(
            *op,
            "all"
                | "toJSON"
                | "toObject"
                | "each"
                | "find"
                | "map"
                | "filter"
                | "count"
                | "idx"
                | "get"
                | "has"
                | "remove"
                | "clear"
                | "append"
                | "add"
                | "upsert"
        ),
        ["pm", "request", "body", field, ..] => matches!(
            *field,
            "mode" | "raw" | "update" | "formdata" | "urlencoded"
        ),
        ["pm", "request", "url", field, ..] => matches!(
            *field,
            "query" | "toString" | "getPath" | "getQueryString" | "update"
        ),
        ["pm", "request", op, ..] => matches!(
            *op,
            "url" | "method" | "body" | "headers" | "addQueryParams" | "removeQueryParams"
        ),
        ["pm", "response", op, ..] => matches!(
            *op,
            "text"
                | "json"
                | "code"
                | "status"
                | "responseSize"
                | "responseTime"
                | "headers"
                | "stream"
                | "to"
        ),
        ["pm", "test" | "require" | "expect", _, ..] => false,
        [
            "pm",
            "request"
            | "response"
            | "test"
            | "expect"
            | "info"
            | "require"
            | "variables"
            | "environment"
            | "collectionVariables"
            | "globals",
        ] => true,
        _ => false,
    };
    (!supported).then_some(("api", false))
}

pub(crate) fn scripts(h: &Hooks) -> impl Iterator<Item = (&'static str, &Step)> {
    h.before
        .iter()
        .map(|s| ("before", s))
        .chain(h.after.iter().map(|s| ("after", s)))
        .filter(|(_, s)| s.kind == "script")
}

pub(crate) fn batch(batch: &mut Batch) -> Result<Report> {
    let mut scanner = Scanner::default();
    if !batch.include_steps {
        return Ok(scanner.report);
    }
    scanner.report.checked = true;
    let collection = batch.collection.iter().flat_map(|c| {
        std::iter::once(("集合", &c.hooks))
            .chain(c.folders.iter().map(|(name, f)| (name.as_str(), &f.hooks)))
    });
    let mut details = Vec::new();
    for (scope, hooks) in collection.chain(
        batch
            .items
            .iter()
            .map(|i| (i.source_path.as_str(), &i.hooks)),
    ) {
        for (phase, step) in scripts(hooks) {
            let (_, check) = scanner.inspect(&step.value)?;
            if details.len() < 20
                && let Some(issue) = check.issues.first()
            {
                let location = if issue.line == 0 {
                    String::new()
                } else {
                    format!("第 {} 行", issue.line)
                };
                let what = if issue.api.is_empty() {
                    issue.code
                } else {
                    &issue.api
                };
                let status = if check.status == "review" {
                    "需复核"
                } else {
                    "不兼容"
                };
                details.push(format!("{scope} {phase} {location} · {status} · {what}"));
            }
        }
    }
    batch.notes.splice(..0, details);
    let r = scanner.report;
    if r.total > 0 {
        let mut names: Vec<_> = scanner
            .cache
            .values()
            .flat_map(|c| c.issues.iter())
            .map(|i| if i.api.is_empty() { i.code } else { &i.api })
            .collect();
        names.sort_unstable();
        names.dedup();
        names.truncate(6);
        batch.notes.insert(
            0,
            format!(
                "脚本 {} 个 · 不兼容 {} · 需复核 {} · 未发现已知问题 {} · 默认停用  {}",
                r.total,
                r.unsupported,
                r.review,
                r.no_known_issues,
                names.join("、")
            ),
        );
    }
    Ok(r)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compile_only_and_known_capabilities() {
        let mut s = Scanner::default();
        let js = r#"
          // pm.visualizer.set()
          const text="pm.unsupported()";
          /* require('fs') */
          new pmlib.rs.KJUR.crypto.Signature({alg:'SHA256withRSA'});
          await pm.variables.get("v");
          throw Error();
        "#;
        for _ in 0..3 {
            assert_eq!(s.inspect(js).unwrap().1.status, "no_known_issues");
        }
        assert_eq!((s.report.unique, s.report.total), (1, 3));
        let findings = s
            .inspect(
                "\ncrypto.subtle.deriveKey(); pm.visualizer.getData();\nrequire('fs'); pm.request.url.bad()",
            )
            .unwrap()
            .1;
        assert_eq!(findings.status, "unsupported");
        assert_eq!(findings.issues[0].line, 2);
        assert_eq!(findings.issues[2].line, 3);
        assert_eq!(findings.issues.len(), 4);
        assert_eq!(s.inspect("globalThis.crypto.subtle.exportKey(); pm.response.to.have.jsonSchema({}); pm.request.url.query.unsupported()").unwrap().1.issues.len(),3);
        assert_eq!(s.inspect("if (").unwrap().1.issues[0].code, "syntax");
        assert_eq!(
            s.inspect("pm.sendRequest('');await pm.executeAsync('');require(name)")
                .unwrap()
                .1
                .status,
            "review"
        );
        assert_eq!(
            s.inspect("await pm.environment.set('n','v')")
                .unwrap()
                .1
                .status,
            "no_known_issues"
        );
    }
}
