//! 前置操作在工作线程运行。发送前校验编辑内容和工作区仍然一致。
use super::*;
use wingapi_app::hooks::pipeline;

pub(super) struct Prepare {
    doc: Item,
    manifest: Manifest,
    context: Context,
    output: Option<PathBuf>,
    scripts: String,
    origins: String,
    project: String,
    vault_keys: String,
    vault_hint: String,
    catalog: Option<std::sync::Arc<wingapi_app::postman::Suite>>,
    allow_nested: bool,
    rx: Option<Receiver<Prepared>>,
    lines: Vec<String>,
    missing: Vec<String>,
    plan: Option<Plan>,
    error: String,
    preview: String,
    preview_only: bool,
    pub(super) direct: bool,
}
struct Prepared {
    result: Result<Plan>,
    missing: Vec<String>,
    lines: Vec<String>,
}
impl Prepare {
    fn start(&mut self, wake: Waker) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let (m, d, ctx) = (
            self.manifest.clone(),
            self.doc.clone(),
            self.context.clone(),
        );
        let mut permissions = if self.preview_only {
            Default::default()
        } else {
            wingapi_app::scripts::Permissions {
                origins: self.origins.split_whitespace().map(String::from).collect(),
                project: self.project.clone(),
                vault: self
                    .vault_keys
                    .split_whitespace()
                    .map(String::from)
                    .collect(),
                ..Default::default()
            }
        };
        let catalog = if self.allow_nested {
            self.catalog.take()
        } else {
            None
        };
        let collect = !self.preview_only;
        std::thread::spawn(move || {
            let mut missing = vec![];
            let mut lines = vec![];
            let result = {
                if let Some(suite) = catalog {
                    permissions.nested = Some(wingapi_app::postman::Nested::new(suite, &ctx, &d));
                }
                prepare_steps(&m, &d, &ctx, true, permissions, Some(&mut missing), collect.then_some(&mut lines))
            };
            let _ = tx.send(Prepared { result, missing, lines });
            wake.wake();
        });
    }
    fn same_target(&self, http: &Http) -> bool {
        let Some(expected) = request_origin(&self.manifest, &self.doc, &self.context) else {
            return false;
        };
        http.method == self.doc.request.method.trim()
            && wingapi_app::scripts::origin(&http.path, false).is_ok_and(|actual| actual == expected)
    }

    fn poll(&mut self) -> Option<Plan> {
        let rx = self.rx.as_ref()?;
        match rx.try_recv().map(|data| {
            self.missing = data.missing;
            self.lines = data.lines;
            data.result
        }) {
            Ok(Ok(plan)) if plan.skipped() => {
                self.error = translated!("脚本已跳过请求，未发送", "Request skipped by script")
            }
            Ok(Ok(plan)) => {
                let steps = pipeline(&self.manifest, &self.doc);
                if self.direct
                    && !plan.http.has_files()
                    && (steps.before.is_empty() || self.same_target(&plan.http))
                {
                    return Some(plan);
                }
                let env = if self.context.environment.is_empty() {
                    tr("无环境")
                } else {
                    &self.context.environment
                };
                let body = if self.vault_keys.trim().is_empty() {
                    plan.preview()
                } else {
                    translated!(
                        "已隐藏本次授权的请求内容，请确认目标来源。\n{}",
                        "Request contents hidden for Vault access. Check the origin.\n{}",
                        wingapi_app::scripts::origin(&plan.http.path, false).unwrap_or_default()
                    )
                };
                let text = body
                    .char_indices()
                    .nth(32768)
                    .map_or(body.as_str(), |(i, _)| &body[..i]);
                self.preview = translated!(
                    "{env}  ·  前置 {}  ·  后置 {}  {}\n\n{text}{}",
                    "{env}  ·  Before {}  ·  After {}  {}\n\n{text}{}",
                    steps.before.len(),
                    steps.after.len(),
                    if plan.http.has_files() {
                        tr("  ·  包含文件上传")
                    } else {
                        ""
                    },
                    if text.len() < body.len() {
                        tr("\n… 已截断")
                    } else {
                        ""
                    }
                );
                self.plan = Some(plan)
            }
            // 继承的认证或嵌套变量可能在展开后才引用 Vault，此时再让用户指定键名。
            Ok(Err(e)) if self.direct && e.starts_with("缺少变量 vault:") => {}
            Ok(Err(e)) => self.error = e,
            Err(TryRecvError::Empty) => return None,
            Err(_) => self.error = tr("前置操作中断").into(),
        }
        self.rx = None;
        None
    }
}
impl Desk {
    pub(super) fn prepare_steps(
        &mut self,
        ui: &mut Ui<'_>,
        output: Option<PathBuf>,
        preview_only: bool,
    ) -> Result<()> {
        if self.vault.unavailable {
            return Err(tr("本地变量不可用，请检查本地文件和钥匙串后重新打开项目").into());
        }
        if self.vault.loading {
            return Err(tr("请等待本地变量加载").into());
        }
        let doc = self.current().edits()?;
        let hooks = pipeline(&self.ws.manifest, &doc);
        let mut scripts = String::new();
        for (title, steps) in [("前置", &hooks.before), ("后置", &hooks.after)] {
            for (i, s) in steps.iter().enumerate() {
                if s.kind == "script" && !(title == "后置" && preview_only) {
                    let title = tr(title);
                    scripts.push_str(&format!("// {title} {}\n{}\n\n", i + 1, s.value));
                }
            }
        }
        let nested = scripts.contains("runRequest") && !preview_only;
        // 点击发送即运行已启用的步骤。额外权限仍需用户指定，宿主默认不授予任何键或来源。
        let direct = !preview_only
            && hooks.active()
            && !wingapi_app::postman::vault::referenced(&doc.request)
            && !nested
            && !scripts.contains("sendRequest")
            && !scripts.contains("pm.vault")
            && !scripts.contains("vault:");
        let mut keys = Vec::new();
        if !preview_only {
            for key in wingapi_app::postman::vault::referenced_keys(&doc.request) {
                if !keys.contains(&key) {
                    keys.push(key);
                    if keys.len() == 8 {
                        break;
                    }
                }
            }
        }
        let mut pending = Prepare {
            project: self.ws.local_key(),
            vault_keys: String::new(),
            vault_hint: keys.join(" "),
            allow_nested: false,
            catalog: nested
                .then(|| wingapi_app::postman::Suite::new(&self.ws, &doc.service))
                .transpose()?,
            doc,
            context: self.ctx.clone(),
            manifest: self.ws.manifest.clone(),
            output,
            scripts,
            origins: String::new(),
            rx: None,
            lines: vec![],
            missing: vec![],
            plan: None,
            error: String::new(),
            preview: String::new(),
            preview_only,
            direct,
        };
        if direct || preview_only && pending.scripts.is_empty() {
            pending.start(ui.waker());
        }
        self.preparing = Some(pending);
        if !direct {
            ui.open_dialog("run-steps");
        }
        Ok(())
    }
    fn send_prepared(&mut self, run: Prepare, plan: Plan, wake: Waker) -> Result<()> {
        self.writable()?;
        self.ws.current("")?;
        self.ws.current(&run.doc.id)?;
        if !run.doc.operation_ref.is_empty() && !run.doc.snapshot {
            self.ws.current(&run.doc.operation_ref)?;
        }
        if self.current().edits()? != run.doc
            || self.ctx != run.context
            || self.ws.manifest != run.manifest
        {
            return Err(tr("当前请求、环境或项目已变化，请重新发送").into());
        }
        self.start_request(plan, wake, run.output)?;
        self.page().console = editor::Console::new(run.lines);
        Ok(())
    }
    pub(super) fn review_steps(&mut self, ui: &mut Ui<'_>) {
        let Some(mut run) = self.preparing.take() else {
            return;
        };
        if run.direct {
            if ui.key_pressed(Key::Escape) || self.current().item.id != run.doc.id {
                return;
            }
        } else if !ui.is_dialog_open("run-steps") || ui.dialog_dismissed("run-steps") {
            return;
        }
        let polling = run.rx.is_some();
        if let Some(plan) = run.poll() {
            let result = self.send_prepared(run, plan, ui.waker());
            self.report(result);
            return;
        }
        if polling && run.rx.is_none() && run.plan.is_none()
            && !run.preview_only && self.current().item.id == run.doc.id
        {
            if !run.error.is_empty() {
                run.lines.push(format!("失败  {}", run.error));
            }
            self.page().console = editor::Console::new(std::mem::take(&mut run.lines));
        }
        if !run.preview_only && !run.missing.is_empty() {
            if !run.direct {
                ui.close_dialog("run-steps");
            }
            if self.current().edits().as_ref() != Ok(&run.doc)
                || self.ctx != run.context
                || self.ws.manifest != run.manifest
            {
                self.report(Err(tr("当前请求、环境或项目已变化，请重新发送").into()));
            } else {
                let rerun = pipeline(&run.manifest, &run.doc)
                    .before
                    .iter()
                    .any(|s| s.kind == "script");
                let result = self.prompt_missing(ui, run.output, run.missing, rerun);
                self.report(result);
            }
            return;
        }
        let wait = run.rx.is_some();
        if run.direct {
            if wait {
                self.preparing = Some(run);
                return;
            }
            if !run.error.is_empty() {
                self.report(Err(run.error));
                return;
            }
            run.direct = false;
            ui.open_dialog("run-steps");
        }
        let consent = !wait && run.error.is_empty() && run.plan.is_none();
        let vault_only = consent && run.scripts.is_empty();
        let mut cancel = false;
        let mut confirm = false;
        let title = if wait {
            tr("正在运行前置操作")
        } else if vault_only {
            tr("授权使用私密变量")
        } else if consent {
            tr("确认运行 JavaScript")
        } else if run.preview_only {
            tr("前置操作预览")
        } else {
            tr("核对实际请求")
        };
        ui.dialog("run-steps").title(title).children(|ui| {
            if wait {
                ui.spinner().size(20);
            } else if !run.error.is_empty() {
                let color = ui.theme().danger;
                ui.text(notice(&run.error)).text_color(color).w_fill();
            } else {
                ui.text(if vault_only {
                    tr("只填写本次允许使用的键名，不要填写密钥值。")
                } else if consent {
                    tr("脚本可读取变量并更改请求。请核对来源，只授权本次运行。")
                } else if !run.vault_keys.trim().is_empty() {
                    tr("私密变量已隐藏。请核对接收密钥的目标地址。")
                } else if run.preview_only {
                    tr("没有发送请求，变量修改不会保留。")
                } else {
                    tr("包含解析后的实际值，请检查目标、请求头和正文。")
                })
                .muted()
                .text_sm();
                let vault = consent && !run.preview_only;
                if vault {
                    if !run.vault_hint.is_empty() {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text(tr("请求引用")).text_sm().muted();
                            ui.text(&run.vault_hint)
                                .mono()
                                .w_fill()
                                .text_sm()
                                .selectable()
                                .truncate()
                                .tooltip(&run.vault_hint);
                        });
                    }
                    ui.text(tr("授权键名")).text_sm();
                    ui.text_input(&mut run.vault_keys)
                        .aria_label(tr("授权键名"))
                        .placeholder(if run.vault_hint.is_empty() {
                            tr("如 token，多个键名用空格分隔，留空不授权")
                        } else {
                            tr("多个键名用空格分隔")
                        })
                        .small()
                        .w_fill();
                    if !vault_only && !run.vault_keys.trim().is_empty() {
                        ui.text(tr("本次脚本可读取、改写或删除授权的私密变量。"))
                            .text_sm()
                            .muted()
                            .w_fill();
                    }
                    if run.catalog.is_some() {
                        ui.checkbox(
                            &mut run.allow_nested,
                            translated!(
                                "允许调用同集合请求和脚本",
                                "Allow same-collection requests and scripts"
                            ),
                        );
                    }
                }
                let http = consent
                    && !run.preview_only
                    && (run.scripts.contains("sendRequest") || run.catalog.is_some());
                if http {
                    ui.text(tr("允许脚本立即请求以下来源，留空禁止")).text_sm();
                    ui.text_input(&mut run.origins)
                        .placeholder(tr("https://example.com，多个来源用空格分隔"))
                        .aria_label(tr("允许的子请求来源"))
                        .w_fill()
                        .small();
                }
                if !vault_only {
                    let extra = if http { 58. } else { 0. } + if vault { 66. } else { 0. };
                    let height = (ui.window_size().1 - 280. - extra).clamp(120., 350.);
                    ui.column().h(height).w_fill().children(|ui| {
                        panels::code(
                            ui,
                            if consent { &run.scripts } else { &run.preview },
                            476.,
                            false,
                        )
                    });
                }
            }
            ui.row().w_fill().gap(8).children(|ui| {
                ui.spacer();
                cancel = ui.button(tr("取消")).ghost().clicked();
                if consent {
                    if ui
                        .button(tr("仅本次运行"))
                        .primary()
                        .disabled(vault_only && run.vault_keys.trim().is_empty())
                        .clicked()
                    {
                        run.start(ui.waker());
                    }
                } else if run.plan.is_some() && !run.preview_only {
                    confirm = ui.button(tr("确认发送")).primary().clicked()
                }
            });
        });
        if confirm || cancel {
            ui.close_dialog("run-steps");
        }
        if confirm {
            let plan = run.plan.take().unwrap();
            let result = self.send_prepared(run, plan, ui.waker());
            self.report(result);
        } else if !cancel {
            self.preparing = Some(run)
        }
    }
}
