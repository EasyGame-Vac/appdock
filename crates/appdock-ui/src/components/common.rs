//! 组件共用的小工具与设计系统级小组件。

use appdock_core::AppItem;
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, Icon, el, icon, row, text};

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

/// 一个小号胶囊标签。
pub fn chip(
    label: impl Into<String>,
    fg: Color,
    bg: Color,
    border_c: Color,
    style: TextStyle,
) -> El {
    row()
        .h(24.0)
        .px(10.0)
        .radius(12.0)
        .gap(6.0)
        .center_y()
        .fill(bg)
        .border(1.0, border_c)
        .child(text(label.into()).font(style).color(fg))
}

/// 计数胶囊。
pub fn count_badge(count: usize, fg: Color, bg: Color) -> El {
    el().min_w(22.0)
        .h(20.0)
        .px(7.0)
        .radius(10.0)
        .fill(bg)
        .center()
        .child(text(count.to_string()).font(T_SIDE_COUNT).color(fg))
}

/// 目录统计卡底部的标签文字。
pub fn micro(label: impl Into<String>, color: Color) -> El {
    text(label.into()).font(T_MICRO).color(color)
}

/// 图标圆按钮（不带点击回调，由调用方继续链式添加 `.on_press`）。
pub fn icon_circle(ic: &'static Icon, diameter: f32, fg: Color, bg: Color, border_c: Color) -> El {
    el().size(diameter, diameter)
        .radius(diameter * 0.5)
        .fill(bg)
        .border(1.0, border_c)
        .center()
        .child(icon(ic, diameter * 0.45).color(fg))
}

/// 玻璃态 ghost 按钮：检查更新 / 打开目录 / 卸载。
pub fn ghost_button(
    key: impl Into<String>,
    ic: &'static Icon,
    label: &'static str,
    danger: bool,
) -> El {
    let fg = if danger {
        hex(ART_DANGER_SOFT)
    } else {
        white(0.88)
    };
    let key: String = key.into();
    let base = el()
        .key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(38.0)
        .px(12.0)
        .radius(19.0)
        .gap(6.0)
        .center_y()
        .fill(a(0x080c14, 0.5))
        .border(1.0, white(0.13))
        .child(icon(ic, 14.0).color(fg))
        .child(text(label).font(T_GHOST).color(fg));
    if danger {
        base.hover_fill(a(ART_DANGER, 0.12))
            .hover_border(a(ART_DANGER, 0.45))
    } else {
        base.hover_fill(white(0.13))
            .hover_border(white(0.22))
            .press_scale(0.97)
    }
}

/// 不可用的 glass 按钮（无回调、无焦点、弱化显示），用于无启动入口/无卸载命令等状态。
pub fn ghost_disabled(
    key: impl Into<String>,
    ic: &'static Icon,
    label: &'static str,
    danger: bool,
) -> El {
    let fg = if danger {
        hex(ART_DANGER_SOFT)
    } else {
        white(0.88)
    };
    el().key(key.into())
        .h(38.0)
        .px(12.0)
        .radius(19.0)
        .gap(6.0)
        .center_y()
        .fill(a(0x080c14, 0.5))
        .border(1.0, white(0.13))
        .opacity(0.38)
        .child(icon(ic, 14.0).color(fg))
        .child(text(label).font(T_GHOST).color(fg))
}

/// 强调色轮廓按钮（用于「直接启动」）。
pub fn accent_ghost_button(
    key: impl Into<String>,
    ic: &'static Icon,
    label: &'static str,
    accent: Color,
) -> El {
    let key: String = key.into();
    el().key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(38.0)
        .px(12.0)
        .radius(19.0)
        .gap(6.0)
        .center_y()
        .fill(accent.alpha(0.08))
        .border(1.0, accent.alpha(0.32))
        .hover_fill(accent.alpha(0.16))
        .child(icon(ic, 14.0).color(accent))
        .child(text(label).font(T_GHOST).color(accent))
}
