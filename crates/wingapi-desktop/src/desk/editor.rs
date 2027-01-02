use super::*;
use cpui::{Color, Font, Sizing};
use trace::{Hover, Input};

mod console;
pub(super) use console::Console;
mod timing;
pub(super) mod body;

fn json_colors(t: cpui::Theme) -> [Color; 4] {
    let pick = |day, night| Color::hex(if t.is_dark() { night } else { day });
    [
        pick(0xc41a16, 0xff9388),
        pick(0x0451b5, 0x82baff),
        pick(0x098658, 0x80d6a4),
        pick(0x7626a8, 0xd4a4ff),
    ]
}

fn json_comment(t: cpui::Theme) -> Color {
    Color::hex(if t.is_dark() { 0x89a7c8 } else { 0x6685a6 })
}

// 按原文的 UTF-8 字节范围着色，编辑中的不完整 JSON 也能显示高亮。
pub(super) fn json_highlights<'a>(
    body: &'a str,
    t: cpui::Theme,
    block: &'a mut bool,
) -> impl Iterator<Item = (std::ops::Range<usize>, Color)> + 'a {
    let [key, string, number, literal] = json_colors(t);
    jsonc::tokens(body, block).filter_map(move |token| {
        let color = if token.comment {
            json_comment(t)
        } else {
            match token.text.as_bytes()[0] {
                b'"' if body[token.end()..].trim_start().starts_with(':') => key,
                b'"' => string,
                b'-' | b'0'..=b'9' => number,
                _ if matches!(token.text, "true" | "false" | "null") => literal,
                _ => return None,
            }
        };
        Some((token.start..token.end(), color))
    })
}

fn paint_json_line(
    p: &mut cpui::Painter<'_>,
    line: &str,
    gutter: f32,
    left: f32,
    y: f32,
    block: &mut bool,
    mut hover: Option<&mut Hover>,
) {
    let t = *p.theme();
    let font = Font::mono(t.font_size);
    let mut x = gutter - left;
    let mut start = 0;
    let tail = line.len()..line.len();
    let mut marks = json_highlights(line, t, block);
    for (range, color) in marks.by_ref().chain([(tail, t.foreground)]) {
        for (part, ink) in [
            (&line[start..range.start], t.foreground),
            (&line[range.clone()], color),
        ] {
            if part.is_empty() {
                continue;
            }
            if part.contains("{{")
                && ink != json_comment(t)
                && let Some(h) = hover.as_deref_mut()
            {
                x += h.paint(p, part, font, (x, y), ink);
                continue;
            }
            let width = p.measure(font, part);
            if x + width > gutter {
                p.text(font, (x, y), part, ink);
            }
            x += width;
            if x >= p.size().0 {
                // 右侧不可见的块注释仍会影响下一行。
                if line.contains("/*") {
                    marks.for_each(drop);
                }
                return;
            }
        }
        start = range.end;
    }
}

// CPUI 的默认编辑菜单会继承输入框的透明字色，在外层主题下显示同样的操作。
pub(super) fn json_edit_menu(ui: &mut Ui<'_>, input: &cpui::Response, body: &str, read_only: bool) {
    edit_menu(ui, input, body, read_only, None);
}
fn edit_menu(
    ui: &mut Ui<'_>,
    input: &cpui::Response,
    body: &str,
    read_only: bool,
    index: Option<&mut body::Index>,
) {
    let action = ui.context_menu(input).children(|ui| {
        if let Some(index) = index
            && let Some(pointer) = &index.pointer
        {
            body::actions(ui, pointer, &mut index.action);
            ui.menu_separator();
        }
        let selection = ui.text_selection(input)?.range();
        let l = ui.locale();
        for (label, key, disabled) in [
            (l.cut, 'x', selection.is_empty()),
            (l.copy, 'c', selection.is_empty()),
            (l.paste, 'v', false),
            (l.select_all, 'a', selection == (0..body.len())),
        ] {
            if read_only && matches!(key, 'x' | 'v') {
                continue;
            }
            if key == 'a' {
                ui.menu_separator();
            }
            if ui
                .menu_item(label)
                .shortcut(Shortcut::command(key))
                .disabled(disabled)
                .clicked()
            {
                return Some((key, selection));
            }
        }
        None
    });
    if let Some(Some((key, selection))) = action {
        ui.focus(input);
        match key {
            'x' | 'c' => {
                ui.copy_text(&body[selection.clone()]);
                if key == 'x' {
                    ui.replace_text(input, selection, "");
                }
            }
            'v' => {
                if let Some(text) = ui.clipboard_text() {
                    ui.replace_text(input, selection, &text);
                }
            }
            'a' => ui.select_text(input, 0..body.len()),
            _ => unreachable!(),
        }
    }
}

pub(super) fn json_editor(ui: &mut Ui<'_>, body: &mut String, hover: Option<&mut Hover>) -> bool {
    let label = hover.is_some().then(|| tr("请求正文"));
    preferences::with_editor(ui, |ui| indexed_editor(ui, body, hover, None, label))
}

pub(super) fn mock_json_editor(ui: &mut Ui<'_>, body: &mut String) -> bool {
    // 静态 Mock 中的变量按原文返回，不做变量解析或补全。
    preferences::with_editor(ui, |ui| {
        indexed_editor(ui, body, None, None, Some(tr("Mock 响应正文")))
    })
}

fn indexed_editor(
    ui: &mut Ui<'_>,
    body: &mut String,
    mut hover: Option<&mut Hover>,
    mut view: Option<(&mut body::Index, Option<&Value>)>,
    edit_label: Option<&str>,
) -> bool {
    let read_only = edit_label.is_none();
    let t = ui.theme();
    let font = Font::mono(t.font_size);
    let metrics = ui.font_system().metrics(font);
    let height = metrics.ascent + metrics.descent;
    // 行距和滚动取整与 CPUI 多行输入框保持一致。
    let step = (t.font_size * 1.5).max(height.ceil()).round();
    let digits = view
        .as_ref()
        .map_or_else(
            || body.matches('\n').count() + 1,
            |(idx, _)| idx.lines.len().max(1),
        )
        .ilog10()
        + 1;
    let gutter = t.font_size + ui.font_system().measure(font, "0") * digits.max(3) as f32;
    let composing = !read_only && !ui.input().preedit.is_empty();
    let mut field = t;
    if !composing {
        field.foreground = t.foreground.alpha(0.);
    }
    ui.stack()
        .fill()
        .p(7)
        .bordered()
        .rounded(t.radius)
        .focus_within(|s| s.border(1, t.accent))
        .children(|ui| {
            // 原生输入框处理选区、光标和输入法，绘制层只负责字色和行号。
            let input = ui.row().fill().pl(gutter).children(|ui| {
                ui.with_theme(field, |ui| {
                    let field = ui
                        .textarea(body)
                        .mono()
                        .no_wrap()
                        .unframed()
                        .w_fill()
                        .h_fill();
                    if let Some(label) = edit_label {
                        field
                            .aria_label(label)
                            .placeholder(if hover.is_some() { tr("输入请求正文") } else { "{}" })
                            .response()
                    } else {
                        field
                            .read_only()
                            .aria_label(translated!("JSON 响应正文", "JSON response body"))
                            .response()
                    }
                })
            });
            if let Some((idx, root)) = &mut view {
                idx.select(ui, &input);
                if input.secondary_clicked()
                    && let Some((_, y)) = ui.pointer()
                {
                    let mut line =
                        ((y - input.rect().y + ui.scroll_offset(&input)) / step) as usize;
                    idx.pointer = root.and_then(|v| body::at_line(v, &mut line));
                }
                edit_menu(ui, &input, body, true, Some(idx));
            } else {
                json_edit_menu(ui, &input, body, read_only);
            }
            if let Some(trace) = hover.as_deref_mut() {
                trace.complete(ui, input, body);
                if body.contains("{{") {
                    trace.begin(ui, input, gutter);
                }
            }
            let scale = ui.scale_factor();
            let snap = |v: f32| (v * scale).round() / scale;
            let left = snap(ui.scroll_offset_x(&input));
            let top = snap(ui.scroll_offset(&input));
            let first = (top / step) as usize;
            let y = |i: usize| i as f32 * step - top + (height.ceil() - height) / 2.;
            ui.canvas(Sizing::FILL, Sizing::FILL)
                .pointer_events_none()
                .paint(|p| {
                    let (_, h) = p.size();
                    let mut count = 0;
                    let mut block = false;
                    let (offset, start) = view.as_ref().map_or((0, 0), |(idx, _)| {
                        (
                            idx.lines.get(first).copied().unwrap_or(body.len() as u32) as usize,
                            first,
                        )
                    });
                    for (i, line) in body[offset..].split('\n').enumerate() {
                        let i = i + start;
                        if i < first {
                            if block || line.contains("/*") {
                                jsonc::tokens(line, &mut block).for_each(drop);
                            }
                            continue;
                        }
                        if y(i) >= h {
                            break;
                        }
                        count += 1;
                        if !composing && !line.is_empty() {
                            paint_json_line(
                                p,
                                line,
                                gutter,
                                left,
                                y(i),
                                &mut block,
                                hover.as_deref_mut(),
                            );
                        }
                    }
                    p.rect(cpui::Rect::new(0., 0., gutter, h), t.surface);
                    for i in first..first + count {
                        let number = (i + 1).to_string();
                        let x = gutter - t.font_size - p.measure(font, &number);
                        p.text(font, (x, y(i)), number, t.muted_foreground);
                    }
                });
            input.changed()
        })
}

fn tab_theme(mut t: cpui::Theme) -> cpui::Theme {
    t.secondary = selected(t);
    t.secondary_foreground = blue(t);
    t.foreground = t.muted_foreground;
    t.control_height_sm = TAB;
    t.radius_sm = 6.;
    t
}
pub(super) fn tabs(ui: &mut Ui<'_>, index: &mut usize, names: &[&str], n: usize) {
    ui.with_theme(tab_theme(ui.theme()), |ui| {
        for (i, label) in names.iter().take(n).enumerate() {
            let button = ui.button(*label).small();
            let button = if *label == tr("正文") {
                button.aria_label(if i == 0 {
                    tr("响应正文")
                } else {
                    tr("请求正文")
                })
            } else {
                button
            };
            let button = if i == *index { button } else { button.ghost() };
            if button.clicked() {
                *index = i
            }
        }
    });
    if names.len() > n {
        let label = if *index >= n && *index < names.len() {
            names[*index]
        } else {
            tr("更多")
        };
        let b = ui
            .button(label)
            .small()
            .ghost()
            .icon_end(I::ChevronDown)
            .response();
        ui.dropdown_menu(&b).children(|ui| {
            for (i, name) in names.iter().enumerate().skip(n) {
                if ui.menu_item(*name).checked(i == *index).clicked() {
                    *index = i
                }
            }
        });
    }
}
pub(super) fn choose(ui: &mut Ui<'_>, value: &mut String, choices: &[(&str, &str)]) -> bool {
    let mut changed = false;
    let name = choices
        .iter()
        .find(|(v, _)| *v == value)
        .map_or(value.as_str(), |(_, label)| *label);
    let b = ui
        .button(name)
        .small()
        .ghost()
        .icon_end(I::ChevronDown)
        .response();
    ui.dropdown_menu(&b).children(|ui| {
        for (v, label) in choices {
            if ui.menu_item(*label).checked(*value == *v).clicked() && *value != *v {
                *value = v.to_string();
                changed = true
            }
        }
    });
    changed
}
fn field_type(ui: &mut Ui<'_>, kind: &str, multipart: bool, row: usize) -> Option<&'static str> {
    let choices = [
        ("string", tr("文本"), tr("文本 · string")),
        ("integer", tr("整数"), tr("整数 · integer")),
        ("number", tr("数字"), tr("数字 · number")),
        ("boolean", tr("布尔"), tr("布尔 · boolean")),
        ("array", tr("数组"), tr("数组 · array")),
        ("object", tr("对象"), tr("对象 · object")),
        ("file", tr("文件"), tr("文件 · file")),
    ];
    let kind = match kind {
        "" | "text" => "string",
        other => other,
    };
    let label = choices
        .iter()
        .find(|(k, _, _)| *k == kind)
        .map_or(kind, |(_, label, _)| label);
    let btn = ui
        .button(label)
        .w(if english() { 78 } else { 68 })
        .small()
        .ghost()
        .icon_end(I::ChevronDown)
        .aria_label(translated!("参数类型 {}", "Parameter type {}", row + 1))
        .tooltip(kind)
        .response();
    let mut next = None;
    ui.dropdown_menu(&btn).children(|ui| {
        for (key, _, title) in choices {
            if key == "file" && !multipart {
                continue;
            }
            if ui.menu_item(title).checked(key == kind).clicked() && key != kind {
                next = Some(key)
            }
        }
    });
    next
}

pub(super) fn auth_form(ui: &mut Ui<'_>, a: &mut Auth, hover: &mut Hover) -> bool {
    let mut dirty = false;
    if choose(
        ui,
        &mut a.kind,
        &[
            ("", tr("继承 Collection 或目录")),
            ("none", tr("无认证")),
            ("basic", "Basic Auth"),
            ("bearer", "Bearer Token"),
            ("apikey", "API Key"),
        ],
    ) {
        a.name.clear();
        a.value.clear();
        a.location = "header".into();
        dirty = true
    }
    if a.kind == "apikey" {
        dirty |= choose(
            ui,
            &mut a.location,
            &[
                ("header", "Header"),
                ("query", "Query"),
                ("cookie", "Cookie"),
            ],
        )
    }
    if matches!(a.kind.as_str(), "basic" | "apikey") {
        let hint = if a.kind == "basic" {
            tr("用户名")
        } else {
            "Key"
        };
        dirty |= hover
            .input(ui, &mut a.name, Input::Auth(false), tr("认证名称"), hint)
            .changed();
    }
    if !matches!(a.kind.as_str(), "" | "none") {
        dirty |= hover
            .input(
                ui,
                &mut a.value,
                Input::Auth(true),
                tr("认证值"),
                tr("密码、令牌或 {{变量}}"),
            )
            .changed();
    }
    dirty
}

fn paths(ui: &mut Ui<'_>, h: &mut Http, open: &mut bool, dirty: &mut bool, hover: &mut Hover) {
    let mut remove = None;
    let mut rename = None;
    let mut add = false;
    ui.row()
        .w_fill()
        .h(30)
        .items_center()
        .px(3)
        .gap(4)
        .children(|ui| {
            if ui
                .button(tr("路径参数"))
                .small()
                .ghost()
                .icon(if *open {
                    I::ChevronDown
                } else {
                    I::ChevronRight
                })
                .clicked()
            {
                *open = !*open;
            }
            ui.text(h.params.len().to_string()).text_sm().muted();
            ui.spacer();
            if ui
                .button(tr("添加路径参数"))
                .small()
                .ghost()
                .icon(I::Plus)
                .clicked()
            {
                *open = true;
                add = true;
            }
        });
    if *open {
        if h.params.is_empty() {
            ui.text(tr("路径参数  /users/{id}")).text_sm().muted();
        } else {
            let max = if ui.window_size().1 < 680. { 1 } else { 3 };
            ui.scroll()
                .w_fill()
                .h((34 * h.params.len().min(max)) as f32)
                .children(|ui| {
                    for (i, (k, v)) in h.params.iter_mut().enumerate() {
                        let mut key = k.clone();
                        ui.row()
                            .w_fill()
                            .h(34)
                            .gap(5)
                            .items_center()
                            .children(|ui| {
                                if ui
                                    .text_input(&mut key)
                                    .w_fill()
                                    .small()
                                    .aria_label(tr("路径参数名"))
                                    .changed()
                                {
                                    rename = Some((k.clone(), key))
                                }
                                let kind = h.param_types.get(k).map_or("", String::as_str);
                                if let Some(next) = field_type(ui, kind, false, i) {
                                    h.param_types.insert(k.clone(), next.into());
                                    *dirty = true;
                                }
                                *dirty |= hover
                                    .input(ui, v, Input::Param(false), tr("路径参数值"), "")
                                    .changed();
                                if tool(ui, I::Minus, tr("删除参数")) {
                                    remove = Some(k.clone())
                                }
                            });
                    }
                });
        }
    }
    if add {
        h.params.entry(String::new()).or_default();
        *dirty = true
    }
    if let Some(key) = remove {
        h.params.remove(&key);
        h.param_types.remove(&key);
        *dirty = true
    }
    if let Some((k, new)) = rename
        && !h.params.contains_key(&new)
        && let Some(v) = h.params.remove(&k)
    {
        if let Some(kind) = h.param_types.remove(&k) {
            h.param_types.insert(new.clone(), kind);
        }
        h.params.insert(new, v);
        *dirty = true
    }

    line(ui);
}

fn fields(
    ui: &mut Ui<'_>,
    hover: &mut Hover,
    rows: &mut Vec<Field>,
    dirty: &mut bool,
    upload: &mut Option<Option<usize>>,
    multipart: bool,
    label: &str,
) {
    let t = ui.theme();
    // CPUI 的复选框即使没有标签，也会保留右侧的文字间距。
    let checkbox_gap = 8.;
    let required_width = if english() { 52 } else { 32 };
    ui.row()
        .w_fill()
        .h(34)
        .items_center()
        .gap(5)
        .px(3)
        .children(|ui| {
            ui.text(format!("{label}  ·  {}", rows.len()))
                .text_sm()
                .muted();
            ui.spacer();
            if ui
                .button(tr("添加"))
                .small()
                .ghost()
                .icon(I::Plus)
                .clicked()
            {
                rows.push(Field::new("", ""));
                *dirty = true
            }
        });
    ui.row()
        .w_fill()
        .h(26)
        .px(3)
        .gap(5)
        .items_center()
        .font_medium()
        .bg(t.muted)
        .children(|ui| {
            ui.row().w(t.font_size + 2. + checkbox_gap).children(|_| {});
            ui.text(tr("参数名")).w_fill().text_sm().muted();
            ui.column()
                .w(if english() { 78 } else { 68 })
                .center()
                .children(|ui| {
                    ui.text(tr("类型")).text_sm().muted();
                });
            ui.text(tr("参数值")).w_fill().text_sm().muted();
            ui.text(tr("必填"))
                .w(required_width)
                .text_align(cpui::Align::Center)
                .text_sm()
                .muted();
            ui.row().w(24).children(|_| {});
        });
    line(ui);
    let mut remove = None;
    ui.list(rows.len() + 1).fill().row_height(34).show(|ui, i| {
        let mut extra = Field::new("", "");
        let mut changed = false;
        let last = i == rows.len();
        let f = rows.get_mut(i).unwrap_or(&mut extra);
        ui.column().fill().children(|ui| {
            ui.row()
                .w_fill()
                .h(33)
                .items_center()
                .gap(5)
                .px(3)
                .children(|ui| {
                    changed |= ui
                        .checkbox(&mut f.enabled, "")
                        .aria_label(translated!("启用参数 {}", "Enable parameter {}", i + 1))
                        .changed();
                    let hint = if f.required {
                        tr("名称 *")
                    } else {
                        tr("名称")
                    };
                    changed |= hover
                        .input(
                            ui,
                            &mut f.name,
                            Input::Cell(false),
                            translated!("参数名 {}", "Parameter name {}", i + 1),
                            hint,
                        )
                        .changed();
                    if let Some(next) = field_type(ui, &f.kind, multipart, i) {
                        // 文件路径和普通文本不可互转，避免把本机路径当作参数传出。
                        if f.kind == "file" || next == "file" {
                            f.value.clear();
                        }
                        f.kind = next.into();
                        changed = true;
                    }
                    if f.kind == "file" {
                        let file = Path::new(&f.value).file_name().and_then(|n| n.to_str());
                        if ui
                            .button(file.unwrap_or(tr("选择文件")))
                            .w_fill()
                            .small()
                            .outline()
                            .icon(I::Folder)
                            .aria_label(translated!("选择文件 {}", "Choose file {}", i + 1))
                            .tooltip(if multipart {
                                file.unwrap_or(tr("支持多选，同名文件分行上传"))
                            } else {
                                tr("文件需要切换到 form-data")
                            })
                            .disabled(!multipart)
                            .clicked()
                        {
                            *upload = Some(Some(i));
                        }
                    } else {
                        let hint = match f.kind.as_str() {
                            "integer" => "123",
                            "number" => "12.34",
                            "boolean" => "true / false",
                            "array" => "[1, 2]",
                            "object" => "{…}",
                            _ => tr("值"),
                        };
                        changed |= hover
                            .input(
                                ui,
                                &mut f.value,
                                Input::Cell(secret(&f.name)),
                                translated!("参数值 {}", "Parameter value {}", i + 1),
                                hint,
                            )
                            .changed();
                    }
                    ui.row()
                        .w(required_width)
                        .pl(checkbox_gap)
                        .center()
                        .children(|ui| {
                            changed |= ui
                                .checkbox(&mut f.required, "")
                                .aria_label(translated!(
                                    "必填参数 {}",
                                    "Required parameter {}",
                                    i + 1
                                ))
                                .changed();
                        });
                    if last {
                        ui.row().w(24).center().children(|ui| {
                            ui.icon(I::Plus).size(14).text_color(dim(t));
                        });
                    } else if tool(ui, I::Minus, tr("删除")) {
                        remove = Some(i)
                    }
                });
            line(ui);
        });
        if changed {
            if last {
                rows.push(extra)
            }
            *dirty = true
        }
    });
    if let Some(i) = remove {
        rows.remove(i);
        *dirty = true
    }
}

impl Desk {
    pub(super) fn find_content(&mut self, ui: &mut Ui<'_>) {
        use shortcuts::Scope;
        let focus = self
            .git
            .filter
            .filter(|_| self.git.focus == Scope::Filter)
            .unwrap_or(self.git.focus);
        if self.git.filter != Some(focus) {
            self.git.close_filter();
        }
        match focus {
            Scope::Sidebar => self.focus = true,
            Scope::Response => {
                self.focus_response = true;
            }
            Scope::Message => {}
            _ => {
                self.git.filter = Some(focus);
                self.git.focus_filter = true;
                ui.clear_focus();
            }
        }
    }

    pub(super) fn request(&mut self, ui: &mut Ui<'_>) {
        let mut jump = None;
        let mut upload = None;
        ui.column().fill().px(11).pb(10).children(|ui| {
            let room = ui.available_width();
            ui.row()
                .w_fill()
                .h(43)
                .items_center()
                .gap(2)
                .children(|ui| {
                    let p = self.page();
                    if matches!(p.panel, 9 | 10) {
                        p.after = p.panel == 10;
                    }
                    let mut indices = [0, 1, 2, 3, if p.after { 10 } else { 9 }, docs::TAB, 4, 7, 8];
                    let mut names = [
                        tr("参数"), tr("请求头"), tr("正文"), tr("认证"), tr("脚本"),
                        tr("文档"), "Cookie", tr("设置"), tr("预览"),
                    ];
                    let full = if english() { 462. } else { 380. };
                    let tab_room = if room < full + 57. { room - 18. } else { room - 57. };
                    let visible = if tab_room >= full {
                        7
                    } else if tab_room >= if english() { 382. } else { 318. } {
                        6
                    } else if tab_room >= if english() { 320. } else { 269. } {
                        5
                    } else {
                        4
                    };
                    // 窄窗口保留文档入口，剩余标签仍按原顺序排在更多菜单中。
                    if visible < 6 {
                        indices[visible - 1..6].rotate_right(1);
                        names[visible - 1..6].rotate_right(1);
                    }
                    let mut tab = indices.iter().position(|i| *i == p.panel).unwrap_or(usize::MAX);
                    let mut theme = ui.theme();
                    if room < full + 57. {
                        theme.spacing = 4.;
                    }
                    ui.with_theme(theme, |ui| tabs(ui, &mut tab, &names, visible));
                    let mut next = indices.get(tab).copied().unwrap_or(p.panel);
                    ui.with_theme(tab_theme(theme), |ui| {
                        let button = ui.button("Mock").small().aria_label(tr("接口 Mock"));
                        let button = if p.panel == mock::TAB { button } else { button.ghost() };
                        if button.clicked() { next = mock::TAB; }
                    });
                    if p.panel != next {
                        if p.panel == docs::TAB && !p.doc_dirty() {p.doc=None;}
                        p.panel=next;
                        ui.request_repaint();
                    }
                    if p.panel != 8 && tab_room >= if english() { 610. } else { 484. } {
                        ui.spacer();
                        variables::badge(ui, variables::Storage::Shared);
                    }
                });
            let section = self.current().panel;
            if section == mock::TAB {
                ui.key("mock-editor", |ui| self.mock_editor(ui));
                return;
            }
            if section == docs::TAB {
                ui.key("api-docs", |ui| self.doc_editor(ui));
                return;
            }
            self.git.filter_bar(ui, shortcuts::Scope::Request);
            if self.git.filter == Some(shortcuts::Scope::Request) && !self.git.query.is_empty() {
                let h = &self.current().item.request;
                let q = self.git.query.to_lowercase();
                let mut lines = vec![h.path.clone()];
                match section {
                    0 | 1 | 4 => {
                        let fields = match section {
                            1 => &h.headers,
                            4 => &h.cookies,
                            _ => &h.query,
                        };
                        lines.extend(fields.iter().map(|f| format!("{} = {}", f.name, f.value)));
                    }
                    2 => {
                        lines.extend(h.body.lines().map(str::to_owned));
                        lines.extend(h.parts.iter().map(|f| format!("{} = {}", f.name, f.value)));
                    }
                    3 => lines.push(h.auth.kind.clone()),
                    8 => {
                        if let Ok(p) = self.plan() {
                            lines.extend(p.preview().lines().map(str::to_owned))
                        }
                    }
                    9 | 10 => {
                        let hooks = &self.current().item.hooks;
                        let steps = if section == 9 {
                            &hooks.before
                        } else {
                            &hooks.after
                        };
                        lines.extend(steps.iter().map(|s| s.name.clone()));
                    }
                    _ => lines.push(h.method.clone()),
                }
                lines.retain(|line| line.to_lowercase().contains(&q));
                if lines.is_empty() {
                    ui.text(tr("无匹配内容")).muted();
                } else {
                    panels::code(ui, &lines.join("\n"), room, false);
                }
                return;
            }
            ui.key(("panel", section), |ui| {
                if section == 9 || section == 10 {
                    self.step_view(ui, section == 10);
                    return;
                }
                if section == 8 {
                    if !self.local_mock && wingapi_app::hooks::pipeline(&self.ws.manifest, &self.current().item).active() {
                        ui.text(tr("前置操作仅在明确运行后计算，本次不发送。"))
                            .text_sm()
                            .muted();
                        if ui.button(tr("运行前置并预览")).icon(I::Play).clicked() {
                            let r = self.prepare_steps(ui, None, true);
                            self.report(r);
                        }
                        return;
                    }
                    let text = self
                        .plan()
                        .map_or_else(|e| notice(&e).into_owned(), |p| p.preview());
                    panels::code(ui, &text, room, false);
                    return;
                }
                if matches!(section, 3 | 4) {
                    let cookie = section == 4;
                    let env = &self.ctx.environment;
                    let active = self.sessions.enabled(env, cookie);
                    let t = ui.theme();
                    let label = if cookie { tr("Cookie 管理") } else { "OAuth 2.0" };
                    ui.row().w_fill().h(34).px(3).items_center().gap(6).children(|ui| {
                        ui.icon(I::Layers).size(14).text_color(dim(t));
                        ui.text(if env.is_empty() { tr("无环境") } else { env })
                            .text_sm().muted().w_fill().truncate();
                        if active {
                            ui.text(tr("已启用")).text_sm().text_color(t.success);
                        }
                        if ui.button(label).small().ghost().icon(if cookie { I::Database } else { I::Key })
                            .icon_end(I::ChevronRight).clicked() {
                            self.tool = Some(Box::new(if cookie { tools::Dialog::Cookies } else {
                                tools::Dialog::OAuth(Default::default())
                            }));
                            ui.open_dialog("workspace-tool");
                        }
                    });
                    line(ui);
                }
                let p = &mut self.pages[self.active];
                let mut hover = Hover::new(
                    &self.ws,
                    &self.ctx,
                    &self.vault,
                    &mut self.completion,
                    self.preferences.trace,
                    &p.item,
                );
                let h = &mut p.item.request;
                match section {
                    0 => {
                        paths(ui, h, &mut p.paths_open, &mut p.dirty, &mut hover);
                        fields(
                            ui,
                            &mut hover,
                            &mut h.query,
                            &mut p.dirty,
                            &mut upload,
                            false,
                            tr("Query 参数"),
                        );
                    }
                    1 => fields(
                        ui,
                        &mut hover,
                        &mut h.headers,
                        &mut p.dirty,
                        &mut upload,
                        false,
                        "Headers",
                    ),
                    4 => fields(
                        ui,
                        &mut hover,
                        &mut h.cookies,
                        &mut p.dirty,
                        &mut upload,
                        false,
                        "Cookie",
                    ),
                    2 => {
                        ui.row().w_fill().h(34).items_center().children(|ui| {
                            let old = h.mode.clone();
                            if choose(
                                ui,
                                &mut h.mode,
                                &[
                                    ("", tr("自动")),
                                    ("json", "JSON"),
                                    ("raw", "Raw"),
                                    ("text", "Text"),
                                    ("xml", "XML"),
                                    ("form", "x-www-form-urlencoded"),
                                    ("multipart", "form-data"),
                                    ("file", tr("二进制文件")),
                                ],
                            ) {
                                if old == "file" || h.mode == "file" {
                                    h.body.clear()
                                }
                                p.dirty = true
                            }
                            ui.spacer();
                            if h.mode == "json" && ui.button(tr("格式化")).ghost().small().clicked()
                            {
                                match jsonc::pretty(&h.body) {
                                    Ok(json) => {
                                        h.body = json;
                                        p.dirty = true;
                                        p.error.clear()
                                    }
                                    Err(e) => p.error = e,
                                }
                            }
                        });
                        match h.mode.as_str() {
                            "multipart" | "form"
                                if h.body.is_empty()
                                    || h.mode == "multipart"
                                    || !h.parts.is_empty() =>
                            {
                                fields(
                                    ui,
                                    &mut hover,
                                    &mut h.parts,
                                    &mut p.dirty,
                                    &mut upload,
                                    h.mode == "multipart",
                                    if h.mode == "multipart" {
                                        tr("表单 · 支持文件")
                                    } else {
                                        tr("表单")
                                    },
                                )
                            }
                            "file" => {
                                if ui.button(tr("选择上传文件…")).icon(I::Folder).clicked()
                                {
                                    upload = Some(Option::None)
                                }
                                ui.text(&h.body).w_fill().truncate();
                            }
                            "json" => p.dirty |= json_editor(ui, &mut h.body, Some(&mut hover)),
                            _ => {
                                p.dirty |= hover
                                    .input(
                                        ui,
                                        &mut h.body,
                                        Input::Body(Sizing::FILL),
                                        tr("请求正文"),
                                        tr("输入请求正文"),
                                    )
                                    .changed();
                            }
                        }
                    }
                    3 => {
                        ui.column().fill().gap(9).pt(6).children(|ui| {
                            p.dirty |= auth_form(ui, &mut h.auth, &mut hover);
                            ui.text(tr("凭据请引用本地变量，如 {{token}}"))
                                .text_sm()
                                .muted();
                        });
                    }
                    _ => {
                        ui.column().fill().gap(9).pt(6).children(|ui| {
                            ui.text(tr("自定义 HTTP 方法")).muted().text_sm();
                            p.dirty |= ui
                                .text_input(&mut h.method)
                                .w_fill()
                                .aria_label(tr("自定义方法"))
                                .changed();
                            ui.text(tr("超时（毫秒，0 表示永不超时）")).muted().text_sm();
                            p.dirty |= ui
                                .text_input(&mut p.time)
                                .w_fill()
                                .aria_label(tr("超时"))
                                .changed();
                            p.dirty |= ui.checkbox(&mut h.follow, tr("跟随同源重定向")).changed();
                        });
                    }
                }
                jump = hover.show(ui, true);
            });
        });
        if let Some(jump) = jump {
            self.jump_variable(ui, jump);
        }
        if let Some(i) = upload {
            self.file_field = Some((self.current().item.id.clone(), i));
            ui.show_file_dialog(
                "upload",
                if i.is_some() {
                    FileDialog::open_files()
                } else {
                    FileDialog::open_file()
                },
            )
        }
    }
    pub(super) fn response(&mut self, ui: &mut Ui<'_>, vertical: bool) -> bool {
        let focus_response = std::mem::take(&mut self.focus_response);
        let mut response_focused = false;
        let mut capture_mock = false;
        let t = ui.theme();
        let (_, area) = ui
            .column()
            .fill()
            .px(11)
            .pb(10)
            .children_with_response(|ui| {
                let room = ui.available_width();
                let p = self.page();
                if p.output <= 2 {
                    p.body_mode = p.output;
                }
                let indices = [p.body_mode, 3, 4, timing::TAB_INDEX, 5, 6];
                let count = if p.visual.is_empty() { 5 } else { 6 };
                let mut section = indices[..count]
                    .iter()
                    .position(|&i| i == p.output)
                    .unwrap_or(0);
                ui.row()
                    .w_fill()
                    .h(43)
                    .items_center()
                    .gap(2)
                    .children(|ui| {
                        let names = [
                            tr("正文"),
                            tr("响应头"),
                            tr("详情"),
                            tr("耗时"),
                            tr("控制台"),
                            tr("脚本视图"),
                        ];
                        let visible = if room >= if english() { 448. } else { 360. } {
                            6
                        } else if room >= if english() { 360. } else { 300. } {
                            5
                        } else if room >= if english() { 315. } else { 255. } {
                            4
                        } else {
                            3
                        };
                        tabs(ui, &mut section, &names[..count], visible);
                        ui.spacer();
                        let (icon, label) = if vertical {
                            (I::PanelRight, tr("切换为左右分屏"))
                        } else {
                            (I::PanelBottom, tr("切换为上下分屏"))
                        };
                        if tool(ui, icon, label) {
                            self.set_layout(ui, !vertical);
                        }
                    });
                let p = self.page();
                p.output = indices[section];
                // 只在请求状态变化时反馈，流式正文与接收字节数不触发重播。
                let state = if p.job.is_some() {
                    1
                } else if !p.error.is_empty() {
                    2
                } else if p.res.is_some() {
                    3
                } else {
                    0
                };
                let shift =
                    change_motion(ui, "response-state", state, cpui::MotionEffect::Feedback).abs();
                if !p.error.is_empty() {
                    ui.text(notice(&p.error))
                        .text_color(t.danger.mix(t.foreground, 0.4 * shift))
                        .w_fill()
                        .truncate();
                }

                if p.output == 5 {
                    response_focused = console::show(ui, p, focus_response);
                    return;
                }
                p.view.poll(&mut p.pretty, &mut p.tree);
                let Some(r) = &mut p.res else {
                    if p.job.is_some() {
                        ui.row().fill().center().gap(8).children(|ui| {
                            ui.spinner().size(15);
                            ui.text(tr("正在等待响应…")).muted();
                        });
                        return;
                    }
                    ui.column().fill().center().gap(11).children(|ui| {
                        ui.icon(I::Send).size(28).text_color(dim(t));
                        ui.text(self.shortcuts.hint(commands::Action::Send, "发送请求"))
                            .font_medium()
                            .muted();
                    });
                    return;
                };
                if p.output == timing::TAB_INDEX {
                    timing::show(ui, r, p.job.is_some());
                    return;
                }
                ui.row()
                    .w_fill()
                    .h(28)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        ui.row()
                            .offset(0, (3. * shift).round())
                            .opacity(1. - 0.55 * shift)
                            .children(|ui| {
                                if p.job.is_some() {
                                    ui.badge(tr("接收中")).primary();
                                } else if r.status < 400 {
                                    ui.badge(r.status).success();
                                } else {
                                    ui.badge(r.status).danger();
                                }
                            });
                        ui.text(format!(
                            "{} ms    {}",
                            r.elapsed_ms,
                            panels::bytes(r.bytes as usize)
                        ))
                        .text_sm()
                        .muted();
                        ui.spacer();
                        if p.job.is_none()
                            && !r.binary
                            && !r.truncated
                            && r.stream.is_none()
                            && p.output <= 2
                        {
                            body::pin(ui, &mut p.base, &mut p.view, r, p.tree.as_ref());
                        }
                        if r.bytes <= 1024 * 1024 && !r.truncated && !r.binary && p.job.is_none() {
                            capture_mock = ui.button(tr("存为 Mock")).ghost().small().clicked();
                        }
                        if !r.truncated
                            && !r.binary
                            && p.job.is_none()
                            && ui.button(tr("存示例")).ghost().small().clicked()
                        {
                            let mut body = p
                                .tree
                                .as_deref()
                                .cloned()
                                .or_else(|| body_json(&r.body))
                                .unwrap_or_else(|| Value::String(r.body.clone()));
                            clean_json(&mut body);
                            p.item
                                .responses
                                .push(json!({"status":r.status,"body":body}));
                            p.dirty = true;
                        }
                    });
                if (r.truncated || r.binary) && r.stream.is_none() && r.pages.is_none() {
                    ui.text(if r.binary {
                        tr("二进制预览 · 完整内容请用下载")
                    } else {
                        tr("响应已截断，可下载完整文件")
                    })
                    .text_sm()
                    .text_color(t.warning);
                }
                if let Some(err) = r.failures.first() {
                    ui.text(notice(err))
                        .text_color(t.danger)
                        .w_fill()
                        .truncate();
                }
                response_focused = body::show(ui, p, focus_response, room);
            });
        if capture_mock {
            self.capture_mock(ui);
        }
        if response_focused {
            self.git.focus = shortcuts::Scope::Response;
        }
        shortcuts::clicked_in(ui, &area)
    }
}

fn response_search(ui: &mut Ui<'_>, query: &mut String, focus: bool) -> bool {
    let find = ui
        .text_input(query)
        .w_fill()
        .unframed()
        .small()
        .placeholder(tr("查找响应内容"))
        .aria_label(tr("查找响应"))
        .response();

    if focus {
        ui.focus(&find);
        ui.select_text(&find, 0..query.len());
    }
    find.focused()
}
