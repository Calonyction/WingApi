use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};
use wingapi_app::api::{Item, Workspace, id};

#[test]
fn docs_cli_reads_previews_and_checks_version() {
    let root = std::env::temp_dir().join(id("docs"));
    let mut ws = Workspace::create(&root, "Docs").unwrap();
    let mut item = Item::new("Shelves", "POST", "/shelves");
    item.id = "shelves".into();
    item.service = ws.manifest.services[0].id.clone();
    item.request.body = r#"{"binding":"Old","leaves":19182}"#.into();
    item.responses
        .push(json!({"status":200,"body":{"id":"private-order-number"}}));
    ws.save(&item).unwrap();
    let run = |args: &[&str], input: &str, ok: bool| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_wingapi"))
            .arg("--project")
            .arg(&root)
            .arg("docs")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.success(), ok, "{out:?}");
        if ok {
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        } else {
            Value::Null
        }
    };
    let info = run(&["get", "shelves"], "", true);
    let rev = info["version"].as_str().unwrap();
    let generated = run(&["generate", "shelves"], "", true);
    assert!(generated["markdown"].as_str().unwrap().contains("leaves"));
    assert!(!generated.to_string().contains("Old"));
    assert!(!generated.to_string().contains("19182"));
    let md = "## 书单\n```jsonc\n{\n// 书籍页数 @required\n\"leaves\":12}\n```\n<Responses />\n";
    let preview = run(
        &["set", "shelves", "-", "--if-match", rev, "--dry-run"],
        md,
        true,
    );
    assert_eq!(preview["blocks"][1]["value"][0]["required"], true);
    assert_eq!(preview["blocks"][1]["value"][0]["description"], "书籍页数");
    assert!(!preview.to_string().contains("private-order-number"));
    let path = root.join("docs/api/shelves.md");
    assert!(!path.exists());
    run(&["check", "shelves", "-"], "```jsonc\n{", false);
    run(&["set", "shelves", "-", "--if-match", rev], md, true);
    run(&["set", "shelves", "-", "--if-match", rev], "stale", false);
    assert_eq!(run(&["get", "shelves"], "", true)["markdown"], md);
    assert_eq!(run(&["list"], "", true)["items"][0]["exists"], true);
    let current = run(&["get", "shelves"], "", true);
    let rev = current["version"].as_str().unwrap();
    item.name = "New name".into();
    ws.save(&item).unwrap();
    run(&["set", "shelves", "-", "--if-match", rev], "stale", false);
    assert_eq!(run(&["get", "shelves"], "", true)["markdown"], md);
    assert_eq!(fs::read_to_string(&path).unwrap(), md);
    let tree = run(&["tree"], "", true);
    let rev = tree["version"].as_str().unwrap();
    let mut outline = tree["outline"].clone();
    assert_eq!(outline["entries"].as_array().unwrap().len(), 1);
    outline["entries"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"shelves","kind":"api","title":"书单","en":"Shelves"}));
    let payload = outline.to_string();
    run(
        &["set-tree", "-", "--if-match", rev, "--dry-run"],
        &payload,
        true,
    );
    run(&["set-tree", "-", "--if-match", rev], &payload, true);
    run(&["set-tree", "-", "--if-match", rev], &payload, false);
    let mut private = Item::new("PRIVATE_API", "GET", "/private-resource");
    private.service = item.service.clone();
    ws.save(&private).unwrap();
    run(&["get", &private.id, "--site", "main"], "", false);
    run(&["get", "index", "--lang", "fr"], "", false);
    run(&["preview", "index", "-"], "<Api ref=\"missing\" />", false);
    let zh = run(&["get", "index"], "", true);
    let md_zh = "# 介绍\n\n<Api ref=\"shelves\" />\n\n</script><b>unsafe</b>";
    let next = run(
        &[
            "set",
            "index",
            "-",
            "--if-match",
            zh["version"].as_str().unwrap(),
        ],
        md_zh,
        true,
    );
    let en = run(&["get", "index", "--lang", "en"], "", true);
    assert_eq!(en["sourceMarkdown"], md_zh);
    let saved = run(
        &[
            "set",
            "index",
            "-",
            "--lang",
            "en",
            "--if-match",
            en["version"].as_str().unwrap(),
        ],
        "# Overview",
        true,
    );
    assert_eq!(
        run(&["translations"], "", true)["items"][0]["status"],
        "current"
    );
    run(
        &[
            "set",
            "index",
            "-",
            "--if-match",
            next["version"].as_str().unwrap(),
        ],
        &format!("{md_zh}\n\n新增"),
        true,
    );
    run(
        &[
            "set",
            "index",
            "-",
            "--lang",
            "en",
            "--if-match",
            saved["version"].as_str().unwrap(),
        ],
        "# Wrong",
        false,
    );
    assert_eq!(
        run(&["translations"], "", true)["items"][0]["status"],
        "outdated"
    );
    let output = root.join("index.html");
    let build = ["build", "--output", output.to_str().unwrap()];
    run(&build, "", true);
    run(&build, "", false);
    let html = fs::read_to_string(output).unwrap();
    let site = root.join("published");
    let export = [
        "build",
        "--format",
        "site",
        "--output",
        site.to_str().unwrap(),
    ];
    run(&[&export[..], &["--dry-run"]].concat(), "", true);
    assert!(!site.exists());
    run(&export, "", true);
    run(&export, "", false);
    let shell = fs::read_to_string(site.join("index.html")).unwrap();
    assert!(!shell.contains("书籍页数"));
    let details = fs::read_dir(site.join("details"))
        .unwrap()
        .map(|d| fs::read_to_string(d.unwrap().path()).unwrap())
        .collect::<Vec<_>>()
        .join("");
    assert!(details.contains("书籍页数") && details.contains("Overview"));
    assert!(!details.contains("PRIVATE_API") && !shell.contains("PRIVATE_API"));
    assert!(html.contains("Overview") && html.contains("书籍页数"));
    for hidden in [
        "PRIVATE_API",
        "private-resource",
        "private-order-number",
        "</script><b>unsafe",
        "wingapi-source:",
    ] {
        assert!(!html.contains(hidden), "{hidden}");
    }
    let secondary = json!({"id":"dev","title":"开发者","entries":[{"id":"getting_started","kind":"page","title":"指南"}]});
    run(
        &["set-tree", "-", "--site", "dev", "--if-match", "new"],
        &secondary.to_string(),
        true,
    );
    assert_eq!(run(&["sites"], "", true)["sites"], json!(["main", "dev"]));
    run(&["validate", "--site", "dev"], "", true);
    #[cfg(unix)]
    {
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(root.join("wingapi.yaml"), &path).unwrap();
        run(&["get", "shelves"], "", false);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn docs_are_included_in_cli_git_changes() {
    let root = std::env::temp_dir().join(id("docs_git"));
    let ws = Workspace::create(&root, "Docs").unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .current_dir(&root)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    let changes = || {
        let result = Command::new(env!("CARGO_BIN_EXE_wingapi"))
            .arg("--project")
            .arg(&root)
            .arg("git")
            .output()
            .unwrap();
        assert!(result.status.success());
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["changes"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let path = ws.root.join("docs/api/shelves.md");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "# 草稿\n").unwrap();
    fs::write(ws.root.join("docs/private.md"), "private").unwrap();
    for file in [
        "docs/guides/index.md",
        "docs/en/guides/index.md",
        "docs/sites/main.json",
        "docs/en/api/shelves.md",
    ] {
        let path = ws.root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "test").unwrap();
        assert!(changes().contains(file), "{file}");
    }
    let untracked = changes();
    assert!(untracked.contains("?? docs/api/shelves.md"));
    assert!(!untracked.contains("private.md"));
    git(&["add", "docs/api/shelves.md"]);
    fs::write(&path, "# 修订\n").unwrap();
    let both = changes();
    assert!(both.contains("+# 草稿") && both.contains("+# 修订"));
    fs::remove_dir_all(root).unwrap();
}
