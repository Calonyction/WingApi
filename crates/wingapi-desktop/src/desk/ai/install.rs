//! 仅为当前用户安装终端入口。MCP 始终直接使用应用自带的程序。
use super::*;
#[cfg(unix)]
use std::fs;

pub(super) enum State {
    Available(Plan),
    Installing(Receiver<Result<PathBuf>>),
    Installed(PathBuf),
    Failed(String),
}

pub(super) struct Plan {
    binary: PathBuf,
    #[cfg(unix)]
    link: PathBuf,
    #[cfg(unix)]
    profile: Option<(PathBuf, &'static str)>,
}

fn conflict(path: &Path) -> String {
    translated!("已有其他 wingapi，未覆盖 · {}", "Another wingapi exists, left unchanged · {}", path.display())
}

fn inspect() -> Result<State> {
    let binary = cli()?;
    if !binary.is_file() {
        return Err(tr("找不到 CLI，请先构建 wingapi-cli 或使用完整应用包").into());
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<_> = std::env::split_paths(&paths).filter(|p| p.is_absolute()).collect();
    for dir in &dirs {
        let path = dir.join("wingapi").with_extension(std::env::consts::EXE_EXTENSION);
        if path.is_file() {
            return if path.canonicalize().is_ok_and(|p| binary.canonicalize().is_ok_and(|b| b == p)) {
                Ok(State::Installed(path))
            } else {
                Err(conflict(&path))
            };
        }
    }
    #[cfg(windows)]
    return Ok(State::Available(Plan { binary }));
    #[cfg(unix)]
    {
        let home = std::env::home_dir().filter(|p| p.is_absolute()).ok_or(tr("找不到用户目录"))?;
        let shell = PathBuf::from(std::env::var_os("SHELL").unwrap_or_default());
        let zdir = std::env::var_os("ZDOTDIR").map(PathBuf::from).filter(|p| p.is_absolute());
        unix_plan(binary, &home, &dirs, shell.file_name().and_then(|s| s.to_str()), zdir.as_deref())
    }
}

#[cfg(unix)]
fn unix_plan(binary: PathBuf, home: &Path, dirs: &[PathBuf], shell: Option<&str>, zdir: Option<&Path>) -> Result<State> {
    use std::os::unix::fs::PermissionsExt;
    if !fs::metadata(&binary).is_ok_and(|m| m.permissions().mode() & 0o111 != 0) {
        return Err(tr("CLI 没有执行权限").into());
    }
    let bin = home.join(".local/bin");
    let link = bin.join("wingapi");
    let linked = fs::read_link(&link).is_ok_and(|p| p == binary);
    if !linked && fs::symlink_metadata(&link).is_ok() {
        return Err(conflict(&link));
    }
    let mut profile = None;
    if !dirs.contains(&bin) {
        // 图形应用可能没有继承终端的 PATH，启动文件中只追加一次。
        let export = r#"case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) export PATH="${PATH:+$PATH:}$HOME/.local/bin" ;; esac"#;
        let (path, line) = match shell {
            Some("zsh") => (zdir.unwrap_or(home).join(".zshrc"), export),
            Some("bash") if cfg!(target_os = "macos") => (
                [".bash_profile", ".bash_login", ".profile"].map(|s| home.join(s))
                    .into_iter().find(|p| p.is_file()).unwrap_or_else(|| home.join(".bash_profile")), export),
            Some("bash") => (home.join(".bashrc"), export),
            Some("fish") => (home.join(".config/fish/config.fish"), "fish_add_path --append --path $HOME/.local/bin"),
            _ => return Err(tr("请先将 ~/.local/bin 加入终端 PATH，再重试").into()),
        };
        let configured = match fs::read_to_string(&path) {
            Ok(text) => text.lines().any(|s| s.trim() == line),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(format!("{} · {e}", path.display())),
        };
        if !configured {
            profile = Some((path, line));
        }
    }
    if linked && profile.is_none() {
        return Ok(State::Installed(link));
    }
    Ok(State::Available(Plan { binary, link, profile }))
}

impl Plan {
    fn detail(&self) -> String {
        #[cfg(windows)]
        return tr("将 WingApi 所在目录加入用户 PATH").into();
        #[cfg(unix)]
        match &self.profile {
            Some((path, _)) => translated!("链接到 ~/.local/bin/wingapi，并在 {} 追加 PATH", "Link ~/.local/bin/wingapi and append PATH in {}", path.display()),
            None => tr("创建命令链接 ~/.local/bin/wingapi").into(),
        }
    }

    #[cfg(unix)]
    fn run(self) -> Result<PathBuf> {
        use std::os::unix::fs::symlink;
        if !self.binary.is_file() {
            return Err(tr("找不到 CLI，请先构建 wingapi-cli 或使用完整应用包").into());
        }
        if !fs::read_link(&self.link).is_ok_and(|p| p == self.binary) {
            fs::create_dir_all(self.link.parent().unwrap()).map_err(|e| e.to_string())?;
            symlink(&self.binary, &self.link).map_err(|e| format!("{} · {e}", self.link.display()))?;
        }
        if let Some((path, line)) = self.profile {
            fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            let mut file = fs::OpenOptions::new().create(true).append(true).open(&path)
                .map_err(|e| format!("{} · {e}", path.display()))?;
            file.write_all(format!("\n{line}\n").as_bytes()).map_err(|e| e.to_string())?;
        }
        Ok(self.link)
    }

    #[cfg(windows)]
    fn run(self) -> Result<PathBuf> {
        let fail = tr("无法更新用户 PATH");
        let dir = self.binary.parent().ok_or(fail)?;
        let powershell = PathBuf::from(std::env::var_os("SystemRoot").ok_or(fail)?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        // 通过进程环境传递路径，保留用户 PATH 中未展开的变量。
        let script = r#"
            $ErrorActionPreference = 'Stop'
            $dir = $env:WINGAPI_CLI_DIR
            if ($dir.Contains(';')) { exit 1 }
            $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
            $path = $key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
            if (($path -split ';') -notcontains $dir) {
                $next = if ($path) { $path.TrimEnd(';') + ';' + $dir } else { $dir }
                $kind = if ($key.GetValueNames() -contains 'Path') { $key.GetValueKind('Path') } else { 'ExpandString' }
                [Environment]::SetEnvironmentVariable('Path', $next, 'User')
                if ($key.GetValueKind('Path') -ne $kind) { $key.SetValue('Path', $next, $kind) }
            }
        "#;
        output(Command::new(powershell).env("WINGAPI_CLI_DIR", dir)
            .args(["-NoProfile", "-NonInteractive", "-Command", script]), &[], fail)?;
        Ok(self.binary)
    }
}

impl State {
    pub(super) fn inspect() -> Self {
        inspect().unwrap_or_else(Self::Failed)
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>) {
        if let Self::Installing(rx) = self {
            match rx.try_recv() {
                Ok(Ok(path)) => *self = Self::Installed(path),
                Ok(Err(e)) => *self = Self::Failed(e),
                Err(TryRecvError::Disconnected) => *self = Self::Failed(tr("安装中断").into()),
                Err(TryRecvError::Empty) => {}
            }
        }
        let detail = match self {
            Self::Available(plan) => plan.detail(),
            Self::Installing(_) => tr("正在安装 CLI…").into(),
            Self::Failed(e) => e.clone(),
            Self::Installed(path) => translated!("已安装 · 新开终端运行 wingapi help · {}", "Installed · Run wingapi help in a new terminal · {}", path.display()),
        };
        preferences::row(ui, "WingApi CLI", &detail, |ui| {
            if matches!(self, Self::Available(_)) && ui.button(tr("安装 CLI")).primary().clicked() {
                let (tx, rx) = mpsc::channel();
                let Self::Available(plan) = std::mem::replace(self, Self::Installing(rx)) else { return };
                let wake = ui.waker();
                let lang = crate::language::Language::current();
                std::thread::spawn(move || {
                    lang.activate();
                    let _ = tx.send(plan.run());
                    wake.wake();
                });
            } else if matches!(self, Self::Failed(_)) && ui.button(tr("重新检测")).small().clicked() {
                *self = Self::inspect();
            } else if matches!(self, Self::Installed(_)) && ui.button(tr("复制命令")).small().clicked() {
                ui.copy_text("wingapi help");
            }
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn ai_cli_install_preserves_profile_and_is_repeatable() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let binary = std::env::current_exe().unwrap();
        let profile = root.join(".zshrc");
        fs::write(&profile, "# 保留原有内容").unwrap();
        let inspect = || unix_plan(binary.clone(), root, &[], Some("zsh"), None).unwrap();
        let State::Available(plan) = inspect() else { panic!() };
        let link = plan.run().unwrap();
        assert_eq!(fs::read_link(link).unwrap(), binary);
        assert!(matches!(inspect(), State::Installed(_)));
        let text = fs::read_to_string(profile).unwrap();
        assert!(text.starts_with("# 保留原有内容\n"));
        assert_eq!(text.lines().count(), 2);
    }

    #[test]
    fn ai_cli_install_never_replaces_existing_command() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let bin = root.join(".local/bin");
        let link = bin.join("wingapi");
        let inspect = || unix_plan(std::env::current_exe().unwrap(), root, std::slice::from_ref(&bin), None, None);
        let State::Available(plan) = inspect().unwrap() else { panic!() };
        fs::create_dir_all(&bin).unwrap();
        fs::write(&link, "existing").unwrap();
        assert!(plan.run().is_err());
        assert!(inspect().is_err());
        assert_eq!(fs::read_to_string(link).unwrap(), "existing");
    }
}
