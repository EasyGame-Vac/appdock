//! 组件树入口：把各个组件组合成 AppDock 的根视图。

pub mod common;
pub mod drawer;
pub mod hero;
pub mod library;
pub mod modal;
pub mod sidebar;
pub mod toasts;
pub mod topbar;

use rune::{Cx, El, ScrollSpec, col, el, row};

use crate::AppState;
use crate::theme::{self, bg};

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    // 主题：跟随系统时每帧读取 Rune 的 system_dark（系统切换深浅色会重新运行视图）。
    theme::set_dark(s.theme.is_dark(cx.system_dark()));

    let mut root = el().key("app").w_full().h_full().fill(bg());

    let main = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(topbar::topbar(s))
        .child(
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
                                .px(26.0)
                                .pb(28.0)
                                .gap(22.0)
                                .child(hero::hero(s))
                                .child(library::library(s)),
                        ),
                ),
        );

    root = root.child(main);

    if s.dock.drawer_open {
        root = root.child(drawer::drawer_backdrop());
        root = root.child(drawer::drawer(s));
    }
    if s.dock.modal_app.is_some() {
        root = root.child(modal::uninstall_modal(s));
    }
    if !s.dock.toasts.is_empty() {
        root = root.child(toasts::toasts_overlay(s));
    }

    root
}
