//! 软件库：简洁列表（小图标 + 名称 + 状态 + 启动按钮）+ 分页 + 空状态 + 页脚。
//! 点击列表项直接打开该软件的独立详情页。

use appdock_core::{AppItem, PAGE_SIZE, Scope, category_label};
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, Icon, Tx, col, el, icon, row, text, text_input};

use crate::AppState;
use crate::art::app_icon_tile;
use crate::components::common::{accent_ink, app_accent, dot};
use crate::icons;
use crate::theme::*;

#[derive(Clone, Copy)]
enum EmptyAction {
    ResetFilters,
    Rescan,
    Recheck,
    OpenDrawer,
}

pub fn library(s: &AppState) -> El {
    let dock = &s.dock;
    let matched = dock.visible_total();
    let visible = dock.visible_items();

    let accent = crate::theme::accent();
    let scanning = dock.scanning;
    let mut search_row = row()
        .h(36.0)
        .w(250.0)
        .px(11.0)
        .gap(8.0)
        .items_center()
        .radius(9.0)
        .fill(panel_bg().alpha(0.88))
        .border(1.0, card_border())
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
                .h(32.0)
                .fill(Color::TRANSPARENT)
                .on_edit(|s: &mut AppState| &mut s.search)
                .on_input_change(|s: &mut AppState, _| {
                    let q = s.search.text.trim().to_string();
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
                .radius(6.0)
                .fill(overlay(0.08))
                .center()
                .on_press(|s: &mut AppState, _tx: &mut Tx| {
                    s.search.replace_text("");
                    s.dock.set_query(String::new());
                })
                .child(icon(&icons::CLOSE, 11.0).color(text2())),
        );
    } else {
        search_row = search_row.child(
            el().h(20.0)
                .px(6.0)
                .radius(5.0)
                .fill(overlay(0.04))
                .border(1.0, overlay(0.08))
                .center()
                .child(text("Ctrl K").font(T_KBD).color(muted())),
        );
    }
    let scan_btn = el()
        .key("scan-btn")
        .role("button")
        .label(if scanning { "扫描中" } else { "扫描软件" })
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(36.0)
        .px(12.0)
        .radius(9.0)
        .gap(6.0)
        .center()
        .fill(if scanning {
            accent.alpha(0.10)
        } else {
            accent
        })
        .border(
            1.0,
            if scanning {
                accent.alpha(0.30)
            } else {
                accent
            },
        )
        .hover_brightness(if scanning { 1.0 } else { 1.06 })
        .press_scale(0.98)
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            tx.instant();
            s.dock.scan();
        })
        .child(icon(&icons::REFRESH, 14.0).color(if scanning {
            accent_ink(accent)
        } else {
            Color::WHITE
        }))
        .child(
            text(if scanning { "扫描中…" } else { "扫描软件" })
                .font(T_BTN)
                .color(if scanning {
                    accent_ink(accent)
                } else {
                    Color::WHITE
                }),
        );

    let header = row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(16.0)
        .child(
            col()
                .gap(3.0)
                .child(
                    text(dock.library_title())
                        .font(TextStyle::new(22.0, 750.0).tracking(-0.3))
                        .color(foreground()),
                )
                .child(
                    text(dock.library_sub(matched))
                        .font(T_SECTION_SUB)
                        .color(muted()),
                ),
        )
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(search_row)
                .child(scan_btn),
        );

    let list = if visible.is_empty() {
        empty_state(s)
    } else {
        let mut list = col()
            .key("app-list")
            .w_full()
            .radius(14.0)
            .clip_rounded(14.0)
            .fill(panel_bg())
            .border(1.0, card_border())
            .shadow(6.0, 20.0, card_shadow());
        for (index, app) in visible.iter().enumerate() {
            if index > 0 {
                list = list.child(el().w_full().h(1.0).fill(overlay(0.055)));
            }
            list = list.child(app_row(s, app));
        }
        list
    };

    let pager = if matched > PAGE_SIZE {
        let page = dock.current_page();
        let pages = dock.page_count();
        let pager_btn = |key: &'static str,
                         label: &'static str,
                         enabled: bool,
                         action: fn(&mut AppState, &mut Tx)|
         -> El {
            let base = el().key(key)
                .h(32.0)
                .px(12.0)
                .radius(9.0)
                .center()
                .fill(if enabled {
                    panel_bg()
                } else {
                    overlay(0.025)
                })
                .border(1.0, if enabled { card_border() } else { overlay(0.04) })
                .child(
                    text(label)
                        .font(T_BTN)
                        .color(if enabled { foreground() } else { muted() }),
                );
            if enabled {
                base.role("button")
                    .label(label)
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .hover_fill(overlay(0.05))
                    .on_press(action)
            } else {
                base.opacity(0.45)
            }
        };
        let prev_btn = pager_btn("page-prev", "上一页", page > 0, |s, _tx| {
            s.dock.prev_page()
        });
        let next_btn = pager_btn("page-next", "下一页", page + 1 < pages, |s, _tx| {
            s.dock.next_page()
        });
        Some(
            row()
                .key("pager")
                .w_full()
                .justify_center()
                .items_center()
                .gap(10.0)
                .pt(2.0)
                .child(prev_btn)
                .child(
                    text(format!("第 {} / {} 页", page + 1, pages))
                        .font(T_HINT)
                        .color(muted())
                        .px(6.0),
                )
                .child(next_btn),
        )
    } else {
        None
    };

    let footer = row().w_full().justify_center().pt(4.0).child(
        text("数据来自本机注册表卸载项、开始菜单与 Store 应用 · 更新由 winget 提供 · 所有操作均在本机执行")
            .font(T_MICRO)
            .color(muted()),
    );

    let mut root = col()
        .key("library")
        .w_full()
        .gap(14.0)
        .child(header)
        .child(list);
    if let Some(p) = pager {
        root = root.child(p);
    }
    root.child(footer)
}

fn empty_state(s: &AppState) -> El {
    let dock = &s.dock;
    let accent = crate::theme::accent();
    let mut action: Option<(&'static str, EmptyAction)> = None;
    let (ic, title, desc): (&'static Icon, &'static str, String) = if dock.items.is_empty() {
        if dock.scanning {
            (
                &icons::SEARCH,
                "正在扫描本机软件…",
                "读取注册表卸载项、开始菜单快捷方式与 Store 应用，稍候即可。".into(),
            )
        } else if let Some(err) = &dock.last_error {
            action = Some(("重新扫描", EmptyAction::Rescan));
            (
                &icons::SHIELD,
                "扫描本机软件失败",
                format!("{err}。请点击下方按钮重试。"),
            )
        } else {
            action = Some(("重新扫描", EmptyAction::Rescan));
            (
                &icons::GRID,
                "没有发现已安装的软件",
                "点击「重新扫描」重新读取本机软件列表。".into(),
            )
        }
    } else if !dock.query.trim().is_empty() {
        action = Some(("清空搜索", EmptyAction::ResetFilters));
        (
            &icons::SEARCH,
            "没有找到匹配的软件",
            format!("没有与“{}”匹配的结果，换个关键词试试。", dock.query.trim()),
        )
    } else if dock.scope == Scope::Updates {
        if dock.updates_checking {
            (
                &icons::REFRESH,
                "正在检查更新…",
                "winget 正在查询本机已安装软件的可用更新。".into(),
            )
        } else if let Some(err) = &dock.updates_error
            && dock.updates_checked_at.is_none()
        {
            action = Some(("重新检查", EmptyAction::Recheck));
            (
                &icons::REFRESH,
                "检查更新失败",
                format!("{err}。请点击下方按钮重试。"),
            )
        } else if dock.updates_checked_at.is_none() {
            action = Some(("检查更新", EmptyAction::Recheck));
            (
                &icons::REFRESH,
                "尚未检查更新",
                "通过 winget 查询本机软件的可用更新。".into(),
            )
        } else if dock.updates.is_empty() {
            (
                &icons::SHIELD,
                "所有软件都是最新版本",
                "winget 未报告可用的更新。".into(),
            )
        } else {
            action = Some(("打开更新中心", EmptyAction::OpenDrawer));
            (
                &icons::DOWNLOAD,
                "软件库里没有匹配到可更新的条目",
                format!(
                    "winget 报告 {} 个可用更新，但未能对应到软件库条目，请在更新中心查看。",
                    dock.updates_count()
                ),
            )
        }
    } else if dock.scope == Scope::Running {
        action = Some(("查看全部软件", EmptyAction::ResetFilters));
        (
            &icons::ACTIVITY,
            "当前没有由 AppDock 启动的软件",
            "通过 AppDock 启动且仍在运行的程序会出现在这里。".into(),
        )
    } else {
        action = Some(("查看全部软件", EmptyAction::ResetFilters));
        (
            &icons::GRID,
            "这个分类里还没有软件",
            "换个分类看看，或清空搜索词。".into(),
        )
    };

    let mut card = col()
        .key("empty-state")
        .w_full()
        .py(56.0)
        .gap(10.0)
        .items_center()
        .radius(14.0)
        .fill(panel_bg())
        .border(1.0, card_border())
        .shadow(6.0, 20.0, card_shadow())
        .child(
            el().size(48.0, 48.0)
                .radius(12.0)
                .fill(accent.alpha(0.10))
                .border(1.0, accent.alpha(0.16))
                .center()
                .child(icon(ic, 22.0).color(accent_ink(accent))),
        )
        .child(text(title).font(T_EMPTY_TITLE).color(foreground()))
        .child(
            text(desc)
                .font(T_EMPTY_DESC)
                .color(muted())
                .align(Align::Center)
                .wrap()
                .max_w(440.0),
        );

    if let Some((label, act)) = action {
        card = card.child(
            el().key("empty-action")
                .role("button")
                .label(label)
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(36.0)
                .px(14.0)
                .radius(9.0)
                .fill(accent)
                .border(1.0, accent)
                .hover_brightness(1.06)
                .press_scale(0.98)
                .center()
                .on_press(move |s: &mut AppState, _tx: &mut Tx| match act {
                    EmptyAction::ResetFilters => {
                        s.search.replace_text("");
                        s.dock.set_query(String::new());
                        s.dock.set_category("all");
                    }
                    EmptyAction::Rescan => s.dock.scan(),
                    EmptyAction::Recheck => s.dock.check_updates(),
                    EmptyAction::OpenDrawer => s.dock.open_drawer(),
                })
                .child(text(label).font(T_BTN).color(Color::WHITE)),
        );
    }

    card
}

fn app_status(s: &AppState, app: &AppItem) -> (&'static str, Color) {
    let dock = &s.dock;
    if dock.is_uninstalling(&app.id) {
        ("卸载中", danger_soft())
    } else if dock.is_app_upgrading(&app.id) {
        ("更新中", warn_soft())
    } else if dock.is_app_queued(&app.id) {
        ("排队更新", warn_soft())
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

fn action_button(s: &AppState, app: &AppItem, accent: Color) -> El {
    let dock = &s.dock;
    let id = app.id.clone();
    let base = || {
        el().key(format!("item-{}-action", app.id))
            .h(32.0)
            .min_w(82.0)
            .px(11.0)
            .radius(9.0)
            .gap(6.0)
            .center()
    };
    if dock.is_uninstalling(&app.id) {
        return base()
            .fill(overlay(0.03))
            .border(1.0, overlay(0.05))
            .opacity(0.55)
            .child(text("卸载中").font(T_BTN).color(muted()));
    }
    if dock.is_app_upgrading(&app.id) {
        return base()
            .fill(warn_a(0.10))
            .border(1.0, warn_a(0.24))
            .opacity(0.75)
            .child(text("更新中…").font(T_BTN).color(warn_soft()));
    }
    if dock.is_app_queued(&app.id) {
        return base()
            .fill(overlay(0.03))
            .border(1.0, overlay(0.05))
            .opacity(0.65)
            .child(text("排队更新").font(T_BTN).color(warn_soft()));
    }
    if dock.launching.as_deref() == Some(app.id.as_str()) {
        return base()
            .fill(accent.alpha(0.10))
            .border(1.0, accent.alpha(0.24))
            .child(
                text("启动中…")
                    .font(T_BTN)
                    .color(accent_ink(accent)),
            );
    }
    if dock.is_running(&app.id) {
        let stop_id = id;
        return base()
            .role("button")
            .label(format!("结束运行 {}", app.name))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .fill(ok_a(0.10))
            .border(1.0, ok_a(0.24))
            .hover_fill(ok_a(0.18))
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.stop_app(&stop_id))
            .child(icon(&icons::STOP, 12.0).color(ok_soft()))
            .child(text("结束运行").font(T_BTN).color(ok_soft()));
    }
    if app.can_launch() {
        let launch_id = id;
        return base()
            .role("button")
            .label(format!("启动 {}", app.name))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .fill(accent.alpha(0.10))
            .border(1.0, accent.alpha(0.24))
            .hover_fill(accent.alpha(0.18))
            .press_scale(0.97)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.launch(&launch_id))
            .child(icon(&icons::PLAY, 12.0).color(accent_ink(accent)))
            .child(text("启动").font(T_BTN).color(accent_ink(accent)));
    }
    base()
        .fill(overlay(0.025))
        .border(1.0, overlay(0.04))
        .opacity(0.5)
        .child(icon(&icons::PLAY, 12.0).color(muted()))
        .child(text("启动").font(T_BTN).color(muted()))
}

fn app_row(s: &AppState, app: &AppItem) -> El {
    let (accent, _) = app_accent(app);
    let (status_label, status_color) = app_status(s, app);
    let open_id = app.id.clone();

    let mut meta_parts = vec![category_label(app.category).to_string()];
    if !app.publisher.trim().is_empty() {
        meta_parts.push(app.publisher.trim().to_string());
    } else if !app.version.trim().is_empty() {
        meta_parts.push(format!("v{}", app.version.trim()));
    }
    let meta = meta_parts.join("  ·  ");

    let status = row()
        .min_w(76.0)
        .justify_end()
        .gap(5.0)
        .items_center()
        .child(dot(status_color, 6.0))
        .child(text(status_label).font(T_SMALL).color(status_color));

    row()
        .key(format!("item-{}", app.id))
        .role("button")
        .label(format!("{}，{}", app.name, status_label))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(60.0)
        .px(14.0)
        .gap(12.0)
        .items_center()
        .fill(Color::TRANSPARENT)
        .hover_fill(overlay(0.035))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.open_detail(&open_id))
        .child(app_icon_tile(s, app, 34.0, 9.0, 17.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(app.name.clone())
                        .font(T_CARD_NAME)
                        .color(foreground())
                        .truncate(),
                )
                .child(
                    text(meta)
                        .font(T_MICRO)
                        .color(muted())
                        .truncate(),
                ),
        )
        .child(status)
        .child(action_button(s, app, accent))
}
