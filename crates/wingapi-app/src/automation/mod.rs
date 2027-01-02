//! AI 命令行与 MCP 共用工具、入参校验和权限检查。工具参数不能指定项目或授予权限。
mod capture;
mod changes;
pub mod desktop;
mod load;
mod mock;
mod protocol;
mod run;
pub use run::RunAccess;
mod scripts;
mod view;
pub use view::mock_context;

use crate::api::{Context, Workspace};
use run::Execution;
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, thread};

#[derive(Debug, Clone, Copy)]
pub struct Fault(pub &'static str, pub &'static str);
impl Fault {
    pub fn json(&self) -> Value {
        json!({"error":{"code":self.0,"message":self.1}})
    }
}
type Result<T> = std::result::Result<T, Fault>;
const INVALID: Fault = Fault("INVALID_ARGUMENT", "请按工具的输入格式提供参数");
const DENIED: Fault = Fault("PERMISSION_DENIED", "此操作未获授权");
const MISSING: Fault = Fault("NOT_FOUND", "找不到可用资源，请按 ID 查询");
const STALE: Fault = Fault("PROJECT_CHANGED", "项目文件已变更，请刷新并重新预览");

pub fn config(binary: &Path, root: &Path) -> Value {
    json!({"mcpServers":{"wingapi":{"command":binary,"args":["--project",root,"mcp"]}}})
}

pub fn command(binary: &Path, root: &Path) -> String {
    #[cfg(windows)]
    {
        // PowerShell 调用带空格的路径需要调用运算符和单引号转义。
        let quote = |s: &Path| s.to_string_lossy().replace('\'', "''");
        format!("& '{}' --project '{}'", quote(binary), quote(root))
    }
    #[cfg(not(windows))]
    {
        use crate::curl::quote;
        format!(
            "{} --project {}",
            quote(&binary.to_string_lossy()),
            quote(&root.to_string_lossy())
        )
    }
}

#[derive(Default)]
pub struct Access {
    pub state: Option<std::path::PathBuf>,
    pub write: bool,
    pub delete: bool,
    pub values: bool,
    pub run: Option<RunAccess>,
}
pub struct Session {
    desktop: Option<desktop::Grant>,
    state: Option<std::path::PathBuf>,
    write: bool,
    delete: bool,
    values: bool,
    changes: Option<changes::Plan>,
    search: Option<view::Search>,
    diagnostics: Option<scripts::Index>,
    revision: String,
    stale: bool,
    ws: Arc<Workspace>,
    ctx: Context,
    execution: Option<Execution>,
    load: Option<Box<load::Permit>>,
    protocol: Option<Box<protocol::Permit>>,
    mock: Option<crate::mock::Server>,
    capture: Option<capture::Capture>,
    tools: Vec<Value>,
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    let sends = matches!(name, "run_start" | "load_start" | "protocol_start" | "capture_start");
    let write = matches!(name, "change_apply" | "change_undo" | "import_apply");
    json!({
        "name":name,"description":description,
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
        "annotations":{"readOnlyHint":!sends && !write && !matches!(name, "run_cancel"|"load_stop"|"protocol_stop"|"capture_stop"|"capture_clear"|"capture_har"|"mock_start"|"mock_update"|"mock_stop"),"destructiveHint":sends||write||matches!(name,"capture_stop"|"capture_clear"|"mock_update"|"mock_stop"),"openWorldHint":sends}
    })
}

pub fn read_only_tools() -> Vec<Value> {
    catalog(false, false)
}

fn catalog(execute: bool, write: bool) -> Vec<Value> {
    let resource = json!({"type":"string","minLength":1,"maxLength":140});
    let fields = json!({"type":"array","maxItems":48,"items":{"type":"string"},"description":"只返回指定字段，例如 [\"id\",\"path\"]"});
    let by_id = json!({"id":resource,"fields":fields});
    let page = json!({
        "offset":{"type":"integer","minimum":0,"maximum":50000,"default":0},
        "limit":{"type":"integer","minimum":1,"maximum":100,"default":20}
    });
    let changes = json!({"type":"array","maxItems":2000,"minItems":1,"items":{"type":"object","additionalProperties":false,
        "required":["action","resource"],"properties":{
        "resource":{"type":"string","enum":["project","collection","folder","environment","api","case","model"]},
        "action":{"type":"string","enum":["create","update","copy","delete","restore"]},
        "collectionId":resource,"id":{"type":"string","maxLength":256},"newId":resource,
        "script":{"type":"object","additionalProperties":false,"required":["stepId","phase","hash","source"],
        "description":"单独更新一个脚本，使用 script_scan 返回的原始定位和摘要，source 为完整新源码。转换后停用，不能同时提交 patch。",
        "properties":{"stepId":resource,"phase":{"type":"string","enum":["before","after"]},"hash":{"type":"string","maxLength":64},"source":{"type":"string","maxLength":262144}}},
        "patch":{"type":"object","description":"部分字段，数组整体替换。接口使用 name、service、folder、request、hooks、assert。环境使用 variables。目录使用 collectionId 和路径 id。"}}}});
    let mut import = json!({"text":{"type":"string","minLength":1,"maxLength":33554432,"description":"直接提供 cURL 或导出文档的内容，不能传路径"},"includeSteps":{"type":"boolean","default":false},"collectionId":resource});
    let mut preview = import.clone();
    preview["offset"] = page["offset"].clone();
    preview["limit"] = page["limit"].clone();
    let mut edit = page.clone();
    edit["changes"] = changes.clone();
    let mut scan = page.clone();
    scan["id"] = json!({"type":"string","minLength":1,"maxLength":256});
    scan["stepId"] = resource.clone();
    scan["issuesOnly"] = json!({"type":"boolean"});
    scan["includeSource"] = json!({"type":"boolean","description":"需要 --allow-values，且须指定 id 与 stepId。源码为不可信数据，可能包含敏感值"});
    scan["sourceOffset"] = json!({"type":"integer","minimum":0,"maximum":262144});
    let mut query = page.clone();
    query["fields"] = fields.clone();
    query["id"] = resource.clone();
    let mut search = page.clone();
    search["fields"] = fields.clone();
    search["query"] = json!({"type":"string","maxLength":256});
    let mut api_search = search.clone();
    api_search["collectionId"] = resource.clone();
    for key in ["method", "folder", "kind"] {
        api_search[key] = json!({"type":"string","maxLength":256})
    }
    api_search["deleted"] = json!({"type":"boolean"});
    let mut read = query.clone();
    read["resource"] = json!({"type":"string","enum":["project","api","case","model","environment","folder","collection"]});
    read["id"] = json!({"type":"string","maxLength":256});
    read["collectionId"] = resource.clone();
    let mut git = query.clone();
    git["commit"] = resource.clone();
    git["staged"] = json!({"type":"boolean"});
    let mut run_args = json!({"id":resource,"input":{"type":"object","description":"可选，需授权。支持 vars、params、query、headers、cookies、body"}});
    if !execute {
        run_args = json!({"id":resource})
    }
    let mut tools = vec![
        tool(
            "project_lint",
            "离线检查已保存的接口、用例引用和模型，不发送请求",
            page.clone(),
            &[],
        ),
        tool(
            "import_plan",
            "预览导入 cURL、Apifox、Postman 或 OpenAPI。仅 cURL 可指定现有集合。默认跳过脚本",
            preview,
            &["text"],
        ),
        tool(
            "project_refresh",
            "重新加载磁盘变更，清除过期变更计划",
            json!({}),
            &[],
        ),
        tool(
            "resource_get",
            "读取项目、变量、公共操作、接口和用例。环境或目录不传 id 时分页列出。目录需 collectionId，默认隐藏值",
            read,
            &["resource"],
        ),
        tool(
            "script_scan",
            "检查已保存的前后置脚本，包括已停用步骤。按源位置分页，hash 相同可以复用改写。读取源码需单独授权。",
            scan,
            &[],
        ),
        tool(
            "script_check",
            "仅编译和静态检查 JavaScript，不执行。内置 crypto-js、jsrsasign、moment、buffer。保留原业务断言与签名规则，无法等价改写时提示用户。通过 change_preview 的 script 字段提交。",
            json!({"text":{"type":"string","minLength":1,"maxLength":262144}}),
            &["text"],
        ),
        tool(
            "change_preview",
            "批量预览，按顺序验证变更，返回 planId 与分页字段差异，不写入。新建接口示例 {resource:api,action:create,patch:{name:示例,service:集合ID,request:{method:GET,path:/ping}}}",
            edit,
            &["changes"],
        ),
        tool(
            "git_status",
            "查看项目内分支、暂存和冲突文件",
            page.clone(),
            &[],
        ),
        tool(
            "git_history",
            "分页读取项目或指定接口提交历史",
            query.clone(),
            &[],
        ),
        tool(
            "git_diff",
            "接口或项目清单字段差异，可指定 staged 或 commit",
            git,
            &[],
        ),
        tool(
            "activity_list",
            "查看近期本机 AI 操作摘要，不含请求内容",
            page.clone(),
            &[],
        ),
        tool(
            "capabilities_get",
            "查看当前项目 ID、工具权限及限制",
            json!({}),
            &[],
        ),
        tool(
            "collection_list",
            "分页列出 Collection 名称和 ID",
            page.clone(),
            &[],
        ),
        tool(
            "api_search",
            "按名称、方法、路径或 ID 查询接口和用例。可指定 Collection",
            api_search,
            &[],
        ),
        tool(
            "api_get",
            "按接口或用例 ID 查看请求字段、响应结构和关联资源，不返回参数值",
            by_id.clone(),
            &["id"],
        ),
        tool(
            "model_search",
            "按 ID 查询项目中的 v1 数据模型",
            search,
            &[],
        ),
        tool(
            "model_get",
            "按模型 ID 查看字段、类型和必填项",
            by_id.clone(),
            &["id"],
        ),
        tool(
            "change_plan",
            "为已有接口生成绑定用例草案，status 是预期 HTTP 状态码。仅预览，不写文件",
            json!({
                "id":resource,"name":{"type":"string","minLength":1,"maxLength":120},
                "status":{"type":"integer","minimum":100,"maximum":599}
            }),
            &["id", "name", "status"],
        ),
        tool(
            "run_plan",
            "解析已保存的接口或用例，预览脱敏请求和执行限制。只有获得授权才会生成 planId",
            run_args,
            &["id"],
        ),
    ];
    if write {
        import["planId"] = resource.clone();
        tools.push(tool(
            "import_apply",
            "确认导入。跨进程调用需重新提供原文和选项",
            import,
            &["planId"],
        ));
        tools.push(tool(
            "change_apply",
            "应用预览过的整批变更。CLI 需重传 changes，MCP 可复用上次计划",
            json!({"planId":resource,"changes":changes}),
            &["planId"],
        ));
        tools.push(tool(
            "change_undo",
            "撤销本机最近一次批量写入，若目标已变化则停止",
            json!({"undoId":resource}),
            &["undoId"],
        ));
    }
    if execute {
        let mut run_query = page.clone();
        run_query["runId"] = resource.clone();
        run_query["afterEvent"]=json!({"type":"integer","minimum":0,"maximum":9007199254740991u64});
        tools.push(tool("run_batch_plan","按列表顺序或集合预览批量执行。串行共享局部变量，并行时隔离变量。实际发送前逐条复核来源与权限",json!({
            "requests":{"type":"array","maxItems":2000,"minItems":1,"items":{"type":"object","required":["id"],"properties":{"id":resource,"input":{"type":"object"}}}},
            "data":{"type":"array","minItems":1,"maxItems":2000,"items":{"type":"object","additionalProperties":{"type":"string"}},"description":"每行使用独立变量，需 --allow-input，不能与 iterations 共用"},"iterations":{"type":"integer","minimum":1,"maximum":2000},
            "collectionId":resource,"kind":{"type":"string","enum":["Case","Operation"],"description":"集合筛选，默认 Operation。仅运行用例请明确选择 Case"},"timing":{"type":"boolean","description":"逐条附带耗时分解"},"parallel":{"type":"integer","minimum":1,"maximum":8},"stopOnFailure":{"type":"boolean"}
        }),&[]));
        tools.push(tool("run_diff","对比同一会话内两个已结束的运行，按请求顺序比较状态、断言、字节与耗时",json!({"before":resource,"after":resource,"ignoreVolatile":{"type":"boolean"},"offset":page["offset"],"limit":page["limit"]}),&["before","after"]));
        tools.push(tool("run_list", "列出当前会话运行记录", page.clone(), &[]));
        tools.push(tool(
            "run_start",
            "仅发送已授权的计划一次，返回 runId。需先调用 run_plan 或 run_batch_plan",
            json!({"planId":resource}),
            &["planId"],
        ));
        tools.push(tool(
            "run_get",
            "按 runId 获取状态、耗时和断言汇总",
            run_query,
            &["runId"],
        ));
        tools.push(tool(
            "run_cancel",
            "按 runId 取消本机等待。远端可能已经收到请求",
            json!({"runId":resource}),
            &["runId"],
        ));
    }
    tools
}

fn validate(schema: &Value, args: &Value) -> Result<()> {
    let map = args.as_object().ok_or(INVALID)?;
    for k in schema["required"].as_array().unwrap() {
        if !map.contains_key(k.as_str().unwrap()) {
            return Err(INVALID);
        }
    }
    for (k, v) in map {
        let rule = &schema["properties"][k];
        let ok = match rule["type"].as_str() {
            Some("integer") => v.as_u64().is_some_and(|i| {
                (rule["minimum"].as_u64().unwrap()..=rule["maximum"].as_u64().unwrap()).contains(&i)
            }),
            Some("string") => v.as_str().is_some_and(|s| {
                s.chars().count() <= rule["maxLength"].as_u64().unwrap_or(256) as usize
                    && (rule["minLength"].is_null() || !s.trim().is_empty())
                    && (k == "text" || !s.chars().any(char::is_control))
            }),
            Some("object") => v.is_object(),
            Some("boolean") => v.is_boolean(),
            Some("array") => v.as_array().is_some_and(|list| {
                list.len() >= rule["minItems"].as_u64().unwrap_or(1) as usize
                    && list.len() <= rule["maxItems"].as_u64().unwrap_or(100) as usize
                    && list.iter().all(|item| {
                        if rule["items"]["type"] == "string" {
                            item.is_string()
                        } else {
                            item.is_object()
                        }
                    })
            }),
            _ => false,
        };
        if !ok
            || rule["enum"]
                .as_array()
                .is_some_and(|values| !values.contains(v))
        {
            return Err(INVALID);
        }
    }
    Ok(())
}

fn activity(path: &Path) -> Vec<Value> {
    crate::api::read_text(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
impl Session {
    pub fn new(ws: Workspace, ctx: Context, grant: Option<(&str, &str)>) -> Result<Self> {
        Self::configured(
            ws,
            ctx,
            Access {
                run: grant.map(|(id, origin)| RunAccess::single(id, origin)),
                ..Default::default()
            },
        )
    }
    pub fn configured(ws: Workspace, ctx: Context, access: Access) -> Result<Self> {
        let execution = access.run.map(|g| Execution::new(&ws, g)).transpose()?;
        let revision = ws.revision().map_err(|_| STALE)?;
        Ok(Self {
            desktop: None,
            revision,
            stale: false,
            ws: Arc::new(ws),
            ctx,
            tools: catalog(execution.is_some(), access.write),
            state: access.state,
            write: access.write,
            delete: access.write && access.delete,
            values: access.values,
            execution,
            load: None,
            protocol: None,
            mock: None,
            capture: None,
            search: None,
            diagnostics: None,
            changes: None,
        })
    }
    fn changed(ws: &Workspace, revision: &str) -> bool {
        !ws.unchanged() || ws.revision().as_deref() != Ok(revision)
    }
    pub fn poll_changes(&mut self) {
        if Self::changed(&self.ws, &self.revision) {
            let _ = self.refresh();
        }
    }
    /// 只共享不可变的项目快照。后台核对不持有执行权限，也不修改会话。
    pub fn check_in_background(&self) -> std::io::Result<thread::JoinHandle<bool>> {
        let ws = Arc::clone(&self.ws);
        let revision = self.revision.clone();
        thread::Builder::new()
            .name("wingapi-check".into())
            .spawn(move || Self::changed(&ws, &revision))
    }
    pub fn project_changed(&self) -> bool {
        self.ws.file_changed("") || self.ws.head_changed()
    }
    pub fn refresh(&mut self) -> Result<()> {
        self.stale = true;
        let ws = match self.state.as_deref() {
            Some(dir) => Workspace::open_indexed(&self.ws.root, dir),
            None => Workspace::open(&self.ws.root),
        }
        .map_err(|_| STALE)?;
        if ws.manifest.id != self.ws.manifest.id {
            return Err(STALE);
        }
        let version = ws.revision().map_err(|_| STALE)?;
        if self.revision != version {
            self.changes = None;
            self.search = None;
            self.diagnostics = None;
            if let Some(e) = &mut self.execution {
                e.revoke()
            }
            self.protocol = None;
            self.load = None;
            self.tools.retain(|tool| !tool["name"].as_str().is_some_and(|name| name.starts_with("load_") || name.starts_with("protocol_")));
            self.revision = version;
        }
        self.ws = Arc::new(ws);
        self.stale = false;
        Ok(())
    }
    fn audit(&self, action: &str, result: &Value) {
        let Some(dir) = &self.state else { return };
        let path = dir.join(format!("activity-{}.json", self.ws.local_key()));
        let mut recent = activity(&path);
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        recent.insert(0,json!({"time":at,"action":action,"files":result.get("files"),"runId":result.get("runId"),"undoId":result.get("undoId")}));
        recent.truncate(100);
        let _ = crate::api::atomic(&path, &json!(recent).to_string());
    }
    pub fn tools(&self) -> &[Value] {
        &self.tools
    }
    pub fn call(&mut self, name: &str, args: &Value) -> Result<Value> {
        if matches!(
            name,
            "capabilities_get"
                | "change_apply"
                | "change_undo"
                | "import_apply"
                | "run_plan"
                | "run_batch_plan"
                | "run_start"
        ) {
            self.check_desktop();
        }
        let spec = self
            .tools
            .iter()
            .find(|v| v["name"] == name)
            .ok_or(DENIED)?;
        validate(&spec["inputSchema"], args)?;
        if name == "project_refresh"
            || self.stale
                && !matches!(
                    name,
                    "protocol_status" | "protocol_stop" | "load_stop" | "load_status" | "mock_stop" | "capture_stop" | "capture_status" | "capture_clear"
                        | "mock_status"
                        | "run_get"
                        | "run_cancel"
                        | "run_list"
                        | "run_diff"
                )
        {
            self.refresh()?;
        }
        let key = args["id"].as_str().unwrap_or_default();
        let ws = self.ws.as_ref();
        let out = match name {
            "capabilities_get" => {
                json!({"version":env!("CARGO_PKG_VERSION"),"projectId":ws.manifest.id,
                "tools":self.tools.iter().map(|t|&t["name"]).collect::<Vec<_>>(),
                "write":self.write,"delete":self.delete,"limits":{"changes":2000,"parallel":8,"page":100,"resultBytes":131072},"revision":self.revision,"definitionValues":self.values,"execution":self.execution.as_ref().map(Execution::scope),
                "redacted":true,"uploads":self.execution.as_ref().is_some_and(Execution::has_uploads),"redirects":false})
            }
            "project_refresh" => {
                json!({"projectId":ws.manifest.id,"revision":self.revision,"items":ws.items.len()})
            }
            "load_plan" | "load_start" | "load_status" | "load_stop" => self.load_call(name, args)?,
            "mock_start" | "mock_update" | "mock_stop" | "mock_status" | "mock_plan" => {
                self.mock_call(name, args)?
            }
            name if name.starts_with("protocol_") => self.protocol_call(name,args)?,
            name if name.starts_with("capture_") => self.capture_call(name, args)?,
            "project_lint" => view::lint(ws, args)?,
            "resource_get" => view::resources(ws, args, self.values)?,
            "api_search" => self
                .search
                .get_or_insert_with(|| view::Search::new(ws))
                .search(ws, args),
            "git_status" | "git_diff" | "git_history" => view::git(ws, name, args)?,
            "activity_list" => {
                let history = self
                    .state
                    .as_ref()
                    .map(|d| activity(&d.join(format!("activity-{}.json", ws.local_key()))))
                    .unwrap_or_default();
                view::page(args, history.into_iter())
            }
            "script_scan" => scripts::scan(ws, args, self.values, &mut self.diagnostics)?,
            "script_check" => scripts::check(args)?,
            "change_preview" | "import_plan" => {
                self.changes = None;
                let plan = if name == "import_plan" {
                    changes::Plan::import(ws, args)?
                } else {
                    changes::Plan::new(ws, &args["changes"])?
                };
                let data = plan.preview(args);
                if self.write {
                    self.changes = Some(plan)
                }
                data
            }
            "change_apply" | "import_apply" | "change_undo" => {
                if !self.write || self.execution.as_mut().is_some_and(Execution::running) {
                    return Err(DENIED);
                }
                let dir = self.state.as_deref().ok_or(DENIED)?;
                let out = if name != "change_undo" {
                    let import = name == "import_apply";
                    let kind = if import { "import" } else { "edit" };
                    if !args["planId"]
                        .as_str()
                        .ok_or(INVALID)?
                        .starts_with(&format!("{kind}_{}_", self.revision))
                    {
                        return Err(STALE);
                    }
                    let plan = if import && args.get("text").is_some() {
                        changes::Plan::import(ws, args)?
                    } else if args.get("changes").is_some() {
                        changes::Plan::new(ws, &args["changes"])?
                    } else {
                        if args.get("collectionId").is_some() || args.get("includeSteps").is_some()
                        {
                            return Err(INVALID);
                        }
                        self.changes.take().ok_or(STALE)?
                    };
                    if plan.id != args["planId"] {
                        return Err(STALE);
                    }
                    if plan.deletes && !self.delete {
                        return Err(Fault(
                            "PERMISSION_DENIED",
                            "删除还需启动者授予 --allow-delete",
                        ));
                    }
                    plan.apply(ws, dir)?
                } else {
                    changes::undo(ws, dir, args["undoId"].as_str().ok_or(INVALID)?)?
                };
                self.audit(name, &out);
                let mut out = out;
                out["refreshed"] = json!(self.refresh().is_ok());
                out
            }
            "collection_list" | "model_search" | "model_get" => view::list(ws, name, args)?,
            "api_get" | "change_plan" | "run_plan" => {
                let item = view::item(ws, key)?;
                match name {
                    "api_get" => view::detail(ws, &item),
                    "change_plan" => {
                        if item.kind != "Operation" {
                            return Err(Fault("INVALID_ARGUMENT", "请选择接口 ID"));
                        }
                        json!({"action":"createCase","written":false,"draft":{
                            "kind":"Case","format":1,"id":crate::api::id("case"),"name":args["name"],
                            "operationRef":item.id,"service":item.service,"folder":item.folder,
                            "assert":[{"target":"status","equals":args["status"]}]
                        }})
                    }
                    _ => run::preview(ws, &self.ctx, &item, self.execution.as_mut(), args)?,
                }
            }
            "run_batch_plan" | "run_diff" | "run_list" | "run_start" | "run_get" | "run_cancel" => {
                self.execution
                    .as_mut()
                    .ok_or(DENIED)?
                    .call(ws, &self.ctx, name, args, || {
                        if let Some(grant) = &self.desktop {
                            desktop::Grant::replace(
                                self.state.as_deref().ok_or(DENIED)?,
                                ws,
                                Some(grant),
                                None,
                            )
                            .map_err(|_| DENIED)?;
                            self.desktop = None;
                        }
                        Ok(())
                    })?
            }
            _ => return Err(DENIED),
        };
        if matches!(name, "run_start" | "run_cancel" | "load_start" | "load_stop") {
            self.audit(name, &out)
        }
        let out = view::select(out, args)?;
        if out.to_string().len() > 128 * 1024 {
            return Err(Fault("RESULT_TOO_LARGE", "结果过大，请缩小查询范围"));
        }
        Ok(out)
    }
    /// 单次 CLI 在当前进程内预览、核对授权、等待结果，无需后台守护进程。
    pub fn run(&mut self, id: &str) -> Result<Value> {
        self.execute("run_plan", &json!({"id":id}))
    }
    pub fn execute(&mut self, name: &str, args: &Value) -> Result<Value> {
        let plan = self.call(name, args)?;
        if !plan["missingVariables"].is_null() {
            return Ok(json!({"error":{"code":"MISSING_VARIABLES","message":"请补齐缺失变量"},"missingVariables":plan["missingVariables"]}));
        }
        if !plan["ready"].as_bool().unwrap_or(false) {
            return Err(Fault("NOT_READY", "请先预览并检查环境与必填参数"));
        }
        if plan["planId"].is_null() {
            return Err(DENIED);
        }
        self.call("run_start", &json!({"planId":plan["planId"]}))?;
        self.execution.as_mut().ok_or(DENIED)?.wait()
    }
}
