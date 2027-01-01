use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    time::Duration,
};

#[test]
fn collection_ci() {
    let dir = std::env::temp_dir().join(wingapi_app::api::id("wingapi_cli"));
    let work = dir.join("api");
    fs::create_dir_all(&work).unwrap();
    let cli = |args: &[&str], code: i32| -> Value {
        let r = Command::new(env!("CARGO_BIN_EXE_wingapi"))
            .current_dir(&work)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            r.status.code(),
            Some(code),
            "{args:?} {}",
            String::from_utf8_lossy(&r.stderr)
        );
        serde_json::from_slice(&r.stdout).unwrap()
    };
    cli(&["init"], 0);
    let git = Command::new("git")
        .current_dir(&work)
        .args(["init", "--quiet"])
        .status()
        .unwrap();
    assert!(git.success());
    cli(&["new", "书单"], 0);
    let local = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/shelf", local.local_addr().unwrap());
    fs::write(
        dir.join("request.txt"),
        format!("curl '{url}' --json '{{\"id\":123}}'"),
    )
    .unwrap();
    cli(&["import", "../request.txt", "--dry-run"], 0);
    assert_eq!(cli(&["list"], 0), serde_json::json!([]));
    cli(&["import", "../request.txt", "--collection", "书单"], 0);
    let items = cli(&["list", "/shelf"], 0);
    let id = items[0]["id"].as_str().unwrap();
    assert_eq!(items[0]["collection"], "书单");
    assert_eq!(cli(&["preview", id], 0)["request"]["path"], url);
    assert!(
        cli(&["curl", id], 0)["curl"]
            .as_str()
            .unwrap()
            .contains("POST")
    );
    cli(&["case", id, "正确", "--bind", "--status", "201"], 0);
    cli(&["case", id, "错误", "--status", "200"], 0);
    assert_eq!(cli(&["check"], 0)["items"], 3);
    assert!(
        cli(&["git"], 0)["changes"]
            .as_str()
            .unwrap()
            .contains("wingapi.yaml")
    );
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut s, _) = local.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut buf = [0; 4096];
            let mut request = vec![];
            while !request.ends_with(br#"{"id":123}"#) {
                let n = s.read(&mut buf).unwrap();
                assert_ne!(n, 0);
                request.extend_from_slice(&buf[..n])
            }
            assert!(request.starts_with(b"POST /shelf "));
            s.write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 2\r\n\r\nok")
                .unwrap()
        }
    });
    let pass = cli(&["send", "正确"], 0);
    let fail = cli(&["send", "错误"], 2);
    assert_ne!(pass["id"], fail["id"]);
    assert_eq!(fail["failures"][0], "[1] status 断言失败");
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap()
}
