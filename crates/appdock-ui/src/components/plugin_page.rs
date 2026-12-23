//! 顶级插件页面渲染器：与「控制台」「软件库」同级的整页界面。
//!
//! 页面使用与插件小组件相同的声明式 UI 协议与渲染器，但以整页滚动容器承载，
//! 支持输入框、按钮动作、加载/错误占位与重试。

use appdock_core::plugins::{
    PluginAlign, PluginDialog, PluginLayout, PluginSurface, PluginTone, PluginUiNode,
};
use rune::tok::TextStyle;
use rune::{Align, Cursor, El, LoopSpec, ScrollSpec, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::components::common::accent_ink;
use crate::components::console::widgets::{
    PluginTarget, plugin_icon, render_tree, render_tree_at,
};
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
                s.settings_section = crate::SettingsSection::Plugins;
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

/// 从页面 UI 树中抽出 `dialog` 节点：正文照常渲染，弹窗由宿主作为页面内浮层渲染。
fn strip_dialogs(node: &PluginUiNode, dialogs: &mut Vec<PluginDialog>) -> Option<PluginUiNode> {
    match node {
        PluginUiNode::Dialog(dialog) => {
            dialogs.push(dialog.clone());
            None
        }
        PluginUiNode::Col(layout) => {
            let mut next = layout.clone();
            next.children = layout
                .children
                .iter()
                .filter_map(|child| strip_dialogs(child, dialogs))
                .collect();
            Some(PluginUiNode::Col(next))
        }
        PluginUiNode::Row(layout) => {
            let mut next = layout.clone();
            next.children = layout
                .children
                .iter()
                .filter_map(|child| strip_dialogs(child, dialogs))
                .collect();
            Some(PluginUiNode::Row(next))
        }
        other => Some(other.clone()),
    }
}

fn dialog_tone_color(tone: PluginTone, accent: rune::Color) -> rune::Color {
    match tone {
        PluginTone::Danger => danger_soft(),
        PluginTone::Warn => warn_soft(),
        PluginTone::Muted | PluginTone::Header | PluginTone::HeaderMuted => text2(),
        PluginTone::Ok | PluginTone::Accent | PluginTone::Default => accent_ink(accent),
    }
}

fn dialog_overlays(
    s: &AppState,
    target: &PluginTarget,
    pending: bool,
    plugin_id: &str,
    page_id: &str,
    dialogs: &[PluginDialog],
) -> Vec<El> {
    let accent = plugin_accent();
    let mut out = Vec::new();
    for (index, dialog) in dialogs.iter().enumerate() {
        let dismiss = dialog
            .dismiss_action
            .clone()
            .map(|action| (action, dialog.dismiss_args.clone()));

        let mut backdrop = el()
            .key(format!("plugin-dialog-{plugin_id}-{index}-backdrop"))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .backdrop_blur(10.0)
            .fill(scrim(0.62))
            .transition(overlay_fade());
        if let Some((action, args)) = dismiss.clone() {
            let plugin_id = plugin_id.to_string();
            let page_id = page_id.to_string();
            backdrop = backdrop.on_press(move |s: &mut AppState, _tx: &mut Tx| {
                s.plugin_page_action(&plugin_id, &page_id, action.clone(), args.clone());
            });
        }
        out.push(backdrop);

        let mut card = col()
            .key(format!("plugin-dialog-{plugin_id}-{index}-card"))
            .role("dialog")
            .label(dialog.title.clone())
            .w(dialog.width)
            .padding(22.0)
            .gap(12.0)
            .radius(20.0)
            .clip_rounded(20.0)
            .fill(modal_bg())
            .border(1.0, overlay(0.14))
            .shadow(20.0, 60.0, black(if is_dark() { 0.60 } else { 0.22 }));

        let icon_color = dialog_tone_color(dialog.tone, accent);
        let mut header = row().w_full().items_center().gap(10.0);
        if let Some(name) = &dialog.icon {
            header = header.child(
                el().size(34.0, 34.0)
                    .radius(10.0)
                    .fill(icon_color.alpha(0.14))
                    .border(1.0, icon_color.alpha(0.24))
                    .center()
                    .child(icon(plugin_icon(name), 17.0).color(icon_color)),
            );
        }
        header = header.child(
            text(dialog.title.clone())
                .font(TextStyle::new(18.0, 750.0))
                .color(foreground())
                .wrap()
                .min_w(0.0)
                .grow(1.0),
        );
        if let Some((action, args)) = dismiss.clone() {
            let plugin_id = plugin_id.to_string();
            let page_id = page_id.to_string();
            header = header.child(
                el().key(format!("plugin-dialog-{}-{index}-close", dialog.key))
                    .role("button")
                    .label("关闭")
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .size(30.0, 30.0)
                    .radius(8.0)
                    .center()
                    .fill(overlay(0.04))
                    .hover_fill(overlay(0.10))
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.plugin_page_action(&plugin_id, &page_id, action.clone(), args.clone());
                    })
                    .child(icon(&icons::CLOSE, 14.0).color(text2())),
            );
        }
        card = card.child(header);

        if !dialog.children.is_empty() {
            let body = PluginUiNode::Col(PluginLayout {
                gap: 10.0,
                align: PluginAlign::Stretch,
                justify: PluginAlign::Start,
                wrap: false,
                grow: false,
                width: None,
                height: None,
                pad_x: None,
                pad_y: None,
                scroll: false,
                surface: PluginSurface::None,
                children: dialog.children.clone(),
            });
            card = card.child(render_tree_at(
                s,
                target,
                pending,
                &body,
                &format!("dialog-{index}-body"),
            ));
        }

        if let Some((action, args)) = dismiss {
            let plugin_id = plugin_id.to_string();
            let page_id = page_id.to_string();
            let escape_plugin = plugin_id.clone();
            let escape_page = page_id.clone();
            let escape_action = action.clone();
            let escape_args = args.clone();
            card = card
                .modal_tx(true, move |s: &mut AppState, _tx: &mut Tx| {
                    s.plugin_page_action(&plugin_id, &page_id, action.clone(), args.clone());
                })
                .on_escape(move |s: &mut AppState, _tx: &mut Tx| {
                    s.plugin_page_action(
                        &escape_plugin,
                        &escape_page,
                        escape_action.clone(),
                        escape_args.clone(),
                    );
                });
        }

        out.push(
            row().key(format!("plugin-dialog-{plugin_id}-{index}-layer"))
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .transition(modal_transition())
                .child(card),
        );
    }
    out
}

/// 顶级插件页面返回的顶栏工具栏（`topbar` 字段），渲染到宿主顶栏动态入口区。
pub fn page_topbar(s: &AppState, plugin_id: &str, page_id: &str) -> Option<El> {
    if s.plugins.page_blocked_reason(plugin_id, page_id).is_some() {
        return None;
    }
    let render = s.plugins.page_state(plugin_id, page_id)?;
    let topbar = render.topbar.as_ref()?;
    let pending_visible = render.pending_action.is_some()
        && render
            .pending_since
            .is_none_or(|since| s.dock.clock - since >= 0.35);
    let target = PluginTarget::Page {
        plugin_id: plugin_id.to_string(),
        page_id: page_id.to_string(),
    };
    let content = render_tree_at(s, &target, pending_visible, topbar, "topbar");
    Some(
        row()
            .key(format!("plugin-page-topbar-{plugin_id}-{page_id}"))
            .no_window_drag()
            .items_center()
            .child(content),
    )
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
            .is_none_or(|since| s.dock.clock - since >= 0.35);
    let mut dialogs = Vec::new();
    let body_ui = strip_dialogs(ui, &mut dialogs).unwrap_or(PluginUiNode::Spacer);
    let ui_el = render_tree(s, &target, pending_visible, &body_ui);
    let accent = plugin_accent();

    // 状态提示（操作进行中 / 失败 / 刷新失败）全部作为悬浮层渲染，不参与页面排版，
    // 避免每次操作时把整页内容上下顶动、造成“整页刷新并重排”的错觉。
    let body = col()
        .key(format!("{prefix}-body"))
        .w_full()
        .pt(14.0)
        .px(24.0)
        .pb(if fill { 16.0 } else { 26.0 })
        .gap(10.0)
        .child(ui_el);

    let mut root = col()
        .key(format!("{prefix}-root"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(0.0)
        .transition(rise_transition());
    if fill {
        root = root.child(body.grow(1.0).min_h(0.0));
    } else {
        root = root.child(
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
        );
    }

    // 下拉选择器展开时，用透明点击层承接外部点击：关闭菜单并吞掉这次点击；菜单本身已 raise 到最上层。
    if s.plugin_select_open.is_some() {
        root = root.child(
            el().key(format!("{prefix}-select-backdrop"))
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(rune::Color::TRANSPARENT)
                .transition(rune::Transition::none())
                .on_press(|s: &mut AppState, _tx: &mut Tx| {
                    s.plugin_select_open = None;
                }),
        );
    }

    // 弹窗浮层先追加，pending / notices 再追加，保证操作提示显示在弹窗之上。
    for overlay in dialog_overlays(s, &target, pending_visible, plugin_id, page_id, &dialogs) {
        root = root.child(overlay);
    }

    if pending_visible && render.pending_action.is_some() {
        root = root.child(
            row()
                .key(format!("{prefix}-pending"))
                .pin(None, Some(8.0), Some(24.0), None)
                .transition(rune::Transition::none())
                .h(28.0)
                .px(12.0)
                .gap(6.0)
                .items_center()
                .radius(9.0)
                .backdrop_blur(8.0).fill(floating_bg())
                .border(1.0, accent.alpha(0.32))
                .shadow(6.0, 16.0, crate::theme::overlay(0.35))
                .child(
                    icon(&icons::REFRESH, 12.0)
                        .color(accent_ink(accent))
                        .looping(LoopSpec::rotation(0.9).essential(true)),
                )
                .child(
                    text("正在处理操作…")
                        .font(T_MICRO)
                        .color(accent_ink(accent))
                        .truncate(),
                ),
        );
    }

    let mut notices = col()
        .key(format!("{prefix}-notices"))
        .pin(Some(24.0), Some(8.0), Some(24.0), None)
        .transition(rune::Transition::none())
        .gap(6.0);
    let mut has_notice = false;
    if let Some(err) = &render.action_error {
        has_notice = true;
        notices = notices.child(
            row()
                .key(format!("{prefix}-action-error"))
                .w_full()
                .px(10.0)
                .py(6.0)
                .gap(6.0)
                .items_center()
                .radius(9.0)
                .backdrop_blur(8.0).fill(floating_bg())
                .border(1.0, danger_a(0.32))
                .shadow(6.0, 16.0, crate::theme::overlay(0.35))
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
    if let Some(err) = &render.error
        && !pending_visible
    {
        has_notice = true;
        notices = notices.child(
            row()
                .key(format!("{prefix}-refresh-error"))
                .w_full()
                .px(10.0)
                .py(6.0)
                .gap(6.0)
                .items_center()
                .radius(9.0)
                .backdrop_blur(8.0).fill(floating_bg())
                .border(1.0, warn_a(0.32))
                .shadow(6.0, 16.0, crate::theme::overlay(0.35))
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
    if has_notice {
        root = root.child(notices);
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use appdock_core::plugins::{PluginLayout, PluginSurface};
    use serde_json::json;

    #[test]
    fn strip_dialogs_extracts_dialog_and_keeps_body() {
        let dialog = PluginDialog {
            key: "add-repo-dialog".into(),
            title: "添加仓库".into(),
            icon: Some("plus".into()),
            tone: PluginTone::Accent,
            width: 620.0,
            dismiss_action: Some("toggleAdd".into()),
            dismiss_args: json!({}),
            children: vec![PluginUiNode::Input {
                key: "repoPath".into(),
                value: String::new(),
                placeholder: String::new(),
                label: "路径".into(),
                multiline: false,
                submit_action: None,
                submit_args: json!({}),
                change_action: None,
                change_args: json!({}),
                change_delay_ms: 600,
                grow: false,
            }],
        };
        let page = PluginUiNode::Col(PluginLayout {
            gap: 0.0,
            align: PluginAlign::Stretch,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            scroll: false,
            surface: PluginSurface::None,
            children: vec![
                PluginUiNode::Spacer,
                PluginUiNode::Dialog(dialog),
                PluginUiNode::Divider,
            ],
        });
        let mut dialogs = Vec::new();
        let stripped = strip_dialogs(&page, &mut dialogs).expect("body col remains");
        let PluginUiNode::Col(layout) = stripped else {
            panic!("expected col");
        };
        assert_eq!(layout.children.len(), 2);
        assert!(matches!(layout.children[0], PluginUiNode::Spacer));
        assert!(matches!(layout.children[1], PluginUiNode::Divider));
        assert_eq!(dialogs.len(), 1);
        assert_eq!(dialogs[0].key, "add-repo-dialog");
        assert_eq!(dialogs[0].dismiss_action.as_deref(), Some("toggleAdd"));
        assert_eq!(dialogs[0].children.len(), 1);
    }
}
