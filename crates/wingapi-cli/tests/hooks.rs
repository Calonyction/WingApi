use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    time::{Duration, Instant},
};
use wingapi_app::api::*;

struct Temp(std::path::PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn script(src: &str) -> Step {
    Step {
        kind: "script".into(),
        value: src.into(),
        ..Step::default()
    }
}
#[test]
fn js_worker_is_opt_in_and_bounded() {
    let dir = Temp(std::env::temp_dir().join(id("wingapi_scripts")));
    let mut ws = Workspace::create(&dir.0, "脚本测试").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut item = Item::new(
        "脚本",
        "POST",
        &format!("http://{}/login", listener.local_addr().unwrap()),
    );
    item.service = ws.manifest.services[0].id.clone();
    item.request.mode = "json".into();
    item.request.body = r#"{"page":{{page}}}"#.into();
    item.hooks.before.push(script(r#"
        if (typeof process!=="undefined" || typeof fetch!=="undefined" || typeof std!=="undefined") throw Error();
        const mac = require("crypto-js").HmacSHA256("The quick brown fox jumps over the lazy dog","key").toString();
        pm.collectionVariables.set("page","42");
        pm.request.headers.upsert({key:"X-Sign", value:mac});
        pm.request.url.query.add({key:"limit",value:"2"});
    "#));
    item.hooks.after.push(script(
        r#"
        pm.test("集合变量", () => pm.expect(pm.collectionVariables.get("page")).to.eql("42"));
        pm.test("HTTP", () => pm.response.to.have.status(200));
        pm.test("业务码", () => pm.expect(pm.response.json().code).to.eql(0));
        pm.environment.set("token",pm.response.json().token);
    "#,
    ));
    item.hooks.after.push(Step {
        kind: "assert".into(),
        target: "header.X-Token".into(),
        op: "eq".into(),
        value: "{{token}}".into(),
        ..Step::default()
    });
    ws.save(&item).unwrap();
    let cli = |cmd: &str, allow: bool| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_wingapi"));
        c.arg("--project").arg(&dir.0).arg(cmd).arg(&item.id);
        if allow {
            c.arg("--allow-scripts");
        }
        c.output().unwrap()
    };
    for cmd in ["preview", "send"] {
        let refused = cli(cmd, false);
        assert!(!refused.status.success());
        assert!(listener.accept().is_err());
    }
    let server = std::thread::spawn(move || {
        let start = Instant::now();
        let mut conn = loop {
            if let Ok((stream, _)) = listener.accept() {
                break stream;
            }
            if start.elapsed() > Duration::from_secs(10) {
                return String::new();
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        conn.set_nonblocking(false).unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0u8; 4096];
        let mut data = String::new();
        while !data.contains(r#"{"page":42}"#) && data.len() < 16384 {
            let n = conn.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            data.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        let body = json!({"token":"test-token-only","code":0}).to_string();
        write!(conn,"HTTP/1.1 200 OK\r\nX-Token: test-token-only\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        data
    });
    let out = cli("send", true);
    assert!(out.status.success(), "{out:?}");
    let wire = server.join().unwrap().to_lowercase();
    assert!(wire.contains("post /login?limit=2"));
    assert!(
        wire.contains("x-sign: f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8")
    );
    assert!(!String::from_utf8_lossy(&out.stdout).contains("test-token-only"));
    item.hooks.before[0] = script("while(true){}");
    ws.save(&item).unwrap();
    let start = Instant::now();
    let out = cli("send", true);
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("超时"),
        "{out:?}"
    );
    assert!(start.elapsed() < Duration::from_secs(7));
}
#[test]
fn script_origin_timing_and_request_scope() {
    let dir = Temp(std::env::temp_dir().join(id("wingapi_callback")));
    let mut ws = Workspace::create(&dir.0, "授权测试").unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", server.local_addr().unwrap());
    let mut it = Item::new("步骤", "POST", &format!("{origin}/main"));
    it.service = ws.manifest.services[0].id.clone();
    it.request.mode = "json".into();
    it.request.body = r#"{"value":"{{v}}"}"#.into();
    let mut later = script(
        r#"
        if (JSON.parse(pm.request.body.raw).value !== "ok") throw Error();
        pm.request.headers.upsert({key:"X-Step",value:sharedMethod("callback")});
        const time = require("moment").utc("2024-02-29").format("YYYYMMDD");
        if (time !== "20240229") throw Error();
        const CryptoJS = require("crypto-js");
        if(CryptoJS.enc.Hex.parse("6869").toString(CryptoJS.enc.Base64)!=="aGk=")throw Error();
    "#,
    );
    later.timing = "presend".into();
    it.hooks.before.push(later);
    it.hooks.before.push(script(&format!(
        r#"
        if (typeof sharedMethod !== "undefined") throw Error();
        globalThis.sharedMethod = v=>v.toUpperCase();
        pm.sendRequest("{origin}/child", (err, res) => {{
          if(err) throw err;
          pm.variables.set("v", res.json().message);
        }});
    "#
    )));
    it.hooks.after.push(script(r#"
        const result=await pm.sendRequest({method:"GET", url:pm.request.url.toString().replace("/main","/child2")});
        pm.test("回调",()=>pm.expect(result.stream.toString()).to.equal("child2"));
        pm.test("主请求",()=>pm.response.to.have.status(200));
        pm.test("作用域",()=>pm.expect(sharedMethod(pm.variables.get('v'))).to.equal("OK"));
    "#));
    ws.save(&it).unwrap();
    let call = |allow: bool| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_wingapi"));
        c.arg("--project")
            .arg(&dir.0)
            .arg("send")
            .arg(&it.id)
            .arg("--allow-scripts");
        if allow {
            c.arg("--allow-script-origin").arg(&origin);
        }
        c.output().unwrap()
    };
    let blocked = call(false);
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("来源未授权"));
    assert!(server.accept().is_err());
    let handler = std::thread::spawn(move || {
        let start = Instant::now();
        for (target, body) in [
            ("GET /child ", r#"{"message":"ok"}"#),
            ("POST /main ", "{}"),
            ("GET /child2 ", "child2"),
        ] {
            let mut stream = loop {
                if let Ok((conn, _)) = server.accept() {
                    break conn;
                }
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(4));
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = String::new();
            while !request.contains("\r\n\r\n")
                || (target == "POST /main " && !request.contains(r#"{"value":"ok"}"#))
            {
                let mut buf = [0; 4096];
                let n = stream.read(&mut buf).unwrap();
                assert!(n != 0 && request.len() < 16384);
                request.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            assert!(request.starts_with(target));
            if target == "POST /main " {
                assert!(request.to_lowercase().contains("x-step: callback"))
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        }
    });
    let out = call(true);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()["failures"],
        json!([])
    );
    handler.join().unwrap();
}

#[test]
fn form_signing_preserves_uploads_and_rejects_external_programs() {
    let dir = Temp(std::env::temp_dir().join(id("wingapi_forms")));
    let mut ws = Workspace::create(&dir.0, "表单").unwrap();
    let mut it = Item::new("表单", "POST", "http://127.0.0.1:9/unused");
    it.service = ws.manifest.services[0].id.clone();
    it.request.mode = "multipart".into();
    let mut file = Field::new("upload", "/not-a-real-file");
    file.kind = "file".into();
    it.request.parts = vec![Field::new("param", "a"), file];
    it.hooks.before.push(script(
        r#"
        if(pm.request.body.mode!=="formdata") throw Error();
        const fields=pm.request.body.formdata;
        if(fields.find(p=>p.key==="upload")) throw Error();
        fields.find(p=>p.key==="param").value="b";
        fields.append("sign",Buffer.from("6869","hex").toString("base64"));
    "#,
    ));
    it.hooks.before.push(script(
        r#"
        const fields=pm.request.body.formdata;
        if(fields.get("param")!=="b" || fields.get("sign")!=="aGk=") throw Error();
        await pm.executeAsync("test.jar",[],{className:"Demo",method:"example"});
    "#,
    ));
    ws.save(&it).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_wingapi"))
        .arg("--project")
        .arg(&dir.0)
        .arg("send")
        .arg(&it.id)
        .arg("--allow-scripts")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("不支持调用外部程序"),
        "{out:?}"
    );
}
#[test]
fn legacy_crypto_works_without_host_or_external_programs() {
    use std::process::Stdio;
    let input = json!({
        "source": r#"
            const C = require("crypto-js");
            const key = "0123456789abcdef", iv = "9876543210abcdef", text = "离线验证2";
            const legacy = await pm.executeAsync("AesAndSign.jar", [text,key,iv], {
                className:"utils.AesUtils",method:"encrypt",paramTypes:["String","String","String"]
            });
            if (legacy !== "_4DBAZQAZphga4eyYpWjUw==") throw Error();
            const raw = C.enc.Utf8.parse(key), options = {iv:C.enc.Utf8.parse(iv)};
            const encrypted = C.AES.encrypt(text, raw, options);
            if (encrypted.toString() !== "/4DBAZQAZphga4eyYpWjUw==") throw Error();
            if (C.AES.decrypt(encrypted, raw, options).toString(C.enc.Utf8) !== text) throw Error();
            const salted = C.AES.encrypt(text, "test").toString();
            if (C.AES.decrypt(salted, "test").toString(C.enc.Utf8) !== text) throw Error();
            if (C.SHA256("abc").toString() !== "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad") throw Error();
            pm.sendRequest("https://joolfe.github.io/postman-util-lib/dist/bundle.js", (err,res)=>{
                if (err) throw err;
                (new Function(res.text()))();
                if (pmlib.rs.KJUR.crypto !== require("jsrsasign").crypto) throw Error();
                pm.variables.set("status","ok");
            });
        "#,
        "env": {}, "globals": {}, "collection": {}, "vars": {},
        "request": {"method":"POST","url":"https://example.invalid","body":"","headers":[],"query":[]}
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_wingapi"))
        .arg("--wingapi-js-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), &input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["writes"][0]["value"], "ok");
}

#[test]
fn reused_process_drops_runtime_and_pending_state() {
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_wingapi"))
        .arg("--wingapi-js-session")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let payload = |source: &str| {
        json!({"name":"探针","source":source,"env":{},"vars":{},"globals":{},"collection":{},
        "request":{"headers":[],"query":[],"parts":[],"method":"GET","url":"http://localhost/","body":""}})
    };
    for _ in 0..3 {
        writeln!(
            input,
            "{}",
            payload(
                r#"
           if(globalThis.marker || ({}).residue || require("crypto-js").extra) throw Error();
           globalThis.marker=pm.info.requestName;
           Object.prototype.residue="yes";
           require("crypto-js").extra="yes";
        "#
            )
        )
        .unwrap();
        writeln!(
            input,
            "{}",
            payload(
                r#"
           pm.expect(globalThis.marker).to.equal("探针");
           pm.expect(({}).residue).to.equal("yes");
           pm.expect(require("crypto-js").extra).to.equal("yes");
           pm.expect(200).to.be.within(200,299);
        "#
            )
        )
        .unwrap();
        writeln!(input, "@reset").unwrap();
    }
    writeln!(input, "{}", payload("pm.expect(500).to.be.within(200,299)")).unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 10, "{text}");
    for set in lines.as_chunks::<3>().0 {
        assert!(set[0].starts_with('=') && set[1].starts_with('='));
        assert_eq!(set[2], "@ready");
    }
    assert_eq!(lines[9], "!脚本断言失败");
}

#[test]
fn postman_web_crypto_and_visualizer_use_only_builtin_apis() {
    use std::process::Stdio;
    let payload = json!({
        "name":"示例","source":r#"
        const u=new TextEncoder(), d=new TextDecoder(), text="离线验证2";
        const a={name:"AES-CBC",iv:u.encode("9876543210abcdef")};
        const raw=u.encode("_0123456789abcdef!").subarray(1,17);
        const key=await crypto.subtle.importKey("raw",raw,a,false,["encrypt","decrypt"]);
        const enc=await crypto.subtle.encrypt(a,key,u.encode(text));
        pm.expect(Buffer.from(enc).toString("base64")).to.equal("/4DBAZQAZphga4eyYpWjUw==");
        pm.expect(d.decode(await crypto.subtle.decrypt(a,key,enc))).to.equal(text);
        const hash=await crypto.subtle.digest("SHA-256",u.encode("abc"));
        pm.expect(Buffer.from(hash).toString("hex")).to.equal("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        const mac=await crypto.subtle.importKey("raw",raw,{name:"HMAC",hash:"SHA-256"},false,["sign","verify"]);
        const sig=await crypto.subtle.sign("HMAC",mac,raw);
        pm.expect(await crypto.subtle.verify("HMAC",mac,sig,raw)).to.equal(true);
        pm.expect(await crypto.subtle.verify("HMAC",mac,sig,enc)).to.equal(false);
        let blocked=0;
        try { await crypto.subtle.encrypt(a,mac,raw) } catch(e){blocked++}
        try { await crypto.subtle.importKey("raw",raw,"AES-GCM",false,["encrypt"]) } catch(e){blocked++}
        pm.expect(blocked).to.equal(2);
        pm.expect(pm.iterationData.get("n")).to.equal("2");
        pm.test.skip("跳过",()=>{throw Error()});
        pm.visualizer.set("<script>throw Error()</script>",{text,ok:true});
        "#,
        "vars":{},"iteration":{"n":"2"},"env":{},"globals":{},"collection":{},
        "request":{"method":"GET","url":"https://example.invalid","body":"","headers":[],"query":[]}
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_wingapi"))
        .arg("--wingapi-js-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), &payload).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let text = result["visual"].as_str().unwrap();
    assert!(text.contains("离线验证2") && !text.contains("script"));
}

#[test]
fn postman_runner_data_nested_modules_and_order() {
    let dir = Temp(std::env::temp_dir().join(id("pm_suite")));
    let mut ws = Workspace::create(&dir.0, "集合运行").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_wingapi"))
            .env("WINGAPI_STATE_DIR", dir.0.join("state"))
            .current_dir(&dir.0)
            .args(args)
            .output()
            .unwrap()
    };
    std::fs::write(dir.0.join("demo.js"), "module.exports={twice:n=>n*2};").unwrap();
    assert!(
        cli(&["packages", "install", "demo@1.0.0", "--file", "demo.js"])
            .status
            .success()
    );
    assert!(
        !cli(&[
            "packages",
            "install",
            "../escape@1.0.0",
            "--file",
            "demo.js"
        ])
        .status
        .success()
    );
    let event = |listen: &str, src: &str| json!([{"listen":listen,"script":{"exec":src}}]);
    let source = json!({"info":{"name":"Batch"},"item":[
        {"name":"start","request":format!("{origin}/start"),"event":event("test",r#"
            const mod=pm.require("npm:demo@1.0.0");
            pm.expect(mod.twice(pm.info.iterationCount)).to.equal(4);
            pm.environment.set("shelf",pm.iterationData.get("n"));
            pm.execution.setNextRequest("skip");
        "#)},
        {"name":"not-called","request":format!("{origin}/forbidden")},
        {"name":"skip","request":format!("{origin}/skip"),"event":event("prerequest","pm.execution.skipRequest();throw Error();")},
        {"name":"done","request":format!("{origin}/finish/{{{{shelf}}}}"),"event":event("prerequest",r#"
            let res=await pm.execution.runRequest("sub-id",{variables:{v:"sample"}});
            pm.expect(res.code).to.equal(200);pm.execution.setNextRequest(null);
        "#)},
        {"name":"sub","id":"sub-id","request":format!("{origin}/sub/{{{{v}}}}")}
    ]});
    let mut b = import_with_steps(&source.to_string(), true).unwrap();
    b.enable_postman_events();
    ws.import(b).unwrap();
    std::fs::write(
        dir.0.join("rows.csv"),
        "n,note\r\n1,\"a,b\"\r\n2,\"two\nlines\"\"!\"\r\n",
    )
    .unwrap();
    std::fs::write(dir.0.join("rows.json"), r#"[{"n":1},{"n":"2"}]"#).unwrap();
    let args = [
        "postman-run",
        "Batch",
        "--allow-scripts",
        "--allow-origin",
        &origin,
        "--data",
    ];
    assert!(
        !cli(&[
            "postman-run",
            "Batch",
            "--allow-origin",
            "http://127.0.0.1:1",
            "--allow-scripts"
        ])
        .status
        .success()
    );
    let server = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let start = Instant::now();
        let mut paths = Vec::new();
        while paths.len() < 12 && start.elapsed() < Duration::from_secs(20) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(3));
                continue;
            };
            // macOS 上新连接可能继承监听套接字的非阻塞模式，等完整请求头到达后再断言。
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut buf = [0; 4096];
            let mut n = 0;
            while !buf[..n].ends_with(b"\r\n\r\n") {
                let size = stream.read(&mut buf[n..]).unwrap();
                assert!(size > 0);
                n += size;
            }
            paths.push(
                String::from_utf8_lossy(&buf[..n])
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_owned(),
            );
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .unwrap();
        }
        paths
    });
    for file in ["rows.csv", "rows.json"] {
        let mut params = args.to_vec();
        params.push(file);
        let out = cli(&params);
        assert!(out.status.success(), "{:?}", out);
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["summary"]["sent"], 4);
        assert_eq!(v["summary"]["skipped"], 2);
    }
    let expected = [
        "/start",
        "/sub/sample",
        "/finish/1",
        "/start",
        "/sub/sample",
        "/finish/2",
    ];
    assert_eq!(server.join().unwrap(), expected.repeat(2));
    assert!(cli(&["packages", "remove", "demo@1.0.0"]).status.success());
}
