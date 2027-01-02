//! 临时工作区和回环服务，校验压测真实发送量与授权生命周期。
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use wingapi_app::{
    api::{Item, Workspace, id},
    load::{Config, Plan},
    mock,
};

struct Demo {
    root: PathBuf,
    server: mock::Server,
}
impl Drop for Demo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
impl Demo {
    fn new(status: u16, delay: u64) -> Self {
        let root = std::env::temp_dir().join(id("load_test"));
        let mut routes = mock::Router::default();
        routes
            .insert(
                "GET",
                "/sample",
                status,
                "application/json",
                delay,
                br#"{"code":0,"token":"private-result"}"#.to_vec(),
            )
            .unwrap();
        let server = mock::start(routes, 0).unwrap();
        let mut ws = Workspace::create(&root.join("demo"), "压测").unwrap();
        let mut item = Item::new("示例", "GET", "{{baseUrl}}/sample?x=private-input");
        item.service = ws.manifest.services[0].id.clone();
        item.id = "sample".into();
        item.assert = vec![json!({"target":"$.code","equals":0})];
        ws.save(&item).unwrap();
        Self { root, server }
    }
    fn cli(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_wingapi"));
        cmd.arg("--project")
            .arg(self.root.join("demo"))
            .env("WINGAPI_STATE_DIR", self.root.join("state"));
        cmd
    }
    fn load(&self, opts: &[&str], code: i32) -> Value {
        let origin = self.server.url();
        let out = self
            .cli()
            .args([
                "load",
                "sample",
                "--base-url",
                &origin,
                "--allow-origin",
                &origin,
                "--duration",
                "1",
            ])
            .args(opts)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        assert!(!String::from_utf8_lossy(&out.stdout).contains("private-"));
        serde_json::from_slice(&out.stdout).unwrap()
    }
}
#[test]
fn preview_limit_warmup_and_report() {
    let t = Demo::new(200, 0);
    assert_eq!(t.load(&[], 0)["sent"], 0);
    let origin = t.server.url();
    for extra in [
        &["--rps", "101"][..],
        &["--concurrency", "33"],
        &["--env", "production"],
        &["--duration", "0"],
    ] {
        assert!(
            !t.cli()
                .args([
                    "load",
                    "sample",
                    "--base-url",
                    &origin,
                    "--allow-origin",
                    &origin,
                    "--confirm-test"
                ])
                .args(extra)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    assert_eq!(t.server.counts().1, 0);
    let r = t.load(&["--rps", "4", "--warmup", "1", "--confirm-test"], 0);
    assert_eq!(r["warmupSent"], 4);
    assert_eq!(r["passed"], 4);
    assert_eq!(r["statusCodes"]["200"], 4);
    assert_eq!(r["dropped"], 0);
    assert_eq!(t.server.counts().1, 8);
    assert!(r["latencyMs"]["p95"].as_f64().unwrap() <= r["latencyMs"]["max"].as_f64().unwrap());
}
#[test]
fn slow_requests_drop_slots_and_timeout() {
    let t = Demo::new(200, 250);
    let r = t.load(
        &[
            "--concurrency",
            "1",
            "--rps",
            "20",
            "--timeout-ms",
            "160",
            "--confirm-test",
        ],
        4,
    );
    assert_eq!(r["errors"]["timeout"], r["finished"]);
    assert!(r["dropped"].as_u64().unwrap() > 0);
    assert_eq!(
        r["dropped"].as_u64().unwrap() + r["sent"].as_u64().unwrap(),
        20
    );
}
#[test]
fn fixed_concurrency_and_server_backoff() {
    let t = Demo::new(429, 0);
    let r = t.load(&["--concurrency", "1", "--rps", "0", "--confirm-test"], 4);
    assert_eq!(r["reason"], "rateLimited");
    assert_eq!(t.server.counts().1, 1);
    let t = Demo::new(200, 0);
    let r = t.load(&["--concurrency", "4", "--rps", "0", "--confirm-test"], 0);
    assert!((1..=100).contains(&t.server.counts().1));
    assert_eq!(r["finished"], t.server.counts().1);
}
#[test]
fn static_target_and_explicit_post() {
    let m = wingapi_app::api::Manifest::new("test");
    let mut item = Item::new("test", "POST", "http://127.0.0.1:9876/test");
    let build = |it: &Item| Plan::new(&m, it, &Default::default(), Config::default());
    let plan = build(&item).unwrap();
    assert!(plan.authorize("http://127.0.0.1:9876", false).is_err());
    assert!(plan.authorize("http://127.0.0.1:9877", true).is_err());
    assert!(plan.authorize("http://127.0.0.1:9876/test", true).is_err());
    assert!(plan.authorize("http://127.0.0.1:9876", true).is_ok());
    item.request.mode = "file".into();
    assert!(build(&item).is_err());
    item.request.mode.clear();
    item.hooks.before.push(
        serde_json::from_value(json!({"kind":"script","id":"script","value":"throw Error()"}))
            .unwrap(),
    );
    assert!(build(&item).is_err());
}
#[test]
fn mcp_one_shot_with_cancellation() {
    check_mcp(false);
}
#[test]
fn mcp_staged_plan_is_fixed_at_startup() {
    check_mcp(true);
}
fn check_mcp(flow: bool) {
    let t = Demo::new(200, 20);
    let origin = t.server.url();
    let plain = t.cli().args(["ai", "tools"]).output().unwrap();
    assert!(!String::from_utf8_lossy(&plain.stdout).contains("load_start"));
    let mut cmd = t.cli();
    cmd.args(["mcp", "--base-url", &origin, "--allow-origin", &origin]);
    if flow {
        let file = t.root.join("mcp-flow.json");
        fs::write(&file, r#"{"requests":[{"id":"sample"},{"id":"sample"}]}"#).unwrap();
        cmd.arg("--allow-load-plan").arg(file).args([
            "--stages",
            "2:3s,4:2s",
            "--interval",
            "1s",
            "--threshold",
            "p95<500",
        ]);
    } else {
        cmd.args(["--allow-load", "sample"]);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut tx = child.stdin.take().unwrap();
    let mut rx = BufReader::new(child.stdout.take().unwrap());
    let mut rpc = |method: &str, params: Value| {
        writeln!(
            tx,
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
        )
        .unwrap();
        let mut line = String::new();
        rx.read_line(&mut line).unwrap();
        assert!(!line.contains("private-"));
        serde_json::from_str::<Value>(&line).unwrap()["result"].clone()
    };
    rpc("initialize", json!({"protocolVersion":"2025-11-25"}));
    let tools = rpc("tools/list", json!({}));
    assert!(
        tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "load_start" && t["annotations"]["readOnlyHint"] == false)
    );
    let mut call = |name: &str, args: Value| {
        rpc("tools/call", json!({"name":name,"arguments":args}))["structuredContent"].clone()
    };
    assert!(call("load_plan", json!({"rps":999}))["error"].is_object());
    assert!(call("load_start", json!({"planId":"wrong"}))["error"].is_object());
    let plan = call("load_plan", json!({}));
    assert_eq!(plan["origin"], origin);
    if flow {
        assert_eq!(plan["steps"].as_array().unwrap().len(), 2);
        assert_eq!(plan["maxRequests"], 14);
        assert_eq!(plan["interval"], 1);
        assert_eq!(plan["thresholds"][0][0], "p95");
    }
    assert_eq!(t.server.counts().1, 0);
    let data = json!({"planId":plan["planId"]});
    assert!(call("load_start", data.clone())["state"].is_string());
    assert!(call("load_start", data)["error"].is_object());
    let deadline = Instant::now() + Duration::from_secs(3);
    while t.server.counts().1 == 0 {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10))
    }
    call("load_stop", json!({}));
    while call("load_status", json!({}))["state"] != "cancelled" {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10))
    }
    let hits = t.server.counts().1;
    thread::sleep(Duration::from_millis(200));
    assert_eq!(hits, t.server.counts().1);
    assert!(call("load_plan", json!({}))["error"].is_object());
    drop(tx);
    assert!(child.wait().unwrap().success());
}

#[test]
fn mcp_rejects_stale_plans_and_stops_on_disconnect() {
    use wingapi_app::{api::Context, automation::Session};
    let t = Demo::new(200, 0);
    let origin = t.server.url();
    let make_session = || {
        let ws = Workspace::open(&t.root.join("demo")).unwrap();
        let mut ctx = Context::default();
        ctx.runtime.insert("baseUrl".into(), origin.clone());
        let mut session = Session::new(ws, ctx, None).unwrap();
        session
            .enable_load("sample".into(), origin.clone(), false, Config::default())
            .unwrap();
        session
    };
    let mut session = make_session();
    let plan = session.call("load_plan", &json!({})).unwrap();
    let mut ws = Workspace::open(&t.root.join("demo")).unwrap();
    let mut item = ws.read_item("sample").unwrap();
    item.name = "外部改动".into();
    ws.save(&item).unwrap();
    assert!(
        session
            .call("load_start", &json!({"planId":plan["planId"]}))
            .is_err()
    );
    assert_eq!(t.server.counts().1, 0);
    let mut session = make_session();
    let plan = session.call("load_plan", &json!({})).unwrap();
    session
        .call("load_start", &json!({"planId":plan["planId"]}))
        .unwrap();
    let start = Instant::now();
    while t.server.counts().1 == 0 {
        assert!(start.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_millis(10));
    }
    drop(session);
    thread::sleep(Duration::from_millis(100));
    let hits = t.server.counts().1;
    thread::sleep(Duration::from_millis(200));
    assert_eq!(hits, t.server.counts().1);
}

#[test]
fn staged_load_streams_and_gates_without_leaking_payloads() {
    let t = Demo::new(200, 12);
    let origin = t.server.url();
    let run = |extra: &[&str]| {
        t.cli()
            .args([
                "load",
                "sample",
                "--base-url",
                &origin,
                "--allow-origin",
                &origin,
                "--stages",
                "2:1s,4:1s",
                "--interval",
                "1s",
                "--threshold",
                "p95<1,errorRate<1%",
            ])
            .args(extra)
            .output()
            .unwrap()
    };
    let preview = run(&[]);
    let data: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(data["plan"]["maxRequests"], 6);
    assert!(!run(&["--duration", "1", "--confirm-test"]).status.success());
    assert_eq!(t.server.counts().1, 0);
    let out = run(&["--format", "ndjson", "--confirm-test"]);
    assert_eq!(out.status.code(), Some(4), "{out:?}");
    let bytes = String::from_utf8(out.stdout).unwrap();
    assert!(!bytes.contains("private-"));
    let events: Vec<Value> = bytes
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(events[0]["event"], "progress");
    assert_eq!(events[0]["window"]["startSec"], 0);
    let summary = events.last().unwrap();
    assert_eq!(summary["event"], "summary");
    let r = &summary["data"];
    assert_eq!(r["reason"], "thresholdFailed");
    assert_eq!(r["thresholds"]["passed"], false);
    assert_eq!(r["stages"][0]["sent"], 2);
    assert_eq!(r["stages"][1]["sent"], 4);
    assert_eq!(r["intervals"][0]["finished"], 2);
    assert_eq!(r["intervals"][1]["finished"], 4);
    assert_eq!(t.server.counts().1, 6);
}

#[test]
fn shared_plan_data_and_extraction_are_bounded() {
    let t = Demo::new(200, 0);
    let origin = t.server.url();
    let mut ws = Workspace::open(&t.root.join("demo")).unwrap();
    let mut first = ws.read_item("sample").unwrap();
    first.hooks.after.push(
        serde_json::from_value(
            json!({"kind":"extract","name":"previous","scope":"global","target":"$.code"}),
        )
        .unwrap(),
    );
    ws.save(&first).unwrap();
    let mut second = Item::new(
        "后续请求",
        "GET",
        "{{baseUrl}}/sample?q={{previous}}&v={{row}}",
    );
    second.id = "second".into();
    second.service = first.service.clone();
    ws.save(&second).unwrap();
    let file = t.root.join("flow.json");
    fs::write(&file, r#"{"requests":[{"id":"sample"},{"id":"second"}]}"#).unwrap();
    let csv = t.root.join("rows.csv");
    fs::write(&csv, "row\nprivate-a\nprivate-b\n").unwrap();
    let run = |cmd: &[&str]| {
        t.cli()
            .args(cmd)
            .args([
                "--plan",
                file.to_str().unwrap(),
                "--data",
                csv.to_str().unwrap(),
                "--cookies",
                "--base-url",
                &origin,
                "--allow-origin",
                &origin,
            ])
            .output()
            .unwrap()
    };
    let data = |cmd: &[&str]| {
        let out = run(cmd);
        assert!(out.status.success(), "{out:?}");
        assert!(!String::from_utf8_lossy(&out.stdout).contains("private-"));
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    assert!(
        !run(&[
            "ai",
            "batch",
            "--allow-collection",
            &second.service,
            "--max-runs",
            "3",
            "--allow-input"
        ])
        .status
        .success()
    );
    let plan = data(&[
        "ai",
        "run_batch_plan",
        "--allow-collection",
        &second.service,
        "--max-runs",
        "4",
        "--allow-input",
    ]);
    assert_eq!(plan["count"], 4);
    assert_eq!(t.server.counts().1, 0);
    let r = data(&[
        "ai",
        "batch",
        "--allow-collection",
        &second.service,
        "--max-runs",
        "4",
        "--allow-input",
    ]);
    assert_eq!(r["items"][3]["iteration"], 1);
    assert_eq!(r["finished"], 4);
    let r = data(&["load", "--stages", "4:1s", "--confirm-test"]);
    assert_eq!(r["steps"][1]["finished"], 2);
    assert_eq!(r["flows"]["finished"], 2);
    assert_eq!(t.server.counts().1, 8);
    second.request.method = "POST".into();
    ws.save(&second).unwrap();
    assert!(!run(&["load", "--confirm-test"]).status.success());
    assert_eq!(t.server.counts().1, 8);
}

#[test]
fn case_only_batch_reports_failed_assertions_without_values() {
    let t = Demo::new(200, 0);
    let origin = t.server.url();
    let mut ws = Workspace::open(&t.root.join("demo")).unwrap();
    let mut case = ws.read_item("sample").unwrap().as_case(false);
    case.assert
        .push(json!({"target":"$.token","equals":"private-wrong"}));
    ws.save(&case).unwrap();
    let doc =
        json!({"collectionId":case.service,"kind":"Case","iterations":2,"stopOnFailure":false});
    let run = |tool: &str| {
        t.cli()
            .args([
                "ai",
                tool,
                &doc.to_string(),
                "--base-url",
                &origin,
                "--allow-origin",
                &origin,
                "--allow-collection",
                &case.service,
                "--max-runs",
                "2",
            ])
            .output()
            .unwrap()
    };
    let preview = run("run_batch_plan");
    let plan: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(plan["count"], 2);
    assert_eq!(plan["ids"], json!([case.id]));
    assert_eq!(t.server.counts().1, 0);
    let result = run("batch");
    assert_eq!(result.status.code(), Some(4));
    assert!(!String::from_utf8_lossy(&result.stdout).contains("private-"));
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["failed"], 2);
    assert_eq!(r["items"][1]["iteration"], 1);
    assert_eq!(r["items"][1]["failedAssertions"], json!([2]));
    assert_eq!(t.server.counts().1, 2);
}

#[test]
fn data_rows_are_isolated_and_origin_is_rechecked() {
    let t = Demo::new(200, 0);
    let other = Demo::new(200, 0);
    let origin = t.server.url();
    let mut ws = Workspace::open(&t.root.join("demo")).unwrap();
    let mut item = ws.read_item("sample").unwrap();
    item.request.path = "{{endpoint}}/sample".into();
    ws.save(&item).unwrap();
    let path = t.root.join("rows.json");
    fs::write(
        &path,
        json!([{"endpoint":origin},{"endpoint":other.server.url()}]).to_string(),
    )
    .unwrap();
    let out = t
        .cli()
        .args([
            "load",
            "sample",
            "--data",
            path.to_str().unwrap(),
            "--allow-origin",
            &origin,
            "--vus",
            "1",
            "--duration",
            "1",
            "--confirm-test",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4), "{out:?}");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["reason"], "targetDenied");
    assert_eq!(other.server.counts().1, 0);
    assert_eq!(t.server.counts().1, 1);
    let doc = json!({"requests":[{"id":"sample"}],"data":[{"endpoint":origin},{}]});
    let out = t
        .cli()
        .args([
            "ai",
            "batch",
            &doc.to_string(),
            "--allow-run",
            "sample",
            "--allow-origin",
            &origin,
            "--allow-input",
            "--max-runs",
            "2",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4));
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(r["items"][1]["remoteOutcome"], "not_sent");
    assert_eq!(t.server.counts().1, 2);
}
