//! 逐条消费 HAR，避免同时构建整份文档的 JSON 树和抓包记录。
use super::{BODY_LIMIT, Entry, Log, Message, Start};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{
    Deserialize, Deserializer,
    de::{SeqAccess, Visitor},
};
use serde_json::Value;
use wingapi_domain::api::Result;

#[derive(Deserialize)]
struct Archive {
    log: Entries,
}
#[derive(Deserialize)]
struct Entries {
    #[serde(deserialize_with = "entries")]
    entries: (Log, usize),
}
fn entries<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<(Log, usize), D::Error> {
    struct Rows;
    impl<'de> Visitor<'de> for Rows {
        type Value = (Log, usize);
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("HAR entries")
        }
        fn visit_seq<A: SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let log = Log::default();
            let mut skipped = 0;
            let mut streams = std::collections::HashMap::new();
            while let Some(entry) = seq.next_element::<Value>()? {
                match parse(&entry, "HAR") {
                    Ok(mut e) => {
                        if matches!(e.method.as_str(), "SSE" | "WS-OUT" | "WS-IN")
                            && let Some(meta) = entry.get("_wingapiEvent")
                            && let Ok(mut event) = super::EventInfo::deserialize(meta)
                            && super::events::valid_name(&event.name)
                        {
                            event.stream = *streams
                                .entry(event.stream)
                                .or_insert_with(super::events::next_stream);
                            e.event = Some(Box::new(event));
                        }
                        log.push(e);
                    }
                    Err(_) => skipped += 1,
                }
            }
            Ok((log, skipped))
        }
    }
    d.deserialize_seq(Rows)
}
pub fn read(text: &str) -> Result<(Log, usize)> {
    if text.len() > 32 * 1024 * 1024 {
        return Err("HAR 上限为 32 MiB".into());
    }
    let archive: Archive = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| "请检查 HAR 文件中的 log.entries")?;
    let result = archive.log.entries;
    if result.0.stats().1 == 0 {
        return Err("没有可导入的 HTTP 请求".into());
    }
    Ok(result)
}

fn message(part: &Value, body: &Value) -> Message {
    let headers = part["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p["name"].as_str()?, p["value"].as_str()?)));
    let mime = body["mimeType"].as_str().unwrap_or("");
    let size = body["size"].as_u64().or_else(|| part["bodySize"].as_u64());
    let form;
    let text = if body["_omitted"] == true {
        None
    } else if let Some(text) = body["text"].as_str() {
        Some(text)
    } else if mime.starts_with("application/x-www-form-urlencoded") && body["params"].is_array() {
        form = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(
                body["params"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|v| Some((v["name"].as_str()?, v["value"].as_str()?))),
            )
            .finish();
        Some(form.as_str())
    } else if size == Some(0) || (body.is_null() && part.get("method").is_some() && size.is_none())
    {
        Some("")
    } else {
        None
    };
    let decoded;
    let raw = match body["encoding"].as_str() {
        Some("base64") => {
            decoded = text
                .filter(|t| t.len() <= BODY_LIMIT * 2)
                .and_then(|v| STANDARD.decode(v).ok());
            decoded.as_deref()
        }
        None | Some("") => text.map(str::as_bytes),
        _ => None,
    };
    let mut msg = Message::new(
        headers,
        mime,
        raw,
        size.unwrap_or_else(|| raw.map_or(0, |s| s.len() as u64)),
    );
    if !mime.is_empty() && mime.len() < 256 && !msg.headers.iter().any(|(k, _)| k == "content-type")
    {
        msg.headers.push(("content-type".into(), mime.into()))
    }
    msg
}
pub(super) fn parse(row: &Value, source: &'static str) -> Result<Entry> {
    let req = &row["request"];
    let res = &row["response"];
    let status = res["status"]
        .as_u64()
        .unwrap_or(0)
        .try_into()
        .map_err(|_| "无效状态码")?;
    let mut url = req["url"].as_str().ok_or("缺少地址")?.to_owned();
    if !url.contains('?')
        && let Some(query) = req["queryString"].as_array()
        && !query.is_empty()
    {
        let mut parsed = url::Url::parse(&url).map_err(|_| "地址无效")?;
        parsed.query_pairs_mut().extend_pairs(
            query
                .iter()
                .filter_map(|f| Some((f["name"].as_str()?, f["value"].as_str()?))),
        );
        url = parsed.into();
    }
    let mut entry = Entry::new(
        source,
        req["method"].as_str().ok_or("缺少方法")?,
        &url,
        status,
        row["time"].as_f64().unwrap_or(0.).round() as u64,
        message(req, &req["postData"]),
        message(res, &res["content"]),
    )?;
    // 保留原始时区及秒的小数部分，避免把导入时间写回 HAR。
    if let Some(date) = row["startedDateTime"].as_str()
        && (19..=40).contains(&date.len())
        && date.as_bytes()[10] == b'T'
        && date
            .bytes()
            .all(|b| b.is_ascii_digit() || b"-+:TZ.".contains(&b))
    {
        entry.started = Start::Imported(date.into());
    }
    Ok(entry)
}

// 仅导出已清洗的快照。逐条序列化，避免同时复制所有记录的正文。
pub fn save(path: &std::path::Path, rows: &[std::sync::Arc<Entry>]) -> Result<()> {
    use std::io::Write;
    if rows.is_empty()
        || !path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("har"))
    {
        return Err("请选择记录并指定新的 .har 文件".into());
    }
    let mut options = std::fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(path)
        .map_err(|_| "请使用尚不存在的 .har 文件名")?;
    let write = move || -> std::io::Result<()> {
        let mut out = std::io::BufWriter::new(file);
        out.write_all(
            br#"{"log":{"version":"1.2","creator":{"name":"WingApi","version":"1"},"entries":["#,
        )?;
        for (i, e) in rows.iter().enumerate() {
            if i > 0 {
                out.write_all(b",")?;
            }
            serde_json::to_writer(&mut out, &export(e))?;
        }
        out.write_all(b"]}}")?;
        out.flush()
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(path);
        e.to_string()
    })
}
fn export(e: &Entry) -> Value {
    use serde_json::json;
    let headers = |m: &Message| {
        m.headers
            .iter()
            .map(|(name, value)| json!({"name":name,"value":value}))
            .collect::<Vec<_>>()
    };
    let content = |m: &Message| {
        let mime = m
            .headers
            .iter()
            .find(|(k, _)| k == "content-type")
            .map_or("", |(_, v)| v.as_str());
        let mut body = json!({"size":m.bytes,"mimeType":mime});
        if m.omitted {
            body["_omitted"] = json!(true);
        } else {
            body["text"] = json!(m.body);
        }
        body
    };
    let query = url::Url::parse(&e.url)
        .map(|u| {
            u.query_pairs()
                .map(|(k, v)| json!({"name":k,"value":v}))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut request = json!({"method":e.method,"url":e.url,"httpVersion":"","headers":headers(&e.request),
        "cookies":[],"queryString":query,"headersSize":-1,"bodySize":e.request.bytes});
    if e.request.omitted || !e.request.body.is_empty() {
        request["postData"] = content(&e.request);
    }
    let date = match &e.started {
        Start::Imported(date) => date.to_string(),
        Start::Live(started) => der::DateTime::from_unix_duration(*started)
            .map(|d| {
                format!(
                    "{}.{:03}Z",
                    d.to_string().trim_end_matches('Z'),
                    started.subsec_millis()
                )
            })
            .unwrap_or_default(),
    };
    let mut row = json!({"startedDateTime":date,"time":e.elapsed_ms,"request":request,
        "response":{"status":e.status,"statusText":"","httpVersion":"","headers":headers(&e.response),"cookies":[],
        "content":content(&e.response),"redirectURL":"","headersSize":-1,"bodySize":e.response.bytes},
        "cache":{},"timings":{"send":0,"wait":e.elapsed_ms,"receive":0}});
    if let Some(event) = &e.event {
        row["_wingapiEvent"] = json!(event);
    }
    row
}
