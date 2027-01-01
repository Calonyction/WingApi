//! 认证和 Cookie 按项目、环境隔离。本机仅记住关闭自动 Cookie 的环境，不保存会话内容。
use super::*;
use forms::input;
use std::collections::BTreeMap;
use wingapi_app::{
    pkce::Pending,
    postman::{self as pm, packages},
};

#[derive(Default)]
pub(super) struct Sessions(BTreeMap<String, session::Session>);

impl Sessions {
    pub fn restore(disabled: &BTreeSet<String>) -> Self {
        Self(
            disabled
                .iter()
                .map(|env| (env.clone(), session::Session::default()))
                .collect(),
        )
    }

    pub fn disabled_cookie_envs(&self) -> BTreeSet<String> {
        self.0
            .iter()
            .filter(|(_, s)| s.cookies.is_none())
            .map(|(env, _)| env.clone())
            .collect()
    }

    // 首次使用时才分配。已有会话中的 None 表示用户明确关闭，不能再自动初始化。
    fn for_env(&mut self, env: &str) -> &mut session::Session {
        self.0
            .entry(env.to_owned())
            .or_insert_with(|| session::Session {
                cookies: Some(session::Jar::default()),
                ..Default::default()
            })
    }

    pub fn clear_removed_cookies(&mut self, manifest: &Manifest) {
        // 保留开关偏好，但同名环境重新创建时不能继承已删除环境的 Cookie。
        for (env, session) in &mut self.0 {
            if !env.is_empty()
                && !manifest.environments.contains_key(env)
                && let Some(jar) = &mut session.cookies
            {
                *jar = session::Jar::default();
            }
        }
    }

    pub fn cookies(&mut self, ui: &mut Ui<'_>, env: &str) -> bool {
        let session = self.for_env(env);
        let before = session.cookies.is_some();
        cookie_controls(ui, session);
        before != session.cookies.is_some()
    }

    pub fn attach(
        &mut self,
        env: &str,
        plan: &mut Plan,
        certs: Option<&certs::Manager>,
    ) -> Result<()> {
        plan.attach(self.for_env(env).clone());
        if let Some(certs) = certs {
            certs.attach(env, plan)?;
        }
        Ok(())
    }

    pub fn enabled(&self, env: &str, cookie: bool) -> bool {
        self.0.get(env).map_or(cookie, |s| {
            if cookie {
                s.cookies.is_some()
            } else {
                s.oauth.is_some()
            }
        })
    }
}

pub(super) enum Dialog {
    OAuth(Login),
    Cookies,
    Run(Panel),
    Vault(Panel),
}

impl Dialog {
    pub fn run(collection: &str) -> Self {
        let mut panel = Panel::default();
        panel.collection = collection.to_owned();
        Self::Run(panel)
    }
}

impl Desk {
    pub(super) fn tool_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(tool) = self.tool.as_deref_mut() else {
            return;
        };
        if !ui.is_dialog_open("workspace-tool") || ui.dialog_dismissed("workspace-tool") {
            self.tool = None;
            return;
        }
        let env = &self.ctx.environment;
        let title = match tool {
            Dialog::OAuth(_) => "OAuth 2.0",
            Dialog::Cookies => tr("Cookie 管理"),
            Dialog::Run(_) => tr("运行集合"),
            Dialog::Vault(_) => tr("私密变量"),
        };
        let scope = if matches!(tool, Dialog::Vault(_)) {
            &self.ws.manifest.name
        } else if env.is_empty() {
            tr("无环境")
        } else {
            env.as_str()
        };
        let mut close = false;
        ui.dialog("workspace-tool").title(title).children(|ui| {
            ui.column().w_fill().gap(10).children(|ui| {
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    let muted = dim(ui.theme());
                    ui.icon(if matches!(tool, Dialog::Vault(_)) {
                        I::Key
                    } else {
                        I::Layers
                    })
                    .size(14)
                    .text_color(muted);
                    ui.text(scope).text_sm().muted().w_fill().truncate();
                    let action = if matches!(tool, Dialog::Run(p) if p.stop.is_some()) {
                        tr("停止并关闭")
                    } else {
                        tr("完成")
                    };
                    close = ui.button(action).small().clicked();
                });
                line(ui);
                match tool {
                    Dialog::Cookies => self.saved_dirty |= self.sessions.cookies(ui, env),
                    Dialog::OAuth(login) => login.render(ui, self.sessions.for_env(env)),
                    Dialog::Run(panel) => {
                        if panel.ready(ui) {
                            panel.runner(ui, &self.ws, &self.ctx, &self.vault);
                        }
                    }
                    Dialog::Vault(panel) => {
                        if panel.ready(ui) {
                            panel.vault(ui, &self.ws);
                        }
                    }
                }
            });
        });
        if close {
            ui.close_dialog("workspace-tool");
            self.tool = None;
        }
    }
}

#[derive(Default)]
pub(super) struct Login {
    credentials: session::Credentials,
    method: usize,
    authorize: String,
    redirect: String,
    pending: Option<Pending>,
    callback: String,
    message: String,
}

fn cookie_controls(ui: &mut Ui<'_>, session: &mut session::Session) {
    let mut enabled = session.cookies.is_some();
    ui.row().w_fill().h(30).items_center().children(|ui| {
        ui.text(tr("自动保存并回传同源 Cookie"))
            .font_medium()
            .w_fill();
        if ui
            .switch(&mut enabled, "")
            .aria_label(tr("自动保存并回传同源 Cookie"))
            .changed()
        {
            session.cookies = enabled.then(session::Jar::default);
        }
    });
    ui.text(tr(
        "开关保存在本机。关闭开关或退出项目会清空 Cookie。手填值优先。",
    ))
    .muted()
    .text_sm()
    .w_fill();
    if let Some(jar) = &session.cookies {
        let entries = jar.entries();
        line(ui);
        let count = entries.len();
        let mut clear = false;
        ui.row().w_fill().items_center().children(|ui| {
            ui.text(translated!(
                "已保存 {count} 条 · 隐藏值",
                "{count} saved · values hidden"
            ))
            .text_sm()
            .muted()
            .w_fill();
            clear = ui
                .button(tr("清空 Cookie"))
                .small()
                .ghost()
                .disabled(count == 0)
                .clicked();
        });
        if clear {
            session.cookies = Some(session::Jar::default());
            return;
        }
        if count == 0 {
            return;
        }
        ui.list(count)
            .h(32. * count.min(7) as f32)
            .row_height(32)
            .show(|ui, i| {
                let (origin, path, name) = &entries[i];
                ui.row()
                    .w_fill()
                    .h(32)
                    .gap(10)
                    .items_center()
                    .children(|ui| {
                        ui.text(name).w_fill().truncate().tooltip(name);
                        ui.text(format!("{origin}{path}"))
                            .text_sm()
                            .muted()
                            .w_fill()
                            .truncate();
                        if ui.button(tr("删除")).small().ghost().clicked() {
                            jar.remove(origin, path, name)
                        }
                    });
            });
    }
}

impl Login {
    fn render(&mut self, ui: &mut Ui<'_>, session: &mut session::Session) {
        ui.text(tr(
            "仅当前环境、本次会话有效。发送时自动获取或刷新 Bearer，显式认证优先。",
        ))
        .w_fill()
        .muted()
        .text_sm();
        if let Some(oauth) = &session.oauth {
            ui.text(translated!("已启用 · {}", "Enabled · {}", oauth.origin()))
                .w_fill()
                .truncate();
            if ui.button(tr("停用并清除令牌")).clicked() {
                session.oauth = None;
                self.message.clear()
            }
            return;
        }
        let previous = self.method;
        ui.row().w_fill().h(32).gap(4).children(|ui| {
            editor::tabs(
                ui,
                &mut self.method,
                &[tr("客户端凭据"), tr("授权码 + PKCE"), tr("刷新令牌")],
                3,
            );
        });
        if self.method != previous {
            self.pending = None;
            self.callback.clear();
            self.credentials.refresh.clear();
            self.message.clear();
        }
        let c = &mut self.credentials;
        input(
            ui,
            tr("API 来源"),
            &mut c.origin,
            "https://api.example.com",
            false,
        );
        let mut changed = input(
            ui,
            "Token URL",
            &mut c.endpoint,
            "https://id.example.com/token",
            false,
        );
        changed |= input(ui, "Client ID", &mut c.client_id, tr("客户端标识"), false);
        input(
            ui,
            "Client Secret",
            &mut c.secret,
            if self.method == 0 {
                tr("客户端密钥")
            } else {
                tr("公开客户端可留空")
            },
            true,
        );
        if self.method != 2 {
            changed |= input(ui, "Scope", &mut c.scope, tr("可选，空格分隔"), false);
        }
        if self.method == 1 {
            changed |= input(
                ui,
                tr("授权地址"),
                &mut self.authorize,
                "https://id.example.com/authorize",
                false,
            );
            changed |= input(
                ui,
                tr("回调地址"),
                &mut self.redirect,
                tr("已注册的回调地址"),
                false,
            );
            if changed {
                self.pending = None;
                self.callback.clear()
            }
            if ui.button(tr("生成并复制授权链接")).clicked() {
                match Pending::begin(&self.authorize, &c.client_id, &self.redirect, &c.scope) {
                    Ok((pending, link)) => {
                        ui.copy_text(link);
                        self.pending = Some(pending);
                        self.message = tr("请在浏览器打开链接，授权后粘贴完整回调 URL").into()
                    }
                    Err(e) => self.message = e,
                }
            }
            input(
                ui,
                tr("回调结果"),
                &mut self.callback,
                tr("粘贴含 code 和 state 的完整 URL"),
                true,
            );
        } else if self.method == 2 {
            input(ui, "Refresh Token", &mut c.refresh, tr("刷新令牌"), true);
        }
        if ui.button(tr("启用自动认证")).primary().clicked() {
            let result = (|| {
                if self.method != 2 {
                    c.refresh.clear()
                } else if c.refresh.is_empty() {
                    return Err(tr("请填写刷新令牌").to_owned());
                }
                let code = if self.method == 1 {
                    Some(
                        self.pending
                            .as_ref()
                            .ok_or(tr("请重新生成授权链接"))?
                            .finish(&c.client_id, &self.callback)?,
                    )
                } else {
                    None
                };
                session::OAuth::new(session::Credentials {
                    origin: c.origin.clone(),
                    endpoint: c.endpoint.clone(),
                    secret: c.secret.clone(),
                    client_id: c.client_id.clone(),
                    scope: c.scope.clone(),
                    refresh: c.refresh.clone(),
                    code,
                })
            })();
            match result {
                Ok(auth) => {
                    session.oauth = Some(auth);
                    *self = Self::default()
                }
                Err(e) => self.message = e,
            }
        }
        if !self.message.is_empty() {
            ui.text(&self.message).w_fill().muted();
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    collection: String,
    origins: String,
    scripts: bool,
    cookies: bool,
    keys: String,
    file: Option<PathBuf>,
    package: String,
    installed: Option<Vec<String>>,
    key: String,
    secret: String,
    remove: bool,
    worker: Option<Receiver<Result<String>>>,
    message: String,
    stop: Option<pm::Stop>,
}
impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.stop()
        }
    }
}
impl Panel {
    fn start(&mut self, ui: &mut Ui<'_>, task: impl FnOnce() -> Result<String> + Send + 'static) {
        let wake = ui.waker();
        let (tx, rx) = mpsc::channel();
        self.message.clear();
        self.worker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(task());
            wake.wake()
        });
    }

    fn ready(&mut self, ui: &mut Ui<'_>) -> bool {
        if let Some(rx) = &self.worker {
            let result = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(_) => Some(Err(tr("操作失败").into())),
            };
            if let Some(r) = result {
                self.message = r.unwrap_or_else(|e| e);
                self.worker = None;
                self.installed = None;
                self.stop = None;
            }
        }
        if !self.message.is_empty() {
            ui.text(notice(&self.message)).w_fill().text_sm();
        }
        if self.worker.is_some() {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                ui.spinner().size(20);
                ui.text(translated!("正在处理…", "Working…"));
                if let Some(stop) = &self.stop {
                    ui.spacer();
                    if ui.button(tr("取消")).clicked() {
                        stop.stop()
                    }
                }
            });
            return false;
        }

        true
    }
    pub fn packages(&mut self, ui: &mut Ui<'_>) {
        preferences::group(ui, "脚本依赖", |ui| {
            ui.column().w_fill().gap(12).py(14).children(|ui| {
                if self.ready(ui) {
                    self.modules(ui)
                }
            });
        });
    }
    fn runner(&mut self, ui: &mut Ui<'_>, ws: &Workspace, ctx: &Context, vault: &variables::Vault) {
        let Some(c) = ws.manifest.collection(&self.collection) else {
            return;
        };
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text(&c.name).font_semibold().w_fill().truncate();
            if ui
                .button(tr("离线检查"))
                .small()
                .disabled(vault.busy())
                .clicked()
            {
                let (ws, ctx, id) = (ws.clone(), ctx.clone(), c.id.clone());
                self.start(ui, move || Ok(imports::check(&ws, &ctx, &id)));
            }
        });
        if self.worker.is_some() {
            return;
        }
        ui.text(translated!(
            "离线检查不会发送请求。运行时按保存顺序发送，变量只在本轮有效。",
            "Offline checks send no requests. Runs use saved order and temporary variables."
        ))
        .text_sm()
        .muted()
        .w_fill();
        input(
            ui,
            &translated!("允许来源", "Origins"),
            &mut self.origins,
            "https://api.example.org",
            false,
        );
        ui.text(translated!(
            "填写完整来源，多个来源用空格分隔。同样适用于脚本子请求。禁用重定向和文件上传。",
            "Space-separated origins, including script subrequests. Redirects and uploads are off."
        ))
        .text_sm()
        .muted()
        .w_fill();
        if let Some([path]) = ui.file_dialog_result("postman-data") {
            self.file = Some(path.clone())
        }
        ui.row().gap(8).w_fill().items_center().children(|ui| {
            if ui
                .button(translated!("选择 CSV / JSON", "Choose CSV / JSON"))
                .clicked()
            {
                ui.show_file_dialog("postman-data", FileDialog::open_file())
            }
            if let Some(path) = &self.file {
                ui.text(
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .as_ref(),
                )
                .w_fill()
                .truncate();
                if ui.button(tr("清除")).ghost().clicked() {
                    self.file = None
                }
            } else {
                ui.text(translated!(
                    "可选，默认运行一轮",
                    "Optional, one iteration by default"
                ))
                .muted()
                .text_sm();
            }
        });
        ui.checkbox(
            &mut self.cookies,
            translated!(
                "每轮独立回传同源 Cookie",
                "Share same-origin cookies within each iteration"
            ),
        );
        ui.checkbox(
            &mut self.scripts,
            translated!(
                "本次允许集合脚本和同集合请求调用",
                "Allow scripts and same-collection calls for this run"
            ),
        );
        input(
            ui,
            tr("授权键名"),
            &mut self.keys,
            tr("如 token，多个键名用空格分隔，留空不授权"),
            false,
        );
        if !self.keys.trim().is_empty() && self.scripts {
            ui.text(tr("本次脚本可读取、改写或删除授权的私密变量。"))
                .text_sm()
                .muted()
                .w_fill();
        }
        if ui
            .button(translated!("运行集合", "Run collection"))
            .primary()
            .disabled(self.origins.trim().is_empty() || vault.busy() || vault.unavailable)
            .clicked()
        {
            let opts = pm::Options {
                grants: wingapi_app::scripts::Permissions {
                    project: ws.local_key(),
                    origins: self.origins.split_whitespace().map(String::from).collect(),
                    vault: self.keys.split_whitespace().map(String::from).collect(),
                    ..Default::default()
                },
                scripts: self.scripts,
                cookies: self.cookies,
                file: self.file.clone(),
                ..Default::default()
            };
            self.stop = Some(opts.stop.clone());
            self.scripts = false;
            self.keys.clear();
            let suite = pm::Suite::new(ws, &self.collection);
            let ctx = ctx.clone();
            let en = english();
            self.start(ui, move || {
                let r = pm::run(suite?, ctx, opts)?;
                Ok(format!(
                    "{} · {} / {} / {} / {} · {} ms",
                    if en {
                        "Iterations / Sent / Skipped / Failed"
                    } else {
                        "轮次 / 已发送 / 跳过 / 失败"
                    },
                    r.iterations,
                    r.sent,
                    r.skipped,
                    r.failed,
                    r.elapsed_ms
                ))
            });
        }
    }
    fn modules(&mut self, ui: &mut Ui<'_>) {
        ui.text(translated!("仅安装可信的单文件 CommonJS / UMD 包，单包最多 2 MiB。在线安装从 jsDelivr 获取指定版本，本机所有项目共用。","Install trusted standalone CommonJS / UMD files up to 2 MiB. Online installs use jsDelivr. Shared across local projects.")).text_sm().w_fill().muted();
        input(
            ui,
            &translated!("名称与版本", "Name & version"),
            &mut self.package,
            "lodash@4.17.21",
            false,
        );
        let mut install = false;
        ui.row().gap(8).children(|ui| {
            install = ui
                .button(translated!("下载并安装", "Download and install"))
                .disabled(self.package.trim().is_empty())
                .clicked();
            if ui
                .button(translated!("本机安装…", "Install local file…"))
                .disabled(self.package.trim().is_empty())
                .clicked()
            {
                ui.show_file_dialog("postman-module", FileDialog::open_file())
            }
            if ui
                .button(translated!("释放空闲进程", "Release idle workers"))
                .ghost()
                .clicked()
            {
                wingapi_app::scripts::clear_idle();
                self.message = translated!("已释放空闲脚本进程", "Idle workers released")
            }
        });
        let local = ui
            .file_dialog_result("postman-module")
            .and_then(|x| x.first().cloned());
        if install || local.is_some() {
            let name = self.package.trim().to_owned();
            self.start(ui, move || {
                packages::install(&name, local.as_deref())?;
                Ok(format!("✓ {name}"))
            });
            return;
        }
        if self.installed.is_none() {
            self.installed = Some(packages::list().unwrap_or_else(|e| {
                self.message = e;
                vec![]
            }))
        }
        let mut remove = None;
        for name in self.installed.as_ref().unwrap() {
            ui.row().w_fill().items_center().children(|ui| {
                ui.text(name).mono().w_fill();
                if ui
                    .button(translated!("移除", "Remove"))
                    .small()
                    .ghost()
                    .clicked()
                {
                    remove = Some(name.clone())
                }
            });
        }
        if let Some(name) = remove {
            self.start(ui, move || {
                packages::remove(&name)?;
                Ok(String::new())
            });
        }
    }
    fn vault(&mut self, ui: &mut Ui<'_>, ws: &Workspace) {
        let storage = if cfg!(target_os = "windows") {
            tr("Windows 凭据管理器")
        } else if cfg!(target_os = "linux") {
            "Linux Secret Service"
        } else {
            tr("macOS 钥匙串")
        };
        ui.text(translated!(
            "保存在 {storage}，仅当前项目可用。各环境共用，请用不同键名区分。",
            "Stored in {storage} for this project. Environments share the same keys."
        ))
        .text_sm()
        .muted()
        .w_fill();
        if input(ui, tr("键名"), &mut self.key, tr("例如 token"), false) {
            self.remove = false;
            self.message.clear();
        }
        input(
            ui,
            tr("新值"),
            &mut self.secret,
            tr("填写实际密钥，如不含 Bearer 的令牌"),
            true,
        );
        let valid = pm::vault::valid_name(&self.key);
        if !valid && !self.key.is_empty() {
            let danger = ui.theme().danger;
            ui.text(tr(
                "键名最多 128 字节，不能包含空格、冒号、花括号或控制字符。",
            ))
            .text_color(danger)
            .text_sm()
            .w_fill();
        }
        let mut op = None;
        ui.row().gap(8).children(|ui| {
            if ui
                .button(translated!("保存到本地", "Save locally"))
                .disabled(!valid || self.secret.is_empty())
                .clicked()
            {
                op = Some("set")
            }
            if ui
                .button(if self.remove {
                    translated!("确认删除", "Confirm delete")
                } else {
                    translated!("删除密钥", "Delete secret")
                })
                .disabled(!valid)
                .clicked()
            {
                if self.remove {
                    op = Some("unset")
                } else {
                    self.remove = true;
                }
            }
        });
        let key = if valid { self.key.as_str() } else { "token" };
        let reference = format!("{{{{vault:{key}}}}}");
        let bg = preferences::card_color(ui.theme());
        ui.column()
            .w_fill()
            .rounded(9)
            .bg(bg)
            .p(12)
            .gap(7)
            .children(|ui| {
                ui.row().w_fill().items_center().children(|ui| {
                    ui.text(tr("保存后如何使用")).font_medium().w_fill();
                    if ui
                        .button(tr("复制引用"))
                        .icon(I::Copy)
                        .small()
                        .ghost()
                        .disabled(!valid)
                        .clicked()
                    {
                        ui.copy_text(&reference);
                    }
                });
                ui.text(tr("1. 复制引用，填入请求头。"))
                    .text_sm()
                    .muted()
                    .w_fill();
                ui.text(format!("Authorization: Bearer {reference}"))
                    .mono()
                    .text_sm()
                    .selectable()
                    .w_fill()
                    .truncate()
                    .tooltip(&reference);
                ui.text(translated!(
                    "2. 发送时只填键名 {key}，点「仅本次运行」。",
                    "2. Click Send, enter only {key} in Allowed keys, then click Allow once."
                ))
                .text_sm()
                .muted()
                .w_fill();
            });
        if let Some(op) = op {
            self.remove = false;
            let (project, key, value) = (
                ws.local_key(),
                self.key.clone(),
                std::mem::take(&mut self.secret),
            );
            self.start(ui, move || {
                pm::vault::access(&project, &key, op, Some(&value))?;
                Ok(format!("✓ {key}"))
            });
        }
    }
}
