use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use wingapi_domain::api::id;
use wingapi_git::{Action::*, Repo, Side, resolve_next};

struct Lab(PathBuf);
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
const FILE: &str = "services/library/版本 配置.yaml";
fn write(r: &Repo, method: &str) {
    fs::write(r.project.join(FILE),format!("kind: Operation\nformat: 1\nid: op_demo\nname: 版本列表\nservice: library\nrequest:\n  method: {method}\n  path: /editions\n")).unwrap()
}
fn setup(nested: bool) -> (Lab, Repo) {
    let tmp = Lab(std::env::temp_dir().join(id("wingapi_git")));
    let root = tmp.0.join("客户端");
    let project = if nested {
        root.join("接口 工作区")
    } else {
        root.clone()
    };
    fs::create_dir_all(project.join("services/library")).unwrap();
    fs::write(project.join("wingapi.yaml"),"kind: Project\nformat: 1\nid: demo\nname: 测试\nminWriter: 0.1.0\nservices:\n- id: library\n").unwrap();
    if nested {
        git(&root, &["init", "-b", "main"]);
    } else {
        Repo::init(&root).unwrap();
    }
    git(&root, &["config", "user.name", "WingApi"]);
    git(&root, &["config", "user.email", "tests@example.invalid"]);
    let r = Repo::open(&project).unwrap();
    write(&r, "GET");
    let paths = vec!["wingapi.yaml".into(), FILE.into()];
    r.stage(&paths, true).unwrap();
    r.apply(
        r.review(Commit {
            message: "初始化接口仓库".into(),
            paths,
            push: false,
        })
        .unwrap(),
    )
    .unwrap();
    (tmp, r)
}
fn perform(r: &Repo, act: wingapi_git::Action) -> String {
    r.apply(r.review(act).unwrap()).unwrap()
}
fn commit(r: &Repo, method: &str) {
    write(r, method);
    let paths = vec![FILE.into()];
    r.stage(&paths, true).unwrap();
    perform(
        r,
        Commit {
            message: format!("修改请求方法为 {method}"),
            paths,
            push: false,
        },
    );
}
#[test]
fn staged_only_nested_partial_and_secrets() {
    let (_tmp, r) = setup(true);
    let java = r.root.join("Demo.java");
    fs::write(java, "class Test {}").unwrap();
    git(&r.root, &["add", "Demo.java"]);
    let files = vec![FILE.into()];
    write(&r, "POST");
    r.stage(&files, true).unwrap();
    r.stage(&files, false).unwrap();
    assert!(r.status().unwrap().staged.is_empty());
    r.stage(&files, true).unwrap();
    write(&r, "PATCH");
    let staged = r.diff(FILE, &Side::Staged).unwrap();
    assert!(
        staged
            .fields
            .iter()
            .any(|x| x.risk && x.field == "request.method" && x.after.contains("POST"))
    );
    assert!(
        r.diff(FILE, &Side::Working)
            .unwrap()
            .right
            .contains("PATCH")
    );
    perform(
        &r,
        Commit {
            message: "仅提交接口暂存内容".into(),
            paths: files.clone(),
            push: false,
        },
    );
    assert!(git(&r.root, &["show", &format!("HEAD:接口 工作区/{FILE}")]).contains("POST"));
    assert_eq!(
        git(&r.root, &["diff", "--cached", "--name-only"]).trim(),
        "Demo.java"
    );
    assert!(
        fs::read_to_string(r.project.join(FILE))
            .unwrap()
            .contains("PATCH")
    );
    for bad in [
        "../Demo.java",
        "services/../../Demo.java",
        ".git/config",
        "wingapi.yaml/../Demo.java",
    ] {
        assert!(r.stage(&[bad.into()], true).is_err())
    }
    fs::write(
        r.project.join(FILE),
        "headers:\n  - name: Authorization\n    value: topsecret",
    )
    .unwrap();
    r.stage(&files, true).unwrap();
    write(&r, "GET");
    assert!(
        r.review(Commit {
            paths: files,
            message: "拒绝明文密钥".into(),
            push: false
        })
        .is_err()
    );
}

#[test]
fn conflicts_abort_continue_log_and_restore() {
    let (_tmp, r) = setup(false);
    let first = r.status().unwrap().head;
    perform(&r, Create("feature".into()));
    commit(&r, "PATCH");
    perform(&r, Switch("main".into()));
    commit(&r, "POST");
    for abort in [true, false] {
        let review = r.review(Merge("feature".into())).unwrap();
        assert!(review.summary.contains("双方均修改 1"));
        assert!(r.apply(review).is_err());
        assert_eq!(r.status().unwrap().conflicts[0].path, FILE);
        if abort {
            perform(&r, Abort);
            continue;
        }
        let d = r.diff(FILE, &Side::Conflict).unwrap();
        assert!(d.base.contains("GET"));
        let mut result = d.merged.clone();
        assert!(resolve_next(&mut result, false));
        assert!(result.contains("PATCH"));
        perform(
            &r,
            Resolve {
                path: FILE.into(),
                source: d.merged,
                result,
            },
        );
        perform(&r, Continue);
    }
    perform(&r, Delete("feature".into()));
    assert!(r.log(None, 2).unwrap().more);
    assert!(r.log(Some(FILE), 100).unwrap().rows.len() >= 2);
    assert!(r.files(&first).unwrap().contains(&FILE.to_string()));
    assert!(
        r.diff(FILE, &Side::History(first.clone()))
            .unwrap()
            .right
            .contains("GET")
    );
    perform(&r, Restore(FILE.into(), first));
    assert!(r.diff(FILE, &Side::Working).unwrap().right.contains("GET"));
}

#[test]
fn local_remote_clone_fetch_push_and_pull() {
    let (tmp, r) = setup(false);
    let bare = tmp.0.join("remote.git");
    git(&tmp.0, &["init", "--bare", "-b", "main", "remote.git"]);
    let url = bare.to_str().unwrap().to_string();
    perform(&r, Remote("origin".into(), url.clone()));
    perform(&r, Push("origin".into()));
    let other = tmp.0.join("clone");
    Repo::clone_into(&url, &other).unwrap();
    let c = Repo::open(&other).unwrap();
    commit(&r, "POST");
    perform(&r, Push("origin".into()));
    perform(&c, Fetch("origin".into()));
    assert_eq!(c.status().unwrap().behind, 1);
    let target = perform(&c, Pull("origin".into()));
    perform(&c, Merge(target));
    assert_eq!(r.status().unwrap().head, c.status().unwrap().head);
}

#[test]
fn stash_and_stale_approval_and_rebase() {
    let (_tmp, r) = setup(false);
    write(&r, "POST");
    perform(&r, Stash("切换前保留".into()));
    let stash = r.refs().unwrap().stashes[0].0.clone();
    perform(&r, ApplyStash(stash.clone()));
    perform(&r, DropStash(stash));
    assert!(r.refs().unwrap().stashes.is_empty());
    r.stage(&[FILE.into()], true).unwrap();
    let old = r
        .review(Commit {
            message: "变更".into(),
            push: false,
            paths: vec![FILE.into()],
        })
        .unwrap();
    write(&r, "PATCH");
    r.stage(&[FILE.into()], true).unwrap();
    assert!(r.apply(old).is_err());
    commit(&r, "POST");
    perform(&r, Create("feature".into()));
    perform(&r, Switch("main".into()));
    commit(&r, "PATCH");
    perform(&r, Switch("feature".into()));
    perform(&r, Rebase("main".into()));
    assert!(
        fs::read_to_string(r.project.join(FILE))
            .unwrap()
            .contains("PATCH")
    );
}
#[test]
fn deletion_and_only_selected_staged_file() {
    let (_tmp, r) = setup(false);
    let file = r.project.join(FILE);
    let path = "services/library/another.yaml";
    fs::copy(&file, r.project.join(path)).unwrap();
    fs::remove_file(&file).unwrap();
    r.stage(&[path.into(), FILE.into()], true).unwrap();
    perform(
        &r,
        Commit {
            message: "删除原文件".into(),
            paths: vec![FILE.into()],
            push: false,
        },
    );
    let status = r.status().unwrap();
    assert_eq!(status.staged.len(), 1);
    assert_eq!(status.staged[0].path, path);
    assert_eq!(r.files(&status.head).unwrap(), vec![FILE]);
}
#[test]
fn refuse_outside_stash_and_branch_switch() {
    let (_tmp, r) = setup(true);
    perform(&r, Create("feature".into()));
    fs::write(r.root.join("private.txt"), "local only").unwrap();
    write(&r, "POST");
    assert!(r.review(Stash("草稿".into())).is_err());
    assert!(r.review(Switch("main".into())).is_err());
    assert!(r.review(Create("-bad".into())).is_err());
    assert!(
        r.review(Remote(
            "origin".into(),
            "https://user:secret@invalid/".into()
        ))
        .is_err()
    );
}

#[test]
fn rollback_checks_index_worktree_and_scope() {
    let (_lab, r) = setup(true);
    write(&r, "POST");
    r.stage(&[FILE.into()], true).unwrap();
    write(&r, "PUT");
    let action = Rollback(vec![FILE.into()]);
    let stale = r.review(action.clone()).unwrap();
    write(&r, "PATCH");
    assert!(r.apply(stale).is_err());
    assert!(
        fs::read_to_string(r.project.join(FILE))
            .unwrap()
            .contains("PATCH")
    );
    let stale = r.review(action.clone()).unwrap();
    write(&r, "DELETE");
    r.stage(&[FILE.into()], true).unwrap();
    write(&r, "PATCH");
    assert!(r.apply(stale).is_err());
    let new = "services/library/new.yaml";
    fs::write(r.project.join(new), "draft").unwrap();
    assert!(r.review(Rollback(vec![new.into()])).is_err());
    assert!(r.review(Rollback(vec!["../wingapi.yaml".into()])).is_err());
    perform(&r, action);
    assert!(
        fs::read_to_string(r.project.join(FILE))
            .unwrap()
            .contains("GET")
    );
    assert!(r.status().unwrap().staged.is_empty());
    assert_eq!(fs::read_to_string(r.project.join(new)).unwrap(), "draft");
    commit(&r, "PUT");
    let log = r.log(None, 10).unwrap();
    let mut rows = log.rows.iter().filter(|row| !row.hash.is_empty());
    let head = rows.next().unwrap();
    assert_eq!(head.parents[0], rows.next().unwrap().hash);

    // 已暂存删除后，在原位置新建的同名文件也必须保留。
    fs::remove_file(r.project.join(FILE)).unwrap();
    r.stage(&[FILE.into()], true).unwrap();
    let stale = r.review(Rollback(vec![FILE.into()])).unwrap();
    write(&r, "PATCH");
    assert!(r.review(Rollback(vec![FILE.into()])).is_err());
    assert!(r.apply(stale).is_err());
    assert!(
        fs::read_to_string(r.project.join(FILE))
            .unwrap()
            .contains("PATCH")
    );
}

#[test]
fn api_docs_git_round_trip() {
    let (_lab, r) = setup(true);
    for file in ["docs/sites/main.json", "docs/guides/intro.md", "docs/en/guides/intro.md", "docs/en/api/op_demo.md"] {
        let path = r.project.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, if file.ends_with(".json") { "{}" } else { "# Introduction" }).unwrap();
        let paths = vec![file.to_owned()];
        assert_eq!(r.status().unwrap().changes[0].path, file);
        r.stage(&paths, true).unwrap();
        r.apply(r.review(Commit {
            message: "添加双语站点文档".into(),
            paths,
            push: false,
        }).unwrap()).unwrap();
        assert!(r.status().unwrap().changes.is_empty());
    }
    let path = "docs/api/op_demo.md";
    fs::create_dir_all(r.project.join("docs/api")).unwrap();
    fs::write(
        r.project.join(path),
        "# 版本列表\n\n\"token\": \"{{token}}\"\n\n```jsonc\n{\"enabled\":true}\n```",
    )
    .unwrap();
    fs::write(r.project.join("docs/private.md"), "private").unwrap();
    let status = r.status().unwrap();
    assert_eq!(status.changes.len(), 1);
    assert_eq!(status.changes[0].path, path);
    assert!(
        r.diff(path, &Side::Working)
            .unwrap()
            .right
            .contains("版本列表")
    );
    let paths = vec![path.into()];
    r.stage(&paths, true).unwrap();
    r.apply(
        r.review(Commit {
            message: "更新接口文档".into(),
            paths: paths.clone(),
            push: false,
        })
        .unwrap(),
    )
    .unwrap();
    assert!(r.status().unwrap().changes.is_empty());
    fs::write(r.project.join(path), "### 示例\n\"password\": \"plain\"").unwrap();
    r.stage(&paths, true).unwrap();
    assert!(
        r.review(Commit {
            message: "检查文档敏感字段".into(),
            paths,
            push: false
        })
        .is_err()
    );
}
