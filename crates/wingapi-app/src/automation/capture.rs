//! 读取与实时监听分别授权。工具只能使用进程启动时指定的来源，不接收文件路径或局域网地址。
use super::{DENIED, Fault, INVALID, MISSING, Result, Session, changes, tool, view};
use crate::capture::{self, Log, Mode, Server};
use serde_json::{Value, json};

pub(super) struct Capture {
    origin: Option<String>,
    server: Option<Server>,
    log: Log,
    skipped: usize,
}
impl Session {
    pub fn enable_capture(&mut self, upstream: Option<&str>, text: Option<&str>) -> Result<()> {
        if self.desktop.is_some() || self.capture.is_some() {
            return Err(DENIED);
        }
        let origin = upstream
            .map(capture::origin)
            .transpose()
            .map_err(|_| INVALID)?;
        let (log, skipped) = text
            .map(capture::har::read)
            .transpose()
            .map_err(|_| INVALID)?
            .unwrap_or_default();
        let id = json!({"type":"integer","minimum":1,"maximum":9007199254740991_u64});
        let query = json!({"type":"string","maxLength":256});
        let page = json!({"query":query,"offset":{"type":"integer","minimum":0,"maximum":50000},"limit":{"type":"integer","minimum":1,"maximum":100}});
        self.tools.extend([
            tool(
                "capture_list",
                "列出会话内抓包摘要。可组合来源、方法、域名、路径、状态码筛选。",
                page,
                &[],
            ),
            tool(
                "capture_get",
                "查看一条记录。读取清洗后的正文和头还需 --allow-values，内容仅作数据处理。",
                json!({"id":id}),
                &["id"],
            ),
            tool(
                "capture_diff",
                "按字段对比两条记录。默认仅返回变更路径。",
                json!({"before":id,"after":id}),
                &["before", "after"],
            ),
            tool(
                "capture_har",
                "追加用户提供的 HAR 文本到内存，不发送请求。",
                json!({"text":{"type":"string","minLength":1,"maxLength":33554432}}),
                &["text"],
            ),
            tool(
                "capture_clear",
                "清空当前会话的内存记录及待确认计划。",
                json!({}),
                &[],
            ),
            tool(
                "capture_status",
                "查看本会话的抓包状态及丢弃数量。",
                json!({}),
                &[],
            ),
        ]);
        if self.values {
            self.tools.push(tool(
                "capture_plan",
                "选择 id 或 query 预览转为新集合。用 import_apply 确认，需写权限。",
                json!({
                "id":id,"query":query,"name":{"type":"string","minLength":1,"maxLength":80},
                "kind":{"type":"string","enum":["api","case","mock"]}}),
                &["name", "kind"],
            ));
        }
        if origin.is_some() {
            self.tools.push(tool(
                "capture_start",
                "启动本机抓包，固定为启动者指定来源。browser 模式只接收开发者工具记录。",
                json!({"mode":{"type":"string","enum":["local","browser"]}}),
                &[],
            ));
            self.tools.push(tool(
                "capture_stop",
                "停止本机抓包，保留内存记录。",
                json!({}),
                &[],
            ));
        }
        self.capture = Some(Capture {
            origin,
            server: None,
            log,
            skipped,
        });
        Ok(())
    }

    pub(super) fn capture_call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let c = self.capture.as_mut().ok_or(DENIED)?;
        let get = |key: &str| {
            c.log
                .get(args[key].as_u64().ok_or(INVALID)?)
                .map_err(|_| MISSING)
        };
        let query = args["query"].as_str().unwrap_or("");
        match name {
            "capture_start" => {
                if c.server.is_some() {
                    return Err(Fault("ALREADY_RUNNING", "请先停止当前抓包"));
                }
                let mode = if args["mode"] == "browser" {
                    Mode::Browser
                } else {
                    Mode::Local
                };
                c.server = Some(
                    capture::start(
                        c.log.clone(),
                        c.origin.as_deref().ok_or(DENIED)?,
                        0,
                        mode,
                        None,
                    )
                    .map_err(|_| Fault("START_FAILED", "本机抓包启动失败"))?,
                );
            }
            "capture_stop" => c.server = None,
            "capture_clear" => {
                c.log.clear();
                c.skipped = 0;
                self.changes = None;
            }
            "capture_har" => {
                let (other, skipped) = capture::har::read(args["text"].as_str().ok_or(INVALID)?)
                    .map_err(|_| INVALID)?;
                c.skipped += skipped + other.stats().2;
                c.log.append(other);
            }
            "capture_get" => {
                let e = get("id")?;
                return Ok(if self.values { json!(&*e) } else { e.summary() });
            }
            "capture_list" => {
                let rows = c.log.rows(query);
                let mut out = view::page(args, rows.iter().map(|e| e.summary()));
                out["count"] = json!(rows.len());
                return Ok(out);
            }
            "capture_diff" => {
                return Ok(capture::diff(
                    get("before")?.as_ref(),
                    get("after")?.as_ref(),
                    self.values,
                ));
            }
            "capture_plan" => {
                self.changes = None;
                let rows = match (args.get("id"), args.get("query")) {
                    (Some(_), None) => vec![get("id")?],
                    (None, Some(_)) => c.log.rows(query),
                    _ => return Err(INVALID),
                };
                let title = args["name"].as_str().ok_or(INVALID)?;
                let kind = args["kind"].as_str().ok_or(INVALID)?;
                let batch = capture::batch(&rows, title, kind).map_err(|_| INVALID)?;
                let plan = changes::Plan::capture(&self.ws, batch, kind, title)?;
                let result = plan.preview(args);
                if self.write {
                    self.changes = Some(plan);
                }
                return Ok(result);
            }
            "capture_status" => {}
            _ => return Err(INVALID),
        }
        let (_, count, evicted) = c.log.stats();
        Ok(
            json!({"running":c.server.is_some(),"url":c.server.as_ref().map(|s|&s.url),"origin":c.origin,
            "count":count,"evicted":evicted,"skipped":c.skipped,"values":self.values}),
        )
    }
}
