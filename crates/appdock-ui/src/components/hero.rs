//! Hero：当前选中应用的站台式主视觉、状态信息与主操作区。

use std::f32::consts::{FRAC_PI_2, PI};

use appdock_core::category_label;
use rune::{Color, Cursor, El, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::art::{app_icon_tile, art_layers, hero_watermark};
use crate::components::common::{accent_ghost_button, dot, ghost_button, selected_accent};
use crate::icons;
use crate::theme::*;

const HERO_H: f32 = 408.0;

fn version_chip(label: String, fg: Color, bg: Color, border: Color) -> El {
    el().h(22.0)
        .px(8.0)
        .radius(7.0)
        .fill(bg)
        .border(1.0, border)
        .center()
        .child(text(label).font(T_VER).color(fg))
}

fn stat(label: &'static str, value: String) -> El {
    col()
        .gap(4.0)
        .child(text(label).font(T_STAT_LABEL).color(white(0.52)))
        .child(text(value).font(T_STAT_VALUE).color(hex(TEXT)))
}

pub fn hero(s: &AppState) -> El {
    let dock = &s.dock;
    let Some(app) = dock.selected_app() else {
        return col()
            .key("hero")
            .w_full()
            .h(HERO_H)
            .radius(28.0)
            .fill(hex(0x0a0f18))
            .border(1.0, white(0.12))
            .center()
            .gap(10.0)
            .child(text("还没有可展示的软件").font(T_SECTION).color(hex(TEXT)))
            .child(
                text("点击右上角「扫描软件」重新发现本机应用（演示）。")
                    .font(T_SMALL)
                    .color(hex(MUTED)),
            );
    };

    let id = app.id;
    let (accent, accent2) = selected_accent(s);
    let p = &app.art;
    let updating = app.is_updating();
    let running = dock.is_running(id);
    let launching = dock.launching == Some(id);

    /* ---------- 背景层 ---------- */
    let mut hero = col()
        .key("hero")
        .w_full()
        .h(HERO_H)
        .radius(28.0)
        .clip_rounded(28.0)
        .fill(hex(p.bg2))
        .linear_gradient(
            2.2,
            [(0.0, hex(p.bg1)), (0.52, hex(p.bg2)), (1.0, hex(p.bg3))],
        )
        .border(1.0, white(0.12))
        .shadow(20.0, 54.0, black(0.42));

    for layer in art_layers(app, HERO_H, true) {
        hero = hero.child(layer);
    }
    hero = hero.child(hero_watermark(app, HERO_H));

    // 左侧压暗 + 底部压暗，让文字始终可读
    hero = hero
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    FRAC_PI_2,
                    [
                        (0.0, a(0x04070c, 0.90)),
                        (0.34, a(0x04070c, 0.64)),
                        (0.64, a(0x04070c, 0.16)),
                        (1.0, a(0x04070c, 0.30)),
                    ],
                ),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    PI,
                    [
                        (0.0, a(0x04070c, 0.08)),
                        (0.56, a(0x04070c, 0.16)),
                        (1.0, a(0x04070c, 0.88)),
                    ],
                ),
        );

    /* ---------- 顶部状态 ---------- */
    let (state_label, state_color) = if updating {
        ("正在更新", hex(WARN_SOFT))
    } else if running {
        ("运行中", hex(OK_SOFT))
    } else if app.has_update {
        ("发现新版本", hex(WARN_SOFT))
    } else {
        ("已安装", hex(OK_SOFT))
    };

    let head = row()
        .w_full()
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
                    text(category_label(app.cat))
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

    /* ---------- 标题与版本 ---------- */
    let mut subline = row()
        .items_center()
        .gap(8.0)
        .child(text(app.sub).font(T_HERO_SUB).color(white(0.58)))
        .child(dot(white(0.35), 3.0));

    if app.has_update {
        subline = subline
            .child(version_chip(
                format!("v{}", app.version),
                white(0.86),
                white(0.09),
                white(0.10),
            ))
            .child(icon(&icons::ARROW_RIGHT, 13.0).color(white(0.45)))
            .child(
                el().h(22.0)
                    .px(8.0)
                    .radius(7.0)
                    .fill(accent)
                    .linear_gradient(0.7, [(0.0, accent), (1.0, accent2)])
                    .center()
                    .child(text(format!("v{}", app.latest)).font(T_VER).color(hex(INK))),
            )
            .child(
                text(if updating {
                    format!("{} · 更新中", app.update_size_label)
                } else {
                    app.update_size_label.to_string()
                })
                .font(T_NOTE)
                .color(hex(WARN_SOFT)),
            );
        if !updating {
            subline = subline.child(
                el().key("hero-details")
                    .role("button")
                    .label("更新内容")
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .px(4.0)
                    .py(2.0)
                    .radius(6.0)
                    .hover_fill(accent.alpha(0.12))
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.open_drawer())
                    .child(text("更新内容").font(T_LINK).color(accent)),
            );
        }
    } else {
        subline = subline
            .child(version_chip(
                format!("v{}", app.version),
                white(0.86),
                white(0.09),
                white(0.10),
            ))
            .child(text("已是最新版本").font(T_NOTE).color(hex(OK_SOFT)));
    }

    let title = text(app.name)
        .font(T_HERO_TITLE)
        .color(hex(TEXT))
        .text_shadow(0.0, 4.0, 24.0, black(0.45));

    let ident = row()
        .gap(17.0)
        .items_center()
        .child(app_icon_tile(app, 80.0, 23.0, 43.0))
        .child(col().gap(8.0).min_w(0.0).child(title).child(subline));

    let desc = text(app.desc)
        .font(T_HERO_DESC)
        .color(white(0.84))
        .wrap()
        .max_w(560.0)
        .text_shadow(0.0, 1.0, 12.0, black(0.35));

    let mut tags = row().gap(7.0).items_center();
    for tag in app.tags {
        tags = tags.child(
            el().h(24.0)
                .px(10.0)
                .radius(12.0)
                .fill(white(0.06))
                .border(1.0, white(0.10))
                .center()
                .child(text(*tag).font(T_TAG).color(white(0.86))),
        );
    }

    let main = col().gap(12.0).child(ident).child(desc).child(tags);

    /* ---------- 底部统计与操作 ---------- */
    let stats = row()
        .gap(30.0)
        .child(stat("占用空间", app.size_label.to_string()))
        .child(stat("上次启动", app.last_used.clone()))
        .child(stat(app.usage_label, app.usage.to_string()));

    let check_btn = ghost_button("hero-check", &icons::REFRESH, "检查更新", false)
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.check_one(id));
    let folder_btn = ghost_button("hero-folder", &icons::FOLDER, "打开目录", false)
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.open_folder(id));
    let uninstall_btn = if updating {
        ghost_button("hero-uninstall", &icons::TRASH, "卸载", true).opacity(0.4)
    } else {
        ghost_button("hero-uninstall", &icons::TRASH, "卸载", true)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.open_modal(id))
    };

    let mut actions = row().gap(9.0).items_center().child(
        row()
            .gap(6.0)
            .child(check_btn)
            .child(folder_btn)
            .child(uninstall_btn),
    );

    if app.has_update && !updating && !running {
        actions = actions.child(
            accent_ghost_button("hero-direct", &icons::PLAY, "直接启动", accent)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.launch(id)),
        );
    }

    /* ---------- 主按钮 CTA ---------- */
    let mut cta = el()
        .key("hero-primary")
        .role("button")
        .focusable(true)
        .press_on_return()
        .h(60.0)
        .min_w(208.0)
        .px(30.0)
        .radius(30.0)
        .gap(9.0)
        .items_center()
        .justify_center()
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.dock.primary_action());

    if let Some(progress) = app.progress {
        let pct = progress.floor() as i32;
        cta = cta
            .label(format!("更新中 {}%", pct))
            .cursor(Cursor::Default)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(14.0, 36.0, accent.alpha(0.36))
            .child(
                el().pin(Some(0.0), Some(0.0), None, Some(0.0))
                    .w_frac((progress / 100.0).clamp(0.0, 1.0))
                    .radius(30.0)
                    .fill(white(0.30)),
            )
            .child(icon(&icons::DOWNLOAD, 20.0).color(hex(INK)))
            .child(text(format!("更新中 {pct}%")).font(T_CTA).color(hex(INK)));
    } else if launching {
        cta = cta
            .label("启动中")
            .cursor(Cursor::Default)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(14.0, 36.0, accent.alpha(0.36))
            .child(icon(&icons::REFRESH, 20.0).color(hex(INK)))
            .child(text("启动中…").font(T_CTA).color(hex(INK)));
    } else if running {
        cta = cta
            .label("结束运行")
            .cursor(Cursor::Pointer)
            .fill(a(0x081410, 0.68))
            .border(1.0, a(OK, 0.38))
            .shadow(10.0, 30.0, black(0.30))
            .hover_fill(a(0x0a1410, 0.80))
            .hover_border(a(OK, 0.58))
            .child(icon(&icons::STOP, 20.0).color(hex(OK_SOFT)))
            .child(text("结束运行").font(T_CTA).color(hex(OK_SOFT)));
    } else if app.has_update {
        cta = cta
            .label(format!("更新至 v{}", app.latest))
            .cursor(Cursor::Pointer)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(14.0, 36.0, accent.alpha(0.36))
            .hover_brightness(1.06)
            .press_scale(0.985)
            .child(icon(&icons::DOWNLOAD, 20.0).color(hex(INK)))
            .child(text("更新").font(T_CTA).color(hex(INK)))
            .child(
                text(format!("v{} · {}", app.latest, app.update_size_label))
                    .font(T_CTA_SUB)
                    .color(a(INK, 0.60)),
            );
    } else {
        cta = cta
            .label(format!("启动 {}", app.name))
            .cursor(Cursor::Pointer)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(14.0, 36.0, accent.alpha(0.36))
            .hover_brightness(1.06)
            .press_scale(0.985)
            .child(icon(&icons::PLAY, 20.0).color(hex(INK)))
            .child(text("启动").font(T_CTA).color(hex(INK)));
    }
    actions = actions.child(cta);

    let foot = row()
        .w_full()
        .justify_between()
        .items_end()
        .gap(18.0)
        .child(stats)
        .child(actions);

    let content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .pl(32.0)
        .pr(32.0)
        .pt(24.0)
        .pb(26.0)
        .gap(14.0)
        .justify_between()
        .child(head)
        .child(main)
        .child(foot);

    hero.child(content)
}
