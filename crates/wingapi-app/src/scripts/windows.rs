//! 脚本只继承专用管道。无网络能力的 AppContainer 与宿主分离，关闭作业时回收全部进程。
use super::Result;
use rappct::{
    AppContainerProfile, JobLimits, LaunchOptions, LaunchedIo, SecurityCapabilities, StdioConfig,
    launch_in_container_with_io,
};
use std::{io, path::PathBuf, sync::OnceLock};

pub(super) fn start(session: bool) -> Result<LaunchedIo> {
    static CAPS: OnceLock<Result<SecurityCapabilities>> = OnceLock::new();
    let caps = CAPS
        .get_or_init(|| {
            let profile =
                AppContainerProfile::ensure("WingApi.Script", "WingApi Script", Some("WingApi Script"))
                    .map_err(|_| "无法创建脚本 AppContainer")?;
            Ok(SecurityCapabilities {
                package: profile.sid,
                caps: vec![],
                lpac: false,
            })
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let root = std::env::var_os("SystemRoot").ok_or("无法定位 Windows 系统目录")?;
    // Windows 创建隔离进程时需要定位 AppContainer 配置，只传入必要的系统目录。
    let local = std::env::var_os("LOCALAPPDATA").ok_or("无法定位 Windows 本地应用数据目录")?;
    let mode = if session {
        "--wingapi-js-contained-session"
    } else {
        "--wingapi-js-contained-worker"
    };
    let opts = LaunchOptions {
        exe: std::env::current_exe().map_err(|_| "无法定位脚本进程")?,
        cmdline: Some(format!("wingapi {mode}")),
        cwd: Some(PathBuf::from(&root).join("System32")),
        env: Some(vec![
            ("LOCALAPPDATA".into(), local),
            ("SystemRoot".into(), root),
        ]),
        stdio: StdioConfig::Pipe,
        join_job: Some(JobLimits {
            kill_on_job_close: true,
            memory_bytes: Some(256 * 1024 * 1024),
            ..Default::default()
        }),
        ..Default::default()
    };
    launch_in_container_with_io(caps, &opts)
        .map_err(|e| format!("无法启动脚本 AppContainer · {e:?}"))
}

// 直接运行内部命令时也必须先隔离。正常请求由宿主直接启动容器，无需转发。
pub(super) fn forward(session: bool) -> Result<()> {
    let mut child = start(session)?;
    let mut input = child.stdin.take().ok_or("脚本输入不可用")?;
    std::thread::spawn(move || {
        let _ = io::copy(&mut io::stdin(), &mut input);
    });
    let mut output = child.stdout.take().ok_or("脚本输出不可用")?;
    io::copy(&mut output, &mut io::stdout()).map_err(|e| e.to_string())?;
    match child.wait(None) {
        Ok(0) => Ok(()),
        Ok(code) => Err(format!("脚本执行失败 · 退出码 {code}")),
        Err(err) => Err(format!("无法获取脚本退出码 · {err}")),
    }
}
