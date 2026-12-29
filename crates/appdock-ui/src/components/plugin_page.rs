//! 顶级插件页面渲染器：与「控制台」「软件库」同级的整页界面。
//!
//! 页面使用与插件小组件相同的声明式 UI 协议与渲染器，但以整页滚动容器承载，
//! 支持输入框、按钮动作、加载/错误占位与重试。

use crate::i18n::text;
use appdock_core::plugins::{PluginSurface, PluginUiNode};
use rune::{Align, Chord, Cursor, El, KeyEvent, LoopSpec, ScrollSpec, Tx, col, el, icon, row};

use crate::{AppState, Page};
use crate::components::common::accent_ink;
use crate::components::console::widgets::{
    PluginTarget, render_topbar_tree, render_tree, render_tree_at,
};
use crate::components::plugin_dialog::{build_dialog_overlays, strip_dialogs};
use crate::icons;
use crate::theme::*;

fn plugin_accent() -> rune::Color {
    crate::theme::accent()
}

fn shortcut_overlay_open(s: &AppState) -> bool {
    s.settings_open
        || s.debug_open
        || s.activity_open
        || s.market.open
        || s.assistant.open
        || s.ai_confirm.is_some()
        || s.console_widget_modal.is_some()
        || s.detail_modal.is_some()
        || s.nav_menu_open
}

fn dispatch_page_shortcut(
    s: &mut AppState,
    plugin_id: &str,
    page_id: &str,
    ev: &KeyEvent,
    tx: &Tx,
) -> bool {
    if tx.key_repeat() || shortcut_overlay_open(s) {
        return false;
    }
    let Some(shortcuts) = s
        .plugins
        .enabled_page_def(plugin_id, page_id)
        .map(|def| def.shortcuts.clone())
    else {
        return false;
    };
    if shortcuts.is_empty() {
        return false;
    }
    for shortcut in shortcuts {
        let Ok(chord) = Chord::parse(&shortcut.chord) else {
            continue;
        };
        if chord.matches_tx(ev, tx) {
            s.plugin_page_action(plugin_id, page_id, shortcut.action, shortcut.args);
            return true;
        }
    }
    false
}

/// 当前激活插件页声明的键盘快捷键兜底入口（焦点不在插件页控件上时由窗口 `on_key` 调用）。
pub fn plugin_page_shortcut(s: &mut AppState, ev: &KeyEvent, tx: &Tx) -> bool {
    if s.page != Page::Plugin {
        return false;
    }
    let Some((plugin_id, page_id)) = s.active_plugin_page.clone() else {
        return false;
    };
    dispatch_page_shortcut(s, &plugin_id, &page_id, ev, tx)
}

fn page_prefix(plugin_id: &str, page_id: &str) -> String {
    format!("plugin-page-{plugin_id}-{page_id}")
}

fn node_surface(node: &PluginUiNode) -> PluginSurface {
    match node {
        PluginUiNode::Col(layout) | PluginUiNode::Row(layout) => layout.surface,
        _ => PluginSurface::None,
    }
}

fn strip_sidebar_surface(node: PluginUiNode) -> PluginUiNode {
    match node {
        PluginUiNode::Col(mut layout) => {
            layout.surface = PluginSurface::None;
            PluginUiNode::Col(layout)
        }
        PluginUiNode::Row(mut layout) => {
            layout.surface = PluginSurface::None;
            PluginUiNode::Row(layout)
        }
        other => other,
    }
}

/// 识别插件页的标准页面壳：根 `row` 包含两个子节点，且第一个子节点标记 `surface: "sidebar"`。
/// 命中后由宿主拆分并渲染为与软件库一致的「通高侧栏 + 主内容区」布局。
fn split_sidebar_shell(node: &PluginUiNode) -> Option<(PluginUiNode, PluginUiNode)> {
    let PluginUiNode::Row(root) = node else {
        return None;
    };
    if root.children.len() != 2 || node_surface(&root.children[0]) != PluginSurface::Sidebar {
        return None;
    }
    let sidebar = strip_sidebar_surface(root.children[0].clone());
    let main = root.children[1].clone();
    Some((sidebar, main))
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
    hint: Option<String>,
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

    let mut card = col()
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
        );
    if let Some(hint) = hint {
        card = card.child(
            text(hint)
                .font(T_SMALL)
                .color(warn_soft())
                .align(Align::Center)
                .wrap()
                .max_w(520.0),
        );
    }
    card.child(buttons)
}

fn protocol_hint(error: &str) -> Option<String> {
    appdock_core::plugins::is_ui_protocol_error(error).then(|| {
        "插件使用了当前 AppDock 不支持的 UI 协议特性，请升级 AppDock 或回退插件版本".to_string()
    })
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
    let content = render_topbar_tree(s, &target, pending_visible, topbar);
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
        return error_card(
            &prefix,
            plugin_id,
            page_id,
            "插件页面不可用",
            reason,
            None,
            false,
        );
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
            protocol_hint(err),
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
            None,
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
    let (sidebar_ui, main_ui) = match split_sidebar_shell(&body_ui) {
        Some((sidebar, main)) => (Some(sidebar), main),
        None => (None, body_ui),
    };
    let ui_el = render_tree(s, &target, pending_visible, &main_ui);
    let accent = plugin_accent();

    // 状态提示（操作进行中 / 失败 / 刷新失败）全部作为悬浮层渲染，不参与页面排版，
    // 避免每次操作时把整页内容上下顶动、造成“整页刷新并重排”的错觉。
    // 与软件库内容区共用同一套页面留白，插件页和内置页切换时标题、面板边缘保持对齐。
    let body = col()
        .key(format!("{prefix}-body"))
        .w_full()
        .pt(PAGE_PAD_TOP)
        .px(PAGE_PAD_X)
        .pb(PAGE_PAD_BOTTOM)
        .gap(10.0)
        .child(ui_el);

    let mut main_region = col()
        .key(format!("{prefix}-main"))
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .gap(0.0);
    if fill {
        main_region = main_region.child(body.grow(1.0).min_h(0.0));
    } else {
        main_region = main_region.child(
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

    let shell = if let Some(sidebar_ui) = &sidebar_ui {
        row()
            .key(format!("{prefix}-shell"))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(0.0)
            .child(
                col()
                    .key(format!("{prefix}-sidebar"))
                    .w(PAGE_SIDEBAR_W)
                    .h_full()
                    .min_h(0.0)
                    .pt(PAGE_SIDEBAR_PAD_TOP)
                    .pb(PAGE_SIDEBAR_PAD_BOTTOM)
                    .pl(PAGE_SIDEBAR_PAD_X)
                    .pr(PAGE_SIDEBAR_PAD_X)
                    .gap(0.0)
                    .fill(page_sidebar_bg())
                    .border_sides([0.0, 1.0, 0.0, 0.0], overlay(0.06))
                    .child(render_tree_at(
                        s,
                        &target,
                        pending_visible,
                        sidebar_ui,
                        "sidebar",
                    )),
            )
            .child(main_region)
    } else {
        main_region
    };

    let mut root = col()
        .key(format!("{prefix}-root"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(0.0)
        .transition(rise_transition())
        .child(shell);
    if s
        .plugins
        .enabled_page_def(plugin_id, page_id)
        .is_some_and(|def| !def.shortcuts.is_empty())
    {
        let shortcut_plugin_id = plugin_id.to_string();
        let shortcut_page_id = page_id.to_string();
        root = root.on_key_preview(move |s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
            dispatch_page_shortcut(s, &shortcut_plugin_id, &shortcut_page_id, ev, tx)
        });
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

    let key_prefix = format!("plugin-dialog-{plugin_id}");
    for overlay in build_dialog_overlays(
        s,
        &target,
        pending_visible,
        &dialogs,
        &key_prefix,
        "plugin-dialog",
    ) {
        root = root.child(overlay.backdrop);
        root = root.child(overlay.panel);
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
    // 插件页面的 action 失败不再在页面内渲染操作失败浮层：
    // 统一走全局通知（右下角 Toast + 活动中心记录，见 lib.rs 的 ActionFailed 处理）。
    // 页面内只保留数据状态类提示（刷新失败）。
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
    use appdock_core::plugins::{
        PluginAlign, PluginDialog, PluginLayout, PluginSurface, PluginTone,
    };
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
                markdown: false,
                compact: false,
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
            radius: None,
            scroll: false,
            surface: PluginSurface::None,
            drag: None,

            click: None,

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
