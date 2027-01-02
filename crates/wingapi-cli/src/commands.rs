use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
};
use wingapi_app::{
    api::*,
    cancellation,
    postman::{self, packages},
    storage::{self, Storage, Store},
};

pub(super) fn option(args: &mut Vec<String>, key: &str) -> Result<Option<String>> {
    if let Some(idx) = args.iter().position(|s| s == key) {
        args.remove(idx);
        if idx == args.len() {
            return Err(format!("{key} 缺少参数"));
        }
        return Ok(Some(args.remove(idx)));
    }
    Ok(None)
}
pub(super) fn flag(args: &mut Vec<String>, key: &str) -> bool {
    if let Some(i) = args.iter().position(|s| s == key) {
        args.remove(i);
        return true;
    }
    false
}
pub(super) fn input(source: &str) -> Result<String> {
    if source != "-" {
        return read_text(Path::new(source));
    }
    let mut s = String::new();
    std::io::stdin()
        .take(32 * 1024 * 1024 + 1)
        .read_to_string(&mut s)
        .map_err(|e| e.to_string())?;
    Ok(s)
}
fn inspect(source: &str, steps: bool) -> Result<(Batch, wingapi_app::compat::Report)> {
    let path = Path::new(source);
    if source != "-" && path.is_dir() {
        inspect_postman_directory(path, steps)
    } else {
        inspect_import(&input(source)?, steps)
    }
}
fn arg(args: &[String]) -> Result<&str> {
    args.first()
        .map(String::as_str)
        .ok_or_else(|| "缺少接口 ID、文件或名称".into())
}
pub(super) fn variable_store(ws: &Workspace) -> Result<Store> {
    Ok(Store::new(
        ws,
        &storage::state_dir().ok_or("无法获取本机变量目录")?,
    ))
}
pub fn run(mut args: Vec<String>, format: &mut String) -> Result<Value> {
    let root = PathBuf::from(option(&mut args, "--project")?.unwrap_or_else(|| ".".into()));
    if args.is_empty() || matches!(args[0].as_str(), "help" | "-h" | "--help") {
        return Ok(
            json!({"usage":"wingapi [--project DIR] <command>","commands":["init [DIR]","collections","new NAME","packages list|install NAME@VERSION [--file PATH]|remove NAME@VERSION","postman-run COLLECTION --allow-origin ORIGIN [--data FILE] [--env NAME] [--allow-scripts] [--cookies] [--vault-key KEY]","import FILE|DIR|- [--include-steps] [--enable-postman-scripts] [--storage local|shared|keychain|template] [--dry-run] [--collection NAME]","list [SEARCH]","preview ID [--env NAME]","curl ID","protocol FILE|- [--env NAME] [--var KEY=VALUE]","diff BEFORE AFTER [--ignore-volatile]","send ID [--events] [--capture] [--allow-scripts] [--allow-run-request] [--vault-key KEY] [--allow-script-origin ORIGIN] [--env NAME] [--var key=value] [--output FILE] [--allow-upload] [--ca-cert FILE] [--client-cert FILE] [--client-key FILE]","case ID NAME [--bind] [--status 200]","check","git","docs help","capture help","mock help","load help","ai help","mcp [--stdio] [--allow-mock]","mcp config [--allow-mock]","verify","probe /lab/echo"]}),
        );
    }
    let cmd = args.remove(0);
    if cmd == "ai" && matches!(args.first().map(String::as_str), Some("run" | "batch")) {
        *format = option(&mut args, "--format")?.unwrap_or_else(|| "json".into());
        if !matches!(format.as_str(), "json" | "ndjson" | "junit") {
            return Err("报告格式仅支持 json、ndjson 或 junit".into());
        }
    }
    if cmd == "protocol" {
        return super::protocol::run(&root, args);
    }
    if cmd == "diff" {
        let ignore = flag(&mut args, "--ignore-volatile");
        let [before, after] = args.as_slice() else {
            return Err("请提供前后两份响应文件".into());
        };
        let body = |file: &str| -> Result<String> {
            let mut s = String::new();
            std::fs::File::open(file)
                .and_then(|f| f.take(BODY_LIMIT as u64 + 1).read_to_string(&mut s))
                .map_err(|_| "无法读取 UTF-8 响应文件")?;
            if s.len() > BODY_LIMIT {
                return Err("单份响应上限 10 MiB".into());
            }
            Ok(s)
        };
        return Ok(wingapi_app::response_diff::report(
            &body(before)?,
            &body(after)?,
            ignore,
        ));
    }
    if cmd == "ai" || cmd == "mcp" {
        return super::ai::run(&root, &cmd, args);
    }
    if cmd == "docs" {
        return super::docs::run(&root, args);
    }
    if cmd == "load" {
        return super::load::run(&root, args);
    }
    if cmd == "capture" {
        return super::capture::run(&root, args);
    }
    if cmd == "mock" {
        return super::mock::run(&root, args);
    }
    if cmd == "packages" {
        let file = option(&mut args, "--file")?;
        match args.first().map(String::as_str) {
            Some("install") if args.len() == 2 => {
                packages::install(&args[1], file.as_deref().map(Path::new))?
            }
            Some("remove") if args.len() == 2 => packages::remove(&args[1])?,
            Some("list") if args.len() == 1 => {}
            _ => {
                return Err(
                    "packages list | install NAME@VERSION [--file PATH] | remove NAME@VERSION"
                        .into(),
                );
            }
        }
        return Ok(json!({"packages":packages::list()?}));
    }
    if cmd == "init" {
        let p = Workspace::create(args.first().map_or(&root, Path::new), "WingApi")?;
        return Ok(json!({"root":p.root,"id":p.manifest.id}));
    }
    let mode = if cmd == "import" {
        option(&mut args, "--storage")?
    } else {
        None
    };
    let storage = Storage::parse(mode.as_deref().unwrap_or("local"))?;
    let enable = cmd == "import" && flag(&mut args, "--enable-postman-scripts");
    let steps = cmd == "import" && flag(&mut args, "--include-steps") || enable;
    if cmd == "import" && flag(&mut args, "--dry-run") {
        let (b, compatibility) = inspect(arg(&args)?, steps)?;
        let cases = b.items.iter().filter(|d| d.kind == "Case").count();
        return Ok(
            json!({"compatibility":compatibility,"variableCount":b.variable_count(),"preview":b.summary(),"count":b.items.len(),"operations":b.items.len()-cases,"cases":cases}),
        );
    }
    let mut p = Workspace::open(&root)?;
    if cmd == "postman-run" {
        let mut options = postman::Options {
            cookies: flag(&mut args, "--cookies"),
            scripts: flag(&mut args, "--allow-scripts"),
            file: option(&mut args, "--data")?.map(PathBuf::from),
            ..Default::default()
        };
        options.grants.project = p.local_key();
        while let Some(origin) = option(&mut args, "--allow-origin")? {
            options.grants.origins.push(origin)
        }
        while let Some(key) = option(&mut args, "--vault-key")? {
            options.grants.vault.push(key)
        }
        let ctx = Context {
            local: variable_store(&p)?.load(storage::load_local)?,
            environment: option(&mut args, "--env")?.unwrap_or_default(),
            ..Default::default()
        };
        if args.len() != 1 {
            return Err("指定一个要运行的集合名称或 ID".into());
        }
        let suite = postman::Suite::new(&p, &args[0])?;
        let summary = postman::run(suite, ctx, options)?;
        return Ok(json!({"valid":summary.failed==0,"summary":summary}));
    }
    match cmd.as_str(){
 "collections"=>Ok(json!(p.manifest.services.iter().map(|c|json!({"name":c.name,"id":c.id})).collect::<Vec<_>>())),
 "new"=>{
 let mut m=p.manifest.clone();let c=Collection::new(arg(&args)?);let id=c.id.clone();m.services.push(c);p.update(m)?;Ok(json!({"id":id}))
 },
 "import"=>{
 let dest=option(&mut args,"--collection")?;
 let (mut b,compatibility)=inspect(arg(&args)?,steps)?;
 if enable {
     if b.source!="Postman Collection" {return Err("--enable-postman-scripts 仅适用于 Postman Collection".into())}
     b.enable_postman_events();
 }
 if let Some(name)=dest{
 if b.source!="cURL"{return Err("Collection 文件将保留其目录，--collection 仅适用于 cURL".into())}
 let c=p.manifest.collection(&name).ok_or("找不到 Collection")?;
 b.collection=None;for d in &mut b.items{d.service=c.id.clone()}
 }
 if mode.is_some() && !b.supports_variable_storage() {return Err("--storage 仅适用于 Postman 和 Apifox 导入".into())}
 let storage=if mode.is_none() && b.source=="Apifox" {Storage::Template}else{storage};
 let moved=storage.route(&mut b);
 let pending=if moved.values.is_empty(){None}else{
     let mut store=variable_store(&p)?;
     let mut local=store.load(storage::load_local)?;
     if storage==Storage::Project {store.prepare_dir()?;}
     local.overlay(moved);
     Some((store,local))
 };
 let cases=b.items.iter().filter(|d|d.kind=="Case").count();let warnings=b.notes.clone();let count=p.import_variables(b,storage==Storage::Shared)?;
 if let Some((mut store,local))=pending{
    store.save(local,storage::save_local).map_err(|e|format!("已导入接口，但变量保存失败，请重新配置本地值。{e}"))?;
 }
 Ok(json!({"compatibility":compatibility,"count":count,"operations":count-cases,"cases":cases,"warnings":warnings,"ids":p.items.iter().skip(p.items.len()-count).map(|d|&d.id).collect::<Vec<_>>()}))
 },
 "list"|"search"=>Ok(json!(p.items.iter().filter(|v|!v.deleted&&v.matches(&args.join(" "))).map(|d|{
 let req=p.resolve(d).unwrap_or_else(|_|d.clone()).request.sanitized();
 json!({"id":d.id,"name":d.name,"kind":d.kind,"collection":p.manifest.collection(&d.service).map(|c|&c.name),"folder":d.folder,"method":req.method,"path":req.path})
 }).collect::<Vec<_>>())),
 "case"=>{
 let bind=flag(&mut args,"--bind");let status=option(&mut args,"--status")?;
 let mut d=p.resolve(p.find(arg(&args)?)?)?.as_case(!bind);
 if let Some(s)=args.get(1){d.name=s.clone()}
 if let Some(s)=status{d.assert.push(json!({"target":"status","equals":s.parse::<u16>().map_err(|_|"无效状态码")?}))}
 p.save(&d)?;Ok(json!({"id":d.id}))
 },
 "check"|"lint"=>{for d in p.items.iter().filter(|d|!d.deleted){p.resolve(d)?;}Ok(json!({"format":1,"collections":p.manifest.services.len(),"items":p.items.len()}))},
 "git"=>Ok(json!({"changes":p.git()?})),
 "preview"|"send"|"curl"=>{
 let out=option(&mut args,"--output")?.map(PathBuf::from);let upload=flag(&mut args,"--allow-upload");let scripts=flag(&mut args,"--allow-scripts");
 let events=cmd=="send" && flag(&mut args,"--events");
 let capture=cmd=="send" && flag(&mut args,"--capture");
 let mut certs=certificates::Files::default();
 if cmd=="send" {
     certs.ca=option(&mut args,"--ca-cert")?.map(PathBuf::from);
     certs.cert=option(&mut args,"--client-cert")?.map(PathBuf::from);
     certs.key=option(&mut args,"--client-key")?.map(PathBuf::from);
 }
 let mut permissions=wingapi_app::scripts::Permissions::default();
 let nested=cmd=="send"&&scripts&&flag(&mut args,"--allow-run-request");
 if cmd=="send"{
    permissions.project=p.local_key();
    while let Some(key)=option(&mut args,"--vault-key")?{permissions.vault.push(key)}
 }
 if cmd=="send"&&scripts{
     while let Some(origin)=option(&mut args,"--allow-script-origin")?{permissions.origins.push(origin);}
 }
 let mut ctx=Context{local:variable_store(&p)?.load(storage::load_local)?,environment:option(&mut args,"--env")?.unwrap_or_default(),..Default::default()};
 while let Some(s)=option(&mut args,"--var")?{
 let(k,v)=s.split_once('=').ok_or("变量格式为 key=value")?;
 ctx.runtime.insert(k.into(),v.into());
 }
 if args.len()!=1{return Err("指定一个名称或 ID".into())}
 let item=p.resolve(p.find(arg(&args)?)?)?;
 if nested{
    permissions.nested=Some(postman::Nested::new(postman::Suite::new(&p,&item.service)?,&ctx,&item));
 }
 let mut missing=vec![];
 let prepared=if cmd=="send"{prepare_interactive(&p.manifest,&item,&ctx,scripts,permissions,Some(&mut missing))}else{prepare_preview(&p.manifest,&item,&ctx,Some(&mut missing))};
 let mut plan=match prepared {
    Err(_) if !missing.is_empty()=>return Ok(json!({"error":{"code":"MISSING_VARIABLES","message":"请使用 --var 补齐变量"},"missingVariables":missing})),
    other=>other?
 };
 if plan.skipped(){return Ok(json!({"skipped":true}))}
 if cmd=="preview"{return Ok(json!({"request":plan.redacted,"sources":plan.origins}))}
 if cmd=="curl"{return Ok(json!({"curl":plan.curl(true)?}))}
 if certs.ca.is_some() || certs.cert.is_some() || certs.key.is_some() {
     let target=certificates::target(&plan.http.path)?;
     certs.password=std::env::var("WINGAPI_CERT_PASSWORD").unwrap_or_default().into();
     let (profile,_)=certs.import()?;
     plan.certificates(certificates::Bindings{
         rules:certificates::Rules::from([(target,profile)]).into(),
         load_key: |_|Err("本次客户端证书不可用".into()),
     });
 }
 let log=capture.then(wingapi_app::capture::Log::default);
 if let Some(log)=&log{plan.capture(log.clone())}
 let(stop,t)=cancellation();
 let mut stop=Some(stop);
 let (mut res,report,_)=execute_observed(plan,t,upload,out,|_|{},|event|{
     if events {
         use std::io::Write;
         let mut stdout=std::io::stdout().lock();
         if writeln!(stdout,"{}",json!({"event":"sse","data":event.as_ref()})).and_then(|_| stdout.flush()).is_err()
             && let Some(token)=stop.take() {token.stop();}
     }
 })?;
 if report.unexpected_http_status(res.status) && res.failures.is_empty(){
     res.failures.push(format!("非预期 HTTP 状态码 {}",res.status));
 }
 let mut result=summary(&res);
 if events {result["event"]=json!("summary");}
 if let Some(log)=log{result["capture"]=json!(log.rows("").iter().map(|e|&**e).collect::<Vec<_>>())}
 Ok(result)
 },
 _=>Err("未知命令，请查看 wingapi help".into())
 }
}
