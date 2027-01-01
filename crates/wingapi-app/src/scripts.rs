//! 按需复用 QuickJS 子进程，每个请求独享运行时。脚本只能通过受限的消息通道请求主程序执行操作。
mod crypto;
mod host;
#[cfg(target_os = "linux")]
mod linux;
mod runtime;
#[cfg(windows)]
mod windows;
pub use host::Permissions;
pub use host::origin;
#[cfg(windows)]
use rappct::LaunchedIo as Child;
#[cfg(not(windows))]
use std::process::{Child, Command, Stdio};

use crate::api::{Field, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader, Read, Write},
    sync::Mutex,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};

const WORKER: &str = "--wingapi-js-worker";
// 宿主传给脚本的响应包含 JSON 转义，脚本回传、加密输入仍使用原上限。
const INPUT_LIMIT: usize = 22 * 1024 * 1024;
const LIMIT: usize = 8 * 1024 * 1024;

pub fn sign(algorithm: &str, data: &str, key: &str, format: &str) -> Result<String> {
    if data.len() > LIMIT || key.len() > 256 * 1024 {
        return Err("签名输入过大".into());
    }
    let name = algorithm.to_ascii_lowercase().replace('-', "");
    if name.starts_with("hmac") && key.is_empty() {
        return Err("签名密钥未填写".into());
    }
    let result = crypto::digest(&name, data.as_bytes(), key.as_bytes()).ok_or("请选择签名算法")?;
    use std::fmt::Write;
    if format == "base64" {
        return Ok(STANDARD.encode(result));
    }
    let mut out = String::with_capacity(result.len() * 2);
    for b in result {
        let _ = write!(out, "{b:02x}");
    }
    if format == "upper" {
        out.make_ascii_uppercase()
    }
    Ok(out)
}
#[derive(Deserialize)]
pub(crate) struct WriteVar {
    pub scope: String,
    pub key: String,
    pub value: Option<String>,
}
#[derive(Deserialize)]
pub(crate) struct Output {
    pub writes: Vec<WriteVar>,
    pub tests: Vec<String>,
    pub visual: Option<String>,
    #[serde(default)]
    pub skip: bool,
    #[serde(default)]
    pub expected_status: bool,
    pub next: Option<String>,
    pub url: Option<String>,
    pub method: Option<String>,
    pub headers: Option<Vec<Field>>,
    pub query: Option<Vec<Field>>,
    pub body: Option<String>,
    pub parts: Option<Vec<Field>>,
}
// 按行传送 JSON，限制单帧大小。主程序另设超时，覆盖卡住的原生函数和管道。
fn line(input: &mut impl BufRead, limit: usize) -> Result<String> {
    let mut result = String::new();
    let n = input
        .take((limit + 2) as u64)
        .read_line(&mut result)
        .map_err(|_| "读取脚本进程失败")?;
    if n == 0 || n > limit + 1 {
        return Err("脚本进程退出或数据过大".into());
    }
    if result.ends_with('\n') {
        result.pop();
    }
    Ok(result)
}

pub fn worker_entry() {
    let mode = std::env::args_os().nth(1);
    let result = match mode.as_ref().and_then(|m| m.to_str()) {
        Some(flag @ (WORKER | "--wingapi-js-session")) => {
            let session = flag != WORKER;
            #[cfg(windows)]
            let result = windows::forward(session);
            #[cfg(target_os = "linux")]
            let result = linux::isolate().and_then(|_| runtime::serve(session));
            #[cfg(not(any(windows, target_os = "linux")))]
            let result = runtime::serve(session);
            result
        }
        #[cfg(windows)]
        Some(flag @ ("--wingapi-js-contained-session" | "--wingapi-js-contained-worker")) => {
            if rappct::token::query_current_process_token()
                .is_ok_and(|t| t.is_appcontainer && t.capability_sids.is_empty())
            {
                runtime::serve(flag == "--wingapi-js-contained-session")
            } else {
                Err("脚本进程未隔离".into())
            }
        }
        _ => return,
    };
    if let Err(error) = result {
        let _ = std::io::stdout().write_all(error.as_bytes());
        std::process::exit(1)
    }
    std::process::exit(0)
}

struct Pipe {
    child: Child,
    send: SyncSender<(bool, String)>,
    receive: Receiver<Result<String>>,
}
#[cfg(not(windows))]
impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Pipe {
    fn start() -> Result<Self> {
        #[cfg(windows)]
        let mut child = windows::start(true)?;
        #[cfg(not(windows))]
        let mut child = worker_command()?
            .arg("--wingapi-js-session")
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "无法启动隔离进程")?;
        let mut writer = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let (send, inputs) = mpsc::sync_channel::<(bool, String)>(1);
        let (outputs, receive) = mpsc::sync_channel(1);
        let pipe = Self {
            child,
            send,
            receive,
        };
        std::thread::Builder::new()
            .name("wingapi-script-io".into())
            .spawn(move || {
                for (console, s) in inputs {
                    let prefix = if console { "+" } else { "" };
                    if writeln!(writer, "{prefix}{s}").is_err() || writer.flush().is_err() {
                        break;
                    }
                    let reply = line(&mut reader, LIMIT);
                    let failed = reply.is_err();
                    if outputs.send(reply).is_err() || failed {
                        break;
                    }
                }
            })
            .map_err(|_| "无法创建脚本通信线程")?;
        Ok(pipe)
    }
    fn reusable(&mut self) -> bool {
        #[cfg(not(windows))]
        {
            matches!(self.child.try_wait(), Ok(None))
        }
        #[cfg(windows)]
        {
            // Windows 保留作业句柄。通信错误直接丢弃进程，避免重放已经执行过的脚本。
            self.child.job_guard.is_some()
        }
    }
    fn exchange(&mut self, data: String, timeout: Duration, console: bool) -> Result<String> {
        if data.len() > INPUT_LIMIT || data.contains('\n') {
            return Err("脚本消息过大或格式无效".into());
        }
        self.send
            .try_send((console, data))
            .map_err(|_| "脚本进程不可用")?;
        self.receive
            .recv_timeout(timeout)
            .map_err(|_| "脚本进程超时或中断")?
    }
}

#[derive(Default)]
pub(crate) struct Session {
    worker: Option<Pipe>,
    pub permissions: Permissions,
    calls: u8,
    pub console: bool,
    logged: u16,
    log_bytes: u32,
    truncated: bool,
}

const IDLE_TTL: Duration = Duration::from_secs(60);
const MAX_IDLE: usize = 2;

#[derive(Default)]
struct Idle {
    workers: Vec<(Instant, Pipe)>,
    reaping: bool,
}
static IDLE: Mutex<Idle> = Mutex::new(Idle {
    workers: Vec::new(),
    reaping: false,
});

// 仅有缓存进程时才需要回收线程，等待与进程退出均在锁外完成。
fn reap() {
    loop {
        let mut idle = IDLE.lock().unwrap();
        let Some((since, _)) = idle.workers.first() else {
            idle.reaping = false;
            return;
        };
        let remaining = IDLE_TTL.saturating_sub(since.elapsed());
        if remaining.is_zero() {
            let (_, expired) = idle.workers.remove(0);
            drop(idle);
            drop(expired);
        } else {
            drop(idle);
            std::thread::sleep(remaining);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let Some(mut pipe) = self.worker.take() else {
            return;
        };
        if pipe
            .exchange("@reset".into(), Duration::from_millis(500), false)
            .as_deref()
            != Ok("@ready")
        {
            return;
        }
        let mut idle = IDLE.lock().unwrap();
        if idle.workers.len() >= MAX_IDLE {
            return;
        }
        if !idle.reaping {
            if std::thread::Builder::new()
                .name("wingapi-js-idle".into())
                .spawn(reap)
                .is_err()
            {
                return;
            }
            idle.reaping = true;
        }
        idle.workers.push((Instant::now(), pipe));
    }
}

pub fn clear_idle() {
    let workers = std::mem::take(&mut IDLE.lock().unwrap().workers);
    drop(workers);
}
fn worker() -> Result<Pipe> {
    loop {
        let entry = IDLE.lock().unwrap().workers.pop();
        let Some((since, mut pipe)) = entry else {
            break;
        };
        if since.elapsed() < IDLE_TTL && pipe.reusable() {
            return Ok(pipe);
        }
    }
    Pipe::start()
}

#[cfg(not(windows))]
fn worker_command() -> Result<Command> {
    let exe = std::env::current_exe().map_err(|_| "无法定位脚本进程")?;
    #[cfg(target_os = "macos")]
    let cmd = {
        let mut c = Command::new("/usr/bin/sandbox-exec");
        c.args([
            "-p",
            "(version 1)(allow default)(deny network*)(deny file-write*)(deny process-fork)",
        ])
        .arg(&exe);
        c
    };
    #[cfg(not(target_os = "macos"))]
    let cmd = Command::new(exe);
    Ok(cmd)
}

impl Session {
    pub fn evaluate(
        &mut self,
        payload: serde_json::Value,
        lines: &mut Vec<String>,
    ) -> Result<Output> {
        if payload["source"]
            .as_str()
            .is_none_or(|s| s.len() > 256 * 1024)
        {
            return Err("脚本源码超过 256 KiB".into());
        }
        let mut data = payload.to_string();
        let mut enable = self.console && !self.truncated && self.worker.is_none();
        let mut process = match self.worker.take() {
            Some(p) => p,
            None => worker()?,
        };
        let mut budget = Duration::from_secs(3);
        loop {
            let start = Instant::now();
            let response = process.exchange(data, budget, enable)?;
            enable = false;
            budget = budget.saturating_sub(start.elapsed());
            let response = if self.console && response.starts_with('+') {
                let (batch, result) = response[1..].split_once('\t').ok_or("脚本结果格式无效")?;
                self.logs(batch, &payload, lines);
                result
            } else {
                response.as_str()
            };
            match response.as_bytes().first() {
                Some(b'=') => {
                    let output =
                        serde_json::from_str(&response[1..]).map_err(|_| "脚本结果格式无效")?;
                    self.worker = Some(process);
                    return Ok(output);
                }
                Some(b'?') => {
                    if self.calls >= 8 {
                        return Err("单次请求最多允许 8 次脚本外部调用".into());
                    }
                    self.calls += 1;
                    data = self.dispatch(&response[1..])?;
                }
                Some(b'!') if response.len() < 256 => return Err(response[1..].to_owned()),
                _ => return Err("脚本进程返回无效数据".into()),
            }
        }
    }

    // 进程重启或脚本异常都不能重置本次请求的限额。日志异常不改变脚本执行结果。
    fn logs(&mut self, batch: &str, input: &serde_json::Value, lines: &mut Vec<String>) {
        if self.truncated {
            return;
        }
        let parsed = (batch.len() <= 400 * 1024)
            .then(|| serde_json::from_str::<(Vec<String>, bool)>(batch).ok())
            .flatten();
        let (entries, mut omitted) = parsed.unwrap_or_else(|| (vec![], true));
        let secrets = sensitive_values(input);
        for mut line in entries {
            let Some((kind @ ("LOG" | "INFO" | "WARN" | "ERROR" | "DEBUG"), text)) =
                line.split_once("  ")
            else {
                continue;
            };
            if self.logged >= 200
                || line.len() > 4096
                || self.log_bytes as usize + line.len() > 65536
            {
                omitted = true;
                break;
            }
            self.logged += 1;
            self.log_bytes += line.len() as u32;
            if crate::api::secret(text)
                || text.split(|c: char| !c.is_ascii_alphanumeric()).any(|s| {
                    ["sign", "auth", "pwd", "key", "bearer"]
                        .iter()
                        .any(|key| s.eq_ignore_ascii_case(key))
                })
                || secrets.iter().any(|v| text.contains(v))
            {
                line = format!("{kind}  ****");
            } else if text.contains(['\r', '\n', '\t']) {
                line = line.replace(['\r', '\n', '\t'], " ");
            }
            lines.push(line);
        }
        if omitted {
            self.truncated = true;
            lines.push("控制台日志已截断".into());
        }
    }
}

fn sensitive_values(input: &serde_json::Value) -> Vec<&str> {
    use crate::api::secret;
    let mut values = vec![];
    for scope in ["vars", "env", "globals", "collection", "iteration"] {
        if let Some(vars) = input[scope].as_object() {
            for (key, value) in vars {
                if (secret(key) || key.eq_ignore_ascii_case("sign"))
                    && let Some(v) = value.as_str().filter(|v| !v.is_empty())
                {
                    values.push(v);
                }
            }
        }
    }
    for side in ["request", "response"] {
        if let Some(headers) = input[side]["headers"].as_array() {
            for h in headers {
                if h["name"]
                    .as_str()
                    .or_else(|| h[0].as_str())
                    .is_some_and(secret)
                    && let Some(v) = h["value"]
                        .as_str()
                        .or_else(|| h[1].as_str())
                        .filter(|v| !v.is_empty())
                {
                    values.push(v.strip_prefix("Bearer ").unwrap_or(v));
                }
            }
        }
    }
    values
}

#[cfg(test)]
mod console_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn console_redacts_secrets_and_bounds_the_whole_request() {
        let mut session = Session::default();
        let mut lines = vec![];
        let input = json!({
            "vars": {"token":"example-123"},
            "request": {"headers":[{"name":"Authorization","value":"Bearer abcd"}]},
            "response": {"headers":[["Set-Cookie", "session=abc"]]}
        });
        let batch = json!([
            [
                "INFO  abcd",
                "LOG  example-123",
                "WARN  password: abc",
                "ERROR  session=abc",
                "LOG  ok\nline"
            ],
            false
        ]);
        session.logs(&batch.to_string(), &input, &mut lines);
        assert_eq!(
            lines,
            [
                "INFO  ****",
                "LOG  ****",
                "WARN  ****",
                "ERROR  ****",
                "LOG  ok line"
            ]
        );
        let batch = json!([vec!["LOG  abc"; 200], false]);
        session.logs(&batch.to_string(), &input, &mut lines);
        session.logs(&batch.to_string(), &input, &mut lines);
        assert_eq!(lines.len(), 201);
        assert_eq!(lines[200], "控制台日志已截断");
    }
}
