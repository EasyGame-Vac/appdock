//! 软件库：标题栏 + 自适应封面卡片网格 + 分页 + 空状态 + 页脚。

use appdock_core::{AppItem, PAGE_SIZE, Scope, category_label};
use rune::{Align, Color, Cursor, El, Icon, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::art::{app_icon_tile, cover_layers};
use crate::components::common::{accent_ink, app_accent, dot, selected_accent};
use crate::icons;
use crate::theme::*;

const CARD_H: f32 = 136.0;

#[derive(Clone, Copy)]
enum EmptyAction {
    ResetFilters,
    Rescan,
    Recheck,
    OpenDrawer,
}

#[derive(Clone)]
enum QuickAction {
    Update(String),
    Stop,
    Launch,
    Folder,
}

pub fn library(s: &AppState) -> El {
    let dock = &s.dock;
    let matched = dock.visible_total();
    let visible = dock.visible_items();
    let (accent, _) = selected_accent(s);

    let header = row()
        .w_full()
        .justify_between()
        .items_end()
        .child(
            col()
                .gap(4.0)
                .child(
                    text(dock.library_title())
                        .font(T_SECTION)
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
                .gap(7.0)
                .child(
                    el().h(20.0)
                        .px(6.0)
                        .radius(6.0)
                        .fill(overlay(0.05))
                        .border(1.0, overlay(0.10))
                        .center()
                        .child(text("点击卡片").font(T_KBD).color(muted())),
                )
                .child(text("切换站台展示").font(T_HINT).color(muted())),
        );

    let grid = if visible.is_empty() {
        empty_state(s, accent)
    } else {
        let mut grid = el().w_full().auto_fill_columns(196.0).gap(16.0);
        for app in visible {
            grid = grid.child(app_card(s, app));
        }
        grid
    };

    let pager = if matched > PAGE_SIZE {
        let page = dock.current_page();
        let pages = dock.page_count();
        let prev_btn = if page > 0 {
            el().key("page-prev")
                .role("button")
                .label("上一页")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(34.0)
                .px(14.0)
                .radius(17.0)
                .fill(overlay(0.06))
                .border(1.0, overlay(0.08))
                .hover_fill(overlay(0.10))
                .center()
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.prev_page())
                .child(text("上一页").font(T_BTN).color(foreground()))
        } else {
            el().key("page-prev")
                .h(34.0)
                .px(14.0)
                .radius(17.0)
                .fill(overlay(0.03))
                .border(1.0, overlay(0.05))
                .opacity(0.38)
                .center()
                .child(text("上一页").font(T_BTN).color(muted()))
        };
        let next_btn = if page + 1 < pages {
            el().key("page-next")
                .role("button")
                .label("下一页")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(34.0)
                .px(14.0)
                .radius(17.0)
                .fill(overlay(0.06))
                .border(1.0, overlay(0.08))
                .hover_fill(overlay(0.10))
                .center()
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.next_page())
                .child(text("下一页").font(T_BTN).color(foreground()))
        } else {
            el().key("page-next")
                .h(34.0)
                .px(14.0)
                .radius(17.0)
                .fill(overlay(0.03))
                .border(1.0, overlay(0.05))
                .opacity(0.38)
                .center()
                .child(text("下一页").font(T_BTN).color(muted()))
        };
        Some(
            row()
                .key("pager")
                .w_full()
                .justify_center()
                .items_center()
                .gap(12.0)
                .pt(4.0)
                .child(prev_btn)
                .child(
                    text(format!("第 {} / {} 页", page + 1, pages))
                        .font(T_HINT)
                        .color(muted()),
                )
                .child(next_btn),
        )
    } else {
        None
    };

    let footer = row().w_full().justify_center().pt(6.0).child(
        text("数据来自本机注册表卸载项、开始菜单与 Store 应用 · 更新由 winget 提供 · 所有操作均在本机执行")
            .font(T_MICRO)
            .color(overlay(0.30)),
    );

    let mut root = col()
        .key("library")
        .w_full()
        .gap(14.0)
        .child(header)
        .child(grid);
    if let Some(p) = pager {
        root = root.child(p);
    }
    root.child(footer)
}

fn empty_state(s: &AppState, accent: Color) -> El {
    let dock = &s.dock;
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
        .py(42.0)
        .gap(9.0)
        .items_center()
        .radius(22.0)
        .fill(overlay(0.018))
        .border(1.0, overlay(0.14))
        .child(
            el().size(54.0, 54.0)
                .radius(27.0)
                .fill(accent.alpha(0.10))
                .center()
                .child(icon(ic, 24.0).color(accent_ink(accent))),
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
                .px(16.0)
                .radius(18.0)
                .fill(overlay(0.06))
                .border(1.0, overlay(0.08))
                .hover_fill(overlay(0.10))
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
                .child(text(label).font(T_BTN).color(foreground())),
        );
    }

    card
}

fn badge(text_label: String, fg: Color, bg: Color, border: Color, with_dot: bool) -> El {
    let mut pill = el()
        .pin(Some(10.0), Some(10.0), None, None)
        .h(22.0)
        .px(8.0)
        .radius(11.0)
        .fill(bg)
        .border(1.0, border);
    pill = if with_dot {
        pill.gap(5.0)
            .center_y()
            .child(dot(fg, 6.0))
            .child(text(text_label).font(T_BADGE).color(fg))
    } else {
        pill.center()
            .child(text(text_label).font(T_BADGE).color(fg))
    };
    pill
}

fn quick_button(
    id: String,
    ic: &'static Icon,
    label: &'static str,
    app_name: String,
    action: QuickAction,
    accent: Color,
) -> El {
    let key = format!("card-{id}-quick");
    let aria = format!("{label} {app_name}");
    el().key(key)
        .role("button")
        .label(aria)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .pin(None, Some(10.0), Some(10.0), None)
        .size(32.0, 32.0)
        .radius(16.0)
        .fill(a(0x070b12, 0.62))
        .border(1.0, white(0.18))
        .hover_fill(accent)
        .hover_border(accent)
        .center()
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.dock.select(&id);
            match &action {
                QuickAction::Update(winget_id) => s.dock.start_update(winget_id),
                QuickAction::Stop => s.dock.stop_app(&id),
                QuickAction::Launch => s.dock.launch(&id),
                QuickAction::Folder => s.dock.open_folder(&id),
            }
        })
        .child(icon(ic, 14.0).color(white(0.9)))
}

fn app_card(s: &AppState, app: &AppItem) -> El {
    let dock = &s.dock;
    let id = app.id.clone();
    let (accent, accent2) = app_accent(app);
    let selected = dock.selected == app.id;
    let running = dock.is_running(&app.id);
    let updating = dock.is_app_upgrading(&app.id);
    let queued = dock.is_app_queued(&app.id);
    let uninstalling = dock.is_uninstalling(&app.id);
    let launching = dock.launching.as_deref() == Some(app.id.as_str());
    let update = dock.update_for_app(&app.id).cloned();
    let can_launch = app.can_launch();
    let can_open_folder = app.open_dir().is_some();
    let p = &app.art;

    let select_id = id.clone();
    let mut card = el()
        .key(format!("card-{id}"))
        .role("button")
        .label(format!("{}，{}", app.name, category_label(app.category)))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(CARD_H)
        .radius(18.0)
        .clip_rounded(18.0)
        .fill(hex(p.bg2))
        .linear_gradient(
            2.2,
            [(0.0, hex(p.bg1)), (0.52, hex(p.bg2)), (1.0, hex(p.bg3))],
        )
        .border(
            if selected {
                1.6
            } else if updating {
                1.2
            } else {
                1.0
            },
            if selected {
                accent.alpha(0.92)
            } else if updating {
                accent.alpha(0.50)
            } else {
                white(0.10)
            },
        )
        .shadow(
            if selected { 0.0 } else { 12.0 },
            if selected { 28.0 } else { 30.0 },
            if selected {
                accent.alpha(0.24)
            } else {
                black(0.32)
            },
        )
        .press_scale(0.985)
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.select(&select_id));

    // 封面背景：官方宽图 / 图标主色氛围 / 程序化回退
    for layer in cover_layers(s, app, CARD_H, true) {
        card = card.child(layer);
    }

    // 底部压暗，保证名称可读
    card = card.child(
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .linear_gradient(
                std::f32::consts::PI,
                [
                    (0.0, a(0x04060b, 0.05)),
                    (0.56, a(0x04060b, 0.46)),
                    (1.0, a(0x04060b, 0.93)),
                ],
            ),
    );

    // 左下角：图标 + 名称 + 分类/版本
    let info = row()
        .pin(Some(12.0), None, Some(12.0), Some(11.0))
        .gap(9.0)
        .items_center()
        .child(app_icon_tile(s, app, 30.0, 9.0, 17.0))
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    text(app.name.clone())
                        .font(T_CARD_NAME)
                        .color(hex(ART_TEXT))
                        .truncate()
                        .text_shadow(0.0, 2.0, 10.0, black(0.55)),
                )
                .child(
                    text(format!(
                        "{} · {}",
                        category_label(app.category),
                        app.version_label()
                    ))
                    .font(T_CARD_SUB)
                    .color(white(0.62))
                    .truncate(),
                ),
        );
    card = card.child(info);

    // 左上角状态徽标
    if uninstalling {
        card = card.child(badge(
            "卸载中…".into(),
            hex(ART_WARN_SOFT),
            a(0x281a08, 0.68),
            a(ART_WARN, 0.38),
            true,
        ));
    } else if updating {
        card = card.child(badge(
            "更新中…".into(),
            hex(ART_TEXT),
            a(0x060a11, 0.68),
            white(0.16),
            true,
        ));
    } else if queued {
        card = card.child(badge(
            "排队更新".into(),
            hex(ART_WARN_SOFT),
            a(0x281a08, 0.62),
            a(ART_WARN, 0.32),
            true,
        ));
    } else if update.is_some() {
        card = card.child(badge(
            "可更新".into(),
            hex(ART_WARN_SOFT),
            a(0x281a08, 0.62),
            a(ART_WARN, 0.38),
            false,
        ));
    } else if launching {
        card = card.child(badge(
            "启动中".into(),
            hex(ART_WARN_SOFT),
            a(0x281a08, 0.62),
            a(ART_WARN, 0.32),
            true,
        ));
    } else if running {
        card = card.child(badge(
            "运行中".into(),
            hex(ART_OK_SOFT),
            a(0x061810, 0.62),
            a(ART_OK, 0.34),
            true,
        ));
    }

    // 右上角快捷操作
    if !updating && !queued && !uninstalling && !launching {
        if let Some(u) = &update {
            card = card.child(quick_button(
                id.clone(),
                &icons::DOWNLOAD,
                "更新",
                app.name.clone(),
                QuickAction::Update(u.winget_id.clone()),
                accent,
            ));
        } else if running {
            card = card.child(quick_button(
                id.clone(),
                &icons::STOP,
                "结束运行",
                app.name.clone(),
                QuickAction::Stop,
                accent,
            ));
        } else if can_launch {
            card = card.child(quick_button(
                id.clone(),
                &icons::PLAY,
                "启动",
                app.name.clone(),
                QuickAction::Launch,
                accent,
            ));
        } else if can_open_folder {
            card = card.child(quick_button(
                id.clone(),
                &icons::FOLDER,
                "打开目录",
                app.name.clone(),
                QuickAction::Folder,
                accent,
            ));
        }
    }

    // 底部更新动画条（不显示虚假百分比）
    if updating {
        let sweep = 0.18 + 0.64 * (((s.dock.clock as f32) * 0.9) % 1.0);
        card = card.child(
            el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(3.0)
                .fill(white(0.13))
                .child(
                    el().h(3.0)
                        .w_frac(sweep.clamp(0.0, 1.0))
                        .fill(accent)
                        .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)]),
                ),
        );
    }

    card
}
