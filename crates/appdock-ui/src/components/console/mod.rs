//! 控制台界面：手机桌面式统一网格（小组件 / AppIcon / 文件夹）+ 底部 Dock。
//!
//! - 普通态：单击 App 启动、单击文件夹打开面板；右键 / 长按打开统一操作菜单；
//!   普通态不允许拖拽排序、合并、缩放。
//! - 编辑态：通过顶栏「编辑桌面」或小组件菜单「编辑布局」进入；可拖动排序、合并文件夹、调整大小；
//!   右上角「完成」、单击空白或 Esc 退出。
//! - 底部 Dock 是 App 的存放区（数量不设硬上限，自适应缩放/横向滚动）；没有项时不占位。

use crate::i18n::text;
mod items;
pub mod surface;
mod overlays;
mod picker;
mod tidy;
pub mod widgets;

use rune::tok::TextStyle;
use rune::{Anim, Color, Cursor, Curve, Easing, El, ScrollSnapAlign, ScrollSnapStop, ScrollSnapType, Transition, Tx, WheelEvent, col, el, icon, row};

use crate::AppState;
use crate::icons;
use crate::theme::*;

pub use overlays::{
    app_action_menu, background_backdrop, background_panel, console_undo_bar,
    desktop_context_menu, folder_backdrop, folder_drag_overlay, folder_panel, rename_backdrop,
    rename_dialog, widget_modal, widget_modal_backdrop,
};
pub use picker::{widget_picker, widget_picker_backdrop};

/// 录制用调试场景 `console-tidy`（仅开发版）：在 `on_layout` 写入真实 `root_rect` 后
/// 初始化确定性「乱序」桌面（不自动播放整理动画；由场景时间线驱动）。
/// 没有该场景标记时是空操作。
#[cfg(debug_assertions)]
pub fn maybe_init_console_tidy_scene(s: &mut AppState) {
    if !crate::take_console_tidy_scene_pending() {
        return;
    }
    init_console_tidy_scene(s);
    crate::mark_console_tidy_scene_ready();
}

/// 录制场景 `console-tidy` 的确定性乱序桌面：6 张「系统功能」卡（无隐私、不依赖本机
/// 软件），小网格下分散在 3 列 × 2 行；只改内存状态，不写配置、不改偏好。
#[cfg(debug_assertions)]
pub fn init_console_tidy_scene(s: &mut AppState) {
    use crate::console::{DeskItem, DeskItemKind, GridSize, GridSlot};
    if !appdock_core::profile::is_dev() {
        return;
    }
    s.console.items.clear();
    s.console.clear_slots();
    s.console.pinned_apps.clear();
    s.console.page = 0;
    s.console.grid_size = GridSize::Small;

    let mut items: Vec<DeskItem> = Vec::new();
    for id in 0..6u64 {
        items.push(DeskItem {
            id,
            kind: DeskItemKind::System,
            w: 2,
            h: 2,
        });
    }
    // 乱：0:(0,0) 1:(6,0) 2:(0,2) 3:(4,0) 4:(2,2) 5:(4,2)
    let messy: [(usize, usize); 6] = [(0, 0), (6, 0), (0, 2), (4, 0), (2, 2), (4, 2)];
    let mut slots = std::collections::HashMap::new();
    for (id, (col, row)) in items.iter().map(|i| i.id).zip(messy) {
        slots.insert(id, GridSlot { page: 0, col, row });
    }
    s.console.items = items;
    s.console.slots = slots;
    s.console.clamp_page();
}

fn accent_color() -> Color {
    crate::theme::accent()
}

/// 底部 Dock 是 App 的存放区；按配置顺序展示，不设数量硬上限。
fn dock_ids(s: &AppState) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for id in &s.console.pinned_apps {
        if s.dock.app(id).is_some() && !ids.iter().any(|x| x == id) {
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
    let hover = s.console_dock_drop_hover();
    let dragging_dock_id = s
        .console
        .dock_drag
        .as_ref()
        .filter(|d| d.active)
        .map(|d| d.app_id.clone());
    let dock =
        crate::console::dock_layout((s.console.root_rect[2] - 48.0).max(120.0), ids.len());
    let icon_side = dock.icon;
    let mut items_row = row()
        .items_center()
        .gap(dock.gap)
        .px(4.0)
        .justify_start();
    for id in ids {
        let Some(app) = s.dock.app(&id) else {
            continue;
        };
        let launch_id = app.id.clone();
        let menu_id = app.id.clone();
        let dock_accent = accent_color();
        let icon_shell = el()
            .key(format!("dock-icon-shell-{}", app.id))
            .size(icon_side, icon_side)
            .radius(icon_side * 0.25)
            .origin(0.5, 1.0)
            .border(1.0, Color::TRANSPARENT)
            .group_border(dock_accent.alpha(0.18))
            .press_border(dock_accent.alpha(0.30))
            .group_scale(1.08)
            .group_press_scale(0.88)
            .press_brightness(0.94)
            .child(
                el().key(format!("dock-icon-glow-{}", app.id))
                    .pin(Some(-3.0), Some(-3.0), None, None)
                    .size(icon_side + 6.0, icon_side + 6.0)
                    .radius(icon_side * 0.30 + 3.0)
                    .fill(dock_accent.alpha(0.16))
                    .shadow(8.0, 16.0, dock_accent.alpha(0.22))
                    .inert()
                    .group_opacity(0.0, 1.0),
            )
            .child(crate::art::app_icon_tile(
                s,
                app,
                icon_side,
                icon_side * 0.28,
                icon_side * 0.345,
            ));
        let drag_id = app.id.clone();
        let is_dragging = dragging_dock_id.as_deref() == Some(app.id.as_str());
        let mut btn = el().key(format!("console-dock-{}", app.id))
            .role("button")
            .label(format!("{}，点击启动，拖拽可排序，右键更多操作", app.name))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .size(icon_side, icon_side)
            .radius(icon_side * 0.25)
            .center()
            .fill(Color::TRANSPARENT)
            .hover_group()
            .press_group()
            .hover_motion(HOVER_IN, HOVER_OUT)
            .press_motion(PRESS_IN, PRESS_OUT)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                if s.console.dock_drag_suppress.as_deref() == Some(launch_id.as_str()) {
                    s.console.dock_drag_suppress = None;
                    return;
                }
                s.console.dock_drag_suppress = None;
                s.console_launch_app(&launch_id)
            })
            .on_secondary_press(move |s: &mut AppState, p: rune::PointerPress, _tx: &mut Tx| {
                s.console_open_app_menu_at(&menu_id, [p.x, p.y, 0.0, 0.0]);
            })
            .on_drag(move |s: &mut AppState, d: &mut rune::Drag, _tx: &mut Tx| match d.phase {
                rune::Phase::Down => {
                    s.console_dock_drag_begin(drag_id.clone(), d.window_point());
                }
                rune::Phase::Move => {
                    s.console_dock_drag_update(d.window_point());
                }
                rune::Phase::Up => {
                    s.console_dock_drag_end(d.cancelled());
                }
            })
            .opacity(if is_dragging { 0.55 } else { 1.0 })
            .child(icon_shell);
        if s.dock.is_running(&app.id) {
            btn = btn.child(
                el().pin(Some(icon_side * 0.442), None, None, Some(-3.0))
                    .size(6.0, 6.0)
                    .radius(3.0)
                    .fill(ok())
                    .shadow(4.0, 0.0, ok().alpha(0.55)),
            );
        }
        items_row = items_row.child(btn);
    }
    let content_w = dock.content_w;
    let mut viewport = row()
        .key("console-dock-viewport")
        .w(dock.viewport_w)
        .h(64.0)
        .items_center()
        .justify_center()
        .radius(20.0)
        .fill(if hover {
            accent_color().alpha(0.14)
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if hover {
                accent_color().alpha(0.65)
            } else {
                Color::TRANSPARENT
            },
        );
    if dock.max_scroll > 0.0 {
        viewport = viewport.scroll_x().scroll_x_wheel(true).justify_start();
    }
    viewport = viewport.child(items_row.w(content_w).h(64.0).justify_start());
    row()
        .w_full()
        .h(crate::console::DOCK_BAR_HEIGHT)
        .items_center()
        .justify_center()
        .pb(6.0)
        .child(viewport)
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

/// 控制台桌面滚轮翻页：挂在桌面分页器与控制台根节点上，鼠标位于桌面、分页圆点或底部 Dock 时都能翻页。
/// 精确触控板 / 触摸双指滑动累计手势位移，越阈值后走与圆点 / 滚轮相同的翻页 glide；
/// 一次手势最多翻一页，松手、反向或空闲超过 0.28s 后重新武装。离散鼠标滚轮一档翻一页。
fn console_page_wheel(s: &mut AppState, e: WheelEvent, tx: &mut Tx) -> bool {
    if s.console.drag.as_ref().is_some_and(|drag| drag.active) {
        return true;
    }
    if s.console_dock_scrollable()
        && e.y > s.console.root_rect[3] - crate::console::DOCK_BAR_HEIGHT + 0.5
    {
        return false;
    }
    let dir = page_wheel_direction(&mut s.console_page_wheel, &e, s.dock.clock);
    let precise = e.touch || (e.precise && !e.notch);
    if dir == 0 { return precise; }
    if precise { tx.animated(); }
    let pages = s.console.page_count().max(1);
    let current = s.console.page.min(pages - 1);
    let target = current.saturating_add_signed(dir).min(pages - 1);
    if target != s.console.page { s.console_go_page(target, tx); }
    true
}

fn page_wheel_direction(st: &mut crate::ConsolePageWheelState, e: &WheelEvent, now: f64) -> isize {
    if e.touch || (e.precise && !e.notch) {
        let mut trigger_dir = 0isize;
        {
            if now - st.last_event_at > 0.28 {
                st.accum_x = 0.0;
                st.accum_y = 0.0;
                st.axis = 0;
                st.triggered = false;
            }
            st.last_event_at = now;
            match e.phase {
                rune::GesturePhase::Began => {
                    st.accum_x = 0.0;
                    st.accum_y = 0.0;
                    st.axis = 0;
                    st.triggered = false;
                }
                rune::GesturePhase::Ended => {
                    st.accum_x = 0.0;
                    st.accum_y = 0.0;
                    st.axis = 0;
                    st.triggered = false;
                    return 0;
                }
                rune::GesturePhase::Moved => {}
            }
            if e.momentum {
                return 0;
            }
            if st.axis == 0 {
                if e.dx.abs() >= e.dy.abs() && e.dx.abs() > 0.5 {
                    st.axis = 1;
                } else if e.dy.abs() > 0.5 {
                    st.axis = 2;
                }
            }
            let delta = if st.axis == 1 {
                e.dx
            } else if st.axis == 2 {
                e.dy
            } else {
                0.0
            };
            if delta != 0.0 {
                let acc = if st.axis == 1 {
                    &mut st.accum_x
                } else {
                    &mut st.accum_y
                };
                if *acc != 0.0 && acc.signum() != delta.signum() {
                    *acc = 0.0;
                }
                *acc += delta;
            }
            if !st.triggered {
                let acc = if st.axis == 1 { st.accum_x } else { st.accum_y };
                if acc.abs() >= 40.0 {
                    trigger_dir = if acc < 0.0 { 1 } else { -1 };
                    st.triggered = true;
                    st.accum_x = 0.0;
                    st.accum_y = 0.0;
                }
            }
        }
        return trigger_dir;
    }
    *st = Default::default();
    if e.dy < -0.01 || (e.dy.abs() <= 0.01 && e.dx < -0.01) {
        1isize
    } else if e.dy > 0.01 || (e.dy.abs() <= 0.01 && e.dx > 0.01) {
        -1isize
    } else {
        0
    }
}

pub fn console_view(s: &AppState, reduced_motion: bool) -> El {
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
    let drag_active = s.console.drag.as_ref().filter(|drag| drag.active);
    let drop_snap_item = s
        .console_drop_snap
        .filter(|(_, until)| s.dock.clock <= *until)
        .map(|(id, _)| id);
    let drop_landing = s.console_drop_landing;
    // 拖拽可临时预览尚未落盘的新页（target_page == layout.page_count()）。
    let pages = layout
        .page_count()
        .max(drag_active.map_or(1, |drag| drag.target_page + 1));
    let active_page = drag_active
        .map(|drag| drag.target_page)
        .unwrap_or(s.console.page)
        .min(pages.saturating_sub(1));
    let editing = s.console.edit_mode;
    let resizing = s.console.resize.as_ref();

    /* ---------- 横向分页桌面 ---------- */
    let mut pager = row()
        .key("console-pager")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll_x()
        .scroll_snap_type(ScrollSnapType::x_mandatory())
        .on_wheel(console_page_wheel)
        .on_scroll_snap(|s: &mut AppState, key: Option<&str>| {
            if let Some(page) = key
                .and_then(|k| k.strip_prefix("console-page-"))
                .and_then(|n| n.parse::<usize>().ok())
            {
                let max_page = match s.console.drag.as_ref().filter(|drag| drag.active) {
                    Some(drag) => s.console.page_count().max(drag.target_page + 1),
                    None => s.console.page_count(),
                }
                .saturating_sub(1);
                s.console.page = page.min(max_page);
            }
        });

    // 整理动画期间旧 key 元素要立刻让位，避免旧位置残留半透明重影叠在滑动项上。
    let tidy_active = s
        .layout_tidy
        .as_ref()
        .is_some_and(|anim| s.dock.clock >= anim.started_at && s.dock.clock <= anim.until);
    for pi in 0..pages {
        let entries = layout
            .pages
            .get(pi)
            .map(|entries| entries.as_slice())
            .unwrap_or(&[]);
        let mut grid = el()
            .key(format!("desk-grid-{pi}"))
            .w(layout.metrics.grid_w)
            .h(layout.metrics.grid_h);
        if tidy_active {
            grid = grid
                .child_exit(Transition::none())
                .child_exit_motion(Anim::INSTANT);
        }
        for placed in entries {
            let Some(item) = s.console.items.get(placed.item_index) else {
                continue;
            };
            let rect = layout.item_rect(placed);
            let local_x = rect[0] - layout.grid_x;
            let local_y = rect[1] - layout.grid_y;
            let is_resizing_item = resizing.is_some_and(|r| r.item_id == placed.item_id);
            let landing = drop_landing.filter(|landing| landing.item_id == placed.item_id);
            let tidy_version = s
                .layout_tidy_versions
                .get(&placed.item_id)
                .copied()
                .unwrap_or(0);
            let tidy_move = s
                .layout_tidy
                .as_ref()
                .filter(|anim| s.dock.clock >= anim.started_at && s.dock.clock <= anim.until)
                .and_then(|anim| anim.moves.get(&placed.item_id).map(|mv| (anim, mv)));
            let shell_key = if tidy_version > 0 {
                format!("desk-item-shell-{}-t{tidy_version}", placed.item_id)
            } else {
                format!("desk-item-shell-{}", placed.item_id)
            };
            let mut shell = el()
                .key(shell_key)
                .pin(Some(local_x), Some(local_y), None, None)
                .size(rect[2], rect[3])
                .transition(Transition::scale(0.94).combined(Transition::opacity()))
                .transition_motion(
                    Curve::tween(0.18, Easing::EASE_OUT),
                    Curve::tween(0.13, Easing::EASE_IN),
                )
                // 刚拖拽落位的项瞬时落位；其他布局变化（切网格档位 / 窗口变化等）保留 0.20s 平滑帧动画。
                .frame_motion(if resizing.is_some() || drop_snap_item == Some(placed.item_id) {
                    Anim::INSTANT
                } else {
                    Anim::from(Curve::tween(0.20, Easing::EASE_OUT))
                });
            let inner = items::render_item(s, item, rect[2], rect[3])
                .w_full()
                .h_full()
                .transition(Transition::none());
            let mut content = col().w_full().h_full().child(inner);
            if s.console.desktop_session.active() && !editing
                && matches!(item.kind, crate::console::DeskItemKind::Plugin { .. })
            {
                content = content.clip_rounded(16.0);
            }
            if let Some((anim, mv)) = tidy_move {
                // 被小坞抓起的组件：旧位置等待 → 抓取时缩小 → 搬运 → 落位回弹。
                content = tidy::item_pick_scale(content, mv.grab_start, anim.speed);
                let mut tidy_transition = Transition::offset(mv.dx, mv.dy);
                tidy_transition.insertion.scale = 1.0;
                shell = shell
                    .transition(tidy_transition)
                    .transition_motion(
                        Curve::tween(mv.duration, Easing::EASE_IN_OUT),
                        Curve::tween(0.16, Easing::EASE_IN),
                    )
                    .enter_delay(mv.delay);
            }
            shell = shell.child(content);
            let rest_scale = if editing && !is_resizing_item {
                0.985
            } else {
                1.0
            };
            if editing && !is_resizing_item {
                shell = shell
                    .scale(rest_scale)
                    .scale_motion(Curve::tween(0.20, Easing::EASE_OUT));
            }
            if let Some(landing) = landing
                && !reduced_motion
            {
                if landing.released {
                    // 落位起始帧之后立刻回弹：只动缩放 / 透明度，位置保持 INSTANT，不干扰 ghost 消失。
                    shell = shell
                        .scale(rest_scale)
                        .scale_motion(Curve::tween(0.12, Easing::EASE_OUT))
                        .opacity(1.0)
                        .opacity_motion(Curve::tween(0.10, Easing::EASE_OUT));
                } else {
                    shell = shell
                        .scale(rest_scale * 0.96)
                        .scale_motion(Anim::INSTANT)
                        .opacity(0.65)
                        .opacity_motion(Anim::INSTANT);
                }
            }
            grid = grid.child(shell);
        }
        if let Some(preview) = &s.ai_layout_preview {
            let metrics = &layout.metrics;
            let pitch = metrics.cell + metrics.gap;
            for target in preview.placements.iter().filter(|p| p.page == pi) {
                let is_new = preview.added_item_ids.contains(&target.item_id);
                let w = target.w as f32 * metrics.cell
                    + target.w.saturating_sub(1) as f32 * metrics.gap;
                let h = target.h as f32 * metrics.cell
                    + target.h.saturating_sub(1) as f32 * metrics.gap;
                let mut ghost = el().key(format!("ai-preview-target-{pi}-{}", target.item_id))
                    .pin(Some(target.x as f32 * pitch), Some(target.y as f32 * pitch), None, None)
                    .size(w, h)
                    .radius(16.0)
                    .fill(accent_color().alpha(if is_new { 0.12 } else { 0.06 }))
                    .border(2.0, accent_color().alpha(if is_new { 0.95 } else { 0.82 }))
                    .inert();
                if !is_new {
                    ghost = ghost.border_dash(6.0, 4.0);
                }
                grid = grid.child(ghost);
            }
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
            // 缩小放置停留到点后，高亮框按缩小后的尺寸显示；此处放不下时改为中性虚线提示。
            if let Some(drag) = drag_active
                && drag.merge_target.is_none()
                && let Some(slot) = drag.snap_slot
                && slot.page == pi
            {
                let x = slot.col as f32 * pitch;
                let y = slot.row as f32 * pitch;
                let shrink_active = drag.shrink_applied && drag.shrink_fit.is_some();
                let (cell_w, cell_h) = if shrink_active {
                    drag.shrink_fit.map(|(w, h, _)| (w, h)).unwrap_or((1, 1))
                } else {
                    let item = s.console.item(drag.item_id);
                    item.map(|it| (it.w, it.h)).unwrap_or((1, 1))
                };
                let (drop_w, drop_h) = if drag.shrink_applied && drag.shrink_fit.is_none() {
                    (drag.ghost_size[0], drag.ghost_size[1])
                } else {
                    (
                        cell_w as f32 * metrics.cell
                            + cell_w.saturating_sub(1) as f32 * metrics.gap,
                        cell_h as f32 * metrics.cell
                            + cell_h.saturating_sub(1) as f32 * metrics.gap,
                    )
                };
                let mut frame = el().key(format!("desk-grid-drop-target-{pi}"))
                    .pin(Some(x), Some(y), None, None)
                    .size(drop_w, drop_h)
                    .radius(16.0)
                    .inert();
                if shrink_active {
                    frame = frame
                        .fill(accent_color().alpha(0.10))
                        .border(2.0, accent_color())
                        .border_dash(6.0, 4.0);
                } else {
                    frame = frame
                        .fill(accent_color().alpha(0.06))
                        .border(2.0, accent_color().alpha(0.90));
                }
                grid = grid.child(frame);
                // 缩小提示徽标放在落点框外，避免被缩小后的格子裁切；贴边时夹回网格内。
                if shrink_active {
                    let badge_w = 108.0;
                    let badge_h = 22.0;
                    let bx = (x + drop_w * 0.5 - badge_w * 0.5)
                        .clamp(0.0, (metrics.grid_w - badge_w).max(0.0));
                    let by = if y >= badge_h + 4.0 {
                        y - badge_h - 4.0
                    } else {
                        (y + drop_h + 4.0)
                            .clamp(0.0, (metrics.grid_h - badge_h).max(0.0))
                    };
                    grid = grid.child(
                        el().key(format!("desk-grid-drop-shrink-badge-{pi}"))
                            .pin(Some(bx), Some(by), None, None)
                            .h(badge_h)
                            .px(8.0)
                            .radius(11.0)
                            .fill(accent_color())
                            .center()
                            .inert()
                            .child(
                                text(format!("已缩小为 {}×{}", cell_w, cell_h))
                                    .font(TextStyle::new(10.5, 650.0))
                                    .color(Color::WHITE),
                            ),
                    );
                }
            }
            // 指针所在区域连最小尺寸都放不下：给出明确原因，避免用户以为松手会生效。
            if let Some(drag) = drag_active
                && drag.merge_target.is_none()
                && drag.shrink_full
                && !drag.dock_target
                && pi == active_page
                && !drag.pointer.is_empty()
            {
                let hint_w = 156.0;
                let hint_h = 26.0;
                let local_x = (drag.pointer[0] - layout.root[0] - hint_w * 0.5)
                    .clamp(8.0, (layout.root[2] - hint_w - 8.0).max(8.0));
                let local_y = (drag.pointer[1] - layout.root[1] - 42.0).max(8.0);
                grid = grid.child(
                    el().key(format!("desk-grid-drop-full-hint-{pi}"))
                        .pin(Some(local_x), Some(local_y), None, None)
                        .size(hint_w, hint_h)
                        .radius(13.0)
                        .fill(panel_bg().alpha(0.94))
                        .border(1.0, card_border())
                        .center()
                        .inert()
                        .child(
                            text("此处放不下，拖到其他位置")
                                .font(TextStyle::new(11.0, 600.0))
                                .color(foreground()),
                        ),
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
        for pet in tidy::page_overlays(s, &layout, pi) {
            grid = grid.child(pet);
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
            .opacity(if is_active { 1.0 } else { 0.48 })
            .opacity_motion(Curve::tween(0.22, Easing::EASE_OUT))
            .scale(if is_active { 1.0 } else { 0.94 })
            .scale_motion(rune::Spring::new(0.34, 0.0))
            .scroll_snap_align(ScrollSnapAlign::Start)
            .scroll_snap_stop(ScrollSnapStop::Always)
            .child(grid);
        pager = pager.child(page);
    }

    /* ---------- 分页圆点（仅多于 1 页时显示） ---------- */
    let mut dots = row()
        .key("console-pager-dots")
        .w_full()
        .h(28.0)
        .justify_center()
        .items_center()
        .gap(0.0);
    if pages > 1 {
        let mut pills = row()
            .key("console-pager-pills")
            .h(24.0)
            .px(6.0)
            .radius(12.0)
            .items_center()
            .justify_center()
            .fill(black(0.32))
            .border(1.0, white(0.16))
            .shadow(4.0, 10.0, black(0.28))
            .group_opacity(0.45, 1.0)
            .group_motion(HOVER_IN, HOVER_OUT);
        for i in 0..pages {
            let active = i == active_page;
            pills = pills.child(
                el().key(format!("console-dot-{i}"))
                    .role("button")
                    .label(format!("第 {} 页", i + 1))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .size(28.0, 28.0)
                    .radius(9.0)
                    .hover_fill(white(0.10))
                    .press_scale(0.94)
                    .center()
                    .on_press(move |s: &mut AppState, tx: &mut Tx| {
                        let p = i.min(s.console.page_count().saturating_sub(1));
                        s.console_go_page(p, tx);
                    })
                    .child(
                        el().key(format!("console-dot-pill-{i}"))
                            .size(if active { 22.0 } else { 6.0 }, 6.0)
                            .radius(3.0)
                            .fill(if active { accent_color() } else { white(0.62) })
                            .frame_motion(Curve::tween(0.15, Easing::EASE_OUT)),
                    ),
            );
        }
        dots = dots.child(
            row()
                .key("console-pager-hover")
                .w(12.0 + pages as f32 * 28.0)
                .h(24.0)
                .items_center()
                .justify_center()
                .hover_group()
                .hover_motion(HOVER_IN, HOVER_OUT)
                .child(pills),
        );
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
            // 录制用调试场景（`--scene console-tidy`，仅开发版）：在真实窗口尺寸写入
            // root_rect 的这一刻构建确定性桌面并播放一次真实整理动画。
            #[cfg(debug_assertions)]
            maybe_init_console_tidy_scene(s);
        })
        .on_background_press(|s: &mut AppState, tx: &mut Tx| {
            if s.console.edit_mode {
                s.console_edit_exit(tx);
            }
        })
        .on_secondary_press(|s: &mut AppState, p: rune::PointerPress, tx: &mut Tx| {
            s.console_desktop_secondary_press(p.x, p.y, tx);
        })
        .on_wheel(console_page_wheel);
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
    } else if s.console.desktop_session.compact_height > 0.0 {
        el().w_full().h(crate::console::DOCK_BAR_HEIGHT)
    } else if s.console.desktop_session.show_dock() {
        dock_bar(s)
    } else {
        el().size(0.0, 0.0)
    };
    root = root.child(pager).child(dots).child(bottom);
    if !editing && s.console_dock_dragging_app() {
        let dock_visible = s.console_dock_visible();
        let dock_hover = s.console_dock_drop_hover();
        if !dock_visible {
            let [zx, zy, zw, zh] = s.console_dock_drop_zone();
            let local_x = zx - s.console.root_rect[0];
            let local_y = zy - s.console.root_rect[1];
            root = root.child(
                el().key("console-dock-drop-zone")
                    .pin(Some(local_x), Some(local_y), None, None)
                    .w(zw)
                    .h(zh)
                    .radius(18.0)
                    .fill(if dock_hover {
                        accent_color().alpha(0.18)
                    } else {
                        panel_bg().alpha(0.88)
                    })
                    .border(
                        if dock_hover { 2.0 } else { 1.0 },
                        if dock_hover {
                            accent_color()
                        } else {
                            accent_color().alpha(0.45)
                        },
                    )
                    .shadow(8.0, 22.0, black(if is_dark() { 0.32 } else { 0.12 }))
                    .center()
                    .inert()
                    .child(
                        text("拖到此处移到 Dock")
                            .font(TextStyle::new(12.5, 600.0))
                            .color(if dock_hover {
                                accent_color()
                            } else {
                                foreground()
                            }),
                    ),
            );
        } else if dock_hover {
            let hint_w = 132.0;
            let hint_h = 28.0;
            let local_x = (s.console.root_rect[2] - hint_w) * 0.5;
            let local_y =
                s.console.root_rect[3] - crate::console::DOCK_BAR_HEIGHT - hint_h - 2.0;
            root = root.child(
                el().key("console-dock-drop-hint")
                    .pin(Some(local_x), Some(local_y), None, None)
                    .w(hint_w)
                    .h(hint_h)
                    .radius(14.0)
                    .fill(accent_color())
                    .shadow(4.0, 12.0, accent_color().alpha(0.32))
                    .center()
                    .inert()
                    .child(
                        text("松开移到 Dock")
                            .font(TextStyle::new(11.5, 650.0))
                            .color(Color::WHITE),
                    ),
            );
        }
    }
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
        // 缩小放置停留到点后，ghost 与落点高亮框一起缩到新尺寸，保证所见即所得。
        let (ghost_w, ghost_h) = if drag.shrink_applied
            && let Some((sw, sh, _)) = drag.shrink_fit
            && drag.merge_target.is_none()
            && !drag.dock_target
        {
            let metrics = &layout.metrics;
            (
                sw as f32 * metrics.cell + sw.saturating_sub(1) as f32 * metrics.gap,
                sh as f32 * metrics.cell + sh.saturating_sub(1) as f32 * metrics.gap,
            )
        } else {
            (drag.ghost_size[0], drag.ghost_size[1])
        };
        const GHOST_SCALE: f32 = 1.04;
        // 拖拽跟手：ghost 以中心放大，指针抓取点也按同样比例缩放，补偿后抓取点始终在指针下。
        // 缩小时尺寸变化较大，抓取点按当前 ghost 尺寸等比例缩放到指针附近，避免指针偏离 ghost。
        let grab = if drag.shrink_applied {
            [
                drag.grab_offset[0].min(ghost_w * 0.5),
                drag.grab_offset[1].min(ghost_h * 0.5),
            ]
        } else {
            drag.grab_offset
        };
        let left = drag.pointer[0] - layout.root[0] - grab[0] * GHOST_SCALE
            + ghost_w * (GHOST_SCALE - 1.0) * 0.5;
        let top = drag.pointer[1] - layout.root[1] - grab[1] * GHOST_SCALE
            + ghost_h * (GHOST_SCALE - 1.0) * 0.5;
        // 缩小后的 ghost 仍按当前桌面项的视觉渲染，只改变尺寸，不修改持久化数据。
        let ghost_item = if drag.shrink_applied {
            let mut shrunk = item.clone();
            if let Some((sw, sh, _)) = drag.shrink_fit {
                shrunk.w = sw;
                shrunk.h = sh;
            }
            shrunk
        } else {
            item.clone()
        };
        // 不挂 enter/exit transition：ghost 必须立刻满不透明度跟手，松手立即消失，避免拖影与残留淡出。
        root = root.child(
            el().key("console-drag-ghost")
                .pin(Some(left), Some(top), None, None)
                .w(ghost_w)
                .h(ghost_h)
                .inert()
                .opacity(1.0)
                .scale(GHOST_SCALE)
                .frame_motion(Anim::INSTANT)
                .transition(Transition::none())
                .child(items::render_ghost(s, &ghost_item, ghost_w, ghost_h)),
        );
    }
    root
}
