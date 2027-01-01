//! 日志按需分页。图形由 Git 的拓扑排序提供，提交涉及的文件在选中后才查询。
use super::*;

#[derive(Clone, Debug, Default)]
pub struct Commit {
    pub graph: String,
    pub hash: String,
    pub parents: Vec<String>,
    pub refs: String,
    pub title: String,
    pub author: String,
    pub date: String,
}
#[derive(Default)]
pub struct Log {
    pub rows: Vec<Commit>,
    pub more: bool,
}
impl Repo {
    pub fn log(&self, path: Option<&str>, limit: usize) -> Result<Log> {
        let n = limit.clamp(1, 5000);
        let mut c = git(&self.root);
        c.args([
            "log",
            "--date=short",
            "--format=%x1e%H%x1f%P%x1f%d%x1f%an%x1f%ad%x1f%s",
            "--no-color",
            "--graph",
            "--topo-order",
        ])
        .arg(format!("-{}", n + 1));
        if let Some(p) = path {
            c.args(["--follow", "--"]).arg(self.path(p)?);
        } else {
            c.args(["--branches", "--remotes", "--tags", "--"]);
        }
        let text = execute(c, None)?;
        let mut out = Log::default();
        let mut seen = 0;
        for line in text.lines() {
            let Some((graph, record)) = line.split_once('\x1e') else {
                out.rows.push(Commit {
                    graph: line.into(),
                    ..Default::default()
                });
                continue;
            };
            let parts: Vec<_> = record.splitn(6, '\x1f').collect();
            if parts.len() != 6 || !oid(parts[0]) {
                continue;
            }
            if seen >= n {
                out.more = true;
                break;
            }
            seen += 1;
            out.rows.push(Commit {
                graph: graph.into(),
                hash: parts[0].into(),
                parents: parts[1].split_whitespace().map(str::to_owned).collect(),
                refs: parts[2].trim().trim_matches(['(', ')']).into(),
                author: parts[3].into(),
                date: parts[4].into(),
                title: parts[5].into(),
            });
        }
        Ok(out)
    }
    pub fn files(&self, hash: &str) -> Result<Vec<String>> {
        if !oid(hash) {
            return Err("提交 ID 无效".into());
        }
        Ok(self
            .scoped(&[
                "diff-tree",
                "--root",
                "--no-commit-id",
                "--diff-merges=first-parent",
                "-r",
                "--no-renames",
                "--name-only",
                "-z",
                hash,
            ])?
            .split_terminator('\0')
            .filter_map(|p| self.relative(p).map(str::to_owned))
            .collect())
    }
}
