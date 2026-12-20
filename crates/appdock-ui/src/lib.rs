//! AppDock 的组件层：主题 token、图标、封面生成与可组合的 Rune 组件。
//!
//! 组件都是普通的 Rust 函数：`fn(&AppState, ...) -> El`。它们不持有自己的状态，
//! 所有状态集中在 [`AppState`]（核心状态在 `appdock_core::Dock`），事件只做状态变更。

#![forbid(unsafe_code)]

pub mod art;
pub mod components;
pub mod icons;
pub mod theme;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use appdock_core::{AppItem, Dock};
use rune::{Pixels, TextEdit, Tx};

pub use components::view;

fn opt_arc_eq(a: &Option<Arc<[u8]>>, b: &Option<Arc<[u8]>>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => Arc::ptr_eq(x, y),
        (None, None) => true,
        _ => false,
    }
}

struct CachedVisual {
    icon_rgba: Option<Arc<[u8]>>,
    icon: Option<Pixels>,
}

/// 把真实图标 / 官方背景图的 RGBA 像素缓存成 Rune 的 [`Pixels`] 句柄（每帧复用同一份 GPU 纹理）。
#[derive(Default)]
pub struct IconCache {
    entries: HashMap<String, CachedVisual>,
}

impl IconCache {
    fn visual(&mut self, app: &AppItem) -> Option<&CachedVisual> {
        let icon_rgba = app.icon_image.as_ref().map(|i| i.rgba.clone());
        let icon_rgba = icon_rgba?;
        let stale = match self.entries.get(&app.id) {
            Some(entry) => !opt_arc_eq(&entry.icon_rgba, &Some(icon_rgba.clone())),
            None => true,
        };
        if stale {
            let icon = app
                .icon_image
                .as_ref()
                .map(|img| Pixels::from_rgba(img.width, img.height, img.rgba.to_vec()));
            self.entries.insert(
                app.id.clone(),
                CachedVisual {
                    icon_rgba: Some(icon_rgba),
                    icon,
                },
            );
        }
        self.entries.get(&app.id)
    }

    pub fn pixels_for(&mut self, app: &AppItem) -> Option<Pixels> {
        self.visual(app)?.icon.clone()
    }
}

/// 用户选择的主题模式：默认跟随系统深浅色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn cycle(self) -> Self {
        match self {
            ThemeMode::System => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::System => "跟随系统",
            ThemeMode::Light => "浅色",
            ThemeMode::Dark => "深色",
        }
    }

    pub fn icon(self) -> &'static rune::Icon {
        match self {
            ThemeMode::System => &icons::MONITOR,
            ThemeMode::Light => &icons::SUN,
            ThemeMode::Dark => &icons::MOON,
        }
    }

    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            ThemeMode::System => system_dark,
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        }
    }

    pub fn color_scheme(self) -> rune::ColorScheme {
        match self {
            ThemeMode::System => rune::ColorScheme::System,
            ThemeMode::Light => rune::ColorScheme::Light,
            ThemeMode::Dark => rune::ColorScheme::Dark,
        }
    }
}

/// 整个客户端的状态：核心领域状态 + 仅属于 UI 的输入框、主题与图标缓存。
pub struct AppState {
    pub dock: Dock,
    pub search: TextEdit,
    pub theme: ThemeMode,
    icons: RefCell<IconCache>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            dock: Dock::new(),
            search: TextEdit::default(),
            theme: ThemeMode::System,
            icons: RefCell::new(IconCache::default()),
        }
    }
}

impl AppState {
    /// 当前软件的真实图标（没有提取到时返回 `None`，界面回退到程序化图标）。
    pub fn icon_pixels(&self, app: &AppItem) -> Option<Pixels> {
        self.icons.borrow_mut().pixels_for(app)
    }

    /// 供弹窗的 `modal_tx` / `on_escape` 回调使用。
    pub fn close_modal(&mut self, _tx: &mut Tx) {
        self.dock.close_modal();
    }

    /// 供抽屉的回调使用（保留统一签名）。
    pub fn close_drawer(&mut self, _tx: &mut Tx) {
        self.dock.close_drawer();
    }
}
