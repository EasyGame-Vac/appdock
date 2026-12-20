//! Hero：右侧站台大屏。竖向展示当前选中应用的主视觉、真实信息与操作区。

use std::f32::consts::{FRAC_PI_2, PI};

use appdock_core::category_label;
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, Tx, col, el, icon, row, spacer, text};

use crate::AppState;
use crate::art::app_icon_tile;
use crate::components::common::{
    accent_ghost_button, dot, ghost_button, ghost_disabled, selected_accent,
};
use crate::icons;
use crate::theme::*;

fn version_chip(label: String, fg: Color, bg: Color, border: Color) -> El {
    el().h(22.0)
        .px(8.0)
        .radius(7.0)
        .fill(bg)
        .border(1.0, border)
        .center()
        .child(text(label).font(T_VER).color(fg))
}

fn tag(label: String) -> El {
    el().h(23.0)
        .px(9.0)
        .radius(11.5)
        .fill(white(0.06))
        .border(1.0, white(0.10))
        .center()
        .child(text(label).font(T_TAG).color(white(0.86)))
}

fn stat(label: &'static str, value: String) -> El {
    col()
        .gap(3.0)
        .child(text(label).font(T_STAT_LABEL).color(white(0.50)))
        .child(text(value).font(T_STAT_VALUE).color(hex(ART_TEXT)))
}

fn hero_placeholder(s: &AppState) -> El {
    let dock = &s.dock;
    let (title, subtitle) = if dock.scanning {
        (
            "正在扫描本机软件…",
            "读取注册表卸载项、开始菜单快捷方式与 Store 应用。".to_string(),
        )
    } else if let Some(err) = &dock.last_error {
        (
            "扫描本机软件失败",
            format!("{err}。点击右上角「扫描软件」重试。"),
        )
    } else {
        (
            "还没有可展示的软件",
            "点击右上角「扫描软件」重新读取本机已安装的软件。".to_string(),
        )
    };
    col()
        .key("hero")
        .w_full()
        .h_full()
        .min_h(0.0)
        .radius(28.0)
        .fill(hex(0x0a0f18))
        .linear_gradient(FRAC_PI_2, [(0.0, hex(0x0d141f)), (1.0, hex(0x080b12))])
        .border(1.0, white(0.12))
        .center()
        .gap(10.0)
        .child(text(title).font(T_SECTION).color(hex(ART_TEXT)))
        .child(
            text(subtitle)
                .font(T_SMALL)
                .color(hex(ART_MUTED))
                .align(Align::Center)
                .wrap()
                .max_w(300.0),
        )
}

pub fn hero(s: &AppState) -> El {
    let dock = &s.dock;
    let Some(app) = dock.selected_app() else {
        return hero_placeholder(s);
    };

    let id = app.id.clone();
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

    /* ---------- 背景层 ---------- */
    let mut hero = col()
        .key("hero")
        .w_full()
        .h_full()
        .min_h(0.0)
        .radius(28.0)
        .clip_rounded(28.0)
        .fill(hex(p.bg2))
        .linear_gradient(
            2.2,
            [(0.0, hex(p.bg1)), (0.5, hex(p.bg2)), (1.0, hex(p.bg3))],
        )
        .border(1.0, white(0.12))
        .shadow(16.0, 42.0, black(0.38));

    // 顶部微亮 + 底部压暗，保证文字与操作区可读
    hero = hero
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    FRAC_PI_2,
                    [
                        (0.0, a(0x04070c, 0.36)),
                        (0.35, a(0x04070c, 0.0)),
                        (0.70, a(0x04070c, 0.0)),
                        (1.0, a(0x03060b, 0.62)),
                    ],
                ),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    PI,
                    [
                        (0.0, a(0x04070c, 0.30)),
                        (0.45, a(0x04070c, 0.0)),
                        (1.0, a(0x04070c, 0.34)),
                    ],
                ),
        );

    /* ---------- 顶部：分类与状态 ---------- */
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
            el().h(25.0)
                .px(11.0)
                .radius(13.0)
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

    /* ---------- 大图标舞台 ---------- */
    let stage = el()
        .size(164.0, 164.0)
        .radius(82.0)
        .fill(accent.alpha(0.10))
        .border(1.0, accent.alpha(0.16))
        .center()
        .child(
            el().padding(12.0)
                .radius(40.0)
                .fill(white(0.05))
                .border(1.0, white(0.10))
                .center()
                .child(app_icon_tile(s, app, 112.0, 30.0, 56.0)),
        );

    /* ---------- 标题与版本 ---------- */
    let title = text(app.name.clone())
        .font(TextStyle::new(28.0, 800.0).tracking(-0.4))
        .color(hex(ART_TEXT))
        .align(Align::Center)
        .wrap()
        .max_lines(2)
        .max_w(368.0)
        .text_shadow(0.0, 3.0, 18.0, black(0.45));

    let publisher = if app.publisher.trim().is_empty() {
        format!("来源：{} · 发布者未记录", app.source.label())
    } else {
        format!("{} · {}", app.source.label(), app.publisher.trim())
    };
    let publisher_line = text(publisher)
        .font(T_SMALL)
        .color(white(0.60))
        .align(Align::Center)
        .wrap()
        .max_lines(1)
        .max_w(340.0);

    let mut version_line = row()
        .justify_center()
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
                    .radius(7.0)
                    .fill(accent)
                    .linear_gradient(0.7, [(0.0, accent), (1.0, accent2)])
                    .center()
                    .child(text(u.available_label()).font(T_VER).color(hex(ART_INK))),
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

    let desc = text(app.summary())
        .font(TextStyle::new(12.5, 400.0).lh(19.0))
        .color(white(0.70))
        .align(Align::Center)
        .wrap()
        .max_lines(3)
        .max_w(366.0);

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
        .justify_center()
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

    let mut main = col()
        .w_full()
        .items_center()
        .gap(10.0)
        .child(stage)
        .child(title)
        .child(publisher_line)
        .child(version_line)
        .child(desc)
        .child(tags);

    if let Some(u) = &update {
        let info_text = if updating {
            "winget 正在更新…"
        } else if queued {
            "排队更新中…"
        } else {
            "winget 可更新"
        };
        main = main.child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(10.0)
                .padding(10.0)
                .radius(14.0)
                .fill(a(0x05080e, 0.52))
                .border(1.0, accent.alpha(0.26))
                .child(
                    col()
                        .gap(3.0)
                        .child(text(info_text).font(T_BADGE).color(hex(ART_WARN_SOFT)))
                        .child(
                            row()
                                .items_center()
                                .gap(5.0)
                                .child(text(u.current_label()).font(T_VER).color(white(0.55)))
                                .child(icon(&icons::ARROW_RIGHT, 10.0).color(white(0.40)))
                                .child(text(u.available_label()).font(T_VER).color(white(0.90))),
                        ),
                )
                .child(
                    el().key("hero-details")
                        .role("button")
                        .label("打开更新中心")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(30.0)
                        .px(10.0)
                        .radius(15.0)
                        .fill(white(0.08))
                        .border(1.0, white(0.12))
                        .hover_fill(white(0.14))
                        .center()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.open_drawer())
                        .child(text("更新中心").font(T_LINK).color(white(0.90))),
                ),
        );
    }

    /* ---------- 底部：统计 + 操作 ---------- */
    let stats = row()
        .w_full()
        .justify_between()
        .items_center()
        .child(stat("占用空间", app.size_label()))
        .child(stat("安装日期", app.date_label()))
        .child(stat("软件来源", app.source.label().to_string()));

    let check_btn = if checking {
        ghost_disabled("hero-check", &icons::REFRESH, "检查中…", false)
    } else {
        ghost_button("hero-check", &icons::REFRESH, "检查更新", false)
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.check_updates())
    };

    let folder_id = id.clone();
    let folder_btn = if open_dir.is_some() {
        ghost_button("hero-folder", &icons::FOLDER, "打开目录", false)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.open_folder(&folder_id))
    } else {
        ghost_disabled("hero-folder", &icons::FOLDER, "打开目录", false)
    };

    let uninstall_id = id.clone();
    let uninstall_btn = if has_uninstall && !updating && !queued && !uninstalling {
        ghost_button("hero-uninstall", &icons::TRASH, "卸载", true)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.open_modal(&uninstall_id))
    } else {
        ghost_disabled("hero-uninstall", &icons::TRASH, "卸载", true)
    };

    let mut action_row = row()
        .w_full()
        .flex_wrap()
        .justify_center()
        .items_center()
        .gap(6.0)
        .child(check_btn)
        .child(folder_btn)
        .child(uninstall_btn);

    if update.is_some() && !updating && !queued && !uninstalling && !running && can_launch {
        let direct_id = id.clone();
        action_row = action_row.child(
            accent_ghost_button("hero-direct", &icons::PLAY, "直接启动", accent)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.launch(&direct_id)),
        );
    }

    let cta_base = || {
        el().key("hero-primary")
            .w_full()
            .h(54.0)
            .radius(27.0)
            .gap(8.0)
            .items_center()
            .justify_center()
    };

    let cta = if uninstalling {
        cta_base()
            .label("正在卸载")
            .cursor(Cursor::Default)
            .fill(a(0x081410, 0.68))
            .border(1.0, a(ART_WARN, 0.38))
            .child(icon(&icons::TRASH, 18.0).color(hex(ART_WARN_SOFT)))
            .child(text("正在卸载…").font(T_CTA).color(hex(ART_WARN_SOFT)))
    } else if updating {
        let sweep = 0.14 + 0.68 * (((s.dock.clock as f32) * 0.9) % 1.0);
        cta_base()
            .label("正在更新")
            .cursor(Cursor::Default)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(12.0, 30.0, accent.alpha(0.32))
            .child(
                el().pin(Some(0.0), Some(0.0), None, Some(0.0))
                    .w_frac(sweep.clamp(0.0, 1.0))
                    .radius(27.0)
                    .fill(white(0.28)),
            )
            .child(icon(&icons::DOWNLOAD, 18.0).color(hex(ART_INK)))
            .child(text("更新中…").font(T_CTA).color(hex(ART_INK)))
    } else if queued {
        cta_base()
            .label("排队更新中")
            .cursor(Cursor::Default)
            .fill(a(0x0b0f18, 0.72))
            .border(1.0, white(0.14))
            .child(icon(&icons::DOWNLOAD, 18.0).color(hex(ART_MUTED)))
            .child(text("排队更新中…").font(T_CTA).color(hex(ART_MUTED)))
    } else if launching {
        cta_base()
            .label("启动中")
            .cursor(Cursor::Default)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(12.0, 30.0, accent.alpha(0.32))
            .child(icon(&icons::REFRESH, 18.0).color(hex(ART_INK)))
            .child(text("启动中…").font(T_CTA).color(hex(ART_INK)))
    } else if running {
        let stop_id = id.clone();
        cta_base()
            .label("结束运行")
            .role("button")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .fill(a(0x081410, 0.68))
            .border(1.0, a(ART_OK, 0.38))
            .hover_fill(a(0x0a1410, 0.80))
            .hover_border(a(ART_OK, 0.58))
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.stop_app(&stop_id))
            .child(icon(&icons::STOP, 18.0).color(hex(ART_OK_SOFT)))
            .child(text("结束运行").font(T_CTA).color(hex(ART_OK_SOFT)))
    } else if let Some(u) = &update {
        let wid = u.winget_id.clone();
        let available = u.available.clone();
        cta_base()
            .label(format!("更新至 {}", u.available_label()))
            .role("button")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(12.0, 30.0, accent.alpha(0.32))
            .hover_brightness(1.06)
            .press_scale(0.985)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.start_update(&wid))
            .child(icon(&icons::DOWNLOAD, 18.0).color(hex(ART_INK)))
            .child(text("更新").font(T_CTA).color(hex(ART_INK)))
            .child(
                text(format!("v{available} · winget"))
                    .font(T_CTA_SUB)
                    .color(a(ART_INK, 0.60)),
            )
    } else if can_launch {
        let launch_id = id.clone();
        cta_base()
            .label(format!("启动 {}", app.name))
            .role("button")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(12.0, 30.0, accent.alpha(0.32))
            .hover_brightness(1.06)
            .press_scale(0.985)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.launch(&launch_id))
            .child(icon(&icons::PLAY, 18.0).color(hex(ART_INK)))
            .child(text("启动").font(T_CTA).color(hex(ART_INK)))
    } else {
        cta_base()
            .label("无启动入口")
            .cursor(Cursor::Default)
            .fill(white(0.08))
            .border(1.0, white(0.10))
            .child(icon(&icons::PLAY, 18.0).color(hex(ART_MUTED)))
            .child(text("无启动入口").font(T_CTA).color(hex(ART_MUTED)))
    };

    let foot = col()
        .w_full()
        .gap(10.0)
        .child(stats)
        .child(action_row)
        .child(cta);

    let content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .pl(24.0)
        .pr(24.0)
        .pt(22.0)
        .pb(22.0)
        .gap(10.0)
        .child(head)
        .child(main)
        .child(spacer())
        .child(foot);

    hero.child(content)
}
