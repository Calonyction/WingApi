//! WebSocket 和 gRPC 只保留本次调试的草稿和有界消息记录。
use super::{
    native::{Command, Target, Worker},
    *,
};
use forms::input;
use std::{collections::VecDeque, time::Duration};
use tokio::sync::mpsc::error::TryRecvError;

#[derive(Default)]
pub(super) struct Console {
    url: String,
    protocol: String,
    metadata: String,
    proto: String,
    request: String,
    response: String,
    text: String,
    hex: bool,
    streaming: bool,
    ended: bool,
    worker: Option<Worker>,
    discovery: reflection::Picker,
    messages: VecDeque<String>,
}

impl Console {
    fn log(&mut self, line: String) {
        if self.messages.len() >= 200 {
            self.messages.pop_front();
        }
        self.messages.push_back(line);
    }
    pub fn stop(&mut self) {
        self.discovery.stop();
        if self.worker.take().is_some() {
            self.log(tr("■  已断开").into())
        }
        self.ended = false;
    }
    fn poll(&mut self, ui: &mut Ui<'_>) {
        for _ in 0..32 {
            let Some(worker) = &mut self.worker else {
                return;
            };
            match worker.receive.try_recv() {
                Ok(line) => self.log(line),
                Err(TryRecvError::Empty) => return,
                Err(_) => {
                    self.worker = None;
                    self.ended = false;
                    return;
                }
            }
        }
        ui.request_repaint_after(Duration::from_millis(16));
    }
    fn send(&mut self, cmd: Command, end: bool) {
        if let Some(worker) = &self.worker {
            if worker.send.try_send(cmd).is_ok() {
                self.ended = end
            } else {
                self.log(tr("队列已满或连接已关闭").into())
            }
        }
    }
    pub(super) fn network(desk: &Desk) -> Result<native::Network> {
        if desk.vault.loading {
            return Err(tr("请等待本地变量加载").into());
        }
        if desk.vault.unavailable {
            return Err(tr("本地变量不可用，请检查本地文件和钥匙串后重新打开项目").into());
        }
        let certs = desk
            .certs
            .as_ref()
            .map(|c| c.bindings(&desk.ctx.environment))
            .transpose()?
            .flatten();
        Ok(native::Network {
            proxy: desk.ctx.proxy(),
            certs,
            vars: protocol_variables(&desk.ws.manifest, &desk.ctx)?,
        })
    }

    pub fn render(&mut self, ui: &mut Ui<'_>, grpc: bool, desk: &Desk) {
        self.poll(ui);
        let active = self.worker.is_some();
        let hint = if grpc {
            "https://host:443/package.Service/Method"
        } else {
            "wss://host/path"
        };
        ui.row()
            .w_fill()
            .h(34)
            .items_center()
            .gap(8)
            .children(|ui| {
                if active {
                    ui.text(&self.url).w_fill().truncate();
                    if ui.button(tr("断开")).danger().clicked() {
                        self.stop()
                    }
                } else {
                    if ui
                        .text_input(&mut self.url)
                        .w_fill()
                        .placeholder(hint)
                        .reject_multiline_paste()
                        .aria_label(tr("连接地址"))
                        .changed()
                    {
                        self.discovery = Default::default();
                    }
                    if grpc && self.discovery.busy() {
                        if ui.button(tr("取消")).ghost().clicked() {
                            self.discovery.stop()
                        }
                        return;
                    }
                    if ui
                        .button(if grpc {
                            tr("开始调用")
                        } else {
                            tr("连接")
                        })
                        .primary()
                        .clicked()
                    {
                        let target = if grpc {
                            Target::Grpc(super::grpc::Config {
                                method: self.discovery.method.clone(),
                                proto: self.proto.clone(),
                                metadata: self.metadata.clone(),
                                input: self.request.clone(),
                                output: self.response.clone(),
                            })
                        } else {
                            Target::WebSocket(self.protocol.clone())
                        };
                        let wake = ui.waker();
                        match Self::network(desk).and_then(|net| {
                            native::launch_captured(
                                self.url.clone(),
                                target,
                                net,
                                desk.extensions.recording(),
                                move || wake.wake(),
                            )
                        }) {
                            Ok(worker) => {
                                self.log(tr("·  正在连接…").into());
                                self.worker = Some(worker);
                            }
                            Err(e) => self.log(e),
                        }
                    }
                }
            });
        if !active && grpc {
            ui.row()
                .w_fill()
                .h(32)
                .items_center()
                .gap(8)
                .children(|ui| {
                    if let Some(result) =
                        self.discovery
                            .show(ui, &mut self.url, &self.metadata, || Self::network(desk))
                    {
                        match result {
                            Ok(method) => {
                                self.streaming = method.is_client_streaming();
                                self.proto.clear();
                            }
                            Err(e) => self.log(e),
                        }
                    }
                    if ui.button(tr("选择 .proto")).small().clicked() {
                        ui.show_file_dialog(
                            "proto",
                            FileDialog::open_file().filter("Protobuf", &["proto"]),
                        )
                    }
                    if let Some([path]) = ui.file_dialog_result("proto") {
                        self.discovery = Default::default();
                        self.proto = path.display().to_string()
                    }
                    if let Some(method) = &self.discovery.method {
                        ui.text(format!(
                            "{} → {}",
                            method.input().name(),
                            method.output().name()
                        ))
                        .muted()
                        .text_sm()
                        .w_fill()
                        .truncate();
                        if tool(ui, I::Close, tr("移除")) {
                            self.discovery = Default::default();
                        }
                    } else if self.proto.is_empty() {
                        ui.text(tr("不选文件时收发 Protobuf 十六进制数据"))
                            .muted()
                            .text_sm();
                    } else {
                        ui.text(&self.proto).w_fill().truncate_middle();
                        if ui.button(tr("移除")).small().ghost().clicked() {
                            self.proto.clear()
                        }
                    }
                });
            if !self.proto.is_empty() {
                ui.row().w_fill().h(34).gap(8).children(|ui| {
                    ui.text_input(&mut self.request)
                        .w_fill()
                        .placeholder(tr("请求类型，如 demo.HelloRequest"))
                        .aria_label(tr("请求类型"));
                    ui.text_input(&mut self.response)
                        .w_fill()
                        .placeholder(tr("响应类型，如 demo.HelloReply"))
                        .aria_label(tr("响应类型"));
                });
            }
            input(
                ui,
                "Metadata",
                &mut self.metadata,
                tr("JSON 对象，可选"),
                true,
            );
            ui.checkbox(&mut self.streaming, tr("客户端流式发送（手动结束发送）"));
        } else if !active {
            input(
                ui,
                tr("子协议"),
                &mut self.protocol,
                tr("可选，如 graphql-transport-ws"),
                false,
            );
        }
        message_list(ui, &mut self.messages, 0);
        let hint = if grpc && (!self.proto.is_empty() || self.discovery.method.is_some()) {
            "Protobuf 文本格式，如 name: \"WingApi\""
        } else if grpc || self.hex {
            tr("十六进制，如 0a 02 6f 6b")
        } else {
            tr("输入文本或 JSON")
        };
        preferences::with_editor(ui, |ui| {
            ui.textarea(&mut self.text)
                .w_fill()
                .h(82)
                .break_anywhere()
                .mono()
                .aria_label(tr("待发送消息"))
                .placeholder(hint);
        });
        ui.row()
            .w_fill()
            .h(34)
            .items_center()
            .gap(10)
            .children(|ui| {
                if !grpc {
                    ui.checkbox(&mut self.hex, tr("二进制 HEX"));
                }
                ui.text(tr("切换协议或返回时断开连接"))
                    .muted()
                    .text_sm()
                    .w_fill();
                let disabled = self.worker.is_none() || self.ended;
                if grpc && self.streaming && ui.button(tr("结束发送")).disabled(disabled).clicked()
                {
                    self.send(Command::End, true)
                }
                if ui
                    .button(tr("发送消息"))
                    .primary()
                    .disabled(disabled)
                    .clicked()
                {
                    if self.text.len() > native::LIMIT {
                        self.log(tr("消息超过 1 MiB").into());
                        return;
                    }
                    let end = grpc && !self.streaming;
                    self.send(
                        Command::Data {
                            text: self.text.clone(),
                            hex: self.hex,
                            end,
                        },
                        end,
                    )
                }
            });
    }
}

pub(super) fn message_list(ui: &mut Ui<'_>, messages: &mut VecDeque<String>, skipped: u64) {
    ui.row()
        .w_fill()
        .items_center()
        .h(28)
        .gap(8)
        .children(|ui| {
            ui.text(tr("消息记录 · 最近 200 条"))
                .text_sm()
                .muted()
                .w_fill();
            if skipped > 0 {
                ui.text(translated!(
                    "省略 {skipped} 条预览",
                    "Skipped {skipped} previews"
                ))
                .text_sm()
                .muted();
            }
            if ui.button(tr("复制")).small().ghost().clicked() {
                ui.copy_text(messages.iter().cloned().collect::<Vec<_>>().join("\n"))
            }
            if ui.button(tr("清空")).small().ghost().clicked() {
                messages.clear()
            }
        });
    let size = preferences::editor_theme(ui.theme()).font_size;
    ui.list(messages.len())
        .fill()
        .stick_to_end()
        .row_height((size * 1.5).ceil().max(25.))
        .show(|ui, i| {
            let line = &messages[i];
            let flat;
            let text = if line.contains('\n') {
                flat = line.replace('\n', "  ");
                &flat
            } else {
                line
            };
            ui.text(text)
                .mono()
                .text_size(size)
                .w_fill()
                .truncate()
                .selectable()
                .tooltip(line);
        });
}
