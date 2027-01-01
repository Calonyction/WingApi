//! 前台运行的 Mock 服务。管理命令只连接本项目在本机创建的控制套接字。
use crate::commands::{input, option};
use serde_json::{Value, json};
use std::{io::Write, path::Path};
use wingapi_app::{
    api::{Result, Workspace},
    mock::{self, Route},
};

pub(super) fn run(root: &Path, mut args: Vec<String>) -> Result<Value> {
    let action = if args.is_empty() {
        "help".into()
    } else {
        args.remove(0)
    };
    match action.as_str() {
        "help" | "--help" | "-h" => {
            return Ok(json!({
                "commands":["mock list","mock save ID [--status 200] [--delay-ms 0] [--body FILE|-]","mock remove ID",
                "mock start [--port 0] [--id ID | --file FILE|-]","mock status","mock stop"],
                "routes":[{"method":"POST","path":"/shelves/{id}","status":200,"delayMs":0,"body":{"code":0}}],
                "info":"仅监听 127.0.0.1，前台运行。端口 0 自动分配。默认只载入标记的 Mock。Ctrl+C 或另一个终端 mock stop 停止。"
            }));
        }
        "stop" | "status" if args.is_empty() => return control::request(root, &action),
        "start" => {
            let port = option(&mut args, "--port")?
                .as_deref()
                .unwrap_or("0")
                .parse()
                .map_err(|_| "端口需为 0–65535")?;
            let file = option(&mut args, "--file")?;
            let id = option(&mut args, "--id")?;
            if !args.is_empty() || file.is_some() && id.is_some() {
                return Err("请指定 --file、--id 中的一项，或留空".into());
            }
            let routes = if let Some(source) = file {
                let text = input(&source)?;
                if text.len() > 32 * 1024 * 1024 {
                    return Err("Mock 文件不能超过 32 MiB".into());
                }
                serde_json::from_str::<Vec<Route>>(&text)
                    .map_err(|e| format!("Mock 路由数组无效 · {e}"))?
            } else if let Some(id) = id {
                let item = Workspace::open(root)?.resolve_saved(&id)?;
                vec![
                    Route::saved(&item)?
                        .or_else(|| Route::example(&item))
                        .ok_or("接口没有 Mock 或响应示例")?,
                ]
            } else {
                saved(root)?.into_iter().map(|(_, r)| r).collect()
            };
            let table = mock::compile(routes)?;
            let control = control::Channel::bind(root)?;
            let server = mock::start(table, port)?;
            println!("{}", mock::status(Some(&server)));
            std::io::stdout().flush().map_err(|e| e.to_string())?;
            control.serve(server)?;
            return Ok(Value::Null);
        }
        "list" if args.is_empty() => {
            return Ok(json!(
                saved(root)?
                    .into_iter()
                    .map(|(id, r)| {
                        let mut info = r.info();
                        info["id"] = json!(id);
                        info
                    })
                    .collect::<Vec<_>>()
            ));
        }
        "save" | "remove" => {}
        _ => return Err("请查看 wingapi mock help".into()),
    }
    let mut ws = Workspace::open(root)?;
    let source = option(&mut args, "--body")?;
    let status = option(&mut args, "--status")?;
    let delay = option(&mut args, "--delay-ms")?;
    let [id] = args.as_slice() else {
        return Err("请指定一个接口 ID".into());
    };
    let mut item = ws.read_item(id)?;
    if item.deleted {
        return Err("接口已删除".into());
    }
    if action == "remove" {
        if source.is_some() || status.is_some() || delay.is_some() {
            return Err("移除时只需接口 ID".into());
        }
        let n = item.responses.len();
        item.responses.retain(|r| r["mock"] != true);
        if n == item.responses.len() {
            return Err("该请求没有 Mock".into());
        }
    } else {
        let resolved = ws.resolve(&item)?;
        let mut r = Route::saved(&resolved)?.or_else(|| Route::example(&resolved));
        if let Some(source) = source {
            let body = input(&source)?;
            let route = r.get_or_insert_with(|| Route::new(&resolved, 200, Value::Null));
            if let Ok(value) = serde_json::from_str(&body) {
                route.media_type = "application/json".into();
                route.body = value;
            } else {
                route.media_type = "text/plain".into();
                route.body = Value::String(body);
            }
        }
        let mut route = r.ok_or("没有响应示例，请通过 --body FILE 或 --body - 提供正文")?;
        if let Some(status) = status {
            route.status = status.parse().map_err(|_| "状态码无效")?
        }
        if let Some(delay) = delay {
            route.delay_ms = delay.parse().map_err(|_| "延迟无效")?
        }
        route.save(&mut item)?;
    }
    ws.save(&item)?;
    Ok(json!({"id":item.id,"saved":action=="save"}))
}

fn saved(root: &Path) -> Result<Vec<(String, Route)>> {
    let ws = Workspace::open(root)?;
    let mut rules = vec![];
    for item in ws
        .items
        .iter()
        .filter(|it| !it.deleted && it.responses.iter().any(|r| r["mock"] == true))
    {
        let resolved;
        let source = if item.kind == "Case" && !item.snapshot {
            resolved = ws.resolve(item)?;
            &resolved
        } else {
            item
        };
        if let Some(route) = Route::saved(source)? {
            rules.push((item.id.clone(), route));
        }
    }
    Ok(rules)
}

mod control {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::{
        fs::{DirBuilderExt, FileTypeExt},
        net::{UnixListener, UnixStream},
    };
    use std::{
        collections::hash_map::DefaultHasher,
        fs::{self, File},
        hash::{Hash, Hasher},
        io::{ErrorKind, Read},
        path::PathBuf,
        time::Duration,
    };
    #[cfg(windows)]
    use uds_windows::{UnixListener, UnixStream};

    fn socket(root: &Path) -> Result<PathBuf> {
        let path = root.canonicalize().map_err(|e| e.to_string())?;
        let mut hasher = DefaultHasher::new();
        path.hash(&mut hasher);
        let state = crate::ai::state_dir().ok_or("无法定位本机状态目录")?;
        let mut dir = state.join("mock");
        // macOS 的套接字路径上限为 103 字节，长路径项目使用本机临时目录。
        if dir.as_os_str().len() > 86 {
            state.hash(&mut hasher);
            dir = std::env::temp_dir().join("wingapi-mock");
        }
        Ok(dir.join(format!("{:016x}", hasher.finish())))
    }
    pub(super) struct Channel {
        listener: UnixListener,
        path: PathBuf,
        _lock: File,
    }
    impl Channel {
        pub(super) fn bind(root: &Path) -> Result<Self> {
            let path = socket(root)?;
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            builder.mode(0o700);
            builder
                .recursive(true)
                .create(path.parent().unwrap())
                .map_err(|e| e.to_string())?;
            let lock = File::options()
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("lock"))
                .map_err(|e| e.to_string())?;
            lock.try_lock().map_err(|_| "该项目的 CLI Mock 已在运行")?;
            // 进程被终止后只有已释放锁的旧套接字可以清理。
            if fs::symlink_metadata(&path).is_ok_and(|m| {
                #[cfg(unix)]
                return m.file_type().is_socket();
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    !m.is_symlink() && !m.is_dir() && m.file_attributes() & 0x400 != 0
                }
            }) {
                fs::remove_file(&path).map_err(|e| e.to_string())?;
            }
            let listener = UnixListener::bind(&path)
                .map_err(|e| format!("无法初始化 CLI Mock 管理通道 · {e}"))?;
            Ok(Self {
                listener,
                path,
                _lock: lock,
            })
        }
        pub(super) fn serve(self, server: mock::Server) -> Result<()> {
            for stream in self.listener.incoming() {
                let mut stream = stream.map_err(|e| e.to_string())?;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut cmd = [0];
                if stream.read_exact(&mut cmd).is_err() {
                    continue;
                }
                if cmd == [1] {
                    server.stop();
                    drop(self);
                    let _ = write!(stream, "{}", mock::status(None));
                    return Ok(());
                }
                let _ = write!(stream, "{}", mock::status(Some(&server)));
            }
            Ok(())
        }
    }
    impl Drop for Channel {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }
    pub(super) fn request(root: &Path, action: &str) -> Result<Value> {
        let path = socket(root)?;
        #[cfg(windows)]
        if !path.try_exists().map_err(|e| e.to_string())? {
            return Ok(mock::status(None));
        }
        let mut stream = match UnixStream::connect(path) {
            Ok(s) => s,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                return Ok(mock::status(None));
            }
            Err(e) => return Err(e.to_string()),
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        stream
            .write_all(&[u8::from(action == "stop")])
            .map_err(|e| e.to_string())?;
        serde_json::from_reader(stream.take(2048)).map_err(|e| e.to_string())
    }
}
