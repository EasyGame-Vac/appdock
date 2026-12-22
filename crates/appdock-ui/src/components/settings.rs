//! 设置弹窗：外观主题、扫描/更新行为、运行中检测、Store 应用显示与关于信息。

use rune::{Color, Cursor, Drag, El, Phase, ScrollSpec, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::MotionPref;
use crate::ThemeMode;
use crate::console::{GridSize, WidgetKind};
use crate::plugin_market::MarketTab;
use crate::update;
use crate::components::common::accent_ink;
use crate::icons;
use crate::theme::*;

const SETTINGS_W: f32 = 640.0;
const SETTINGS_H: f32 = 680.0;

pub fn settings_backdrop() -> El {
    el().key("settings-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.62))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.settings_open = false)
}

fn section_label(label: &'static str) -> El {
    text(label)
        .font(rune::tok::TextStyle::new(11.0, 700.0).tracking(1.2))
        .color(muted())
        .px(2.0)
        .pt(2.0)
}

fn toggle_switch(on: bool, accent: Color) -> El {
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
        .px(12.0)
        .py(11.0)
        .radius(10.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(overlay(0.04))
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
                        .child(
                            text(title)
                                .font(rune::tok::TextStyle::new(12.5, 650.0))
                                .color(foreground()),
                        )
                        .child(
                            text(desc)
                                .font(T_SMALL)
                                .color(muted())
                                .wrap()
                                .max_lines(2),
                        ),
                )
                .child(toggle_switch(on, accent)),
        )
}

fn grid_size_control(s: &AppState, accent: Color) -> El {
    let current = s.console.grid_size;
    let mut buttons = row()
        .w_full()
        .gap(6.0)
        .padding(3.0)
        .radius(11.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.06));
    for size in GridSize::ALL {
        let selected = current == size;
        buttons = buttons.child(
            col()
                .key(format!("grid-size-option-{}", size.key()))
                .role("button")
                .label(format!("桌面网格：{}", size.label()))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .grow(1.0)
                .min_w(0.0)
                .h(52.0)
                .padding(6.0)
                .radius(8.0)
                .items_center()
                .justify_center()
                .gap(2.0)
                .fill(if selected {
                    panel_bg()
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if selected {
                        accent.alpha(0.55)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover_fill(if selected {
                    panel_bg()
                } else {
                    overlay(0.04)
                })
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.set_grid_size(size))
                .child(
                    text(size.label())
                        .font(rune::tok::TextStyle::new(13.0, 700.0))
                        .color(if selected {
                            accent_ink(accent)
                        } else {
                            foreground()
                        }),
                )
                .child(
                    text(size.desc())
                        .font(T_MICRO)
                        .color(muted())
                        .truncate(),
                ),
        );
    }
    col().w_full().gap(5.0)
        .child(buttons)
        .child(
            text("网格大小是全局标准：图标、文件夹预览、小组件和拖拽吸附一起缩放；切换不会自动整理已有布局。")
                .font(T_MICRO)
                .color(muted())
                .px(2.0)
                .wrap()
                .max_lines(2),
        )
}

fn ui_opacity_control(s: &AppState, accent: Color) -> El {
    let opacity = s.prefs.ui_opacity.clamp(crate::theme::MIN_UI_OPACITY, 1.0);
    let span = 1.0 - crate::theme::MIN_UI_OPACITY;
    let frac = ((opacity - crate::theme::MIN_UI_OPACITY) / span).clamp(0.0, 1.0);
    let pct = (opacity * 100.0).round() as i32;
    let track = row()
        .key("settings-ui-opacity-track")
        .role("slider")
        .label(format!("界面不透明度，当前 {pct}%"))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .h(34.0)
        .items_center()
        .gap(0.0)
        .on_drag(|s: &mut AppState, d: &mut Drag, _tx: &mut Tx| {
            if !matches!(d.phase, Phase::Down | Phase::Move) || d.w <= 0.0 {
                return;
            }
            let f = (d.x / d.w).clamp(0.0, 1.0);
            let opacity = crate::theme::MIN_UI_OPACITY + f * (1.0 - crate::theme::MIN_UI_OPACITY);
            s.set_ui_opacity(opacity);
        })
        .child(
            el().grow(frac.max(0.001))
                .min_w(0.0)
                .h(6.0)
                .radius(3.0)
                .fill(if frac > 0.002 {
                    accent
                } else {
                    Color::TRANSPARENT
                }),
        )
        .child(
            el().size(18.0, 18.0)
                .radius(9.0)
                .fill(accent)
                .border(2.0, white(0.92))
                .shadow(2.0, 6.0, black(0.28)),
        )
        .child(
            el().grow((1.0 - frac).max(0.001))
                .min_w(0.0)
                .h(6.0)
                .radius(3.0)
                .fill(overlay(0.14)),
        );

    col().w_full()
        .gap(9.0)
        .padding(12.0)
        .radius(12.0)
        .fill(panel_muted_bg())
        .border(1.0, card_border())
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(10.0)
                .child(
                    col().grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text("界面不透明度")
                                .font(T_SMALL)
                                .color(foreground()),
                        )
                        .child(
                            text("顶栏、面板与小组件背景越透越能看见壁纸；100% 为不透明")
                                .font(T_MICRO)
                                .color(muted())
                                .wrap()
                                .max_lines(2),
                        ),
                )
                .child(
                    text(format!("{pct}%"))
                        .font(T_SMALL)
                        .color(accent),
                ),
        )
        .child(track)
}

fn surface_button(key: &'static str, label: &'static str, enabled: bool) -> El {
    let mut b = el()
        .key(key)
        .h(36.0)
        .px(14.0)
        .min_w(124.0)
        .radius(9.0)
        .gap(6.0)
        .center()
        .fill(overlay(0.045))
        .border(1.0, overlay(0.075))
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
            .hover_fill(overlay(0.08));
    } else {
        b = b.opacity(0.55);
    }
    b
}

fn stat_chip(label: String) -> El {
    el().h(24.0)
        .px(8.0)
        .radius(6.0)
        .fill(overlay(0.045))
        .border(1.0, overlay(0.07))
        .center()
        .child(text(label).font(T_BADGE).color(text2()))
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
                .radius(12.0)
                .fill(panel_muted_bg())
                .border(1.0, card_border())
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

fn small_chip_button(key: impl Into<String>, label: impl Into<String>, primary: bool, danger: bool) -> El {
    let label: String = label.into();
    let accent = crate::theme::accent();
    let base = el().key(key.into())
        .h(28.0)
        .px(9.0)
        .radius(8.0)
        .center()
        .fill(if danger {
            danger_a(0.10)
        } else if primary {
            accent
        } else {
            overlay(0.045)
        })
        .border(
            1.0,
            if danger {
                danger_a(0.26)
            } else if primary {
                accent
            } else {
                overlay(0.075)
            },
        )
        .child(
            text(label.clone())
                .font(T_MICRO)
                .color(if danger {
                    danger_soft()
                } else if primary {
                    Color::WHITE
                } else {
                    foreground()
                }),
        );
    let base = base
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer);
    if primary {
        base.hover_brightness(1.05)
    } else {
        base.hover_fill(overlay(0.08))
    }
}

fn plugins_section(s: &AppState, accent: Color) -> El {
    let dir_label = crate::plugins::PluginState::plugins_dir().display().to_string();
    let discover_btn = small_chip_button("settings-plugins-market", "发现插件", true, false)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.plugin_market_open(MarketTab::Discover));
    let explore_btn = small_chip_button("settings-plugins-explore", "GitHub 探索", false, false)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.plugin_market_open(MarketTab::Explore));
    let github_btn = small_chip_button("settings-plugins-github", "GitHub 仓库", false, false)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.plugin_market_open(MarketTab::GitHub));
    let open_btn = small_chip_button("settings-plugins-open", "打开插件目录", false, false)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.plugin_open_dir());
    let reload_btn = small_chip_button("settings-plugins-reload", "重新加载", false, false)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.plugin_reload());

    let mut list = col().w_full().gap(8.0);
    for kind in WidgetKind::ALL {
        let plugin = kind.plugin();
        let ic = crate::components::console::widgets::plugin_icon(plugin.icon);
        let builtin_card = row()
            .key(format!("settings-builtin-plugin-{}", plugin.plugin_id))
            .w_full()
            .padding(12.0)
            .gap(10.0)
            .items_start()
            .radius(12.0)
            .fill(panel_muted_bg())
            .border(1.0, card_border())
            .child(
                el().size(32.0, 32.0)
                    .radius(9.0)
                    .fill(accent.alpha(0.10))
                    .border(1.0, accent.alpha(0.18))
                    .center()
                    .child(icon(ic, 16.0).color(accent_ink(accent))),
            )
            .child(
                col().grow(1.0).min_w(0.0).gap(3.0)
                    .child(
                        row().gap(6.0).items_center()
                            .child(
                                text(plugin.plugin_name)
                                    .font(T_SIDE_ITEM)
                                    .color(foreground())
                                    .truncate(),
                            )
                            .child(
                                el().h(18.0)
                                    .px(6.0)
                                    .radius(5.0)
                                    .fill(accent.alpha(0.12))
                                    .border(1.0, accent.alpha(0.22))
                                    .center()
                                    .child(
                                        text("内置")
                                            .font(T_MICRO)
                                            .color(accent_ink(accent)),
                                    ),
                            ),
                    )
                    .child(
                        text(plugin.description)
                            .font(T_SMALL)
                            .color(muted())
                            .wrap()
                            .max_lines(2),
                    )
                    .child(
                        text(format!(
                            "组件：{} · 原生 Rust 渲染 · 不可禁用 / 更新 / 卸载",
                            plugin.title
                        ))
                        .font(T_MICRO)
                        .color(text2())
                        .wrap()
                        .max_lines(2),
                    )
                    .child(
                        text(format!("插件 ID：{} / {}", plugin.plugin_id, plugin.widget_id))
                            .font(T_MICRO)
                            .color(muted())
                            .truncate(),
                    ),
            );
        list = list.child(builtin_card);
    }
    if s.plugins.plugins.is_empty() {
        list = list.child(
            row()
                .w_full()
                .padding(14.0)
                .gap(4.0)
                .radius(12.0)
                .fill(panel_muted_bg())
                .border(1.0, card_border())
                .child(
                    text("还没有安装外部插件")
                        .font(T_SIDE_ITEM)
                        .color(foreground()),
                )
                .child(
                    text("点击「发现插件」从官方索引查看，或点击「GitHub 安装」输入仓库地址；也可以把插件文件夹放入插件目录后重新加载。")
                        .font(T_SMALL)
                        .color(muted())
                        .wrap()
                        .max_lines(3),
                ),
        );
    } else {
        for info in &s.plugins.plugins {
            let id = info.id().map(str::to_string);
            let title = info.display_name();
            let version = info
                .manifest
                .as_ref()
                .map(|m| format!("v{}", m.version))
                .unwrap_or_default();
            let desc = info
                .manifest
                .as_ref()
                .map(|m| {
                    if m.description.trim().is_empty() {
                        format!("作者：{}", m.author)
                    } else {
                        m.description.clone()
                    }
                })
                .unwrap_or_default();
            let features = info.manifest.as_ref().map(|m| {
                let mut parts = Vec::new();
                for p in &m.pages {
                    parts.push(format!("页面：{}", p.title));
                }
                for w in &m.widgets {
                    parts.push(format!("组件：{}", w.title));
                }
                parts.join(" · ")
            });
            let source_label = id
                .as_deref()
                .and_then(|pid| s.plugins.source_for(pid))
                .map(|src| {
                    format!(
                        "GitHub · {} · 已安装 v{}",
                        src.repo, src.installed_version
                    )
                });
            let mut col_info = col().grow(1.0).min_w(0.0).gap(3.0).child(
                row()
                    .gap(6.0)
                    .items_center()
                    .child(
                        text(title)
                            .font(T_SIDE_ITEM)
                            .color(foreground())
                            .truncate(),
                    )
                    .child(
                        text(version)
                            .font(T_MICRO)
                            .color(muted())
                            .truncate(),
                    ),
            );
            if let Some(err) = &info.error {
                col_info = col_info.child(
                    text(format!("加载失败：{err}"))
                        .font(T_SMALL)
                        .color(danger_soft())
                        .wrap()
                        .max_lines(3),
                );
            } else {
                if !desc.trim().is_empty() {
                    col_info = col_info.child(
                        text(desc)
                            .font(T_SMALL)
                            .color(muted())
                            .wrap()
                            .max_lines(2),
                    );
                }
                if let Some(features) = features.as_deref()
                    && !features.is_empty()
                {
                    col_info = col_info.child(
                        text(features.to_string())
                            .font(T_MICRO)
                            .color(text2())
                            .wrap()
                            .max_lines(2),
                    );
                }
                if let Some(src) = &source_label {
                    col_info = col_info.child(
                        text(format!("来源：{src}"))
                            .font(T_MICRO)
                            .color(accent_ink(accent))
                            .truncate(),
                    );
                }
                if !info.enabled {
                    col_info = col_info.child(
                        text("已禁用")
                            .font(T_MICRO)
                            .color(warn_soft()),
                    );
                }
            }
            col_info = col_info.child(
                text(info.dir.display().to_string())
                    .font(T_MICRO)
                    .color(muted())
                    .truncate(),
            );

            let mut actions = col().items_end().gap(5.0);
            if let Some(plugin_id) = id.clone()
                && info.manifest.is_some()
            {
                let id_clone = plugin_id.clone();
                let on = info.enabled;
                let toggle = el().key(format!("settings-plugin-toggle-{plugin_id}"))
                    .role("button")
                    .label(if on { "禁用插件" } else { "启用插件" })
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(26.0)
                    .px(9.0)
                    .radius(7.0)
                    .center()
                    .fill(if on { accent.alpha(0.12) } else { overlay(0.045) })
                    .border(
                        1.0,
                        if on {
                            accent.alpha(0.26)
                        } else {
                            overlay(0.075)
                        },
                    )
                    .hover_fill(overlay(0.08))
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.plugin_set_enabled(&id_clone, !on)
                    })
                    .child(
                        text(if on { "已启用" } else { "已禁用" })
                            .font(T_MICRO)
                            .color(if on { accent_ink(accent) } else { muted() }),
                    );
                actions = actions.child(toggle);
            }
            if let Some(plugin_id) = id.clone()
                && s.plugins.source_for(&plugin_id).is_some()
            {
                let checking = s.market.update_checking.as_deref() == Some(plugin_id.as_str());
                let update_btn = small_chip_button(
                    format!("settings-plugin-update-{plugin_id}"),
                    if checking { "检查中…" } else { "检查更新" },
                    false,
                    false,
                );
                let update_btn = if checking || s.market.update_checking.is_some() {
                    update_btn.opacity(0.55)
                } else {
                    let pid = plugin_id.clone();
                    update_btn.on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.plugin_check_update(&pid)
                    })
                };
                actions = actions.child(update_btn);
            }
            if let Some(plugin_id) = id.clone()
                && s.plugins.can_uninstall(&plugin_id)
            {
                if s.market.confirm_uninstall.as_deref() == Some(plugin_id.as_str()) {
                    let confirm_id = plugin_id.clone();
                    let cancel = small_chip_button(
                        format!("settings-plugin-uninstall-cancel-{plugin_id}"),
                        "取消",
                        false,
                        false,
                    )
                    .on_press(|s: &mut AppState, _tx: &mut Tx| {
                        s.market.confirm_uninstall = None;
                    });
                    let confirm = small_chip_button(
                        format!("settings-plugin-uninstall-confirm-{plugin_id}"),
                        "确认卸载",
                        false,
                        true,
                    )
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.plugin_uninstall(&confirm_id)
                    });
                    actions = actions.child(row().gap(5.0).child(cancel).child(confirm));
                } else {
                    let uninstall = small_chip_button(
                        format!("settings-plugin-uninstall-{plugin_id}"),
                        "卸载",
                        false,
                        false,
                    )
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.market.confirm_uninstall = Some(plugin_id.clone());
                    });
                    actions = actions.child(uninstall);
                }
            }

            let card_row = row()
                .w_full()
                .padding(12.0)
                .gap(10.0)
                .items_start()
                .radius(12.0)
                .fill(panel_muted_bg())
                .border(1.0, card_border())
                .child(
                    el().size(32.0, 32.0)
                        .radius(9.0)
                        .fill(accent.alpha(0.10))
                        .border(1.0, accent.alpha(0.18))
                        .center()
                        .child(icon(&icons::TERMINAL, 16.0).color(accent_ink(accent))),
                )
                .child(col_info)
                .child(actions);
            list = list.child(card_row);
        }
    }

    col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(section_label("插件"))
                .child(
                    row()
                        .gap(6.0)
                        .child(discover_btn)
                        .child(explore_btn)
                        .child(github_btn),
                ),
        )
        .child(row().gap(6.0).child(open_btn).child(reload_btn))
        .child(list)
        .child(
            text(format!(
                "内置插件随客户端提供并走原生渲染，不可禁用/卸载。外部插件目录：{dir_label} · 组件可在控制台「添加小部件」里添加"
            ))
                .font(T_MICRO)
                .color(muted())
                .wrap()
                .max_lines(3),
        )
}

pub fn settings_panel(s: &AppState, viewport: Viewport) -> El {
    let (dialog_w, dialog_h) = viewport.fit_dialog(SETTINGS_W, SETTINGS_H);
    let dock = &s.dock;
    let accent = crate::theme::accent();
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
        .size(34.0, 34.0)
        .radius(9.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.09))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.settings_open = false)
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
                .child(text("SETTINGS").font(T_DRAWER_EYEBROW).color(accent_fg))
                .child(
                    text("设置")
                        .font(rune::tok::TextStyle::new(22.0, 750.0).tracking(-0.3))
                        .color(foreground()),
                )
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

    let mut theme_buttons = row()
        .w_full()
        .gap(3.0)
        .padding(3.0)
        .radius(11.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.06));
    for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
        let selected = current == mode;
        let key = format!("theme-option-{}", mode.key());
        let mut option = el().key(key)
            .role("button")
            .label(format!("主题：{}", mode.label()))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .grow(1.0)
            .h(34.0)
            .radius(8.0)
            .gap(6.0)
            .items_center()
            .justify_center()
            .fill(if selected {
                panel_bg()
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if selected {
                    overlay(0.08)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if selected {
                panel_bg()
            } else {
                overlay(0.04)
            })
            .on_press(move |s: &mut AppState, tx: &mut Tx| s.set_theme(mode, tx))
            .child(icon(mode.icon(), 15.0).color(if selected { accent_fg } else { muted() }))
            .child(text(mode.label()).font(T_SMALL).color(if selected {
                foreground()
            } else {
                text2()
            }));
        if selected {
            option = option.shadow(2.0, 6.0, black(if dark { 0.24 } else { 0.09 }));
        }
        theme_buttons = theme_buttons.child(option);
    }

    let current_palette = s.prefs.color_theme;
    let mut palette_cards = row().w_full().gap(8.0).flex_wrap();
    for theme in ColorTheme::ALL {
        let selected = current_palette == theme;
        let (pbg, psurface, pacc) = theme.preview(dark);
        let mut label_row = row()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                text(theme.label())
                    .font(rune::tok::TextStyle::new(11.5, 650.0))
                    .color(if selected { foreground() } else { text2() }),
            );
        if selected {
            label_row = label_row.child(icon(&icons::CHECK, 12.0).color(accent_ink(accent)));
        }
        palette_cards = palette_cards.child(
            col()
                .key(format!("palette-option-{}", theme.key()))
                .role("button")
                .label(format!("配色主题：{}", theme.label()))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w(133.0)
                .h(74.0)
                .px(7.0)
                .py(7.0)
                .gap(6.0)
                .radius(10.0)
                .items_center()
                .fill(if selected {
                    accent.alpha(0.06)
                } else {
                    overlay(0.025)
                })
                .border(
                    if selected { 1.4 } else { 1.0 },
                    if selected {
                        accent.alpha(0.55)
                    } else {
                        overlay(0.075)
                    },
                )
                .hover_fill(if selected {
                    accent.alpha(0.09)
                } else {
                    overlay(0.05)
                })
                .on_press(move |s: &mut AppState, tx: &mut Tx| s.set_color_theme(theme, tx))
                .child(
                    row()
                        .w_full()
                        .h(34.0)
                        .px(7.0)
                        .gap(5.0)
                        .items_center()
                        .radius(7.0)
                        .fill(hex(pbg))
                        .border(1.0, overlay(0.12))
                        .child(el().size(9.0, 9.0).radius(4.5).fill(hex(psurface)))
                        .child(el().size(9.0, 9.0).radius(4.5).fill(hex(pacc)))
                        .child(el().size(9.0, 9.0).radius(4.5).fill(if dark {
                            hex(0xe8edf5)
                        } else {
                            hex(0x1a2230)
                        })),
                )
                .child(label_row),
        );
    }

    let appearance = col()
        .w_full()
        .gap(8.0)
        .child(section_label("外观主题"))
        .child(theme_buttons)
        .child(section_label("配色主题"))
        .child(palette_cards)
        .child(
            text(format!(
                "配色：{} · {}",
                current_palette.label(),
                current_palette.desc()
            ))
            .font(T_MICRO)
            .color(muted())
            .px(2.0),
        )
        .child(
            text(format!("当前生效：{effective} · {}配色", current_palette.label()))
                .font(T_MICRO)
                .color(muted())
                .px(2.0),
        )
        .child(section_label("桌面网格"))
        .child(grid_size_control(s, accent))
        .child(section_label("界面透明度"))
        .child(ui_opacity_control(s, accent))
        .child(section_label("动效"))
        .child({
            let current_motion = s.prefs.motion;
            let mut motion_buttons = row()
                .w_full()
                .gap(3.0)
                .padding(3.0)
                .radius(11.0)
                .fill(overlay(0.05))
                .border(1.0, overlay(0.06));
            for pref in [MotionPref::System, MotionPref::Reduce, MotionPref::Full] {
                let selected = current_motion == pref;
                motion_buttons = motion_buttons.child(
                    el().key(format!("motion-option-{}", pref.key()))
                        .role("button")
                        .label(format!("减少动效：{}", pref.label()))
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .grow(1.0)
                        .h(34.0)
                        .radius(8.0)
                        .center()
                        .fill(if selected { panel_bg() } else { Color::TRANSPARENT })
                        .border(1.0, if selected { overlay(0.08) } else { Color::TRANSPARENT })
                        .hover_fill(if selected { panel_bg() } else { overlay(0.04) })
                        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.set_motion_pref(pref))
                        .child(
                            text(pref.label())
                                .font(T_SMALL)
                                .color(if selected { foreground() } else { text2() }),
                        ),
                );
            }
            col().w_full().gap(5.0)
                .child(motion_buttons)
                .child(
                    text("默认跟随系统「减少动画」；开启减少动效后移除位移、缩放与弹性。")
                        .font(T_MICRO)
                        .color(muted())
                        .px(2.0),
                )
        });

    /* ---------- 扫描与更新 ---------- */
    let auto_check = s.prefs.auto_check_updates;
    let watch_running = s.prefs.watch_running;
    let show_store = s.prefs.show_store_apps;
    let behavior = col()
        .w_full()
        .gap(8.0)
        .child(section_label("扫描与更新"))
        .child(
            col()
                .w_full()
                .py(2.0)
                .radius(12.0)
                .fill(panel_muted_bg())
                .border(1.0, card_border())
                .child(toggle_row(
                    "pref-auto-check-updates",
                    "自动检查更新",
                    "扫描完成后自动通过 winget 检查可用更新",
                    auto_check,
                    accent,
                    |s| s.set_auto_check_updates(!s.prefs.auto_check_updates),
                ))
                .child(el().w_full().h(1.0).fill(overlay(0.055)))
                .child(toggle_row(
                    "pref-watch-running",
                    "检测运行中的软件",
                    "每 1.5 秒枚举系统进程，在软件列表与控制台显示运行状态",
                    watch_running,
                    accent,
                    |s| s.set_watch_running(!s.prefs.watch_running),
                ))
                .child(el().w_full().h(1.0).fill(overlay(0.055)))
                .child(toggle_row(
                    "pref-show-store-apps",
                    "显示 Store / UWP 应用",
                    "在软件库中显示计算器、记事本、终端等 Store 应用",
                    show_store,
                    accent,
                    |s| s.set_show_store_apps(!s.prefs.show_store_apps),
                )),
        );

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
    let big_picture_btn = surface_button(
        "settings-big-picture",
        if s.big_picture {
            "退出全屏"
        } else {
            "全屏模式"
        },
        true,
    )
    .on_press(|s: &mut AppState, tx: &mut Tx| s.toggle_big_picture(tx));
    let actions = col()
        .w_full()
        .gap(8.0)
        .child(section_label("立即操作"))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .child(scan_btn)
                .child(check_btn)
                .child(big_picture_btn),
        );

    /* ---------- AI 接入（OpenCode） ---------- */
    let ai_enabled = s.prefs.ai_enabled;
    let ai_running = s.ai.port.is_some();
    let ai_linked = s.ai.linked_opencode();
    let ai_service_label = match s.ai.port {
        Some(port) => format!("本地 MCP 服务：运行中 · 127.0.0.1:{port}/mcp"),
        None => "本地 MCP 服务：未启动（仅真实窗口模式启动）".to_string(),
    };
    let ai_link_btn = {
        let btn = surface_button("settings-ai-link", "接入 OpenCode", ai_running);
        if ai_running {
            btn.on_press(|s: &mut AppState, _tx: &mut Tx| s.ai_link_opencode())
        } else {
            btn
        }
    };
    let ai_unlink_btn = surface_button("settings-ai-unlink", "断开 OpenCode", true)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.ai_unlink_opencode());
    let ai_refresh_btn = surface_button("settings-ai-refresh", "重新检测", true)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.ai_refresh_opencode_status());
    let mut ai_section = col()
        .w_full()
        .gap(8.0)
        .child(section_label("AI 接入（OpenCode）"))
        .child(
            col()
                .w_full()
                .py(2.0)
                .radius(12.0)
                .fill(panel_muted_bg())
                .border(1.0, card_border())
                .child(toggle_row(
                    "pref-ai-enabled",
                    "允许本地 MCP 服务",
                    "关闭后外部 OpenCode 的查询与动作一律拒绝；服务只监听本机回环地址并需要随机令牌",
                    ai_enabled,
                    accent,
                    |s| s.set_ai_enabled(!s.prefs.ai_enabled),
                ))
                .child(el().w_full().h(1.0).fill(overlay(0.055)))
                .child(
                    col().w_full().padding(14.0).gap(6.0)
                        .child(text(ai_service_label).font(T_SMALL).color(foreground()))
                        .child(
                            text(format!(
                                "OpenCode 配置：{}（mcp.servers.appdock）",
                                if ai_linked { "已接入" } else { "未接入" }
                            ))
                            .font(T_SMALL)
                            .color(if ai_linked { ok_soft() } else { muted() }),
                        )
                        .child(
                            text("接入后在现有 OpenCode 中即可查询软件、启动软件、查看错误与进行可撤销的桌面整理；更新/卸载等高影响动作由 AppDock 原生确认弹窗二次确认。")
                                .font(T_MICRO)
                                .color(muted())
                                .wrap(),
                        )
                        .child(
                            text(format!(
                                "小坞（右下角形象入口）：{}",
                                crate::assistant::binary_status_label()
                            ))
                            .font(T_MICRO)
                            .color(muted())
                            .wrap(),
                        )
                        .child(
                            row().w_full().flex_wrap().gap(8.0)
                                .child(ai_link_btn)
                                .child(ai_unlink_btn)
                                .child(ai_refresh_btn),
                        ),
                ),
        );
    if let Some(msg) = &s.ai.status_message {
        ai_section = ai_section.child(
            text(msg.clone())
                .font(T_MICRO)
                .color(text2())
                .wrap()
                .px(2.0),
        );
    }

    /* ---------- AppDock 自身更新 ---------- */
    /* ---------- 插件 ---------- */
    let plugins = plugins_section(s, accent);

    let app_update = app_update_section(s, accent);

    /* ---------- 关于 ---------- */
    let app_count = dock.active_count();
    let icon_count = dock.active().filter(|a| a.icon_image.is_some()).count();
    let running_count = dock.running_count();
    let updates_count = dock.updates_count();

    let config_dir = crate::config_dir();
    let config_dir_label = config_dir.display().to_string();
    let brand_pixels = crate::brand_pixels();
    let brand_mark = el()
        .key("settings-brand-avatar")
        .size(40.0, 40.0)
        .pixels(&brand_pixels);

    let github_btn = el()
        .key("settings-github")
        .role("button")
        .label("打开 GitHub 仓库")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(34.0)
        .px(12.0)
        .radius(9.0)
        .center()
        .fill(overlay(0.045))
        .border(1.0, overlay(0.075))
        .hover_fill(overlay(0.08))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.open_project_page())
        .child(text("GitHub 仓库").font(T_BTN).color(foreground()));

    let folder_btn = el()
        .key("settings-open-config")
        .role("button")
        .label("打开配置目录")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(34.0)
        .px(12.0)
        .radius(9.0)
        .center()
        .fill(overlay(0.045))
        .border(1.0, overlay(0.075))
        .hover_fill(overlay(0.08))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_config_dir())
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
                .radius(12.0)
                .fill(panel_muted_bg())
                .border(1.0, card_border())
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
        .px(22.0)
        .pt(14.0)
        .pb(22.0)
        .gap(18.0)
        .child(appearance)
        .child(behavior)
        .child(actions)
        .child(ai_section)
        .child(plugins)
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

    let dialog = col()
        .key("settings-panel")
        .role("dialog")
        .label("设置")
        .w(dialog_w)
        .h(dialog_h)
        .min_h(0.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .radius(20.0)
        .shadow(20.0, 60.0, black(if dark { 0.55 } else { 0.20 }))
        .modal_tx(true, |s: &mut AppState, _tx: &mut Tx| s.settings_open = false)
        .on_escape(|s: &mut AppState, _tx: &mut Tx| s.settings_open = false)
        .child(header)
        .child(body_scroll)
        .child(
            row()
                .w_full()
                .px(22.0)
                .pt(12.0)
                .pb(14.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], overlay(0.06))
                .child(
                    text("图标与背景来自本机真实图标 · 更新由 winget 执行")
                        .font(T_MICRO)
                        .color(muted())
                        .wrap(),
                ),
        );

    el().key("settings-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(dialog)
}
