//! 组件树入口：把各个组件组合成 AppDock 的根视图。

pub mod activity_center;
pub mod ai_modal;
pub mod assistant;
pub mod common;
pub mod console;
pub mod debug_panel;
pub mod detail;
pub mod drawer;
pub mod library;
pub mod modal;
pub mod onboarding;
pub mod plugin_dialog;
pub mod plugin_market;
pub mod plugin_page;
pub mod settings;
pub mod sidebar;
pub mod toasts;
pub mod topbar;

use rune::{Cx, El, ScrollSpec, SurfaceFit, col, el, row};

use crate::theme::{self, HOVER_IN, HOVER_OUT, bg, overlay_fade, rise_transition};
use crate::{AppState, Page};

fn library_page(s: &AppState) -> El {
    row()
        .key("main")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .transition(rise_transition())
        .child(sidebar::sidebar(s))
        .child(
            col()
                .key("content-scroll")
                .grow(1.0)
                .min_w(0.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .transition(rise_transition())
                .child(
                    col()
                        .key("content")
                        .w_full()
                        .shrink_by(0.0)
                        .pt(theme::PAGE_PAD_TOP)
                        .px(theme::PAGE_PAD_X)
                        .pb(theme::PAGE_PAD_BOTTOM)
                        .child(library::library(s)),
                ),
        )
}

fn library_detail_page(s: &AppState, id: &str) -> El {
    row()
        .key("main")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .transition(rise_transition())
        .child(sidebar::sidebar(s))
        .child(detail::detail_page(s, id))
}

fn console_page(s: &AppState, reduced_motion: bool) -> El {
    col()
        .key("console-shell")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .transition(rise_transition())
        .child(console::console_view(s, reduced_motion))
}

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    // 记录界面实际观察到的窗口尺寸（设置页显示与「保存布局与窗口大小」使用）。
    // 该字段只在保存/恢复与窗口几何事件中显式更新，渲染只读。
    let (observed_w, observed_h) = cx.window_size();
    s.console.observed_window.set([observed_w, observed_h]);
    // 动效偏好三态：默认跟随系统「减少动画」；用户可在设置里强制开启/关闭。
    match s.prefs.motion {
        crate::MotionPref::System => {}
        crate::MotionPref::Reduce => cx.reduced_motion(true),
        crate::MotionPref::Full => cx.reduced_motion(false),
    }
    // 主题：跟随系统时每帧读取 Rune 的 system_dark；插件自定义主题不可用时回退内置配色。
    let custom_palette = s.active_plugin_theme().map(|(theme, _)| {
        (
            theme::Palette::from(&theme.dark),
            theme::Palette::from(&theme.light),
        )
    });
    theme::set_active_theme(
        s.prefs.color_theme,
        s.prefs.theme.is_dark(cx.system_dark()),
        custom_palette,
    );
    theme::set_ui_opacity(s.prefs.ui_opacity);
    cx.caption_color(if theme::is_dark() {
        rune::Color::WHITE
    } else {
        rune::Color::BLACK
    });

    // 首次启动引导阶段：窗口只显示独立的小型引导界面，主界面背景、顶栏、Dock 等全部不渲染。
    if s.onboarding.open && s.onboarding.startup {
        let (window_width, window_height) = cx.window_size();
        return onboarding::onboarding_standalone(
            s,
            theme::Viewport::new(window_width, window_height),
        );
    }

    // 全屏模式复用同一套完整界面：按真实窗口尺寸整页缩放（1440×900 为 1.0 基准），
    // 再按缩放后的逻辑尺寸布局，让字号、图标、卡片、顶栏和弹窗一起铺满大屏。
    let (window_width, window_height) = cx.window_size();
    let applied_zoom = s.applied_ui_zoom.get().max(0.1);
    let raw_width = window_width * applied_zoom;
    let raw_height = window_height * applied_zoom;
    let zoom = if s.big_picture {
        theme::Viewport::new(raw_width, raw_height).fullscreen_zoom()
    } else {
        1.0
    };
    s.applied_ui_zoom.set(zoom);
    theme::set_view_zoom(zoom);
    cx.zoom(zoom);
    let window_width = raw_width / zoom;
    let window_height = raw_height / zoom;

    let mut root = el()
        .key("app")
        .w_full()
        .h_full()
        .fill(bg())
        .hover_motion_within(HOVER_IN, HOVER_OUT);

    // 全应用背景：系统桌面壁纸或自定义图片 + 中性暗色遮罩；纯色背景时隐藏壁纸与遮罩。
    let wallpaper = s.wallpaper_pixels();
    let wallpaper_on = wallpaper.is_some()
        && s.console.wallpaper_source != crate::console::WallpaperSource::Solid;
    if wallpaper_on && let Some(pixels) = wallpaper.as_ref() {
        let alpha = theme::wallpaper_veil_alpha(s.console.wallpaper_brightness);
        root = root.child(
            el().key("app-wallpaper")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_fit(pixels, SurfaceFit::Fill),
        );
        root = root.child(
            el().key("app-wallpaper-veil")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(rune::Color::BLACK.alpha(alpha)),
        );
    }

    let insets = cx.chrome_insets();
    let viewport = theme::Viewport::new(window_width, window_height);

    // 详情页是独立界面：覆盖在主页面之上，顶栏仍保留用于导航与搜索。
    let detail_id = s
        .detail_app
        .as_deref()
        .filter(|id| s.dock.app(id).is_some());

    let content = if let Some(id) = detail_id {
        library_detail_page(s, id)
    } else if s.is_library_page() {
        library_page(s)
    } else if let Some((plugin_id, page_id)) = s.active_external_plugin_page() {
        plugin_page::plugin_page(s, plugin_id, page_id)
    } else {
        console_page(s, cx.is_reduced_motion())
    };

    let main = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(
            el().key("topbar-spacer")
                .w_full()
                .h(topbar::TOPBAR_HEIGHT)
                .inert(),
        )
        .child(content);

    root = root.child(main);

    // 右下角小坞全身像入口：所有页面（含全屏大屏模式）显示，仅助手面板打开时隐藏。
    let session = &s.console.desktop_session;
    if !s.assistant.open && session.compact_height == 0.0 && !(session.active() && session.hide_assistant) {
        root = root.child(assistant::mascot_button(s));
    }

    // 所有小组件的统一二级详情弹窗：挂在控制台内容区上方，插件 dialog 与应用弹窗在其上方。
    // 直接挂到根节点（不套默认淡入的中间层），遮罩与背景模糊才能在弹窗入场的首帧立即到位。
    if s.console_widget_modal.is_some() {
        root = root.child(
            console::widget_modal_backdrop().pin(
                Some(0.0),
                Some(topbar::TOPBAR_HEIGHT),
                Some(0.0),
                Some(0.0),
            ),
        );
        if let Some(modal) = console::widget_modal(s, viewport) {
            root = root.child(modal.pin(
                Some(0.0),
                Some(topbar::TOPBAR_HEIGHT),
                Some(0.0),
                Some(0.0),
            ));
        }
    }

    // 插件小组件的声明式二级弹窗（dialog 节点）：挂在控制台内容区上方、顶栏下方，
    // 与应用弹窗共用同一套层级（应用弹窗在其上方，顶栏始终最上）。
    for overlay in plugin_dialog::widget_dialog_overlays(s) {
        root = root.child(overlay);
    }

    // 所有遮罩与弹窗分层挂载：弹窗遮罩只覆盖顶栏以下的内容区（顶栏保持清晰），
    // 顶栏最后挂载在弹窗之上并保持可交互；导航下拉菜单也挂在顶栏下方、面板之上。
    let mut backdrops: Vec<El> = Vec::new();
    let mut panels: Vec<El> = Vec::new();

    if s.is_library_page() && s.dock.drawer_open {
        backdrops.push(drawer::drawer_backdrop());
        panels.push(drawer::drawer(s, viewport));
    }
    if s.activity_open {
        backdrops.push(activity_center::activity_backdrop());
        panels.push(activity_center::activity_panel(s, viewport));
    }
    if s.settings_open {
        backdrops.push(settings::settings_backdrop());
        panels.push(settings::settings_panel(s, viewport));
    }
    if s.onboarding.open {
        backdrops.push(onboarding::onboarding_backdrop());
        panels.push(onboarding::onboarding_panel(s, viewport));
    }
    if let Some(id) = s
        .detail_modal
        .as_deref()
        .filter(|id| s.dock.app(id).is_some())
    {
        backdrops.push(detail::detail_modal_backdrop());
        panels.push(detail::detail_modal(s, id, viewport));
    }
    if s.console.undo.is_some()
        && s.page == Page::Console
        && s.detail_app.is_none()
        && s.detail_modal.is_none()
    {
        panels.push(console::console_undo_bar(s));
    }
    if s.console.background_open {
        backdrops.push(console::background_backdrop());
        panels.push(console::background_panel(s, viewport));
    }
    if s.console.picker_open {
        backdrops.push(console::widget_picker_backdrop());
        if s.console.desktop_session.picker_window.is_none() {
            panels.push(console::widget_picker(s, viewport));
        }
    }
    if s.market.open {
        backdrops.push(plugin_market::market_backdrop());
        panels.push(plugin_market::market_modal(s, viewport));
    }
    if s.console.folder_panel.is_some() {
        backdrops.push(console::folder_backdrop(s));
        panels.push(console::folder_panel(s, viewport));
    }
    if s.console.folder_drag.is_some() {
        panels.push(console::folder_drag_overlay(s));
    }
    if s.console.rename_folder.is_some() {
        backdrops.push(console::rename_backdrop());
        panels.push(console::rename_dialog(s, viewport));
    }
    if s.devctl.logs.is_some() {
        backdrops.push(console::widgets::devctl_logs_backdrop());
        panels.push(console::widgets::devctl_logs_modal(s, viewport));
    }
    if s.console.app_menu.as_ref().is_some_and(|m|m.owner.is_none()) {
        panels.push(console::app_action_menu(s));
    }
    if s.console.desktop_menu.is_some() {
        panels.push(console::desktop_context_menu(s));
    }
    if s.assistant.open {
        panels.push(
            el().key("assistant-layer")
                .pin(Some(0.0), Some(topbar::TOPBAR_HEIGHT), Some(0.0), Some(0.0))
                .transition(overlay_fade())
                .child(assistant::assistant_panel(s, viewport)),
        );
    }
    if s.dock.modal_app.is_some() {
        backdrops.push(modal::uninstall_backdrop());
        panels.push(modal::uninstall_modal(s, viewport));
    }
    // 可撤销的桌面排序 / 归组走内联确认条（无遮罩、不弹居中模态）；其余高影响动作保留原生模态。
    if s.ai_pending_plan().is_some_and(|plan| plan.diff.is_none()) {
        backdrops.push(ai_modal::ai_confirm_backdrop());
        panels.push(ai_modal::ai_confirm_dialog(s, viewport));
    }
    if s.debug_open && appdock_core::profile::is_dev() {
        backdrops.push(debug_panel::debug_backdrop());
        panels.push(debug_panel::debug_panel(s, viewport));
    }

    for backdrop in backdrops {
        root = root.child(backdrop.pin(
            Some(0.0),
            Some(topbar::TOPBAR_HEIGHT),
            Some(0.0),
            Some(0.0),
        ));
    }
    for panel in panels {
        root = root.child(panel);
    }
    if s.ai_inline_confirm_bar_visible() {
        root = root.child(ai_modal::ai_inline_confirm_bar(s));
    }
    if s.nav_menu_open {
        root = root.child(topbar::nav_menu_backdrop());
        root = root.child(topbar::nav_menu(s));
    }
    if let Some(menu) = topbar::plugin_menu(s) {
        if let Some(backdrop) = topbar::plugin_menu_backdrop(s) {
            root = root.child(backdrop);
        }
        root = root.child(menu);
    }
    root = root.child(topbar::topbar(s, insets, window_width));
    // 始终挂载 Toast 栈，让最后一条 Toast 关闭/过期时也能播放退场动效。
    root = root.child(toasts::toasts_overlay(s));
    if s.embedded_desktop && session.compact_height > 0.0 {
        let height = session.compact_height / zoom;
        root = root.child(console::surface::compact(s, window_width, height,"main")
            .pin(Some(0.0), None, Some(0.0), Some(0.0)));
    }

    root
}
