//! 右下角 Toast 通知。

use appdock_core::ToastKind;
use rune::{El, Transition, col, el, icon, row, text};

use crate::AppState;
use crate::components::common::{accent_ink, selected_accent};
use crate::icons;
use crate::theme::*;

pub fn toasts_overlay(s: &AppState) -> El {
    let dock = &s.dock;
    let (accent, _) = selected_accent(s);

    let mut stack = col()
        .key("toasts")
        .pin(None, None, Some(24.0), Some(24.0))
        .gap(8.0)
        .items_end()
        .transition(Transition::none());

    for t in &dock.toasts {
        let (fg, bg) = match t.kind {
            ToastKind::Ok => (ok_soft(), ok_a(0.16)),
            ToastKind::Warn => (warn_soft(), warn_a(0.16)),
            ToastKind::Info => (accent_ink(accent), accent.alpha(0.16)),
        };
        stack = stack.child(
            row()
                .key(format!("toast-{}", t.id))
                .gap(9.0)
                .items_center()
                .h(42.0)
                .px(15.0)
                .radius(14.0)
                .fill(toast_bg())
                .border(1.0, overlay(0.13))
                .shadow(
                    12.0,
                    32.0,
                    black(if crate::theme::is_dark() { 0.45 } else { 0.18 }),
                )
                .transition(Transition::none())
                .sequence(toast_in_sequence())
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
                        .color(foreground())
                        .max_w(330.0),
                ),
        );
    }

    stack
}
