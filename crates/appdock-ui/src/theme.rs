//! 设计 token：颜色（深色 / 浅色两套调色板，默认跟随系统）、文字样式与通用数值。
//!
//! 组件通过 `text()` / `muted()` / `overlay(..)` 等函数读取当前生效的主题；根视图每帧
//! 根据「主题模式 + 系统深浅色」调用 [`set_dark`] 切换。Hero 与软件卡片画在程序化封面
//! 上，固定使用 `ART_*` 深色底文字/装饰色，不随页面主题翻转。

use std::cell::Cell;

use rune::Color;
use rune::tok::TextStyle;

/* ---------------- 调色板 ---------------- */

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: u32,
    pub topbar: u32,
    pub sidebar: u32,
    pub drawer_bg: u32,
    pub drawer_bg_deep: u32,
    pub modal_bg: u32,
    pub modal_bg_deep: u32,
    pub toast_bg: u32,
    pub text: u32,
    pub text_2: u32,
    pub muted: u32,
    pub ink: u32,
    pub warn: u32,
    pub warn_soft: u32,
    pub ok: u32,
    pub ok_soft: u32,
    pub danger: u32,
    pub danger_soft: u32,
    /// 表面叠加色（深色主题为白色，浅色主题为墨色）。
    pub overlay_rgb: u32,
    pub overlay_gain: f32,
    /// 覆盖层遮罩（抽屉/弹窗背景压暗）。
    pub scrim: u32,
    pub scrim_gain: f32,
}

pub const DARK: Palette = Palette {
    bg: 0x05070c,
    topbar: 0x080c14,
    sidebar: 0x070a10,
    drawer_bg: 0x0a0e16,
    drawer_bg_deep: 0x080b12,
    modal_bg: 0x121927,
    modal_bg_deep: 0x0b1019,
    toast_bg: 0x0c111a,
    text: 0xeef2f8,
    text_2: 0xb3bdcd,
    muted: 0x748094,
    ink: 0x06101a,
    warn: 0xffb44a,
    warn_soft: 0xffd08a,
    ok: 0x5be39b,
    ok_soft: 0x86efb4,
    danger: 0xff6178,
    danger_soft: 0xff9ba8,
    overlay_rgb: 0xffffff,
    overlay_gain: 1.0,
    scrim: 0x020408,
    scrim_gain: 1.0,
};

pub const LIGHT: Palette = Palette {
    bg: 0xeef2f8,
    topbar: 0xfbfcff,
    sidebar: 0xf7f9fd,
    drawer_bg: 0xfdfdff,
    drawer_bg_deep: 0xf1f5fb,
    modal_bg: 0xffffff,
    modal_bg_deep: 0xf1f4fa,
    toast_bg: 0xffffff,
    text: 0x0f172a,
    text_2: 0x374357,
    muted: 0x647086,
    ink: 0x06101a,
    warn: 0xc9780b,
    warn_soft: 0x915608,
    ok: 0x149966,
    ok_soft: 0x0c7450,
    danger: 0xd93b54,
    danger_soft: 0xb31d3a,
    overlay_rgb: 0x0f172a,
    overlay_gain: 1.35,
    scrim: 0x0b1220,
    scrim_gain: 0.55,
};

thread_local! {
    static DARK_MODE: Cell<bool> = const { Cell::new(true) };
}

/// 切换当前线程渲染使用的调色板（根视图每帧调用一次）。
pub fn set_dark(dark: bool) {
    DARK_MODE.with(|c| c.set(dark));
}

pub fn is_dark() -> bool {
    DARK_MODE.with(|c| c.get())
}

fn pal() -> &'static Palette {
    if is_dark() { &DARK } else { &LIGHT }
}

/* ---------------- 基础工具 ---------------- */

#[inline]
pub fn hex(v: u32) -> Color {
    Color::srgb(v)
}

#[inline]
pub fn a(v: u32, alpha: f32) -> Color {
    Color::srgb(v).alpha(alpha)
}

/// 纯白（用于封面/主视觉上的文字与装饰）。
#[inline]
pub fn white(alpha: f32) -> Color {
    Color::WHITE.alpha(alpha)
}

#[inline]
pub fn black(alpha: f32) -> Color {
    Color::BLACK.alpha(alpha)
}

/// 表面叠加色：深色主题为白色，浅色主题为墨色。
#[inline]
pub fn overlay(alpha: f32) -> Color {
    let p = pal();
    Color::srgb(p.overlay_rgb).alpha((alpha * p.overlay_gain).clamp(0.0, 1.0))
}

#[inline]
pub fn scrim(alpha: f32) -> Color {
    let p = pal();
    Color::srgb(p.scrim).alpha((alpha * p.scrim_gain).clamp(0.0, 1.0))
}

#[inline]
pub fn mix(a_c: Color, b_c: Color, t: f32) -> Color {
    a_c.mix(b_c, t)
}

/* ---------------- 语义色（随主题变化） ---------------- */

pub fn bg() -> Color {
    hex(pal().bg)
}

pub fn topbar_bg() -> Color {
    hex(pal().topbar)
}

pub fn sidebar_bg() -> Color {
    hex(pal().sidebar)
}

pub fn drawer_bg() -> Color {
    hex(pal().drawer_bg)
}

pub fn drawer_bg_deep() -> Color {
    hex(pal().drawer_bg_deep)
}

pub fn modal_bg() -> Color {
    hex(pal().modal_bg)
}

pub fn modal_bg_deep() -> Color {
    hex(pal().modal_bg_deep)
}

pub fn toast_bg() -> Color {
    hex(pal().toast_bg)
}

pub fn foreground() -> Color {
    hex(pal().text)
}

pub fn text2() -> Color {
    hex(pal().text_2)
}

pub fn muted() -> Color {
    hex(pal().muted)
}

pub fn ink() -> Color {
    hex(pal().ink)
}

pub fn warn() -> Color {
    hex(pal().warn)
}

pub fn warn_soft() -> Color {
    hex(pal().warn_soft)
}

pub fn ok() -> Color {
    hex(pal().ok)
}

pub fn ok_soft() -> Color {
    hex(pal().ok_soft)
}

pub fn danger() -> Color {
    hex(pal().danger)
}

pub fn danger_soft() -> Color {
    hex(pal().danger_soft)
}

pub fn warn_a(alpha: f32) -> Color {
    hex(pal().warn).alpha(alpha)
}

pub fn ok_a(alpha: f32) -> Color {
    hex(pal().ok).alpha(alpha)
}

pub fn danger_a(alpha: f32) -> Color {
    hex(pal().danger).alpha(alpha)
}

/* ---------------- 封面 / 卡片固定使用的深色系颜色 ---------------- */

pub const ART_TEXT: u32 = 0xeef2f8;
pub const ART_TEXT_2: u32 = 0xb3bdcd;
pub const ART_MUTED: u32 = 0x8a96a8;
pub const ART_INK: u32 = 0x06101a;
pub const ART_WARN: u32 = 0xffb44a;
pub const ART_WARN_SOFT: u32 = 0xffd08a;
pub const ART_OK: u32 = 0x5be39b;
pub const ART_OK_SOFT: u32 = 0x86efb4;
pub const ART_DANGER: u32 = 0xff6178;
pub const ART_DANGER_SOFT: u32 = 0xff9ba8;

/* ---------------- 文字样式 ---------------- */

pub const T_BRAND: TextStyle = TextStyle::new(19.0, 800.0).tracking(0.6);
pub const T_BRAND_SUB: TextStyle = TextStyle::new(9.5, 700.0).tracking(2.4);
pub const T_DEMO: TextStyle = TextStyle::new(9.5, 800.0).tracking(1.2);
pub const T_NAV: TextStyle = TextStyle::new(13.0, 600.0);
pub const T_BADGE: TextStyle = TextStyle::new(10.5, 700.0);
pub const T_SEARCH: TextStyle = TextStyle::new(12.5, 500.0);
pub const T_KBD: TextStyle = TextStyle::new(10.0, 600.0);
pub const T_BTN: TextStyle = TextStyle::new(12.5, 600.0);
pub const T_SMALL: TextStyle = TextStyle::new(11.5, 600.0);
pub const T_MICRO: TextStyle = TextStyle::new(10.5, 500.0);
pub const T_AVATAR: TextStyle = TextStyle::new(14.0, 800.0);

pub const T_SIDE_LABEL: TextStyle = TextStyle::new(10.5, 800.0).tracking(1.8);
pub const T_SIDE_ITEM: TextStyle = TextStyle::new(13.5, 600.0);
pub const T_SIDE_COUNT: TextStyle = TextStyle::new(11.0, 700.0);
pub const T_STORAGE_LABEL: TextStyle = TextStyle::new(11.0, 700.0).tracking(0.5);
pub const T_STORAGE_VALUE: TextStyle = TextStyle::new(15.0, 800.0);

pub const T_HERO_TITLE: TextStyle = TextStyle::new(44.0, 800.0).tracking(-0.5);
pub const T_HERO_SUB: TextStyle = TextStyle::new(10.5, 800.0).tracking(2.0);
pub const T_VER: TextStyle = TextStyle::new(11.5, 700.0);
pub const T_NOTE: TextStyle = TextStyle::new(11.5, 700.0);
pub const T_HERO_DESC: TextStyle = TextStyle::new(14.0, 400.0).lh(24.5);
pub const T_TAG: TextStyle = TextStyle::new(11.0, 600.0);
pub const T_STAT_LABEL: TextStyle = TextStyle::new(10.0, 700.0).tracking(1.2);
pub const T_STAT_VALUE: TextStyle = TextStyle::new(13.5, 600.0);
pub const T_GHOST: TextStyle = TextStyle::new(12.0, 600.0);
pub const T_CTA: TextStyle = TextStyle::new(18.0, 800.0).tracking(0.4);
pub const T_CTA_SUB: TextStyle = TextStyle::new(11.5, 700.0);
pub const T_LINK: TextStyle = TextStyle::new(11.5, 700.0);
pub const T_CATEGORY_TAG: TextStyle = TextStyle::new(11.5, 600.0);

pub const T_SECTION: TextStyle = TextStyle::new(20.0, 800.0).tracking(-0.2);
pub const T_SECTION_SUB: TextStyle = TextStyle::new(12.0, 500.0);
pub const T_CARD_NAME: TextStyle = TextStyle::new(13.5, 700.0);
pub const T_CARD_SUB: TextStyle = TextStyle::new(10.5, 500.0);
pub const T_HINT: TextStyle = TextStyle::new(11.5, 500.0);

pub const T_DRAWER_EYEBROW: TextStyle = TextStyle::new(10.0, 800.0).tracking(2.4);
pub const T_DRAWER_TITLE: TextStyle = TextStyle::new(24.0, 800.0).tracking(-0.2);
pub const T_DRAWER_SUB: TextStyle = TextStyle::new(12.5, 500.0);
pub const T_U_NAME: TextStyle = TextStyle::new(14.0, 700.0);
pub const T_U_SIZE: TextStyle = TextStyle::new(10.5, 500.0);
pub const T_U_VER: TextStyle = TextStyle::new(11.0, 500.0);
pub const T_U_NOTE: TextStyle = TextStyle::new(11.5, 400.0).lh(17.5);
pub const T_U_BTN: TextStyle = TextStyle::new(12.0, 800.0);
pub const T_DONE_NAME: TextStyle = TextStyle::new(12.5, 700.0);
pub const T_DONE_SUB: TextStyle = TextStyle::new(10.5, 500.0);
pub const T_EMPTY_TITLE: TextStyle = TextStyle::new(16.0, 700.0);
pub const T_FOOT: TextStyle = TextStyle::new(11.0, 500.0);

pub const T_MODAL_TITLE: TextStyle = TextStyle::new(20.0, 800.0).tracking(-0.2);
pub const T_MODAL_BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(22.0);
pub const T_MODAL_NOTE: TextStyle = TextStyle::new(11.5, 500.0).lh(17.5);
pub const T_TOAST: TextStyle = TextStyle::new(12.5, 600.0);
pub const T_EMPTY_DESC: TextStyle = TextStyle::new(12.5, 500.0).lh(20.0);
pub const T_WM: TextStyle = TextStyle::new(30.0, 800.0).tracking(2.0);
