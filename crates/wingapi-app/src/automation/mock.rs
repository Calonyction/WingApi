//! 工具只操作本会话的回环服务。仅使用内联数据或显式指定的 Mock，不运行接口脚本。
use super::{Fault, INVALID, Result, Session, changes, tool, view};
use crate::mock::{self, Route};
use serde_json::{Value, json};

impl Session {
    /// 只能由 MCP 启动者开启，工具入参不能自行提权。
    pub fn enable_mock(&mut self) {
        let id = json!({"type":"string","minLength":1,"maxLength":140});
        let response = json!({
            "status":{"type":"integer","minimum":200,"maximum":599,"default":200},
            "delayMs":{"type":"integer","minimum":0,"maximum":60000,"default":0},
            "mediaType":{"type":"string","enum":["application/json","text/plain"]},
            "body":{"description":"模拟响应的 JSON 值或纯文本，最大 1 MiB。勿提供真实凭据。"}
        });
        let mut route = response.clone();
        route["method"] = json!({"type":"string","maxLength":32});
        route["path"] =
            json!({"type":"string","description":"例如 /shelves/{id}，不含主机名或查询参数"});
        let input = json!({
            "routes":{"type":"array","minItems":1,"maxItems":1000,"items":{"type":"object","additionalProperties":false,
                "required":["method","path","body"],"properties":route}},
            "ids":{"type":"array","minItems":1,"maxItems":100,"items":id,"description":"加载已显式保存 Mock 的接口 ID"}
        });
        let mut start = input.clone();
        start["port"] = json!({"type":"integer","minimum":0,"maximum":65535,"default":0});
        self.tools.extend([
            tool("mock_start","在本机会话启动模拟服务，提供 routes 或 ids。可按 api_get 的字段生成虚构数据。只监听 127.0.0.1，默认随机端口。",start,&[]),
            tool("mock_update","校验后热替换所有模拟路由，端口不变。提供 routes 或 ids，不写项目。",input,&[]),
            tool("mock_status","查看本会话的 Mock 地址、路由数和命中统计，不含请求和响应正文。",json!({}),&[]),
            tool("mock_stop","关闭本会话的 Mock 服务及连接。",json!({}),&[]),
            tool("mock_plan","为指定接口预览保存一条模拟响应，保留其他响应示例。确认写入用 change_apply，需写权限。",
                json!({"id":id,"response":{"type":"object","additionalProperties":false,"required":["body"],"properties":response}}),&["id","response"]),
        ]);
    }
    pub(super) fn mock_call(&mut self, name: &str, args: &Value) -> Result<Value> {
        match name {
            "mock_status" => {}
            "mock_stop" => {
                if let Some(s) = self.mock.take() {
                    s.stop()
                }
            }
            "mock_plan" => {
                self.changes = None;
                let mut item = view::item(&self.ws, args["id"].as_str().ok_or(INVALID)?)?;
                let mut source = args["response"].clone();
                if source.get("method").is_some() || source.get("path").is_some() {
                    return Err(INVALID);
                }
                source["method"] = json!(item.request.method);
                source["path"] = json!(mock::request_path(&item.request.path));
                let route: Route = serde_json::from_value(source).map_err(|_| INVALID)?;
                route.save(&mut item).map_err(|_| INVALID)?;
                let edits = json!([{"action":"update","resource":if item.kind=="Case"{"case"}else{"api"},
                    "id":item.id,"patch":{"responses":item.responses}}]);
                let plan = changes::Plan::new(&self.ws, &edits)?;
                let preview = plan.preview(&json!({}));
                if self.write {
                    self.changes = Some(plan)
                }
                return Ok(preview);
            }
            _ => {
                if name == "mock_start" && self.mock.is_some() {
                    return Err(Fault(
                        "ALREADY_RUNNING",
                        "本会话已启动，请使用 mock_update 或 mock_stop",
                    ));
                }
                let mut table = mock::Router::default();
                let mut count = 0;
                if let Some(routes) = args["routes"].as_array() {
                    for data in routes {
                        let route: Route =
                            serde_json::from_value(data.clone()).map_err(|_| INVALID)?;
                        route.add(&mut table).map_err(|_| INVALID)?;
                        count += 1;
                    }
                }
                if let Some(ids) = args["ids"].as_array() {
                    for id in ids {
                        let item = view::item(&self.ws, id.as_str().ok_or(INVALID)?)?;
                        Route::saved(&item)
                            .map_err(|_| INVALID)?
                            .ok_or(Fault("MOCK_NOT_FOUND", "该接口没有已保存的 Mock"))?
                            .add(&mut table)
                            .map_err(|_| INVALID)?;
                        count += 1;
                    }
                }
                if count == 0 {
                    return Err(INVALID);
                }
                if name == "mock_start" {
                    let port = args["port"].as_u64().unwrap_or(0) as u16;
                    self.mock = Some(mock::start(table, port).map_err(|_| {
                        Fault("MOCK_START_FAILED", "无法启动本地 Mock，请检查端口")
                    })?);
                } else {
                    self.mock
                        .as_ref()
                        .ok_or(Fault("NOT_RUNNING", "本会话尚未启动 Mock"))?
                        .replace(table)
                        .map_err(|_| INVALID)?;
                }
            }
        }
        Ok(mock::status(self.mock.as_ref()))
    }
}
