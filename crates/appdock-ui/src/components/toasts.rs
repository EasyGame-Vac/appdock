//! 右下角 Toast 通知。

use appdock_core::ToastKind;
use rune::{El, col, el, icon, row, text};

use crate::AppState;
use crate::components::common::selected_accent;
use crate::icons;
use crate::theme::*;

pub fn toasts_overlay(s: &AppState) -> El {
    let dock = &s.dock;
    let (accent, _) = selected_accent(s);

    let mut stack = col()
        .key("toasts")
        .pin(None, None, Some(24.0), Some(24.0))
        .gap(8.0)
        .items_end();

    for t in &dock.toasts {
        let (fg, bg) = match t.kind {
            ToastKind::Ok => (hex(0x7ff0b0), a(OK, 0.16)),
            ToastKind::Warn => (hex(WARN_SOFT), a(WARN, 0.16)),
            ToastKind::Info => (accent, accent.alpha(0.16)),
        };
        stack = stack.child(
            row()
                .key(format!("toast-{}", t.id))
                .gap(9.0)
                .items_center()
                .h(42.0)
                .px(15.0)
                .radius(14.0)
                .fill(a(TOAST_BG, 0.95))
                .border(1.0, white(0.13))
                .shadow(12.0, 32.0, black(0.45))
                .child(
                    el().size(22.0, 22.0)
                        .radius(11.0)
                        .fill(bg)
                        .center()
                        .child(icon(icons::toast_icon(t.icon), 12.0).color(fg)),
                )
                .child(
                    text(t.text.clone())
                        .font(T_TOAST)
                        .color(hex(TEXT))
                        .max_w(330.0),
                ),
        );
    }

    stack
}
