//! 更新中心弹窗：winget 可用更新列表、单个/全部更新进度与本次已更新记录。

use appdock_core::{AppItem, AppSource, UpdateInfo};
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, LoopSpec, ScrollSpec, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::art::art_layers;
use crate::components::common::accent_ink;
use crate::icons;
use crate::theme::*;

const UPDATE_MODAL_W: f32 = 680.0;
const UPDATE_MODAL_H: f32 = 620.0;

pub fn drawer_backdrop() -> El {
    el().key("drawer-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.62))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.close_drawer())
}

fn auto_check_switch(on: bool, accent: Color) -> El {
    let mut track = el()
        .w(40.0)
        .h(22.0)
        .radius(11.0)
        .padding(2.5)
        .items_center()
        .fill(if on { accent } else { overlay(0.18) })
        .border(1.0, if on { accent } else { overlay(0.10) });
    track = if on {
        track.justify_end()
    } else {
        track.justify_start()
    };
    track.child(
        el().size(17.0, 17.0)
            .radius(8.5)
            .fill(white(0.98))
            .shadow(2.0, 5.0, black(0.24)),
    )
}

pub fn drawer(s: &AppState, viewport: Viewport) -> El {
    let (dialog_w, dialog_h) = viewport.fit_dialog(UPDATE_MODAL_W, UPDATE_MODAL_H);
    let dock = &s.dock;
    let accent = crate::theme::accent();
    let accent2 = crate::theme::accent_2();
    let pending = dock.update_entries();
    let is_active = |winget_id: &str| dock.active_update.as_deref() == Some(winget_id);
    let idle = pending
        .iter()
        .filter(|a| !is_active(&a.winget_id) && !dock.is_queued(&a.winget_id))
        .count();
    let busy = pending.len() - idle;

    /* ---------- 头部 ---------- */
    let close_btn = el()
        .key("drawer-close")
        .role("button")
        .label("关闭更新中心")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(34.0, 34.0)
        .radius(9.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.09))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.close_drawer())
        .child(icon(&icons::CLOSE, 16.0).color(text2()));

    let header = row()
        .w_full()
        .pt(20.0)
        .px(22.0)
        .pb(6.0)
        .justify_between()
        .items_start()
        .gap(12.0)
        .child(
            col()
                .gap(4.0)
                .child(
                    text("UPDATE CENTER")
                        .font(T_DRAWER_EYEBROW)
                        .color(accent_ink(accent)),
                )
                .child(
                    text("更新中心")
                        .font(TextStyle::new(22.0, 750.0).tracking(-0.3))
                        .color(foreground()),
                )
                .child(
                    text(dock.updates_summary())
                        .font(T_DRAWER_SUB)
                        .color(muted())
                        .wrap()
                        .max_w(500.0),
                ),
        )
        .child(close_btn);

    /* ---------- 工具栏 ---------- */
    let all_btn = if idle > 0 {
        el().key("drawer-update-all")
            .role("button")
            .label(format!("全部更新，共 {idle} 项"))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(36.0)
            .px(12.0)
            .radius(9.0)
            .gap(6.0)
            .center()
            .fill(accent)
            .hover_brightness(1.06)
            .press_scale(0.985)
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.update_all())
            .child(icon(&icons::DOWNLOAD, 14.0).color(Color::WHITE))
            .child(text(format!("全部更新 ({idle})")).font(T_BTN).color(Color::WHITE))
    } else {
        let label = if busy > 0 {
            format!("正在更新 {busy} 项…")
        } else {
            "全部更新".to_string()
        };
        el().key("drawer-update-all")
            .h(36.0)
            .px(12.0)
            .radius(9.0)
            .gap(6.0)
            .center()
            .fill(overlay(0.04))
            .border(1.0, overlay(0.06))
            .opacity(0.55)
            .child(icon(&icons::DOWNLOAD, 14.0).color(muted()))
            .child(text(label).font(T_BTN).color(muted()))
    };

    let check_btn = if dock.updates_checking {
        el().key("drawer-check-all")
            .h(36.0)
            .px(12.0)
            .radius(9.0)
            .center()
            .gap(6.0)
            .fill(overlay(0.035))
            .border(1.0, overlay(0.06))
            .opacity(0.60)
            .child(
                icon(&icons::REFRESH, 13.0)
                    .color(muted())
                    .looping(LoopSpec::rotation(0.9).essential(true)),
            )
            .child(text("检查中…").font(T_BTN).color(muted()))
    } else {
        el().key("drawer-check-all")
            .role("button")
            .label("检查更新")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(36.0)
            .px(12.0)
            .radius(9.0)
            .center()
            .fill(overlay(0.04))
            .border(1.0, overlay(0.07))
            .hover_fill(overlay(0.08))
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.check_updates())
            .child(text("检查更新").font(T_BTN).color(foreground()))
    };

    let mut toolbar = row()
        .w_full()
        .px(22.0)
        .pt(14.0)
        .pb(10.0)
        .gap(8.0)
        .items_center()
        .child(all_btn)
        .child(check_btn);
    if dock.has_update_work() {
        toolbar = toolbar.child(
            el().key("drawer-stop-updates")
                .role("button")
                .label("停止更新并清空队列")
                .help("终止正在执行的 winget 更新并清空剩余队列")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(36.0)
                .px(12.0)
                .radius(9.0)
                .gap(6.0)
                .center()
                .fill(danger_a(0.14))
                .border(1.0, danger_a(0.34))
                .hover_fill(danger_a(0.22))
                .press_scale(0.985)
                .on_press(|s: &mut AppState, _tx: &mut Tx| {
                    s.dock.cancel_updates();
                })
                .child(icon(&icons::STOP, 13.0).color(danger_soft()))
                .child(text("停止更新").font(T_BTN).color(danger_soft())),
        );
    }

    /* ---------- 列表 ---------- */
    let mut body = col()
        .w_full()
        .shrink_by(0.0)
        .pl(22.0)
        .pr(14.0)
        .pt(4.0)
        .pb(22.0)
        .gap(8.0);

    if pending.is_empty() && dock.updated_log.is_empty() {
        let (ic, ic_color, title, desc): (&'static rune::Icon, Color, &'static str, String) =
            if dock.updates_checking {
                (
                    &icons::REFRESH,
                    accent,
                    "正在检查更新…",
                    "winget 正在查询本机已安装软件的可用更新。".into(),
                )
            } else if let Some(err) = &dock.updates_error {
                (
                    &icons::REFRESH,
                    danger_soft(),
                    "检查更新失败",
                    format!("{err}\n请点击上方「检查更新」重试。"),
                )
            } else if dock.updates_checked_at.is_none() {
                (
                    &icons::REFRESH,
                    accent,
                    "尚未检查更新",
                    "点击上方「检查更新」，通过 winget 查询可用更新。".into(),
                )
            } else {
                (
                    &icons::SHIELD,
                    ok_soft(),
                    "所有软件都是最新版本",
                    format!(
                        "上次检查：{} · 共 {} 个应用",
                        dock.last_check_label(),
                        dock.active_count()
                    ),
                )
            };
        body = body.child(
            col()
                .w_full()
                .py(48.0)
                .gap(8.0)
                .items_center()
                .child(
                    el().size(48.0, 48.0)
                        .radius(12.0)
                        .fill(ic_color.alpha(0.10))
                        .border(1.0, ic_color.alpha(0.16))
                        .center()
                        .child(icon(ic, 22.0).color(ic_color)),
                )
                .child(text(title).font(T_EMPTY_TITLE).color(foreground()))
                .child(
                    text(desc)
                        .font(T_EMPTY_DESC)
                        .color(muted())
                        .wrap()
                        .max_lines(4)
                        .max_w(420.0),
                ),
        );
    } else {
        for app in pending {
            let thumb_app;
            let art_app: &AppItem =
                if let Some(matched) = app.app_id.as_deref().and_then(|id| dock.app(id)) {
                    matched
                } else {
                    thumb_app = AppItem::new_base(
                        format!("winget-thumb-{}", app.winget_id),
                        app.name.clone(),
                        AppSource::Registry,
                    );
                    &thumb_app
                };
            body = body.child(update_item(
                s,
                app,
                art_app,
                accent,
                accent2,
                is_active(&app.winget_id),
                dock.is_queued(&app.winget_id),
                dock.clock as f32,
            ));
        }
        if !dock.updated_log.is_empty() {
            body = body.child(
                text("本次已更新")
                    .font(TextStyle::new(10.5, 800.0).tracking(1.6))
                    .color(muted())
                    .px(6.0)
                    .pt(8.0)
                    .pb(2.0),
            );
            for entry in &dock.updated_log {
                body = body.child(
                    row()
                        .key(format!("updated-{}-{}", entry.name, entry.latest))
                        .w_full()
                        .gap(10.0)
                        .items_center()
                        .padding(9.0)
                        .radius(10.0)
                        .fill(ok_a(0.05))
                        .border(1.0, ok_a(0.12))
                        .sequence(toast_in_sequence())
                        .child(
                            el().size(24.0, 24.0)
                                .radius(7.0)
                                .fill(ok_a(0.14))
                                .center()
                                .child(icon(&icons::CHECK, 12.0).color(ok_soft())),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(entry.name.clone())
                                        .font(T_DONE_NAME)
                                        .color(foreground())
                                        .truncate(),
                                )
                                .child(
                                    text(format!("已更新至 v{}", entry.latest))
                                        .font(T_DONE_SUB)
                                        .color(muted()),
                                ),
                        )
                        .child(text("刚刚").font(T_DONE_SUB).color(muted())),
                );
            }
        }
    }

    let body_scroll = col()
        .key("drawer-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body);

    /* ---------- 底部：自动检查开关与说明 ---------- */
    let auto_check = s.prefs.auto_check_updates;
    let foot = col()
        .w_full()
        .px(22.0)
        .pt(12.0)
        .pb(14.0)
        .gap(8.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], overlay(0.06))
        .child(
            el().key("update-auto-check")
                .role("switch")
                .label("自动检查更新")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w_full()
                .justify_between()
                .items_center()
                .gap(12.0)
                .on_press(|s: &mut AppState, _tx: &mut Tx| {
                    s.set_auto_check_updates(!s.prefs.auto_check_updates)
                })
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text("自动检查更新").font(T_SMALL).color(foreground()))
                        .child(
                            text("软件扫描完成后自动通过 winget 检查可用更新")
                                .font(T_MICRO)
                                .color(muted())
                                .truncate(),
                        ),
                )
                .child(auto_check_switch(auto_check, accent)),
        )
        .child(
            text(
                "更新由 winget 执行（winget upgrade），过程中可能弹出权限确认 · 完成后自动重新扫描",
            )
            .font(T_MICRO)
            .color(muted())
            .wrap(),
        );

    let dialog = col()
        .key("update-drawer")
        .role("dialog")
        .label("更新中心")
        .w(dialog_w)
        .h(dialog_h)
        .min_h(0.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .radius(20.0)
        .shadow(20.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .modal_tx(true, |s: &mut AppState, _tx: &mut Tx| s.dock.close_drawer())
        .on_escape(|s: &mut AppState, _tx: &mut Tx| s.dock.close_drawer())
        .child(header)
        .child(toolbar)
        .child(body_scroll)
        .child(foot);

    el().key("update-center-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(dialog)
}

#[allow(clippy::too_many_arguments)]
fn update_item(
    s: &AppState,
    app: &UpdateInfo,
    art_app: &AppItem,
    accent: Color,
    accent2: Color,
    active: bool,
    queued: bool,
    clock: f32,
) -> El {
    let id = app.winget_id.clone();
    let p = &art_app.art;

    let thumb = if let Some(pixels) = s.icon_pixels(art_app) {
        el().size(56.0, 56.0)
            .radius(12.0)
            .clip_rounded(12.0)
            .shadow(4.0, 12.0, black(0.24))
            .pixels(&pixels)
    } else {
        let mut thumb = el()
            .size(56.0, 56.0)
            .radius(12.0)
            .clip_rounded(12.0)
            .fill(hex(p.bg2))
            .linear_gradient(
                2.2,
                [(0.0, hex(p.bg1)), (0.52, hex(p.bg2)), (1.0, hex(p.bg3))],
            );
        for layer in art_layers(art_app, 56.0, false) {
            thumb = thumb.child(layer);
        }
        thumb.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    std::f32::consts::PI,
                    [(0.0, a(0x04060b, 0.0)), (1.0, a(0x04060b, 0.55))],
                ),
        )
    };

    let ver_row = row()
        .items_center()
        .gap(5.0)
        .child(text(app.current_label()).font(T_U_VER).color(muted()))
        .child(icon(&icons::ARROW_RIGHT, 11.0).color(overlay(0.5)))
        .child(
            text(app.available_label())
                .font(T_U_VER)
                .color(accent_ink(accent)),
        );

    let mut main = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            text(app.name.clone())
                .font(T_U_NAME)
                .color(foreground())
                .truncate(),
        )
        .child(ver_row.mt(4.0))
        .child(
            text(format!("{} · {}", app.source, app.winget_id))
                .font(T_U_NOTE)
                .color(muted())
                .wrap()
                .max_lines(1)
                .mt(4.0),
        );
    if let Some(err) = &app.error {
        main = main.child(
            text(format!("更新失败：{err}"))
                .font(T_U_NOTE)
                .color(danger_soft())
                .wrap()
                .max_lines(2)
                .mt(3.0),
        );
    }

    if active {
        let sweep = 0.16 + 0.68 * ((clock * 0.9) % 1.0);
        main = main.child(
            el().w_full()
                .h(4.0)
                .radius(2.0)
                .fill(overlay(0.10))
                .mt(8.0)
                .child(
                    el().h(4.0)
                        .radius(2.0)
                        .w_frac(sweep.clamp(0.0, 1.0))
                        .fill(accent)
                        .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)]),
                ),
        );
    }

    let mut item = row()
        .key(format!("u-{id}"))
        .w_full()
        .padding(11.0)
        .gap(11.0)
        .items_center()
        .radius(12.0)
        .fill(panel_muted_bg())
        .border(
            1.0,
            if active {
                accent.alpha(0.26)
            } else if queued {
                accent.alpha(0.14)
            } else {
                card_border()
            },
        )
        .child(thumb)
        .child(main);

    if active {
        item = item
            .child(
                el().min_w(46.0)
                    .center_y()
                    .child(text("更新中…").font(T_VER).color(accent_ink(accent))),
            )
            .child(
                el().key(format!("u-stop-{id}"))
                    .role("button")
                    .label(format!("停止更新 {}", app.name))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(30.0)
                    .px(11.0)
                    .radius(8.0)
                    .center()
                    .fill(danger_a(0.14))
                    .border(1.0, danger_a(0.32))
                    .hover_fill(danger_a(0.22))
                    .press_scale(0.96)
                    .on_press(|s: &mut AppState, _tx: &mut Tx| {
                        s.dock.cancel_updates();
                    })
                    .child(text("停止").font(T_U_BTN).color(danger_soft())),
            );
    } else if queued {
        let queued_id = app.winget_id.clone();
        item = item
            .child(
                el().min_w(46.0)
                    .center_y()
                    .child(text("排队中").font(T_VER).color(muted())),
            )
            .child(
                el().key(format!("u-dequeue-{id}"))
                    .role("button")
                    .label(format!("取消排队 {}", app.name))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(30.0)
                    .px(11.0)
                    .radius(8.0)
                    .center()
                    .fill(overlay(0.05))
                    .border(1.0, overlay(0.09))
                    .hover_fill(overlay(0.10))
                    .press_scale(0.96)
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.dock.cancel_queued_update(&queued_id);
                    })
                    .child(text("取消").font(T_U_BTN).color(text2())),
            );
    } else {
        let start_id = app.winget_id.clone();
        item = item.child(
            el().key(format!("u-btn-{id}"))
                .role("button")
                .label(format!("更新 {}", app.name))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(30.0)
                .px(12.0)
                .radius(8.0)
                .fill(accent)
                .hover_brightness(1.07)
                .press_scale(0.96)
                .center()
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.start_update(&start_id))
                .child(text("更新").font(T_U_BTN).color(Color::WHITE)),
        );
    }

    item
}
