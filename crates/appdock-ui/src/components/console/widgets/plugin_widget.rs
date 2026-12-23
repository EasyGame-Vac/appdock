//! 插件组件通用渲染器：把插件返回的声明式 UI 树渲染为 AppDock 原生 Rune 组件。

use crate::i18n::text;
use appdock_core::plugins::{
    PluginAlign, PluginLayout, PluginSelect, PluginSurface, PluginTextSize, PluginTone,
    PluginUiNode,
};
use rune::tok::TextStyle;
use rune::{
    Align, Color, Cursor, DragPayload, El, Icon, LoopSpec, ScrollSpec, TextEdit, Tx, col, el,
    icon, row, spacer,
};
use serde_json::Value;

use crate::AppState;
use crate::components::common::accent_ink;
use crate::icons;
use crate::theme::*;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PluginDragPayload {
    group: String,
    id: String,
}

fn plugin_accent() -> Color {
    crate::theme::accent()
}

/// 声明式 UI 的宿主实例：控制台小组件或顶级插件页面。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginTarget {
    Widget(u64),
    Page { plugin_id: String, page_id: String },
}

impl PluginTarget {
    fn node_key(&self, path: &str) -> String {
        match self {
            PluginTarget::Widget(item_id) => format!("plugin-node-{item_id}-{path}"),
            PluginTarget::Page { plugin_id, page_id } => {
                format!("plugin-page-node-{plugin_id}-{page_id}-{path}")
            }
        }
    }
}

struct RenderCtx {
    target: PluginTarget,
    /// 当前实例有 action 正在执行：按钮统一置灰且不响应点击，避免点击被静默丢弃。
    pending: bool,
}

impl RenderCtx {
    fn observe_card_press(&self, el: El) -> El {
        match &self.target {
            PluginTarget::Widget(item_id) => super::observe_card_press(*item_id, el),
            PluginTarget::Page { .. } => el,
        }
    }
}

fn input_edit_for<'a>(s: &'a mut AppState, target: &PluginTarget, key: &str) -> &'a mut TextEdit {
    match target {
        PluginTarget::Widget(item_id) => s.plugins.input_edit_mut(*item_id, key),
        PluginTarget::Page { plugin_id, page_id } => {
            s.plugins.page_input_edit_mut(plugin_id, page_id, key)
        }
    }
}

fn dispatch_action(s: &mut AppState, target: &PluginTarget, action: String, args: Value) {
    match target {
        PluginTarget::Widget(item_id) => s.plugin_widget_action(*item_id, action, args),
        PluginTarget::Page { plugin_id, page_id } => {
            s.plugin_page_action(plugin_id, page_id, action, args)
        }
    }
}

fn tone_color(tone: PluginTone, accent: Color) -> Color {
    match tone {
        PluginTone::Default => foreground(),
        PluginTone::Muted => muted(),
        PluginTone::Ok => ok_soft(),
        PluginTone::Warn => warn_soft(),
        PluginTone::Danger => danger_soft(),
        PluginTone::Accent => accent_ink(accent),
        PluginTone::Header => crate::theme::header_text(),
        PluginTone::HeaderMuted => crate::theme::header_muted(),
    }
}

fn tone_surface(tone: PluginTone, accent: Color) -> (Color, Color) {
    match tone {
        PluginTone::Default => (overlay(0.05), overlay(0.08)),
        PluginTone::Muted => (overlay(0.035), overlay(0.06)),
        PluginTone::Ok => (ok_a(0.10), ok_a(0.22)),
        PluginTone::Warn => (warn_a(0.10), warn_a(0.22)),
        PluginTone::Danger => (danger_a(0.10), danger_a(0.22)),
        PluginTone::Accent => (accent.alpha(0.12), accent.alpha(0.22)),
        PluginTone::Header | PluginTone::HeaderMuted => (white(0.10), white(0.20)),
    }
}

fn style_for_size(size: PluginTextSize) -> TextStyle {
    match size {
        PluginTextSize::Body => TextStyle::new(13.0, 500.0).lh(19.0),
        PluginTextSize::Small => T_SMALL,
        PluginTextSize::Micro => T_MICRO,
        PluginTextSize::Title => TextStyle::new(17.0, 700.0),
    }
}

pub(crate) fn plugin_icon(name: &str) -> &'static Icon {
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
        PluginAlign::Stretch => base.items_stretch(),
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
        PluginAlign::Start => base.items_start(),
        PluginAlign::Center => base.items_center(),
        PluginAlign::End => base.items_end(),
        PluginAlign::Stretch => base.items_stretch(),
    }
}

fn render_layout(
    s: &AppState,
    ctx: &RenderCtx,
    is_row: bool,
    layout: &PluginLayout,
    path: &str,
    depth: usize,
) -> El {
    let mut node = if is_row {
        let base = row()
            .key(ctx.target.node_key(path))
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
            .key(ctx.target.node_key(path))
            .gap(layout.gap)
            .min_w(0.0);
        let base = apply_align_col(base, layout.align);
        apply_justify(base, layout.justify)
    };
    if let Some(width) = layout.width {
        node = node.w(width).shrink_by(0.0);
    } else {
        node = node.w_full();
    }
    if let Some(height) = layout.height {
        node = node.h(height);
    }
    if let Some(px) = layout.pad_x {
        node = node.px(px);
    }
    if let Some(py) = layout.pad_y {
        node = node.py(py);
    }
    if layout.grow {
        node = node.grow(1.0).min_w(0.0).min_h(0.0);
    }
    if layout.scroll {
        node = node
            .shrink_by(0.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            });
    }
    match layout.surface {
        PluginSurface::None => {}
        PluginSurface::Panel => {
            node = node
                .fill(crate::theme::panel_bg())
                .border(1.0, overlay(0.11));
        }
        PluginSurface::Muted => {
            node = node
                .fill(crate::theme::panel_muted_bg())
                .border(1.0, overlay(0.08));
        }
        PluginSurface::Header => {
            node = node.fill(crate::theme::header_bg());
        }
    }
    for (index, child) in layout.children.iter().enumerate() {
        let child_path = format!("{path}-{index}");
        node = node.child(render_node(s, ctx, child, &child_path, depth + 1));
    }
    if let Some(drag) = &layout.drag {
        if drag.source {
            let group = drag.group.clone();
            let id = drag.id.clone();
            let label = drag.label.clone().unwrap_or_else(|| "拖动排序".into());
            node = node
                .cursor(Cursor::Grab)
                .drag_threshold(4.0)
                .on_drag_payload(move |_: &AppState| {
                    Some(DragPayload::tagged(
                        "appdock/plugin",
                        PluginDragPayload {
                            group: group.clone(),
                            id: id.clone(),
                        },
                    ))
                })
                .drag_preview_label(label);
        }
        if let Some(action) = &drag.action {
            let expected_group = drag.group.clone();
            let target = ctx.target.clone();
            let drop_id = drag.id.clone();
            let action = action.clone();
            let base_args = drag.args.clone();
            node = node
                .accepts_payload(move |_: &AppState, payload: &DragPayload| {
                    payload
                        .downcast_ref::<PluginDragPayload>()
                        .is_some_and(|source| source.group == expected_group)
                })
                .on_payload_drop(
                    move |s: &mut AppState, payload: &DragPayload, _point, _tx: &mut Tx| {
                        let Some(source) = payload.downcast_ref::<PluginDragPayload>() else {
                            return;
                        };
                        if source.id == drop_id {
                            return;
                        }
                        let mut merged = base_args.as_object().cloned().unwrap_or_default();
                        merged.insert("from".into(), Value::String(source.id.clone()));
                        merged.insert("to".into(), Value::String(drop_id.clone()));
                        dispatch_action(s, &target, action.clone(), Value::Object(merged));
                    },
                );
        }
    }
    node
}

fn render_node(s: &AppState, ctx: &RenderCtx, ui: &PluginUiNode, path: &str, depth: usize) -> El {
    let accent = plugin_accent();
    let key = ctx.target.node_key(path);
    match ui {
        PluginUiNode::Col(layout) => render_layout(s, ctx, false, layout, path, depth),
        PluginUiNode::Row(layout) => render_layout(s, ctx, true, layout, path, depth),
        PluginUiNode::Spacer => spacer().key(key),
        PluginUiNode::Divider => el().key(key).w_full().h(1.0).fill(overlay(0.07)),
        PluginUiNode::Text {
            text: content,
            tone,
            size,
            grow,
            truncate,
            wrap,
            max_lines,
            mono,
            background,
        } => {
            let color = tone_color(*tone, accent);
            let style = style_for_size(*size);
            let style = if *mono { style.mono() } else { style };
            let mut t = text(content.clone())
                .key(key.clone())
                .font(style)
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
            if let Some(bg_tone) = background {
                let bg = match bg_tone {
                    PluginTone::Ok => ok_a(if is_dark() { 0.16 } else { 0.15 }),
                    PluginTone::Danger => danger_a(if is_dark() { 0.16 } else { 0.12 }),
                    PluginTone::Warn => warn_a(0.14),
                    PluginTone::Accent => accent.alpha(0.10),
                    PluginTone::Header | PluginTone::HeaderMuted => Color::TRANSPARENT,
                    _ => overlay(0.04),
                };
                t = t
                    .w_full()
                    .fill(bg)
                    .px(8.0)
                    .py(2.0)
                    .radius(4.0);
            }
            t
        }
        PluginUiNode::Input {
            key: input_key,
            value,
            placeholder,
            label,
            multiline,
            submit_action,
            submit_args,
            change_action,
            change_args,
            change_delay_ms,
            grow,
        } => {
            let fallback = TextEdit::new(value.clone());
            let edit = match &ctx.target {
                PluginTarget::Widget(item_id) => s.plugins.input(*item_id, input_key),
                PluginTarget::Page { plugin_id, page_id } => {
                    s.plugins.page_input(plugin_id, page_id, input_key)
                }
            }
            .unwrap_or(&fallback);
            let mut field = rune::text_input(edit, TextStyle::new(12.5, 500.0).lh(19.0))
                .key(format!("{key}-input-{input_key}"))
                .label(if label.is_empty() {
                    input_key.clone()
                } else {
                    label.clone()
                })
                .color(foreground())
                .px(10.0)
                .py(if *multiline { 8.0 } else { 0.0 })
                .radius(8.0)
                .fill(overlay(0.035))
                .border(1.0, overlay(0.08))
                .shrink_by(0.0);
            if !placeholder.is_empty() {
                field = field.placeholder(placeholder.clone(), muted());
            }
            if *multiline {
                field = field
                    .min_h(52.0)
                    .return_inserts_newline(true);
                if !*grow {
                    field = field.h(72.0);
                }
            } else {
                field = field.single_line().h(34.0).align_y(Align::Center);
            }
            if *grow {
                field = field.grow(1.0).min_w(0.0);
            } else {
                field = field.w_full();
            }
            let edit_target = ctx.target.clone();
            let edit_key = input_key.clone();
            field = field.on_edit(move |s: &mut AppState| {
                input_edit_for(s, &edit_target, &edit_key)
            });
            if let Some(action) = submit_action {
                let target = ctx.target.clone();
                let action = action.clone();
                let args: Value = submit_args.clone();
                field = field.on_submit(move |s: &mut AppState, _tx: &mut Tx| {
                    dispatch_action(s, &target, action.clone(), args.clone())
                });
            }
            if let Some(action) = change_action {
                let target = ctx.target.clone();
                let input_key = input_key.clone();
                let action = action.clone();
                let args = change_args.clone();
                let delay_ms = *change_delay_ms;
                field = field.on_input_change(move |s: &mut AppState, tx: &mut Tx| {
                    s.plugin_input_changed(
                        &target,
                        &input_key,
                        action.clone(),
                        args.clone(),
                        delay_ms,
                    );
                    tx.wake_after(std::time::Duration::from_millis(delay_ms as u64));
                });
            }
            if ctx.pending {
                field = field.read_only(true).opacity(0.6);
            }
            ctx.observe_card_press(field)
        }
        PluginUiNode::Badge {
            text: content,
            tone,
            dot,
        } => {
            let fg = match tone {
                PluginTone::Default => text2(),
                _ => tone_color(*tone, accent),
            };
            let (bg, border) = tone_surface(*tone, accent);
            let mut pill = el().key(key)
                .h(21.0)
                .px(7.0)
                .radius(6.0)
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
        PluginUiNode::Checkbox {
            key: checkbox_key,
            checked,
            label,
            action,
            args,
            disabled,
        } => {
            let mut box_el = el().key(format!("{key}-checkbox-{checkbox_key}"))
                .size(18.0, 18.0)
                .radius(5.0)
                .center()
                .fill(if *checked { accent } else { overlay(0.03) })
                .border(
                    1.0,
                    if *checked {
                        accent
                    } else {
                        overlay(0.14)
                    },
                );
            if *checked {
                box_el = box_el.child(icon(&icons::CHECK, 12.0).color(Color::WHITE));
            }
            if !*disabled && !ctx.pending {
                let target = ctx.target.clone();
                let checkbox_key = checkbox_key.clone();
                let action = action.clone();
                let args: Value = args.clone();
                box_el = box_el
                    .role("checkbox")
                    .label(label.clone())
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .hover_fill(overlay(0.06))
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| match &target {
                        PluginTarget::Page { plugin_id, page_id } => s.plugin_page_checkbox_action(
                            plugin_id,
                            page_id,
                            &checkbox_key,
                            action.clone(),
                            args.clone(),
                        ),
                        _ => dispatch_action(s, &target, action.clone(), args.clone()),
                    });
            } else {
                box_el = box_el.opacity(0.45);
            }
            ctx.observe_card_press(box_el)
        }
        PluginUiNode::Select(select) => {
            let PluginSelect {
                key: select_key,
                value,
                placeholder,
                action,
                args,
                options,
                grow,
                disabled,
            } = select;
            let select_id = format!("{key}::{}", select_key);
            let is_open =
                !*disabled && !ctx.pending && s.plugin_select_is_open(&select_id);
            let selected = options.iter().find(|opt| opt.value == *value);
            let mut trigger = el()
                .key(format!("{key}-trigger"))
                .role("combobox")
                .label(format!(
                    "{}：{}",
                    placeholder,
                    selected.map(|o| o.label.as_str()).unwrap_or(placeholder.as_str())
                ))
                .w_full()
                .h(34.0)
                .px(10.0)
                .gap(6.0)
                .items_center()
                .radius(10.0)
                .fill(if is_open { overlay(0.08) } else { overlay(0.05) })
                .border(
                    1.0,
                    if is_open {
                        accent.alpha(0.55)
                    } else {
                        overlay(0.10)
                    },
                )
                .hover_fill(overlay(0.08));
            if let Some(opt) = selected {
                if let Some(ic) = &opt.icon {
                    trigger = trigger.child(
                        icon(plugin_icon(ic), 14.0).color(tone_color(opt.tone, accent)),
                    );
                }
                trigger = trigger.child(
                    text(opt.label.clone())
                        .font(T_BTN)
                        .color(foreground())
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                );
                if let Some(badge) = &opt.badge {
                    let fg = tone_color(opt.tone, accent);
                    let (bg, border) = tone_surface(opt.tone, accent);
                    trigger = trigger.child(
                        el().key(format!("{key}-selected-badge"))
                            .h(21.0)
                            .px(7.0)
                            .radius(6.0)
                            .fill(bg)
                            .border(1.0, border)
                            .center()
                            .child(text(badge.clone()).font(T_BADGE).color(fg)),
                    );
                }
            } else {
                trigger = trigger.child(
                    text(placeholder.clone())
                        .font(T_BTN)
                        .color(muted())
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                );
            }
            trigger = trigger.child(
                icon(&icons::CHEVRON_DOWN, 14.0).color(muted()),
            );
            if !*disabled && !ctx.pending {
                let toggle_id = select_id.clone();
                trigger = trigger
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.plugin_select_toggle(&toggle_id);
                    });
            } else {
                trigger = trigger.opacity(0.45);
            }
            let trigger = ctx.observe_card_press(trigger);

            let mut wrapper = col()
                .key(format!("{key}-select"))
                .gap(0.0)
                .min_w(0.0);
            if *grow {
                wrapper = wrapper.grow(1.0).min_w(0.0);
            } else {
                wrapper = wrapper.w_full();
            }
            wrapper = wrapper.child(trigger);

            if is_open {
                let mut menu = col()
                    .key(format!("{key}-menu"))
                    .pin(Some(0.0), Some(38.0), Some(0.0), None)
                    .gap(2.0)
                    .padding(4.0)
                    .radius(10.0)
                    .fill(crate::theme::modal_bg())
                    .backdrop_blur(10.0)
                    .border(1.0, overlay(0.14))
                    .shadow(16.0, 36.0, black(if is_dark() { 0.55 } else { 0.20 }))
                    .raise();
                if options.is_empty() {
                    menu = menu.child(
                        row().key(format!("{key}-empty"))
                            .w_full()
                            .h(32.0)
                            .px(8.0)
                            .items_center()
                            .child(text("没有可选项").font(T_SMALL).color(muted())),
                    );
                } else {
                    for (index, opt) in options.iter().enumerate() {
                        let is_selected = opt.value == *value;
                        let mut option_el = el()
                            .key(format!("{key}-option-{index}"))
                            .role("option")
                            .label(opt.label.clone())
                            .w_full()
                            .h(32.0)
                            .px(8.0)
                            .gap(6.0)
                            .items_center()
                            .radius(7.0)
                            .hover_fill(overlay(0.08));
                        if is_selected {
                            option_el = option_el.fill(accent.alpha(0.12));
                        }
                        if !opt.disabled && !ctx.pending {
                            let target = ctx.target.clone();
                            let action = action.clone();
                            let base_args = args.clone();
                            let option = opt.clone();
                            let close_id = select_id.clone();
                            option_el = option_el
                                .focusable(true)
                                .press_on_return()
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                                    s.plugin_select_close(&close_id);
                                    let mut merged = base_args
                                        .as_object()
                                        .cloned()
                                        .unwrap_or_default();
                                    merged.insert(
                                        "value".into(),
                                        Value::String(option.value.clone()),
                                    );
                                    if let Some(Value::Object(extra)) = &option.args {
                                        for (k, v) in extra {
                                            merged.insert(k.clone(), v.clone());
                                        }
                                    }
                                    dispatch_action(
                                        s,
                                        &target,
                                        action.clone(),
                                        Value::Object(merged),
                                    );
                                });
                        } else {
                            option_el = option_el.opacity(0.45);
                        }
                        if let Some(ic) = &opt.icon {
                            option_el = option_el.child(
                                icon(plugin_icon(ic), 14.0)
                                    .color(tone_color(opt.tone, accent)),
                            );
                        }
                        let label_color = if is_selected {
                            accent_ink(accent)
                        } else if opt.disabled {
                            muted()
                        } else {
                            foreground()
                        };
                        option_el = option_el.child(
                            text(opt.label.clone())
                                .font(T_BTN)
                                .color(label_color)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        );
                        if let Some(badge) = &opt.badge {
                            let fg = tone_color(opt.tone, accent);
                            let (bg, border) = tone_surface(opt.tone, accent);
                            option_el = option_el.child(
                                el().key(format!("{key}-option-{index}-badge"))
                                    .h(21.0)
                                    .px(7.0)
                                    .radius(6.0)
                                    .fill(bg)
                                    .border(1.0, border)
                                    .center()
                                    .child(text(badge.clone()).font(T_BADGE).color(fg)),
                            );
                        }
                        if is_selected {
                            option_el = option_el.child(
                                icon(&icons::CHECK, 13.0).color(accent_ink(accent)),
                            );
                        }
                        menu = menu.child(option_el);
                    }
                }
                wrapper = wrapper.child(menu);
            }
            wrapper
        }
        PluginUiNode::Dialog(dialog) => {
            let layout = PluginLayout {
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
                surface: PluginSurface::Panel,
                drag: None,
                 children: dialog.children.clone(),
            };
            render_layout(s, ctx, false, &layout, path, depth + 1)
        }
        PluginUiNode::Button {
            key: _,
            label,
            icon: icon_name,
            tone,
            disabled,
            action,
            args,
            grow,
            primary,
            align_start,
        } => {
            let solid = match tone {
                PluginTone::Ok => ok(),
                PluginTone::Warn => warn(),
                PluginTone::Danger => danger(),
                _ => accent,
            };
            let (fg, bg, border, hover_bg) = if *primary {
                (Color::WHITE, solid, solid, solid)
            } else {
                let (bg, border) = tone_surface(*tone, accent);
                let fg = match tone {
                    PluginTone::Default => foreground(),
                    PluginTone::Muted => text2(),
                    _ => tone_color(*tone, accent),
                };
                let hover = match tone {
                    PluginTone::Danger => danger_a(0.16),
                    PluginTone::Ok => ok_a(0.16),
                    PluginTone::Warn => warn_a(0.16),
                    PluginTone::Accent => accent.alpha(0.18),
                    PluginTone::Default => overlay(0.08),
                    PluginTone::Muted => overlay(0.06),
                    PluginTone::Header | PluginTone::HeaderMuted => white(0.16),
                };
                (fg, bg, border, hover)
            };
            let mut btn = el().key(format!("{key}-btn"))
                .h(30.0)
                .px(11.0)
                .radius(8.0)
                .gap(6.0)
                .center_y()
                .fill(bg)
                .border(1.0, border);
            if *grow {
                btn = btn.grow(1.0);
                if *align_start {
                    btn = btn.justify_start();
                } else {
                    btn = btn.justify_center();
                }
            } else {
                btn = btn.center();
            }
            if !*disabled && !ctx.pending {
                let target = ctx.target.clone();
                let action = action.clone();
                let args: Value = args.clone();
                btn = btn
                    .role("button")
                    .label(label.clone())
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .press_scale(0.98);
                if *primary {
                    btn = btn.hover_brightness(1.07);
                } else {
                    btn = btn.hover_fill(hover_bg);
                }
                btn = btn.on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    dispatch_action(s, &target, action.clone(), args.clone())
                });
            } else {
                btn = btn.opacity(0.45);
            }
            if let Some(ic) = icon_name {
                btn = btn.child(icon(plugin_icon(ic), 13.0).color(fg));
            }
            ctx.observe_card_press(btn.child(text(label.clone()).font(T_BTN).color(fg)))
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
                s.settings_section = crate::SettingsSection::Plugins;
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
        .child(
            icon(&icons::REFRESH, 22.0)
                .color(muted())
                .looping(LoopSpec::rotation(0.9).essential(true)),
        )
        .child(text(label.to_string()).font(T_SMALL).color(muted()))
}

/// 将插件返回的声明式 UI 树渲染为原生 Rune 组件（组件与页面共用）。
pub(crate) fn render_tree(
    s: &AppState,
    target: &PluginTarget,
    pending: bool,
    ui: &PluginUiNode,
) -> El {
    render_tree_at(s, target, pending, ui, "root")
}

/// 同 `render_tree`，但使用指定的根路径前缀，避免页面主体与顶栏工具栏节点 key 冲突。
pub(crate) fn render_tree_at(
    s: &AppState,
    target: &PluginTarget,
    pending: bool,
    ui: &PluginUiNode,
    root_path: &str,
) -> El {
    let ctx = RenderCtx {
        target: target.clone(),
        pending,
    };
    render_node(s, &ctx, ui, root_path, 0)
}

pub fn render(s: &AppState, item_id: u64, plugin_id: &str, widget_id: &str) -> El {
    if let Some(reason) = s.plugins.widget_blocked_reason(plugin_id, widget_id) {
        if s.plugins.preinstall_pending(plugin_id) {
            return loading_card(item_id, "正在预安装插件组件…");
        }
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

    let ui_pending = render.pending_action.is_some() && !render.pending_background;
    let body_ui = crate::components::plugin_dialog::strip_dialogs(ui, &mut Vec::new())
        .unwrap_or(PluginUiNode::Spacer);
    let ui_el = render_tree(s, &PluginTarget::Widget(item_id), ui_pending, &body_ui);
    let mut root = col()
        .key(format!("plugin-widget-{item_id}"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(6.0);
    if render.pending_action.is_some() && !render.pending_background {
        root = root.child(
            row()
                .key(format!("plugin-widget-{item_id}-pending"))
                .w_full()
                .h(24.0)
                .px(8.0)
                .gap(6.0)
                .items_center()
                .radius(8.0)
                .fill(plugin_accent().alpha(0.10))
                .border(1.0, plugin_accent().alpha(0.24))
                .child(icon(&icons::REFRESH, 12.0).color(accent_ink(plugin_accent())))
                .child(
                    text("正在处理操作…")
                        .font(T_MICRO)
                        .color(accent_ink(plugin_accent()))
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
    let scroll_key = format!("plugin-widget-{item_id}-scroll");
    let wheel_key = scroll_key.clone();
    root = root.child(
        col()
            .key(scroll_key)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .shrink_by(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .on_wheel(move |_s: &mut AppState, e: rune::WheelEvent, tx: &mut Tx| {
                // 指针在组件内容区时，纵向滚轮/双指滑动优先滚动组件自身；
                // 横向手势不拦截，继续交给控制台分页器翻页。
                let vertical = e.dy.abs() > 0.01 && e.dy.abs() >= e.dx.abs();
                if vertical && !e.touch {
                    tx.forward_wheel_to(wheel_key.clone());
                }
                false
            })
            .child(ui_el),
    );
    root
}
