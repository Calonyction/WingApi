//! 可拖动的请求、响应分屏。参数只声明可见行，响应只读取有上限的预览。
use super::*;
use crate::language::tr;
use cpui::{Align, Color, IconName as I};
use model::Draft;
use wingapi_domain::{LARGE, PREVIEW_LIMIT, STREAM};

fn switch(ui: &mut Ui<'_>, second: &mut bool, labels: [&str; 2]) {
    let t = ui.theme();
    for (i, label) in labels.iter().enumerate() {
        let current = usize::from(*second) == i;
        let width = if label.chars().count() > 3 { 68 } else { 55 };
        let (_, r) = ui
            .column()
            .w(width)
            .h(28)
            .rounded(6)
            .hover(|s| s.bg(t.muted))
            .children_with_response(|ui| {
                ui.row().w_fill().h(26).center().children(|ui| {
                    ui.text(label).font_medium().text_color(if current {
                        blue(t)
                    } else {
                        t.muted_foreground
                    });
                });
                let progress =
                    ui.animate_with("underline", if current { 1. } else { 0. }, motion(SLIDE_MS));
                ui.row().w_fill().h(2).center().children(|ui| {
                    ui.row()
                        .w((width - 14) as f32 * progress)
                        .h(2)
                        .rounded(1)
                        .bg(blue(t))
                        .children(|_| {});
                });
            });
        if r.clicked() {
            *second = i == 1
        }
    }
}

pub fn request(ui: &mut Ui<'_>, doc: &mut Draft) {
    let t = ui.theme();
    let mut append = false;
    let mut jump = None;
    ui.column().fill().px(12).pb(10).children(|ui| {
        ui.row()
            .w_fill()
            .h(44)
            .items_center()
            .gap(2)
            .children(|ui| {
                switch(ui, &mut doc.preview, [tr("参数"), tr("请求预览")]);
                ui.spacer();
                if !doc.preview {
                    if doc.rows.len() > 100 {
                        if tool(ui, I::ArrowUp, tr("跳到首行")) {
                            jump = Some(0);
                        }
                        if tool(ui, I::ArrowDown, tr("跳到末行")) {
                            jump = Some(doc.rows.len() - 1);
                        }
                    }
                    append = tool(ui, I::Plus, tr("添加参数"));
                }
            });
        if doc.preview {
            ui.scroll().fill().children(|ui| {
                ui.column().p(9).w_fill().gap(10).children(|ui| {
                    match wingapi_app::preview(&doc.request()) {
                        Ok(req) => {
                            ui.text(tr("本机请求 · 预览")).muted().text_sm();
                            ui.text(req).mono().selectable().w_fill();
                        }
                        Err(e) => {
                            ui.text(e).text_color(t.danger);
                        }
                    }
                });
            });
            return;
        }
        if append {
            doc.add_param();
            jump = Some(doc.rows.len() - 1);
            doc.stale = true;
        }
        ui.row()
            .w_fill()
            .h(28)
            .rounded(5)
            .bg(t.muted)
            .pl(36)
            .pr(29)
            .items_center()
            .children(|ui| {
                ui.text(tr("参数名")).text_sm().muted().w_fill();
                ui.text(tr("参数值")).text_sm().muted().w_fill();
            });
        let mut remove = None;
        let mut focused = false;
        let list = ui.list(doc.rows.len()).fill().row_height(34).show(|ui, i| {
            let row = &mut doc.rows[i];
            ui.key(row.id, |ui| {
                ui.column().fill().children(|ui| {
                    ui.row()
                        .w_fill()
                        .h(33)
                        .px(6)
                        .gap(4)
                        .items_center()
                        .children(|ui| {
                            doc.stale |= ui
                                .checkbox(&mut row.enabled, "")
                                .aria_label(translated!(
                                    "启用参数 {}",
                                    "Enable parameter {}",
                                    i + 1
                                ))
                                .changed();
                            let input = ui
                                .text_input(&mut row.key)
                                .placeholder(tr("名称"))
                                .aria_label(translated!("参数名 {}", "Parameter name {}", i + 1))
                                .small()
                                .unframed()
                                .w_fill()
                                .response();
                            doc.stale |= input.changed();
                            focused |= remember_selection(ui, &input, &mut doc.selection);
                            ui.column().h(18).w(1).bg(t.border).children(|_| {});
                            let input = ui
                                .text_input(&mut row.value)
                                .placeholder(tr("值"))
                                .aria_label(translated!("参数值 {}", "Parameter value {}", i + 1))
                                .small()
                                .unframed()
                                .w_fill()
                                .response();
                            doc.stale |= input.changed();
                            focused |= remember_selection(ui, &input, &mut doc.selection);
                            if tool(ui, I::Minus, tr("移除参数")) {
                                remove = Some(i);
                            }
                        });
                    line(ui);
                });
            });
        });
        doc.selection.hidden = !focused;
        if let Some(idx) = remove {
            doc.rows.remove(idx);
            doc.stale = true;
        }
        if let Some(idx) = jump {
            ui.scroll_to_row(&list, idx);
        }
        let total = doc.rows.len();
        let first = ui.top_row(&list).0;
        ui.row()
            .w_fill()
            .h(24)
            .px(4)
            .gap(6)
            .items_center()
            .children(|ui| {
                ui.text(if total > 100 {
                    translated!(
                        "第 {} 行起 · 共 {total} 行",
                        "From row {} of {total}",
                        first + 1
                    )
                } else {
                    translated!(
                        "已启用 {} / {total} 项",
                        "Enabled {} / {total}",
                        doc.rows.iter().filter(|r| r.enabled).count()
                    )
                })
                .text_sm()
                .muted();
                ui.spacer();
                ui.text("Query").text_sm().text_color(dim(t));
            });
    });
}

// 离开可视区后 CPUI 会回收文本光标。只恢复仍有焦点的同一单元格，避开主动点击。
fn remember_selection(
    ui: &mut Ui<'_>,
    input: &cpui::Response,
    saved: &mut model::GridSelection,
) -> bool {
    if !input.focused() {
        return false;
    }
    if saved.hidden && saved.field == Some(input.id()) && !ui.input().pressed && !input.changed() {
        ui.select_text(input, saved.range.clone());
    } else if let Some(selection) = ui.text_selection(input) {
        saved.field = Some(input.id());
        saved.range = selection.range();
    }
    true
}

pub fn response(ui: &mut Ui<'_>, doc: &mut Draft) {
    let t = ui.theme();
    let mut copy = false;
    ui.column().fill().px(12).pb(10).children(|ui| {
        let room = ui.available_width();
        ui.row()
            .w_fill()
            .h(44)
            .gap(4)
            .items_center()
            .children(|ui| {
                switch(ui, &mut doc.details, [tr("响应体"), tr("详情")]);
                ui.spacer();
                if let Some(out) = &doc.response {
                    if doc.running() {
                        ui.text(tr("接收中")).text_sm().text_color(blue(t));
                    } else if doc.failure.is_none() {
                        ui.text(format_args!("{} OK", out.status))
                            .font_medium()
                            .text_color(t.success)
                            .text_sm();
                    }
                    if room >= 360. {
                        ui.text(format_args!("{:.1} ms", out.elapsed.as_secs_f64() * 1000.))
                            .muted()
                            .text_sm();
                    }
                } else if doc.running() {
                    ui.text(tr("等待响应")).muted().text_sm();
                } else if doc.failure.is_none() {
                    ui.text(tr("示例响应")).muted().text_sm();
                }
                if !doc.details {
                    copy = tool(ui, I::Copy, tr("复制当前预览"));
                }
            });
        if let Some(message) = &doc.failure {
            ui.text(message).text_color(t.danger);
        }
        if doc.sent.is_some() && doc.stale {
            ui.text(tr("参数已变更，下方仍为上次请求的结果。"))
                .text_sm()
                .text_color(t.warning);
        }
        if doc.details {
            details(ui, doc);
            return;
        }
        let streaming = doc.sent.as_ref().map_or(&doc.path, |r| &r.path) == STREAM;
        let generation = doc.generation;
        let preview = if doc.response.is_some() {
            doc.response.as_ref().map_or("", |out| out.preview.as_str())
        } else if doc.running() || doc.failure.is_some() {
            ""
        } else {
            doc.sample()
        };
        if copy {
            ui.copy_text(preview);
        }
        ui.key((generation, "body"), |ui| {
            code(ui, preview, room, streaming);
        });
        ui.row()
            .w_fill()
            .h(24)
            .gap(6)
            .items_center()
            .children(|ui| {
                ui.icon(if streaming { I::Zap } else { I::Braces })
                    .size(14)
                    .text_color(dim(t));
                if let Some(out) = &doc.response {
                    if out.bytes > PREVIEW_LIMIT {
                        ui.text(tr("仅预览前 16 KiB"))
                            .text_color(t.warning)
                            .text_sm();
                    } else {
                        ui.text(&out.content_type).muted().text_sm();
                    }
                    ui.spacer();
                    ui.text(bytes(out.bytes)).text_sm().muted();
                } else if doc.failure.is_none() && !doc.running() {
                    ui.text(if doc.path == LARGE {
                        tr("发送后分段读取 100 MiB")
                    } else {
                        tr("本地示例 · 尚未发送")
                    })
                    .muted()
                    .text_sm();
                }
            });
    });
}

fn details(ui: &mut Ui<'_>, doc: &Draft) {
    ui.scroll().fill().children(|ui| {
        ui.column().w_fill().px(8).gap(10).children(|ui| {
            ui.text(tr("目标")).muted().text_sm();
            ui.text(tr("127.0.0.1 · 仅限本机临时端口")).selectable();
            ui.text(tr("请求路径")).muted().text_sm();
            ui.text(doc.sent.as_ref().map_or(&doc.path, |s| &s.path))
                .mono()
                .selectable();
            line(ui);
            if let Some(r) = &doc.response {
                for (label, value) in [
                    (tr("HTTP 状态"), r.status.to_string()),
                    (tr("内容类型"), r.content_type.clone()),
                    (tr("已接收"), translated!("{} 字节", "{} bytes", r.bytes)),
                    (
                        tr("首个数据块"),
                        format!("{:.2} ms", r.first.as_secs_f64() * 1000.),
                    ),
                    (
                        tr("总耗时"),
                        format!("{:.2} ms", r.elapsed.as_secs_f64() * 1000.),
                    ),
                ] {
                    ui.row().w_fill().gap(8).children(|ui| {
                        ui.text(label).muted().w(85);
                        ui.text(value).mono();
                    });
                }
            } else {
                ui.text(tr("发送后可查看状态、耗时与实际接收字节。"))
                    .muted();
            }
        });
    });
}

pub(super) fn bytes(n: usize) -> String {
    if n >= 1 << 20 {
        format!("{:.2} MiB", n as f64 / 1048576.)
    } else if n >= 1024 {
        format!("{:.1} KiB", n as f64 / 1024.)
    } else {
        format!("{n} B")
    }
}

// 只切分有界预览中的超长行。偏移必须在 UTF-8 边界，续行不重复显示行号。
fn lines(text: &str, limit: usize) -> Vec<(usize, &str)> {
    let mut result = vec![];
    for (i, mut line) in text.lines().enumerate() {
        let mut n = i + 1;
        while line.len() > limit {
            let (part, rest) = line.split_at(line.floor_char_boundary(limit.max(4)));
            result.push((n, part));
            n = 0;
            line = rest;
        }
        result.push((n, line));
    }
    result
}

pub(super) fn code(ui: &mut Ui<'_>, text: &str, width: f32, stream: bool) {
    let t = ui.theme();
    let advance = ui.font_system().measure(cpui::Font::mono(t.font_size), "0").ceil().max(1.);
    let visible = lines(text, ((width - 55.) / advance).clamp(4., 180.) as usize);
    let list = ui.list(visible.len()).fill().row_height((t.font_size * 1.5).ceil().max(21.));
    let list = if stream { list.stick_to_end() } else { list };
    list.show(|ui, i| {
        let (n, line) = visible[i];
        ui.row().fill().items_center().gap(15).children(|ui| {
            ui.text(if n == 0 { String::new() } else { n.to_string() })
                .w(28)
                .mono()
                .text_sm()
                .text_color(dim(t))
                .text_align(Align::End);
            let pick = |day, night| Color::hex(if t.is_dark() { night } else { day });
            let (key, val) = line
                .split_once("\": ")
                .map_or(("", line), |(_, v)| line.split_at(line.len() - v.len()));
            let val_color = match val.trim_start().chars().next() {
                Some('"') => pick(0x1d691a, 0x75b18b),
                Some('0'..='9' | '-') => pick(0x58309d, 0xc28ec4),
                Some('t' | 'f' | 'n') => pick(0xa43e3a, 0xd7915c),
                _ => t.foreground,
            };
            ui.rich_text::<()>(|r| {
                if !key.is_empty() {
                    r.text(key).mono().text_color(pick(0x156686, 0x6ddad6));
                }
                r.text(val).mono().text_color(val_color);
            })
            .w_fill()
            .truncate()
            .selectable();
        });
    });
}
