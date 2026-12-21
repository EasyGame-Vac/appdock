//! 组件树入口：把各个组件组合成 AppDock 的根视图。

pub mod common;
pub mod console;
pub mod detail;
pub mod drawer;
pub mod library;
pub mod modal;
pub mod plugin_market;
pub mod plugin_page;
pub mod settings;
pub mod sidebar;
pub mod toasts;
pub mod topbar;

use rune::{Cx, El, ScrollSpec, SurfaceFit, col, el, row};

use crate::theme::{self, bg};
use crate::{AppState, Page};

fn library_page(s: &AppState) -> El {
    row()
        .key("main")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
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
                .child(
                    col()
                        .key("content")
                        .w_full()
                        .shrink_by(0.0)
                        .pt(18.0)
                        .px(26.0)
                        .pb(24.0)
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
        .child(sidebar::sidebar(s))
        .child(detail::detail_page(s, id))
}

fn console_page(s: &AppState) -> El {
    col()
        .key("console-shell")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(console::console_view(s))
}

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    // 主题：跟随系统时每帧读取 Rune 的 system_dark；配色主题与明暗模式组合使用。
    theme::set_theme(
        s.prefs.color_theme,
        s.prefs.theme.is_dark(cx.system_dark()),
    );

    let mut root = el().key("app").w_full().h_full().fill(bg());

    // 全应用背景：当前 Windows 桌面壁纸 + 主题遮罩；编辑桌面切换为「纯色背景」时隐藏。
    let wallpaper = s.wallpaper_pixels();
    let wallpaper_on = wallpaper.is_some() && s.console.wallpaper_variant != 2;
    if wallpaper_on && let Some(pixels) = wallpaper.as_ref() {
        let dark = theme::is_dark();
        let alpha = match (s.console.wallpaper_variant, s.console.wallpaper_soft, dark) {
            (1, false, false) => 0.28,
            (1, false, true) => 0.42,
            (_, false, false) => 0.42,
            (_, false, true) => 0.56,
            (_, true, false) => 0.62,
            (_, true, true) => 0.72,
        };
        root = root.child(
            el().key("app-wallpaper")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_fit(pixels, SurfaceFit::Fill),
        );
        root = root.child(
            el().key("app-wallpaper-veil")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(bg().alpha(alpha)),
        );
    }

    // 详情页是独立界面：覆盖在主页面之上，顶栏仍保留用于导航与搜索。
    let detail_id = s
        .detail_app
        .as_deref()
        .filter(|id| s.dock.app(id).is_some());

    let content = if let Some(id) = detail_id {
        library_detail_page(s, id)
    } else if s.page == Page::Plugin {
        if let Some((plugin_id, page_id)) = &s.active_plugin_page {
            plugin_page::plugin_page(s, plugin_id, page_id)
        } else {
            console_page(s)
        }
    } else if s.page == Page::Console {
        console_page(s)
    } else {
        library_page(s)
    };

    let main = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(topbar::topbar(s))
        .child(content);

    root = root.child(main);

    if s.nav_menu_open {
        root = root.child(topbar::nav_menu_backdrop());
        root = root.child(topbar::nav_menu(s));
    }
    if s.dock.drawer_open {
        root = root.child(drawer::drawer_backdrop());
        root = root.child(drawer::drawer(s));
    }
    if s.settings_open {
        root = root.child(settings::settings_backdrop());
        root = root.child(settings::settings_panel(s));
    }
    if let Some(id) = s
        .detail_modal
        .as_deref()
        .filter(|id| s.dock.app(id).is_some())
    {
        root = root.child(detail::detail_modal_backdrop());
        root = root.child(detail::detail_modal(s, id));
    }
    if s.console.picker_open {
        root = root.child(console::widget_picker_backdrop());
        root = root.child(console::widget_picker(s));
    }
    if s.market.open {
        root = root.child(plugin_market::market_backdrop());
        root = root.child(plugin_market::market_modal(s));
    }
    if s.console.folder_panel.is_some() {
        root = root.child(console::folder_backdrop());
        root = root.child(console::folder_panel(s));
    }
    if s.console.rename_folder.is_some() {
        root = root.child(console::rename_backdrop());
        root = root.child(console::rename_dialog(s));
    }
    if s.devctl.logs.is_some() {
        root = root.child(console::widgets::devctl_logs_backdrop());
        root = root.child(console::widgets::devctl_logs_modal(s));
    }
    if s.console.app_menu.is_some() {
        root = root.child(console::app_action_menu(s));
    }
    if s.dock.modal_app.is_some() {
        root = root.child(modal::uninstall_modal(s));
    }
    if !s.dock.toasts.is_empty() {
        root = root.child(toasts::toasts_overlay(s));
    }

    root
}
