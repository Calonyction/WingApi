//! 按发行包的实际目录结构准备更新，退出后再替换，保留项目和本机配置。
use super::Result;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

pub(super) struct Package {
    stage: TempDir,
    target: PathBuf,
}

pub(super) fn suffix() -> Result<&'static str> {
    let exe = std::env::current_exe()?;
    Ok(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "-macOS-arm64.dmg",
        ("macos", "x86_64") => "-macOS-x86_64.dmg",
        ("windows", "x86_64") if exe.with_file_name("unins000.exe").is_file() => {
            "-Windows-x86_64-Setup.exe"
        }
        ("windows", "x86_64") => "-Windows-x86_64.zip",
        ("linux", "x86_64") if exe == Path::new("/usr/bin/wingapi-desktop") => "_amd64.deb",
        ("linux", "x86_64") => "-Linux-x86_64.tar.gz",
        _ => return Err("找不到匹配的正式版安装包".into()),
    })
}

fn run(command: &mut Command) -> Result<()> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn prepare(dir: TempDir, path: &Path) -> Result<Package> {
    let exe = std::env::current_exe()?;
    let target = exe
        .ancestors()
        .nth(3)
        .filter(|p| {
            p.extension().is_some_and(|ext| ext == "app") && exe.ends_with("Contents/MacOS/WingApi")
        })
        .ok_or("请先将 WingApi 安装到可写目录")?;
    stage_mac(dir, path, target)
}

#[cfg(target_os = "macos")]
fn stage_mac(dir: TempDir, path: &Path, target: &Path) -> Result<Package> {
    let stage = tempfile::Builder::new()
        .prefix(".wingapi-update-")
        .tempdir_in(target.parent().ok_or("请先将 WingApi 安装到可写目录")?)?;
    let mount = dir.path().join("volume");
    let app = stage.path().join("WingApi.app");
    run(Command::new("/usr/bin/hdiutil")
        .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
        .arg(&mount)
        .arg(path))?;
    let copy = run(Command::new("/usr/bin/ditto")
        .arg(mount.join("WingApi.app"))
        .arg(&app));
    run(Command::new("/usr/bin/hdiutil")
        .args(["detach", "-force"])
        .arg(&mount))?;
    copy?;
    if !app.join("Contents/MacOS/WingApi").is_file()
        || !app.join("Contents/MacOS/wingapi-cli").is_file()
    {
        return Err("安装包校验失败".into());
    }
    Ok(Package {
        stage,
        target: target.into(),
    })
}

#[cfg(not(target_os = "macos"))]
pub(super) fn prepare(dir: TempDir, path: &Path) -> Result<Package> {
    let exe = std::env::current_exe()?;
    let target = exe
        .parent()
        .ok_or("请先将 WingApi 安装到可写目录")?
        .to_owned();
    let ext = path.extension().unwrap_or_default();
    if ext == "deb" && !Path::new("/usr/bin/pkexec").is_file() {
        return Err("安装 deb 更新需要 pkexec".into());
    }
    if ext == "exe" || ext == "deb" {
        std::fs::rename(path, dir.path().join("setup").with_extension(ext))?;
        return Ok(Package { stage: dir, target });
    }
    // 便携版只更新随包分发的文件，不能替换用户存放其他文件的整个目录。
    let stage = tempfile::Builder::new()
        .prefix(".wingapi-update-")
        .tempdir_in(&target)?;
    #[cfg(windows)]
    let mut tar = {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("tar.exe");
        command.creation_flags(0x08000000);
        command
    };
    #[cfg(not(windows))]
    let mut tar = Command::new("tar");
    run(tar.arg("-xf").arg(path).arg("-C").arg(stage.path()))?;
    let app = stage.path().join("WingApi");
    let binaries = if cfg!(windows) {
        ["wingapi-desktop.exe", "wingapi.exe"]
    } else {
        ["wingapi-desktop", "wingapi"]
    };
    if !binaries
        .iter()
        .all(|f| app.join(f).is_file() && target.join(f).is_file())
    {
        return Err("请先将 WingApi 安装到可写目录".into());
    }
    Ok(Package { stage, target })
}

impl Package {
    pub(super) fn install(self) -> Result<()> {
        #[cfg(unix)]
        let mut cmd = {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", include_str!("install.sh"), "wingapi-update"]);
            cmd
        };
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let mut cmd = Command::new("powershell.exe");
            cmd.creation_flags(0x08000000).args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("install.ps1"),
            ]);
            cmd
        };
        cmd.current_dir(self.stage.path())
            .env("WINGAPI_PARENT", std::process::id().to_string())
            .env("WINGAPI_TARGET", &self.target)
            .spawn()?;
        // 子进程接管临时目录，启动失败时仍由 TempDir 清理。
        let _ = self.stage.keep();
        Ok(())
    }
}

#[cfg(all(test, target_os = "macos"))]
#[tokio::test]
#[ignore = "从 GitHub 下载当前正式版，在临时目录中验证安装包"]
async fn github_release_staging() -> Result<()> {
    let release = super::check().await?;
    let dir = tempfile::tempdir()?;
    let path = super::download_to(release, dir.path()).await?;
    let root = tempfile::tempdir()?;
    let target = root.path().join("WingApi.app");
    let package = stage_mac(dir, &path, &target)?;
    assert!(
        package
            .stage
            .path()
            .join("WingApi.app/Contents/Info.plist")
            .is_file()
    );
    assert!(!target.exists());
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn mac_swap_restores_the_previous_bundle_if_launch_fails() -> Result<()> {
    for fail in [false, true] {
        let root = tempfile::tempdir()?;
        let target = root.path().join("Wing Api.app");
        let stage = root.path().join(".wingapi-update-test");
        let binary = "Contents/MacOS/WingApi";
        for (bundle, version) in [(&target, "old"), (&stage.join("WingApi.app"), "new")] {
            std::fs::create_dir_all(bundle.join("Contents/MacOS"))?;
            std::fs::write(bundle.join(binary), version)?;
        }
        // 仅模拟系统启动器，不打开真实窗口。
        let launcher = if fail {
            r#"[ "$(cat "$target/Contents/MacOS/WingApi")" = old ]"#
        } else {
            "true"
        };
        let script = include_str!("install.sh").replace(r#"/usr/bin/open -n "$target""#, launcher);
        run(Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .current_dir(&stage)
            .env("WINGAPI_TARGET", &target)
            .env("WINGAPI_PARENT", "2147483647"))?;
        assert_eq!(
            std::fs::read_to_string(target.join(binary))?,
            if fail { "old" } else { "new" }
        );
        assert!(!stage.exists());
    }
    Ok(())
}
