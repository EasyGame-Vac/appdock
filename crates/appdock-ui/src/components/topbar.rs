//! 一体化顶栏（自定义标题栏）：品牌、全局页面下拉、软件库搜索、功能入口与窗口控制同处一行。
//!
//! 顶栏高度与 `App::titlebar(Titlebar::new(TOPBAR_HEIGHT))` 保持一致：Windows 标题栏按钮由 Rune
//! 绘制在右侧，视图通过 `ChromeInsets` 预留空间；空白区域调用 `.window_drag()` 支持拖动窗口与
//! 双击最大化。搜索框只在软件库页面显示（页面内部其余区域不再重复放置）。
//! 固定全局入口固定在右侧，悬停显示说明；控制台操作、软件库操作或当前插件页面的工具栏放在固定入口左侧，中间以竖线分隔。

use crate::i18n::text;
use rune::{Align, ChromeInsets, Color, Curve, Cursor, Easing, El, Icon, LoopSpec, Tx, col, el, icon, row, spacer, text_input};

use crate::activity::ActivityTab;
use appdock_core::plugins::{PluginMenu, PluginMenuItem};
use crate::components::common::accent_ink;
use crate::components::console::widgets::plugin_icon;
use crate::icons;
use crate::plugin_market::MarketTab;
use crate::theme::*;
use crate::AppState;

/// 顶栏 / 自定义标题栏高度；`apps/desktop` 注册 `App::titlebar` 时复用同一数值。
pub const TOPBAR_HEIGHT: f32 = 52.0;

const TOPBAR_PAD: f32 = 14.0;
const ROW_GAP: f32 = 10.0;
/// 品牌区固定宽度（仅头像），页面切换菜单据此对齐到下拉按钮左侧。
const BRAND_W: f32 = 28.0;
const PAGE_SELECTOR_W: f32 = 184.0;
const ACTIONS_W: f32 = 5.0 * 34.0 + 4.0 * 4.0;
const LIBRARY_SCAN_W: f32 = 106.0;
const LIBRARY_UPDATE_W: f32 = 128.0;
const LIBRARY_ACTIONS_W: f32 = LIBRARY_SCAN_W + 8.0 + LIBRARY_UPDATE_W;
const ICON_SIZE: f32 = 18.0;
const SEARCH_MAX_W: f32 = 420.0;
const SEARCH_MIN_W: f32 = 200.0;
const NAV_MENU_LEFT: f32 = TOPBAR_PAD + BRAND_W + ROW_GAP;
const NAV_MENU_TOP: f32 = TOPBAR_HEIGHT + 4.0;
const PLUGIN_MENU_LEFT: f32 =
    TOPBAR_PAD + BRAND_W + ROW_GAP + PAGE_SELECTOR_W + ROW_GAP;
const PLUGIN_MENU_TOP: f32 = TOPBAR_HEIGHT + 6.0;
const PLUGIN_MENU_GAP: f32 = 2.0;

fn brand_mark(size: f32) -> El {
    let pixels = crate::brand_pixels();
    el()
        .key("topbar-brand-avatar")
        .size(size, size)
        .pixels(&pixels)
}

fn brand() -> El {
    row()
        .key("topbar-brand")
        .w(BRAND_W)
        .items_center()
        .child(brand_mark(28.0))
}

fn page_selector(s: &AppState) -> El {
    let pages = s.pages();
    let current_page = pages.iter().find(|entry| s.is_page_active(entry));
    let current_label = current_page
        .map(|entry| entry.title.clone())
        .unwrap_or_else(|| "控制台".into());
    let current_icon: &'static Icon = current_page
        .map(|entry| plugin_icon(&entry.icon))
        .unwrap_or(&icons::CONSOLE);
    let accent = crate::theme::accent();

    row()
        .key("nav-dropdown")
        .role("button")
        .label(format!("切换页面：{current_label}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w(PAGE_SELECTOR_W)
        .h(36.0)
        .px(7.0)
        .gap(8.0)
        .items_center()
        .radius(10.0)
        .fill(if s.nav_menu_open {
            accent.alpha(0.12)
        } else {
            overlay(0.05)
        })
        .border(
            1.0,
            if s.nav_menu_open {
                accent.alpha(0.34)
            } else {
                overlay(0.09)
            },
        )
        .hover_fill(if s.nav_menu_open {
            accent.alpha(0.14)
        } else {
            overlay(0.09)
        })
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.plugin_menu_open = None;
            s.nav_menu_open = !s.nav_menu_open;
        })
        .child(icon(current_icon, 16.0).color(accent_ink(accent)))
        .child(
            text(current_label)
                .font(T_NAV)
                .color(foreground())
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(
            icon(&icons::CHEVRON_DOWN, 14.0)
                .color(muted())
                .rotate(if s.nav_menu_open {
                    std::f32::consts::PI
                } else {
                    0.0
                })
                .rotate_motion(Curve::tween(0.18, Easing::EASE_OUT)),
        )
}

fn search_box(s: &AppState, width: f32) -> El {
    let mut search_row = row()
        .key("topbar-search")
        .no_window_drag()
        .h(36.0)
        .w(width)
        .px(11.0)
        .gap(8.0)
        .items_center()
        .radius(10.0)
        .fill(overlay(0.055))
        .border(1.0, overlay(0.09))
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            s.close_all_overlays();
            tx.focus("search", true);
        })
        .child(icon(&icons::SEARCH, 15.0).color(muted()))
        .child(
            text_input(&s.search, T_SEARCH)
                .key("search")
                .label("搜索软件")
                .placeholder(crate::i18n::tr("搜索软件、发布者或目录"), muted())
                .color(foreground())
                .px(0.0)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(32.0)
                .align_y(Align::Center)
                .fill(Color::TRANSPARENT)
                .on_edit(|s: &mut AppState| &mut s.search)
                .on_input_change(|s: &mut AppState, _| {
                    let q = s.search.text.trim().to_string();
                    s.dock.set_query(q);
                }),
        );
    if !s.dock.query.is_empty() {
        search_row = search_row.child(
            el().key("search-clear")
                .role("button")
                .label("清空搜索")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .size(20.0, 20.0)
                .radius(6.0)
                .fill(overlay(0.08))
                .center()
                .on_press(|s: &mut AppState, _tx: &mut Tx| {
                    s.search.replace_text("");
                    s.dock.set_query(String::new());
                })
                .child(icon(&icons::CLOSE, 11.0).color(text2())),
        );
    } else {
        search_row = search_row.child(
            el().h(20.0)
                .px(6.0)
                .radius(5.0)
                .fill(overlay(0.04))
                .border(1.0, overlay(0.08))
                .center()
                .child(text("Ctrl K").font(T_KBD).color(muted())),
        );
    }
    search_row
}

fn action_button(
    key: &'static str,
    ic: &'static Icon,
    label: String,
    tip: impl Into<String>,
    active: bool,
    badge: Option<usize>,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let accent = crate::theme::accent();
    let mut button = el()
        .key(key)
        .role("button")
        .label(label)
        .help(tip)
        .help_delay(0.35)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(34.0, 34.0)
        .radius(9.0)
        .center()
        .fill(Color::TRANSPARENT)
        .hover_scale(1.10)
        .press_scale(0.92)
        .press_motion(PRESS_IN, PRESS_OUT)
        .on_press(on_press)
        .child(icon(ic, ICON_SIZE).color(if active {
            accent_ink(accent)
        } else {
            text2()
        }));
    if let Some(n) = badge.filter(|n| *n > 0) {
        let label = if n > 99 {
            "99+".to_string()
        } else {
            n.to_string()
        };
        button = button.child(
            el().pin(None, Some(-2.0), Some(-2.0), None)
                .h(16.0)
                .min_w(16.0)
                .px(4.0)
                .radius(8.0)
                .fill(danger())
                .border(1.5, topbar_bg())
                .center()
                .child(text(label).font(T_BADGE).color(Color::WHITE)),
        );
    }
    button
}

fn plugins_button(s: &AppState) -> El {
    action_button(
        "topbar-plugins",
        &icons::PUZZLE,
        "插件管理".into(),
        "插件管理",
        s.market.open,
        None,
        |s: &mut AppState, tx: &mut Tx| {
            let was_open = s.market.open;
            s.close_all_overlays();
            if !was_open {
                s.plugin_market_open(MarketTab::Installed);
            } else {
                s.close_plugin_market(tx);
            }
        },
    )
}

fn actions(s: &AppState) -> El {
    let plugins_btn = plugins_button(s);
    let unread = s.activity.unread_count();
    let active_tasks = s.activity.active_task_count();
    let activity_total = unread + active_tasks;
    let activity_label = if activity_total > 0 {
        format!(
            "活动中心，{unread} 条未读消息，{active_tasks} 个任务运行中"
        )
    } else {
        "活动中心".to_string()
    };
    let activity_btn = action_button(
        "topbar-activity",
        &icons::BELL,
        activity_label,
        if activity_total > 0 {
            format!("活动中心 · {unread} 条未读 · {active_tasks} 个任务运行中")
        } else {
            "活动中心".to_string()
        },
        s.activity_open,
        Some(activity_total),
        |s: &mut AppState, _tx: &mut Tx| {
            let was_open = s.activity_open;
            if !was_open {
                let tab = if s.activity.unread_count() == 0
                    && s.activity.active_task_count() > 0
                {
                    ActivityTab::Tasks
                } else {
                    s.activity_tab
                };
                s.close_all_overlays();
                s.open_activity(tab);
            } else {
                s.close_all_overlays();
            }
        },
    );
    let preview = s.console.desktop_session.active();
    let fullscreen = s.big_picture || preview;
    let big_picture_btn = action_button(
        "topbar-big-picture",
        if fullscreen {
            &icons::EXIT_FULLSCREEN
        } else {
            &icons::FULLSCREEN
        },
        if s.embedded_desktop { "退出副屏桌面" } else if preview { "退出桌面预览" } else if fullscreen { "退出全屏" } else { "全屏模式" }.into(),
        if s.embedded_desktop {
            "退出副屏桌面并关闭开发版（F11）"
        } else if preview {
            "退出桌面预览（F11）"
        } else if fullscreen {
            "退出全屏（F11）"
        } else {
            "全屏显示当前界面（F11）"
        },
        fullscreen,
        None,
        |s: &mut AppState, tx: &mut Tx| s.toggle_big_picture(tx),
    );
    let settings_btn = action_button(
        "topbar-settings",
        &icons::GEAR,
        "设置".into(),
        "设置",
        s.settings_open,
        None,
        |s: &mut AppState, _tx: &mut Tx| {
            let was_open = s.settings_open;
            s.close_all_overlays();
            if !was_open {
                s.settings_open = true;
            }
        },
    );
    let mut global_actions = row()
        .key("topbar-global-actions")
        .gap(4.0)
        .items_center()
        .child(plugins_btn)
        .child(activity_btn)
        .child(big_picture_btn);
    if appdock_core::profile::is_dev() {
        global_actions = global_actions.child(action_button(
            "topbar-debug",
            &icons::CODE,
            "Debug 面板".into(),
            "打开 Debug 调试面板（F12）",
            s.debug_open,
            None,
            |s: &mut AppState, _tx: &mut Tx| {
                let was_open = s.debug_open;
                s.close_all_overlays();
                if !was_open {
                    s.open_debug_panel();
                }
            },
        ));
    }
    global_actions = global_actions.child(settings_btn);
    row()
        .key("topbar-actions")
        .no_window_drag()
        .gap(8.0)
        .items_center()
        .child(global_actions)
}

fn console_actions() -> El {
    let tidy_btn = action_button(
        "topbar-auto-tidy",
        &icons::SPARKLE,
        "一键整理".into(),
        "按类型分文件夹并整理桌面",
        false,
        None,
        |s: &mut AppState, _tx: &mut Tx| {
            s.close_all_overlays();
            s.console_auto_tidy_by_category();
        },
    );
    let edit_btn = action_button(
        "topbar-edit-desktop",
        &icons::EDIT,
        "编辑桌面".into(),
        "编辑桌面",
        false,
        None,
        |s: &mut AppState, _tx: &mut Tx| {
            s.close_all_overlays();
            s.console_edit_enter();
        },
    );
    let add_btn = action_button(
        "topbar-add-widget",
        &icons::PLUS,
        "添加".into(),
        "添加",
        false,
        None,
        |s: &mut AppState, tx: &mut Tx| {
            s.close_all_overlays();
            s.show_picker(tx);
        },
    );
    row()
        .key("topbar-console-actions")
        .no_window_drag()
        .gap(4.0)
        .items_center()
        .child(tidy_btn)
        .child(edit_btn)
        .child(add_btn)
}

fn library_actions(s: &AppState) -> El {
    let accent = crate::theme::accent();
    let scanning = s.dock.scanning;
    let scan_btn = el()
        .key("topbar-scan-apps")
        .role("button")
        .label(if scanning { "扫描中" } else { "扫描软件" })
        .help(if scanning {
            "正在扫描本机软件…"
        } else {
            "重新扫描本机软件（注册表、开始菜单与 Store 应用）"
        })
        .help_delay(0.35)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(34.0)
        .w(LIBRARY_SCAN_W)
        .radius(9.0)
        .gap(6.0)
        .center()
        .fill(if scanning {
            accent.alpha(0.10)
        } else {
            accent
        })
        .border(
            1.0,
            if scanning {
                accent.alpha(0.30)
            } else {
                accent
            },
        )
        .hover_brightness(if scanning { 1.0 } else { 1.06 })
        .press_scale(0.97)
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            tx.instant();
            s.close_all_overlays();
            s.dock.scan();
        })
        .child({
            let ic = icon(&icons::REFRESH, 14.0).color(if scanning {
                accent_ink(accent)
            } else {
                Color::WHITE
            });
            if scanning {
                ic.looping(LoopSpec::rotation(0.9).essential(true))
            } else {
                ic
            }
        })
        .child(
            text(if scanning { "扫描中…" } else { "扫描软件" })
                .font(T_BTN)
                .color(if scanning {
                    accent_ink(accent)
                } else {
                    Color::WHITE
                }),
        );

    let updates = s.dock.updates_count();
    let update_open = s.dock.drawer_open;
    let mut update_btn = el()
        .key("topbar-updates")
        .role("button")
        .label(if updates > 0 {
            format!("更新中心，{updates} 个可用更新")
        } else {
            "更新中心".to_string()
        })
        .help(if updates > 0 {
            format!("更新中心 · {updates} 个可用更新")
        } else {
            "更新中心".to_string()
        })
        .help_delay(0.35)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(34.0)
        .w(LIBRARY_UPDATE_W)
        .radius(9.0)
        .gap(6.0)
        .center()
        .fill(if update_open {
            accent.alpha(0.10)
        } else {
            overlay(0.05)
        })
        .border(
            1.0,
            if update_open {
                accent.alpha(0.30)
            } else {
                overlay(0.09)
            },
        )
        .hover_fill(if update_open {
            accent.alpha(0.14)
        } else {
            overlay(0.09)
        })
        .press_scale(0.97)
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            if s.dock.drawer_open {
                s.close_all_overlays();
            } else {
                s.open_update_center();
            }
        })
        .child(icon(&icons::DOWNLOAD, 14.0).color(accent_ink(accent)))
        .child(text("更新中心").font(T_BTN).color(foreground()));
    if updates > 0 {
        let label = if updates > 99 {
            "99+".to_string()
        } else {
            updates.to_string()
        };
        update_btn = update_btn.child(
            el().h(18.0)
                .min_w(18.0)
                .px(5.0)
                .radius(9.0)
                .fill(accent)
                .center()
                .child(text(label).font(T_BADGE).color(Color::WHITE)),
        );
    }

    row()
        .key("topbar-library-actions")
        .no_window_drag()
        .gap(8.0)
        .items_center()
        .child(scan_btn)
        .child(update_btn)
}

fn action_divider() -> El {
    el().key("topbar-actions-divider")
        .w(1.0)
        .h(22.0)
        .radius(0.5)
        .fill(overlay(0.16))
}

pub fn topbar(s: &AppState, insets: ChromeInsets, window_width: f32) -> El {
    let mut bar = row()
        .key("topbar")
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .w_full()
        .h(TOPBAR_HEIGHT)
        .pl(TOPBAR_PAD + insets.leading)
        .pr(TOPBAR_PAD + insets.trailing)
        .gap(ROW_GAP)
        .items_center()
        .modal_exempt(true)
        .fill(ui_surface(topbar_bg(), 0.92))
        .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.08));
    if !s.big_picture && s.console.desktop_session.host() != crate::desktop_host::Host::WorkArea {
        bar = bar.window_drag();
    }
    if s.console.desktop_session.active() && s.page == crate::Page::Console && s.detail_app.is_none() {
        bar = bar.fill(ui_surface(topbar_bg(), 0.65))
            .child(brand())
            .child(page_selector(s))
            .child(spacer());
        if !s.console.edit_mode {
            bar = bar.child(console_actions());
        }
        return bar
            .child(plugins_button(s))
            .child(action_button(
                "preview-settings", &icons::GEAR, "设置".into(), "设置",
                s.settings_open, None, |s, _| {
                    let open = !s.settings_open;
                    s.close_all_overlays();
                    s.settings_open = open;
                    s.settings_section = crate::SettingsSection::Desktop;
                },
            ));
    }
    bar = bar.child(brand()).child(page_selector(s));
    if let Some((plugin_id, page_id)) = s.active_external_plugin_page()
        && let Some(menus) = page_menu_bar(s, plugin_id, page_id)
    {
        bar = bar.child(menus);
    }
    if s.is_library_page() {
        // 窗口变窄时优先压缩搜索框，避免顶栏功能入口挤到窗口按钮下面。
        let fixed = TOPBAR_PAD * 2.0
            + insets.leading
            + insets.trailing
            + BRAND_W
            + PAGE_SELECTOR_W
            + LIBRARY_ACTIONS_W
            + 1.0
            + ACTIONS_W
            + ROW_GAP * 6.0;
        let search_w = (window_width - fixed).clamp(SEARCH_MIN_W, SEARCH_MAX_W);
        bar = bar.child(search_box(s, search_w));
    }
    // 固定全局入口靠右；控制台专属操作、软件库操作或外部插件页面工具栏位于固定入口左侧，中间用竖线分隔。
    bar = bar.child(spacer());
    let dynamic_actions = if s.page == crate::Page::Console && !s.console.edit_mode {
        Some(console_actions())
    } else if s.is_library_page() {
        Some(library_actions(s))
    } else if let Some((plugin_id, page_id)) = s.active_external_plugin_page() {
        crate::components::plugin_page::page_topbar(s, plugin_id, page_id)
    } else {
        None
    };
    if let Some(dynamic_actions) = dynamic_actions {
        bar = bar
            .child(dynamic_actions)
            .child(action_divider());
    }
    bar.child(actions(s))
}

fn menu_trigger_width(title: &str) -> f32 {
    (18.0 + title.chars().count() as f32 * 13.0).clamp(44.0, 112.0)
}

fn plugin_menu_key(plugin_id: &str, page_id: &str, menu_id: &str) -> String {
    format!("{plugin_id}:{page_id}:{menu_id}")
}

fn active_open_plugin_menu(s: &AppState) -> Option<(String, String, PluginMenu, f32)> {
    let open_key = s.plugin_menu_open.as_deref()?;
    let (plugin_id, page_id) = s.active_external_plugin_page()?;
    let render = s.plugins.page_state(plugin_id, page_id)?;
    let mut left = PLUGIN_MENU_LEFT;
    for menu in &render.menus {
        if plugin_menu_key(plugin_id, page_id, &menu.id) == open_key {
            return Some((
                plugin_id.to_string(),
                page_id.to_string(),
                menu.clone(),
                left,
            ));
        }
        left += menu_trigger_width(&menu.title) + PLUGIN_MENU_GAP;
    }
    None
}

fn page_menu_bar(s: &AppState, plugin_id: &str, page_id: &str) -> Option<El> {
    let render = s.plugins.page_state(plugin_id, page_id)?;
    if render.menus.is_empty() {
        return None;
    }
    let accent = crate::theme::accent();
    let mut bar = row()
        .key(format!("plugin-topbar-menus-{plugin_id}-{page_id}"))
        .no_window_drag()
        .gap(PLUGIN_MENU_GAP)
        .items_center();
    for menu in &render.menus {
        let key = plugin_menu_key(plugin_id, page_id, &menu.id);
        let open = s.plugin_menu_open.as_deref() == Some(key.as_str());
        let title = menu.title.clone();
        let toggle_key = key.clone();
        let trigger = el()
            .key(format!(
                "plugin-menu-trigger-{plugin_id}-{page_id}-{}",
                menu.id
            ))
            .role("button")
            .label(format!("{title} 菜单"))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(32.0)
            .w(menu_trigger_width(&title))
            .radius(8.0)
            .center()
            .fill(if open {
                accent.alpha(0.14)
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if open {
                    accent.alpha(0.26)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(overlay(0.07))
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                s.nav_menu_open = false;
                s.plugin_select_open = None;
                s.plugin_menu_open =
                    if s.plugin_menu_open.as_deref() == Some(toggle_key.as_str()) {
                        None
                    } else {
                        Some(toggle_key.clone())
                    };
            })
            .child(
                text(title)
                    .font(T_BTN)
                    .color(if open { foreground() } else { text2() }),
            );
        bar = bar.child(trigger);
    }
    Some(bar)
}

pub fn plugin_menu_backdrop(s: &AppState) -> Option<El> {
    active_open_plugin_menu(s)?;
    Some(
        el().key("plugin-menu-backdrop")
            .modal_exempt(true)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(Color::TRANSPARENT)
            .transition(overlay_fade())
            .on_press(|s: &mut AppState, _tx: &mut Tx| {
                s.plugin_menu_open = None;
            }),
    )
}

pub fn plugin_menu(s: &AppState) -> Option<El> {
    let (plugin_id, page_id, menu, left) = active_open_plugin_menu(s)?;
    let accent = crate::theme::accent();
    let mut list = col().w_full().padding(6.0).gap(1.0);
    for (index, item) in menu.items.iter().enumerate() {
        match item {
            PluginMenuItem::Separator => {
                list = list.child(
                    el().key(format!("plugin-menu-separator-{index}"))
                        .w_full()
                        .h(1.0)
                        .fill(overlay(0.09))
                        .mt(3.0)
                        .mb(3.0),
                );
            }
            PluginMenuItem::Action {
                label,
                action,
                args,
                disabled,
                checked,
            } => {
                let mark = if *checked {
                    icon(&icons::CHECK, 12.0).color(accent_ink(accent))
                } else {
                    el().size(12.0, 12.0)
                };
                let row_el = row()
                    .key(format!(
                        "plugin-menu-item-{plugin_id}-{page_id}-{}-{index}",
                        menu.id
                    ))
                    .role(if *disabled { "row" } else { "button" })
                    .label(label.clone())
                    .focusable(!*disabled)
                    .press_on_return()
                    .cursor(if *disabled {
                        Cursor::Default
                    } else {
                        Cursor::Pointer
                    })
                    .w_full()
                    .h(32.0)
                    .px(8.0)
                    .gap(8.0)
                    .items_center()
                    .radius(7.0)
                    .child(mark)
                    .child(
                        text(label.clone())
                            .font(T_BTN)
                            .color(if *disabled { muted() } else { foreground() })
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    );
                let row_el = if *disabled {
                    row_el.opacity(0.42)
                } else {
                    let pid = plugin_id.clone();
                    let pg = page_id.clone();
                    let act = action.clone();
                    let item_args = args.clone();
                    row_el
                        .hover_fill(overlay(0.07))
                        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                            s.plugin_menu_open = None;
                            s.plugin_page_action(&pid, &pg, act.clone(), item_args.clone());
                        })
                };
                list = list.child(row_el);
            }
        }
    }
    Some(
        col()
            .key(format!(
                "plugin-topbar-menu-{plugin_id}-{page_id}-{}",
                menu.id
            ))
            .modal_exempt(true)
            .role("dialog")
            .label(menu.title.clone())
            .pin(Some(left), Some(PLUGIN_MENU_TOP), None, None)
            .w(256.0)
            .radius(12.0)
            .backdrop_blur(14.0)
            .fill(floating_bg())
            .border(1.0, overlay(0.12))
            .shadow(16.0, 44.0, black(if is_dark() { 0.50 } else { 0.18 }))
            .transition(menu_transition())
            .child(list),
    )
}

pub fn nav_menu_backdrop() -> El {
    el().key("nav-menu-backdrop")
        .modal_exempt(true)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(Color::TRANSPARENT)
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.nav_menu_open = false;
        })
}

fn nav_menu_item(
    key: String,
    ic: &'static Icon,
    title: String,
    subtitle: Option<String>,
    selected: bool,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let accent = crate::theme::accent();
    let mut body = col().grow(1.0).min_w(0.0).gap(1.0).child(
        text(title.clone())
            .font(T_NAV)
            .color(foreground())
            .truncate(),
    );
    if let Some(subtitle) = subtitle {
        body = body.child(
            text(subtitle)
                .font(T_MICRO)
                .color(muted())
                .truncate(),
        );
    }
    let mut item = row()
        .key(key)
        .role("button")
        .label(title)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(48.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(9.0)
        .fill(if selected {
            accent.alpha(0.09)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(overlay(0.055))
        .on_press(on_press)
        .child(
            el().size(30.0, 30.0)
                .radius(8.0)
                .fill(if selected {
                    accent.alpha(0.15)
                } else {
                    overlay(0.045)
                })
                .center()
                .child(icon(ic, 15.0).color(if selected {
                    accent_ink(accent)
                } else {
                    text2()
                })),
        )
        .child(body);
    if selected {
        item = item.child(icon(&icons::CHECK, 14.0).color(accent_ink(accent)));
    }
    item
}

pub fn nav_menu(s: &AppState) -> El {
    let mut list = col().w_full().gap(2.0);
    for entry in s.pages() {
        let selected = s.is_page_active(&entry);
        let ic = plugin_icon(&entry.icon);
        let callback_entry = entry.clone();
        list = list.child(nav_menu_item(
            format!("nav-menu-{}", entry.id),
            ic,
            entry.title.clone(),
            Some(entry.subtitle.clone()),
            selected,
            move |s: &mut AppState, _tx: &mut Tx| {
                s.open_page_entry(&callback_entry);
            },
        ));
    }
    col()
        .key("nav-menu")
        .modal_exempt(true)
        .role("dialog")
        .label("切换页面")
        .pin(Some(NAV_MENU_LEFT), Some(NAV_MENU_TOP), None, None)
        .w(272.0)
        .padding(6.0)
        .gap(2.0)
        .radius(14.0)
        .backdrop_blur(14.0)
        .fill(floating_bg())
        .border(1.0, overlay(0.12))
        .shadow(18.0, 48.0, black(if is_dark() { 0.50 } else { 0.18 }))
        .transition(menu_transition())
        .child(
            row()
                .w_full()
                .h(28.0)
                .px(8.0)
                .items_center()
                .justify_between()
                .child(text("全局页面").font(T_SIDE_LABEL).color(muted()))
                .child(text("Esc").font(T_KBD).color(muted())),
        )
        .child(list)
}
