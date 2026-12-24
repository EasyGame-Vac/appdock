//! 控制台桌面元素渲染：系统功能 / 小组件 / AppIcon / 文件夹，以及编辑态控件与拖拽回调。

use crate::i18n::text;
use std::time::Duration;

use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, Curve, Drag, Easing, El, Icon, LoopSpec, Phase, Tx, col, el, icon, row};

use crate::AppState;
use crate::components::common::accent_ink;
use crate::components::console::widgets;
use crate::console::{DeskItem, DeskItemKind};
use crate::icons;
use crate::theme::*;

fn accent_color() -> Color {
    crate::theme::accent()
}

/// 桌面壁纸上的 App 名称：固定白色文字，加深色描边与轻投影，
/// 对齐 Windows 桌面图标标签的对比度策略（不随明暗主题改为深色字）。
fn desktop_label_text(label: El) -> El {
    label
        .color(Color::WHITE)
        .text_stroke(1.25, black(0.78))
        .text_shadow(0.0, 1.5, 3.5, black(0.55))
}

const CAPTION_H: f32 = 22.0;
const FOLDER_PREVIEW_DRAG_SLOP: f32 = 6.0;

fn grid_visual_scale(w_px: f32, h_px: f32) -> f32 {
    (w_px.min(h_px) / 100.0).clamp(0.78, 1.38)
}

/// 桌面 App 图标的标准边长；文件夹内图标复用同一尺寸，保持内外一致。
fn app_icon_side(w_px: f32, h_px: f32) -> f32 {
    let scale = grid_visual_scale(w_px, h_px);
    let caption_and_gap = (CAPTION_H + 12.0) * scale;
    (h_px - caption_and_gap)
        .clamp(34.0, 340.0)
        .min((w_px - 12.0 * scale).max(34.0))
}

/// 文件夹与「系统功能」卡片共用的自适应网格尺寸：按实际 n×m 卡片和全局格子档位
/// 计算内边距、图标基准边长与最多可排下的行列数，内容统一从左上角铺开。
#[derive(Clone, Copy)]
struct TileGrid {
    pad: f32,
    header_gap: f32,
    gap: f32,
    inner_h: f32,
    mini: f32,
    max_cols: usize,
}

fn tile_grid(s: &AppState, w_px: f32, h_px: f32) -> TileGrid {
    let card_w = w_px.max(40.0);
    let card_h = h_px.max(40.0);
    let dense = card_w.min(card_h) < 150.0;
    let pad = if dense { 8.0 } else { 12.0 };
    let header_h = 20.0;
    let header_gap = if dense { 6.0 } else { 8.0 };
    let gap = if dense { 5.0 } else { 8.0 };
    let inner_w = (card_w - pad * 2.0).max(20.0);
    let inner_h = (card_h - pad * 2.0 - header_h - header_gap).max(20.0);
    let standard_icon = app_icon_side(s.console.metrics().cell, s.console.metrics().cell);
    let mini = if dense {
        ((inner_w - gap) / 2.0)
            .min((inner_h - gap) / 2.0)
            .clamp(10.0, standard_icon)
    } else {
        standard_icon
    };
    let max_cols = (((inner_w + gap) / (mini + gap)).floor() as usize).clamp(1, 6);
    TileGrid {
        pad,
        header_gap,
        gap,
        inner_h,
        mini,
        max_cols,
    }
}

const DIRECT_DRAG_SLOP: f32 = 6.0;
const TOUCH_DRAG_SLOP: f32 = 8.0;

fn drag_distance_exceeded(dx: f32, dy: f32, touch: bool) -> bool {
    if touch {
        dx.hypot(dy) > TOUCH_DRAG_SLOP
    } else {
        dx.abs() > DIRECT_DRAG_SLOP || dy.abs() > DIRECT_DRAG_SLOP
    }
}

/// 桌面项直接拖拽：按下并移动超过 ~6px 才进入拖拽；未超过阈值时事件留给单击 / 长按。
/// `click_slop(DIRECT_DRAG_SLOP)` 让 Rune 在超过阈值后自动抑制 on_press 并取消长按。
fn item_drag_handler(item_id: u64) -> impl Fn(&mut AppState, &mut Drag, &mut Tx) + 'static {
    move |s: &mut AppState, d: &mut Drag, tx: &mut Tx| match d.phase {
        Phase::Down => {
            d.set_data_xy(d.window_point());
        }
        Phase::Move => {
            let active = s
                .console
                .drag
                .as_ref()
                .is_some_and(|drag| drag.active && drag.item_id == item_id);
            if active {
                s.console_update_drag(d.window_point(), tx);
                return;
            }
            if !drag_distance_exceeded(d.dx, d.dy, d.touch()) {
                return;
            }
            let pointer = d.window_point();
            let stored = d.data_xy();
            let press = if stored[0] == 0.0 && stored[1] == 0.0 {
                [pointer[0] - d.dx, pointer[1] - d.dy]
            } else {
                stored
            };
            s.console_begin_drag(item_id, press, true);
            if s
                .console
                .drag
                .as_ref()
                .is_some_and(|drag| drag.active && drag.item_id == item_id)
            {
                s.console_update_drag(pointer, tx);
            }
        }
        Phase::Up => {
            if s
                .console
                .drag
                .as_ref()
                .is_some_and(|drag| drag.item_id == item_id)
            {
                s.console_end_drag(d.cancelled(), tx);
            }
        }
    }
}

/// 小组件整卡可拖：内部按钮/列表行有自己的 on_press，单层父级 on_drag 接不到从这些子控件开始的拖拽。
/// 用横 / 纵两个正交 claim 层在超过阈值后接管按压；未超过阈值时仍由子控件正常点击，
/// 文本输入 / 可选中文本 / 自带 on_drag 的子控件保持各自手势。
fn widget_drag_claims(item_id: u64, content: El) -> El {
    let horizontal = widgets::observe_card_press(
        item_id,
        el().key(format!("desk-drag-claim-h-{item_id}"))
            .w_full()
            .h_full()
            .min_w(0.0)
            .min_h(0.0)
            .drag_threshold(DIRECT_DRAG_SLOP)
            .claims_drag_axis(true)
            .press_group()
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                s.console_open_widget_modal(item_id);
            })
            .on_drag(item_drag_handler(item_id))
            .child(content),
    );
    widgets::observe_card_press(
        item_id,
        el().key(format!("desk-drag-claim-v-{item_id}"))
            .w_full()
            .h_full()
            .min_w(0.0)
            .min_h(0.0)
            .drag_threshold(DIRECT_DRAG_SLOP)
            .claims_drag_axis(false)
            .press_group()
            .on_drag(item_drag_handler(item_id))
            .child(horizontal),
    )
}

fn resize_drag_handler(item_id: u64) -> impl Fn(&mut AppState, &mut Drag, &mut Tx) + 'static {
    move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
        Phase::Down => s.console_begin_resize(item_id, d.window_point()),
        Phase::Move => s.console_update_resize(d.window_point()),
        Phase::Up => s.console_end_resize(d.cancelled()),
    }
}

fn resize_handle(item_id: u64) -> El {
    // 平时完全隐藏为一个透明角落热区；鼠标移入时才显示轻量文字提示，避免常驻蓝色圆形手柄。
    let tip = row()
        .key(format!("desk-resize-tip-{item_id}"))
        .pin(None, None, Some(0.0), Some(30.0))
        .h(24.0)
        .px(8.0)
        .gap(4.0)
        .radius(8.0)
        .fill(floating_bg())
        .border(1.0, overlay(0.14))
        .shadow(4.0, 10.0, black(0.28))
        .center()
        .inert()
        .group_opacity(0.0, 1.0)
        .child(
            text("拖动调整大小")
                .font(TextStyle::new(10.5, 550.0))
                .color(foreground()),
        );
    el().key(format!("desk-resize-{item_id}"))
        .role("button")
        .label("拖动右下角调整大小")
        .focusable(true)
        .cursor(Cursor::ResizeNwse)
        .pin(None, None, Some(4.0), Some(4.0))
        .size(24.0, 24.0)
        .radius(8.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(overlay(0.07))
        .hover_group_pointer()
        // 空白 on_press 防止普通态点击热区穿透到卡片触发启动 / 打开面板。
        .on_press(|_: &mut AppState, _: &mut Tx| {})
        .on_drag(resize_drag_handler(item_id))
        .child(tip)
}

fn remove_badge(key: String, label: String, action: impl Fn(&mut AppState, &mut Tx) + 'static) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .pin(None, Some(-7.0), Some(-7.0), None)
        .size(26.0, 26.0)
        .radius(13.0)
        .fill(hex(0xff453a))
        .border(2.0, bg())
        .center()
        .shadow(4.0, 10.0, black(0.32))
        .on_press(action)
        .child(icon(&icons::CLOSE, 12.0).color(Color::WHITE))
}

fn app_remove_ring(
    key: String,
    label: String,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .pin(None, Some(-4.0), Some(-4.0), None)
        .size(21.0, 21.0)
        .radius(10.5)
        .fill(black(0.38))
        .border(2.0, white(0.95))
        .center()
        .shadow(3.0, 8.0, black(0.32))
        .on_press(action)
        .child(icon(&icons::CLOSE, 10.0).color(white(0.96)))
}

fn rename_badge(key: String, folder_id: u64) -> El {
    el().key(key)
        .role("button")
        .label("重命名文件夹")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .pin(None, Some(-7.0), None, Some(-7.0))
        .size(24.0, 24.0)
        .radius(12.0)
        .backdrop_blur(8.0)
        .fill(floating_bg())
        .border(1.0, overlay(0.16))
        .center()
        .shadow(4.0, 10.0, black(0.28))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.console_open_folder_rename(folder_id)
        })
        .child(text("✎").font(T_MICRO).color(foreground()))
}

fn app_badge(s: &AppState, app_id: &str, scale: f32) -> Option<El> {
    let (color, label) = if s.dock.launching.as_deref() == Some(app_id)
        || s.dock.is_uninstalling(app_id)
    {
        (accent_color(), "…")
    } else if s.dock.is_running(app_id) {
        (hex(0x34d399), "")
    } else {
        return None;
    };
    let base = (17.0 * scale).clamp(13.0, 24.0);
    let dot = (12.0 * scale).clamp(9.0, 17.0);
    let size = if label.is_empty() { dot } else { base };
    let mut badge = el()
        .pin(None, Some(-4.0), Some(-4.0), None)
        .size(size, size)
        .radius(size * 0.5)
        .fill(color)
        .border(2.0, bg())
        .center();
    if !label.is_empty() {
        badge = badge.child(
            text(label)
                .font(TextStyle::new(
                    (10.5 * scale).clamp(8.5, 14.0),
                    700.0,
                ))
                .color(Color::WHITE),
        );
    }
    Some(badge)
}

fn render_app_item(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32, ghost: bool) -> El {
    let DeskItemKind::App { app_id } = &item.kind else {
        return el();
    };
    let Some(app) = s.dock.app(app_id) else {
        return el();
    };
    let item_id = item.id;
    let editing = s.console.edit_mode && !ghost;
    let icon_side = app_icon_side(w_px, h_px);
    // 图标与字体随全局网格档位统一缩放，而不是按单个图标档位。
    let visual_scale = grid_visual_scale(w_px, h_px);
    let glyph_font = icon_side * 0.255;
    let name_font = TextStyle::new((12.5 * visual_scale).clamp(10.0, 17.5), 500.0);
    let accent = accent_color();
    let halo = el()
        .key(format!("app-icon-glow-{item_id}"))
        .pin(Some(-3.0), Some(-3.0), None, None)
        .size(icon_side + 6.0, icon_side + 6.0)
        .radius(icon_side * 0.30 + 3.0)
        .fill(accent.alpha(0.16))
        .shadow(8.0, 18.0, accent.alpha(0.24))
        .inert()
        .group_opacity(0.0, 1.0);
    let mut shell = el()
        .key(format!("app-icon-shell-{item_id}"))
        .size(icon_side, icon_side)
        .origin(0.5, 1.0)
        .group_scale(1.06)
        .group_press_scale(0.88)
        .press_brightness(0.94)
        .child(halo)
        .child(crate::art::app_icon_tile(
            s,
            app,
            icon_side,
            icon_side * 0.26,
            glyph_font,
        ));
    if let Some(b) = app_badge(s, &app.id, visual_scale) {
        shell = shell.child(b);
    }
    let inner = col()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .gap((6.0 * visual_scale).clamp(4.0, 9.0))
        .padding((4.0 * visual_scale).clamp(2.0, 6.0))
        .child(shell)
        .child(
            // 桌面图标名称直接压在壁纸上，采用 Windows 桌面风格：白字 + 深色描边/投影，
            // 不跟随主题前景色，避免浅色壁纸上低对比度。
            desktop_label_text(
                text(app.name.clone())
                    .font(name_font)
                    .align(Align::Center)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            ),
        );
    let is_source = !ghost
        && s.console
            .drag
            .as_ref()
            .is_some_and(|d| d.active && d.item_id == item_id);
    let merge_target = !ghost
        && s
            .console
            .drag
            .as_ref()
            .is_some_and(|d| d.active && d.merge_target == Some(item_id));
    let mut root = col()
        .key(if ghost {
            format!("desk-drag-ghost-item-{item_id}")
        } else {
            format!("desk-item-{item_id}")
        })
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .radius(20.0)
        .fill(Color::TRANSPARENT)
        .border(1.0, Color::TRANSPARENT)
        .child(inner);
    if merge_target {
        root = root
            .fill(accent_color().alpha(0.16))
            .border(2.0, accent_color());
        if !ghost {
            root = root.child(
                el().key(format!("app-merge-pulse-{item_id}"))
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(20.0)
                    .border(2.0, accent_color().alpha(0.85))
                    .looping(LoopSpec::opacity(1.5, 0.0, 0.30, 0.90))
                    .inert(),
            );
        }
    }
    if is_source {
        root = root.opacity(0.28);
    } else if merge_target {
        root = root.child(
            el().pin(Some(0.0), None, Some(0.0), Some(2.0))
                .h(22.0)
                .px(8.0)
                .radius(11.0)
                .fill(accent_color())
                .center()
                .child(text("合并为文件夹").font(T_MICRO).color(Color::WHITE)),
        );
    }
    if ghost {
        return root;
    }
    if editing {
        let remove_app_id = app.id.clone();
        root = root
            .cursor(Cursor::Grab)
            .hover_fill(overlay(0.04))
            .click_slop(DIRECT_DRAG_SLOP)
            .on_drag(item_drag_handler(item_id))
            .child(app_remove_ring(
                format!("edit-app-remove-{item_id}"),
                format!("从桌面移除 {}", app.name),
                move |s: &mut AppState, _tx: &mut Tx| {
                    s.console_delete_app_from_desktop(&remove_app_id)
                },
            ));
        return root;
    }

    let press_app_id = app.id.clone();
    root.cursor(Cursor::Pointer)
        .role("button")
        .label(format!("{}，单击启动，右键或长按更多操作", app.name))
        .focusable(true)
        .press_on_return()
        .hover_group()
        .press_group()
        .hover_motion(HOVER_IN, HOVER_OUT)
        .press_motion(PRESS_IN, PRESS_OUT)
        .hover_fill(overlay(0.055))
        .press_fill(overlay(0.085))
        .hover_border(accent.alpha(0.16))
        .press_border(accent.alpha(0.26))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.console_app_press(item_id, &press_app_id)
        })
        .click_slop(DIRECT_DRAG_SLOP)
        .on_drag(item_drag_handler(item_id))
        .long_press_delay(Duration::from_millis(480))
        .on_long_press(move |s: &mut AppState, p, _tx: &mut Tx| {
            s.console_open_item_menu(item_id, Some([p.window_x, p.window_y, 0.0, 0.0]));
        })
}

fn render_folder_item(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32, ghost: bool) -> El {
    let DeskItemKind::Folder { name, apps } = &item.kind else {
        return el();
    };
    let item_id = item.id;
    let editing = s.console.edit_mode && !ghost;
    let title = if name.trim().is_empty() {
        "文件夹".to_string()
    } else {
        name.clone()
    };

    // 文件夹作为一个完整卡片组件，占满整个网格占位（与小组件一致）：
    // 标题像小组件一样放在卡片内部左上角，不再额外占下方 caption，底边自然对齐。
    let card_w = w_px.max(40.0);
    let card_h = h_px.max(40.0);
    let min_card = card_w.min(card_h);
    let tiny = min_card < 190.0;
    let compact = min_card < 230.0;
    let pad = if tiny {
        6.0
    } else if compact {
        8.0
    } else {
        12.0
    };
    let header_h = 20.0;
    let header_gap = if tiny {
        4.0
    } else if compact {
        6.0
    } else {
        8.0
    };
    let col_gap = if tiny {
        5.0
    } else if compact {
        6.0
    } else {
        8.0
    };
    let row_gap = if tiny {
        3.0
    } else if compact {
        4.0
    } else {
        6.0
    };
    let label_gap = if tiny { 1.0 } else { 2.0 };
    let label_font_size = if tiny {
        9.5
    } else if compact {
        10.5
    } else {
        (10.5 * grid_visual_scale(card_w, card_h)).clamp(10.0, 12.0)
    };
    let label_h = label_font_size * 1.35;
    let inner_w = (card_w - pad * 2.0).max(20.0);
    let inner_h = (card_h - pad * 2.0 - header_h - header_gap).max(20.0);

    // 与桌面普通 App 图标同尺寸；空间足够时在图标下方显示软件名称，极小卡片退化为纯图标预览。
    let cell = s.console.metrics().cell;
    let standard_icon = app_icon_side(cell, cell);
    let names_slot_h = standard_icon + label_gap + label_h;
    let show_names = inner_w >= standard_icon && inner_h >= names_slot_h;
    let mini = if show_names {
        standard_icon
    } else {
        ((inner_w - col_gap) / 2.0)
            .min((inner_h - row_gap) / 2.0)
            .clamp(10.0, standard_icon)
    };
    let slot_h = if show_names { names_slot_h } else { mini };
    let total = apps.len();
    let max_cols = (((inner_w + col_gap) / (mini + col_gap)).floor() as usize).clamp(1, 6);
    let max_rows = (((inner_h + row_gap) / (slot_h + row_gap)).floor() as usize).clamp(1, 4);
    let cap = max_cols * max_rows;
    let overflow = total > cap;
    let shown_count = if overflow {
        cap.saturating_sub(1)
    } else {
        total.min(cap)
    };
    let slot_count = shown_count + usize::from(overflow);
    // 固定图标尺寸，按可用宽度尽量多排；按行从左到右、从上到下铺开并锚定左上角。
    let cols = max_cols.min(slot_count.max(1));
    let rows = ((slot_count.max(1) + cols - 1) / cols).max(1);
    let direct_icons = s.console.folder_direct_icons && !editing && !ghost;
    let mut grid_col = col().gap(row_gap).items_start().justify_start();
    for r in 0..rows {
        let start = r * cols;
        if start >= slot_count {
            break;
        }
        let count = cols.min(slot_count - start);
        let mut line = row().gap(col_gap).items_start().justify_start();
        for c in 0..count {
            let idx = start + c;
            let slot = if idx < shown_count {
                if let Some(app) = apps.get(idx).and_then(|id| s.dock.app(id)) {
                    let mut slot = col()
                        .w(mini)
                        .h(slot_h)
                        .items_center()
                        .justify_start()
                        .gap(label_gap)
                        .child(
                            crate::art::app_icon_tile(s, app, mini, mini * 0.28, mini * 0.42)
                                .group_scale(1.04),
                        );
                    if show_names {
                        slot = slot.child(
                            text(app.name.clone())
                                .font(TextStyle::new(label_font_size, 500.0))
                                .color(foreground())
                                .align(Align::Center)
                                .truncate()
                                .w(mini),
                        );
                    }
                    if direct_icons {
                        let press_app_id = app.id.clone();
                        let drag_app_id = app.id.clone();
                        let menu_app_id = app.id.clone();
                        let long_app_id = app.id.clone();
                        let dragging_this = s.console.folder_drag.as_ref().is_some_and(|d| {
                            d.folder_id == item_id && d.app_id == app.id
                        });
                        slot = slot
                            .role("button")
                            .label(format!(
                                "{}，单击启动，拖到桌面移出文件夹",
                                app.name
                            ))
                            .focusable(true)
                            .press_on_return()
                            .cursor(Cursor::Pointer)
                            .radius(10.0)
                            .hover_fill(overlay(0.05))
                            .press_scale(0.93)
                            .click_slop(FOLDER_PREVIEW_DRAG_SLOP)
                            .on_drag(super::overlays::folder_app_drag_handler(
                                item_id,
                                drag_app_id,
                            ))
                            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                                s.console_folder_preview_app_press(&press_app_id)
                            })
                            .on_secondary_press(move |s: &mut AppState, p: rune::PointerPress, _tx: &mut Tx| {
                                s.console_open_app_menu_at(&menu_app_id, [p.x, p.y, 0.0, 0.0]);
                            })
                            .long_press_delay(Duration::from_millis(480))
                            .on_long_press(move |s: &mut AppState, p, _tx: &mut Tx| {
                                s.console_open_app_menu_at(&long_app_id, [p.window_x, p.window_y, 0.0, 0.0]);
                            });
                        if dragging_this {
                            slot = slot.opacity(0.28);
                        }
                    }
                    slot
                } else if show_names {
                    el().size(mini, slot_h)
                } else {
                    el().size(mini, mini).radius(mini * 0.28).fill(overlay(0.06))
                }
            } else if overflow {
                let plus = total.saturating_sub(shown_count);
                let plus_tile = el().size(mini, mini)
                    .radius(mini * 0.28)
                    .fill(overlay(0.10))
                    .center()
                    .child(
                        text(format!("+{plus}"))
                            .font(TextStyle::new((mini * 0.32).max(10.0), 700.0))
                            .color(text2()),
                    );
                if show_names {
                    col()
                        .w(mini)
                        .h(slot_h)
                        .items_center()
                        .justify_start()
                        .gap(label_gap)
                        .child(plus_tile)
                        .child(
                            text("更多")
                                .font(TextStyle::new(label_font_size, 500.0))
                                .color(muted())
                                .align(Align::Center)
                                .w(mini),
                        )
                } else {
                    plus_tile
                }
            } else if show_names {
                el().size(mini, slot_h)
            } else {
                el().size(mini, mini)
            };
            line = line.child(slot);
        }
        grid_col = grid_col.child(line);
    }

    let header = widget_header(item_id, title, &icons::FOLDER);
    let folder_tile = col()
        .key(format!("folder-tile-{item_id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .padding(pad)
        .gap(header_gap)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(card_bg())
        .border(
            1.0,
            if editing {
                accent_color().alpha(0.45)
            } else {
                card_border()
            },
        )
        .group_border(if editing {
            accent_color().alpha(0.45)
        } else {
            accent_color().alpha(0.32)
        })
        .group_scale(1.012)
        .group_press_scale(0.96)
        .press_brightness(0.97)
        .shadow(6.0, 18.0, card_shadow())
        .items_start()
        .justify_start()
        .child(header)
        .child(
            col()
                .key(format!("folder-body-{item_id}"))
                .w_full()
                .grow(1.0)
                .min_w(0.0)
                .min_h(0.0)
                .items_start()
                .justify_start()
                .child(grid_col),
        );
    let inner = col()
        .key(format!("desk-inner-{item_id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(folder_tile);
    let folder_glow = el()
        .key(format!("folder-hover-glow-{item_id}"))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(16.0)
        .fill(accent_color().alpha(0.10))
        .group_scale(1.012)
        .group_press_scale(0.96)
        .shadow(10.0, 22.0, accent_color().alpha(0.20))
        .inert()
        .group_opacity(0.0, 1.0);
    let is_source = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.item_id == item_id);
    let merge_target = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.merge_target == Some(item_id));
    let mut root = col()
        .key(if ghost {
            format!("desk-drag-ghost-item-{item_id}")
        } else {
            format!("desk-item-{item_id}")
        })
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .radius(20.0)
        .fill(Color::TRANSPARENT)
        .child(folder_glow)
        .child(inner);
    if ghost {
        return root;
    }
    if merge_target {
        root = root
            .fill(accent_color().alpha(0.16))
            .border(2.0, accent_color());
        root = root.child(
            el().key(format!("folder-merge-pulse-{item_id}"))
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(16.0)
                .border(2.0, accent_color().alpha(0.85))
                .looping(LoopSpec::opacity(1.5, 0.0, 0.30, 0.90))
                .inert(),
        );
        if !editing {
            root = root.child(
                el().pin(Some(0.0), None, Some(0.0), Some(2.0))
                    .h(22.0)
                    .px(8.0)
                    .radius(11.0)
                    .fill(accent_color())
                    .center()
                    .child(text("移入文件夹").font(T_MICRO).color(Color::WHITE)),
            );
        }
    }
    if is_source {
        root = root.opacity(0.28);
    }
    let open_id = item_id;
    root = root
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("文件夹 {}，点击打开，右键或长按更多操作", if name.trim().is_empty() { "文件夹" } else { name }))
        .focusable(true)
        .press_on_return()
        .hover_fill(overlay(0.04))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            if s.console.edit_mode {
                return;
            }
            if s.console.menu_dismiss_item == Some(open_id) {
                s.console.menu_dismiss_item = None;
                return;
            }
            s.console_close_app_menu();
            s.console_open_folder_panel(open_id);
        });
    if editing {
        root = root
            .cursor(Cursor::Grab)
            .press_scale(0.97)
            .click_slop(DIRECT_DRAG_SLOP)
            .on_drag(item_drag_handler(item_id))
            .child(rename_badge(format!("edit-folder-rename-{item_id}"), item_id))
            .child(remove_badge(
                format!("edit-folder-remove-{item_id}"),
                "解散文件夹".into(),
                move |s: &mut AppState, _tx: &mut Tx| s.console_dissolve_folder(item_id),
            ))
            .child(resize_handle(item_id));
    } else {
        root = root
            .hover_group()
            .press_group()
            .hover_motion(HOVER_IN, HOVER_OUT)
            .press_motion(PRESS_IN, PRESS_OUT)
            .hover_fill(overlay(0.05))
            .click_slop(DIRECT_DRAG_SLOP)
            .on_drag(item_drag_handler(item_id))
            .long_press_delay(Duration::from_millis(480))
            .on_long_press(move |s: &mut AppState, p, _tx: &mut Tx| {
                s.console_open_item_menu(item_id, Some([p.window_x, p.window_y, 0.0, 0.0]));
            })
            .child(resize_handle(item_id));
    }
    root
}

fn widget_body(s: &AppState, item: &DeskItem, card_height: f32) -> El {
    match &item.kind {
        DeskItemKind::Plugin {
            plugin_id,
            widget_id,
        } => widgets::render_plugin(s, item.id, plugin_id, widget_id, card_height),
        _ => el(),
    }
}

fn widget_header(item_id: u64, title: String, ic: &'static Icon) -> El {
    let accent = accent_color();
    row()
        .key(format!("desk-caption-{item_id}"))
        .w_full()
        .h(20.0)
        .gap(7.0)
        .items_center()
        .child(
            el().size(20.0, 20.0)
                .radius(6.0)
                .fill(accent.alpha(0.10))
                .center()
                .child(icon(ic, 11.5).color(accent)),
        )
        .child(
            text(title)
                .font(TextStyle::new(12.0, 650.0))
                .color(foreground())
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
}

/// 小组件卡片悬停时淡入的额外阴影 / 强调色光晕层，放在卡片背后只做合成动画。
/// 必须与卡片保持同一矩形边界：阴影只画在自身圆角框外，若外扩就会在卡片与阴影间留出透明缝隙。
fn card_hover_shadow(item_id: u64, pressed: bool) -> El {
    el().key(format!("card-hover-shadow-{item_id}"))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(16.0)
        .fill(accent_color().alpha(0.07))
        .scale(if pressed { 0.985 } else { 1.0 })
        .scale_motion(Curve::tween(0.08, Easing::EASE_OUT))
        .shadow(14.0, 24.0, black(if is_dark() { 0.30 } else { 0.12 }))
        .inert()
        .group_opacity(0.0, 1.0)
}

fn render_widget_item(s: &AppState, item: &DeskItem, h_px: f32, ghost: bool) -> El {
    let (item_title, item_icon, hide_header): (String, &'static Icon, bool) = match &item.kind {
        DeskItemKind::Plugin {
            plugin_id,
            widget_id,
        } => (
            s.widget_title(plugin_id, widget_id),
            s.widget_icon(plugin_id, widget_id),
            s.widget_hide_header(plugin_id, widget_id),
        ),
        _ => return el(),
    };
    let item_id = item.id;
    let editing = s.console.edit_mode && !ghost;
    let modal_open = !ghost && s.console_widget_modal == Some(item_id);
    let card_pressed =
        !ghost && !editing && !modal_open && s.console_widget_press == Some(item_id);
    let card_h = h_px;
    let body = if modal_open {
        el().w_full().h_full()
    } else {
        let body = widget_body(s, item, card_h);
        if editing { body.inert() } else { body }
    };
    let card_header = widget_header(item_id, item_title.clone(), item_icon);
    let mut card = col()
        .key(format!("widget-card-{item_id}"))
        .w_full()
        .h(card_h)
        .min_h(0.0)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(card_bg())
        .border(
            1.0,
            if editing {
                accent_color().alpha(0.45)
            } else {
                card_border()
            },
        )
        .group_border(if editing {
            accent_color().alpha(0.45)
        } else {
            accent_color().alpha(0.34)
        })
        // 整卡按压只由按钮 / 可点击方块驱动，输入框、下拉与复选框不触发整卡缩放。
        .scale(if card_pressed { 0.985 } else { 1.0 })
        .scale_motion(Curve::tween(0.08, Easing::EASE_OUT))
        .brightness(if card_pressed { 0.985 } else { 1.0 })
        .brightness_motion(Curve::tween(0.08, Easing::EASE_OUT))
        .hover_brightness(1.03)
        .hover_motion(HOVER_IN, HOVER_OUT)
        .shadow(6.0, 18.0, card_shadow())
        .padding(12.0)
        .gap(8.0);
    if !hide_header {
        card = card.child(card_header);
    }
    let card = card.child(
        col().key(format!("widget-body-{item_id}"))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(body),
    );
    let inner = col()
        .key(format!("desk-inner-{item_id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .gap(0.0)
        .child(card);
    let is_source = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.item_id == item_id);
    let content = if !editing && !ghost {
        widget_drag_claims(item_id, inner)
    } else {
        inner
    };
    let hover_shadow = card_hover_shadow(item_id, card_pressed);
    let mut root = col()
        .key(if ghost {
            format!("desk-drag-ghost-item-{item_id}")
        } else {
            format!("desk-item-{item_id}")
        })
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(hover_shadow)
        .child(content);
    if ghost {
        return root;
    }
    if is_source {
        root = root.opacity(0.28);
    }
    if editing {
        root = root
            .cursor(Cursor::Grab)
            .click_slop(DIRECT_DRAG_SLOP)
            .on_drag(item_drag_handler(item_id))
            .child(remove_badge(
                format!("edit-widget-remove-{item_id}"),
                format!("移除{item_title}小组件"),
                move |s: &mut AppState, _tx: &mut Tx| s.console_remove_widget(item_id),
            ))
            .child(resize_handle(item_id));
    } else {
        root = root
            .hover_group()
            .press_group()
            .hover_motion(HOVER_IN, HOVER_OUT)
            .press_motion(PRESS_IN, PRESS_OUT)
            .click_slop(DIRECT_DRAG_SLOP)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                s.console_open_widget_modal(item_id);
            })
            .on_drag(item_drag_handler(item_id))
            .long_press_delay(Duration::from_millis(480))
            .on_long_press(move |s: &mut AppState, p, _tx: &mut Tx| {
                s.console_open_item_menu(item_id, Some([p.window_x, p.window_y, 0.0, 0.0]));
            })
            .child(resize_handle(item_id));
    }
    root
}

struct SystemTool {
    key: &'static str,
    title: &'static str,
    icon: &'static Icon,
    accent: Color,
}

fn system_tool_defs(theme_icon: &'static Icon) -> Vec<SystemTool> {
    vec![
        SystemTool { key: "system-scan", title: "扫描软件", icon: &icons::REFRESH, accent: hex(0x0ea5e9) },
        SystemTool { key: "system-theme", title: "切换主题", icon: theme_icon, accent: hex(0xec4899) },
        SystemTool { key: "system-config", title: "配置目录", icon: &icons::FOLDER, accent: hex(0x10b981) },
        SystemTool { key: "system-repo", title: "项目仓库", icon: &icons::INFO, accent: hex(0x0ea5e9) },
    ]
}

fn render_system_tools(s: &AppState, item_id: u64, grid: &TileGrid) -> El {
    let theme_icon = s.prefs.theme.icon();
    let tools = system_tool_defs(theme_icon);
    let cols = grid.max_cols.min(tools.len()).max(1);
    let rows = tools.len().div_ceil(cols).max(1);
    let gap = grid.gap;
    let tile_w = grid.mini;
    // 与文件夹图标同一套尺寸基准；给图标下方的文字留出高度，保证最小 3×2 也不溢出。
    let label_size = (grid.mini * 0.165).clamp(10.0, 12.0);
    let label_lh = label_size * 1.25;
    let desired_icon = (grid.mini * 0.78).clamp(24.0, 72.0);
    let row_budget =
        ((grid.inner_h - gap * rows.saturating_sub(1) as f32) / rows as f32).max(24.0);
    let icon_s = (row_budget - 4.0 - label_lh).min(desired_icon).max(20.0);
    let mut table = col()
        .w_full()
        .h_full()
        .gap(gap)
        .items_start()
        .justify_start();
    for chunk in tools.chunks(cols) {
        let mut line = row().gap(gap).items_start().justify_start();
        for tool in chunk {
            let key = tool.key.to_string();
            let title = tool.title;
            let accent = tool.accent;
            let icon_ref = tool.icon;
            let icon_box = el()
                .size(icon_s, icon_s)
                .radius(icon_s * 0.28)
                .fill(accent.alpha(0.12))
                .border(1.0, accent.alpha(0.20))
                .center()
                .child(icon(icon_ref, icon_s * 0.46).color(accent_ink(accent)));
            let mut tile = col()
                .key(format!("{key}-tile"))
                .role("button")
                .label(format!("系统功能：{title}"))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w(tile_w)
                .items_center()
                .gap(4.0)
                .radius(10.0)
                .hover_fill(overlay(0.04))
                .press_scale(0.97)
                .child(icon_box)
                .child(
                    text(title)
                        .font(TextStyle::new(label_size, 550.0))
                        .color(text2())
                        .align(Align::Center)
                        .truncate()
                        .w_full(),
                );
            tile = match title {
                "扫描软件" => tile.on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.scan()),
                "切换主题" => tile.on_press(|s: &mut AppState, tx: &mut Tx| {
                    let next = s.prefs.theme.cycle();
                    s.set_theme(next, tx);
                }),
                "配置目录" => tile.on_press(|s: &mut AppState, _tx: &mut Tx| s.open_config_dir()),
                "项目仓库" => tile.on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.open_project_page()),
                _ => tile,
            };
            line = line.child(widgets::observe_card_press(item_id, tile));
        }
        table = table.child(line);
    }
    table
}

fn render_system_item(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32, ghost: bool) -> El {
    let item_id = item.id;
    let editing = s.console.edit_mode && !ghost;
    let modal_open = !ghost && s.console_widget_modal == Some(item_id);
    let card_h = h_px;
    let grid = tile_grid(s, w_px, card_h);
    let tools = if modal_open {
        el().w_full().h_full()
    } else {
        let tools = render_system_tools(s, item_id, &grid);
        if editing { tools.inert() } else { tools }
    };
    let card_pressed =
        !ghost && !editing && !modal_open && s.console_widget_press == Some(item_id);
    let card_header = widget_header(item_id, "系统功能".into(), &icons::GRID);
    let card = col()
        .key("system-card")
        .w_full()
        .h(card_h)
        .min_h(0.0)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(card_bg())
        .border(
            1.0,
            if editing {
                accent_color().alpha(0.45)
            } else {
                card_border()
            },
        )
        .group_border(if editing {
            accent_color().alpha(0.45)
        } else {
            accent_color().alpha(0.34)
        })
        .scale(if card_pressed { 0.985 } else { 1.0 })
        .scale_motion(Curve::tween(0.08, Easing::EASE_OUT))
        .brightness(if card_pressed { 0.985 } else { 1.0 })
        .brightness_motion(Curve::tween(0.08, Easing::EASE_OUT))
        .hover_brightness(1.03)
        .hover_motion(HOVER_IN, HOVER_OUT)
        .shadow(6.0, 18.0, card_shadow())
        .padding(grid.pad)
        .gap(grid.header_gap)
        .child(card_header)
        .child(
            col().key("system-card-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .items_start()
                .justify_start()
                .child(tools),
        );
    let inner = col()
        .key(format!("desk-inner-{item_id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(card);
    let is_source = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.item_id == item_id);
    let content = if !editing && !ghost {
        widget_drag_claims(item_id, inner)
    } else {
        inner
    };
    let hover_shadow = card_hover_shadow(item_id, card_pressed);
    let mut root = col()
        .key(if ghost {
            format!("desk-drag-ghost-item-{item_id}")
        } else {
            format!("desk-item-{item_id}")
        })
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(hover_shadow)
        .child(content);
    if ghost {
        return root;
    }
    if is_source {
        root = root.opacity(0.28);
    }
    if editing {
        root = root
            .cursor(Cursor::Grab)
            .click_slop(DIRECT_DRAG_SLOP)
            .on_drag(item_drag_handler(item_id))
            .child(remove_badge(
                format!("edit-system-remove-{item_id}"),
                "移除系统功能小组件".into(),
                move |s: &mut AppState, _tx: &mut Tx| s.console_remove_widget(item_id),
            ))
            .child(resize_handle(item_id));
    } else {
        root = root
            .hover_group()
            .press_group()
            .hover_motion(HOVER_IN, HOVER_OUT)
            .press_motion(PRESS_IN, PRESS_OUT)
            .click_slop(DIRECT_DRAG_SLOP)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                s.console_open_widget_modal(item_id);
            })
            .on_drag(item_drag_handler(item_id))
            .long_press_delay(Duration::from_millis(480))
            .on_long_press(move |s: &mut AppState, p, _tx: &mut Tx| {
                s.console_open_item_menu(item_id, Some([p.window_x, p.window_y, 0.0, 0.0]));
            })
            .child(resize_handle(item_id));
    }
    root
}

fn render_item_with(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32, ghost: bool) -> El {
    match &item.kind {
        DeskItemKind::App { .. } => render_app_item(s, item, w_px, h_px, ghost),
        DeskItemKind::Folder { .. } => render_folder_item(s, item, w_px, h_px, ghost),
        DeskItemKind::Plugin { .. } => render_widget_item(s, item, h_px, ghost),
        DeskItemKind::System => render_system_item(s, item, w_px, h_px, ghost),
    }
}

pub fn render_item(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32) -> El {
    render_item_with(s, item, w_px, h_px, false)
}

/// 拖拽时跟随指针的浮起预览：只保留元素视觉，不附带编辑角标、缩放手柄与交互。
pub fn render_ghost(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32) -> El {
    render_item_with(s, item, w_px, h_px, true).inert()
}

/// 小组件二级弹窗内的放大内容：所有内置与插件小组件统一由宿主按给定宽高渲染。
/// 打开弹窗时桌面卡片正文会被隐藏，避免同一份内容 / 控件 key 同时挂载两份。
pub(super) fn render_widget_modal_body(
    s: &AppState,
    item: &DeskItem,
    width: f32,
    height: f32,
) -> Option<El> {
    let item_id = item.id;
    match &item.kind {
        DeskItemKind::Plugin {
            plugin_id,
            widget_id,
        } => {
            let body = widgets::render_plugin(s, item_id, plugin_id, widget_id, height);
            Some(
                col().key(format!("widget-modal-body-{item_id}"))
                    .w_full()
                    .h_full()
                    .min_h(0.0)
                    .child(body),
            )
        }
        DeskItemKind::System => {
            let gap = 16.0;
            let tile_w = ((width - gap * 3.0) / 4.0).clamp(80.0, 160.0);
            let grid = TileGrid {
                pad: 0.0,
                header_gap: 0.0,
                gap,
                inner_h: (height - 20.0).max(80.0),
                mini: tile_w,
                max_cols: 4,
            };
            let tools = render_system_tools(s, item_id, &grid);
            Some(
                col().key(format!("widget-modal-body-{item_id}"))
                    .w_full()
                    .h_full()
                    .min_h(0.0)
                    .items_center()
                    .justify_center()
                    .child(col().w_full().h(220.0).child(tools)),
            )
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_threshold_matches_slop() {
        assert!(!drag_distance_exceeded(5.9, 5.9, false));
        assert!(drag_distance_exceeded(6.1, 0.0, false));
        assert!(drag_distance_exceeded(0.0, 6.1, false));
        // 触屏跟随 Rune 原生 8pt 欧氏 slop，避免 6~8px 拖动后仍触发点击。
        assert!(!drag_distance_exceeded(5.6, 5.6, true));
        assert!(drag_distance_exceeded(8.1, 0.0, true));
    }
}


