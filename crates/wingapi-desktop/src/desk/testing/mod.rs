//! 工作区测试标签。功能测试复用 AI 批次，压测只消费已确认的独立计划。
mod report;
use super::*;
use forms::input;
use std::time::{Duration, Instant};
use wingapi_app::{
    automation::{self, Access, RunAccess},
    load::{Plan as LoadPlan, Profile, Run},
    postman,
};

struct Step {
    id: String,
    name: String,
    method: String,
    path: String,
    selected: bool,
    case: bool,
}
pub(super) struct Panel {
    single: Option<Item>,
    name: String,
    steps: Vec<Step>,
    tab: usize,
    mode: usize,
    fields: [String; 5],
    stages: Vec<[String; 2]>,
    threshold: String,
    parallel: usize,
    iterations: String,
    stop: bool,
    scripts: bool,
    cookies: bool,
    data: Option<PathBuf>,
    load: Option<LoadPlan>,
    run: Option<Run>,
    session: Option<automation::Session>,
    preview: Value,
    report: Value,
    updated: Option<Instant>,
    confirm: bool,
    post: bool,
    message: String,
}
impl Default for Panel {
    fn default() -> Self {
        let c = wingapi_app::load::Config::default();
        Self {
            single: None,
            name: String::new(),
            steps: vec![],
            tab: 0,
            mode: 0,
            fields: [
                c.concurrency as u64,
                c.rps,
                c.duration,
                c.warmup,
                c.timeout_ms,
            ]
            .map(|x| x.to_string()),
            stages: vec![
                ["10".into(), "20".into()],
                ["30".into(), "20".into()],
                ["50".into(), "20".into()],
            ],
            threshold: String::new(),
            parallel: 0,
            iterations: "1".into(),
            stop: true,
            scripts: false,
            cookies: false,
            data: None,
            load: None,
            run: None,
            session: None,
            preview: Value::Null,
            report: Value::Null,
            updated: None,
            confirm: false,
            post: false,
            message: String::new(),
        }
    }
}

impl Panel {
    pub fn title(&self) -> &'static str {
        if self.single.is_some() {
            tr("性能测试")
        } else {
            tr("自动化测试")
        }
    }
    pub fn single(item: Item) -> Self {
        Self {
            name: format!("{}   {}", item.request.method, item.name),
            single: Some(item),
            tab: 1,
            ..Default::default()
        }
    }
    pub fn collection(ws: &Workspace, id: &str, name: &str) -> Self {
        let mut items = ws
            .items
            .iter()
            .filter(|d| !d.deleted && d.service == id)
            .collect::<Vec<_>>();
        items.sort_by_key(|d| d.postman_order.unwrap_or(u32::MAX));
        let parents = items
            .iter()
            .map(|d| (&d.id, *d))
            .collect::<std::collections::HashMap<_, _>>();
        let steps = items
            .iter()
            .map(|d| {
                let h = if d.snapshot {
                    &d.request
                } else {
                    &parents.get(&d.operation_ref).copied().unwrap_or(d).request
                };
                Step {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    method: h.method.clone(),
                    path: wingapi_app::mock::request_path(&h.path).to_string(),
                    case: d.kind == "Case",
                    selected: false,
                }
            })
            .collect();
        Self {
            name: name.into(),
            steps,
            ..Default::default()
        }
    }
    fn profile(&self) -> Result<Profile> {
        let mut p = Profile::default();
        let num = |i: usize| {
            self.fields[i]
                .trim()
                .parse::<u64>()
                .map_err(|_| tr("请输入非负整数"))
        };
        p.config.concurrency = num(0)?.try_into().map_err(|_| tr("并发过大"))?;
        p.config.warmup = num(3)?;
        p.config.timeout_ms = num(4)?;
        if self.mode == 2 {
            p.stages(&self.stage_text())?
        } else {
            p.config.duration = num(2)?;
            p.config.rps = if self.mode == 0 { num(1)? } else { 0 };
            if self.mode == 0 && p.config.rps == 0 {
                return Err("RPS 1–100".into());
            }
        }
        if !self.threshold.trim().is_empty() {
            p.thresholds(self.threshold.trim())?
        }
        if let Some(path) = &self.data {
            p.data(path)?
        }
        p.cookies = self.cookies;
        p.interval = Some(1);
        Ok(p)
    }
    fn stage_text(&self) -> String {
        self.stages
            .iter()
            .map(|[r, d]| format!("{r}:{d}s"))
            .collect::<Vec<_>>()
            .join(",")
    }
    fn ids(&self) -> Vec<String> {
        if let Some(i) = &self.single {
            return vec![i.id.clone()];
        }
        self.steps
            .iter()
            .filter(|s| s.selected)
            .map(|s| s.id.clone())
            .collect()
    }
    fn batch(&self, ids: &[String]) -> Result<Value> {
        let mut batch =
            json!({"requests":ids.iter().map(|id|json!({"id":id})).collect::<Vec<_>>()});
        if self.tab == 0 {
            batch["parallel"] = json!(if self.parallel == 0 { 1 } else { 4 });
            batch["stopOnFailure"] = json!(self.stop);
            if self.data.is_none() {
                batch["iterations"] = json!(
                    self.iterations
                        .parse::<usize>()
                        .map_err(|_| tr("请输入非负整数"))?
                );
            }
        }
        Ok(batch)
    }
    fn prepare(&mut self, ws: &Workspace, ctx: &Context, copy: bool) -> Result<String> {
        let ids = self.ids();
        if ids.is_empty() {
            return Err(translated!("请先选择测试步骤", "Select steps first"));
        }
        let mut batch = self.batch(&ids)?;
        if ids.len() > if self.tab == 1 { 100 } else { 2000 } {
            return Err(translated!(
                "性能测试最多 100 步，功能测试最多 2000 步",
                "Up to 100 load steps or 2000 functional steps"
            ));
        }
        let items = if let Some(item) = &self.single {
            vec![item.clone()]
        } else {
            ids.iter()
                .map(|id| ws.resolve_saved(id))
                .collect::<Result<Vec<_>>>()?
        };
        let origin = request_origin(&ws.manifest, &items[0], ctx)
            .ok_or_else(|| translated!("请先确认环境和目标地址", "Check environment and target"))?;
        if items
            .iter()
            .any(|i| request_origin(&ws.manifest, i, ctx).as_ref() != Some(&origin))
        {
            return Err(translated!(
                "请选择同一来源的步骤",
                "Select steps on one origin"
            ));
        }
        if copy && self.single.is_some() && ws.resolve_saved(&ids[0]).as_ref() != Ok(&items[0]) {
            return Err(translated!(
                "请先保存当前接口或用例",
                "Save the request or case first"
            ));
        }

        if self.tab == 1 {
            let plan = LoadPlan::batch(&ws.manifest, items, ctx, self.profile()?)?;
            if copy {
                let mut cmd = self.command(ws, ctx, &origin, &ids, &batch, 0)?;
                if plan.preview()["requiresPost"] == true {
                    cmd += " --allow-post"
                }
                return Ok(cmd);
            }
            self.preview = plan.preview();
            self.load = Some(plan)
        } else {
            let mut access = RunAccess::single(&ids[0], &origin);
            access.ids = ids.clone();
            access.cookies = self.cookies;
            access.scripts = self.scripts;
            if let Some(path) = &self.data {
                batch["data"] = postman::batch_data(path)?;
                access.inputs = true;
            }
            let rounds = batch["data"].as_array().map_or_else(
                || batch["iterations"].as_u64().unwrap_or(1) as usize,
                Vec::len,
            );
            let quota = ids.len().saturating_mul(rounds);
            if !(1..=2000).contains(&quota) {
                return Err(translated!(
                    "请求总数需为 1–2000 次",
                    "Expected 1–2000 requests"
                ));
            }
            access.quota = quota;
            let mut session = automation::Session::configured(
                ws.clone(),
                ctx.clone(),
                Access {
                    run: Some(access),
                    ..Default::default()
                },
            )
            .map_err(|e| e.1)?;
            let preview = session.call("run_batch_plan", &batch).map_err(|e| e.1)?;
            if copy {
                batch.as_object_mut().unwrap().remove("data");
                return self.command(ws, ctx, &origin, &ids, &batch, quota);
            }
            self.preview = preview;
            self.session = Some(session)
        }
        self.preview["environment"] = json!(ctx.environment);
        Ok(String::new())
    }
    fn command(
        &self,
        ws: &Workspace,
        ctx: &Context,
        origin: &str,
        ids: &[String],
        batch: &Value,
        quota: usize,
    ) -> Result<String> {
        #[cfg(not(windows))]
        let q = curl::quote;
        #[cfg(windows)]
        let q = |s: &str| format!("'{}'", s.replace('\'', "''"));
        let mut cmd = automation::command(&ai::cli()?, &ws.root);
        if self.tab == 0 {
            cmd += &format!(" ai run_batch_plan - --max-runs {quota}");
            for id in ids {
                cmd += &format!(" --allow-run {}", q(id))
            }
            if self.scripts {
                cmd += " --allow-scripts"
            }
            if self.data.is_some() {
                cmd += " --allow-input"
            }
        } else {
            cmd += " load ";
            if self.single.is_some() {
                cmd += &q(&ids[0])
            } else {
                cmd += "--plan -"
            }
            let [c, r, d, w, t] = &self.fields;
            // 只复制经校验的数值；永不自动添加执行确认。
            self.fields
                .iter()
                .enumerate()
                .filter(|(i, _)| self.mode != 2 || !matches!(i, 1 | 2))
                .try_for_each(|(_, v)| {
                    v.parse::<u64>()
                        .map(|_| ())
                        .map_err(|_| tr("请输入非负整数"))
                })?;
            cmd += &format!(" --concurrency {c} --warmup {w} --timeout-ms {t} --interval 1s");
            if self.mode == 2 {
                cmd += &format!(" --stages {}", q(&self.stage_text()))
            } else {
                cmd += &format!(
                    " --duration {d} --rps {}",
                    if self.mode == 0 { r } else { "0" }
                )
            }
            if !self.threshold.is_empty() {
                cmd += &format!(" --threshold {}", q(&self.threshold))
            }
        }
        if self.cookies {
            cmd += " --cookies"
        }
        if let Some(path) = &self.data {
            cmd += &format!(" --data {}", q(&path.to_string_lossy()))
        }
        if !ctx.environment.is_empty() {
            cmd += &format!(" --env {}", q(&ctx.environment))
        }
        cmd += &format!(" --allow-origin {}", q(origin));
        if self.single.is_none() {
            let plan = q(&batch.to_string());
            cmd = if cfg!(windows) {
                format!("{plan} | {cmd}")
            } else {
                format!("printf '%s' {plan} | {cmd}")
            };
        }
        Ok(cmd)
    }

    pub fn render(
        &mut self,
        ui: &mut Ui<'_>,
        ws: &Workspace,
        ctx: &Context,
        vault: &variables::Vault,
        local_mock: bool,
    ) {
        let t = ui.theme();
        ui.row()
            .w_fill()
            .h(54)
            .px(18)
            .items_center()
            .gap(12)
            .children(|ui| {
                ui.heading(self.title());
                ui.text(&self.name).muted().truncate().w_fill();
                ui.icon(I::Folder).size(14).text_color(dim(t));
                ui.text(&ws.manifest.name).muted().truncate();
            });
        if self.run.is_none()
            && self.report.is_null()
            && !self.preview.is_null()
            && (local_mock
                || vault.loading
                || vault.unavailable
                || self.preview["environment"] != ctx.environment)
        {
            self.reset();
        }
        if self.preview.is_null() {
            if self.single.is_none() {
                ui.row().w_fill().px(16).h(38).gap(8).children(|ui| {
                    let previous = self.tab;
                    editor::tabs(ui, &mut self.tab, &[tr("功能测试"), tr("性能测试")], 2);
                    if self.tab != previous {
                        self.message.clear()
                    }
                });
            }
            line(ui);
            let width = ui.available_width();
            let wide = width > 690. || self.single.is_some();
            let body = |ui: &mut Ui<'_>| {
                if self.single.is_none() {
                    if wide {
                        ui.column()
                            .w_fill()
                            .h_fill()
                            .p(15)
                            .gap(8)
                            .children(|ui| self.steps(ui));
                    } else {
                        ui.column()
                            .w_fill()
                            .h(172)
                            .p(8)
                            .children(|ui| self.steps(ui));
                    }
                }
                let right = if wide && self.single.is_none() {
                    (width * 0.46).clamp(330., 520.)
                } else {
                    width.min(550.)
                };
                if self.single.is_some() {
                    ui.spacer();
                }
                ui.column().w(right).h_fill().children(|ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.column()
                            .w_fill()
                            .p(16)
                            .gap(9)
                            .children(|ui| self.options(ui))
                    });
                });
                if self.single.is_some() {
                    ui.spacer();
                }
            };
            if wide {
                ui.row().fill().children(body);
            } else {
                ui.column().fill().children(body);
            }
            line(ui);
            if local_mock {
                ui.text(translated!(
                    "测试使用项目环境，请先退出本地 Mock",
                    "Switch from local Mock to a project environment"
                ))
                .muted();
            }
            let mut copy = false;
            let blocked = vault.loading || vault.unavailable || local_mock;
            let prepare = ui
                .row()
                .h(54)
                .w_fill()
                .items_center()
                .px(14)
                .gap(10)
                .children(|ui| {
                    ui.text(if ctx.environment.is_empty() {
                        tr("无环境")
                    } else {
                        &ctx.environment
                    })
                    .muted()
                    .truncate()
                    .w_fill();
                    copy = ui
                        .button(tr("复制 CLI 命令"))
                        .ghost()
                        .disabled(blocked)
                        .clicked();
                    ui.button(tr(if self.tab == 1 {
                        "预览压测"
                    } else {
                        "预览测试"
                    }))
                    .primary()
                    .disabled(blocked)
                    .clicked()
                });
            if prepare || copy {
                self.message = match self.prepare(ws, ctx, copy) {
                    Ok(cmd) if copy => {
                        ui.copy_text(&cmd);
                        translated!("已复制预览命令", "Preview command copied")
                    }
                    Ok(_) => String::new(),
                    Err(e) => e,
                };
            }
        } else {
            ui.scroll().fill().children(|ui| {
                ui.column()
                    .w_fill()
                    .p(18)
                    .gap(12)
                    .children(|ui| self.review(ui))
            });
        }
        if !self.message.is_empty() {
            ui.text(notice(&self.message))
                .w_fill()
                .text_color(t.warning);
        }
    }
    fn steps(&mut self, ui: &mut Ui<'_>) {
        let count = self.steps.iter().filter(|s| s.selected).count();
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text(tr("测试步骤")).font_semibold();
            ui.text(translated!("已选 {count} 项", "{count} selected"))
                .muted()
                .w_fill();
            if ui
                .button(translated!("仅选用例", "Cases only"))
                .small()
                .ghost()
                .clicked()
            {
                for step in &mut self.steps {
                    step.selected = step.case
                }
            }
            if ui.button(tr("清除")).small().ghost().clicked() {
                for step in &mut self.steps {
                    step.selected = false
                }
            }
        });
        let len = self.steps.len();
        let mut swap = None;
        ui.list(len)
            .fill()
            .row_height(57)
            .scroll_smooth()
            .show(|ui, i| {
                let s = &mut self.steps[i];
                ui.column().fill().children(|ui| {
                    ui.row()
                        .w_fill()
                        .h(55)
                        .gap(7)
                        .items_center()
                        .children(|ui| {
                            ui.checkbox(&mut s.selected, "").aria_label(&s.name);
                            ui.text(format!("{:02}", i + 1)).muted().text_sm();
                            ui.column().w_fill().gap(4).children(|ui| {
                                ui.row().w_fill().gap(7).items_center().children(|ui| {
                                    shell::method_label(ui, &s.method);
                                    if s.case {
                                        ui.text(tr("用例")).muted().text_sm();
                                    }
                                    ui.text(&s.name).w_fill().truncate();
                                });
                                ui.text(&s.path)
                                    .mono()
                                    .muted()
                                    .text_sm()
                                    .w_fill()
                                    .truncate();
                            });
                            if i > 0 && tool(ui, I::ArrowUp, tr("上移")) {
                                swap = Some((i, i - 1))
                            }
                            if i + 1 < len && tool(ui, I::ArrowDown, tr("下移")) {
                                swap = Some((i, i + 1))
                            }
                        });
                    line(ui);
                });
            });
        if let Some((a, b)) = swap {
            self.steps.swap(a, b)
        }
    }
    fn options(&mut self, ui: &mut Ui<'_>) {
        if self.tab == 1 {
            ui.text(tr("负载配置")).font_semibold();
            ui.row().w_fill().h(30).gap(4).children(|ui| {
                editor::tabs(
                    ui,
                    &mut self.mode,
                    &[tr("固定 RPS"), tr("固定并发"), tr("阶梯加压")],
                    3,
                )
            });
            if self.mode == 2 {
                let points = self
                    .stages
                    .iter()
                    .flat_map(|[r, d]| {
                        std::iter::repeat_n(
                            r.parse::<u32>().unwrap_or(0).min(100) as f32,
                            d.parse::<usize>().unwrap_or(0).min(60),
                        )
                    })
                    .take(60)
                    .collect::<Vec<_>>();
                graph(ui, &points, false);
                let mut remove = None;
                let len = self.stages.len();
                for (i, stage) in self.stages.iter_mut().enumerate() {
                    let [r, d] = stage;
                    ui.key(i, |ui| {
                        ui.row()
                            .w_fill()
                            .h(32)
                            .gap(8)
                            .items_center()
                            .children(|ui| {
                                ui.text(format!("{:02}", i + 1)).muted();
                                ui.text_input(r).w_fill().aria_label("RPS");
                                ui.text("RPS").muted().text_sm();
                                ui.text_input(d).w_fill().aria_label(tr("时长（秒）"));
                                ui.text("s").muted();
                                if len > 1 && tool(ui, I::Close, tr("移除")) {
                                    remove = Some(i)
                                }
                            })
                    });
                }
                if let Some(i) = remove {
                    self.stages.remove(i);
                }
                if len < 60
                    && ui
                        .button(tr("添加阶段"))
                        .small()
                        .ghost()
                        .icon(I::Plus)
                        .clicked()
                {
                    self.stages.push(["10".into(), "5".into()])
                }
            }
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
                if (i != 1 || self.mode == 0) && (i != 2 || self.mode != 2) {
                    input(ui, tr(name), &mut self.fields[i], hint, false);
                }
            }
            line(ui);
            input(
                ui,
                tr("通过条件"),
                &mut self.threshold,
                "p95<500,errorRate<1%",
                false,
            );
        } else {
            ui.text(tr("运行配置")).font_semibold();
            ui.row().w_fill().h(30).gap(6).children(|ui| {
                editor::tabs(ui, &mut self.parallel, &[tr("串行执行"), tr("并行执行")], 2)
            });
            if self.parallel == 1 {
                self.cookies = false;
                ui.text(translated!(
                    "最多 4 个独立请求，变量隔离",
                    "Up to 4 independent requests, isolated variables"
                ))
                .text_sm()
                .muted();
            }
            if self.data.is_none() {
                input(ui, tr("循环次数"), &mut self.iterations, "1–2000", false);
            }
            ui.checkbox(
                &mut self.stop,
                &translated!("步骤失败时停止", "Stop on failure"),
            );
            ui.checkbox(
                &mut self.scripts,
                &translated!("允许运行脚本", "Allow scripts"),
            );
        }
        if self.single.is_none() {
            line(ui);
            if self.tab == 1 || self.parallel == 0 {
                ui.checkbox(
                    &mut self.cookies,
                    &translated!(
                        "同一轮内共享同源 Cookie",
                        "Same-origin cookies per iteration"
                    ),
                );
            }
            if let Some([path]) = ui.file_dialog_result("test-data") {
                self.data = Some(path.clone())
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                if ui
                    .button(translated!("选择 CSV / JSON", "Choose CSV / JSON"))
                    .clicked()
                {
                    ui.show_file_dialog("test-data", FileDialog::open_file())
                }
                if let Some(path) = &self.data {
                    ui.text(
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .as_ref(),
                    )
                    .truncate()
                    .w_fill()
                    .muted();
                    if tool(ui, I::Close, tr("清除")) {
                        self.data = None
                    }
                }
            });
        }
    }
    fn reset(&mut self) {
        self.preview = Value::Null;
        self.report = Value::Null;
        self.run = None;
        self.load = None;
        self.session = None;
        self.updated = None;
        self.confirm = false;
        self.post = false;
        self.message.clear();
    }
    fn review(&mut self, ui: &mut Ui<'_>) {
        let p = &self.preview;
        let origin = p["origin"].as_str().unwrap_or_default();
        ui.text(origin).font_medium().w_fill().selectable();
        let load = self.tab == 1;
        if load {
            let c = &p["config"];
            let rate = if self.mode == 2 {
                self.stage_text()
            } else if self.mode == 1 {
                tr("固定并发").into()
            } else {
                format!("{} RPS", c["rps"])
            };
            ui.text(translated!(
                "并发 {} · {} · {} 秒 · 预热 {} 秒 · 超时 {} ms · 最多 {} 次",
                "Concurrency {} · {} · {} s · Warmup {} s · Timeout {} ms · Up to {} requests",
                c["concurrency"],
                rate,
                c["duration"],
                c["warmup"],
                c["timeoutMs"],
                p["maxRequests"]
            ))
            .w_fill()
            .muted();
            if !self.threshold.is_empty() {
                ui.text(format!("{}   {}", tr("通过条件"), self.threshold));
            }
        } else {
            ui.text(translated!(
                "计划 {} 次 · 并行度 {} · 每步发送前复核目标",
                "{} requests · Parallelism {} · Recheck target before each send",
                p["count"],
                p["parallel"]
            ))
            .muted()
            .w_fill();
        }
        if self.run.is_none() && self.report.is_null() {
            for step in p["steps"].as_array().into_iter().flatten() {
                ui.row().w_fill().gap(9).items_center().children(|ui| {
                    shell::method_label(ui, step["method"].as_str().unwrap_or(""));
                    let id = step["id"].as_str().unwrap_or_default();
                    ui.text(
                        self.steps
                            .iter()
                            .find(|s| s.id == id)
                            .map_or(id, |s| s.name.as_str()),
                    )
                    .w_fill()
                    .truncate();
                    ui.text(translated!(
                        "{} 条断言",
                        "{} assertions",
                        step["assertions"]
                    ))
                    .muted();
                });
            }
            if p["truncated"] == true {
                ui.text(translated!(
                    "此处仅列出前 100 步，请在步骤列表核对全部选择",
                    "Preview shows the first 100 steps. Verify all selected steps before starting."
                ))
                .muted();
            }
            ui.checkbox(&mut self.confirm, tr("已核对目标，仅用于已授权的测试环境"));
            let need_post = p["requiresPost"] == true;
            if need_post {
                ui.checkbox(
                    &mut self.post,
                    tr("允许重复发送 POST，确认不会产生业务副作用"),
                );
            }
            let (back, start) = ui.row().w_fill().gap(10).children(|ui| {
                (
                    ui.button(tr("修改参数")).clicked(),
                    ui.button(tr(if load { "开始压测" } else { "开始测试" }))
                        .primary()
                        .disabled(!self.confirm || need_post && !self.post)
                        .clicked(),
                )
            });
            if back {
                self.reset();
                return;
            }
            if start {
                let result = if let Some(plan) = self.load.take() {
                    plan.start(origin, self.post).map(|r| self.run = Some(r))
                } else if let Some(session) = &mut self.session {
                    session
                        .call("run_start", &json!({"planId":p["planId"]}))
                        .map(|v| self.report = v)
                        .map_err(|e| e.1.to_owned())
                } else {
                    return;
                };
                if let Err(e) = result {
                    self.reset();
                    self.message = e;
                }
            }
            return;
        }
        let refresh = self
            .updated
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
        if let Some(run) = &self.run {
            if (refresh || run.finished())
                && !matches!(
                    self.report["state"].as_str(),
                    Some("completed" | "failed" | "cancelled")
                )
            {
                self.report = run.snapshot();
                self.updated = Some(Instant::now());
            }
        } else if refresh
            && self.report["state"] == "running"
            && let Some(session) = &mut self.session
        {
            self.updated = Some(Instant::now());
            match session.call("run_get", &json!({"runId":self.report["runId"]})) {
                Ok(v) => self.report = v,
                Err(e) => {
                    self.message = e.1.into();
                    self.report["state"] = json!("failed")
                }
            }
        }
        let state = match self.report["state"].as_str() {
            Some("completed") => "已完成",
            Some("failed") => "失败",
            Some("cancelled") => "已停止",
            Some("warmup") => "预热中",
            _ => "运行中",
        };
        let running = matches!(state, "运行中" | "预热中");
        let back = ui.row().w_fill().items_center().gap(12).children(|ui| {
            ui.text(tr(state)).w_fill().font_semibold();
            if running {
                ui.spinner().size(16);
                ui.request_repaint_after(Duration::from_millis(250));
                if ui
                    .button(tr(if load { "停止压测" } else { "停止测试" }))
                    .danger()
                    .clicked()
                {
                    if let Some(run) = &mut self.run {
                        run.stop()
                    } else if let Some(session) = &mut self.session {
                        let _ = session.call("run_cancel", &json!({"runId":self.report["runId"]}));
                    }
                }
                false
            } else {
                ui.button(tr("修改参数")).clicked()
            }
        });
        if back {
            self.reset();
            return;
        }
        if load {
            report::report_view(ui, &self.report)
        } else if self.report["total"].is_number() {
            let r = &self.report;
            ui.text(translated!(
                "已完成 {} / {} · 失败 {} · 跳过 {}",
                "Completed {} / {} · Failed {} · Skipped {}",
                r["finished"],
                r["total"],
                r["failed"].as_u64().unwrap_or(0),
                r["skipped"].as_u64().unwrap_or(0)
            ));
            let first = r["items"][0]["index"].as_u64().unwrap_or(0);
            let mut page = None;
            if first > 0 || r["nextOffset"].is_number() {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    if ui
                        .button(translated!("上一页", "Previous"))
                        .small()
                        .disabled(first == 0)
                        .clicked()
                    {
                        page = Some(first.saturating_sub(20));
                    }
                    ui.text(format!(
                        "{} / {}",
                        first / 20 + 1,
                        r["finished"].as_u64().unwrap_or(0).div_ceil(20)
                    ))
                    .muted();
                    if ui
                        .button(translated!("下一页", "Next"))
                        .small()
                        .disabled(!r["nextOffset"].is_number())
                        .clicked()
                    {
                        page = r["nextOffset"].as_u64();
                    }
                });
            }
            for row in r["items"].as_array().into_iter().flatten() {
                let failed = row["state"] != "completed"
                    || row["assertions"]["failed"].as_u64().unwrap_or(0) > 0;
                let id = row["id"].as_str().unwrap_or("");
                let name = self
                    .steps
                    .iter()
                    .find(|s| s.id == id)
                    .map_or(id, |s| &s.name);
                ui.row().w_fill().gap(12).items_center().children(|ui| {
                    ui.text(format!("{:02}", row["index"].as_u64().unwrap_or(0) + 1))
                        .muted();
                    ui.text(name).w_fill().truncate();
                    if let Some(status) = row["httpStatus"].as_u64() {
                        ui.text(format!("HTTP {status}   {} ms", row["elapsedMs"]))
                            .mono();
                    } else if let Some(code) = row["code"].as_str() {
                        ui.text(code).muted();
                    }
                    if failed {
                        let warning = ui.theme().warning;
                        ui.text(tr("失败")).text_color(warning);
                    } else {
                        ui.text(tr("已完成"));
                    }
                });
            }
            if let Some(offset) = page
                && let Some(session) = &mut self.session
            {
                match session.call(
                    "run_get",
                    &json!({"runId":r["runId"],"offset":offset,"limit":20}),
                ) {
                    Ok(v) => self.report = v,
                    Err(e) => self.message = e.1.into(),
                }
            }
        }
    }
}

fn graph(ui: &mut Ui<'_>, points: &[f32], latency: bool) {
    let t = ui.theme();
    let peak = points.iter().copied().fold(1f32, f32::max);
    let ink = if latency {
        cpui::Color::hex(0x5682d8)
    } else {
        blue(t)
    };
    ui.canvas(cpui::Sizing::FILL, 80)
        .pointer_events_none()
        .paint(|p| {
            let (w, h) = p.size();
            for i in 0..4 {
                let y = (h - 2.) * i as f32 / 3.;
                p.line((0., y), (w, y), 1., t.border);
            }
            let dx = w / points.len().max(1) as f32;
            let mut prev = None;
            for (i, v) in points.iter().enumerate() {
                let x = i as f32 * dx;
                let y = h - 2. - v / peak * (h - 9.);
                if let Some(last) = prev {
                    p.line((x, last), (x, y), 1.7, ink)
                }
                p.line((x, y), (x + dx, y), 1.7, ink);
                prev = Some(y);
            }
        });
}
