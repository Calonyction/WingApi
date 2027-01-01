use super::*;
use cpui::Rect;

pub(super) const TAB_INDEX: usize = 7;

fn duration(us: u64) -> String {
    match us {
        0 => "< 1 µs".into(),
        1..1000 => format!("{us} µs"),
        _ => format!("{:.2} ms", us as f64 / 1000.),
    }
}

pub(super) fn show(ui: &mut Ui<'_>, r: &Response, pending: bool) {
    let t = ui.theme();
    let compact = ui.window_size().1 < 640.;
    let times = r.timing;
    let total = times.total_us();
    ui.row()
        .w_fill()
        .items_center()
        .gap(12)
        .h(if compact { 24 } else { 32 })
        .children(|ui| {
            ui.text(r.status.to_string())
                .text_color(if r.status < 400 { t.success } else { t.danger })
                .font_semibold();
            if ui.available_width() > 335. {
                ui.text(&r.protocol).text_sm().muted();
            }
            ui.text(panels::bytes(r.bytes as usize)).text_sm().muted();
            ui.spacer();
            if pending {
                ui.text(tr("接收中")).text_sm().muted();
            } else {
                if ui.available_width() > 300. {
                    ui.text(tr("总耗时")).text_sm().muted();
                }
                ui.text(duration(total)).font_semibold();
            }
        });
    line(ui);
    ui.scroll().fill().children(|ui| {
        let mut offset = 0;
        let mut row = |name: &str, value: Option<u64>, color: Color| {
            let start = offset;
            offset += value.unwrap_or_default();
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .h(if compact { 21 } else { 29 })
                .children(|ui| {
                    ui.text(name).w(if english() { 100 } else { 78 }).text_sm();
                    ui.canvas(Sizing::FILL, 8).pointer_events_none().paint(|p| {
                        let (w, h) = p.size();
                        if w <= 2. {
                            return;
                        }
                        p.rounded(Rect::new(0., 0., w, h), 3., t.muted);
                        if value.is_some() {
                            let scale = w / total.max(1) as f32;
                            let x = (start as f32 * scale).min(w - 2.);
                            let end = (offset as f32 * scale).min(w);
                            p.rounded(Rect::new(x, 0., (end - x).max(2.), h), 3., color);
                        }
                    });
                    ui.row().w(94).items_center().children(|ui| {
                        ui.spacer();
                        if let Some(us) = value {
                            ui.text(duration(us)).mono().text_sm();
                        } else {
                            ui.text(tr("已复用")).muted().text_sm();
                        }
                    });
                });
        };
        if r.redirects > 0 {
            row(
                &format!("{} × {}", tr("重定向"), r.redirects),
                Some(times.redirect_us),
                t.warning,
            );
        }
        row(tr("请求准备"), Some(times.prepare_us), t.muted_foreground);
        if times.dns_us.is_some() {
            row(tr("DNS 解析"), times.dns_us, Color::hex(0x8b77d5));
        }
        let connection = if times.connect_us.is_none() {
            tr("连接")
        } else if times.https {
            "TCP + TLS"
        } else {
            tr("建立连接")
        };
        row(connection, times.connect_us, Color::hex(0x458ada));
        row(tr("发送与等待"), Some(times.wait_us), t.accent);
        row(tr("接收正文"), Some(times.body_us), t.success);
    });
}
