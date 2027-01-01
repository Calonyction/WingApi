//! 独立调试页复用桌面 HTTP 任务，不写入项目、请求历史或恢复文件。
mod schema;
use super::*;
use schema::Schema;

pub(super) struct Panel {
    env: String,
    page: Page,
    query: String,
    operation: String,
    variables: String,
    headers: String,
    input: usize,
    output: usize,
    introspecting: bool,
    schema: Schema,
    imported: bool,
    status: String,
}

impl super::Panel {
    pub(super) fn graphql(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) -> Option<trace::Jump> {
        let ws = &desk.ws;
        let ctx = &desk.ctx;
        let vault = &desk.vault;
        let completion = &mut desk.completion;
        let mut panel = self
            .graphql
            .take()
            .filter(|p| p.env == ctx.environment)
            .unwrap_or_else(|| Box::new(Panel::new(&ctx.environment)));
        let mut hover =
            trace::Hover::new(ws, ctx, vault, completion, desk.preferences.trace, &panel.page.item);
        if let Some(introspection) = panel.render(ui, &mut hover) {
            let result = (|| {
                if vault.loading {
                    return Err(tr("请等待本地变量加载").into());
                }
                if vault.unavailable {
                    return Err(tr("本地变量不可用，请检查本地文件和钥匙串后重新打开项目").into());
                }
                ws.current("")?;
                let mut plan = panel.plan(&ws.manifest, ctx, introspection)?;
                desk.sessions.attach(&ctx.environment, &mut plan, desk.certs.as_deref())?;
                if let Some(log) = desk.extensions.recording() {
                    plan.capture(log);
                }
                panel.page.start(plan, ui.waker(), None)
            })();
            if let Err(e) = result {
                panel.page.error = e;
            }
        }
        self.graphql = Some(panel);
        hover.show(ui, true)
    }
}

fn object(text: &str, label: &str) -> Result<Value> {
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    let value: Value = serde_json::from_str(text).map_err(|e| format!("{label} · {e}"))?;
    if !value.is_object() {
        return Err(translated!(
            "{label} 必须是 JSON 对象",
            "{label} must be a JSON object"
        ));
    }
    Ok(value)
}

#[cfg(test)]
fn response(out: &Response) -> Result<Arc<Value>> {
    checked_response(out, serde_json::from_str(&out.body).ok().map(Arc::new))
}
fn checked_response(out: &Response, parsed: Option<Arc<Value>>) -> Result<Arc<Value>> {
    if out.truncated {
        return Err(tr("响应已截断，无法判断 GraphQL 结果").into());
    }
    let value = parsed.ok_or(tr("响应不是 JSON"))?;
    if let Some(errors) = value.get("errors") {
        let errors = errors.as_array().ok_or(tr("GraphQL 响应格式错误"))?;
        if !errors.is_empty() {
            return Err(translated!(
                "GraphQL 错误 × {}",
                "GraphQL errors × {}",
                errors.len()
            ));
        }
    }
    if !(200..300).contains(&out.status) {
        return Err(tr("HTTP 请求失败").into());
    }
    if !value
        .get("data")
        .is_some_and(|v| v.is_object() || v.is_null())
    {
        return Err(tr("GraphQL 响应格式错误").into());
    }
    Ok(value)
}

impl Panel {
    fn new(env: &str) -> Self {
        Self {
            env: env.into(),
            page: Page::new(Item::new("GraphQL", "POST", "")),
            query: "query {\n  __typename\n}".into(),
            operation: String::new(),
            variables: String::new(),
            headers: String::new(),
            input: 0,
            output: 0,
            introspecting: false,
            schema: Schema::default(),
            imported: false,
            status: String::new(),
        }
    }

    fn plan(&self, manifest: &Manifest, ctx: &Context, introspection: bool) -> Result<Plan> {
        let body = if introspection {
            json!({"query": schema::INTROSPECTION})
        } else {
            if self.query.trim().is_empty() {
                return Err(tr("请填写 GraphQL 文档").into());
            }
            let variables = object(&self.variables, "Variables")?;
            let mut body = json!({"query": self.query, "variables": variables});
            let name = self.operation.trim();
            if !name.is_empty() {
                if !schema::valid_name(name) {
                    return Err(tr("操作名无效").into());
                }
                body["operationName"] = json!(name);
            }
            body
        };
        let mut item = self.page.item.clone();
        item.request.mode = "json".into();
        let headers = object(&self.headers, tr("请求头"))?;
        for (key, value) in headers.as_object().unwrap() {
            let value = value.as_str().ok_or(tr("请求头的值必须是字符串"))?;
            item.request.headers.push(Field::new(key, value));
        }
        if !item
            .request
            .headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("accept"))
        {
            item.request.headers.push(Field::new(
                "Accept",
                "application/graphql-response+json, application/json",
            ));
        }
        // 只继承项目和环境变量，独立调试不运行项目脚本，也不继承集合认证。
        let mut scope = Manifest::new("GraphQL");
        scope.variables.clone_from(&manifest.variables);
        if let Some(vars) = manifest.environments.get(&ctx.environment) {
            scope
                .environments
                .insert(ctx.environment.clone(), vars.clone());
        }
        let mut plan = prepare(&scope, &item, ctx)?;
        // 查询和变量保留原始字面量，避免把 GraphQL 字符串中的双花括号当作模板。
        plan.http.body = body.to_string();
        Ok(plan)
    }

    pub fn stop(&mut self) {
        if self.page.job.is_some() {
            self.page.stop();
            self.page.job = None;
            self.page.res = None;
            self.page.error = tr("已取消").into();
        }
    }

    fn poll(&mut self) {
        if self.page.poll().is_none() || !self.page.error.is_empty() {
            return;
        }
        let Some(out) = &self.page.res else { return };
        match checked_response(out, self.page.tree.clone()) {
            Err(e) => self.page.error = e,
            Ok(value) if self.introspecting => self.load_schema(&value, false),
            Ok(_) => self.status = tr("GraphQL 成功").into(),
        }
    }

    fn load_schema(&mut self, value: &Value, imported: bool) {
        match Schema::parse(value) {
            Ok(schema) => {
                self.schema = schema;
                self.imported = imported;
                self.status = tr("Schema 已加载").into();
                self.output = 1;
            }
            Err(e) => self.page.error = e,
        }
    }

    fn render(&mut self, ui: &mut Ui<'_>, hover: &mut trace::Hover) -> Option<bool> {
        self.poll();
        let busy = self.page.job.is_some();
        let mut action = None;
        ui.row()
            .w_fill()
            .h(36)
            .gap(8)
            .items_center()
            .children(|ui| {
                ui.text("POST").font_medium();
                let url = hover.input(
                    ui,
                    &mut self.page.item.request.path,
                    trace::Input::Endpoint(busy),
                    tr("GraphQL 地址"),
                    "https://api.example.com/graphql",
                );
                if url.changed() {
                    if !self.imported {
                        self.schema = Schema::default();
                    }
                    self.page.res = None;
                    self.page.error.clear();
                    self.status.clear();
                }
                if ui
                    .button(tr("内省 Schema"))
                    .disabled(busy)
                    .tooltip(tr("使用当前地址、请求头和认证发送内省查询"))
                    .clicked()
                {
                    action = Some(true);
                }
                if busy {
                    ui.spinner().size(18);
                    if ui.button(tr("取消")).danger().clicked() {
                        self.stop()
                    }
                } else if ui.button(tr("发送请求")).primary().clicked() {
                    action = Some(false);
                }
            });
        if let Some(introspection) = action {
            self.introspecting = introspection;
            self.output = 0;
            self.status.clear();
            self.page.error.clear();
            self.page.res = None;
        }
        ui.row().fill().gap(14).children(|ui| {
            let input = ui.column().fill().gap(8).children(|ui| {
                ui.row()
                    .w_fill()
                    .h(32)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        ui.text("Query / Mutation").font_medium();
                        ui.text_input(&mut self.operation)
                            .small()
                            .w_fill()
                            .aria_label("operationName")
                            .placeholder(tr("操作名（可选）"));
                    });
                let input = preferences::with_editor(ui, |ui| {
                    ui.textarea(&mut self.query)
                        .w_fill()
                        .h_fill()
                        .mono()
                        .aria_label(tr("GraphQL 文档"))
                        .response()
                });
                ui.row().w_fill().h(28).gap(4).children(|ui| {
                    editor::tabs(ui, &mut self.input, &["Variables", tr("请求头")], 2);
                    ui.text(tr("JSON 对象")).text_sm().muted();
                });
                let height = (ui.window_size().1 * 0.20).clamp(90., 220.);
                ui.key(("graphql-input", self.input), |ui| {
                    let (text, label, hint) = if self.input == 0 {
                        (&mut self.variables, "Variables JSON", r#"{"id": "123"}"#)
                    } else {
                        (
                            &mut self.headers,
                            tr("请求头 JSON"),
                            r#"{"Authorization": "Bearer {{token}}"}"#,
                        )
                    };
                    if self.input == 0 {
                        preferences::with_editor(ui, |ui| {
                            ui.textarea(text)
                                .w_fill()
                                .h(height)
                                .mono()
                                .aria_label(label)
                                .placeholder(hint);
                        });
                    } else {
                        hover.input(
                            ui,
                            text,
                            trace::Input::Body(cpui::Sizing::Fixed(height)),
                            label,
                            hint,
                        );
                    }
                });
                input
            });
            let border = ui.theme().border;
            ui.column().w(1).h_fill().bg(border).children(|_| {});
            ui.column().fill().gap(8).children(|ui| {
                ui.row()
                    .w_fill()
                    .h(32)
                    .items_center()
                    .gap(4)
                    .children(|ui| {
                        editor::tabs(ui, &mut self.output, &[tr("响应"), "Schema"], 2);
                        ui.spacer();
                        if self.output == 1 {
                            if ui.button(tr("导入 JSON")).small().disabled(busy).clicked() {
                                ui.show_file_dialog(
                                    "graphql-schema",
                                    FileDialog::open_file().filter("JSON", &["json"]),
                                );
                            }
                        } else if let Some(out) = &self.page.res
                            && ui.button(tr("复制")).small().ghost().clicked()
                        {
                            ui.copy_text(out.body.clone());
                        }
                    });
                if let Some([path]) = ui.file_dialog_result("graphql-schema") {
                    self.page.error.clear();
                    self.status.clear();
                    self.page.res = None;
                    match read_text(path)
                        .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
                    {
                        Ok(value) => self.load_schema(&value, true),
                        Err(e) => self.page.error = e,
                    }
                }
                ui.row()
                    .w_fill()
                    .h(24)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        if let Some(out) = &self.page.res {
                            ui.text(format!("HTTP {} · {} ms", out.status, out.elapsed_ms))
                                .text_sm();
                        }
                        if !self.page.error.is_empty() {
                            let error = notice(&self.page.error);
                            let color = ui.theme().danger;
                            ui.text(&error)
                                .text_color(color)
                                .text_sm()
                                .w_fill()
                                .truncate()
                                .tooltip(&error);
                        } else if busy {
                            ui.text(tr("正在发送…")).text_sm().muted();
                        } else {
                            ui.text(&self.status).text_sm().muted();
                        }
                    });
                if self.output == 1 {
                    self.schema.render(ui, &input, &self.query);
                } else if !self.page.pretty.is_empty() && self.page.res.is_some() {
                    editor::json_editor(ui, &mut self.page.pretty, None);
                } else if let Some(out) = &mut self.page.res {
                    preferences::with_editor(ui, |ui| {
                        ui.textarea(&mut out.body)
                            .read_only()
                            .w_fill()
                            .h_fill()
                            .mono()
                            .aria_label(tr("响应正文"));
                    });
                } else if !busy && self.page.error.is_empty() {
                    ui.column().fill().center().children(|ui| {
                        ui.text(tr("发送请求后查看响应")).muted();
                    });
                }
            });
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutation_preserves_literals_and_validates_input() {
        let mut panel = Panel::new("dev");
        let mut manifest = Manifest::new("test");
        manifest.environments.insert(
            "dev".into(),
            Vars::from([("host".into(), "localhost".into())]),
        );
        let ctx = Context {
            environment: "dev".into(),
            ..Default::default()
        };
        panel.page.item.request.path = "https://{{host}}/graphql".into();
        panel.operation = " Update ".into();
        panel.query = "mutation Update($msg: String!) { save(message: $msg) }".into();
        panel.variables = r#"{"msg":"{{literal}}"}"#.into();
        let plan = panel.plan(&manifest, &ctx, false).unwrap();
        assert_eq!(plan.http.path, "https://localhost/graphql");
        assert_eq!(
            serde_json::from_str::<Value>(&plan.http.body).unwrap(),
            json!({"query":panel.query,"variables":{"msg":"{{literal}}"},"operationName":"Update"})
        );
        panel.operation = "1bad".into();
        assert!(panel.plan(&manifest, &ctx, false).is_err());
        panel.operation.clear();
        for invalid in ["[]", "{", "null"] {
            panel.variables = invalid.into();
            assert!(panel.plan(&manifest, &ctx, false).is_err());
        }
        panel.query.clear();
        assert!(panel.plan(&manifest, &ctx, true).is_ok());
        panel.headers = r#"{"X-Test":false}"#.into();
        assert!(panel.plan(&manifest, &ctx, true).is_err());
    }

    #[test]
    fn http_and_graphql_status_are_independent() {
        let mut out = Response {
            status: 200,
            body: r#"{"data":{"id":1}}"#.into(),
            ..Default::default()
        };
        assert!(response(&out).is_ok());
        out.status = 403;
        assert!(response(&out).is_err());
        out.status = 200;
        out.body = r#"{"data":{"id":1},"errors":[{"message":"denied"}]}"#.into();
        assert_eq!(response(&out).unwrap_err(), "GraphQL 错误 × 1");
        for invalid in ["{}", "null", "not JSON", r#"{"data":{},"errors":true}"#] {
            out.body = invalid.into();
            assert!(response(&out).is_err());
        }
        out.body = r#"{"data":{}}"#.into();
        out.truncated = true;
        assert!(response(&out).is_err());
    }
}
