//! 左侧栏：软件分类、快捷筛选、存储占用与扫描状态。

use crate::i18n::text;
use appdock_core::{CATEGORIES, Scope, category_color};
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, Tx, col, el, icon, row, spacer};

use crate::AppState;
use crate::components::common::{accent_ink, dot, micro, selected_accent};
use crate::icons;
use crate::theme::*;

fn count_pill(count: usize, fg: Color, bg: Color) -> El {
    el().min_w(22.0)
        .h(20.0)
        .px(6.0)
        .radius(6.0)
        .fill(bg)
        .center()
        .child(text(count.to_string()).font(T_SIDE_COUNT).color(fg))
}

pub fn sidebar(s: &AppState) -> El {
    let dock = &s.dock;
    let (accent, _) = selected_accent(s);

    let label = |txt: &'static str| {
        text(txt)
            .font(T_SIDE_LABEL)
            .color(muted())
            .px(8.0)
            .pt(4.0)
            .pb(8.0)
    };

    /* ---------- 分类 ---------- */
    let mut categories = col().gap(2.0);
    for cat in CATEGORIES {
        let key = cat.key;
        let active = dock.scope_is_category(key);
        let count = dock.category_count(key);
        let fg = if active { foreground() } else { text2() };
        let item = el()
            .key(format!("cat-{key}"))
            .role("button")
            .label(cat.label)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .w_full()
            .h(36.0)
            .px(9.0)
            .gap(9.0)
            .center_y()
            .radius(9.0)
            .fill(if active {
                accent.alpha(0.11)
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(if active {
                accent.alpha(0.11)
            } else {
                overlay(0.045)
            })
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.set_category(key))
            .child(icon(icons::category_icon(key), 16.0).color(if active {
                accent_ink(accent)
            } else {
                muted()
            }))
            .child(text(cat.label).font(T_SIDE_ITEM).color(fg))
            .child(spacer())
            .child(count_pill(
                count,
                if active { accent_ink(accent) } else { muted() },
                if active {
                    accent.alpha(0.14)
                } else {
                    overlay(0.045)
                },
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
        .h(36.0)
        .px(9.0)
        .gap(9.0)
        .center_y()
        .radius(9.0)
        .fill(if up_active {
            accent.alpha(0.11)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if up_active {
            accent.alpha(0.11)
        } else {
            overlay(0.045)
        })
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.toggle_filter(Scope::Updates))
        .child(icon(&icons::UPDATES, 16.0).color(if up_active {
            accent_ink(accent)
        } else {
            muted()
        }))
        .child(text("可更新").font(T_SIDE_ITEM).color(if up_active {
            foreground()
        } else {
            text2()
        }))
        .child(spacer())
        .child(count_pill(
            up_count,
            if up_count > 0 { warn_soft() } else { muted() },
            if up_count > 0 {
                warn_a(0.12)
            } else {
                overlay(0.045)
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
        .h(36.0)
        .px(9.0)
        .gap(9.0)
        .center_y()
        .radius(9.0)
        .fill(if run_active {
            accent.alpha(0.11)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if run_active {
            accent.alpha(0.11)
        } else {
            overlay(0.045)
        })
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.toggle_filter(Scope::Running))
        .child(icon(&icons::ACTIVITY, 16.0).color(if run_active {
            accent_ink(accent)
        } else {
            muted()
        }))
        .child(text("运行中").font(T_SIDE_ITEM).color(if run_active {
            foreground()
        } else {
            text2()
        }))
        .child(spacer())
        .child(count_pill(
            run_count,
            if run_count > 0 { ok_soft() } else { muted() },
            if run_count > 0 {
                ok_a(0.11)
            } else {
                overlay(0.045)
            },
        ));

    /* ---------- 存储卡（来自注册表 EstimatedSize 等真实字段） ---------- */
    let mut bar = row().w_full().h(5.0).gap(2.0);
    for key in ["game", "media", "dev", "design", "system"] {
        let mb = dock.category_size_mb(key);
        if mb > 0 {
            bar = bar.child(
                el().h(5.0)
                    .grow(mb as f32)
                    .radius(2.5)
                    .fill(hex(category_color(key))),
            );
        }
    }

    let unknown = dock.size_unknown_count();
    let right_micro = if unknown > 0 {
        crate::i18n::trf("{} 个大小未知", &[&unknown.to_string()])
    } else {
        crate::i18n::tr("大小均已知")
    };

    let storage = col()
        .padding(12.0)
        .gap(0.0)
        .radius(12.0)
        .fill(panel_bg())
        .border(1.0, card_border())
        .shadow(4.0, 12.0, card_shadow_soft())
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    text("应用占用")
                        .font(TextStyle::new(11.0, 650.0))
                        .color(muted()),
                )
                .child(
                    text(dock.total_size_label())
                        .font(T_STORAGE_VALUE)
                        .color(foreground()),
                ),
        )
        .child(bar.mt(10.0).mb(8.0))
        .child(
            row()
                .w_full()
                .justify_between()
                .child(micro(
                    crate::i18n::trf("{} 个软件", &[&dock.active_count().to_string()]),
                    muted(),
                ))
                .child(micro(right_micro, muted())),
        );

    /* ---------- 扫描状态 ---------- */
    let (dot_color, note) = if dock.scanning {
        (
            accent,
            if dock.items.is_empty() {
                crate::i18n::tr("正在扫描本机软件…")
            } else {
                crate::i18n::trf(
                    "正在重新扫描… 当前 {} 个软件",
                    &[&dock.active_count().to_string()],
                )
            },
        )
    } else {
        let color = if dock.last_error.is_some() && dock.items.is_empty() {
            warn()
        } else {
            ok()
        };
        let last_scan = crate::i18n::tr(&dock.last_scan_label());
        let note = crate::i18n::trf(
            "上次扫描：{} · {} 个软件",
            &[&last_scan, &dock.active_count().to_string()],
        );
        (color, note)
    };

    let scan_note = row()
        .gap(6.0)
        .items_center()
        .mt(8.0)
        .px(6.0)
        .child(dot(dot_color, 6.0))
        .child(micro(note, muted()));

    col()
        .key("sidebar")
        .w(PAGE_SIDEBAR_W)
        .h_full()
        .min_h(0.0)
        .pt(PAGE_SIDEBAR_PAD_TOP)
        .pb(PAGE_SIDEBAR_PAD_BOTTOM)
        .pl(PAGE_SIDEBAR_PAD_X)
        .pr(PAGE_SIDEBAR_PAD_X)
        .gap(2.0)
        .fill(page_sidebar_bg())
        .border_sides([0.0, 1.0, 0.0, 0.0], overlay(0.06))
        .child(label("软件分类"))
        .child(categories)
        .child(label("快捷筛选").mt(14.0))
        .child(col().gap(2.0).child(updates_item).child(running_item))
        .child(spacer())
        .child(storage)
        .child(scan_note)
}
