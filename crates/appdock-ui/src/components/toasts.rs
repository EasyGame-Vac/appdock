//! 右下角 Toast 通知：最多同时展示 3 条，支持重复合并、错误常驻、悬停暂停、手动关闭与退场动效。

use crate::i18n::text;
use appdock_core::ToastKind;
use rune::{Cursor, El, Transition, col, el, icon, row};

use crate::AppState;
use crate::components::common::{accent_ink, selected_accent};
use crate::icons;
use crate::theme::*;

pub fn toasts_overlay(s: &AppState) -> El {
    let dock = &s.dock;
    let (accent, _) = selected_accent(s);

    // Toast 栈始终保留在根视图中，这样最后一条被关闭/过期时也能播放退场动效。
    let mut stack = col()
        .key("toasts")
        .pin(None, None, Some(24.0), Some(24.0))
        .gap(8.0)
        .items_end()
        .transition(Transition::none())
        .child_exit(toast_exit_transition())
        .child_exit_motion(TOAST_EXIT_CURVE);

    for t in &dock.toasts {
        let (fg, bg) = match t.kind {
            ToastKind::Ok => (ok_soft(), ok_a(0.16)),
            ToastKind::Warn => (warn_soft(), warn_a(0.16)),
            ToastKind::Info => (accent_ink(accent), accent.alpha(0.16)),
        };
        let hover_id = t.id;
        let close_id = t.id;
        let mut toast = row()
            .key(format!("toast-{}", t.id))
            .gap(9.0)
            .items_center()
            .h(42.0)
            .px(15.0)
            .radius(14.0)
            .backdrop_blur(10.0)
            .fill(floating_bg())
            .border(
                1.0,
                if t.sticky {
                    warn_a(0.30)
                } else {
                    overlay(0.13)
                },
            )
            .shadow(
                12.0,
                32.0,
                black(if crate::theme::is_dark() { 0.45 } else { 0.18 }),
            )
            .transition(Transition::none())
            .sequence(toast_in_sequence())
            .on_hover_change(move |s: &mut AppState, inside, _tx| {
                s.dock.set_toast_hover(hover_id, inside);
            })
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
                    .max_w(if t.count > 1 { 296.0 } else { 330.0 })
                    .truncate(),
            );
        if t.count > 1 {
            toast = toast.child(
                text(format!("×{}", t.count))
                    .font(T_MICRO)
                    .color(muted()),
            );
        }
        toast = toast.child(
            el().key(format!("toast-close-{}", t.id))
                .role("button")
                .label("关闭通知")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .size(24.0, 24.0)
                .radius(7.0)
                .center()
                .hover_fill(overlay(0.10))
                .press_scale(0.94)
                .on_press(move |s: &mut AppState, _tx: &mut rune::Tx| {
                    s.dock.dismiss_toast(close_id);
                })
                .child(icon(&icons::CLOSE, 11.0).color(muted())),
        );
        stack = stack.child(toast);
    }

    stack
}
