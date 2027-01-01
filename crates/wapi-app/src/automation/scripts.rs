//! AI 只能按授权读取指定源码。转换沿用现有变更预览、版本检查和撤销流程。
use super::{DENIED, Fault, INVALID, Result, STALE};
use crate::{
    api::{Hooks, Workspace},
    compat::{self, Scanner},
};
use serde::Deserialize;
use serde_json::{Value, json};

const CHECK_FAILED: Fault = Fault("CHECK_FAILED", "无法创建脚本检查环境");

pub(super) fn check(args: &Value) -> Result<Value> {
    let source = args["text"].as_str().ok_or(INVALID)?;
    let (_, result) = Scanner::default()
        .inspect(source)
        .map_err(|_| CHECK_FAILED)?;
    Ok(json!(result))
}

// 只缓存分页需要的诊断和位置，绝不缓存源码。项目版本改变时与搜索索引一起失效。
pub(super) struct Index {
    rows: Vec<Value>,
    report: compat::Report,
}

impl Index {
    fn page(&self, args: &Value) -> Value {
        let issues_only = args["issuesOnly"] == true;
        let mut out = super::view::page(
            args,
            self.rows
                .iter()
                .filter(|row| !issues_only || row["status"] != "no_known_issues")
                .cloned(),
        );
        out["compatibility"] = json!(self.report);
        out
    }
}

pub(super) fn scan(
    ws: &Workspace,
    args: &Value,
    values: bool,
    cache: &mut Option<Index>,
) -> Result<Value> {
    let source = args["includeSource"] == true;
    let id = args["id"].as_str();
    let step = args["stepId"].as_str();
    if source && !values {
        return Err(DENIED);
    }
    if source && (id.is_none() || step.is_none()) || !source && args.get("sourceOffset").is_some() {
        return Err(INVALID);
    }
    let whole = id.is_none() && step.is_none();
    if whole && let Some(index) = cache {
        return Ok(index.page(args));
    }
    let mut index = whole.then(Vec::new);
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let limit = if source {
        1
    } else {
        args["limit"].as_u64().unwrap_or(20) as usize
    };
    let mut scanner = Scanner::default();
    scanner.report.checked = true;
    let mut rows = Vec::new();
    let mut matches = 0;
    let selected = |key: &str| id.is_none_or(|v| v == key);
    let mut visit = |kind: &str, key: &str, col: Option<&str>, hooks: &Hooks| -> Result<()> {
        if !selected(key) {
            return Ok(());
        }
        for (phase, s) in compat::scripts(hooks) {
            if step.is_some_and(|v| v != s.id) {
                continue;
            }
            let (hash, check) = scanner.inspect(&s.value).map_err(|_| CHECK_FAILED)?;
            let include = args["issuesOnly"] != true || check.status != "no_known_issues";
            if include {
                matches += 1;
            }
            let visible = include && matches > offset && rows.len() < limit;
            if !visible && index.is_none() {
                continue;
            }
            let mut row = json!(check);
            row["resource"] = json!(kind);
            row["id"] = json!(key);
            if let Some(cid) = col {
                row["collectionId"] = json!(cid)
            }
            row["phase"] = json!(phase);
            row["stepId"] = json!(s.id);
            row["timing"] = json!(s.timing);
            row["enabled"] = json!(s.enabled);
            row["hash"] = json!(hash);
            if source {
                let at = args["sourceOffset"].as_u64().unwrap_or(0) as usize;
                let mut chars = s.value.chars().skip(at);
                let chunk: String = chars.by_ref().take(16000).collect();
                row["source"] = json!(chunk);
                row["nextSourceOffset"] = json!(chars.next().map(|_| at + 16000));
            }
            if let Some(entries) = index.as_mut() {
                if entries.len() < 2048 {
                    entries.push(row.clone())
                } else {
                    index = None
                }
            }
            if visible {
                rows.push(row)
            }
        }
        Ok(())
    };
    let m = &ws.manifest;
    visit("project", &m.id, None, &m.hooks)?;
    for c in &m.services {
        visit("collection", &c.id, None, &c.hooks)?;
        for (path, dir) in &c.folders {
            visit("folder", path, Some(&c.id), &dir.hooks)?;
        }
    }
    for d in &ws.items {
        if !d.deleted && selected(&d.id) {
            let item = ws.read_item(&d.id).map_err(|_| STALE)?;
            visit(
                if item.kind == "Case" { "case" } else { "api" },
                &d.id,
                None,
                &item.hooks,
            )?;
        }
    }
    let report = scanner.report;
    let out = json!({"compatibility":report,"items":rows,"nextOffset":(matches>offset+limit).then_some(offset+limit)});
    if let Some(entries) = index
        && entries.len() > limit
    {
        *cache = Some(Index {
            rows: entries,
            report,
        });
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Conversion {
    phase: String,
    step_id: String,
    hash: String,
    source: String,
}
impl Conversion {
    pub(super) fn patch(self, hooks: &Hooks, scanner: &mut Scanner) -> Result<(Value, Value)> {
        let mut steps = match self.phase.as_str() {
            "before" => hooks.before.clone(),
            "after" => hooks.after.clone(),
            _ => return Err(INVALID),
        };
        let s = steps
            .iter_mut()
            .find(|s| s.id == self.step_id && s.kind == "script")
            .ok_or(STALE)?;
        if compat::hash(&s.value) != self.hash {
            return Err(STALE);
        }
        if self.source.trim().is_empty() || self.source == s.value {
            return Err(INVALID);
        }
        let (hash, check) = scanner.inspect(&self.source).map_err(|_| CHECK_FAILED)?;
        if check.status == "unsupported" {
            return Err(Fault(
                "UNSUPPORTED_SCRIPT",
                "转换后仍有不兼容项，请用 script_check 检查源码",
            ));
        }
        s.value = self.source;
        s.enabled = false;
        let summary = json!({"phase":self.phase,"stepId":self.step_id,"hash":hash,"check":check,"enabled":false});
        Ok((json!({"hooks":{(self.phase):steps}}), summary))
    }
}
