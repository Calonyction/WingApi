//! 预览与执行是两个动作。执行前重读分支、暂存对象及远端，拒绝使用过期确认。
use super::*;
use wingapi_workspace::project::atomic;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Commit {
        paths: Vec<String>,
        message: String,
        push: bool,
    },
    Switch(String),
    Create(String),
    Delete(String),
    Merge(String),
    Rebase(String),
    Remote(String, String),
    Fetch(String),
    Pull(String),
    Push(String),
    Stash(String),
    ApplyStash(String),
    DropStash(String),
    Resolve {
        path: String,
        source: String,
        result: String,
    },
    Restore(String, String),
    Rollback(Vec<String>),
    Continue,
    Abort,
}
#[derive(Clone, PartialEq, Eq)]
pub struct Review {
    pub summary: String,
    pub action: Action,
    status: Status,
    repo: Repo,
    index: Vec<u8>,
    target: String,
    transport: String,
}

fn require(cond: bool, s: &str) -> Result<()> {
    if cond { Ok(()) } else { Err(s.into()) }
}
impl Repo {
    fn clean_tree(&self) -> Result<()> {
        let raw = self.run(&["status", "--porcelain", "-z", "--untracked-files=normal"])?;
        require(
            raw.is_empty(),
            "工作树还有修改，请先提交或储藏。切分支、拉取和合并影响整个仓库",
        )
    }
    fn branch_name(&self, name: &str) -> Result<()> {
        require(clean(name) && !name.starts_with('@'), "无效分支名")?;
        self.run(&["check-ref-format", "--branch", name])?;
        Ok(())
    }
    fn selected_ref(&self, name: &str) -> Result<String> {
        let refs = self.refs()?;
        let reference = if refs.local.iter().any(|s| s == name) {
            format!("refs/heads/{name}")
        } else if refs.remote.iter().any(|s| s == name) {
            format!("refs/remotes/{name}")
        } else {
            return Err("分支已不存在，请刷新".into());
        };
        self.rev(&reference)
    }
    pub fn review(&self, action: Action) -> Result<Review> {
        use Action::*;
        let status = self.status()?;
        let b = &status.branch;
        let head = &status.head;
        let mut summary = format!("{} · {}\n", self.root.display(), b);
        let mut index = vec![];
        let mut target = String::new();
        let mut transport = String::new();
        if !status.operation.is_empty() && !matches!(action, Resolve { .. } | Continue | Abort) {
            return Err(format!("请先完成或中止 {}", status.operation));
        }
        match &action {
            Commit {
                paths,
                message,
                push,
            } => {
                require(status.conflicts.is_empty(), "请先解决冲突")?;
                require(!message.trim().is_empty(), "请填写提交说明")?;
                index = self.index_entries(paths, false)?;
                summary += &format!(
                    "仅提交所选的 {} 个暂存版本，其他暂存文件保持原状。\n{}\n\n{}",
                    paths.len(),
                    message,
                    paths.join("\n")
                );
                if *push {
                    summary += "\n提交成功后另行预览推送。"
                }
            }
            Create(name) => {
                self.branch_name(name)?;
                require(!head.is_empty(), "请先完成首次提交")?;
                summary += &format!("从当前提交创建并切换到 {name}，保留工作树修改。")
            }
            Delete(name) => {
                self.branch_name(name)?;
                require(name != b, "不能删除当前分支")?;
                target = self.rev(&format!("refs/heads/{name}"))?;
                summary += &format!("删除本地已合并分支 {name} · {}", &target[..8]);
            }
            Switch(name) | Merge(name) | Rebase(name) => {
                self.clean_tree()?;
                require(name != b, "已经在此分支")?;
                target = self.selected_ref(name)?;
                if matches!(action, Switch(_)) {
                    self.run(&[
                        "cat-file",
                        "-e",
                        &format!("{target}:{}wingapi.yaml", self.prefix),
                    ])
                    .map_err(|_| "目标分支没有当前项目")?;
                    summary += &format!("整个仓库将切换到 {name} · {}\n", &target[..8]);
                } else {
                    let base = self.run(&["merge-base", head, &target])?;
                    let local = self.run(&["diff", "--name-only", "-z", base.trim(), head])?;
                    let incoming =
                        self.run(&["diff", "--name-only", "-z", base.trim(), &target])?;
                    let ours: std::collections::BTreeSet<_> =
                        local.split_terminator('\0').collect();
                    let overlap: Vec<_> = incoming
                        .split_terminator('\0')
                        .filter(|p| ours.contains(p))
                        .collect();
                    let verb = if matches!(action, Rebase(_)) {
                        "将当前分支的提交变基到目标分支，提交 ID 将改变"
                    } else {
                        "把目标分支合并到当前分支"
                    };
                    summary += &format!(
                        "{verb}\n目标 {name} · {}\n双方均修改 {} 个文件，需注意冲突\n{}\n",
                        &target[..8],
                        overlap.len(),
                        overlap.join("\n")
                    );
                }
                summary += "整个工作树的差异\n";
                summary += &self.run(&[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--stat",
                    head,
                    &target,
                ])?;
            }
            Remote(name, url) => {
                self.branch_name(name)?;
                check_remote(url)?;
                summary += &format!("添加远端 {name}\n{url}")
            }
            Fetch(remote) | Push(remote) | Pull(remote) => {
                require(clean(remote), "请先添加远端")?;
                let mut args = vec!["remote", "get-url", "--all", remote];
                if matches!(action, Push(_)) {
                    args.insert(2, "--push")
                }
                transport = self.run(&args)?.trim().to_string();
                check_remote(&transport)?;
                summary += &format!("远端 {remote}\n{transport}\n");
                if matches!(action, Fetch(_)) {
                    summary += "获取远端分支，不合并。"
                } else {
                    self.branch_name(b)?;
                    require(
                        !head.is_empty() && b != "(detached)",
                        "请先提交并切换到本地分支",
                    )?;
                    target = status
                        .upstream
                        .strip_prefix(&format!("{remote}/"))
                        .unwrap_or(b)
                        .to_owned();
                    self.branch_name(&target)?;
                    if matches!(action, Push(_)) {
                        let remote_ref = format!("refs/remotes/{remote}/{target}");
                        let range = self
                            .rev(&remote_ref)
                            .map_or_else(|_| head.clone(), |from| format!("{from}..{head}"));
                        let commits = self.run(&["log", "-30", "--format=%h  %s", &range])?;
                        summary += &format!(
                            "推送 {b} → {remote}/{target}\n包含整个分支的本地提交（含项目外变更），不强推。\n按本机远端记录列出最近 30 条\n{commits}"
                        );
                    } else {
                        self.clean_tree()?;
                        summary += &format!(
                            "拉取 {remote}/{target}。先获取远端，再预览并确认合并到 {b}。"
                        );
                    }
                }
            }
            Stash(name) => {
                let all = self.run(&[
                    "status",
                    "--porcelain=v1",
                    "--no-renames",
                    "--untracked-files=all",
                    "-z",
                ])?;
                require(
                    !all.is_empty()
                        && all
                            .split_terminator('\0')
                            .all(|l| l.get(3..).and_then(|p| self.relative(p)).is_some()),
                    "存在项目外变更或没有修改，已停止储藏",
                )?;
                require(status.conflicts.is_empty(), "冲突期间无法储藏")?;
                summary += &format!("储藏当前项目已暂存、未暂存和新增的文件\n{name}");
            }
            ApplyStash(hash) | DropStash(hash) => {
                let list = self.refs()?.stashes;
                let pos = list
                    .iter()
                    .position(|(v, _)| v == hash)
                    .ok_or("储藏已变化")?;
                target = format!("stash@{{{pos}}}");
                let paths = self.run(&[
                    "stash",
                    "show",
                    "--include-untracked",
                    "--no-renames",
                    "--name-only",
                    "-z",
                    &target,
                ])?;
                require(
                    paths
                        .split_terminator('\0')
                        .all(|p| self.relative(p).is_some()),
                    "储藏包含项目外文件",
                )?;
                if matches!(action, ApplyStash(_)) {
                    self.clean_tree()?;
                    summary += "恢复储藏并保留原记录\n"
                } else {
                    summary += "永久删除这条储藏\n"
                }
                summary += &format!("{}\n{}", list[pos].1, paths.replace('\0', "\n"));
            }
            Resolve {
                path,
                source,
                result,
            } => {
                let p = self.path(path)?;
                require(
                    status.conflicts.iter().any(|i| i.path == *path),
                    "冲突状态已改变",
                )?;
                require(
                    read_text(&self.root.join(&p))? == *source,
                    "冲突文件已被外部编辑，请重新打开",
                )?;
                if result.is_empty() {
                    let d = self.diff(path, &Side::Conflict)?;
                    require(
                        path != "wingapi.yaml" && (d.left.is_empty() || d.right.is_empty()),
                        "请选择保留的版本",
                    )?;
                    summary += &format!("接受删除，移除工作区文件并暂存删除\n{path}");
                } else {
                    commit::check(result, path)?;
                    validate_document(path, result)?;
                    summary += &format!("写入合并结果并标记为已解决\n{path}");
                }
            }
            Rollback(paths) => {
                require(!paths.is_empty() && !head.is_empty(), "请选择已跟踪的变更")?;
                let mut cmd = git(&self.root);
                cmd.args(["ls-files", "--stage", "-z", "--"]);
                for path in paths {
                    let p = self.path(path)?;
                    require(
                        status
                            .changes
                            .iter()
                            .chain(&status.staged)
                            .any(|e| e.path == *path)
                            && !status.conflicts.iter().any(|e| e.path == *path),
                        "请选择没有冲突的变更",
                    )?;
                    // 新增和未跟踪文件不能用恢复 HEAD 的方式删除。
                    let local = self.root.join(&p);
                    let tree = self.run(&["ls-tree", "-z", head, "--", &p])?;
                    require(
                        (tree.starts_with("100644 blob ") || tree.starts_with("100755 blob "))
                            && !status
                                .changes
                                .iter()
                                .any(|e| e.path == *path && e.code == '?')
                            && !(local.exists()
                                && status
                                    .staged
                                    .iter()
                                    .any(|e| e.path == *path && e.code == 'D')),
                        "请单独处理新增或未跟踪的文件",
                    )?;
                    cmd.arg(&p);
                    if local.try_exists().map_err(|e| e.to_string())? {
                        require(local.is_file(), "仅允许回滚普通文件")?;
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            let mode = local
                                .metadata()
                                .map_err(|e| e.to_string())?
                                .permissions()
                                .mode();
                            target += &format!("{mode:o}:");
                        }
                        target += &self.run(&["hash-object", "--no-filters", "--", &p])?;
                    } else {
                        target.push('-');
                    }
                }
                index = execute(cmd, None)?.into_bytes();
                summary += &format!(
                    "以下文件的暂存区和工作区将恢复到当前提交，未提交修改会丢失。\n{}",
                    paths.join("\n")
                );
            }
            Restore(path, hash) => {
                let p = self.path(path)?;
                require(
                    oid(hash) && self.files(hash)?.iter().any(|s| s == path),
                    "请选择该文件存在的历史版本",
                )?;
                require(
                    self.run(&[
                        "status",
                        "--porcelain",
                        "-z",
                        "--untracked-files=all",
                        "--",
                        &p,
                    ])?
                    .is_empty(),
                    "文件有未提交的修改，请先提交或储藏",
                )?;
                require(
                    !self.root.join(&p).exists() || !self.run(&["ls-files", "--", &p])?.is_empty(),
                    "目标位置有未跟踪文件",
                )?;
                self.run(&["cat-file", "-e", &format!("{hash}:{p}")])
                    .map_err(|_| "该版本中已删除文件，请选择更早的提交")?;
                summary += &format!(
                    "恢复 {} 中的 {path}\n仅修改工作区，不自动提交。",
                    &hash[..8]
                )
            }
            Continue | Abort => {
                require(
                    matches!(status.operation.as_str(), "merge" | "rebase"),
                    "当前没有进行中的合并或变基",
                )?;
                if matches!(action, Continue) {
                    require(
                        self.run(&["ls-files", "-u", "-z"])?.is_empty(),
                        "仍有未解决的冲突",
                    )?;
                    let paths = status
                        .staged
                        .iter()
                        .map(|e| e.path.clone())
                        .collect::<Vec<_>>();
                    if !paths.is_empty() {
                        index = self.index_entries(&paths, true)?;
                    } else {
                        require(
                            self.run(&["diff", "--cached", "--name-only", "-z"])?
                                .is_empty(),
                            "有项目外暂存文件",
                        )?
                    }
                    summary += &format!("继续 {} 并应用已解决的内容", status.operation)
                } else {
                    summary += &format!(
                        "中止 {}，放弃本次冲突解决结果，恢复整个仓库的操作前状态。",
                        status.operation
                    )
                }
            }
        }
        Ok(Review {
            summary,
            action,
            status,
            repo: self.clone(),
            index,
            target,
            transport,
        })
    }
    pub fn apply(&self, review: Review) -> Result<String> {
        use Action::*;
        require(
            Self::open(&self.project)? == review.repo && *self == review.repo,
            "当前工作树已变化",
        )?;
        let fresh = self.review(review.action.clone())?;
        require(fresh == review, "仓库内容已变化，请重新确认")?;
        let branch = &review.status.branch;
        let target = &review.target;
        let result = match review.action {
            Commit { message, .. } => {
                self.commit_index(review.index, &message, &review.status.head)
            }
            Create(s) => self.run(&["switch", "-c", &s]),
            Delete(s) => self.run(&["branch", "-d", &s]),
            Switch(s) => {
                if self.refs()?.remote.contains(&s) && !self.refs()?.local.contains(&s) {
                    let (_, name) = s.split_once('/').ok_or("无效的远端分支")?;
                    self.branch_name(name)?;
                    self.run(&["switch", "--track", "-c", name, &s])
                } else {
                    self.run(&["switch", "--", &s])
                }
            }
            Merge(_) => self.run(&["merge", "--no-edit", target]),
            Rebase(_) => self.run(&["rebase", target]),
            Remote(name, url) => self.run(&["remote", "add", &name, &url]),
            Fetch(r) => self.run(&["fetch", "--no-recurse-submodules", &r]),
            Pull(r) => self
                .run(&[
                    "fetch",
                    "--no-recurse-submodules",
                    &r,
                    &format!("refs/heads/{target}:refs/remotes/{r}/{target}"),
                ])
                .map(|_| format!("{r}/{target}")),
            Push(r) => self.run(&[
                "push",
                "--no-follow-tags",
                "--recurse-submodules=no",
                "--set-upstream",
                &r,
                &format!("refs/heads/{branch}:refs/heads/{target}"),
            ]),
            Stash(s) => {
                let mut cmd = git(&self.root);
                cmd.args([
                    "stash",
                    "push",
                    "--include-untracked",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                    "--message",
                    if s.trim().is_empty() {
                        "WingApi 本地修改"
                    } else {
                        &s
                    },
                ]);
                let mut paths = Vec::new();
                for e in review.status.staged.iter().chain(&review.status.changes) {
                    paths.extend_from_slice(self.path(&e.path)?.as_bytes());
                    paths.push(0);
                }
                execute(cmd, Some(paths))
            }
            ApplyStash(_) => self.run(&["stash", "apply", "--index", target]),
            DropStash(_) => self.run(&["stash", "drop", target]),
            Rollback(paths) => {
                let mut cmd = git(&self.root);
                cmd.args([
                    "restore",
                    "--worktree",
                    "--staged",
                    "--source",
                    &review.status.head,
                    "--",
                ]);
                for path in paths {
                    cmd.arg(self.path(&path)?);
                }
                execute(cmd, None)
            }
            Restore(path, hash) => self.run(&[
                "restore",
                "--worktree",
                "--source",
                &hash,
                "--",
                &self.path(&path)?,
            ]),
            Resolve { path, result, .. } => {
                let p = self.path(&path)?;
                if result.is_empty() {
                    self.run(&["rm", "--", &p])
                } else {
                    atomic(&self.root.join(&p), &result)?;
                    self.run(&["add", "--", &p])
                }
            }
            Continue => self.run(&[&review.status.operation, "--continue"]),
            Abort => self.run(&[&review.status.operation, "--abort"]),
        };
        result.map(|s| {
            if s.trim().is_empty() {
                "操作完成".into()
            } else {
                s
            }
        })
    }
}
fn validate_document(path: &str, text: &str) -> Result<()> {
    use wingapi_domain::api::{Item, Manifest};
    if path.starts_with("docs/") {
        return super::commit::check(text, path);
    }
    if path == "wingapi.yaml" {
        let m: Manifest = serde_yaml_ng::from_str(text).map_err(|_| "项目格式错误")?;
        require(m.kind == "Project" && m.format == 1, "项目格式错误")
    } else if path.starts_with("models/") {
        let v: serde_json::Value = serde_json::from_str(text).map_err(|_| "模型格式错误")?;
        require(v["kind"] == "Model" && v["format"] == 1, "模型格式错误")
    } else {
        let i: Item = serde_yaml_ng::from_str(text).map_err(|_| "接口或用例格式错误")?;
        require(
            i.format == 1 && matches!(i.kind.as_str(), "Operation" | "Case"),
            "接口或用例格式错误",
        )
    }
}
