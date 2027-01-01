//! 合成请求与回环服务验证抓包记录、转发和独立授权。
use serde_json::{Value, json};
use std::{fs, net::TcpListener, time::Duration};
use wingapi_app::{
    api::*,
    automation::{Access, Session},
    capture::{self, Log, Mode},
};

fn row(n: usize) -> Value {
    json!({"request":{"method":"POST","url":"https://api.example.org/v1/shelf?x=1&x=2&%74oken=secret-A",
        "headers":[{"name":"Authorization","value":"secret-B"},{"name":"Cookie","value":"secret-C"},{"name":"X-Version","value":"5"}],
        "postData":{"mimeType":"application/json","text":r#"{"pages":12,"users":[{"password":"secret-D"}]}"#}},
        "response":{"status":201,"headers":[{"name":"Set-Cookie","value":"secret-E"}],
        "content":{"mimeType":"application/json","text":json!({"shelfId":n,"access_token":"secret-F"}).to_string()}},"time":12.75})
}
fn har(rows: Vec<Value>) -> String {
    json!({"log":{"entries":rows}}).to_string()
}

#[test]
fn capture_har_cleanup_conversion_and_diff() {
    let mut form = row(2);
    form["startedDateTime"] = json!("2026-02-11T18:12:00.215+08:00");
    form["request"]["postData"] = json!({"mimeType":"application/x-www-form-urlencoded","params":[{"name":"a","value":"中文"},{"name":"apiKey","value":"secret-G"}]});
    form["response"]["content"] = json!({"text":"eyJzaGVsZklkIjoyfQ==","encoding":"base64"});
    let (log, skipped) = capture::har::read(&har(vec![
        row(1),
        form,
        json!({"request":{"url":"data:,skip","method":"GET"}}),
    ]))
    .unwrap();
    assert_eq!(skipped, 1);
    let rows = log.rows("EXAMPLE /v1 POST 201");
    assert_eq!(rows.len(), 2);
    let a = &rows[0];
    assert_eq!(a.elapsed_ms, 13);
    assert_eq!(a.url, "https://api.example.org/v1/shelf?x=1&x=2");
    for e in &rows {
        assert!(!json!(&**e).to_string().contains("secret-"));
    }
    assert_eq!(rows[1].request.body, "a=%E4%B8%AD%E6%96%87");
    assert_eq!(rows[1].response.body, r#"{"shelfId":2}"#);
    let diff = capture::diff(a, &rows[1], true);
    assert!(
        diff["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["path"] == "/response/body/shelfId")
    );
    let file = std::env::temp_dir().join(format!("{}.har", id("capture")));
    capture::har::save(&file, &rows).unwrap();
    assert!(capture::har::save(&file, &rows).is_err());
    let text = read_text(&file).unwrap();
    fs::remove_file(&file).unwrap();
    assert!(!text.contains("secret-"));
    assert!(text.contains("2026-02-11T18:12:00.215+08:00"));
    let (copy, _) = capture::har::read(&text).unwrap();
    assert_eq!(copy.get(1).unwrap().request.body, a.request.body);
    assert_eq!(copy.get(2).unwrap().response.body, rows[1].response.body);
    let batch = capture::batch(&rows, "Shelves", "case").unwrap();
    assert_eq!(batch.items[0].request.query.len(), 2);
    assert_eq!(batch.items[1].operation_ref, batch.items[0].id);
    assert_eq!(batch.items[1].assert[0]["equals"], 201);
    assert_eq!(capture::item(a, "mock").unwrap().responses[0]["mock"], true);
    assert!(capture::har::read("garbage").is_err());
}

#[test]
fn capture_ring_is_bounded_and_omits_unsupported_data() {
    let mut entry = row(3);
    entry["request"]["postData"]["text"] = json!("{{vault:example}}");
    entry["response"]["content"]["text"] = json!("x".repeat(capture::BODY_LIMIT + 1));
    let (log, _) = capture::har::read(&har(vec![entry])).unwrap();
    let record = log.get(1).unwrap();
    assert!(record.request.omitted && record.response.omitted);
    let file = std::env::temp_dir().join(format!("{}.har", id("capture")));
    let mut missing = (*record).clone();
    missing.response.bytes = 0;
    capture::har::save(&file, &[missing.into()]).unwrap();
    let (copy, _) = capture::har::read(&read_text(&file).unwrap()).unwrap();
    fs::remove_file(file).unwrap();
    assert!(copy.get(1).unwrap().response.omitted);
    assert!(capture::item(&record, "mock").is_err());
    for _ in 0..1001 {
        log.push((*record).clone());
    }
    assert_eq!(log.stats(), (1002, 1000, 2));
    assert!(log.get(1).is_err());
    log.clear();
    let mut big = (*record).clone();
    big.response.body = "a".repeat(capture::BODY_LIMIT);
    for _ in 0..600 {
        log.push(big.clone());
    }
    assert!(log.stats().1 <= 512 && log.stats().2 > 0);
    let mut template = row(4);
    template["request"]["postData"]["text"] = json!(r#"{"name":"{{vault:api}}"}"#);
    let (log, _) = capture::har::read(&har(vec![template])).unwrap();
    assert!(capture::item(&log.get(1).unwrap(), "api").is_err());
}

#[test]
fn capture_batch_preserves_order_limits_and_summary_fields() {
    let (log, _) = capture::har::read(&har(vec![row(8)])).unwrap();
    let first = log.get(1).unwrap();
    assert_eq!(
        json!(first.summary_ref()),
        json!({
            "id": 1, "source": "HAR", "method": "POST",
            "url": "https://api.example.org/v1/shelf", "status": 201,
            "elapsedMs": 13, "bytes": first.response.bytes,
            "requestOmitted": false, "responseOmitted": false
        })
    );
    let writer = log.clone();
    let producer = std::thread::spawn(move || {
        for _ in 1..600 {
            writer.push((*first).clone());
        }
    });
    let mut last = 0;
    let mut batch = Vec::with_capacity(32);
    while last < 600 {
        log.wait_batch(last, 600, &mut batch);
        for entry in batch.drain(..) {
            last += 1;
            assert_eq!(entry.id, last);
        }
    }
    producer.join().unwrap();
    assert_eq!(log.rows("post 201 shelf").len(), 600);
    assert!(log.rows("x=1").is_empty());
    log.clear();
    assert_eq!(log.stats(), (600, 0, 0));
}

#[test]
fn capture_live_streams_without_truncation_and_stops() {
    let mut routes = wingapi_app::mock::Router::default();
    let response = br#"{"token":"secret-P","id":2}"#;
    routes
        .insert(
            "POST",
            "/shelves",
            201,
            "application/json",
            0,
            response.to_vec(),
        )
        .unwrap();
    routes
        .insert("GET", "/big", 200, "text/plain", 0, vec![b'x'; 300_000])
        .unwrap();
    let upstream = wingapi_app::mock::start(routes, 0).unwrap();
    let log = Log::default();
    let server = capture::start(log.clone(), &upstream.url(), 0, Mode::Local, None).unwrap();
    let url = server.url.clone();
    let rt = wingapi_app::http_runtime().unwrap();
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let res = client
            .post(format!("{url}/shelves?token=secret-Q"))
            .header("authorization", "secret-R")
            .body(r#"{"id":8,"pin":"secret-S"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 201);
        assert_eq!(&res.bytes().await.unwrap()[..], response);
        let res = client.get(format!("{url}/big")).send().await.unwrap();
        assert_eq!(res.bytes().await.unwrap().len(), 300_000);
        assert_eq!(
            client
                .get(format!("{url}/big"))
                .header("origin", "https://other.invalid")
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
    });
    drop(server);
    assert_eq!(log.stats().1, 2);
    let a = log.get(1).unwrap();
    assert!(!json!(&*a).to_string().contains("secret-"));
    assert!(a.request.body.contains("\"id\":8") && a.response.body.contains("\"id\":2"));
    assert!(log.get(2).unwrap().response.omitted);
    TcpListener::bind(url.trim_start_matches("http://")).unwrap();
    assert!(
        capture::start(
            log,
            &upstream.url(),
            0,
            Mode::Mobile("0.0.0.0".parse().unwrap()),
            None
        )
        .is_err()
    );
}

#[test]
fn capture_browser_pairing_and_origin() {
    let log = Log::default();
    let server = capture::start(
        log.clone(),
        "https://api.example.org",
        0,
        Mode::Browser,
        None,
    )
    .unwrap();
    let endpoint = server.url.split('#').next().unwrap();
    let root = endpoint.split("/pair_").next().unwrap();
    let mut other = row(8);
    other["request"]["url"] = json!("https://api.example.org.example.com/wrong");
    wingapi_app::http_runtime().unwrap().block_on(async {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for (url, data, status) in [
            (root, row(1), 403),
            (endpoint, other, 400),
            (endpoint, row(2), 204),
        ] {
            let r = client
                .post(url)
                .header("Content-Type", "application/json")
                .body(data.to_string())
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), status);
        }
    });
    assert_eq!(log.stats().1, 1);
    assert_eq!(log.get(1).unwrap().source, "Browser");
}

#[test]
fn capture_ai_is_scoped_and_apply_requires_plan() {
    let dir = std::env::temp_dir().join(id("capture"));
    let root = dir.join("project");
    let ws = Workspace::create(&root, "Test").unwrap();
    let mut session =
        Session::configured(ws.clone(), Context::default(), Access::default()).unwrap();
    assert!(session.call("capture_list", &json!({})).is_err());
    let raw = har(vec![row(1), row(2)]);
    session.enable_capture(None, Some(&raw)).unwrap();
    assert!(session.call("capture_start", &json!({})).is_err());
    let summary = session.call("capture_get", &json!({"id":1})).unwrap();
    assert!(summary.get("request").is_none() && !summary.to_string().contains("?x"));
    let mut editor = Session::configured(
        ws,
        Context::default(),
        Access {
            state: Some(dir.join("state")),
            write: true,
            values: true,
            ..Default::default()
        },
    )
    .unwrap();
    editor
        .enable_capture(Some("http://127.0.0.1:1"), None)
        .unwrap();
    assert!(
        editor
            .call("capture_start", &json!({"origin":"http://other.invalid"}))
            .is_err()
    );
    assert_eq!(
        editor.call("capture_har", &json!({"text":raw})).unwrap()["count"],
        2
    );
    assert!(
        !editor
            .call("capture_get", &json!({"id":1}))
            .unwrap()
            .to_string()
            .contains("secret-")
    );
    let plan = editor
        .call(
            "capture_plan",
            &json!({"name":"Test cases","kind":"case","id":1}),
        )
        .unwrap();
    assert_eq!(plan["written"], false);
    assert!(Workspace::open(&root).unwrap().items.is_empty());
    editor
        .call("import_apply", &json!({"planId":plan["planId"]}))
        .unwrap();
    assert_eq!(Workspace::open(&root).unwrap().items.len(), 2);
    assert_eq!(
        editor.call("capture_clear", &json!({})).unwrap()["count"],
        0
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn capture_incremental_filter_keeps_only_retained_matches() {
    let (log, _) = capture::har::read(&har(vec![row(1)])).unwrap();
    let sample = log.get(1).unwrap();
    let mut rows = Vec::new();
    let mut last = 0;
    for i in 0..1400 {
        let mut entry = (*sample).clone();
        if i % 3 == 0 {
            entry.status = 409;
        }
        log.push(entry);
        if i % 80 == 0 {
            last = log.refresh_rows(last, "post 409", &mut rows);
            let expected = log.rows("post 409");
            assert!(rows.iter().map(|e| e.id).eq(expected.iter().map(|e| e.id)));
        }
    }
    log.clear();
    log.refresh_rows(last, "post 409", &mut rows);
    assert!(rows.is_empty());
}

#[test]
#[ignore = "本机 32 并发对照压测，单独运行以避免其他测试干扰"]
fn capture_native_throughput() {
    use wingapi_http::{client::run_session, session::Session as HttpSession};
    let mut routes = wingapi_app::mock::Router::default();
    let data = br#"{"id":8,"status":"open"}"#;
    routes
        .insert(
            "GET",
            "/shelves/8",
            200,
            "application/json",
            0,
            data.to_vec(),
        )
        .unwrap();
    let server = wingapi_app::mock::start(routes, 0).unwrap();
    let request = Http {
        path: format!("{}/shelves/8", server.url()),
        ..Default::default()
    };
    let runtime = wingapi_app::http_runtime().unwrap();
    let measure = |enabled: bool, n: u64| {
        let session = HttpSession {
            capture: enabled.then(Log::default),
            ..Default::default()
        };
        let start = std::time::Instant::now();
        runtime.block_on(async {
            let mut jobs = tokio::task::JoinSet::new();
            for _ in 0..32 {
                let h = request.clone();
                let s = session.clone();
                jobs.spawn(async move {
                    for _ in 0..n {
                        let response = run_session(h.clone(), None, |_| {}, s.clone())
                            .await
                            .unwrap();
                        assert_eq!(response.status, 200);
                        assert_eq!(response.body.as_bytes(), data);
                    }
                });
            }
            while let Some(result) = jobs.join_next().await {
                result.unwrap();
            }
        });
        let rps = (n * 32) as f64 / start.elapsed().as_secs_f64();
        if let Some(log) = session.capture {
            assert_eq!(log.stats().0, n * 32);
            assert_eq!(log.get(n * 32).unwrap().response.body.as_bytes(), data);
        }
        rps
    };
    measure(false, 32);
    measure(true, 32);
    let mut samples = [Vec::new(), Vec::new()];
    for i in 0..3 {
        for k in [i % 2, 1 - i % 2] {
            samples[k].push(measure(k == 1, 625));
        }
    }
    assert_eq!(server.counts().1, 122048);
    for row in &mut samples {
        row.sort_by(f64::total_cmp);
    }
    println!(
        "native direct {:?}, capture {:?}, ratio {:.2}%",
        samples[0],
        samples[1],
        100. * samples[1][1] / samples[0][1]
    );
}

#[test]
#[ignore = "对照满队列时的列表筛选成本，单独运行以避免其他测试干扰"]
fn capture_filter_throughput() {
    let (log, _) = capture::har::read(&har(vec![row(1)])).unwrap();
    let sample = log.get(1).unwrap();
    for _ in 0..999 {
        log.push((*sample).clone());
    }
    for incremental in [false, true] {
        let filter = "post 201 shelf";
        let mut rows = log.rows(filter);
        let mut last = log.stats().0;
        let start = std::time::Instant::now();
        for _ in 0..5000 {
            log.push((*sample).clone());
            if incremental {
                last = log.refresh_rows(last, filter, &mut rows);
            } else {
                rows = log.rows(filter);
            }
            assert_eq!(rows.len(), 1000);
            assert_eq!(rows.last().unwrap().id, log.stats().0);
        }
        println!(
            "incremental {incremental}, {:.2} us/update",
            start.elapsed().as_secs_f64() * 200.
        );
    }
}
