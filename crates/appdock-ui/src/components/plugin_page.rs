//! 顶级插件页面渲染器：与「控制台」「软件库」同级的整页界面。
//!
//! 页面使用与插件小组件相同的声明式 UI 协议与渲染器，但以整页滚动容器承载，
//! 支持输入框、按钮动作、加载/错误占位与重试。

use rune::{Align, Cursor, El, LoopSpec, ScrollSpec, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::components::common::accent_ink;
use crate::components::console::widgets::{PluginTarget, render_tree};
use crate::icons;
use crate::theme::*;

fn plugin_accent() -> rune::Color {
    crate::theme::accent()
}

fn page_prefix(plugin_id: &str, page_id: &str) -> String {
    format!("plugin-page-{plugin_id}-{page_id}")
}

fn loading_card(prefix: &str, label: &str) -> El {
    col()
        .key(format!("{prefix}-loading"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .gap(8.0)
        .child(
            icon(&icons::REFRESH, 22.0)
                .color(muted())
                .looping(LoopSpec::rotation(0.9).essential(true)),
        )
        .child(text(label.to_string()).font(T_SMALL).color(muted()))
}

fn action_button(
    key: String,
    label: &str,
    content: El,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(34.0)
        .px(14.0)
        .radius(17.0)
        .gap(6.0)
        .center()
        .fill(overlay(0.06))
        .border(1.0, overlay(0.09))
        .hover_fill(overlay(0.10))
        .on_press(action)
        .child(content)
}

fn error_card(
    prefix: &str,
    plugin_id: &str,
    page_id: &str,
    title: &str,
    message: String,
    can_retry: bool,
) -> El {
    let mut buttons = row().gap(8.0).items_center();
    if can_retry {
        let pid = plugin_id.to_string();
        let pg = page_id.to_string();
        buttons = buttons.child(action_button(
            format!("{prefix}-retry"),
            "重新加载页面",
            row()
                .gap(6.0)
                .items_center()
                .child(icon(&icons::REFRESH, 13.0).color(text2()))
                .child(text("重试").font(T_BTN).color(foreground())),
            move |s: &mut AppState, _tx: &mut Tx| s.plugin_page_retry(&pid, &pg),
        ));
    }
    buttons = buttons
        .child(action_button(
            format!("{prefix}-reload"),
            "重新加载插件",
            row()
                .gap(6.0)
                .items_center()
                .child(icon(&icons::REFRESH, 13.0).color(text2()))
                .child(text("重新加载插件").font(T_BTN).color(foreground())),
            |s: &mut AppState, _tx: &mut Tx| s.plugin_reload(),
        ))
        .child(action_button(
            format!("{prefix}-settings"),
            "打开插件设置",
            row()
                .gap(6.0)
                .items_center()
                .child(icon(&icons::GEAR, 13.0).color(text2()))
                .child(text("插件设置").font(T_BTN).color(foreground())),
            |s: &mut AppState, _tx: &mut Tx| {
                s.settings_open = true;
            },
        ));

    col()
        .key(format!("{prefix}-error"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .gap(8.0)
        .padding(24.0)
        .child(icon(&icons::SHIELD, 28.0).color(danger_soft()))
        .child(
            text(title.to_string())
                .font(T_EMPTY_TITLE)
                .color(foreground())
                .align(Align::Center),
        )
        .child(
            text(message)
                .font(T_SMALL)
                .color(text2())
                .align(Align::Center)
                .wrap()
                .max_lines(6)
                .max_w(520.0),
        )
        .child(buttons)
}

pub fn plugin_page(s: &AppState, plugin_id: &str, page_id: &str) -> El {
    let prefix = page_prefix(plugin_id, page_id);
    if let Some(reason) = s.plugins.page_blocked_reason(plugin_id, page_id) {
        return error_card(&prefix, plugin_id, page_id, "插件页面不可用", reason, false);
    }
    let Some(render) = s.plugins.page_state(plugin_id, page_id) else {
        return loading_card(&prefix, "正在加载插件页面…");
    };
    if let Some(err) = &render.error
        && render.ui.is_none()
    {
        return error_card(
            &prefix,
            plugin_id,
            page_id,
            "插件页面加载失败",
            err.clone(),
            true,
        );
    }
    let Some(ui) = &render.ui else {
        if render.loading {
            return loading_card(&prefix, "正在加载插件页面…");
        }
        return error_card(
            &prefix,
            plugin_id,
            page_id,
            "插件页面没有内容",
            "插件没有返回可渲染的界面".into(),
            true,
        );
    };

    let fill = s
        .plugins
        .enabled_page_def(plugin_id, page_id)
        .is_some_and(|p| p.fill);
    let target = PluginTarget::Page {
        plugin_id: plugin_id.to_string(),
        page_id: page_id.to_string(),
    };
    let pending_visible = render.pending_action.is_some()
        && render
            .pending_since
            .is_none_or(|since| s.dock.clock - since >= 0.18);
    let ui_el = render_tree(s, &target, pending_visible, ui);
    let accent = plugin_accent();

    let mut body = col()
        .key(format!("{prefix}-body"))
        .w_full()
        .pt(14.0)
        .px(24.0)
        .pb(if fill { 16.0 } else { 26.0 })
        .gap(10.0);

    if pending_visible
        && let Some(action) = &render.pending_action
    {
        body = body.child(
            row()
                .key(format!("{prefix}-pending"))
                .w_full()
                .h(28.0)
                .px(10.0)
                .gap(6.0)
                .items_center()
                .radius(9.0)
                .fill(accent.alpha(0.10))
                .border(1.0, accent.alpha(0.24))
                .child(
                    icon(&icons::REFRESH, 12.0)
                        .color(accent_ink(accent))
                        .looping(LoopSpec::rotation(0.9).essential(true)),
                )
                .child(
                    text(format!("正在执行 {action}…"))
                        .font(T_MICRO)
                        .color(accent_ink(accent))
                        .truncate(),
                ),
        );
    }
    if let Some(err) = &render.action_error {
        body = body.child(
            row()
                .key(format!("{prefix}-action-error"))
                .w_full()
                .px(10.0)
                .py(6.0)
                .gap(6.0)
                .items_center()
                .radius(9.0)
                .fill(danger_a(0.10))
                .border(1.0, danger_a(0.26))
                .child(icon(&icons::INFO, 12.0).color(danger_soft()))
                .child(
                    text(format!("操作失败：{err}"))
                        .font(T_MICRO)
                        .color(danger_soft())
                        .wrap()
                        .max_lines(3)
                        .min_w(0.0)
                        .grow(1.0),
                ),
        );
    }
    if let Some(err) = &render.error {
        body = body.child(
            row()
                .key(format!("{prefix}-refresh-error"))
                .w_full()
                .px(10.0)
                .py(6.0)
                .gap(6.0)
                .items_center()
                .radius(9.0)
                .fill(warn_a(0.10))
                .border(1.0, warn_a(0.24))
                .child(icon(&icons::INFO, 12.0).color(warn_soft()))
                .child(
                    text(format!("刷新失败：{err}（显示上次结果）"))
                        .font(T_MICRO)
                        .color(warn_soft())
                        .wrap()
                        .max_lines(3)
                        .min_w(0.0)
                        .grow(1.0),
                ),
        );
    }
    body = body.child(ui_el);

    let root = col()
        .key(format!("{prefix}-root"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(0.0)
        .transition(rise_transition());
    if fill {
        root.child(body.grow(1.0).min_h(0.0))
    } else {
        root.child(
            col()
                .key(format!("{prefix}-scroll"))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .shrink_by(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        )
    }
}
