//! 文本对齐和按字段的接口差异只在用户打开文件后计算。
use super::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use wingapi_domain::api::secret;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Side {
    Working,
    Staged,
    History(String),
    Conflict,
}
#[derive(Default)]
pub struct Diff {
    pub left: String,
    pub right: String,
    pub base: String,
    pub merged: String,
    pub rows: Vec<Row>,
    pub fields: Vec<Semantic>,
}
pub struct Row {
    pub a: Option<usize>,
    pub b: Option<usize>,
    pub changed: bool,
}
pub struct Semantic {
    pub field: String,
    pub before: String,
    pub after: String,
    pub risk: bool,
}

fn flatten(v: &Value, path: &str, out: &mut BTreeMap<String, String>) {
    if out.len() >= 10000 {
        return;
    }
    match v {
        Value::Object(o) if !o.is_empty() => {
            for (k, val) in o {
                let key = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                if secret(k)
                    || k == "value" && o.get("name").and_then(Value::as_str).is_some_and(secret)
                {
                    out.insert(key, "••••".into());
                } else {
                    flatten(val, &key, out)
                }
            }
        }
        Value::Array(a) if !a.is_empty() => {
            let mut used = BTreeSet::new();
            for (idx, val) in a.iter().enumerate() {
                let key = ["id", "name", "status", "target"]
                    .iter()
                    .filter_map(|k| val.get(k))
                    .next()
                    .map(|v| {
                        v.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| v.to_string())
                    })
                    .filter(|x| used.insert(x.clone()))
                    .unwrap_or_else(|| idx.to_string());
                if matches!(
                    path,
                    "request.query"
                        | "query"
                        | "request.headers"
                        | "request.cookies"
                        | "request.parts"
                ) && val.is_object()
                {
                    let mut label = vec![if val["required"] == true {
                        "必填"
                    } else {
                        "可选"
                    }];
                    if val["enabled"] == false {
                        label.push("已停用")
                    }
                    if let Some(kind) = val["type"].as_str().filter(|s| !s.is_empty()) {
                        label.push(kind)
                    }
                    if let Some(value) = val["value"].as_str().filter(|s| !s.is_empty()) {
                        label.push(if secret(&key) || path == "request.cookies" {
                            "••••"
                        } else {
                            value
                        });
                    }
                    out.insert(
                        format!("{path}[{key}]"),
                        label.join(" · ").chars().take(400).collect(),
                    );
                } else {
                    flatten(val, &format!("{path}[{key}]"), out)
                }
            }
        }
        Value::Array(_) => {}
        Value::String(value) => {
            out.insert(path.into(), value.chars().take(400).collect());
        }
        _ => {
            out.insert(path.into(), v.to_string().chars().take(400).collect());
        }
    }
}
fn fields(a: &str, b: &str) -> Vec<Semantic> {
    let collect = |s: &str| {
        let mut out = BTreeMap::new();
        if let Ok(v) = serde_yaml_ng::from_str::<Value>(s)
            && v.is_object()
        {
            flatten(&v, "", &mut out)
        }
        out
    };
    let left = collect(a);
    let right = collect(b);
    left.keys()
        .chain(right.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|k| {
            let (a, b) = (left.get(k), right.get(k));
            if a == b {
                return None;
            }
            let risk = b.is_some_and(|s| {
                s.starts_with("必填") && !a.is_some_and(|old| old.starts_with("必填"))
            }) || b.is_none()
                || k.ends_with(".method")
                || k.ends_with(".path")
                || k.ends_with(".type") && a.is_some()
                || k.ends_with(".required") && b.is_some_and(|s| s == "true");
            Some(Semantic {
                field: k.clone(),
                before: a.cloned().unwrap_or_else(|| "—".into()),
                after: b.cloned().unwrap_or_else(|| "—".into()),
                risk,
            })
        })
        .collect()
}

// 按公共前后缀缩小问题；大文件限制动态规划表，按行配对剩余区间。
pub fn align(a: &str, b: &str) -> Vec<Row> {
    let a: Vec<_> = a.lines().collect();
    let b: Vec<_> = b.lines().collect();
    let common = a.iter().zip(&b).take_while(|(l, r)| l == r).count();
    let tail = a[common..]
        .iter()
        .rev()
        .zip(b[common..].iter().rev())
        .take_while(|(l, r)| l == r)
        .count();
    let (m, n) = (a.len() - common - tail, b.len() - common - tail);
    let mut anchors: Vec<_> = (0..common).map(|i| (i, i)).collect();
    if (m + 1).saturating_mul(n + 1) <= 2_000_000 {
        let width = n + 1;
        let mut lcs = vec![0u32; (m + 1) * width];
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                let k = i * width + j;
                lcs[k] = if a[i + common] == b[j + common] {
                    lcs[k + width + 1] + 1
                } else {
                    lcs[k + width].max(lcs[k + 1])
                }
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < m && j < n {
            if a[i + common] == b[j + common] {
                anchors.push((i + common, j + common));
                i += 1;
                j += 1
            } else if lcs[(i + 1) * width + j] >= lcs[i * width + j + 1] {
                i += 1
            } else {
                j += 1
            }
        }
    }
    anchors.extend((0..=tail).map(|i| (a.len() - tail + i, b.len() - tail + i)));
    let (mut i, mut j) = (0, 0);
    let mut out = vec![];
    for (x, y) in anchors {
        while i < x || j < y {
            out.push(Row {
                a: (i < x).then_some(i),
                b: (j < y).then_some(j),
                changed: true,
            });
            if i < x {
                i += 1
            }
            if j < y {
                j += 1
            }
        }
        if x < a.len() {
            out.push(Row {
                a: Some(x),
                b: Some(y),
                changed: false,
            })
        }
        i = x + 1;
        j = y + 1;
    }
    out
}

pub fn resolve_next(text: &mut String, choose_left: bool) -> bool {
    let (mut start, mut sep, mut base, mut end) = (None, None, None, None);
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let next = pos + line.len();
        if line.starts_with("<<<<<<< ") {
            start = Some((pos, next))
        } else if start.is_some() && line.starts_with("||||||| ") {
            base = Some(pos)
        } else if start.is_some() && line.trim_end() == "=======" {
            sep = Some((pos, next))
        } else if sep.is_some() && line.starts_with(">>>>>>> ") {
            end = Some((pos, next));
            break;
        }
        pos = next;
    }
    if let (Some((l, a)), Some((b, c)), Some((d, r))) = (start, sep, end) {
        let range = if choose_left {
            a..base.unwrap_or(b)
        } else {
            c..d
        };
        if range.start > range.end {
            return false;
        }
        let chosen = text[range].to_owned();
        text.replace_range(l..r, &chosen);
        return true;
    }
    false
}

impl Repo {
    fn blob(&self, rev: &str, p: &str) -> Result<String> {
        let spec = format!("{rev}:{p}");
        let len = self
            .run(&["cat-file", "-s", &spec])?
            .trim()
            .parse::<usize>()
            .map_err(|_| "无法读取对象")?;
        if len > 2 * 1024 * 1024 {
            return Err("文件超过 2 MiB，请使用外部工具比较".into());
        }
        self.run(&["cat-file", "blob", &spec])
    }
    fn version(&self, rev: &str, p: &str) -> Result<String> {
        if rev.is_empty() || self.run(&["ls-tree", "-z", rev, "--", p])?.is_empty() {
            return Ok(String::new());
        }
        self.blob(rev, p)
    }
    pub fn diff(&self, path: &str, side: &Side) -> Result<Diff> {
        let p = self.path(path)?;
        let local = || {
            let file = self.root.join(&p);
            if !file.exists() {
                return Ok(String::new());
            }
            if file.metadata().map_err(|e| e.to_string())?.len() > 2 * 1024 * 1024 {
                return Err("文件超过 2 MiB".into());
            }
            read_text(&file)
        };
        let stages = if !matches!(side, Side::History(_)) {
            self.run(&["ls-files", "--stage", "-z", "--", &p])?
        } else {
            String::new()
        };
        let index = |n: &str| {
            if stages.contains(&format!(" {n}\t{p}\0")) {
                self.blob(&format!(":{n}"), &p)
            } else {
                Ok(String::new())
            }
        };
        let mut d = Diff::default();
        match side {
            Side::Working => {
                d.left = index("0")?;
                d.right = local()?
            }
            Side::Staged => {
                d.left = self.version(&self.status()?.head, &p)?;
                d.right = index("0")?
            }
            Side::Conflict => {
                d.base = index("1")?;
                d.left = index("2")?;
                d.right = index("3")?;
                d.merged = local()?
            }
            Side::History(hash) => {
                if !oid(hash) {
                    return Err("请选择有效提交".into());
                }
                let line = self.run(&["rev-list", "--parents", "-n", "1", hash])?;
                d.left = self.version(line.split_whitespace().nth(1).unwrap_or(""), &p)?;
                d.right = self.version(hash, &p)?;
            }
        }
        if d.left.lines().count() + d.right.lines().count() > 100_000 {
            return Err("文件行数过多，请使用外部工具".into());
        }
        d.rows = align(&d.left, &d.right);
        if !path.ends_with(".md") {
            d.fields = fields(&d.left, &d.right);
        }
        Ok(d)
    }
}
