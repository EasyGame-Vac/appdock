//! 控制台小组件渲染注册表：桌面上的原生小组件（本地项目 / 音乐 / 系统媒体；笔记由外部插件渲染）。
//! 系统功能是独立的内置桌面项，在 `components/console/mod.rs` 中直接渲染。

mod dev_projects;
mod media_session;
mod music;
mod plugin_widget;

pub use dev_projects::{devctl_logs_backdrop, devctl_logs_modal};
pub(crate) use plugin_widget::{
    PluginTarget, plugin_icon, poll_markdown_images, render_topbar_tree, render_tree,
    render_tree_at, set_markdown_image_waker,
};

use rune::{El, Tx};

use crate::AppState;
use crate::console::WidgetKind;

/// 小组件卡片空白 / 标题区域的按压观察：只有点按卡片本身才触发整卡按压回弹，
/// 卡片内按钮、输入框等控件只保留各自反馈，不带动整卡动画。
pub(crate) fn observe_card_press(item_id: u64, el: El) -> El {
    el.on_pressing_change(move |s: &mut AppState, pressing, _tx: &mut Tx| {
        if pressing {
            s.console_widget_press = Some(item_id);
        } else if s.console_widget_press == Some(item_id) {
            s.console_widget_press = None;
        }
    })
}

pub fn render_plugin(
    s: &AppState,
    item_id: u64,
    plugin_id: &str,
    widget_id: &str,
    card_height: f32,
) -> El {
    if let Some(kind) = WidgetKind::from_plugin(plugin_id, widget_id) {
        return match kind {
            WidgetKind::DevProjects => dev_projects::render(s),
            WidgetKind::Music => music::render(s, card_height),
            WidgetKind::MediaSession => media_session::render(s, card_height),
        };
    }
    plugin_widget::render(s, item_id, plugin_id, widget_id)
}
