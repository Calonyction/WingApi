//! 所有写入、分支和执行测试都使用独立临时工作区。
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use wingapi_app::{
    api::*,
    automation::{Access, RunAccess, Session},
};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(id("wingapi_m3"));
        let mut ws = Workspace::create(&dir.join("project"), "M3").unwrap();
        let mut m = ws.manifest.clone();
        m.services[0].id = "main".into();
        ws.update(m).unwrap();
        Self(dir)
    }
    fn ws(&self) -> Workspace {
        Workspace::open(&self.0.join("project")).unwrap()
    }
    fn cmd(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_wingapi"));
        cmd.arg("--project")
            .arg(self.0.join("project"))
            .env("WINGAPI_STATE_DIR", self.0.join("state"));
        cmd
    }
    fn ai(&self, args: &[&str], data: Value, status: i32) -> Value {
        let mut child = self
            .cmd()
            .arg("ai")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if !data.is_null() {
            writeln!(child.stdin.take().unwrap(), "{data}").unwrap();
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(status), "{args:?} {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn editor(&self) -> Session {
        Session::configured(
            self.ws(),
            Context::default(),
            Access {
                state: Some(self.0.join("edit")),
                write: true,
                delete: true,
                ..Default::default()
            },
        )
        .unwrap()
    }
}
fn save(s: &mut Session, edits: Value) -> Value {
    let doc = s.call("change_preview", &json!({"changes":edits})).unwrap();
    s.call("change_apply", &json!({"planId":doc["planId"]}))
        .unwrap()
}
fn item(name: &str) -> Value {
    json!({"action":"create","resource":"api","id":name,"patch":{"name":name,"request":{"path":"/demo","method":"GET"}}})
}

#[test]
fn cli_plans_bind_all_inputs_and_support_one_step_undo() {
    let t = Temp::new();
    let before = read_text(&t.0.join("project/wingapi.yaml")).unwrap();
    let data = json!({"changes":[
        {"action":"create","resource":"environment","id":"开发","patch":{"variables":{"baseUrl":"https://example.org","library":"internal-001"}}},
        {"action":"create","resource":"folder","collectionId":"main","id":"图书","patch":{"auth":{"kind":"bearer","value":"{{token}}"}}},
        {"action":"create","resource":"api","id":"shelves","patch":{"name":"书单","folder":"图书/查询","request":{"method":"POST","path":"/shelves","body":"{{library}}","mode":"text"},"hooks":{"after":[{"kind":"assert","target":"status","op":"eq","value":"200"}]}}},
        {"action":"create","resource":"case","id":"case1","patch":{"name":"正常","operationRef":"shelves","assert":[{"target":"status","equals":200}]}},
        {"action":"create","resource":"model","id":"shelf","patch":{"type":"object","properties":{"code":{"type":"integer"}}}}]});
    let plan = t.ai(&["plan", "-"], data.clone(), 0);
    assert_eq!(plan["files"], 4);
    let key = plan["planId"].as_str().unwrap();
    assert!(t.ws().items.is_empty());
    t.ai(&["apply", key, "-"], data.clone(), 3);
    t.ai(
        &["apply", key, "-", "--allow-write"],
        json!({"changes":[item("x")]}),
        6,
    );
    let out = t.ai(&["apply", key, "-", "--allow-write"], data.clone(), 0);
    assert_eq!(out["refreshed"], true);
    t.ai(&["apply", key, "-", "--allow-write"], data, 6);
    assert_eq!(t.ws().models().unwrap()["shelf"]["type"], "object");
    let args = json!({"resource":"environment","id":"开发"});
    assert!(
        !t.ai(&["resource_get", "-"], args.clone(), 0)
            .to_string()
            .contains("internal-001")
    );
    assert_eq!(
        t.ai(&["resource_get", "-", "--allow-values"], args, 0)["variables"]["library"],
        "internal-001"
    );
    let result = t.ai(
        &["api_search", "-"],
        json!({"query":"书单","method":"POST","folder":"图书","fields":["id"]}),
        0,
    );
    assert_eq!(result["items"], json!([{"id":"shelves"}]));
    t.ai(
        &["undo", out["undoId"].as_str().unwrap(), "--allow-write"],
        Value::Null,
        0,
    );
    assert_eq!(before, read_text(&t.0.join("project/wingapi.yaml")).unwrap());
    assert!(t.ws().items.is_empty() && t.ws().models().unwrap().is_empty());
    let history = t.ai(&["activity_list"], Value::Null, 0);
    assert_eq!(history["items"].as_array().unwrap().len(), 2);
    assert!(!history.to_string().contains("internal-001"));
}
#[test]
fn move_copy_trash_and_protect_bound_cases() {
    let t = Temp::new();
    let mut s = t.editor();
    save(
        &mut s,
        json!([
        {"action":"create","resource":"collection","id":"lib","patch":{"name":"书库"}},
        {"action":"create","resource":"api","id":"a","patch":{"name":"书单","service":"lib","folder":"甲/查询","request":{"path":"/a","headers":[{"name":"X-Lang","value":"zh"}]}}},
        {"action":"create","resource":"case","id":"b","patch":{"name":"场景","operationRef":"a"}},
        {"action":"update","resource":"folder","id":"甲","collectionId":"lib","patch":{"name":"乙","variables":{"region":"cn"}}},
        {"action":"copy","resource":"api","id":"a","newId":"c","patch":{"name":"副本","request":{"path":"/c"}}}]),
    );
    let ws = t.ws();
    assert_eq!(ws.read_item("c").unwrap().request.headers[0].value, "zh");
    assert_eq!(ws.read_item("b").unwrap().folder, "乙/查询");
    assert_eq!(ws.resolve_saved("b").unwrap().request.path, "/a");
    assert!(
        s.call(
            "change_preview",
            &json!({"changes":[{"action":"delete","resource":"api","id":"a"}]})
        )
        .is_err()
    );
    save(
        &mut s,
        json!([{"action":"delete","resource":"case","id":"b"},{"action":"delete","resource":"api","id":"a"}]),
    );
    assert_eq!(
        s.call("api_search", &json!({"deleted":true})).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    save(
        &mut s,
        json!([{"action":"restore","resource":"api","id":"a"},{"action":"restore","resource":"case","id":"b"}]),
    );
    assert_eq!(
        s.call("api_get", &json!({"id":"a","fields":["caseIds"]}))
            .unwrap(),
        json!({"caseIds":["b"]})
    );
}
#[test]
fn invalid_changes_and_concurrent_edits_do_not_overwrite() {
    let t = Temp::new();
    let mut s = t.editor();
    for bad in [
        item("../out"),
        json!({"action":"create","resource":"api","id":"test","patch":{"name":"test","request":{"methodd":"GET"}}}),
        json!({"action":"create","resource":"environment","id":"生产","patch":{"variables":{"token":"never-write"}}}),
        json!({"action":"create","resource":"model","id":"../../model","patch":{}}),
        json!({"action":"create","resource":"case","id":"dangling","patch":{"operationRef":"missing"}}),
    ] {
        assert!(
            s.call("change_preview", &json!({"changes":[item("good"),bad]}))
                .is_err()
        );
        assert!(t.ws().items.is_empty());
    }
    let plan = s
        .call("change_preview", &json!({"changes":[item("a")]}))
        .unwrap();
    let mut other = t.editor();
    let done = save(&mut other, json!([item("b")]));
    assert_eq!(
        s.call("change_apply", &json!({"planId":plan["planId"]}))
            .unwrap_err()
            .0,
        "PROJECT_CHANGED"
    );
    let mut ws = t.ws();
    let mut d = ws.read_item("b").unwrap();
    d.name = "手动编辑".into();
    ws.save(&d).unwrap();
    other.refresh().unwrap();
    assert!(
        other
            .call("change_undo", &json!({"undoId":done["undoId"]}))
            .is_err()
    );
    assert_eq!(t.ws().items[0].name, "手动编辑");
}
#[test]
fn mcp_respects_access_and_refreshes_after_disk_changes() {
    let t = Temp::new();
    let mut child = t
        .cmd()
        .args(["mcp", "--stdio", "--allow-write"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut send = |name: &str, args: Value| {
        let (method, params) = if name == "initialize" {
            (name, json!({"protocolVersion":"2025-11-25"}))
        } else {
            ("tools/call", json!({"name":name,"arguments":args}))
        };
        writeln!(
            input,
            "{}",
            json!({"id":2,"jsonrpc":"2.0","method":method,"params":params})
        )
        .unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        v["result"]["structuredContent"].clone()
    };
    send("initialize", json!({}));
    let plan = send("change_preview", json!({"changes":[item("alpha")]}));
    assert_eq!(
        send("change_apply", json!({"planId":plan["planId"]}))["written"],
        true
    );
    assert_eq!(send("api_search", json!({}))["items"][0]["id"], "alpha");
    let mut ws = t.ws();
    let mut item = ws.read_item("alpha").unwrap();
    item.name = "外部改动".into();
    ws.save(&item).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if send("api_search", json!({"query":"外部改动"}))["items"][0]["id"] == "alpha" {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(
        send("change_preview", json!({"changes":[],"allowRun":true}))["error"]["code"],
        "INVALID_ARGUMENT"
    );
    drop(input);
    assert!(child.wait().unwrap().success());
}
fn listen(count: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", tcp.local_addr().unwrap());
    tcp.set_nonblocking(true).unwrap();
    let handle = std::thread::spawn(move || {
        let mut requests = vec![];
        let start = Instant::now();
        while requests.len() < count && start.elapsed() < Duration::from_secs(10) {
            let Ok((mut conn, _)) = tcp.accept() else {
                std::thread::sleep(Duration::from_millis(3));
                continue;
            };
            conn.set_nonblocking(false).unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            // 文件可能分块发送，必须读完正文再返回响应，否则关闭连接会导致发送端收到重置。
            let mut reader = BufReader::new(&conn);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut head).unwrap() > 0 && head.len() < 16384);
            }
            let mut head = head.to_ascii_lowercase();
            if head.contains("transfer-encoding: chunked") {
                loop {
                    let mut size = String::new();
                    reader.read_line(&mut size).unwrap();
                    let n = usize::from_str_radix(size.trim(), 16).unwrap();
                    assert!(n < 16384);
                    let mut chunk = vec![0; n + 2];
                    reader.read_exact(&mut chunk).unwrap();
                    head.push_str(std::str::from_utf8(&chunk[..n]).unwrap());
                    if n == 0 {
                        break;
                    }
                }
            } else if let Some(size) = head.lines().find_map(|l| l.strip_prefix("content-length:"))
            {
                let n = size.trim().parse::<usize>().unwrap();
                assert!(n < 16384);
                let mut body = vec![0; n];
                reader.read_exact(&mut body).unwrap();
                head.push_str(std::str::from_utf8(&body).unwrap());
            }
            requests.push(head);
            let body = r#"{"code":0,"data":{"token":"test-only-hidden","shelfId":"mock-120","custom":"private-text"}}"#;
            write!(conn,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Trace: trace-88\r\nX-Extra: private-text\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        }
        requests
    });
    (origin, handle)
}
#[test]
fn sequential_results_are_scoped_and_overrides_are_ephemeral() {
    let t = Temp::new();
    let (origin, server) = listen(2);
    save(
        &mut t.editor(),
        json!([
            {"resource":"api","action":"create","id":"login","patch":{"name":"登录","request":{"method":"POST","path":"/login"},
            "hooks":{"after":[{"kind":"assert","target":"$.code","op":"eq","value":"0"},{"kind":"extract","name":"token","scope":"env","target":"$.data.token"}]}}},
            {"resource":"api","action":"create","id":"status","patch":{"name":"书单状态","request":{"path":"/shelves/{id}","auth":{"kind":"bearer","value":"{{token}}"}}}}
        ]),
    );
    let calls = json!({"requests":[{"id":"login"},{"id":"status","input":{"params":{"id":"23"},"query":{"type":"local"},"headers":{"X-Test":"local-only"}}}]});
    let out = t.ai(
        &[
            "batch",
            "-",
            "--base-url",
            &origin,
            "--allow-origin",
            &origin,
            "--allow-collection",
            "main",
            "--max-runs",
            "2",
            "--allow-input",
            "--allow-result",
            "$.data.shelfId",
            "--allow-result",
            "header.X-Trace",
        ],
        calls,
        0,
    );
    assert_eq!(out["finished"], 2);
    assert_eq!(out["assertions"]["passed"], 1);
    assert_eq!(
        out["items"][1]["result"],
        json!({"$.data.shelfId":"mock-120","header.X-Trace":"trace-88"})
    );
    assert!(
        !out.to_string().contains("test-only-hidden") && !out.to_string().contains("private-text")
    );
    let wire = server.join().unwrap();
    assert_eq!(wire.len(), 2);
    assert!(
        wire[1].contains("get /shelves/23?type=local")
            && wire[1].contains("authorization: bearer test-only-hidden")
            && wire[1].contains("x-test: local-only")
    );
    assert!(
        t.ws()
            .read_item("status")
            .unwrap()
            .request
            .headers
            .is_empty()
    );
    assert!(
        !t.ai(&["activity_list"], Value::Null, 0)
            .to_string()
            .contains("test-only-hidden")
    );
}
#[test]
fn per_request_grants_bounded_parallelism_and_replay() {
    let t = Temp::new();
    let (origin, server) = listen(5);
    save(&mut t.editor(), json!([item("a"), item("b")]));
    let mut access = RunAccess::single("a", &origin);
    access.quota = 5;
    let mut ctx = Context::default();
    ctx.runtime.insert("baseUrl".into(), origin.clone());
    let mut session = Session::configured(
        t.ws(),
        ctx,
        Access {
            run: Some(access),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        session.call("run_plan", &json!({"id":"b"})).unwrap()["canSend"],
        false
    );
    assert!(
        session
            .call(
                "run_plan",
                &json!({"id":"a","input":{"headers":{"X-New":"hi"}}})
            )
            .is_err()
    );
    assert!(
        session
            .call(
                "run_batch_plan",
                &json!({"requests":[{"id":"a"},{"id":"b"}]})
            )
            .is_err()
    );
    let plan = session
        .call(
            "run_batch_plan",
            &json!({"requests":[{"id":"a"},{"id":"a"},{"id":"a"},{"id":"a"}],"parallel":2}),
        )
        .unwrap();
    let start = json!({"planId":plan["planId"]});
    let active = session.call("run_start", &start).unwrap();
    assert!(session.call("run_start", &start).is_err());
    let deadline = Instant::now() + Duration::from_secs(10);
    let result = loop {
        let value = session
            .call(
                "run_get",
                &json!({"runId":active["runId"],"offset":1,"limit":1}),
            )
            .unwrap();
        if value["state"] != "running" {
            break value;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(result["finished"], 4);
    assert_eq!(result["nextOffset"], 2);
    assert_eq!(result["items"][0]["index"], 1);
    let single = session.run("a").unwrap();
    let diff = session
        .call(
            "run_diff",
            &json!({"before":active["runId"],"after":single["runId"]}),
        )
        .unwrap();
    assert_eq!(diff["items"][0]["outcomeChanged"], false);
    assert_eq!(diff["items"][1]["outcomeChanged"], true);
    assert_eq!(server.join().unwrap().len(), 5);
    assert_eq!(
        session.call("run_plan", &json!({"id":"a"})).unwrap()["canSend"],
        false
    );
    assert_eq!(
        session.call("run_list", &json!({})).unwrap()["items"][1]["total"],
        4
    );
}
#[test]
fn granted_scripts_and_upload_use_only_explicit_capabilities() {
    let t = Temp::new();
    let (origin, server) = listen(2);
    let mut ws = t.ws();
    let mut d = Item::new("脚本", "GET", "/test");
    d.service = "main".into();
    d.id = "check".into();
    d.hooks.before.push(Step {
        kind: "script".into(),
        value: r#"pm.request.headers.upsert({key:"X-Check",value:"yes"})"#.into(),
        ..Default::default()
    });
    ws.save(&d).unwrap();
    let mut d = Item::new("文件", "POST", "/upload");
    d.id = "upload".into();
    d.service = "main".into();
    d.request.mode = "file".into();
    ws.save(&d).unwrap();
    t.ai(
        &[
            "run",
            "check",
            "--allow-origin",
            &origin,
            "--base-url",
            &origin,
        ],
        Value::Null,
        2,
    );
    t.ai(
        &[
            "run",
            "check",
            "--allow-origin",
            &origin,
            "--base-url",
            &origin,
            "--allow-scripts",
        ],
        Value::Null,
        0,
    );
    t.ai(
        &[
            "run",
            "upload",
            "--allow-origin",
            &origin,
            "--base-url",
            &origin,
        ],
        Value::Null,
        3,
    );
    let f = t.0.join("sample.txt");
    fs::write(&f, "hello").unwrap();
    t.ai(
        &[
            "run",
            "upload",
            "--allow-origin",
            &origin,
            "--base-url",
            &origin,
            "--upload-file",
            &format!("@body={}", f.display()),
        ],
        Value::Null,
        0,
    );
    let wire = server.join().unwrap();
    assert!(
        wire[0].contains("x-check: yes")
            && wire[1].contains("post /upload")
            && wire[1].ends_with("hello")
    );
}
#[test]
fn undo_preserves_new_references_and_readers_see_complete_snapshots() {
    let t = Temp::new();
    let mut editor = t.editor();
    let data = json!({"changes":[item("shelf")]});
    let plan = editor.call("change_preview", &data).unwrap();
    assert_eq!(plan["items"][0]["collectionId"], "main");
    assert!(
        plan["items"][0]["fields"]
            .as_array()
            .unwrap()
            .contains(&json!("request.path"))
    );
    #[cfg(unix)]
    let reader = {
        let lock = fs::File::open(t.0.join("project")).unwrap();
        lock.try_lock_shared().unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            drop(lock);
        })
    };
    let applied = editor
        .call("change_apply", &json!({"planId":plan["planId"]}))
        .unwrap();
    let mut ws = t.ws();
    #[cfg(unix)]
    reader.join().unwrap();
    let child = ws.read_item("shelf").unwrap().as_case(false);
    ws.save(&child).unwrap();
    editor.refresh().unwrap();
    assert_eq!(
        editor
            .call("change_undo", &json!({"undoId":applied["undoId"]}))
            .unwrap_err()
            .0,
        "PROJECT_CHANGED"
    );
    assert_eq!(
        t.ws().resolve_saved(&child.id).unwrap().request.path,
        "/demo"
    );
    #[cfg(unix)]
    {
        let lock = fs::File::open(&ws.root).unwrap();
        lock.try_lock().unwrap();
        assert!(Workspace::open(&ws.root).is_err());
        drop(lock);
        assert_eq!(t.ws().items.len(), 2);
    }
}
#[test]
fn import_plan_reuses_cli_ids_for_all_formats_and_gates_deletion() {
    let t = Temp::new();
    for text in [
        include_str!("../../../fixtures/postman.json"),
        include_str!("../../../fixtures/openapi.json"),
        include_str!("../../../fixtures/apifox.json"),
    ] {
        let args = json!({"text":text});
        let plan = t.ai(&["import_plan", "-"], args.clone(), 0);
        let mut apply = args;
        apply["planId"] = plan["planId"].clone();
        let done = t.ai(&["import_apply", "-", "--allow-write"], apply, 0);
        assert!(t.ws().items.iter().all(|d| {
            plan["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["id"] == d.id)
        }));
        t.ai(
            &["undo", done["undoId"].as_str().unwrap(), "--allow-write"],
            Value::Null,
            0,
        );
        assert!(t.ws().items.is_empty());
    }
    let mut s = t.editor();
    let plan=s.call("import_plan",&json!({"text":"curl -H 'Authorization: Bearer example123' https://example.org/demo", "collectionId":"main"})).unwrap();
    assert!(!plan.to_string().contains("example123"));
    let key = plan["items"][0]["id"].clone();
    s.call("import_apply", &json!({"planId":plan["planId"]}))
        .unwrap();
    assert_eq!(s.call("project_lint", &json!({})).unwrap()["valid"], true);
    let data = json!({"changes":[{"resource":"api","action":"delete","id":key}]});
    let preview = t.ai(&["plan", "-"], data.clone(), 0);
    assert_eq!(preview["requiresDelete"], true);
    let id = preview["planId"].as_str().unwrap();
    t.ai(&["apply", id, "-", "--allow-write"], data.clone(), 3);
    assert!(!t.ws().items[0].deleted);
    t.ai(
        &["apply", id, "-", "--allow-write", "--allow-delete"],
        data,
        0,
    );
    assert!(t.ws().items[0].deleted);
}
#[test]
fn git_tools_read_only_the_project_and_omit_raw_changes() {
    let t = Temp::new();
    let mut s = t.editor();
    save(&mut s, json!([item("lib")]));
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(t.0.join("project"))
            .args([
                "-c",
                "user.email=local@example.invalid",
                "-c",
                "user.name=WingApi",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "wingapi.yaml", "services"]);
    git(&["commit", "-qm", "建立本地样例"]);
    s.refresh().unwrap();
    save(
        &mut s,
        json!([{"resource":"api","action":"update","id":"lib","patch":{"request":{"path":"/private-test-path"}}}]),
    );
    let status = s.call("git_status", &json!({})).unwrap();
    assert!(
        status["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["group"] == "changes")
    );
    let history = s.call("git_history", &json!({"id":"lib"})).unwrap();
    assert_eq!(history["items"][0]["title"], "建立本地样例");
    let diff = s.call("git_diff", &json!({"id":"lib"})).unwrap();
    assert!(!diff["items"].as_array().unwrap().is_empty());
    assert!(!diff.to_string().contains("private-test-path"));
    assert!(s.call("git_diff", &json!({"id":"../elsewhere"})).is_err());
    assert!(s.call("git_push", &json!({})).is_err());
}
#[test]
fn imported_script_conversion_is_scoped_checked_and_reversible() {
    let t = Temp::new();
    let mut s = t.editor();
    let old = "const css='color: #fff';\npm.visualizer.getData(css);";
    let doc = json!({
        "info":{"name":"演示","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
        "event":[{"listen":"prerequest","script":{"exec":["pm.variables.set('k','v')"]}},
            {"listen":"test","script":{"exec":[old]}}],
        "variable":[{"key":"aes_key_mode","value":"utf8"},{"key":"aes_key","value":"private-example"}],
        "item":[{"name":"状态","request":{"method":"GET","url":"https://example.org/status"}}]
    });
    let plan = s
        .call(
            "import_plan",
            &json!({"text":doc.to_string(),"includeSteps":true}),
        )
        .unwrap();
    assert_eq!(plan["import"]["compatibility"]["unsupported"], 1);
    s.call("import_apply", &json!({"planId":plan["planId"]}))
        .unwrap();
    let first = s.call("script_scan", &json!({"limit":1})).unwrap();
    assert_eq!(first["nextOffset"], 1);
    let next = s.call("script_scan", &json!({"offset":1})).unwrap();
    assert_eq!(next["items"][0]["status"], "unsupported");
    let scanned = t.ai(&["script_scan", "-"], json!({"issuesOnly":true}), 0);
    assert_eq!(scanned["items"].as_array().unwrap().len(), 1);
    assert!(!scanned.to_string().contains("color:"));
    let d = &scanned["items"][0];
    let get = json!({"id":d["id"],"stepId":d["stepId"],"includeSource":true});
    t.ai(&["script_scan", "-"], get.clone(), 3);
    let read = || {
        t.ai(&["script_scan", "-", "--allow-values"], get.clone(), 0)["items"][0]["source"].clone()
    };
    assert_eq!(read(), old);
    let change = |source: &str| {
        json!({"changes":[{"action":"update","resource":d["resource"],"id":d["id"],
        "script":{"stepId":d["stepId"],"phase":d["phase"],"hash":d["hash"],"source":source}}]})
    };
    for invalid in ["pm.require('fs')", "let ="] {
        assert_eq!(
            s.call("change_preview", &change(invalid)).unwrap_err().0,
            "UNSUPPORTED_SCRIPT"
        );
    }
    let replacement = "pm.test('OK',()=>pm.expect(pm.response.code).to.be.within(200,299));";
    let edit = change(replacement);
    let plan = s.call("change_preview", &edit).unwrap();
    assert_eq!(read(), old);
    let result = s
        .call("change_apply", &json!({"planId":plan["planId"]}))
        .unwrap();
    let after = s.call("script_scan", &json!({"issuesOnly":true})).unwrap();
    assert_eq!(after["items"], json!([]));
    assert_eq!(read(), replacement);
    let ws = t.ws();
    let c = ws.manifest.collection(d["id"].as_str().unwrap()).unwrap();
    assert_eq!(c.variables["aes_key_mode"], "utf8");
    assert!(!c.variables["aes_key"].contains("private-example"));
    assert_eq!(c.hooks.before[0].value, "pm.variables.set('k','v')");
    assert!(!c.hooks.after[0].enabled);
    assert!(s.call("change_preview", &edit).is_err());
    s.call("change_undo", &json!({"undoId":result["undoId"]}))
        .unwrap();
    assert_eq!(read(), old);
}

fn local_batch(t: &Temp, parallel: usize, n: usize) -> (TcpListener, Session, Value) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    save(&mut t.editor(), json!([item("a")]));
    let mut access = RunAccess::single("a", &origin);
    access.quota = n;
    access.inputs = true;
    let mut ctx = Context::default();
    ctx.runtime.insert("baseUrl".into(), origin);
    let mut session = Session::configured(
        t.ws(),
        ctx,
        Access {
            run: Some(access),
            ..Default::default()
        },
    )
    .unwrap();
    let requests: Vec<_> = (0..n)
        .map(|i| json!({"id":"a","input":{"query":{"seq":i.to_string()}}}))
        .collect();
    let plan = session
        .call(
            "run_batch_plan",
            &json!({"requests":requests,"parallel":parallel}),
        )
        .unwrap();
    let active = session
        .call("run_start", &json!({"planId":plan["planId"]}))
        .unwrap();
    (listener, session, json!({"runId":active["runId"]}))
}

fn accept_get(listener: &TcpListener) -> std::net::TcpStream {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok((stream, _)) = listener.accept() {
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            return stream;
        }
        assert!(Instant::now() < deadline, "等待下一条请求超时");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn read_get(stream: &std::net::TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut head).unwrap() > 0 && head.len() < 16384);
    }
    head.lines().next().unwrap().to_string()
}

fn batch_progress(session: &mut Session, key: &Value, count: u64) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = session.call("run_get", key).unwrap();
        if status["state"] != "running" || status["finished"].as_u64().unwrap() >= count {
            return status;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn serial_keep_alive_and_server_close() {
    let t = Temp::new();
    let (listener, mut session, key) = local_batch(&t, 1, 3);
    let mut stream = accept_get(&listener);
    assert!(read_get(&stream).contains("seq=0"));
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
    assert!(read_get(&stream).contains("seq=1"));
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    drop(stream);
    let mut next = accept_get(&listener);
    assert!(read_get(&next).contains("seq=2"));
    write!(
        next,
        "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    assert_eq!(batch_progress(&mut session, &key, 4)["state"], "completed");
}

#[test]
fn parallel_refill_preserves_order_and_stops_dispatch_on_failure() {
    let t = Temp::new();
    let (listener, mut session, key) = local_batch(&t, 2, 4);
    let first = accept_get(&listener);
    let second = accept_get(&listener);
    let (mut slow, mut fast) = if read_get(&first).contains("seq=0") {
        assert!(read_get(&second).contains("seq=1"));
        (first, second)
    } else {
        assert!(read_get(&second).contains("seq=0"));
        (second, first)
    };
    write!(
        fast,
        "HTTP/1.1 202 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    // 第一条未返回时必须有第三条请求，不能依靠固定延时猜测调度顺序。
    let mut third = accept_get(&listener);
    assert!(read_get(&third).contains("seq=2"));
    write!(
        third,
        "HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    assert_eq!(batch_progress(&mut session, &key, 2)["finished"], 2);
    write!(
        slow,
        "HTTP/1.1 201 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let result = batch_progress(&mut session, &key, 5);
    assert_eq!(result["failed"], 1);
    assert_eq!(result["skipped"], 1);
    for (i, status) in [201, 202, 503].iter().enumerate() {
        assert_eq!(result["items"][i]["index"], i);
        assert_eq!(result["items"][i]["httpStatus"], *status);
    }
    assert!(listener.accept().is_err());
}

#[test]
fn cancel_all_active_requests_without_dispatching_more() {
    let t = Temp::new();
    let (listener, mut session, key) = local_batch(&t, 2, 4);
    let streams = [accept_get(&listener), accept_get(&listener)];
    for stream in &streams {
        read_get(stream);
    }
    assert_eq!(
        session.call("run_cancel", &key).unwrap()["state"],
        "cancelled"
    );
    assert!(listener.accept().is_err());
}
#[test]
fn background_check_sees_edits_and_invalidates_old_search_results() {
    let t = Temp::new();
    save(&mut t.editor(), json!([item("alpha")]));
    let mut session = t.editor();
    let args = json!({"query":"更新后的名称"});
    assert_eq!(
        session.call("api_search", &args).unwrap()["items"],
        json!([])
    );
    assert!(!session.check_in_background().unwrap().join().unwrap());
    let mut ws = t.ws();
    let mut d = ws.read_item("alpha").unwrap();
    d.name = "更新后的名称".into();
    ws.save(&d).unwrap();
    assert!(session.check_in_background().unwrap().join().unwrap());
    session.poll_changes();
    assert_eq!(
        session.call("api_search", &args).unwrap()["items"][0]["id"],
        "alpha"
    );
}

#[test]
fn batch_cookies_and_expected_errors() {
    let t = Temp::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let mut ws = t.ws();
    let mut manifest = ws.manifest.clone();
    manifest
        .variables
        .insert("testValue".into(), "manual".into());
    ws.update(manifest).unwrap();
    for (i, path) in ["login", "missing", "manual"].iter().enumerate() {
        let mut item = Item::new(path, "GET", &format!("{origin}/{path}"));
        item.id = path.to_string();
        item.service = "main".into();
        item.postman_order = Some(i as u32);
        if i == 1 {
            item.assert.push(json!({"target":"status","equals":404}));
        } else if i == 2 {
            item.request
                .cookies
                .push(Field::new("sid", "{{testValue}}"));
            item.hooks.after.push(Step {
                kind: "assert".into(),
                target: "status".into(),
                op: "eq".into(),
                value: "401".into(),
                ..Default::default()
            });
        }
        ws.save(&item).unwrap();
    }
    let server = std::thread::spawn(move || {
        for enabled in [false, true, true, true] {
            for (path, status) in [("login", 200), ("missing", 404), ("manual", 401)] {
                let mut stream = accept_get(&listener);
                let mut reader = BufReader::new(&stream);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    assert!(reader.read_line(&mut head).unwrap() > 0);
                }
                let head = head.to_ascii_lowercase();
                assert!(head.starts_with(&format!("get /{path} ")));
                assert_eq!(head.contains("sid=sample42"), enabled && path == "missing");
                assert_eq!(head.contains("sid=manual"), path == "manual");
                write!(stream, "HTTP/1.1 {status} Test\r\nSet-Cookie: sid=sample42; Path=/\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
            }
        }
    });
    let mut args = vec![
        "batch",
        "-",
        "--allow-origin",
        &origin,
        "--allow-collection",
        "main",
        "--max-runs",
        "3",
    ];
    let calls = json!({"requests":[{"id":"login"},{"id":"missing"},{"id":"manual"}]});
    for enabled in [false, true] {
        if enabled {
            args.push("--cookies");
        }
        let out = t.ai(&args, calls.clone(), 0);
        assert_eq!(out["finished"], 3);
        assert_eq!(out["failed"], 0);
        assert!(!out.to_string().contains("sample42"));
    }
    let data = t.0.join("rows.json");
    fs::write(&data, "[{},{}]").unwrap();
    let out = t
        .cmd()
        .args([
            "postman-run",
            "main",
            "--allow-origin",
            &origin,
            "--cookies",
            "--data",
        ])
        .arg(data)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["summary"]["sent"],
        6
    );
    server.join().unwrap();
}

#[test]
fn single_http_errors_and_selected_results_match_batch_policy() {
    let t = Temp::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let mut ws = t.ws();
    for (key, expected) in [
        ("plain", None),
        ("negative", Some(500)),
        ("wrong", Some(200)),
    ] {
        let mut item = Item::new(key, "GET", &origin);
        item.id = key.into();
        item.service = "main".into();
        if let Some(status) = expected {
            item.assert.push(json!({"target":"status","equals":status}));
        }
        ws.save(&item).unwrap();
    }
    let server = std::thread::spawn(move || {
        let body = json!({"data":[{"id":1,"token":"private-test","name":"first"},{"id":2}],
            "next":null,"large":"x".repeat(4097)})
        .to_string();
        for _ in 0..7 {
            let mut stream = accept_get(&listener);
            read_get(&stream);
            write!(stream, "HTTP/1.1 500 Error\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    for (key, code) in [("plain", 2), ("negative", 0)] {
        let out = t.cmd().args(["send", key]).output().unwrap();
        assert_eq!(out.status.code(), Some(code));
        let data: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(data["failures"].as_array().unwrap().is_empty(), code == 0);
    }
    let args = ["run", "plain", "--allow-origin", &origin];
    let mut select = args.to_vec();
    for path in [
        "$.data",
        "$.data[*].id",
        "$.data[*].name",
        "$.data[0]",
        "$.missing",
        "$.large",
        "$.next",
    ] {
        select.extend(["--allow-result", path]);
    }
    let out = t.ai(&select, Value::Null, 4);
    assert_eq!(out["state"], "failed");
    assert_eq!(out["code"], "UNEXPECTED_HTTP_STATUS");
    assert_eq!(out["httpStatus"], 500);
    assert_eq!(
        out["result"],
        json!({"$.data[*].id":[1,2],"$.next":null,"truncated":true})
    );
    assert_eq!(
        out["resultInfo"],
        json!({
            "$.data":{"status":"array","length":2},
            "$.data[*].name":{"status":"missing","index":1},
            "$.data[0]":{"status":"object"},
            "$.missing":{"status":"missing"},
            "$.large":{"status":"limit"}
        })
    );
    assert!(!out.to_string().contains("private-test"));
    select.extend(["--allow-result", "$.data[*].token"]);
    t.ai(&select, Value::Null, 2);
    for (key, code) in [("negative", 0), ("wrong", 5)] {
        let out = t.ai(&["run", key, "--allow-origin", &origin], Value::Null, code);
        assert_eq!(out["expectedStatus"] == true, code == 0);
        assert!(out.get("result").is_none() && out.get("resultInfo").is_none());
    }
    for (key, code, failures) in [("plain", 4, 1), ("negative", 0, 0)] {
        let out = t
            .cmd()
            .args([
                "ai",
                "run",
                key,
                "--allow-origin",
                &origin,
                "--format",
                "junit",
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        assert!(
            String::from_utf8(out.stdout)
                .unwrap()
                .contains(&format!(r#"failures="{failures}""#))
        );
    }
    server.join().unwrap();
}

#[test]
fn batch_rejects_unexpected_status_and_failed_checks() {
    let t = Temp::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let mut ws = t.ws();
    let mut requests = vec![];
    for key in ["plain", "wrong", "other", "broad", "script"] {
        let mut item = Item::new(key, "GET", &origin);
        item.id = key.into();
        item.service = "main".into();
        match key {
            "wrong" => item.assert.push(json!({"target":"status","equals":404})),
            "other" => {
                item.assert = vec![
                    json!({"target":"status","equals":401}),
                    json!({"target":"$.ok","equals":true}),
                ]
            }
            "broad" => item.assert.push(json!({"target":"status","exists":true})),
            "script" => item.hooks.after.push(Step {
                kind: "script".into(),
                value: "pm.test('expected', () => pm.response.to.have.status(401))".into(),
                ..Default::default()
            }),
            _ => {}
        }
        ws.save(&item).unwrap();
        requests.push(json!({"id":key}));
    }
    let server = std::thread::spawn(move || {
        for _ in 0..5 {
            let mut stream = accept_get(&listener);
            read_get(&stream);
            stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nConnection: close\r\nContent-Length: 2\r\n\r\n{}").unwrap();
        }
    });
    let mut args = vec![
        "batch",
        "-",
        "--allow-origin",
        &origin,
        "--allow-collection",
        "main",
        "--max-runs",
        "5",
        "--allow-scripts",
    ];
    let out = t.ai(
        &args,
        json!({"requests":requests, "stopOnFailure":false}),
        4,
    );
    assert_eq!(out["failed"], 4, "{out}");
    assert_eq!(out["assertions"]["failed"], 2);
    assert_eq!(out["items"][4]["expectedStatus"], true);
    server.join().unwrap();
    args.push("--cookies");
    let plan = t.ai(&args, json!({"requests":requests, "parallel":2}), 2);
    assert_eq!(plan["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn response_timing_missing_variables_events_and_scoped_diff() {
    let t = Temp::new();
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    tcp.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", tcp.local_addr().unwrap());
    let mut ws = t.ws();
    for (key, path) in [
        ("x", "/json"),
        ("events", "/sse"),
        ("missing", "/{{a}}/{{b}}/{{a}}"),
    ] {
        let mut entry = Item::new(key, "GET", &format!("{origin}{path}"));
        entry.service = "main".into();
        entry.id = key.into();
        ws.save(&entry).unwrap();
    }
    let handle = std::thread::spawn(move || {
        for (mime, body) in [
            ("application/json", r#"{"n":1,"traceId":"hidden1"}"#),
            ("application/json", r#"{"n":2,"traceId":"hidden2"}"#),
            ("text/event-stream", "data: one\n\ndata: two\n\n"),
        ] {
            let mut stream = accept_get(&tcp);
            let mut reader = BufReader::new(&stream);
            let mut h = String::new();
            while !h.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut h).unwrap() > 0);
            }
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let mut g = RunAccess::single("x", &origin);
    g.ids.push("events".into());
    g.body_diff = true;
    g.events = true;
    g.quota = 3;
    g.results = vec!["$.n".into()];
    let mut s = Session::configured(
        ws,
        Context::default(),
        Access {
            run: Some(g),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        s.call("run_plan", &json!({"id":"missing"})).unwrap()["missingVariables"],
        json!(["a", "b"])
    );
    let a = s.run("x").unwrap();
    let b = s.run("x").unwrap();
    assert_eq!(
        a["timing"]["totalUs"].as_u64().unwrap() / 1000,
        a["elapsedMs"]
    );
    let diff = s
        .call(
            "run_diff",
            &json!({"before":a["runId"],"after":b["runId"],"ignoreVolatile":true}),
        )
        .unwrap();
    assert_eq!(diff["body"]["items"], json!(["/n"]));
    assert_eq!(diff["items"][0]["changedFields"], json!(["$.n"]));
    assert!(!diff.to_string().contains("hidden"));
    let stream = s.run("events").unwrap();
    let events = s
        .call("run_get", &json!({"runId":stream["runId"],"afterEvent":1}))
        .unwrap();
    assert_eq!(events["events"][0]["data"], "two");
    assert_eq!(events["eventCount"], 2);
    handle.join().unwrap();
}
