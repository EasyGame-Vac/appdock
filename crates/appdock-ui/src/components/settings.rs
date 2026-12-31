//! 设置弹窗：外观主题、扫描与运行行为、AI 接入、插件、AppDock 自身更新与关于信息。

use crate::i18n::text;
use rune::tok::TextStyle;
use rune::{Color, Cursor, Drag, El, Phase, ScrollSpec, Tx, col, el, icon, row};

use crate::AppState;
use crate::MotionPref;
use crate::SettingsSection;
use crate::ThemeMode;
use crate::console::GridSize;
use crate::plugin_market::MarketTab;
use crate::update;
use crate::components::common::accent_ink;
use crate::icons;
use crate::theme::*;

const SETTINGS_W: f32 = 860.0;
const SETTINGS_H: f32 = 640.0;

fn section_title(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::Appearance => "外观",
        SettingsSection::Desktop => "桌面",
        SettingsSection::BottomBar => "底部栏",
        SettingsSection::Behavior => "软件与运行",
        SettingsSection::Ai => "AI 与助手",
        SettingsSection::Plugins => "插件",
        SettingsSection::Guide => "引导",
        SettingsSection::About => "关于",
    }
}

fn section_icon(section: SettingsSection) -> &'static rune::Icon {
    match section {
        SettingsSection::Appearance => &icons::DESIGN,
        SettingsSection::Desktop => &icons::MONITOR,
        SettingsSection::BottomBar => &icons::GRID,
        SettingsSection::Behavior => &icons::REFRESH,
        SettingsSection::Ai => &icons::SPARKLE,
        SettingsSection::Plugins => &icons::PUZZLE,
        SettingsSection::Guide => &icons::BRAND_STAR,
        SettingsSection::About => &icons::INFO,
    }
}

pub fn settings_backdrop() -> El {
    el().key("settings-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.62))
        .transition(backdrop_fade())
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.settings_open = false;
            s.settings_language_open = false;
        })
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
    col().w_full().gap(5.0).child(buttons)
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
        // 下载中断后优先在本应用内重试；仍可从旁边按钮打开浏览器手动下载。
        AppUpdateStatus::DownloadRequired { .. } => ("重试", true, false),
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
    let mut action_buttons = row().gap(8.0).items_center().child(action_btn);
    if matches!(status, AppUpdateStatus::DownloadRequired { .. }) {
        action_buttons = action_buttons.child(
            surface_button("settings-app-update-browser", "前往下载", true).on_press(
                |s: &mut AppState, tx: &mut Tx| s.app_install_update(tx),
            ),
        );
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

    let mut card = col()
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
                .child(action_buttons),
        );
    if let Some(frac) = s.update.progress_fraction() {
        card = card.child(
            el().key("settings-app-update-progress-track")
                .w_full()
                .h(5.0)
                .radius(2.5)
                .fill(overlay(0.10))
                .child(
                    el().key("settings-app-update-progress")
                        .h(5.0)
                        .w_frac(frac)
                        .radius(2.5)
                        .fill(accent),
                ),
        );
    }

    col()
        .w_full()
        .gap(8.0)
        .child(section_label("AppDock 自身更新"))
        .child(card)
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

fn language_control(s: &AppState, accent: Color) -> El {
    let current = s.prefs.language.trim();
    let system_mode = current.is_empty() || current.eq_ignore_ascii_case("system");
    let effective_code = crate::i18n::current_locale();
    let effective_name = crate::i18n::locale_display_name(&effective_code);
    let trigger_label = if system_mode {
        crate::i18n::trf("跟随系统（{}）", &[&effective_name])
    } else {
        effective_name
    };
    let open = s.settings_language_open;
    let trigger = el()
        .key("settings-language-select")
        .role("button")
        .label(format!("{}：{}", crate::i18n::tr("语言"), trigger_label))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(36.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(10.0)
        .fill(if open { overlay(0.08) } else { overlay(0.04) })
        .border(1.0, if open { accent.alpha(0.45) } else { overlay(0.08) })
        .hover_fill(overlay(0.07))
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            if s.settings_language_open {
                s.settings_language_open = false;
            } else {
                crate::i18n::reload_external();
                s.settings_language_open = true;
            }
        })
        .child(
            text(trigger_label)
                .font(T_SMALL)
                .color(foreground())
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            icon(&icons::CHEVRON_DOWN, 14.0)
                .color(muted())
                .rotate(if open { std::f32::consts::PI } else { 0.0 }),
        );

    let mut control = col().w_full().gap(6.0).child(trigger);
    if open {
        let mut options: Vec<(String, String, bool)> = vec![(
            "system".to_string(),
            crate::i18n::tr("跟随系统"),
            system_mode,
        )];
        for info in crate::i18n::available_locales() {
            let selected = !system_mode
                && crate::i18n::normalize_tag(current)
                    == crate::i18n::normalize_tag(&info.code);
            options.push((info.code, info.name, selected));
        }
        let mut list = col()
            .key("settings-language-options")
            .w_full()
            .padding(4.0)
            .gap(2.0)
            .radius(10.0)
            .fill(panel_bg())
            .border(1.0, overlay(0.10))
            .shadow(8.0, 24.0, black(if crate::theme::is_dark() { 0.45 } else { 0.16 }));
        for (code, label, selected) in options {
            let press_code = code.clone();
            let mut item = el()
                .key(format!("language-option-{code}"))
                .role("button")
                .label(label.clone())
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w_full()
                .h(34.0)
                .px(10.0)
                .gap(8.0)
                .items_center()
                .radius(8.0)
                .fill(if selected {
                    accent.alpha(0.10)
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(overlay(0.06))
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    s.set_language(press_code.clone(), tx);
                })
                .child(
                    text(label)
                        .font(T_SMALL)
                        .color(if selected { foreground() } else { text2() })
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                );
            if selected {
                item = item.child(icon(&icons::CHECK, 13.0).color(accent_ink(accent)));
            }
            list = list.child(item);
        }
        control = control.child(list);
    }
    control = control.child(
        row()
            .w_full()
            .gap(6.0)
            .flex_wrap()
            .child(
                small_chip_button("language-open-dir", "打开语言包目录", false, false)
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_locale_dir()),
            )
            .child(
                small_chip_button("language-export-template", "导出语言包模板", false, false)
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.export_locale_template()),
            )
            .child(
                small_chip_button("language-get-more", "获取更多语言", false, false)
                    .on_press(|s: &mut AppState, _tx: &mut Tx| {
                        s.plugin_market_open(MarketTab::LocalePacks)
                    }),
            ),
    );
    control
}

fn plugins_section(s: &AppState, accent: Color) -> El {
    let total = s.plugins.plugins.len();
    let enabled = s
        .plugins
        .plugins
        .iter()
        .filter(|p| p.manifest.is_some() && p.enabled)
        .count();
    let summary = format!("已启用 {enabled} / {total} 个插件");
    let open_btn = small_chip_button("settings-plugins-open-center", "打开插件管理", true, false)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.plugin_market_open(MarketTab::Installed));
    let dir_btn = small_chip_button("settings-plugins-open", "打开插件目录", false, false)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.plugin_open_dir());
    col()
        .w_full()
        .gap(8.0)
        .child(section_label("插件"))
        .child(
            col()
                .key("settings-plugins-summary")
                .w_full()
                .padding(12.0)
                .gap(6.0)
                .radius(12.0)
                .fill(panel_muted_bg())
                .border(1.0, card_border())
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            el().size(32.0, 32.0)
                                .radius(9.0)
                                .fill(accent.alpha(0.10))
                                .border(1.0, accent.alpha(0.18))
                                .center()
                                .child(icon(&icons::PUZZLE, 16.0).color(accent_ink(accent))),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(text("插件中心").font(T_SIDE_ITEM).color(foreground()))
                                .child(
                                    text(summary)
                                        .font(T_MICRO)
                                        .color(text2())
                                        .truncate(),
                                ),
                        )
                        .child(open_btn)
                        .child(dir_btn),
                )
                ,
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
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.settings_open = false;
            s.settings_language_open = false;
        })
        .child(icon(&icons::CLOSE, 16.0).color(text2()));

    let header = row()
        .w_full()
        .pt(18.0)
        .px(22.0)
        .pb(12.0)
        .justify_between()
        .items_start()
        .gap(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.06))
        .child(
            col()
                .gap(4.0)
                .child(text("SETTINGS").font(T_DRAWER_EYEBROW).color(accent_fg))
                .child(
                    text("设置")
                        .font(rune::tok::TextStyle::new(22.0, 750.0).tracking(-0.3))
                        .color(foreground()),
                )
        )
        .child(close_btn);

    /* ---------- 外观主题 ---------- */
    let current = s.prefs.theme;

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
    let selected_plugin_theme = s.prefs.plugin_theme.as_ref();
    let mut palette_cards = row().w_full().gap(8.0).flex_wrap();
    for theme in ColorTheme::ALL {
        let selected = selected_plugin_theme.is_none() && current_palette == theme;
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

    let plugin_themes = s.plugins.enabled_themes();
    let mut plugin_theme_cards = row().w_full().gap(8.0).flex_wrap();
    for (theme, manifest) in &plugin_themes {
        let selected = selected_plugin_theme.is_some_and(|sel| {
            sel.plugin_id == manifest.id && sel.theme_id == theme.id
        });
        let pal = if dark { &theme.dark } else { &theme.light };
        let (pbg, psurface, pacc) = (pal.bg, pal.topbar, pal.accent);
        let mut label_row = row()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                text(theme.name.clone())
                    .font(rune::tok::TextStyle::new(11.5, 650.0))
                    .color(if selected { foreground() } else { text2() })
                    .truncate(),
            );
        if selected {
            label_row = label_row.child(icon(&icons::CHECK, 12.0).color(accent_ink(accent)));
        }
        let plugin_id = manifest.id.clone();
        let theme_id = theme.id.clone();
        plugin_theme_cards = plugin_theme_cards.child(
            col()
                .key(format!(
                    "palette-option-plugin-{}-{}",
                    manifest.id, theme.id
                ))
                .role("button")
                .label(format!(
                    "插件配色主题：{}（插件 {}）",
                    theme.name, manifest.name
                ))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w(156.0)
                .h(88.0)
                .px(7.0)
                .py(7.0)
                .gap(5.0)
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
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    s.set_plugin_theme(&plugin_id, &theme_id, tx)
                })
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
                .child(label_row)
                .child(
                    text(format!("插件 · {}", manifest.name))
                        .font(T_MICRO)
                        .color(muted())
                        .truncate(),
                ),
        );
    }

    let mut plugin_theme_ui = if plugin_themes.is_empty() {
        col().w_full()
    } else {
        col().w_full().gap(8.0).child(section_label("插件主题"))
    };
    if !plugin_themes.is_empty() {
        plugin_theme_ui = plugin_theme_ui.child(plugin_theme_cards);
    }

    let appearance = col()
        .w_full()
        .gap(8.0)
        .child(section_label("语言"))
        .child(language_control(s, accent))
        .child(section_label("外观主题"))
        .child(theme_buttons)
        .child(section_label("配色主题"))
        .child(palette_cards)
        .child(plugin_theme_ui)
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
            col().w_full().child(motion_buttons)
        });

    /* ---------- 桌面 ---------- */
    use crate::desktop_host::Host;
    let session = &s.console.desktop_session;
    let preview_active = session.active();
    let embedded = s.embedded_desktop;
    let big_picture = s.big_picture;
    let watch_running = s.prefs.watch_running;
    let show_store = s.prefs.show_store_apps;
    let auto_check_updates = s.prefs.auto_check_updates;
    // 布局与窗口大小：桌面布局会随窗口尺寸变化，这里可把当前布局 + 窗口大小一起保存/恢复。
    let (cur_w, cur_h) = s.current_window_size();
    let saved_summary = s.console.saved_layout.as_ref().map(|saved| {
        format!("已保存布局：{}×{}（{} 项）", saved.window_width, saved.window_height, saved.items.len())
    });
    let layout_desc = match &saved_summary {
        Some(summary) => format!("当前窗口 {}×{} · {summary}", cur_w, cur_h),
        None => format!("当前窗口 {}×{} · 尚未保存布局", cur_w, cur_h),
    };
    let save_layout_btn = surface_button("settings-save-layout", "保存布局与窗口大小", true)
        .on_press(|s: &mut AppState, tx: &mut Tx| s.save_layout_with_window(tx));
    let save_layout_section = col()
        .w_full()
        .gap(6.0)
        .child(section_label("布局与窗口"))
        .child(
            text(layout_desc)
                .font(T_MICRO)
                .color(muted())
                .wrap()
                .px(2.0),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .child(save_layout_btn)
                .child(
                    surface_button("settings-restore-layout", "恢复已保存布局", saved_summary.is_some())
                        .on_press(|s: &mut AppState, tx: &mut Tx| s.restore_saved_layout_and_window(tx)),
                )
                .child(
                    surface_button("settings-restore-default-layout", "恢复默认布局", true)
                        .on_press(|s: &mut AppState, tx: &mut Tx| s.restore_default_layout_and_window(tx)),
                ),
        )
        .child(
            text("保存布局会把当前桌面项的尺寸/槽位、网格档位、固定项与窗口大小一起记下；恢复时同时还原布局并调整窗口大小。")
                .font(T_MICRO)
                .color(muted())
                .wrap()
                .px(2.0),
        );
    let mut choices = row().w_full().flex_wrap().gap(6.0);
    let mut selected_host = Host::Application;
    for (key, host) in [
        ("host-window", Host::Application),
        ("host-floating", Host::Floating),
        ("host-work-area", Host::WorkArea),
    ] {
        let selected = session.host() == host;
        if selected {
            selected_host = host;
        }
        let mut button = surface_button(key, host.label(), !big_picture);
        if selected {
            button = button.fill(accent.alpha(0.14)).border(1.0, accent.alpha(0.5));
        } else if !big_picture {
            button = button.on_press(move |s: &mut AppState, tx: &mut Tx| s.switch_host(host, tx));
        }
        choices = choices.child(button);
    }
    let hint = if big_picture && !preview_active && !embedded {
        "请先按 F11 退出全屏，再切换显示方式。"
    } else {
        match selected_host {
            Host::Application => "普通应用窗口，显示在任务栏和 Alt+Tab 中，可自由移动和缩放。",
            Host::Floating => "桌面小窗：保持当前窗口大小，不占任务栏和 Alt+Tab，失焦后自动置底。",
            Host::WorkArea => "铺满工作区：铺满目标屏幕可用工作区并保留系统任务栏，桌面常驻显示（失焦置底，Win+D 不隐藏）。",
        }
    };
    let target_pos = s.target_display().map(|display| display.position);
    let displayed = rune::displays();
    let mut target_screens = row().w_full().flex_wrap().gap(6.0);
    for (i, display) in displayed.iter().enumerate() {
        let selected = target_pos == Some(display.position);
        let label = format!(
            "{} {} · {}×{}",
            if display.primary { "主屏" } else { "副屏" },
            i + 1,
            display.size.0,
            display.size.1
        );
        let position = display.position;
        let mut button = el()
            .key(format!("desktop-display-{i}"))
            .role("button")
            .label(format!("目标屏幕：{label}"))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(36.0)
            .px(12.0)
            .radius(9.0)
            .center()
            .fill(if selected { accent.alpha(0.16) } else { overlay(0.06) })
            .border(1.0, if selected { accent.alpha(0.55) } else { overlay(0.08) })
            .hover_fill(overlay(0.12))
            .child(
                text(label)
                    .font(T_SMALL)
                    .color(if selected { foreground() } else { text2() }),
            );
        if !selected && !big_picture {
            button = button.on_press(move |s: &mut AppState, tx: &mut Tx| {
                s.set_desktop_display(position, tx)
            });
        }
        target_screens = target_screens.child(button);
    }
    let preview = col().w_full().gap(6.0)
        .child(section_label("显示方式"))
        .child(choices)
        .child(text(hint).font(T_MICRO).color(muted()).wrap().px(2.0))
        .child(section_label("目标屏幕"))
        .child(target_screens)
        .child(text("用于桌面小窗与铺满工作区；当前已在预览时会立即移动到所选屏幕。")
            .font(T_MICRO).color(muted()).wrap().px(2.0))
        .child(text("所选显示方式与目标屏幕会保存并在下次启动时自动恢复；预览模式共享当前桌面布局，按 Esc 返回应用窗口。")
            .font(T_MICRO).color(muted()).wrap().px(2.0))
        .child(toggle_row("preview-dock", "预览时显示底部应用栏", s.prefs.preview_show_dock, accent,
            |s| s.set_preview_show_dock(!s.prefs.preview_show_dock)))
        .child(toggle_row("preview-assistant", "预览时显示小坞", s.prefs.preview_show_assistant, accent,
            |s| s.set_preview_show_assistant(!s.prefs.preview_show_assistant)));
    let grid_section = col()
        .w_full()
        .gap(6.0)
        .child(section_label("桌面网格"))
        .child(grid_size_control(s, accent));
    let mut desktop = col().w_full().gap(16.0).child(grid_section);
    if !embedded && !preview_active {
        desktop = desktop.child(save_layout_section);
    }
    if embedded {
        desktop = desktop.child(
            col()
                .w_full()
                .gap(6.0)
                .child(section_label("副屏桌面"))
                .child(text("AppDock 铺满可用工作区，保留 Windows 任务栏。其他窗口最大化时会覆盖桌面应用栏。")
                    .font(T_SMALL).color(text2()).wrap()),
        );
    } else {
        desktop = desktop.child(preview);
    }
    let bottom_bar = col().w_full().gap(8.0)
        .child(section_label("底部栏图标"))
        .child(toggle_row("bar-reorder", "允许拖动固定应用排序", s.prefs.dock_reorder, accent,
            |s| s.set_dock_reorder(!s.prefs.dock_reorder)))
        .child(toggle_row("bar-running", "显示未固定的运行中应用", s.prefs.dock_running, accent,
            |s| s.set_dock_running(!s.prefs.dock_running)))
        .child(text("检测运行中的软件在「软件与运行」中设置。单击应用图标返回最近使用的窗口，右键可选择其他窗口或管理应用。")
            .font(T_MICRO).color(muted()).wrap());
    let behavior = col()
        .w_full()
        .gap(8.0)
        .child(section_label("软件扫描与运行"))
        .child(
            col()
                .w_full()
                .py(2.0)
                .radius(12.0)
                .fill(panel_muted_bg())
                .border(1.0, card_border())
                .child(toggle_row(
                    "pref-watch-running",
                    "检测运行中的软件",
                    watch_running,
                    accent,
                    |s| s.set_watch_running(!s.prefs.watch_running),
                ))
                .child(el().w_full().h(1.0).fill(overlay(0.055)))
                .child(toggle_row(
                    "pref-show-store-apps",
                    "显示 Store / UWP 应用",
                    show_store,
                    accent,
                    |s| s.set_show_store_apps(!s.prefs.show_store_apps),
                ))
                .child(el().w_full().h(1.0).fill(overlay(0.055)))
                .child(toggle_row(
                    "pref-auto-check-updates",
                    "自动检查软件更新",
                    auto_check_updates,
                    accent,
                    |s| s.set_auto_check_updates(!s.prefs.auto_check_updates),
                )),
        );

    /* ---------- 立即操作 ---------- */
    let scanning = dock.scanning;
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
    let actions = col()
        .w_full()
        .gap(8.0)
        .child(section_label("立即操作"))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .child(scan_btn),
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

    // MCP 权限策略选择：询问（默认）/ 谨慎 / 全权负责。
    let current_mode = crate::ai::McpPermissionMode::parse(Some(s.prefs.mcp_permission_mode.key()));
    let mut mode_buttons = row().w_full().flex_wrap().gap(8.0);
    for mode in [
        crate::ai::McpPermissionMode::Ask,
        crate::ai::McpPermissionMode::Cautious,
        crate::ai::McpPermissionMode::Full,
    ] {
        let selected = mode == current_mode;
        let label = mode.label().to_string();
        mode_buttons = mode_buttons.child(
            el().key(format!("settings-mcp-mode-{}", mode.key()))
                .role("button")
                .label(label.clone())
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(32.0)
                .px(12.0)
                .radius(8.0)
                .fill(if selected { accent } else { overlay(0.05) })
                .border(1.0, if selected { accent } else { overlay(0.10) })
                .hover_brightness(1.06)
                .press_scale(0.98)
                .center()
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.set_mcp_permission_mode(mode))
                .child(text(label).font(T_SMALL).color(if selected { Color::WHITE } else { foreground() })),
        );
    }
    ai_section = ai_section.child(
        col().w_full().gap(6.0).py(2.0)
            .child(
                text("MCP 权限策略")
                    .font(T_SMALL)
                    .color(text2()),
            )
            .child(mode_buttons)
            .child(
                text(current_mode.description())
                    .font(T_MICRO)
                    .color(muted())
                    .wrap(),
            ),
    );

    let overrides = &s.prefs.mcp_tool_overrides;
    let mut ai_perm_table = col().w_full().gap(4.0);
    for entry in crate::ai::tool_permission_overview(current_mode, overrides) {
        let (tone, tone_soft) = match entry.effective {
            crate::ai::EffectivePermission::Direct => (ok_soft(), overlay(0.05)),
            crate::ai::EffectivePermission::Confirm => (warn_soft(), overlay(0.05)),
        };
        let name = entry.name.clone();
        let is_readonly = entry.permission == crate::ai::ToolPermission::ReadOnly;
        let default_text = if entry.permission == crate::ai::ToolPermission::ReadOnly {
            "只读（始终直接执行）".to_string()
        } else {
            format!("默认：{}", entry.permission.label())
        };
        let effective_text = format!("当前： {}", entry.effective.label());
        let override_label = if entry.overridden { "恢复默认" } else if entry.effective == crate::ai::EffectivePermission::Direct { "改为需确认" } else { "改为直接执行" };
        let override_value = match entry.effective {
            crate::ai::EffectivePermission::Direct => "confirm",
            crate::ai::EffectivePermission::Confirm => "direct",
        };
        let mut row_controls = row().w_full().items_center().gap(6.0)
            .child(
                text(entry.title.clone())
                    .font(T_SMALL)
                    .color(foreground())
                    .grow(1.0)
                    .truncate(),
            )
            .child(
                text(effective_text)
                    .font(T_MICRO)
                    .color(tone),
            );
        if !is_readonly {
            row_controls = row_controls.child(
                el().key(format!("settings-mcp-override-{}", entry.name))
                    .role("button")
                    .label(format!("{override_label}：{}", entry.name))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(26.0)
                    .px(8.0)
                    .radius(7.0)
                    .fill(overlay(0.05))
                    .border(1.0, overlay(0.10))
                    .hover_fill(overlay(0.10))
                    .center()
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        if s.prefs.mcp_tool_overrides.contains_key(&name) {
                            s.set_mcp_tool_override(&name, None);
                        } else {
                            s.set_mcp_tool_override(&name, Some(override_value));
                        }
                    })
                    .child(text(override_label).font(T_MICRO).color(foreground())),
            );
        }
        ai_perm_table = ai_perm_table.child(
            col().w_full().gap(2.0).padding(8.0).radius(8.0).fill(tone_soft)
                .child(row_controls)
                .child(
                    text(format!(
                        "{} · {} · {}{}",
                        entry.name,
                        default_text,
                        entry.detail,
                        if entry.overridden { " · 已手动覆盖" } else { "" }
                    ))
                    .font(T_MICRO)
                    .color(muted())
                    .wrap(),
                ),
        );
    }
    ai_section = ai_section.child(
        col().w_full().gap(6.0).py(2.0)
            .child(
                text("MCP 工具权限总览（只读 / 直接执行 / 需要确认，可逐项覆盖）")
                    .font(T_SMALL)
                    .color(text2()),
            )
            .child(
                text("点击每行右侧按钮可把该工具单独改为「直接执行」或「需要确认」，再次点击恢复跟随全局策略。")
                    .font(T_MICRO)
                    .color(muted())
                    .wrap(),
            )
            .child(ai_perm_table),
    );

    /* ---------- AppDock 自身更新 ---------- */
    /* ---------- 插件 ---------- */
    let plugins = plugins_section(s, accent);

    let app_update = app_update_section(s, accent);

    /* ---------- 关于 ---------- */
    let app_count = dock.active_count();
    let icon_count = dock.active().filter(|a| a.icon_image.is_some()).count();
    let running_count = dock.running_count();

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
                                        "版本 {}",
                                        update::CURRENT_VERSION
                                    ))
                                        .font(T_SMALL)
                                        .color(muted()),
                                ),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap(6.0)
                        .child(stat_chip(format!("软件 {app_count}")))
                        .child(stat_chip(format!("真实图标 {icon_count}")))
                        .child(stat_chip(format!("运行中 {running_count}"))),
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
                    toggle_row(
                        "settings-telemetry-enabled",
                        "帮助改进 AppDock",
                        s.prefs.telemetry_enabled,
                        accent,
                        |s| s.set_telemetry_enabled(!s.prefs.telemetry_enabled),
                    ),
                )
                .child(
                    text(format!("配置目录：{config_dir_label}"))
                        .font(T_MICRO)
                        .color(muted())
                        .wrap()
                        .max_lines(2),
                ),
        );

    /* ---------- 引导 ---------- */
    let guide = col()
        .w_full()
        .gap(12.0)
        .child(
            col()
                .w_full()
                .padding(16.0)
                .gap(10.0)
                .radius(12.0)
                .fill(panel_muted_bg())
                .border(1.0, card_border())
                .child(
                    row()
                        .items_center()
                        .gap(11.0)
                        .child(
                            el().size(40.0, 40.0)
                                .radius(11.0)
                                .fill(accent.alpha(0.12))
                                .center()
                                .child(icon(&icons::BRAND_STAR, 20.0).color(accent_fg)),
                        )
                        .child(
                            col()
                                .gap(3.0)
                                .child(
                                    text("首次启动引导向导")
                                        .font(TextStyle::new(13.0, 700.0))
                                        .color(foreground()),
                                )
                                .child(
                                    text(if s.prefs.onboarding_done {
                                        "已完成首次引导"
                                    } else {
                                        "尚未完成首次引导"
                                    })
                                        .font(T_MICRO)
                                        .color(muted()),
                                ),
                        ),
                )
                .child(
                    text("引导会带你完成外观、桌面网格、常用行为与隐私设置，并介绍桌面和常用操作。")
                        .font(T_MICRO)
                        .color(muted())
                        .wrap(),
                )
                .child(
                    text("首次启动时会自动打开；之后也可以随时从这里重新查看，不会重置已有设置。")
                        .font(T_MICRO)
                        .color(muted())
                        .wrap(),
                ),
        )
        .child(
            el().key("settings-open-onboarding")
                .role("button")
                .label("重新打开引导向导")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(36.0)
                .px(14.0)
                .min_w(124.0)
                .radius(9.0)
                .center()
                .fill(accent)
                .hover_brightness(1.06)
                .press_scale(0.985)
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_onboarding())
                .child(text("重新打开引导向导").font(T_BTN).color(Color::WHITE)),
        );

    let selected_section = s.settings_section;
    let mut sidebar = col()
        .key("settings-nav")
        .w(220.0)
        .h_full()
        .min_h(0.0)
        .padding(12.0)
        .gap(5.0)
        .fill(overlay(0.025))
        .border_sides([0.0, 0.0, 0.0, 1.0], overlay(0.06));
    for section in SettingsSection::ALL {
        let active = selected_section == section;
        let ic = section_icon(section);
        sidebar = sidebar.child(
            col()
                .key(format!("settings-nav-{}", section.key()))
                .role("button")
                .label(format!("设置分类：{}", section_title(section)))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w_full()
                .padding(9.0)
                .gap(2.0)
                .radius(10.0)
                .fill(if active {
                    accent.alpha(0.12)
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if active {
                        accent.alpha(0.24)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover_fill(if active {
                    accent.alpha(0.16)
                } else {
                    overlay(0.05)
                })
                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    s.settings_section = section;
                    s.settings_language_open = false;
                })
                .child(
                    row()
                        .w_full()
                        .gap(9.0)
                        .items_center()
                        .child(
                            el().size(28.0, 28.0)
                                .radius(8.0)
                                .fill(if active {
                                    accent.alpha(0.16)
                                } else {
                                    overlay(0.045)
                                })
                                .center()
                                .child(icon(ic, 15.0).color(if active {
                                    accent_ink(accent)
                                } else {
                                    text2()
                                })),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(1.0)
                                .child(
                                    text(section_title(section))
                                        .font(TextStyle::new(
                                            12.5,
                                            if active { 700.0 } else { 550.0 },
                                        ))
                                        .color(if active {
                                            foreground()
                                        } else {
                                            text2()
                                        })
                                        .truncate(),
                                )
                        ),
                ),
        );
    }

    let selected_content = match selected_section {
        SettingsSection::Appearance => appearance,
        SettingsSection::Desktop => desktop,
        SettingsSection::BottomBar => bottom_bar,
        SettingsSection::Behavior => col()
            .w_full()
            .gap(16.0)
            .child(behavior)
            .child(actions)
            .child(app_update),
        SettingsSection::Ai => ai_section,
        SettingsSection::Plugins => plugins,
        SettingsSection::Guide => guide,
        SettingsSection::About => about,
    };
    let selected_icon = section_icon(selected_section);
    let content_header = row()
        .w_full()
        .gap(10.0)
        .items_center()
        .child(
            el().size(36.0, 36.0)
                .radius(10.0)
                .fill(accent.alpha(0.12))
                .center()
                .child(icon(selected_icon, 18.0).color(accent_ink(accent))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(section_title(selected_section))
                        .font(TextStyle::new(17.0, 720.0).tracking(-0.2))
                        .color(foreground()),
                )
        );
    let content_body = col()
        .key("settings-content")
        .w_full()
        .shrink_by(0.0)
        .px(22.0)
        .py(16.0)
        .gap(16.0)
        .child(content_header)
        .child(selected_content);
    let content_scroll = col()
        .key("settings-scroll")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(content_body);
    let body = row()
        .key("settings-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(sidebar)
        .child(content_scroll);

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
        .modal_tx(true, |s: &mut AppState, _tx: &mut Tx| {
            s.settings_open = false;
            s.settings_language_open = false;
        })
        .on_escape(|s: &mut AppState, _tx: &mut Tx| {
            if s.settings_language_open {
                s.settings_language_open = false;
            } else {
                s.settings_open = false;
            }
        })
        .child(header)
        .child(body);

    el().key("settings-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(dialog)
}
