//! 只保存当前面板的参数和运行状态。离开面板时释放任务的取消句柄。
use super::*;
use wingapi_app::load::{Config, Plan, Run};

pub(super) struct Panel {
    fields: [String; 5],
    mode: usize,
    plan: Option<Plan>,
    preview: Value,
    confirm: bool,
    post: bool,
    run: Option<Run>,
    message: String,
}
impl Default for Panel {
    fn default() -> Self {
        let c = Config::default();
        Self {
            fields: [
                c.concurrency as u64,
                c.rps,
                c.duration,
                c.warmup,
                c.timeout_ms,
            ]
            .map(|v| v.to_string()),
            mode: 0,
            plan: None,
            preview: Value::Null,
            confirm: false,
            post: false,
            run: None,
            message: String::new(),
        }
    }
}

impl Panel {
    fn prepare(&self, ws: &Workspace, ctx: &Context, page: &Page) -> Result<Plan> {
        let number = |i: usize| {
            self.fields[i]
                .trim()
                .parse::<u64>()
                .map_err(|_| tr("请输入非负整数"))
        };
        let config = Config {
            concurrency: number(0)?.try_into().map_err(|_| tr("并发过大"))?,
            rps: if self.mode == 0 { number(1)? } else { 0 },
            duration: number(2)?,
            warmup: number(3)?,
            timeout_ms: number(4)?,
        };
        if self.mode == 0 && config.rps == 0 {
            return Err("RPS 1–100".into());
        }
        Plan::new(&ws.manifest, &page.edits()?, ctx, config)
    }

    pub(super) fn render(
        &mut self,
        ui: &mut Ui<'_>,
        ws: &Workspace,
        ctx: &Context,
        page: &Page,
        vault: &variables::Vault,
    ) {
        ui.scroll().fill().children(|ui| {
            ui.column()
                .w_fill()
                .gap(12)
                .children(|ui| self.content(ui, ws, ctx, page, vault));
        });
    }
    fn content(
        &mut self,
        ui: &mut Ui<'_>,
        ws: &Workspace,
        ctx: &Context,
        page: &Page,
        vault: &variables::Vault,
    ) {
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            ui.heading(tr("性能压测"));
            ui.text(format!(
                "{}  ·  {}",
                page.item.request.method, page.item.name
            ))
            .w_fill()
            .truncate()
            .muted();
        });
        if self.preview.is_null() {
            ui.text(translated!("只重复发送当前静态请求。限已授权测试环境，最多 100 次/秒，不使用桌面会话、脚本、上传或重定向。","Repeat this static request only in an authorized test environment. Max 100/s. No desktop session, scripts, uploads or redirects.")).w_fill().text_sm().muted();
            ui.row().w_fill().h(34).gap(6).children(|ui| {
                editor::tabs(ui, &mut self.mode, &[tr("固定 RPS"), tr("固定并发")], 2);
            });
            for (i, (name, hint)) in [
                ("并发上限", "1–32"),
                ("RPS", "1–100"),
                ("时长（秒）", "1–60"),
                ("预热（秒）", "0–10"),
                ("超时（毫秒）", "1–30000"),
            ]
            .into_iter()
            .enumerate()
            {
                if i != 1 || self.mode == 0 {
                    input(ui, tr(name), &mut self.fields[i], hint, false);
                }
            }
            if ui
                .button(tr("预览压测"))
                .primary()
                .disabled(vault.loading || vault.unavailable)
                .clicked()
            {
                match self.prepare(ws, ctx, page) {
                    Ok(plan) => {
                        self.preview = plan.preview();
                        self.plan = Some(plan);
                        self.message.clear()
                    }
                    Err(e) => self.message = e,
                }
            }
            if vault.loading || vault.unavailable {
                ui.text(tr("本地变量尚未就绪")).muted();
            }
        } else {
            let preview = &self.preview;
            let origin = preview["origin"].as_str().unwrap_or_default();
            let c = &preview["config"];
            ui.text(origin).font_medium().w_fill().selectable();
            ui.text(translated!(
                "并发 {} · {} · {} 秒 · 预热 {} 秒 · 超时 {} ms · 最多 {} 次",
                "Concurrency {} · {} · {} s · Warmup {} s · Timeout {} ms · Up to {} requests",
                c["concurrency"],
                if c["rps"] == 0 {
                    tr("固定并发").to_owned()
                } else {
                    format!("{} RPS", c["rps"])
                },
                c["duration"],
                c["warmup"],
                c["timeoutMs"],
                preview["maxRequests"]
            ))
            .text_sm()
            .w_fill();
            let mut back = false;
            if let Some(run) = &mut self.run {
                let running = !run.finished();
                let report = run.snapshot();
                ui.row().w_fill().items_center().gap(10).children(|ui| {
                    if running {
                        ui.spinner().size(18);
                        ui.request_repaint_after(std::time::Duration::from_millis(250));
                        if ui.button(tr("停止压测")).clicked() {
                            run.stop()
                        }
                    } else {
                        back = ui.button(tr("修改参数")).clicked()
                    }
                    let state = match report["state"].as_str() {
                        Some("completed") => "已完成",
                        Some("failed") => "失败",
                        Some("cancelled") => "已停止",
                        Some("warmup") => "预热中",
                        _ => "运行中",
                    };
                    ui.text(format!("{}  ·  {} ms", tr(state), report["elapsedMs"]))
                        .font_medium();
                });
                report_view(ui, &report);
            } else {
                ui.checkbox(&mut self.confirm, tr("已核对目标，仅用于已授权的测试环境"));
                if preview["method"] == "POST" {
                    ui.checkbox(
                        &mut self.post,
                        tr("允许重复发送 POST，确认不会产生业务副作用"),
                    );
                }
                ui.row().w_fill().gap(10).children(|ui| {
                    back = ui.button(tr("修改参数")).clicked();
                    if ui
                        .button(tr("开始压测"))
                        .primary()
                        .disabled(!self.confirm || (preview["method"] == "POST" && !self.post))
                        .clicked()
                        && let Some(plan) = self.plan.take()
                    {
                        match plan.start(origin, self.post) {
                            Ok(run) => self.run = Some(run),
                            Err(e) => {
                                self.message = e;
                                back = true
                            }
                        }
                    }
                });
            }
            if back {
                self.run = None;
                self.plan = None;
                self.preview = Value::Null;
                self.confirm = false;
                self.post = false;
            }
        }
        if !self.message.is_empty() {
            ui.text(notice(&self.message)).w_fill();
        }
    }
}

fn report_view(ui: &mut Ui<'_>, r: &Value) {
    let muted = ui.theme().muted;
    let rate = r["successPercent"]
        .as_f64()
        .map_or_else(|| "—".to_owned(), |v| format!("{v:.2}%"));
    ui.row().w_fill().gap(8).children(|ui| {
        for (name, value) in [
            ("RPS", r["rps"].to_string()),
            (tr("成功率"), rate),
            (tr("已完成"), r["finished"].to_string()),
            (tr("失败"), r["failed"].to_string()),
        ] {
            ui.column()
                .w_fill()
                .p(12)
                .bg(muted)
                .rounded(8)
                .gap(6)
                .children(|ui| {
                    ui.text(name).text_sm().muted();
                    ui.heading(value);
                });
        }
    });
    ui.text(translated!(
        "在途 {} · 未发出 {} · 中止 {} · 预热 {}（失败 {}）",
        "Active {} · Dropped {} · Aborted {} · Warmup {} ({} failed)",
        r["active"],
        r["dropped"],
        r["aborted"],
        r["warmupSent"],
        r["warmupFailed"]
    ))
    .w_fill()
    .muted();
    if let Some(lat) = r.get("latencyMs") {
        line(ui);
        ui.text(translated!("响应耗时（毫秒）", "Response time (ms)"))
            .font_medium();
        ui.row().w_fill().gap(6).children(|ui| {
            for (key, label) in [
                ("avg", tr("平均")),
                ("p50", "P50"),
                ("p90", "P90"),
                ("p95", "P95"),
                ("p99", "P99"),
                ("max", "Max"),
            ] {
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(label).muted().text_sm();
                    ui.text(format!("{:.2}", lat[key].as_f64().unwrap_or_default()))
                        .mono();
                });
            }
        });
    }
    for (key, label) in [("statusCodes", "HTTP"), ("errors", tr("错误"))] {
        if let Some(map) = r[key].as_object().filter(|m| !m.is_empty()) {
            let counts = map
                .iter()
                .map(|(k, v)| format!("{k} × {v}"))
                .collect::<Vec<_>>()
                .join("     ");
            ui.text(format!("{label}   {counts}")).mono().w_fill();
        }
    }
    if let Some(reason) = r["reason"].as_str() {
        let text = match reason {
            "rateLimited" => translated!("服务返回 429，已停止压测", "Stopped on HTTP 429"),
            "consecutiveFailures" => translated!(
                "连续 10 次失败，已停止压测",
                "Stopped after 10 consecutive failures"
            ),
            _ => translated!("压测任务异常结束", "Load test interrupted"),
        };
        ui.text(text).w_fill();
    }
}
