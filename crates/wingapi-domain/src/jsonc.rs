//! JSON 请求正文按原文字节范围处理，编辑器、脱敏和实际发送共用同一套注释规则。
use super::{Result, mask, secret};
use std::borrow::Cow;

pub struct Token<'a> {
    pub start: usize,
    pub text: &'a str,
    pub comment: bool,
}

impl Token<'_> {
    pub fn end(&self) -> usize {
        self.start + self.text.len()
    }
}

/// 编辑器逐行调用时传入上一行的块注释状态，其他调用方可以直接传入整段正文。
pub fn tokens<'a>(body: &'a str, block: &mut bool) -> impl Iterator<Item = Token<'a>> {
    let mut rest = body;
    std::iter::from_fn(move || {
        if !*block {
            rest = rest.trim_start();
        }
        let first = *rest.as_bytes().first()?;
        let start = body.len() - rest.len();
        let comment = *block || rest.starts_with("//") || rest.starts_with("/*");
        let len = if *block || rest.starts_with("/*") {
            let offset = if *block { 0 } else { 2 };
            let close = rest[offset..].find("*/");
            *block = close.is_none();
            close.map_or(rest.len(), |i| i + offset + 2)
        } else if rest.starts_with("//") {
            rest.find(['\r', '\n']).unwrap_or(rest.len())
        } else if first == b'"' {
            let mut bytes = rest.bytes().enumerate().skip(1);
            let mut end = rest.len();
            while let Some((i, b)) = bytes.next() {
                match b {
                    b'\\' => {
                        bytes.next();
                    }
                    b'"' | b'\r' | b'\n' => {
                        end = i + 1;
                        break;
                    }
                    _ => {}
                }
            }
            end
        } else if rest.starts_with("{{") {
            rest.find("}}").map_or(1, |i| i + 2)
        } else if matches!(first, b'{' | b'}' | b'[' | b']' | b':' | b',' | b'/') {
            1
        } else {
            rest.find([
                ' ', '\t', '\r', '\n', '{', '}', '[', ']', ':', ',', '"', '/',
            ])
            .unwrap_or(rest.len())
        };
        let (text, tail) = rest.split_at(len);
        rest = tail;
        Some(Token {
            start,
            text,
            comment,
        })
    })
}

/// 无注释时返回原文，避免改变普通 JSON 的字节内容和签名。
pub fn strip(body: &str) -> Result<Cow<'_, str>> {
    if !body.contains("//") && !body.contains("/*") {
        return Ok(Cow::Borrowed(body));
    }
    let mut out = String::new();
    let mut end = 0;
    let mut comma = None;
    let mut block = false;
    for t in tokens(body, &mut block) {
        if t.comment {
            out.push_str(&body[end..t.start]);
            end = t.end();
            // 避免块注释两边的数字或单词拼成另一个值。
            if t.text.starts_with("/*") {
                out.push(' ');
            }
        } else {
            if matches!(t.text, "}" | "]")
                && let Some(i) = comma
                && i < out.len()
            {
                // 注释掉最后一个字段时，去掉它前面留下的逗号。
                out.remove(i);
            }
            comma = (t.text == ",").then_some(out.len() + t.start - end);
        }
    }
    if block {
        return Err("JSON 块注释缺少结束标记 */".into());
    }
    if end == 0 {
        return Ok(Cow::Borrowed(body));
    }
    out.push_str(&body[end..]);
    Ok(Cow::Owned(out))
}

// 语法检查时临时替代未展开的变量，原文和实际发送值不受影响。
fn validate(body: &str) -> Result<()> {
    let mut check = String::new();
    let mut end = 0;
    if body.contains("{{") {
        for t in tokens(body, &mut false) {
            if t.text.starts_with("{{") && t.text.ends_with("}}") {
                check.push_str(&body[end..t.start]);
                check.push_str("null");
                end = t.end();
            }
        }
    }
    let input = if end == 0 {
        body
    } else {
        check.push_str(&body[end..]);
        &check
    };
    serde_json::from_str::<serde_json::Value>(input)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn valid(body: &str) -> bool {
    strip(body).and_then(|text| validate(&text)).is_ok()
}

pub fn pretty(body: &str) -> Result<String> {
    let clean = strip(body)?;
    if matches!(clean, Cow::Borrowed(_)) && !body.contains("{{") {
        let json: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
        return serde_json::to_string_pretty(&json).map_err(|e| e.to_string());
    }
    validate(&clean)?;
    let mut out = String::with_capacity(body.len());
    let mut depth = 0usize;
    let mut prev = "";
    let mut end = 0;
    for t in tokens(body, &mut false) {
        let close = matches!(t.text, "}" | "]");
        if close {
            depth = depth.saturating_sub(1);
        }
        let open = matches!(prev, "{" | "[");
        let newline = if prev.starts_with("//") {
            true
        } else if t.comment {
            open || body[end..t.start].contains(['\n', '\r'])
        } else if prev.starts_with("/*") {
            close || prev.contains(['\n', '\r']) || body[end..t.start].contains(['\n', '\r'])
        } else {
            prev == "," || (open && !close) || (close && !open)
        };
        if !out.is_empty() {
            if newline {
                out.push('\n');
                out.extend(std::iter::repeat_n(' ', depth * 2));
            } else if t.comment
                || prev == ":"
                || (prev.starts_with("/*") && !matches!(t.text, "," | ":"))
            {
                out.push(' ');
            }
        }
        out.push_str(t.text);
        if matches!(t.text, "{" | "[") {
            depth += 1;
        }
        prev = t.text;
        end = t.end();
    }
    Ok(out)
}

/// 直接替换敏感字段的值，避免序列化整个对象时丢失注释与变量。
pub(super) fn redact(body: &str) -> String {
    let mut block = false;
    let mut it = tokens(body, &mut block).filter(|t| !t.comment).peekable();
    let mut out = String::new();
    let mut end = 0;
    while let Some(key) = it.next() {
        if !key.text.starts_with('"') || !it.peek().is_some_and(|v| v.text == ":") {
            continue;
        }
        it.next();
        let Ok(name) = serde_json::from_str::<String>(key.text) else {
            continue;
        };
        if !secret(&name) {
            continue;
        }
        let Some(value) = it.next() else { break };
        if value.text.starts_with("{{") || matches!(value.text, "}" | "]" | ",") {
            continue;
        }
        let original = serde_json::from_str::<String>(value.text).unwrap_or_else(|_| "x".into());
        let mut safe = original.clone();
        mask(&name, &mut safe);
        if original == safe {
            continue;
        }
        out.push_str(&body[end..value.start]);
        out.push_str(&serde_json::Value::String(safe).to_string());
        end = value.end();
        if matches!(value.text, "{" | "[") {
            let mut depth = 1;
            for child in it.by_ref() {
                end = child.end();
                match child.text {
                    "{" | "[" => depth += 1,
                    "}" | "]" => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
            }
        }
    }
    out.push_str(&body[end..]);
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Http;
    use serde_json::{Value, json};

    #[test]
    fn json_comments_preserve_strings_templates_and_line_endings() {
        let url = r#"{"url":"https://a.example/abc/*x*/","text":"\"//中文"}"#;
        assert!(matches!(strip(url).unwrap(), Cow::Borrowed(_)));
        let raw = "{\r\n\"x\":1, // 结束日期\r\n /* 注释 */ \"y\":2, // \"z\":3\r\n}";
        assert_eq!(
            serde_json::from_str::<Value>(&strip(raw).unwrap()).unwrap(),
            json!({"x":1,"y":2})
        );
        let body = r#"{"x":{{id}},// a
"url":"https://a.example/abc/*x*/", /*第一行
第二行*/"text":"\"//中文"}"#;
        let pretty = pretty(body).unwrap();
        assert!(pretty.contains("{{id}}, // a"));
        assert!(pretty.contains("/*第一行\n第二行*/"));
        assert_eq!(super::pretty(&pretty).unwrap(), pretty);
        assert_eq!(
            serde_json::from_str::<Value>(&strip(&pretty).unwrap().replace("{{id}}", "1")).unwrap(),
            json!({"x":1,"url":"https://a.example/abc/*x*/","text":"\"//中文"})
        );
        assert!(!valid(r#"{"x":1/*说明*/2}"#));
        assert!(strip("/* 未结束").is_err());
    }

    #[test]
    fn json_comments_survive_redaction() {
        let body = r#"{"password": /* 备注 */ "hidden", "token":"{{TOKEN}}", "items":[{"auth":{"key":"hidden"}}]}"#;
        let safe = Http {
            mode: "json".into(),
            body: body.into(),
            ..Default::default()
        }
        .sanitized();
        assert!(!safe.body.contains("hidden"));
        assert!(safe.body.contains("/* 备注 */"));
        assert!(safe.body.contains("{{PASSWORD}}") && safe.body.contains("{{TOKEN}}"));
        assert!(valid(&safe.body));
    }
}
