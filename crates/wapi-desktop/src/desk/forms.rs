//! 表单只替换可见字段，复杂的模型、示例和目录配置保留在原始 JSON 中。
use super::*;

pub(super) fn input(ui: &mut Ui<'_>, name: &str, value: &mut String, hint: &str, hidden: bool) -> bool {
    ui.row()
        .w_fill()
        .h(36)
        .items_center()
        .gap(10)
        .children(|ui| {
            ui.text(name).w(118).text_sm().muted();
            let edit = ui
                .text_input(value)
                .w_fill()
                .aria_label(name)
                .placeholder(hint);
            if hidden {
                edit.password().changed()
            } else {
                edit.changed()
            }
        })
}

pub(super) struct Fields {
    original: Value,
    auth: Option<Auth>,
    collection_tab: usize,
    hooks: Hooks,
    stage: usize,
    step_open: [Option<usize>; 2],
}

impl Fields {
    pub(super) fn load(kind: Popup, text: &str) -> Result<Self> {
        let original: Value = dialogs::decode(text)?;
        let mut auth = None;
        let mut hooks = Hooks::default();
        match kind {
            Popup::Settings => {}
            Popup::EditCollection | Popup::EditFolder => {
                if let Some(value) = original.get("hooks") {
                    hooks =
                        serde_json::from_value(value.clone()).map_err(|_| tr("请检查脚本格式"))?;
                }
                auth = Some(
                    serde_json::from_value(original["auth"].clone())
                        .map_err(|_| tr("请检查认证格式"))?,
                );
            }
            Popup::Metadata => {
                if ["owner", "status", "description"]
                    .iter()
                    .any(|k| !original[k].is_string())
                    || !original["tags"]
                        .as_array()
                        .is_some_and(|tags| tags.iter().all(Value::is_string))
                {
                    return Err(tr("请检查接口信息格式").into());
                }
            }
            _ => return Err(tr("请检查变量格式").into()),
        }
        Ok(Self {
            original,
            auth,
            collection_tab: 0,
            stage: usize::from(hooks.before.is_empty() && !hooks.after.is_empty()),
            hooks,
            step_open: [None, None],
        })
    }

    pub(super) fn script_stage(&self) -> Option<bool> {
        (self.collection_tab == 2).then_some(self.stage == 1)
    }

    pub(super) fn json(&self, vars: Option<&variables::Scoped>) -> Result<String> {
        let mut doc = self.original.clone();
        if let Some(vars) = vars {
            // 高级 JSON 和项目清单只接收 Git 列。
            doc["variables"] = json!(vars.values()?.0);
        }
        if let Some(auth) = &self.auth {
            doc["auth"] = json!(auth);
            if doc.get("hooks").is_some() || !self.hooks.is_empty() {
                doc["hooks"] = json!(self.hooks);
            }
        }
        Ok(dialogs::pretty(&doc))
    }

    fn metadata(&mut self, ui: &mut Ui<'_>) {
        for (key, label) in [
            ("owner", tr("负责人")),
            ("status", tr("状态")),
            ("description", tr("描述")),
        ] {
            let Value::String(value) = &mut self.original[key] else {
                continue;
            };
            ui.row()
                .w_fill()
                .h(34)
                .gap(6)
                .items_center()
                .children(|ui| {
                    ui.text(label).w(82).text_sm().muted();
                    ui.text_input(value).small().w_fill().aria_label(label);
                });
        }
        let Some(tags) = self.original["tags"].as_array_mut() else {
            return;
        };
        ui.row().w_fill().h(32).items_center().children(|ui| {
            ui.text(tr("标签")).text_sm().muted();
            ui.spacer();
            if ui
                .button(tr("添加标签"))
                .ghost()
                .small()
                .icon(I::Plus)
                .clicked()
            {
                tags.insert(0, json!(""));
            }
        });
        let mut remove = None;
        for (i, tag) in tags.iter_mut().enumerate() {
            if let Value::String(value) = tag {
                ui.row()
                    .h(32)
                    .w_fill()
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        ui.text_input(value).small().w_fill().aria_label(tr("标签"));
                        if tool(ui, I::Minus, tr("删除标签")) {
                            remove = Some(i)
                        }
                    });
            }
        }
        if let Some(i) = remove {
            tags.remove(i);
        }
        ui.text(tr("示例和模型可在高级 JSON 中编辑"))
            .text_sm()
            .muted();
    }

    pub(super) fn paint(
        &mut self,
        ui: &mut Ui<'_>,
        kind: Popup,
        height: f32,
        hover: &mut trace::Hover,
        vars: Option<&mut variables::Scoped>,
    ) {
        if kind == Popup::Metadata {
            ui.scroll()
                .w_fill()
                .h(height)
                .children(|ui| self.metadata(ui));
            return;
        }
        ui.column().w_fill().h(height).gap(5).children(|ui| {
            if let Some(auth) = self.auth.as_mut() {
                ui.row()
                    .h(30)
                    .w_fill()
                    .gap(4)
                    .items_center()
                    .children(|ui| {
                        editor::tabs(
                            ui,
                            &mut self.collection_tab,
                            &[tr("变量"), tr("认证"), tr("脚本")],
                            3,
                        );
                        if self.collection_tab == 2 {
                            ui.spacer();
                            editor::tabs(ui, &mut self.stage, &[tr("前置操作"), tr("后置操作")], 2);
                        }
                    });
                if self.collection_tab == 2 {
                    ui.key(("collection-steps", self.stage), |ui| {
                        steps::list(
                            ui,
                            &mut self.hooks,
                            &mut self.step_open,
                            self.stage == 1,
                            hover,
                        );
                    });
                    return;
                }
                if self.collection_tab == 1 {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(5).children(|ui| {
                            editor::auth_form(ui, auth, hover);
                        });
                    });
                    return;
                }
            }
            if let Some(vars) = vars {
                vars.paint(ui, hover);
            }
        });
    }
}
