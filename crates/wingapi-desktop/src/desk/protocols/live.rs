//! 仅在进入协议时创建草稿。消息批量入列，离开时释放网络任务。
use super::*;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use wingapi_app::protocols::{
    live::{self, Command, Target},
    mqtt, socketio,
};

#[derive(Default)]
pub(super) struct Panel {
    url: String,
    socket: socketio::Config,
    mqtt: mqtt::Config,
    keep: String,
    topic: String,
    filter: String,
    subscriptions: Vec<(String, u8)>,
    subscribe_qos: u8,
    qos: u8,
    retain: bool,
    hex: bool,
    event: String,
    ack: bool,
    data: String,
    worker: Option<live::Worker>,
    ready: bool,
    next: Option<Instant>,
    messages: VecDeque<String>,
    skipped: u64,
}

const QOS: [(u8, &str); 3] = [(0, "QoS 0"), (1, "QoS 1"), (2, "QoS 2")];

impl Panel {
    fn log(&mut self, text: String) {
        if self.messages.len() >= live::HISTORY {
            self.messages.pop_front();
        }
        self.messages.push_back(text);
    }
    pub fn stop(&mut self) {
        if self.worker.take().is_some() {
            self.log(tr("■  已断开").into());
        }
        self.ready = false;
        self.subscriptions.clear();
        self.next = None;
    }
    fn poll(&mut self, ui: &mut Ui<'_>) {
        let Some(worker) = &self.worker else { return };
        let now = Instant::now();
        if let Some(next) = self.next
            && now < next
        {
            ui.request_repaint_after(next - now);
            return;
        }
        let batch = worker.drain();
        if !batch.lines.is_empty() {
            self.next = Some(now + Duration::from_millis(16));
        }
        self.ready = batch.connected;
        if let Some(subs) = batch.subscriptions {
            self.subscriptions = subs;
        }
        self.skipped += batch.skipped;
        for line in batch.lines {
            self.log(line);
        }
        if batch.finished {
            self.worker = None;
            self.ready = false;
            self.subscriptions.clear();
        }
    }
    fn send(&mut self, cmd: Command) {
        if let Some(worker) = &self.worker
            && worker.send.try_send(cmd).is_err()
        {
            self.log(tr("队列已满或连接已关闭").into());
        }
    }
    fn start(&mut self, ui: &mut Ui<'_>, desk: &Desk, is_mqtt: bool) -> Result<()> {
        let net = console::Console::network(desk)?;
        let target = if is_mqtt {
            self.mqtt.keep_alive = if self.keep.is_empty() {
                30
            } else {
                self.keep
                    .parse()
                    .map_err(|_| tr("保活间隔应为 5 至 65535 秒"))?
            };
            if self.mqtt.keep_alive < 5 {
                return Err(tr("保活间隔应为 5 至 65535 秒").into());
            }
            Target::Mqtt(self.mqtt.clone())
        } else {
            Target::SocketIo(self.socket.clone())
        };
        let wake = ui.waker();
        self.worker = Some(live::launch(&self.url, target, net, move || wake.wake())?);
        self.log(tr("·  正在连接…").into());
        Ok(())
    }
    fn options(&mut self, ui: &mut Ui<'_>, mqtt: bool) {
        if mqtt {
            let cfg = &mut self.mqtt;
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .h(34)
                .children(|ui| {
                    ui.select(&mut cfg.v5, &[(false, "MQTT 3.1.1"), (true, "MQTT 5.0")])
                        .w(151)
                        .aria_label(tr("协议版本"));
                    ui.text_input(&mut cfg.client_id)
                        .prefix("Client ID")
                        .w_fill()
                        .aria_label("Client ID");
                    ui.text_input(&mut self.keep)
                        .prefix("Keep Alive")
                        .suffix("s")
                        .w(180)
                        .placeholder("30")
                        .aria_label("Keep Alive");
                });
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .h(34)
                .children(|ui| {
                    ui.text_input(&mut cfg.user)
                        .w_fill()
                        .placeholder(tr("用户名"))
                        .aria_label(tr("用户名"));
                    ui.text_input(&mut cfg.password)
                        .w_fill()
                        .password()
                        .placeholder(tr("密码"))
                        .aria_label(tr("密码"));
                });
        } else {
            let cfg = &mut self.socket;
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .h(34)
                .children(|ui| {
                    ui.text_input(&mut cfg.path)
                        .prefix("Path")
                        .w_fill()
                        .aria_label("Path");
                    ui.text_input(&mut cfg.namespace)
                        .prefix("Namespace")
                        .w_fill()
                        .aria_label("Namespace");
                });
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .h(34)
                .children(|ui| {
                    ui.text_input(&mut cfg.auth)
                        .password()
                        .w_fill()
                        .placeholder(r#"Auth · {"token":"{{token}}"}"#)
                        .aria_label("Auth JSON");
                    ui.text_input(&mut cfg.headers)
                        .password()
                        .w_fill()
                        .placeholder(tr("请求头 JSON"))
                        .aria_label(tr("请求头 JSON"));
                });
        }
    }
    fn topics(&mut self, ui: &mut Ui<'_>) {
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .h(34)
            .children(|ui| {
                ui.text_input(&mut self.filter)
                    .w_fill()
                    .prefix(tr("订阅主题"))
                    .placeholder("sensors/+/status")
                    .aria_label(tr("订阅主题"));
                ui.select(&mut self.subscribe_qos, &QOS)
                    .w(100)
                    .aria_label(tr("订阅 QoS"));
                if ui
                    .button(tr("订阅"))
                    .disabled(!self.ready || self.filter.is_empty())
                    .clicked()
                {
                    self.send(Command::Subscribe {
                        topic: self.filter.clone(),
                        qos: self.subscribe_qos,
                    });
                }
                if ui
                    .button(tr("取消订阅"))
                    .disabled(!self.ready || self.filter.is_empty())
                    .clicked()
                {
                    self.send(Command::Unsubscribe(self.filter.clone()));
                }
            });
        if !self.subscriptions.is_empty() {
            let btn = ui
                .button(translated!(
                    "已订阅 {} 个主题",
                    "{} subscriptions",
                    self.subscriptions.len()
                ))
                .small()
                .ghost()
                .icon_end(I::ChevronDown)
                .response();
            ui.dropdown_menu(&btn).children(|ui| {
                for (name, qos) in &self.subscriptions {
                    if ui.menu_item(format!("{name} · QoS {qos}")).clicked() {
                        self.filter.clone_from(name);
                        self.subscribe_qos = *qos;
                    }
                }
            });
        }
    }

    pub fn render(&mut self, ui: &mut Ui<'_>, desk: &Desk, mqtt: bool) {
        self.poll(ui);
        ui.row()
            .w_fill()
            .h(36)
            .items_center()
            .gap(8)
            .children(|ui| {
                if self.worker.is_some() {
                    if self.ready {
                        ui.text(tr("已连接")).font_medium();
                    } else {
                        ui.spinner().size(16);
                    }
                    ui.text(&self.url).truncate_middle().w_fill();
                    if ui.button(tr("断开")).danger().clicked() {
                        self.stop();
                    }
                } else {
                    ui.text_input(&mut self.url)
                        .reject_multiline_paste()
                        .w_fill()
                        .aria_label(tr("连接地址"))
                        .placeholder(if mqtt {
                            "mqtt://localhost:1883 · mqtts://host:8883"
                        } else {
                            "https://host?project=demo"
                        });
                    if ui.button(tr("连接")).primary().clicked() {
                        if let Err(e) = self.start(ui, desk, mqtt) {
                            self.log(e);
                        }
                        ui.request_repaint();
                    }
                }
            });
        if self.worker.is_none() {
            self.options(ui, mqtt);
        }
        if mqtt {
            self.topics(ui);
        }
        console::message_list(ui, &mut self.messages, self.skipped);
        if self.messages.is_empty() {
            self.skipped = 0;
        }
        ui.row()
            .w_fill()
            .h(34)
            .items_center()
            .gap(8)
            .children(|ui| {
                if mqtt {
                    ui.text_input(&mut self.topic)
                        .prefix("Topic")
                        .w_fill()
                        .placeholder("sensors/01/status")
                        .aria_label(tr("发布主题"));
                    ui.select(&mut self.qos, &QOS)
                        .w(100)
                        .aria_label(tr("发布 QoS"));
                    ui.checkbox(&mut self.retain, "Retain");
                    ui.checkbox(&mut self.hex, tr("二进制 HEX"));
                } else {
                    ui.text_input(&mut self.event)
                        .prefix("Event")
                        .w_fill()
                        .placeholder("message")
                        .aria_label(tr("事件名称"));
                    ui.checkbox(&mut self.ack, "ACK");
                }
            });
        preferences::with_editor(ui, |ui| {
            ui.textarea(&mut self.data)
                .w_fill()
                .h(72)
                .mono()
                .break_anywhere()
                .aria_label(tr("待发送消息"))
                .placeholder(if self.hex {
                    tr("十六进制，如 0a 02 6f 6b")
                } else {
                    tr("输入文本或 JSON")
                });
        });
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .h(34)
            .children(|ui| {
                ui.text(tr("切换协议或返回时断开连接"))
                    .muted()
                    .text_sm()
                    .w_fill();
                let missing = if mqtt {
                    self.topic.is_empty()
                } else {
                    self.event.is_empty()
                };
                if ui
                    .button(if mqtt {
                        tr("发布")
                    } else {
                        tr("发送事件")
                    })
                    .primary()
                    .disabled(!self.ready || missing)
                    .clicked()
                {
                    if self.data.len() > native::LIMIT {
                        self.log(tr("消息超过 1 MiB").into());
                    } else if mqtt {
                        self.send(Command::Publish {
                            topic: self.topic.clone(),
                            qos: self.qos,
                            retain: self.retain,
                            hex: self.hex,
                            text: self.data.clone(),
                        });
                    } else {
                        self.send(Command::Emit {
                            event: self.event.clone(),
                            ack: self.ack,
                            data: self.data.clone(),
                        });
                    }
                }
            });
    }
}
