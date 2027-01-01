//! 只监听回环地址。用收到的请求行和代理认证头确认实际选择的网络路径。
use proxy::{Config, Mode, Route};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::Arc,
    thread,
    time::Duration,
};
use wingapi_app::{api::*, cancellation};

fn serve() -> (String, thread::JoinHandle<String>) {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    let job = thread::spawn(move || {
        let (mut conn, _) = socket.accept().unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let headers = BufReader::new(&conn)
            .lines()
            .map(|x| x.unwrap())
            .take_while(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
        headers
    });
    (url, job)
}
fn send(ctx: &Context, url: &str) -> Result<Response> {
    let mut item = Item::new("test", "GET", url);
    item.request.timeout_ms = 3000;
    let mut manifest = Manifest::new("demo");
    manifest
        .environments
        .insert(ctx.environment.clone(), Default::default());
    let plan = prepare(&manifest, &item, ctx)?;
    assert!(!plan.curl(false)?.contains("proxy-password"));
    let (_cancel, token) = cancellation();
    execute(plan, token, false, None, |_| {})
}
fn custom(server: String) -> Config {
    Config {
        mode: Mode::Custom,
        server,
        auth: true,
        username: "demo".into(),
        password: "proxy-password".into(),
        ..Default::default()
    }
}

#[test]
fn routing_and_credentials_follow_environment() {
    let (origin, received) = serve();
    let (proxy, proxied) = serve();
    let mut ctx = Context::default();
    let routes = Arc::make_mut(&mut ctx.proxies);
    routes.insert("".into(), Arc::new(Route::new(custom(proxy))));
    routes.insert("dev".into(), Arc::new(Route::new(Config::default())));
    let url = format!("{origin}/demo?x=1");
    ctx.environment = "stage".into();
    assert_eq!(send(&ctx, &url).unwrap().status, 200);
    let request = proxied.join().unwrap();
    assert!(request.starts_with(&format!("GET {url} HTTP/1.1")));
    assert!(
        request
            .to_lowercase()
            .contains("proxy-authorization: basic ")
    );
    ctx.environment = "dev".into();
    send(&ctx, &url).unwrap();
    let request = received.join().unwrap();
    assert!(request.starts_with("GET /demo?x=1 HTTP/1.1"));
    assert!(!request.to_lowercase().contains("proxy-authorization"));
}

#[test]
fn https_connect_and_http_bypass() {
    let (origin, received) = serve();
    let (proxy, proxied) = serve();
    let mut cfg = custom(proxy);
    cfg.bypass = "127.0.0.0/8, *.example.com".into();
    let mut ctx = Context::default();
    Arc::make_mut(&mut ctx.proxies).insert("".into(), Arc::new(Route::new(cfg)));
    send(&ctx, &origin).unwrap();
    assert!(
        !received
            .join()
            .unwrap()
            .to_lowercase()
            .contains("proxy-authorization")
    );
    // 本地代理在 CONNECT 后关闭连接，不向目标服务器建立连接。
    assert!(send(&ctx, "https://proxy-test.invalid/path").is_err());
    let request = proxied.join().unwrap();
    assert!(request.starts_with("CONNECT proxy-test.invalid:443 HTTP/1.1"));
    assert!(
        request
            .to_lowercase()
            .contains("proxy-authorization: basic ")
    );
}

#[test]
fn system_and_environment_routing() {
    // 子进程隔离代理环境变量，不修改测试进程及用户系统设置。
    if std::env::var_os("WINGAPI_PROXY_TEST_CHILD").is_none() {
        let (proxy, received) = serve();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "system_and_environment_routing"])
            .env("WINGAPI_PROXY_TEST_CHILD", "1")
            .env("HTTP_PROXY", &proxy)
            .env("NO_PROXY", "127.0.0.1")
            .env_remove("REQUEST_METHOD")
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stdout)
        );
        assert!(
            received
                .join()
                .unwrap()
                .starts_with("GET http://proxy-test.invalid/")
        );
        return;
    }
    let mut ctx = Context::default();
    let (origin, received) = serve();
    Arc::make_mut(&mut ctx.proxies).insert(
        "".into(),
        Arc::new(Route::new(Config {
            mode: Mode::Environment,
            ..Default::default()
        })),
    );
    send(&ctx, &origin).unwrap();
    assert!(received.join().unwrap().starts_with("GET / HTTP/1.1"));
    Arc::make_mut(&mut ctx.proxies).insert(
        "".into(),
        Arc::new(Route::new(Config {
            mode: Mode::System,
            ..Default::default()
        })),
    );
    send(&ctx, "http://proxy-test.invalid/").unwrap();
}

#[test]
fn invalid_proxies_do_not_fall_back_to_direct() {
    for address in [
        "http://host:0",
        "http://user:pass@host",
        "socks5://localhost:8000",
        "http://host/path",
        "http://host/?secret",
    ] {
        assert!(custom(address.into()).validate().is_err());
    }
    let mut cfg = custom("http://127.0.0.1:9000".into());
    cfg.password.clear();
    let mut ctx = Context::default();
    Arc::make_mut(&mut ctx.proxies).insert("".into(), Arc::new(Route::new(cfg)));
    assert!(
        send(&ctx, "http://127.0.0.1:1")
            .unwrap_err()
            .contains("代理密码")
    );
}

#[test]
fn proxy_only_used_for_selected_schemes() {
    let (origin, received) = serve();
    let mut cfg = custom("http://127.0.0.1:1".into());
    cfg.http = false;
    let mut ctx = Context::default();
    Arc::make_mut(&mut ctx.proxies).insert("".into(), Arc::new(Route::new(cfg.clone())));
    send(&ctx, &origin).unwrap();
    assert!(received.join().unwrap().starts_with("GET / HTTP/1.1"));
    cfg.https = false;
    assert!(cfg.validate().is_err());
    cfg.http = true;
    cfg.bypass = "localhost:8080".into();
    assert!(cfg.validate().is_err());
}
