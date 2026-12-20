//! 左侧栏：软件分类、快捷筛选、存储占用与扫描状态。

use appdock_core::{CATEGORIES, Scope, category_color};
use rune::{Color, Cursor, El, Tx, col, el, icon, row, spacer, text};

use crate::AppState;
use crate::components::common::{count_badge, dot, micro, selected_accent};
use crate::icons;
use crate::theme::*;

pub fn sidebar(s: &AppState) -> El {
    let dock = &s.dock;
    let (accent, _) = selected_accent(s);

    let label = |txt: &'static str| {
        text(txt)
            .font(T_SIDE_LABEL)
            .color(hex(MUTED))
            .px(10.0)
            .pt(6.0)
            .pb(9.0)
    };

    /* ---------- 分类 ---------- */
    let mut categories = col().gap(3.0);
    for cat in CATEGORIES {
        let key = cat.key;
        let active = dock.scope_is_category(key);
        let count = dock.category_count(key);
        let fg = if active { hex(TEXT) } else { hex(TEXT_2) };
        let item = el()
            .key(format!("cat-{key}"))
            .role("button")
            .label(cat.label)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .w_full()
            .h(40.0)
            .px(12.0)
            .gap(10.0)
            .center_y()
            .radius(13.0)
            .fill(if active {
                accent.alpha(0.14)
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    accent.alpha(0.22)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active {
                accent.alpha(0.14)
            } else {
                white(0.05)
            })
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.set_category(key))
            .child(icon(icons::category_icon(key), 17.0).color(if active {
                accent
            } else {
                hex(TEXT_2)
            }))
            .child(text(cat.label).font(T_SIDE_ITEM).color(fg))
            .child(spacer())
            .child(count_badge(
                count,
                if active { hex(TEXT) } else { hex(MUTED) },
                if active { white(0.12) } else { white(0.05) },
            ));
        categories = categories.child(item);
    }

    /* ---------- 快捷筛选 ---------- */
    let up_active = dock.scope_is(Scope::Updates);
    let up_count = dock.matched_updates_count();
    let updates_item = el()
        .key("filter-updates")
        .role("button")
        .label("可更新")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(40.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .radius(13.0)
        .fill(if up_active {
            accent.alpha(0.14)
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if up_active {
                accent.alpha(0.22)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if up_active {
            accent.alpha(0.14)
        } else {
            white(0.05)
        })
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.toggle_filter(Scope::Updates))
        .child(icon(&icons::UPDATES, 17.0).color(if up_active { accent } else { hex(TEXT_2) }))
        .child(text("可更新").font(T_SIDE_ITEM).color(if up_active {
            hex(TEXT)
        } else {
            hex(TEXT_2)
        }))
        .child(spacer())
        .child(count_badge(
            up_count,
            if up_count > 0 {
                hex(WARN_SOFT)
            } else {
                hex(MUTED)
            },
            if up_count > 0 {
                a(WARN, 0.14)
            } else {
                white(0.05)
            },
        ));

    let run_active = dock.scope_is(Scope::Running);
    let run_count = dock.running_count();
    let running_item = el()
        .key("filter-running")
        .role("button")
        .label("运行中")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(40.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .radius(13.0)
        .fill(if run_active {
            accent.alpha(0.14)
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if run_active {
                accent.alpha(0.22)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if run_active {
            accent.alpha(0.14)
        } else {
            white(0.05)
        })
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.toggle_filter(Scope::Running))
        .child(icon(&icons::ACTIVITY, 17.0).color(if run_active { accent } else { hex(TEXT_2) }))
        .child(text("运行中").font(T_SIDE_ITEM).color(if run_active {
            hex(TEXT)
        } else {
            hex(TEXT_2)
        }))
        .child(spacer())
        .child(count_badge(
            run_count,
            if run_count > 0 {
                hex(OK_SOFT)
            } else {
                hex(MUTED)
            },
            if run_count > 0 {
                a(OK, 0.13)
            } else {
                white(0.05)
            },
        ));

    /* ---------- 存储卡（来自注册表 EstimatedSize 等真实字段） ---------- */
    let mut bar = row().w_full().h(6.0).gap(3.0);
    for key in ["game", "media", "dev", "design", "system"] {
        let mb = dock.category_size_mb(key);
        if mb > 0 {
            bar = bar.child(
                el().h(6.0)
                    .grow(mb as f32)
                    .radius(3.0)
                    .fill(hex(category_color(key))),
            );
        }
    }

    let unknown = dock.size_unknown_count();
    let right_micro = if unknown > 0 {
        format!("{unknown} 个大小未知")
    } else {
        "大小均已知".to_string()
    };

    let storage = col()
        .padding(14.0)
        .gap(0.0)
        .radius(16.0)
        .fill(white(0.04))
        .border(1.0, white(0.08))
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .child(text("应用占用").font(T_STORAGE_LABEL).color(hex(MUTED)))
                .child(
                    text(dock.total_size_label())
                        .font(T_STORAGE_VALUE)
                        .color(hex(TEXT)),
                ),
        )
        .child(bar.mt(12.0).mb(10.0))
        .child(
            row()
                .w_full()
                .justify_between()
                .child(micro(format!("{} 个软件", dock.active_count()), hex(MUTED)))
                .child(micro(right_micro, hex(MUTED))),
        );

    /* ---------- 扫描状态 ---------- */
    let (dot_color, note) = if dock.scanning {
        (
            accent,
            if dock.items.is_empty() {
                "正在扫描本机软件…".to_string()
            } else {
                format!("正在重新扫描… 当前 {} 个软件", dock.active_count())
            },
        )
    } else {
        (
            if dock.last_error.is_some() && dock.items.is_empty() {
                hex(WARN)
            } else {
                hex(OK)
            },
            format!(
                "上次扫描：{} · {} 个软件",
                dock.last_scan_label(),
                dock.active_count()
            ),
        )
    };

    let scan_note = row()
        .gap(7.0)
        .items_center()
        .mt(10.0)
        .px(6.0)
        .child(dot(dot_color, 6.0))
        .child(micro(note, hex(MUTED)));

    col()
        .key("sidebar")
        .w(248.0)
        .h_full()
        .min_h(0.0)
        .pt(20.0)
        .pb(16.0)
        .pl(18.0)
        .pr(14.0)
        .gap(3.0)
        .fill(hex(SIDEBAR))
        .border_sides([0.0, 1.0, 0.0, 0.0], white(0.05))
        .child(label("软件分类"))
        .child(categories)
        .child(label("快捷筛选").mt(17.0))
        .child(col().gap(3.0).child(updates_item).child(running_item))
        .child(spacer())
        .child(storage)
        .child(scan_note)
}
