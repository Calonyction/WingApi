//! 验证跨进程确认、前置操作后的请求、命令行与 MCP 的授权隔离。
use serde_json::{Value, json};
use std::{fs, process::Command};
use wingapi_app::api::*;

#[test]
fn capture_cli_and_ai_round_trip() {
    let dir = std::env::temp_dir().join(id("capture"));
    let root = dir.join("project");
    let mut ws = Workspace::create(&root, "T").unwrap();
    let mut item = Item::new("test", "POST", "{{baseUrl}}/shelf");
    item.service = ws.manifest.services[0].id.clone();
    item.request.mode = "json".into();
    item.request.body = r#"{"shelfId":{{number}}}"#.into();
    item.hooks.before.push(Step {
        kind: "header".into(),
        name: "X-Shelf".into(),
        value: "{{number}}".into(),
        ..Default::default()
    });
    ws.save(&item).unwrap();
    let call = |args: &[&str], success: bool| {
        let output = Command::new(env!("CARGO_BIN_EXE_wingapi"))
            .arg("--project")
            .arg(&root)
            .args(args)
            .env("WINGAPI_STATE_DIR", dir.join("state"))
            .output()
            .unwrap();
        assert_eq!(output.status.success(), success, "{:?}", output);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let mut router = wingapi_app::mock::Router::default();
    router
        .insert(
            "POST",
            "/shelf",
            200,
            "application/json",
            0,
            br#"{"accessToken":"hidden","ok":true}"#.to_vec(),
        )
        .unwrap();
    let upstream = wingapi_app::mock::start(router, 0).unwrap();
    let base = format!("baseUrl={}", upstream.url());
    let res = call(
        &[
            "send",
            &item.id,
            "--var",
            &base,
            "--var",
            "number=73",
            "--capture",
        ],
        true,
    );
    let flow = &res["capture"][0];
    assert!(
        flow["request"]["headers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == &json!(["x-shelf", "73"]))
    );
    assert_eq!(flow["request"]["body"], r#"{"shelfId":73}"#);
    assert!(!res.to_string().contains("hidden"));
    assert!(
        call(
            &["send", &item.id, "--var", &base, "--var", "number=73"],
            true
        )
        .get("capture")
        .is_none()
    );
    let file = dir.join("test.har");
    let path = file.to_str().unwrap();
    let har = json!({"log":{"entries":[{"request":{"method":"GET","url":"https://test.invalid/shelf","queryString":[{"name":"page","value":"1"}]},"response":{"status":200,"content":{"text":"{\"n\":7}"}}}]}});
    fs::write(&file, har.to_string()).unwrap();
    assert_eq!(
        call(&["capture", "list", path, "--filter", "GET 200"], true)["items"][0]["id"],
        1
    );
    assert_eq!(
        call(&["capture", "import", path, "--as", "mock"], true)["written"],
        false
    );
    assert_eq!(
        call(&["ai", "capture_list"], false)["error"]["code"],
        "PERMISSION_DENIED"
    );
    let args = r#"{"name":"checked","kind":"case","id":1}"#;
    let plan = call(
        &[
            "ai",
            "capture_plan",
            args,
            "--allow-capture",
            "--allow-values",
            "--capture-file",
            path,
        ],
        true,
    );
    let key = plan["planId"].as_str().unwrap();
    let apply = |doc: &str, success: bool| {
        call(
            &[
                "ai",
                "capture_apply",
                key,
                doc,
                "--allow-capture",
                "--allow-values",
                "--allow-write",
                "--capture-file",
                path,
            ],
            success,
        )
    };
    assert_eq!(
        apply(&args.replace("case", "api"), false)["error"]["code"],
        "PROJECT_CHANGED"
    );
    assert_eq!(Workspace::open(&root).unwrap().items.len(), 1);
    apply(args, true);
    let ws = Workspace::open(&root).unwrap();
    assert_eq!(ws.items.len(), 3);
    assert!(
        ws.items
            .iter()
            .any(|d| d.kind == "Case" && d.request.query[0].name == "page")
    );
    let config = call(
        &[
            "mcp",
            "config",
            "--allow-capture",
            "--capture-origin",
            "https://test.invalid",
        ],
        true,
    );
    assert!(config.to_string().contains("--capture-origin"));
    let export = call(&["capture", "browser-files", dir.to_str().unwrap()], true);
    let folder = std::path::Path::new(export["directory"].as_str().unwrap());
    assert!(folder.join("manifest.json").exists() && folder.join("panel.js").exists());
    fs::remove_dir_all(dir).unwrap();
}
