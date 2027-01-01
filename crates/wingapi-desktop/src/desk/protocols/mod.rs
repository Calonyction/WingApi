//! 工作区协议调试。首次选择时分配界面，返回工作区时释放会话和请求数据。
mod console;
mod graphql;
#[cfg(test)]
use wingapi_app::protocols::protobuf;
use wingapi_app::protocols::{grpc, native};
mod reflection;
use super::*;

const KINDS: [(&str, I); 3] = [
    ("GraphQL", I::Diagram),
    ("WebSocket", I::ArrowLeftRight),
    ("gRPC", I::Plug),
];

#[derive(Default)]
pub(super) struct Panel {
    tab: usize,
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
                    ui.segmented(&mut self.tab)
                        .aria_label(tr("协议调试"))
                        .children(|s| {
                            for (tab, (name, icon)) in KINDS.into_iter().enumerate() {
                                s.item(tab, name).icon(icon);
                            }
                        });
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
                ui.column().fill().p(pad).gap(10).children(|ui| {
                    if self.tab == 0 {
                        if let Some(jump) = self.graphql(ui, desk) {
                            desk.jump_variable(ui, jump)
                        }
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
        !close
    }
}

#[cfg(test)]
mod tests;
