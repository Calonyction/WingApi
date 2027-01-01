//! MQTT 3.1.1 与 5.0 共用控制流。协议确认、重发与保活交给 rumqttc。
use super::{
    live::{Command, Feed},
    native::{self, LIMIT, Network},
};
use crate::api::{Result, expand_protocol, id};
use rumqttc::{self as v4, Outgoing, Transport, v5};
use std::{
    collections::{BTreeMap, VecDeque},
    time::Duration,
};
use tokio::sync::mpsc;
use url::Url;

#[derive(Clone)]
pub struct Config {
    pub client_id: String,
    pub user: String,
    pub password: String,
    pub v5: bool,
    pub keep_alive: u16,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            client_id: id("wingapi")[..23].into(),
            user: String::new(),
            password: String::new(),
            v5: false,
            keep_alive: 30,
        }
    }
}

enum Client {
    V4(v4::AsyncClient),
    V5(v5::AsyncClient),
}
enum Driver {
    V4(Box<v4::EventLoop>),
    V5(Box<v5::EventLoop>),
}
enum Event {
    Connected,
    Request(u16),
    Reply(u16, bool),
    Other,
}

const QUEUE: &str = "MQTT 队列已满或主题无效";
const MAX_SUBS: usize = 32;

fn topic(raw: &str, network: &Network, filter: bool) -> Result<String> {
    let name = expand_protocol(raw, &network.vars)?;
    if name.is_empty()
        || name.len() > 1024
        || name.contains('\0')
        || !(if filter {
            v5::mqttbytes::valid_filter(&name)
        } else {
            v5::mqttbytes::valid_topic(&name)
        })
    {
        return Err("Topic 无效".into());
    }
    Ok(name)
}

impl Client {
    fn subscribe(&self, name: &str, qos: Option<u8>) -> Result<()> {
        match (self, qos) {
            (Self::V4(c), Some(q)) => c
                .try_subscribe(name, v4::qos(q).map_err(|_| "QoS")?)
                .map_err(|_| QUEUE)?,
            (Self::V5(c), Some(q)) => c
                .try_subscribe(name, v5::mqttbytes::qos(q).ok_or("QoS")?)
                .map_err(|_| QUEUE)?,
            (Self::V4(c), None) => c.try_unsubscribe(name).map_err(|_| QUEUE)?,
            (Self::V5(c), None) => c.try_unsubscribe(name).map_err(|_| QUEUE)?,
        }
        Ok(())
    }

    fn command(
        &self,
        cmd: Command,
        net: &Network,
        feed: &Feed,
        pending: &mut VecDeque<(String, Option<u8>)>,
        full: bool,
    ) -> Result<()> {
        let (name, qos) = match cmd {
            Command::Subscribe { topic: name, qos } => (topic(&name, net, true)?, Some(qos)),
            Command::Unsubscribe(name) => (topic(&name, net, true)?, None),
            Command::Publish {
                topic: name,
                qos,
                retain,
                text,
                hex,
            } => {
                let label = format!("→ PUBLISH {name} · QoS {qos}");
                let name = topic(&name, net, false)?;
                let data = expand_protocol(&text, &net.vars)?;
                if data.len() > LIMIT {
                    return Err("消息超过 1 MiB".into());
                }
                let data = if hex {
                    native::unhex(&data)?.to_vec()
                } else {
                    data.into_bytes()
                };
                if data.len() + name.len() + 16 > LIMIT {
                    return Err("MQTT 报文超过 1 MiB".into());
                }
                match self {
                    Self::V4(c) => c
                        .try_publish(name, v4::qos(qos).map_err(|_| "QoS")?, retain, data)
                        .map_err(|_| QUEUE)?,
                    Self::V5(c) => c
                        .try_publish(name, v5::mqttbytes::qos(qos).ok_or("QoS")?, retain, data)
                        .map_err(|_| QUEUE)?,
                }
                feed.log(&label, &text);
                return Ok(());
            }
            _ => return Err("MQTT 操作无效".into()),
        };
        if full && qos.is_some() {
            return Err("最多订阅 32 个主题".into());
        }
        self.subscribe(&name, qos)?;
        pending.push_back((name, qos));
        Ok(())
    }
}

fn incoming(feed: &Feed, name: &str, data: &[u8], qos: u8, retain: bool) -> Event {
    let label = format!(
        "← {name} · QoS {qos}{}",
        if retain { " · Retain" } else { "" }
    );
    match std::str::from_utf8(data) {
        Ok(s) if !s.contains('\0') => feed.log(&label, s),
        _ => feed.log(&format!("{label} · HEX"), &native::hex(data)),
    }
    Event::Other
}

impl Driver {
    async fn poll(&mut self, feed: &Feed) -> Result<Event> {
        use v4::Incoming as V4;
        use v5::Incoming as V5;
        use v5::mqttbytes::v5::{SubscribeReasonCode as Reason, UnsubAckReason};
        let out = match self {
            Self::V4(driver) => match driver.poll().await.map_err(|_| "MQTT 连接失败或已断开")?
            {
                v4::Event::Outgoing(out) => out,
                v4::Event::Incoming(pkt) => {
                    return Ok(match pkt {
                        V4::ConnAck(_) => Event::Connected,
                        V4::Publish(p) => {
                            incoming(feed, &p.topic, &p.payload, p.qos as u8, p.retain)
                        }
                        V4::SubAck(a) => Event::Reply(
                            a.pkid,
                            matches!(
                                a.return_codes.as_slice(),
                                [v4::SubscribeReasonCode::Success(_)]
                            ),
                        ),
                        V4::UnsubAck(a) => Event::Reply(a.pkid, true),
                        V4::PubAck(a) => {
                            feed.log("← PUBACK", &a.pkid.to_string());
                            Event::Other
                        }
                        V4::PubComp(a) => {
                            feed.log("← PUBCOMP", &a.pkid.to_string());
                            Event::Other
                        }
                        _ => Event::Other,
                    });
                }
            },
            Self::V5(driver) => match driver.poll().await.map_err(|_| "MQTT 5 连接失败或已断开")?
            {
                v5::Event::Outgoing(out) => out,
                v5::Event::Incoming(pkt) => {
                    return Ok(match pkt {
                        V5::ConnAck(_) => Event::Connected,
                        V5::Publish(p) => incoming(
                            feed,
                            std::str::from_utf8(&p.topic).unwrap_or("?"),
                            &p.payload,
                            p.qos as u8,
                            p.retain,
                        ),
                        V5::SubAck(a) => Event::Reply(
                            a.pkid,
                            matches!(a.return_codes.as_slice(), [Reason::Success(_)]),
                        ),
                        V5::UnsubAck(a) => Event::Reply(
                            a.pkid,
                            matches!(
                                a.reasons.as_slice(),
                                [UnsubAckReason::Success | UnsubAckReason::NoSubscriptionExisted]
                            ),
                        ),
                        V5::PubAck(a) => {
                            feed.log("← PUBACK", &format!("{} {:?}", a.pkid, a.reason));
                            Event::Other
                        }
                        V5::PubRec(a) => {
                            feed.log("← PUBREC", &format!("{} {:?}", a.pkid, a.reason));
                            Event::Other
                        }
                        V5::PubComp(a) => {
                            feed.log("← PUBCOMP", &format!("{} {:?}", a.pkid, a.reason));
                            Event::Other
                        }
                        V5::Disconnect(_) => return Err("MQTT 5 连接已关闭".into()),
                        _ => Event::Other,
                    });
                }
            },
        };
        Ok(match out {
            Outgoing::Subscribe(id) | Outgoing::Unsubscribe(id) => Event::Request(id),
            _ => Event::Other,
        })
    }
}

pub(super) async fn session(
    url: &Url,
    cfg: &Config,
    net: &Network,
    commands: &mut mpsc::Receiver<Command>,
    feed: &Feed,
    subscriptions: &mut BTreeMap<String, u8>,
) -> Result<String> {
    let secure = match url.scheme() {
        "mqtt" => false,
        "mqtts" => true,
        _ => return Ok("请输入 mqtt:// 或 mqtts:// 地址".into()),
    };
    if !matches!(url.path(), "" | "/") || url.query().is_some() {
        return Ok("MQTT 地址只接受主机和端口".into());
    }
    let host = url.host_str().ok_or("缺少主机")?;
    let port = url.port().unwrap_or(if secure { 8883 } else { 1883 });
    let dest = Url::parse(&format!(
        "{}://{host}:{port}",
        if secure { "https" } else { "http" }
    ))
    .map_err(|_| "MQTT 地址无效")?;
    if let Some(proxy) = &net.proxy
        && proxy.endpoint(&dest)?.is_some()
    {
        return Ok("MQTT 不支持当前代理，请切换到直连".into());
    }
    let host = dest.host_str().unwrap().trim_matches(['[', ']']);
    let transport = if secure {
        let tls = native::tls_config(&dest, false, net.certs.clone()).await?;
        Transport::tls_with_config(v4::TlsConfiguration::Rustls(tls))
    } else {
        Transport::tcp()
    };
    let client_id = expand_protocol(&cfg.client_id, &net.vars)?;
    let user = expand_protocol(&cfg.user, &net.vars)?;
    let password = expand_protocol(&cfg.password, &net.vars)?;
    if client_id.is_empty()
        || cfg.keep_alive < 5
        || (user.is_empty() && !password.is_empty())
        || [&client_id, &user, &password]
            .iter()
            .any(|s| s.len() > 65535 || s.contains('\0'))
    {
        return Ok("请检查 Client ID、账号和保活间隔（至少 5 秒）".into());
    }
    let keep = Duration::from_secs(cfg.keep_alive.into());
    let (client, mut driver) = if cfg.v5 {
        let mut o = v5::MqttOptions::new(client_id, host, port);
        o.set_keep_alive(keep)
            .set_transport(transport)
            .set_outgoing_inflight_upper_limit(16)
            .set_max_packet_size(Some(LIMIT as u32));
        if !user.is_empty() {
            o.set_credentials(user, password);
        }
        let (c, d) = v5::AsyncClient::new(o, MAX_SUBS);
        (Client::V5(c), Driver::V5(Box::new(d)))
    } else {
        let mut o = v4::MqttOptions::new(client_id, host, port);
        o.set_keep_alive(keep)
            .set_transport(transport)
            .set_inflight(16)
            .set_max_packet_size(LIMIT, LIMIT);
        if !user.is_empty() {
            o.set_credentials(user, password);
        }
        let (c, d) = v4::AsyncClient::new(o, MAX_SUBS);
        (Client::V4(c), Driver::V4(Box::new(d)))
    };
    if !matches!(driver.poll(feed).await?, Event::Connected) {
        return Err("MQTT 握手失败".into());
    }
    let mut pending = VecDeque::new();
    let mut inflight = BTreeMap::new();
    // 服务端确认前保留原订阅，重连过程中再次掉线也能继续恢复。
    for (name, &qos) in subscriptions.iter() {
        client.subscribe(name, Some(qos))?;
        pending.push_back((name.clone(), Some(qos)));
    }
    feed.connected(if cfg.v5 { "MQTT 5.0" } else { "MQTT 3.1.1" });
    loop {
        // 收到界面指令时保留正在进行的网络读写，避免取消半包或重发。
        let poll = driver.poll(feed);
        tokio::pin!(poll);
        let event = loop {
            let cmd = tokio::select! {
                result = &mut poll => break result?,
                cmd = commands.recv() => cmd,
            };
            let Some(cmd) = cmd else {
                return Ok("已断开".into());
            };
            let unconfirmed = pending.len() + inflight.len();
            let full = subscriptions.len() + unconfirmed >= MAX_SUBS;
            if unconfirmed >= MAX_SUBS && !matches!(cmd, Command::Publish { .. }) {
                feed.log("×", QUEUE);
            } else if let Err(e) = client.command(cmd, net, feed, &mut pending, full) {
                feed.log("×", &e);
            }
        };
        match event {
            Event::Request(id) => {
                if let Some(op) = pending.pop_front() {
                    inflight.insert(id, op);
                }
            }
            Event::Reply(id, ok) => {
                if let Some((name, qos)) = inflight.remove(&id) {
                    if !ok {
                        if qos.is_some() {
                            subscriptions.remove(&name);
                            feed.subscriptions(subscriptions);
                        }
                        feed.log("× MQTT ACK", &name);
                    } else {
                        if let Some(q) = qos {
                            feed.log("← SUBACK", &name);
                            subscriptions.insert(name, q);
                        } else {
                            feed.log("← UNSUBACK", &name);
                            subscriptions.remove(&name);
                        }
                        feed.subscriptions(subscriptions);
                    }
                }
            }
            _ => {}
        }
    }
}
