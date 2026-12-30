//! 首次启动引导向导：欢迎、外观、常用行为与隐私、快速上手。

use crate::components::common::accent_ink;
use crate::desktop_host::Host;
use crate::i18n::text;
use crate::theme::*;
use crate::{AppState, ThemeMode, console::GridSize};
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, ScrollSpec, Tx, col, el, icon, row};

const ONBOARDING_W: f32 = 620.0;
const ONBOARDING_H: f32 = 600.0;

/// 引导向导的步骤；数组顺序即前后翻页顺序。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OnboardingStep {
    #[default]
    Welcome,
    Appearance,
    Display,
    Behavior,
    QuickStart,
}

impl OnboardingStep {
    pub const ALL: [OnboardingStep; 5] = [
        OnboardingStep::Welcome,
        OnboardingStep::Appearance,
        OnboardingStep::Display,
        OnboardingStep::Behavior,
        OnboardingStep::QuickStart,
    ];

    pub fn key(self) -> &'static str {
        match self {
            OnboardingStep::Welcome => "welcome",
            OnboardingStep::Appearance => "appearance",
            OnboardingStep::Display => "display",
            OnboardingStep::Behavior => "behavior",
            OnboardingStep::QuickStart => "quick_start",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            OnboardingStep::Welcome => "欢迎",
            OnboardingStep::Appearance => "外观",
            OnboardingStep::Display => "显示方式",
            OnboardingStep::Behavior => "体验与隐私",
            OnboardingStep::QuickStart => "快速上手",
        }
    }
}

/// 引导向导的运行时状态（开关与当前步骤）；是否已完成保存在 `Preferences`。
#[derive(Clone, Debug, Default)]
pub struct OnboardingState {
    pub open: bool,
    pub step: OnboardingStep,
    /// 首次启动阶段：主窗口缩小为独立引导小窗，只渲染向导内容。
    pub startup: bool,
    /// 引导结束后由主循环负责把窗口恢复为完整主界面尺寸并应用持久化显示方式。
    pub restore_main_window: bool,
}

pub fn onboarding_backdrop() -> El {
    el().key("onboarding-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.66))
        .transition(backdrop_fade())
}

fn section_label(label: &'static str) -> El {
    text(label)
        .font(TextStyle::new(11.0, 700.0).tracking(1.2))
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
        .py(10.0)
        .radius(10.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.055))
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
                                .font(TextStyle::new(12.5, 650.0))
                                .color(foreground()),
                        )
                        .child(text(desc).font(T_MICRO).color(muted()).wrap()),
                )
                .child(toggle_switch(on, accent)),
        )
}

fn feature_row(
    ic: &'static rune::Icon,
    title: &'static str,
    desc: &'static str,
    accent: Color,
) -> El {
    row()
        .w_full()
        .padding(12.0)
        .gap(12.0)
        .radius(12.0)
        .items_center()
        .fill(panel_muted_bg())
        .border(1.0, card_border())
        .child(
            el().size(36.0, 36.0)
                .radius(10.0)
                .fill(accent.alpha(0.12))
                .center()
                .child(icon(ic, 18.0).color(accent_ink(accent))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(title)
                        .font(TextStyle::new(12.5, 700.0))
                        .color(foreground()),
                )
                .child(text(desc).font(T_MICRO).color(muted()).wrap()),
        )
}

fn step_welcome() -> El {
    let accent = accent();
    let brand = crate::brand_pixels();
    col()
        .key("onboarding-welcome")
        .w_full()
        .gap(12.0)
        .items_center()
        .child(
            el().key("onboarding-brand")
                .size(64.0, 64.0)
                .pixels(&brand),
        )
        .child(
            text("欢迎使用 AppDock")
                .font(TextStyle::new(23.0, 800.0).tracking(-0.3))
                .color(foreground()),
        )
        .child(
            text("把常用软件和桌面整理成顺手的工作台。花一分钟完成基础设置，之后可随时从设置重新打开这份引导。")
                .font(T_MODAL_BODY)
                .color(text2())
                .align(Align::Center)
                .wrap()
                .max_w(460.0),
        )
        .child(
            col()
                .w_full()
                .gap(8.0)
                .mt(4.0)
                .child(feature_row(
                    &crate::icons::CONSOLE,
                    "控制台桌面",
                    "像手机桌面一样摆放应用、文件夹和小组件，支持分页、编辑与一键整理。",
                    accent,
                ))
                .child(feature_row(
                    &crate::icons::GRID,
                    "软件库与更新",
                    "统一管理本机软件，扫描、启动、卸载和更新都在一个地方完成。",
                    accent,
                ))
                .child(feature_row(
                    &crate::icons::SPARKLE,
                    "小坞助手与插件",
                    "通过小坞用自然语言整理桌面，按需安装外部插件扩展能力。",
                    accent,
                )),
        )
}

fn step_appearance(s: &AppState, accent: Color, dark: bool) -> El {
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
        let option = el()
            .key(format!("onboarding-theme-{}", mode.key()))
            .role("button")
            .label(format!("主题：{}", mode.label()))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .grow(1.0)
            .h(36.0)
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
            .hover_fill(if selected { panel_bg() } else { overlay(0.04) })
            .on_press(move |s: &mut AppState, tx: &mut Tx| s.set_theme(mode, tx))
            .child(icon(mode.icon(), 15.0).color(if selected {
                accent_ink(accent)
            } else {
                muted()
            }))
            .child(text(mode.label()).font(T_SMALL).color(if selected {
                foreground()
            } else {
                text2()
            }));
        theme_buttons = theme_buttons.child(option);
    }

    let current_palette = s.prefs.color_theme;
    let selected_plugin_theme = s.prefs.plugin_theme.as_ref();
    let mut palette_cards = row().w_full().gap(6.0).flex_wrap();
    for palette in ColorTheme::ALL {
        let selected = selected_plugin_theme.is_none() && current_palette == palette;
        let (pbg, psurface, pacc) = palette.preview(dark);
        palette_cards = palette_cards.child(
            col()
                .key(format!("onboarding-palette-{}", palette.key()))
                .role("button")
                .label(format!("配色主题：{}", palette.label()))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w(86.0)
                .h(58.0)
                .px(6.0)
                .py(6.0)
                .gap(5.0)
                .radius(9.0)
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
                .on_press(move |s: &mut AppState, tx: &mut Tx| s.set_color_theme(palette, tx))
                .child(
                    row()
                        .w_full()
                        .h(26.0)
                        .px(5.0)
                        .gap(4.0)
                        .items_center()
                        .radius(6.0)
                        .fill(hex(pbg))
                        .border(1.0, overlay(0.12))
                        .child(el().size(7.0, 7.0).radius(3.5).fill(hex(psurface)))
                        .child(el().size(7.0, 7.0).radius(3.5).fill(hex(pacc)))
                        .child(el().size(7.0, 7.0).radius(3.5).fill(if dark {
                            hex(0xe8edf5)
                        } else {
                            hex(0x1a2230)
                        })),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(palette.label())
                                .font(TextStyle::new(10.5, 650.0))
                                .color(if selected { foreground() } else { text2() })
                                .truncate(),
                        )
                        .child(if selected {
                            icon(&crate::icons::CHECK, 11.0).color(accent_ink(accent))
                        } else {
                            el().size(0.0, 0.0)
                        }),
                ),
        );
    }

    let current_grid = s.console.grid_size;
    let mut grid_buttons = row()
        .w_full()
        .gap(6.0)
        .padding(3.0)
        .radius(11.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.06));
    for size in GridSize::ALL {
        let selected = current_grid == size;
        grid_buttons =
            grid_buttons.child(
                col()
                    .key(format!("onboarding-grid-{}", size.key()))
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
                    .hover_fill(if selected { panel_bg() } else { overlay(0.04) })
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| s.set_grid_size(size))
                    .child(text(size.label()).font(TextStyle::new(13.0, 700.0)).color(
                        if selected {
                            accent_ink(accent)
                        } else {
                            foreground()
                        },
                    ))
                    .child(text(size.desc()).font(T_MICRO).color(muted()).truncate()),
            );
    }

    col()
        .w_full()
        .gap(8.0)
        .child(section_label("外观主题"))
        .child(theme_buttons)
        .child(section_label("配色主题"))
        .child(palette_cards)
        .child(section_label("桌面网格"))
        .child(grid_buttons)
        .child(
            text("这些设置会立即生效，也可以稍后在「设置 → 外观」中修改。")
                .font(T_MICRO)
                .color(muted())
                .wrap(),
        )
}

fn step_display(s: &AppState, accent: Color) -> El {
    let current = s.prefs.desktop_host;
    let mut host_cards = col().w_full().gap(6.0);
    for host in [Host::Application, Host::Floating, Host::WorkArea] {
        let selected = current == host;
        let desc = match host {
            Host::Application => {
                "普通应用窗口，显示在任务栏和 Alt+Tab 中，可自由移动和缩放。"
            }
            Host::Floating => {
                "桌面小窗：保持窗口大小，不占任务栏和 Alt+Tab，失焦后自动置底。"
            }
            Host::WorkArea => {
                "铺满工作区：最大化到 Windows 可用工作区并保留系统任务栏，失焦后置底。"
            }
        };
        host_cards = host_cards.child(
            col()
                .key(format!("onboarding-host-{}", host.key()))
                .role("button")
                .label(format!("显示方式：{}", host.label()))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(4.0)
                .radius(10.0)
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
                        overlay(0.06)
                    },
                )
                .hover_fill(if selected {
                    accent.alpha(0.09)
                } else {
                    overlay(0.05)
                })
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.set_desktop_host_pref(host))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(10.0)
                        .child(
                            el().size(16.0, 16.0)
                                .radius(8.0)
                                .fill(if selected { accent } else { Color::TRANSPARENT })
                                .border(
                                    1.0,
                                    if selected { accent } else { overlay(0.25) },
                                ),
                        )
                        .child(
                            text(host.label())
                                .font(TextStyle::new(12.5, 700.0))
                                .color(if selected { foreground() } else { text2() }),
                        )
                        .child(if selected {
                            icon(&crate::icons::CHECK, 14.0).color(accent_ink(accent))
                        } else {
                            el().size(0.0, 0.0)
                        }),
                )
                .child(
                    text(desc)
                        .font(T_MICRO)
                        .color(muted())
                        .wrap()
                        .pl(26.0),
                ),
        );
    }

    let displays = rune::displays();
    let target_pos = s.target_display().map(|display| display.position);
    let target_screen_section = if displays.is_empty() {
        None
    } else {
        let mut target_screens = row().w_full().flex_wrap().gap(6.0);
        for (i, display) in displays.iter().enumerate() {
            let selected = target_pos == Some(display.position);
            let label = format!(
                "{} {} · {}×{}",
                if display.primary { "主屏" } else { "副屏" },
                i + 1,
                display.size.0,
                display.size.1
            );
            let position = display.position;
            target_screens = target_screens.child(
                el().key(format!("onboarding-display-{i}"))
                    .role("button")
                    .label(format!("目标屏幕：{label}"))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(36.0)
                    .px(12.0)
                    .radius(9.0)
                    .center()
                    .fill(if selected {
                        accent.alpha(0.16)
                    } else {
                        overlay(0.06)
                    })
                    .border(1.0, if selected { accent.alpha(0.55) } else { overlay(0.08) })
                    .hover_fill(overlay(0.12))
                    .on_press(move |s: &mut AppState, tx: &mut Tx| {
                        s.set_desktop_display(position, tx)
                    })
                    .child(
                        text(label)
                            .font(T_SMALL)
                            .color(if selected { foreground() } else { text2() }),
                    ),
            );
        }
        Some(
            col()
                .w_full()
                .gap(6.0)
                .child(section_label("目标屏幕"))
                .child(target_screens)
                .child(
                    text("用于桌面小窗与铺满工作区；可在设置中随时更改。")
                        .font(T_MICRO)
                        .color(muted())
                        .wrap()
                        .px(2.0),
                ),
        )
    };

    let mut content = col()
        .w_full()
        .gap(8.0)
        .child(section_label("显示方式"))
        .child(host_cards)
        .child(
            text("所选显示方式会在引导结束后应用到完整的 AppDock 主界面。")
                .font(T_MICRO)
                .color(muted())
                .wrap()
                .px(2.0),
        );
    if let Some(section) = target_screen_section {
        content = content.child(section);
    }
    content
}

fn step_behavior(s: &AppState, accent: Color) -> El {
    let watch_running = s.prefs.watch_running;
    let show_store = s.prefs.show_store_apps;
    let auto_check_updates = s.prefs.auto_check_updates;
    let telemetry_enabled = s.prefs.telemetry_enabled;
    col()
        .w_full()
        .gap(8.0)
        .child(section_label("软件与运行"))
        .child(toggle_row(
            "onboarding-watch-running",
            "检测运行中的软件",
            "在软件库和 Dock 中标记正在运行的软件。",
            watch_running,
            accent,
            |s| s.set_watch_running(!s.prefs.watch_running),
        ))
        .child(toggle_row(
            "onboarding-show-store",
            "显示 Store / UWP 应用",
            "扫描时把 Microsoft Store 与 UWP 应用一起列入软件库。",
            show_store,
            accent,
            |s| s.set_show_store_apps(!s.prefs.show_store_apps),
        ))
        .child(toggle_row(
            "onboarding-auto-check-updates",
            "自动检查软件更新",
            "在后台定期通过 winget 检查可用更新。",
            auto_check_updates,
            accent,
            |s| s.set_auto_check_updates(!s.prefs.auto_check_updates),
        ))
        .child(section_label("隐私"))
        .child(toggle_row(
            "onboarding-telemetry",
            "帮助改进 AppDock",
            "发送匿名产品统计，仅包含版本、平台和功能事件。",
            telemetry_enabled,
            accent,
            |s| s.set_telemetry_enabled(!s.prefs.telemetry_enabled),
        ))
        .child(
            text("不会收集桌面内容、软件列表、文件路径、笔记或密钥；可随时在设置中关闭。")
                .font(T_MICRO)
                .color(muted())
                .wrap()
                .px(2.0),
        )
}

fn step_quickstart(accent: Color) -> El {
    let tips: [(&'static rune::Icon, &'static str, &'static str); 4] = [
        (
            &crate::icons::EDIT,
            "添加与整理桌面",
            "在控制台点击「编辑桌面」调整位置，或用「添加」把应用、文件夹和小组件放上桌面。",
        ),
        (
            &crate::icons::SPARKLE,
            "一键整理",
            "点击「一键整理」按类型自动归档应用并重新排版，可随时撤销。",
        ),
        (
            &crate::icons::CONSOLE,
            "软件库",
            "顶部切换到软件库即可扫描、启动、卸载和更新本机软件。",
        ),
        (
            &crate::icons::PUZZLE,
            "小坞助手与插件",
            "点击右下角小坞可用一句话整理桌面；在插件管理中按需安装插件、语言包和主题。",
        ),
    ];
    let mut list = col().w_full().gap(8.0);
    for (ic, title, desc) in tips {
        list = list.child(feature_row(ic, title, desc, accent));
    }
    col()
        .key("onboarding-quick-start")
        .w_full()
        .gap(10.0)
        .child(
            text("快速上手")
                .font(TextStyle::new(17.0, 760.0))
                .color(foreground()),
        )
        .child(
            text("这些操作随时都能在界面里找到：")
                .font(T_MICRO)
                .color(muted()),
        )
        .child(list)
        .child(
            text("之后可以在「设置 → 引导」重新打开这份向导。")
                .font(T_MICRO)
                .color(muted())
                .wrap(),
        )
}

/// 首次启动阶段的独立小窗口视图：只渲染窗口标题条与引导面板，不渲染主界面内容。
pub fn onboarding_standalone(s: &AppState, viewport: Viewport) -> El {
    let accent = accent();
    let accent_fg = accent_ink(accent);
    let title_bar = row()
        .key("onboarding-titlebar")
        .w_full()
        .h(crate::components::topbar::TOPBAR_HEIGHT)
        .px(18.0)
        .gap(10.0)
        .items_center()
        .modal_exempt(true)
        .window_drag()
        .child(
            el().size(28.0, 28.0)
                .radius(8.0)
                .fill(accent.alpha(0.14))
                .center()
                .child(icon(&crate::icons::BRAND_STAR, 15.0).color(accent_fg)),
        )
        .child(
            text("AppDock · 首次启动引导")
                .font(T_NAV)
                .color(text2()),
        );
    let content_viewport = Viewport::new(
        viewport.width,
        (viewport.height - crate::components::topbar::TOPBAR_HEIGHT).max(120.0),
    );
    let (dialog_w, dialog_h) = content_viewport.fit_dialog(ONBOARDING_W, ONBOARDING_H);
    col().key("onboarding-standalone")
        .w_full()
        .h_full()
        .fill(bg())
        .child(title_bar)
        .child(
            col().key("onboarding-standalone-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .child(onboarding_dialog(s, dialog_w, dialog_h)),
        )
}

pub fn onboarding_panel(s: &AppState, viewport: Viewport) -> El {
    let (dialog_w, dialog_h) = viewport.fit_dialog(ONBOARDING_W, ONBOARDING_H);
    el().key("onboarding-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(onboarding_dialog(s, dialog_w, dialog_h))
}

fn onboarding_dialog(s: &AppState, dialog_w: f32, dialog_h: f32) -> El {
    let accent = accent();
    let accent_fg = accent_ink(accent);
    let dark = is_dark();
    let step = s.onboarding.step;
    let steps = OnboardingStep::ALL;
    let step_index = steps.iter().position(|item| *item == step).unwrap_or(0);
    let total = steps.len();
    let is_last = step_index + 1 >= total;

    let skip_btn = el()
        .key("onboarding-skip")
        .role("button")
        .label("跳过引导")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(32.0)
        .px(12.0)
        .radius(9.0)
        .center()
        .fill(Color::TRANSPARENT)
        .hover_fill(overlay(0.06))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.skip_onboarding())
        .child(text("跳过引导").font(T_BTN).color(muted()));

    let header = row()
        .w_full()
        .pt(18.0)
        .px(22.0)
        .pb(12.0)
        .justify_between()
        .items_center()
        .gap(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.06))
        .child(
            row()
                .gap(10.0)
                .items_center()
                .child(
                    el().size(38.0, 38.0)
                        .radius(11.0)
                        .fill(accent.alpha(0.14))
                        .center()
                        .child(icon(&crate::icons::BRAND_STAR, 19.0).color(accent_fg)),
                )
                .child(
                    col()
                        .gap(2.0)
                        .child(
                            text("WELCOME TO APPDOCK")
                                .font(T_DRAWER_EYEBROW)
                                .color(accent_fg),
                        )
                        .child(
                            text("首次启动引导")
                                .font(TextStyle::new(20.0, 780.0).tracking(-0.2))
                                .color(foreground()),
                        ),
                ),
        )
        .child(skip_btn);

    let mut progress = row().w_full().gap(6.0);
    for (idx, item) in steps.iter().enumerate() {
        progress = progress.child(
            el().key(format!("onboarding-progress-{}", item.key()))
                .grow(1.0)
                .h(4.0)
                .radius(2.0)
                .fill(if idx <= step_index {
                    accent
                } else {
                    overlay(0.12)
                }),
        );
    }
    let progress_area = col()
        .w_full()
        .px(22.0)
        .pt(12.0)
        .pb(4.0)
        .gap(7.0)
        .child(progress)
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    text(step.title())
                        .font(TextStyle::new(12.0, 700.0))
                        .color(foreground()),
                )
                .child(
                    text(format!("第 {} / {} 步", step_index + 1, total))
                        .font(T_MICRO)
                        .color(muted()),
                ),
        );

    let content = match step {
        OnboardingStep::Welcome => step_welcome(),
        OnboardingStep::Appearance => step_appearance(s, accent, dark),
        OnboardingStep::Display => step_display(s, accent),
        OnboardingStep::Behavior => step_behavior(s, accent),
        OnboardingStep::QuickStart => step_quickstart(accent),
    };
    let body = col()
        .key("onboarding-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            col()
                .w_full()
                .shrink_by(0.0)
                .px(24.0)
                .py(14.0)
                .child(content),
        );

    let back_btn = if step_index > 0 {
        el().key("onboarding-back")
            .role("button")
            .label("上一步")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(38.0)
            .px(16.0)
            .min_w(96.0)
            .radius(10.0)
            .center()
            .fill(overlay(0.045))
            .border(1.0, overlay(0.08))
            .hover_fill(overlay(0.08))
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.onboarding_back())
            .child(text("上一步").font(T_BTN).color(foreground()))
    } else {
        text("之后可在「设置 → 引导」重新打开")
            .font(T_MICRO)
            .color(muted())
    };
    let next_label = if is_last {
        "开始使用"
    } else if step_index == 0 {
        "开始设置"
    } else {
        "下一步"
    };
    let next_btn = el()
        .key("onboarding-next")
        .role("button")
        .label(next_label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(38.0)
        .px(18.0)
        .min_w(112.0)
        .radius(10.0)
        .center()
        .fill(accent)
        .hover_brightness(1.06)
        .press_scale(0.985)
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.onboarding_next())
        .child(text(next_label).font(T_BTN).color(Color::WHITE));
    let footer = row()
        .w_full()
        .px(22.0)
        .py(14.0)
        .justify_between()
        .items_center()
        .gap(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], overlay(0.06))
        .child(back_btn)
        .child(next_btn);

    let dialog = col()
        .key("onboarding-panel")
        .role("dialog")
        .label("首次启动引导")
        .w(dialog_w)
        .h(dialog_h)
        .min_h(0.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .radius(20.0)
        .shadow(20.0, 60.0, black(if dark { 0.55 } else { 0.20 }))
        .modal_tx(false, |s: &mut AppState, _tx: &mut Tx| s.skip_onboarding())
        .on_escape(|s: &mut AppState, _tx: &mut Tx| s.skip_onboarding())
        .child(header)
        .child(progress_area)
        .child(body)
        .child(footer);
    dialog
}
