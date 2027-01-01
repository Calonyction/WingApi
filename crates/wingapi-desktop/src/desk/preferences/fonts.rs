use super::*;
use cpui::{Bitmap, FontSet, FontSpec, Offscreen, Theme};
use std::cell::Cell;

#[derive(Clone, Copy, Default, PartialEq, Serialize)]
struct Family(&'static str);

impl<'de> Deserialize<'de> for Family {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        if !name.is_empty()
            && let Some(font) = cpui_render::installed_fonts()
                .iter()
                .find(|f| f.name == name)
        {
            return Ok(Self(&font.name));
        }
        Ok(Self::default())
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Fonts {
    ui: Family,
    editor: Family,
    pub ui_size: u8,
    editor_size: u8,
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            ui: Family::default(),
            editor: Family::default(),
            ui_size: 13,
            editor_size: 13,
        }
    }
}

thread_local! {
    static STARTUP: Cell<Fonts> = Cell::default();
    static EDITOR_SIZE: Cell<u8> = const { Cell::new(13) };
}

impl Preferences {
    pub(in crate::desk) fn activate_editor(self) {
        EDITOR_SIZE.set(self.fonts.editor_size);
    }
}

pub(in crate::desk) fn editor_theme(t: Theme) -> Theme {
    let size = EDITOR_SIZE.get() as f32;
    if size == t.font_size {
        t
    } else {
        t.with_font_size(size)
    }
}

pub(in crate::desk) fn with_editor<R>(ui: &mut Ui<'_>, body: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.with_theme(editor_theme(ui.theme()), body)
}

impl Fonts {
    pub fn normalize(&mut self) {
        self.ui_size = self.ui_size.clamp(11, 18);
        self.editor_size = self.editor_size.clamp(10, 24);
    }

    fn set(self) -> FontSet {
        let mut set = FontSet::default();
        if !self.ui.0.is_empty() {
            set.ui.push(FontSpec::Name(self.ui.0.into()));
        }
        if !self.editor.0.is_empty() {
            set.mono.push(FontSpec::Name(self.editor.0.into()));
        }
        set
    }

    pub fn startup(self) -> FontSet {
        STARTUP.set(self);
        self.set()
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, preview: &mut Preview) {
        group(ui, "字体", |ui| {
            for mono in [false, true] {
                let (label, size_label, detail, default, family, size, range) = if mono {
                    line(ui);
                    (
                        "编辑器字体",
                        "编辑器字号",
                        tr("请求体、响应正文和脚本"),
                        "系统等宽字体",
                        &mut self.editor,
                        &mut self.editor_size,
                        10..=24,
                    )
                } else {
                    (
                        "界面字体",
                        "界面字号",
                        "",
                        "系统默认",
                        &mut self.ui,
                        &mut self.ui_size,
                        11..=18,
                    )
                };
                let mut choices = vec![(Family::default(), tr(default))];
                choices.extend(
                    cpui_render::installed_fonts()
                        .iter()
                        .filter(|f| !mono || f.monospaced)
                        .map(|f| (Family(&f.name), f.name.as_str())),
                );
                let width = (ui.available_width() - 400.).clamp(154., 210.);
                row(ui, label, detail, |ui| {
                    ui.combobox(family, &choices).w(width).aria_label(tr(label));
                    ui.number_input(size, range)
                        .steppers_around()
                        .w(46)
                        .aria_label(tr(size_label));
                    ui.text("px").muted();
                });
            }
            line(ui);
            let loaded = STARTUP.get();
            let pending = self.ui != loaded.ui || self.editor != loaded.editor;
            ui.column().w_fill().py(12).gap(8).children(|ui| {
                if pending {
                    ui.text(tr("字体将在重启 WingApi 后应用，字号已即时生效"))
                        .text_sm()
                        .muted()
                        .w_fill();
                }
                let bg = ui.theme().background;
                ui.column().w_fill().bg(bg).rounded(6).p(10).children(|ui| {
                    if !pending || !preview.draw(ui, *self) {
                        sample(ui, self.editor_size);
                    }
                });
            });
        });
    }
}

fn sample(ui: &mut Ui<'_>, size: u8) {
    let t = ui.theme().with_font_size(size as f32);
    ui.with_theme(t, |ui| {
        for text in ["{", r#"  "id": 1024,"#, r#"  "message": "成功 · OK""#, "}"] {
            ui.rich_text::<()>(|r| {
                let mut start = 0;
                for (range, color) in editor::json_highlights(text, t, &mut false) {
                    r.text(&text[start..range.start]).mono();
                    r.text(&text[range.clone()]).mono().text_color(color);
                    start = range.end;
                }
                r.text(&text[start..]).mono();
            })
            .w_fill();
        }
    });
}

// CPUI 窗口的字体集在启动时固定，切换字体时用独立画布预览，避免重建主窗口。
#[derive(Default)]
pub(super) struct Preview(Option<(Fonts, Theme, f32, Bitmap)>);

struct Sample(Fonts);
impl App for Sample {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column().fill().gap(4).children(|ui| {
            ui.text(format!("WingApi · {}", tr("请求与用例")));
            sample(ui, self.0.editor_size);
        });
    }
}

impl Preview {
    fn draw(&mut self, ui: &mut Ui<'_>, fonts: Fonts) -> bool {
        let theme = ui.theme();
        let scale = ui.scale_factor();
        let width = 360.;
        let height = 8. + fonts.ui_size as f32 * 1.5 + fonts.editor_size as f32 * 5.7;
        if self
            .0
            .as_ref()
            .is_none_or(|(f, t, s, _)| (*f, *t, *s) != (fonts, theme, scale))
        {
            let Ok(mut target) = Offscreen::with_fonts(width, height, scale, &fonts.set()) else {
                return false;
            };
            cpui::Context::new(theme).frame(&mut target, &mut Sample(fonts));
            let snap = target.snapshot();
            let rgba: Vec<_> = snap
                .pixels
                .iter()
                .flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 255])
                .collect();
            let Some(bitmap) = Bitmap::from_rgba(snap.width, snap.height, rgba) else {
                return false;
            };
            self.0 = Some((fonts, theme, scale, bitmap));
        }
        ui.image(&self.0.as_ref().unwrap().3).size(width, height);
        true
    }
}
