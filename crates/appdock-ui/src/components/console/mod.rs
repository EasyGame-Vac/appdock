//! 控制台界面：手机桌面式统一网格（系统功能 / 小组件 / AppIcon / 文件夹）+ 底部 Dock。
//!
//! - 桌面元素按网格自动排布、横向分页；网格尺寸/间距在 [`crate::console::ConsoleState::layout`] 计算。
//! - 普通态点击 App 直接启动，长按弹出操作小窗口；文件夹单击打开面板。
//! - 编辑态通过右上角「完成」、点击空白或 Esc 退出；可拖动排序、合并文件夹、调整大小。

mod items;
mod overlays;
mod picker;
pub mod widgets;

use rune::tok::TextStyle;
use rune::{
    Color, Cursor, El, ScrollSnapAlign, ScrollSnapStop, ScrollSnapType, Tx, col, el, icon, row,
    text,
};

use crate::AppState;
use crate::icons;
use crate::theme::*;

pub use overlays::{app_action_menu, folder_backdrop, folder_panel, rename_backdrop, rename_dialog};
pub use picker::{widget_picker, widget_picker_backdrop};

const ACCENT: u32 = 0x3b82f6;

fn dock_ids(s: &AppState) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let push = |id: &str, ids: &mut Vec<String>| {
        if ids.len() < 4 && s.dock.app(id).is_some() && !ids.iter().any(|x| x == id) {
            ids.push(id.to_string());
        }
    };
    for id in &s.console.pinned_apps {
        push(id, &mut ids);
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
                .items
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(name))
                .or_else(|| s.dock.items.iter().find(|a| a.name.contains(name)))
                .map(|a| a.id.clone());
            if let Some(id) = found {
                push(&id, &mut ids);
            }
        }
    }
    if ids.len() < 4 {
        for a in &s.dock.items {
            if ids.len() >= 4 {
                break;
            }
            if s.dock.is_running(&a.id) {
                push(&a.id, &mut ids);
            }
        }
    }
    if ids.len() < 4 {
        for a in &s.dock.items {
            if ids.len() >= 4 {
                break;
            }
            push(&a.id, &mut ids);
        }
    }
    ids
}

fn header_button(
    key: &'static str,
    label: &'static str,
    primary: bool,
    content: El,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let base = el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(38.0)
        .px(16.0)
        .radius(19.0)
        .gap(7.0)
        .center_y()
        .press_scale(0.97)
        .on_press(action)
        .child(content);
    if primary {
        base.fill(hex(ACCENT))
            .border(1.0, hex(ACCENT))
            .shadow(8.0, 20.0, hex(ACCENT).alpha(0.28))
            .hover_brightness(1.06)
    } else {
        base.fill(overlay(0.06))
            .border(1.0, overlay(0.09))
            .hover_fill(overlay(0.11))
    }
}

fn header(s: &AppState, page: usize, pages: usize) -> El {
    let editing = s.console.edit_mode;
    let sub = if editing {
        format!(
            "编辑桌面 · 拖动排序/调大小，把 App 叠到另一个上合并文件夹 · 第 {}/{} 页",
            page + 1,
            pages
        )
    } else {
        format!(
            "桌面 · 第 {}/{} 页 · 点击 App 直接启动 · 长按弹出操作",
            page + 1,
            pages
        )
    };
    let edit_btn = header_button(
        "console-edit-enter",
        "编辑桌面",
        false,
        row()
            .gap(7.0)
            .items_center()
            .child(icon(&icons::NOTE, 14.0).color(foreground()))
            .child(text("编辑桌面").font(T_BTN).color(foreground())),
        |s: &mut AppState, _tx: &mut Tx| s.console_edit_enter(),
    );
    let add_btn = header_button(
        "console-add-widget",
        "添加小部件",
        true,
        row()
            .gap(7.0)
            .items_center()
            .child(icon(&icons::PLUS, 14.0).color(Color::WHITE))
            .child(text("添加小部件").font(T_BTN).color(Color::WHITE)),
        |s: &mut AppState, _tx: &mut Tx| s.console_open_picker(),
    );
    let header = row()
        .key("console-header")
        .w_full()
        .h(62.0)
        .px(28.0)
        .pt(8.0)
        .items_center()
        .justify_between()
        .gap(16.0)
        .child(
            col().gap(2.0)
                .child(text("控制台").font(T_SECTION).color(foreground()))
                .child(text(sub).font(T_SECTION_SUB).color(muted())),
        )
        .child(row().gap(10.0).items_center().child(edit_btn).child(add_btn));
    if editing {
        header.opacity(0.0).inert()
    } else {
        header
    }
}

fn dock_bar(s: &AppState) -> El {
    let ids = dock_ids(s);
    if ids.is_empty() {
        return row().w_full().h(88.0).items_center().justify_center();
    }
    let mut items_row = row().items_center().gap(14.0);
    for id in ids {
        let Some(app) = s.dock.app(&id) else {
            continue;
        };
        let launch_id = app.id.clone();
        let mut btn = el().key(format!("console-dock-{}", app.id))
            .role("button")
            .label(format!("{}，点击启动", app.name))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .size(54.0, 54.0)
            .radius(16.0)
            .center()
            .hover_fill(overlay(0.10))
            .press_scale(0.94)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                s.console_launch_app(&launch_id)
            })
            .child(crate::art::app_icon_tile(s, app, 54.0, 15.0, 18.0));
        if s.dock.is_running(&app.id) {
            btn = btn.child(
                el().pin(Some(24.0), None, None, Some(-2.0))
                    .size(6.0, 6.0)
                    .radius(3.0)
                    .fill(hex(0x34d399)),
            );
        }
        if s.dock.update_for_app(&app.id).is_some() {
            btn = btn.child(
                el().pin(None, Some(-3.0), Some(-3.0), None)
                    .h(17.0)
                    .min_w(17.0)
                    .px(4.0)
                    .radius(8.5)
                    .fill(hex(0xff453a))
                    .border(2.0, bg())
                    .center()
                    .child(text("!").font(T_BADGE).color(Color::WHITE)),
            );
        }
        items_row = items_row.child(btn);
    }
    row().w_full().h(88.0).items_center().justify_center().child(
        items_row
            .key("console-dock")
            .h(66.0)
            .px(18.0)
            .radius(26.0)
            .fill(overlay(0.055))
            .border(1.0, overlay(0.10))
            .shadow(10.0, 26.0, black(0.35)),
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
        .gap(6.0)
        .padding(4.0)
        .radius(16.0)
        .hover_fill(overlay(0.05))
        .press_scale(0.95)
        .on_press(action)
        .child(
            el().size(54.0, 54.0)
                .radius(27.0)
                .fill(overlay(0.09))
                .border(1.0, overlay(0.14))
                .center()
                .child(icon(ic, 23.0).color(foreground())),
        )
        .child(
            text(label)
                .font(TextStyle::new(12.0, 500.0))
                .color(foreground()),
        )
}

fn edit_bar(_s: &AppState) -> El {
    row().w_full().h(88.0).items_center().justify_center().child(
        row()
            .key("console-edit-bar")
            .gap(30.0)
            .items_center()
            .child(edit_tool(
                "console-edit-wallpaper",
                &icons::DESIGN,
                "壁纸",
                |s: &mut AppState, _tx: &mut Tx| s.console_cycle_wallpaper(),
            ))
            .child(edit_tool(
                "console-edit-effect",
                &icons::SPARKLE,
                "壁纸效果",
                |s: &mut AppState, _tx: &mut Tx| s.console_toggle_wallpaper_effect(),
            ))
            .child(edit_tool(
                "console-edit-widgets",
                &icons::GRID,
                "小部件",
                |s: &mut AppState, _tx: &mut Tx| s.console_open_picker(),
            ))
            .child(edit_tool(
                "console-edit-settings",
                &icons::GEAR,
                "桌面设置",
                |s: &mut AppState, _tx: &mut Tx| {
                    s.console.picker_open = false;
                    s.settings_open = true;
                },
            )),
    )
}

pub fn console_view(s: &AppState) -> El {
    let layout = s.console.layout();
    let pages = layout.page_count();
    let active_page = s.console.page.min(pages.saturating_sub(1));
    let editing = s.console.edit_mode;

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
            let item_el = items::render_item(s, item, rect[2], rect[3])
                .pin(Some(local_x), Some(local_y), None, None)
                .size(rect[2], rect[3]);
            grid = grid.child(item_el);
        }
        let mut page = col()
            .key(format!("console-page-{pi}"))
            .w(layout.page_w)
            .h_full()
            .min_h(0.0)
            .items_center()
            .justify_center()
            .scroll_snap_align(ScrollSnapAlign::Start)
            .scroll_snap_stop(ScrollSnapStop::Always)
            .child(grid);
        if editing {
            page = page.child(
                el().key(format!("console-page-hint-{pi}"))
                    .pin(Some(28.0), None, None, Some(0.0))
                    .child(text("").font(T_MICRO).color(muted())),
            );
        }
        pager = pager.child(page);
    }

    /* ---------- 分页圆点 ---------- */
    let mut dots = row()
        .key("console-pager-dots")
        .w_full()
        .h(24.0)
        .justify_center()
        .items_center()
        .gap(6.0);
    for i in 0..pages {
        let active = i == active_page;
        dots = dots.child(
            el().key(format!("console-dot-{i}"))
                .role("button")
                .label(format!("第 {} 页", i + 1))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .size(if active { 18.0 } else { 6.0 }, 6.0)
                .radius(3.0)
                .fill(if active { hex(ACCENT) } else { overlay(0.22) })
                .hover_fill(if active { hex(ACCENT) } else { overlay(0.40) })
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    let pages = s.console.page_count();
                    let p = i.min(pages.saturating_sub(1));
                    s.console.page = p;
                    let width = s.console.root_rect[2].max(360.0);
                    tx.scroll_to_x("console-pager", p as f32 * width);
                }),
        );
    }

    /* ---------- 根布局 ---------- */
    let (glow_a, glow_b, strength) = match s.console.wallpaper_variant {
        0 => (0x3b82f6, 0x10b981, if s.console.wallpaper_soft { 0.05 } else { 0.11 }),
        1 => (0x38bdf8, 0x8b5cf6, if s.console.wallpaper_soft { 0.06 } else { 0.14 }),
        _ => (0xfb923c, 0xec4899, if s.console.wallpaper_soft { 0.06 } else { 0.13 }),
    };
    let mut root = col()
        .key("console-root")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(bg())
        .linear_gradient(
            1.3,
            [
                (0.0, hex(glow_a).alpha(strength)),
                (0.52, Color::TRANSPARENT),
                (1.0, hex(glow_b).alpha(strength * 0.6)),
            ],
        )
        .on_layout(|s: &mut AppState, rect: [f32; 4]| {
            let _ = s.console.set_window_rect(rect);
        });
    if editing {
        root = root.child(
            el().key("console-edit-scrim")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(black(0.24)),
        );
    }
    root = root
        .child(header(s, active_page, pages))
        .child(pager)
        .child(dots)
        .child(if editing { edit_bar(s) } else { dock_bar(s) });
        if editing {
            root = root.child(
                el().key("console-edit-done")
                    .role("button")
                    .label("完成桌面编辑")
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .pin(None, Some(10.0), Some(28.0), None)
                    .h(38.0)
                    .min_w(82.0)
                    .px(22.0)
                    .radius(19.0)
                    .fill(hex(ACCENT))
                    .shadow(8.0, 22.0, hex(ACCENT).alpha(0.36))
                    .hover_brightness(1.07)
                    .press_scale(0.97)
                    .center()
                    .on_press(|s: &mut AppState, tx: &mut Tx| s.console_edit_exit(tx))
                    .child(
                        text("完成")
                            .font(TextStyle::new(14.0, 600.0))
                            .color(Color::WHITE),
                    ),
            );
            root = root.child(
                el().key("console-edit-hint")
                    .pin(Some(28.0), Some(13.0), None, None)
                    .h(34.0)
                    .px(14.0)
                    .radius(17.0)
                    .fill(overlay(0.04))
                    .border(1.0, overlay(0.08))
                    .center()
                    .child(
                        text("直接拖动单元调整位置/排序 · 拖右下角蓝色手柄调整大小 · 松手自动排列整齐")
                            .font(TextStyle::new(12.0, 500.0))
                            .color(text2()),
                    ),
            );
        }
    root
}

