//! 全局页面注册表：把「控制台」「软件库」视为内置页面，与外部插件提供的页面统一登记。
//!
//! 顶栏页面切换、当前页面判定与跳转都只依赖这里的 [`PageEntry`]，内置页面和插件页面对外表现一致，
//! 区别仅在 `source`（内置原生视图 / 外部插件插件协议页面）。

use crate::plugins::PluginState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinPage {
    Console,
    Library,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageSource {
    Builtin(BuiltinPage),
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
        matches!(self.source, PageSource::Builtin(_))
    }
}

/// 当前可用的全局页面：内置页面在前，插件页面按插件顺序追加。
pub fn available_pages(plugins: &PluginState) -> Vec<PageEntry> {
    let mut pages = vec![
        PageEntry {
            id: "builtin:console".into(),
            title: "控制台".into(),
            subtitle: "内置 · 桌面小组件与系统功能".into(),
            icon: "console".into(),
            source: PageSource::Builtin(BuiltinPage::Console),
        },
        PageEntry {
            id: "builtin:library".into(),
            title: "软件库".into(),
            subtitle: "内置 · 扫描、管理与更新本机软件".into(),
            icon: "grid".into(),
            source: PageSource::Builtin(BuiltinPage::Library),
        },
    ];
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
