//! 控制台小组件渲染注册表：仅保留桌面上的原生小组件（本地项目 / 笔记 / 音乐）。
//! 系统功能是独立的内置桌面项，在 `components/console/mod.rs` 中直接渲染。

mod dev_projects;
mod music;
mod notes;
mod plugin_widget;

pub use dev_projects::{devctl_logs_backdrop, devctl_logs_modal};
pub(crate) use plugin_widget::{PluginTarget, plugin_icon, render_tree};

use rune::El;

use crate::AppState;
use crate::console::WidgetKind;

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
            WidgetKind::Notes => notes::render(s, item_id),
            WidgetKind::Music => music::render(s, card_height),
        };
    }
    plugin_widget::render(s, item_id, plugin_id, widget_id)
}
