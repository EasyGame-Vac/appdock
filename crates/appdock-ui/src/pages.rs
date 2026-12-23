//! 全局页面注册表：控制台为原生内置页，软件库作为内置插件页面注册，
//! 与外部插件提供的页面统一登记。
//!
//! 顶栏页面切换、当前页面判定与跳转都只依赖这里 [`PageEntry`]：
//! 内置插件页面（in-process 原生渲染，不走外部插件进程）与外部插件页面共用
//! 同一套页面条目；区别仅在 `source`（内置原生页 / 内置插件页 / 外部插件页）。

use crate::plugins::PluginState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinPage {
    Console,
}

/// 内置插件页面描述符（in-process：原生 Rust 渲染，随客户端提供，不需要安装）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinPagePlugin {
    pub plugin_id: &'static str,
    pub page_id: &'static str,
    pub name: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub icon: &'static str,
}

/// 内置「软件库」插件页面：软件扫描、管理与 winget 更新统一归属该插件。
pub const LIBRARY_PAGE: BuiltinPagePlugin = BuiltinPagePlugin {
    plugin_id: "core.library",
    page_id: "library",
    name: "软件库",
    title: "软件库",
    subtitle: "内置插件 · 扫描、管理与更新本机软件",
    icon: "grid",
};

pub const BUILTIN_PAGE_PLUGINS: [BuiltinPagePlugin; 1] = [LIBRARY_PAGE];

pub fn builtin_page_plugin(plugin_id: &str, page_id: &str) -> Option<&'static BuiltinPagePlugin> {
    BUILTIN_PAGE_PLUGINS
        .iter()
        .find(|plugin| plugin.plugin_id == plugin_id && plugin.page_id == page_id)
}

pub fn is_library_plugin_page(plugin_id: &str, page_id: &str) -> bool {
    plugin_id == LIBRARY_PAGE.plugin_id && page_id == LIBRARY_PAGE.page_id
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageSource {
    Builtin(BuiltinPage),
    BuiltinPlugin(BuiltinPagePlugin),
    Plugin { plugin_id: String, page_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageEntry {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon: String,
    pub source: PageSource,
}

impl PageEntry {
    pub fn is_builtin(&self) -> bool {
        matches!(
            self.source,
            PageSource::Builtin(_) | PageSource::BuiltinPlugin(_)
        )
    }
}

/// 当前可用的全局页面：内置页面在前，随后是内置插件页面与外部插件页面。
pub fn available_pages(plugins: &PluginState) -> Vec<PageEntry> {
    let mut pages = vec![PageEntry {
        id: "builtin:console".into(),
        title: "控制台".into(),
        subtitle: "内置 · 桌面小组件与系统功能".into(),
        icon: "console".into(),
        source: PageSource::Builtin(BuiltinPage::Console),
    }];
    for plugin in BUILTIN_PAGE_PLUGINS {
        pages.push(PageEntry {
            id: format!("plugin:{}:{}", plugin.plugin_id, plugin.page_id),
            title: plugin.title.into(),
            subtitle: plugin.subtitle.into(),
            icon: plugin.icon.into(),
            source: PageSource::BuiltinPlugin(plugin),
        });
    }
    for (manifest, page) in plugins.enabled_pages() {
        pages.push(PageEntry {
            id: format!("plugin:{}:{}", manifest.id, page.id),
            title: page.title.clone(),
            subtitle: manifest.name.clone(),
            icon: page.icon.clone(),
            source: PageSource::Plugin {
                plugin_id: manifest.id.clone(),
                page_id: page.id.clone(),
            },
        });
    }
    pages
}
