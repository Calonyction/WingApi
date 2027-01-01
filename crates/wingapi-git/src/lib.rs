//! WingApi 的本机 Git 适配。所有命令均在工作树根目录以独立参数运行，文件操作限定在当前项目。
mod action;
mod commit;
mod compare;
mod history;
pub use action::{Action, Review};
pub use compare::{Diff, Row, Semantic, Side, align, resolve_next};
pub use history::{Commit, Log};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
pub use wingapi_domain::api::Result;
use wingapi_workspace::project::read_text;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub root: PathBuf,
    pub project: PathBuf,
    prefix: String,
    gitdir: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub code: char,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub branch: String,
    pub head: String,
    pub upstream: String,
    pub ahead: usize,
    pub behind: usize,
    pub staged: Vec<Entry>,
    pub changes: Vec<Entry>,
    pub conflicts: Vec<Entry>,
    pub operation: String,
}
#[derive(Default)]
pub struct Refs {
    pub local: Vec<String>,
    pub remote: Vec<String>,
    pub remotes: Vec<String>,
    pub stashes: Vec<(String, String)>,
}

fn git(cwd: &Path) -> Command {
    let mut c = Command::new("git");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x08000000);
    c.current_dir(cwd)
        .args([
            "--no-pager",
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "color.ui=false",
            "-c",
            "merge.conflictStyle=diff3",
            "-c",
            "http.lowSpeedLimit=1",
            "-c",
            "http.lowSpeedTime=45",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "submodule.recurse=false",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "credential.interactive=false",
        ])
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_MERGE_AUTOEDIT", "no");
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_PREFIX",
        "GIT_EXTERNAL_DIFF",
    ] {
        c.env_remove(key);
    }
    c
}

fn execute(mut cmd: Command, input: Option<Vec<u8>>) -> Result<String> {
    let mut child = cmd
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("无法启动 Git · {e}"))?;
    let writer = input.map(|buf| {
        let mut stdin = child.stdin.take().unwrap();
        std::thread::spawn(move || stdin.write_all(&buf))
    });
    let stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut s = vec![];
        let mut reader = stderr.take(64 * 1024);
        let _ = reader.read_to_end(&mut s);
        let _ = std::io::copy(&mut reader.into_inner(), &mut std::io::sink());
        s
    });
    let mut data = vec![];
    const MAX: u64 = 32 * 1024 * 1024;
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(MAX + 1)
        .read_to_end(&mut data);
    if read.is_err() || data.len() as u64 > MAX {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let err = errors.join().unwrap_or_default();
    let wrote = writer.is_none_or(|w| matches!(w.join(), Ok(Ok(()))));
    if read.is_err() || data.len() as u64 > MAX {
        return Err("Git 输出过大或读取失败，请缩小范围".into());
    }
    if !status.success() || !wrote {
        let mut msg = String::from_utf8_lossy(&err).trim().to_owned();
        if msg.is_empty() {
            msg = String::from_utf8_lossy(&data)
                .trim()
                .chars()
                .take(1400)
                .collect()
        }
        if msg.contains("://") && msg.contains('@') {
            msg = "请检查远端权限与凭据".into()
        }
        return Err(format!(
            "Git · {}",
            msg.chars().take(1800).collect::<String>()
        ));
    }
    String::from_utf8(data).map_err(|_| "Git 内容不是 UTF-8 文本".into())
}
fn run(root: &Path, args: &[&str]) -> Result<String> {
    let mut c = git(root);
    c.args(args);
    execute(c, None)
}
fn clean(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('-') && !s.chars().any(char::is_control)
}
fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn allowed(path: &str) -> bool {
    if path.starts_with("docs/") {
        return wingapi_domain::api::api_docs::managed(path);
    }
    if path == "wingapi.yaml" {
        return true;
    }
    let Some((dir, rest)) = path.split_once('/') else {
        return false;
    };
    matches!(dir, "services" | "cases" | "models")
        && (rest.ends_with(".yaml") || rest.ends_with(".yml") || rest.ends_with(".json"))
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|c| !matches!(c, "" | "." | "..") && !c.eq_ignore_ascii_case(".git"))
}
impl Repo {
    pub fn open(project: &Path) -> Result<Self> {
        let project = project.canonicalize().map_err(|e| e.to_string())?;
        let loc = run(
            &project,
            &["rev-parse", "--show-toplevel", "--absolute-git-dir"],
        )?;
        let mut lines = loc.lines();
        let root = PathBuf::from(lines.next().ok_or("找不到工作树")?);
        let gitdir = PathBuf::from(lines.next().ok_or("找不到 Git 目录")?);
        if !root.is_absolute() || !gitdir.is_absolute() || lines.next().is_some() {
            return Err("不支持此仓库路径".into());
        }
        // Windows 的 canonicalize 会加上长路径前缀，Git 返回的根目录需要采用相同格式。
        #[cfg(windows)]
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let mut prefix = project
            .strip_prefix(&root)
            .map_err(|_| "项目不在工作树内")?
            .to_str()
            .ok_or("项目路径需为 UTF-8")?
            .to_string();
        #[cfg(windows)]
        {
            prefix = prefix.replace('\\', "/");
        }
        if !prefix.is_empty() {
            prefix.push('/')
        }
        Ok(Self {
            root,
            project,
            prefix,
            gitdir,
        })
    }
    pub fn init(project: &Path) -> Result<Self> {
        if !project.join("wingapi.yaml").is_file()
            || project.ancestors().any(|d| d.join(".git").exists())
        {
            return Err("请选择尚未加入版本管理的 WingApi 项目".into());
        }
        run(project, &["init", "-b", "main"])?;
        Self::open(project)
    }
    pub fn clone_into(remote: &str, dest: &Path) -> Result<PathBuf> {
        check_remote(remote)?;
        if !dest.is_absolute() || dest.exists() {
            return Err("请指定不存在的绝对路径".into());
        }
        let parent = dest.parent().ok_or("缺少上级目录")?;
        run(
            parent,
            &[
                "clone",
                "--no-recurse-submodules",
                "--",
                remote,
                dest.to_str().ok_or("路径需为 UTF-8")?,
            ],
        )?;
        Ok(dest.to_owned())
    }
    fn run(&self, args: &[&str]) -> Result<String> {
        run(&self.root, args)
    }
    fn scopes(&self) -> [String; 9] {
        [
            "wingapi.yaml",
            "services",
            "cases",
            "models",
            "docs/api",
            "docs/en/api",
            "docs/guides",
            "docs/en/guides",
            "docs/sites",
        ]
        .map(|name| format!("{}{name}", self.prefix))
    }
    fn scoped(&self, args: &[&str]) -> Result<String> {
        let mut c = git(&self.root);
        c.args(args).arg("--").args(self.scopes());
        execute(c, None)
    }
    fn relative<'a>(&self, s: &'a str) -> Option<&'a str> {
        s.strip_prefix(&self.prefix).filter(|p| allowed(p))
    }
    fn path(&self, p: &str) -> Result<String> {
        if !allowed(p) {
            return Err("只允许操作当前项目定义文件".into());
        }
        let mut full = self.project.clone();
        for part in p.split('/') {
            full.push(part);
            if full.is_symlink() {
                return Err("不支持符号链接".into());
            }
        }
        Ok(format!("{}{p}", self.prefix))
    }
    fn operation(&self) -> String {
        for (p, label) in [
            ("rebase-merge", "rebase"),
            ("rebase-apply", "rebase"),
            ("MERGE_HEAD", "merge"),
            ("CHERRY_PICK_HEAD", "cherry-pick"),
            ("REVERT_HEAD", "revert"),
        ] {
            if self.gitdir.join(p).exists() {
                return label.into();
            }
        }
        String::new()
    }
    pub fn status(&self) -> Result<Status> {
        let raw = self.scoped(&[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--no-renames",
            "--untracked-files=all",
        ])?;
        let mut st = Status {
            operation: self.operation(),
            ..Status::default()
        };
        for line in raw.split_terminator('\0') {
            if let Some(v) = line.strip_prefix("# branch.head ") {
                st.branch = v.into()
            } else if let Some(v) = line.strip_prefix("# branch.oid ") {
                if oid(v) {
                    st.head = v.into()
                }
            } else if let Some(v) = line.strip_prefix("# branch.upstream ") {
                st.upstream = v.into()
            } else if let Some(v) = line.strip_prefix("# branch.ab ") {
                let mut it = v.split_whitespace().map(|s| {
                    s.trim_start_matches(['+', '-'])
                        .parse::<usize>()
                        .unwrap_or_default()
                });
                st.ahead = it.next().unwrap_or_default();
                st.behind = it.next().unwrap_or_default();
            } else {
                let (x, y, path) = if let Some(p) = line.strip_prefix("? ") {
                    ('.', '?', p)
                } else {
                    let split = if line.starts_with("u ") {
                        11
                    } else if line.starts_with("1 ") {
                        9
                    } else {
                        continue;
                    };
                    let mut cols = line.splitn(split, ' ');
                    cols.next();
                    let xy = cols.next().ok_or("无效的 Git 状态")?.as_bytes();
                    if xy.len() != 2 {
                        return Err("无效的 Git 状态".into());
                    }
                    (xy[0] as char, xy[1] as char, cols.last().ok_or("缺少路径")?)
                };
                let Some(path) = self.relative(path) else {
                    continue;
                };
                let entry = |code| Entry {
                    path: path.to_owned(),
                    code,
                };
                if line.starts_with("u ") {
                    st.conflicts.push(entry('U'));
                    continue;
                }
                if x != '.' {
                    st.staged.push(entry(x))
                }
                if y != '.' {
                    st.changes.push(entry(y))
                }
            }
        }
        Ok(st)
    }
    pub fn refs(&self) -> Result<Refs> {
        let mut r = Refs::default();
        for name in self
            .run(&[
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname)",
                "refs/heads",
                "refs/remotes",
            ])?
            .lines()
        {
            if let Some(v) = name.strip_prefix("refs/heads/") {
                r.local.push(v.into())
            } else if let Some(v) = name.strip_prefix("refs/remotes/")
                && !v.ends_with("/HEAD")
            {
                r.remote.push(v.into())
            }
        }
        r.remotes = self.run(&["remote"])?.lines().map(str::to_owned).collect();
        r.stashes = self
            .run(&["stash", "list", "--format=%H%x09%gs"])?
            .lines()
            .filter_map(|l| l.split_once('\t').map(|(a, b)| (a.into(), b.into())))
            .collect();
        Ok(r)
    }
    fn rev(&self, reference: &str) -> Result<String> {
        if !clean(reference) {
            return Err("分支或版本无效".into());
        }
        let out = self.run(&[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ])?;
        let hash = out.trim();
        if !oid(hash) {
            return Err("版本无效".into());
        }
        Ok(hash.into())
    }
}
fn check_remote(remote: &str) -> Result<()> {
    let ok = if let Some(host) = remote.strip_prefix("https://") {
        !host.split('/').next().unwrap_or_default().contains('@')
    } else if let Some(host) = remote.strip_prefix("ssh://") {
        !host
            .split('/')
            .next()
            .unwrap_or_default()
            .split_once('@')
            .is_some_and(|(user, _)| user.contains(':'))
    } else if let Some((user, host)) = remote.split_once('@') {
        !user.contains([':', '/', ' ']) && host.contains(':') && !host.contains("://")
    } else {
        Path::new(remote).is_absolute()
    };
    if !ok || !clean(remote) || remote.contains("::") || remote.contains(['?', '#']) {
        return Err("请使用 HTTPS、SSH 或本地绝对路径，勿在 URL 中嵌入密钥".into());
    }
    Ok(())
}
