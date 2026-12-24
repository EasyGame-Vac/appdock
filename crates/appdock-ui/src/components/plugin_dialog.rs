//! 声明式插件弹窗（`dialog` 节点）的宿主渲染：插件页面与小组件共用同一套
//! 提取、居中卡片、遮罩与关闭（`dismissAction` / Esc / 遮罩点击）逻辑。

use std::sync::Arc;

use appdock_core::plugins::{
    PluginAlign, PluginDialog, PluginLayout, PluginSurface, PluginTone, PluginUiNode,
};
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, Tx, col, el, icon, row};
use serde_json::Value;

use crate::AppState;
use crate::components::common::accent_ink;
use crate::components::console::widgets::{PluginTarget, plugin_icon, render_tree_at};
use crate::components::topbar::TOPBAR_HEIGHT;
use crate::i18n::text;
use crate::icons;
use crate::theme::*;

fn plugin_accent() -> Color {
    crate::theme::accent()
}

/// 从声明式 UI 树中抽出 `dialog` 节点：剩余正文继续渲染，弹窗由宿主作为浮层渲染。
pub(crate) fn strip_dialogs(
    node: &PluginUiNode,
    dialogs: &mut Vec<PluginDialog>,
) -> Option<PluginUiNode> {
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
        PluginUiNode::Split(split) => {
            let mut next = split.clone();
            next.children = split
                .children
                .iter()
                .filter_map(|child| strip_dialogs(child, dialogs))
                .collect();
            if next.children.len() < 2 {
                next.children.resize_with(2, || PluginUiNode::Spacer);
            }
            Some(PluginUiNode::Split(next))
        }
        other => Some(other.clone()),
    }
}

/// 仅提取弹窗节点（不克隆正文树），用于收集多个小组件实例的弹窗。
pub(crate) fn collect_dialogs(node: &PluginUiNode, dialogs: &mut Vec<PluginDialog>) {
    match node {
        PluginUiNode::Dialog(dialog) => dialogs.push(dialog.clone()),
        PluginUiNode::Col(layout) | PluginUiNode::Row(layout) => {
            for child in &layout.children {
                collect_dialogs(child, dialogs);
            }
        }
        PluginUiNode::Split(split) => {
            for child in &split.children {
                collect_dialogs(child, dialogs);
            }
        }
        _ => {}
    }
}

/// 按目标派发插件 action：页面走页面 action，组件走组件 action。
pub(crate) fn dispatch_target_action(
    s: &mut AppState,
    target: &PluginTarget,
    action: String,
    args: Value,
) {
    match target {
        PluginTarget::Page { plugin_id, page_id } => {
            s.plugin_page_action(plugin_id, page_id, action, args)
        }
        PluginTarget::Widget(item_id) => s.plugin_widget_action(*item_id, action, args),
    }
}

/// 一个弹窗的遮罩与居中卡片浮层（两者按顺序挂载到宿主根视图）。
pub(crate) struct DialogOverlay {
    pub backdrop: El,
    pub panel: El,
}

fn dialog_tone_color(tone: PluginTone, accent: Color) -> Color {
    match tone {
        PluginTone::Danger => danger_soft(),
        PluginTone::Warn => warn_soft(),
        PluginTone::Muted | PluginTone::Header | PluginTone::HeaderMuted => text2(),
        PluginTone::Ok | PluginTone::Accent | PluginTone::Default => accent_ink(accent),
    }
}

/// 为给定目标的 `dialog` 列表生成宿主弹窗浮层。
///
/// `key_prefix` 用于遮罩 / 卡片 / 浮层 key；`close_owner` 用于关闭按钮 key，
/// 保持页面原有 `plugin-dialog-<dialog.key>-<index>-close` 兼容。
pub(crate) fn build_dialog_overlays(
    s: &AppState,
    target: &PluginTarget,
    pending: bool,
    dialogs: &[PluginDialog],
    key_prefix: &str,
    close_owner: &str,
) -> Vec<DialogOverlay> {
    let accent = plugin_accent();
    let target = Arc::new(target.clone());
    let mut out = Vec::with_capacity(dialogs.len());
    for (index, dialog) in dialogs.iter().enumerate() {
        let dismiss = dialog
            .dismiss_action
            .clone()
            .map(|action| (action, dialog.dismiss_args.clone()));

        let mut backdrop = el()
            .key(format!("{key_prefix}-{index}-backdrop"))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .backdrop_blur(10.0)
            .fill(scrim(0.62))
            .transition(backdrop_fade());
        if let Some((action, args)) = dismiss.clone() {
            let target = Arc::clone(&target);
            backdrop = backdrop.on_press(move |s: &mut AppState, _tx: &mut Tx| {
                dispatch_target_action(s, &target, action.clone(), args.clone());
            });
        }

        let mut card = col()
            .key(format!("{key_prefix}-{index}-card"))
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
            let target = Arc::clone(&target);
            header = header.child(
                el().key(format!("{close_owner}-{}-{index}-close", dialog.key))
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
                        dispatch_target_action(s, &target, action.clone(), args.clone());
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
                radius: None,
                scroll: false,
                surface: PluginSurface::None,
                drag: None,
                click: None,
                children: dialog.children.clone(),
            });
            card = card.child(render_tree_at(
                s,
                &target,
                pending,
                &body,
                &format!("dialog-{index}-body"),
            ));
        }

        if let Some((action, args)) = dismiss {
            let target_modal = Arc::clone(&target);
            let target_escape = Arc::clone(&target);
            let (modal_action, modal_args) = (action.clone(), args.clone());
            card = card
                .modal_tx(true, move |s: &mut AppState, _tx: &mut Tx| {
                    dispatch_target_action(
                        s,
                        &target_modal,
                        modal_action.clone(),
                        modal_args.clone(),
                    );
                })
                .on_escape(move |s: &mut AppState, _tx: &mut Tx| {
                    dispatch_target_action(
                        s,
                        &target_escape,
                        action.clone(),
                        args.clone(),
                    );
                });
        } else {
            // 没有 dismissAction 时插件未提供关闭入口，但仍应按模态弹窗隔离背景。
            card = card.modal_trap();
        }

        out.push(DialogOverlay {
            backdrop,
            panel: row()
                .key(format!("{key_prefix}-{index}-layer"))
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .transition(modal_transition())
                .child(card),
        });
    }
    out
}

/// 控制台小组件返回的声明式 `dialog`：与页面同一套宿主浮层，仅在控制台页面挂载，
/// 遮罩/浮层由外层容器限制在顶栏以下内容区（顶栏仍可操作）。
pub(crate) fn widget_dialog_overlays(s: &AppState) -> Vec<El> {
    if s.page != crate::Page::Console {
        return Vec::new();
    }
    let mut out = Vec::new();
    for item in &s.console.items {
        let crate::console::DeskItemKind::Plugin {
            plugin_id,
            widget_id,
        } = &item.kind
        else {
            continue;
        };
        if crate::console::WidgetKind::from_plugin(plugin_id, widget_id).is_some() {
            continue;
        }
        if s.plugins
            .widget_blocked_reason(plugin_id, widget_id)
            .is_some()
        {
            continue;
        }
        let Some(render) = s.plugins.renders.get(&item.id) else {
            continue;
        };
        let Some(ui) = &render.ui else {
            continue;
        };
        let mut dialogs = Vec::new();
        collect_dialogs(ui, &mut dialogs);
        if dialogs.is_empty() {
            continue;
        }
        let target = PluginTarget::Widget(item.id);
        let pending = render.pending_action.is_some() && !render.pending_background;
        let key_prefix = format!("plugin-widget-dialog-{}", item.id);
        let close_owner = key_prefix.clone();
        let overlays = build_dialog_overlays(
            s,
            &target,
            pending,
            &dialogs,
            &key_prefix,
            &close_owner,
        );
        for (index, overlay) in overlays.into_iter().enumerate() {
            out.push(
                el().key(format!("{key_prefix}-{index}-area"))
                    .pin(Some(0.0), Some(TOPBAR_HEIGHT), Some(0.0), Some(0.0))
                    .child(overlay.backdrop)
                    .child(overlay.panel),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use appdock_core::plugins::{
        PluginManifest, PluginRenderResponse, PluginWidgetDef, parse_render_response,
    };
    use rune::{Env, Runtime};
    use serde_json::json;

    fn widget_dialog_ui() -> PluginRenderResponse {
        parse_render_response(&json!({
            "ok": true,
            "ui": {
                "type": "col",
                "children": [
                    {"type": "text", "text": "卡片正文"},
                    {
                        "type": "dialog",
                        "key": "confirm",
                        "title": "二级弹窗",
                        "icon": "sparkle",
                        "tone": "accent",
                        "width": 480,
                        "dismissAction": "closeDialog",
                        "dismissArgs": {"from": "host"},
                        "children": [
                            {"type": "text", "text": "弹窗内容"},
                            {"type": "button", "key": "ok", "label": "确定", "action": "confirm"}
                        ]
                    }
                ]
            }
        }))
        .expect("valid render response")
    }

    fn fake_widget_state(ui: PluginUiNode) -> AppState {
        let mut s = AppState::default();
        s.console.items.clear();
        s.console.slots.clear();
        s.console.pinned_apps.clear();
        s.console.page = 0;
        s.console.edit_mode = false;
        s.console.items.push(crate::console::DeskItem {
            id: 77,
            kind: crate::console::DeskItemKind::Plugin {
                plugin_id: "test.widget".into(),
                widget_id: "dialog".into(),
            },
            w: 3,
            h: 2,
        });
        let manifest = PluginManifest {
            id: "test.widget".into(),
            name: "测试组件".into(),
            version: "1.0.0".into(),
            description: String::new(),
            author: String::new(),
            api_version: 1,
            min_app_version: None,
            entry: vec!["node".into(), "main.mjs".into()],
            widgets: vec![PluginWidgetDef {
                id: "dialog".into(),
                title: "弹窗测试".into(),
                description: String::new(),
                icon: "sparkle".into(),
                min_w: 2,
                min_h: 2,
                default_w: 3,
                default_h: 2,
                refresh_secs: 0.0,
                hide_header: false,
            }],
            pages: Vec::new(),
            themes: Vec::new(),
            locales: Vec::new(),
            mcp_tools: Vec::new(),
            dir: std::path::PathBuf::from("test-widget"),
        };
        s.plugins.plugins = vec![crate::plugins::PluginInfo {
            dir: std::path::PathBuf::from("test-widget"),
            manifest: Some(manifest),
            error: None,
            enabled: true,
        }];
        s.plugins.test_insert_widget_render(77, ui);
        s
    }

    #[test]
    fn widget_dialog_is_extracted_and_mounted_as_host_overlay() {
        let response = widget_dialog_ui();
        let s = fake_widget_state(response.ui);
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);

        let elements = rt.elements();
        let keys: Vec<String> = elements
            .iter()
            .filter_map(|e| e.key.clone())
            .collect();
        assert!(
            keys.iter()
                .any(|k| k == "plugin-widget-dialog-77-0-backdrop"),
            "secondary dialog should render a host backdrop: {keys:?}"
        );
        assert!(
            keys.iter().any(|k| k == "plugin-widget-dialog-77-0-card"),
            "secondary dialog should render a host centered card"
        );
        assert!(
            keys.iter().any(|k| k == "plugin-node-77-dialog-0-body"),
            "dialog children should render inside the overlay card"
        );
        assert!(
            !keys.iter().any(|k| k.starts_with("plugin-node-77-root-1")),
            "dialog node must not be rendered inline inside the widget card"
        );
        let area = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("plugin-widget-dialog-77-0-area"))
            .expect("dialog overlay wrapper exists");
        assert_eq!(
            area.rect,
            [0.0, TOPBAR_HEIGHT, 1440.0, 900.0 - TOPBAR_HEIGHT],
            "widget dialog scrim/layer lives below the topbar"
        );
        let topbar = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("topbar"))
            .expect("topbar exists");
        assert_eq!(topbar.rect, [0.0, 0.0, 1440.0, TOPBAR_HEIGHT]);

        // 切到非控制台页面后不再挂载小组件弹窗。
        let mut s = fake_widget_state(widget_dialog_ui().ui);
        s.open_library_page();
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("plugin-widget-dialog-77-0-card")),
            "widget dialogs only mount on the console page"
        );
    }

    #[test]
    fn widget_dialog_without_dismiss_still_mounts_overlay() {
        let dialog = PluginDialog {
            key: "stuck".into(),
            title: "不可由宿主关闭".into(),
            icon: None,
            tone: PluginTone::Default,
            width: 360.0,
            dismiss_action: None,
            dismiss_args: Value::Null,
            children: vec![PluginUiNode::Spacer],
        };
        let ui = PluginUiNode::Col(PluginLayout {
            gap: 0.0,
            align: PluginAlign::Stretch,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            radius: None,
            scroll: false,
            surface: PluginSurface::None,
            drag: None,
            click: None,
            children: vec![PluginUiNode::Dialog(dialog)],
        });
        let s = fake_widget_state(ui);
        let overlays = widget_dialog_overlays(&s);
        assert_eq!(overlays.len(), 1);
    }
}
