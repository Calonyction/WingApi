//! 对外复制的命令必须保留路径中的空格和引号，且不影响 MCP 的原始参数。
use std::path::Path;
use wingapi_app::automation;

#[test]
fn desktop_command_preserves_paths() {
    #[cfg(windows)]
    let (exe, project, expected) = (
        r"C:\Program Files\WingApi\wingapi.exe",
        r"C:\项目\Sam's demo",
        r"& 'C:\Program Files\WingApi\wingapi.exe' --project 'C:\项目\Sam''s demo'",
    );
    #[cfg(unix)]
    let (exe, project, expected) = (
        "/opt/WingApi App/wingapi",
        "/项目/Sam's demo",
        r"'/opt/WingApi App/wingapi' --project '/项目/Sam'\''s demo'",
    );
    let cmd = automation::command(Path::new(exe), Path::new(project));
    assert_eq!(cmd, expected);
    let config = automation::config(Path::new(exe), Path::new(project));
    let server = &config["mcpServers"]["wingapi"];
    assert_eq!(server["command"], exe);
    assert_eq!(server["args"][1], project);
}

#[cfg(windows)]
#[test]
fn windows_worker_refuses_an_uncontained_process() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_wingapi"))
        .arg("--wingapi-js-contained-session")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(output.stdout, "脚本进程未隔离".as_bytes());
}
