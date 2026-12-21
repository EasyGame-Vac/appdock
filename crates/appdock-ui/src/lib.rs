//! AppDock 的组件层：主题 token、图标、封面生成与可组合的 Rune 组件。
//!
//! 组件都是普通的 Rust 函数：`fn(&AppState, ...) -> El`。它们不持有自己的状态，
//! 所有状态集中在 [`AppState`]（核心状态在 `appdock_core::Dock`），事件只做状态变更。

#![forbid(unsafe_code)]

pub mod art;
pub mod components;
pub mod icons;
pub mod theme;
pub mod update;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use appdock_core::{AppItem, Dock, ToastIcon, ToastKind};
use rune::{Pixels, TextEdit, Tx, Waker};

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

    pub fn key(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "system" => Some(ThemeMode::System),
            "light" => Some(ThemeMode::Light),
            "dark" => Some(ThemeMode::Dark),
            _ => None,
        }
    }
}

/// 可持久化的应用设置（保存在 `%APPDATA%\AppDock\settings.ini`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub theme: ThemeMode,
    pub auto_check_updates: bool,
    pub watch_running: bool,
    pub show_store_apps: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            auto_check_updates: true,
            watch_running: true,
            show_store_apps: true,
        }
    }
}

fn prefs_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("AppDock").join("settings.ini")
}

/// 设置文件所在目录（`%APPDATA%\AppDock`）；设置面板里「打开配置目录」使用。
pub fn config_dir() -> PathBuf {
    prefs_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

impl Preferences {
    pub fn load() -> Self {
        match std::fs::read_to_string(prefs_path()) {
            Ok(text) => Self::parse(&text),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = prefs_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("无法创建设置目录 {}：{e}", dir.display()))?;
        }
        std::fs::write(&path, self.serialize())
            .map_err(|e| format!("无法写入 {}：{e}", path.display()))
    }

    fn serialize(&self) -> String {
        format!(
            "theme={}\nauto_check_updates={}\nwatch_running={}\nshow_store_apps={}\n",
            self.theme.key(),
            u8::from(self.auto_check_updates),
            u8::from(self.watch_running),
            u8::from(self.show_store_apps),
        )
    }

    fn parse(text: &str) -> Self {
        let mut prefs = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            let flag = match value.to_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => Some(true),
                "0" | "false" | "no" | "off" => Some(false),
                _ => None,
            };
            match key {
                "theme" => {
                    if let Some(theme) = ThemeMode::from_key(value) {
                        prefs.theme = theme;
                    }
                }
                "auto_check_updates" => {
                    if let Some(v) = flag {
                        prefs.auto_check_updates = v;
                    }
                }
                "watch_running" => {
                    if let Some(v) = flag {
                        prefs.watch_running = v;
                    }
                }
                "show_store_apps" => {
                    if let Some(v) = flag {
                        prefs.show_store_apps = v;
                    }
                }
                _ => {}
            }
        }
        prefs
    }
}

/// 整个客户端的状态：核心领域状态 + 仅属于 UI 的输入框、设置与图标缓存。
pub struct AppState {
    pub dock: Dock,
    pub search: TextEdit,
    pub prefs: Preferences,
    pub settings_open: bool,
    pub update: update::AppUpdateUi,
    updater: Option<update::AppUpdater>,
    icons: RefCell<IconCache>,
}

impl Default for AppState {
    fn default() -> Self {
        let prefs = Preferences::load();
        let mut dock = Dock::new();
        dock.set_auto_check_updates(prefs.auto_check_updates);
        dock.set_watch_running(prefs.watch_running);
        dock.set_show_store_apps(prefs.show_store_apps);
        Self {
            dock,
            search: TextEdit::default(),
            prefs,
            settings_open: false,
            update: update::AppUpdateUi::default(),
            updater: None,
            icons: RefCell::new(IconCache::default()),
        }
    }
}

impl AppState {
    /// 启动 AppDock 自更新服务（由 `AppSpec::setup` 在拿到 Rune `Waker` 后调用）。
    pub fn start_updater(&mut self, waker: Waker) {
        self.updater = update::AppUpdater::start(waker);
    }

    /// 每帧推进自更新状态机；返回 `true` 表示界面需要重绘。
    pub fn poll_updater(&mut self, tx: &mut Tx) -> bool {
        let Some(updater) = self.updater.as_mut() else {
            return false;
        };
        let mut toasts = Vec::new();
        let changed = updater.poll(&mut self.update, tx, &mut toasts);
        for (kind, icon, text) in toasts {
            self.dock.push_toast(kind, icon, text);
        }
        changed
    }

    /// 手动检查 AppDock 更新（检查通过后更新器会自动下载并校验）。
    pub fn app_check_updates(&mut self, _tx: &mut Tx) {
        let Some(updater) = self.updater.as_mut() else {
            self.dock.push_toast(
                ToastKind::Info,
                ToastIcon::Info,
                "当前运行模式未启动更新服务",
            );
            return;
        };
        updater.request_check(&mut self.update);
    }

    /// 安装已就绪的更新（Windows 上由 `--apply-update` 助手在退出后换包并重启）。
    pub fn app_install_update(&mut self, _tx: &mut Tx) {
        if let Some(updater) = self.updater.as_mut() {
            updater.request_install(&mut self.update);
        }
    }

    /// 应用退出时通知更新器（交由 `Drop` 完成收尾）。
    pub fn on_app_quit(&mut self) {
        if let Some(updater) = self.updater.as_mut() {
            updater.on_quit();
        }
    }

    fn save_prefs(&mut self) {
        if let Err(e) = self.prefs.save() {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("保存设置失败：{e}"),
            );
        }
    }

    pub fn set_theme(&mut self, mode: ThemeMode, tx: &mut Tx) {
        self.prefs.theme = mode;
        tx.set_color_scheme(mode.color_scheme());
        self.save_prefs();
    }

    pub fn set_auto_check_updates(&mut self, on: bool) {
        self.prefs.auto_check_updates = on;
        self.dock.set_auto_check_updates(on);
        self.save_prefs();
    }

    pub fn set_watch_running(&mut self, on: bool) {
        self.prefs.watch_running = on;
        self.dock.set_watch_running(on);
        self.save_prefs();
    }

    pub fn set_show_store_apps(&mut self, on: bool) {
        self.prefs.show_store_apps = on;
        self.dock.set_show_store_apps(on);
        self.save_prefs();
    }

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

#[cfg(test)]
mod preference_tests {
    use super::*;

    #[test]
    fn preferences_roundtrip_and_tolerate_noise() {
        let p = Preferences {
            theme: ThemeMode::Dark,
            auto_check_updates: false,
            watch_running: true,
            show_store_apps: false,
        };
        let text = p.serialize();
        assert_eq!(Preferences::parse(&text), p);

        let messy = "# comment\nunknown=1\ntheme=light\nwatch_running=no\nshow_store_apps=maybe\nauto_check_updates=1\n";
        let parsed = Preferences::parse(messy);
        assert_eq!(parsed.theme, ThemeMode::Light);
        assert!(!parsed.watch_running);
        assert!(parsed.auto_check_updates);
        // 非法值保持默认
        assert!(parsed.show_store_apps);
        assert_eq!(Preferences::parse("").theme, ThemeMode::System);
    }

    #[test]
    fn theme_mode_cycle_covers_all_modes() {
        let mut m = ThemeMode::System;
        m = m.cycle();
        assert_eq!(m, ThemeMode::Light);
        m = m.cycle();
        assert_eq!(m, ThemeMode::Dark);
        m = m.cycle();
        assert_eq!(m, ThemeMode::System);
    }
}
