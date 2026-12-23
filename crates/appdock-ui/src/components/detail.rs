//! 独立软件详情页：点击软件库 / 控制台里的软件后打开，包含完整信息与全部操作。

use crate::i18n::text;
use std::f32::consts::{FRAC_PI_2, PI};

use appdock_core::category_label;
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, Icon, LoopSpec, ScrollSpec, Tx, col, el, icon, row};

use crate::AppState;
use crate::art::{app_icon_tile, cover_layers};
use crate::components::common::{accent_ink, dot, selected_accent};
use crate::icons;
use crate::theme::*;

const T_DETAIL_CTA: TextStyle = TextStyle::new(14.0, 700.0).tracking(0.1);
const T_DETAIL_CTA_SUB: TextStyle = TextStyle::new(11.0, 600.0);

fn version_chip(label: String, fg: Color, bg: Color, border: Color) -> El {
    el().h(22.0)
        .px(8.0)
        .radius(6.0)
        .fill(bg)
        .border(1.0, border)
        .center()
        .child(text(label).font(T_VER).color(fg))
}

fn tag(label: String) -> El {
    el().h(23.0)
        .px(8.0)
        .radius(6.0)
        .fill(white(0.06))
        .border(1.0, white(0.10))
        .center()
        .child(text(label).font(T_TAG).color(white(0.86)))
}

fn secondary_button(
    key: impl Into<String>,
    ic: &'static Icon,
    label: impl Into<String>,
    enabled: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    let key: String = key.into();
    let label: String = label.into();
    let base = el().key(key)
        .h(36.0)
        .px(12.0)
        .radius(9.0)
        .gap(6.0)
        .center_y()
        .fill(overlay(0.04))
        .border(1.0, overlay(0.07))
        .child(icon(ic, 14.0).color(if enabled { text2() } else { muted() }))
        .child(
            text(label.clone())
                .font(T_BTN)
                .color(if enabled { foreground() } else { muted() }),
        );
    if enabled {
        base.role("button")
            .label(label.clone())
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .hover_fill(overlay(0.08))
            .press_scale(0.97)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| action(s))
    } else {
        base.opacity(0.42)
    }
}

fn info_row(label: &'static str, value: String) -> El {
    row()
        .w_full()
        .justify_between()
        .items_start()
        .gap(16.0)
        .child(
            text(label)
                .font(T_SMALL)
                .color(muted())
                .w(78.0)
                .shrink_by(0.0),
        )
        .child(
            text(value)
                .font(T_BTN)
                .color(foreground())
                .wrap()
                .min_w(0.0)
                .grow(1.0),
        )
}

pub fn detail_page(s: &AppState, id: &str) -> El {
    let dock = &s.dock;
    let Some(app) = dock.app(id) else {
        return col()
            .key("detail-missing")
            .w_full()
            .grow(1.0)
            .center()
            .child(
                secondary_button("detail-missing-back", &icons::ARROW_LEFT, "返回", true, |s| {
                    s.close_detail();
                }),
            );
    };

    let app_id = app.id.clone();
    let (accent, accent2) = selected_accent(s);
    let p = &app.art;
    let updating = dock.is_app_upgrading(&app.id);
    let queued = dock.is_app_queued(&app.id);
    let uninstalling = dock.is_uninstalling(&app.id);
    let running = dock.is_running(&app.id);
    let launching = dock.launching.as_deref() == Some(app.id.as_str());
    let can_launch = app.can_launch();
    let update = dock.update_for_app(&app.id).cloned();
    let checking = dock.updates_checking;
    let has_uninstall = app.has_uninstall();
    let open_dir = app.open_dir();
    let on_desktop = s.console.app_on_desktop(&app.id);

    /* ---------- 返回栏 ---------- */
    let back_btn = el().key("detail-back")
        .role("button")
        .label("返回")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(34.0)
        .px(11.0)
        .radius(9.0)
        .gap(6.0)
        .center_y()
        .fill(overlay(0.04))
        .border(1.0, overlay(0.07))
        .hover_fill(overlay(0.08))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_detail())
        .child(icon(&icons::ARROW_LEFT, 15.0).color(text2()))
        .child(text("返回").font(T_BTN).color(foreground()));

    let crumb = row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(12.0)
        .child(back_btn)
        .child(
            text(format!(
                "软件详情 · {}",
                category_label(app.category)
            ))
            .font(T_SMALL)
            .color(muted()),
        );

    /* ---------- 主视觉横幅 ---------- */
    let (state_label, state_color) = if uninstalling {
        ("正在卸载", hex(ART_WARN_SOFT))
    } else if updating || queued {
        ("正在更新", hex(ART_WARN_SOFT))
    } else if launching {
        ("启动中", hex(ART_WARN_SOFT))
    } else if running {
        ("运行中", hex(ART_OK_SOFT))
    } else if update.is_some() {
        ("可更新", hex(ART_WARN_SOFT))
    } else {
        ("已安装", hex(ART_OK_SOFT))
    };

    let head = row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(8.0)
        .child(
            el().h(24.0)
                .px(9.0)
                .radius(6.0)
                .fill(a(0x060a11, 0.45))
                .border(1.0, white(0.14))
                .center()
                .child(
                    text(category_label(app.category))
                        .font(T_CATEGORY_TAG)
                        .color(white(0.88)),
                ),
        )
        .child(
            row()
                .h(25.0)
                .px(4.0)
                .gap(7.0)
                .items_center()
                .child(dot(state_color, 7.0))
                .child(text(state_label).font(T_NOTE).color(state_color)),
        );

    let publisher = if app.publisher.trim().is_empty() {
        format!("来源：{} · 发布者未记录", app.source.label())
    } else {
        format!("{} · {}", app.source.label(), app.publisher.trim())
    };

    let mut version_line = row()
        .items_center()
        .gap(7.0)
        .child(version_chip(
            app.version_label(),
            white(0.88),
            white(0.09),
            white(0.10),
        ));
    if let Some(u) = &update {
        version_line = version_line
            .child(icon(&icons::ARROW_RIGHT, 12.0).color(white(0.45)))
            .child(
                el().h(22.0)
                    .px(8.0)
                    .radius(6.0)
                    .fill(accent)
                    .linear_gradient(0.7, [(0.0, accent), (1.0, accent2)])
                    .center()
                    .child(text(u.available_label()).font(T_VER).color(Color::WHITE)),
            )
            .child(
                text(if updating {
                    "winget 更新中"
                } else if queued {
                    "排队更新中"
                } else {
                    "winget 可更新"
                })
                .font(T_NOTE)
                .color(hex(ART_WARN_SOFT)),
            );
    }

    let date_tag = if app.install_date.trim().is_empty() {
        "安装日期未知".to_string()
    } else {
        format!("安装于 {}", app.date_label())
    };
    let size_tag = match app.size_mb {
        Some(mb) if mb > 0 => format!("占用 {}", app.size_label()),
        _ => "大小未知".to_string(),
    };
    let tags = row()
        .w_full()
        .flex_wrap()
        .gap(6.0)
        .child(tag(date_tag))
        .child(tag(size_tag))
        .child(tag(if can_launch {
            "可启动".to_string()
        } else {
            "无启动入口".to_string()
        }))
        .child(tag(if has_uninstall {
            "可卸载".to_string()
        } else {
            "无卸载命令".to_string()
        }));

    let stage = el().padding(8.0)
        .radius(22.0)
        .fill(white(0.05))
        .border(1.0, white(0.10))
        .child(app_icon_tile(s, app, 74.0, 19.0, 36.0));

    let title = text(app.name.clone())
        .font(TextStyle::new(28.0, 800.0).tracking(-0.4))
        .color(hex(ART_TEXT))
        .wrap()
        .max_lines(2)
        .text_shadow(0.0, 3.0, 18.0, black(0.40));

    let info_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .child(title)
        .child(
            text(publisher)
                .font(T_SMALL)
                .color(white(0.60))
                .wrap()
                .max_lines(1),
        )
        .child(version_line)
        .child(tags);

    let hero = col()
        .key("detail-hero")
        .w_full()
        .radius(20.0)
        .clip_rounded(20.0)
        .fill(hex(p.bg2))
        .linear_gradient(
            2.2,
            [(0.0, hex(p.bg1)), (0.5, hex(p.bg2)), (1.0, hex(p.bg3))],
        )
        .border(1.0, white(0.12))
        .shadow(10.0, 28.0, black(0.26))
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    FRAC_PI_2,
                    [
                        (0.0, a(0x04070c, 0.30)),
                        (0.35, a(0x04070c, 0.0)),
                        (0.70, a(0x04070c, 0.0)),
                        (1.0, a(0x03060b, 0.58)),
                    ],
                ),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    PI,
                    [
                        (0.0, a(0x04070c, 0.26)),
                        (0.45, a(0x04070c, 0.0)),
                        (1.0, a(0x04070c, 0.28)),
                    ],
                ),
        );

    let mut hero = hero;
    for layer in cover_layers(s, app, 240.0, true) {
        hero = hero.child(layer);
    }
    hero = hero
        .child(
            col().w_full().padding(24.0).gap(16.0).child(head).child(
                row()
                    .w_full()
                    .gap(20.0)
                    .items_center()
                    .child(stage)
                    .child(info_col),
            ),
        )
        .child(
            row().w_full().px(24.0).pb(20.0).child(
                text(app.summary())
                    .font(TextStyle::new(12.5, 400.0).lh(19.0))
                    .color(white(0.70))
                    .wrap()
                    .max_lines(3),
            ),
        );

    /* ---------- 更新提示 ---------- */
    let mut update_card: Option<El> = None;
    if let Some(u) = &update {
        let info_text = if updating {
            "winget 正在更新…"
        } else if queued {
            "排队更新中…"
        } else {
            "winget 可更新"
        };
        update_card = Some(
            row()
                .key("detail-update-card")
                .w_full()
                .justify_between()
                .items_center()
                .gap(10.0)
                .padding(14.0)
                .radius(12.0)
                .fill(warn_a(0.08))
                .border(1.0, warn_a(0.26))
                .child(
                    col()
                        .gap(4.0)
                        .child(text(info_text).font(T_BADGE).color(warn_soft()))
                        .child(
                            row()
                                .items_center()
                                .gap(6.0)
                                .child(text(u.current_label()).font(T_VER).color(muted()))
                                .child(icon(&icons::ARROW_RIGHT, 10.0).color(muted()))
                                .child(
                                    text(u.available_label())
                                        .font(T_VER)
                                        .color(foreground()),
                                ),
                        ),
                )
                .child(
                    el().key("detail-open-updates")
                        .role("button")
                        .label("打开更新中心")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(30.0)
                        .px(11.0)
                        .radius(8.0)
                        .fill(overlay(0.045))
                        .border(1.0, overlay(0.075))
                        .hover_fill(overlay(0.08))
                        .center()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_update_center())
                        .child(text("更新中心").font(T_BTN).color(foreground())),
                ),
        );
    }

    /* ---------- 主操作按钮 ---------- */
    let cta_base = || {
        el().key("detail-primary")
            .h(46.0)
            .px(18.0)
            .radius(12.0)
            .gap(7.0)
            .items_center()
            .justify_center()
    };

    let cta = if uninstalling {
        cta_base()
            .label("正在卸载")
            .fill(overlay(0.05))
            .border(1.0, a(ART_WARN, 0.32))
            .child(icon(&icons::TRASH, 17.0).color(warn_soft()))
            .child(text("正在卸载…").font(T_DETAIL_CTA).color(warn_soft()))
    } else if updating {
        let sweep = 0.14 + 0.68 * (((s.dock.clock as f32) * 0.9) % 1.0);
        cta_base()
            .role("button")
            .label("停止更新队列")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut AppState, _tx: &mut Tx| {
                s.dock.cancel_updates();
            })
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(12.0, 30.0, accent.alpha(0.30))
            .child(
                el().pin(Some(0.0), Some(0.0), None, Some(0.0))
                    .w_frac(sweep.clamp(0.0, 1.0))
                    .radius(12.0)
                    .fill(white(0.28)),
            )
            .child(icon(&icons::STOP, 17.0).color(Color::WHITE))
            .child(text("更新中 · 点击停止").font(T_DETAIL_CTA).color(Color::WHITE))
    } else if queued {
        let queued_id = app_id.clone();
        cta_base()
            .role("button")
            .label("取消排队")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                if let Some(u) = s.dock.update_for_app(&queued_id) {
                    let wid = u.winget_id.clone();
                    s.dock.cancel_queued_update(&wid);
                }
            })
            .fill(overlay(0.05))
            .border(1.0, overlay(0.08))
            .hover_fill(overlay(0.09))
            .child(icon(&icons::CLOSE, 17.0).color(muted()))
            .child(text("排队中 · 点击取消").font(T_DETAIL_CTA).color(muted()))
    } else if launching {
        cta_base()
            .label("启动中")
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(12.0, 30.0, accent.alpha(0.30))
            .child(
                icon(&icons::REFRESH, 17.0)
                    .color(Color::WHITE)
                    .looping(LoopSpec::rotation(0.9).essential(true)),
            )
            .child(text("启动中…").font(T_DETAIL_CTA).color(Color::WHITE))
    } else if running {
        let stop_id = app_id.clone();
        cta_base()
            .label("结束运行")
            .role("button")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .fill(ok_a(0.10))
            .border(1.0, ok_a(0.34))
            .hover_fill(ok_a(0.18))
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.stop_app(&stop_id))
            .child(icon(&icons::STOP, 17.0).color(ok_soft()))
            .child(text("结束运行").font(T_DETAIL_CTA).color(ok_soft()))
    } else if let Some(u) = &update {
        let wid = u.winget_id.clone();
        cta_base()
            .label(format!("更新至 {}", u.available_label()))
            .role("button")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(12.0, 30.0, accent.alpha(0.30))
            .hover_brightness(1.06)
            .press_scale(0.985)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.start_update(&wid))
            .child(icon(&icons::DOWNLOAD, 17.0).color(Color::WHITE))
            .child(text("更新").font(T_DETAIL_CTA).color(Color::WHITE))
            .child(
                text(format!("v{} · winget", u.available))
                    .font(T_DETAIL_CTA_SUB)
                    .color(white(0.78)),
            )
    } else if can_launch {
        let launch_id = app_id.clone();
        cta_base()
            .label(format!("启动 {}", app.name))
            .role("button")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(12.0, 30.0, accent.alpha(0.30))
            .hover_brightness(1.06)
            .press_scale(0.985)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.launch(&launch_id))
            .child(icon(&icons::PLAY, 17.0).color(Color::WHITE))
            .child(text("启动").font(T_DETAIL_CTA).color(Color::WHITE))
    } else {
        cta_base()
            .label("无启动入口")
            .fill(overlay(0.05))
            .border(1.0, overlay(0.08))
            .child(icon(&icons::PLAY, 17.0).color(muted()))
            .child(text("无启动入口").font(T_DETAIL_CTA).color(muted()))
    };

    let check_btn = secondary_button(
        "detail-check",
        &icons::REFRESH,
        if checking { "检查中…" } else { "检查更新" },
        !checking,
        |s| s.dock.check_updates(),
    );

    let folder_id = app_id.clone();
    let folder_btn = secondary_button(
        "detail-folder",
        &icons::FOLDER,
        "打开目录",
        open_dir.is_some(),
        move |s| s.dock.open_folder(&folder_id),
    );

    let uninstall_id = app_id.clone();
    let uninstall_btn = secondary_button(
        "detail-uninstall",
        &icons::TRASH,
        "卸载",
        has_uninstall && !updating && !queued && !uninstalling,
        move |s| s.dock.open_modal(&uninstall_id),
    );

    let mut actions = row()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(8.0)
        .child(cta);

    if update.is_some() && !updating && !queued && !uninstalling && !running && can_launch {
        let direct_id = app_id.clone();
        actions = actions.child(secondary_button(
            "detail-direct",
            &icons::PLAY,
            "直接启动",
            true,
            move |s| s.dock.launch(&direct_id),
        ));
    }
    actions = actions.child(check_btn).child(folder_btn).child(uninstall_btn);

    let pin_id = app_id.clone();
    let pin_btn = if on_desktop {
        el().key("detail-pin")
            .role("button")
            .label("从桌面移除")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(36.0)
            .px(12.0)
            .radius(9.0)
            .gap(6.0)
            .center_y()
            .fill(accent.alpha(0.12))
            .border(1.0, accent.alpha(0.32))
            .hover_fill(accent.alpha(0.18))
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                s.console_toggle_desktop_app(&pin_id)
            })
            .child(icon(&icons::PIN, 14.0).color(accent_ink(accent)))
            .child(
                text("已在桌面（点击移除）")
                    .font(T_BTN)
                    .color(accent_ink(accent)),
            )
    } else {
        secondary_button("detail-pin", &icons::PIN, "添加到桌面", true, move |s| {
            s.console_toggle_desktop_app(&pin_id)
        })
    };
    actions = actions.child(pin_btn);

    let dock_pin_id = app_id.clone();
    let dock_pinned = s.console.is_pinned(&app_id);
    let dock_full = !dock_pinned && s.console_dock_pinned_count() >= 4;
    let dock_label = if dock_full {
        "Dock 已满（最多 4 个）".to_string()
    } else if dock_pinned {
        "从 Dock 取消固定".to_string()
    } else {
        "固定到 Dock".to_string()
    };
    let dock_btn = secondary_button(
        "detail-dock-pin",
        &icons::PIN,
        dock_label,
        dock_pinned || !dock_full,
        move |s| {
            let _ = s.console_toggle_dock_pin(&dock_pin_id);
        },
    );
    actions = actions.child(dock_btn);

    /* ---------- 详细信息 ---------- */
    let install_dir = if app.install_dir.trim().is_empty() {
        "未记录".to_string()
    } else {
        app.install_dir.clone()
    };
    let uninstall_cmd = app
        .uninstall_command()
        .map(str::to_string)
        .unwrap_or_else(|| "未提供卸载命令".to_string());

    let details = col()
        .key("detail-info")
        .w_full()
        .padding(18.0)
        .gap(11.0)
        .radius(12.0)
        .fill(panel_bg())
        .border(1.0, card_border())
        .shadow(6.0, 20.0, card_shadow())
        .child(
            text("详细信息")
                .font(TextStyle::new(13.5, 700.0))
                .color(foreground()),
        )
        .child(info_row(
            "发布者",
            if app.publisher.trim().is_empty() {
                "未记录".into()
            } else {
                app.publisher.trim().to_string()
            },
        ))
        .child(info_row("版本", app.version_label()))
        .child(info_row("分类", category_label(app.category).to_string()))
        .child(info_row("软件来源", app.source.label().to_string()))
        .child(info_row("安装日期", app.date_label()))
        .child(info_row("占用空间", app.size_label()))
        .child(info_row("安装目录", install_dir))
        .child(info_row("卸载命令", uninstall_cmd));

    /* ---------- 组装 ---------- */
    let shell = col()
        .key("detail-shell")
        .w_full()
        .max_w(960.0)
        .gap(16.0)
        .child(crumb)
        .child(hero);
    let mut shell = shell;
    if let Some(card) = update_card {
        shell = shell.child(card);
    }
    shell = shell.child(actions).child(details);

    row()
        .key("detail-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .justify_center()
        .transition(rise_transition())
        .child(
            col()
                .key("detail-content")
                .w_full()
                .shrink_by(0.0)
                .px(28.0)
                .pt(20.0)
                .pb(34.0)
                .items_center()
                .child(shell),
        )
}

/// 控制台 App 详情弹窗的遮罩：点击关闭弹窗并回到控制台。
pub fn detail_modal_backdrop() -> El {
    el().key("detail-modal-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.66))
        .transition(backdrop_fade())
        .on_press(|s: &mut AppState, tx: &mut Tx| s.close_detail_modal(tx))
}

/// 覆盖在控制台之上的独立软件详情弹窗（不切换页面、不显示软件库侧栏）。
pub fn detail_modal(s: &AppState, id: &str, viewport: Viewport) -> El {
    let (card_w, card_h) = viewport.fit_dialog(940.0, 760.0);
    row()
        .key("detail-modal-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(
            col()
                .key("detail-modal-card")
                .w(card_w)
                .h(card_h)
                .min_h(0.0)
                .radius(20.0)
                .clip_rounded(20.0)
                .fill(modal_bg())
                .border(1.0, overlay(0.14))
                .shadow(22.0, 64.0, black(0.48))
                .modal_tx(true, AppState::close_detail_modal)
                .on_escape(AppState::close_detail_modal)
                .child(detail_page(s, id)),
        )
}
