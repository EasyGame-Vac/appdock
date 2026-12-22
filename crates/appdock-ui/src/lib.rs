//! AppDock 的组件层：主题 token、图标、封面生成与可组合的 Rune 组件。
//!
//! 组件都是普通的 Rust 函数：`fn(&AppState, ...) -> El`。它们不持有自己的状态，
//! 所有状态集中在 [`AppState`]（核心状态在 `appdock_core::Dock`），事件只做状态变更。

#![forbid(unsafe_code)]

pub mod activity;
pub mod art;
pub mod components;
pub mod console;
pub mod devctl;
pub mod icons;
pub mod pages;
pub mod plugin_market;
pub mod plugins;
pub mod theme;
pub mod update;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use activity::{
    ActivityAction, ActivityActionKind, ActivityLevel, ActivitySource, ActivityState, ActivityTab,
    NewMessage, NewTask, TaskStatus,
};
use appdock_core::{AppItem, Dock, ToastIcon, ToastKind};
use console::{AppMenuState, ConsoleState, DeskDrag, DeskResize, DeskItemKind, PickerTab, WidgetKind};
use devctl::{DevctlOp, DevctlState};
use plugin_market::{MarketEffect, MarketTab, PluginMarketState};
use plugins::PluginState;
use rune::{Pixels, TextEdit, Tx, Waker};

pub use components::view;

thread_local! {
    static BRAND_PIXELS: RefCell<Option<Pixels>> = const { RefCell::new(None) };
}

/// 内嵌应用头像（`assets/icon.png`）解码后的像素纹理，供顶栏 / 设置「关于」品牌区显示。
pub fn brand_pixels() -> Pixels {
    BRAND_PIXELS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let bytes = include_bytes!("../../../assets/icon.png");
            let (w, h, rgba) = rune::raster_rgba_contain(bytes, 256, 256, rune::ImageLimits::new())
                .expect("内嵌应用图标 assets/icon.png 解码失败");
            *slot = Some(Pixels::from_rgba(w, h, rgba));
        }
        slot.as_ref()
            .expect("内嵌应用图标纹理缺失")
            .clone()
    })
}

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

/// 主内容页：控制台或软件库。详情页独立覆盖在它们之上。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Console,
    Library,
    /// 顶级插件页面（具体页面由 `active_plugin_page` 指定）。
    Plugin,
}

/// 可持久化的应用设置（保存在 `%APPDATA%\AppDock\settings.ini`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub theme: ThemeMode,
    pub color_theme: theme::ColorTheme,
    pub auto_check_updates: bool,
    pub watch_running: bool,
    pub show_store_apps: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            color_theme: theme::ColorTheme::Github,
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
            "theme={}\ncolor_theme={}\nauto_check_updates={}\nwatch_running={}\nshow_store_apps={}\n",
            self.theme.key(),
            self.color_theme.key(),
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
                "color_theme" => {
                    if let Some(theme) = theme::ColorTheme::from_key(value) {
                        prefs.color_theme = theme;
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

/// 宿主内置流程（扫描、更新检查、winget 更新、AppDock 自更新）到活动中心的同步游标。
#[derive(Default)]
struct HostActivitySync {
    scanning: bool,
    scan_task: Option<String>,
    updates_checking: bool,
    updates_check_task: Option<String>,
    winget_active: Option<String>,
    winget_queue_len: usize,
    winget_task: Option<String>,
    updated_log_len: usize,
    app_update: Option<update::AppUpdateStatus>,
    app_update_task: Option<String>,
}

/// 整个客户端的状态：核心领域状态 + 仅属于 UI 的输入框、设置与图标缓存。
pub struct AppState {
    pub dock: Dock,
    pub search: TextEdit,
    pub prefs: Preferences,
    pub page: Page,
    /// 当前打开的独立详情页软件 ID（None 表示显示 `page` 对应主页面）。
    pub detail_app: Option<String>,
    /// 从控制台打开的软件详情弹窗（覆盖在控制台上，不切换到软件库）。
    pub detail_modal: Option<String>,
    pub console: ConsoleState,
    /// 是否已用 Dock 的扫描结果初始化过控制台 AppIcon（避免扫描前误删配置里的软件）。
    pub console_apps_seeded: bool,
    pub devctl: DevctlState,
    pub plugins: PluginState,
    /// 当前显示的顶级插件页面 `(plugin_id, page_id)`。
    pub active_plugin_page: Option<(String, String)>,
    pub market: PluginMarketState,
    pub settings_open: bool,
    /// 顶栏左上角「切换页面」下拉菜单是否展开。
    pub nav_menu_open: bool,
    pub update: update::AppUpdateUi,
    updater: Option<update::AppUpdater>,
    pub activity: ActivityState,
    pub activity_open: bool,
    pub activity_tab: ActivityTab,
    host_activity: HostActivitySync,
    icons: RefCell<IconCache>,
    /// 系统桌面壁纸缓存：`None` 尚未加载，`Some(None)` 加载失败。
    wallpaper: RefCell<Option<Option<Pixels>>>,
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
            page: Page::Console,
            detail_app: None,
            detail_modal: None,
            console: ConsoleState::load(),
            console_apps_seeded: false,
            devctl: DevctlState::new(),
            plugins: PluginState::load(),
            active_plugin_page: None,
            market: PluginMarketState::new(),
            settings_open: false,
            nav_menu_open: false,
            update: update::AppUpdateUi::default(),
            updater: None,
            activity: ActivityState::load(),
            activity_open: false,
            activity_tab: ActivityTab::Messages,
            host_activity: HostActivitySync::default(),
            icons: RefCell::new(IconCache::default()),
            wallpaper: RefCell::new(None),
        }
    }
}

impl AppState {
    /// 启动 AppDock 自更新服务（由 `AppSpec::setup` 在拿到 Rune `Waker` 后调用）。
    pub fn start_updater(&mut self, waker: Waker) {
        self.updater = update::AppUpdater::start(waker);
    }

    /// 保存 Rune 的唤醒回调，供后台 devctl / 插件线程完成后触发重绘。
    pub fn set_waker(&mut self, waker: Waker) {
        self.devctl.set_waker(waker.clone());
        self.plugins.set_waker(waker.clone());
        self.market.set_waker(waker);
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

    /// 打开活动中心弹窗（消息 / 任务）。
    pub fn open_activity(&mut self, tab: ActivityTab) {
        self.nav_menu_open = false;
        self.console.picker_open = false;
        self.console.app_menu = None;
        self.settings_open = false;
        self.market.open = false;
        self.dock.close_drawer();
        self.activity_tab = tab;
        self.activity_open = true;
    }

    pub fn close_activity(&mut self) {
        self.activity_open = false;
    }

    pub fn post_activity_message(&mut self, draft: NewMessage) -> bool {
        self.activity.post_message(draft)
    }

    pub fn run_activity_action(&mut self, action: &ActivityActionKind, _tx: &mut Tx) {
        match action {
            ActivityActionKind::OpenConsole => {
                self.close_activity();
                self.settings_open = false;
                self.nav_menu_open = false;
                self.dock.close_drawer();
                self.go_page(Page::Console);
            }
            ActivityActionKind::OpenLibrary => {
                self.close_activity();
                self.settings_open = false;
                self.nav_menu_open = false;
                self.dock.close_drawer();
                self.go_page(Page::Library);
            }
            ActivityActionKind::OpenSettings => {
                self.close_activity();
                self.nav_menu_open = false;
                self.dock.close_drawer();
                self.console.picker_open = false;
                self.console.app_menu = None;
                self.settings_open = true;
            }
            ActivityActionKind::OpenUpdateCenter => {
                self.close_activity();
                self.nav_menu_open = false;
                self.settings_open = false;
                self.console.picker_open = false;
                self.console.app_menu = None;
                self.dock.open_drawer();
            }
            ActivityActionKind::OpenActivityTasks => {
                self.activity_open = true;
                self.activity_tab = ActivityTab::Tasks;
            }
            ActivityActionKind::OpenPluginPage {
                plugin_id,
                page_id,
            } => {
                self.close_activity();
                self.open_plugin_page(plugin_id, page_id);
            }
            ActivityActionKind::PluginWidgetAction {
                item_id,
                action,
                args,
            } => {
                self.close_activity();
                self.plugin_widget_action(*item_id, action.clone(), args.clone());
            }
            ActivityActionKind::PluginPageAction {
                plugin_id,
                page_id,
                action,
                args,
            } => {
                self.close_activity();
                self.plugin_page_action(plugin_id, page_id, action.clone(), args.clone());
            }
        }
    }

    /// 取消活动中心里的任务；目前可取消的只有外部插件任务，取消请求交给插件任务管理器。
    pub fn cancel_activity_task(&mut self, task_id: &str) -> bool {
        if self.plugins.cancel_task(task_id) {
            return true;
        }
        false
    }

    /// 把宿主内置流程（扫描、更新检查、winget 更新、AppDock 自更新）同步到活动中心。
    pub fn poll_host_activity(&mut self) -> bool {
        let mut changed = false;

        /* ---------- 扫描软件 ---------- */
        let scanning = self.dock.scanning;
        if scanning && !self.host_activity.scanning {
            let draft = NewTask::new(ActivitySource::host("软件扫描"), "扫描本机软件")
                .key("scan")
                .subtitle("正在读取已安装软件…");
            let task_id = self.activity.start_task(draft);
            let _ = self
                .activity
                .update_task(&task_id, None, "正在读取已安装软件…");
            self.host_activity.scan_task = Some(task_id);
            changed = true;
        } else if !scanning && self.host_activity.scanning {
            if let Some(task_id) = self.host_activity.scan_task.take() {
                if let Some(err) = self
                    .dock
                    .last_error
                    .clone()
                    .filter(|e| !e.trim().is_empty())
                {
                    changed |= self.activity.finish_task(
                        &task_id,
                        TaskStatus::Failed(err.clone()),
                        format!("扫描失败：{err}"),
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("软件扫描"),
                            ActivityLevel::Error,
                            "软件扫描失败",
                            err,
                        )
                        .key("scan-result"),
                    );
                } else {
                    let count = self.dock.active_count();
                    changed |= self.activity.finish_task(
                        &task_id,
                        TaskStatus::Succeeded,
                        format!("扫描完成：发现 {count} 个软件"),
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("软件扫描"),
                            ActivityLevel::Success,
                            "软件扫描完成",
                            format!("发现 {count} 个可用软件"),
                        )
                        .key("scan-result"),
                    );
                }
            }
        }
        self.host_activity.scanning = scanning;

        /* ---------- 检查软件更新 ---------- */
        let updates_checking = self.dock.updates_checking;
        if updates_checking && !self.host_activity.updates_checking {
            let draft = NewTask::new(ActivitySource::host("更新中心"), "检查软件更新")
                .key("updates-check")
                .subtitle("通过 winget 查询可用更新…");
            let task_id = self.activity.start_task(draft);
            let _ = self
                .activity
                .update_task(&task_id, None, "正在通过 winget 查询可用更新…");
            self.host_activity.updates_check_task = Some(task_id);
            changed = true;
        } else if !updates_checking && self.host_activity.updates_checking {
            if let Some(task_id) = self.host_activity.updates_check_task.take() {
                if let Some(err) = self
                    .dock
                    .updates_error
                    .clone()
                    .filter(|e| !e.trim().is_empty())
                {
                    changed |= self.activity.finish_task(
                        &task_id,
                        TaskStatus::Failed(err.clone()),
                        format!("检查更新失败：{err}"),
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("更新中心"),
                            ActivityLevel::Error,
                            "检查软件更新失败",
                            err,
                        )
                        .key("updates-check-result")
                        .action(ActivityAction::new(
                            "打开更新中心",
                            ActivityActionKind::OpenUpdateCenter,
                        )),
                    );
                } else {
                    let count = self.dock.updates_count();
                    changed |= self.activity.finish_task(
                        &task_id,
                        TaskStatus::Succeeded,
                        format!("检查完成：发现 {count} 个可用更新"),
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("更新中心"),
                            if count > 0 {
                                ActivityLevel::Info
                            } else {
                                ActivityLevel::Success
                            },
                            "检查软件更新完成",
                            if count > 0 {
                                format!("发现 {count} 个可用更新，可前往更新中心处理")
                            } else {
                                "所有软件都是最新版本".to_string()
                            },
                        )
                        .key("updates-check-result")
                        .action(ActivityAction::new(
                            "打开更新中心",
                            ActivityActionKind::OpenUpdateCenter,
                        )),
                    );
                }
            }
        }
        self.host_activity.updates_checking = updates_checking;

        /* ---------- winget 更新队列 ---------- */
        let winget_busy =
            self.dock.active_update.is_some() || !self.dock.update_queue.is_empty();
        let winget_was_busy =
            self.host_activity.winget_active.is_some() || self.host_activity.winget_queue_len > 0;
        let winget_changed = self.host_activity.winget_active != self.dock.active_update
            || self.host_activity.winget_queue_len != self.dock.update_queue.len();
        if winget_busy {
            if !winget_was_busy {
                self.host_activity.updated_log_len = self.dock.updated_log.len();
            }
            if winget_changed || self.host_activity.winget_task.is_none() {
                let active_name = self
                    .dock
                    .active_update_info()
                    .map(|u| u.name.clone())
                    .or_else(|| {
                        self.dock
                            .update_queue
                            .front()
                            .and_then(|id| self.dock.update_entries().iter().find(|u| &u.winget_id == id))
                            .map(|u| u.name.clone())
                    });
                let queued = self.dock.update_queue.len();
                let subtitle = match &active_name {
                    Some(name) if queued > 0 => format!("{name} · 队列 {queued} 项"),
                    Some(name) => name.clone(),
                    None => format!("排队等待更新 · {queued} 项"),
                };
                let status_text = match &active_name {
                    Some(name) if queued > 0 => format!("正在更新 {name} · 另有 {queued} 项排队"),
                    Some(name) => format!("正在更新 {name}…"),
                    None => "准备更新…".to_string(),
                };
                let task_id = self.activity.start_task(
                    NewTask::new(ActivitySource::host("更新中心"), "更新软件")
                        .key("winget-update")
                        .subtitle(subtitle),
                );
                let _ = self.activity.update_task(&task_id, None, status_text);
                self.host_activity.winget_task = Some(task_id);
                changed = true;
            }
        } else if winget_was_busy {
            if let Some(task_id) = self.host_activity.winget_task.take() {
                let updated = self
                    .dock
                    .updated_log
                    .len()
                    .saturating_sub(self.host_activity.updated_log_len);
                if updated > 0 {
                    let names: Vec<String> = self
                        .dock
                        .updated_log
                        .iter()
                        .rev()
                        .take(updated)
                        .map(|e| format!("{} {}", e.name, e.latest))
                        .collect();
                    changed |= self.activity.finish_task(
                        &task_id,
                        TaskStatus::Succeeded,
                        format!("已更新 {updated} 个软件"),
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("更新中心"),
                            ActivityLevel::Success,
                            format!("已更新 {updated} 个软件"),
                            names.join("、"),
                        )
                        .key("winget-update-result")
                        .action(ActivityAction::new(
                            "查看更新中心",
                            ActivityActionKind::OpenUpdateCenter,
                        )),
                    );
                } else {
                    changed |= self.activity.finish_task(
                        &task_id,
                        TaskStatus::Failed("更新未完成，请查看更新中心".into()),
                        "更新未完成，请查看更新中心",
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("更新中心"),
                            ActivityLevel::Error,
                            "软件更新未完成",
                            "更新任务已结束，但没有软件被标记为已更新，请打开更新中心查看详情。",
                        )
                        .key("winget-update-result")
                        .action(ActivityAction::new(
                            "打开更新中心",
                            ActivityActionKind::OpenUpdateCenter,
                        )),
                    );
                }
            }
        }
        self.host_activity.winget_active = self.dock.active_update.clone();
        self.host_activity.winget_queue_len = self.dock.update_queue.len();

        /* ---------- AppDock 自身更新 ---------- */
        let app_status = self.update.status.clone();
        if self.host_activity.app_update.as_ref() != Some(&app_status) {
            use update::AppUpdateStatus as St;
            match &app_status {
                St::Checking => {
                    let task_id = self.activity.start_task(
                        NewTask::new(ActivitySource::host("AppDock 更新"), "AppDock 更新")
                            .key("appdock-update")
                            .subtitle("检查 GitHub Releases 新版本"),
                    );
                    let _ = self
                        .activity
                        .update_task(&task_id, None, "正在检查 GitHub Releases 新版本…");
                    self.host_activity.app_update_task = Some(task_id);
                    changed = true;
                }
                St::Downloading { version, .. } => {
                    let task_id = self.activity.start_task(
                        NewTask::new(ActivitySource::host("AppDock 更新"), "AppDock 更新")
                            .key("appdock-update")
                            .subtitle(format!("正在准备 v{version}")),
                    );
                    let _ = self.activity.update_task(
                        &task_id,
                        self.update.progress_fraction(),
                        self.update.status_text(),
                    );
                    self.host_activity.app_update_task = Some(task_id);
                    changed = true;
                }
                St::Installing { version } => {
                    let task_id = self.activity.start_task(
                        NewTask::new(ActivitySource::host("AppDock 更新"), "AppDock 更新")
                            .key("appdock-update")
                            .subtitle(format!("正在安装 v{version}")),
                    );
                    let _ = self
                        .activity
                        .update_task(&task_id, None, self.update.status_text());
                    self.host_activity.app_update_task = Some(task_id);
                    changed = true;
                }
                St::Ready { version } => {
                    if let Some(task_id) = self.host_activity.app_update_task.take() {
                        changed |= self.activity.finish_task(
                            &task_id,
                            TaskStatus::Succeeded,
                            format!("v{version} 已下载并通过校验"),
                        );
                    }
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("AppDock 更新"),
                            ActivityLevel::Success,
                            format!("AppDock v{version} 已就绪"),
                            "新版本已下载并通过签名校验，重启即可完成更新。",
                        )
                        .key("appdock-update-ready")
                        .action(ActivityAction::new(
                            "打开设置",
                            ActivityActionKind::OpenSettings,
                        )),
                    );
                }
                St::DownloadRequired { version } => {
                    if let Some(task_id) = self.host_activity.app_update_task.take() {
                        changed |= self.activity.finish_task(
                            &task_id,
                            TaskStatus::Succeeded,
                            format!("发现新版本 v{version}"),
                        );
                    }
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("AppDock 更新"),
                            ActivityLevel::Info,
                            format!("发现 AppDock 新版本 v{version}"),
                            "此构建需要通过浏览器下载安装包，可在设置中查看。",
                        )
                        .key("appdock-update-required")
                        .action(ActivityAction::new(
                            "打开设置",
                            ActivityActionKind::OpenSettings,
                        )),
                    );
                }
                St::Installed { version } => {
                    if let Some(task_id) = self.host_activity.app_update_task.take() {
                        changed |= self.activity.finish_task(
                            &task_id,
                            TaskStatus::Succeeded,
                            format!("已更新到 v{version}"),
                        );
                    }
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("AppDock 更新"),
                            ActivityLevel::Success,
                            format!("AppDock 已更新到 v{version}"),
                            "更新已完成。",
                        )
                        .key("appdock-updated"),
                    );
                }
                St::Error(message) => {
                    if let Some(task_id) = self.host_activity.app_update_task.take() {
                        changed |= self.activity.finish_task(
                            &task_id,
                            TaskStatus::Failed(message.clone()),
                            format!("更新失败：{message}"),
                        );
                    }
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("AppDock 更新"),
                            ActivityLevel::Error,
                            "AppDock 更新失败",
                            message.clone(),
                        )
                        .key("appdock-update-error")
                        .action(ActivityAction::new(
                            "打开设置",
                            ActivityActionKind::OpenSettings,
                        )),
                    );
                }
                St::UpToDate | St::Idle | St::Disabled => {
                    if let Some(task_id) = self.host_activity.app_update_task.take() {
                        changed |= self.activity.finish_task(
                            &task_id,
                            TaskStatus::Succeeded,
                            self.update.status_text(),
                        );
                    }
                }
            }
            self.host_activity.app_update = Some(app_status);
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
        self.plugins.shutdown_tasks();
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

    pub fn set_color_theme(&mut self, color_theme: theme::ColorTheme, _tx: &mut Tx) {
        self.prefs.color_theme = color_theme;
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

    /// 当前系统桌面壁纸（缩放为 1920×1080 内的 RGBA 纹理，懒加载并缓存）。
    pub fn wallpaper_pixels(&self) -> Option<Pixels> {
        let mut slot = self.wallpaper.borrow_mut();
        if slot.is_none() {
            let candidates = [
                appdock_core::wallpaper::system_wallpaper_path(),
                appdock_core::wallpaper::transcoded_wallpaper_path(),
            ];
            let mut loaded = None;
            for path in candidates.into_iter().flatten() {
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                if let Ok((w, h, rgba)) = rune::raster_rgba_contain(
                    &bytes,
                    1920,
                    1080,
                    rune::ImageLimits::new(),
                ) {
                    loaded = Some(Pixels::from_rgba(w, h, rgba));
                    break;
                }
            }
            *slot = Some(loaded);
        }
        slot.as_ref().and_then(|pixels| pixels.clone())
    }

    /// 供弹窗的 `modal_tx` / `on_escape` 回调使用。
    pub fn close_modal(&mut self, _tx: &mut Tx) {
        self.dock.close_modal();
    }

    /// 供抽屉的回调使用（保留统一签名）。
    pub fn close_drawer(&mut self, _tx: &mut Tx) {
        self.dock.close_drawer();
    }

    /* ---------------- 页面导航 ---------------- */

    /// 打开某个软件的独立详情页（同时保持它的强调色为当前主题色）。
    pub fn open_detail(&mut self, id: &str) {
        if self.dock.app(id).is_none() {
            return;
        }
        self.dock.select(id);
        self.detail_app = Some(id.to_string());
        self.detail_modal = None;
        self.console.app_menu = None;
        self.console.picker_open = false;
    }

    /// 在控制台上方打开独立软件详情弹窗（不切换页面、不显示软件库侧栏）。
    pub fn open_detail_modal(&mut self, id: &str) {
        if self.dock.app(id).is_none() {
            return;
        }
        self.dock.select(id);
        self.detail_modal = Some(id.to_string());
        self.console.app_menu = None;
        self.console.picker_open = false;
    }

    pub fn close_detail(&mut self) {
        self.detail_app = None;
        self.detail_modal = None;
    }

    pub fn close_detail_modal(&mut self, _tx: &mut Tx) {
        self.detail_modal = None;
    }

    pub fn go_page(&mut self, page: Page) {
        self.page = page;
        self.nav_menu_open = false;
        if page != Page::Plugin {
            self.active_plugin_page = None;
        }
        self.detail_app = None;
        self.detail_modal = None;
        self.console.picker_open = false;
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.menu_dismiss_item = None;
        self.console.folder_panel = None;
        self.console.rename_folder = None;
        self.console.edit_mode = false;
        self.console.drag = None;
        self.console.resize = None;
    }

    /// 打开某个插件提供的顶级页面（与「控制台」「软件库」同级）。
    pub fn open_plugin_page(&mut self, plugin_id: &str, page_id: &str) {
        if self.plugins.enabled_page_def(plugin_id, page_id).is_none() {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("插件页面不可用：{plugin_id}/{page_id}"),
            );
            return;
        }
        self.settings_open = false;
        self.nav_menu_open = false;
        self.dock.close_drawer();
        self.go_page(Page::Plugin);
        self.active_plugin_page = Some((plugin_id.to_string(), page_id.to_string()));
        let now = self.dock.clock;
        if self.plugins.page_state(plugin_id, page_id).is_none() {
            self.plugins.page_force_render(plugin_id, page_id, now);
        }
    }

    pub fn plugin_page_action(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        action: String,
        args: serde_json::Value,
    ) {
        if let Some(reason) = self.plugins.page_blocked_reason(plugin_id, page_id) {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("插件页面操作失败：{reason}"),
            );
            return;
        }
        let now = self.dock.clock;
        if !self
            .plugins
            .page_start_action(plugin_id, page_id, action, args, now)
        {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("插件页面操作未执行：{plugin_id} 正在处理其他操作"),
            );
        }
    }

    pub fn plugin_page_retry(&mut self, plugin_id: &str, page_id: &str) {
        let now = self.dock.clock;
        self.plugins.page_force_render(plugin_id, page_id, now);
    }

    /// 全部全局页面：内置页面（控制台 / 软件库）与插件页面统一注册。
    pub fn pages(&self) -> Vec<pages::PageEntry> {
        pages::available_pages(&self.plugins)
    }

    pub fn is_page_active(&self, entry: &pages::PageEntry) -> bool {
        match &entry.source {
            pages::PageSource::Builtin(pages::BuiltinPage::Console) => self.page == Page::Console,
            pages::PageSource::Builtin(pages::BuiltinPage::Library) => self.page == Page::Library,
            pages::PageSource::Plugin { plugin_id, page_id } => {
                self.page == Page::Plugin
                    && self
                        .active_plugin_page
                        .as_ref()
                        .is_some_and(|(pid, pgid)| pid == plugin_id && pgid == page_id)
            }
        }
    }

    pub fn open_page_entry(&mut self, entry: &pages::PageEntry) {
        match &entry.source {
            pages::PageSource::Builtin(pages::BuiltinPage::Console) => {
                self.settings_open = false;
                self.nav_menu_open = false;
                self.dock.close_drawer();
                self.go_page(Page::Console);
            }
            pages::PageSource::Builtin(pages::BuiltinPage::Library) => {
                self.settings_open = false;
                self.nav_menu_open = false;
                self.dock.close_drawer();
                self.go_page(Page::Library);
            }
            pages::PageSource::Plugin { plugin_id, page_id } => {
                self.open_plugin_page(plugin_id, page_id);
            }
        }
    }

    pub fn close_console_picker(&mut self, _tx: &mut Tx) {
        self.console.picker_open = false;
    }

    /// 扫描 / 卸载后若当前详情页的软件已不存在，自动退出详情页。
    pub fn prune_navigation(&mut self) -> bool {
        if let Some(id) = &self.detail_app
            && self.dock.app(id).is_none()
        {
            self.detail_app = None;
            return true;
        }
        if let Some(id) = &self.detail_modal
            && self.dock.app(id).is_none()
        {
            self.detail_modal = None;
            return true;
        }
        if let Some(menu) = &self.console.app_menu
            && (self.dock.app(&menu.app_id).is_none()
                || !self.console.items.iter().any(|i| i.id == menu.item_id))
        {
            self.console.app_menu = None;
            return true;
        }
        if let Some(fid) = self.console.folder_panel
            && !self
                .console
                .items
                .iter()
                .any(|i| i.id == fid && matches!(i.kind, DeskItemKind::Folder { .. }))
        {
            self.console.folder_panel = None;
            return true;
        }
        if let Some(fid) = self.console.rename_folder
            && !self
                .console
                .items
                .iter()
                .any(|i| i.id == fid && matches!(i.kind, DeskItemKind::Folder { .. }))
        {
            self.console.rename_folder = None;
            return true;
        }
        false
    }

    /* ---------------- 控制台：桌面 / 系统功能 / 小组件 / AppIcon / 文件夹 ---------------- */

    fn persist_console(&mut self) {
        if let Err(e) = self.console.save_config() {
            self.dock
                .push_toast(ToastKind::Warn, ToastIcon::Info, format!("保存控制台配置失败：{e}"));
        }
    }

    /// 让控制台桌面与 Dock 扫描结果保持一致：只移除已经卸载的 App；
    /// 不再自动把全部已安装软件铺到桌面——桌面 AppIcon 由用户自己添加。
    pub fn sync_console_desktop(&mut self) -> bool {
        if self.dock.scanning && self.dock.items.is_empty() {
            return false;
        }
        if !self.console_apps_seeded && self.dock.items.is_empty() && self.dock.last_error.is_some() {
            return false;
        }
        self.console_apps_seeded = true;
        let present: Vec<String> = self.dock.items.iter().map(|a| a.id.clone()).collect();
        let apps_changed = self.console.sync_apps(&present);
        let resized = self.clamp_console_plugin_sizes();
        let changed = apps_changed || resized;
        if changed {
            self.persist_console();
        }
        changed
    }

    pub fn console_launch_app(&mut self, app_id: &str) {
        let Some(app) = self.dock.app(app_id) else {
            return;
        };
        let name = app.name.clone();
        if self.dock.is_running(app_id) {
            self.dock.push_toast(
                ToastKind::Info,
                ToastIcon::Info,
                format!("{name} 已在运行，已切换到前台"),
            );
            return;
        }
        if self.dock.launching.as_deref() == Some(app_id) {
            self.dock.push_toast(
                ToastKind::Info,
                ToastIcon::Info,
                format!("{name} 正在启动…"),
            );
            return;
        }
        if self.dock.is_uninstalling(app_id) || self.dock.is_app_upgrading(app_id) {
            return;
        }
        if !app.can_launch() {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("{name} 没有可用的启动入口"),
            );
            return;
        }
        self.dock.launch(app_id);
    }

    /// 单击桌面 App：直接启动（弹窗刚关闭的那次按压只用于关闭弹窗，不误触启动）。
    pub fn console_app_press(&mut self, item_id: u64, app_id: &str) {
        if let Some(dismiss) = self.console.menu_dismiss_item.take() {
            if dismiss == item_id {
                return;
            }
        }
        if self.console.app_menu.is_some() {
            self.console.app_menu = None;
        }
        self.console_launch_app(app_id);
    }

    fn console_drag_geometry(&self, item_id: u64, pointer: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        let layout = self.console.layout();
        if let Some(placed) = layout.placed(item_id) {
            let rect = layout.item_rect(placed);
            let size = [rect[2], rect[3]];
            let grab = [
                (pointer[0] - rect[0]).clamp(0.0, rect[2]),
                (pointer[1] - rect[1]).clamp(0.0, rect[3]),
            ];
            (size, grab)
        } else {
            ([72.0, 72.0], [36.0, 36.0])
        }
    }

    pub fn console_open_app_menu(&mut self, item_id: u64, app_id: &str) {
        if self.dock.app(app_id).is_none() {
            return;
        }
        self.console.desktop_menu = None;
        self.console.app_menu = Some(AppMenuState {
            app_id: app_id.to_string(),
            item_id,
        });
        self.console.menu_dismiss_item = None;
        let (ghost_size, _) = self.console_drag_geometry(item_id, [0.0, 0.0]);
        self.console.drag = Some(DeskDrag {
            item_id,
            active: false,
            snapshot: self.console.items.clone(),
            pointer: [0.0, 0.0],
            merge_target: None,
            drop_target: None,
            drop_after: false,
            ghost_size,
            grab_offset: [ghost_size[0] * 0.5, ghost_size[1] * 0.5],
        });
    }

    pub fn console_close_app_menu(&mut self) {
        self.console.app_menu = None;
        if self.console.drag.as_ref().is_some_and(|d| !d.active) {
            self.console.drag = None;
        }
    }

    /// 弹窗打开时点到桌面其他元素的观察回调：关闭弹窗，并记住这次按压命中的 App，
    /// 让随后的“按住拖动”进入拖拽状态、单击不误触启动。
    pub fn console_menu_outside_press(&mut self, window_x: f32, window_y: f32) {
        if self.console.app_menu.is_none() {
            return;
        }
        let layout = self.console.layout();
        let page = self
            .console
            .page
            .min(layout.pages.len().saturating_sub(1));
        let hit = layout
            .hit_test(page, window_x, window_y, None)
            .map(|p| p.item_id);
        let hit_is_app = hit.is_some_and(|id| {
            self.console
                .item(id)
                .is_some_and(|item| matches!(item.kind, DeskItemKind::App { .. }))
        });
        self.console.app_menu = None;
        self.console.menu_dismiss_item = if hit_is_app { hit } else { None };
        if self.console.drag.as_ref().is_some_and(|d| !d.active) {
            self.console.drag = None;
        }
    }

    pub fn console_delete_app_from_desktop(&mut self, app_id: &str) {
        if self.console.hide_app(app_id) {
            self.persist_console();
            self.console.clamp_page();
            let name = self
                .dock
                .app(app_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| app_id.to_string());
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Trash,
                format!("已将 {name} 从桌面移除（可在「添加小部件 → 添加应用」或软件详情重新添加）"),
            );
        }
    }

    pub fn console_add_app_to_desktop(&mut self, app_id: &str) {
        if self.dock.app(app_id).is_none() {
            return;
        }
        if self.console.restore_app(app_id) {
            self.persist_console();
            let name = self
                .dock
                .app(app_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| app_id.to_string());
            self.dock.push_toast(
                ToastKind::Ok,
                ToastIcon::Check,
                format!("已将 {name} 添加到桌面"),
            );
        }
    }

    pub fn console_open_picker(&mut self) {
        self.console.picker_open = true;
        self.console.picker_tab = PickerTab::Recommended;
        self.console.picker_category = console::PickerCategory::All;
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.rename_folder = None;
    }

    pub fn console_set_edit_mode(&mut self, on: bool) {
        if self.console.edit_mode == on {
            return;
        }
        self.console.edit_mode = on;
        if !on {
            self.console.drag = None;
            self.console.resize = None;
            self.console.app_menu = None;
            self.console.menu_dismiss_item = None;
        }
    }

    pub fn console_edit_enter(&mut self) {
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.menu_dismiss_item = None;
        self.console_set_edit_mode(true);
    }

    /// 关闭桌面空白处右键的“添加已安装软件”菜单。
    pub fn console_close_desktop_menu(&mut self) {
        self.console.desktop_menu = None;
        self.console.desktop_menu_search = TextEdit::default();
    }

    /// 右键桌面空白处：在指针位置打开“添加已安装软件”菜单；
    /// 点在桌面图标 / 小组件 / 文件夹上时只关闭旧菜单，不弹出。
    pub fn console_desktop_secondary_press(&mut self, window_x: f32, window_y: f32, tx: &mut Tx) {
        if self.console.edit_mode
            || self.console.picker_open
            || self.console.folder_panel.is_some()
            || self.console.rename_folder.is_some()
        {
            return;
        }
        let layout = self.console.layout();
        let page = self
            .console
            .page
            .min(layout.page_count().saturating_sub(1));
        if layout.hit_test(page, window_x, window_y, None).is_some() {
            self.console.desktop_menu = None;
            return;
        }
        self.console.app_menu = None;
        self.console.drag = None;
        self.console.resize = None;
        self.console.desktop_menu_search = TextEdit::default();
        self.console.desktop_menu = Some([window_x, window_y]);
        tx.focus("desk-menu-search", true);
    }

    pub fn console_edit_exit(&mut self, _tx: &mut Tx) {
        if !self.console.edit_mode {
            return;
        }
        self.console_set_edit_mode(false);
        self.dock
            .push_toast(ToastKind::Info, ToastIcon::Check, "已完成桌面编辑");
    }

    pub fn console_cycle_wallpaper(&mut self) {
        self.console.wallpaper_variant = (self.console.wallpaper_variant + 1) % 3;
        let names = ["系统壁纸 · 标准", "系统壁纸 · 通透", "纯色背景"];
        self.dock.push_toast(
            ToastKind::Ok,
            ToastIcon::Check,
            format!("背景已切换：{}", names[self.console.wallpaper_variant as usize]),
        );
    }

    pub fn console_toggle_wallpaper_effect(&mut self) {
        self.console.wallpaper_soft = !self.console.wallpaper_soft;
        self.dock.push_toast(
            ToastKind::Info,
            ToastIcon::Info,
            if self.console.wallpaper_soft {
                "背景遮罩：柔和"
            } else {
                "背景遮罩：清透"
            },
        );
    }

    /* ---------------- 桌面项拖拽 / 合并文件夹 / 调整大小 ---------------- */

    fn console_item_name(&self, item: &console::DeskItem) -> String {
        match &item.kind {
            DeskItemKind::System => "系统功能".into(),
            DeskItemKind::Plugin {
                plugin_id,
                widget_id,
            } => self.widget_title(plugin_id, widget_id),
            DeskItemKind::Folder { name, .. } => {
                if name.trim().is_empty() {
                    "文件夹".into()
                } else {
                    name.clone()
                }
            }
            DeskItemKind::App { app_id } => self
                .dock
                .app(app_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| app_id.clone()),
        }
    }

    pub fn console_begin_drag(&mut self, item_id: u64, pointer: [f32; 2], active: bool) {
        if self.console.item(item_id).is_none() {
            return;
        }
        let (ghost_size, grab_offset) = self.console_drag_geometry(item_id, pointer);
        self.console.drag = Some(DeskDrag {
            item_id,
            active,
            snapshot: self.console.items.clone(),
            pointer,
            merge_target: None,
            drop_target: None,
            drop_after: false,
            ghost_size,
            grab_offset,
        });
    }

    /// 从长按弹窗（按住不松继续移动）或弹窗打开后再次按住拖动进入拖拽状态。
    pub fn console_activate_drag(&mut self, item_id: u64, pointer: [f32; 2]) {
        self.console.app_menu = None;
        self.console.menu_dismiss_item = None;
        let same = self
            .console
            .drag
            .as_ref()
            .is_some_and(|d| d.item_id == item_id && d.snapshot.len() == self.console.items.len());
        if !same {
            self.console_begin_drag(item_id, pointer, true);
        } else if let Some(drag) = self.console.drag.as_mut() {
            drag.active = true;
            drag.pointer = pointer;
        }
        self.console_update_drag(pointer);
        self.dock.push_toast(
            ToastKind::Info,
            ToastIcon::Info,
            "已进入拖拽状态 · 拖动排序，叠到其他 App 上可合并文件夹",
        );
    }

    pub fn console_update_drag(&mut self, pointer: [f32; 2]) {
        let Some(drag) = self.console.drag.as_ref() else {
            return;
        };
        if !drag.active {
            return;
        }
        let item_id = drag.item_id;
        if let Some(drag) = self.console.drag.as_mut() {
            drag.pointer = pointer;
        }
        let layout = self.console.layout();
        let Some(placed) = layout.placed(item_id).cloned() else {
            return;
        };
        let page = placed.page;
        let target = layout
            .hit_test(page, pointer[0], pointer[1], Some(item_id))
            .cloned();
        let Some(source_idx) = self.console.items.iter().position(|i| i.id == item_id) else {
            return;
        };
        let source_kind = self.console.items[source_idx].kind.clone();
        let mut merge_target: Option<u64> = None;
        let mut drop_target: Option<u64> = None;
        let mut drop_after = false;
        let mut reorder: Option<(usize, usize)> = None;
        let placed_for_page = layout.pages.get(page);
        if target.is_none()
            && let Some(entries) = placed_for_page
        {
            // 拖到空白格：按鼠标所在的网格单元插入到对应位置，松手后自动重新排整齐。
            let pitch = layout.metrics.cell + layout.metrics.gap;
            let gx = layout.grid_x;
            let gy = layout.grid_y;
            let gw = layout.metrics.grid_w;
            let gh = layout.metrics.grid_h;
            if pointer[0] >= gx
                && pointer[0] <= gx + gw
                && pointer[1] >= gy
                && pointer[1] <= gy + gh
            {
                let cell_x =
                    ((pointer[0] - gx) / pitch).floor().clamp(0.0, (layout.metrics.cols - 1) as f32)
                        as usize;
                let cell_y =
                    ((pointer[1] - gy) / pitch).floor().clamp(0.0, (layout.metrics.rows - 1) as f32)
                        as usize;
                let mut sorted: Vec<&console::PlacedItem> = entries
                    .iter()
                    .filter(|p| p.item_id != item_id)
                    .collect();
                sorted.sort_by_key(|p| (p.y, p.x));
                if let Some(next) = sorted
                    .iter()
                    .find(|p| p.y > cell_y || (p.y == cell_y && p.x > cell_x))
                {
                    drop_target = Some(next.item_id);
                    let mut to = next.item_index;
                    if source_idx < to {
                        to = to.saturating_sub(1);
                    }
                    let to = to.min(self.console.items.len().saturating_sub(1));
                    if to != source_idx {
                        reorder = Some((source_idx, to));
                    }
                } else if let Some(last) = sorted.last() {
                    drop_target = Some(last.item_id);
                    drop_after = true;
                    let mut to = last.item_index + 1;
                    if source_idx < to {
                        to = to.saturating_sub(1);
                    }
                    let to = to.min(self.console.items.len().saturating_sub(1));
                    if to != source_idx {
                        reorder = Some((source_idx, to));
                    }
                }
            }
        }
        if let Some(target) = target {
            let target_idx = target.item_index;
            let target_kind = self
                .console
                .items
                .get(target_idx)
                .map(|i| i.kind.clone());
            let can_merge = matches!(source_kind, DeskItemKind::App { .. })
                && matches!(
                    target_kind,
                    Some(DeskItemKind::App { .. }) | Some(DeskItemKind::Folder { .. })
                );
            if can_merge {
                merge_target = Some(target.item_id);
            } else {
                let rect = layout.item_rect(&target);
                let after = pointer[0] > rect[0] + rect[2] / 2.0;
                drop_target = Some(target.item_id);
                drop_after = after;
                if target_idx != source_idx {
                    let mut to = target_idx + usize::from(after);
                    if source_idx < to {
                        to = to.saturating_sub(1);
                    }
                    let to = to.min(self.console.items.len().saturating_sub(1));
                    if to != source_idx {
                        reorder = Some((source_idx, to));
                    }
                }
            }
        }
        if let Some((from, to)) = reorder {
            let item = self.console.items.remove(from);
            self.console.items.insert(to.min(self.console.items.len()), item);
        }
        if let Some(drag) = self.console.drag.as_mut() {
            drag.merge_target = merge_target;
            drag.drop_target = drop_target;
            drag.drop_after = drop_after;
        }
    }

    pub fn console_end_drag(&mut self, cancelled: bool) {
        let Some(drag) = self.console.drag.take() else {
            return;
        };
        if !drag.active {
            // 长按弹窗松开：弹窗保持显示，不进入拖拽。
            return;
        }
        self.console.app_menu = None;
        // 长按从普通桌面进入拖拽时先保持原视图，等手势结束再切到编辑态，避免重建元素打断当前拖拽。
        self.console.edit_mode = true;
        if cancelled {
            self.console.items = drag.snapshot;
            self.console.clamp_page();
            self.persist_console();
            self.dock
                .push_toast(ToastKind::Info, ToastIcon::Info, "已取消拖动并恢复桌面布局");
            return;
        }
        let Some(source) = self.console.item(drag.item_id).cloned() else {
            self.console.items = drag.snapshot;
            return;
        };
        let mut changed = false;
        let mut message: Option<String> = None;
        if let Some(target_id) = drag.merge_target {
            if let Some(target) = self.console.item(target_id).cloned()
                && source.is_app()
            {
                if target.is_folder() {
                    if self.console.add_app_to_folder(target_id, drag.item_id) {
                        changed = true;
                        message = Some(format!(
                            "已将 {} 移入「{}」",
                            self.console_item_name(&source),
                            target.title()
                        ));
                    }
                } else if target.is_app()
                    && let Some(_folder_id) = self.console.merge_apps_to_folder(target_id, drag.item_id)
                {
                    changed = true;
                    message = Some("已合并为文件夹，可重命名或继续拖入 App".into());
                }
            }
            if !changed {
                self.console.items = drag.snapshot;
            }
        } else {
            let before: Vec<u64> = drag.snapshot.iter().map(|i| i.id).collect();
            let after: Vec<u64> = self.console.items.iter().map(|i| i.id).collect();
            if before != after {
                changed = true;
                message = Some("已调整桌面顺序".into());
            }
        }
        if changed {
            self.console.clamp_page();
            self.persist_console();
            if let Some(msg) = message {
                self.dock.push_toast(ToastKind::Ok, ToastIcon::Check, msg);
            }
        }
    }

    pub fn console_begin_resize(&mut self, item_id: u64, pointer: [f32; 2]) {
        let Some(item) = self.console.item(item_id).cloned() else {
            return;
        };
        self.console.resize = Some(DeskResize {
            item_id,
            start_pointer: pointer,
            start_w: item.w,
            start_h: item.h,
            snapshot_item: item,
            changed: false,
        });
    }

    pub fn console_update_resize(&mut self, pointer: [f32; 2]) {
        let Some(ctx) = self.console.resize.clone() else {
            return;
        };
        let metrics = self.console.metrics();
        let pitch = (metrics.cell + metrics.gap).max(16.0);
        let dx = pointer[0] - ctx.start_pointer[0];
        let dy = pointer[1] - ctx.start_pointer[1];
        let d_w = (dx / pitch).round() as i32;
        let d_h = (dy / pitch).round() as i32;
        let Some(item) = self.console.item(ctx.item_id) else {
            return;
        };
        let kind = item.kind.clone();
        let plugin_min = match &kind {
            DeskItemKind::Plugin {
                plugin_id,
                widget_id,
            } => self.widget_min_size(plugin_id, widget_id),
            _ => None,
        };
        let Some(item) = self.console.item_mut(ctx.item_id) else {
            return;
        };
        let (new_w, new_h) = match kind {
            DeskItemKind::App { .. } | DeskItemKind::Folder { .. } => {
                let delta = if dx.abs() >= dy.abs() { d_w } else { d_h };
                let max_size = console::MAX_ICON_LEVEL
                    .min(metrics.cols as u8)
                    .min(metrics.rows as u8)
                    .max(1);
                let s = (ctx.start_w as i32 + delta).clamp(1, max_size as i32) as u8;
                (s, s)
            }
            DeskItemKind::System | DeskItemKind::Plugin { .. } => {
                let (min_w, min_h) = match kind {
                    DeskItemKind::System => console::SYSTEM_MIN_SIZE,
                    DeskItemKind::Plugin { .. } => {
                        plugin_min.unwrap_or(console::PLUGIN_MIN_SIZE)
                    }
                    _ => (1, 1),
                };
                let max_w = console::MAX_WIDGET_W.min(metrics.cols as u8).max(1);
                let max_h = console::MAX_WIDGET_H.min(metrics.rows as u8).max(1);
                let min_w = min_w.min(max_w) as i32;
                let min_h = min_h.min(max_h) as i32;
                let w = (ctx.start_w as i32 + d_w).clamp(min_w, max_w as i32) as u8;
                let h = (ctx.start_h as i32 + d_h).clamp(min_h, max_h as i32) as u8;
                (w, h)
            }
        };
        if (new_w, new_h) != (item.w, item.h) {
            item.w = new_w;
            item.h = new_h;
            if let Some(ctx) = self.console.resize.as_mut() {
                ctx.changed = true;
            }
        }
    }

    pub fn console_end_resize(&mut self, cancelled: bool) {
        let Some(ctx) = self.console.resize.take() else {
            return;
        };
        if cancelled {
            if let Some(item) = self.console.item_mut(ctx.item_id) {
                *item = ctx.snapshot_item;
            }
            self.console.clamp_page();
            self.dock
                .push_toast(ToastKind::Info, ToastIcon::Info, "已取消调整大小");
            return;
        }
        if ctx.changed {
            self.console.clamp_page();
            self.persist_console();
            if let Some(item) = self.console.item(ctx.item_id) {
                let label = self.console_item_name(item);
                let size = format!("{}×{}", item.w, item.h);
                self.dock.push_toast(
                    ToastKind::Ok,
                    ToastIcon::Check,
                    format!("已调整「{label}」大小为 {size}"),
                );
            }
        }
    }

    /// Esc 统一处理：先取消拖拽/调整大小/弹窗/文件夹面板/小部件面板/编辑态。
    pub fn console_escape(&mut self, tx: &mut Tx) -> bool {
        if self.console.resize.is_some() {
            self.console_end_resize(true);
            return true;
        }
        if self.console.drag.as_ref().is_some_and(|d| d.active) {
            self.console_end_drag(true);
            return true;
        }
        if self.console.drag.is_some() {
            self.console.drag = None;
        }
        if self.console.desktop_menu.is_some() {
            self.console.desktop_menu = None;
            return true;
        }
        if self.console.app_menu.is_some() {
            self.console_close_app_menu();
            return true;
        }
        if self.console.rename_folder.is_some() {
            self.console.rename_folder = None;
            return true;
        }
        if self.console.folder_panel.is_some() {
            self.console.folder_panel = None;
            return true;
        }
        if self.console.picker_open {
            self.console.picker_open = false;
            return true;
        }
        if self.console.edit_mode {
            self.console_edit_exit(tx);
            return true;
        }
        false
    }

    /* ---------------- 文件夹面板 / 重命名 ---------------- */

    pub fn console_open_folder_panel(&mut self, folder_id: u64) {
        if self
            .console
            .item(folder_id)
            .is_some_and(|i| i.is_folder())
        {
            self.console.folder_panel = Some(folder_id);
            self.console.app_menu = None;
        }
    }

    pub fn console_close_folder_panel(&mut self, _tx: &mut Tx) {
        self.console.folder_panel = None;
    }

    pub fn console_remove_app_from_folder(&mut self, folder_id: u64, app_id: &str) {
        if self.console.remove_app_from_folder(folder_id, app_id) {
            self.persist_console();
            let name = self
                .dock
                .app(app_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| app_id.to_string());
            self.dock.push_toast(
                ToastKind::Ok,
                ToastIcon::Check,
                format!("已将 {name} 移出文件夹"),
            );
        }
    }

    pub fn console_dissolve_folder(&mut self, folder_id: u64) {
        if self.console.dissolve_folder(folder_id) {
            self.persist_console();
            self.console.clamp_page();
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                "已解散文件夹，App 已放回桌面",
            );
        }
    }

    pub fn console_open_folder_rename(&mut self, folder_id: u64) {
        let Some(folder) = self.console.item(folder_id).filter(|i| i.is_folder()) else {
            return;
        };
        let name = folder.title();
        self.console.rename_folder = Some(folder_id);
        self.console.rename_input = TextEdit::new(name);
        self.console.app_menu = None;
    }

    pub fn console_close_folder_rename(&mut self, _tx: &mut Tx) {
        self.console.rename_folder = None;
    }

    pub fn console_save_folder_rename(&mut self, _tx: &mut Tx) {
        let Some(folder_id) = self.console.rename_folder else {
            return;
        };
        let name = self.console.rename_input.text.trim().to_string();
        if name.is_empty() {
            self.dock
                .push_toast(ToastKind::Warn, ToastIcon::Info, "文件夹名称不能为空");
            return;
        }
        if self.console.rename_folder(folder_id, &name) {
            self.console.rename_folder = None;
            self.persist_console();
            let label = self.console.rename_input.text.trim().chars().take(24).collect::<String>();
            self.dock.push_toast(
                ToastKind::Ok,
                ToastIcon::Check,
                format!("文件夹已重命名为「{label}」"),
            );
        }
    }

    /* ---------------- 小组件 / 固定 / 笔记 / 音乐 ---------------- */

    pub fn console_add_widget(&mut self, kind: WidgetKind) {
        self.console.add_widget(kind);
        self.persist_console();
        self.dock.push_toast(
            ToastKind::Ok,
            ToastIcon::Check,
            format!("已添加「{}」小组件", kind.title()),
        );
    }

    pub fn console_remove_widget(&mut self, id: u64) {
        if let Some(kind) = self.console.remove_item(id) {
            if kind.widget_plugin() == Some(WidgetKind::Music)
                && !self.console.has_kind(WidgetKind::Music)
            {
                self.console.music_stop();
            }
            self.plugins.forget_item(id);
            self.console.clamp_page();
            self.persist_console();
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                "已移除小组件",
            );
        }
    }

    pub fn console_toggle_desktop_app(&mut self, app_id: &str) {
        let name = self
            .dock
            .app(app_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "该软件".into());
        if self.console.app_on_desktop(app_id) {
            if self.console.hide_app(app_id) {
                self.console.clamp_page();
                self.persist_console();
                self.dock.push_toast(
                    ToastKind::Info,
                    ToastIcon::Info,
                    format!("已将 {name} 从桌面移除"),
                );
            }
        } else if self.console.restore_app(app_id) {
            self.persist_console();
            self.console.clamp_page();
            self.dock.push_toast(
                ToastKind::Ok,
                ToastIcon::Check,
                format!("已将 {name} 添加到桌面"),
            );
        }
    }

    pub fn console_save_note(&mut self, id: u64) {
        match self.console.save_note(id) {
            Ok(()) => {
                self.console.note_error = None;
            }
            Err(e) => {
                if self.console.note_error.as_deref() != Some(e.as_str()) {
                    self.console.note_error = Some(e.clone());
                    self.dock.push_toast(
                        ToastKind::Warn,
                        ToastIcon::Info,
                        format!("保存笔记失败：{e}"),
                    );
                }
            }
        }
    }

    pub fn console_add_music(&mut self, paths: Vec<PathBuf>) {
        let added = self.console.music_add_paths(&paths);
        if added == 0 {
            return;
        }
        if let Err(e) = self.console.save_playlist() {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("保存播放列表失败：{e}"),
            );
            return;
        }
        self.dock.push_toast(
            ToastKind::Ok,
            ToastIcon::Check,
            format!("已添加 {added} 首音乐"),
        );
    }

    fn report_music_result(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.console.music_error = None;
            }
            Err(e) => {
                self.console.music_error = Some(e.clone());
                self.dock
                    .push_toast(ToastKind::Warn, ToastIcon::Info, format!("音乐播放失败：{e}"));
            }
        }
    }

    pub fn console_music_play(&mut self, index: usize) {
        let result = self.console.music_play_index(index);
        self.report_music_result(result);
    }

    pub fn console_music_toggle(&mut self) {
        let result = self.console.music_toggle();
        self.report_music_result(result);
    }

    pub fn console_music_next(&mut self) {
        let result = self.console.music_next();
        self.report_music_result(result);
    }

    pub fn console_music_prev(&mut self) {
        let result = self.console.music_prev();
        self.report_music_result(result);
    }

    pub fn console_music_remove_track(&mut self, index: usize) {
        self.console.music_remove_track(index);
        if let Err(e) = self.console.save_playlist() {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("保存播放列表失败：{e}"),
            );
        }
    }

    pub fn console_music_adjust_volume(&mut self, delta: f32) {
        self.console.music_adjust_volume(delta);
        self.persist_console();
    }

    pub fn console_music_toggle_mute(&mut self) {
        self.console.music_toggle_mute();
        self.persist_console();
    }

    pub fn music_is_playing(&self) -> bool {
        self.console.music_is_playing()
    }

    pub fn poll_console(&mut self) -> bool {
        let before_error = self.console.music_error.clone();
        let playing = self.console.poll_music();
        if self.console.music_error != before_error
            && let Some(err) = self.console.music_error.clone()
        {
            self.dock
                .push_toast(ToastKind::Warn, ToastIcon::Info, format!("音乐播放失败：{err}"));
        }
        playing
    }

    /* ---------------- 本地项目（devctl） ---------------- */

    fn devctl_visible(&self) -> bool {
        self.page == Page::Console
            && self.detail_app.as_deref().is_none_or(|id| self.dock.app(id).is_none())
            && self.console.has_kind(WidgetKind::DevProjects)
    }

    pub fn poll_devctl(&mut self, now: f64) -> bool {
        let visible = self.devctl_visible();
        let (changed, toasts) = self.devctl.poll(now, visible);
        for (kind, icon, text) in toasts {
            self.dock.push_toast(kind, icon, text);
        }
        changed
    }

    pub fn devctl_next_wake(&self, now: f64) -> Option<f64> {
        let visible = self.devctl_visible();
        self.devctl.next_wake(now, visible)
    }

    pub fn devctl_refresh(&mut self) {
        let now = self.dock.clock;
        self.devctl.refresh(now);
    }

    pub fn devctl_start(&mut self, name: &str) {
        let now = self.dock.clock;
        self.devctl.start_action(name.to_string(), DevctlOp::Start, now);
    }

    pub fn devctl_stop(&mut self, name: &str) {
        let now = self.dock.clock;
        self.devctl.start_action(name.to_string(), DevctlOp::Stop, now);
    }

    pub fn devctl_restart(&mut self, name: &str) {
        let now = self.dock.clock;
        self.devctl.start_action(name.to_string(), DevctlOp::Restart, now);
    }

    pub fn devctl_open_project(&mut self, name: &str) {
        let Some(project) = self.devctl.projects.iter().find(|p| p.name == name) else {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("找不到项目 {name}"),
            );
            return;
        };
        let Some(url) = project.url.clone() else {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("{name} 没有配置端口或 URL"),
            );
            return;
        };
        if let Err(e) = appdock_core::actions::open_url(&url) {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("无法打开 {url}：{e}"),
            );
        }
    }

    pub fn devctl_open_logs(&mut self, name: &str) {
        self.devctl.open_logs(name.to_string());
    }

    pub fn devctl_refresh_logs(&mut self) {
        if let Some(logs) = self.devctl.logs.as_ref() {
            let name = logs.name.clone();
            self.devctl.open_logs(name);
        }
    }

    pub fn close_devctl_logs(&mut self, _tx: &mut Tx) {
        self.devctl.close_logs();
    }

    /* ---------------- 插件系统 ---------------- */

    /// 内置与外部插件组件统一的标题查询。
    pub fn widget_title(&self, plugin_id: &str, widget_id: &str) -> String {
        if let Some(kind) = WidgetKind::from_plugin(plugin_id, widget_id) {
            kind.title().to_string()
        } else {
            self.plugins.widget_title(plugin_id, widget_id)
        }
    }

    /// 内置与外部插件组件统一的最小网格尺寸查询。
    pub fn widget_min_size(&self, plugin_id: &str, widget_id: &str) -> Option<(u8, u8)> {
        if let Some(kind) = WidgetKind::from_plugin(plugin_id, widget_id) {
            Some(kind.min_size())
        } else {
            self.plugins.widget_min_size(plugin_id, widget_id)
        }
    }

    /// 内置与外部插件组件统一的卡片图标查询。
    pub fn widget_icon(&self, plugin_id: &str, widget_id: &str) -> &'static rune::Icon {
        if let Some(kind) = WidgetKind::from_plugin(plugin_id, widget_id) {
            return crate::components::console::widgets::plugin_icon(kind.icon());
        }
        self.plugins
            .enabled_widget_def(plugin_id, widget_id)
            .map(|def| crate::components::console::widgets::plugin_icon(&def.icon))
            .unwrap_or(&crate::icons::SPARKLE)
    }

    fn plugin_instances(&self) -> Vec<(u64, String, String)> {
        self.console
            .items
            .iter()
            .filter_map(|item| match &item.kind {
                DeskItemKind::Plugin {
                    plugin_id,
                    widget_id,
                } if WidgetKind::from_plugin(plugin_id, widget_id).is_none() => {
                    Some((item.id, plugin_id.clone(), widget_id.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// 按插件清单声明的 `minW/minH` 修正桌面上已有插件组件的尺寸（插件新增/更新/修改清单后调用）。
    fn clamp_console_plugin_sizes(&mut self) -> bool {
        let mut resized = false;
        for item in &mut self.console.items {
            if let DeskItemKind::Plugin {
                plugin_id,
                widget_id,
            } = &item.kind
            {
                let min_size = WidgetKind::from_plugin(plugin_id, widget_id)
                    .map(WidgetKind::min_size)
                    .or_else(|| self.plugins.widget_min_size(plugin_id, widget_id));
                if let Some((min_w, min_h)) = min_size {
                    let w = item.w.clamp(min_w, console::MAX_WIDGET_W);
                    let h = item.h.clamp(min_h, console::MAX_WIDGET_H);
                    if (w, h) != (item.w, item.h) {
                        item.w = w;
                        item.h = h;
                        resized = true;
                    }
                }
            }
        }
        resized
    }

    fn plugins_visible(&self) -> bool {
        self.page == Page::Console && self.detail_app.is_none() && self.detail_modal.is_none()
    }

    fn plugin_page_visible(&self) -> bool {
        self.page == Page::Plugin && self.detail_app.is_none() && self.detail_modal.is_none()
    }

    fn apply_plugin_activity_events(&mut self, events: Vec<plugins::PluginActivityEvent>) -> bool {
        use plugins::PluginActivityEvent;
        let mut changed = false;
        for event in events {
            match event {
                PluginActivityEvent::Messages {
                    plugin_id,
                    plugin_name,
                    item_id,
                    page_id,
                    messages,
                } => {
                    let source = ActivitySource::plugin(&plugin_id, &plugin_name, false);
                    for message in messages {
                        let mut draft = NewMessage::new(
                            source.clone(),
                            match message.level {
                                appdock_core::plugins::PluginMessageLevel::Info => {
                                    ActivityLevel::Info
                                }
                                appdock_core::plugins::PluginMessageLevel::Success => {
                                    ActivityLevel::Success
                                }
                                appdock_core::plugins::PluginMessageLevel::Warning => {
                                    ActivityLevel::Warning
                                }
                                appdock_core::plugins::PluginMessageLevel::Error => {
                                    ActivityLevel::Error
                                }
                            },
                            message.title,
                            message.body,
                        );
                        if let Some(key) = message.key {
                            draft = draft.key(key);
                        }
                        for action in message.actions {
                            let kind = if let Some(item_id) = item_id {
                                ActivityActionKind::PluginWidgetAction {
                                    item_id,
                                    action: action.action,
                                    args: action.args,
                                }
                            } else if let Some(page_id) = &page_id {
                                ActivityActionKind::PluginPageAction {
                                    plugin_id: plugin_id.clone(),
                                    page_id: page_id.clone(),
                                    action: action.action,
                                    args: action.args,
                                }
                            } else {
                                continue;
                            };
                            draft = draft.action(ActivityAction::new(action.label, kind));
                        }
                        changed |= self.activity.post_message(draft);
                    }
                }
                PluginActivityEvent::TaskStarted {
                    task_id,
                    plugin_id,
                    plugin_name,
                    title,
                    subtitle,
                    cancelable,
                } => {
                    let draft = NewTask::new(
                        ActivitySource::plugin(&plugin_id, &plugin_name, false),
                        title,
                    )
                    .subtitle(subtitle)
                    .cancelable(cancelable);
                    self.activity.start_plugin_task(task_id, draft);
                    changed = true;
                }
                PluginActivityEvent::TaskProgress {
                    task_id,
                    progress,
                    message,
                } => {
                    let status = message.unwrap_or_else(|| "进行中…".into());
                    changed |= self.activity.update_task(&task_id, progress, status);
                }
                PluginActivityEvent::TaskLog { task_id, line } => {
                    changed |= self.activity.append_task_log(&task_id, line);
                }
                PluginActivityEvent::TaskFinished {
                    task_id,
                    result,
                    cancelled,
                } => {
                    let snapshot = self
                        .activity
                        .tasks
                        .iter()
                        .find(|task| task.id == task_id)
                        .map(|task| (task.source.clone(), task.title.clone()));
                    let (status, status_text, level, title, body) = if cancelled {
                        (
                            TaskStatus::Cancelled,
                            "已取消".to_string(),
                            ActivityLevel::Info,
                            snapshot
                                .as_ref()
                                .map(|(_, t)| format!("{t} 已取消"))
                                .unwrap_or_else(|| "任务已取消".into()),
                            "任务已取消".to_string(),
                        )
                    } else {
                        match result {
                            Ok(outcome) => {
                                let message = outcome
                                    .message
                                    .clone()
                                    .unwrap_or_else(|| "任务已完成".into());
                                (
                                    TaskStatus::Succeeded,
                                    message.clone(),
                                    ActivityLevel::Success,
                                    snapshot
                                        .as_ref()
                                        .map(|(_, t)| format!("{t} 已完成"))
                                        .unwrap_or_else(|| "任务已完成".into()),
                                    message,
                                )
                            }
                            Err(err) => (
                                TaskStatus::Failed(err.clone()),
                                format!("失败：{err}"),
                                ActivityLevel::Error,
                                snapshot
                                    .as_ref()
                                    .map(|(_, t)| format!("{t} 失败"))
                                    .unwrap_or_else(|| "任务失败".into()),
                                err,
                            ),
                        }
                    };
                    changed |= self.activity.finish_task(&task_id, status, status_text);
                    if let Some((source, _)) = snapshot {
                        let draft = NewMessage::new(source, level, title, body)
                            .key(format!("task-result-{task_id}"))
                            .action(ActivityAction::new(
                                "查看任务",
                                ActivityActionKind::OpenActivityTasks,
                            ));
                        changed |= self.activity.post_message(draft);
                    }
                }
            }
        }
        changed
    }

    pub fn poll_plugins(&mut self, now: f64) -> bool {
        let visible = self.plugins_visible();
        let (mut changed, toasts) = self.plugins.poll_messages();
        let events = self.plugins.drain_activity_events();
        changed |= self.apply_plugin_activity_events(events);
        for (kind, icon, text) in toasts {
            self.dock.push_toast(kind, icon, text);
        }
        let instances = self.plugin_instances();
        let ids: Vec<u64> = instances.iter().map(|(id, _, _)| *id).collect();
        self.plugins.retain_items(&ids);
        for (item_id, plugin_id, widget_id) in instances {
            if self
                .plugins
                .ensure_render(item_id, &plugin_id, &widget_id, now, visible)
            {
                changed = true;
            }
        }
        if self.plugin_page_visible()
            && let Some((plugin_id, page_id)) = self.active_plugin_page.clone()
        {
            if self
                .plugins
                .page_ensure_render(&plugin_id, &page_id, now, true)
            {
                changed = true;
            }
            if self.plugins.page_pending_visible(&plugin_id, &page_id, now) {
                changed = true;
            }
        }
        changed
    }

    pub fn plugins_next_wake(&self, now: f64) -> Option<f64> {
        let mut wait: Option<f64> = None;
        if self.plugins_visible() {
            let instances = self.plugin_instances();
            wait = self.plugins.next_wake(now, &instances, true);
        }
        if self.plugin_page_visible()
            && let Some((plugin_id, page_id)) = &self.active_plugin_page
            && let Some(delta) =
                self.plugins
                    .page_next_wake(plugin_id, page_id, now, true)
        {
            wait = Some(wait.map_or(delta, |cur: f64| cur.min(delta)));
        }
        wait
    }

    pub fn console_add_plugin_widget(&mut self, plugin_id: &str, widget_id: &str) {
        let Some(def) = self.plugins.enabled_widget_def(plugin_id, widget_id).cloned() else {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                "插件组件不可用或插件已禁用",
            );
            return;
        };
        let item_id = self
            .console
            .add_plugin_widget(plugin_id, widget_id, def.default_w, def.default_h, def.min_w, def.min_h);
        self.persist_console();
        let now = self.dock.clock;
        self.plugins
            .force_render(item_id, plugin_id, widget_id, now);
        self.dock.push_toast(
            ToastKind::Ok,
            ToastIcon::Check,
            format!("已添加「{}」插件小组件", def.title),
        );
    }

    pub fn plugin_widget_action(&mut self, item_id: u64, action: String, args: serde_json::Value) {
        let Some((plugin_id, widget_id)) = self.console.items.iter().find_map(|item| {
            if item.id == item_id
                && let DeskItemKind::Plugin {
                    plugin_id,
                    widget_id,
                } = &item.kind
            {
                Some((plugin_id.clone(), widget_id.clone()))
            } else {
                None
            }
        }) else {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                "插件操作失败：对应的小组件已不存在或已移除",
            );
            return;
        };
        if let Some(reason) = self.plugins.widget_blocked_reason(&plugin_id, &widget_id) {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("插件操作失败：{reason}"),
            );
            return;
        }
        let now = self.dock.clock;
        if !self
            .plugins
            .start_action(item_id, &plugin_id, &widget_id, action, args, now)
        {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("插件操作未执行：{plugin_id} 正在处理其他操作"),
            );
        }
    }

    pub fn plugin_retry_widget(&mut self, item_id: u64) {
        let Some((plugin_id, widget_id)) = self.console.items.iter().find_map(|item| {
            if item.id == item_id
                && let DeskItemKind::Plugin {
                    plugin_id,
                    widget_id,
                } = &item.kind
            {
                Some((plugin_id.clone(), widget_id.clone()))
            } else {
                None
            }
        }) else {
            return;
        };
        let now = self.dock.clock;
        self.plugins
            .force_render(item_id, &plugin_id, &widget_id, now);
    }

    pub fn plugin_set_enabled(&mut self, plugin_id: &str, on: bool) {
        match self.plugins.set_enabled(plugin_id, on) {
            Ok(()) => self.dock.push_toast(
                ToastKind::Info,
                ToastIcon::Check,
                if on {
                    format!("已启用插件 {plugin_id}")
                } else {
                    format!("已禁用插件 {plugin_id}")
                },
            ),
            Err(e) => self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("设置插件状态失败：{e}"),
            ),
        }
    }

    pub fn plugin_reload(&mut self) {
        self.plugins.reload();
        if self.clamp_console_plugin_sizes() {
            self.persist_console();
        }
        self.dock.push_toast(
            ToastKind::Info,
            ToastIcon::Refresh,
            "已重新扫描插件目录",
        );
    }

    pub fn plugin_open_dir(&mut self) {
        let dir = PluginState::plugins_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Folder,
                format!("无法创建插件目录 {}：{e}", dir.display()),
            );
            return;
        }
        if let Err(e) = appdock_core::actions::open_folder(&dir.display().to_string()) {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Folder,
                format!("无法打开插件目录：{e}"),
            );
        }
    }

    /// 无头场景 / 诊断用：同步渲染控制台里的插件组件与当前插件页面。
    pub fn prime_plugins_blocking(&mut self, now: f64) {
        for (item_id, plugin_id, widget_id) in self.plugin_instances() {
            self.plugins
                .prime_render_blocking(item_id, &plugin_id, &widget_id, now);
        }
        if self.page == Page::Plugin
            && let Some((plugin_id, page_id)) = self.active_plugin_page.clone()
        {
            self.plugins
                .prime_page_render_blocking(&plugin_id, &page_id, now);
        }
    }

    /* ---------------- 插件市场 / GitHub 安装 ---------------- */

    pub fn poll_market(&mut self) -> bool {
        let (mut changed, effects) = self.market.poll_messages();
        for effect in effects {
            match effect {
                MarketEffect::Toast(kind, icon, text) => {
                    self.dock.push_toast(kind, icon, text);
                }
                MarketEffect::Installed { source, manifest } => {
                    let id = manifest.id.clone();
                    self.plugins.reload();
                    if self.clamp_console_plugin_sizes() {
                        self.persist_console();
                    }
                    if let Err(e) = self.plugins.record_source(&id, &source, &manifest) {
                        self.dock.push_toast(
                            ToastKind::Warn,
                            ToastIcon::Info,
                            format!("插件已安装，但保存来源记录失败：{e}"),
                        );
                    }
                    self.dock.push_toast(
                        ToastKind::Ok,
                        ToastIcon::Check,
                        format!("已安装插件 {} v{}", manifest.name, manifest.version),
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("插件市场"),
                            ActivityLevel::Success,
                            format!("已安装插件 {}", manifest.name),
                            format!("版本 v{}", manifest.version),
                        )
                        .key(format!("plugin-installed-{id}")),
                    );
                }
                MarketEffect::InstallFailed { error } => {
                    self.dock.push_toast(
                        ToastKind::Warn,
                        ToastIcon::Info,
                        format!("插件安装失败：{error}"),
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("插件市场"),
                            ActivityLevel::Error,
                            "插件安装失败",
                            error,
                        )
                        .key("plugin-install-result"),
                    );
                }
                MarketEffect::UpdateCheckFailed { plugin_id, error } => {
                    self.dock.push_toast(
                        ToastKind::Warn,
                        ToastIcon::Info,
                        format!("检查更新失败：{error}"),
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("插件市场"),
                            ActivityLevel::Error,
                            format!("检查插件 {plugin_id} 更新失败"),
                            error,
                        )
                        .key(format!("plugin-update-check-{plugin_id}")),
                    );
                }
            }
        }
        changed
    }

    pub fn plugin_market_open(&mut self, tab: MarketTab) {
        self.console.picker_open = false;
        self.console.app_menu = None;
        self.market.open_dialog(tab);
    }

    pub fn close_plugin_market(&mut self, _tx: &mut Tx) {
        self.market.close();
    }

    pub fn plugin_market_fetch_repo(&mut self) {
        self.market.fetch_repo_input();
    }

    pub fn plugin_market_refresh_index(&mut self) {
        self.market.refresh_index();
    }

    pub fn plugin_market_install(&mut self) {
        self.market.install_preview();
    }

    pub fn plugin_check_update(&mut self, plugin_id: &str) {
        let Some(source) = self.plugins.source_as_github(plugin_id) else {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                "该插件没有记录 GitHub 来源，无法检查更新",
            );
            return;
        };
        let Some(info) = self
            .plugins
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id))
            .cloned()
        else {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("找不到插件 {plugin_id}"),
            );
            return;
        };
        let Some(manifest) = info.manifest else {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                "插件清单无效，无法检查更新",
            );
            return;
        };
        self.market.confirm_uninstall = None;
        self.market
            .check_update(plugin_id.to_string(), source, manifest.version);
    }

    pub fn plugin_uninstall(&mut self, plugin_id: &str) {
        match self.plugins.uninstall(plugin_id) {
            Ok(()) => {
                self.market.confirm_uninstall = None;
                self.market.preview = None;
                self.dock.push_toast(
                    ToastKind::Ok,
                    ToastIcon::Check,
                    format!("已卸载插件 {plugin_id}"),
                );
            }
            Err(e) => {
                self.market.confirm_uninstall = None;
                self.dock.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Info,
                    format!("卸载插件失败：{e}"),
                );
            }
        }
    }
}

#[cfg(test)]
mod preference_tests {
    use super::*;

    #[test]
    fn host_flows_sync_tasks_and_messages_into_activity_center() {
        let mut s = AppState::default();
        s.activity.disable_persist();
        s.activity.messages.clear();
        s.activity.tasks.clear();

        // 软件扫描：运行中任务 → 失败消息 → 重试成功并更新同 key 消息。
        s.dock.scanning = true;
        assert!(s.poll_host_activity());
        assert_eq!(s.activity.active_task_count(), 1);
        let scan_task = s
            .activity
            .tasks
            .iter()
            .find(|t| t.title == "扫描本机软件")
            .expect("scan task");
        assert!(scan_task.cancelable == false && scan_task.is_active());
        s.dock.scanning = false;
        s.dock.last_error = Some("winget 超时".into());
        assert!(s.poll_host_activity());
        assert_eq!(s.activity.active_task_count(), 0);
        assert!(
            s.activity
                .messages
                .iter()
                .any(|m| m.title == "软件扫描失败" && m.level == ActivityLevel::Error)
        );

        s.dock.scanning = true;
        assert!(s.poll_host_activity());
        s.dock.scanning = false;
        s.dock.last_error = None;
        assert!(s.poll_host_activity());
        let scan_msg = s
            .activity
            .messages
            .iter()
            .find(|m| m.key.as_deref() == Some("scan-result"))
            .expect("scan result message");
        assert_eq!(scan_msg.title, "软件扫描完成");
        assert_eq!(scan_msg.level, ActivityLevel::Success);
        assert_eq!(
            s.activity
                .messages
                .iter()
                .filter(|m| m.key.as_deref() == Some("scan-result"))
                .count(),
            1
        );

        // 检查软件更新。
        s.dock.updates_checking = true;
        assert!(s.poll_host_activity());
        assert!(s.activity.tasks.iter().any(|t| t.title == "检查软件更新" && t.is_active()));
        s.dock.updates_checking = false;
        s.dock.updates_error = Some("网络不可用".into());
        assert!(s.poll_host_activity());
        assert!(s
            .activity
            .messages
            .iter()
            .any(|m| m.key.as_deref() == Some("updates-check-result")
                && m.level == ActivityLevel::Error));
        s.dock.updates_checking = true;
        assert!(s.poll_host_activity());
        s.dock.updates_checking = false;
        s.dock.updates_error = None;
        s.dock.updates.clear();
        assert!(s.poll_host_activity());
        let msg = s
            .activity
            .messages
            .iter()
            .find(|m| m.key.as_deref() == Some("updates-check-result"))
            .unwrap();
        assert_eq!(msg.level, ActivityLevel::Success);
        assert_eq!(msg.body, "所有软件都是最新版本");

        // winget 更新队列：成功与未完成（无已更新记录）两条路径。
        s.dock.active_update = Some("Demo.Pkg".into());
        assert!(s.poll_host_activity());
        assert!(s.activity.tasks.iter().any(|t| t.title == "更新软件" && t.is_active()));
        s.dock.updated_log.push(appdock_core::dock::UpdatedEntry {
            name: "Demo".into(),
            latest: "2.0".into(),
        });
        s.dock.active_update = None;
        s.dock.update_queue.clear();
        assert!(s.poll_host_activity());
        let msg = s
            .activity
            .messages
            .iter()
            .find(|m| m.key.as_deref() == Some("winget-update-result"))
            .unwrap();
        assert_eq!(msg.title, "已更新 1 个软件");
        assert_eq!(msg.level, ActivityLevel::Success);

        s.dock.active_update = Some("Demo.Pkg".into());
        assert!(s.poll_host_activity());
        s.dock.active_update = None;
        s.dock.update_queue.clear();
        assert!(s.poll_host_activity());
        let msg = s
            .activity
            .messages
            .iter()
            .find(|m| m.key.as_deref() == Some("winget-update-result"))
            .unwrap();
        assert_eq!(msg.title, "软件更新未完成");
        assert_eq!(msg.level, ActivityLevel::Error);
        assert!(s.activity.tasks.iter().any(|t| matches!(t.status, TaskStatus::Failed(_))));

        // AppDock 自更新：检查 → 下载就绪 → 更新失败消息。
        s.update.status = update::AppUpdateStatus::Checking;
        assert!(s.poll_host_activity());
        assert!(s.activity.tasks.iter().any(|t| t.title == "AppDock 更新" && t.is_active()));
        s.update.status = update::AppUpdateStatus::Downloading {
            version: "1.2.3".into(),
            downloaded: 50,
            total: 100,
            step: "下载中",
        };
        assert!(s.poll_host_activity());
        let task = s
            .activity
            .tasks
            .iter()
            .find(|t| t.title == "AppDock 更新" && t.is_active())
            .unwrap();
        assert_eq!(task.progress, Some(0.5));
        s.update.status = update::AppUpdateStatus::Ready {
            version: "1.2.3".into(),
        };
        assert!(s.poll_host_activity());
        assert!(s
            .activity
            .messages
            .iter()
            .any(|m| m.key.as_deref() == Some("appdock-update-ready")
                && m.level == ActivityLevel::Success));
        s.update.status = update::AppUpdateStatus::Error("签名校验失败".into());
        assert!(s.poll_host_activity());
        assert!(s
            .activity
            .messages
            .iter()
            .any(|m| m.key.as_deref() == Some("appdock-update-error")
                && m.level == ActivityLevel::Error
                && m.body == "签名校验失败"));
    }

    #[test]
    fn plugin_activity_events_map_messages_progress_and_cancel() {
        use crate::plugins::PluginActivityEvent;
        use appdock_core::plugins::{PluginMessage, PluginMessageAction, PluginMessageLevel};

        let mut s = AppState::default();
        s.activity.disable_persist();
        s.activity.messages.clear();
        s.activity.tasks.clear();
        let task_id = "plugin-task-unit-1".to_string();
        let events = vec![
            PluginActivityEvent::TaskStarted {
                task_id: task_id.clone(),
                plugin_id: "demo.plugin".into(),
                plugin_name: "演示插件".into(),
                title: "导出计数报告".into(),
                subtitle: "流式任务".into(),
                cancelable: true,
            },
            PluginActivityEvent::Messages {
                plugin_id: "demo.plugin".into(),
                plugin_name: "演示插件".into(),
                item_id: Some(12),
                page_id: None,
                messages: vec![PluginMessage {
                    key: Some("demo-note".into()),
                    level: PluginMessageLevel::Warning,
                    title: "注意".into(),
                    body: "有未导出的数据".into(),
                    actions: vec![PluginMessageAction {
                        label: "立即导出".into(),
                        action: "export".into(),
                        args: serde_json::json!({"force": true}),
                    }],
                }],
            },
            PluginActivityEvent::TaskProgress {
                task_id: task_id.clone(),
                progress: Some(0.4),
                message: Some("正在导出 2/5".into()),
            },
            PluginActivityEvent::TaskLog {
                task_id: task_id.clone(),
                line: "已处理第 2 批".into(),
            },
            PluginActivityEvent::TaskFinished {
                task_id: task_id.clone(),
                result: Err("任务已取消".into()),
                cancelled: true,
            },
        ];
        assert!(s.apply_plugin_activity_events(events));
        let message = s
            .activity
            .messages
            .iter()
            .find(|m| m.key.as_deref() == Some("demo-note"))
            .expect("plugin message");
        assert_eq!(message.level, ActivityLevel::Warning);
        assert_eq!(message.source.label(), "演示插件 · 插件");
        assert!(matches!(
            message.actions.as_slice(),
            [ActivityAction {
                action: ActivityActionKind::PluginWidgetAction { item_id: 12, action, args },
                ..
            }] if action == "export" && args == &serde_json::json!({"force": true})
        ));

        let task = s
            .activity
            .tasks
            .iter()
            .find(|t| t.id == task_id)
            .expect("plugin task");
        assert_eq!(task.status, TaskStatus::Cancelled);
        assert_eq!(task.status_text, "已取消");
        assert_eq!(task.progress, None);
        assert!(task.logs.iter().any(|l| l == "已处理第 2 批"));
        assert!(s
            .activity
            .messages
            .iter()
            .any(|m| {
                m.key.as_deref() == Some("task-result-plugin-task-unit-1")
                    && m.title == "导出计数报告 已取消"
                    && m.level == ActivityLevel::Info
            }));
    }

    #[test]
    fn preferences_roundtrip_and_tolerate_noise() {
        let p = Preferences {
            theme: ThemeMode::Dark,
            color_theme: theme::ColorTheme::Forest,
            auto_check_updates: false,
            watch_running: true,
            show_store_apps: false,
        };
        let text = p.serialize();
        assert_eq!(Preferences::parse(&text), p);

        let messy = "# comment\nunknown=1\ntheme=light\ncolor_theme=rose\nwatch_running=no\nshow_store_apps=maybe\nauto_check_updates=1\n";
        let parsed = Preferences::parse(messy);
        assert_eq!(parsed.theme, ThemeMode::Light);
        assert_eq!(parsed.color_theme, theme::ColorTheme::Rose);
        assert!(!parsed.watch_running);
        assert!(parsed.auto_check_updates);
        // 非法值保持默认
        assert!(parsed.show_store_apps);
        assert_eq!(Preferences::parse("").theme, ThemeMode::System);
        assert_eq!(
            Preferences::parse("color_theme=unknown\n").color_theme,
            theme::ColorTheme::Github
        );
        for theme in theme::ColorTheme::ALL {
            assert_eq!(theme::ColorTheme::from_key(theme.key()), Some(theme));
            let _ = theme.preview(true);
            let _ = theme.preview(false);
        }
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
