//! 启动权限只来自命令行。计划文件只能选择步骤，不能指定来源或放宽限额。
use crate::commands::{flag, input, option, variable_store};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::Path,
    time::{Duration, Instant},
};
use wingapi_app::{
    api::{Context, Result, Vars, Workspace, read_text},
    load::{Config, Plan, Profile},
    storage,
};

pub fn ids(path: &str) -> Result<Vec<String>> {
    let data: Value = serde_json::from_str(&input(path)?).map_err(|_| "压测计划需要 JSON 对象")?;
    if data.as_object().is_none_or(|o| {
        o.keys().any(|k| {
            !matches!(
                k.as_str(),
                "requests" | "stopOnFailure" | "parallel" | "timing"
            )
        })
    }) || data.get("parallel").is_some_and(|v| v != 1)
        || data.get("stopOnFailure").is_some_and(|v| v != true)
    {
        return Err("仅支持串行 requests 计划，步骤失败时结束当轮".into());
    }
    data["requests"]
        .as_array()
        .filter(|a| (1..=100).contains(&a.len()))
        .ok_or("计划需要 1–100 个明确的请求")?
        .iter()
        .map(|r| {
            r["id"]
                .as_str()
                .filter(|id| !id.is_empty() && r.as_object().is_some_and(|o| o.len() == 1))
                .map(String::from)
                .ok_or_else(|| "压测步骤只接受 id，动态参数请使用 --data".into())
        })
        .collect()
}
pub fn options(args: &mut Vec<String>) -> Result<(Profile, String, bool)> {
    let mut p = Profile::default();
    let stages = option(args, "--stages")?;
    let vus = option(args, "--vus")?;
    if stages.is_some() && args.iter().any(|k| k == "--rps" || k == "--duration")
        || vus.is_some()
            && (stages.is_some() || args.iter().any(|k| k == "--rps" || k == "--concurrency"))
    {
        return Err("--stages 与 --duration、--rps 互斥，--vus 使用固定并发".into());
    }
    let mut number = |key: &str, default: u64| {
        option(args, key)?.map_or(Ok(default), |s| {
            s.parse::<u64>().map_err(|_| format!("{key} 需要非负整数"))
        })
    };
    let cfg = &mut p.config;
    cfg.concurrency = number("--concurrency", cfg.concurrency as u64)?
        .try_into()
        .map_err(|_| "并发过大")?;
    cfg.rps = number("--rps", cfg.rps)?;
    cfg.duration = number("--duration", cfg.duration)?;
    cfg.warmup = number("--warmup", cfg.warmup)?;
    cfg.timeout_ms = number("--timeout-ms", cfg.timeout_ms)?;
    if let Some(v) = vus {
        cfg.concurrency = v.parse().map_err(|_| "--vus 需要 1–32")?;
        cfg.rps = 0
    }
    if let Some(text) = stages {
        p.stages(&text)?
    }
    if let Some(text) = option(args, "--interval")? {
        p.interval = Some(
            text.strip_suffix('s')
                .unwrap_or(&text)
                .parse()
                .map_err(|_| "统计间隔需要秒数")?,
        )
    }
    if let Some(text) = option(args, "--threshold")? {
        p.thresholds(&text)?
    }
    if let Some(path) = option(args, "--data")? {
        p.data(Path::new(&path))?
    }
    p.cookies = flag(args, "--cookies");
    let origin = option(args, "--allow-origin")?.ok_or("请用 --allow-origin 限定测试来源")?;
    Ok((p, origin, flag(args, "--allow-post")))
}

pub fn run(root: &Path, mut args: Vec<String>) -> Result<Value> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        return Ok(
            json!({"usage":"wingapi --project DIR load (ID | --plan FILE|-) --allow-origin ORIGIN [--env NAME] [--env-file FILE] [--base-url URL] [--allow-post] [--confirm-test]",
            "defaults":Config::default(),"options":"--concurrency 1..32 --rps 0..100 (0 为固定并发，仍限 100/s) --duration 1..60 --warmup 0..10 --timeout-ms 1..30000",
            "stages":"--stages 10:20s,30:20s,50:20s 替代 --rps 和 --duration，总时长最多 60 秒。所有步骤共用 HTTP RPS",
            "report":"--format json|ndjson --interval 1s --threshold 'p95<500,errorRate<1%'。未达标退出 4，未发出或无样本不通过",
            "flow":"--plan 使用 ai batch 的串行 requests，每项仅 id。--vus 1..32 固定并发。--data CSV/JSON 按轮循环，--cookies 每轮隔离。仅支持声明式断言和非临时提取，无脚本和上传",
            "safety":"默认仅预览。仅可对有权测试的非生产环境使用 --confirm-test。POST 另需 --allow-post。Ctrl+C 终止。",
            "mcp":"mcp --allow-load ID 或 --allow-load-plan FILE 同样支持负载参数，5 分钟内仅可启动一次"}),
        );
    }
    let confirm = flag(&mut args, "--confirm-test");
    let env = option(&mut args, "--env")?.unwrap_or_default();
    let base = option(&mut args, "--base-url")?;
    let env_file = option(&mut args, "--env-file")?;
    let format = option(&mut args, "--format")?.unwrap_or_else(|| "json".into());
    if !matches!(format.as_str(), "json" | "ndjson") {
        return Err("压测支持 json 或 ndjson".into());
    }
    let (mut p, origin, post) = options(&mut args)?;
    let path = option(&mut args, "--plan")?;
    let ids = match (path, args.as_slice()) {
        (Some(file), []) => ids(&file)?,
        (None, [id]) if !id.starts_with('-') => vec![id.clone()],
        _ => return Err("请指定一个接口或用例 ID，或 --plan FILE".into()),
    };
    let ws = Workspace::open(root)?;
    let mut ctx = Context {
        environment: env,
        local: variable_store(&ws)?.load(storage::load_local)?,
        ..Default::default()
    };
    if let Some(path) = env_file {
        let vars: Vars = serde_json::from_str(&read_text(Path::new(&path))?)
            .map_err(|_| "本机环境文件应为字符串键值 JSON")?;
        ctx.local
            .values
            .entry(wingapi_app::hooks::env_key(&ctx.environment))
            .or_default()
            .extend(vars);
    }
    if let Some(base) = base {
        ctx.runtime.insert("baseUrl".into(), base);
    }
    if format == "ndjson" {
        p.interval.get_or_insert(1);
    }
    let interval = p.interval.unwrap_or(1);
    let items = ids
        .iter()
        .map(|id| ws.resolve_saved(id))
        .collect::<Result<Vec<_>>>()?;
    let plan = Plan::batch(&ws.manifest, items, &ctx, p)?;
    plan.authorize(&origin, post)?;
    if !confirm {
        return Ok(json!({"state":"preview","plan":plan.preview(),"sent":0}));
    }
    let run = plan.start(&origin, post)?;
    if format == "json" {
        return run.wait();
    }
    let mut next = Instant::now() + Duration::from_secs(interval);
    let mut stdout = std::io::stdout().lock();
    while !run.finished() {
        std::thread::sleep(Duration::from_millis(30));
        if Instant::now() >= next && !run.finished() {
            let r = run.snapshot();
            let window = r["intervals"].as_array().and_then(|a| {
                a.iter().rev().find(|w| {
                    w["endSec"].as_u64().unwrap_or_default() * 1000
                        <= r["elapsedMs"].as_u64().unwrap_or_default()
                })
            });
            let event = json!({"event":"progress","runId":r["runId"],"state":r["state"],"elapsedMs":r["elapsedMs"],"finished":r["finished"],"failed":r["failed"],"dropped":r["dropped"],"rps":r["rps"],"latencyMs":r["latencyMs"],"window":window});
            writeln!(stdout, "{event}")
                .and_then(|_| stdout.flush())
                .map_err(|_| "压测输出已断开")?;
            next += Duration::from_secs(interval);
        }
    }
    let data = run.wait()?;
    Ok(json!({"event":"summary","state":data["state"],"data":data}))
}
