//! 前台执行完成后向标准输出写一份报告。格式由 CLI 选择，MCP 始终返回协议消息。
use serde_json::{Value, json};
use std::io::{self, Write};

fn xml(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn render(out: &mut impl Write, data: &mut Value, format: &str) -> io::Result<()> {
    if format == "json" || format.is_empty() {
        return writeln!(out, "{data}");
    }
    let list = data.as_object_mut().and_then(|o| o.remove("items"));
    let rows = list
        .as_ref()
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(data));
    if format == "ndjson" {
        for row in rows {
            writeln!(
                out,
                "{}",
                json!({"event":"result","runId":data["runId"],"data":row})
            )?;
        }
        return writeln!(out, "{}", json!({"event":"summary","data":data}));
    }
    let failed = |r: &Value| {
        r["state"] != "completed"
            || r["assertions"]["failed"].as_u64().unwrap_or(0) > 0
            || list.is_some()
                && r["httpStatus"].as_u64().is_some_and(|n| n >= 400)
                && r["expectedStatus"] != true
    };
    let skipped = data["skipped"].as_u64().unwrap_or(0);
    let failures = rows.iter().filter(|r| failed(r)).count();
    writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#)?;
    writeln!(
        out,
        r#"<testsuite name="WingApi" tests="{}" failures="{failures}" skipped="{skipped}">"#,
        rows.len() as u64 + skipped
    )?;
    for (i, row) in rows.iter().enumerate() {
        let name = xml(row["id"].as_str().unwrap_or("run"));
        let time = row["elapsedMs"].as_f64().unwrap_or(0.) / 1000.;
        write!(
            out,
            r#"<testcase classname="WingApi" name="{} {name}" time="{time:.6}">"#,
            i + 1
        )?;
        if failed(row) {
            let code = row["code"]
                .as_str()
                .or_else(|| row["error"]["code"].as_str())
                .unwrap_or("CHECK_FAILED");
            write!(
                out,
                r#"<failure message="{}" type="WingApi">HTTP {} / failed checks {}</failure>"#,
                xml(code),
                row["httpStatus"],
                row["assertions"]["failed"]
            )?;
        }
        writeln!(out, "</testcase>")?;
    }
    for i in 0..skipped {
        writeln!(
            out,
            r#"<testcase classname="WingApi" name="{}"><skipped/></testcase>"#,
            rows.len() as u64 + i + 1
        )?;
    }
    writeln!(out, "</testsuite>")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_keep_order_failures_and_skips() {
        let data = json!({"runId":"abc","state":"failed","skipped":1,"items":[
            {"id":"a","state":"completed","httpStatus":200},
            {"id":"b&<","state":"completed","httpStatus":503},
            {"id":"c","state":"completed","httpStatus":404,"expectedStatus":true},
            {"id":"d","state":"completed","httpStatus":401,"expectedStatus":true,"assertions":{"failed":1}}
        ]});
        let mut out = Vec::new();
        render(&mut out, &mut data.clone(), "ndjson").unwrap();
        let rows: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(rows[0]["data"]["id"], "a");
        assert_eq!(rows[1]["data"]["httpStatus"], 503);
        assert_eq!(rows[4]["event"], "summary");
        let mut out = Vec::new();
        render(&mut out, &mut data.clone(), "junit").unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains(r#"tests="5" failures="2" skipped="1""#));
        assert!(s.contains("b&amp;&lt;") && s.contains("<skipped/>"));
    }
}
