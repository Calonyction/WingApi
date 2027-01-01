//! 工作区协议调试。首次选择时分配界面，返回工作区时释放会话和请求数据。
mod console;
mod graphql;
mod live;
mod sse;
#[cfg(test)]
use wingapi_app::protocols::protobuf;
use wingapi_app::protocols::{grpc, native};
mod reflection;
use super::*;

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

fn http_plan(manifest: &Manifest, ctx: &Context, item: &Item) -> Result<Plan> {
    // 只继承项目和环境变量，独立调试不运行项目脚本，也不继承集合认证。
    let mut scope = Manifest::new(&item.name);
    scope.variables.clone_from(&manifest.variables);
    if let Some(vars) = manifest.environments.get(&ctx.environment) {
        scope
            .environments
            .insert(ctx.environment.clone(), vars.clone());
    }
    prepare(&scope, item, ctx)
}

const KINDS: [(&str, I); 6] = [
    ("GraphQL", I::Diagram),
    ("WebSocket", I::ArrowLeftRight),
    ("gRPC", I::Plug),
    ("SSE", I::ArrowDown),
    ("Socket.IO", I::ArrowLeftRight),
    ("MQTT", I::Plug),
];

#[derive(Default)]
pub(super) struct Panel {
    tab: usize,
    live: [Option<Box<live::Panel>>; 2],
    sse: Option<Box<sse::Panel>>,
    graphql: Option<Box<graphql::Panel>>,
    sockets: [Option<Box<console::Console>>; 2],
}
impl Desk {
    pub(super) fn protocol_menu(&mut self, ui: &mut Ui<'_>) {
        for (tab, (name, icon)) in KINDS.into_iter().enumerate() {
            if ui.menu_item(name).icon(icon).clicked() {
                self.protocols = Some(Box::new(Panel {
                    tab,
                    ..Default::default()
                }));
                ui.clear_focus();
                ui.request_repaint();
            }
        }
    }
}

impl Panel {
    pub fn stop(&mut self) {
        if let Some(sse) = &mut self.sse {
            sse.stop();
        }
        for s in self.live.iter_mut().flatten() {
            s.stop();
        }
        for s in self.sockets.iter_mut().flatten() {
            s.stop()
        }
        if let Some(graphql) = &mut self.graphql {
            graphql.stop()
        }
    }

    pub fn render(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) -> bool {
        let mut close = false;
        let old = self.tab;
        let t = ui.theme();
        let pad = if ui.window_size().0 < 900. { 12. } else { 20. };
        let inset = ui.title_bar_insets();
        ui.column().fill().bg(t.surface).children(|ui| {
            ui.row()
                .w_fill()
                .h(50)
                .pl(inset.left + pad)
                .pr(inset.right + pad)
                .drag_window()
                .items_center()
                .gap(12)
                .children(|ui| {
                    if ui.window_size().0 - inset.left - inset.right < 840. {
                        let options =
                            std::array::from_fn::<_, { KINDS.len() }, _>(|i| (i, KINDS[i].0));
                        ui.select(&mut self.tab, &options)
                            .w(170)
                            .aria_label(tr("协议调试"));
                    } else {
                        ui.segmented(&mut self.tab)
                            .aria_label(tr("协议调试"))
                            .children(|s| {
                                for (tab, (name, icon)) in KINDS.into_iter().enumerate() {
                                    s.item(tab, name).icon(icon);
                                }
                            });
                    }
                    let env = if desk.ctx.environment.is_empty() {
                        tr("无环境")
                    } else {
                        &desk.ctx.environment
                    };
                    let project = if desk.ws.manifest.name == "本地工作区" {
                        tr("本地工作区")
                    } else {
                        &desk.ws.manifest.name
                    };
                    ui.text(format!("{project}  /  {env}"))
                        .muted()
                        .w_fill()
                        .truncate();
                    close = ui
                        .button(tr("返回工作区"))
                        .icon(I::ArrowLeft)
                        .ghost()
                        .clicked()
                        || ui.key_pressed(Key::Escape);
                });
            if old != self.tab || close {
                self.stop();
                ui.clear_focus();
            }
            if close {
                return;
            }
            line(ui);
            ui.key(("protocol", self.tab), |ui| {
                // 首次进入与切换协议共用 CPUI 入场进度，只构建当前会话。
                let from = ui.local("direction", || if self.tab < old { -6. } else { 6. });
                ui.reveal("panel", true).children(|ui, shown| {
                    ui.column()
                        .fill()
                        .p(pad)
                        .gap(10)
                        .translate((from * (1. - shown)).round(), 0)
                        .children(|ui| {
                            if self.tab == 0 {
                                if let Some(jump) = self.graphql(ui, desk) {
                                    desk.jump_variable(ui, jump)
                                }
                            } else if self.tab == 3 {
                                self.sse.get_or_insert_default().render(ui, desk);
                            } else if self.tab >= 4 {
                                self.live[self.tab - 4].get_or_insert_default().render(
                                    ui,
                                    desk,
                                    self.tab == 5,
                                );
                            } else {
                                self.sockets[self.tab - 1].get_or_insert_default().render(
                                    ui,
                                    self.tab == 2,
                                    desk,
                                );
                            }
                        });
                });
            });
        });
        !close
    }
}

#[cfg(test)]
mod tests;
