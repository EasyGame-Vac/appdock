//! 顶栏：品牌、主导航、搜索框、扫描按钮、通知与头像。

use appdock_core::{ToastIcon, ToastKind};
use rune::{Color, Cursor, El, Tx, col, el, icon, row, spacer, text, text_input};

use crate::components::common::{accent_ink, selected_accent};
use crate::icons;
use crate::theme::*;
use crate::{AppState, Page};

pub fn topbar(s: &AppState) -> El {
    let dock = &s.dock;
    let (accent, accent2) = selected_accent(s);
    let updates = dock.updates_count();
    let scanning = dock.scanning;
    let console_active = s.page == Page::Console && !dock.drawer_open;
    let library_active = s.page == Page::Library && !dock.drawer_open;

    /* ---------- 品牌 ---------- */
    let brand_mark = el()
        .size(36.0, 36.0)
        .radius(11.0)
        .fill(hex(0x6fd3ff))
        .linear_gradient(
            2.3,
            [
                (0.0, hex(0x6fd3ff)),
                (0.5, hex(0x8f86ff)),
                (1.0, hex(0xff86c8)),
            ],
        )
        .shadow(5.0, 16.0, accent.alpha(0.28))
        .center()
        .child(icon(&icons::BRAND_STAR, 26.0).color(hex(0x07101a)));

    let brand = row()
        .key("brand")
        .gap(10.0)
        .items_center()
        .child(brand_mark)
        .child(
            col()
                .gap(3.0)
                .child(text("AppDock").font(T_BRAND).color(foreground()))
                .child(text("软件站台").font(T_BRAND_SUB).color(muted())),
        )
        .child(
            el().h(20.0)
                .px(7.0)
                .radius(6.0)
                .fill(accent.alpha(0.12))
                .border(1.0, accent.alpha(0.28))
                .center()
                .child(text("本机").font(T_DEMO).color(accent_ink(accent))),
        );

    /* ---------- 主导航 ---------- */
    let nav_tab = |key: &'static str, label: &'static str, active: bool| {
        el().key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(34.0)
            .px(16.0)
            .radius(17.0)
            .gap(6.0)
            .center()
            .fill(if active {
                overlay(0.10)
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(overlay(0.08))
            .child(text(label).font(T_NAV).color(if active {
                foreground()
            } else {
                text2()
            }))
    };

    let console_tab = nav_tab("nav-console", "控制台", console_active).on_press(
        |s: &mut AppState, _tx: &mut Tx| {
            s.settings_open = false;
            s.dock.close_drawer();
            s.go_page(Page::Console);
        },
    );

    let library_tab = nav_tab("nav-library", "软件库", library_active).on_press(
        |s: &mut AppState, _tx: &mut Tx| {
            s.settings_open = false;
            s.dock.close_drawer();
            s.go_page(Page::Library);
        },
    );

    let updates_active = dock.drawer_open;
    let mut updates_tab = nav_tab("nav-updates", "更新中心", updates_active).on_press(
        |s: &mut AppState, _tx: &mut Tx| {
            s.settings_open = false;
            s.detail_app = None;
            s.console.picker_open = false;
            s.dock.toggle_drawer();
        },
    );
    if updates > 0 {
        updates_tab = updates_tab.child(
            el().h(19.0)
                .min_w(19.0)
                .px(6.0)
                .radius(10.0)
                .fill(warn_a(0.16))
                .border(1.0, warn_a(0.24))
                .center()
                .child(text(updates.to_string()).font(T_BADGE).color(warn_soft())),
        );
    }

    let nav = row()
        .key("topnav")
        .gap(4.0)
        .padding(4.0)
        .radius(21.0)
        .fill(overlay(0.035))
        .border(1.0, overlay(0.05))
        .child(console_tab)
        .child(library_tab)
        .child(updates_tab);

    /* ---------- 搜索框 ---------- */
    let mut search_row = row()
        .h(38.0)
        .w(252.0)
        .px(11.0)
        .gap(8.0)
        .items_center()
        .radius(19.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.08))
        .child(icon(&icons::SEARCH, 15.0).color(muted()))
        .child(
            text_input(&s.search, T_SEARCH)
                .key("search")
                .label("搜索软件")
                .placeholder("搜索软件、发布者或目录", muted())
                .color(foreground())
                .px(0.0)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(34.0)
                .fill(Color::TRANSPARENT)
                .on_edit(|s: &mut AppState| &mut s.search)
                .on_input_change(|s: &mut AppState, _| {
                    let q = s.search.text.trim().to_string();
                    if !q.is_empty() {
                        s.page = Page::Library;
                        s.detail_app = None;
                        s.console.picker_open = false;
                    }
                    s.dock.set_query(q);
                }),
        );

    if !dock.query.is_empty() {
        search_row = search_row.child(
            el().key("search-clear")
                .role("button")
                .label("清空搜索")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .size(20.0, 20.0)
                .radius(10.0)
                .fill(overlay(0.10))
                .center()
                .on_press(|s: &mut AppState, _tx: &mut Tx| {
                    s.search.replace_text("");
                    s.dock.set_query(String::new());
                })
                .child(icon(&icons::CLOSE, 11.0).color(text2())),
        );
    } else {
        search_row = search_row.child(
            el().h(21.0)
                .px(6.0)
                .radius(6.0)
                .fill(overlay(0.05))
                .border(1.0, overlay(0.10))
                .center()
                .child(text("Ctrl K").font(T_KBD).color(muted())),
        );
    }

    /* ---------- 扫描按钮 ---------- */
    let scan_btn = el()
        .key("scan-btn")
        .role("button")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(38.0)
        .px(14.0)
        .radius(19.0)
        .gap(7.0)
        .center_y()
        .fill(if scanning {
            accent.alpha(0.08)
        } else {
            overlay(0.06)
        })
        .border(
            1.0,
            if scanning {
                accent.alpha(0.35)
            } else {
                overlay(0.08)
            },
        )
        .hover_fill(if scanning {
            accent.alpha(0.10)
        } else {
            overlay(0.10)
        })
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            tx.instant();
            s.dock.scan();
        })
        .child(icon(&icons::REFRESH, 15.0).color(if scanning {
            accent_ink(accent)
        } else {
            text2()
        }))
        .child(
            text(if scanning {
                "扫描中…"
            } else {
                "扫描软件"
            })
            .font(T_BTN)
            .color(if scanning {
                accent_ink(accent)
            } else {
                foreground()
            }),
        );

    /* ---------- 通知按钮 ---------- */
    let mut bell = el()
        .key("bell-btn")
        .role("button")
        .label("更新通知")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(38.0, 38.0)
        .radius(19.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.10))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.settings_open = false;
            if s.dock.updates_count() > 0 {
                s.dock.open_drawer();
            } else if s.dock.updates_checking {
                s.dock
                    .push_toast(ToastKind::Info, ToastIcon::Refresh, "正在检查更新，请稍候…");
            } else if s.dock.updates_checked_at.is_none() || s.dock.updates_error.is_some() {
                s.dock.open_drawer();
                s.dock.check_updates();
            } else {
                s.dock
                    .push_toast(ToastKind::Info, ToastIcon::Info, "所有软件都是最新版本");
            }
        })
        .child(icon(&icons::BELL, 17.0).color(text2()));
    if updates > 0 {
        bell = bell.child(el().size(7.0, 7.0).radius(3.5).fill(warn()).pin(
            None,
            Some(9.0),
            Some(9.0),
            None,
        ));
    }

    /* ---------- 主题切换 ---------- */
    let mode = s.prefs.theme;
    let mode_active = mode != crate::ThemeMode::System;
    let theme_btn = el()
        .key("theme-btn")
        .role("button")
        .label(format!("主题：{}，点击切换", mode.label()))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(38.0, 38.0)
        .radius(19.0)
        .fill(if mode_active {
            accent.alpha(0.12)
        } else {
            overlay(0.05)
        })
        .border(
            1.0,
            if mode_active {
                accent.alpha(0.28)
            } else {
                overlay(0.08)
            },
        )
        .hover_fill(overlay(0.10))
        .center()
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            let next = s.prefs.theme.cycle();
            s.set_theme(next, tx);
        })
        .child(icon(mode.icon(), 17.0).color(if mode_active {
            accent_ink(accent)
        } else {
            text2()
        }));

    /* ---------- 设置按钮 ---------- */
    let settings_open = s.settings_open;
    let settings_btn = el()
        .key("settings-btn")
        .role("button")
        .label("设置")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(38.0, 38.0)
        .radius(19.0)
        .fill(if settings_open {
            accent.alpha(0.12)
        } else {
            overlay(0.05)
        })
        .border(
            1.0,
            if settings_open {
                accent.alpha(0.28)
            } else {
                overlay(0.08)
            },
        )
        .hover_fill(overlay(0.10))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.console.picker_open = false;
            s.settings_open = !s.settings_open;
            if s.settings_open {
                s.dock.close_drawer();
            }
        })
        .child(icon(&icons::GEAR, 17.0).color(if settings_open {
            accent_ink(accent)
        } else {
            text2()
        }));

    let avatar = el()
        .size(36.0, 36.0)
        .radius(18.0)
        .fill(accent)
        .linear_gradient(2.3, [(0.0, accent), (1.0, accent2)])
        .center()
        .child(text("W").font(T_AVATAR).color(ink()));

    row()
        .key("topbar")
        .w_full()
        .h(66.0)
        .px(22.0)
        .gap(24.0)
        .items_center()
        .fill(topbar_bg())
        .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.08))
        .child(brand)
        .child(nav)
        .child(spacer())
        .child(
            row()
                .gap(9.0)
                .items_center()
                .child(search_row)
                .child(scan_btn)
                .child(bell)
                .child(theme_btn)
                .child(settings_btn)
                .child(avatar),
        )
}
