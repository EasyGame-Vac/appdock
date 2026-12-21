//! 卸载确认弹窗：调用软件自带的卸载程序。

use rune::{Align, Color, Cursor, El, Tx, col, el, row, text};

use crate::AppState;
use crate::art::app_icon_tile;
use crate::theme::*;

pub fn uninstall_modal(s: &AppState) -> El {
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
        .h(42.0)
        .radius(21.0)
        .fill(overlay(0.06))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.10))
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
        .h(42.0)
        .radius(21.0)
        .fill(hex(0xff6b7f))
        .linear_gradient(2.2, [(0.0, hex(0xff6b7f)), (1.0, hex(0xe13c58))])
        .shadow(10.0, 26.0, danger_a(0.26))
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
        .w(420.0)
        .padding(26.0)
        .gap(12.0)
        .items_center()
        .radius(24.0)
        .fill(modal_bg())
        .linear_gradient(
            std::f32::consts::PI,
            [(0.0, modal_bg()), (1.0, modal_bg_deep())],
        )
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(0.60))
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

    el().key("modal-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(scrim(0.68))
        .center()
        .child(dialog)
}
