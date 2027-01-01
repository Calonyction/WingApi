//! 仅提交选中的暂存版本。临时索引以 HEAD 为基础，真实索引中的其他修改不动。
use super::*;
use serde_json::Value;
use std::collections::BTreeSet;
use wingapi_domain::api::{id, secret};

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn literal(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && !t
            .strip_prefix("{{")
            .and_then(|s| s.strip_suffix("}}"))
            .is_some_and(|key| !key.contains(['{']))
}
fn sensitive(v: &Value) -> bool {
    match v {
        Value::Array(a) => a.iter().any(sensitive),
        Value::Object(m) => {
            let named = m.get("name").and_then(Value::as_str).is_some_and(secret);
            m.iter().any(|(k, v)| {
                if (secret(k) || named && k == "value") && v.as_str().is_some_and(literal) {
                    return true;
                }
                if k == "auth" && v["value"].as_str().is_some_and(literal) {
                    return true;
                }
                if k == "cookies"
                    && v.as_array()
                        .is_some_and(|a| a.iter().any(|x| x["value"].as_str().is_some_and(literal)))
                {
                    return true;
                }
                sensitive(v)
            })
        }
        Value::String(s) => {
            let t = s.trim();
            t.contains("PRIVATE KEY-----")
                || t.starts_with("ghp_")
                || t.starts_with("github_pat_")
                || t.starts_with("Bearer ") && literal(&t[7..])
                || t.split_once('?').is_some_and(|(_, q)| {
                    q.split('&').any(|s| {
                        s.split_once('=')
                            .is_some_and(|(k, v)| secret(k) && literal(v))
                    })
                })
                || (t.starts_with('{') || t.starts_with('['))
                    && serde_json::from_str::<Value>(t).is_ok_and(|v| sensitive(&v))
        }
        _ => false,
    }
}
pub(super) fn check(text: &str, file: &str) -> Result<()> {
    if text
        .lines()
        .any(|s| s.starts_with("<<<<<<<") || s.starts_with("=======") || s.starts_with(">>>>>>>"))
    {
        return Err(format!("{file} 仍有冲突标记"));
    }
    if file.ends_with(".md") {
        if text.len() > 2 * 1024 * 1024 || text.contains('\0') {
            return Err(format!("{file} 需要 2 MiB 以内的文本文档"));
        }
        if text.lines().any(|line| {
            let line = line.trim();
            sensitive(&Value::String(line.into()))
                || line.split_once(':').is_some_and(|(k, v)| {
                    secret(k.trim_matches([' ', '"', '\'', '{']))
                        && literal(v.trim_matches([' ', '"', '\'', ',']))
                })
        }) {
            return Err(format!("{file} 检出疑似明文凭据，请改用变量后重新暂存"));
        }
        return Ok(());
    }
    let data: Value = if file.ends_with(".json") {
        serde_json::from_str(text).map_err(|_| format!("{file} 不是有效 JSON"))?
    } else {
        serde_yaml_ng::from_str(text).map_err(|_| format!("{file} 不是有效 YAML"))?
    };
    if !data.is_object() {
        return Err(format!("{file} 需要对象定义"));
    }
    if sensitive(&data) {
        return Err(format!("{file} 检出疑似明文凭据，请改用变量后重新暂存"));
    }
    Ok(())
}

impl Repo {
    pub fn stage(&self, paths: &[String], add: bool) -> Result<()> {
        if paths.is_empty() {
            return Err("请选择项目文件".into());
        }
        let st = self.status()?;
        let entries = if add { &st.changes } else { &st.staged };
        let eligible: BTreeSet<_> = entries.iter().map(|e| &e.path).collect();
        let mut input = Vec::new();
        for p in paths {
            if !eligible.contains(p) {
                return Err("文件状态已变化，请刷新".into());
            }
            input.extend_from_slice(self.path(p)?.as_bytes());
            input.push(0);
        }
        let mut cmd = git(&self.root);
        if add {
            cmd.args(["add", "-A"]);
        } else if st.head.is_empty() {
            cmd.args(["rm", "--cached", "-f"]);
        } else {
            cmd.args(["restore", "--staged"]);
        }
        cmd.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        execute(cmd, Some(input))?;
        Ok(())
    }
    // 批量读取对象，校验的内容必须与提交版本相同，不能从工作目录读取。
    fn scan(&self, blobs: &[(String, String)]) -> Result<()> {
        if blobs.is_empty() {
            return Ok(());
        }
        let mut c = git(&self.root);
        c.args(["cat-file", "--batch"]);
        let raw = execute(
            c,
            Some(
                blobs
                    .iter()
                    .flat_map(|(hash, _)| hash.bytes().chain(std::iter::once(b'\n')))
                    .collect(),
            ),
        )?;
        let mut remaining = raw.as_str();
        for (hash, file) in blobs {
            let (header, rest) = remaining.split_once('\n').ok_or("对象无效")?;
            let len = header
                .strip_prefix(&format!("{hash} blob "))
                .and_then(|s| s.parse().ok())
                .ok_or("无法核对暂存内容")?;
            let (data, end) = rest.split_at_checked(len).ok_or("对象长度无效")?;
            check(data, file)?;
            remaining = end.strip_prefix('\n').ok_or("对象无效")?;
        }
        Ok(())
    }
    pub(super) fn index_entries(&self, paths: &[String], all: bool) -> Result<Vec<u8>> {
        let mut wanted = paths
            .iter()
            .map(|p| self.path(p))
            .collect::<Result<BTreeSet<_>>>()?;
        let raw = self.run(&[
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--raw",
            "-z",
            "--no-abbrev",
        ])?;
        let mut fields = raw.split_terminator('\0');
        let mut input = Vec::new();
        let mut blobs = Vec::new();
        while let Some(desc) = fields.next() {
            let name = fields.next().ok_or("暂存路径无效")?;
            if !wanted.remove(name) {
                if all {
                    return Err("存在选择范围外的暂存内容，请在仓库中确认".into());
                }
                continue;
            }
            let parts: Vec<_> = desc.split_whitespace().collect();
            if parts.len() != 5
                || !oid(parts[3])
                || !matches!(parts[1], "100644" | "100755" | "000000")
            {
                return Err("暂存对象不是普通文件".into());
            }
            if parts[1] != "000000" {
                blobs.push((parts[3].into(), name.into()))
            }
            input.extend_from_slice(format!("{} {}\t{name}\0", parts[1], parts[3]).as_bytes())
        }
        if !wanted.is_empty() || input.is_empty() {
            return Err("暂存区有变化或尚未选择文件".into());
        }
        self.scan(&blobs)?;
        Ok(input)
    }
    pub(super) fn commit_index(&self, entries: Vec<u8>, msg: &str, head: &str) -> Result<String> {
        let tmp = Temporary(self.gitdir.join(id("wingapi-index")));
        let cmd = |args: &[&str], data| {
            let mut c = git(&self.root);
            c.env("GIT_INDEX_FILE", &tmp.0).args(args);
            execute(c, data)
        };
        cmd(
            &["read-tree", if head.is_empty() { "--empty" } else { head }],
            None,
        )?;
        cmd(&["update-index", "-z", "--index-info"], Some(entries))?;
        if self.status()?.head != head {
            return Err("HEAD 已变化，取消提交".into());
        }
        cmd(&["commit", "-F", "-"], Some(msg.as_bytes().to_vec()))
    }
}
