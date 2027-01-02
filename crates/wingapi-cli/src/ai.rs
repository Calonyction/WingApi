//! CLI 和 MCP 只从启动参数取得权限。标准输入中的 JSON 不能改变项目、来源或授权。
use crate::{
    commands::{flag, option},
    mcp,
};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
};
use wingapi_app::{
    api::{Context, Result, Vars, Workspace, read_text},
    automation::{self, Access, Fault, RunAccess, Session},
};

pub(super) const MAX_INPUT: u64 = 40 * 1024 * 1024;

fn arguments(raw: &str) -> Result<Value> {
    let mut buf = String::new();
    let text = if raw == "-" {
        std::io::stdin()
            .take(MAX_INPUT + 1)
            .read_to_string(&mut buf)
            .map_err(|_| "读取失败")?;
        &buf
    } else {
        raw
    };
    if text.len() > MAX_INPUT as usize {
        return Err("输入过大".into());
    }
    serde_json::from_str(text).map_err(|_| "请输入 JSON 对象".into())
}
fn number(args: &mut Vec<String>, name: &str, default: u64) -> Result<u64> {
    option(args, name)?.map_or(Ok(default), |s| {
        s.parse().map_err(|_| format!("{name} 需为正整数"))
    })
}
fn repeated(args: &mut Vec<String>, key: &str) -> Result<Vec<String>> {
    let mut values = Vec::new();
    while let Some(v) = option(args, key)? {
        values.push(v)
    }
    Ok(values)
}
pub(super) fn state_dir() -> Option<PathBuf> {
    wingapi_app::storage::state_dir().map(|path| path.join("automation"))
}
fn help() -> Value {
    json!({"usage":"wingapi --project DIR <command> [--env NAME] [--base-url URL] [--env-file FILE]",
        "documentation":"wingapi docs help · 使用独立的本地 CLI 编辑双语文档和站点大纲，按文件权限访问，使用 --if-match 校验版本，支持 --dry-run",
        "commands":["ai tools","ai search [TEXT]","ai get ID","ai preview ID","ai TOOL [JSON|-]",
        "ai capture_list --allow-capture --capture-file HAR","ai capture_plan - --allow-capture --capture-file HAR --allow-values","ai capture_apply PLAN_ID - --allow-capture --capture-file HAR --allow-values --allow-write",
        "ai import_plan -","ai import_apply - --allow-write","ai script_scan -","ai script_check -","ai project_lint","ai plan -","ai apply PLAN_ID - --allow-write","ai undo UNDO_ID --allow-write",
        "ai run ID [JSON|-] --allow-origin ORIGIN","ai batch - --allow-collection ID --allow-origin ORIGIN --max-runs N","ai run_batch_plan|batch --plan FILE [--data CSV/JSON --allow-input] --allow-run ID --allow-origin ORIGIN --max-runs N","load help","mcp --allow-load-plan FILE --allow-origin ORIGIN",
        "mcp [--stdio] [--allow-mock] [--allow-write] [--allow-run ID --allow-origin ORIGIN]","mcp config","mcp --allow-protocol FILE --allow-origin ORIGIN [--allow-messages]","mcp --allow-run ID --allow-origin ORIGIN [--allow-events] [--allow-body-diff]","mcp --allow-load ID --allow-origin ORIGIN [参数见 load help]"],
        "access":{"capture":"--allow-capture [--capture-file HAR] 允许读取抓包摘要。详情需 --allow-values，MCP 实时启动需 --capture-origin ORIGIN","mock":"--allow-mock 仅 MCP 会话可手动启动本机模拟服务，保存需要 --allow-write","read":"--allow-values 可读取已保存的脱敏定义和脚本源码，不读取桌面钥匙串",
        "write":"--allow-write 仅当前项目，删除需同时指定 --allow-delete，写入必须核对 planId，支持撤销最后一批",
        "execution":"--allow-run ID 可重复，或 --allow-collection ID。--allow-origin ORIGIN 必填，--max-runs 1..2000，--ttl 1..3600 秒",
        "cookies":"--cookies 仅在串行批次内自动保存并回传同源 Cookie，默认关闭",
        "reports":"ai run 和 ai batch 支持 --format json|ndjson|junit",
        "batch":"requests 数组显式选择步骤，或使用 collectionId 和 kind=Case 仅运行用例。默认按集合选择 Operation，可能含写入。","inputs":"--allow-input 允许 input 中覆盖 vars、params、headers、query、cookies 和 body",
        "results":"--allow-result 可重复指定非敏感标量、响应头或数组字段，如 $.data[*].id、header.X-Trace-Id。resultInfo 说明数组长度或未返回值的原因",
        "extra":"--allow-scripts 允许受限脚本，--upload-file 字段名=路径，二进制文件用 @body"},
        "default":"桌面关闭也可使用。默认只读和脱敏，标准输入使用 -，默认只授权一次发送。"})
}

pub(super) fn run(root: &Path, cmd: &str, mut args: Vec<String>) -> Result<Value> {
    if args.is_empty() && cmd == "ai"
        || matches!(
            args.first().map(String::as_str),
            Some("help" | "-h" | "--help")
        )
    {
        return Ok(help());
    }
    if cmd == "ai" && args == ["tools"] {
        return Ok(json!({"tools":automation::read_only_tools()}));
    }
    let state = state_dir()
        .filter(|dir| dir.is_absolute() && root.canonicalize().is_ok_and(|r| !dir.starts_with(r)));
    let ws = match &state {
        Some(dir) => Workspace::open_indexed(root, dir),
        None => Workspace::open(root),
    }
    .map_err(|_| "无法加载指定的 WingApi 工作区，请检查 wingapi.yaml 和项目文件")?;
    let allow_mock = cmd == "mcp" && flag(&mut args, "--allow-mock");
    let capture = flag(&mut args, "--allow-capture");
    let upstream = option(&mut args, "--capture-origin")?;
    let har = option(&mut args, "--capture-file")?;
    if (upstream.is_some() && cmd != "mcp") || (!capture && (upstream.is_some() || har.is_some())) {
        return Err("请指定 --allow-capture，实时抓包来源仅限 MCP".into());
    }
    if cmd == "mcp" && args == ["config"] {
        let mut config = automation::config(
            &std::env::current_exe().map_err(|_| "无法定位 CLI")?,
            &ws.root,
        );
        if allow_mock {
            config["mcpServers"]["wingapi"]["args"]
                .as_array_mut()
                .unwrap()
                .push(json!("--allow-mock"));
        }
        if capture {
            let args = config["mcpServers"]["wingapi"]["args"].as_array_mut().unwrap();
            args.push(json!("--allow-capture"));
            if let Some(origin) = upstream {
                args.extend([json!("--capture-origin"), json!(wingapi_app::capture::origin(&origin)?)]);
            }
            if let Some(path) = har {
                args.extend([json!("--capture-file"), json!(path)]);
            }
        }
        return Ok(config);
    }
    if let Some(key) = option(&mut args, "--desktop-grant")? {
        if allow_mock || capture || args.iter().any(|a| a.starts_with("--") && a != "--stdio") {
            return Err("桌面预设不能叠加其他授权参数".into());
        }
        let root = ws.root.clone();
        let session = Session::desktop(ws, state.ok_or("请检查本机状态目录")?, &key)
            .map_err(|e| e.1.to_string())?;
        return dispatch(session, &root, cmd, args);
    }
    let mut ctx = Context {
        environment: option(&mut args, "--env")?.unwrap_or_default(),
        ..Default::default()
    };
    if let Some(path) = option(&mut args, "--env-file")? {
        let data = read_text(Path::new(&path)).map_err(|_| "无法读取本机环境文件")?;
        let vars: Vars =
            serde_json::from_str(&data).map_err(|_| "本机环境文件应为字符串键值 JSON")?;
        ctx.local
            .values
            .insert(wingapi_app::hooks::env_key(&ctx.environment), vars);
    }
    if let Some(base) = option(&mut args, "--base-url")? {
        ctx.runtime.insert("baseUrl".into(), base);
    }
    if cmd == "mcp"
        && let Some(file) = option(&mut args, "--allow-protocol")?
    {
        if allow_mock || capture {
            return Err("协议调用请使用独立的 MCP 会话".into());
        }
        let origin = option(&mut args, "--allow-origin")?.ok_or("请明确授权协议来源")?;
        let show = flag(&mut args, "--allow-messages");
        let text = read_text(Path::new(&file))?;
        let root = ws.root.clone();
        let mut session = Session::configured(
            ws,
            ctx,
            Access {
                state,
                ..Default::default()
            },
        )
        .map_err(|e| e.1.to_owned())?;
        session
            .enable_protocol(&text, &origin, show)
            .map_err(|_| "请检查协议配置与授权来源")?;
        return dispatch(session, &root, cmd, args);
    }
    let configure = |session: &mut Session| -> Result<()> {
        if capture {
            let text = har.as_deref().map(|p| read_text(Path::new(p))).transpose()?;
            session.enable_capture(upstream.as_deref(), text.as_deref()).map_err(|e|e.1.to_string())?;
        }
        Ok(())
    };
    if cmd == "mcp" && args.iter().any(|k| matches!(k.as_str(), "--allow-load" | "--allow-load-plan")) {
        let ids = if let Some(path) = option(&mut args, "--allow-load-plan")? {
            if path == "-" {
                return Err("MCP 计划需指定本地文件".into());
            }
            super::load::ids(&path)?
        } else {
            vec![option(&mut args, "--allow-load")?.ok_or("缺少压测目标")?]
        };
        let (config, origin, post) = super::load::options(&mut args)?;
        let root = ws.root.clone();
        let mut session = Session::configured(ws, ctx, Access {state, ..Default::default()})
            .map_err(|e| e.1.to_string())?;
        configure(&mut session)?;
        session.enable_load_steps(ids, origin, post, config).map_err(|e| e.1.to_string())?;
        if allow_mock {
            session.enable_mock();
        }
        return dispatch(session, &root, cmd, args);
    }
    let mut ids = repeated(&mut args, "--allow-run")?;
    let collection = option(&mut args, "--allow-collection")?;
    let origin = option(&mut args, "--allow-origin")?;
    let write = flag(&mut args, "--allow-write");
    let delete = flag(&mut args, "--allow-delete");
    if delete && !write {
        return Err("删除还需指定 --allow-write".into());
    }
    let values = flag(&mut args, "--allow-values");
    let denied = || Fault("PERMISSION_DENIED", "发送需要资源和 --allow-origin 授权").json();
    let run = if let Some(origin) = origin {
        let mut grant = RunAccess::single("", &origin);
        grant.quota = number(&mut args, "--max-runs", 1)? as usize;
        grant.ttl = number(&mut args, "--ttl", 300)?;
        grant.scripts = flag(&mut args, "--allow-scripts");
        grant.cookies = flag(&mut args, "--cookies");
        if grant.cookies
            && cmd == "ai"
            && args
                .first()
                .is_none_or(|s| s != "batch" && s != "run_batch_plan")
        {
            return Err("--cookies 仅用于串行批次".into());
        }
        grant.inputs = flag(&mut args, "--allow-input");
        grant.events = cmd=="mcp" && flag(&mut args,"--allow-events");
        grant.body_diff = cmd=="mcp" && flag(&mut args,"--allow-body-diff");
        grant.results = repeated(&mut args, "--allow-result")?;
        for kv in repeated(&mut args, "--upload-file")? {
            let (key, path) = kv.split_once('=').ok_or("上传参数需要 字段名=文件路径")?;
            if key.is_empty() || grant.uploads.insert(key.to_owned(), path.into()).is_some() {
                return Err("上传字段重复或为空".into());
            }
        }
        if cmd == "ai"
            && args.first().is_some_and(|s| s == "run")
            && args.len() >= 2
            && ids.is_empty()
            && collection.is_none()
        {
            ids.push(args[1].clone())
        }
        grant.ids = ids;
        grant.collection = collection;
        Some(grant)
    } else {
        if !ids.is_empty()
            || collection.is_some()
            || cmd == "ai" && matches!(args.first().map(String::as_str), Some("run" | "batch"))
        {
            if cmd == "mcp" {
                return Err("请同时指定允许的资源和 --allow-origin".into());
            }
            return Ok(denied());
        }
        None
    };
    let root = ws.root.clone();
    let mut session = match Session::configured(
        ws,
        ctx,
        Access {
            write,
            delete,
            values,
            state,
            run,
        },
    ) {
        Ok(s) => s,
        Err(e) if cmd == "mcp" => return Err(e.1.into()),
        Err(e) => return Ok(e.json()),
    };
    configure(&mut session)?;
    if allow_mock {
        session.enable_mock();
    }
    dispatch(session, &root, cmd, args)
}

fn dispatch(mut session: Session, root: &Path, cmd: &str, args: Vec<String>) -> Result<Value> {
    if cmd == "mcp" {
        if !(args.is_empty() || args == ["--stdio"]) {
            return Err("请查看 wingapi mcp help，检查权限和参数".into());
        }
        mcp::serve(&mut session, root).map_err(|_| "MCP 标准流已断开")?;
        return Ok(Value::Null);
    }
    let invalid = || Fault("INVALID_ARGUMENT", "请查看 wingapi ai help").json();
    if matches!(args.first().map(String::as_str), Some("batch" | "run_batch_plan")) {
        let mut args = args;
        let path = option(&mut args, "--plan")?;
        let data = option(&mut args, "--data")?;
        let plan = match (path, args.as_slice()) {
            (Some(file), [_]) => crate::commands::input(&file)?,
            (None, [_, _]) => args.pop().unwrap(),
            _ => return Ok(invalid()),
        };
        let Ok(mut plan) = arguments(&plan) else { return Ok(invalid()) };
        if let Some(path) = data {
            if !plan.is_object() || plan.get("data").is_some() || plan.get("iterations").is_some() {
                return Ok(invalid());
            }
            plan["data"] = wingapi_app::postman::batch_data(Path::new(&path))?;
        }
        let result = if args[0] == "batch" {
            session.execute("run_batch_plan", &plan)
        } else {
            session.call("run_batch_plan", &plan)
        };
        return Ok(result.unwrap_or_else(|e| e.json()));
    }
    let result = match args.as_slice() {
        [tool] if tool == "tools" => return Ok(json!({"tools":session.tools()})),
        [tool, id] if tool == "run" => session.run(id),
        [tool, id, s] if tool == "run" => {
            let Ok(input) = arguments(s) else {
                return Ok(invalid());
            };
            session.execute("run_plan", &json!({"id":id,"input":input}))
        }
        [tool, q] if tool == "search" => session.call("api_search", &json!({"query":q})),
        [tool] if tool == "search" => session.call("api_search", &json!({})),
        [tool, id] if tool == "get" || tool == "preview" => session.call(
            if tool == "get" { "api_get" } else { "run_plan" },
            &json!({"id":id}),
        ),
        [tool, plan, s] if tool == "capture_apply" => {
            let Ok(doc) = arguments(s) else {
                return Ok(invalid());
            };
            session.call("capture_plan", &doc).and_then(|_| {
                session.call("import_apply", &json!({"planId":plan}))
            })
        }
        [tool, plan, s] if tool == "apply" => {
            let Ok(mut doc) = arguments(s) else {
                return Ok(invalid());
            };
            if !doc.is_object() {
                return Ok(invalid());
            }
            doc["planId"] = json!(plan);
            session.call("change_apply", &doc)
        }
        [tool, key] if tool == "undo" => session.call("change_undo", &json!({"undoId":key})),
        [tool] => session.call(tool, &json!({})),
        [tool, s] => match arguments(s) {
            Ok(args) if tool == "plan" => session.call("change_preview", &args),
            Ok(args) => session.call(tool, &args),
            Err(_) => return Ok(invalid()),
        },
        _ => return Ok(invalid()),
    };
    Ok(result.unwrap_or_else(|e| e.json()))
}
