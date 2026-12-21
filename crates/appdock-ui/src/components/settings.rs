//! 设置面板：外观主题、扫描/更新行为、运行中检测、Store 应用显示与关于信息。

use appdock_core::{ToastIcon, ToastKind};
use rune::{Color, Cursor, El, ScrollSpec, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::ThemeMode;
use crate::update;
use crate::components::common::{accent_ink, selected_accent};
use crate::icons;
use crate::theme::*;

const SETTINGS_W: f32 = 468.0;

pub fn settings_backdrop() -> El {
    el().key("settings-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(scrim(0.56))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.settings_open = false)
}

fn section_label(label: &'static str) -> El {
    text(label)
        .font(T_SIDE_LABEL)
        .color(muted())
        .px(4.0)
        .pt(4.0)
}

fn toggle_switch(on: bool, accent: Color) -> El {
    let mut track = el()
        .w(44.0)
        .h(24.0)
        .radius(12.0)
        .padding(3.0)
        .items_center()
        .fill(if on { accent } else { overlay(0.24) })
        .border(1.0, if on { accent } else { overlay(0.12) });
    track = if on {
        track.justify_end()
    } else {
        track.justify_start()
    };
    track.child(
        el().size(18.0, 18.0)
            .radius(9.0)
            .fill(white(0.98))
            .shadow(2.0, 6.0, black(0.30)),
    )
}

fn toggle_row(
    key: &'static str,
    title: &'static str,
    desc: &'static str,
    on: bool,
    accent: Color,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .role("switch")
        .label(title)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .padding(12.0)
        .radius(14.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.07))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| action(s))
        .child(
            row()
                .w_full()
                .items_center()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(text(title).font(T_SIDE_ITEM).color(foreground()))
                        .child(text(desc).font(T_SMALL).color(muted()).wrap().max_lines(2)),
                )
                .child(toggle_switch(on, accent)),
        )
}

fn surface_button(key: &'static str, label: &'static str, enabled: bool) -> El {
    let mut b = el()
        .key(key)
        .h(38.0)
        .px(14.0)
        .radius(19.0)
        .gap(6.0)
        .center_y()
        .fill(overlay(0.06))
        .border(1.0, overlay(0.09))
        .child(
            text(label)
                .font(T_BTN)
                .color(if enabled { foreground() } else { muted() }),
        );
    if enabled {
        b = b
            .role("button")
            .label(label)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .hover_fill(overlay(0.11));
    } else {
        b = b.opacity(0.55);
    }
    b
}

fn stat_chip(label: String) -> El {
    el().h(24.0)
        .px(9.0)
        .radius(12.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.08))
        .center()
        .child(text(label).font(T_BADGE).color(muted()))
}

fn app_update_section(s: &AppState, accent: Color) -> El {
    use update::AppUpdateStatus;

    let status = &s.update.status;
    let (button_label, enabled, install_action) = match status {
        AppUpdateStatus::Idle
        | AppUpdateStatus::UpToDate
        | AppUpdateStatus::Error(_)
        | AppUpdateStatus::Installed { .. } => ("检查更新", true, false),
        AppUpdateStatus::Checking => ("检查中…", false, false),
        AppUpdateStatus::Downloading { .. } => ("下载中…", false, false),
        AppUpdateStatus::Ready { .. } => ("重启并更新", true, true),
        AppUpdateStatus::DownloadRequired { .. } => ("前往下载", true, true),
        AppUpdateStatus::Installing { .. } => ("正在更新…", false, false),
        AppUpdateStatus::Disabled => ("不可用", false, false),
    };

    let mut action_btn = surface_button("settings-app-update-action", button_label, enabled);
    if enabled {
        action_btn = if install_action {
            action_btn.on_press(|s: &mut AppState, tx: &mut Tx| s.app_install_update(tx))
        } else {
            action_btn.on_press(|s: &mut AppState, tx: &mut Tx| s.app_check_updates(tx))
        };
    }

    let is_error = matches!(status, AppUpdateStatus::Error(_));
    let is_ready = matches!(
        status,
        AppUpdateStatus::Ready { .. } | AppUpdateStatus::DownloadRequired { .. }
    );
    let status_color = if is_error {
        hex(0xff8f8f)
    } else if is_ready {
        accent
    } else {
        text2()
    };

    col()
        .w_full()
        .gap(8.0)
        .child(section_label("AppDock 更新"))
        .child(
            col()
                .w_full()
                .padding(14.0)
                .gap(10.0)
                .radius(16.0)
                .fill(overlay(0.04))
                .border(1.0, overlay(0.08))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(10.0)
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(3.0)
                                .child(
                                    text(format!("当前版本 v{}", update::CURRENT_VERSION))
                                        .font(T_SIDE_ITEM)
                                        .color(foreground()),
                                )
                                .child(
                                    text(s.update.status_text())
                                        .font(T_SMALL)
                                        .color(status_color)
                                        .wrap()
                                        .max_lines(3),
                                ),
                        )
                        .child(action_btn),
                )
                .child(
                    text("自动检查 GitHub Releases 上经 Ed25519 签名的更新清单，下载校验后在退出时换包并重启。")
                        .font(T_MICRO)
                        .color(muted())
                        .wrap()
                        .max_lines(2),
                ),
        )
}

pub fn settings_panel(s: &AppState) -> El {
    let dock = &s.dock;
    let (accent, _) = selected_accent(s);
    let accent_fg = accent_ink(accent);
    let dark = crate::theme::is_dark();

    /* ---------- 头部 ---------- */
    let close_btn = el()
        .key("settings-close")
        .role("button")
        .label("关闭设置")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(38.0, 38.0)
        .radius(19.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.10))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.settings_open = false)
        .child(icon(&icons::CLOSE, 17.0).color(text2()));

    let header = row()
        .w_full()
        .pt(24.0)
        .px(24.0)
        .justify_between()
        .items_start()
        .gap(12.0)
        .child(
            col()
                .gap(6.0)
                .child(text("SETTINGS").font(T_DRAWER_EYEBROW).color(accent_fg))
                .child(text("设置").font(T_DRAWER_TITLE).color(foreground()))
                .child(
                    text("修改后立即生效，并自动保存到本机配置")
                        .font(T_DRAWER_SUB)
                        .color(muted()),
                ),
        )
        .child(close_btn);

    /* ---------- 外观主题 ---------- */
    let current = s.prefs.theme;
    let effective = if current == ThemeMode::System {
        format!("跟随系统（当前{}）", if dark { "深色" } else { "浅色" })
    } else {
        current.label().to_string()
    };

    let mut theme_buttons = row().w_full().gap(8.0);
    for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
        let selected = current == mode;
        let key = format!("theme-option-{}", mode.key());
        theme_buttons = theme_buttons.child(
            el().key(key)
                .role("button")
                .label(format!("主题：{}", mode.label()))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .grow(1.0)
                .h(46.0)
                .radius(13.0)
                .gap(7.0)
                .items_center()
                .justify_center()
                .fill(if selected {
                    accent.alpha(0.14)
                } else {
                    overlay(0.04)
                })
                .border(
                    if selected { 1.4 } else { 1.0 },
                    if selected {
                        accent.alpha(0.48)
                    } else {
                        overlay(0.08)
                    },
                )
                .hover_fill(if selected {
                    accent.alpha(0.16)
                } else {
                    overlay(0.08)
                })
                .on_press(move |s: &mut AppState, tx: &mut Tx| s.set_theme(mode, tx))
                .child(icon(mode.icon(), 16.0).color(if selected { accent_fg } else { muted() }))
                .child(text(mode.label()).font(T_SMALL).color(if selected {
                    foreground()
                } else {
                    text2()
                })),
        );
    }

    let appearance = col()
        .w_full()
        .gap(8.0)
        .child(section_label("外观主题"))
        .child(theme_buttons)
        .child(
            text(format!("当前生效：{effective}"))
                .font(T_MICRO)
                .color(muted())
                .px(4.0),
        );

    /* ---------- 扫描与更新 ---------- */
    let auto_check = s.prefs.auto_check_updates;
    let watch_running = s.prefs.watch_running;
    let show_store = s.prefs.show_store_apps;
    let behavior = col()
        .w_full()
        .gap(8.0)
        .child(section_label("扫描与更新"))
        .child(toggle_row(
            "pref-auto-check-updates",
            "自动检查更新",
            "扫描完成后自动通过 winget 检查可用更新",
            auto_check,
            accent_fg,
            |s| s.set_auto_check_updates(!s.prefs.auto_check_updates),
        ))
        .child(toggle_row(
            "pref-watch-running",
            "检测运行中的软件",
            "每 1.5 秒枚举系统进程，在卡片与侧栏显示运行状态",
            watch_running,
            accent_fg,
            |s| s.set_watch_running(!s.prefs.watch_running),
        ))
        .child(toggle_row(
            "pref-show-store-apps",
            "显示 Store / UWP 应用",
            "在软件库中显示计算器、记事本、终端等 Store 应用",
            show_store,
            accent_fg,
            |s| s.set_show_store_apps(!s.prefs.show_store_apps),
        ));

    /* ---------- 立即操作 ---------- */
    let scanning = dock.scanning;
    let checking = dock.updates_checking;
    let scan_btn = surface_button(
        "settings-scan",
        if scanning {
            "扫描中…"
        } else {
            "立即扫描软件"
        },
        !scanning,
    );
    let scan_btn = if scanning {
        scan_btn
    } else {
        scan_btn.on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.scan())
    };
    let check_btn = surface_button(
        "settings-check-updates",
        if checking {
            "检查中…"
        } else {
            "立即检查更新"
        },
        !checking,
    );
    let check_btn = if checking {
        check_btn
    } else {
        check_btn.on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.check_updates())
    };
    let actions = col()
        .w_full()
        .gap(8.0)
        .child(section_label("立即操作"))
        .child(row().w_full().gap(8.0).child(scan_btn).child(check_btn));

    /* ---------- AppDock 自身更新 ---------- */
    let app_update = app_update_section(s, accent_fg);

    /* ---------- 关于 ---------- */
    let app_count = dock.active_count();
    let icon_count = dock.active().filter(|a| a.icon_image.is_some()).count();
    let running_count = dock.running_count();
    let updates_count = dock.updates_count();

    let config_dir = crate::config_dir();
    let config_dir_label = config_dir.display().to_string();
    let config_dir_for_btn = config_dir_label.clone();
    let brand_mark = el()
        .size(42.0, 42.0)
        .radius(12.0)
        .fill(hex(0x6fd3ff))
        .linear_gradient(
            2.3,
            [
                (0.0, hex(0x6fd3ff)),
                (0.5, hex(0x8f86ff)),
                (1.0, hex(0xff86c8)),
            ],
        )
        .shadow(5.0, 16.0, accent.alpha(0.22))
        .center()
        .child(icon(&icons::BRAND_STAR, 30.0).color(hex(0x07101a)));

    let github_btn = el()
        .key("settings-github")
        .role("button")
        .label("打开 GitHub 仓库")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(36.0)
        .px(13.0)
        .radius(18.0)
        .center()
        .fill(overlay(0.06))
        .border(1.0, overlay(0.09))
        .hover_fill(overlay(0.11))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.open_project_page())
        .child(text("GitHub 仓库").font(T_BTN).color(foreground()));

    let folder_btn = el()
        .key("settings-open-config")
        .role("button")
        .label("打开配置目录")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(36.0)
        .px(13.0)
        .radius(18.0)
        .center()
        .fill(overlay(0.06))
        .border(1.0, overlay(0.09))
        .hover_fill(overlay(0.11))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            let dir = config_dir_for_btn.clone();
            if let Err(e) = appdock_core::actions::open_folder(&dir) {
                s.dock.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Folder,
                    format!("无法打开配置目录：{e}"),
                );
            }
        })
        .child(text("打开配置目录").font(T_BTN).color(foreground()));

    let about = col()
        .w_full()
        .gap(8.0)
        .child(section_label("关于"))
        .child(
            col()
                .w_full()
                .padding(14.0)
                .gap(10.0)
                .radius(16.0)
                .fill(overlay(0.04))
                .border(1.0, overlay(0.08))
                .child(
                    row()
                        .items_center()
                        .gap(11.0)
                        .child(brand_mark)
                        .child(
                            col()
                                .gap(3.0)
                                .child(
                                    text("AppDock")
                                        .font(T_BRAND)
                                        .color(foreground()),
                                )
                                .child(
                                    text(format!(
                                        "版本 {} · Rust + Rune 原生界面",
                                        update::CURRENT_VERSION
                                    ))
                                        .font(T_SMALL)
                                        .color(muted()),
                                ),
                        ),
                )
                .child(
                    text("本机软件管理器：真实读取注册表、开始菜单与 Store 应用，真实图标与图标主色背景，更新由 winget 提供。")
                        .font(T_U_NOTE)
                        .color(text2())
                        .wrap()
                        .max_lines(3),
                )
                .child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap(6.0)
                        .child(stat_chip(format!("软件 {app_count}")))
                        .child(stat_chip(format!("真实图标 {icon_count}")))
                        .child(stat_chip(format!("运行中 {running_count}")))
                        .child(stat_chip(format!("可更新 {updates_count}"))),
                )
                .child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap(8.0)
                        .child(github_btn)
                        .child(folder_btn),
                )
                .child(
                    text(format!("配置目录：{config_dir_label}"))
                        .font(T_MICRO)
                        .color(muted())
                        .wrap()
                        .max_lines(2),
                ),
        );

    let body = col()
        .key("settings-body")
        .w_full()
        .shrink_by(0.0)
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(16.0)
        .child(appearance)
        .child(behavior)
        .child(actions)
        .child(app_update)
        .child(about);

    let body_scroll = col()
        .key("settings-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body);

    col()
        .key("settings-panel")
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w(SETTINGS_W)
        .h_full()
        .min_h(0.0)
        .fill(drawer_bg())
        .linear_gradient(
            std::f32::consts::PI,
            [(0.0, drawer_bg()), (1.0, drawer_bg_deep())],
        )
        .border_sides([0.0, 0.0, 0.0, 1.0], overlay(0.10))
        .shadow(0.0, 48.0, black(0.50))
        .child(header)
        .child(body_scroll)
        .child(
            row()
                .w_full()
                .px(24.0)
                .pt(12.0)
                .pb(16.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], overlay(0.08))
                .child(
                    text("图标与背景来自本机真实图标 · 更新由 winget 执行")
                        .font(T_MICRO)
                        .color(muted())
                        .wrap(),
                ),
        )
}
