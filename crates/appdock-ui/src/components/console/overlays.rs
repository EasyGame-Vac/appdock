//! 控制台浮层：文件夹面板 / 重命名 / 统一操作菜单（App、文件夹、小组件）/
//! 桌面空白右键功能菜单 / 背景面板 / 撤销条。

use rune::tok::TextStyle;
use rune::{
    Align, Color, Cursor, Drag, El, Phase, ScrollSpec, Transition, Tx, col, el, icon, row, text,
};

use crate::AppState;
use crate::components::common::accent_ink;
use crate::console::{DeskItem, DeskItemKind, DeskMenuTarget};
use crate::icons;
use crate::theme::*;

fn accent_color() -> Color {
    crate::theme::accent()
}

fn icon_button(
    key: impl Into<String>,
    ic: &'static rune::Icon,
    label: &'static str,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key.into())
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(32.0, 32.0)
        .radius(9.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.08))
        .press_scale(0.94)
        .center()
        .on_press(action)
        .child(icon(ic, 15.0).color(text2()))
}

/* ---------------- 文件夹面板 ---------------- */

const FOLDER_DRAG_SLOP: f32 = 6.0;
const FOLDER_TOUCH_DRAG_SLOP: f32 = 8.0;

fn folder_drag_exceeded(d: &Drag) -> bool {
    if d.touch() {
        d.dx.hypot(d.dy) > FOLDER_TOUCH_DRAG_SLOP
    } else {
        d.dx.abs() > FOLDER_DRAG_SLOP || d.dy.abs() > FOLDER_DRAG_SLOP
    }
}

pub(super) fn folder_app_drag_handler(
    folder_id: u64,
    app_id: String,
) -> impl Fn(&mut AppState, &mut Drag, &mut Tx) + 'static {
    move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
        Phase::Down => {
            d.set_data_xy(d.window_point());
        }
        Phase::Move => {
            let active = s
                .console
                .folder_drag
                .as_ref()
                .is_some_and(|f| f.folder_id == folder_id && f.app_id == app_id);
            if active {
                s.console_folder_drag_update(d.window_point());
                return;
            }
            if !folder_drag_exceeded(d) {
                return;
            }
            let pointer = d.window_point();
            let stored = d.data_xy();
            let press = if stored[0] == 0.0 && stored[1] == 0.0 {
                [pointer[0] - d.dx, pointer[1] - d.dy]
            } else {
                stored
            };
            s.console_folder_drag_begin(folder_id, app_id.clone(), press);
            s.console_folder_drag_update(pointer);
        }
        Phase::Up => {
            if s.console
                .folder_drag
                .as_ref()
                .is_some_and(|f| f.folder_id == folder_id && f.app_id == app_id)
            {
                s.console_folder_drag_end(d.cancelled());
            }
        }
    }
}

pub fn folder_backdrop(s: &AppState) -> El {
    // 拖出 App 时临时隐藏面板与遮罩，让桌面和落点框露出来；组件仍保持挂载以接收拖拽抬起事件。
    let hidden = s.console.folder_drag.is_some();
    el().key("folder-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(if hidden { 0.0 } else { 10.0 })
        .fill(if hidden {
            Color::TRANSPARENT
        } else {
            scrim(0.56)
        })
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, tx: &mut Tx| s.console_close_folder_panel(tx))
}

pub fn folder_panel(s: &AppState, viewport: Viewport) -> El {
    let card_w = viewport.fit_width(600.0);
    let body_max_h = (viewport.fit_height(660.0) - 180.0).max(120.0);
    let Some(folder_id) = s.console.folder_panel else {
        return el().size(0.0, 0.0);
    };
    let Some(folder) = s
        .console
        .item(folder_id)
        .filter(|i| i.is_folder())
        .cloned()
    else {
        return el().size(0.0, 0.0);
    };
    let DeskItemKind::Folder { name, apps } = &folder.kind else {
        return el().size(0.0, 0.0);
    };
    let folder_name = if name.trim().is_empty() {
        "文件夹".to_string()
    } else {
        name.clone()
    };
    let close = icon_button("folder-close", &icons::CLOSE, "关闭文件夹", |s, tx| {
        s.console_close_folder_panel(tx)
    });
    let rename = icon_button("folder-rename", &icons::NOTE, "重命名文件夹", move |s, _tx| {
        s.console_open_folder_rename(folder_id)
    });
    let header = row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(10.0)
        .child(text(folder_name.clone()).font(T_MODAL_TITLE).color(foreground()))
        .child(row().gap(4.0).items_center().child(rename).child(close));

    let members: Vec<_> = apps.iter().filter_map(|id| s.dock.app(id)).collect();
    let mut grid = col().w_full().gap(10.0);
    for chunk in members.chunks(4) {
        let mut line = row().w_full().gap(8.0).items_start();
        for app in chunk {
            let app_id = app.id.clone();
            let drag_app_id = app.id.clone();
            let icon_el = crate::art::app_icon_tile(s, app, 56.0, 15.0, 17.0);
            let tile = col()
                .role("button")
                .label(format!("启动 {}", app.name))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w_full()
                .items_center()
                .gap(6.0)
                .padding(8.0)
                .radius(10.0)
                .hover_fill(overlay(0.05))
                .press_scale(0.97)
                .click_slop(FOLDER_DRAG_SLOP)
                .on_drag(folder_app_drag_handler(folder_id, drag_app_id))
                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    s.console.folder_panel = None;
                    s.console_launch_app(&app_id);
                })
                .child(icon_el)
                .child(
                    text(app.name.clone())
                        .font(T_MICRO)
                        .color(foreground())
                        .align(Align::Center)
                        .truncate()
                        .w_full(),
                );
            line = line.child(el().grow(1.0).min_w(0.0).child(tile));
        }
        for _ in chunk.len()..4 {
            line = line.child(el().grow(1.0).min_w(0.0));
        }
        grid = grid.child(line);
    }
    let hint_text =
        "点击应用直接启动 · 按住应用拖到桌面网格可移出文件夹 · 桌面右键 App 可查看详情 / 从桌面移除";
    let direct_on = s.console.folder_direct_icons;
    let mut direct_track = el()
        .w(40.0)
        .h(22.0)
        .radius(11.0)
        .padding(2.5)
        .items_center()
        .fill(if direct_on {
            accent_color()
        } else {
            overlay(0.18)
        })
        .border(
            1.0,
            if direct_on {
                accent_color()
            } else {
                overlay(0.10)
            },
        );
    direct_track = if direct_on {
        direct_track.justify_end()
    } else {
        direct_track.justify_start()
    };
    direct_track = direct_track.child(
        el().size(17.0, 17.0)
            .radius(8.5)
            .fill(white(0.98))
            .shadow(2.0, 5.0, black(0.24)),
    );
    let direct_row = row()
        .key("folder-direct-toggle")
        .role("switch")
        .label(format!(
            "直接操作预览图标：{}",
            if direct_on { "已开启" } else { "已关闭" }
        ))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .px(20.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .hover_fill(overlay(0.04))
        .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.06))
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            let next = !s.console.folder_direct_icons;
            s.set_folder_direct_icons(next);
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("直接操作预览图标")
                        .font(TextStyle::new(12.5, 650.0))
                        .color(foreground()),
                )
                .child(
                    text("开启后，桌面文件夹卡片里的图标可直接点击启动、拖出到桌面；关闭后点击文件夹打开本面板")
                        .font(T_MICRO)
                        .color(muted())
                        .wrap()
                        .max_lines(2),
                ),
        )
        .child(direct_track);
    let body = col()
        .w_full()
        .gap(14.0)
        .padding(20.0)
        .child(if members.is_empty() {
            col()
                .w_full()
                .h(130.0)
                .items_center()
                .justify_center()
                .child(text("文件夹为空").font(T_SMALL).color(muted()))
        } else {
            grid
        });
    let body_scroll = col()
        .key("folder-body-scroll")
        .w_full()
        .max_h(body_max_h)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body);
    let card = col()
        .key("folder-panel-card")
        .role("dialog")
        .label(format!("文件夹 {folder_name}"))
        .w(card_w)
        .radius(20.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .child(
            row()
                .w_full()
                .padding(18.0)
                .justify_between()
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.08))
                .child(header),
        )
        .child(direct_row)
        .child(body_scroll)
        .child(
            row()
                .w_full()
                .px(20.0)
                .pb(16.0)
                .child(
                    text(hint_text)
                        .font(T_MICRO)
                        .color(muted())
                        .align(Align::Center)
                        .wrap()
                        .w_full(),
                ),
        );
    el().key("folder-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .opacity(if s.console.folder_drag.is_some() { 0.0 } else { 1.0 })
        .transition(modal_transition())
        .child(card)
}

/// 文件夹拖出 App 时的浮层：蓝色落点框吸附网格，图标 ghost 实时跟手。
pub fn folder_drag_overlay(s: &AppState) -> El {
    let Some(fd) = s.console.folder_drag.as_ref() else {
        return el().size(0.0, 0.0);
    };
    let layout = s.console.layout();
    let m = &layout.metrics;
    let pitch = (m.cell + m.gap).max(1.0);
    let mut layer = el()
        .key("folder-drag-overlay")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .inert();
    if let Some(slot) = fd.snap_slot {
        let x = layout.grid_x + slot.col as f32 * pitch;
        let y = layout.grid_y + slot.row as f32 * pitch;
        layer = layer.child(
            el().key("folder-drag-target")
                .pin(Some(x), Some(y), None, None)
                .size(m.cell, m.cell)
                .radius(16.0)
                .fill(accent_color().alpha(0.06))
                .border(2.0, accent_color().alpha(0.90))
                .inert(),
        );
    }
    let draft = DeskItem {
        id: u64::MAX,
        kind: DeskItemKind::App {
            app_id: fd.app_id.clone(),
        },
        w: 1,
        h: 1,
    };
    let left = fd.pointer[0] - m.cell * 0.5;
    let top = fd.pointer[1] - m.cell * 0.5;
    layer.child(
        el().key("folder-drag-ghost")
            .pin(Some(left), Some(top), None, None)
            .w(m.cell)
            .h(m.cell)
            .inert()
            .opacity(1.0)
            .scale(1.04)
            .frame_motion(rune::Anim::INSTANT)
            .transition(rune::Transition::none())
            .child(super::items::render_ghost(s, &draft, m.cell, m.cell)),
    )
}

/* ---------------- 重命名文件夹 ---------------- */

pub fn rename_backdrop() -> El {
    el().key("folder-rename-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.50))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, tx: &mut Tx| s.console_close_folder_rename(tx))
}

pub fn rename_dialog(s: &AppState, viewport: Viewport) -> El {
    let card_w = viewport.fit_width(380.0);
    let Some(folder_id) = s.console.rename_folder else {
        return el().size(0.0, 0.0);
    };
    let current_title = s
        .console
        .item(folder_id)
        .map(|i| i.title())
        .unwrap_or_default();
    let trimmed = s.console.rename_input.text.trim();
    let char_count = trimmed.chars().count();
    let empty = trimmed.is_empty();
    let too_long = char_count > 24;
    let unchanged = trimmed == current_title;
    let can_save = !empty && !too_long && !unchanged;
    let input = rune::text_input(&s.console.rename_input, TextStyle::new(13.5, 500.0))
        .key("folder-rename-input")
        .label("文件夹名称")
        .placeholder("输入文件夹名称（最多 24 个字符）", muted())
        .color(foreground())
        .h(40.0)
        .w_full()
        .px(12.0)
        .align_y(Align::Center)
        .fill(bg())
        .border(1.0, if empty || too_long { danger_a(0.45) } else { overlay(0.10) })
        .radius(10.0)
        .on_edit(|s: &mut AppState| &mut s.console.rename_input);
    let hint = if empty {
        "名称不能为空".to_string()
    } else if too_long {
        "最多 24 个字符".to_string()
    } else {
        format!("{char_count}/24")
    };
    let save_btn = el().key("folder-rename-save")
        .role("button")
        .label("保存文件夹名称")
        .focusable(can_save)
        .press_on_return()
        .cursor(if can_save { Cursor::Pointer } else { Cursor::Default })
        .h(36.0)
        .px(14.0)
        .radius(9.0)
        .fill(if can_save {
            accent_color()
        } else {
            overlay(0.06)
        })
        .center()
        .child(
            text("保存")
                .font(T_BTN)
                .color(if can_save { Color::WHITE } else { muted() }),
        );
    let save_btn = if can_save {
        save_btn
            .hover_brightness(1.06)
            .press_scale(0.97)
            .on_press(|s: &mut AppState, tx: &mut Tx| s.console_save_folder_rename(tx))
    } else {
        save_btn.opacity(0.60)
    };
    let card = col()
        .key("folder-rename-card")
        .role("dialog")
        .label("重命名文件夹")
        .w(card_w)
        .radius(16.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .child(
            row()
                .w_full()
                .padding(18.0)
                .justify_between()
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.08))
                .child(text("重命名文件夹").font(T_MODAL_TITLE).color(foreground()))
                .child(icon_button(
                    "folder-rename-close",
                    &icons::CLOSE,
                    "关闭重命名",
                    |s, tx| s.console_close_folder_rename(tx),
                )),
        )
        .child(
            col().w_full().padding(20.0).gap(8.0)
                .child(input)
                .child(
                    row().w_full().justify_between().items_center()
                        .child(
                            text(if empty || too_long {
                                hint.clone()
                            } else {
                                String::new()
                            })
                            .font(T_MICRO)
                            .color(danger_soft()),
                        )
                        .child(
                            text(format!("{char_count}/24"))
                                .font(T_MICRO)
                                .color(if too_long { danger_soft() } else { muted() }),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .padding(16.0)
                .pt(0.0)
                .gap(10.0)
                .justify_end()
                .child(
                    el().role("button")
                        .label("取消重命名")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(36.0)
                        .px(14.0)
                        .radius(9.0)
                        .fill(overlay(0.04))
                        .border(1.0, overlay(0.07))
                        .hover_fill(overlay(0.08))
                        .press_scale(0.97)
                        .center()
                        .on_press(|s: &mut AppState, tx: &mut Tx| s.console_close_folder_rename(tx))
                        .child(text("取消").font(T_BTN).color(foreground())),
                )
                .child(save_btn),
        );
    el().key("folder-rename-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(card)
}

/* ---------------- 统一操作菜单（App / 文件夹 / 小组件） ---------------- */

fn menu_row(
    key: String,
    ic: &'static rune::Icon,
    color: Color,
    title: String,
    sub: String,
    enabled: bool,
    danger: bool,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let fg = if !enabled {
        muted()
    } else if danger {
        danger_soft()
    } else {
        foreground()
    };
    let sub_fg = if enabled { muted() } else { muted() };
    let base = row()
        .key(key)
        .role(if enabled { "button" } else { "row" })
        .label(format!("{title}，{sub}"))
        .focusable(enabled)
        .press_on_return()
        .cursor(if enabled { Cursor::Pointer } else { Cursor::Default })
        .w_full()
        .h(46.0)
        .gap(10.0)
        .padding(5.0)
        .radius(10.0)
        .items_center()
        .child(
            el().size(32.0, 32.0)
                .radius(9.0)
                .fill(if danger {
                    danger_a(if enabled { 0.12 } else { 0.05 })
                } else {
                    overlay(if enabled { 0.05 } else { 0.025 })
                })
                .center()
                .child(
                    icon(ic, 15.0).color(if !enabled {
                        muted()
                    } else if danger {
                        crate::theme::danger()
                    } else {
                        accent_ink(color)
                    }),
                ),
        )
        .child(
            col().grow(1.0).min_w(0.0).gap(0.5)
                .child(text(title).font(T_CARD_NAME).color(fg).truncate())
                .child(text(sub).font(T_MICRO).color(sub_fg).truncate()),
        );
    if enabled {
        base.hover_fill(if danger {
            danger_a(0.10)
        } else {
            overlay(0.06)
        })
        .press_scale(0.985)
        .on_press(action)
    } else {
        base.opacity(0.62)
    }
}

fn menu_header(icon_el: El, title: String, sub: String) -> El {
    row()
        .w_full()
        .gap(10.0)
        .px(5.0)
        .pb(8.0)
        .items_center()
        .child(icon_el)
        .child(
            col().grow(1.0).min_w(0.0).gap(1.0)
                .child(
                    text(title)
                        .font(TextStyle::new(14.5, 700.0))
                        .color(foreground())
                        .truncate(),
                )
                .child(text(sub).font(T_MICRO).color(muted()).truncate()),
        )
}

fn menu_divider() -> El {
    el().w_full().h(1.0).fill(overlay(0.08)).mt(4.0).mb(4.0)
}

pub fn app_action_menu(s: &AppState) -> El {
    let Some(menu) = s.console.app_menu.as_ref() else {
        return el().size(0.0, 0.0);
    };
    let menu_w = 300.0f32;
    let root_rect = s.console.root_rect;
    let win_l = root_rect[0];
    let win_t = root_rect[1];
    let win_r = root_rect[0] + root_rect[2];
    let win_b = root_rect[1] + root_rect[3];

    // 根据目标构建头部与行，并先算出菜单高度用于定位。
    let (header, rows): (El, Vec<El>) = match &menu.target {
        DeskMenuTarget::App { app_id } => {
            let Some(app) = s.dock.app(app_id) else {
                return el().size(0.0, 0.0);
            };
            let app_id = app.id.clone();
            let running = s.dock.is_running(&app_id);
            let launching = s.dock.launching.as_deref() == Some(app_id.as_str());
            let updating = s.dock.is_app_upgrading(&app_id) || s.dock.is_app_queued(&app_id);
            let uninstalling = s.dock.is_uninstalling(&app_id);
            let updatable = s.dock.update_for_app(&app_id).is_some();
            let status = if uninstalling {
                "卸载中"
            } else if updating {
                "更新中"
            } else if launching {
                "启动中"
            } else if running {
                "运行中"
            } else if updatable {
                "可更新"
            } else {
                "已安装"
            };
            let header = menu_header(
                el().size(40.0, 40.0).radius(11.0).fill(overlay(0.06)).center().child(
                    crate::art::app_icon_tile(s, app, 30.0, 8.0, 11.0),
                ),
                app.name.clone(),
                status.to_string(),
            );
            let mut rows: Vec<El> = Vec::new();
            let detail_id = app_id.clone();
            rows.push(menu_row(
                "app-menu-detail".into(),
                &icons::INFO,
                hex(0x0ea5e9),
                "查看详情".into(),
                "打开完整软件详情弹窗".into(),
                true,
                false,
                move |s, _tx| {
                    s.console_close_app_menu();
                    s.open_detail_modal(&detail_id);
                },
            ));
            if running {
                let stop_id = app_id.clone();
                rows.push(menu_row(
                    "app-menu-stop".into(),
                    &icons::STOP,
                    hex(0xef4444),
                    "结束运行".into(),
                    "结束当前运行中的软件".into(),
                    true,
                    false,
                    move |s, _tx| {
                        s.console_close_app_menu();
                        s.dock.stop_app(&stop_id);
                    },
                ));
            }
            let has_dir = !app.install_dir.trim().is_empty();
            let dir_id = app_id.clone();
            let dir_sub = if has_dir {
                app.install_dir.clone()
            } else {
                "未记录安装目录".into()
            };
            rows.push(menu_row(
                "app-menu-dir".into(),
                &icons::FOLDER,
                hex(0x10b981),
                "打开安装目录".into(),
                dir_sub,
                has_dir,
                false,
                move |s, _tx| {
                    s.console_close_app_menu();
                    s.dock.open_folder(&dir_id);
                },
            ));
            let pinned = s.console.is_pinned(&app_id);
            let dock_full = !pinned && s.console_dock_pinned_count() >= 4;
            let pin_id = app_id.clone();
            let pin_title = if pinned {
                "从 Dock 取消固定".to_string()
            } else {
                "固定到 Dock".to_string()
            };
            let pin_sub = if dock_full {
                "Dock 已满（最多 4 个）".to_string()
            } else if pinned {
                "从控制台底部 Dock 移除".to_string()
            } else {
                "显示在控制台底部 Dock".to_string()
            };
            rows.push(menu_row(
                "app-menu-pin".into(),
                &icons::PIN,
                accent_color(),
                pin_title,
                pin_sub,
                pinned || !dock_full,
                false,
                move |s, _tx| {
                    s.console_close_app_menu();
                    let _ = s.console_toggle_dock_pin(&pin_id);
                },
            ));
            if s.console.app_on_desktop(&app_id) {
                let remove_id = app_id.clone();
                rows.push(menu_divider());
                rows.push(menu_row(
                    "app-menu-remove".into(),
                    &icons::TRASH,
                    crate::theme::danger(),
                    "从桌面移除".into(),
                    "仅移出桌面，可在添加面板重新添加".into(),
                    true,
                    true,
                    move |s, _tx| {
                        s.console_close_app_menu();
                        s.console_delete_app_from_desktop(&remove_id);
                    },
                ));
            }
            (header, rows)
        }
        DeskMenuTarget::Folder => {
            let Some(item_id) = menu.item_id else {
                return el().size(0.0, 0.0);
            };
            let Some(item) = s.console.item(item_id) else {
                return el().size(0.0, 0.0);
            };
            let DeskItemKind::Folder { name, apps } = &item.kind else {
                return el().size(0.0, 0.0);
            };
            let title = if name.trim().is_empty() {
                "文件夹".to_string()
            } else {
                name.clone()
            };
            let header = menu_header(
                el().size(40.0, 40.0).radius(11.0).fill(overlay(0.06)).center()
                    .child(icon(&icons::FOLDER, 20.0).color(text2())),
                title,
                format!("{} 个应用", apps.len()),
            );
            let open_id = item_id;
            let rename_id = item_id;
            let dissolve_id = item_id;
            let rows: Vec<El> = vec![
                menu_row(
                    "folder-menu-open".into(),
                    &icons::FOLDER,
                    hex(0x10b981),
                    "打开文件夹".into(),
                    "查看并启动文件夹内的应用".into(),
                    true,
                    false,
                    move |s, _tx| {
                        s.console_close_app_menu();
                        s.console_open_folder_panel(open_id);
                    },
                ),
                menu_row(
                    "folder-menu-rename".into(),
                    &icons::NOTE,
                    hex(0xf59e0b),
                    "重命名".into(),
                    "修改文件夹名称".into(),
                    true,
                    false,
                    move |s, _tx| {
                        s.console_close_app_menu();
                        s.console_open_folder_rename(rename_id);
                    },
                ),
                menu_divider(),
                menu_row(
                    "folder-menu-dissolve".into(),
                    &icons::TRASH,
                    crate::theme::danger(),
                    "解散文件夹".into(),
                    "把成员还原为桌面 App（可撤销）".into(),
                    true,
                    true,
                    move |s, _tx| {
                        s.console_close_app_menu();
                        s.console_dissolve_folder(dissolve_id);
                    },
                ),
            ];
            (header, rows)
        }
        DeskMenuTarget::Widget => {
            let Some(item_id) = menu.item_id else {
                return el().size(0.0, 0.0);
            };
            let Some(item) = s.console.item(item_id) else {
                return el().size(0.0, 0.0);
            };
            let (title, ic) = match &item.kind {
                DeskItemKind::System => ("系统功能".to_string(), &icons::GRID),
                DeskItemKind::Plugin {
                    plugin_id,
                    widget_id,
                } => (
                    s.widget_title(plugin_id, widget_id),
                    s.widget_icon(plugin_id, widget_id),
                ),
                _ => return el().size(0.0, 0.0),
            };
            let header = menu_header(
                el().size(40.0, 40.0).radius(11.0).fill(overlay(0.06)).center()
                    .child(icon(ic, 19.0).color(text2())),
                title,
                "小组件".into(),
            );
            let id_edit = item_id;
            let id_remove = item_id;
            let rows: Vec<El> = vec![
                menu_row(
                    "widget-menu-edit".into(),
                    &icons::DESIGN,
                    hex(0x0ea5e9),
                    "编辑布局".into(),
                    "进入编辑态调整位置与大小".into(),
                    true,
                    false,
                    move |s, _tx| {
                        s.console_close_app_menu();
                        s.console_edit_enter();
                        let _ = id_edit;
                    },
                ),
                menu_divider(),
                menu_row(
                    "widget-menu-remove".into(),
                    &icons::TRASH,
                    crate::theme::danger(),
                    "移除小组件".into(),
                    "从桌面上移除（可撤销）".into(),
                    true,
                    true,
                    move |s, _tx| {
                        s.console_close_app_menu();
                        s.console_remove_widget(id_remove);
                    },
                ),
            ];
            (header, rows)
        }
    };

    let row_count = rows.iter().filter(|_| true).count() as f32;
    // rows 中分隔线高度约为 9 + 上下各 2，其余行 46 + gap；统一用固定间距排版。
    let has_divider = row_count > 2.0;
    let menu_h = 10.0 + 10.0 + 54.0 + row_count * 48.0 + if has_divider { 8.0 } else { 0.0 };
    let anchor = menu.anchor;
    let is_point = anchor[2] <= 1.0 && anchor[3] <= 1.0;
    let left = if is_point {
        anchor[0]
    } else {
        anchor[0] + anchor[2] / 2.0 - menu_w / 2.0
    }
    .clamp(win_l + 12.0, (win_r - menu_w - 12.0).max(win_l + 12.0));
    let mut top = if is_point {
        anchor[1] + 8.0
    } else {
        anchor[1] - menu_h - 12.0
    };
    if top + menu_h > win_b - 12.0 {
        top = if is_point {
            anchor[1] - menu_h - 8.0
        } else {
            anchor[1] + anchor[3] + 12.0
        };
    }
    let top = top.clamp(win_t + 12.0, (win_b - menu_h - 12.0).max(win_t + 12.0));

    let mut list = col().key("app-menu-list").w_full().gap(2.0).child(header);
    for row_el in rows {
        list = list.child(row_el);
    }
    let card = list
        .key("app-action-menu")
        .role("dialog")
        .label("桌面项操作")
        .on_any_press(move |s: &mut AppState, _btn: rune::PointerButton, p: rune::PointerEvent, _tx: &mut Tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                s.console_menu_outside_press(p.window_x, p.window_y);
            }
        })
        .pin(Some(left), Some(top), None, None)
        .w(menu_w)
        .padding(10.0)
        .radius(16.0)
        .backdrop_blur(14.0)
        .fill(floating_bg())
        .border(1.0, overlay(0.14))
        .shadow(22.0, 56.0, black(if is_dark() { 0.50 } else { 0.22 }))
        .transition(menu_transition());
    card
}

/* ---------------- 桌面空白处右键功能菜单 ---------------- */

fn function_menu_row(
    key: &'static str,
    ic: &'static rune::Icon,
    color: Color,
    title: &'static str,
    sub: &'static str,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    row().key(key)
        .role("button")
        .label(format!("{title}，{sub}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(52.0)
        .gap(11.0)
        .padding(6.0)
        .radius(11.0)
        .items_center()
        .hover_fill(overlay(0.06))
        .press_scale(0.985)
        .on_press(action)
        .child(
            el().size(36.0, 36.0)
                .radius(10.0)
                .fill(color.alpha(0.12))
                .border(1.0, color.alpha(0.16))
                .center()
                .child(icon(ic, 17.0).color(accent_ink(color))),
        )
        .child(
            col().grow(1.0).min_w(0.0).gap(1.0)
                .child(text(title).font(TextStyle::new(13.5, 650.0)).color(foreground()).truncate())
                .child(text(sub).font(T_MICRO).color(muted()).truncate()),
        )
}

pub fn desktop_context_menu(s: &AppState) -> El {
    let Some([px, py]) = s.console.desktop_menu else {
        return el().size(0.0, 0.0);
    };
    let menu_w = 268.0f32;
    let row_count = 4.0f32;
    let menu_h = 20.0 + row_count * 54.0 + 6.0;
    let root_rect = s.console.root_rect;
    let win_l = root_rect[0];
    let win_t = root_rect[1];
    let win_r = root_rect[0] + root_rect[2];
    let win_b = root_rect[1] + root_rect[3];
    let left = px.clamp(win_l + 12.0, (win_r - menu_w - 12.0).max(win_l + 12.0));
    let mut top = py + 6.0;
    if top + menu_h > win_b - 12.0 {
        top = (py - menu_h - 6.0).max(win_t + 12.0);
    }
    let top = top.clamp(win_t + 12.0, (win_b - menu_h - 12.0).max(win_t + 12.0));

    col().key("desktop-context-menu")
        .role("dialog")
        .label("桌面功能菜单")
        .pin(Some(left), Some(top), None, None)
        .w(menu_w)
        .padding(10.0)
        .gap(2.0)
        .radius(16.0)
        .backdrop_blur(14.0)
        .fill(floating_bg())
        .border(1.0, overlay(0.14))
        .shadow(22.0, 56.0, black(if is_dark() { 0.50 } else { 0.22 }))
        .transition(menu_transition())
        .on_any_press(move |s: &mut AppState, _btn: rune::PointerButton, p: rune::PointerEvent, _tx: &mut Tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                s.console_close_desktop_menu();
            }
        })
        .child(function_menu_row(
            "desktop-fn-tidy",
            &icons::GRID,
            hex(0x0ea5e9),
            "整理桌面",
            "进入编辑态调整布局",
            |s, _tx| {
                s.console_close_desktop_menu();
                s.console_edit_enter();
            },
        ))
        .child(function_menu_row(
            "desktop-fn-add-apps",
            &icons::PLUS,
            hex(0xfb7185),
            "添加软件…",
            "打开添加面板的应用页",
            |s, tx| {
                s.console_close_desktop_menu();
                s.console_open_picker_apps(tx);
            },
        ))
        .child(function_menu_row(
            "desktop-fn-add-widgets",
            &icons::SPARKLE,
            hex(0xf59e0b),
            "添加小组件…",
            "打开添加面板的小组件页",
            |s, _tx| {
                s.console_close_desktop_menu();
                s.console_open_picker();
            },
        ))
        .child(function_menu_row(
            "desktop-fn-background",
            &icons::DESIGN,
            hex(0xa855f7),
            "更换背景…",
            "壁纸与遮罩设置",
            |s, _tx| {
                s.console_close_desktop_menu();
                s.console_open_background();
            },
        ))
}

/* ---------------- 背景面板 ---------------- */

pub fn background_backdrop() -> El {
    el().key("console-background-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.50))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.console_close_background())
}

fn option_row(
    key: String,
    title: &'static str,
    active: bool,
    enabled: bool,
    note: &'static str,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let accent = accent_color();
    let base = row().key(key)
        .role(if enabled { "button" } else { "row" })
        .label(format!("{title}{}", if active { "，当前选中" } else { "" }))
        .focusable(enabled)
        .press_on_return()
        .cursor(if enabled { Cursor::Pointer } else { Cursor::Default })
        .w_full()
        .h(46.0)
        .px(12.0)
        .gap(10.0)
        .items_center()
        .radius(11.0)
        .fill(if active { accent.alpha(0.14) } else { overlay(0.035) })
        .border(1.0, if active { accent.alpha(0.55) } else { overlay(0.08) })
        .child(
            el().size(18.0, 18.0)
                .radius(9.0)
                .fill(if active && enabled { accent } else { Color::TRANSPARENT })
                .border(1.5, if active { accent } else { overlay(0.28) })
                .center()
                .child(if active && enabled {
                    icon(&icons::CHECK, 11.0).color(Color::WHITE)
                } else {
                    el()
                }),
        )
        .child(
            col().grow(1.0).min_w(0.0).gap(1.0)
                .child(
                    text(title)
                        .font(TextStyle::new(13.0, 600.0))
                        .color(if enabled { foreground() } else { muted() }),
                )
                .child(text(note).font(T_MICRO).color(muted()).truncate()),
        );
    if enabled {
        base.hover_fill(overlay(0.06))
            .press_scale(0.985)
            .on_press(action)
    } else {
        base.opacity(0.55)
    }
}

pub fn background_panel(s: &AppState, viewport: Viewport) -> El {
    let card_w = viewport.fit_width(430.0);
    let variant = s.console.wallpaper_variant;
    let soft = s.console.wallpaper_soft;
    let mask_enabled = variant != 2;
    let card = col()
        .key("console-background-card")
        .role("dialog")
        .label("背景设置")
        .w(card_w)
        .radius(20.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .child(
            row()
                .w_full()
                .padding(18.0)
                .justify_between()
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.08))
                .child(text("背景").font(T_MODAL_TITLE).color(foreground()))
                .child(icon_button(
                    "console-background-close",
                    &icons::CLOSE,
                    "关闭背景设置",
                    |s, _tx| s.console_close_background(),
                )),
        )
        .child(
            col().w_full().padding(18.0).gap(8.0)
                .child(
                    text("壁纸")
                        .font(TextStyle::new(12.0, 700.0))
                        .color(text2())
                        .pb(2.0),
                )
                .child(option_row(
                    "bg-variant-0".into(),
                    "系统壁纸 · 标准",
                    variant == 0,
                    true,
                    "使用当前 Windows 桌面壁纸",
                    |s, _tx| s.console_set_wallpaper_variant(0),
                ))
                .child(option_row(
                    "bg-variant-1".into(),
                    "系统壁纸 · 通透",
                    variant == 1,
                    true,
                    "保留更多壁纸细节",
                    |s, _tx| s.console_set_wallpaper_variant(1),
                ))
                .child(option_row(
                    "bg-variant-2".into(),
                    "纯色背景",
                    variant == 2,
                    true,
                    "使用主题背景色，不使用壁纸",
                    |s, _tx| s.console_set_wallpaper_variant(2),
                ))
                .child(
                    text("背景遮罩")
                        .font(TextStyle::new(12.0, 700.0))
                        .color(text2())
                        .pt(10.0)
                        .pb(2.0),
                )
                .child(option_row(
                    "bg-mask-soft".into(),
                    "柔和",
                    soft,
                    mask_enabled,
                    if mask_enabled {
                        "提高背景遮罩不透明度"
                    } else {
                        "纯色背景不需要遮罩"
                    },
                    |s, _tx| s.console_set_wallpaper_soft(true),
                ))
                .child(option_row(
                    "bg-mask-clear".into(),
                    "清透",
                    !soft,
                    mask_enabled,
                    if mask_enabled {
                        "降低背景遮罩，更透出壁纸"
                    } else {
                        "纯色背景不需要遮罩"
                    },
                    |s, _tx| s.console_set_wallpaper_soft(false),
                )),
        );
    el().key("console-background-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(card)
}

/* ---------------- 撤销条（替代移除 / 解散 / 移除小组件完成 Toast） ---------------- */

pub fn console_undo_bar(s: &AppState) -> El {
    let Some(undo) = s.console.undo.as_ref() else {
        return el().size(0.0, 0.0);
    };
    col().key("console-undo-layer")
        .pin(Some(0.0), None, Some(0.0), Some(100.0))
        .w_full()
        .items_center()
        .justify_center()
        .child(
            row().key("console-undo-bar")
                .role("status")
                .label(undo.label.clone())
                .h(46.0)
                .px(16.0)
                .gap(12.0)
                .radius(14.0)
                .items_center()
                .fill(panel_bg())
                .border(1.0, card_border())
                .shadow(12.0, 32.0, black(if is_dark() { 0.45 } else { 0.16 }))
                .transition(Transition::offset(0.0, 10.0).combined(Transition::opacity()))
                .child(
                    text(undo.label.clone())
                        .font(TextStyle::new(13.0, 550.0))
                        .color(foreground()),
                )
                .child(
                    el().key("console-undo-action")
                        .role("button")
                        .label("撤销上一步操作")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(30.0)
                        .px(12.0)
                        .radius(8.0)
                        .fill(accent_color().alpha(0.16))
                        .border(1.0, accent_color().alpha(0.32))
                        .hover_fill(accent_color().alpha(0.24))
                        .press_scale(0.96)
                        .center()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| {
                            s.console_undo();
                        })
                        .child(
                            text("撤销")
                                .font(TextStyle::new(12.5, 650.0))
                                .color(accent_ink(accent_color())),
                        ),
                )
                .child(
                    el().key("console-undo-dismiss")
                        .role("button")
                        .label("关闭撤销提示")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .size(24.0, 24.0)
                        .radius(7.0)
                        .center()
                        .hover_fill(overlay(0.10))
                        .press_scale(0.94)
                        .on_press(|s: &mut AppState, _tx: &mut Tx| {
                            s.console_dismiss_undo();
                        })
                        .child(icon(&icons::CLOSE, 11.0).color(muted())),
                ),
        )
}
