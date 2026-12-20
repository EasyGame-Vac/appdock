//! 更新中心抽屉：待更新列表、单个/全部更新进度与本次已更新记录。

use appdock_core::AppItem;
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, ScrollSpec, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::art::art_layers;
use crate::components::common::selected_accent;
use crate::icons;
use crate::theme::*;

const DRAWER_W: f32 = 430.0;

pub fn drawer_backdrop() -> El {
    el().key("drawer-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(a(0x020408, 0.56))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.close_drawer())
}

pub fn drawer(s: &AppState) -> El {
    let dock = &s.dock;
    let (accent, accent2) = selected_accent(s);
    let pending = dock.updates();
    let idle = pending.iter().filter(|a| a.progress.is_none()).count();
    let updating = pending.len() - idle;

    /* ---------- 头部 ---------- */
    let close_btn = el()
        .key("drawer-close")
        .role("button")
        .label("关闭更新中心")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(38.0, 38.0)
        .radius(19.0)
        .fill(white(0.05))
        .border(1.0, white(0.08))
        .hover_fill(white(0.10))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.close_drawer())
        .child(icon(&icons::CLOSE, 17.0).color(hex(TEXT_2)));

    let header = row()
        .w_full()
        .pt(24.0)
        .px(24.0)
        .justify_between()
        .items_start()
        .gap(12.0)
        .child(
            col()
                .gap(7.0)
                .child(text("UPDATE CENTER").font(T_DRAWER_EYEBROW).color(accent))
                .child(text("更新中心").font(T_DRAWER_TITLE).color(hex(TEXT)))
                .child(
                    text(dock.updates_summary())
                        .font(T_DRAWER_SUB)
                        .color(hex(MUTED)),
                ),
        )
        .child(close_btn);

    /* ---------- 工具栏 ---------- */
    let all_btn = if idle > 0 {
        el().key("drawer-update-all")
            .role("button")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(40.0)
            .px(18.0)
            .radius(20.0)
            .gap(7.0)
            .center_y()
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(8.0, 24.0, accent.alpha(0.26))
            .hover_brightness(1.07)
            .press_scale(0.985)
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.update_all())
            .child(icon(&icons::DOWNLOAD, 15.0).color(hex(INK)))
            .child(
                text(format!("全部更新 ({idle})"))
                    .font(T_BTN)
                    .color(hex(INK)),
            )
    } else {
        let label = if updating > 0 {
            format!("正在更新 {updating} 个…")
        } else {
            "全部更新".to_string()
        };
        el().key("drawer-update-all")
            .h(40.0)
            .px(18.0)
            .radius(20.0)
            .gap(7.0)
            .center_y()
            .fill(white(0.06))
            .border(1.0, white(0.08))
            .opacity(0.55)
            .child(icon(&icons::DOWNLOAD, 15.0).color(hex(MUTED)))
            .child(text(label).font(T_BTN).color(hex(MUTED)))
    };

    let check_btn = el()
        .key("drawer-check-all")
        .role("button")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(40.0)
        .px(16.0)
        .radius(20.0)
        .center()
        .fill(white(0.06))
        .border(1.0, white(0.08))
        .hover_fill(white(0.10))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.check_all())
        .child(text("检查更新").font(T_BTN).color(hex(TEXT)));

    let toolbar = row()
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(12.0)
        .gap(8.0)
        .items_center()
        .child(all_btn)
        .child(check_btn);

    /* ---------- 列表 ---------- */
    let mut body = col().w_full().pl(24.0).pr(16.0).pt(4.0).pb(24.0).gap(10.0);

    if pending.is_empty() && dock.updated_log.is_empty() {
        body = body.child(
            col()
                .w_full()
                .py(48.0)
                .gap(8.0)
                .items_center()
                .child(
                    el().size(64.0, 64.0)
                        .radius(32.0)
                        .fill(a(OK, 0.12))
                        .center()
                        .child(icon(&icons::SHIELD, 28.0).color(hex(0x7ff0b0))),
                )
                .child(
                    text("所有软件都是最新版本")
                        .font(T_EMPTY_TITLE)
                        .color(hex(TEXT)),
                )
                .child(
                    text(format!(
                        "上次检查：刚刚 · 共 {} 个应用",
                        dock.active_count()
                    ))
                    .font(T_EMPTY_DESC)
                    .color(hex(MUTED)),
                ),
        );
    } else {
        for app in &pending {
            body = body.child(update_item(app, accent, accent2));
        }
        if !dock.updated_log.is_empty() {
            body = body.child(
                text("本次已更新")
                    .font(TextStyle::new(10.5, 800.0).tracking(1.6))
                    .color(hex(MUTED))
                    .px(6.0)
                    .pt(8.0)
                    .pb(2.0),
            );
            for entry in &dock.updated_log {
                body = body.child(
                    row()
                        .w_full()
                        .gap(10.0)
                        .items_center()
                        .padding(9.0)
                        .radius(12.0)
                        .fill(a(OK, 0.05))
                        .border(1.0, a(OK, 0.12))
                        .child(
                            el().size(24.0, 24.0)
                                .radius(12.0)
                                .fill(a(OK, 0.16))
                                .center()
                                .child(icon(&icons::CHECK, 13.0).color(hex(0x7ff0b0))),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(entry.name)
                                        .font(T_DONE_NAME)
                                        .color(hex(TEXT))
                                        .truncate(),
                                )
                                .child(
                                    text(format!("已更新至 v{}", entry.latest))
                                        .font(T_DONE_SUB)
                                        .color(hex(MUTED)),
                                ),
                        )
                        .child(text("刚刚").font(T_DONE_SUB).color(hex(MUTED))),
                );
            }
        }
    }

    let body_scroll = el()
        .key("drawer-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body);

    /* ---------- 底部说明 ---------- */
    let foot = row()
        .w_full()
        .px(24.0)
        .pt(14.0)
        .pb(18.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], white(0.08))
        .child(
            text("更新会在后台下载并安装 · 演示环境不会改动真实文件")
                .font(T_MICRO)
                .color(hex(MUTED))
                .wrap(),
        );

    col()
        .key("update-drawer")
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w(DRAWER_W)
        .h_full()
        .min_h(0.0)
        .fill(hex(DRAWER_BG))
        .linear_gradient(
            std::f32::consts::PI,
            [(0.0, hex(0x0c111a)), (1.0, hex(DRAWER_BG_DEEP))],
        )
        .border_sides([0.0, 0.0, 0.0, 1.0], white(0.10))
        .shadow(0.0, 48.0, black(0.55))
        .child(header)
        .child(toolbar)
        .child(body_scroll)
        .child(foot)
}

fn update_item(app: &AppItem, accent: Color, accent2: Color) -> El {
    let id = app.id;
    let prog = app.progress;
    let p = &app.art;

    let mut thumb = el()
        .size(68.0, 68.0)
        .radius(13.0)
        .clip_rounded(13.0)
        .fill(hex(p.bg2))
        .linear_gradient(
            2.2,
            [(0.0, hex(p.bg1)), (0.52, hex(p.bg2)), (1.0, hex(p.bg3))],
        );
    for layer in art_layers(app, 68.0, false) {
        thumb = thumb.child(layer);
    }
    thumb = thumb.child(
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .linear_gradient(
                std::f32::consts::PI,
                [(0.0, a(0x04060b, 0.0)), (1.0, a(0x04060b, 0.55))],
            ),
    );

    let ver_row = row()
        .items_center()
        .gap(5.0)
        .child(
            text(format!("v{}", app.version))
                .font(T_U_VER)
                .color(hex(MUTED)),
        )
        .child(icon(&icons::ARROW_RIGHT, 11.0).color(white(0.5)))
        .child(text(format!("v{}", app.latest)).font(T_U_VER).color(accent));

    let mut main = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(8.0)
                .child(text(app.name).font(T_U_NAME).color(hex(TEXT)).truncate())
                .child(text(app.update_size_label).font(T_U_SIZE).color(hex(MUTED))),
        )
        .child(ver_row.mt(4.0))
        .child(
            text(app.update_note)
                .font(T_U_NOTE)
                .color(hex(TEXT_2))
                .wrap()
                .max_lines(2)
                .mt(5.0),
        );

    if let Some(progress) = prog {
        let frac = (progress / 100.0).clamp(0.0, 1.0);
        main = main.child(
            el().w_full()
                .h(4.0)
                .radius(2.0)
                .fill(white(0.10))
                .mt(8.0)
                .child(
                    el().h(4.0)
                        .radius(2.0)
                        .w_frac(frac)
                        .fill(accent)
                        .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)]),
                ),
        );
    }

    let mut item = row()
        .key(format!("u-{}", id))
        .w_full()
        .padding(12.0)
        .gap(12.0)
        .items_center()
        .radius(16.0)
        .fill(white(0.04))
        .border(
            1.0,
            if prog.is_some() {
                accent.alpha(0.26)
            } else {
                white(0.08)
            },
        )
        .child(thumb)
        .child(main);

    if let Some(progress) = prog {
        item = item.child(
            el().min_w(48.0).center_y().child(
                text(format!("{}%", progress.floor() as i32))
                    .font(T_VER)
                    .color(accent),
            ),
        );
    } else {
        item = item.child(
            el().key(format!("u-btn-{id}"))
                .role("button")
                .label(format!("更新 {}", app.name))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(30.0)
                .px(13.0)
                .radius(15.0)
                .fill(accent)
                .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
                .hover_brightness(1.08)
                .press_scale(0.96)
                .center()
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.start_update(id))
                .child(text("更新").font(T_U_BTN).color(hex(INK))),
        );
    }

    item
}
