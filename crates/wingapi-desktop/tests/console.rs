use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn console_batches_are_bounded_and_isolated() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wingapi-desktop"))
        .arg("--wingapi-js-session")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut send = |prefix: &str, source: &str| {
        if prefix == "@" {
            writeln!(input, "@reset").unwrap();
        } else {
            let payload = json!({"source":source,"vars":{},"env":{},"globals":{},"collection":{},
                "request":{"headers":[],"query":[],"method":"GET","url":"http://localhost/","body":""}});
            writeln!(input, "{prefix}{payload}").unwrap();
        }
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        line.trim_end().to_string()
    };
    let batch = |s: &str| {
        let (entries, result) = s.strip_prefix('+').unwrap().split_once('\t').unwrap();
        let data: Value = serde_json::from_str(entries).unwrap();
        (data, result.to_owned())
    };
    assert!(send("+", "pm.variables.set('a', 1)").starts_with('='));
    let (log, result) = batch(&send(
        "",
        r#"
        let hit = false;
        const obj = {leaves: 42, get value(){hit = true}, toJSON(){hit = true}};
        obj.self = obj;
        console.log("书单", obj);
        console.warn([1,2,3]);
        console.debug(null, undefined);
        console.info("中文");
        console.error("error");
        if (hit) throw Error();
    "#,
    ));
    assert!(result.starts_with('='));
    assert!(log[0][0].as_str().unwrap().contains("leaves: 42"));
    assert_eq!(log[0][1], "WARN  [1, 2, 3]");
    assert_eq!(log[0][2], "DEBUG  null undefined");
    assert_eq!(log[0][3], "INFO  中文");
    assert_eq!(log[0][4], "ERROR  error");
    let (log, result) = batch(&send(
        "",
        "for(let i=0;i<10000;i++) console.log(i); pm.test('ok',()=>{});",
    ));
    assert_eq!(log[0].as_array().unwrap().len(), 195);
    assert_eq!(log[1], true);
    assert!(result.contains("ok"));
    assert_eq!(send("@", ""), "@ready");
    assert!(!send("", "console.log('disabled')").contains("disabled"));
    assert_eq!(send("@", ""), "@ready");
    let (log, _) = batch(&send(
        "+",
        "const s='中文🚀'.repeat(10000);for(let i=0;i<100;i++)console.log(s);",
    ));
    let sizes = log[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().len());
    assert!(sizes.clone().all(|size| size <= 4096));
    assert!(sizes.sum::<usize>() <= 65536);
    assert_eq!(log[1], true);
    assert_eq!(send("@", ""), "@ready");
    let (log, result) = batch(&send(
        "+",
        "console.warn('before'); pm.expect(1).to.equal(2)",
    ));
    assert_eq!(result, "!脚本断言失败");
    assert_eq!(log[0][0], "WARN  before");
    drop(input);
    assert!(child.wait().unwrap().success());
}
