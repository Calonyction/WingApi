//! 独立 SSE 会话沿用 HTTP 执行、取消和响应预览，不写入项目与历史。
use super::*;

pub(super) struct Panel {
    page: Page,
    headers: String,
    params: String,
    input: usize,
    post: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            page: Page::new(Item::new("SSE", "GET", "")),
            headers: String::new(),
            params: String::new(),
            input: 0,
            post: false,
        }
    }
}

impl Panel {
    fn plan(&self, manifest: &Manifest, ctx: &Context) -> Result<Plan> {
        let mut item = self.page.item.clone();
        let h = &mut item.request;
        for (text, fields, label) in [
            (&self.headers, &mut h.headers, tr("请求头")),
            (&self.params, &mut h.query, tr("参数")),
        ] {
            for (key, value) in object(text, label)?.as_object().unwrap() {
                fields.push(Field::new(
                    key,
                    value.as_str().ok_or_else(|| {
                        translated!("{label} 的值必须是字符串", "{label} values must be strings")
                    })?,
                ));
            }
        }
        if !h
            .headers
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case("accept"))
        {
            h.headers.push(Field::new("Accept", "text/event-stream"));
        }
        if self.post {
            h.method = "POST".into();
            h.mode = "json".into();
        } else {
            h.body.clear();
        }
        http_plan(manifest, ctx, &item)
    }

    fn start(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) -> Result<()> {
        if desk.vault.loading {
            return Err(tr("请等待本地变量加载").into());
        }
        if desk.vault.unavailable {
            return Err(tr("本地变量不可用，请检查本地文件和钥匙串后重新打开项目").into());
        }
        desk.ws.current("")?;
        let mut plan = self.plan(&desk.ws.manifest, &desk.ctx)?;
        desk.sessions
            .attach(&desk.ctx.environment, &mut plan, desk.certs.as_deref())?;
        if let Some(log) = desk.extensions.recording() {
            plan.capture(log);
        }
        self.page.start(plan, ui.waker(), None)
    }

    pub fn stop(&mut self) {
        self.page.stop();
        self.page.job = None;
    }

    pub fn render(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) {
        self.page.poll();
        let busy = self.page.job.is_some();
        ui.row()
            .w_fill()
            .h(36)
            .gap(8)
            .items_center()
            .children(|ui| {
                if busy {
                    ui.text(if self.post { "POST" } else { "GET" });
                    ui.text(&self.page.item.request.path)
                        .w_fill()
                        .truncate_middle();
                    if ui.button(tr("断开")).danger().clicked() {
                        self.stop();
                        ui.request_repaint();
                    }
                } else {
                    ui.select(&mut self.post, &[(false, "GET"), (true, "POST")])
                        .w(96)
                        .aria_label(tr("请求方法"));
                    ui.text_input(&mut self.page.item.request.path)
                        .w_fill()
                        .reject_multiline_paste()
                        .placeholder("https://api.example.org/events")
                        .aria_label(tr("SSE 地址"));
                    if ui.button(tr("连接")).primary().clicked() {
                        if let Err(err) = self.start(ui, desk) {
                            self.page.res = None;
                            self.page.error = err;
                        }
                        ui.request_repaint();
                    }
                }
            });
        if !busy {
            if !self.post {
                self.input = self.input.min(1);
            }
            ui.row()
                .w_fill()
                .h(28)
                .items_center()
                .gap(8)
                .children(|ui| {
                    let fields = [tr("请求头"), tr("参数"), tr("正文")];
                    let count = if self.post { 3 } else { 2 };
                    editor::tabs(ui, &mut self.input, &fields[..count], count);
                    ui.text("Accept: text/event-stream").muted().text_sm();
                });
            ui.key(("sse-input", self.input), |ui| {
                let (text, label, hint) = match self.input {
                    0 => (
                        &mut self.headers,
                        tr("请求头 JSON"),
                        r#"{"Authorization":"Bearer {{token}}"}"#,
                    ),
                    1 => (&mut self.params, tr("参数"), r#"{"limit":"5"}"#),
                    _ => (
                        &mut self.page.item.request.body,
                        tr("正文"),
                        r#"{"stream":true}"#,
                    ),
                };
                ui.textarea(text)
                    .w_fill()
                    .h(80)
                    .mono()
                    .break_anywhere()
                    .aria_label(label)
                    .placeholder(hint);
            });
        }
        line(ui);
        if !self.page.error.is_empty() {
            let danger = ui.theme().danger;
            ui.text(notice(&self.page.error))
                .text_color(danger)
                .selectable();
        } else if let Some(r) = &self.page.res {
            if r.stream.is_none() {
                ui.text(translated!(
                    "HTTP {} · 响应类型不是 text/event-stream",
                    "HTTP {} · Expected text/event-stream",
                    r.status
                ))
                .muted();
            }
            let width = ui.available_width();
            editor::body::show(ui, &mut self.page, false, width);
        } else if busy {
            ui.spinner().size(16);
        } else {
            ui.text(tr("实时事件流")).muted();
        }
    }
}

#[test]
fn sse_request_defaults_and_post() {
    let mut panel = Panel::default();
    panel.page.item.request.path = "http://localhost/events".into();
    panel.params = r#"{"channel":"books"}"#.into();
    panel.headers = r#"{"Authorization":"Bearer {{key}}"}"#.into();
    let mut manifest = Manifest::new("SSE");
    manifest.variables.insert("key".into(), "demo".into());
    let ctx = Context::default();
    let get = panel.plan(&manifest, &ctx).unwrap().http;
    assert_eq!(get.method, "GET");
    assert_eq!(get.timeout_ms, 0);
    assert!(get.headers.iter().any(|h| h.value == "text/event-stream"));
    assert!(get.headers.iter().any(|h| h.value == "Bearer demo"));
    panel.headers = r#"{"accept":"text/event-stream"}"#.into();
    panel.post = true;
    panel.page.item.request.body = r#"{"stream":true}"#.into();
    let post = panel.plan(&manifest, &ctx).unwrap().http;
    assert_eq!(post.method, "POST");
    assert_eq!(
        post.headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("accept"))
            .count(),
        1
    );
    assert_eq!(post.body, r#"{"stream":true}"#);
}
