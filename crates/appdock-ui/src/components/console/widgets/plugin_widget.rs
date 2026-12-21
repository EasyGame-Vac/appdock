//! 插件组件通用渲染器：把插件返回的声明式 UI 树渲染为 AppDock 原生 Rune 组件。

use appdock_core::plugins::{PluginAlign, PluginLayout, PluginTextSize, PluginTone, PluginUiNode};
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, Icon, ScrollSpec, Tx, col, el, icon, row, spacer, text};
use serde_json::Value;

use crate::AppState;
use crate::components::common::accent_ink;
use crate::icons;
use crate::theme::*;

const PLUGIN_ACCENT: u32 = 0x62c8ff;

struct RenderCtx {
    item_id: u64,
}

fn tone_color(tone: PluginTone, accent: Color) -> Color {
    match tone {
        PluginTone::Default => foreground(),
        PluginTone::Muted => muted(),
        PluginTone::Ok => ok_soft(),
        PluginTone::Warn => warn_soft(),
        PluginTone::Danger => danger_soft(),
        PluginTone::Accent => accent_ink(accent),
    }
}

fn tone_surface(tone: PluginTone, accent: Color) -> (Color, Color) {
    match tone {
        PluginTone::Default => (overlay(0.06), overlay(0.10)),
        PluginTone::Muted => (overlay(0.04), overlay(0.07)),
        PluginTone::Ok => (ok_a(0.12), ok_a(0.28)),
        PluginTone::Warn => (warn_a(0.12), warn_a(0.28)),
        PluginTone::Danger => (danger_a(0.12), danger_a(0.28)),
        PluginTone::Accent => (accent.alpha(0.14), accent.alpha(0.32)),
    }
}

fn style_for_size(size: PluginTextSize) -> TextStyle {
    match size {
        PluginTextSize::Body => TextStyle::new(12.5, 500.0).lh(19.0),
        PluginTextSize::Small => T_SMALL,
        PluginTextSize::Micro => T_MICRO,
        PluginTextSize::Title => TextStyle::new(16.0, 700.0),
    }
}

fn plugin_icon(name: &str) -> &'static Icon {
    match name {
        "terminal" => &icons::TERMINAL,
        "folder" => &icons::FOLDER,
        "refresh" => &icons::REFRESH,
        "play" => &icons::PLAY,
        "stop" => &icons::STOP,
        "download" => &icons::DOWNLOAD,
        "note" => &icons::NOTE,
        "music" => &icons::MUSIC,
        "grid" => &icons::GRID,
        "sparkle" => &icons::SPARKLE,
        "info" => &icons::INFO,
        "shield" => &icons::SHIELD,
        "close" => &icons::CLOSE,
        "plus" => &icons::PLUS,
        "arrow-right" => &icons::ARROW_RIGHT,
        "arrow-left" => &icons::ARROW_LEFT,
        "console" => &icons::CONSOLE,
        "updates" => &icons::UPDATES,
        "activity" => &icons::ACTIVITY,
        "clock" => &icons::CLOCK,
        "system" => &icons::SYSTEM,
        "code" => &icons::CODE,
        "design" => &icons::DESIGN,
        "media" => &icons::MEDIA,
        "gamepad" => &icons::GAMEPAD,
        "monitor" => &icons::MONITOR,
        "sun" => &icons::SUN,
        "moon" => &icons::MOON,
        "gear" => &icons::GEAR,
        "bell" => &icons::BELL,
        "search" => &icons::SEARCH,
        "check" => &icons::CHECK,
        "trash" => &icons::TRASH,
        "volume" => &icons::VOLUME,
        "volume-off" => &icons::VOLUME_OFF,
        "pin" => &icons::PIN,
        "prev" => &icons::PREV,
        "next" => &icons::NEXT,
        "pause" => &icons::PAUSE,
        _ => &icons::SPARKLE,
    }
}

fn apply_align_col(base: El, align: PluginAlign) -> El {
    match align {
        PluginAlign::Start => base.items_start(),
        PluginAlign::Center => base.items_center(),
        PluginAlign::End => base.items_end(),
        PluginAlign::Stretch => base,
    }
}

fn apply_justify(base: El, justify: PluginAlign) -> El {
    match justify {
        PluginAlign::Start | PluginAlign::Stretch => base.justify_start(),
        PluginAlign::Center => base.justify_center(),
        PluginAlign::End => base.justify_end(),
    }
}

fn apply_row_align(base: El, align: PluginAlign) -> El {
    match align {
        PluginAlign::Start | PluginAlign::Stretch => base.items_start(),
        PluginAlign::Center => base.items_center(),
        PluginAlign::End => base.items_end(),
    }
}

fn render_layout(
    ctx: &RenderCtx,
    is_row: bool,
    layout: &PluginLayout,
    path: &str,
    depth: usize,
) -> El {
    let accent = hex(PLUGIN_ACCENT);
    let mut node = if is_row {
        let base = row()
            .key(format!("plugin-node-{}-{path}", ctx.item_id))
            .gap(layout.gap)
            .min_w(0.0);
        let base = apply_row_align(base, layout.align);
        let base = apply_justify(base, layout.justify);
        if layout.wrap {
            base.flex_wrap()
        } else {
            base
        }
    } else {
        let base = col()
            .key(format!("plugin-node-{}-{path}", ctx.item_id))
            .gap(layout.gap)
            .min_w(0.0);
        let base = apply_align_col(base, layout.align);
        apply_justify(base, layout.justify)
    };
    if is_row {
        node = node.w_full();
    } else {
        node = node.w_full();
    }
    if layout.grow {
        node = node.grow(1.0).min_h(0.0);
    }
    let _ = accent;
    for (index, child) in layout.children.iter().enumerate() {
        let child_path = format!("{path}-{index}");
        node = node.child(render_node(ctx, child, &child_path, depth + 1));
    }
    node
}

fn render_node(ctx: &RenderCtx, ui: &PluginUiNode, path: &str, depth: usize) -> El {
    let accent = hex(PLUGIN_ACCENT);
    let key = format!("plugin-node-{}-{path}", ctx.item_id);
    match ui {
        PluginUiNode::Col(layout) => render_layout(ctx, false, layout, path, depth),
        PluginUiNode::Row(layout) => render_layout(ctx, true, layout, path, depth),
        PluginUiNode::Spacer => spacer().key(key),
        PluginUiNode::Divider => el().key(key).w_full().h(1.0).fill(overlay(0.09)),
        PluginUiNode::Text {
            text: content,
            tone,
            size,
            grow,
            truncate,
            wrap,
            max_lines,
        } => {
            let color = tone_color(*tone, accent);
            let mut t = text(content.clone())
                .key(key.clone())
                .font(style_for_size(*size))
                .color(color);
            if *grow {
                t = t.grow(1.0).min_w(0.0);
            }
            if *truncate {
                t = t.truncate();
            } else if *wrap {
                t = t.wrap();
            }
            if let Some(lines) = max_lines {
                t = t.max_lines(*lines as usize);
            }
            t
        }
        PluginUiNode::Badge {
            text: content,
            tone,
            dot,
        } => {
            let fg = tone_color(*tone, accent);
            let (bg, border) = tone_surface(*tone, accent);
            let mut pill = el().key(key)
                .h(22.0)
                .px(8.0)
                .radius(11.0)
                .fill(bg)
                .border(1.0, border);
            if *dot {
                pill = pill
                    .gap(5.0)
                    .center_y()
                    .child(el().size(5.0, 5.0).radius(2.5).fill(fg))
                    .child(text(content.clone()).font(T_BADGE).color(fg));
            } else {
                pill = pill.center().child(text(content.clone()).font(T_BADGE).color(fg));
            }
            pill
        }
        PluginUiNode::Icon { name, size, tone } => {
            let fg = tone_color(*tone, accent);
            icon(plugin_icon(name), *size).key(key).color(fg)
        }
        PluginUiNode::Progress { value, tone } => {
            let fg = tone_color(*tone, accent);
            let fill = if *value > 0.0 {
                el().key(format!("{key}-fill"))
                    .h(5.0)
                    .w_frac(value.clamp(0.0, 1.0))
                    .radius(2.5)
                    .fill(fg)
            } else {
                el().key(format!("{key}-fill")).h(5.0).w(0.0)
            };
            el().key(key)
                .w_full()
                .h(5.0)
                .radius(2.5)
                .fill(overlay(0.10))
                .child(fill)
        }
        PluginUiNode::Button {
            key: plugin_key,
            label,
            icon: icon_name,
            tone,
            disabled,
            action,
            args,
            grow,
        } => {
            let fg = match tone {
                PluginTone::Default => foreground(),
                _ => tone_color(*tone, accent),
            };
            let (bg, border) = tone_surface(*tone, accent);
            let hover_bg = match tone {
                PluginTone::Danger => danger_a(0.20),
                PluginTone::Ok => ok_a(0.20),
                PluginTone::Warn => warn_a(0.20),
                PluginTone::Accent => accent.alpha(0.24),
                PluginTone::Default => overlay(0.10),
                PluginTone::Muted => overlay(0.08),
            };
            let mut btn = el().key(format!("{key}-btn-{plugin_key}"))
                .h(32.0)
                .px(12.0)
                .radius(16.0)
                .gap(6.0)
                .center_y()
                .fill(bg)
                .border(1.0, border);
            if *grow {
                btn = btn.grow(1.0).justify_center();
            } else {
                btn = btn.center();
            }
            if !*disabled {
                let item_id = ctx.item_id;
                let action = action.clone();
                let args: Value = args.clone();
                btn = btn
                    .role("button")
                    .label(label.clone())
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .hover_fill(hover_bg)
                    .press_scale(0.97)
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.plugin_widget_action(item_id, action.clone(), args.clone())
                    });
            } else {
                btn = btn.opacity(0.45);
            }
            if let Some(ic) = icon_name {
                btn = btn.child(icon(plugin_icon(ic), 13.0).color(fg));
            }
            btn.child(text(label.clone()).font(T_BTN).color(fg))
        }
    }
}

fn plugin_error_card(
    item_id: u64,
    title: &str,
    message: String,
    can_retry: bool,
    can_reload: bool,
) -> El {
    let mut buttons = row().gap(8.0).items_center();
    if can_retry {
        buttons = buttons.child(
            el().key(format!("plugin-widget-{item_id}-retry"))
                .role("button")
                .label("重新加载插件组件")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(32.0)
                .px(13.0)
                .radius(16.0)
                .gap(6.0)
                .center()
                .fill(overlay(0.06))
                .border(1.0, overlay(0.09))
                .hover_fill(overlay(0.10))
                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    s.plugin_retry_widget(item_id)
                })
                .child(icon(&icons::REFRESH, 13.0).color(text2()))
                .child(text("重试").font(T_BTN).color(foreground())),
        );
    }
    if can_reload {
        buttons = buttons.child(
            el().key(format!("plugin-widget-{item_id}-reload"))
                .role("button")
                .label("重新加载插件")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(32.0)
                .px(13.0)
                .radius(16.0)
                .gap(6.0)
                .center()
                .fill(overlay(0.06))
                .border(1.0, overlay(0.09))
                .hover_fill(overlay(0.10))
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.plugin_reload())
                .child(icon(&icons::REFRESH, 13.0).color(text2()))
                .child(text("重新加载").font(T_BTN).color(foreground())),
        );
    }
    buttons = buttons.child(
        el().key(format!("plugin-widget-{item_id}-settings"))
            .role("button")
            .label("打开插件设置")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(32.0)
            .px(13.0)
            .radius(16.0)
            .gap(6.0)
            .center()
            .fill(overlay(0.06))
            .border(1.0, overlay(0.09))
            .hover_fill(overlay(0.10))
            .on_press(|s: &mut AppState, _tx: &mut Tx| {
                s.settings_open = true;
            })
            .child(icon(&icons::GEAR, 13.0).color(text2()))
            .child(text("插件设置").font(T_BTN).color(foreground())),
    );

    col()
        .key(format!("plugin-widget-{item_id}-error"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .items_center()
        .justify_center()
        .gap(8.0)
        .padding(8.0)
        .child(icon(&icons::SHIELD, 24.0).color(danger_soft()))
        .child(
            text(title)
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
                .max_lines(5)
                .max_w(360.0),
        )
        .child(buttons)
}

fn loading_card(item_id: u64, label: &str) -> El {
    col()
        .key(format!("plugin-widget-{item_id}-loading"))
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .gap(8.0)
        .child(icon(&icons::REFRESH, 22.0).color(muted()))
        .child(text(label.to_string()).font(T_SMALL).color(muted()))
}

pub fn render(s: &AppState, item_id: u64, plugin_id: &str, widget_id: &str) -> El {
    if let Some(reason) = s.plugins.widget_blocked_reason(plugin_id, widget_id) {
        return plugin_error_card(
            item_id,
            "插件组件不可用",
            reason,
            false,
            true,
        );
    }
    let Some(render) = s.plugins.renders.get(&item_id) else {
        return loading_card(item_id, "正在加载插件组件…");
    };
    if let Some(err) = &render.error
        && render.ui.is_none()
    {
        return plugin_error_card(
            item_id,
            "插件组件加载失败",
            err.clone(),
            true,
            true,
        );
    }
    let Some(ui) = &render.ui else {
        if render.loading {
            return loading_card(item_id, "正在加载插件组件…");
        }
        return plugin_error_card(
            item_id,
            "插件组件没有内容",
            "插件没有返回可渲染的界面".into(),
            true,
            true,
        );
    };

    let ctx = RenderCtx { item_id };
    let ui_el = render_node(&ctx, ui, "root", 0);
    let mut root = col()
        .key(format!("plugin-widget-{item_id}"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(6.0);
    if let Some(action) = &render.pending_action {
        root = root.child(
            row()
                .key(format!("plugin-widget-{item_id}-pending"))
                .w_full()
                .h(24.0)
                .px(8.0)
                .gap(6.0)
                .items_center()
                .radius(8.0)
                .fill(hex(PLUGIN_ACCENT).alpha(0.10))
                .border(1.0, hex(PLUGIN_ACCENT).alpha(0.24))
                .child(icon(&icons::REFRESH, 12.0).color(accent_ink(hex(PLUGIN_ACCENT))))
                .child(
                    text(format!("正在执行 {action}…"))
                        .font(T_MICRO)
                        .color(accent_ink(hex(PLUGIN_ACCENT)))
                        .truncate(),
                ),
        );
    }
    if let Some(err) = &render.action_error {
        root = root.child(
            row()
                .key(format!("plugin-widget-{item_id}-action-error"))
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(6.0)
                .items_center()
                .radius(8.0)
                .fill(danger_a(0.10))
                .border(1.0, danger_a(0.26))
                .child(icon(&icons::INFO, 12.0).color(danger_soft()))
                .child(
                    text(format!("操作失败：{err}"))
                        .font(T_MICRO)
                        .color(danger_soft())
                        .wrap()
                        .max_lines(2)
                        .min_w(0.0)
                        .grow(1.0),
                ),
        );
    }
    if let Some(err) = &render.error {
        root = root.child(
            row()
                .key(format!("plugin-widget-{item_id}-refresh-error"))
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(6.0)
                .items_center()
                .radius(8.0)
                .fill(warn_a(0.10))
                .border(1.0, warn_a(0.24))
                .child(icon(&icons::INFO, 12.0).color(warn_soft()))
                .child(
                    text(format!("刷新失败：{err}（显示上次结果）"))
                        .font(T_MICRO)
                        .color(warn_soft())
                        .wrap()
                        .max_lines(2)
                        .min_w(0.0)
                        .grow(1.0),
                ),
        );
    }
    root = root.child(
        col()
            .key(format!("plugin-widget-{item_id}-scroll"))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .shrink_by(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(ui_el),
    );
    root
}
