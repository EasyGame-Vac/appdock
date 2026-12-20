//! 卸载确认弹窗。

use rune::{Align, Color, Cursor, El, Tx, col, el, row, text};

use crate::AppState;
use crate::art::app_icon_tile;
use crate::theme::*;

pub fn uninstall_modal(s: &AppState) -> El {
    let dock = &s.dock;
    let Some(app) = dock.modal_app.and_then(|id| dock.app(id)) else {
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
        .fill(white(0.06))
        .border(1.0, white(0.08))
        .hover_fill(white(0.10))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.close_modal())
        .child(text("取消").font(T_BTN).color(hex(TEXT)));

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
        .shadow(10.0, 26.0, a(DANGER, 0.26))
        .hover_brightness(1.07)
        .press_scale(0.985)
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.confirm_uninstall())
        .child(text("确认卸载").font(T_BTN).color(Color::WHITE));

    let dialog = col()
        .key("uninstall-dialog")
        .role("dialog")
        .labelled_by("modal-title")
        .w(420.0)
        .padding(26.0)
        .gap(12.0)
        .items_center()
        .radius(24.0)
        .fill(hex(0x121927))
        .linear_gradient(
            std::f32::consts::PI,
            [(0.0, hex(0x121927)), (1.0, hex(0x0b1019))],
        )
        .border(1.0, white(0.12))
        .shadow(20.0, 60.0, black(0.60))
        .modal_tx(true, AppState::close_modal)
        .on_escape(AppState::close_modal)
        .focus_return("hero-uninstall")
        .child(app_icon_tile(app, 64.0, 18.0, 34.0))
        .child(
            text(format!("卸载 {}？", app.name))
                .key("modal-title")
                .role("heading")
                .level(2)
                .font(T_MODAL_TITLE)
                .color(hex(TEXT)),
        )
        .child(
            text(format!(
                "将移除 {} v{} 的程序本体与快捷方式，个人配置和数据默认保留。",
                app.name, app.version
            ))
            .font(T_MODAL_BODY)
            .color(hex(TEXT_2))
            .align(Align::Center)
            .wrap()
            .max_w(330.0),
        )
        .child(
            row()
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(10.0)
                .fill(white(0.04))
                .border(1.0, white(0.08))
                .justify_center()
                .child(
                    text("演示环境：不会真的删除任何文件，只会从示例列表中移除。")
                        .font(T_MODAL_NOTE)
                        .color(hex(MUTED))
                        .align(Align::Center)
                        .wrap(),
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
        .fill(a(0x020408, 0.68))
        .center()
        .child(dialog)
}
