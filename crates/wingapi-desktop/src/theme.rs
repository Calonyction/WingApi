//! 浅色与深色主题、几何尺寸与三次缓出。所有尺寸均为逻辑像素。
use cpui::{Color, IconName, Motion, Theme, Ui};

pub const MARGIN: f32 = 6.;
pub const BAR: f32 = 40.;
pub const ROW: f32 = 24.;
pub const TAB: f32 = 26.;
pub const RADIUS: f32 = 10.;
pub const SIDE: f32 = 290.;
pub const SIDEBAR_MS: u32 = 200;
pub const FOLDER_MS: u32 = 160;
pub const SLIDE_MS: u32 = 150;

const DEEP_ORANGE_RED: u32 = 0xce3f17;
pub const DARK_BLUE: u32 = 0x3d6fc4;
pub fn theme(dark: bool) -> Theme {
    let base = if dark { Theme::dark() } else { Theme::light() };
    let pick = |day, night| Color::hex(if dark { night } else { day });
    let frame = pick(0xe9ebef, 0x15171c);
    let card = pick(0xfbfbfc, 0x1b1e24);
    let fg = pick(0x24272e, 0xd4d8df);
    let accent = Color::hex(DEEP_ORANGE_RED);
    Theme {
        background: frame,
        surface: card,
        foreground: fg,
        muted: card.mix(fg, 0.055),
        muted_foreground: pick(0x5c6370, 0x959ca8),
        border: card.mix(fg, 0.105),
        border_strong: card.mix(fg, 0.25),
        success: pick(0x16805f, 0x5fbfa0),
        danger: pick(0xc2373a, 0xf07f7f),
        warning: pick(0x9a6200, 0xe2ba6a),
        font_size: 13.,
        font_size_sm: 12.,
        row_height: ROW,
        radius: 6.,
        radius_sm: 4.,
        radius_lg: RADIUS,
        control_height_sm: 24.,
        control_height: 30.,
        ..base.compact().with_accent(accent)
    }
}

pub fn method_color(t: Theme, method: &str) -> Color {
    let (light, dark) = match method.trim() {
        "GET" | "HEAD" => (0x247e4d, 0x65d69b),
        "POST" => (0xa97d13, 0xf4c361),
        "PUT" => (0x2652aa, 0x83b4ff),
        "PATCH" => (0x6647ab, 0xbd9aff),
        "DELETE" => (0x9f2f23, 0xff8c81),
        "OPTIONS" => (0xb93c86, 0xf58cc9),
        "TRACE" => (0x08777d, 0x61d2db),
        "CONNECT" => (0xb45309, 0xffa66b),
        _ => return blue(t),
    };
    Color::hex(if t.is_dark() { dark } else { light })
}

pub fn blue(t: Theme) -> Color {
    if t.accent == Color::hex(DEEP_ORANGE_RED) {
        Color::hex(if t.is_dark() { 0xff936c } else { 0xb23511 })
    } else if !t.is_dark() {
        t.accent
    } else if t.accent == Color::hex(DARK_BLUE) {
        Color::hex(0x78aef2)
    } else {
        t.accent.mix(Color::hex(0xffffff), 0.4)
    }
}
pub fn dim(t: Theme) -> Color {
    if t.is_dark() {
        Color::hex(0x959ca8)
    } else {
        Color::hex(0x888f9b)
    }
}
pub fn selected(t: Theme) -> Color {
    if t.accent == Color::hex(DEEP_ORANGE_RED) {
        return if t.is_dark() {
            t.surface.mix(Color::hex(0xff835a), 0.17)
        } else {
            t.surface.mix(Color::hex(0xff4d28), 0.115)
        };
    }
    t.surface
        .mix(blue(t), if t.is_dark() { 0.21 } else { 0.13 })
}

pub fn motion(ms: u32) -> Motion {
    // 令贝塞尔曲线的横坐标线性变化，纵坐标就是 1 - (1 - t)³。
    Motion::new(ms as f32 / 1000.).cubic_bezier(1. / 3., 1., 2. / 3., 1.)
}

// 每次切换只驱动一个过渡值，正负表示方向。首次显示和静止时均返回零。
pub fn change_motion(
    ui: &mut Ui<'_>,
    key: &'static str,
    value: usize,
    effect: cpui::MotionEffect,
) -> f32 {
    if !ui.theme().motion_enabled(effect) {
        return 0.;
    }
    let (target, direction) = ui.local_mut(
        key,
        || (value, false, 1.),
        |(last, phase, dir)| {
            if *last != value {
                *dir = if value > *last { 1. } else { -1. };
                *last = value;
                *phase = !*phase;
            }
            (u8::from(*phase) as f32, *dir)
        },
    );
    direction * (target - ui.animate_with(key, target, motion(SLIDE_MS))).abs()
}

pub fn tool(ui: &mut Ui<'_>, icon: IconName, title: &str) -> bool {
    ui.button(title)
        .small()
        .ghost()
        .icon(icon)
        .icon_only()
        .tooltip(title)
        .clicked()
}

pub fn line(ui: &mut Ui<'_>) {
    let t = ui.theme();
    ui.row().h(1).w_fill().bg(t.border).children(|_| {});
}
