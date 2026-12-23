//! 组件共用的小工具与设计系统级小组件。

use crate::i18n::text;
use appdock_core::AppItem;
use rune::{Color, El, el};

use crate::AppState;
use crate::theme::*;

/// 当前选中应用的主题强调色；没有选中时回退到默认蓝色。
pub fn selected_accent(s: &AppState) -> (Color, Color) {
    if let Some(app) = s.dock.selected_app() {
        (hex(app.accent_a), hex(app.accent_b))
    } else {
        let accent = crate::theme::accent();
        (accent, crate::theme::accent_2())
    }
}

/// 浅色主题里 accent 用作表面上的文字/图标颜色时略微压暗，保证对比度。
pub fn accent_ink(c: Color) -> Color {
    if crate::theme::is_dark() {
        c
    } else {
        crate::theme::mix(c, hex(0x0b1a2b), 0.42)
    }
}

pub fn app_accent(app: &AppItem) -> (Color, Color) {
    (hex(app.accent_a), hex(app.accent_b))
}

/// 圆点状态指示。
pub fn dot(color: Color, size: f32) -> El {
    el().size(size, size).radius(size * 0.5).fill(color)
}

/// 目录统计卡底部的标签文字。
pub fn micro(label: impl Into<String>, color: Color) -> El {
    text(label.into()).font(T_MICRO).color(color)
}

