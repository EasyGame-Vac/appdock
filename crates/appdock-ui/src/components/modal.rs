//! 卸载确认弹窗：调用软件自带的卸载程序。

use crate::i18n::text;
use rune::{Align, Color, Cursor, El, Tx, col, el, row};

use crate::AppState;
use crate::art::app_icon_tile;
use crate::theme::*;

pub fn uninstall_backdrop() -> El {
    el().key("modal-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.68))
        .transition(backdrop_fade())
}

pub fn uninstall_modal(s: &AppState, viewport: Viewport) -> El {
    let dialog_w = viewport.fit_width(420.0);
    let dialog_h = viewport.fit_height(430.0);
    let dock = &s.dock;
    let Some(app) = dock.modal_app.as_deref().and_then(|id| dock.app(id)) else {
        return el().size(0.0, 0.0);
    };

    let cancel = el()
        .key("modal-cancel")
        .role("button")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(38.0)
        .radius(9.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.07))
        .hover_fill(overlay(0.08))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.close_modal())
        .child(text("取消").font(T_BTN).color(foreground()));

    let confirm = el()
        .key("modal-confirm")
        .role("button")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(38.0)
        .radius(9.0)
        .fill(crate::theme::danger())
        .hover_brightness(1.07)
        .press_scale(0.985)
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.confirm_uninstall())
        .child(text("运行卸载程序").font(T_BTN).color(Color::WHITE));

    let version = if app.version.trim().is_empty() {
        String::new()
    } else {
        format!("（当前版本 v{}）", app.version.trim())
    };
    let body = format!(
        "将启动 {} 自带的卸载程序{}。卸载完成后 AppDock 会自动重新扫描软件列表。",
        app.name, version
    );

    let dialog = col()
        .key("uninstall-dialog")
        .role("dialog")
        .labelled_by("modal-title")
        .w(dialog_w)
        .max_h(dialog_h)
        .padding(24.0)
        .gap(12.0)
        .items_center()
        .radius(20.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(if is_dark() { 0.60 } else { 0.22 }))
        .modal_tx(true, AppState::close_modal)
        .on_escape(AppState::close_modal)
        .focus_return("detail-uninstall")
        .child(app_icon_tile(s, app, 64.0, 18.0, 34.0))
        .child(
            text(format!("卸载 {}？", app.name))
                .key("modal-title")
                .role("heading")
                .level(2)
                .font(T_MODAL_TITLE)
                .color(foreground()),
        )
        .child(
            text(body)
                .font(T_MODAL_BODY)
                .color(text2())
                .align(Align::Center)
                .wrap()
                .max_w(340.0),
        )
        .child(
            col()
                .w_full()
                .px(14.0)
                .py(10.0)
                .gap(4.0)
                .radius(10.0)
                .fill(overlay(0.04))
                .border(1.0, overlay(0.08))
                .items_center()
                .child(
                    text("卸载程序由软件自身提供，可能弹出确认窗口或管理员权限提示（UAC）。如果取消，软件会保留在列表中。")
                        .font(T_MODAL_NOTE)
                        .color(muted())
                        .align(Align::Center)
                        .wrap()
                        .max_w(308.0),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .mt(8.0)
                .child(cancel)
                .child(confirm),
        );

    el().key("uninstall-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(dialog)
}
