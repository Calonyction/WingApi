//! AI 接入使用应用自带的 CLI 和本机 Codex，检测不会发送业务请求。
mod install;
mod skill;
use super::*;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use wingapi_app::automation::{
    self,
    desktop::{Grant, Mode, test_origin},
};

#[derive(Default)]
pub(super) struct Setup {
    installer: Option<install::State>,
    skill_status: String,
    selected: usize,
    environment: String,
    grant: Option<Grant>,
    approved: bool,
    advanced: bool,
    status: String,
    task: Option<Receiver<Result<String>>>,
    checked: Option<Instant>,
}
fn preset(grant: Option<&Grant>) -> usize {
    match grant.map(|g| &g.mode) {
        None => 0,
        Some(Mode::Test { .. }) => 1,
        Some(Mode::Edit) => 2,
    }
}

pub(super) fn cli() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("找不到 CLI")?;
    if cfg!(target_os = "macos") && dir.ends_with("MacOS") {
        return Ok(dir.join("wingapi-cli"));
    }
    let dir = if cfg!(test) && dir.ends_with("deps") {
        dir.parent().unwrap_or(dir)
    } else {
        dir
    };
    Ok(dir.join("wingapi").with_extension(std::env::consts::EXE_EXTENSION))
}

#[cfg(windows)]
fn codex() -> Command {
    Command::new("codex")
}

#[cfg(not(windows))]
fn codex() -> Command {
    let mut paths = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        for folder in [".volta/bin", ".local/bin", ".npm-global/bin"] {
            paths.push(PathBuf::from(&home).join(folder));
        }
    }
    paths.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    if let Some(path) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&path).filter(|p| p.is_absolute()));
    }
    let mut cmd = Command::new("codex");
    if let Ok(path) = std::env::join_paths(paths) {
        cmd.env("PATH", path);
    }
    cmd
}

fn output(cmd: &mut Command, input: &[u8], message: &str) -> Result<Vec<u8>> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(cmd, 0x08000000);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| message.to_owned())?;
    let stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut bytes = vec![];
        stdout
            .take(1024 * 1024)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let write = child.stdin.take().unwrap().write_all(input);
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        match child.try_wait() {
            Ok(Some(exit)) if exit.success() && write.is_ok() => {
                return reader
                    .join()
                    .ok()
                    .and_then(|r| r.ok())
                    .ok_or_else(|| message.to_owned());
            }
            Ok(Some(_)) => return Err(message.into()),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(message.into());
            }
        }
    }
}

fn probe(binary: &Path, args: &[String], project: &str, expected: Option<&Grant>) -> Result<()> {
    let input = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\",\"clientInfo\":{\"name\":\"WingApi\",\"version\":\"1\"},\"capabilities\":{}}}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"capabilities_get\",\"arguments\":{}}}\n"
    );
    let fail = tr("MCP 检测失败，请检查项目和 CLI");
    let bytes = output(Command::new(binary).args(args), input.as_bytes(), fail)?;
    let mut replies = bytes
        .split(|b| *b == b'\n')
        .filter_map(|s| serde_json::from_slice::<Value>(s).ok());
    let init = replies.next().ok_or(fail)?;
    let reply = replies.next().ok_or(fail)?;
    let caps = &reply["result"]["structuredContent"];
    let exec = &caps["execution"];
    if init["result"]["serverInfo"]["name"] != "wingapi"
        || caps["projectId"] != project
        || caps["write"] != (preset(expected) == 2)
        || caps["delete"] != false
        || caps["definitionValues"] != false
        || caps["uploads"] != false
        || !match expected.map(|g| &g.mode) {
            Some(Mode::Test { item, origin, .. }) => {
                exec["origin"] == *origin
                    && exec["id"] == *item
                    && exec["remaining"] == 1
                    && exec["scripts"] == false
                    && exec["inputs"] == false
            }
            _ => exec.is_null(),
        }
    {
        return Err(tr("项目或授权已变化，请重新检测").into());
    }
    Ok(())
}

fn lookup(cmd: &mut Command) -> Result<Vec<Value>> {
    let msg = tr("无法读取 Codex 配置，请检查 Codex CLI");
    let bytes = output(cmd.args(["mcp", "list", "--json"]), &[], msg)?;
    serde_json::from_slice(&bytes).map_err(|_| msg.into())
}
fn managed(v: &Value, binary: &Path, args: &[String]) -> bool {
    let t = &v["transport"];
    let Some(existing) = t["args"].as_array() else {
        return false;
    };
    v["enabled"] == true
        && t["type"] == "stdio"
        && t["command"] == json!(binary)
        && existing.get(..3) == json!(&args[..3]).as_array().map(Vec::as_slice)
        && (existing.len() == 3
            || existing.len() == 5
                && existing[3] == "--desktop-grant"
                && existing[4]
                    .as_str()
                    .is_some_and(|s| s.starts_with("grant_")))
        && t["env"].is_null()
        && t["cwd"].is_null()
        && t["env_vars"].as_array().is_none_or(Vec::is_empty)
        && v["startup_timeout_sec"].is_null()
        && v["tool_timeout_sec"].is_null()
}

fn connect(
    cmd: impl Fn() -> Command,
    binary: &Path,
    args: &[String],
    suffix: &str,
    install: bool,
) -> Result<String> {
    let servers = lookup(&mut cmd())?;
    let fallback = format!("wingapi-{suffix}");
    let find = |name: &str| servers.iter().find(|s| s["name"] == name);
    // 其他项目或用户自定义的同名服务保持不动。
    let name =
        if find("wingapi").is_some_and(|s| !managed(s, binary, args)) || find(&fallback).is_some() {
            fallback.as_str()
        } else {
            "wingapi"
        };
    if let Some(v) = find(name) {
        if !managed(v, binary, args) {
            return Err(tr("同名配置已存在，未覆盖").into());
        }
        if v["transport"]["args"] == json!(args) {
            return Ok(translated!(
                "本机 MCP 正常 · Codex 已配置 {name}",
                "MCP ready · Codex configured as {name}"
            ));
        }
    }
    if !install {
        return Ok(tr("本机 MCP 正常 · Codex 尚未应用此配置").into());
    }
    let fail = tr("Codex 接入失败，请检查配置权限");
    if find(name).is_some() {
        let raw = output(cmd().args(["mcp", "get", name, "--json"]), &[], fail)?;
        let current: Value = serde_json::from_slice(&raw).map_err(|_| fail.to_owned())?;
        if !managed(&current, binary, args)
            || !current["enabled_tools"].is_null()
            || !current["disabled_tools"].is_null()
        {
            return Err(tr("同名配置已存在，未覆盖").into());
        }
    }
    output(
        cmd()
            .args(["mcp", "add", name, "--"])
            .arg(binary)
            .args(args),
        &[],
        fail,
    )?;
    let saved = lookup(&mut cmd())?;
    if !saved.iter().any(|v| {
        v["name"] == name && managed(v, binary, args) && v["transport"]["args"] == json!(args)
    }) {
        return Err(fail.into());
    }
    Ok(translated!(
        "已接入 {name} · 请重新连接 Codex",
        "Configured {name} · Reconnect Codex"
    ))
}

impl Form {
    pub(super) fn ai_open(&mut self, ws: &Workspace, dir: &Path, env: &str) {
        self.ai.grant = Grant::active(&dir.join("automation"), ws);
        self.ai.selected = preset(self.ai.grant.as_ref());
        self.ai.environment = match self.ai.grant.as_ref().map(|g| &g.mode) {
            Some(Mode::Test { environment, .. }) => environment.clone(),
            _ => env.into(),
        };
        self.ai_config(ws);
    }

    fn ai_config(&mut self, ws: &Workspace) {
        self.error.clear();
        self.ai.status.clear();
        if let Ok(binary) = cli() {
            let mut config = automation::config(&binary, &ws.root);
            if let Some(g) = &self.ai.grant {
                config["mcpServers"]["wingapi"]["args"] =
                    json!(["--project", ws.root, "mcp", "--desktop-grant", g.key]);
            }
            self.text = dialogs::pretty(&config);
            self.cli_command = automation::command(&binary, &ws.root);
            if binary.is_file() {
                return;
            }
        }
        self.error = tr("找不到 CLI，请先构建 wingapi-cli 或使用完整应用包").into();
    }

    fn authorize(&mut self, ws: &Workspace, dir: &Path, item: &str) -> Result<()> {
        let next = match self.ai.selected {
            0 => None,
            1 if self.ai.approved => Some(Grant::test(ws, &self.ai.environment, item)?),
            2 => Some(Grant::edit(ws)),
            _ => return Err(tr("请确认测试环境和目标地址").into()),
        };
        Grant::replace(
            &dir.join("automation"),
            ws,
            self.ai.grant.as_ref(),
            next.as_ref(),
        )?;
        self.ai.grant = next;
        self.ai.approved = false;
        self.ai_config(ws);
        self.ai.status = if self.ai.grant.is_none() {
            tr("已恢复只读")
        } else {
            tr("授权已更新，请同步到 Codex 或复制新配置")
        }
        .into();
        Ok(())
    }

    fn check(&mut self, ui: &mut Ui<'_>, ws: &Workspace, dir: &Path, install: bool) -> Result<()> {
        self.ai.grant = Grant::active(&dir.join("automation"), ws);
        self.ai.selected = preset(self.ai.grant.as_ref());
        self.ai_config(ws);
        let binary = cli()?;
        let config: Value = dialogs::decode(&self.text)?;
        let args: Vec<String> =
            serde_json::from_value(config["mcpServers"]["wingapi"]["args"].clone())
                .map_err(|e| e.to_string())?;
        let project = ws.manifest.id.clone();
        let suffix = ws
            .local_key()
            .rsplit('-')
            .next()
            .unwrap_or_default()
            .to_owned();
        let expected = self.ai.grant.clone();
        let wake = ui.waker();
        let is_en = english();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("wingapi-mcp-check".into())
            .spawn(move || {
                if is_en {
                    crate::language::Language::English.activate();
                }
                let result = probe(&binary, &args, &project, expected.as_ref())
                    .and_then(|()| connect(codex, &binary, &args, &suffix, install));
                if tx.send(result).is_ok() {
                    wake.wake()
                }
            })
            .map_err(|e| e.to_string())?;
        self.ai.task = Some(rx);
        Ok(())
    }

    pub(super) fn ai_settings(&mut self, ui: &mut Ui<'_>, ws: &Workspace, dir: &Path, item: &Item) {
        preferences::group(ui, "命令行", |ui| {
            self.ai
                .installer
                .get_or_insert_with(install::State::inspect)
                .show(ui);
        });
        skill::show(ui, &mut self.ai.skill_status, &self.cli_command);
        preferences::group(ui, "MCP · 当前项目", |ui| {
            ui.column().w_fill().py(12).gap(8).children(|ui| {
                self.ai_panel(ui, ws, dir, item);
                ui.text(tr("自动安装需要 Codex CLI。其他客户端请在「手动配置」中复制 MCP 配置。"))
                    .text_sm()
                    .muted()
                    .w_fill();
            });
        });
    }

    pub(super) fn ai_panel(
        &mut self,
        ui: &mut Ui<'_>,
        ws: &Workspace,
        dir: &Path,
        item: &Item,
    ) -> bool {
        let t = ui.theme();
        let labels = [tr("只读"), tr("测试环境执行"), tr("允许编辑")];
        if self.ai.grant.is_some() && self.ai.task.is_none() {
            let interval = Duration::from_secs(1);
            if self.ai.checked.is_none_or(|t| t.elapsed() >= interval) {
                self.ai.checked = Some(Instant::now());
                if Grant::active(&dir.join("automation"), ws) != self.ai.grant {
                    self.ai_open(ws, dir, &self.ai.environment.clone());
                    self.ai.approved = false;
                    self.ai.status = tr("项目或授权已变化，请重新检测").into();
                }
            }
            ui.request_repaint_after(interval);
        }
        let active = preset(self.ai.grant.as_ref());
        let mut close = false;
        if let Some(rx) = &self.ai.task {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    ui.text(tr("正在检测本机 MCP 和 Codex…")).muted();
                    return false;
                }
                Ok(Ok(status)) => self.ai.status = status,
                Ok(Err(e)) => self.error = e,
                Err(TryRecvError::Disconnected) => {
                    self.error = tr("MCP 检测失败，请检查项目和 CLI").into()
                }
            }
            self.ai.task = None;
        }
        ui.row()
            .h(30)
            .w_fill()
            .items_center()
            .gap(6)
            .children(|ui| {
                variables::badge(ui, variables::Storage::Project);
                ui.text(&ws.manifest.name).font_medium().w_fill().truncate();
                ui.text(translated!(
                    "当前授权 · {}",
                    "Current access · {}",
                    labels[active]
                ))
                .muted()
                .text_sm();
                if active != 0 && ui.button(tr("撤销授权")).small().ghost().clicked() {
                    self.ai.selected = 0;
                    if let Err(e) = self.authorize(ws, dir, &item.id) {
                        self.error = e
                    }
                }
            });
        line(ui);
        let old = self.ai.selected;
        ui.row()
            .w_fill()
            .h(32)
            .gap(4)
            .items_center()
            .children(|ui| {
                editor::tabs(ui, &mut self.ai.selected, &labels, 3);
            });
        if old != self.ai.selected {
            self.ai.approved = false;
            self.ai.status.clear();
            self.error.clear();
            self.ai.advanced = false;
        }
        let mut ready = true;
        let mut pending = self.ai.selected != active;
        match self.ai.selected {
            1 => {
                ui.row()
                    .h(32)
                    .w_fill()
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        let env = &mut self.ai.environment;
                        let b = ui
                            .button(if env.is_empty() {
                                tr("请选择测试环境")
                            } else {
                                env.as_str()
                            })
                            .small()
                            .icon_end(I::ChevronDown)
                            .response();
                        ui.dropdown_menu(&b).children(|ui| {
                            for name in ws.manifest.environments.keys() {
                                if ui.menu_item(name).checked(name == env).clicked() {
                                    *env = name.clone();
                                    self.ai.approved = false;
                                }
                            }
                        });
                        ui.text(&item.name).text_sm().w_fill().truncate();
                    });
                match test_origin(ws, &self.ai.environment, &item.id) {
                    Ok(origin) => {
                        pending |= !matches!(self.ai.grant.as_ref().map(|g| &g.mode),Some(Mode::Test{environment,item:id,origin:host,..})
                            if *environment==self.ai.environment && *id==item.id && *host==origin);
                        ui.text(origin).mono().text_sm().w_fill().truncate();
                        ui.text(tr("仅已保存的请求 · 5 分钟内 1 次 · 禁止脚本和上传"))
                            .muted()
                            .text_sm();
                        if pending {
                            ui.checkbox(&mut self.ai.approved, tr("确认这是测试环境"));
                            ready = self.ai.approved;
                        }
                    }
                    Err(e) => {
                        pending = true;
                        ui.text(tr(&e)).text_color(t.danger).text_sm();
                        ready = false;
                    }
                }
            }
            2 => {
                ui.text(tr("可预览、写入和撤销项目变更，不允许删除或发送"))
                    .muted()
                    .text_sm();
            }
            _ => {
                ui.text(tr("可搜索、查看和预览，不能写入或发送请求"))
                    .muted()
                    .text_sm();
            }
        }
        if !self.error.is_empty() {
            ui.text(tr(&self.error))
                .text_color(t.danger)
                .text_sm()
                .w_fill()
                .truncate();
        } else if !self.ai.status.is_empty() {
            ui.text(&self.ai.status)
                .text_color(blue(t))
                .text_sm()
                .w_fill()
                .truncate();
        }
        if !pending && self.ai.advanced {
            let height = (ui.window_size().1 - 475.).clamp(65., 165.);
            ui.column()
                .h(height)
                .w_fill()
                .children(|ui| panels::code(ui, &self.text, 486., false));
            let cmd = &self.cli_command;
            let extra = self
                .ai
                .grant
                .as_ref()
                .map(|g| format!(" --desktop-grant {}", g.key))
                .unwrap_or_default();
            ui.row().w_fill().gap(4).children(|ui| {
                for (label, text) in [
                    (tr("复制 CLI 命令"), format!("{cmd} ai tools{extra}")),
                    (
                        tr("复制 Codex 命令"),
                        format!(
                            "codex mcp add wingapi -- {} mcp{extra}",
                            cmd.strip_prefix("& ").unwrap_or(cmd)
                        ),
                    ),
                    (tr("复制 MCP 配置"), self.text.clone()),
                ] {
                    if ui.button(label).small().ghost().clicked() {
                        ui.copy_text(&text);
                        self.ai.status = translated!("已{label}", "Copied · {label}");
                    }
                }
            });
        }
        line(ui);
        ui.row().w_fill().gap(6).items_center().children(|ui| {
            if self.kind == Popup::Ai {
                close = ui.button(tr("关闭")).ghost().clicked();
            }
            if !pending && ui.button(tr("手动配置")).small().ghost().clicked() {
                self.ai.advanced = !self.ai.advanced;
            }
            ui.spacer();
            if pending {
                if ui
                    .button(tr("应用授权"))
                    .primary()
                    .disabled(!ready)
                    .clicked()
                    && let Err(e) = self.authorize(ws, dir, &item.id)
                {
                    self.error = e
                }
            } else {
                let detect = ui.button(tr("检测连接")).small().clicked();
                let label = if self.kind == Popup::Ai {
                    "接入 Codex"
                } else {
                    "安装 MCP 到 Codex"
                };
                let add = ui.button(tr(label)).primary().clicked();
                if (detect || add)
                    && let Err(e) = self.check(ui, ws, dir, add)
                {
                    self.error = e
                }
            }
        });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "需要本机 Codex CLI 和已构建的 wingapi，注册位置为隔离的临时目录"]
    fn isolated_codex_registration_and_handshake() {
        let dir = std::env::temp_dir().join(id("wingapi_codex"));
        let home = dir.join("codex");
        std::fs::create_dir_all(&home).unwrap();
        let ws = Workspace::create(&dir.join("project with spaces"), "接入验证").unwrap();
        let local = || {
            let mut command = codex();
            command.env("CODEX_HOME", &home);
            command
        };
        let binary = cli().unwrap();
        let mut args = vec![
            "--project".to_string(),
            ws.root.to_string_lossy().into_owned(),
            "mcp".into(),
        ];
        probe(&binary, &args, &ws.manifest.id, None).unwrap();
        connect(local, &binary, &args, "first", true).unwrap();
        connect(local, &binary, &args, "first", true).unwrap();
        assert_eq!(lookup(&mut local()).unwrap().len(), 1);
        let original = args.clone();
        args[1] = dir.join("other").to_string_lossy().into_owned();
        connect(local, &binary, &args, "second", true).unwrap();
        let entries = lookup(&mut local()).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(
            entries
                .iter()
                .any(|v| v["name"] == "wingapi" && v["transport"]["args"] == json!(original))
        );
        args.extend(["--desktop-grant".into(), id("grant")]);
        connect(local, &binary, &args, "second", true).unwrap();
        let entries = lookup(&mut local()).unwrap();
        assert!(
            entries
                .iter()
                .any(|v| v["name"] == "wingapi-second" && v["transport"]["args"] == json!(args))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
