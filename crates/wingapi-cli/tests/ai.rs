use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
use wingapi_app::{
    api::{Context, Field, Item, Workspace, id},
    automation::Session,
};

fn cli() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_wingapi"));
    c.arg("--project")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/v1"));
    c
}

#[test]
fn cli_does_not_publish_values_or_accept_authority_as_input() {
    let run = |args: &[&str], code: i32| -> Value {
        let r = cli().args(args).output().unwrap();
        assert_eq!(r.status.code(), Some(code), "{:?}", r);
        assert!(!String::from_utf8_lossy(&r.stdout).contains("10001"));
        serde_json::from_slice(&r.stdout).unwrap()
    };
    let page = run(
        &[
            "ai",
            "api_search",
            r#"{"query":"editions","limit":1}"#,
        ],
        0,
    );
    assert_eq!(page["nextOffset"], 1);
    assert_eq!(
        run(
            &[
                "ai",
                "preview",
                "case_editions_ok",
                "--base-url",
                "http://localhost:1"
            ],
            0
        )["canSend"],
        false
    );
    assert_eq!(
        run(&["ai", "run", "case_editions_ok"], 3)["error"]["code"],
        "PERMISSION_DENIED"
    );
    for input in [
        r#"{"limit":0}"#,
        r#"{"project":".."}"#,
        r#"{"allowRun":true}"#,
        "[]",
    ] {
        assert_eq!(
            run(&["ai", "api_search", input], 2)["error"]["code"],
            "INVALID_ARGUMENT"
        );
    }
    assert_eq!(
        run(&["ai", "model_get", r#"{"id":"model_editions"}"#], 0)["schema"]["properties"]["code"]
            ["type"],
        "integer"
    );
    let draft = run(
        &[
            "ai",
            "change_plan",
            r#"{"id":"op_library_editions","name":"预期成功","status":200}"#,
        ],
        0,
    );
    assert_eq!(draft["written"], false);
    assert_eq!(draft["draft"]["operationRef"], "op_library_editions");
}

#[test]
fn stdio_handles_discovery_handshake_and_forged_calls() {
    let mut child = cli()
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "invalid").unwrap();
    let meta = json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}});
    for v in [
        json!({"id":0,"method":"server/discover","params":{"_meta":meta}}),
        json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{"name":"test","version":"1"},"capabilities":{}}}),
        json!({"method":"notifications/initialized"}),
        json!({"id":"tools","method":"tools/list"}),
        json!({"id":3,"method":"tools/call","params":{"name":"run_start","arguments":{"planId":"forged"}}}),
        json!({"id":4,"method":"tools/call","params":{"name":"api_get","arguments":{"id":"case_editions_ok"}}}),
        json!({"id":5,"method":"tools/call","params":{"name":"api_search","arguments":{"limit":5000}}}),
        json!({"id":6,"method":"ping"}),
        json!({"id":7,"method":"tools/list","params":{"_meta":meta}}),
        json!({"id":8,"method":"tools/call","params":{"_meta":meta,"name":"capabilities_get","arguments":{}}}),
    ] {
        let mut v = v;
        v["jsonrpc"] = json!("2.0");
        writeln!(stdin, "{v}").unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("10001"));
    let r: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(r.len(), 10);
    assert_eq!(r[0]["error"]["code"], -32700);
    assert_eq!(r[1]["result"]["supportedVersions"][0], "2026-07-28");
    assert_eq!(r[2]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(r[3]["id"], "tools");
    assert!(!r[3]["result"].to_string().contains("run_start"));
    assert_eq!(r[4]["error"]["code"], -32602);
    assert_eq!(
        r[5]["result"]["structuredContent"]["operationRef"],
        "op_library_editions"
    );
    assert_eq!(r[6]["result"]["isError"], true);
    assert_eq!(r[7]["result"], json!({}));
    for n in [1, 8, 9] {
        assert_eq!(r[n]["result"]["resultType"], "complete");
    }
    assert!(r[3]["result"].get("resultType").is_none());
    assert!(r[8]["result"]["tools"].is_array());
    assert_eq!(r[9]["result"]["isError"], false);
}

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn sample(origin: &str) -> (Project, Workspace) {
    let tmp = Project(std::env::temp_dir().join(id("wingapi_ai")));
    let mut ws = Workspace::create(&tmp.0, "AI").unwrap();
    let mut d = Item::new("查询", "GET", &format!("{origin}/shelves?q=hidden-value"));
    d.id = "op_demo".into();
    d.service = ws.manifest.services[0].id.clone();
    d.request
        .headers
        .push(Field::new("X-Custom", "hidden-value"));
    d.request_schema =
        json!({"type":"object","properties":{"data":{"type":"string","example":"hidden-value"}}});
    d.request.follow = true;
    d.assert.push(json!({"target":"status","equals":200}));
    ws.save(&d).unwrap();
    (tmp, ws)
}

#[test]
fn grant_checks_destination_versions_and_plan_id() {
    let origin = "http://127.0.0.1:1";
    let (tmp, ws) = sample(origin);
    let args = json!({"id":"op_demo"});
    let mut denied = Session::new(
        ws.clone(),
        Context::default(),
        Some(("op_demo", "http://localhost:1")),
    )
    .unwrap();
    let plan = denied.call("run_plan", &args).unwrap();
    assert_eq!(plan["reason"], "ORIGIN_DENIED");
    assert!(plan["planId"].is_null());
    let mut session =
        Session::new(ws.clone(), Context::default(), Some(("op_demo", origin))).unwrap();
    for tool in ["api_get", "api_search", "run_plan"] {
        let input = if tool == "api_search" {
            json!({})
        } else {
            args.clone()
        };
        assert!(
            !session
                .call(tool, &input)
                .unwrap()
                .to_string()
                .contains("hidden-value")
        );
    }
    let old = session.call("run_plan", &args).unwrap();
    let current = session.call("run_plan", &args).unwrap();
    assert!(
        session
            .call("run_start", &json!({"planId":old["planId"]}))
            .is_err()
    );
    let path = tmp.0.join("wingapi.yaml");
    fs::write(&path, format!("{}\n", fs::read_to_string(&path).unwrap())).unwrap();
    assert!(
        matches!(session.call("run_start",&json!({"planId":current["planId"]})),Err(e) if e.0=="PROJECT_CHANGED")
    );
}

#[test]
fn local_send_summary_and_cancel() {
    for cancel in [false, true] {
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", tcp.local_addr().unwrap());
        let (_tmp, ws) = sample(&origin);
        let mut s = Session::new(ws, Context::default(), Some(("op_demo", &origin))).unwrap();
        let plan = s.call("run_plan", &json!({"id":"op_demo"})).unwrap();
        let args = json!({"planId":plan["planId"]});
        let run = s.call("run_start", &args).unwrap();
        assert!(s.call("run_start", &args).is_err());
        let (mut stream, _) = tcp.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut buf = [0; 4096];
        assert!(stream.read(&mut buf).unwrap() > 0);
        let key = json!({"runId":run["runId"]});
        if cancel {
            let out = s.call("run_cancel", &key).unwrap();
            assert_eq!(out["state"], "cancelled");
            assert_eq!(out["remoteOutcome"], "unknown");
        } else {
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nX-Private: hidden-value\r\n\r\nhidden-value").unwrap();
            for _ in 0..100 {
                if s.call("run_get", &key).unwrap()["state"] != "running" {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let result = s.call("run_get", &key).unwrap();
            assert_eq!(result["assertions"]["passed"], 1);
            assert_eq!(result["httpStatus"], 200);
            assert!(!result.to_string().contains("hidden-value"));
        }
    }
}

#[test]
fn desktop_grant_revokes_open_clients_and_limits_test_to_one_send() {
    use wingapi_app::automation::desktop::{Grant, Mode};
    let state = Project(std::env::temp_dir().join(id("wingapi_state")));
    let dir = state.0.join("automation");
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", tcp.local_addr().unwrap());
    let (_tmp, mut ws) = sample(&origin);
    let mut m = ws.manifest.clone();
    m.environments.insert(
        "测试".into(),
        [("baseUrl".into(), format!("{origin}/v1"))].into(),
    );
    ws.update(m).unwrap();
    let edit = Grant::edit(&ws);
    assert!(Grant::replace(&ws.root, &ws, None, Some(&edit)).is_err());
    Grant::replace(&dir, &ws, None, Some(&edit)).unwrap();
    let mut editor = Session::desktop(ws.clone(), dir.clone(), &edit.key).unwrap();
    let caps = editor.call("capabilities_get", &json!({})).unwrap();
    assert_eq!(caps["write"], true);
    assert_eq!(caps["delete"], false);
    assert!(caps["execution"].is_null());
    let test = Grant::test(&ws, "测试", "op_demo").unwrap();
    Grant::replace(&dir, &ws, Some(&edit), Some(&test)).unwrap();
    assert_eq!(
        editor.call("capabilities_get", &json!({})).unwrap()["write"],
        false
    );
    assert!(editor.call("change_apply", &json!({})).is_err());
    let start = |key: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_wingapi"));
        c.env("WINGAPI_STATE_DIR", &state.0)
            .arg("--project")
            .arg(&ws.root)
            .args(["ai", "--desktop-grant", key]);
        c
    };
    let caps = |key: &str| {
        let output = start(key).arg("capabilities_get").output().unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(caps(&edit.key)["write"], false);
    assert!(
        !start(&test.key)
            .args(["tools", "--allow-write"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let before = caps(&test.key);
    assert_eq!(before["execution"]["remaining"], 1);
    assert_eq!(before["execution"]["origin"], origin);
    assert_eq!(before["write"], false);
    let mut other = Session::desktop(ws.clone(), dir.clone(), &test.key).unwrap();
    let preview = other.call("run_plan", &json!({"id":"op_demo"})).unwrap();
    assert!(preview["planId"].is_string());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = tcp.accept().unwrap();
        let mut buf = [0; 4096];
        assert!(stream.read(&mut buf).unwrap() > 0);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
            .unwrap();
    });
    let run = start(&test.key).args(["run", "op_demo"]).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&run.stdout).unwrap()["httpStatus"],
        200
    );
    server.join().unwrap();
    assert!(
        other
            .call("run_start", &json!({"planId":preview["planId"]}))
            .is_err()
    );
    assert!(caps(&test.key)["execution"].is_null());
    let mut stale = Grant::test(&ws, "测试", "op_demo").unwrap();
    if let Mode::Test { expires, .. } = &mut stale.mode {
        *expires = 0;
    }
    Grant::replace(&dir, &ws, None, Some(&stale)).unwrap();
    assert!(caps(&stale.key)["execution"].is_null());
}
