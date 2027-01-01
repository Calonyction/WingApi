//! 实时模式只输出当前前台进程的记录，写项目必须显式指定 --apply。
use crate::commands::{flag, input, option};
use serde_json::{Value, json};
use std::{io::Write, path::Path};
use wingapi_app::{
    api::{Result, Workspace},
    capture::{self, Log, Mode},
};

pub(super) fn run(root: &Path, mut args: Vec<String>) -> Result<Value> {
    let action = if args.is_empty() {
        "help".to_owned()
    } else {
        args.remove(0)
    };
    if matches!(action.as_str(), "help" | "--help" | "-h") {
        return Ok(json!({"commands":[
            "capture list HAR|- [--filter TEXT]",
            "capture get HAR|- ID",
            "capture diff HAR|- BEFORE AFTER",
            "capture import HAR|- [--filter TEXT] [--id ID] [--as api|case|mock] [--name NAME] [--apply]",
            "capture start ORIGIN [--port 0] [--browser | --lan IP | --proxy-client IP] [--cert FILE --key FILE] [--count N [--out FILE.har]] [--details]",
            "capture browser-files DIR", "send ID --capture"],
            "info":"启动后逐行输出 JSON 摘要，--details 包含清洗后的详情。手机使用 --proxy-client 指定手机 IPv4，再将返回的服务器和端口填入 Wi-Fi 代理。仅放行指定来源，HTTPS 只显示隧道。先恢复原代理，再按 Ctrl+C 停止。"}));
    }
    if action == "start" {
        return live(args);
    }
    if action == "browser-files" && args.len() == 1 {
        return Ok(json!({"directory":capture::browser_files(Path::new(&args[0]))?}));
    }
    let filter = option(&mut args, "--filter")?.unwrap_or_default();
    let apply = flag(&mut args, "--apply");
    let kind = option(&mut args, "--as")?;
    let name = option(&mut args, "--name")?;
    let id = option(&mut args, "--id")?;
    if action != "import" && (apply || kind.is_some() || name.is_some() || id.is_some()) {
        return Err("仅 import 可指定写入选项".into());
    }
    let source = args.first().ok_or("请指定 HAR 文件或 -")?;
    let (log, skipped) = capture::har::read(&input(source)?)?;
    let (_, _, evicted) = log.stats();
    let get = |s: &str| log.get(s.parse().map_err(|_| "请填写记录编号")?);
    match (action.as_str(), &args[1..]) {
        ("list", []) => Ok(
            json!({"items":log.rows(&filter).iter().map(|e|e.summary()).collect::<Vec<_>>(),"skipped":skipped,"evicted":evicted}),
        ),
        ("get", [id]) if filter.is_empty() => Ok(json!(&*get(id)?)),
        ("diff", [a, b]) if filter.is_empty() => {
            Ok(capture::diff(get(a)?.as_ref(), get(b)?.as_ref(), true))
        }
        ("import", []) => {
            let rows = match id {
                Some(key) if filter.is_empty() => vec![get(&key)?],
                Some(_) => return Err("请选择 --filter 或 --id".into()),
                None => log.rows(&filter),
            };
            let batch = capture::batch(
                &rows,
                name.as_deref().unwrap_or("Capture"),
                kind.as_deref().unwrap_or("api"),
            )?;
            let mut out = json!({"written":apply,"count":batch.items.len(),"preview":batch.preview(100),"skipped":skipped,"evicted":evicted});
            if apply {
                let mut ws = Workspace::open(root)?;
                let count = ws.import(batch)?;
                out["ids"] = json!(
                    ws.items
                        .iter()
                        .rev()
                        .take(count)
                        .rev()
                        .map(|i| &i.id)
                        .collect::<Vec<_>>()
                );
            }
            Ok(out)
        }
        _ => Err("请查看 wingapi capture help".into()),
    }
}

fn live(mut args: Vec<String>) -> Result<Value> {
    let mode = if flag(&mut args, "--browser") {
        Mode::Browser
    } else if let Some(ip) = option(&mut args, "--proxy-client")? {
        Mode::Forward(ip.parse().map_err(|_| "请指定允许接入的设备 IPv4")?)
    } else if let Some(ip) = option(&mut args, "--lan")? {
        Mode::Mobile(ip.parse().map_err(|_| "请填写本机局域网 IPv4")?)
    } else {
        Mode::Local
    };
    let details = flag(&mut args, "--details");
    let port = option(&mut args, "--port")?
        .as_deref()
        .unwrap_or("0")
        .parse()
        .map_err(|_| "端口无效")?;
    let count = option(&mut args, "--count")?
        .map(|v| v.parse::<u64>())
        .transpose()
        .map_err(|_| "条数无效")?
        .unwrap_or(u64::MAX);
    let out = option(&mut args, "--out")?;
    if let Some(path) = &out
        && (count > 1000
            || Path::new(path).exists()
            || !path.to_ascii_lowercase().ends_with(".har"))
    {
        return Err("导出请指定 --count 1..1000 和新的 .har 文件".into());
    }
    let cert = option(&mut args, "--cert")?;
    let key = option(&mut args, "--key")?;
    let identity = match (&cert, &key) {
        (Some(c), Some(k)) if matches!(mode, Mode::Local | Mode::Mobile(_)) => {
            Some((Path::new(c), Path::new(k)))
        }
        (None, None) => None,
        _ => return Err("本机或手机模式需同时指定 --cert 和 --key".into()),
    };
    let [upstream] = args.as_slice() else {
        return Err("请指定唯一的上游来源".into());
    };
    if count == 0 {
        return Err("条数必须大于 0".into());
    }
    let log = Log::default();
    let server = capture::start(log.clone(), upstream, port, mode, identity)?;
    let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
    writeln!(
        stdout,
        "{}",
        json!({"url":server.url,"origin":server.upstream,"running":true})
    )
    .map_err(|e| e.to_string())?;
    let mut last = 0;
    let mut rows = Vec::with_capacity(32);
    while last < count {
        stdout.flush().map_err(|e| e.to_string())?;
        log.wait_batch(last, count, &mut rows);
        for row in rows.drain(..) {
            if row.id > last + 1 {
                writeln!(stdout, "{}", json!({"dropped":row.id-last-1}))
                    .map_err(|e| e.to_string())?;
            }
            last = row.id;
            if details {
                serde_json::to_writer(&mut stdout, &*row)
            } else {
                serde_json::to_writer(&mut stdout, &row.summary_ref())
            }
            .map_err(|e| e.to_string())?;
            writeln!(stdout).map_err(|e| e.to_string())?;
            if last >= count {
                break;
            }
        }
    }
    stdout.flush().map_err(|e| e.to_string())?;
    if let Some(path) = out {
        let rows: Vec<_> = log
            .rows("")
            .into_iter()
            .take_while(|e| e.id <= count)
            .collect();
        if rows.len() as u64 != count {
            return Err("抓包记录超出内存上限，请缩小导出条数".into());
        }
        capture::har::save(Path::new(&path), &rows)?;
    }
    Ok(Value::Null)
}
