//! Debug 调试面板：显示运行环境信息，并提供一键重新构建 / 重启入口。

use crate::i18n::text;
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, Tx, col, el, icon, row};

use crate::AppState;
use crate::components::common::accent_ink;
use crate::icons;
use crate::theme::*;

pub fn debug_backdrop() -> El {
    el().key("debug-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.62))
        .transition(backdrop_fade())
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_debug_panel())
}

fn info_row(label: &'static str, value: String) -> El {
    row()
        .w_full()
        .gap(10.0)
        .items_start()
        .child(
            text(label)
                .font(T_MICRO)
                .color(muted())
                .w(78.0),
        )
        .child(
            text(value)
                .font(T_MICRO)
                .color(text2())
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
}

pub fn debug_panel(s: &AppState, viewport: Viewport) -> El {
    let width = viewport.fit_width(560.0);
    let accent = crate::theme::accent();
    let accent_fg = accent_ink(accent);
    let close_btn = el().key("debug-close")
        .role("button")
        .label("关闭调试面板")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(34.0, 34.0)
        .radius(9.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.09))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_debug_panel())
        .child(icon(&icons::CLOSE, 16.0).color(text2()));

    let header = row()
        .w_full()
        .justify_between()
        .items_start()
        .gap(12.0)
        .child(
            col()
                .gap(3.0)
                .child(text("DEBUG").font(T_DRAWER_EYEBROW).color(accent_fg))
                .child(
                    text("调试面板")
                        .font(TextStyle::new(21.0, 750.0).tracking(-0.3))
                        .color(foreground()),
                )

        )
        .child(close_btn);

    let exe_path = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|e| format!("无法获取：{e}"));
    let config_dir = crate::config_dir().display().to_string();
    let log_path = crate::config_dir().join("restart.log").display().to_string();
    let mode = if cfg!(debug_assertions) {
        "Debug 构建"
    } else {
        "Release 构建"
    };
    let info = col()
        .w_full()
        .gap(8.0)
        .padding(14.0)
        .radius(12.0)
        .fill(panel_muted_bg())
        .border(1.0, card_border())
        .child(info_row(
            "版本",
            format!(
                "v{} · {} · {}",
                crate::update::CURRENT_VERSION,
                appdock_core::profile::channel_label(),
                mode
            ),
        ))
        .child(info_row("进程", format!("PID {}", std::process::id())))
        .child(info_row("程序路径", exe_path))
        .child(info_row("配置目录", config_dir))
        .child(info_row("重启日志", log_path));

    let restart = el().key("debug-restart-app")
        .role("button")
        .label("重新构建并重启 AppDock")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(52.0)
        .px(14.0)
        .radius(11.0)
        .fill(accent)
        .hover_brightness(1.07)
        .press_scale(0.985)
        .on_press(|s: &mut AppState, tx: &mut Tx| s.console_debug_restart(tx))
        .child(
            row()
                .w_full()
                .gap(10.0)
                .items_center()
                .child(icon(&icons::REFRESH, 17.0).color(Color::WHITE))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("重启 AppDock")
                                .font(TextStyle::new(13.0, 700.0))
                                .color(Color::WHITE),
                        )
                        .child(
                            text("开发环境自动重新编译最新代码，再启动新实例")
                                .font(TextStyle::new(10.5, 500.0))
                                .color(Color::WHITE.alpha(0.82)),
                        ),
                ),
        );

    let test_tidy = el().key("debug-test-layout-tidy")
        .role("button")
        .label("测试整理桌面动画")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(52.0)
        .px(14.0)
        .radius(11.0)
        .fill(accent.alpha(0.10))
        .border(1.0, accent.alpha(0.34))
        .hover_fill(accent.alpha(0.16))
        .press_scale(0.985)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.debug_test_layout_tidy())
        .child(
            row()
                .w_full()
                .gap(10.0)
                .items_center()
                .child(icon(&icons::SPARKLE, 17.0).color(accent_fg))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("测试整理桌面动画")
                                .font(TextStyle::new(13.0, 700.0))
                                .color(foreground()),
                        )
                        .child(
                            text("反转桌面项顺序并播放一次整理动画（不写入配置，可撤销）")
                                .font(TextStyle::new(10.5, 500.0))
                                .color(muted()),
                        ),
                ),
        );

    let config_btn = el().key("debug-open-config")
        .role("button")
        .label("打开配置目录")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(34.0)
        .px(12.0)
        .radius(9.0)
        .gap(6.0)
        .items_center()
        .fill(overlay(0.04))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.09))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_config_dir())
        .child(icon(&icons::FOLDER, 14.0).color(text2()))
        .child(
            text("打开配置目录")
                .font(T_SMALL)
                .color(foreground()),
        );



    let mut body = col()
        .w_full()
        .gap(14.0)
        .child(header)
        .child(info)
        .child(test_tidy)
        .child(restart);
    if let Some(error) = s.debug_error.as_ref() {
        body = body.child(
            col()
                .w_full()
                .padding(10.0)
                .radius(9.0)
                .fill(overlay(0.05))
                .border(1.0, overlay(0.10))
                .child(
                    text(format!("重启未执行：{error}"))
                        .font(T_SMALL)
                        .color(danger_soft())
                        .wrap(),
                ),
        );
    }
    body = body.child(row().w_full().justify_start().child(config_btn));


    let card = col()
        .key("debug-panel")
        .role("dialog")
        .label("调试面板")
        .w(width)
        .padding(22.0)
        .gap(12.0)
        .radius(20.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .modal_tx(true, |s: &mut AppState, _tx: &mut Tx| s.close_debug_panel())
        .on_escape(|s: &mut AppState, _tx: &mut Tx| s.close_debug_panel())
        .child(body);

    el().key("debug-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(card)
}
