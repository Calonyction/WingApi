//! 只在临时工作区和回环地址运行。通过实际 stdio 与 HTTP 验证进程生命周期。
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use wingapi_app::api::{Item, Workspace, id};

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().join(id("wingapi_mock"));
        let mut ws = Workspace::create(&root.join("project"), "Mock").unwrap();
        let mut item = Item::new("书单", "GET", "{{baseUrl}}/shelves/{id}?x=1");
        item.service = ws.manifest.services[0].id.clone();
        item.id = "shelves".into();
        item.responses.push(json!({"status":200,"body":{"id":1}}));
        ws.save(&item).unwrap();
        Self(root)
    }
    fn cli(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_wingapi"));
        cmd.arg("--project")
            .arg(self.0.join("project"))
            .env("WINGAPI_STATE_DIR", self.0.join("state"));
        cmd.stdout(Stdio::piped()).stdin(Stdio::piped());
        cmd
    }
    fn run(&self, args: &[&str]) -> Value {
        let output = self.cli().args(args).output().unwrap();
        assert!(output.status.success(), "{:?}", output);
        serde_json::from_slice(&output.stdout).unwrap()
    }
}
struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn request(addr: &str, method: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut result = String::new();
    stream.read_to_string(&mut result).unwrap();
    result
}

#[test]
fn cli_mock_lifecycle_and_redaction() {
    let t = Project::new();
    assert_eq!(t.run(&["mock", "status"])["running"], false);
    assert_eq!(t.run(&["mock", "list"]), json!([]));
    let mut child = t
        .cli()
        .args([
            "mock",
            "save",
            "shelves",
            "--body",
            "-",
            "--status",
            "202",
            "--delay-ms",
            "25",
        ])
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"code":8,"token":"hidden-secret"}"#)
        .unwrap();
    assert!(child.wait().unwrap().success());
    let items = t.run(&["mock", "list"]);
    assert_eq!(items[0]["status"], 202);
    assert_eq!(items[0]["delayMs"], 25);
    assert_eq!(t.run(&["mock", "status"])["running"], false);
    let mut cmd = Guard(t.cli().args(["mock", "start"]).spawn().unwrap());
    let mut line = String::new();
    BufReader::new(cmd.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let ready: Value = serde_json::from_str(&line).unwrap();
    let addr = ready["url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://")
        .unwrap();
    assert!(addr.starts_with("127.0.0.1:"));
    let start = Instant::now();
    let res = request(addr, "GET", "/shelves/39?lang=en");
    assert!(start.elapsed() >= Duration::from_millis(24));
    assert!(
        res.starts_with("HTTP/1.1 202")
            && res.contains("\"code\":8")
            && !res.contains("hidden-secret"),
        "{res}"
    );
    assert!(request(addr, "POST", "/shelves/39").starts_with("HTTP/1.1 404"));
    let stats = t.run(&["mock", "status"]);
    assert_eq!(stats["hits"], 1);
    assert_eq!(stats["misses"], 1);
    assert_eq!(t.run(&["mock", "stop"])["running"], false);
    assert!(cmd.0.wait().unwrap().success());
    TcpListener::bind(addr).unwrap();
    t.run(&["mock", "remove", "shelves"]);
    assert_eq!(t.run(&["mock", "list"]), json!([]));
    assert_eq!(
        Workspace::open(&t.0.join("project")).unwrap().items[0]
            .responses
            .len(),
        1
    );
}

#[test]
fn mcp_mock_is_explicit_atomic_and_session_scoped() {
    let t = Project::new();
    assert!(!t.run(&["ai", "tools"]).to_string().contains("mock_start"));
    assert!(!t.run(&["mcp","config"]).to_string().contains("--allow-mock"));
    assert!(t.run(&["mcp","config","--allow-mock"]).to_string().contains("--allow-mock"));
    let mut cli = Guard(
        t.cli()
            .args(["mcp", "--stdio", "--allow-mock", "--allow-write"])
            .spawn()
            .unwrap(),
    );
    let mut tx = cli.0.stdin.take().unwrap();
    let mut rx = BufReader::new(cli.0.stdout.take().unwrap());
    let mut rpc = |method: &str, params: Value| {
        writeln!(
            tx,
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
        )
        .unwrap();
        let mut text = String::new();
        rx.read_line(&mut text).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["result"].clone()
    };
    rpc("initialize", json!({"protocolVersion":"2025-11-25"}));
    let tools = rpc("tools/list", json!({}));
    assert!(
        tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "mock_start" && t["annotations"]["readOnlyHint"] == false)
    );
    let mut call = |name: &str, args: Value| {
        rpc("tools/call", json!({"name":name,"arguments":args}))["structuredContent"].clone()
    };
    assert_eq!(call("mock_status", json!({}))["running"], false);
    let data = json!({"method":"GET","path":"/shelves/{id}","body":{"sample":true}});
    let route = json!({"method":"GET","path":"/shelves/latest","status":422,"body":"invalid"});
    let ready = call("mock_start", json!({"routes":[data,route]}));
    let addr = ready["url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://")
        .unwrap();
    assert_eq!(ready["routes"], 2);
    assert!(request(addr, "GET", "/shelves/latest").ends_with("invalid"));
    assert!(request(addr, "GET", "/shelves/15").contains("\"sample\":true"));
    assert!(call("mock_update", json!({"routes":[data,data]}))["error"].is_object());
    assert!(
        call(
            "mock_update",
            json!({"routes":[{"method":"POST","path":"/","body":{},"delayMs":60001}]})
        )["error"]
            .is_object()
    );
    assert!(request(addr, "GET", "/shelves/latest").ends_with("invalid"));
    let plan = call(
        "mock_plan",
        json!({"id":"shelves","response":{"body":{"status":"generated"},"status":201}}),
    );
    assert_eq!(plan["written"], false, "{plan}");
    assert!(t.run(&["mock", "list"]).as_array().unwrap().is_empty());
    assert_eq!(
        call("change_apply", json!({"planId":plan["planId"]}))["files"],
        1
    );
    let active = call("mock_update", json!({"ids":["shelves"]}));
    assert_eq!(active["url"], ready["url"]);
    let res = request(addr, "GET", "/shelves/7");
    assert!(
        res.starts_with("HTTP/1.1 201") && res.contains("generated"),
        "{res}"
    );
    assert_eq!(call("mock_stop", json!({}))["running"], false);
    TcpListener::bind(addr).unwrap();
    let second = call("mock_start", json!({"routes":[data]}));
    drop(tx);
    assert!(cli.0.wait().unwrap().success());
    TcpListener::bind(
        second["url"]
            .as_str()
            .unwrap()
            .trim_start_matches("http://"),
    )
    .unwrap();
}

#[test]
fn delayed_mock_does_not_block_or_survive_stop() {
    use wingapi_app::mock;
    let mut routes = mock::Router::default();
    routes
        .insert("POST", "/slow", 200, "text/plain", 60000, b"slow".to_vec())
        .unwrap();
    routes
        .insert("GET", "/ping", 200, "text/plain", 0, b"fast".to_vec())
        .unwrap();
    routes
        .insert(
            "POST",
            "/notify",
            204,
            "application/json",
            0,
            b"ignored".to_vec(),
        )
        .unwrap();
    let server = mock::start(routes, 0).unwrap();
    let url = server.url();
    let addr = &url[7..];
    let mut pending = TcpStream::connect(addr).unwrap();
    pending
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    write!(
        pending,
        "POST /slow HTTP/1.1\r\nHost: {addr}\r\nContent-Length: 5\r\n\r\nhello"
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while server.counts().1 == 0 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(request(addr, "GET", "/ping").ends_with("fast"));
    assert!(request(addr, "HEAD", "/ping").ends_with("\r\n\r\n"));
    let res = request(addr, "POST", "/notify");
    assert!(res.starts_with("HTTP/1.1 204") && res.ends_with("\r\n\r\n"));
    let mut client = TcpStream::connect(addr).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    write!(
        client,
        "GET /ping HTTP/1.1\r\nHost: other.invalid\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut forbidden = String::new();
    client.read_to_string(&mut forbidden).unwrap();
    assert!(forbidden.starts_with("HTTP/1.1 403"));
    server.stop();
    assert!(matches!(pending.read(&mut [0]), Ok(0) | Err(_)));
    TcpListener::bind(addr).unwrap();
}
