//! 接口与公共作用域使用同一个步骤编辑器。
use super::editor::choose;
use super::*;
use wingapi_app::hooks::title;

fn new_step(kind: &str, after: bool) -> Step {
    let mut s = Step {
        kind: kind.into(),
        ..Step::default()
    };
    match kind {
        "set" => {
            s.name = "timestamp".into();
            s.value = "{{$timestampMs}}".into()
        }
        "sign" => {
            s.name = "signature".into();
            s.value = "{{$body}}".into();
            s.op = "HMAC-SHA256".into();
            s.format = "hex".into();
            s.key = "{{signKey}}".into()
        }
        "header" => {
            s.name = "X-Signature".into();
            s.value = "{{signature}}".into()
        }
        "extract" => {
            s.name = "token".into();
            s.scope = "env".into();
            s.target = "$.data.token".into()
        }
        "assert" => {
            s.target = "status".into();
            s.op = "eq".into();
            s.value = "200".into()
        }
        "script" => {
            s.value = if after {
                r#"pm.test("响应状态", () => {
  pm.response.to.have.status(200);
});"#
            } else {
                r#"pm.variables.set("timestamp", Date.now());"#
            }
            .into()
        }
        "unset" => s.scope = "env".into(),
        _ => {}
    }
    s
}
fn input(
    ui: &mut Ui<'_>,
    hover: &mut trace::Hover,
    label: &str,
    v: &mut String,
    placeholder: &str,
) -> bool {
    let mut changed = false;
    ui.row()
        .w_fill()
        .h(26)
        .items_center()
        .gap(6)
        .children(|ui| {
            ui.text(label).w(64).text_sm().muted();
            changed = hover
                .input(ui, v, trace::Input::Step, label, placeholder)
                .changed();
        });
    changed
}
fn action(ui: &mut Ui<'_>, s: &mut Step, after: bool, hover: &mut trace::Hover) -> bool {
    let mut dirty = false;
    let scope = [
        ("temp", tr("临时变量")),
        ("env", tr("环境变量")),
        ("collection", tr("集合变量")),
        ("global", tr("全局变量")),
    ];
    match s.kind.as_str() {
        "script" => {
            ui.row().w_fill().h(25).items_center().gap(5).children(|ui|{
                ui.text("JavaScript").text_sm().muted();
                if !after {
                    dirty |= choose(ui,&mut s.timing,&[("",tr("变量替换前")),("presend",tr("变量替换后"))]);
                }
                ui.spacer();
                let b=ui.button(tr("插入示例")).small().ghost().icon_end(I::ChevronDown).response();
                ui.dropdown_menu(&b).children(|ui|{
                    let samples=if after{
                        [(tr("提取 Token"),r#"pm.environment.set("token", pm.response.json().data.token);"#),
                         (tr("断言状态码"),r#"pm.test("请求成功", () => pm.response.to.have.status(200));"#),
                         (tr("断言业务码"),r#"pm.test("业务成功", () => pm.expect(pm.response.json().code).to.equal(0));"#)]
                    }else{
                        [(tr("HMAC 签名"),r#"const raw = pm.variables.replaceIn(pm.request.body.raw);
const sign = CryptoJS.HmacSHA256(raw, pm.environment.get("signKey")).toString();
pm.request.headers.upsert({key:"X-Signature", value:sign});"#),
                        (tr("时间戳"),r#"pm.variables.set("timestamp", Date.now());"#),(tr("动态请求头"),r#"pm.request.headers.upsert({key:"X-Request-Id", value:pm.variables.get("$guid")});"#)]
                    };
                    for (name,src) in samples{
                        if ui.menu_item(name).clicked(){if !s.value.is_empty(){s.value.push('\n')}s.value.push_str(src);dirty=true}
                    }
                });
            });
            dirty |= preferences::with_editor(ui, |ui| {
                ui.textarea(&mut s.value)
                    .mono()
                    .w_fill()
                    .h(172)
                    .aria_label(tr("脚本内容"))
                    .changed()
            });
            ui.text(tr("脚本随项目保存，请用变量引用密钥。"))
                .text_sm()
                .muted();
        }
        "header" | "query" => {
            dirty |= input(ui, hover, tr("参数名"), &mut s.name, tr("名称"));
            dirty |= input(ui, hover, tr("参数值"), &mut s.value, tr("支持 {{变量}}"));
        }
        "set" | "unset" | "extract" | "sign" => {
            if s.kind == "extract" {
                dirty |= source(ui, &mut s.target);
            }
            if s.kind == "sign" {
                ui.row()
                    .w_fill()
                    .h(26)
                    .gap(4)
                    .items_center()
                    .children(|ui| {
                        dirty |= choose(
                            ui,
                            &mut s.op,
                            &[
                                ("HMAC-SHA256", "HMAC-SHA256"),
                                ("HMAC-SHA512", "HMAC-SHA512"),
                                ("HMAC-SHA1", "HMAC-SHA1"),
                                ("SHA256", "SHA-256"),
                                ("SHA512", "SHA-512"),
                                ("SHA1", "SHA-1"),
                                ("MD5", "MD5"),
                            ],
                        );
                        dirty |= choose(
                            ui,
                            &mut s.format,
                            &[
                                ("hex", tr("小写 Hex")),
                                ("upper", tr("大写 Hex")),
                                ("base64", "Base64"),
                            ],
                        );
                    });
                hover.signing = true;
                dirty |= input(
                    ui,
                    hover,
                    tr("签名原文"),
                    &mut s.value,
                    tr("{{$body}} 或 {{变量}}"),
                );
                hover.signing = false;
                if s.op.starts_with("HMAC") {
                    dirty |= input(ui, hover, tr("密钥引用"), &mut s.key, "{{signKey}}")
                } else if !s.key.is_empty() {
                    s.key.clear();
                    dirty = true
                }
            }
            ui.row()
                .h(26)
                .gap(5)
                .w_fill()
                .items_center()
                .children(|ui| {
                    dirty |= choose(ui, &mut s.scope, &scope);
                    dirty |= ui
                        .text_input(&mut s.name)
                        .small()
                        .w_fill()
                        .aria_label(tr("变量名称"))
                        .placeholder(tr("变量名称"))
                        .changed();
                });
            if s.kind == "set" {
                dirty |= input(ui, hover, tr("变量值"), &mut s.value, tr("常量或 {{变量}}"));
                ui.row()
                    .w_fill()
                    .h(26)
                    .gap(4)
                    .items_center()
                    .children(|ui| {
                        for (label, v) in [
                            (tr("秒级时间"), "$timestamp"),
                            (tr("毫秒时间"), "$timestampMs"),
                            ("GUID", "$guid"),
                            (tr("随机数"), "$randomInt"),
                        ] {
                            if ui.button(label).small().ghost().clicked() {
                                s.value = format!("{{{{{v}}}}}");
                                dirty = true
                            }
                        }
                    });
            }
            if s.kind == "extract" {
                ui.text(tr("仅在请求和断言成功后保存到本机"))
                    .text_sm()
                    .muted();
            }
        }
        "assert" => {
            dirty |= source(ui, &mut s.target);
            ui.row()
                .h(26)
                .gap(5)
                .w_fill()
                .items_center()
                .children(|ui| {
                    dirty |= choose(
                        ui,
                        &mut s.op,
                        &[
                            ("eq", tr("等于")),
                            ("ne", tr("不等于")),
                            ("contains", tr("包含")),
                            ("notContains", tr("不包含")),
                            ("exists", tr("存在")),
                            ("missing", tr("不存在")),
                            ("match", tr("正则匹配")),
                            ("gt", tr("大于")),
                            ("gte", tr("大于等于")),
                            ("lt", tr("小于")),
                            ("lte", tr("小于等于")),
                        ],
                    );
                    if !matches!(s.op.as_str(), "exists" | "missing") {
                        dirty |= hover
                            .input(
                                ui,
                                &mut s.value,
                                trace::Input::Step,
                                tr("期望值"),
                                tr("期望值"),
                            )
                            .changed();
                    }
                });
        }
        _ => {
            ui.text(tr("当前不支持此步骤")).muted();
        }
    }
    dirty
}
fn source(ui: &mut Ui<'_>, target: &mut String) -> bool {
    let choices = [
        ("$.data.token", "JSONPath"),
        ("/data/token", "JSON Pointer"),
        ("status", tr("状态码")),
        ("header.X-Token", tr("响应头")),
        ("cookie.session", "Cookie"),
        ("elapsedMs", tr("耗时 ms")),
        ("body", tr("响应正文")),
        ("regex:(.+)", tr("正则提取")),
    ];
    let mut changed = false;
    ui.row()
        .h(26)
        .gap(5)
        .w_fill()
        .items_center()
        .children(|ui| {
            let mut v = choices
                .iter()
                .find(|(k, _)| {
                    *k == target.as_str()
                        || k.starts_with('/') && target.starts_with('/')
                        || k.split_once(['.', ':'])
                            .is_some_and(|(prefix, _)| target.starts_with(prefix))
                })
                .map_or("$.data.token", |(k, _)| *k)
                .to_string();
            if choose(ui, &mut v, &choices) {
                *target = v;
                changed = true
            }
            if !matches!(target.as_str(), "status" | "elapsedMs" | "body") {
                changed |= ui
                    .text_input(target)
                    .small()
                    .w_fill()
                    .aria_label(tr("响应目标"))
                    .placeholder("$.data.token")
                    .changed()
            }
        });
    changed
}
fn case_checks(ui: &mut Ui<'_>, p: &mut Page) {
    let mut changed = false;
    let valid = p.invalid_checks.is_empty();
    if !valid {
        let danger = ui.theme().danger;
        ui.text(tr("请检查断言值的类型"))
            .text_sm()
            .text_color(danger);
    }
    ui.row()
        .w_fill()
        .h(36)
        .gap(4)
        .items_center()
        .children(|ui| {
            if tool(ui, I::ArrowLeft, tr("返回后置操作")) {
                p.checks_open = false;
            }
            ui.text(tr("用例断言")).text_sm().muted();
            ui.spacer();
            if ui
                .button(if p.rule_json {
                    tr("表单")
                } else {
                    tr("高级 JSON")
                })
                .small()
                .ghost()
                .disabled(!valid)
                .clicked()
            {
                if !p.rule_json {
                    p.rule_json = true;
                } else {
                    match dialogs::decode(&p.rule_text) {
                        Ok(rules) => {
                            p.item.assert = rules;
                            p.rule_json = false;
                            p.error.clear();
                        }
                        Err(e) => p.error = e,
                    }
                }
            }
            if !p.rule_json && ui.button(tr("+ 状态 200")).small().ghost().clicked() {
                p.item.assert.push(json!({"target":"status","equals":200}));
                changed = true;
            }
        });
    if p.rule_json {
        p.dirty |= preferences::with_editor(ui, |ui| {
            ui.textarea(&mut p.rule_text)
                .mono()
                .w_fill()
                .h_fill()
                .aria_label(tr("断言"))
                .changed()
        });
        return;
    }
    let mut remove = None;
    ui.list(p.item.assert.len())
        .fill()
        .row_height(36)
        .show(|ui, i| {
            let rule = &mut p.item.assert[i];
            ui.row()
                .h(34)
                .w_fill()
                .gap(4)
                .items_center()
                .children(|ui| {
                    if let Some(Value::String(key)) = rule.get_mut("target") {
                        changed |= ui
                            .text_input(key)
                            .small()
                            .w_fill()
                            .aria_label(tr("响应目标"))
                            .changed();
                    }
                    let op = if rule.get("equals").is_some() {
                        "equals"
                    } else if rule["exists"].is_boolean() {
                        "exists"
                    } else {
                        "lte"
                    };
                    if op == "exists" {
                        let mut exists = rule[op].as_bool().unwrap_or_default();
                        if ui.checkbox(&mut exists, tr("存在")).changed() {
                            rule[op] = json!(exists);
                            changed = true;
                        }
                    } else if let Some(v) = rule.get_mut(op) {
                        ui.text(if op == "lte" { "≤" } else { "=" }).muted();
                        if let Value::String(value) = v {
                            ui.text(tr("文本")).text_sm().muted();
                            changed |= ui
                                .text_input(value)
                                .small()
                                .w_fill()
                                .aria_label(tr("期望值"))
                                .changed();
                        } else {
                            let mut input = p
                                .invalid_checks
                                .get(&i)
                                .cloned()
                                .unwrap_or_else(|| v.to_string());
                            if ui
                                .text_input(&mut input)
                                .small()
                                .w_fill()
                                .aria_label(tr("期望值"))
                                .changed()
                            {
                                if let Ok(next) = serde_json::from_str::<Value>(&input)
                                    && std::mem::discriminant(&next) == std::mem::discriminant(v)
                                {
                                    *v = next;
                                    p.invalid_checks.remove(&i);
                                } else {
                                    p.invalid_checks.insert(i, input);
                                }
                                changed = true;
                            }
                        }
                    } else {
                        ui.text(tr("高级 JSON")).text_sm().muted();
                    }
                    if tool(ui, I::Minus, tr("删除断言")) {
                        remove = Some(i);
                    }
                });
        });
    if let Some(i) = remove {
        p.item.assert.remove(i);
        let mut tail = p.invalid_checks.split_off(&i);
        tail.remove(&i);
        p.invalid_checks
            .extend(tail.into_iter().map(|(idx, value)| (idx - 1, value)));
        changed = true;
    }
    if changed {
        p.rule_text = dialogs::pretty(&p.item.assert);
        p.dirty = true;
    }
}

pub(super) fn list(
    ui: &mut Ui<'_>,
    hooks: &mut Hooks,
    open: &mut [Option<usize>; 2],
    after: bool,
    hover: &mut trace::Hover,
) -> bool {
    let t = ui.theme();
    let steps = if after {
        &mut hooks.after
    } else {
        &mut hooks.before
    };
    let active = &mut open[after as usize];
    let mut dirty = false;
    ui.row()
        .w_fill()
        .h(36)
        .items_center()
        .gap(5)
        .children(|ui| {
            let n = steps.iter().filter(|s| s.enabled).count();
            ui.text(translated!(
                "已启用 {n} / {}",
                "Enabled {n} / {}",
                steps.len()
            ))
            .muted()
            .text_sm();
            ui.spacer();
            let b = ui
                .button(if after {
                    tr("添加后置操作")
                } else {
                    tr("添加前置操作")
                })
                .icon(I::Plus)
                .small()
                .icon_end(I::ChevronDown)
                .response();
            ui.dropdown_menu(&b).children(|ui| {
                let options: &[&str] = if after {
                    &["extract", "assert", "script", "set", "unset"]
                } else {
                    &["set", "header", "query", "sign", "script", "unset"]
                };
                for &k in options {
                    if ui.menu_item(tr(title(k))).clicked() {
                        *active = Some(steps.len());
                        steps.push(new_step(k, after));
                        dirty = true
                    }
                }
            });
        });
    if steps.is_empty() {
        ui.column().fill().center().gap(8).children(|ui| {
            ui.icon(if after { I::Check } else { I::Play })
                .size(24)
                .text_color(dim(t));
            ui.text(if after {
                tr("从响应提取变量或检查结果")
            } else {
                tr("发送前设置参数、签名或运行脚本")
            })
            .muted();
        });
        return dirty;
    }
    let mut index = 0;
    let mut remove = None;
    let mut copy = None;
    let mut moved = None;
    let count = steps.len();
    ui.scroll().fill().children(|ui| {
        let drag = ui
            .reorderable(steps, |s| s.id.clone())
            .w_fill()
            .gap(7)
            .show(|ui, s, _| {
                let i = index;
                index += 1;
                let expanded = *active == Some(i);
                let height = match s.kind.as_str() {
                    "script" => 244.,
                    "sign" => {
                        if s.op.starts_with("HMAC") {
                            143.
                        } else {
                            111.
                        }
                    }
                    "set" | "extract" => 111.,
                    "unset" => 47.,
                    _ => 81.,
                };
                let h = ui.animate_with(
                    ("expand", &s.id),
                    if expanded { 1. } else { 0. },
                    motion(FOLDER_MS),
                ) * height;
                ui.column()
                    .w_fill()
                    .h(36. + h)
                    .rounded(7)
                    .bg(t.muted)
                    .overflow_hidden()
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .h(36)
                            .px(5)
                            .gap(3)
                            .items_center()
                            .children(|ui| {
                                ui.icon(I::GripVertical).size(15).text_color(dim(t));
                                dirty |= ui
                                    .checkbox(&mut s.enabled, "")
                                    .aria_label(translated!("启用步骤 {}", "Enable step {}", i + 1))
                                    .changed();
                                let label = if !s.name.is_empty() {
                                    s.name.as_str()
                                } else if s.kind == "assert" {
                                    &s.target
                                } else {
                                    ""
                                };
                                let (_, r) = ui
                                    .row()
                                    .w_fill()
                                    .h(28)
                                    .items_center()
                                    .gap(5)
                                    .children_with_response(|ui| {
                                        ui.text(tr(title(&s.kind))).font_medium().text_color(
                                            if s.enabled { t.foreground } else { dim(t) },
                                        );
                                        ui.text(label).w_fill().truncate().text_sm().muted();
                                    });
                                if tool(
                                    ui,
                                    if expanded {
                                        I::ChevronDown
                                    } else {
                                        I::ChevronRight
                                    },
                                    &translated!("展开步骤 {}", "Expand step {}", i + 1),
                                ) || r.clicked()
                                {
                                    *active = if expanded { None } else { Some(i) }
                                }
                                let b = ui
                                    .button(tr("步骤操作"))
                                    .icon(I::More)
                                    .icon_only()
                                    .tooltip(tr("步骤操作"))
                                    .small()
                                    .ghost()
                                    .response();
                                ui.dropdown_menu(&b).children(|ui| {
                                    if i > 0 && ui.menu_item(tr("上移")).clicked() {
                                        moved = Some((i, i - 1))
                                    }
                                    if i + 1 < count && ui.menu_item(tr("下移")).clicked() {
                                        moved = Some((i, i + 1))
                                    }
                                    if ui.menu_item(tr("复制步骤")).clicked() {
                                        copy = Some(i)
                                    }
                                    if ui.menu_item(tr("删除步骤")).clicked() {
                                        remove = Some(i)
                                    }
                                });
                            });
                        if h > 0.5 {
                            ui.column()
                                .w_fill()
                                .h(h)
                                .px(10)
                                .pt(4)
                                .gap(6)
                                .overflow_hidden()
                                .children(|ui| {
                                    dirty |= action(ui, s, after, hover);
                                });
                        }
                    });
            });
        if let Some((_, to)) = drag {
            dirty = true;
            *active = Some(to)
        }
    });
    if let Some(i) = remove {
        steps.remove(i);
        dirty = true;
        *active = None
    } else if let Some(i) = copy {
        let mut next = steps[i].clone();
        next.id = id("step");
        steps.insert(i + 1, next);
        *active = Some(i + 1);
        dirty = true
    } else if let Some((i, j)) = moved {
        steps.swap(i, j);
        *active = Some(j);
        dirty = true
    }
    dirty
}
pub(super) struct Shared {
    manifest: Manifest,
    scope: String,
    after: bool,
    open: [Option<usize>; 2],
    pub dirty: bool,
    error: String,
}

pub(super) fn shared_scopes(
    m: &Manifest,
    service: &str,
    path: &str,
    after: bool,
) -> Vec<(String, String, usize)> {
    let count = |hooks: &Hooks| {
        let steps = if after { &hooks.after } else { &hooks.before };
        steps.iter().filter(|s| s.enabled).count()
    };
    let mut scopes = vec![(
        String::new(),
        translated!("项目 · {}", "Project · {}", m.name),
        count(&m.hooks),
    )];
    if let Some(c) = m.collection(service) {
        scopes.push((
            c.id.clone(),
            translated!("集合 · {}", "Collection · {}", c.name),
            count(&c.hooks),
        ));
        let mut folder = String::new();
        for name in path.split('/').filter(|s| !s.is_empty()) {
            if !folder.is_empty() {
                folder.push('/');
            }
            folder.push_str(name);
            scopes.push((
                format!("{}/{}", c.id, folder),
                translated!("目录 · {folder}", "Folder · {folder}"),
                c.folders.get(&folder).map_or(0, |f| count(&f.hooks)),
            ));
        }
    }
    scopes
}

impl Desk {
    pub(super) fn step_view(&mut self, ui: &mut Ui<'_>, after: bool) {
        let width = ui.available_width();
        let tight = width < if english() { 500. } else { 395. };
        let mut after = after;
        let mut shared = None;
        ui.row()
            .w_fill()
            .h(28)
            .gap(5)
            .items_center()
            .children(|ui| {
                let mut stage = usize::from(after);
                editor::tabs(ui, &mut stage, &[tr("前置操作"), tr("后置操作")], 2);
                after = stage == 1;
                ui.spacer();
                let item = &self.current().item;
                let scopes = shared_scopes(&self.ws.manifest, &item.service, &item.folder, after);
                let inherited: usize = scopes.iter().map(|s| s.2).sum();
                let label = if inherited == 0 {
                    tr("公共操作").to_owned()
                } else {
                    translated!("已继承 {inherited} 项", "Inherited · {inherited}")
                };
                let shared_btn = ui.button(&label).small().ghost().icon(I::Layers);
                let compact = width < if english() { 405. } else { 300. };
                let b = if compact || (tight && inherited == 0) {
                    shared_btn.icon_only().tooltip(&label)
                } else {
                    shared_btn.icon_end(I::ChevronDown).tooltip(tr("公共操作"))
                }
                .response();
                ui.dropdown_menu(&b).children(|ui| {
                    for (scope, mut name, count) in scopes {
                        if count > 0 {
                            name.push_str(&format!(" ({count})"));
                        }
                        if ui.menu_item(name).clicked() {
                            shared = Some(scope);
                        }
                    }
                });
                let preview = ui.button(tr("运行前置预览")).small().ghost().icon(I::Play);
                let preview = if tight {
                    preview.icon_only().tooltip(tr("运行前置预览"))
                } else {
                    preview
                };
                if preview.clicked() {
                    let r = self.prepare_steps(ui, None, true);
                    self.report(r)
                }
            });
        if let Some(scope) = shared {
            self.shared = Some(Shared {
                manifest: self.ws.manifest.clone(),
                scope,
                after,
                open: [None, None],
                dirty: false,
                error: String::new(),
            })
        }
        let p = &mut self.pages[self.active];
        p.panel = if after { 10 } else { 9 };
        p.after = after;
        if after {
            // 旧用例的检查先于后置步骤执行，保留原有字段和严格的 JSON 类型。
            if p.checks_open {
                case_checks(ui, p);
                return;
            }
            if !p.item.assert.is_empty() || p.rule_json {
                let n = p.item.assert.len();
                if ui
                    .button(translated!("用例断言 · {n}", "Case assertions · {n}"))
                    .small()
                    .ghost()
                    .icon(I::ChevronRight)
                    .clicked()
                {
                    p.checks_open = true;
                }
            }
        }
        let mut hover = trace::Hover::new(
            &self.ws,
            &self.ctx,
            &self.vault,
            &mut self.completion,
            self.preferences.trace,
            &p.item,
        );
        p.dirty |= list(ui, &mut p.item.hooks, &mut p.step_open, after, &mut hover);
        if let Some(jump) = hover.show(ui, true) {
            self.jump_variable(ui, jump);
        }
    }
    pub(super) fn shared_view(&mut self, ui: &mut Ui<'_>) {
        let Some(mut s) = self.shared.take() else {
            return;
        };
        let mut hover = trace::Hover::new(
            &self.ws,
            &self.ctx,
            &self.vault,
            &mut self.completion,
            self.preferences.trace,
            &self.pages[self.active].item,
        );
        let (key, dir) = s.scope.split_once('/').unwrap_or((&s.scope, ""));
        let postman = s
            .manifest
            .collection(&self.pages[self.active].item.service)
            .is_some_and(|c| c.postman);
        let (label, hooks) = if key.is_empty() {
            (
                translated!("项目 · {}", "Project · {}", s.manifest.name),
                &mut s.manifest.hooks,
            )
        } else {
            let Some(c) = s.manifest.services.iter_mut().find(|c| c.id == key) else {
                return;
            };
            if dir.is_empty() {
                (
                    translated!("集合 · {}", "Collection · {}", c.name),
                    &mut c.hooks,
                )
            } else {
                (
                    translated!("目录 · {dir}", "Folder · {dir}"),
                    &mut c.folders.entry(dir.into()).or_default().hooks,
                )
            }
        };
        let mut cancel = false;
        let mut save = false;
        let theme = ui.theme();
        let inset = ui.title_bar_insets().left.max(12.);
        ui.column().fill().bg(theme.surface).children(|ui| {
            ui.row()
                .h(BAR)
                .w_fill()
                .pl(inset)
                .pr(12)
                .gap(8)
                .items_center()
                .drag_window()
                .children(|ui| {
                    cancel = tool(ui, I::ArrowLeft, tr("返回接口"));
                    ui.text(tr("公共操作")).font_semibold();
                    variables::badge(ui, variables::Storage::Shared);
                    ui.text(&label).text_sm().muted().w_fill().truncate();
                    cancel |= ui.button(tr("取消")).small().ghost().clicked();
                    save = ui.button(tr("保存公共操作")).primary().small().clicked();
                });
            line(ui);
            ui.column().fill().p(16).gap(6).children(|ui| {
                ui.row()
                    .w_fill()
                    .h(30)
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        let mut tab = s.after as usize;
                        editor::tabs(ui, &mut tab, &[tr("前置操作"), tr("后置操作")], 2);
                        s.after = tab == 1;
                        ui.spacer();
                        ui.text(if s.after && postman {
                            tr("集合 → 目录 → 接口 → 项目")
                        } else if s.after {
                            tr("接口 → 目录 → 集合 → 项目")
                        } else {
                            tr("项目 → 集合 → 目录 → 接口")
                        })
                        .text_sm()
                        .muted();
                    });
                if !s.error.is_empty() {
                    ui.text(notice(&s.error)).text_color(theme.danger);
                }
                ui.key(s.after, |ui| {
                    s.dirty |= list(ui, hooks, &mut s.open, s.after, &mut hover)
                });
            });
        });
        if let Some(jump) = hover.show(ui, true) {
            self.jump_variable(ui, jump);
        }
        if cancel {
            return;
        }
        if save {
            match self
                .writable()
                .and_then(|_| self.ws.update(s.manifest.clone()))
            {
                Ok(()) => {
                    self.message = tr("公共操作已保存").into();
                    return;
                }
                Err(e) => s.error = e,
            }
        }
        self.shared = Some(s)
    }
}
