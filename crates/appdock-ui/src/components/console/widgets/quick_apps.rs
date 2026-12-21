//! 「常用软件」组件：手机桌面风的应用图标网格（长按拖拽排序，点击弹出独立详情弹窗）。

use std::time::Duration;

use appdock_core::AppItem;
use rune::{Color, Cursor, El, Phase, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::art::app_icon_tile;
use crate::components::common::dot;
use crate::console::CardSize;
use crate::icons;
use crate::theme::*;

const MAX_APPS: usize = 8;

pub(crate) fn quick_app_ids(s: &AppState) -> Vec<String> {
    let dock = &s.dock;
    let mut base: Vec<String> = Vec::new();
    let mut push_unique = |id: &str| {
        if base.len() >= MAX_APPS {
            return;
        }
        if base.iter().any(|x| x == id) {
            return;
        }
        if dock.active().any(|a| a.id == id) {
            base.push(id.to_string());
        }
    };
    for id in &s.console.pinned_apps {
        push_unique(id);
    }
    for id in &dock.recent_launches {
        push_unique(id);
    }
    for app in dock.active().filter(|a| dock.is_running(&a.id)) {
        push_unique(&app.id);
    }
    for app in dock.active().filter(|a| a.can_launch()) {
        push_unique(&app.id);
    }
    let ordered = apply_quick_order(&base, &s.console.quick_order);
    ordered
}

/// 底部 Dock 的常驻图标：优先固定软件，其次优先常见高频应用，最后用常用软件补齐（最多 4 个）。
pub(crate) fn dock_app_ids(s: &AppState) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for id in &s.console.pinned_apps {
        if ids.len() < 4 && s.dock.app(id).is_some() && !ids.iter().any(|x| x == id) {
            ids.push(id.clone());
        }
    }
    if ids.len() < 4 {
        for name in [
            "微信",
            "Visual Studio Code",
            "Google Chrome",
            "Steam",
            "QQ音乐",
            "QQ",
            "Blender",
            "Bandizip",
        ] {
            let found = s
                .dock
                .active()
                .find(|a| a.name.eq_ignore_ascii_case(name))
                .or_else(|| s.dock.active().find(|a| a.name.contains(name)))
                .map(|a| a.id.clone());
            if let Some(id) = found
                && ids.len() < 4
                && !ids.iter().any(|x| x == &id)
            {
                ids.push(id);
            }
        }
    }
    for id in quick_app_ids(s) {
        if ids.len() < 4 && !ids.iter().any(|x| x == &id) {
            ids.push(id);
        }
    }
    ids.truncate(4);
    ids
}

fn apply_quick_order(base: &[String], custom: &[String]) -> Vec<String> {
    if custom.is_empty() {
        return base.to_vec();
    }
    let mut ordered: Vec<String> = Vec::new();
    for id in custom {
        if base.iter().any(|b| b == id) && !ordered.contains(id) {
            ordered.push(id.clone());
        }
    }
    for id in base {
        if !ordered.contains(id) {
            ordered.push(id.clone());
        }
    }
    ordered
}

fn status_label(s: &AppState, app: &AppItem) -> (&'static str, Color) {
    let dock = &s.dock;
    if dock.is_app_upgrading(&app.id) {
        ("更新中", warn_soft())
    } else if dock.launching.as_deref() == Some(app.id.as_str()) {
        ("启动中", warn_soft())
    } else if dock.is_running(&app.id) {
        ("运行中", ok_soft())
    } else if dock.update_for_app(&app.id).is_some() {
        ("可更新", warn_soft())
    } else {
        ("已安装", muted())
    }
}

fn app_tile(s: &AppState, app: &AppItem, icon_size: f32) -> El {
    let (label, color) = status_label(s, app);
    let open_id = app.id.clone();
    let drag_id = app.id.clone();
    let dragging = s
        .console
        .drag_app
        .as_ref()
        .is_some_and(|d| d.app_id == app.id);
    let radius = icon_size * 0.28;
    let mut tile = col()
        .key(format!("console-app-{}", app.id))
        .role("button")
        .label(format!("{}，{}，点击查看详情，长按拖动排序", app.name, label))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .items_center()
        .gap(6.0)
        .padding(4.0)
        .radius(14.0)
        .hover_fill(overlay(0.06))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.open_detail_modal(&open_id))
        .long_press_delay(Duration::from_millis(260))
        .on_long_press_drag(move |s: &mut AppState, d, _tx| match d.phase {
            Phase::Down => s.console_drag_start_app(&drag_id),
            Phase::Move => s.console_drag_move_app(d.dx),
            Phase::Up => s.console_drag_end_app(d.cancelled()),
        })
        .child(
            el().size(icon_size, icon_size)
                .opacity(if dragging { 0.72 } else { 1.0 })
                .press_scale(0.94)
                .child(app_icon_tile(
                    s,
                    app,
                    icon_size,
                    radius,
                    icon_size * 0.44,
                )),
        )
        .child(
            row()
                .items_center()
                .gap(4.0)
                .child(dot(color, 5.0))
                .child(
                    text(app.name.clone())
                        .font(T_MICRO)
                        .color(if dragging { foreground() } else { text2() })
                        .truncate()
                        .max_w(icon_size + 16.0),
                ),
        );
    if dragging {
        tile = tile
            .fill(overlay(0.07))
            .border(1.0, overlay(0.16));
    }
    tile
}

pub fn render(s: &AppState) -> El {
    let ids = quick_app_ids(s);
    let dock = &s.dock;

    if ids.is_empty() {
        let (title, desc) = if dock.items.is_empty() && dock.scanning {
            ("正在扫描本机软件…", "扫描完成后，可启动的软件会出现在这里。")
        } else if dock.items.is_empty() {
            ("还没有软件", "先到软件库扫描本机已安装的软件。")
        } else {
            ("没有可启动的软件", "当前筛选隐藏了软件，或没有记录到启动入口。")
        };
        return col()
            .key("quick-apps-empty")
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(icon(&icons::GRID, 24.0).color(muted()))
            .child(text(title).font(T_EMPTY_TITLE).color(foreground()))
            .child(
                text(desc)
                    .font(T_SMALL)
                    .color(muted())
                    .align(rune::Align::Center)
                    .wrap()
                    .max_w(300.0),
            );
    }

    let (icon_size, tile_min, gap) = match s.console.card_size {
        CardSize::Small => (42.0, 70.0, 8.0),
        CardSize::Medium => (52.0, 84.0, 10.0),
        CardSize::Large => (64.0, 100.0, 12.0),
    };
    let mut grid = el()
        .key("console-app-grid")
        .w_full()
        .auto_fill_columns(tile_min)
        .gap(gap)
        .items_start();
    for id in &ids {
        if let Some(app) = dock.app(id) {
            grid = grid.child(app_tile(s, app, icon_size));
        }
    }
    col().key("quick-apps").w_full().h_full().min_h(0.0).child(grid)
}
