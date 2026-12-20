//! 设计 token：颜色、文字样式与通用数值。与 `index.html` 原型保持同一套视觉语言。

use rune::Color;
use rune::tok::TextStyle;

/* ---------------- 颜色 ---------------- */

pub const BG: u32 = 0x05070c;
pub const BG_DEEP: u32 = 0x04060a;
pub const TOPBAR: u32 = 0x080c14;
pub const SIDEBAR: u32 = 0x070a10;
pub const DRAWER_BG: u32 = 0x0a0e16;
pub const DRAWER_BG_DEEP: u32 = 0x080b12;
pub const MODAL_BG: u32 = 0x0f1522;
pub const TOAST_BG: u32 = 0x0c111a;
pub const TEXT: u32 = 0xeef2f8;
pub const TEXT_2: u32 = 0xb3bdcd;
pub const MUTED: u32 = 0x748094;
pub const WARN: u32 = 0xffb44a;
pub const WARN_SOFT: u32 = 0xffd08a;
pub const OK: u32 = 0x5be39b;
pub const OK_SOFT: u32 = 0x86efb4;
pub const DANGER: u32 = 0xff6178;
pub const DANGER_SOFT: u32 = 0xff9ba8;
pub const INK: u32 = 0x06101a;
pub const CLEAR: u32 = 0x000000;

#[inline]
pub fn hex(v: u32) -> Color {
    Color::srgb(v)
}

#[inline]
pub fn a(v: u32, alpha: f32) -> Color {
    Color::srgb(v).alpha(alpha)
}

#[inline]
pub fn white(alpha: f32) -> Color {
    Color::WHITE.alpha(alpha)
}

#[inline]
pub fn black(alpha: f32) -> Color {
    Color::BLACK.alpha(alpha)
}

#[inline]
pub fn mix(a_c: Color, b_c: Color, t: f32) -> Color {
    a_c.mix(b_c, t)
}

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
