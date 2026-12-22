//! 控制台界面：手机桌面式统一网格（小组件 / AppIcon / 文件夹）+ 底部 Dock。
//!
//! - 普通态：单击 App 启动、单击文件夹打开面板；右键 / 长按打开统一操作菜单；
//!   普通态不允许拖拽排序、合并、缩放。
//! - 编辑态：通过顶栏「编辑桌面」或小组件菜单「编辑布局」进入；可拖动排序、合并文件夹、调整大小；
//!   右上角「完成」、单击空白或 Esc 退出。
//! - 底部 Dock 只显示用户手动固定的软件（最多 4 个）；没有固定项时不占位。

mod items;
mod overlays;
mod picker;
pub mod widgets;

use rune::tok::TextStyle;
use rune::{
    Anim, Color, Cursor, Curve, Easing, El, ScrollSnapAlign, ScrollSnapStop, ScrollSnapType,
    Transition, Tx, col, el, icon, row, text,
};

use crate::AppState;
use crate::icons;
use crate::theme::*;

pub use overlays::{
    app_action_menu, background_backdrop, background_panel, console_undo_bar,
    desktop_context_menu, folder_backdrop, folder_drag_overlay, folder_panel, rename_backdrop,
    rename_dialog,
};
pub use picker::{widget_picker, widget_picker_backdrop};

fn accent_color() -> Color {
    crate::theme::accent()
}

/// 底部 Dock 只显示用户手动固定的软件；默认什么都不显示。
fn dock_ids(s: &AppState) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for id in &s.console.pinned_apps {
        if ids.len() < 4 && s.dock.app(id).is_some() && !ids.iter().any(|x| x == id) {
            ids.push(id.clone());
        }
    }
    ids
}

fn dock_bar(s: &AppState) -> El {
    let ids = dock_ids(s);
    if ids.is_empty() {
        return el().size(0.0, 0.0);
    }
    let mut items_row = row().items_center().gap(10.0);
    for id in ids {
        let Some(app) = s.dock.app(&id) else {
            continue;
        };
        let launch_id = app.id.clone();
        let menu_id = app.id.clone();
        let mut btn = el().key(format!("console-dock-{}", app.id))
            .role("button")
            .label(format!("{}，点击启动，右键更多操作", app.name))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .size(52.0, 52.0)
            .radius(13.0)
            .center()
            .hover_fill(overlay(0.06))
            .press_scale(0.94)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                s.console_launch_app(&launch_id)
            })
            .on_secondary_press(move |s: &mut AppState, p: rune::PointerPress, _tx: &mut Tx| {
                s.console_open_app_menu_at(&menu_id, [p.x, p.y, 0.0, 0.0]);
            })
            .child(crate::art::app_icon_tile(s, app, 52.0, 14.5, 18.0));
        if s.dock.is_running(&app.id) {
            btn = btn.child(
                el().pin(Some(23.0), None, None, Some(-3.0))
                    .size(6.0, 6.0)
                    .radius(3.0)
                    .fill(ok()),
            );
        }
        if s.dock.update_for_app(&app.id).is_some() {
            btn = btn.child(
                el().pin(None, Some(-3.0), Some(-3.0), None)
                    .h(16.0)
                    .min_w(16.0)
                    .px(4.0)
                    .radius(8.0)
                    .fill(danger())
                    .border(2.0, panel_bg_solid())
                    .center()
                    .child(text("!").font(T_BADGE).color(Color::WHITE)),
            );
        }
        items_row = items_row.child(btn);
    }
    row().w_full().h(84.0).items_center().justify_center().pb(6.0).child(
        items_row
            .key("console-dock")
            .h(64.0)
            .px(14.0)
            .radius(20.0)
            .fill(panel_bg())
            .border(1.0, card_border())
            .shadow(
                10.0,
                28.0,
                black(if is_dark() { 0.38 } else { 0.10 }),
            ),
    )
}

fn edit_tool(
    key: &'static str,
    ic: &'static rune::Icon,
    label: &'static str,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    col().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .items_center()
        .gap(5.0)
        .padding(4.0)
        .radius(12.0)
        .hover_fill(overlay(0.05))
        .press_scale(0.95)
        .on_press(action)
        .child(
            el().size(44.0, 44.0)
                .radius(11.0)
                .fill(overlay(0.05))
                .border(1.0, overlay(0.07))
                .center()
                .child(icon(ic, 20.0).color(foreground())),
        )
        .child(
            text(label)
                .font(TextStyle::new(11.5, 550.0))
                .color(text2()),
        )
}

/// 编辑态底部工具栏：只保留「添加」「背景」；Dock 在编辑态隐藏。
fn edit_bar(_s: &AppState) -> El {
    row().w_full().h(84.0).items_center().justify_center().pb(6.0).child(
        row()
            .key("console-edit-bar")
            .h(64.0)
            .px(22.0)
            .gap(28.0)
            .items_center()
            .radius(20.0)
            .fill(panel_bg())
            .border(1.0, card_border())
            .shadow(
                10.0,
                28.0,
                black(if is_dark() { 0.38 } else { 0.10 }),
            )
            .child(edit_tool(
                "console-edit-add",
                &icons::PLUS,
                "添加",
                |s: &mut AppState, _tx: &mut Tx| s.console_open_picker(),
            ))
            .child(edit_tool(
                "console-edit-background",
                &icons::DESIGN,
                "背景",
                |s: &mut AppState, _tx: &mut Tx| s.console_open_background(),
            )),
    )
}

pub fn console_view(s: &AppState) -> El {
    let live_layout = s.console.layout();
    let mut layout = live_layout.clone();
    // 调整大小拖动中：其他项保持调整前快照位置，只让被拖对象按新尺寸预览。
    if let Some(res) = &s.console.resize {
        let base = s.console.layout_for_items(&res.snapshot_items);
        if let Some(live_placed) = live_layout.placed(res.item_id) {
            layout = base;
            for page in &mut layout.pages {
                for placed in page {
                    if placed.item_id == res.item_id {
                        placed.w = live_placed.w;
                        placed.h = live_placed.h;
                    }
                }
            }
        } else {
            layout = base;
        }
    }
    let pages = layout.page_count();
    let active_page = s.console.page.min(pages.saturating_sub(1));
    let editing = s.console.edit_mode;
    let drag_active = s.console.drag.as_ref().filter(|drag| drag.active);
    let resizing = s.console.resize.as_ref();

    /* ---------- 横向分页桌面 ---------- */
    let mut pager = row()
        .key("console-pager")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_x()
        .scroll_x_wheel(true)
        .scroll_snap_type(ScrollSnapType::x_mandatory())
        .on_scroll_snap(|s: &mut AppState, key: Option<&str>| {
            if let Some(page) = key
                .and_then(|k| k.strip_prefix("console-page-"))
                .and_then(|n| n.parse::<usize>().ok())
            {
                s.console.page = page;
            }
        });

    for (pi, entries) in layout.pages.iter().enumerate() {
        let mut grid = el()
            .key(format!("desk-grid-{pi}"))
            .w(layout.metrics.grid_w)
            .h(layout.metrics.grid_h);
        for placed in entries {
            let Some(item) = s.console.items.get(placed.item_index) else {
                continue;
            };
            let rect = layout.item_rect(placed);
            let local_x = rect[0] - layout.grid_x;
            let local_y = rect[1] - layout.grid_y;
            let is_resizing_item = resizing.is_some_and(|r| r.item_id == placed.item_id);
            let mut item_el = items::render_item(s, item, rect[2], rect[3])
                .pin(Some(local_x), Some(local_y), None, None)
                .size(rect[2], rect[3])
                .transition(
                    Transition::scale(0.94).combined(Transition::opacity()),
                )
                .transition_motion(
                    Curve::tween(0.18, Easing::EASE_OUT),
                    Curve::tween(0.13, Easing::EASE_IN),
                )
                .frame_motion(if resizing.is_some() {
                    Anim::INSTANT
                } else {
                    Anim::from(Curve::tween(0.20, Easing::EASE_OUT))
                });
            if editing && !is_resizing_item {
                item_el = item_el
                    .scale(0.985)
                    .scale_motion(Curve::tween(0.20, Easing::EASE_OUT));
            }
            grid = grid.child(item_el);
        }
        if (editing || drag_active.is_some()) && pi == active_page {
            // 手机桌面式网格：编辑 / 拖拽时显示所有可用格位，项只能吸附到这些整数格。
            let metrics = &layout.metrics;
            let pitch = metrics.cell + metrics.gap;
            let mut occupied = vec![vec![false; metrics.cols]; metrics.rows];
            for placed in entries {
                for dy in 0..placed.h.min(metrics.rows.saturating_sub(placed.y)) {
                    for dx in 0..placed.w.min(metrics.cols.saturating_sub(placed.x)) {
                        occupied[placed.y + dy][placed.x + dx] = true;
                    }
                }
            }
            for row in 0..metrics.rows {
                for col in 0..metrics.cols {
                    if occupied[row][col] {
                        continue;
                    }
                    grid = grid.child(
                        el().key(format!("desk-grid-empty-{pi}-{col}-{row}"))
                            .pin(Some(col as f32 * pitch), Some(row as f32 * pitch), None, None)
                            .size(metrics.cell, metrics.cell)
                            .radius(14.0)
                            .fill(overlay(0.015))
                            .border(1.0, overlay(0.10))
                            .border_dash(5.0, 4.0)
                            .inert(),
                    );
                }
            }
            for placed in entries {
                let rect = layout.item_rect(placed);
                let x = rect[0] - layout.grid_x;
                let y = rect[1] - layout.grid_y;
                let w = rect[2];
                let h = rect[3];
                let square = s
                    .console
                    .items
                    .get(placed.item_index)
                    .is_some_and(|item| item.is_square());
                let radius = if square { 20.0 } else { 16.0 };
                let slot = el().key(format!("desk-grid-slot-{pi}-{}", placed.item_id))
                    .pin(Some(x), Some(y), None, None)
                    .size(w, h)
                    .radius(radius)
                    .border(1.0, overlay(0.18))
                    .border_dash(5.0, 4.0)
                    .inert()
                    .transition(Transition::opacity())
                    .transition_motion(
                        Curve::tween(0.16, Easing::EASE_OUT),
                        Curve::tween(0.10, Easing::EASE_IN),
                    )
                    .enter_delay(0.03);
                grid = grid.child(slot);
            }
            // 拖拽落点预览：只高亮目标整数网格槽位，不移动 / 重排其他桌面项。
            if let Some(drag) = drag_active
                && drag.merge_target.is_none()
                && let Some(slot) = drag.snap_slot
                && slot.page == pi
            {
                let x = slot.col as f32 * pitch;
                let y = slot.row as f32 * pitch;
                let [ghost_w, ghost_h] = drag.ghost_size;
                grid = grid.child(
                    el().key(format!("desk-grid-drop-target-{pi}"))
                        .pin(Some(x), Some(y), None, None)
                        .size(ghost_w, ghost_h)
                        .radius(16.0)
                        .fill(accent_color().alpha(0.06))
                        .border(2.0, accent_color().alpha(0.90))
                        .inert(),
                );
            }
            if let Some(res) = resizing
                && res.changed
                && let Some(placed) = layout.placed(res.item_id)
                && placed.page == active_page
                && let Some(item) = s.console.item(res.item_id)
            {
                let rect = layout.item_rect(placed);
                let left = (rect[0] - layout.grid_x + rect[2] - 64.0).max(0.0);
                let top = (rect[1] - layout.grid_y + 6.0).max(0.0);
                grid = grid.child(
                    el().key("desk-resize-badge")
                        .pin(Some(left), Some(top), None, None)
                        .h(24.0)
                        .min_w(56.0)
                        .px(7.0)
                        .radius(8.0)
                        .fill(accent_color())
                        .shadow(4.0, 10.0, black(0.30))
                        .center()
                        .inert()
                        .child(
                            text(format!("{}×{}", item.w, item.h))
                                .font(TextStyle::new(11.0, 700.0))
                                .color(Color::WHITE),
                        ),
                );
            }
        }
        let is_active = pi == active_page;
        let page = col()
            .key(format!("console-page-{pi}"))
            .w(layout.page_w)
            .h_full()
            .min_h(0.0)
            .items_center()
            .justify_center()
            // 左右切屏：当前页放大提亮，前后页缩小压暗，配合 pager 弹簧滑动。
            .opacity(if is_active { 1.0 } else { 0.58 })
            .opacity_motion(Curve::tween(0.24, Easing::EASE_OUT))
            .scale(if is_active { 1.0 } else { 0.965 })
            .scale_motion(Curve::tween(0.28, Easing::EASE_OUT))
            .scroll_snap_align(ScrollSnapAlign::Start)
            .scroll_snap_stop(ScrollSnapStop::Always)
            .child(grid);
        pager = pager.child(page);
    }

    /* ---------- 分页圆点（仅多于 1 页时显示） ---------- */
    let mut dots = row()
        .key("console-pager-dots")
        .w_full()
        .h(22.0)
        .justify_center()
        .items_center()
        .gap(6.0);
    if pages > 1 {
        for i in 0..pages {
            let active = i == active_page;
            dots = dots.child(
                el().key(format!("console-dot-{i}"))
                    .role("button")
                    .label(format!("第 {} 页", i + 1))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .size(if active { 20.0 } else { 5.0 }, 5.0)
                    .radius(2.5)
                    .fill(if active { accent_color() } else { overlay(0.20) })
                    .hover_fill(if active { accent_color() } else { overlay(0.38) })
                    .frame_motion(Curve::tween(0.15, Easing::EASE_OUT))
                    .on_press(move |s: &mut AppState, tx: &mut Tx| {
                        let pages = s.console.page_count();
                        let p = i.min(pages.saturating_sub(1));
                        s.console.page = p;
                        let width = s.console.root_rect[2].max(360.0);
                        // 程序切页走弹簧滑动（跨多页连续滑过去），而不是瞬间跳转。
                        tx.scroll_to_glide(
                            "console-pager",
                            p as f32 * width,
                            0.0,
                            rune::ScrollGlide::new()
                                .spring(rune::Spring::new(0.32, 0.06))
                                .pre_jump(false),
                        );
                    }),
            );
        }
    }

    /* ---------- 根布局 ---------- */
    let mut root = col()
        .key("console-root")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(Color::TRANSPARENT)
        .on_layout(|s: &mut AppState, rect: [f32; 4]| {
            let _ = s.console.set_window_rect(rect);
        })
        .on_background_press(|s: &mut AppState, tx: &mut Tx| {
            if s.console.edit_mode {
                s.console_edit_exit(tx);
            }
        })
        .on_secondary_press(|s: &mut AppState, p: rune::PointerPress, tx: &mut Tx| {
            s.console_desktop_secondary_press(p.x, p.y, tx);
        });
    if editing {
        root = root.child(
            el().key("console-edit-scrim")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(black(0.20))
                .transition(Transition::opacity())
                .transition_motion(
                    Curve::tween(0.16, Easing::EASE_OUT),
                    Curve::tween(0.14, Easing::EASE_IN),
                ),
        );
    }
    let bottom = if editing {
        edit_bar(s)
            .transition(Transition::offset(0.0, 14.0).combined(Transition::opacity()))
            .transition_motion(
                Curve::tween(0.18, Easing::EASE_OUT),
                Curve::tween(0.12, Easing::EASE_IN),
            )
            .enter_delay(0.08)
    } else {
        dock_bar(s)
    };
    root = root.child(pager).child(dots).child(bottom);
    if editing {
        root = root.child(
            el().key("console-edit-done")
                .role("button")
                .label("完成桌面编辑")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .pin(None, Some(10.0), Some(28.0), None)
                .h(36.0)
                .min_w(80.0)
                .px(18.0)
                .radius(9.0)
                .fill(accent_color())
                .shadow(6.0, 16.0, accent_color().alpha(0.28))
                .hover_brightness(1.07)
                .press_scale(0.97)
                .center()
                .transition(Transition::scale(0.94).combined(Transition::opacity()))
                .transition_motion(
                    Curve::tween(0.14, Easing::EASE_OUT),
                    Curve::tween(0.10, Easing::EASE_IN),
                )
                .enter_delay(0.10)
                .on_press(|s: &mut AppState, tx: &mut Tx| s.console_edit_exit(tx))
                .child(
                    text("完成")
                        .font(TextStyle::new(13.0, 600.0))
                        .color(Color::WHITE),
                ),
        );
    }
    if let Some(drag) = drag_active
        && let Some(item) = s.console.item(drag.item_id)
    {
        let [ghost_w, ghost_h] = drag.ghost_size;
        // 拖拽图标实时跟手；整数网格落点由桌面上的蓝色目标框单独展示。
        let left = drag.pointer[0] - layout.root[0] - drag.grab_offset[0];
        let top = drag.pointer[1] - layout.root[1] - drag.grab_offset[1];
        root = root.child(
            el().key("console-drag-ghost")
                .pin(Some(left), Some(top), None, None)
                .w(ghost_w)
                .h(ghost_h)
                .inert()
                .opacity(1.0)
                .scale(1.04)
                .transition(Transition::scale(0.94).combined(Transition::opacity()))
                .transition_motion(
                    Curve::tween(0.24, Easing::EASE_OUT),
                    Curve::tween(0.12, Easing::EASE_IN),
                )
                .frame_motion(Anim::INSTANT)
                .child(items::render_ghost(s, item, ghost_w, ghost_h)),
        );
    }
    root
}
