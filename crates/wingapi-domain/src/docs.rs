//! 文档只解析成文本、表格和代码块。预览与导出共用解析结果，不执行 HTML。
use super::*;
use serde_json::json;

#[derive(Debug, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Block {
    Heading(String),
    Text(String),
    Quote(String),
    Code(String),
    Table(Vec<Vec<String>>),
    Fields(Vec<DocField>),
}

#[derive(Debug, Serialize)]
pub struct DocField {
    pub name: String,
    pub ty: String,
    pub required: Option<bool>,
    pub description: String,
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Object(_) => "object",
        Value::Array(_) => "array",
        Value::String(_) => "string",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::Null => "null",
    }
}

// 只保留类型和字段名。数组只取首个元素，避免把实际业务数据写入对外示例。
fn sample(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), sample(v))).collect())
        }
        Value::Array(a) => Value::Array(a.first().map(sample).into_iter().collect()),
        Value::Bool(_) => json!(false),
        Value::Number(_) if kind(v) == "integer" => json!(0),
        Value::Number(_) => json!(0.0),
        Value::String(_) => json!(""),
        Value::Null => Value::Null,
    }
}

fn from_schema(v: &Value) -> Value {
    if let Some(map) = v["properties"].as_object() {
        return Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), from_schema(v)))
                .collect(),
        );
    }
    match v["type"].as_str().unwrap_or_default() {
        "array" => json!([from_schema(&v["items"])]),
        "boolean" => json!(false),
        "integer" => json!(0),
        "number" => json!(0.0),
        "object" => json!({}),
        "string" => json!(""),
        _ => Value::Null,
    }
}

fn request_body(d: &Item) -> Option<Value> {
    if d.request_schema.get("properties").is_some() || d.request_schema.get("type").is_some() {
        return Some(from_schema(&d.request_schema));
    }
    let body = jsonc::strip(&d.request.body).ok()?;
    serde_json::from_str::<Value>(&body)
        .ok()
        .map(|v| sample(&v))
}

fn response_body(r: &Value, models: &BTreeMap<String, Value>) -> Option<Value> {
    if let Some(s) = r["modelRef"]
        .as_str()
        .and_then(|id| models.get(id))
        .or_else(|| r.get("schema"))
        .or_else(|| r.get("jsonSchema"))
        .or_else(|| r["content"].get("application/json")?.get("schema"))
    {
        return Some(from_schema(s));
    }
    r.get("body").map(sample)
}

fn example(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn code(v: &Value) -> String {
    format!("```jsonc\n{}\n```\n", example(v))
}

pub fn generate(item: &Item, english: bool) -> String {
    let mut text = String::new();
    if !item.description.trim().is_empty() {
        text.push_str(&item.description);
        text.push_str("\n\n");
    }
    let h = &item.request;
    if !h.params.is_empty()
        || [&h.query, &h.headers, &h.cookies, &h.parts]
            .iter()
            .any(|a| a.iter().any(|v| v.enabled))
    {
        text.push_str(if english {
            "## Request parameters\n\n"
        } else {
            "## 请求参数\n\n"
        });
        text.push_str("<Params />\n\n");
    }
    if let Some(body) = request_body(item) {
        text.push_str(if english {
            "## Request body\n\n"
        } else {
            "## 请求正文\n\n"
        });
        text.push_str(&code(&body));
        text.push('\n');
    }
    if !item.responses.is_empty() {
        text.push_str(if english {
            "## Responses\n\n"
        } else {
            "## 响应结果\n\n"
        });
        text.push_str("<Responses />\n");
    }
    if text.is_empty() {
        text.push_str(if english {
            "## Overview\n\n"
        } else {
            "## 接口说明\n\n"
        });
    }
    text
}

fn parameters(item: &Item) -> Vec<DocField> {
    let h = &item.request;
    let mut out = Vec::new();
    for k in h.params.keys() {
        out.push(DocField {
            name: k.clone(),
            ty: h
                .param_types
                .get(k)
                .cloned()
                .unwrap_or_else(|| "string".into()),
            required: Some(true),
            description: "Path".into(),
        });
    }
    for (loc, rows) in [
        ("Query", &h.query),
        ("Header", &h.headers),
        ("Cookie", &h.cookies),
        ("Form", &h.parts),
    ] {
        for f in rows.iter().filter(|f| f.enabled) {
            out.push(DocField {
                name: f.name.clone(),
                ty: if f.kind.is_empty() {
                    "string".into()
                } else {
                    f.kind.clone()
                },
                required: Some(f.required),
                description: loc.into(),
            });
        }
    }
    out
}

// 顺着 JSONC 的词法顺序关联字段与注释，保留嵌套路径，避免同名字段串用说明。
fn fields(body: &str) -> Result<Vec<DocField>> {
    let mut size = 0;
    let mut out = Vec::new();
    let mut path = Vec::<String>::new();
    let mut note = String::new();
    let mut key = None;
    let mut block = false;
    for t in jsonc::tokens(body, &mut block) {
        if t.comment {
            if !note.is_empty() {
                note.push(' ')
            }
            note.push_str(
                t.text
                    .trim_start_matches("//")
                    .trim_start_matches("/*")
                    .trim_end_matches("*/")
                    .trim(),
            );
            continue;
        }
        if t.text == ":" {
            continue;
        }
        if t.text.starts_with('"') && body[t.end()..].trim_start().starts_with(':') {
            key = serde_json::from_str::<String>(t.text).ok();
            continue;
        }
        let name = key.take().unwrap_or_default();
        let mut full = path.last().cloned().unwrap_or_default();
        if !name.is_empty() {
            if !full.is_empty() {
                full.push('.')
            }
            full.push_str(&name);
            let ty = match t.text {
                "{" => "object",
                "[" => "array",
                _ if t.text.starts_with('"') => "string",
                "true" | "false" => "boolean",
                "null" => "null",
                _ if t.text.contains(['.', 'e', 'E']) => "number",
                _ => "integer",
            };
            let required = if note.contains("@required") {
                Some(true)
            } else if note.contains("@optional") {
                Some(false)
            } else {
                None
            };
            size += full.len();
            if size > 4 * 1024 * 1024 || out.len() >= 10000 {
                return Err("文档字段过多或路径过长".into());
            }
            out.push(DocField {
                name: full.clone(),
                ty: ty.into(),
                required,
                description: note
                    .replace("@required", "")
                    .replace("@optional", "")
                    .trim()
                    .to_owned(),
            });
        }
        match t.text {
            "{" => path.push(full),
            "[" => path.push(format!("{full}[]")),
            "}" | "]" => {
                path.pop();
            }
            _ => {}
        }
        note.clear();
    }
    Ok(out)
}

pub fn parse(source: &str, item: &Item, models: &BTreeMap<String, Value>) -> Result<Vec<Block>> {
    if source.len() > 2 * 1024 * 1024 {
        return Err("文档超过 2 MiB".into());
    }
    let mut blocks = Vec::new();
    let mut components = 0;
    let mut lines = source.lines().enumerate().peekable();
    while let Some((line, raw)) = lines.next() {
        let s = raw.trim();
        if matches!(s, "<Params />" | "<RequestBody />" | "<Responses />") {
            components += 1;
            if components > 16 {
                return Err("动态组件不能超过 16 个".into());
            }
        }
        if s.is_empty() {
            continue;
        }
        if let Some(lang) = s.strip_prefix("```") {
            let mut body = String::new();
            loop {
                let (_, next) = lines.next().ok_or("代码块未闭合")?;
                if next.trim() == "```" {
                    break;
                }
                body.push_str(next);
                body.push('\n');
            }
            if matches!(lang.trim(), "jsonc" | "json") {
                let clean = jsonc::strip(&body)?;
                let v: Value = serde_json::from_str(&clean)
                    .map_err(|e| format!("JSON · {} · {e}", line + 1 + e.line()))?;
                let rows = fields(&body)?;
                if !rows.is_empty() {
                    blocks.push(Block::Fields(rows))
                }
                blocks.push(Block::Code(example(&v)));
            } else {
                blocks.push(Block::Code(body.trim_end().into()));
            }
        } else if s == "<Params />" {
            blocks.push(Block::Fields(parameters(item)));
        } else if s == "<RequestBody />" {
            if let Some(v) = request_body(item) {
                append_body(&mut blocks, &v)?
            }
        } else if s == "<Responses />" {
            for r in &item.responses {
                let status = r
                    .get("status")
                    .map(|v| {
                        v.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| v.to_string())
                    })
                    .unwrap_or_default();
                blocks.push(Block::Heading(format!("HTTP {status}")));
                if let Some(v) = response_body(r, models) {
                    append_body(&mut blocks, &v)?
                }
            }
        } else if s.starts_with('|') && s.ends_with('|') {
            let cells: Vec<String> = s
                .trim_matches('|')
                .split('|')
                .map(|s| s.trim().to_owned())
                .collect();
            if cells
                .iter()
                .all(|c| c.trim_matches(':').chars().all(|ch| ch == '-'))
            {
                continue;
            }
            if let Some(Block::Table(rows)) = blocks.last_mut() {
                rows.push(cells)
            } else {
                blocks.push(Block::Table(vec![cells]))
            }
        } else if let Some(v) = s.strip_prefix("> ") {
            blocks.push(Block::Quote(v.into()))
        } else if s.starts_with('#') && s.trim_start_matches('#').starts_with(' ') {
            blocks.push(Block::Heading(s.trim_start_matches('#').trim().into()))
        } else if let Some(v) = s.strip_prefix("- ") {
            blocks.push(Block::Text(format!("• {v}")))
        } else {
            blocks.push(Block::Text(s.into()))
        }
    }
    Ok(blocks)
}

fn append_body(blocks: &mut Vec<Block>, v: &Value) -> Result<()> {
    let body = example(v);
    let rows = fields(&body)?;
    if !rows.is_empty() {
        blocks.push(Block::Fields(rows))
    }
    blocks.push(Block::Code(body));
    Ok(())
}

// 桌面、CLI 与 Git 只接受这些相对路径，目录名和文件名都不由标题拼接。
pub fn managed(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("docs/") else {
        return false;
    };
    let name = if let Some(s) = rest.strip_prefix("sites/") {
        s.strip_suffix(".json")
    } else {
        let rest = rest.strip_prefix("en/").unwrap_or(rest);
        rest.strip_prefix("api/")
            .or_else(|| rest.strip_prefix("guides/"))
            .and_then(|s| s.strip_suffix(".md"))
    };
    name.is_some_and(valid_id)
}
pub fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 140
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
