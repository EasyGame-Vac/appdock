//! 插件组件通用渲染器：把插件返回的声明式 UI 树渲染为 AppDock 原生 Rune 组件。

use crate::i18n::text;
use appdock_core::plugins::{
    PluginAlign, PluginLayout, PluginSelect, PluginSurface, PluginTextSize, PluginTone,
    PluginUiNode,
};
use rune::tok::TextStyle;
use rune::{
    Align, Color, Cursor, DragPayload, El, Icon, Key, KeyEvent, LoopSpec, ScrollSpec, Span,
    TextEdit, Tx, col, el, icon, rich, row, spacer,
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

/// 该输入框是否属于官方笔记插件：Markdown 结构化识别只对笔记生效，避免影响其他插件的
/// 多行输入（列表续行、块样式等会改变编辑行为）。
fn notes_target(s: &AppState, target: &PluginTarget) -> bool {
    let plugin_id = match target {
        PluginTarget::Page { plugin_id, .. } => Some(plugin_id.as_str()),
        PluginTarget::Widget(item_id) => s.console.items.iter().find_map(|item| {
            if item.id != *item_id {
                return None;
            }
            match &item.kind {
                crate::console::DeskItemKind::Plugin { plugin_id, .. } => Some(plugin_id.as_str()),
                _ => None,
            }
        }),
    };
    plugin_id.is_some_and(crate::markdown_input::is_notes_plugin)
}

/// VS Code 式行操作组合键：`Alt+↑/↓` 移动行，`Alt+Shift+↑/↓` 复制行（多行输入框专用）。
///
/// 返回 `None` 表示不是行操作组合键，按键应继续走默认处理；`Some(changed)` 表示组合键
/// 已被处理（`changed` 为文本是否真的变化）。即使已在首行 / 末行无法移动也要吞掉按键，
/// 避免退化成普通光标上下移动。`Ctrl+Alt` 在 Windows 上是 AltGr，不参与匹配。
fn apply_line_shortcut(edit: &mut TextEdit, ev: &KeyEvent) -> Option<bool> {
    let down = match ev.key {
        Key::Up => false,
        Key::Down => true,
        _ => return None,
    };
    if !ev.mods.alt || ev.mods.ctrl || ev.mods.cmd || ev.mods.logo {
        return None;
    }
    Some(line_operation(edit, down, ev.mods.shift))
}

/// 行内容末尾（去掉 `\r\n` 行尾里的 `\r`；`line_end` 是 `TextEdit::line_range` 的末尾）。
fn line_content_end(text: &str, line_end: usize) -> usize {
    if line_end > 0 && text.as_bytes().get(line_end - 1) == Some(&b'\r') {
        line_end - 1
    } else {
        line_end
    }
}

fn line_count(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'\n').count() + 1
}

/// 移动 / 复制选区覆盖的整行；一次 `undo_group` 内完成，撤销一步回退。
///
/// 移动保留选区相对行块的位置；复制时选区留在原来的行块上（向上复制会整体后移）。
fn line_operation(edit: &mut TextEdit, down: bool, duplicate: bool) -> bool {
    let text = edit.text.clone();
    let (sel_start, sel_end) = edit.range();
    let start_line = edit.line_of_byte(sel_start);
    let mut end_line = edit.line_of_byte(sel_end);
    if sel_end > sel_start && sel_end == edit.line_range(end_line).start {
        // 选区正好停在下一行行首：那一行不算选中。
        end_line -= 1;
    }
    let block_start = edit.line_range(start_line).start;
    let block_content_end = line_content_end(&text, edit.line_range(end_line).end);
    let block = &text[block_start..block_content_end];
    let has_following = end_line + 1 < line_count(&text);

    if duplicate {
        let (insert_at, copy, shift) = if down {
            if has_following {
                let next_start = edit.line_range(end_line + 1).start;
                (next_start, text[block_start..next_start].to_string(), 0)
            } else {
                (text.len(), format!("\n{block}"), 0)
            }
        } else if has_following {
            let next_start = edit.line_range(end_line + 1).start;
            let copy = text[block_start..next_start].to_string();
            let len = copy.len();
            (block_start, copy, len)
        } else {
            let copy = format!("{block}\n");
            let len = copy.len();
            (block_start, copy, len)
        };
        edit.undo_group(|e| {
            e.set_selection(insert_at, insert_at);
            e.insert(&copy);
            e.set_selection(sel_start + shift, sel_end + shift);
        });
        return true;
    }

    if down {
        if !has_following {
            return false;
        }
        let next_range = edit.line_range(end_line + 1);
        let next_content_end = line_content_end(&text, next_range.end);
        let sep = &text[block_content_end..next_range.start];
        let next = &text[next_range.start..next_content_end];
        let replacement = format!("{next}{sep}{block}");
        let shift = next.len() + sep.len();
        edit.undo_group(|e| {
            e.set_selection(block_start, next_content_end);
            e.insert(&replacement);
            e.set_selection(sel_start + shift, sel_end + shift);
        });
        true
    } else {
        if start_line == 0 {
            return false;
        }
        let prev_range = edit.line_range(start_line - 1);
        let prev_content_end = line_content_end(&text, prev_range.end);
        let sep = &text[prev_content_end..block_start];
        let prev = &text[prev_range.start..prev_content_end];
        let replacement = format!("{block}{sep}{prev}");
        let shift = prev.len() + sep.len();
        edit.undo_group(|e| {
            e.set_selection(prev_range.start, block_content_end);
            e.insert(&replacement);
            e.set_selection(sel_start - shift, sel_end - shift);
        });
        true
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
                .radius(6.0)
                .hover_fill(overlay(0.07))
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
    if let Some(click) = &layout.click {
        let target = ctx.target.clone();
        let action = click.action.clone();
        let args = click.args.clone();
        node = node
            .role("button")
            .label(action.clone())
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                dispatch_action(s, &target, action.clone(), args.clone());
            });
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
            markdown,
        } => {
            if *markdown {
                return render_markdown_markup(key, content);
            }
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
                // 多行输入框不按剩余高度撑满：高度交给内容，输入框外面的滚动视口才能滚动
                // 长笔记（输入框自身没有纵向滚动，撑满后超出的文本会被裁掉、滚轮也滚不动）。
                field = if *multiline {
                    field.w_full().min_w(0.0)
                } else {
                    field.grow(1.0).min_w(0.0)
                };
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
            // Markdown 笔记输入框在每次文本变化后重新识别（marks 只是显示属性，不影响文本）；
            // 有 changeAction 时顺带沿用原来的防抖自动保存。
            let markdown = *multiline && notes_target(s, &ctx.target);
            if change_action.is_some() || markdown {
                let target = ctx.target.clone();
                let input_key = input_key.clone();
                let change_action = change_action.clone();
                let change_args = change_args.clone();
                let delay_ms = *change_delay_ms;
                field = field.on_input_change(move |s: &mut AppState, tx: &mut Tx| {
                    if markdown {
                        crate::markdown_input::refresh_markdown(input_edit_for(
                            s, &target, &input_key,
                        ));
                    }
                    if let Some(action) = &change_action {
                        s.plugin_input_changed(
                            &target,
                            &input_key,
                            action.clone(),
                            change_args.clone(),
                            delay_ms,
                        );
                        tx.wake_after(std::time::Duration::from_millis(delay_ms as u64));
                    }
                });
            }
            // VS Code 式行操作（Alt+↑/↓ 移动行、Alt+Shift+↑/↓ 复制行）：只在多行输入框
            // 且没有待处理 action 时拦截；改动后沿用 changeAction 的防抖自动保存。
            if *multiline && !ctx.pending {
                let target = ctx.target.clone();
                let input_key = input_key.clone();
                let change_action = change_action.clone();
                let change_args = change_args.clone();
                let delay_ms = *change_delay_ms;
                field = field.on_input_key(
                    move |s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
                        let edit = match &target {
                            PluginTarget::Widget(item_id) => {
                                s.plugins.input_edit_mut(*item_id, &input_key)
                            }
                            PluginTarget::Page { plugin_id, page_id } => s
                                .plugins
                                .page_input_edit_mut(plugin_id, page_id, &input_key),
                        };
                        match apply_line_shortcut(edit, ev) {
                            None => false,
                            Some(changed) => {
                                if changed {
                                    if markdown {
                                        crate::markdown_input::refresh_markdown(edit);
                                    }
                                    if let Some(action) = &change_action {
                                        s.plugin_input_changed(
                                            &target,
                                            &input_key,
                                            action.clone(),
                                            change_args.clone(),
                                            delay_ms,
                                        );
                                        tx.wake_after(std::time::Duration::from_millis(
                                            delay_ms as u64,
                                        ));
                                    }
                                }
                                true
                            }
                        }
                    },
                );
            }
            if ctx.pending {
                field = field.read_only(true).opacity(0.6);
            }
            // 多行输入框自己不会纵向滚动：撑满卡片时内容会被裁掉。把它放进一个占满
            // 剩余空间的滚动视口，输入框按内容高度布局，滚轮 / 触控板即可滚动长笔记，
            // 光标移动也会让视口跟随。
            if *multiline && *grow {
                let scroll_key = format!("{key}-input-scroll-{input_key}");
                let wheel_key = scroll_key.clone();
                field = col()
                    .key(scroll_key)
                    .w_full()
                    .grow(1.0)
                    .min_h(52.0)
                    .shrink_by(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .on_wheel(move |_s: &mut AppState, e: rune::WheelEvent, tx: &mut Tx| {
                        let vertical = e.dy.abs() > 0.01 && e.dy.abs() >= e.dx.abs();
                        if vertical && !e.touch {
                            tx.forward_wheel_to(wheel_key.clone());
                            true
                        } else {
                            false
                        }
                    })
                    .child(field);
            }
            // 输入框聚焦/点击不应驱动整张卡片缩放，避免出现点击即放大的动画。
            field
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
            box_el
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

                click: None,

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

#[derive(Clone, Copy, Default, PartialEq)]
struct MdInlineStyle {
    bold: bool,
    italic: bool,
    code: bool,
    link: bool,
}

fn md_apply_style(mut span: Span, style: MdInlineStyle, accent: Color) -> Span {
    if style.bold {
        span = span.weight(700.0);
    }
    if style.italic {
        span = span.italic();
    }
    if style.code {
        span = span.mono().bg(overlay(0.13), 3.0);
    }
    if style.link {
        span = span.color(accent).underline(accent);
    }
    span
}

/// 解析行内 Markdown（粗体/斜体/行内代码/链接/转义）为纯文本与 Rune Span。
fn md_inline(input: &str, accent: Color) -> (String, Vec<Span>) {
    let chars: Vec<char> = input.chars().collect();
    let mut plain = String::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut buf = String::new();
    let mut style = MdInlineStyle::default();
    let len = chars.len();
    let mut i = 0usize;

    fn flush(
        plain: &mut String,
        spans: &mut Vec<Span>,
        buf: &mut String,
        style: MdInlineStyle,
        accent: Color,
    ) {
        if buf.is_empty() {
            return;
        }
        let start = plain.len();
        plain.push_str(buf);
        let end = plain.len();
        buf.clear();
        if style != MdInlineStyle::default() {
            spans.push(md_apply_style(Span::new(start, end), style, accent));
        }
    }

    while i < len {
        let c = chars[i];
        if c == '\\' && i + 1 < len && chars[i + 1].is_ascii_punctuation() {
            buf.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '`' {
            if let Some(end) = (i + 1..len).find(|&j| chars[j] == '`') {
                flush(&mut plain, &mut spans, &mut buf, style, accent);
                let content: String = chars[i + 1..end].iter().collect();
                let start = plain.len();
                plain.push_str(&content);
                let end_byte = plain.len();
                spans.push(md_apply_style(
                    Span::new(start, end_byte),
                    MdInlineStyle {
                        code: true,
                        ..style
                    },
                    accent,
                ));
                i = end + 1;
                continue;
            }
            buf.push('`');
            i += 1;
            continue;
        }
        if c == '[' {
            if let Some(close) = (i + 1..len).find(|&j| chars[j] == ']') {
                if close + 1 < len && chars[close + 1] == '(' {
                    if let Some(end) = (close + 2..len).find(|&j| chars[j] == ')') {
                        flush(&mut plain, &mut spans, &mut buf, style, accent);
                        let label: String = chars[i + 1..close].iter().collect();
                        let (label_plain, mut label_spans) = md_inline(&label, accent);
                        let offset = plain.len();
                        plain.push_str(&label_plain);
                        let link_span = Span::new(offset, plain.len()).color(accent).underline(accent);
                        spans.push(link_span);
                        for s in &mut label_spans {
                            s.start += offset as u32;
                            s.end += offset as u32;
                        }
                        spans.extend(label_spans);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        if (c == '*' || c == '_') && i + 1 < len && chars[i + 1] == c {
            flush(&mut plain, &mut spans, &mut buf, style, accent);
            style.bold = !style.bold;
            i += 2;
            continue;
        }
        if c == '*' || c == '_' {
            flush(&mut plain, &mut spans, &mut buf, style, accent);
            style.italic = !style.italic;
            i += 1;
            continue;
        }
        if c == '~' && i + 1 < len && chars[i + 1] == '~' {
            flush(&mut plain, &mut spans, &mut buf, style, accent);
            i += 2;
            continue;
        }
        buf.push(c);
        i += 1;
    }
    flush(&mut plain, &mut spans, &mut buf, style, accent);
    (plain, spans)
}

fn md_rich_line(raw: &str, size: f32, weight: f32, color: Color, accent: Color) -> El {
    let (plain, spans) = md_inline(raw, accent);
    let line = if spans.is_empty() {
        text(plain)
    } else {
        rich(plain, spans)
    };
    line.font(TextStyle::new(size, weight).lh((size * 1.45).max(17.0)))
        .color(color)
        .wrap()
        .w_full()
        .min_w(0.0)
}

fn is_md_table_separator(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|')
        && t.chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
        && t.contains('-')
}

/// 轻量 Markdown 渲染：标题、列表、任务项、引用、代码块、表格行、分隔线及行内样式。
fn render_markdown_markup(key: String, raw: &str) -> El {
    let accent = plugin_accent();
    let mut root = col().key(key).w_full().gap(4.0).min_w(0.0);
    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0usize;
    let mut last_blank = false;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.starts_with("```") {
            let mut code: Vec<&str> = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code.push(lines[i].trim_end());
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            last_blank = false;
            root = root.child(
                el().w_full()
                    .padding(8.0)
                    .radius(8.0)
                    .fill(overlay(0.06))
                    .border(1.0, overlay(0.09))
                    .child(
                        text(code.join("\n"))
                            .font(TextStyle::new(11.5, 500.0).mono().lh(17.0))
                            .color(foreground())
                            .wrap()
                            .w_full(),
                    ),
            );
            continue;
        }
        if trimmed.is_empty() {
            if !last_blank {
                root = root.child(el().h(4.0));
                last_blank = true;
            }
            i += 1;
            continue;
        }
        last_blank = false;
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            root = root.child(el().w_full().h(1.0).fill(overlay(0.10)).mt(2.0).mb(2.0));
            i += 1;
            continue;
        }
        if is_md_table_separator(trimmed) {
            i += 1;
            continue;
        }
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            let cells: Vec<&str> = trimmed
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            let mut row_el = row().w_full().items_start().gap(8.0);
            for cell in cells {
                row_el = row_el.child(
                    el().grow(1.0)
                        .min_w(0.0)
                        .child(md_rich_line(cell, 12.0, 500.0, text2(), accent)),
                );
            }
            root = root.child(row_el);
            i += 1;
            continue;
        }
        let hash_count = trimmed.chars().take_while(|c| *c == '#').count();
        if hash_count > 0
            && hash_count <= 6
            && trimmed
                .chars()
                .nth(hash_count)
                .is_some_and(|c| c == ' ' || c == '\t')
        {
            let rest = trimmed[hash_count..].trim_start();
            let (size, weight) = match hash_count {
                1 => (16.0, 750.0),
                2 => (14.5, 700.0),
                3 => (13.5, 680.0),
                _ => (12.5, 650.0),
            };
            root = root.child(md_rich_line(rest, size, weight, foreground(), accent).mt(3.0));
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            let rest = rest.trim_start();
            root = root.child(
                row().w_full()
                    .items_start()
                    .gap(8.0)
                    .child(el().w(2.0).h(16.0).radius(1.0).fill(overlay(0.20)).mt(1.0))
                    .child(
                        el().grow(1.0)
                            .min_w(0.0)
                            .child(md_rich_line(rest, 12.0, 450.0, muted(), accent)),
                    ),
            );
            i += 1;
            continue;
        }
        let task = trimmed
            .strip_prefix("- [ ] ")
            .map(|rest| (false, rest))
            .or_else(|| trimmed.strip_prefix("- [x] ").map(|rest| (true, rest)))
            .or_else(|| trimmed.strip_prefix("- [X] ").map(|rest| (true, rest)))
            .or_else(|| trimmed.strip_prefix("* [ ] ").map(|rest| (false, rest)))
            .or_else(|| trimmed.strip_prefix("* [x] ").map(|rest| (true, rest)));
        if let Some((checked, rest)) = task {
            root = root.child(
                row().w_full()
                    .items_start()
                    .gap(7.0)
                    .child(
                        text(if checked { "☑" } else { "☐" })
                            .font(T_SMALL)
                            .color(if checked { accent } else { muted() }),
                    )
                    .child(
                        el().grow(1.0).min_w(0.0).child(md_rich_line(
                            rest,
                            12.5,
                            500.0,
                            if checked { muted() } else { foreground() },
                            accent,
                        )),
                    ),
            );
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            root = root.child(
                row().w_full()
                    .items_start()
                    .gap(7.0)
                    .child(
                        el().size(5.0, 5.0)
                            .radius(2.5)
                            .fill(muted())
                            .mt(6.0),
                    )
                    .child(
                        el().grow(1.0).min_w(0.0).child(md_rich_line(
                            rest,
                            12.5,
                            500.0,
                            foreground(),
                            accent,
                        )),
                    ),
            );
            i += 1;
            continue;
        }
        if let Some(dot) = trimmed.find(['.', ')']) {
            let head = &trimmed[..dot];
            if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) {
                let rest = trimmed[dot + 1..].trim_start();
                if !rest.is_empty() {
                    root = root.child(
                        row().w_full()
                            .items_start()
                            .gap(7.0)
                            .child(text(format!("{head}.")).font(T_SMALL).color(muted()).w(22.0))
                            .child(
                                el().grow(1.0).min_w(0.0).child(md_rich_line(
                                    rest,
                                    12.5,
                                    500.0,
                                    foreground(),
                                    accent,
                                )),
                            ),
                    );
                    i += 1;
                    continue;
                }
            }
        }
        root = root.child(md_rich_line(
            trimmed,
            12.5,
            500.0,
            foreground(),
            accent,
        ));
        i += 1;
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use appdock_core::plugins::{PluginClick, PluginDrag, PluginManifest, PluginWidgetDef};
    use rune::{Env, Mods, Runtime};
    use serde_json::json;

    fn empty_layout(children: Vec<PluginUiNode>, drag: Option<PluginDrag>) -> PluginLayout {
        PluginLayout {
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
            drag,
            click: None,
            children,
        }
    }

    fn drag_ui() -> PluginUiNode {
        let mut source = empty_layout(
            vec![PluginUiNode::Spacer],
            Some(PluginDrag {
                group: "notes".into(),
                id: "n-a".into(),
                source: true,
                label: Some("A".into()),
                action: None,
                args: json!({}),
            }),
        );
        source.width = Some(30.0);
        source.height = Some(60.0);
        let mut row1 = empty_layout(
            vec![PluginUiNode::Col(source)],
            Some(PluginDrag {
                group: "notes".into(),
                id: "n-a".into(),
                source: false,
                label: None,
                action: Some("reorder".into()),
                args: json!({"scope": "test"}),
            }),
        );
        row1.height = Some(60.0);
        let mut row2 = empty_layout(
            vec![PluginUiNode::Spacer],
            Some(PluginDrag {
                group: "notes".into(),
                id: "n-b".into(),
                source: false,
                label: None,
                action: Some("reorder".into()),
                args: json!({"scope": "test"}),
            }),
        );
        row2.height = Some(60.0);
        PluginUiNode::Col(empty_layout(
            vec![PluginUiNode::Row(row1), PluginUiNode::Row(row2)],
            None,
        ))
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
            name: "????".into(),
            version: "1.0.0".into(),
            description: String::new(),
            author: String::new(),
            api_version: 1,
            entry: vec!["node".into(), "main.mjs".into()],
            widgets: vec![PluginWidgetDef {
                id: "dialog".into(),
                title: "????".into(),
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
    fn plugin_drag_handle_drop_dispatches_reorder_action() {
        let s = fake_widget_state(drag_ui());
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let elements = rt.elements();
        let source = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root-0-0"))
            .expect("drag handle exists")
            .rect;
        let target = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root-1"))
            .expect("drop target exists")
            .rect;
        let (sx, sy) = (source[0] + source[2] * 0.5, source[1] + source[3] * 0.5);
        let (tx, ty) = (target[0] + target[2] * 0.5, target[1] + target[3] * 0.5);
        rt.pointer_move(sx, sy);
        rt.frame(0.016);
        rt.pointer_down(sx, sy);
        rt.frame(0.016);
        rt.pointer_move(sx + 12.0, sy + 12.0);
        rt.frame(0.016);
        rt.pointer_move(tx, ty);
        rt.frame(0.016);
        let dragging_before_up = rt.is_app_dragging();
        rt.pointer_up(tx, ty);
        rt.frame(0.016);
        let pending = rt
            .state
            .plugins
            .renders
            .get(&77)
            .and_then(|r| r.pending_action.clone());
        assert!(dragging_before_up, "drag should be active before drop");
        assert_eq!(pending.as_deref(), Some("reorder"));
    }

    fn input_ui() -> PluginUiNode {
        input_ui_value("hello")
    }

    fn input_ui_value(value: &str) -> PluginUiNode {
        PluginUiNode::Col(empty_layout(
            vec![PluginUiNode::Input {
                key: "text".into(),
                value: value.into(),
                placeholder: String::new(),
                label: "笔记内容".into(),
                multiline: true,
                submit_action: None,
                submit_args: json!({}),
                change_action: None,
                change_args: json!({}),
                change_delay_ms: 600,
                grow: true,
            }],
            None,
        ))
    }

    fn input_center(rt: &mut Runtime<AppState>) -> (f32, f32) {
        rt.frame(0.0);
        rt.frame(0.0);
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root-0-input-text"))
            .expect("input exists")
            .rect;
        (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5)
    }

    #[test]
    fn plugin_input_press_and_drag_do_not_press_or_drag_card() {
        let s = fake_widget_state(input_ui());
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        let (x, y) = input_center(&mut rt);

        // 1. 点击输入框不应触发整卡按压动画。
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        assert!(
            rt.state.console_widget_press.is_none(),
            "pressing an input must not trigger card press animation"
        );

        // 2. 从输入框内拖到页面边缘不应启动桌面卡片拖拽 / 翻页逻辑。
        rt.pointer_move(x + 40.0, y);
        rt.frame(0.016);
        rt.pointer_move(1435.0, y);
        rt.frame(0.016);
        rt.pointer_move(1439.0, y);
        rt.frame(0.016);
        assert!(
            rt.state.console.drag.is_none(),
            "dragging text inside an input must not start console item drag"
        );
        rt.pointer_up(1439.0, y);
        rt.frame(0.016);
    }

    #[test]
    fn alt_arrow_shortcuts_edit_plugin_input_text() {
        let s = fake_widget_state(input_ui_value("a\nb\nc"));
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        // 无头测试里插件输入状态不会随 UI 自动建立：先放入与渲染一致的文本。
        rt.state
            .plugins
            .input_edit_mut(77, "text")
            .replace_text("a\nb\nc");
        let (x, y) = input_center(&mut rt);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        // 光标回到文首，保证后续行操作位置确定。
        rt.key(KeyEvent {
            key: Key::Home,
            mods: Mods {
                cmd: true,
                ctrl: true,
                ..Mods::default()
            },
        });
        rt.frame(0.016);
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::ALT,
        });
        rt.frame(0.016);
        assert_eq!(
            rt.state.plugins.input(77, "text").map(|e| e.text.as_str()),
            Some("b\na\nc")
        );
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods {
                alt: true,
                shift: true,
                ..Mods::default()
            },
        });
        rt.frame(0.016);
        assert_eq!(
            rt.state.plugins.input(77, "text").map(|e| e.text.as_str()),
            Some("b\na\na\nc")
        );
    }

    fn markdown_click_ui() -> PluginUiNode {
        let mut layout = empty_layout(
            vec![PluginUiNode::Text {
                text: "## 标题\n**重点**".into(),
                tone: PluginTone::Default,
                size: PluginTextSize::Body,
                grow: false,
                truncate: false,
                wrap: true,
                max_lines: None,
                mono: false,
                background: None,
                markdown: true,
            }],
            None,
        );
        layout.height = Some(160.0);
        layout.click = Some(PluginClick {
            action: "editSingle".into(),
            args: json!({"from": "preview"}),
        });
        PluginUiNode::Col(layout)
    }

    #[test]
    fn plugin_click_layout_action_and_markdown_render_work() {
        let s = fake_widget_state(markdown_click_ui());
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root"))
            .expect("clickable layout exists")
            .rect;
        let (x, y) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert_eq!(
            rt.state
                .plugins
                .renders
                .get(&77)
                .and_then(|r| r.pending_action.as_deref()),
            Some("editSingle")
        );
    }

    #[test]
    fn hide_header_widget_omits_default_caption() {
        let mut s = fake_widget_state(input_ui());
        s.plugins.plugins[0]
            .manifest
            .as_mut()
            .unwrap()
            .widgets[0]
            .hide_header = true;
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("desk-caption-77")),
            "hideHeader widget must not render the fixed caption"
        );
    }

    fn edit_with(text: &str, anchor: usize, focus: usize) -> TextEdit {
        let mut e = TextEdit::new(text);
        e.set_selection(anchor, focus);
        e
    }

    fn alt_arrow(down: bool, shift: bool) -> KeyEvent {
        KeyEvent {
            key: if down { Key::Down } else { Key::Up },
            mods: Mods {
                alt: true,
                shift,
                ..Mods::default()
            },
        }
    }

    #[test]
    fn line_shortcut_moves_lines_and_keeps_selection() {
        let mut e = edit_with("a\nb\nc", 2, 2);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(false, false)),
            Some(true)
        );
        assert_eq!(e.text, "b\na\nc");
        assert_eq!(e.range(), (0, 0));
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "a\nb\nc");
        assert_eq!(e.range(), (2, 2));
    }

    #[test]
    fn line_shortcut_stops_at_first_and_last_line() {
        let mut e = edit_with("a\nb", 0, 0);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(false, false)),
            Some(false)
        );
        assert_eq!(e.text, "a\nb");
        let mut e = edit_with("a\nb", 3, 3);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(false)
        );
        assert_eq!(e.text, "a\nb");
    }

    #[test]
    fn line_shortcut_moves_multiline_selection_as_block() {
        let mut e = edit_with("a\nb\nc\nd", 2, 5); // 选中 "b\nc"
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "a\nd\nb\nc");
        assert_eq!(e.range(), (4, 7));
    }

    #[test]
    fn line_shortcut_selection_ending_at_line_start_excludes_that_line() {
        let mut e = edit_with("a\nb\nc", 0, 2); // 选中 "a\n"
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "b\na\nc");
    }

    #[test]
    fn line_shortcut_preserves_crlf() {
        let mut e = edit_with("a\r\nb\r\n", 0, 0);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "b\r\na\r\n");
    }

    #[test]
    fn line_shortcut_duplicates_down_and_up() {
        let mut e = edit_with("a\nb", 0, 0);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, true)),
            Some(true)
        );
        assert_eq!(e.text, "a\na\nb");
        assert_eq!(e.range(), (0, 0));

        let mut e = edit_with("a\nb", 2, 2);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(false, true)),
            Some(true)
        );
        assert_eq!(e.text, "a\nb\nb");
        assert_eq!(e.range(), (4, 4));

        let mut e = edit_with("a\nb", 3, 3); // 末行没有换行
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, true)),
            Some(true)
        );
        assert_eq!(e.text, "a\nb\nb");
    }

    #[test]
    fn line_shortcut_undo_restores_one_step() {
        let mut e = edit_with("a\nb\nc", 2, 2);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "a\nc\nb");
        e.undo();
        assert_eq!(e.text, "a\nb\nc");
    }

    #[test]
    fn line_shortcut_ignores_other_chords() {
        let mut e = edit_with("a\nb", 1, 1);
        let ctrl_alt = KeyEvent {
            key: Key::Up,
            mods: Mods {
                alt: true,
                ctrl: true,
                ..Mods::default()
            },
        };
        assert_eq!(apply_line_shortcut(&mut e, &ctrl_alt), None);
        let plain = KeyEvent {
            key: Key::Up,
            mods: Mods::default(),
        };
        assert_eq!(apply_line_shortcut(&mut e, &plain), None);
        let alt_left = KeyEvent {
            key: Key::Left,
            mods: Mods::ALT,
        };
        assert_eq!(apply_line_shortcut(&mut e, &alt_left), None);
        assert_eq!(e.text, "a\nb");
    }
}
