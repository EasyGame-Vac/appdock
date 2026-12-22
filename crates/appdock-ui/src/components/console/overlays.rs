//! 控制台浮层：文件夹面板、文件夹重命名、App 长按操作小窗口。

use appdock_core::{ToastIcon, ToastKind};
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, ScrollSpec, Tx, col, el, icon, row, text, text_input};

use crate::AppState;
use crate::components::common::accent_ink;
use crate::console::DeskItemKind;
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

pub fn folder_backdrop() -> El {
    el().key("folder-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(scrim(0.56))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, tx: &mut Tx| s.console_close_folder_panel(tx))
}

pub fn folder_panel(s: &AppState) -> El {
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
    let editing = s.console.edit_mode;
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
            let app_id_clone = app.id.clone();
            let mut wrapper = el()
                .grow(1.0)
                .min_w(0.0)
                .child(tile);
            if editing {
                wrapper = wrapper.child(
                    el().key(format!("folder-remove-{folder_id}-{}", app.id))
                        .role("button")
                        .label(format!("把 {} 移出文件夹", app.name))
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .pin(None, Some(0.0), Some(0.0), None)
                        .size(22.0, 22.0)
                        .radius(7.0)
                        .fill(accent_color())
                        .border(2.0, modal_bg())
                        .center()
                        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                            s.console_remove_app_from_folder(folder_id, &app_id_clone)
                        })
                        .child(icon(&icons::NEXT, 10.0).color(Color::WHITE)),
                );
            }
            line = line.child(wrapper);
        }
        for _ in chunk.len()..4 {
            line = line.child(el().grow(1.0).min_w(0.0));
        }
        grid = grid.child(line);
    }
    let hint_text = if editing {
        "编辑模式：点击图标右上角「↗」可把 App 移出到桌面；也可在桌面把其他 App 拖进文件夹"
    } else {
        "点击应用直接启动 · 在桌面长按 App 可查看详情 / 删除 / 卸载"
    };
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
        })
        .child(
            text(hint_text)
                .font(T_MICRO)
                .color(if editing { accent_ink(accent_color()) } else { muted() })
                .align(Align::Center)
                .wrap()
                .w_full(),
        );
    let card = col()
        .key("folder-panel-card")
        .role("dialog")
        .label(format!("文件夹 {folder_name}"))
        .w(600.0)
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
        .child(body);
    el().key("folder-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(card)
}

/* ---------------- 重命名文件夹 ---------------- */

pub fn rename_backdrop() -> El {
    el().key("folder-rename-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(scrim(0.50))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, tx: &mut Tx| s.console_close_folder_rename(tx))
}

pub fn rename_dialog(s: &AppState) -> El {
    if s.console.rename_folder.is_none() {
        return el().size(0.0, 0.0);
    }
    let input = rune::text_input(&s.console.rename_input, TextStyle::new(13.5, 500.0))
        .key("folder-rename-input")
        .label("文件夹名称")
        .placeholder("输入文件夹名称", muted())
        .color(foreground())
        .h(40.0)
        .w_full()
        .px(12.0)
        .fill(bg())
        .border(1.0, overlay(0.10))
        .radius(10.0)
        .on_edit(|s: &mut AppState| &mut s.console.rename_input);
    let card = col()
        .key("folder-rename-card")
        .role("dialog")
        .label("重命名文件夹")
        .w(380.0)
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
        .child(col().w_full().padding(20.0).child(input))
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
                        .center()
                        .on_press(|s: &mut AppState, tx: &mut Tx| s.console_close_folder_rename(tx))
                        .child(text("取消").font(T_BTN).color(foreground())),
                )
                .child(
                    el().role("button")
                        .label("保存文件夹名称")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(36.0)
                        .px(14.0)
                        .radius(9.0)
                        .fill(accent_color())
                        .hover_brightness(1.06)
                        .center()
                        .on_press(|s: &mut AppState, tx: &mut Tx| s.console_save_folder_rename(tx))
                        .child(text("保存").font(T_BTN).color(Color::WHITE)),
                ),
        );
    el().key("folder-rename-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(card)
}

/* ---------------- App 长按操作小窗口 ---------------- */

fn menu_tool(
    key: &'static str,
    ic: &'static rune::Icon,
    label: &'static str,
    danger: bool,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let fg = if danger { danger_soft() } else { text2() };
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .items_center()
        .gap(5.0)
        .padding(6.0)
        .radius(14.0)
        .hover_fill(if danger { danger_a(0.10) } else { overlay(0.06) })
        .press_scale(0.96)
        .on_press(action)
        .child(
            el().size(36.0, 36.0)
                .radius(9.0)
                .fill(if danger { danger_a(0.12) } else { overlay(0.05) })
                .center()
                .child(icon(ic, 17.0).color(if danger { crate::theme::danger() } else { fg })),
        )
        .child(text(label).font(T_MICRO).color(fg))
}

fn menu_row(
    key: String,
    ic: &'static rune::Icon,
    color: Color,
    title: String,
    sub: String,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    row().key(key)
        .role("button")
        .label(format!("{title}，{sub}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .gap(11.0)
        .padding(8.0)
        .radius(10.0)
        .items_center()
        .hover_fill(overlay(0.05))
        .press_scale(0.985)
        .on_press(action)
        .child(
            el().size(36.0, 36.0)
                .radius(9.0)
                .fill(color.alpha(0.12))
                .border(1.0, color.alpha(0.18))
                .center()
                .child(icon(ic, 16.0).color(accent_ink(color))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title).font(T_CARD_NAME).color(foreground()).truncate())
                .child(text(sub).font(T_MICRO).color(muted()).truncate()),
        )
}

pub fn app_action_menu(s: &AppState) -> El {
    let Some(menu) = s.console.app_menu.as_ref() else {
        return el().size(0.0, 0.0);
    };
    let Some(app) = s.dock.app(&menu.app_id) else {
        return el().size(0.0, 0.0);
    };
    let app_id = app.id.clone();
    let app_id_cb = app_id.clone();
    let app_id_del = app_id.clone();
    let app_id_un = app_id.clone();
    let app_id_run = app_id.clone();
    let app_id_dir = app_id.clone();
    let app_id_check = app_id.clone();
    let app_name_check = app.name.clone();
    let running = s.dock.is_running(&app_id);

    let tools = row()
        .key("app-menu-tools")
        .w_full()
        .gap(6.0)
        .padding(0.0)
        .pb(8.0)
        .child(menu_tool(
            "app-menu-detail",
            &icons::INFO,
            "查看详情",
            false,
            move |s, _tx| {
                s.console_close_app_menu();
                s.open_detail_modal(&app_id_cb);
            },
        ))
        .child(menu_tool(
            "app-menu-delete",
            &icons::TRASH,
            "删除",
            false,
            move |s, _tx| {
                s.console_close_app_menu();
                s.console_delete_app_from_desktop(&app_id_del);
            },
        ))
        .child(menu_tool(
            "app-menu-uninstall",
            &icons::DOWNLOAD,
            "卸载",
            true,
            move |s, _tx| {
                s.console_close_app_menu();
                let name = s
                    .dock
                    .app(&app_id_un)
                    .map(|a| a.name.clone())
                    .unwrap_or_default();
                if s.dock.app(&app_id_un).is_some_and(|a| a.has_uninstall()) {
                    s.dock.open_modal(&app_id_un);
                } else {
                    s.dock.push_toast(
                        ToastKind::Warn,
                        ToastIcon::Info,
                        format!("{name} 没有可用的卸载命令"),
                    );
                }
            },
        ));

    let run_title = if running {
        "结束运行".to_string()
    } else {
        "启动应用".to_string()
    };
    let run_sub = if running {
        "当前正在运行".to_string()
    } else if app.can_launch() {
        "立即启动该软件".to_string()
    } else {
        "无可用启动入口".to_string()
    };
    let run_row = menu_row(
        "app-menu-run".into(),
        if running {
            &icons::STOP
        } else {
            &icons::PLAY
        },
        if running {
            hex(0xef4444)
        } else {
            accent_color()
        },
        run_title,
        run_sub,
        move |s, _tx| {
            s.console_close_app_menu();
            if s.dock.is_running(&app_id_run) {
                s.dock.stop_app(&app_id_run);
            } else {
                s.console_launch_app(&app_id_run);
            }
        },
    );
    let dir_sub = if app.install_dir.trim().is_empty() {
        "未记录安装目录".to_string()
    } else {
        app.install_dir.clone()
    };
    let dir_row = menu_row(
        "app-menu-dir".into(),
        &icons::FOLDER,
        hex(0x10b981),
        "打开安装目录".to_string(),
        dir_sub,
        move |s, _tx| {
            s.console_close_app_menu();
            s.dock.open_folder(&app_id_dir);
        },
    );
    let check_row = menu_row(
        "app-menu-check".into(),
        &icons::UPDATES,
        hex(0x6366f1),
        "检查更新".to_string(),
        format!("通过 winget 检查 {app_name_check} 更新"),
        move |s, _tx| {
            s.console_close_app_menu();
            let _ = &app_id_check;
            s.dock.push_toast(
                ToastKind::Info,
                ToastIcon::Info,
                format!("正在检查 {app_name_check} 更新…"),
            );
            s.dock.check_updates();
        },
    );

    let rows_count = 3usize;
    let menu_w = 288.0f32;
    let menu_h = 14.0 + 56.0 + 9.0 + rows_count as f32 * 52.0 + 8.0;
    // 用当前布局找到长按 App 的位置，让弹窗贴近图标。
    let layout = s.console.layout();
    let anchor = layout
        .placed(menu.item_id)
        .map(|p| layout.item_rect(p))
        .unwrap_or_else(|| {
            [
                s.console.root_rect[0] + s.console.root_rect[2] * 0.5 - 36.0,
                s.console.root_rect[1] + 210.0,
                72.0,
                72.0,
            ]
        });
    let win_w = (s.console.root_rect[0] + s.console.root_rect[2]).max(640.0);
    let win_h = (s.console.root_rect[1] + s.console.root_rect[3]).max(480.0);
    let left = (anchor[0] + anchor[2] / 2.0 - menu_w / 2.0)
        .clamp(12.0, (win_w - menu_w - 12.0).max(12.0));
    let mut top = anchor[1] - menu_h - 12.0;
    if top < 12.0 {
        top = anchor[1] + anchor[3] + 12.0;
    }
    if top + menu_h > win_h - 12.0 {
        top = (win_h - menu_h - 12.0).max(12.0);
    }

    let divider = el().w_full().h(1.0).fill(overlay(0.08)).mt(4.0).mb(4.0);
    let card = col()
        .key("app-action-menu")
        .role("dialog")
        .label(format!("{} 操作", app.name))
        .pin(Some(left), Some(top), None, None)
        .w(menu_w)
        .padding(12.0)
        .pb(10.0)
        .radius(16.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.14))
        .shadow(22.0, 56.0, black(if is_dark() { 0.50 } else { 0.22 }))
        .transition(menu_transition())
        .on_any_press(move |s: &mut AppState, _btn: rune::PointerButton, p: rune::PointerEvent, _tx: &mut Tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                s.console_menu_outside_press(p.window_x, p.window_y);
            }
        })
        .child(tools)
        .child(divider)
        .child(
            col()
                .key("app-menu-list")
                .w_full()
                .gap(2.0)
                .child(run_row)
                .child(dir_row)
                .child(check_row),
        );
    card
}

/* ---------------- 桌面空白处右键菜单：添加已安装软件 ---------------- */

pub fn desktop_context_menu(s: &AppState) -> El {
    let accent = accent_color();
    let query = s.console.desktop_menu_search.text.trim().to_lowercase();
    let total_available = s
        .dock
        .items
        .iter()
        .filter(|a| !s.console.app_on_desktop(&a.id))
        .count();
    let mut available: Vec<_> = s
        .dock
        .items
        .iter()
        .filter(|a| !s.console.app_on_desktop(&a.id))
        .filter(|a| {
            query.is_empty()
                || a.name.to_lowercase().contains(&query)
                || a.publisher.to_lowercase().contains(&query)
                || a.id.to_lowercase().contains(&query)
        })
        .collect();
    available.sort_by_key(|a| a.name.to_lowercase());

    let menu_w = 320.0f32;
    let list_h = if available.is_empty() {
        64.0
    } else {
        (available.len() as f32 * 42.0 + 4.0).min(366.0)
    };
    let menu_h = 130.0 + list_h;
    let [px, py] = s.console.desktop_menu.unwrap_or([
        s.console.root_rect[0] + 120.0,
        s.console.root_rect[1] + 120.0,
    ]);
    let win_w = (s.console.root_rect[0] + s.console.root_rect[2]).max(640.0);
    let win_h = (s.console.root_rect[1] + s.console.root_rect[3]).max(480.0);
    let left = px.min(win_w - menu_w - 12.0).max(12.0);
    let top = py.min(win_h - menu_h - 12.0).max(12.0);

    let header = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(8.0)
        .child(
            text("添加已安装软件")
                .font(TextStyle::new(13.0, 700.0))
                .color(foreground()),
        )
        .child(
            text(if total_available == 0 {
                "已全部添加".to_string()
            } else if query.is_empty() {
                format!("{total_available} 个未在桌面")
            } else {
                format!("{} / {} 匹配", available.len(), total_available)
            })
            .font(T_MICRO)
            .color(muted()),
        );

    let search = text_input(&s.console.desktop_menu_search, T_SEARCH)
        .key("desk-menu-search")
        .label("搜索已安装软件")
        .placeholder("搜索软件名称或发布者…", muted())
        .color(foreground())
        .h(32.0)
        .w_full()
        .px(9.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.08))
        .radius(8.0)
        .on_edit(|s: &mut AppState| &mut s.console.desktop_menu_search)
        .on_input_change(|_s: &mut AppState, _| {});

    let list_body: El = if available.is_empty() {
        col().w_full()
            .h_full()
            .items_center()
            .justify_center()
            .gap(6.0)
            .child(
                icon(
                    if total_available == 0 {
                        &icons::CHECK
                    } else {
                        &icons::SEARCH
                    },
                    16.0,
                )
                .color(muted()),
            )
            .child(
                text(if total_available == 0 {
                    "所有已安装软件都在桌面上了".to_string()
                } else {
                    format!(
                        "没有找到与“{}”匹配的已安装软件",
                        s.console.desktop_menu_search.text.trim()
                    )
                })
                .font(T_SMALL)
                .color(muted()),
            )
    } else {
        let mut rows = col().w_full().gap(2.0);
        for app in &available {
            let app_id = app.id.clone();
            rows = rows.child(
                row().key(format!("desk-add-{}", app.id))
                    .role("button")
                    .label(format!("添加 {}", app.name))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .w_full()
                    .h(40.0)
                    .px(8.0)
                    .gap(10.0)
                    .items_center()
                    .radius(9.0)
                    .fill(Color::TRANSPARENT)
                    .hover_fill(overlay(0.06))
                    .press_scale(0.99)
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.console_add_app_to_desktop(&app_id);
                        s.console_close_desktop_menu();
                    })
                    .child(crate::art::app_icon_tile(s, app, 24.0, 7.0, 10.0))
                    .child(
                        text(app.name.clone())
                            .font(T_CARD_NAME)
                            .color(foreground())
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(icon(&icons::PLUS, 13.0).color(accent_ink(accent))),
            );
        }
        rows
    };

    let list = col()
        .key("desktop-add-list")
        .w_full()
        .h(list_h)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list_body);

    col()
        .key("desktop-context-menu")
        .role("dialog")
        .label("添加已安装软件")
        .pin(Some(left), Some(top), None, None)
        .w(menu_w)
        .padding(10.0)
        .gap(6.0)
        .radius(16.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.14))
        .shadow(22.0, 56.0, black(if is_dark() { 0.50 } else { 0.22 }))
        .transition(menu_transition())
        .on_any_press(
            move |s: &mut AppState, _btn: rune::PointerButton, p: rune::PointerEvent, _tx: &mut Tx| {
                if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                    s.console_close_desktop_menu();
                }
            },
        )
        .child(header)
        .child(search)
        .child(el().w_full().h(1.0).fill(overlay(0.08)))
        .child(list)
        .child(
            text("点击软件添加到桌面 · 右键空白处 / Esc 关闭")
                .font(T_MICRO)
                .color(muted())
                .px(4.0),
        )
}
