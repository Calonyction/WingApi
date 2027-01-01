//! 使用原生输入框负责编辑，变量字色和鼠标命中共用同一段文字的绘制位置。
use super::*;
use cpui::{Color, Font, Place, Rect, Response as Control, Sizing, Theme};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wingapi_app::hooks::{collection_key, env_key, folder_key};

#[derive(Clone, Copy)]
pub(super) enum Input {
    Address,
    Cell(bool),
    Auth(bool),
    Param(bool),
    Step,
    Body(Sizing),
    Endpoint(bool),
}

#[derive(Clone)]
struct Hit {
    input: Control,
    key: String,
    rect: Rect,
}

#[derive(Clone)]
struct Card {
    hit: Hit,
    since: Instant,
    left: Option<Instant>,
    bounds: Rect,
}

pub(super) enum Jump {
    Variables(String, String, bool),
    Environment,
    Collection(String),
}

mod completion;
pub(super) use completion::Completion;

pub(super) struct Hover<'a> {
    completion: &'a mut Completion,
    manifest: &'a Manifest,
    ctx: &'a Context,
    service: String,
    folder: String,
    enabled: bool,
    unavailable: bool,
    cache: HashMap<String, VariableInfo>,
    pointer: Option<(Control, f32, f32, f32)>,
    hit: Option<Hit>,
    pub signing: bool,
}

fn style(t: Theme, info: &VariableInfo) -> (Color, &'static str) {
    let pick = |day, night| Color::hex(if t.is_dark() { night } else { day });
    match &info.value {
        Ok(None) => (pick(0x7936b2, 0xd8a4ff), tr("发送时生成")),
        Ok(Some(v)) if v.is_empty() => (pick(0xad5100, 0xffb861), tr("空值")),
        Ok(Some(_)) => (pick(0x1556c0, 0x85baff), tr("已解析")),
        Err(_) if info.sources.is_empty() => (t.danger, tr("未定义")),
        Err(_) => (t.danger, tr("解析失败")),
    }
}

fn tokens(text: &str) -> impl Iterator<Item = (usize, usize, &str)> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        loop {
            let left = offset + text[offset..].find("{{")?;
            let end = left + 2 + text[left + 2..].find("}}")?;
            let start = left + text[left..end].rfind("{{")?;
            let name = text[start + 2..end].trim();
            offset = end + 2;
            if !name.is_empty() && !name.contains(['{', '}']) {
                return Some((start, offset, name));
            }
        }
    })
}

impl<'a> Hover<'a> {
    pub fn new(
        ws: &'a Workspace,
        ctx: &'a Context,
        vault: &variables::Vault,
        completion: &'a mut Completion,
        enabled: bool,
        item: &Item,
    ) -> Self {
        Self {
            completion,
            manifest: &ws.manifest,
            ctx,
            service: item.service.clone(),
            folder: item.folder.clone(),
            enabled,
            unavailable: vault.loading || vault.unavailable,
            cache: HashMap::new(),
            pointer: None,
            hit: None,
            signing: false,
        }
    }

    pub fn scope(&mut self, service: &str, folder: &str) {
        // 编辑当前请求的上级时保留完整目录，其他集合和旁支目录只看自身。
        if self.collection().is_some_and(|c| c.id == service)
            && (folder.is_empty()
                || self.folder == folder
                || self
                    .folder
                    .strip_prefix(folder)
                    .is_some_and(|s| s.starts_with('/')))
        {
            return;
        }
        self.service = service.into();
        self.folder = folder.into();
        self.cache.clear();
    }

    pub fn collection(&self) -> Option<&Collection> {
        self.manifest.collection(&self.service)
    }

    pub fn overridden_by(
        &self,
        scope: &str,
        key: &str,
    ) -> Option<(String, Option<variables::Storage>)> {
        if self.unavailable || key.is_empty() {
            return None;
        }
        let environment = scope
            .starts_with("env:")
            .then(|| env_key(&self.ctx.environment));
        let (label, local) = variable_override(
            self.manifest,
            (&self.service, &self.folder),
            self.ctx,
            environment.as_deref().unwrap_or(scope),
            key,
        )?;
        // 环境页的服务地址取自正在编辑的表，不能沿用切换前的环境。
        if environment.is_some() && label == "环境服务地址" {
            return None;
        }
        let (mut title, target) = self.source(&label, key);
        if matches!(label.as_str(), "Collection" | "服务") || label.starts_with("目录 ") {
            title = translated!("当前请求 · {title}", "Current request · {title}");
        }
        let storage = target.map(|_| {
            if local {
                variables::Storage::Project
            } else {
                variables::Storage::Shared
            }
        });
        Some((title, storage))
    }

    fn lookup(&mut self, key: &str) -> &VariableInfo {
        if !self.cache.contains_key(key) {
            let info = if self.unavailable {
                VariableInfo {
                    sources: vec![],
                    value: Err(tr("本地变量尚不可用").into()),
                }
            } else if self.signing && matches!(key, "$path" | "$body") {
                VariableInfo {
                    sources: vec![("内置动态变量".into(), false)],
                    value: Ok(None),
                }
            } else {
                variable_info(self.manifest, (&self.service, &self.folder), self.ctx, key)
            };
            self.cache.insert(key.into(), info);
        }
        &self.cache[key]
    }

    pub fn begin(&mut self, ui: &mut Ui<'_>, r: Control, gutter: f32) {
        self.pointer = None;
        if self.enabled
            && r.hovered()
            && !ui.input().down
            && let Some((x, y)) = ui.pointer()
        {
            self.pointer = Some((r, x - r.rect().x + gutter, y - r.rect().y, gutter));
            // CPUI 仅在指针跨控件时触发重绘，同一输入框内也需跟踪相邻变量。
            ui.request_repaint_after(Duration::from_millis(60));
        }
    }

    pub fn paint(
        &mut self,
        p: &mut cpui::Painter<'_>,
        text: &str,
        font: Font,
        at: (f32, f32),
        ink: Color,
    ) -> f32 {
        let (mut x, y) = at;
        let mut offset = 0;
        if self.enabled {
            for (start, end, key) in tokens(text) {
                let before = &text[offset..start];
                if !before.is_empty() {
                    p.text(font, (x, y), before, ink);
                    x += p.measure(font, before);
                }
                let value = &text[start..end];
                let width = p.measure(font, value);
                let rect = Rect::new(x, y, width, font.size * 1.24);
                if x < p.size().0 && x + width > 0. {
                    let (color, _) = style(*p.theme(), self.lookup(key));
                    p.rounded(rect, 3., color.alpha(0.13));
                    p.text(font, (x, y), value, color);
                    if let Some((r, px, py, gutter)) = self.pointer
                        && rect.contains(px, py)
                    {
                        self.hit = Some(Hit {
                            input: r,
                            key: key.into(),
                            rect: Rect::new(r.rect().x + x - gutter, r.rect().y + y, width, rect.h),
                        });
                    }
                }
                x += width;
                offset = end;
            }
        }
        let tail = &text[offset..];
        if !tail.is_empty() {
            p.text(font, (x, y), tail, ink);
            x += p.measure(font, tail);
        }
        x - at.0
    }

    pub fn input(
        &mut self,
        ui: &mut Ui<'_>,
        value: &mut String,
        kind: Input,
        label: impl std::fmt::Display,
        hint: &str,
    ) -> Control {
        use Input::*;
        let mut t = ui.theme();
        let small = matches!(kind, Cell(_) | Param(_) | Step);
        let multiline = matches!(kind, Body(_));
        if multiline {
            t = preferences::editor_theme(t);
        }
        let framed = !matches!(kind, Address | Cell(_));
        let size = if small { t.font_size_sm } else { t.font_size };
        let font = if multiline {
            Font::mono(size)
        } else {
            Font::ui(size)
        };
        let metrics = ui.font_system().metrics(font);
        let height = metrics.ascent + metrics.descent;
        let line = height.ceil();
        let control = if small {
            t.control_height_sm
        } else {
            t.control_height
        };
        let pad_x = if framed {
            t.spacing * if small { 1.25 } else { 1.75 } * 10. / 14.
        } else {
            0.
        };
        let pad_y = if framed {
            ((control - line) / 2.).max(2.)
        } else {
            0.
        };
        let h = if let Body(h) = kind {
            h
        } else {
            Sizing::Fixed(line + 2. * pad_y)
        };
        let template = self.enabled && tokens(value).next().is_some();
        let masked = matches!(kind, Cell(true) | Auth(true) | Param(true)) && !value.contains("{{");
        let paint = template && ui.input().preedit.is_empty();
        let mut theme = t;
        if paint {
            theme.foreground = t.foreground.alpha(0.);
        }
        ui.stack().w_fill().h(h).children(|ui| {
            let r = ui.with_theme(theme, |ui| {
                let mut edit = if multiline {
                    ui.textarea(value).mono().no_wrap().h_fill()
                } else {
                    ui.text_input(value)
                };
                if !framed {
                    edit = edit.unframed();
                }
                if small {
                    edit = edit.small();
                }
                if masked {
                    edit = edit.password();
                }
                if matches!(kind, Endpoint(true)) {
                    edit = edit.read_only();
                }
                edit.w_fill().aria_label(label).placeholder(hint).response()
            });
            if !matches!(kind, Endpoint(true)) {
                self.complete(ui, r, value);
            }
            if self.enabled && r.changed() && template != tokens(value).next().is_some() {
                ui.request_repaint();
            }
            if paint {
                editor::json_edit_menu(ui, &r, value, matches!(kind, Endpoint(true)));
                self.begin(ui, r, 0.);
                let scale = ui.scale_factor();
                let snap = |v: f32| (v * scale).round() / scale;
                let left = snap(if multiline {
                    ui.scroll_offset_x(&r)
                } else {
                    ui.scroll_offset(&r)
                });
                let top = if multiline {
                    snap(ui.scroll_offset(&r))
                } else {
                    0.
                };
                let step = (size * 1.5).max(line).round();
                ui.canvas(Sizing::FILL, Sizing::FILL)
                    .pointer_events_none()
                    .paint(|p| {
                        for (n, text) in value.split('\n').enumerate().skip((top / step) as usize) {
                            let y = pad_y + n as f32 * step - top + (line - height) / 2.;
                            if y >= p.size().1 {
                                break;
                            }
                            self.paint(p, text, font, (pad_x - left, y), t.foreground);
                        }
                    });
            }
            r
        })
    }

    fn source(&self, label: &str, key: &str) -> (String, Option<Jump>) {
        let env = &self.ctx.environment;
        let col = self.collection();
        let id = col.map_or("", |c| &c.id);
        let title = col.map_or("", |c| &c.name);
        let group = |scope| Some(Jump::Variables(scope, key.into(), false));
        let (text, jump) = match label {
            "项目" => (tr("全局变量").into(), group(String::new())),
            "环境" | "环境服务地址" => {
                let name = if label == "环境服务地址" {
                    format!("baseUrl.{id}")
                } else {
                    key.into()
                };
                let environment = if env.is_empty() { tr("无环境") } else { env };
                let source = if label == "环境服务地址" {
                    translated!(
                        "{environment} · {title} 服务地址",
                        "{environment} · {title} URL"
                    )
                } else {
                    translated!("环境 · {environment}", "Environment · {environment}")
                };
                (source, Some(Jump::Variables(env_key(env), name, false)))
            }
            "Collection" => (format!("Collection · {title}"), group(collection_key(id))),
            "服务" => (
                translated!("服务地址 · {title}", "Service URL · {title}"),
                Some(Jump::Collection(id.into())),
            ),
            "个人" => (tr("个人变量").into(), None),
            "数据行" => (tr("数据行").into(), None),
            "运行" => (tr("运行变量").into(), None),
            "内置动态变量" => (tr("内置动态变量").into(), None),
            _ if let Some(path) = label.strip_prefix("目录 ") => (
                translated!("目录 · {path}", "Folder · {path}"),
                group(folder_key(id, path)),
            ),
            _ => (label.into(), None),
        };
        (text, jump)
    }

    pub fn show(mut self, ui: &mut Ui<'_>, navigate: bool) -> Option<Jump> {
        if !self.enabled || self.completion.open() {
            return None;
        }
        let now = ui.input().time.unwrap_or_else(Instant::now);
        let delay = Duration::from_millis(200);
        let mut state = ui.local("variable-card", || None::<Card>);
        let over_card = state.as_ref().is_some_and(|card| {
            ui.pointer()
                .is_some_and(|(x, y)| card.bounds.contains(x, y))
        });
        if let Some(hit) = self.hit.take() {
            if let Some(card) = &mut state
                && card.hit.input.id() == hit.input.id()
                && card.hit.key == hit.key
                && card.hit.rect == hit.rect
            {
                card.left = None;
            } else {
                state = Some(Card {
                    hit,
                    since: now,
                    left: None,
                    bounds: Rect::default(),
                });
            }
        } else if let Some(card) = &mut state {
            if over_card {
                card.left = None;
            } else if now < card.since + delay || ui.input().down {
                state = None;
            } else {
                let deadline = *card.left.get_or_insert(now) + Duration::from_millis(160);
                if now >= deadline {
                    state = None;
                } else {
                    ui.request_repaint_after(deadline - now);
                }
            }
        }
        if !ui.input().keys.is_empty()
            || !ui.input().text.is_empty()
            || ui.input().scroll != 0. && !over_card
        {
            state = None;
        }
        let mut action = None;
        if let Some(card) = &mut state {
            if now < card.since + delay {
                ui.request_repaint_after(card.since + delay - now);
            } else {
                action = self.card(ui, card, navigate);
            }
        }
        if action.is_some() {
            state = None;
        }
        ui.local_mut("variable-card", || None::<Card>, |slot| *slot = state);
        action
    }

    fn card(&mut self, ui: &mut Ui<'_>, card: &mut Card, navigate: bool) -> Option<Jump> {
        let mut action = None;
        let key = &card.hit.key;
        self.lookup(key);
        let mut info = self.cache.remove(key)?;
        let t = ui.theme();
        let (color, status) = if self.unavailable {
            (t.warning, tr("本地变量尚不可用"))
        } else {
            style(t, &info)
        };
        let (_, panel) = ui
            .overlay_for(&card.hit.input, Place::Below(card.hit.rect))
            .w(348)
            .p(12)
            .gap(8)
            .bg(t.surface)
            .rounded(10)
            .bordered()
            .shadow_md()
            .children_with_response(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text(format!("{{{{{key}}}}}"))
                        .font_medium()
                        .truncate()
                        .w_fill();
                    ui.text(status).text_color(color).text_sm();
                });
                match &mut info.value {
                    Ok(Some(v)) if !v.is_empty() => {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(6)
                            .p(6)
                            .rounded(5)
                            .bg(t.muted)
                            .children(|ui| {
                                if v.len() > 120 || v.contains('\n') {
                                    ui.textarea(v)
                                        .multiline(1)
                                        .max_rows(5)
                                        .unframed()
                                        .read_only()
                                        .w_fill()
                                        .aria_label(tr("变量值"));
                                } else {
                                    ui.text(v.as_str()).w_fill().selectable();
                                }
                                if tool(ui, I::Copy, tr("复制变量值")) {
                                    ui.copy_text(v.as_str());
                                }
                            });
                    }
                    Err(e) if !self.unavailable => {
                        let reason = if info.sources.is_empty() && e.starts_with("缺少变量 ") {
                            tr("当前作用域中未找到该变量").to_string()
                        } else {
                            notice(e).into_owned()
                        };
                        ui.text(reason).text_sm().muted().w_fill();
                    }
                    _ => {}
                }
                let mut edit = None;
                for (i, (label, local)) in info.sources.iter().enumerate() {
                    let (source, target) = self.source(label, key);
                    let stored = target.is_some();
                    if i == 0 {
                        edit = target;
                    }
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.text(&source)
                            .text_sm()
                            .w_fill()
                            .truncate()
                            .tooltip(&source);
                        if stored {
                            variables::badge(
                                ui,
                                if *local {
                                    variables::Storage::Project
                                } else {
                                    variables::Storage::Shared
                                },
                            );
                        }
                        if i == 0 {
                            ui.text(tr("当前生效")).text_sm().text_color(blue(t));
                        } else {
                            variables::override_badge(ui);
                        }
                    });
                }
                if navigate && !self.unavailable && (edit.is_some() || info.sources.is_empty()) {
                    line(ui);
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        ui.spacer();
                        if let Some(target) = edit {
                            if ui.button(tr("编辑变量")).small().ghost().clicked() {
                                action = Some(target);
                            }
                        } else {
                            if ui.button(tr("选择环境")).small().ghost().clicked() {
                                action = Some(Jump::Environment);
                            }
                            if ui.button(tr("新建变量")).icon(I::Plus).small().clicked() {
                                let scope = if self.ctx.environment.is_empty() {
                                    String::new()
                                } else {
                                    env_key(&self.ctx.environment)
                                };
                                action = Some(Jump::Variables(scope, key.clone(), true));
                            }
                        }
                    });
                }
            });
        card.bounds = panel.rect();
        action
    }
}

impl Desk {
    pub(super) fn jump_variable(&mut self, ui: &mut Ui<'_>, jump: Jump) {
        match jump {
            Jump::Environment => self.environments(),
            Jump::Variables(scope, key, create) => {
                if scope.starts_with("env:") {
                    self.environments();
                    if let Some(ed) = &mut self.variables {
                        ed.locate(&scope, &key, create);
                    }
                    return;
                }
                if scope.is_empty() {
                    self.popup(ui, Popup::Settings);
                } else if let Some(id) = scope.strip_prefix("collection:") {
                    self.collection(ui, id);
                } else if let Some((id, path)) = scope
                    .strip_prefix("folder:")
                    .and_then(|s| s.split_once(':'))
                {
                    self.folder(ui, id, path);
                }
                if let Some(vars) = &mut self.dialog.vars {
                    vars.locate(&key, create);
                }
            }
            Jump::Collection(id) => self.collection(ui, &id),
        }
    }
}

#[test]
fn multiple_variables() {
    let s = "测试/{{ a }}-{{b}}{{c}}/{{incomplete";
    let found: Vec<_> = tokens(s).map(|(a, b, name)| (&s[a..b], name)).collect();
    assert_eq!(found, [("{{ a }}", "a"), ("{{b}}", "b"), ("{{c}}", "c")]);
    assert_eq!(tokens("{{}} {id}").count(), 0);
}
