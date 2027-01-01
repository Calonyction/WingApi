//! 仅显式确认才发送，CLI 和 MCP 共用启动参数与不可变的压测计划。
use crate::commands::{flag, option, variable_store};
use serde_json::{Value, json};
use std::path::Path;
use wingapi_app::{
    api::{Context, Result, Workspace},
    load::{Config, Plan},
    storage,
};

pub fn options(args: &mut Vec<String>) -> Result<(Config, String, bool)> {
    let mut cfg = Config::default();
    let mut number = |key: &str, default: u64| -> Result<u64> {
        option(args, key)?.map_or(Ok(default), |s| {
            s.parse().map_err(|_| format!("{key} 需要非负整数"))
        })
    };
    cfg.concurrency = number("--concurrency", cfg.concurrency as u64)?
        .try_into()
        .map_err(|_| "并发过大")?;
    cfg.rps = number("--rps", cfg.rps)?;
    cfg.duration = number("--duration", cfg.duration)?;
    cfg.warmup = number("--warmup", cfg.warmup)?;
    cfg.timeout_ms = number("--timeout-ms", cfg.timeout_ms)?;
    cfg.validate()?;
    let origin = option(args, "--allow-origin")?.ok_or("请用 --allow-origin 限定测试来源")?;
    Ok((cfg, origin, flag(args, "--allow-post")))
}

pub fn run(root: &Path, mut args: Vec<String>) -> Result<Value> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        return Ok(
            json!({"usage":"wingapi --project DIR load ID --allow-origin ORIGIN [--env NAME] [--base-url URL] [--allow-post] [--confirm-test]",
            "defaults":Config::default(),"options":"--concurrency 1..32 --rps 0..100 (0 为固定并发，仍限 100/s) --duration 1..60 --warmup 0..10 --timeout-ms 1..30000",
            "safety":"默认仅预览。仅可对有权测试的非生产环境使用 --confirm-test。POST 另需 --allow-post。Ctrl+C 终止。",
            "mcp":"mcp --allow-load ID --allow-origin ORIGIN 同样支持上述压测参数，5 分钟内仅可启动一次"}),
        );
    }
    let confirm = flag(&mut args, "--confirm-test");
    let env = option(&mut args, "--env")?.unwrap_or_default();
    let base = option(&mut args, "--base-url")?;
    let (cfg, origin, post) = options(&mut args)?;
    let [id] = args.as_slice() else {
        return Err("只接受一个已保存的接口或用例，请查看 load help".into());
    };
    let ws = Workspace::open(root)?;
    let mut ctx = Context {
        environment: env,
        local: variable_store(&ws)?.load(storage::load_local)?,
        ..Default::default()
    };
    if let Some(base) = base {
        ctx.runtime.insert("baseUrl".into(), base);
    }
    let plan = Plan::new(&ws.manifest, &ws.resolve_saved(id)?, &ctx, cfg)?;
    plan.authorize(&origin, post)?;
    if !confirm {
        return Ok(json!({"state":"preview","plan":plan.preview(),"sent":0}));
    }
    plan.start(&origin, post)?.wait()
}
