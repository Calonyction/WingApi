//! 抓包记录只有显式转换才进入项目，转换不会执行脚本、发送请求或启动 Mock。
use crate::{
    api::{Batch, Collection, Field, Item, Response, Result},
    mock::Route,
};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
pub use wingapi_http::capture::*;

pub fn start(
    log: Log,
    upstream: &str,
    port: u16,
    mode: Mode,
    identity: Option<(&Path, &Path)>,
) -> Result<Server> {
    Server::start(crate::http_runtime()?, log, upstream, port, mode, identity)
}

pub fn browser_files(dir: &Path) -> Result<std::path::PathBuf> {
    let folder = dir.join("WingApi-DevTools");
    std::fs::create_dir(&folder).map_err(|_| "无法新建 WingApi-DevTools，请选择其他目录")?;
    for (file, source) in [
        (
            "manifest.json",
            include_str!("../../../extensions/browser/manifest.json"),
        ),
        (
            "devtools.html",
            include_str!("../../../extensions/browser/devtools.html"),
        ),
        (
            "devtools.js",
            include_str!("../../../extensions/browser/devtools.js"),
        ),
        (
            "panel.html",
            include_str!("../../../extensions/browser/panel.html"),
        ),
        (
            "panel.js",
            include_str!("../../../extensions/browser/panel.js"),
        ),
    ] {
        std::fs::write(folder.join(file), source).map_err(|e| e.to_string())?;
    }
    Ok(folder)
}

pub fn item(entry: &Entry, kind: &str) -> Result<Item> {
    if entry.is_observation() {
        return Err("流消息和隧道记录不能作为 HTTP 请求发送".into());
    }
    let mut url = url::Url::parse(&entry.url).map_err(|_| "地址无效")?;
    let query = url.query_pairs().map(|(k, v)| Field::new(k, v)).collect();
    url.set_query(None);
    let name = format!("{} {}", entry.method, url.path());
    let mut item = Item::new(&name, &entry.method, url.as_str());
    let h = &mut item.request;
    h.query = query;
    h.auth.kind = "none".into();
    h.headers = entry
        .request
        .headers
        .iter()
        .map(|(k, v)| Field::new(k, v))
        .collect();
    h.body = entry.request.body.clone();
    if !h.body.is_empty() {
        h.mode = if h.headers.iter().any(|f| {
            f.name == "content-type" && f.value.starts_with("application/x-www-form-urlencoded")
        }) {
            "form"
        } else {
            "json"
        }
        .into();
    }
    // 外部输入中的模板不能借助重放解析当前工作区的变量。
    if h.body.contains("{{")
        || h.headers
            .iter()
            .chain(&h.query)
            .any(|f| f.name.contains("{{") || f.value.contains("{{"))
    {
        return Err("记录包含变量模板，请检查原始输入".into());
    }
    if entry.request.omitted {
        item.description = "未记录请求正文，发送前请补全。".into();
    }
    match kind {
        "api" => {}
        "case" if entry.status != 0 => item
            .assert
            .push(json!({"target":"status","equals":entry.status})),
        "mock" if !entry.response.omitted => {
            let res = Response {
                status: entry.status,
                body: entry.response.body.clone(),
                ..Default::default()
            };
            Route::capture(&item, &res)?.save(&mut item)?;
        }
        "mock" => return Err("响应正文缺失或已省略，无法生成 Mock".into()),
        _ => return Err("请选择接口、有效状态码用例或 Mock".into()),
    }
    Ok(item)
}
pub fn batch(rows: &[Arc<Entry>], name: &str, kind: &str) -> Result<Batch> {
    if rows.is_empty() || name.trim().is_empty() || name.len() > 256 {
        return Err("请选择记录并填写集合名称".into());
    }
    let col = Collection::new(name);
    let mut batch = Batch {
        source: "Capture".into(),
        ..Default::default()
    };
    for e in rows {
        let mut doc = item(e, kind)?;
        doc.service = col.id.clone();
        if e.request.omitted {
            batch.notes.push(format!("记录 #{} 未包含请求正文", e.id));
        }
        if kind == "case" {
            let case = doc.as_case(true);
            doc.assert.clear();
            batch.items.push(doc);
            batch.items.push(case);
        } else {
            batch.items.push(doc);
        }
    }
    batch.collection = Some(col);
    Ok(batch)
}

fn comparison(entry: &Entry) -> Value {
    let part = |p: &Message| {
        let mut headers = json!({});
        for (k, v) in &p.headers {
            if headers[k].is_null() {
                headers[k] = json!([]);
            }
            headers[k].as_array_mut().unwrap().push(json!(v));
        }
        let body = serde_json::from_str::<Value>(&p.body).unwrap_or_else(|_| json!(p.body));
        json!({"headers":headers,"body":body,"omitted":p.omitted})
    };
    json!({"method":entry.method,"url":entry.url,"status":entry.status,"request":part(&entry.request),"response":part(&entry.response)})
}
pub fn diff(a: &Entry, b: &Entry, values: bool) -> Value {
    let changes =
        crate::response_diff::compare("", Some(&comparison(a)), "", Some(&comparison(b)), false);
    let mut out = Vec::new();
    let mut budget = 100 * 1024;
    for change in &changes {
        let v = if values {
            json!(change)
        } else {
            json!({"path":change.path})
        };
        let size = v.to_string().len();
        if size > budget || out.len() >= 200 {
            break;
        }
        budget -= size;
        out.push(v);
    }
    json!({"before":a.id,"after":b.id,"elapsedMs":[a.elapsed_ms,b.elapsed_ms],"changes":out,"truncated":out.len()<changes.len()})
}
