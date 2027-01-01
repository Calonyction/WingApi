use super::*;
use flate2::read::GzDecoder;
use ring::rand::{SecureRandom, SystemRandom};
use rquickjs::{Context, Ctx, Function, Promise, Runtime};
use std::{cell::Cell, rc::Rc};

fn module(name: String) -> Option<String> {
    let bytes: &[u8] = match name.as_str() {
        "moment" => include_bytes!("../../vendor/moment.js.gz"),
        _ => return None,
    };
    let mut js = String::new();
    GzDecoder::new(bytes).read_to_string(&mut js).ok()?;
    Some(js)
}

fn frame(kind: char, data: &str) -> Option<()> {
    if data.len() >= LIMIT || data.contains('\n') {
        return None;
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "{kind}{data}").ok()?;
    out.flush().ok()
}

// 第一次打印才编译格式化逻辑。达到限额后连 arguments 对象也不再读取。
fn install_console<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Function<'js>> {
    fn load<'js>(ctx: Ctx<'js>) -> rquickjs::Result<Function<'js>> {
        ctx.eval(include_str!("console.js"))
    }
    let install: Function = ctx.eval(
        r#"(load => {
        let write, full = false;
        for (const name of ["log","info","warn","error","debug"]) {
            const level = name.toUpperCase();
            console[name] = function() {
                if (full) return;
                try { full = !(write ??= load())(level, arguments); }
                catch { full = true; }
            };
        }
        return () => write?.();
    })"#,
    )?;
    install.call((Function::new(ctx.clone(), load)?,))
}

// 一次交换仍只有一行。日志独立于脚本的返回值，脚本抛错时也能取回。
fn reply(kind: char, data: &str, drain: Option<&Function<'_>>) -> Option<()> {
    if let Some(drain) = drain
        && let Ok(Some(log)) = drain.call::<_, Option<String>>(())
        && log.len() + data.len() + 3 <= LIMIT
        && !log.contains(['\n', '\t'])
        && !data.contains('\n')
    {
        let mut out = std::io::stdout().lock();
        writeln!(out, "+{log}\t{kind}{data}").ok()?;
        return out.flush().ok();
    }
    frame(kind, data)
}

const BUDGET: Duration = Duration::from_millis(800);
pub(super) fn serve(session: bool) -> Result<()> {
    if !session {
        return run(None).map(|_| ());
    }
    // 单独读取第一帧，进入运行时之前释放标准输入锁，后续步骤和宿主回调仍要读同一管道。
    let read = || line(&mut std::io::stdin().lock(), INPUT_LIMIT + 1);
    while let Ok(input) = read() {
        if !run(Some(input))? {
            break;
        }
        // 整个运行时已释放，此时才允许宿主把进程交给下一个请求。
        frame('@', "ready").ok_or("脚本进程复位失败")?;
    }
    Ok(())
}

fn run(mut first: Option<String>) -> Result<bool> {
    let session = first.is_some();
    let rt = Runtime::new().map_err(|_| "无法初始化 JavaScript")?;
    rt.set_memory_limit(64 * 1024 * 1024);
    rt.set_max_stack_size(512 * 1024);
    let clock = Rc::new(Cell::new(Instant::now()));
    let timer = clock.clone();
    rt.set_interrupt_handler(Some(Box::new(move || timer.get().elapsed() >= BUDGET)));
    let js = Context::full(&rt).map_err(|_| "无法创建 JavaScript 环境")?;
    js.with(|ctx| {
        let timer = clock.clone();
        let engine = (|| -> rquickjs::Result<Function<'_>> {
            let globals = ctx.globals();
            globals.set(
                "_dynamic",
                Function::new(ctx.clone(), |key: String| crate::postman::generate(&key))?,
            )?;
            globals.set("_module", Function::new(ctx.clone(), module)?)?;
            crypto::install(&ctx)?;
            globals.set(
                "_random",
                Function::new(ctx.clone(), |len: u32| {
                    if len > 65536 {
                        return None;
                    }
                    let mut bytes = vec![0; len as usize];
                    SystemRandom::new().fill(&mut bytes).ok()?;
                    Some(STANDARD.encode(bytes))
                })?,
            )?;
            globals.set(
                "_host",
                Function::new(ctx.clone(), move |data: String| {
                    if !session {
                        return None;
                    }
                    let start = Instant::now();
                    frame('?', &data)?;
                    let reply = line(&mut std::io::stdin().lock(), LIMIT).ok()?;
                    // 等待经过授权的子请求期间暂停脚本计时，宿主另行限制网络和进程时间。
                    timer.set(timer.get() + start.elapsed());
                    Some(reply)
                })?,
            )?;
            ctx.eval(include_str!("../sandbox.js"))
        })()
        .map_err(|_| "初始化脚本接口失败")?;
        let mut drain = None;
        loop {
            let initial = first.is_some();
            let input = if let Some(s) = first.take() {
                s
            } else if session {
                match line(&mut std::io::stdin().lock(), INPUT_LIMIT) {
                    Ok(s) => s,
                    Err(_) => return Ok(false),
                }
            } else {
                let mut s = String::new();
                std::io::stdin()
                    .take((LIMIT + 1) as u64)
                    .read_to_string(&mut s)
                    .map_err(|_| "脚本输入无效")?;
                s
            };
            if session && input == "@reset" {
                return Ok(true);
            }
            // 只有桌面请求首帧带标记，普通 CLI 和自动化不加载控制台。
            let input = if initial && let Some(data) = input.strip_prefix('+') {
                drain = Some(install_console(&ctx).map_err(|_| "初始化控制台失败")?);
                data
            } else {
                input.as_str()
            };
            if input.len() > INPUT_LIMIT {
                return Err("脚本输入过大".into());
            }
            clock.set(Instant::now());
            let output = engine
                .call::<_, Promise>((input,))
                .and_then(|p| p.finish::<String>());
            match output {
                Ok(data) if data.len() <= LIMIT => {
                    if !session {
                        std::io::stdout()
                            .write_all(data.as_bytes())
                            .map_err(|_| "输出脚本结果失败")?;
                        return Ok(false);
                    }
                    reply('=', &data, drain.as_ref()).ok_or("写入脚本结果失败")?;
                }
                result => {
                    let ex = ctx.catch();
                    let message = ex
                        .as_exception()
                        .and_then(|e| e.message())
                        .unwrap_or_default();
                    let error = if clock.get().elapsed() >= BUDGET {
                        "脚本执行超时"
                    } else if result.is_ok() {
                        "脚本结果过大"
                    } else {
                        match message.as_str() {
                            "WINGAPI_TEST" => "脚本断言失败",
                            "WINGAPI_MODULE" => "未安装此依赖或不是受支持的单文件模块",
                            "WINGAPI_ASYNC" => "异步操作失败或尚未完成",
                            "WINGAPI_FILE" => "脚本不能设置上传文件",
                            "WINGAPI_EXTERNAL" => "不支持调用外部程序，仅支持内置的加密和签名方法",
                            "WINGAPI_WEB" => "不支持此 Web Crypto 算法、格式或密钥用途",
                            "WINGAPI_UTF8" => "文本不是有效的 UTF-8",
                            "WINGAPI_AES" => "请检查 AES 的密钥长度、IV、填充和正文",
                            "WINGAPI_DIGEST" => "请检查摘要算法及输入",
                            "WINGAPI_RSA" => "请检查签名算法、参数和密钥格式",
                            _ => "脚本错误，请检查语法、变量和支持的 API",
                        }
                    };
                    if !session {
                        return Err(error.into());
                    }
                    let _ = reply('!', error, drain.as_ref());
                    return Ok(false);
                }
            }
        }
    })
}
