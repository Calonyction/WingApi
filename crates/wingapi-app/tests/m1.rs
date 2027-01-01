use serde_json::json;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    time::Duration,
};
use wingapi_app::{api::*, cancellation, curl};

struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        Self(std::env::temp_dir().join(id("wingapi_test")))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn curl_browser_and_quotes() {
    let d = curl::parse(
        r#"curl 'https://localhost/x?m=1&m=2' \
  -H 'content-type: application/json' \
  -H 'Authorization: Bearer private' -b 'sid=test' \
  --data-raw '{"text":"I'\''m 中文"}' --compressed"#,
    )
    .unwrap();
    let plan = prepare(&Manifest::new("a"), &d, &Context::default()).unwrap();
    assert_eq!(plan.http.method, "POST");
    assert_eq!(plan.http.body, r#"{"text":"I'm 中文"}"#);
    let raw = plan.curl(false).unwrap();
    assert_eq!(curl::parse(&raw).unwrap().request.body, plan.http.body);
    let redacted = plan.curl(true).unwrap();
    assert!(!redacted.contains("private") && !redacted.contains("sid=test"));
    let d = curl::parse("curl -G --data-urlencode 'q=a &好' https://localhost/").unwrap();
    assert_eq!(d.request.path, "https://localhost/?q=a%20%26%E5%A5%BD")
}
#[test]
fn no_shell_or_files() {
    for raw in [
        "curl http://host ; ls",
        "curl http://host -d @file",
        "curl http://host -K dummy",
        "curl http://host $(echo x)",
        "curl http://host -F x=@test",
        "curl 'broken",
        "curl file:///tmp/path",
    ] {
        assert!(curl::parse(raw).is_err(), "{raw}")
    }
}
#[test]
fn postman_round_trip_and_conflict() {
    let dir = Dir::new();
    let mut p = Workspace::create(&dir.0, "测试").unwrap();
    let batch=import(r#"{"info":{"name":"书店"},"variable":[{"key":"baseUrl","value":"https://localhost"}],"event":[{}],"auth":{"type":"bearer","bearer":[{"key":"token","value":"a-secret"}]},"item":[{"name":"子目录","item":[{"name":"查询","request":{"method":"GET","url":"{{baseUrl}}/items"}}]}]}"#).unwrap();
    assert_eq!(batch.notes.len(), 1);
    p.import(batch).unwrap();
    let mut p = Workspace::open(&dir.0).unwrap();
    let item = p.find("查询").unwrap().clone();
    assert_eq!(item.folder, "子目录");
    assert!(
        !read_text(&dir.0.join("wingapi.yaml"))
            .unwrap()
            .contains("a-secret")
    );
    assert!(prepare(&p.manifest, &item, &Context::default()).is_err());
    let mut context = Context::default();
    context.personal.insert("AUTH_VALUE".into(), "abc".into());
    let plan = prepare(&p.manifest, &item, &context).unwrap();
    assert_eq!(plan.http.headers[0].value, "Bearer abc");
    let case = item.as_case(false);
    p.save(&case).unwrap();
    let snap = item.as_case(true);
    p.save(&snap).unwrap_err();
    let mut changed = item.clone();
    changed.request.path = "http://localhost/new".into();
    p.save(&changed).unwrap();
    assert_eq!(p.resolve(&case).unwrap().request.path, changed.request.path);
    let file = dir
        .0
        .join("services")
        .join(&item.service)
        .join(format!("{}.yaml", item.id));
    fs::write(&file, "外部修改").unwrap();
    assert!(p.save(&item).unwrap_err().contains("冲突"));
    assert_eq!(read_text(&file).unwrap(), "外部修改")
}
#[test]
fn version_and_samples() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let p = Workspace::open(&fixture.join("v1")).unwrap();
    assert_eq!(p.items.len(), 3);
    let r = p.resolve(p.find("case_editions_ok").unwrap()).unwrap();
    assert_eq!(r.request.query[0].value, "10001");
    for name in ["apifox", "postman", "openapi"] {
        let b = import(&read_text(&fixture.join(format!("{name}.json"))).unwrap()).unwrap();
        assert_eq!(b.items.len(), 2)
    }
    let temp = Dir::new();
    let p = Workspace::create(&temp.0, "A").unwrap();
    let path = temp.0.join("wingapi.yaml");
    fs::write(
        &path,
        read_text(&path).unwrap().replace("format: 1", "format: 2"),
    )
    .unwrap();
    assert!(Workspace::open(&p.root).is_err())
}
#[test]
fn local_contract_and_scope() {
    let b=import("openapi: 3.0.3\ninfo: {title: abc}\nservers: [{url: 'http://localhost'}]\npaths:\n  /a/{id}:\n    get:\n      parameters: [{$ref: '#/components/parameters/id'}]\ncomponents:\n  parameters:\n    id: {in: path, name: id, example: 'a/b'}").unwrap();
    let mut m = Manifest::new("A");
    m.services.push(b.collection.unwrap());
    let mut item = b.items[0].clone();
    let ctx = Context::default();
    assert_eq!(
        prepare(&m, &item, &ctx).unwrap().http.path,
        "http://localhost/a/a%2Fb"
    );
    item.request.path = "http://localhost/{{missing}}".into();
    assert!(prepare(&m, &item, &ctx).is_err());
}
#[test]
fn preview_keeps_complete_utf8_and_rejects_truncated_json() {
    let text = "x".repeat(BODY_LIMIT - 1);
    let (url, task) = server(format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{text}中"
    ));
    let item = Item::new("预览", "GET", &url);
    let plan = prepare(&Manifest::new("预览"), &item, &Context::default()).unwrap();
    let (_stop, token) = cancellation();
    let result = execute(plan, token, false, None, |_| {}).unwrap();
    task.join().unwrap();
    assert!(result.truncated && !result.binary);
    assert_eq!(result.body, text);
    assert_eq!(result.bytes, BODY_LIMIT as u64 + 2);
    assert!(assertions(&result, &[json!({"target":"status","equals":200})]).is_empty());
    assert_eq!(
        assertions(&result, &[json!({"target":"$","exists":false})]).len(),
        1
    );
}

#[test]
fn full_json_assertions_past_old_preview_limit() {
    for size in [1048577, 2097152, BODY_LIMIT] {
        let text = format!(r#"{{"pad":"{}","code":0}}"#, "x".repeat(size - 19));
        assert_eq!(text.len(), size);
        let (url, server) = server(format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{text}"
        ));
        let mut item = Item::new("大响应", "GET", &url);
        item.assert = vec![json!({"target":"$.code","equals":0})];
        let plan = prepare(&Manifest::new("测试"), &item, &Context::default()).unwrap();
        let (_stop, t) = cancellation();
        let r = execute(plan, t, false, None, |_| {}).unwrap();
        assert!(!r.truncated && r.failures.is_empty());
        assert_eq!(r.body.len(), size);
        assert_eq!(summary(&r)["timing"]["totalUs"], r.timing.total_us());
        server.join().unwrap();
    }
}
fn server(reply: String) -> (String, std::thread::JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut req = vec![];
        let mut buf = [0; 4096];
        loop {
            let n = s.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            req.extend(&buf[..n]);
            if let Some(end) = req.windows(4).position(|v| v == b"\r\n\r\n") {
                let hdr = String::from_utf8_lossy(&req[..end]).to_lowercase();
                let len = hdr
                    .lines()
                    .find_map(|h| h.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse::<usize>()
                    .unwrap();
                if req.len() >= end + 4 + len {
                    break;
                }
            }
        }
        s.write_all(reply.as_bytes()).unwrap();
        req
    });
    (format!("http://{addr}"), thread)
}
#[test]
fn wire_request_and_assertions() {
    let (url,thread)=server("HTTP/1.1 201 Created\r\nX-Answer: yes\r\nConnection: close\r\n\r\n{\"value\":[9876543210123456789012345]}".into());
    let mut d = curl::parse(&format!(
        "curl -H 'X-Test: 1' -H 'X-Test: 2' -X PATCH --data-raw '你好&x' '{url}/back?q=1&q=2'"
    ))
    .unwrap();
    d.assert = vec![
        json!({"target":"status","equals":201}),
        json!({"target":"header.x-answer","equals":"yes"}),
        json!({"target":"$.value[0]","exists":true}),
        json!({"target":"$.absent","exists":true}),
    ];
    let plan = prepare(&Manifest::new("test"), &d, &Context::default()).unwrap();
    let (_stop, t) = cancellation();
    let r = execute(plan, t, false, None, |_| {}).unwrap();
    let raw = String::from_utf8(thread.join().unwrap()).unwrap();
    assert!(raw.starts_with("PATCH /back?q=1&q=2 HTTP/1.1"));
    assert!(raw.to_lowercase().contains("x-test: 1\r\nx-test: 2"));
    assert!(raw.ends_with("你好&x"));
    assert_eq!(r.status, 201);
    assert_eq!(r.failures, vec!["[4] $.absent 断言失败"]);
    assert!(
        serde_json::from_str::<serde_json::Value>(&r.body)
            .unwrap()
            .to_string()
            .contains("9876543210123456789012345")
    )
}
#[test]
fn cross_origin_is_stopped() {
    let (url, server) = server(
        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/elsewhere\r\nContent-Length: 0\r\n\r\n"
            .into(),
    );
    let mut d = Item::new("test", "GET", &url);
    d.request.follow = true;
    let (_stop, t) = cancellation();
    let plan = prepare(&Manifest::new("test"), &d, &Context::default()).unwrap();
    assert!(
        execute(plan, t, false, None, |_| {})
            .unwrap_err()
            .contains("跨来源")
    );
    server.join().unwrap();
}
#[test]
fn upload_download_and_cleanup() {
    let dir = Dir::new();
    fs::create_dir_all(&dir.0).unwrap();
    let file = dir.0.join("upload.bin");
    fs::write(&file, b"\0abc123\xff").unwrap();
    let target = dir.0.join("result.bin");
    let (url, task) = server(format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n\0{}",
        "x".repeat(1048577)
    ));
    let mut d = Item::new("upload", "POST", &url);
    d.request.mode = "multipart".into();
    let mut f = Field::new("doc", file.display().to_string());
    f.kind = "file".into();
    d.request.parts = vec![Field::new("a", "1"), f];
    let plan = || prepare(&Manifest::new("files"), &d, &Context::default()).unwrap();
    let (_stop, t) = cancellation();
    assert!(execute(plan(), t, false, None, |_| {}).is_err());
    let (_stop, t) = cancellation();
    let r = execute(plan(), t, true, Some(target.clone()), |_| {}).unwrap();
    let raw = task.join().unwrap();
    assert!(raw.windows(8).any(|s| s == b"\0abc123\xff"));
    assert!(String::from_utf8_lossy(&raw).contains("filename=\"upload.bin\""));
    assert!(r.truncated && r.binary && r.body.len() < 16 * 1024);
    assert_eq!(fs::metadata(&target).unwrap().len(), 1048578);
    let (_stop, t) = cancellation();
    assert!(execute(plan(), t, true, Some(target), |_| {}).is_err());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2)
}
#[test]
fn unlimited_and_explicit_http_timeout() {
    assert_eq!(Http::default().timeout_ms, 0);
    assert_eq!(serde_json::from_value::<Http>(json!({})).unwrap().timeout_ms, 0);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let run = |ms| {
        let mut item = Item::new("超时", "GET", &url);
        item.request.timeout_ms = ms;
        let plan = prepare(&Manifest::new(""), &item, &Context::default())?;
        let (_stop, token) = cancellation();
        execute(plan, token, false, None, |_| {})
    };
    assert_eq!(run(3_600_001).unwrap_err(), "超时应为 0 至 3600000 毫秒");
    assert_eq!(run(25).unwrap_err(), "请求超时");
    drop(listener);
    let (url, server) = server("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK".into());
    let item = curl::parse(&format!("curl -m 0 {url}")).unwrap();
    let plan = prepare(&Manifest::new(""), &item, &Context::default()).unwrap();
    let (_stop, token) = cancellation();
    assert_eq!(execute(plan, token, false, None, |_| {}).unwrap().body, "OK");
    server.join().unwrap();
}

#[test]
fn stop_download_after_first_byte() {
    let dir = Dir::new();
    fs::create_dir_all(&dir.0).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = [0; 2048];
        let _ = s.read(&mut buf).unwrap();
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2000\r\n\r\nX")
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
    });
    let d = Item::new("取消", "GET", &url);
    let (cancel, t) = cancellation();
    let mut stop = Some(cancel);
    let result = execute(
        prepare(&Manifest::new(""), &d, &Context::default()).unwrap(),
        t,
        false,
        Some(dir.0.join("incomplete")),
        |_| stop.take().unwrap().stop(),
    );
    assert_eq!(result.unwrap_err(), "已取消");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    server.join().unwrap()
}
#[test]
fn environment_and_redaction() {
    let mut m = Manifest::new("demo");
    let mut col = Collection::new("会员");
    col.base_url = "http://localhost".into();
    col.folders.insert(
        "f".into(),
        Scope {
            auth: Auth {
                kind: "bearer".into(),
                value: "{{MY_KEY}}".into(),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut d = Item::new("env", "GET", "/a?name={{MY_KEY}}");
    d.folder = "f".into();
    d.service = col.id.clone();
    m.services.push(col);
    d.request.headers.push(Field::new("X-Custom", "{{MY_KEY}}"));
    let env=import(r#"{"name":"DEV","values":[{"key":"MY_KEY","value":"old","enabled":true},{"key":"other","value":"skip","enabled":false}]}"#).unwrap();
    assert!(!env.environments["DEV"].contains_key("other"));
    m.environments = env.environments;
    let mut ctx = Context {
        environment: "DEV".into(),
        ..Default::default()
    };
    ctx.personal.insert("MY_KEY".into(), "abc-private".into());
    let p = prepare(&m, &d, &ctx).unwrap();
    assert!(p.curl(false).unwrap().contains("Bearer abc-private"));
    assert!(!p.curl(true).unwrap().contains("abc-private"));
    assert_eq!(p.origins["MY_KEY"], "个人");
}
#[test]
fn rejected_import_preserves_existing_files() {
    let dir = Dir::new();
    let mut w = Workspace::create(&dir.0, "项目").unwrap();
    let batch = import(include_str!("../../../fixtures/postman.json")).unwrap();
    let dest = dir.0.join("services").join(&batch.items[1].service);
    fs::create_dir_all(&dest).unwrap();
    let file = dest.join(format!("{}.yaml", batch.items[1].id));
    fs::write(&file, "他人修改").unwrap();
    let manifest = read_text(&dir.0.join("wingapi.yaml")).unwrap();
    assert!(w.import(batch).is_err());
    assert_eq!(read_text(&file).unwrap(), "他人修改");
    assert_eq!(manifest, read_text(&dir.0.join("wingapi.yaml")).unwrap());
    assert!(w.items.is_empty());
    assert_eq!(fs::read_dir(dest).unwrap().count(), 1);
    let mut m = w.manifest.clone();
    m.variables.insert("x".into(), "1".into());
    w.update(m).unwrap();
    let mut m = w.manifest.clone();
    m.variables.clear();
    w.update(m).unwrap()
}
#[test]
fn apifox_cases_and_examples_survive_reload() {
    let dir = Dir::new();
    let mut ws = Workspace::create(&dir.0, "导入").unwrap();
    let raw = json!({"info":{"name":"演示"},"apiCollection":[{"name":"子模块","moduleId":10,"preProcessors":[{}],"items":[
 {"name":"测试","api":{"method":"post","path":"/test","status":"released","parameters":{},
 "requestBody":{"type":"application/json","examples":[{"value":"{\"k\":1}"}],"jsonSchema":{"properties":{"token":{"type":"string","example":"private-text"}}}},
 "responses":[{"code":201,"id":"14"}],"responseExamples":[{"responseId":14,"data":"{\"k\":1}"}],
 "cases":[{"name":"用例","requestBody":{"type":"application/json","data":"{\"k\":2}"},"requestResult":"private-text"}]}},
 {"name":"空白","api":{"method":"get","path":""}}
 ]}],"moduleSettings":[{"id":"10","moduleVariables":[{"name":"url","value":"private-text"}]}]});
    let batch = import(&raw.to_string()).unwrap();
    assert!(batch.notes.iter().any(|s| s.contains("requestResult")));
    assert_eq!(batch.items.len(), 3);
    ws.import(batch).unwrap();
    let ws = Workspace::open(&dir.0).unwrap();
    let a = ws.find("测试").unwrap();
    assert_eq!(a.request.body, r#"{"k":1}"#);
    assert_eq!(a.responses[0]["examples"][0]["body"]["k"], 1);
    assert_eq!(a.request_schema["properties"]["token"]["type"], "string");
    let c = ws.find("用例").unwrap();
    assert!(c.snapshot);
    assert_eq!(c.operation_ref, a.id);
    assert_eq!(c.request.body, r#"{"k":2}"#);
    assert_eq!(ws.find("空白").unwrap().status, "draft");
    assert!(
        !serde_json::to_string(&ws.items)
            .unwrap()
            .contains("private-text")
    );
    assert!(
        !serde_json::to_string(&ws.manifest)
            .unwrap()
            .contains("private-text")
    );
}
#[test]
fn indexed_checkout_respects_external_change() {
    let dir = Dir::new();
    let project = dir.0.join("work");
    let cache = dir.0.join("cache");
    let mut w = Workspace::create(&project, "索引").unwrap();
    let mut d = Item::new("查找", "GET", "http://localhost/query");
    d.service = w.manifest.services[0].id.clone();
    d.request.body = "only-on-disk".into();
    w.save(&d).unwrap();
    w.write_index(&cache).unwrap();
    let mut cached = Workspace::open_indexed(&project, &cache).unwrap();
    assert!(cached.find(&d.id).unwrap().request.body.is_empty());
    assert_eq!(
        cached.read_item(&d.id).unwrap().request.body,
        "only-on-disk"
    );
    let mut other = d.clone();
    other.request.path = "http://localhost/fresh".into();
    w.save(&other).unwrap();
    assert!(cached.read_item(&d.id).is_err());
    assert!(cached.save(&d).is_err());
    let reloaded = Workspace::open_indexed(&project, &cache).unwrap();
    assert_eq!(
        reloaded.read_item(&d.id).unwrap().request.path,
        "http://localhost/fresh"
    )
}
#[test]
fn typed_values_use_environment_and_keep_original_text() {
    let mut m = Manifest::new("测试环境");
    m.environments.insert(
        "测试".into(),
        Vars::from([
            ("baseUrl".into(), "http://127.0.0.1".into()),
            ("id".into(), "001".into()),
            ("count".into(), "99999999999999999999999999".into()),
        ]),
    );
    let mut ctx = Context {
        environment: "测试".into(),
        ..Context::default()
    };
    let mut item = Item::new("类型", "GET", "/{id}");
    item.request.params.insert("id".into(), "{{id}}".into());
    item.request
        .param_types
        .insert("id".into(), "integer".into());
    let mut f = Field::new("count", "{{count}}");
    f.kind = "integer".into();
    item.request.query.push(f);
    let plan = prepare(&m, &item, &ctx).unwrap();
    assert_eq!(
        plan.http.path,
        "http://127.0.0.1/001?count=99999999999999999999999999"
    );
    assert!(!plan.redacted.path.contains("999999"));
    ctx.personal.insert("id".into(), "abc".into());
    assert!(prepare(&m, &item, &ctx).is_err());
    ctx.personal.clear();
    for (kind, good, bad) in [
        ("integer", "-17", "3.5"),
        ("number", "3.5", "NaN"),
        ("boolean", "false", "no"),
        ("object", r#"{"key":3}"#, "[]"),
        ("array", "[1,2]", "{}"),
    ] {
        let f = &mut item.request.query[0];
        f.kind = kind.into();
        ctx.runtime.insert("count".into(), good.into());
        prepare(&m, &item, &ctx).unwrap();
        ctx.runtime.insert("count".into(), bad.into());
        assert!(prepare(&m, &item, &ctx).is_err());
    }
    item.request.query[0].kind = "file".into();
    assert!(prepare(&m, &item, &ctx).is_err());
    item.request.query[0].enabled = false;
    prepare(&m, &item, &ctx).unwrap();
}

#[test]
fn multipart_preserves_order_and_never_encodes_paths_as_text() {
    let dir = Dir::new();
    let mut ws = Workspace::create(&dir.0.join("project"), "上传").unwrap();
    let (url, task) =
        server("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".into());
    let mut item = Item::new("附件", "POST", &url);
    item.service = ws.manifest.services[0].id.clone();
    item.request.mode = "multipart".into();
    let mut info = Field::new("details", r#"{"leaves":12.5,"token":"private-example"}"#);
    info.kind = "object".into();
    item.request.parts.push(info);
    for (name, body) in [("one.bin", b"\x00\xffaaa"), ("two.bin", b"\x00\xfebbb")] {
        let path = dir.0.join(name);
        fs::write(&path, body).unwrap();
        let mut f = Field::new("files", path.display().to_string());
        f.kind = "file".into();
        item.request.parts.push(f);
    }
    ws.save(&item).unwrap();
    let loaded = Workspace::open(&ws.root)
        .unwrap()
        .read_item(&item.id)
        .unwrap();
    assert!(
        loaded
            .request
            .parts
            .iter()
            .skip(1)
            .all(|p| p.kind == "file" && p.value.is_empty())
    );
    assert!(!loaded.request.parts[0].value.contains("private-example"));
    let plan = |doc: &Item| prepare(&ws.manifest, doc, &Context::default());
    assert!(plan(&loaded).is_err());
    assert!(plan(&item).unwrap().curl(true).is_err());
    let (_stop, t) = cancellation();
    execute(plan(&item).unwrap(), t, true, None, |_| {}).unwrap();
    let req = task.join().unwrap();
    let text = String::from_utf8_lossy(&req);
    assert!(text.contains("multipart/form-data; boundary="));
    assert!(
        text.to_lowercase()
            .contains("content-type: application/json")
    );
    assert!(text.contains(r#"{"leaves":12.5,"token":"private-example"}"#));
    assert_eq!(text.matches("name=\"files\"").count(), 2);
    assert!(text.find("one.bin").unwrap() < text.find("two.bin").unwrap());
    assert!(req.windows(5).any(|s| s == b"\0\xffaaa") && req.windows(5).any(|s| s == b"\0\xfebbb"));
    assert!(!text.contains(dir.0.to_str().unwrap()));
    item.request.mode = "form".into();
    assert!(plan(&item).is_err());
    item.request.mode = "json".into();
    item.request.body = "{}".into();
    let json = plan(&item).unwrap();
    assert!(json.http.parts.is_empty() && !json.http.has_files());
    assert!(!json.preview().contains("one.bin"));
}
#[test]
fn imported_parameter_types_and_file_placeholders() {
    let openapi = r##"
openapi: 3.0.3
info: { title: 上传 }
paths:
  /docs/{id}:
    post:
      parameters:
        - { in: path, name: id, required: true, schema: { type: integer, example: 4 } }
        - { in: query, name: enabled, schema: { type: boolean, example: false } }
      requestBody:
        content:
          multipart/form-data:
            schema:
              type: object
              required: [attachment]
              properties:
                attachment: { $ref: '#/components/schemas/Attachment' }
                copies: { type: integer, default: 3 }
                files: { type: array, items: { type: string, format: binary } }
components:
  schemas:
    Attachment: { type: string, format: binary }
"##;
    let batch = import(openapi).unwrap();
    let h = &batch.items[0].request;
    assert_eq!(h.param_types["id"], "integer");
    assert_eq!(h.query[0].kind, "boolean");
    assert_eq!(h.query[0].value, "false");
    assert_eq!(h.mode, "multipart");
    assert_eq!(h.parts.len(), 3);
    assert!(
        h.parts
            .iter()
            .any(|f| f.name == "attachment" && f.required && f.enabled && f.kind == "file")
    );
    assert!(
        h.parts
            .iter()
            .any(|f| f.name == "copies" && f.kind == "integer" && f.value == "3")
    );
    assert!(
        h.parts
            .iter()
            .any(|f| f.name == "files" && !f.enabled && f.kind == "file")
    );
    for data in [
        json!({"swagger":"2.0","info":{"title":"上传"},"paths":{"/doc":{"post":{"parameters":[{"in":"formData","name":"doc","type":"file","example":"private-path"},{"in":"formData","name":"tag","type":"string"}]}}}}),
        json!({"info":{"name":"上传"},"item":[{"name":"文档","request":{"method":"POST","url":"https://example.org/doc","body":{"mode":"formdata","formdata":[{"type":"file","key":"doc","src":"private-path"}]}}}]}),
        json!({"name":"上传","apiCollection":[{"name":"文档","api":{"method":"post","path":"/doc","requestBody":{"type":"multipart/form-data","parameters":[{"name":"doc","type":"file","example":"private-path"}]}}}]}),
    ] {
        let batch = import(&data.to_string()).unwrap();
        let h = &batch.items[0].request;
        assert_eq!(h.mode, "multipart");
        assert_eq!(h.parts[0].kind, "file");
        assert!(h.parts[0].value.is_empty());
        assert!(batch.notes.iter().any(|s| s.contains("重新选择")));
    }
}

#[test]
fn indexed_catalog_reuses_unchanged_parts_and_shares_snapshots() {
    let dir = Dir::new();
    let root = dir.0.join("work");
    let cache = dir.0.join("cache");
    let ws = Workspace::create(&root, "分片").unwrap();
    let service = &ws.manifest.services[0].id;
    let ops = root.join("services").join(service);
    fs::create_dir_all(&ops).unwrap();
    for i in 0..600 {
        let data = json!({"kind":"Operation","format":1,"service":service,"id":format!("op_{i}"),
            "name":format!("接口{i}"),"description":"说明".repeat(100),
            "request":{"method":"GET","path":format!("/items/{i}"),"body":"only-on-disk"}});
        fs::write(ops.join(format!("{i:04}.yaml")), data.to_string()).unwrap();
    }
    let first = Workspace::open_indexed(&root, &cache).unwrap();
    let stamps = || {
        fs::read_dir(&cache)
            .unwrap()
            .map(|f| {
                let f = f.unwrap();
                (f.path(), f.metadata().unwrap().modified().unwrap())
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let initial = stamps();
    assert!(initial.len() > 1);
    let warm = Workspace::open_indexed(&root, &cache).unwrap();
    assert_eq!(stamps(), initial);
    for (i, item) in warm.items.iter().enumerate() {
        assert_eq!(item.id, format!("op_{i}"));
        assert!(item.request.body.is_empty());
    }
    let mut copy = warm.clone();
    assert!(std::ptr::eq(&warm.items[1], &copy.items[1]));
    let mut d = copy.read_item("op_1").unwrap();
    assert_eq!(d.request.body, "only-on-disk");
    d.name = "改名".into();
    copy.save(&d).unwrap();
    assert_eq!(warm.items[1].name, "接口1");
    assert!(std::ptr::eq(&warm.items[0], &copy.items[0]));
    assert!(first.read_item("op_1").is_err());
    let next = Workspace::open_indexed(&root, &cache).unwrap();
    assert_eq!(next.items[1].name, "改名");
    let edited = stamps();
    let changed: Vec<_> = edited.iter().filter(|(k, v)| initial[*k] != **v).collect();
    assert_eq!(changed.len(), 1);
    fs::write(changed[0].0, "invalid").unwrap();
    assert_eq!(
        Workspace::open_indexed(&root, &cache).unwrap().items[1].name,
        "改名"
    );
    fs::remove_file(ops.join("0001.yaml")).unwrap();
    let deleted = Workspace::open_indexed(&root, &cache).unwrap();
    assert_eq!(deleted.items.len(), 599);
    assert!(deleted.find("op_1").is_err());
}

#[test]
fn postman_api_export_keeps_order_and_separates_local_variables() {
    let event = |name: &str| json!({"listen":"test","script":{"exec":[format!("pm.variables.set('from','{name}')")]}});
    let doc = json!({"collection":{
      "info":{"name":"书单"},
      "variable":[{"key":"custom","type":"secret","value":"local-only"},{"key":"base","value":"example.org"}],
      "event":[event("collection"),{"disabled":true,"listen":"prerequest","script":{"exec":"throw Error()"}}],
      "item":[{"name":"目录","event":[event("folder")],"item":[{
        "name":"读","event":[event("request")],"request":{"method":"POST",
          "url":{"protocol":"https","host":"{{base}}","path":["api",{"value":"graphql"}],"query":[{"key":"ignore","disabled":true,"value":"0"}]},
          "body":{"mode":"graphql","graphql":{"query":"query { me { name } }","variables":"{\"id\":{{id}}}"}}}
      }]}]
    }});
    let (mut batch, scan) = inspect_import(&doc.to_string(), true).unwrap();
    assert_eq!((scan.total, scan.unsupported), (4, 0));
    assert!(!batch.summary().contains("local-only"));
    assert_eq!(batch.take_local()["custom"], "local-only");
    assert!(!batch.collection.as_ref().unwrap().hooks.active());
    batch.enable_postman_events();
    let dir = Dir::new();
    let mut ws = Workspace::create(&dir.0, "导入").unwrap();
    ws.import(batch).unwrap();
    let ws = Workspace::open(&dir.0).unwrap();
    let item = ws.find("读").unwrap();
    assert_eq!(item.request.path, "https://{{base}}/api/graphql");
    assert!(!item.request.query[0].enabled);
    assert_eq!(item.request.mode, "json");
    assert!(item.request.body.contains(r#""variables":{"id":{{id}}}"#));
    let steps = wingapi_app::hooks::pipeline(&ws.manifest, item);
    assert!(steps.before.is_empty());
    assert_eq!(steps.after.len(), 3);
    for (step, expected) in steps.after.iter().zip(["collection", "folder", "request"]) {
        assert!(step.value.contains(expected));
    }
    assert!(
        !read_text(&dir.0.join("wingapi.yaml"))
            .unwrap()
            .contains("local-only")
    );
}

#[test]
fn postman_preview_is_bounded_and_reports_script_locations() {
    let doc = json!({"info":{"name":"预览"},"item":(0..500).map(|i|json!({
        "name":format!("接口{i}"),"request":"https://example.org",
        "event":[{"listen":"prerequest","script":{"exec":["// 检查位置","pm.execution.runRequest('a')"]}}]
    })).collect::<Vec<_>>()});
    let (b, r) = inspect_import(&doc.to_string(), true).unwrap();
    assert_eq!((r.total, r.unique, r.review), (500, 1, 500));
    let preview = b.preview(100);
    assert!(preview.contains("item[0] before 第 2 行"));
    assert!(!preview.contains("接口499"));
    assert_eq!(b.items.len(), 500);
    assert!(
        import(r#"{"info":{"schema":"https://example.org/v3.0/collection.json"},"item":[]}"#)
            .is_err()
    );
}

#[test]
fn project_variables_all_scopes_and_preserve_explicit_shared() {
    use wingapi_app::storage::{Storage, Store};
    let col = json!({"info":{"name":"本地"},"variable":[{"key":"base","value":"https://demo.example.org"},{"key":"token","value":"demo-token-999"}],"item":[{"name":"分组","variable":[{"key":"zone","value":"demo-zone"},{"key":"pin","type":"secret","value":"demo-pin"}],"item":[{"name":"读","request":{"method":"GET","url":"{{base}}/{{zone}}/{{lang}}"}}]}]});
    let env = json!({"name":"开发","values":[{"key":"lang","value":"demo-lang"},{"key":"custom","value":"demo-secret-987","type":"secret"}]});
    for storage in [Storage::Project, Storage::Shared] {
        let dir = Dir::new();
        let mut ws = Workspace::create(&dir.0, "测试").unwrap();
        let mut private = Context::default();
        let mut store = Store::new(&ws, &dir.0);
        for src in [&col, &env] {
            let mut batch = import(&src.to_string()).unwrap();
            private.local.overlay(storage.route(&mut batch));
            ws.import_variables(batch, storage == Storage::Shared)
                .unwrap();
        }
        store.save(private.local, |_, _| panic!()).unwrap();
        let mut ws = Workspace::open(&dir.0).unwrap();
        let mut m = ws.manifest.clone();
        m.name = "修改名称".into();
        ws.update(m).unwrap();
        let raw = read_text(&dir.0.join("wingapi.yaml")).unwrap();
        for v in [
            "demo-token-999",
            "demo-lang",
            "demo-secret-987",
            "demo-zone",
            "demo-pin",
            "demo.example.org",
        ] {
            assert_eq!(raw.contains(v), storage == Storage::Shared);
        }
        let ctx = Context {
            local: Store::new(&ws, &dir.0).load(|_| panic!()).unwrap(),
            environment: "开发".into(),
            ..Default::default()
        };
        let plan = prepare(&ws.manifest, ws.find("读").unwrap(), &ctx).unwrap();
        assert_eq!(
            plan.http.path,
            "https://demo.example.org/demo-zone/demo-lang"
        );
        assert_eq!(store.exists(), storage == Storage::Project);
        assert_ne!(
            wingapi_workspace::project::safe_manifest(&ws.manifest)
                .services
                .last()
                .unwrap()
                .variables["token"],
            "demo-token-999"
        );
    }
}

#[test]
fn project_variables_git_ignore_and_conflicts() {
    use std::process::Command;
    use wingapi_app::storage::Store;
    let dir = Dir::new();
    let ws = Workspace::create(&dir.0, "测试").unwrap();
    let git = |args: &[&str]| {
        Command::new("git")
            .current_dir(&dir.0)
            .args(args)
            .output()
            .unwrap()
    };
    assert!(git(&["init", "-q"]).status.success());
    let mut store = Store::new(&ws, &dir.0);
    let mut stale = store.clone();
    let mut local = wingapi_app::hooks::LocalValues::default();
    local.values.insert(
        String::new(),
        Vars::from([("token".into(), "fake-private".into())]),
    );
    let lock = store.prepare_dir().unwrap();
    assert!(store.save(local.clone(), |_, _| panic!()).is_err());
    assert!(!store.exists());
    drop(lock);
    store.save(local.clone(), |_, _| panic!()).unwrap();
    let file = format!(".wingapi-local/{}.json", ws.manifest.id);
    assert!(git(&["check-ignore", "-q", &file]).status.success());
    assert!(git(&["add", "."]).status.success());
    assert!(git(&["ls-files", "--", ".wingapi-local"]).stdout.is_empty());
    local
        .values
        .get_mut("")
        .unwrap()
        .insert("token".into(), "new-private".into());
    assert!(stale.save(local.clone(), |_, _| panic!()).is_err());
    assert!(git(&["add", "-f", &file]).status.success());
    assert!(store.save(local, |_, _| panic!()).is_err());
    assert!(
        read_text(&dir.0.join(&file))
            .unwrap()
            .contains("fake-private")
    );
}

#[test]
fn apifox_module_scopes_cases_and_quick_requests() {
    let raw = json!({
        "moduleSettings": [
            {"id":1,"name":"默认模块","moduleVariables":[{"name":"first","value":"private"}]},
            {"id":"2","name":"默认模块","moduleVariables":[{"name":"second","value":"private"}]}
        ],
        "apiCollection":[
            {"moduleId":1,"name":"根目录","items":[]},
            {"moduleId":2,"name":"根目录","items":[
                {"name":"提交","api":{"method":"post","path":"https://example.invalid/api/shelves",
                    "requestBody":{"type":"application/json"},
                    "cases":[{"name":"成功","path":"/shelves","requestBody":{"data":"{}"}}]}},
                {"name":"查询","api":{"method":"post","path":"/query",
                    "cases":[{"name":"成功","requestBody":{"type":"none"}}]}}
            ]}
        ],
        "requestCollection":[{"name":"根目录","items":[],"children":[
            {"name":"调试","items":[{"name":"独立请求","method":"get","path":"/ping",
                "parameters":{"query":[{"name":"page","value":"1"}]},
                "preProcessors":[{"type":"customScript","data":"let a = 1;"}]}]}
        ]}]
    });
    let batch = import_with_steps(&raw.to_string(), true).unwrap();
    assert!(batch.notes.iter().any(|s| s.contains("baseUrl")));
    let c = batch.collection.as_ref().unwrap();
    let folders = &c.folders;
    assert_eq!(folders["默认模块"].variables.len(), 1);
    assert_eq!(folders["默认模块"].variables["first"], "{{FIRST}}");
    assert_eq!(folders["默认模块 (2)"].variables["second"], "{{SECOND}}");
    let dir = Dir::new();
    let mut ws = Workspace::create(&dir.0, "测试").unwrap();
    ws.import(batch).unwrap();
    let mut ws = Workspace::open(&dir.0).unwrap();
    let quick = ws.find("独立请求").unwrap();
    assert_eq!(quick.folder, "快捷请求/调试");
    assert_eq!(quick.request.query[0].value, "1");
    assert_eq!(quick.hooks.before.len(), 1);
    assert!(!quick.hooks.active());
    let op = ws.find("提交").unwrap();
    assert_eq!(op.folder, "默认模块 (2)");
    assert_eq!(ws.items.iter().filter(|d| d.name == "成功").count(), 2);
    let case = ws
        .items
        .iter()
        .find(|d| d.operation_ref == op.id)
        .unwrap()
        .clone();
    assert_eq!(case.folder, op.folder);
    assert_eq!(case.request.mode, "json");
    let plan = prepare(&ws.manifest, &case, &Context::default()).unwrap();
    assert_eq!(plan.http.path, op.request.path);
    assert_eq!(plan.http.body, "{}");
    ws.save(&case).unwrap();
}

#[test]
fn postman_directory_converts_v3_resources_and_shelves() {
    let dir = Dir::new();
    let base = &dir.0;
    let store = |name: &str, text: &str| {
        let p = base.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    store(
        ".resources/definition.yaml",
        r#"
$kind: collection
name: Demo
variables:
  base: https://example.org
scripts:
  - type: http:beforeRequest
    code: pm.environment.set('k','demo')
"#,
    );
    store(
        "first.request.yaml",
        r#"
$kind: http-request
method: POST
url: "{{base}}/upload"
order: 1.5
body:
  type: json
  content: '{}'
auth:
  type: oauth2
  credentials:
    accessToken: "{{token}}"
"#,
    );
    store(
        "users/.resources/definition.yaml",
        "$kind: collection\norder: 1.25\n",
    );
    store(
        "users/get.request.yml",
        r#"
$kind: http-request
method: GET
url: "{{base}}/users?limit=3"
queryParams:
  limit: '3'
headers:
  X-Test: demo
"#,
    );
    store(
        "users/.resources/get.resources/examples/ok.example.yaml",
        "$kind: http-example\nresponse:\n  statusCode: 200\n  body:\n    type: json\n    content: '{}'\n",
    );
    let (mut b, r) = inspect_postman_directory(base, true).unwrap();
    assert_eq!(r.total, 1);
    assert_eq!(b.items.len(), 2);
    assert_eq!(b.items[0].folder, "users");
    assert_eq!(b.items[0].request.path, "{{base}}/users");
    assert_eq!(b.items[0].request.query[0].value, "3");
    assert_eq!(b.items[0].responses[0]["status"], 200);
    assert_eq!(b.items[1].request.auth.kind, "bearer");
    assert_eq!(b.items[1].request.mode, "json");
    assert!(!b.collection.as_ref().unwrap().hooks.active());
    b.enable_postman_events();
    assert!(b.collection.as_ref().unwrap().hooks.active());
    assert_eq!(
        wingapi_app::storage::Storage::Project
            .route(&mut b)
            .values
            .len(),
        1
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(base, base.join("loop")).unwrap();
        assert!(inspect_postman_directory(base, true).is_err());
    }
}

#[test]
fn apifox_import_switch_and_private_scopes() {
    use wingapi_app::storage::Storage;
    let raw = json!({
        "globalVariables":[{"variables":[{"name":"global","value":"fixture-global"}]}],
        "moduleSettings":[{"id":7,"name":"测试","moduleVariables":[{"name":"scope","value":"fixture-module"}]}],
        "apiCollection":[{"name":"根目录","moduleId":7,"items":[
            {"name":"请求","api":{"method":"get","path":"/{{scope}}/{{global}}/{{foo}}"}}]}],
        "environments":[
            {"name":"测试","baseUrl":"https://example.invalid","variables":[{"name":"foo","type":"secret","value":"fixture-one"}]},
            {"name":"备用","variables":[{"name":"foo","type":"secret","value":"fixture-two"}]}
        ]
    }).to_string();
    let only_postman = ImportFormats {
        apifox: false,
        postman: true,
    };
    let only_apifox = ImportFormats {
        apifox: true,
        postman: false,
    };
    assert!(
        inspect_import_enabled(&raw, true, only_postman)
            .err()
            .unwrap()
            .contains("Apifox")
    );
    assert!(inspect_import_enabled(r#"{"item":[]}"#, false, only_apifox).is_err());
    assert!(inspect_import_enabled(r#"{"item":[]}"#, false, only_postman).is_ok());
    for mode in [
        Storage::Project,
        Storage::Keychain,
        Storage::Shared,
        Storage::Template,
    ] {
        let (mut b, _) = inspect_import_enabled(&raw, true, only_apifox).unwrap();
        assert!(!b.preview(200).contains("fixture-"));
        assert_eq!(b.variable_count(), 5);
        let local = mode.route(&mut b);
        let dir = Dir::new();
        let mut ws = Workspace::create(&dir.0, "测试").unwrap();
        ws.import_variables(b, mode == Storage::Shared).unwrap();
        let ws = Workspace::open(&dir.0).unwrap();
        let manifest = fs::read_to_string(dir.0.join("wingapi.yaml")).unwrap();
        assert_eq!(manifest.contains("fixture-"), mode == Storage::Shared);
        assert_eq!(!local.keychain.is_empty(), mode == Storage::Keychain);
        let ctx = Context {
            local,
            environment: "测试".into(),
            ..Default::default()
        };
        let plan = prepare(&ws.manifest, ws.find("请求").unwrap(), &ctx);
        if mode == Storage::Template {
            assert!(plan.is_err());
        } else {
            assert_eq!(
                plan.unwrap().http.path,
                "https://example.invalid/fixture-module/fixture-global/fixture-one"
            );
        }
    }
}

#[test]
fn apifox_quick_only_and_builtin_formats() {
    let quick = r#"{"apifoxProject":"1.0","requestCollection":[{"name":"根目录","items":[{"name":"探测","method":"get","path":"/ping"}]}]}"#;
    let off = ImportFormats {
        postman: false,
        apifox: false,
    };
    assert!(inspect_import_enabled(quick, false, off).is_err());
    assert_eq!(import(quick).unwrap().items[0].folder, "快捷请求");
    for doc in [
        r#"{"openapi":"3.0.0","paths":{}}"#,
        "curl https://example.invalid",
    ] {
        assert!(inspect_import_enabled(doc, false, off).is_ok());
    }
}

#[test]
#[ignore = "使用当前用户的系统凭据库，测试结束后删除独立的临时条目"]
fn native_vault_round_trip() {
    use wingapi_app::postman::vault::access;
    struct Temporary(String);
    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = access(&self.0, "token", "unset", None);
        }
    }
    let project = Temporary(id("wingapi_vault_test"));
    let key = &project.0;
    assert!(access(key, "token", "get", None).unwrap().is_none());
    for value in ["sample-only", "替换后的示例"] {
        access(key, "token", "set", Some(value)).unwrap();
        assert_eq!(
            access(key, "token", "get", None).unwrap().as_deref(),
            Some(value)
        );
        assert!(access(key, "TOKEN", "get", None).unwrap().is_none());
        assert!(
            access(&id("other"), "token", "get", None)
                .unwrap()
                .is_none()
        );
    }
    access(key, "token", "unset", None).unwrap();
    assert!(access(key, "token", "get", None).unwrap().is_none());
}
