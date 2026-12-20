//! 软件库：标题栏 + 自适应封面卡片网格 + 空状态 + 页脚。

use appdock_core::{AppItem, Scope, category_label};
use rune::{Align, Color, Cursor, El, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::art::{app_icon_tile, art_layers};
use crate::components::common::{app_accent, dot, selected_accent};
use crate::icons;
use crate::theme::*;

const CARD_H: f32 = 136.0;

pub fn library(s: &AppState) -> El {
    let dock = &s.dock;
    let visible = dock.visible_items();
    let (accent, _) = selected_accent(s);

    let header = row()
        .w_full()
        .justify_between()
        .items_end()
        .child(
            col()
                .gap(4.0)
                .child(text(dock.library_title()).font(T_SECTION).color(hex(TEXT)))
                .child(
                    text(dock.library_sub(visible.len()))
                        .font(T_SECTION_SUB)
                        .color(hex(MUTED)),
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
                        .fill(white(0.05))
                        .border(1.0, white(0.10))
                        .center()
                        .child(text("点击卡片").font(T_KBD).color(hex(MUTED))),
                )
                .child(text("切换站台展示").font(T_HINT).color(hex(MUTED))),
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

    let footer = row().w_full().justify_center().pt(6.0).child(
        text("AppDock 概念演示 · 纯前端模拟，不会读取或修改你电脑上的软件 · 示例数据")
            .font(T_MICRO)
            .color(white(0.30)),
    );

    col()
        .key("library")
        .w_full()
        .gap(14.0)
        .child(header)
        .child(grid)
        .child(footer)
}

fn empty_state(s: &AppState, accent: Color) -> El {
    let dock = &s.dock;
    let (ic, title, desc) = if !dock.query.trim().is_empty() {
        (
            &icons::SEARCH,
            "没有找到匹配的软件",
            format!("没有与“{}”匹配的结果，换个关键词试试。", dock.query.trim()),
        )
    } else if dock.scope == Scope::Updates {
        (
            &icons::SHIELD,
            "全部软件都是最新版本",
            "当前没有待更新的应用，可以放心启动。".to_string(),
        )
    } else if dock.scope == Scope::Running {
        (
            &icons::ACTIVITY,
            "当前没有正在运行的软件",
            "启动任意软件后，它会出现在这里。".to_string(),
        )
    } else {
        (
            &icons::GRID,
            "这里还没有软件",
            "换个分类看看，或清空搜索词。".to_string(),
        )
    };

    col()
        .key("empty-state")
        .w_full()
        .py(42.0)
        .gap(9.0)
        .items_center()
        .radius(22.0)
        .fill(white(0.018))
        .border(1.0, white(0.14))
        .child(
            el().size(54.0, 54.0)
                .radius(27.0)
                .fill(accent.alpha(0.10))
                .center()
                .child(icon(ic, 24.0).color(accent)),
        )
        .child(text(title).font(T_EMPTY_TITLE).color(hex(TEXT)))
        .child(
            text(desc)
                .font(T_EMPTY_DESC)
                .color(hex(MUTED))
                .align(Align::Center)
                .wrap()
                .max_w(420.0),
        )
        .child(
            el().key("empty-reset")
                .role("button")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(36.0)
                .px(16.0)
                .radius(18.0)
                .fill(white(0.06))
                .border(1.0, white(0.08))
                .hover_fill(white(0.10))
                .center()
                .on_press(|s: &mut AppState, _tx: &mut Tx| {
                    s.search.replace_text("");
                    s.dock.set_query(String::new());
                    s.dock.set_category("all");
                })
                .child(text("查看全部软件").font(T_BTN).color(hex(TEXT))),
        )
}

fn app_card(s: &AppState, app: &AppItem) -> El {
    let dock = &s.dock;
    let id = app.id;
    let (accent, accent2) = app_accent(app);
    let selected = dock.selected == id;
    let running = dock.is_running(id);
    let p = &app.art;

    let mut card = el()
        .key(format!("card-{id}"))
        .role("button")
        .label(format!("{}，{}", app.name, category_label(app.cat)))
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
            if selected { 1.6 } else { 1.0 },
            if selected {
                accent.alpha(0.92)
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
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.select(id));

    // 封面装饰
    for layer in art_layers(app, CARD_H, true) {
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
    let state_text = if app.progress.is_some() {
        "更新中".to_string()
    } else {
        format!("v{}", app.version)
    };
    let info = row()
        .pin(Some(12.0), None, Some(12.0), Some(11.0))
        .gap(9.0)
        .items_center()
        .child(app_icon_tile(app, 30.0, 9.0, 17.0))
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    text(app.name)
                        .font(T_CARD_NAME)
                        .color(hex(TEXT))
                        .truncate()
                        .text_shadow(0.0, 2.0, 10.0, black(0.55)),
                )
                .child(
                    text(format!("{} · {}", category_label(app.cat), state_text))
                        .font(T_CARD_SUB)
                        .color(white(0.62))
                        .truncate(),
                ),
        );
    card = card.child(info);

    // 左上角状态徽标
    if let Some(progress) = app.progress {
        card = card.child(
            row()
                .pin(Some(10.0), Some(10.0), None, None)
                .h(22.0)
                .px(8.0)
                .gap(5.0)
                .radius(11.0)
                .fill(a(0x060a11, 0.68))
                .border(1.0, white(0.16))
                .center_y()
                .child(dot(white(0.8), 6.0))
                .child(
                    text(format!("更新中 {}%", progress.floor() as i32))
                        .font(T_BADGE)
                        .color(hex(TEXT)),
                ),
        );
    } else if app.has_update {
        card = card.child(
            el().pin(Some(10.0), Some(10.0), None, None)
                .h(22.0)
                .px(8.0)
                .radius(11.0)
                .fill(a(0x281a08, 0.62))
                .border(1.0, a(WARN, 0.38))
                .center()
                .child(text("可更新").font(T_BADGE).color(hex(WARN_SOFT))),
        );
    } else if running {
        card = card.child(
            row()
                .pin(Some(10.0), Some(10.0), None, None)
                .h(22.0)
                .px(8.0)
                .gap(5.0)
                .radius(11.0)
                .fill(a(0x061810, 0.62))
                .border(1.0, a(OK, 0.34))
                .center_y()
                .child(dot(hex(OK_SOFT), 6.0))
                .child(text("运行中").font(T_BADGE).color(hex(OK_SOFT))),
        );
    }

    // 右上角快捷操作（更新中隐藏）
    if app.progress.is_none() {
        let quick_update = app.has_update;
        let quick_stop = !quick_update && running;
        let (q_ic, q_label): (&'static rune::Icon, &'static str) = if quick_update {
            (&icons::DOWNLOAD, "更新")
        } else if quick_stop {
            (&icons::STOP, "结束运行")
        } else {
            (&icons::PLAY, "启动")
        };
        let quick = el()
            .key(format!("card-{id}-quick"))
            .role("button")
            .label(format!("{} {}", q_label, app.name))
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
                s.dock.select(id);
                if quick_update {
                    s.dock.start_update(id);
                } else if quick_stop {
                    s.dock.stop_app(id);
                } else {
                    s.dock.launch(id);
                }
            })
            .child(icon(q_ic, 14.0).color(white(0.9)));
        card = card.child(quick);
    }

    // 底部更新进度条
    if let Some(progress) = app.progress {
        let frac = (progress / 100.0).clamp(0.0, 1.0);
        card = card.child(
            el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(3.0)
                .fill(white(0.13))
                .child(
                    el().h(3.0)
                        .w_frac(frac)
                        .fill(accent)
                        .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)]),
                ),
        );
    }

    card
}
