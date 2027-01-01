//! 桌面、CLI 和 MCP 共用 JSON Pointer 路径与文本行对比。第 501 项只用于提示截断。
use serde_json::{Value, json};
#[derive(serde::Serialize)]
pub struct Change {
    pub path: String,
    pub before: String,
    pub after: String,
}
pub fn compare(
    previous_raw: &str,
    previous: Option<&Value>,
    raw: &str,
    value: Option<&Value>,
    ignore: bool,
) -> Vec<Change> {
    fn token(k: &str) -> String {
        k.replace('~', "~0").replace('/', "~1")
    }
    fn short(s: &str) -> String {
        if s.len() <= 512 {
            s.to_string()
        } else {
            format!("{}…", &s[..s.floor_char_boundary(512)])
        }
    }
    fn walk(path: &str, a: Option<&Value>, b: Option<&Value>, ignore: bool, out: &mut Vec<Change>) {
        if out.len() >= 501 {
            return;
        }
        match (a, b) {
            (Some(Value::Object(x)), Some(Value::Object(y))) => {
                for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                    if ignore && matches!(k.as_str(), "timestamp" | "traceId") {
                        continue;
                    }
                    walk(
                        &format!("{path}/{}", token(k)),
                        x.get(k),
                        y.get(k),
                        ignore,
                        out,
                    );
                    if out.len() > 500 {
                        break;
                    }
                }
            }
            (Some(Value::Array(x)), Some(Value::Array(y))) => {
                for i in 0..x.len().max(y.len()) {
                    walk(&format!("{path}/{i}"), x.get(i), y.get(i), ignore, out);
                    if out.len() > 500 {
                        break;
                    }
                }
            }
            _ if a != b => {
                let show = |v: Option<&Value>| v.map_or("—".into(), |v| short(&v.to_string()));
                out.push(Change {
                    path: if path.is_empty() {
                        "$".into()
                    } else {
                        short(path)
                    },
                    before: show(a),
                    after: show(b),
                });
            }
            _ => {}
        }
    }
    let mut out = vec![];
    if let (Some(a), Some(b)) = (previous, value) {
        walk("", Some(a), Some(b), ignore, &mut out);
    } else {
        let mut a = previous_raw.split('\n');
        let mut b = raw.split('\n');
        for i in 1.. {
            let (x, y) = (a.next(), b.next());
            if x.is_none() && y.is_none() {
                break;
            }
            if x != y {
                out.push(Change {
                    path: format!("#{i}"),
                    before: short(x.unwrap_or("—")),
                    after: short(y.unwrap_or("—")),
                });
            }
            if out.len() > 500 {
                break;
            }
        }
    }
    out
}

pub fn report(before: &str, after: &str, ignore: bool) -> Value {
    let a = crate::api::body_json(before);
    let b = crate::api::body_json(after);
    let mut changes = compare(before, a.as_ref(), after, b.as_ref(), ignore);
    let truncated = changes.len() > 500;
    changes.truncate(500);
    json!({"kind":if a.is_some() && b.is_some() {"json"} else {"text"}, "changes": changes,"truncated":truncated})
}
