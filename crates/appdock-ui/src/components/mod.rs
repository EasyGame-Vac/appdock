//! 组件树入口：把各个组件组合成 AppDock 的根视图。

pub mod common;
pub mod console;
pub mod detail;
pub mod drawer;
pub mod library;
pub mod modal;
pub mod plugin_market;
pub mod settings;
pub mod sidebar;
pub mod toasts;
pub mod topbar;

use rune::{Cx, El, ScrollSpec, col, el, row};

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
                        .pt(22.0)
                        .px(24.0)
                        .pb(28.0)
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
    // 主题：跟随系统时每帧读取 Rune 的 system_dark（系统切换深浅色会重新运行视图）。
    theme::set_dark(s.prefs.theme.is_dark(cx.system_dark()));

    let mut root = el().key("app").w_full().h_full().fill(bg());

    // 详情页是独立界面：覆盖在主页面之上，顶栏仍保留用于导航与搜索。
    let detail_id = s
        .detail_app
        .as_deref()
        .filter(|id| s.dock.app(id).is_some());

    let content = if let Some(id) = detail_id {
        library_detail_page(s, id)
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
