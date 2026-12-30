//! AppDock 的组件层：主题 token、图标、封面生成与可组合的 Rune 组件。
//!
//! 组件都是普通的 Rust 函数：`fn(&AppState, ...) -> El`。它们不持有自己的状态，
//! 所有状态集中在 [`AppState`]（核心状态在 `appdock_core::Dock`），事件只做状态变更。

#![forbid(unsafe_code)]

pub mod activity;
pub mod ai;
pub mod art;
pub mod i18n;
pub mod assistant;
pub mod components;
pub mod desktop_host;
pub mod bottom_bar;
pub mod console;
pub mod devctl;
pub mod icons;
mod markdown_input;
pub mod media_session;
pub mod notifications;
pub mod pages;
pub mod plugin_market;
pub mod plugins;
pub mod theme;
pub mod update;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use activity::{
    ActivityAction, ActivityActionKind, ActivityLevel, ActivitySource, ActivityState, ActivityTab,
    NewMessage, NewTask, TaskStatus,
};
use appdock_core::plugins::{PluginManifest, PluginThemeDef, PluginThemeRef};
use appdock_core::{AppItem, Dock, ToastIcon, ToastKind, UninstallOutcome};
use console::{
    AiLayoutPreview, AiWidgetTarget, AppMenuState, ConsoleState, ConsoleUndo, DeskDrag, DeskItem, DeskItemKind,
    DeskLayout, DeskResize, GridSlot, PickerFilter, WallpaperBrightness, WallpaperSource, WidgetKind,
};
use devctl::{DevctlOp, DevctlState};
use media_session::MediaSessionState;
use notifications::Notice;
use components::onboarding::{OnboardingState, OnboardingStep};
use plugin_market::{MarketEffect, MarketTab, PendingInstallTarget, PluginMarketState};
use plugins::PluginState;
use rune::{Pixels, TextEdit, Tx, Waker};
use serde_json::{Value, json};

pub use components::view;

/// 录制用 `console-tidy` 场景的延迟初始化标记（仅开发构建使用）：
/// `--scene console-tidy` 的设置回调只负责置位，真正的桌面构建推迟到
/// `console` 的 `on_layout` 回调里（此时真实窗口尺寸已写入 `root_rect`）。
static CONSOLE_TIDY_SCENE_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 标记下一次 `console` 布局写入后初始化录制场景。
pub fn queue_console_tidy_scene() {
    CONSOLE_TIDY_SCENE_PENDING.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// 取走并清空录制场景标记（`on_layout` 每帧调用；未置位时只读一次原子量）。
#[cfg(debug_assertions)]
pub fn take_console_tidy_scene_pending() -> bool {
    CONSOLE_TIDY_SCENE_PENDING.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// 录制场景的确定性桌面是否已经初始化完成（`on_layout` 初始化后置位）。
static CONSOLE_TIDY_SCENE_READY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn mark_console_tidy_scene_ready() {
    CONSOLE_TIDY_SCENE_READY.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn console_tidy_scene_ready() -> bool {
    CONSOLE_TIDY_SCENE_READY.load(std::sync::atomic::Ordering::Relaxed)
}

thread_local! {
    static BRAND_PIXELS: RefCell<Option<Pixels>> = const { RefCell::new(None) };
    static XIAOWU_WAVE_PIXELS: RefCell<[Option<Pixels>; 4]> = const { RefCell::new([None, None, None, None]) };
    static XIAOWU_FACE_PIXELS: RefCell<Option<Pixels>> = const { RefCell::new(None) };
}

/// 贴边收起时的圆形头像图标（assets/xiaowu-face.png，透明背景）。
pub fn xiaowu_face_pixels() -> Pixels {
    XIAOWU_FACE_PIXELS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let bytes = include_bytes!("../../../assets/xiaowu-face.png");
            let (w, h, rgba) = rune::raster_rgba_contain(bytes, 144, 144, rune::ImageLimits::new())
                .expect("内嵌小坞头像 assets/xiaowu-face.png 解码失败");
            *slot = Some(Pixels::from_rgba(w, h, rgba));
        }
        slot.as_ref().expect("内嵌小坞头像纹理缺失").clone()
    })
}

/// 小坞 4 帧挥手序列帧（assets/xiaowu-wave-0..3.png，Gemini 生成并抠图对齐，透明背景）。
const XIAOWU_WAVE_FRAME_BYTES: [&[u8]; 4] = [
    include_bytes!("../../../assets/xiaowu-wave-0.png"),
    include_bytes!("../../../assets/xiaowu-wave-1.png"),
    include_bytes!("../../../assets/xiaowu-wave-2.png"),
    include_bytes!("../../../assets/xiaowu-wave-3.png"),
];

/// 右下角小坞全身像第 `index` 帧（0 为待机，1..=3 为挥手帧），缓存为 Rune GPU 纹理。
pub fn xiaowu_wave_pixels(index: usize) -> Pixels {
    let index = index.min(3);
    XIAOWU_WAVE_PIXELS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot[index].is_none() {
            let bytes = XIAOWU_WAVE_FRAME_BYTES[index];
            let (w, h, rgba) = rune::raster_rgba_contain(bytes, 360, 720, rune::ImageLimits::new())
                .expect("内嵌小坞挥手帧 assets/xiaowu-wave-*.png 解码失败");
            slot[index] = Some(Pixels::from_rgba(w, h, rgba));
        }
        slot[index].as_ref().expect("内嵌小坞挥手帧纹理缺失").clone()
    })
}

/// 小坞整理桌面动画的动作帧集合（每个动作 4 帧透明 PNG，按顺序对应 assets/xiaowu-tidy-avatar-<action>-0..3.png）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TidyFrameAction {
    Appear,
    Run,
    Grab,
    Carry,
    Place,
    Cheer,
    Leave,
}

impl TidyFrameAction {
    pub const COUNT: usize = 7;
    pub const MAX_FRAMES: usize = 6;

    const ALL: [TidyFrameAction; Self::COUNT] = [
        TidyFrameAction::Appear,
        TidyFrameAction::Run,
        TidyFrameAction::Grab,
        TidyFrameAction::Carry,
        TidyFrameAction::Place,
        TidyFrameAction::Cheer,
        TidyFrameAction::Leave,
    ];

    pub const fn frame_count(self) -> usize {
        match self {
            TidyFrameAction::Run | TidyFrameAction::Carry => 6,
            _ => 4,
        }
    }

    pub fn frame_bytes(self, frame: usize) -> &'static [u8] {
        let frames: &[&'static [u8]] = match self {
            TidyFrameAction::Appear => &[
                include_bytes!("../../../assets/xiaowu-tidy-avatar-appear-0.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-appear-1.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-appear-2.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-appear-3.png"),
            ],
            TidyFrameAction::Run => &[
                include_bytes!("../../../assets/xiaowu-tidy-avatar-run-0.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-run-1.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-run-2.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-run-3.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-run-4.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-run-5.png"),
            ],
            TidyFrameAction::Grab => &[
                include_bytes!("../../../assets/xiaowu-tidy-avatar-grab-0.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-grab-1.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-grab-2.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-grab-3.png"),
            ],
            TidyFrameAction::Carry => &[
                include_bytes!("../../../assets/xiaowu-tidy-avatar-carry-0.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-carry-1.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-carry-2.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-carry-3.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-carry-4.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-carry-5.png"),
            ],
            TidyFrameAction::Place => &[
                include_bytes!("../../../assets/xiaowu-tidy-avatar-place-0.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-place-1.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-place-2.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-place-3.png"),
            ],
            TidyFrameAction::Cheer => &[
                include_bytes!("../../../assets/xiaowu-tidy-avatar-cheer-0.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-cheer-1.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-cheer-2.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-cheer-3.png"),
            ],
            TidyFrameAction::Leave => &[
                include_bytes!("../../../assets/xiaowu-tidy-avatar-leave-0.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-leave-1.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-leave-2.png"),
                include_bytes!("../../../assets/xiaowu-tidy-avatar-leave-3.png"),
            ],
        };
        frames[frame.min(frames.len().saturating_sub(1))]
    }
}

thread_local! {
    static XIAOWU_TIDY_PIXELS: RefCell<[[Option<Pixels>; TidyFrameAction::MAX_FRAMES]; TidyFrameAction::COUNT]> = const {
        RefCell::new([
            [None, None, None, None, None, None],
            [None, None, None, None, None, None],
            [None, None, None, None, None, None],
            [None, None, None, None, None, None],
            [None, None, None, None, None, None],
            [None, None, None, None, None, None],
            [None, None, None, None, None, None],
        ])
    };
}

/// 小坞整理桌面头像帧动画的某一帧纹理（按动作与帧号懒加载缓存，128×128 圆形透明头像）。
pub fn xiaowu_tidy_pixels(action: TidyFrameAction, frame: usize) -> Pixels {
    let frame = frame.min(action.frame_count().saturating_sub(1));
    let action_idx = TidyFrameAction::ALL
        .iter()
        .position(|a| *a == action)
        .expect("未知的小坞整理动作");
    XIAOWU_TIDY_PIXELS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot[action_idx][frame].is_none() {
            let bytes = action.frame_bytes(frame);
            let (w, h, rgba) = rune::raster_rgba_contain(bytes, 128, 128, rune::ImageLimits::new())
                .expect("内嵌小坞整理头像帧 assets/xiaowu-tidy-avatar-*.png 解码失败");
            slot[action_idx][frame] = Some(Pixels::from_rgba(w, h, rgba));
        }
        slot[action_idx][frame]
            .as_ref()
            .expect("内嵌小坞整理帧纹理缺失")
            .clone()
    })
}

/// 内嵌品牌头像（`assets/brand-avatar.png`：从 `icon.png` 裁剪面部并针对 28px 顶栏显示锐化的 56px 小图）
/// 解码后的像素纹理，供顶栏 / 设置「关于」品牌区显示。
pub fn brand_pixels() -> Pixels {
    BRAND_PIXELS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let bytes = include_bytes!("../../../assets/brand-avatar.png");
            let (w, h, rgba) = rune::raster_rgba_contain(bytes, 56, 56, rune::ImageLimits::new())
                .expect("内嵌品牌头像 assets/brand-avatar.png 解码失败");
            *slot = Some(Pixels::from_rgba(w, h, rgba));
        }
        slot.as_ref()
            .expect("内嵌品牌头像纹理缺失")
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

/// 主内容页：原生控制台或插件页面（软件库是内置插件页面之一）。详情页独立覆盖在它们之上。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Console,
    /// 插件页面（具体页面由 `active_plugin_page` 指定；含内置插件页面）。
    Plugin,
}

/// 减少动效偏好：默认跟随系统「减少动画」。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionPref {
    System,
    Reduce,
    Full,
}

impl MotionPref {
    pub fn label(self) -> &'static str {
        match self {
            MotionPref::System => "跟随系统",
            MotionPref::Reduce => "减少动效",
            MotionPref::Full => "完整动效",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            MotionPref::System => "system",
            MotionPref::Reduce => "reduce",
            MotionPref::Full => "full",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "system" => Some(MotionPref::System),
            "reduce" | "on" => Some(MotionPref::Reduce),
            "full" | "off" => Some(MotionPref::Full),
            _ => None,
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            MotionPref::System => MotionPref::Reduce,
            MotionPref::Reduce => MotionPref::Full,
            MotionPref::Full => MotionPref::System,
        }
    }
}

/// 窗口展示模式（Windows 任务栏 / Alt+Tab / 桌面层级）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WindowMode {
    /// 普通窗口：在任务栏与 Alt+Tab 中正常显示。
    #[default]
    Normal,
    /// 工具窗口：隐藏任务栏与 Alt+Tab，仅通过托盘菜单退出（方案 A）。
    ToolWindow,
    /// 桌面底置：隐藏任务栏与 Alt+Tab，且失焦时自动置底（方案 B）。
    DesktopBottom,
}

impl WindowMode {
    pub const ALL: [WindowMode; 3] = [
        WindowMode::Normal,
        WindowMode::ToolWindow,
        WindowMode::DesktopBottom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WindowMode::Normal => "普通窗口",
            WindowMode::ToolWindow => "仅托盘",
            WindowMode::DesktopBottom => "桌面底置",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            WindowMode::Normal => "在任务栏与 Alt+Tab 中正常显示。",
            WindowMode::ToolWindow => "不在任务栏和 Alt+Tab 中显示，仅从右下角托盘菜单退出。",
            WindowMode::DesktopBottom => {
                "AppDock 不出现在任务栏和 Alt+Tab 中，失焦时自动置底。可从托盘菜单退出。"
            }
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            WindowMode::Normal => "normal",
            WindowMode::ToolWindow => "tool",
            WindowMode::DesktopBottom => "desktop",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "normal" | "default" => Some(WindowMode::Normal),
            "tool" | "toolwindow" | "hide_taskbar" => Some(WindowMode::ToolWindow),
            "desktop" | "bottom" | "desktop_bottom" => Some(WindowMode::DesktopBottom),
            _ => None,
        }
    }

    pub fn code(self) -> u8 {
        match self {
            WindowMode::Normal => 0,
            WindowMode::ToolWindow => 1,
            WindowMode::DesktopBottom => 2,
        }
    }

    pub fn hide_from_taskbar(self) -> bool {
        matches!(self, WindowMode::ToolWindow | WindowMode::DesktopBottom)
    }

    pub fn bottom_most(self) -> bool {
        matches!(self, WindowMode::DesktopBottom)
    }
}

/// 设置面板左侧分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Desktop,
    BottomBar,
    Behavior,
    Ai,
    Plugins,
    Guide,
    About,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 8] = [
        SettingsSection::Appearance,
        SettingsSection::Desktop,
        SettingsSection::BottomBar,
        SettingsSection::Behavior,
        SettingsSection::Ai,
        SettingsSection::Plugins,
        SettingsSection::Guide,
        SettingsSection::About,
    ];

    pub fn key(self) -> &'static str {
        match self {
            SettingsSection::Appearance => "appearance",
            SettingsSection::Desktop => "desktop",
            SettingsSection::BottomBar => "bottom_bar",
            SettingsSection::Behavior => "behavior",
            SettingsSection::Ai => "ai",
            SettingsSection::Plugins => "plugins",
            SettingsSection::Guide => "guide",
            SettingsSection::About => "about",
        }
    }
 }

/// 可持久化的应用设置（保存在 `%APPDATA%\AppDock\settings.ini`）。
#[derive(Clone, Debug, PartialEq)]
pub struct Preferences {
    pub theme: ThemeMode,
    pub color_theme: theme::ColorTheme,
    /// 选中的插件自定义主题；`None` 表示使用内置 `color_theme`。
    pub plugin_theme: Option<PluginThemeRef>,
    pub auto_check_updates: bool,
    pub watch_running: bool,
    pub show_store_apps: bool,
    pub motion: MotionPref,
    /// 顶栏 / 侧边栏 / 面板 / 小组件等界面表面的不透明度（0.35~1.0）。
    pub ui_opacity: f32,
    /// 界面语言：`system` 跟随系统，或 locale 标签（如 `zh-CN`、`en-US`）。
    pub language: String,
    /// 允许本地 MCP 服务执行 AppDock 工具（只读与可撤销动作）。
    pub ai_enabled: bool,
    /// 内置助手使用的模型（provider/model#variant）；空字符串表示跟随 OpenCode 默认。
    pub assistant_model: String,
    /// 整理桌面排序时逐个缩放并拖拽到目标落位的演示动画。
    pub layout_tidy_animation: bool,
    /// 整理桌面动画的速度倍率（越小越慢，默认 0.85×）。
    pub layout_tidy_speed: f32,
    /// MCP 全局权限策略：询问（默认）/ 谨慎 / 全权负责。
    pub mcp_permission_mode: ai::McpPermissionMode,
    /// 按工具覆盖：工具名 -> "direct" | "confirm"；为空表示跟随全局策略。
    pub mcp_tool_overrides: std::collections::HashMap<String, String>,
    /// 是否允许发送匿名产品统计；默认开启，可随时关闭。
    pub telemetry_enabled: bool,
    /// 桌面预览 / 铺满工作区选中的宿主模式；启动时恢复。
    pub desktop_host: desktop_host::Host,
    /// 桌面预览 / 铺满工作区选中的显示器，按物理桌面坐标 `(x, y)` 匹配；`None` 表示主屏。
    pub desktop_display: Option<(i32, i32)>,
    /// 预览与独立桌面是否显示固定应用栏。
    pub preview_show_dock: bool,
    /// 预览时是否显示小坞。
    pub preview_show_assistant: bool,
    pub dock_reorder: bool,
    pub dock_running: bool,
    /// 是否已经完成或跳过首次启动引导向导；缺失该键的旧配置视为已完成。
    pub onboarding_done: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            color_theme: theme::ColorTheme::Github,
            plugin_theme: None,
            auto_check_updates: true,
            watch_running: true,
            show_store_apps: true,
            motion: MotionPref::System,
            ui_opacity: theme::DEFAULT_UI_OPACITY,
            language: "system".to_string(),
            ai_enabled: true,
            assistant_model: String::new(),
            layout_tidy_animation: true,
            layout_tidy_speed: 0.85,
            mcp_permission_mode: ai::McpPermissionMode::Ask,
            mcp_tool_overrides: std::collections::HashMap::new(),
            telemetry_enabled: true,
            desktop_host: desktop_host::Host::Application,
            desktop_display: None,
            preview_show_dock: true,
            preview_show_assistant: true,
            dock_reorder: true,
            dock_running: false,
            onboarding_done: true,
        }
    }
}

fn prefs_path() -> PathBuf {
    appdock_core::profile::roaming_data_dir().join("settings.ini")
}

/// 设置文件所在目录（`%APPDATA%\AppDock`）；设置面板里「打开配置目录」使用。
pub fn config_dir() -> PathBuf {
    prefs_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 初始化界面语言：加载内置/外部语言包并按 `settings.ini` 的 `language` 应用。
/// 需要在窗口/托盘创建前调用；`AppState::default` 也会再次调用以支持测试。
pub fn init_i18n() {
    let config = config_dir();
    crate::i18n::init_i18n(&config.join("locales"));
    crate::i18n::load_plugin_locale_packs(&config.join("plugins"));
    let prefs = Preferences::load();
    if let Err(e) = crate::i18n::apply_language_pref(&prefs.language) {
        eprintln!("AppDock: 应用界面语言失败：{e}");
    }
}

impl Preferences {
    pub fn load() -> Self {
        Self::load_from(std::fs::read_to_string(prefs_path()))
    }

    fn load_from(result: std::io::Result<String>) -> Self {
        match result {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // 首次启动（尚无 settings.ini）才需要展示引导向导。
                let mut prefs = Self::default();
                prefs.onboarding_done = false;
                prefs
            }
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
        let mut out = format!(
            "theme={}\ncolor_theme={}\nplugin_theme={}\nauto_check_updates={}\nwatch_running={}\nshow_store_apps={}\nmotion={}\nui_opacity={:.3}\nlanguage={}\nai_enabled={}\nassistant_model={}\nlayout_tidy_animation={}\nlayout_tidy_speed={:.2}\nmcp_permission_mode={}\ntelemetry_enabled={}\n",
            self.theme.key(),
            self.color_theme.key(),
            self.plugin_theme
                .as_ref()
                .map(|t| t.storage_key())
                .unwrap_or_default(),
            u8::from(self.auto_check_updates),
            u8::from(self.watch_running),
            u8::from(self.show_store_apps),
            self.motion.key(),
            self.ui_opacity,
            self.language,
            u8::from(self.ai_enabled),
            self.assistant_model,
            u8::from(self.layout_tidy_animation),
            self.layout_tidy_speed,
            self.mcp_permission_mode.key(),
            u8::from(self.telemetry_enabled),
        );
        let display = self
            .desktop_display
            .map(|(x, y)| format!("{x},{y}"))
            .unwrap_or_default();
        out.push_str(&format!(
            "desktop_host={}\ndesktop_display={}\npreview_show_dock={}\npreview_show_assistant={}\n",
            self.desktop_host.key(),
            display,
            u8::from(self.preview_show_dock),
            u8::from(self.preview_show_assistant),
        ));
        out.push_str(&format!(
            "dock_reorder={}\ndock_running={}\nonboarding_done={}\n",
            u8::from(self.dock_reorder),
            u8::from(self.dock_running),
            u8::from(self.onboarding_done)
        ));
        let mut names: Vec<&String> = self.mcp_tool_overrides.keys().collect();
        names.sort();
        for name in names {
            let value = &self.mcp_tool_overrides[name];
            if value == "direct" || value == "confirm" {
                out.push_str(&format!("mcp_tool_override_{name}={value}\n"));
            }
        }
        out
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
                "plugin_theme" => {
                    if value.is_empty() {
                        prefs.plugin_theme = None;
                    } else if let Some(selected) = PluginThemeRef::parse(value) {
                        prefs.plugin_theme = Some(selected);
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
                "desktop_host" => {
                    if let Some(host) = desktop_host::Host::from_key(value) {
                        prefs.desktop_host = host;
                    }
                }
                "desktop_display" => {
                    let parsed = value.split_once(',').and_then(|(x, y)| {
                        Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?))
                    });
                    prefs.desktop_display = parsed;
                }
                "preview_show_dock" => prefs.preview_show_dock = flag.unwrap_or(true),
                "preview_show_assistant" => prefs.preview_show_assistant = flag.unwrap_or(true),
                // Legacy key from the retired compact secondary bar; ignored on load.
                "secondary_fill" => {}
                "dock_reorder" => prefs.dock_reorder = flag.unwrap_or(true),
                "dock_running" => prefs.dock_running = flag.unwrap_or(false),
                "onboarding_done" => {
                    if let Some(v) = flag {
                        prefs.onboarding_done = v;
                    }
                }
                "telemetry_enabled" => {
                    if let Some(v) = flag {
                        prefs.telemetry_enabled = v;
                    }
                }
                "motion" => {
                    if let Some(pref) = MotionPref::from_key(value) {
                        prefs.motion = pref;
                    }
                }
                "ui_opacity" => {
                    if let Ok(v) = value.parse::<f32>()
                        && v.is_finite()
                    {
                        prefs.ui_opacity = v.clamp(theme::MIN_UI_OPACITY, 1.0);
                    }
                }
                "language" => {
                    let value = value.trim();
                    if !value.is_empty() {
                        prefs.language = value.to_string();
                    }
                }
                "ai_enabled" => {
                    if let Some(v) = flag {
                        prefs.ai_enabled = v;
                    }
                }
                "assistant_model" => {
                    prefs.assistant_model = value.to_string();
                }
                "layout_tidy_animation" => {
                    if let Some(v) = flag {
                        prefs.layout_tidy_animation = v;
                    }
                }
                "layout_tidy_speed" => {
                    if let Ok(v) = value.parse::<f32>()
                        && v.is_finite()
                    {
                        prefs.layout_tidy_speed = v.clamp(0.3, 2.5);
                    }
                }
                // Presentation is unified under `desktop_host`; legacy window mode is ignored.
                "window_mode" => {}
                "mcp_permission_mode" => {
                    prefs.mcp_permission_mode = ai::McpPermissionMode::parse(Some(value));
                }
                other => {
                    if let Some(name) = other.strip_prefix("mcp_tool_override_")
                        && !name.is_empty()
                        && (value == "direct" || value == "confirm")
                    {
                        prefs.mcp_tool_overrides.insert(name.to_string(), value.to_string());
                    }
                }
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
    uninstall_tasks: HashMap<String, String>,
    uninstall_log_len: usize,
    app_update: Option<update::AppUpdateStatus>,
    app_update_task: Option<String>,
}

/// 判断当前可执行文件是否位于 Cargo 工作区的 `target/` 目录内；是则返回工作区根目录，
/// 供 Debug 面板重启时先重新编译最新代码。
fn restart_workspace_root(exe: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = exe
        .ancestors()
        .skip(1)
        .take(8)
        .map(Path::to_path_buf)
        .collect();
    if let Ok(cwd) = std::env::current_dir() {
        dirs.extend(cwd.ancestors().take(5).map(Path::to_path_buf));
    }
    dirs.into_iter().find(|dir| {
        exe.starts_with(dir.join("target"))
            && dir.join("Cargo.toml").is_file()
            && dir.join("apps").join("desktop").join("Cargo.toml").is_file()
    })
}

#[cfg(windows)]
fn spawn_restart_helper(exe: &Path, workspace: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    let config = config_dir();
    std::fs::create_dir_all(&config)
        .map_err(|e| format!("无法创建配置目录 {}：{e}", config.display()))?;
    let script_path = config.join("restart-helper.ps1");
    let log_path = config.join("restart.log");
    let quote = |p: &Path| p.to_string_lossy().replace('\'', "''");
    let script = r#"$ErrorActionPreference = 'Stop'
$pidToWait = __PID__
$exe = '__EXE__'
$root = '__ROOT__'
$log = '__LOG__'
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $log) | Out-Null
try {
    while (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue) { Start-Sleep -Milliseconds 120 }
    Start-Sleep -Milliseconds 260
    Set-Location -LiteralPath $root
    "== rebuild $(Get-Date -Format o) ==" | Out-File -LiteralPath $log -Encoding utf8
    $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (-not (Test-Path -LiteralPath $cargo)) {
        $cargo = (Get-Command cargo -ErrorAction Stop).Source
    }
    $outFile = Join-Path $env:TEMP ("appdock-build-" + $PID + ".out")
    $errFile = Join-Path $env:TEMP ("appdock-build-" + $PID + ".err")
    $proc = Start-Process -FilePath $cargo -ArgumentList @('build', '-p', 'appdock-desktop') -WorkingDirectory $root -NoNewWindow -Wait -PassThru -RedirectStandardOutput $outFile -RedirectStandardError $errFile
    if ((Test-Path -LiteralPath $outFile) -and ((Get-Item -LiteralPath $outFile).Length -gt 0)) {
        Get-Content -LiteralPath $outFile -Raw | Out-File -LiteralPath $log -Encoding utf8 -Append
    }
    if ((Test-Path -LiteralPath $errFile) -and ((Get-Item -LiteralPath $errFile).Length -gt 0)) {
        Get-Content -LiteralPath $errFile -Raw | Out-File -LiteralPath $log -Encoding utf8 -Append
    }
    Remove-Item -LiteralPath $outFile -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $errFile -ErrorAction SilentlyContinue
    if ($proc.ExitCode -ne 0) { throw "cargo build failed with exit code $($proc.ExitCode)" }
    if (-not (Test-Path -LiteralPath $exe)) { throw "missing executable: $exe" }
    Start-Process -FilePath $exe -WorkingDirectory $root
} catch {
    $_ | Out-String | Out-File -LiteralPath $log -Encoding utf8 -Append
    if (Test-Path -LiteralPath $exe) {
        Start-Process -FilePath $exe -WorkingDirectory $root
    }
}
"#
    .replace("__PID__", &std::process::id().to_string())
    .replace("__EXE__", &quote(exe))
    .replace("__ROOT__", &quote(workspace))
    .replace("__LOG__", &quote(&log_path));
    std::fs::write(&script_path, script)
        .map_err(|e| format!("无法写入重启助手 {}：{e}", script_path.display()))?;
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&script_path);
    cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("启动 PowerShell 失败：{e}"))
}

/// 软件扫描缓存路径：启动首帧先恢复上次桌面 / 软件库，后台扫描完成后再覆盖校正。
pub fn scan_cache_path() -> PathBuf {
    config_dir().join("apps-cache.bin")
}

fn hydrate_scan_cache(dock: &mut Dock) {
    #[cfg(not(test))]
    {
        // 无头场景 / 快照工具保持确定性，不读取用户缓存。
        if rune::is_headless() {
            return;
        }
        match appdock_core::scan_cache::load(&scan_cache_path()) {
            Ok(Some(items)) => dock.hydrate_cached_items(items),
            Ok(None) => {}
            Err(e) => eprintln!("AppDock: 忽略不可用的软件扫描缓存：{e}"),
        }
    }
    #[cfg(test)]
    {
        let _ = dock;
    }
}

#[cfg(test)]
fn scan_local_plugin_dir(
    path: &Path,
) -> Result<(PathBuf, Vec<appdock_core::plugins::PluginCatalogEntry>), String> {
    appdock_core::plugins::scan_local_plugin_dir(path)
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
    /// 当前被按住的小组件卡片内控件所属的桌面项；整卡据此同步按下缩放与压暗。
    pub(crate) console_widget_press: Option<u64>,
    /// 刚拖拽落位的桌面项 `(item_id, 截止时间)`：该帧瞬时落位，避免从旧槽位滑行，过期恢复布局动画。
    pub(crate) console_drop_snap: Option<(u64, f64)>,
    /// 刚拖拽落位项的收尾动效：起始帧略缩小 / 半透明，下一帧用 0.12s 回弹到正常大小。
    pub(crate) console_drop_landing: Option<ConsoleDropLanding>,
    /// 控制台小组件二级弹窗当前展开的桌面项 id。
    pub(crate) console_widget_modal: Option<u64>,
    /// 分页精确触控板 / 触摸手势累计状态（避免与鼠标滚轮 notch 逻辑互相干扰）。
    pub(crate) console_page_wheel: ConsolePageWheelState,
    /// 系统媒体控制（SMTC）桥接状态：最新快照、封面纹理与后台轮询句柄（懒启动）。
    pub media_session: MediaSessionState,
    /// 是否已用 Dock 的扫描结果初始化过控制台 AppIcon（避免扫描前误删配置里的软件）。
    pub console_apps_seeded: bool,
    pub devctl: DevctlState,
    pub plugins: PluginState,
    /// 当前显示的顶级插件页面 `(plugin_id, page_id)`。
    pub active_plugin_page: Option<(String, String)>,
    /// 当前展开的插件下拉选择器标识（宿主临时状态，不写入插件配置）。
    pub plugin_select_open: Option<String>,
    /// 当前展开的插件页顶栏菜单标识（`plugin_id:page_id:menu_id`，仅当前页面激活时有效）。
    pub plugin_menu_open: Option<String>,
    /// 插件 `split` 节点拖拽中的临时尺寸覆盖（`plugin_id:page_id:split_key` -> 像素值）。
    pub plugin_splits: std::collections::HashMap<String, f32>,
    /// 当前正在拖拽的插件分隔条标识。
    pub(crate) plugin_split_dragging: Option<String>,
    pub market: PluginMarketState,
    pub settings_open: bool,
    /// 设置面板当前选中的左侧分类。
    pub settings_section: SettingsSection,
    /// 设置面板的语言下拉框是否展开。
    pub settings_language_open: bool,
    /// 首次启动引导向导的打开状态与当前步骤。
    pub onboarding: OnboardingState,
    /// Debug 调试面板是否打开。
    pub debug_open: bool,
    /// Debug 面板内最近一次操作（如重启）的错误信息。
    pub debug_error: Option<String>,
    /// 顶栏左上角「切换页面」下拉菜单是否展开。
    pub nav_menu_open: bool,
    pub update: update::AppUpdateUi,
    updater: Option<update::AppUpdater>,
    pub activity: ActivityState,
    pub activity_open: bool,
    pub activity_tab: ActivityTab,
    /// 是否处于无边框全屏模式；界面仍是完整的现有 AppDock 页面，只按窗口尺寸整页缩放。
    pub big_picture: bool,
    pub embedded_desktop: bool,
    /// 上一次交给 Rune `Cx::zoom` 的整页缩放，用于从缩放后的窗口点还原真实窗口尺寸。
    pub(crate) applied_ui_zoom: Cell<f32>,
    /// AI 接入（本地 MCP Server + OpenCode 配置）状态。
    pub ai: ai::AiState,
    /// 待确认 / 已生成的 AI 高影响动作计划（仅内存保存，不落盘）。
    pub ai_plans: Vec<ai::AiPlan>,
    /// 当前在 AppDock 原生确认弹窗中等待用户确认的 plan_id。
    pub ai_confirm: Option<String>,
    ai_plan_seq: u64,
    /// AI 排序的落位预览（显示在主界面，可由用户应用或取消）。
    pub ai_layout_preview: Option<AiLayoutPreview>,
    /// 本轮助手提问开始时的桌面快照，用于把一轮内的多次 AI 修改合并为一条撤销记录。
    pub(crate) ai_turn_snapshot: Option<(Vec<DeskItem>, HashMap<u64, GridSlot>)>,
    pub(crate) ai_turn_undo_registered: bool,
    /// 整理桌面排序时的逐个缩放拖拽动画（仅短时存在，不阻塞状态落盘）。
    pub layout_tidy: Option<LayoutTidyAnim>,
    /// 每次整理动画的递增编号，用于让帧动画元素 key 重新挂载以从头播放。
    pub(crate) layout_tidy_seq: u64,
    /// 录制场景：整理动画结束时要恢复的「应用后」槽位（动画期间保持旧布局）。
    deferred_tidy_applied_slots: Option<HashMap<u64, GridSlot>>,
    /// 每个桌面项的动画版本号：仅移动过的项递增，用于触发该项重新入场播放动画。
    pub(crate) layout_tidy_versions: HashMap<u64, u32>,
    /// 内置 AI 助手（OpenCode ACP）。
    pub assistant: assistant::AssistantState,
    /// 已经落盘的软件扫描时间戳，避免每帧重复写扫描缓存。
    scan_cache_saved_at: Option<f64>,
    /// 上一次已提示的插件主题不可用错误（用于状态变化时只提示一次）。
    theme_error: Option<String>,
    /// 上一次已提示的活动记录读写错误（由统一通知分发）。
    activity_storage_error: Option<String>,
    host_activity: HostActivitySync,
    icons: RefCell<IconCache>,
    /// 壁纸纹理缓存：`None` 尚未加载；`Some((来源 key, 像素))` 缓存当前来源的加载结果（失败为 `None`）。
    wallpaper: RefCell<Option<(String, Option<Pixels>)>>,
}

/// 整理桌面动画的统一自然节奏（秒，未按用户速度/整体上限缩放）。
pub(crate) const TIDY_APPEAR_DUR: f32 = 0.24;
pub(crate) const TIDY_RUN_DUR: f32 = 0.30;
pub(crate) const TIDY_GRAB_DUR: f32 = 0.24;
pub(crate) const TIDY_CARRY_DUR: f32 = 0.30;
pub(crate) const TIDY_PLACE_DUR: f32 = 0.24;
pub(crate) const TIDY_CHEER_DUR: f32 = 0.28;
pub(crate) const TIDY_LEAVE_DUR: f32 = 0.24;
/// 小坞整理头像的显示尺寸（正方形头像，透明抠图）。
pub(crate) const TIDY_PET_W: f32 = 64.0;
pub(crate) const TIDY_PET_H: f32 = 64.0;

/// 整理桌面时单个桌面项的入场动画参数（从旧位置偏移 + 缩小进入目标位置）与小坞搬运调度。
#[derive(Clone, Debug)]
pub struct LayoutTidyMove {
    pub item_id: u64,
    pub dx: f32,
    pub dy: f32,
    /// 组件开始搬运滑动的实际时间（秒，已按 speed 换算）。
    pub delay: f32,
    /// 组件搬运滑动的实际时长（秒，已按 speed 换算）。
    pub duration: f32,
    pub old_page: usize,
    pub new_page: usize,
    /// 桌面项旧/新落位的小坞锚点（所在页的网格局部坐标；跨页时 old_anchor 为目标页边缘接应点）。
    pub old_anchor: [f32; 2],
    pub new_anchor: [f32; 2],
    /// 桌面项在旧页上的真实锚点（跨页且当前停留在旧页时用于显示离场动画）。
    pub actual_old_anchor: [f32; 2],
    /// 小坞本次跑腿的起点锚点与页码（上一件目标位置；首件为出场位置）。
    pub run_from_anchor: [f32; 2],
    pub run_from_page: usize,
    /// 是否由小坞头像亲自搬运（循环互换批次里只让领头的组件带头像，其余组件同步滑走）。
    pub show_pet: bool,
    /// 自然节奏下的各阶段起始时间（秒，未按 speed 缩放）。帧动画/过渡统一通过 time_scale(speed) 播放。
    pub run_start: f32,
    pub grab_start: f32,
    pub carry_start: f32,
    pub place_start: f32,
    pub place_end: f32,
}

/// 整理桌面排序时的短时演示动画：小坞按目标顺序逐件跑腿搬运。
#[derive(Clone, Debug)]
pub struct LayoutTidyAnim {
    pub id: u64,
    pub started_at: f64,
    pub until: f64,
    /// 整体播放速度倍率（统一缩放帧动画、过渡与延迟）。
    pub speed: f32,
    pub moves: HashMap<u64, LayoutTidyMove>,
    /// 目标顺序下的移动项 item_id 列表。
    pub order: Vec<u64>,
    pub appear_anchor: [f32; 2],
    pub appear_page: usize,
    pub last_anchor: [f32; 2],
    pub last_page: usize,
    pub cheer_start: f32,
    pub leave_start: f32,
    pub leave_end: f32,
}

/// 精确触控板 / 触摸分页手势累计状态：一次手势最多翻一页，结束后 / 空闲后重新武装。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ConsolePageWheelState {
    pub(crate) accum_x: f32,
    pub(crate) accum_y: f32,
    /// 0 未定轴，1 横向，2 纵向。
    pub(crate) axis: i8,
    pub(crate) triggered: bool,
    pub(crate) last_event_at: f64,
}

/// 桌面项拖拽落位后的轻量收尾反馈状态。
#[derive(Clone, Copy, Debug)]
pub(crate) struct ConsoleDropLanding {
    pub(crate) item_id: u64,
    /// 落位反馈开始的桌面时钟。
    pub(crate) started_at: f64,
    /// 是否已结束起始帧，开始播放回弹动画。
    pub(crate) released: bool,
}

impl Default for AppState {
    fn default() -> Self {
        let prefs = Preferences::load();
        init_i18n();
        let mut dock = Dock::new();
        dock.set_auto_check_updates(prefs.auto_check_updates);
        dock.set_watch_running(prefs.watch_running);
        dock.set_show_store_apps(prefs.show_store_apps);
        hydrate_scan_cache(&mut dock);
        let mut ai = ai::AiState::default();
        ai.set_enabled(prefs.ai_enabled);
        let mut assistant_state = assistant::AssistantState::default();
        assistant_state.model = if prefs.assistant_model.trim().is_empty() {
            assistant::opencode_default_model()
        } else {
            Some(prefs.assistant_model.clone())
        };
        let mut console = ConsoleState::load();
        console.desktop_session.hide_dock = !prefs.preview_show_dock;
        console.desktop_session.hide_assistant = !prefs.preview_show_assistant;
        Self {
            dock,
            search: TextEdit::default(),
            prefs,
            page: Page::Console,
            detail_app: None,
            detail_modal: None,
            console,
            console_widget_press: None,
            console_drop_snap: None,
            console_drop_landing: None,
            console_widget_modal: None,
            console_page_wheel: ConsolePageWheelState::default(),
            media_session: MediaSessionState::default(),
            console_apps_seeded: false,
            devctl: DevctlState::new(),
            plugins: PluginState::load(),
            active_plugin_page: None,
            plugin_select_open: None,
            plugin_menu_open: None,
            plugin_splits: std::collections::HashMap::new(),
            plugin_split_dragging: None,
            market: PluginMarketState::new(),
            settings_open: false,
            settings_section: SettingsSection::Appearance,
            settings_language_open: false,
            onboarding: OnboardingState::default(),
            debug_open: false,
            debug_error: None,
            nav_menu_open: false,
            update: if update::self_update_supported() {
                update::AppUpdateUi::default()
            } else {
                update::AppUpdateUi {
                    status: update::AppUpdateStatus::Disabled,
                }
            },
            updater: None,
            activity: ActivityState::load(),
            activity_open: false,
            activity_tab: ActivityTab::Messages,
            big_picture: false,
            embedded_desktop: false,
            applied_ui_zoom: Cell::new(1.0),
            ai,
            ai_plans: Vec::new(),
            ai_confirm: None,
            ai_plan_seq: 0,
            ai_layout_preview: None,
            ai_turn_snapshot: None,
            ai_turn_undo_registered: false,
            layout_tidy: None,
            layout_tidy_seq: 0,
            deferred_tidy_applied_slots: None,
            layout_tidy_versions: HashMap::new(),
            assistant: assistant_state,
            scan_cache_saved_at: None,
            theme_error: None,
            activity_storage_error: None,
            host_activity: HostActivitySync::default(),
            icons: RefCell::new(IconCache::default()),
            wallpaper: RefCell::new(None),
        }
    }
}

/// 复制文本到系统剪贴板（Windows 使用系统自带 `clip.exe`）。
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let mut child = Command::new("clip.exe")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法启动剪贴板命令：{e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("写入剪贴板失败：{e}"))?;
        }
        let status = child
            .wait()
            .map_err(|e| format!("等待剪贴板命令失败：{e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("剪贴板命令退出码 {}", status.code().unwrap_or(-1)))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        Err("当前平台不支持复制到剪贴板".into())
    }
}

impl AppState {
    /// 启动 AppDock 自更新服务（由 `AppSpec::setup` 在拿到 Rune `Waker` 后调用）。
    /// 开发版不启动自更新，避免误装 stable 发布包。
    pub fn start_updater(&mut self, waker: Waker) {
        if !update::self_update_supported() {
            self.updater = None;
            self.update.status = update::AppUpdateStatus::Disabled;
            return;
        }
        self.updater = update::AppUpdater::start(waker);
    }

    /// 按内置预安装插件列表在后台从官方插件仓库安装必要插件（无头场景不触发）。
    pub fn start_plugin_preinstall(&mut self) {
        self.repair_plugin_sources();
        if let Err(e) = self.plugins.start_preinstall_plugins() {
            let _ = self.notify(
                Notice::error(
                    ActivitySource::host("插件管理"),
                    "预安装插件准备失败",
                    "预安装插件准备失败，详情见活动中心",
                    e,
                )
                .key("plugin-preinstall-list-error"),
            );
        }
    }

    /// 为已安装但缺少来源记录的官方插件补全 `plugin-sources.json`，避免「检查更新」丢失。
    fn repair_plugin_sources(&mut self) {
        if let Err(e) = self.plugins.repair_sources_from_preinstall() {
            let _ = self.notify(
                Notice::error(
                    ActivitySource::host("插件管理"),
                    "补全插件来源记录失败",
                    "补全插件来源记录失败，详情见活动中心",
                    e,
                )
                .key("plugin-source-repair"),
            );
        }
        match crate::plugin_market::PluginMarketState::cached_index_entries() {
            Ok(Some(entries)) => {
                if let Err(e) = self.plugins.repair_sources_from_entries(&entries) {
                    let _ = self.notify(
                        Notice::error(
                            ActivitySource::host("插件管理"),
                            "补全插件来源记录失败",
                            "补全插件来源记录失败，详情见活动中心",
                            e,
                        )
                        .key("plugin-source-repair"),
                    );
                }
            }
            Ok(None) => {}
            Err(e) => {
                let _ = self.notify(
                    Notice::error(
                        ActivitySource::host("插件管理"),
                        "读取官方目录缓存失败",
                        "读取官方目录缓存失败，详情见活动中心",
                        e,
                    )
                    .key("plugin-index-cache-error"),
                );
            }
        }
    }

    /// 保存 Rune 的唤醒回调，供后台 devctl / 插件线程完成后触发重绘。
    pub fn set_waker(&mut self, waker: Waker) {
        self.devctl.set_waker(waker.clone());
        self.plugins.set_waker(waker.clone());
        self.market.set_waker(waker.clone());
        self.assistant.set_waker(waker.clone());
        crate::components::console::widgets::set_markdown_image_waker(waker.clone());
        self.ai.set_waker(waker);
        if !rune::is_headless() {
            self.ai.start(&config_dir());
        }
    }

    /// 每帧推进自更新状态机；返回 `true` 表示界面需要重绘。
    pub fn poll_updater(&mut self, tx: &mut Tx) -> bool {
        let Some(updater) = self.updater.as_mut() else {
            return false;
        };
        updater.poll(&mut self.update, tx)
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

    pub fn open_debug_panel(&mut self) {
        if !appdock_core::profile::is_dev() {
            self.debug_open = false;
            return;
        }
        self.nav_menu_open = false;
        self.settings_open = false;
        self.activity_open = false;
        self.market.open = false;
        self.dock.close_drawer();
        self.plugin_select_open = None;
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.debug_error = None;
        self.debug_open = true;
    }

    pub fn close_debug_panel(&mut self) {
        self.debug_open = false;
    }

    /// Debug 面板「重启 AppDock」：开发环境等待进程退出后自动 cargo build 并重启；
    /// 发布版直接使用 Rune relaunch 重启当前可执行文件。
    pub fn console_debug_restart(&mut self, tx: &mut Tx) {
        self.debug_error = None;
        let Ok(exe) = std::env::current_exe() else {
            self.debug_error = Some("无法获取当前可执行文件路径".into());
            return;
        };
        #[cfg(windows)]
        if let Some(root) = restart_workspace_root(&exe) {
            match spawn_restart_helper(&exe, &root) {
                Ok(()) => {
                    self.debug_open = false;
                    tx.quit();
                    return;
                }
                Err(error) => {
                    self.debug_error = Some(format!("无法创建重启助手：{error}"));
                    return;
                }
            }
        }
        let _ = exe;
        self.debug_open = false;
        tx.relaunch();
    }

    /// Debug 面板「测试整理桌面动画」：反转当前桌面项顺序并立刻播放一次整理动画。
    /// 仅改内存状态、不写入 console.ini，并挂到撤销条方便恢复原布局。
    pub fn debug_test_layout_tidy(&mut self) {
        self.debug_play_layout_tidy();
        let snapshot_items = self.console.items.clone();
        let snapshot_slots = self.console.slots.clone();
        self.set_console_undo("调试：测试整理动画", snapshot_items, snapshot_slots);
        if let Some(undo) = self.console.undo.as_mut() {
            undo.expires_at = self.dock.clock + 20.0;
        }
    }

    /// 录制用调试场景（`--scene console-tidy`）：按当前 `items` + `slots` 作为「整理前」
    /// 布局，反转 `items` 并按布局重新落位，播放一次真实整理动画；不挂撤销条、不改偏好。
    pub fn debug_play_layout_tidy(&mut self) {
        self.debug_open = false;
        self.debug_error = None;
        self.go_page(Page::Console);
        if self.console.items.len() < 2 {
            return;
        }
        let snapshot_items = self.console.items.clone();
        let before = self.console.layout();
        let mut next_items = snapshot_items.clone();
        next_items.reverse();
        self.console.items = next_items;
        self.console.clear_slots();
        self.console.clamp_page();
        let after = self.console.layout();
        // 调试按钮显式要求演示，临时绕过关闭开关与「减少动效」，但不改动持久化设置。
        let was_on = self.prefs.layout_tidy_animation;
        let motion = self.prefs.motion;
        self.prefs.layout_tidy_animation = true;
        if self.prefs.motion == MotionPref::Reduce {
            self.prefs.motion = MotionPref::Full;
        }
        self.start_layout_tidy_animation(&before, &after);
        self.prefs.layout_tidy_animation = was_on;
        self.prefs.motion = motion;
    }

    /// 录制专用（仅开发版）：模拟 AI 助手对 `apply_console_order`（dry_run=true）的一次调用，
    /// 走真实的 `ai_layout_preview + ai_layout_diff` 生成虚线落位预览与内联确认条；
    /// 不连模型、不写 AIPlan。预览的“整齐”目标布局由脚本按当前网格自动排成紧凑行
    /// （不看槽位；`order` 顺序不变、但 `item_positions` 与当前槽位不同，因此「应用排序」
    /// 会像真实 AI 整理一样触发 `ai_apply_console_order` 的 `changed` 与真实整理动画）。
    /// 内联确认条按钮 → `ai_preview_apply` → `ai_apply_console_order` → `start_layout_tidy_animation`
    /// 全部是生产路径。
    pub fn debug_script_ai_console_preview(&mut self, style_title: &str) -> bool {
        if !appdock_core::profile::is_dev() {
            return false;
        }
        self.go_page(Page::Console);
        let ids: Vec<u64> = self.console.items.iter().map(|i| i.id).collect();
        if ids.is_empty() {
            return false;
        }
        // 目标“整齐”槽位：按 items 顺序从左到右、从上到下紧凑排列（每件 w×h）。
        let before = self.console.layout();
        let cols = before.metrics.cols.max(1);
        let rows = before.metrics.rows.max(1);
        let mut occupied = vec![vec![false; cols]; rows];
        let mut placements = Vec::new();
        for id in &ids {
            let Some(item) = self.console.item(*id).cloned() else {
                continue;
            };
            let w = (item.w as usize).clamp(1, cols);
            let h = (item.h as usize).clamp(1, rows);
            let mut spot = None;
            'search: for y in 0..=rows.saturating_sub(h) {
                for x in 0..=cols.saturating_sub(w) {
                    if (0..h).all(|dy| (0..w).all(|dx| !occupied[y + dy][x + dx])) {
                        spot = Some((x, y));
                        break 'search;
                    }
                }
            }
            if let Some((x, y)) = spot {
                for dy in 0..h {
                    for dx in 0..w {
                        occupied[y + dy][x + dx] = true;
                    }
                }
                placements.push(console::AiPreviewPlacement {
                    item_id: *id,
                    page: 0,
                    x,
                    y,
                    w,
                    h,
                });
            }
        }
        if placements.is_empty() {
            return false;
        }
        let mut preview = AiLayoutPreview::from_layout("小坞排序预览 · 第 1 页".to_string(), &before);
        preview.placements = placements;
        // 录制脚本用 placements 驱动应用（不走 order 排序的 id 顺序比较）。
        preview.order = Vec::new();
        preview.page = Some(0);
        preview.allow_cross_page = Some(false);
        preview.lock_items = Vec::new();
        preview.diff = Some(ai::AiInlineDiff {
            title: "仅整理第 1 页".to_string(),
            summary: format!(
                "桌面项 {} 个 · 页数 1 → 1 · 空槽按「{}」紧凑排列",
                preview.order.len(),
                style_title
            ),
            lines: Vec::new(),
            note: "确认前不更改桌面；确认后可按本轮 AI 操作一次撤销".into(),
            apply_label: "应用排序".into(),
            quick_page: None,
        });
        self.ai_layout_preview = Some(preview);
        self.ai_confirm = None;
        self.assistant_open();
        self.assistant
            .scripted_tool_label(&format!("预览桌面排序 · {style_title}"));
        true
    }

    /// 录制专用（仅开发版）：把最后一条助手“思考”占位替换为一句整理说明并结束忙碌状态。
    pub fn debug_script_ai_reply(&mut self, reply: &str) {
        self.assistant.finish_scripted_reply(reply);
    }

    /// 录制专用（仅开发版）：用给定模型与输入框文本模拟「用户发送给助手」的 UI 状态（不调用模型）。
    pub fn debug_script_assistant_submit(&mut self, model: Option<String>, text: &str) {
        self.assistant.input.replace_text(text);
        self.assistant.submit_scripted(model);
    }

    /// 录制专用（仅开发版）：仅替换输入框文本（模拟「输入中」）。
    pub fn debug_script_assistant_input(&mut self, text: &str) {
        self.assistant.input.replace_text(text);
    }

    /* ---------------- 全屏模式（保留完整现有界面，仅隐藏窗口边框并整页缩放） ---------------- */

    /// 进入无边框全屏：保留当前页面、弹窗与桌面编辑等既有状态，只切换窗口全屏。
    pub fn enter_big_picture(&mut self, tx: &mut Tx) {
        if self.big_picture {
            return;
        }
        self.big_picture = true;
        tx.set_full_screen(true);
    }

    pub fn exit_big_picture(&mut self, tx: &mut Tx) {
        if self.embedded_desktop { tx.quit(); return; }
        if !self.big_picture {
            return;
        }
        self.big_picture = false;
        tx.set_full_screen(false);
    }

    pub fn toggle_big_picture(&mut self, tx: &mut Tx) {
        if self.console.desktop_session.active() {
            self.switch_host(desktop_host::Host::Application, tx);
        } else if self.big_picture {
            self.exit_big_picture(tx);
        } else {
            self.enter_big_picture(tx);
        }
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
                self.open_library_page();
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
                self.open_update_center();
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
                if self.dock.update_cancelled {
                    changed |= self.activity.finish_task(
                        &task_id,
                        TaskStatus::Cancelled,
                        "已停止更新队列",
                    );
                    changed |= self.activity.post_message(
                        NewMessage::new(
                            ActivitySource::host("更新中心"),
                            ActivityLevel::Info,
                            "已停止更新队列",
                            format!("本次已更新 {updated} 个软件，剩余更新已取消。"),
                        )
                        .key("winget-update-result")
                        .action(ActivityAction::new(
                            "打开更新中心",
                            ActivityActionKind::OpenUpdateCenter,
                        )),
                    );
                } else if updated > 0 {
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

        /* ---------- 软件卸载 ---------- */
        let active_uninstalls: Vec<String> = self.dock.uninstalling.clone();
        for id in &active_uninstalls {
            if !self.host_activity.uninstall_tasks.contains_key(id) {
                let name = self
                    .dock
                    .app(id)
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| id.clone());
                let task_id = self.activity.start_task(
                    NewTask::new(ActivitySource::host("软件卸载"), format!("卸载 {name}"))
                        .key(format!("uninstall-{id}"))
                        .subtitle("正在运行卸载程序，完成后自动重新扫描"),
                );
                let _ = self
                    .activity
                    .update_task(&task_id, None, "正在运行卸载程序…");
                self.host_activity.uninstall_tasks.insert(id.clone(), task_id);
                changed = true;
            }
        }
        let new_uninstall_count = self
            .dock
            .uninstall_log
            .len()
            .saturating_sub(self.host_activity.uninstall_log_len);
        if new_uninstall_count > 0 {
            let start = self.host_activity.uninstall_log_len;
            let records = self.dock.uninstall_log[start..].to_vec();
            self.host_activity.uninstall_log_len = self.dock.uninstall_log.len();
            for record in records {
                let task_id = self.host_activity.uninstall_tasks.remove(&record.id);
                let (status, status_text, level, title, body, action) = match record.outcome {
                    UninstallOutcome::Removed => (
                        TaskStatus::Succeeded,
                        format!("已卸载 {}", record.name),
                        ActivityLevel::Success,
                        format!("已卸载 {}", record.name),
                        "卸载流程已完成并重新扫描。".to_string(),
                        None,
                    ),
                    UninstallOutcome::NotRemoved(Some(err)) => (
                        TaskStatus::Failed(err.clone()),
                        format!("卸载失败：{err}"),
                        ActivityLevel::Error,
                        format!("卸载 {} 失败", record.name),
                        err,
                        Some(ActivityAction::new(
                            "打开软件库",
                            ActivityActionKind::OpenLibrary,
                        )),
                    ),
                    UninstallOutcome::NotRemoved(None) => (
                        TaskStatus::Failed("仍检测到软件".into()),
                        format!("卸载流程结束，但仍检测到 {}", record.name),
                        ActivityLevel::Warning,
                        format!("卸载未完成：{}", record.name),
                        "卸载流程已结束，但软件仍在本机；可能已取消 UAC 或卸载程序未移除软件。"
                            .into(),
                        Some(ActivityAction::new(
                            "打开软件库",
                            ActivityActionKind::OpenLibrary,
                        )),
                    ),
                    UninstallOutcome::ScanFailed(err) => (
                        TaskStatus::Failed(err.clone()),
                        format!("卸载流程结束，但重新扫描失败：{err}"),
                        ActivityLevel::Error,
                        format!("卸载 {} 后重新扫描失败", record.name),
                        err,
                        Some(ActivityAction::new(
                            "打开软件库",
                            ActivityActionKind::OpenLibrary,
                        )),
                    ),
                };
                if let Some(task_id) = task_id {
                    changed |= self.activity.finish_task(&task_id, status, status_text);
                }
                let mut draft = NewMessage::new(
                    ActivitySource::host("软件卸载"),
                    level,
                    title,
                    body,
                )
                .key(format!("uninstall-result-{}", record.id));
                if let Some(action) = action {
                    draft = draft.action(action);
                }
                changed |= self.activity.post_message(draft);
            }
        }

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
        if !update::self_update_supported() {
            self.update.status = update::AppUpdateStatus::Disabled;
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                "开发版不启用自更新，请在发布版中检查更新",
            );
            return;
        }
        let Some(updater) = self.updater.as_mut() else {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                "当前运行模式未启动更新服务",
            );
            return;
        };
        updater.request_check(&mut self.update);
    }

    /// 安装已就绪的更新（Windows 上由 `--apply-update` 助手在退出后换包并重启）。
    pub fn app_install_update(&mut self, _tx: &mut Tx) {
        if !update::self_update_supported() {
            self.update.status = update::AppUpdateStatus::Disabled;
            return;
        }
        if let Some(updater) = self.updater.as_mut() {
            updater.request_install(&mut self.update);
        }
    }

    /// 应用退出时通知更新器（交由 `Drop` 完成收尾），并终止正在运行的 winget 更新进程树。
    pub fn on_app_quit(&mut self) {
        self.assistant.shutdown();
        let instances = self.plugin_instances();
        let active_page = if self.plugin_page_visible() {
            self.active_plugin_page.clone()
        } else {
            None
        };
        let page_pair = active_page
            .as_ref()
            .map(|(plugin_id, page_id)| (plugin_id.as_str(), page_id.as_str()));
        self.plugins
            .flush_pending_input_changes_blocking(&instances, page_pair);
        self.dock.shutdown_updates();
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

    /// Persist one preference mutation atomically: on write failure restore the previous value.
    pub(crate) fn update_prefs(
        &mut self,
        change: impl FnOnce(&mut Preferences),
    ) -> Result<(), String> {
        let previous = self.prefs.clone();
        change(&mut self.prefs);
        if self.prefs == previous {
            return Ok(());
        }
        if let Err(error) = self.prefs.save() {
            self.prefs = previous;
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("保存设置失败：{error}"),
            );
            return Err(error);
        }
        Ok(())
    }

    pub fn set_dock_reorder(&mut self, on: bool) {
        let _ = self.update_prefs(|prefs| prefs.dock_reorder = on);
    }

    pub fn set_dock_running(&mut self, on: bool) {
        let _ = self.update_prefs(|prefs| prefs.dock_running = on);
    }

    /// 打开 `%APPDATA%\AppDock` 配置目录（多处入口共用同一条失败提示）。
    pub fn open_config_dir(&mut self) {
        let dir = config_dir().display().to_string();
        if let Err(e) = appdock_core::actions::open_folder(&dir) {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Folder,
                format!("无法打开目录：{e}"),
            );
        }
    }

    /// 创建并打开外部语言包目录（`%APPDATA%\AppDock\locales`）。
    pub fn open_locale_dir(&mut self) {
        let dir = config_dir().join("locales");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Folder,
                format!("无法创建语言包目录：{e}"),
            );
            return;
        }
        if let Err(e) = appdock_core::actions::open_folder(&dir.display().to_string()) {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Folder,
                format!("无法打开语言包目录：{e}"),
            );
        }
    }

    /// 把包含当前全部文案 key 的语言包模板导出到外部语言包目录。
    pub fn export_locale_template(&mut self) {
        let dir = config_dir().join("locales");
        match crate::i18n::export_template(&dir) {
            Ok(path) => {
                self.dock.push_toast(
                    ToastKind::Ok,
                    ToastIcon::Check,
                    format!("已导出语言包模板：{}", path.display()),
                );
            }
            Err(e) => {
                self.dock.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Info,
                    format!("导出语言包模板失败：{e}"),
                );
            }
        }
    }

    pub fn set_language(&mut self, language: String, _tx: &mut Tx) {
        let next = language.trim();
        self.prefs.language = if next.is_empty() {
            "system".to_string()
        } else {
            next.to_string()
        };
        if let Err(e) = crate::i18n::apply_language_pref(&self.prefs.language) {
            eprintln!("AppDock: 应用界面语言失败：{e}");
        }
        self.settings_language_open = false;
        self.save_prefs();
    }

    pub fn set_theme(&mut self, mode: ThemeMode, tx: &mut Tx) {
        self.prefs.theme = mode;
        tx.set_color_scheme(mode.color_scheme());
        self.save_prefs();
    }

    /// 首次启动阶段打开引导：窗口以独立小窗只显示向导，完成后才进入主界面。
    pub fn start_first_run_onboarding(&mut self) {
        self.close_all_overlays();
        self.onboarding.open = true;
        self.onboarding.startup = true;
        self.onboarding.restore_main_window = false;
        self.onboarding.step = OnboardingStep::Welcome;
    }

    /// 引导阶段只保存显示方式偏好，等引导结束恢复完整主界面时再实际应用，
    /// 避免引导小窗中途被切换成桌面小窗或铺满工作区。
    pub fn set_desktop_host_pref(&mut self, host: desktop_host::Host) {
        let _ = self.update_prefs(|prefs| prefs.desktop_host = host);
    }

    /// 从「设置 → 引导」重新打开引导向导（在主窗口内以弹窗显示）。
    pub fn open_onboarding(&mut self) {
        self.close_all_overlays();
        self.onboarding.open = true;
        self.onboarding.startup = false;
        self.onboarding.restore_main_window = false;
        self.onboarding.step = OnboardingStep::Welcome;
    }

    pub fn onboarding_go_to(&mut self, step: OnboardingStep) {
        if self.onboarding.open {
            self.onboarding.step = step;
        }
    }

    pub fn onboarding_next(&mut self) {
        if !self.onboarding.open {
            return;
        }
        let steps = OnboardingStep::ALL;
        let Some(idx) = steps.iter().position(|step| *step == self.onboarding.step) else {
            self.onboarding_finish();
            return;
        };
        if idx + 1 >= steps.len() {
            self.onboarding_finish();
        } else {
            self.onboarding.step = steps[idx + 1];
        }
    }

    pub fn onboarding_back(&mut self) {
        if !self.onboarding.open {
            return;
        }
        let steps = OnboardingStep::ALL;
        let Some(idx) = steps.iter().position(|step| *step == self.onboarding.step) else {
            return;
        };
        if idx > 0 {
            self.onboarding.step = steps[idx - 1];
        }
    }

    /// 完成引导：关闭向导并记录已完成，避免下次启动重复弹出。
    pub fn onboarding_finish(&mut self) {
        self.dismiss_onboarding(true);
    }

    /// 跳过引导：与完成一样记录已处理，之后可从「设置 → 引导」重新打开。
    pub fn skip_onboarding(&mut self) {
        self.dismiss_onboarding(true);
    }

    fn dismiss_onboarding(&mut self, persist: bool) {
        if !self.onboarding.open {
            return;
        }
        let was_startup = self.onboarding.startup;
        self.onboarding.open = false;
        self.onboarding.startup = false;
        self.onboarding.step = OnboardingStep::Welcome;
        if was_startup {
            self.onboarding.restore_main_window = true;
        }
        if persist {
            let _ = self.update_prefs(|prefs| prefs.onboarding_done = true);
        }
    }

    pub fn set_color_theme(&mut self, color_theme: theme::ColorTheme, _tx: &mut Tx) {
        self.prefs.color_theme = color_theme;
        self.prefs.plugin_theme = None;
        self.save_prefs();
    }

    /// 应用已启用插件声明的自定义主题；插件 / 主题不可用时保持原选择并给出明确错误。
    pub fn set_plugin_theme(&mut self, plugin_id: &str, theme_id: &str, _tx: &mut Tx) {
        match self.plugins.enabled_theme(plugin_id, theme_id) {
            Ok(_) => {
                self.prefs.plugin_theme = Some(PluginThemeRef::new(plugin_id, theme_id));
                self.save_prefs();
            }
            Err(e) => self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                format!("无法应用插件主题：{e}"),
            ),
        }
    }

    /// 当前实际生效的插件自定义主题；未选择或不可用时返回 `None`（回退内置配色）。
    pub fn active_plugin_theme(&self) -> Option<(&PluginThemeDef, &PluginManifest)> {
        let selected = self.prefs.plugin_theme.as_ref()?;
        self.plugins
            .enabled_theme(&selected.plugin_id, &selected.theme_id)
            .ok()
    }

    /// 当前选中的插件主题不可用时的详细原因；未选择或可正常使用时为 `None`。
    pub fn plugin_theme_error(&self) -> Option<String> {
        let selected = self.prefs.plugin_theme.as_ref()?;
        self.plugins
            .theme_blocked_reason(&selected.plugin_id, &selected.theme_id)
            .map(|reason| {
                format!(
                    "{reason}（已选主题：{}/{}）",
                    selected.plugin_id, selected.theme_id
                )
            })
    }

    /// 同步插件主题错误状态：通过统一通知提示，错误恢复时清理对应 Toast。
    fn sync_plugin_theme(&mut self) -> bool {
        let current = self.plugin_theme_error();
        if current == self.theme_error {
            return false;
        }
        self.theme_error = current.clone();
        if let Some(detail) = current {
            let message = "插件主题不可用，已回退内置配色";
            eprintln!("AppDock: {detail}；{message}");
            self.notify(
                Notice::error(
                    ActivitySource::host("设置"),
                    "插件主题不可用",
                    message,
                    detail,
                )
                .key("plugin-theme-fallback"),
            );
        } else {
            self.resolve_notification("plugin-theme-fallback");
        }
        true
    }

    /// 同步活动记录读写错误：统一走 Notice，不在活动中心内嵌横幅。
    fn sync_activity_storage_error(&mut self) -> bool {
        let current = self
            .activity
            .persist_error
            .clone()
            .or_else(|| self.activity.load_error().map(str::to_string));
        if current == self.activity_storage_error {
            return false;
        }
        self.activity_storage_error = current.clone();
        if let Some(detail) = current {
            self.notify(
                Notice::error(
                    ActivitySource::host("活动中心"),
                    "活动记录读写失败",
                    "活动记录读写失败，详情见提示",
                    detail,
                )
                .key("activity-storage-error")
                .activity(false)
                .sticky(true),
            );
        } else {
            self.resolve_notification("activity-storage-error");
        }
        true
    }

    pub fn set_auto_check_updates(&mut self, on: bool) {
        if self
            .update_prefs(|prefs| prefs.auto_check_updates = on)
            .is_ok()
        {
            self.dock.set_auto_check_updates(on);
        }
    }

    pub fn set_watch_running(&mut self, on: bool) {
        if self.update_prefs(|prefs| prefs.watch_running = on).is_ok() {
            self.dock.set_watch_running(on);
        }
    }

    pub fn set_show_store_apps(&mut self, on: bool) {
        if self.update_prefs(|prefs| prefs.show_store_apps = on).is_ok() {
            self.dock.set_show_store_apps(on);
        }
    }

    pub fn set_telemetry_enabled(&mut self, on: bool) {
        let _ = self.update_prefs(|prefs| prefs.telemetry_enabled = on);
    }

    pub fn set_motion_pref(&mut self, pref: MotionPref) {
        if self.update_prefs(|prefs| prefs.motion = pref).is_ok()
            && pref == MotionPref::Reduce
        {
            self.layout_tidy = None;
        }
    }

    pub fn set_layout_tidy_animation(&mut self, on: bool) {
        if self
            .update_prefs(|prefs| prefs.layout_tidy_animation = on)
            .is_ok()
            && !on
        {
            self.layout_tidy = None;
        }
    }

    /// 设置整理桌面动画速度倍率（越小越慢，范围 0.3×~2.5×）。
    pub fn set_layout_tidy_speed(&mut self, speed: f32) {
        if !speed.is_finite() {
            return;
        }
        let speed = speed.clamp(0.3, 2.5);
        let _ = self.update_prefs(|prefs| prefs.layout_tidy_speed = speed);
    }

    /// 调整界面表面（顶栏 / 侧边栏 / 面板 / 小组件）不透明度；实时生效并保存。
    pub fn set_ui_opacity(&mut self, value: f32) {
        if !value.is_finite() {
            return;
        }
        let value = value.clamp(theme::MIN_UI_OPACITY, 1.0);
        if (self.prefs.ui_opacity - value).abs() < 0.0005 {
            return;
        }
        let _ = self.update_prefs(|prefs| prefs.ui_opacity = value);
    }

    /// 当前软件的真实图标（没有提取到时返回 `None`，界面回退到程序化图标）。
    pub fn icon_pixels(&self, app: &AppItem) -> Option<Pixels> {
        self.icons.borrow_mut().pixels_for(app)
    }

    /// 当前背景图片（系统桌面壁纸或自定义图片，缩放为 1920×1080 内的 RGBA 纹理，按来源缓存）。
    pub fn wallpaper_pixels(&self) -> Option<Pixels> {
        let (key, candidates): (String, Vec<PathBuf>) = match self.console.wallpaper_source {
            WallpaperSource::Solid => return None,
            WallpaperSource::Custom => {
                let raw = self
                    .console
                    .wallpaper_custom
                    .as_deref()
                    .map(str::trim)
                    .filter(|path| !path.is_empty())?;
                let path = PathBuf::from(raw);
                (format!("custom:{}", path.display()), vec![path])
            }
            WallpaperSource::System => {
                let candidates: Vec<PathBuf> = [
                    appdock_core::wallpaper::system_wallpaper_path(),
                    appdock_core::wallpaper::transcoded_wallpaper_path(),
                ]
                .into_iter()
                .flatten()
                .collect();
                let key = format!(
                    "system:{}",
                    candidates
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>()
                        .join("|")
                );
                (key, candidates)
            }
        };
        let mut slot = self.wallpaper.borrow_mut();
        if let Some((cached_key, pixels)) = slot.as_ref()
            && cached_key == &key
        {
            return pixels.clone();
        }
        let mut loaded = None;
        for path in candidates {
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
        *slot = Some((key, loaded.clone()));
        loaded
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

    /// 当前是否停留在内置「软件库」插件页面。
    pub fn is_library_page(&self) -> bool {
        self.page == Page::Plugin
            && self
                .active_plugin_page
                .as_ref()
                .is_some_and(|(plugin_id, page_id)| {
                    pages::is_library_plugin_page(plugin_id, page_id)
                })
    }

    /// 当前激活的外部插件页面；内置插件页面（如软件库）不参与外部插件轮询与渲染。
    pub fn active_external_plugin_page(&self) -> Option<(&str, &str)> {
        if self.page != Page::Plugin {
            return None;
        }
        let (plugin_id, page_id) = self.active_plugin_page.as_ref()?;
        if pages::builtin_page_plugin(plugin_id, page_id).is_some() {
            return None;
        }
        Some((plugin_id.as_str(), page_id.as_str()))
    }

    /// 关闭所有覆盖在主界面上的弹窗与浮层（顶栏始终可操作时，切换入口前统一清理）。
    pub fn close_all_overlays(&mut self) {
        // 引导向导不随内部浮层清理关闭：启动恢复显示方式、页面切换等也会调用这里，
        // 必须由用户完成或跳过向导后才会记录 onboarding_done。
        self.settings_open = false;
        self.settings_language_open = false;
        self.nav_menu_open = false;
        self.activity_open = false;
        self.market.close();
        self.debug_open = false;
        self.dock.close_drawer();
        self.dock.close_modal();
        self.ai_cancel_confirm();
        self.plugin_select_open = None;
        self.plugin_menu_open = None;
        self.plugin_split_dragging = None;
        self.detail_modal = None;
        self.devctl.close_logs();
        self.console.picker_open = false;
        self.console.background_open = false;
        self.console.folder_panel = None;
        self.console.folder_drag = None;
        self.console.rename_folder = None;
        self.console.rename_error = None;
        self.console_widget_modal = None;
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.menu_dismiss_item = None;
    }

    pub fn go_page(&mut self, page: Page) {
        self.close_all_overlays();
        self.page = page;
        self.plugin_select_open = None;
        if page != Page::Plugin {
            self.active_plugin_page = None;
        }
        self.detail_app = None;
        self.console.picker_search.replace_text("");
        self.console.edit_mode = false;
        self.console.drag = None;
        self.console.resize = None;
    }

    /// 打开某个插件提供的顶级页面（与「控制台」同级）；内置插件页面（软件库）走原生渲染。
    pub fn open_plugin_page(&mut self, plugin_id: &str, page_id: &str) {
        let builtin = pages::builtin_page_plugin(plugin_id, page_id);
        if builtin.is_none() && self.plugins.enabled_page_def(plugin_id, page_id).is_none() {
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
        self.plugin_select_open = None;
        self.active_plugin_page = Some((plugin_id.to_string(), page_id.to_string()));
        if builtin.is_some() {
            return;
        }
        let now = self.dock.clock;
        if self.plugins.page_state(plugin_id, page_id).is_none() {
            self.plugins.page_force_render(plugin_id, page_id, now);
        }
    }

    /// 打开内置「软件库」插件页面。
    pub fn open_library_page(&mut self) {
        self.open_plugin_page(pages::LIBRARY_PAGE.plugin_id, pages::LIBRARY_PAGE.page_id);
    }

    /// 打开更新中心：更新相关功能只属于软件库，非软件库页面先切换到软件库插件页。
    pub fn open_update_center(&mut self) {
        self.close_all_overlays();
        if !self.is_library_page() {
            self.open_library_page();
        }
        self.dock.open_drawer();
    }

    pub fn plugin_select_is_open(&self, id: &str) -> bool {
        self.plugin_select_open.as_deref() == Some(id)
    }

    pub fn plugin_select_toggle(&mut self, id: &str) {
        if self.plugin_select_open.as_deref() == Some(id) {
            self.plugin_select_open = None;
        } else {
            self.plugin_select_open = Some(id.to_string());
        }
    }

    pub fn plugin_select_close(&mut self, id: &str) {
        if self.plugin_select_open.as_deref() == Some(id) {
            self.plugin_select_open = None;
        }
    }

    pub fn plugin_page_action(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        action: String,
        args: serde_json::Value,
    ) {
        self.plugin_select_open = None;
        self.plugin_menu_open = None;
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

    /// checkbox 点击：先在宿主侧乐观翻转视觉状态，再执行插件 action；
    /// 插件成功返回后以权威 UI 覆盖，失败则自动回滚。
    pub fn plugin_page_checkbox_action(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        checkbox_key: &str,
        action: String,
        args: serde_json::Value,
    ) {
        self.plugin_select_open = None;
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
            return;
        }
        self.plugins
            .page_toggle_checkbox_optimistic(plugin_id, page_id, checkbox_key);
    }

    pub fn plugin_page_retry(&mut self, plugin_id: &str, page_id: &str) {
        let now = self.dock.clock;
        self.plugins.page_force_render(plugin_id, page_id, now);
    }

    /// 全部全局页面：控制台（内置页）、软件库（内置插件页）与外部插件页面统一注册。
    pub fn pages(&self) -> Vec<pages::PageEntry> {
        pages::available_pages(&self.plugins)
    }

    pub fn is_page_active(&self, entry: &pages::PageEntry) -> bool {
        match &entry.source {
            pages::PageSource::Builtin(pages::BuiltinPage::Console) => self.page == Page::Console,
            pages::PageSource::BuiltinPlugin(plugin) => {
                self.page == Page::Plugin
                    && self
                        .active_plugin_page
                        .as_ref()
                        .is_some_and(|(plugin_id, page_id)| {
                            plugin_id == plugin.plugin_id && page_id == plugin.page_id
                        })
            }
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
            pages::PageSource::BuiltinPlugin(plugin) => {
                self.open_plugin_page(plugin.plugin_id, plugin.page_id);
            }
            pages::PageSource::Plugin { plugin_id, page_id } => {
                self.open_plugin_page(plugin_id, page_id);
            }
        }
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
        if let Some(menu) = &self.console.app_menu {
            let stale = match &menu.target {
                console::DeskMenuTarget::App { app_id } => self.dock.app(app_id).is_none(),
                _ => false,
            } || menu.item_id.is_some_and(|id| !self.console.items.iter().any(|i| i.id == id));
            if stale {
                self.console.app_menu = None;
                return true;
            }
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
        if let Some(item_id) = self.console_widget_modal {
            let valid = self.page == Page::Console
                && self.detail_modal.is_none()
                && self.console.items.iter().any(|i| {
                    i.id == item_id
                        && matches!(
                            i.kind,
                            DeskItemKind::Plugin { .. } | DeskItemKind::System
                        )
                });
            if !valid {
                self.console_widget_modal = None;
                return true;
            }
        }
        if let Some(fid) = self.console.rename_folder
            && !self
                .console
                .items
                .iter()
                .any(|i| i.id == fid && matches!(i.kind, DeskItemKind::Folder { .. }))
        {
            self.console.rename_folder = None;
            self.console.rename_error = None;
            return true;
        }
        false
    }

    /* ---------------- 控制台：桌面 / 小组件 / AppIcon / 文件夹 ---------------- */

    fn persist_console(&mut self) {
        if let Err(e) = self.console.save_config() {
            self.dock
                .push_toast(ToastKind::Warn, ToastIcon::Info, format!("保存控制台配置失败：{e}"));
        }
    }

    /// 在真实扫描（首次扫描、手动扫描、升级 / 卸载后自动重扫）完成后把软件库快照落盘，
    /// 供下一次启动首帧同步恢复。返回 `true` 表示写盘失败并产生了可见错误提示。
    pub fn sync_scan_cache(&mut self) -> bool {
        let Some(scan_at) = self.dock.last_scan_at else {
            return false;
        };
        if self.scan_cache_saved_at == Some(scan_at) {
            return false;
        }
        self.scan_cache_saved_at = Some(scan_at);
        if self.dock.items.is_empty() {
            return false;
        }
        match appdock_core::scan_cache::save(&scan_cache_path(), &self.dock.items) {
            Ok(()) => false,
            Err(e) => {
                self.dock.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Info,
                    format!("保存软件扫描缓存失败：{e}"),
                );
                true
            }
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
        self.activate_icon(app_id);
    }

    /// Unified click path for every app icon (desktop, folders, Dock and previews).
    /// `dismiss_item` suppresses the click when it only closed an open menu for that item.
    pub fn app_icon_press(&mut self, app_id: &str, dismiss_item: Option<u64>) {
        if let Some(dismiss) = self.console.menu_dismiss_item.take()
            && dismiss_item == Some(dismiss)
        {
            return;
        }
        self.console.app_menu = None;
        self.console_launch_app(app_id);
    }

    /// 单击桌面 App：直接启动（弹窗刚关闭的那次按压只用于关闭弹窗，不误触启动）。
    pub fn console_folder_preview_app_press(&mut self, app_id: &str) {
        self.console.menu_dismiss_item = None;
        self.console.desktop_menu = None;
        self.app_icon_press(app_id, None);
    }

    pub fn console_app_press(&mut self, item_id: u64, app_id: &str) {
        self.app_icon_press(app_id, Some(item_id));
    }

    fn console_item_anchor(&self, item_id: u64) -> [f32; 4] {
        let layout = self.console.layout();
        layout
            .placed(item_id)
            .map(|p| layout.item_rect(p))
            .unwrap_or([
                self.console.root_rect[0] + self.console.root_rect[2] * 0.5 - 60.0,
                self.console.root_rect[1] + 180.0,
                120.0,
                120.0,
            ])
    }

    /// 为任意桌面项（App / 文件夹 / 小组件）打开统一操作菜单；锚点可为对象矩形或指针点。
    pub fn console_open_item_menu(&mut self, item_id: u64, anchor: Option<[f32; 4]>) {
        let Some(item) = self.console.item(item_id).cloned() else {
            return;
        };
        let target = match item.kind {
            DeskItemKind::App { app_id } => {
                if self.dock.app(&app_id).is_none() {
                    return;
                }
                console::DeskMenuTarget::App { app_id }
            }
            DeskItemKind::Folder { .. } => console::DeskMenuTarget::Folder,
            _ => console::DeskMenuTarget::Widget,
        };
        let anchor = anchor.unwrap_or_else(|| self.console_item_anchor(item_id));
        self.console.desktop_menu = None;
        self.console.background_open = false;
        self.console.app_menu = Some(AppMenuState {
            #[cfg(windows)]
            windows: match &target {
                console::DeskMenuTarget::App {app_id} => self.app_windows(app_id),
                _ => Vec::new(),
            },
            owner: None,
            target,
            item_id: Some(item_id),
            anchor,
        });
        self.console.menu_dismiss_item = None;
    }

    /// 为 Dock 图标 / 无桌面项的 App 打开操作菜单（菜单锚定到指针点）。
    pub fn console_open_app_menu_at(&mut self, app_id: &str, anchor: [f32; 4]) {
        self.open_icon_menu(app_id,anchor,None);
    }

    pub(crate) fn open_icon_menu(&mut self,app_id:&str,anchor:[f32;4],window:Option<&str>) {
        if self.dock.app(app_id).is_none() {
            return;
        }
        self.console.desktop_menu = None;
        self.console.app_menu = Some(AppMenuState {
            owner: window.filter(|key|key.starts_with("desktop-surface-")).map(str::to_owned),
            #[cfg(windows)]
            windows: self.app_windows(app_id),
            target: console::DeskMenuTarget::App {
                app_id: app_id.to_string(),
            },
            item_id: None,
            anchor,
        });
        self.console.menu_dismiss_item = None;
    }

    /// 兼容旧调用：按桌面项锚点打开 App 操作菜单。
    pub fn console_open_app_menu(&mut self, item_id: u64, app_id: &str) {
        if self.dock.app(app_id).is_none() {
            return;
        }
        let anchor = self.console_item_anchor(item_id);
        self.console.desktop_menu = None;
        self.console.app_menu = Some(AppMenuState {
            owner: None,
            #[cfg(windows)]
            windows: self.app_windows(app_id),
            target: console::DeskMenuTarget::App {
                app_id: app_id.to_string(),
            },
            item_id: Some(item_id),
            anchor,
        });
        self.console.menu_dismiss_item = None;
    }

    pub fn console_close_app_menu(&mut self) {
        self.console.app_menu = None;
    }

    /// 菜单打开时点到桌面其他元素的观察回调：关闭菜单，并记住这次按压命中的桌面项，
    /// 让这次点击只用于关闭菜单、不误触该项的主操作。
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
        self.console.app_menu = None;
        self.console.menu_dismiss_item = hit;
    }

    /* ---------------- 撤销 / 移除 / 添加 / Dock 固定 ---------------- */

    fn set_console_undo(
        &mut self,
        label: impl Into<String>,
        items: Vec<console::DeskItem>,
        slots: HashMap<u64, console::GridSlot>,
    ) {
        self.console.undo = Some(ConsoleUndo {
            label: label.into(),
            items,
            slots,
            expires_at: self.dock.clock + 6.0,
        });
    }

    pub fn console_undo(&mut self) -> bool {
        let Some(undo) = self.console.undo.take() else {
            return false;
        };
        self.console.items = undo.items;
        self.console.slots = undo.slots;
        self.console.drag = None;
        self.console.resize = None;
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.menu_dismiss_item = None;
        self.console.folder_panel = None;
        self.console.rename_folder = None;
        self.console.clamp_page();
        self.persist_console();
        true
    }

    pub fn console_dismiss_undo(&mut self) {
        self.console.undo = None;
    }

    /// 从桌面移除 App（不卸载软件、不影响 Dock 固定），可撤销、不弹 Toast。
    pub fn console_delete_app_from_desktop(&mut self, app_id: &str) {
        let snapshot = self.console.items.clone();
        let slots = self.console.slots.clone();
        let name = self
            .dock
            .app(app_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| app_id.to_string());
        if self.console.hide_app(app_id) {
            if self.console.app_menu.as_ref().is_some_and(|m| {
                matches!(&m.target, console::DeskMenuTarget::App { app_id: id } if id == app_id)
            }) {
                self.console.app_menu = None;
            }
            self.console.clamp_page();
            self.persist_console();
            self.set_console_undo(format!("已从桌面移除「{name}」"), snapshot, slots);
        }
    }

    pub fn console_add_app_to_desktop(&mut self, app_id: &str) {
        if self.dock.app(app_id).is_none() {
            return;
        }
        let unpinned = if self.console.is_pinned(app_id) {
            self.console.toggle_pin(app_id);
            true
        } else {
            false
        };
        let added = self.console.restore_app(app_id);
        if added || unpinned {
            self.persist_console();
            self.console.clamp_page();
        }
    }

    pub fn console_remove_widget(&mut self, id: u64) {
        let Some(title) = self.console.item(id).map(|i| i.title()) else {
            return;
        };
        let snapshot = self.console.items.clone();
        let slots = self.console.slots.clone();
        if let Some(kind) = self.console.remove_item(id) {
            if self.console_widget_modal == Some(id) {
                self.console_widget_modal = None;
            }
            if kind.widget_plugin() == Some(WidgetKind::Music)
                && !self.console.has_kind(WidgetKind::Music)
            {
                self.console.music_stop();
            }
            self.plugins.forget_item(id);
            self.console.clamp_page();
            self.persist_console();
            self.set_console_undo(format!("已移除小组件「{title}」"), snapshot, slots);
        }
    }

    /// Moves an App from the desktop / folder into the bottom Dock storage area (state only).
    fn console_move_app_to_dock_state(&mut self, app_id: &str) -> bool {
        if self.dock.app(app_id).is_none() {
            return false;
        }
        let mut changed = false;
        if !self.console.is_pinned(app_id) {
            self.console.toggle_pin(app_id);
            changed = true;
        }
        if self.console.hide_app(app_id) {
            self.console.app_menu = None;
            changed = true;
        }
        changed
    }

    /// Moves an App into the bottom Dock storage area: adds it to the Dock and removes it from
    /// the desktop / folder. Persists the console layout.
    pub fn console_move_app_to_dock(&mut self, app_id: &str) -> bool {
        let changed = self.console_move_app_to_dock_state(app_id);
        if changed {
            self.console.clamp_page();
            self.persist_console();
        }
        changed
    }

    fn console_toggle_dock_pin_state(&mut self, app_id: &str) -> Option<bool> {
        if self.dock.app(app_id).is_none() {
            return None;
        }
        if self.console.is_pinned(app_id) {
            self.console.toggle_pin(app_id);
            if !self.console.app_on_desktop(app_id) {
                self.console.restore_app(app_id);
            }
            self.console.clamp_page();
            Some(true)
        } else {
            Some(self.console_move_app_to_dock_state(app_id))
        }
    }

    /// Toggles Dock storage membership: moving an App into the Dock or back to the desktop.
    pub fn console_toggle_dock_pin(&mut self, app_id: &str) -> bool {
        match self.console_toggle_dock_pin_state(app_id) {
            Some(changed) => {
                if changed {
                    self.persist_console();
                }
                changed
            }
            None => false,
        }
    }

    pub fn console_dock_pinned_count(&self) -> usize {
        self.console
            .pinned_apps
            .iter()
            .filter(|id| self.dock.app(id).is_some())
            .count()
    }

    /// 一键按软件类型自动整理桌面：把独立应用按类型合并为文件夹并重新排版，
    /// 已有文件夹 / 小组件保留原位顺序；播放小坞逐件搬运动画，可撤销。
    pub fn console_auto_tidy_by_category(&mut self) -> bool {
        let snapshot_items = self.console.items.clone();
        let snapshot_slots = self.console.slots.clone();
        let before_layout = self.console.layout();

        let mut buckets: HashMap<&'static str, Vec<(u64, String)>> = HashMap::new();
        let mut category_order: Vec<&'static str> = Vec::new();
        for item in &snapshot_items {
            let console::DeskItemKind::App { app_id } = &item.kind else {
                continue;
            };
            let Some(app) = self.dock.app(app_id) else {
                continue;
            };
            let cat = app.category;
            if !buckets.contains_key(cat) {
                category_order.push(cat);
            }
            buckets
                .entry(cat)
                .or_default()
                .push((item.id, app_id.clone()));
        }
        let mut ordered_cats: Vec<&'static str> = appdock_core::CATEGORIES
            .iter()
            .map(|c| c.key)
            .filter(|key| *key != "all" && buckets.contains_key(key))
            .collect();
        for cat in category_order {
            if !ordered_cats.contains(&cat) {
                ordered_cats.push(cat);
            }
        }

        let mut folders: Vec<console::DeskItem> = Vec::new();
        let mut consumed: HashSet<u64> = HashSet::new();
        let mut created_folders = 0usize;
        for cat in ordered_cats {
            let entries = buckets.remove(cat).unwrap_or_default();
            if entries.len() < 2 {
                continue;
            }
            let anchor_id = entries[0].0;
            let apps: Vec<String> = entries.iter().map(|(_, app_id)| app_id.clone()).collect();
            let label = appdock_core::category_label(cat);
            let name = if label == "其他" {
                "其他应用".to_string()
            } else {
                label.to_string()
            };
            for (item_id, _) in &entries {
                consumed.insert(*item_id);
            }
            folders.push(console::DeskItem {
                id: anchor_id,
                kind: console::DeskItemKind::Folder { name, apps },
                w: 1,
                h: 1,
            });
            created_folders += 1;
        }

        let mut next_items: Vec<console::DeskItem> = Vec::with_capacity(snapshot_items.len());
        for item in &snapshot_items {
            if !matches!(item.kind, console::DeskItemKind::App { .. }) {
                next_items.push(item.clone());
            }
        }
        next_items.extend(folders);
        for item in &snapshot_items {
            if matches!(item.kind, console::DeskItemKind::App { .. })
                && !consumed.contains(&item.id)
            {
                next_items.push(item.clone());
            }
        }

        let same_items = next_items.len() == snapshot_items.len()
            && next_items.iter().zip(&snapshot_items).all(|(a, b)| {
                a.id == b.id && a.kind == b.kind && a.w == b.w && a.h == b.h
            });
        if same_items && snapshot_slots.is_empty() {
            return false;
        }

        self.console.items = next_items;
        self.console.clear_slots();
        self.console.drag = None;
        self.console.resize = None;
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.folder_panel = None;
        self.console.rename_folder = None;
        self.console.folder_drag = None;
        self.console.page = 0;
        self.console.clamp_page();
        let after_layout = self.console.layout();
        self.persist_console();
        self.set_console_undo("已按类型整理桌面", snapshot_items, snapshot_slots);
        if let Some(undo) = self.console.undo.as_mut() {
            undo.expires_at = self.dock.clock + 20.0;
        }
        self.start_layout_tidy_animation(&before_layout, &after_layout);
        let text = if created_folders > 0 {
            format!("已按类型整理桌面：{created_folders} 个文件夹")
        } else {
            "已整理桌面".to_string()
        };
        self.dock.push_toast(ToastKind::Ok, ToastIcon::Check, text);
        true
    }

    pub fn console_dissolve_folder(&mut self, folder_id: u64) {
        let Some(title) = self
            .console
            .item(folder_id)
            .filter(|i| i.is_folder())
            .map(|i| i.title())
        else {
            return;
        };
        let snapshot = self.console.items.clone();
        let slots = self.console.slots.clone();
        if self.console.dissolve_folder(folder_id) {
            self.console.clamp_page();
            self.persist_console();
            self.set_console_undo(format!("已解散文件夹「{title}」"), snapshot, slots);
        }
    }

    /* ---------------- 添加面板 / 背景面板 / 编辑态 ---------------- */

    /// 打开统一「添加」面板：软件与小组件在同一个面板里，默认「全部」筛选，搜索框为空。
    pub fn console_open_picker(&mut self) {
        self.console.picker_open = true;
        self.console.picker_filter = PickerFilter::All;
        self.console.picker_search.replace_text("");
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.background_open = false;
        self.console.rename_folder = None;
        self.console.rename_error = None;
    }

    /// 切换统一「添加」面板的筛选（全部 / 软件 / 小组件）；同一面板内只替换结果区。
    pub fn console_set_picker_filter(&mut self, filter: PickerFilter, _tx: &mut Tx) {
        self.console.picker_filter = filter;
    }

    pub fn console_close_picker(&mut self) {
        self.console.picker_open = false;
        self.console.picker_search.replace_text("");
    }

    /* ---------------- 布局与窗口大小保存 ---------------- */

    /// 当前界面观察到的窗口内容区尺寸（逻辑像素）；用于展示与「保存布局」。
    pub fn current_window_size(&self) -> (u32, u32) {
        let [w, h] = self.console.observed_window.get();
        (
            w.round().clamp(1.0, 100_000.0) as u32,
            h.round().clamp(1.0, 100_000.0) as u32,
        )
    }

    /// 保存当前桌面布局 + 窗口大小：写入 `console.ini` 的 `saved_layout=`，并给出成功 Toast。
    pub fn save_layout_with_window(&mut self, _tx: &mut Tx) {
        let [w, h] = self.console.observed_window.get();
        let saved = self.console.to_saved_layout(w, h);
        self.console.saved_layout = Some(saved);
        self.persist_console();
        self.dock.push_toast(
            ToastKind::Ok,
            ToastIcon::Check,
            format!(
                "已保存当前布局与窗口大小（{}×{}）",
                self.current_window_size().0,
                self.current_window_size().1
            ),
        );
    }

    /// 恢复最近一次保存的布局与窗口大小；没有保存记录时给出明确提示。
    pub fn restore_saved_layout_and_window(&mut self, tx: &mut Tx) {
        let Some(saved) = self.console.saved_layout.clone() else {
            self.dock.push_toast(
                ToastKind::Warn,
                ToastIcon::Info,
                "还没有保存过布局与窗口大小，请先保存当前布局",
            );
            return;
        };
        self.console.apply_saved_layout(&saved);
        let target = [
            saved.window_width.max(1) as f32,
            saved.window_height.max(1) as f32,
        ];
        self.console.pending_window_size = Some(target);
        tx.resize_window_instant((target[0], target[1]));
        self.persist_console();
        self.dock.push_toast(
            ToastKind::Ok,
            ToastIcon::Check,
            format!("已恢复保存的布局与窗口大小（{}×{}）", saved.window_width, saved.window_height),
        );
    }

    /// 恢复为默认布局与窗口大小（清理保存的布局并重置当前桌面项与窗口大小）。
    pub fn restore_default_layout_and_window(&mut self, tx: &mut Tx) {
        self.console.saved_layout = None;
        let mut items = console::default_desktop_items();
        self.console.items = std::mem::take(&mut items);
        self.console.clear_slots();
        self.console.pinned_apps.clear();
        self.console.grid_size = console::GridSize::Medium;
        self.console.page = 0;
        self.console.next_item_id = self
            .console
            .items
            .iter()
            .map(|i| i.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .max(1);
        let target = [1440.0, 900.0];
        self.console.pending_window_size = Some(target);
        tx.resize_window_instant((target[0], target[1]));
        self.persist_console();
        self.dock.push_toast(
            ToastKind::Ok,
            ToastIcon::Check,
            "已恢复默认布局与窗口大小（1440×900）",
        );
    }

    /// 窗口几何回调入口：同步内容区尺寸，并记录 `observed_window` 供「保存布局」使用。
    pub fn on_window_geometry(&mut self, geometry: rune::WindowGeometry, _tx: &mut Tx) {
        let scale = geometry.scale_factor;
        if scale.is_finite() && scale > 0.0 {
            let width = geometry.physical_size.0 as f32 / scale as f32;
            let height = geometry.physical_size.1 as f32 / scale as f32;
            self.console_sync_window_geometry(width, height);
        }
    }

    /// 从窗口几何事件同步内容区大小；用于记录 `observed_window` 与清除 pending 目标。
    pub fn console_sync_window_geometry(&mut self, width: f32, height: f32) {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return;
        }
        self.console.observed_window.set([width, height]);
        if let Some(target) = self.console.pending_window_size {
            if (target[0] - width).abs() <= 2.0 && (target[1] - height).abs() <= 2.0 {
                self.console.pending_window_size = None;
            }
        }
    }

    pub fn console_open_background(&mut self) {
        self.console.background_open = true;
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.picker_open = false;
    }

    pub fn console_close_background(&mut self) {
        self.console.background_open = false;
    }

    pub fn set_grid_size(&mut self, size: console::GridSize) {
        if self.console.set_grid_size(size) {
            self.console.drag = None;
            self.console.folder_drag = None;
            self.console.resize = None;
            self.console.app_menu = None;
            self.console.desktop_menu = None;
            self.console.clamp_page();
            self.persist_console();
        }
    }

    pub fn set_folder_direct_icons(&mut self, on: bool) {
        if self.console.folder_direct_icons == on {
            return;
        }
        self.console.folder_direct_icons = on;
        if !on {
            self.console.folder_drag = None;
        }
        self.persist_console();
    }

    pub fn console_set_wallpaper_source(&mut self, source: WallpaperSource) {
        if self.console.wallpaper_source == source {
            return;
        }
        self.console.wallpaper_source = source;
        self.wallpaper.replace(None);
        self.persist_console();
    }

    pub fn console_set_wallpaper_brightness(&mut self, brightness: WallpaperBrightness) {
        if self.console.wallpaper_brightness == brightness {
            return;
        }
        self.console.wallpaper_brightness = brightness;
        self.persist_console();
    }

    /// 兼容旧接口：0 系统壁纸标准 / 1 系统壁纸通透 / 2 纯色 / 3 自定义图片。
    pub fn console_set_wallpaper_variant(&mut self, variant: u8) {
        match variant.min(3) {
            0 => {
                self.console_set_wallpaper_source(WallpaperSource::System);
                if self.console.wallpaper_brightness != WallpaperBrightness::Soft {
                    self.console_set_wallpaper_brightness(WallpaperBrightness::Standard);
                }
            }
            1 => {
                self.console_set_wallpaper_source(WallpaperSource::System);
                if self.console.wallpaper_brightness != WallpaperBrightness::Soft {
                    self.console_set_wallpaper_brightness(WallpaperBrightness::Clear);
                }
            }
            2 => self.console_set_wallpaper_source(WallpaperSource::Solid),
            _ => self.console_set_wallpaper_source(WallpaperSource::Custom),
        }
    }

    /// 旧版壁纸档位值（仅用于状态导出与兼容接口）。
    pub fn console_legacy_wallpaper_variant(&self) -> u8 {
        match self.console.wallpaper_source {
            WallpaperSource::Solid => 2,
            WallpaperSource::Custom => 3,
            WallpaperSource::System => {
                if self.console.wallpaper_brightness == WallpaperBrightness::Clear {
                    1
                } else {
                    0
                }
            }
        }
    }

    /// 兼容旧接口：柔和 true = Soft；false 仅从 Soft 回到 Standard，保留 Clear。
    pub fn console_set_wallpaper_soft(&mut self, soft: bool) {
        if soft {
            self.console_set_wallpaper_brightness(WallpaperBrightness::Soft);
        } else if self.console.wallpaper_brightness == WallpaperBrightness::Soft {
            self.console_set_wallpaper_brightness(WallpaperBrightness::Standard);
        }
    }

    pub fn console_set_custom_wallpaper(&mut self, path: Option<String>) {
        self.console.wallpaper_custom = path
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty());
        self.wallpaper.replace(None);
        self.persist_console();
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
        self.console.background_open = false;
        self.console.picker_open = false;
        self.console.menu_dismiss_item = None;
        self.console_widget_modal = None;
        self.console_set_edit_mode(true);
    }

    /// 关闭桌面空白处右键功能菜单。
    pub fn console_close_desktop_menu(&mut self) {
        self.console.desktop_menu = None;
    }

    /// 右键桌面（空白处 / 任意项）：由控制台根视图统一命中判断。
    /// 空白处打开桌面功能菜单（整理桌面 / 添加… / 更换背景…）；
    /// 命中 App / 文件夹 / 小组件打开对应操作菜单。
    pub fn console_desktop_secondary_press(&mut self, window_x: f32, window_y: f32, _tx: &mut Tx) {
        if self.console.edit_mode
            || self.console.picker_open
            || self.console.background_open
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
        if let Some(placed) = layout.hit_test(page, window_x, window_y, None) {
            // 右键菜单锚定在实际点击位置；高文件夹 / 小组件若按整体矩形定位会被顶到屏幕顶端。
            self.console.desktop_menu = None;
            self.console_open_item_menu(
                placed.item_id,
                Some([window_x, window_y, 0.0, 0.0]),
            );
            return;
        }
        // 底部 Dock 区域由 Dock 图标自己的次级按压处理；空白处不弹菜单，避免与 Dock 菜单抢事件。
        if window_y
            >= self.console.root_rect[1] + self.console.root_rect[3] - 100.0
        {
            self.console.desktop_menu = None;
            return;
        }
        self.console.app_menu = None;
        self.console.drag = None;
        self.console.resize = None;
        self.console.menu_dismiss_item = None;
        self.console.desktop_menu = Some([window_x, window_y]);
    }

    pub fn console_edit_exit(&mut self, _tx: &mut Tx) {
        if !self.console.edit_mode {
            return;
        }
        self.console_set_edit_mode(false);
    }

    /* ---------------- 桌面项拖拽 / 合并文件夹 / 调整大小 ---------------- */

    /// 让桌面对应页在水平 pager 中平滑滑到 `page`；可临时指向拖拽新建的预览页。
    pub fn console_glide_to_page(&mut self, page: usize, tx: &mut Tx) {
        self.console.page = page;
        let width = self.console.root_rect[2].max(360.0);
        tx.scroll_to_glide(
            "console-pager",
            page as f32 * width,
            0.0,
            rune::ScrollGlide::new()
                .spring(rune::Spring::new(0.34, 0.0))
                .pre_jump(false),
        );
    }

    /// 分页圆点等程序入口：夹到真实页数后带动画切换。
    pub fn console_go_page(&mut self, page: usize, tx: &mut Tx) {
        let page = page.min(self.console.page_count().saturating_sub(1));
        if self.console.page == page {
            return;
        }
        self.console_glide_to_page(page, tx);
    }

    pub(crate) fn console_dock_visible(&self) -> bool {
        self.console.desktop_session.show_dock() && !self.console.edit_mode
            && self
                .console
                .pinned_apps
                .iter()
                .chain(&self.console.desktop_session.running_ids)
                .any(|id| self.dock.app(id).is_some())
    }

    pub(crate) fn console_dock_drop_zone(&self) -> [f32; 4] {
        let [rx, ry, rw, rh] = self.console.root_rect;
        let bottom = ry + rh;
        if self.console_dock_visible() {
            [
                rx,
                bottom - console::DOCK_BAR_HEIGHT,
                rw,
                console::DOCK_BAR_HEIGHT,
            ]
        } else {
            let w = console::DOCK_DROP_STRIP_WIDTH.min((rw - 32.0).max(140.0));
            let h = console::DOCK_DROP_STRIP_HEIGHT;
            [
                rx + (rw - w) * 0.5,
                bottom - console::DOCK_DROP_STRIP_BOTTOM - h,
                w,
                h,
            ]
        }
    }

    pub(crate) fn console_dock_drop_hit(&self, pointer: [f32; 2]) -> bool {
        if self.console.edit_mode || !self.console.desktop_session.show_dock() {
            return false;
        }
        let [x, y, w, h] = self.console_dock_drop_zone();
        pointer[0] >= x - 8.0
            && pointer[0] <= x + w + 8.0
            && pointer[1] >= y - 4.0
            && pointer[1] <= y + h + 8.0
    }

    pub(crate) fn console_dock_drop_hover(&self) -> bool {
        self.console
            .drag
            .as_ref()
            .is_some_and(|drag| drag.active && drag.dock_target)
            || self
                .console
                .folder_drag
                .as_ref()
                .is_some_and(|fd| fd.dock_hover)
    }

    pub(crate) fn console_dock_dragging_app(&self) -> bool {
        if self.console.edit_mode || !self.console.desktop_session.show_dock() {
            return false;
        }
        if self.console.folder_drag.is_some() {
            return true;
        }
        self.console.drag.as_ref().is_some_and(|drag| {
            drag.active
                && self
                    .console
                    .item(drag.item_id)
                    .is_some_and(|item| matches!(item.kind, console::DeskItemKind::App { .. }))
        })
    }

    pub(crate) fn console_dock_scrollable(&self) -> bool {
        let count = crate::components::console::dock_ids(self).len();
        let avail = (self.console.root_rect[2] - 48.0).max(120.0);
        console::dock_layout(avail, count).max_scroll > 0.0
    }

    fn console_drag_edge_dir(&self, pointer: [f32; 2]) -> i8 {
        let [rx, ry, rw, rh] = self.console.root_rect;
        if rw <= 0.0 || rh <= 0.0 || pointer[1] < ry || pointer[1] > ry + rh {
            return 0;
        }
        if pointer[0] <= rx + console::DRAG_EDGE_ZONE {
            -1
        } else if pointer[0] >= rx + rw - console::DRAG_EDGE_ZONE {
            1
        } else {
            0
        }
    }

    fn console_drag_edge_can_flip(&self, dir: i8) -> bool {
        let Some(drag) = self.console.drag.as_ref() else {
            return false;
        };
        if !drag.active || dir == 0 {
            return false;
        }
        if dir > 0 {
            // 允许从最后一页继续向右进入一个新的空预览页，但不允许继续越过空页。
            drag.target_page < self.console.page_count()
                && drag.target_page + 1 < console::MAX_DESKTOP_PAGES
        } else {
            drag.target_page > 0
        }
    }

    fn console_drag_schedule_edge_wake(&self, tx: &mut Tx) {
        let Some(drag) = self.console.drag.as_ref() else {
            return;
        };
        if !drag.active || drag.edge_dir == 0 {
            return;
        }
        let Some(since) = drag.edge_since else {
            return;
        };
        if !self.console_drag_edge_can_flip(drag.edge_dir) {
            return;
        }
        let remaining =
            (since + console::DRAG_PAGE_DWELL - self.dock.clock).max(0.016);
        tx.wake_after(std::time::Duration::from_secs_f64(remaining.min(0.25)));
    }

    /// 指针在边缘热区停留超过阈值后翻到相邻页；翻页后本次贴边失效，离开热区再进入才重新计时。
    fn console_drag_step_edge_page(&mut self, tx: &mut Tx) -> bool {
        let Some(drag) = self.console.drag.as_ref() else {
            return false;
        };
        if !drag.active || drag.edge_dir == 0 {
            return false;
        }
        let Some(since) = drag.edge_since else {
            return false;
        };
        if self.dock.clock - since < console::DRAG_PAGE_DWELL {
            return false;
        }
        let dir = drag.edge_dir;
        if !self.console_drag_edge_can_flip(dir) {
            return false;
        }
        let target = drag.target_page;
        let next = if dir > 0 { target + 1 } else { target - 1 };
        self.console_glide_to_page(next, tx);
        if let Some(drag) = self.console.drag.as_mut() {
            drag.target_page = next;
            drag.edge_since = None;
        }
        self.refresh_console_drag_preview();
        true
    }

    /// 每帧推进拖拽贴边计时；即使指针不动，也能通过 `wake_after` 到点触发翻页。
    pub fn poll_console_drag_edge(&mut self, tx: &mut Tx) -> bool {
        let mut changed = self.console_drag_step_edge_page(tx);
        changed |= self.console_drag_step_shrink();
        self.console_drag_schedule_edge_wake(tx);
        self.console_drag_schedule_shrink_wake(tx);
        changed
    }

    /// 拖拽项允许的最小网格尺寸（与原地缩放下限一致，供缩小放置判定使用）。
    fn console_drag_min_size(&self, item: &DeskItem) -> (u8, u8) {
        if let Some(kind) = item.kind.widget_plugin() {
            return kind.min_size();
        }
        match &item.kind {
            DeskItemKind::Plugin { .. } => {
                let plugin_min = match &item.kind {
                    DeskItemKind::Plugin {
                        plugin_id,
                        widget_id,
                    } => self.widget_min_size(plugin_id, widget_id),
                    _ => None,
                };
                plugin_min.unwrap_or(console::PLUGIN_MIN_SIZE)
            }
            DeskItemKind::System => console::SYSTEM_MIN_SIZE,
            _ => (1, 1),
        }
    }

    /// 计算拖拽落点槽位：停留到点缩小后直接用缩小候选的槽位（尺寸与槽位同源）；
    /// 其余情况按原尺寸找最近空闲槽位（原有行为）。
    fn console_drag_resolve_slot(
        &self,
        layout: &DeskLayout,
        item: &DeskItem,
        target_page: usize,
        pointer: [f32; 2],
        grab_offset: [f32; 2],
        shrink_fit: Option<(u8, u8, console::GridSlot)>,
    ) -> Option<console::GridSlot> {
        if let Some((_, _, slot)) = shrink_fit {
            return Some(slot);
        }
        let left = pointer[0] - grab_offset[0];
        let top = pointer[1] - grab_offset[1];
        let (desired_col, desired_row) = console::desired_slot_for(
            &layout.metrics,
            layout.grid_x,
            layout.grid_y,
            item.w,
            item.h,
            left,
            top,
        );
        self.console.nearest_free_slot_for(
            layout,
            target_page,
            item.w,
            item.h,
            desired_col,
            desired_row,
            Some(item.id),
        )
    }

    /// 指针是否停在「原尺寸放不下、缩小后能放进该处」的区域。
    /// 返回缩小放置的候选 `Some((w, h, slot))`：尺寸与落点槽位存同一份，
    /// 调用方（预览 / 计时 / 松手）都从这里取，避免尺寸与槽位各存一份不同步。
    /// 能放下、或在合并 / Dock 目标上时返回 `None`。
    fn console_drag_shrink_candidate(
        &self,
        layout: &DeskLayout,
        item: &DeskItem,
        target_page: usize,
        pointer: [f32; 2],
        grab_offset: [f32; 2],
        merge_target: Option<u64>,
    ) -> Option<(u8, u8, console::GridSlot)> {
        if merge_target.is_some() {
            return None;
        }
        let left = pointer[0] - grab_offset[0];
        let top = pointer[1] - grab_offset[1];
        let (desired_col, desired_row) = console::desired_slot_for(
            &layout.metrics,
            layout.grid_x,
            layout.grid_y,
            item.w,
            item.h,
            left,
            top,
        );
        let desired = console::GridSlot {
            page: target_page,
            col: desired_col,
            row: desired_row,
        };
        if layout.slot_fits(desired, item.w as usize, item.h as usize, Some(item.id)) {
            return None;
        }
        let (min_w, min_h) = self.console_drag_min_size(item);
        layout.shrink_fit_slot(
            target_page,
            item.id,
            item.w,
            item.h,
            min_w,
            min_h,
            desired_col,
            desired_row,
        )
    }

    /// 指针所在位置连该组件的最小尺寸都放不下（用于“此处放不下”的提示）。
    fn console_drag_area_full(
        &self,
        layout: &DeskLayout,
        item: &DeskItem,
        target_page: usize,
        pointer: [f32; 2],
        grab_offset: [f32; 2],
    ) -> bool {
        let left = pointer[0] - grab_offset[0];
        let top = pointer[1] - grab_offset[1];
        let (desired_col, desired_row) = console::desired_slot_for(
            &layout.metrics,
            layout.grid_x,
            layout.grid_y,
            item.w,
            item.h,
            left,
            top,
        );
        let (min_w, min_h) = self.console_drag_min_size(item);
        layout
            .shrink_fit_slot(
                target_page,
                item.id,
                item.w,
                item.h,
                min_w,
                min_h,
                desired_col,
                desired_row,
            )
            .is_none()
    }

    fn refresh_console_drag_preview(&mut self) {
        let Some(drag) = self.console.drag.as_ref() else {
            return;
        };
        if !drag.active {
            return;
        }
        let item_id = drag.item_id;
        let pointer = drag.pointer;
        let grab_offset = drag.grab_offset;
        let target_page = drag.target_page;
        let shrink_applied = drag.shrink_applied;
        let shrink_fit = drag.shrink_fit;
        let Some(item) = self.console.item(item_id).cloned() else {
            return;
        };
        let layout = self.console.layout();
        let dock_target = matches!(item.kind, DeskItemKind::App { .. })
            && self.console_dock_drop_hit(pointer);
        // Dock 目标优先于缩小放置：命中 Dock 时清掉缩小停留状态。
        if dock_target {
            if let Some(drag) = self.console.drag.as_mut() {
                drag.shrink_since = None;
                drag.shrink_fit = None;
                drag.shrink_applied = false;
            }
        }
        let merge_target = self.console_drag_merge_target(pointer);
        // 停留到点后且仍在可缩小区域内才缩小落点；其余情况按原尺寸找最近空闲槽位。
        let active_fit = if shrink_applied && merge_target.is_none() {
            shrink_fit
        } else {
            None
        };
        let snap_slot = if dock_target || merge_target.is_some() {
            None
        } else {
            self.console_drag_resolve_slot(
                &layout,
                &item,
                target_page,
                pointer,
                grab_offset,
                active_fit,
            )
        };
        let shrink_full = !dock_target
            && merge_target.is_none()
            && !shrink_applied
            && self.console_drag_area_full(&layout, &item, target_page, pointer, grab_offset);
        if let Some(drag) = self.console.drag.as_mut() {
            drag.merge_target = merge_target;
            drag.snap_slot = snap_slot;
            drag.dock_target = dock_target;
            drag.shrink_full = shrink_full;
        }
    }

    pub fn console_begin_drag(&mut self, item_id: u64, pointer: [f32; 2], active: bool) {
        if self.console.item(item_id).is_none() {
            return;
        }
        // 拖动是明确手势：关闭可能残留的菜单/防误触状态，普通态和编辑态都允许直接拖。
        if self.console.menu_dismiss_item == Some(item_id) {
            self.console.menu_dismiss_item = None;
        }
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        // 先固化所有桌面项当前槽位：拖动期间其他项绝不自动整理。
        self.console.freeze_slots();
        let from_page = self
            .console
            .layout()
            .placed(item_id)
            .map(|p| p.page)
            .unwrap_or(0);
        let (ghost_size, grab_offset) = self.console_drag_geometry(item_id, pointer);
        self.console.drag = Some(DeskDrag {
            item_id,
            active,
            snapshot: self.console.items.clone(),
            pointer,
            merge_target: None,
            snap_slot: None,
            ghost_size,
            grab_offset,
            from_page,
            target_page: from_page,
            edge_dir: 0,
            edge_since: None,
            dock_target: false,
            shrink_since: None,
            shrink_anchor: pointer,
            shrink_fit: None,
            shrink_applied: false,
            shrink_full: false,
        });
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

    /// 拖动中只计算落点预览（最近空闲整数格 / 合并目标 / 边缘停留翻页），不重排任何桌面项；
    /// 松手时目标项吸附到网格槽位（可在另一页），其他项原位不动（不触发自动整理）。
    pub fn console_update_drag(&mut self, pointer: [f32; 2], tx: &mut Tx) {
        let Some(drag) = self.console.drag.as_ref() else {
            return;
        };
        if !drag.active {
            return;
        }
        if let Some(drag) = self.console.drag.as_mut() {
            drag.pointer = pointer;
        }
        let dragging_app = self
            .console
            .drag
            .as_ref()
            .and_then(|drag| self.console.item(drag.item_id))
            .is_some_and(|item| matches!(item.kind, console::DeskItemKind::App { .. }));
        let dir = if dragging_app && self.console_dock_drop_hit(pointer) {
            0
        } else {
            self.console_drag_edge_dir(pointer)
        };
        let now = self.dock.clock;
        if let Some(drag) = self.console.drag.as_mut() {
            if dir != drag.edge_dir {
                drag.edge_dir = dir;
                drag.edge_since = if dir != 0 { Some(now) } else { None };
            } else if dir == 0 {
                drag.edge_since = None;
            }
        }
        // 合并目标 / Dock 目标先算出来：它们优先于缩小放置（拖到 App 上是合并手势）。
        let merge_target = self.console_drag_merge_target(pointer);
        if let Some(drag) = self.console.drag.as_mut() {
            drag.merge_target = merge_target;
        }
        self.console_drag_update_shrink_timer(pointer, dir, merge_target);
        self.console_drag_step_edge_page(tx);
        self.console_drag_step_shrink();
        self.refresh_console_drag_preview();
        self.console_drag_schedule_edge_wake(tx);
        self.console_drag_schedule_shrink_wake(tx);
    }

    /// 当前指针是否落在可合并 / 可移入文件夹的目标上（仅起始页内）。
    fn console_drag_merge_target(&self, pointer: [f32; 2]) -> Option<u64> {
        let drag = self.console.drag.as_ref()?;
        if !drag.active {
            return None;
        }
        let item = self.console.item(drag.item_id)?;
        if !matches!(item.kind, DeskItemKind::App { .. }) {
            return None;
        }
        if drag.target_page != drag.from_page {
            return None;
        }
        if self.console_dock_drop_hit(pointer) {
            return None;
        }
        let layout = self.console.layout();
        let target = layout
            .hit_test(drag.target_page, pointer[0], pointer[1], Some(drag.item_id))
            .cloned()?;
        let target_kind = self
            .console
            .items
            .get(target.item_index)
            .map(|i| i.kind.clone())?;
        matches!(
            target_kind,
            DeskItemKind::App { .. } | DeskItemKind::Folder { .. }
        )
        .then_some(target.item_id)
    }

    /// 指针进入 / 停留 / 离开“原尺寸放不下、缩小后能放下”的区域时维护缩小停留计时。
    /// 边缘翻页热区内不启动缩小计时（翻页优先）；指针移动超过容差即重置计时并取消已缩小的落点预览。
    fn console_drag_update_shrink_timer(
        &mut self,
        pointer: [f32; 2],
        edge_dir: i8,
        merge_target: Option<u64>,
    ) {
        let Some(drag) = self.console.drag.as_ref() else {
            return;
        };
        if !drag.active {
            return;
        }
        let item_id = drag.item_id;
        let grab_offset = drag.grab_offset;
        let target_page = drag.target_page;
        let shrink_since = drag.shrink_since;
        let shrink_anchor = drag.shrink_anchor;
        let shrink_fit = drag.shrink_fit;
        let shrink_applied = drag.shrink_applied;
        let Some(item) = self.console.item(item_id).cloned() else {
            return;
        };
        let layout = self.console.layout();
        let now = self.dock.clock;
        let candidate = if edge_dir != 0 {
            None
        } else {
            self.console_drag_shrink_candidate(
                &layout,
                &item,
                target_page,
                pointer,
                grab_offset,
                merge_target,
            )
        };
        let moved = (pointer[0] - shrink_anchor[0]).abs() > console::DRAG_SHRINK_SLOP
            || (pointer[1] - shrink_anchor[1]).abs() > console::DRAG_SHRINK_SLOP;
        let same_target = shrink_fit == candidate && candidate.is_some();
        let (next_since, next_anchor, next_fit, next_applied) = match candidate {
            Some(fit) => {
                if shrink_applied && same_target {
                    // 已缩小且仍在同一可缩小区域内：保持缩小状态。
                    (shrink_since, shrink_anchor, Some(fit), true)
                } else if shrink_since.is_some() && same_target && !moved {
                    // 继续在同一处停留：保留计时。
                    (shrink_since, shrink_anchor, Some(fit), false)
                } else {
                    // 刚进入可缩小区域，或目标尺寸变化 / 移动超过容差：重新计时。
                    (Some(now), pointer, Some(fit), false)
                }
            }
            None => (None, pointer, None, false),
        };
        if let Some(drag) = self.console.drag.as_mut() {
            drag.shrink_since = next_since;
            drag.shrink_anchor = next_anchor;
            drag.shrink_fit = next_fit;
            drag.shrink_applied = next_applied;
        }
    }

    /// 缩小停留到点：仍在可缩小区域且已停够时间时，允许落点按缩小后尺寸显示。
    fn console_drag_step_shrink(&mut self) -> bool {
        let Some(drag) = self.console.drag.as_ref() else {
            return false;
        };
        if !drag.active || drag.shrink_applied {
            return false;
        }
        let Some(since) = drag.shrink_since else {
            return false;
        };
        if drag.shrink_fit.is_none() {
            return false;
        }
        let diff = self.dock.clock - since;
        if diff < console::DRAG_SHRINK_DWELL {
            return false;
        }

        if let Some(drag) = self.console.drag.as_mut() {
            drag.shrink_applied = true;
        }
        self.refresh_console_drag_preview();
        true
    }

    fn console_drag_schedule_shrink_wake(&self, tx: &mut Tx) {
        let Some(drag) = self.console.drag.as_ref() else {
            return;
        };
        if !drag.active || drag.shrink_applied || drag.shrink_fit.is_none() {
            return;
        }
        let Some(since) = drag.shrink_since else {
            return;
        };
        let remaining = (since + console::DRAG_SHRINK_DWELL - self.dock.clock).max(0.016);
        tx.wake_after(std::time::Duration::from_secs_f64(remaining.min(0.25)));
    }

    pub fn console_end_drag(&mut self, cancelled: bool, tx: &mut Tx) {
        self.console_end_drag_inner(cancelled, true, tx);
    }

    fn console_end_drag_inner(&mut self, cancelled: bool, persist: bool, tx: &mut Tx) {
        let Some(drag) = self.console.drag.take() else {
            return;
        };
        if !drag.active {
            return;
        }
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        if cancelled {
            self.console.items = drag.snapshot;
            let from = drag
                .from_page
                .min(self.console.page_count().saturating_sub(1));
            if drag.target_page != from {
                self.console_glide_to_page(from, tx);
            } else {
                self.console.page = from;
            }
            self.console.clamp_page();
            return;
        }
        let Some(source) = self.console.item(drag.item_id).cloned() else {
            self.console.items = drag.snapshot;
            return;
        };
        if drag.dock_target
            && let console::DeskItemKind::App { app_id } = &source.kind
        {
            let app_id = app_id.clone();
            if self.console_move_app_to_dock_state(&app_id) {
                self.console.clamp_page();
                if persist {
                    self.persist_console();
                }
                tx.scroll_into_view(format!("console-dock-{app_id}"));
            }
            return;
        }
        let mut changed = false;
        let mut landed_page = None;

        // 拖到其他 App / 文件夹上时保留合并与移入文件夹语义（仅起始页内）。
        if let Some(target_id) = drag.merge_target {
            if let Some(target) = self.console.item(target_id).cloned()
                && source.is_app()
            {
                if target.is_folder() {
                    changed = self.console.add_app_to_folder(target_id, drag.item_id);
                } else if target.is_app()
                    && self
                        .console
                        .merge_apps_to_folder(target_id, drag.item_id)
                        .is_some()
                {
                    changed = true;
                }
            }
            if !changed {
                self.console.items = drag.snapshot;
            } else {
                landed_page = Some(drag.from_page);
            }
        } else if let Some(slot) = drag.snap_slot {
            // 只把被拖项吸附到目标网格槽位；其他项槽位在拖动开始时已固化，保持原位。
            // 缩小停留到点后的落点按缩小后的尺寸放置（落点解析时已保证不小于最小尺寸且能放进该槽位）。
            let layout = self.console.layout();
            let shrink_size = if drag.shrink_applied {
                drag.shrink_fit.map(|(w, h, _)| (w, h))
            } else {
                None
            };
            changed = self
                .console
                .place_item_at_slot_with_size(&layout, drag.item_id, slot, shrink_size);
            if changed {
                landed_page = Some(slot.page);
            }
        }
        if changed {
            if drag.snap_slot.is_some() && self.console.item(drag.item_id).is_some() {
                let now = self.dock.clock;
                self.console_drop_snap = Some((drag.item_id, now + 0.12));
                self.console_drop_landing = Some(ConsoleDropLanding {
                    item_id: drag.item_id,
                    started_at: now,
                    released: false,
                });
                tx.wake_after(std::time::Duration::from_millis(16));
            }
            self.console.clamp_page();
            if let Some(page) = landed_page {
                let page = page.min(self.console.page_count().saturating_sub(1));
                if self.console.page != page {
                    self.console_glide_to_page(page, tx);
                } else {
                    self.console.page = page;
                }
            }
            if persist {
                self.persist_console();
            }
        } else {
            self.console.clamp_page();
        }
    }

    pub fn console_begin_resize(&mut self, item_id: u64, pointer: [f32; 2]) {
        let Some(item) = self.console.item(item_id).cloned() else {
            return;
        };
        // App 图标固定 1×1；普通态与编辑态都允许直接拖文件夹 / 小组件右下角缩放。
        if item.is_app() {
            return;
        }
        if self.console.menu_dismiss_item == Some(item_id) {
            self.console.menu_dismiss_item = None;
        }
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.folder_drag = None;
        let snapshot_items = self.console.items.clone();
        self.console.resize = Some(DeskResize {
            item_id,
            start_pointer: pointer,
            start_w: item.w,
            start_h: item.h,
            snapshot_item: item,
            snapshot_items,
            changed: false,
        });
    }

    pub fn console_update_resize(&mut self, pointer: [f32; 2]) {
        let Some(ctx) = self.console.resize.clone() else {
            return;
        };
        let layout = self.console.layout_for_items(&ctx.snapshot_items);
        let metrics = layout.metrics;
        let Some(origin) = layout.placed(ctx.item_id).cloned() else {
            return;
        };
        let pitch = (metrics.cell + metrics.gap).max(16.0);
        let dx = pointer[0] - ctx.start_pointer[0];
        let dy = pointer[1] - ctx.start_pointer[1];
        let d_w = (dx / pitch).round() as i32;
        let d_h = (dy / pitch).round() as i32;
        let Some(item_snapshot) = self.console.item(ctx.item_id).cloned() else {
            return;
        };
        let kind = item_snapshot.kind.clone();
        let plugin_min = match &kind {
            DeskItemKind::Plugin {
                plugin_id,
                widget_id,
            } => self.widget_min_size(plugin_id, widget_id),
            _ => None,
        };
        let max_w = metrics.cols.max(1) as u8;
        let max_h = metrics.rows.max(1) as u8;
        let (new_w, new_h) = match kind {
            DeskItemKind::App { .. } => (1, 1),
            DeskItemKind::Folder { .. } => {
                let w = (ctx.start_w as i32 + d_w).clamp(1, max_w as i32) as u8;
                let h = (ctx.start_h as i32 + d_h).clamp(1, max_h as i32) as u8;
                (w, h)
            }
            DeskItemKind::System | DeskItemKind::Plugin { .. } => {
                let (min_w, min_h) = match kind {
                    DeskItemKind::System => console::SYSTEM_MIN_SIZE,
                    DeskItemKind::Plugin { .. } => {
                        plugin_min.unwrap_or(console::PLUGIN_MIN_SIZE)
                    }
                    _ => (1, 1),
                };
                let min_w = min_w.min(max_w) as i32;
                let min_h = min_h.min(max_h) as i32;
                let w = (ctx.start_w as i32 + d_w).clamp(min_w, max_w as i32) as u8;
                let h = (ctx.start_h as i32 + d_h).clamp(min_h, max_h as i32) as u8;
                (w, h)
            }
        };
        // 缩小 / 放大都在当前槽位原地进行；新尺寸越界或压到其他项时保持上一个合法尺寸。
        let nw = new_w as usize;
        let nh = new_h as usize;
        let fits_bounds = origin.x + nw <= metrics.cols && origin.y + nh <= metrics.rows;
        let fits_others = layout.pages.get(origin.page).is_none_or(|entries| {
            entries.iter().all(|p| {
                if p.item_id == ctx.item_id {
                    return true;
                }
                origin.x + nw <= p.x
                    || p.x + p.w <= origin.x
                    || origin.y + nh <= p.y
                    || p.y + p.h <= origin.y
            })
        });
        if !fits_bounds || !fits_others {
            return;
        }
        let Some(item) = self.console.item_mut(ctx.item_id) else {
            return;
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
            return;
        }
        if ctx.changed {
            self.console.clamp_page();
            self.persist_console();
        }
    }

    /// Esc 统一处理：重命名 → 缩放 → 拖拽 → 背景面板 → 添加面板 → 文件夹面板 → 菜单 → 编辑态。
    pub fn console_escape(&mut self, tx: &mut Tx) -> bool {
        if self.console.dock_drag.is_some() { self.console_dock_drag_end(true); return true; }
        if self.console.rename_folder.is_some() {
            self.console.rename_folder = None;
            self.console.rename_error = None;
            return true;
        }
        if self.console.resize.is_some() {
            self.console_end_resize(true);
            return true;
        }
        if self.console.drag.as_ref().is_some_and(|d| d.active) {
            self.console_end_drag(true, tx);
            return true;
        }
        if self.console.drag.is_some() {
            self.console.drag = None;
        }
        if self.console.background_open {
            self.console.background_open = false;
            return true;
        }
        if self.console.picker_open {
            self.console_close_picker();
            return true;
        }
        if self.console.folder_panel.is_some() {
            self.console.folder_panel = None;
            self.console.folder_drag = None;
            return true;
        }
        if self.console_widget_modal.is_some() {
            self.console_widget_modal = None;
            return true;
        }
        if self.console.desktop_menu.is_some() {
            self.console.desktop_menu = None;
            return true;
        }
        if self.console.app_menu.is_some() {
            self.console_close_app_menu();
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
            self.console.folder_drag = None;
            self.console.app_menu = None;
            self.console.desktop_menu = None;
        }
    }

    pub fn console_close_folder_panel(&mut self, _tx: &mut Tx) {
        self.console.folder_panel = None;
        self.console.folder_drag = None;
    }

    /// 打开小组件 / 系统功能卡片的二级详情弹窗（宿主统一渲染，全部小组件共用）。
    pub fn console_open_widget_modal(&mut self, item_id: u64) {
        if self.console.edit_mode {
            return;
        }
        let valid = self.console.item(item_id).is_some_and(|item| {
            matches!(
                item.kind,
                DeskItemKind::Plugin { .. } | DeskItemKind::System
            )
        });
        if !valid {
            return;
        }
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.menu_dismiss_item = None;
        self.console_widget_modal = Some(item_id);
    }

    pub fn console_close_widget_modal(&mut self, _tx: &mut Tx) {
        self.console_widget_modal = None;
    }

    /// 从文件夹面板 / 桌面文件夹预览直接拖出 App 时的拖拽状态。
    pub fn console_dock_drag_begin(&mut self, app_id: String, pointer: [f32; 2], pitch: f32, desktop: bool) {
        if !self.console.pinned_apps.iter().any(|id| id == &app_id) {
            return;
        }
        self.console.app_menu = None;
        self.console.desktop_menu = None;
        self.console.menu_dismiss_item = None;
        self.console.dock_drag_suppress = None;
        self.console.dock_drag = Some(console::DockDrag {
            app_id,
            origin: pointer,
            pointer,
            active: false,
            pitch,
            desktop,
            preview: self.console.pinned_apps.clone(),
        });
    }

    pub fn console_dock_drag_update(&mut self, pointer: [f32; 2]) {
        let Some(mut drag) = self.console.dock_drag.clone() else {
            return;
        };
        let dx = pointer[0] - drag.origin[0];
        let dy = pointer[1] - drag.origin[1];
        drag.pointer = pointer;
        if !drag.active && dx * dx + dy * dy < 36.0 {
            self.console.dock_drag = Some(drag);
            return;
        }
        drag.active = true;
        drag.preview = self.console.pinned_apps.clone();
        if self.prefs.dock_reorder {
            let visible: Vec<_> = drag.preview.iter().enumerate()
                .filter(|(_, id)| self.dock.app(id).is_some()).map(|(i,_)| i).collect();
            if let Some(from) = visible.iter().position(|&i| drag.preview[i] == drag.app_id) {
                let delta = (dx / drag.pitch.max(1.0)).round() as isize;
                let to = from.saturating_add_signed(delta).min(visible.len()-1);
                let item = drag.preview.remove(visible[from]);
                drag.preview.insert(visible[to], item);
            }
        }
        self.console.dock_drag = Some(drag);
    }

    pub fn console_dock_drag_end(&mut self, cancelled: bool) {
        self.console.desktop_session.edge_pressed=false;
        let Some(drag) = self.console.dock_drag.take() else { return; };
        if !drag.active { return; }
        self.console.dock_drag_suppress = Some(drag.app_id);
        if cancelled || !self.prefs.dock_reorder || drag.preview == self.console.pinned_apps { return; }
        if drag.preview.len() != self.console.pinned_apps.len() || !drag.preview.iter().all(|id|self.console.is_pinned(id)) {return;}
        if let Err(reason) = self.console.commit_dock_order(drag.preview, |console|console.save_config()) {
            self.bar_error(reason.to_string());
        }
    }

    pub fn console_folder_drag_begin(&mut self, folder_id: u64, app_id: String, pointer: [f32; 2]) {
        let Some(item) = self.console.item(folder_id) else {
            return;
        };
        let DeskItemKind::Folder { apps, .. } = &item.kind else {
            return;
        };
        if !apps.iter().any(|a| a == &app_id) {
            return;
        }
        self.console.folder_drag = Some(console::FolderDrag {
            folder_id,
            app_id,
            pointer,
            snap_slot: None,
            dock_hover: false,
        });
    }

    pub fn console_folder_drag_update(&mut self, pointer: [f32; 2]) {
        if self.console.folder_drag.is_none() {
            return;
        }
        let layout = self.console.layout();
        let page = self
            .console
            .page
            .min(layout.pages.len().saturating_sub(1));
        let m = &layout.metrics;
        let pitch = (m.cell + m.gap).max(1.0);
        let left = pointer[0] - m.cell * 0.5;
        let top = pointer[1] - m.cell * 0.5;
        let desired_col = ((left - layout.grid_x) / pitch)
            .round()
            .clamp(0.0, m.cols.saturating_sub(1) as f32) as usize;
        let desired_row = ((top - layout.grid_y) / pitch)
            .round()
            .clamp(0.0, m.rows.saturating_sub(1) as f32) as usize;
        let dock_hover = self.console_dock_drop_hit(pointer);
        let snap = if dock_hover {
            None
        } else {
            self.console.nearest_free_slot_for(
                &layout,
                page,
                1,
                1,
                desired_col,
                desired_row,
                None,
            )
        };
        if let Some(fd) = self.console.folder_drag.as_mut() {
            fd.pointer = pointer;
            fd.snap_slot = snap;
            fd.dock_hover = dock_hover;
        }
    }

    pub fn console_folder_drag_end(&mut self, cancelled: bool) {
        let Some(fd) = self.console.folder_drag.take() else {
            return;
        };
        if cancelled {
            return;
        }
        if fd.dock_hover {
            if self.console_move_app_to_dock_state(&fd.app_id) {
                self.console.clamp_page();
                self.console.folder_panel = None;
                self.persist_console();
            }
            return;
        }
        let Some(slot) = fd.snap_slot else {
            return;
        };
        let before: std::collections::HashSet<u64> =
            self.console.items.iter().map(|i| i.id).collect();
        if !self.console.remove_app_from_folder(fd.folder_id, &fd.app_id) {
            return;
        }
        let Some(new_id) = self
            .console
            .items
            .iter()
            .find(|i| {
                matches!(&i.kind, DeskItemKind::App { app_id } if app_id == &fd.app_id)
                    && !before.contains(&i.id)
            })
            .map(|i| i.id)
        else {
            return;
        };
        let layout = self.console.layout();
        let _ = self.console.place_item_at_slot(&layout, new_id, slot);
        self.console.page = slot.page.min(self.console.page_count().saturating_sub(1));
        self.console.clamp_page();
        self.console.folder_panel = None;
        self.persist_console();
    }

    pub fn console_open_folder_rename(&mut self, folder_id: u64) {
        let Some(folder) = self.console.item(folder_id).filter(|i| i.is_folder()) else {
            return;
        };
        let name = folder.title();
        self.console.rename_folder = Some(folder_id);
        self.console.rename_input = TextEdit::new(name);
        self.console.rename_error = None;
        self.console.app_menu = None;
        self.console.desktop_menu = None;
    }

    pub fn console_close_folder_rename(&mut self, _tx: &mut Tx) {
        self.console.rename_folder = None;
        self.console.rename_error = None;
    }

    pub fn console_save_folder_rename(&mut self, _tx: &mut Tx) {
        let Some(folder_id) = self.console.rename_folder else {
            return;
        };
        let name = self.console.rename_input.text.trim().to_string();
        if name.is_empty() {
            self.console.rename_error = Some("文件夹名称不能为空".into());
            return;
        }
        let Some(folder) = self.console.item(folder_id).filter(|i| i.is_folder()) else {
            self.console_close_folder_rename(_tx);
            return;
        };
        if folder.title() == name {
            self.console_close_folder_rename(_tx);
            return;
        }
        if self.console.rename_folder(folder_id, &name) {
            self.console.rename_folder = None;
            self.console.rename_error = None;
            self.persist_console();
        }
    }

    /* ---------------- 小组件 / 系统功能卡 / 固定 / 笔记 / 音乐 ---------------- */

    pub fn console_add_widget(&mut self, kind: WidgetKind) {
        self.console.add_widget(kind);
        self.console.clamp_page();
        self.persist_console();
        self.console_close_picker();
    }

    pub fn console_add_system(&mut self) {
        if self.console.add_system().is_some() {
            self.console.clamp_page();
            self.persist_console();
        }
        self.console_close_picker();
    }

    pub fn console_toggle_desktop_app(&mut self, app_id: &str) {
        if self.console.app_on_desktop(app_id) {
            self.console_delete_app_from_desktop(app_id);
        } else {
            self.console_add_app_to_desktop(app_id);
        }
    }

    pub fn console_add_music(&mut self, paths: Vec<PathBuf>) {
        let added = self.console.music_add_paths(&paths);
        if added == 0 {
            return;
        }
        match self.console.save_playlist() {
            Ok(()) => {
                self.console.music_error = None;
            }
            Err(e) => {
                self.console.music_error = Some(format!("保存播放列表失败：{e}"));
            }
        }
    }

    fn report_music_result(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.console.music_error = None;
            }
            Err(e) => {
                // 播放错误在音乐组件状态栏内联展示。
                self.console.music_error = Some(e);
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
            self.console.music_error = Some(format!("保存播放列表失败：{e}"));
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

    pub fn poll_console(&mut self, tx: &mut Tx) -> bool {
        let mut changed = self.console.poll_music();
        if self
            .console
            .undo
            .as_ref()
            .is_some_and(|u| self.dock.clock >= u.expires_at)
        {
            self.console.undo = None;
            changed = true;
        }
        if let Some(landing) = self.console_drop_landing {
            let now = self.dock.clock;
            // 起始帧（略缩小 / 半透明）先落一帧，下一帧再切到回弹目标，避免一开始就出现反向缩小的动画。
            if !landing.released && now >= landing.started_at + 0.004 {
                if let Some(state) = self.console_drop_landing.as_mut() {
                    state.released = true;
                }
                // 轮询提交默认按瞬时处理；这里显式要求动画，落位回弹才能逐帧播放。
                tx.animated();
                changed = true;
            }
            if now >= landing.started_at + 0.30 {
                self.console_drop_landing = None;
                if self
                    .console_drop_snap
                    .is_some_and(|(item_id, _)| item_id == landing.item_id)
                {
                    self.console_drop_snap = None;
                }
                changed = true;
            }
        }
        if let Some(anim) = &self.layout_tidy {
            let now = self.dock.clock;
            if now >= anim.until {
                self.layout_tidy = None;
                // 录制场景：整理动画播完后恢复「应用后」的槽位（动画期间保持旧的 before 布局以便搬运中）。
                if let Some(slots) = self.deferred_tidy_applied_slots.take() {
                    self.console.slots = slots;
                }
                changed = true;
            } else {
                let wait = (anim.until - now).max(0.016);
                tx.wake_after(std::time::Duration::from_secs_f64(wait.min(60.0)));
            }
        }
        changed
    }

    /// 桌面落位收尾动效是否尚未结束（用于安排下一帧轮询）。
    pub fn console_drop_feedback_pending(&self) -> bool {
        self.console_drop_landing.is_some()
    }

    /* ---------------- 系统媒体（SMTC 桥接） ---------------- */

    fn media_session_visible(&self) -> bool {
        self.page == Page::Console
            && self.detail_app.as_deref().is_none_or(|id| self.dock.app(id).is_none())
            && self.console.has_kind(WidgetKind::MediaSession)
    }

    /// 轮询系统媒体会话；仅当控制台桌面上放有「系统媒体」组件时启动/读取。
    pub fn poll_media_session(&mut self) -> bool {
        if !self.media_session_visible() {
            return false;
        }
        self.media_session.poll()
    }

    /// 「系统媒体」组件可见且媒体状态可能变化时，安排下一次轮询唤醒。
    pub fn media_session_next_wake(&self) -> Option<std::time::Duration> {
        if !self.media_session_visible() {
            return None;
        }
        let snap = self.media_session.snapshot();
        if !snap.initialized {
            Some(std::time::Duration::from_millis(150))
        } else if snap.has_session && snap.state == appdock_media::MediaPlaybackState::Playing {
            Some(std::time::Duration::from_millis(500))
        } else {
            Some(std::time::Duration::from_secs(1))
        }
    }

    /// 当前系统媒体快照（供组件渲染）。
    pub fn media_snapshot(&self) -> appdock_media::MediaSnapshot {
        self.media_session.snapshot().clone()
    }

    /// 当前系统媒体封面解码后的 Rune 像素纹理。
    pub fn media_thumbnail_pixels(&self) -> Option<Pixels> {
        self.media_session.thumbnail_pixels().cloned()
    }

    pub fn media_toggle_play_pause(&mut self) {
        self.media_session.send(appdock_media::MediaCommand::TogglePlayPause);
    }

    pub fn media_next(&mut self) {
        self.media_session.send(appdock_media::MediaCommand::Next);
    }

    pub fn media_previous(&mut self) {
        self.media_session.send(appdock_media::MediaCommand::Previous);
    }

    /* ---------------- 本地项目（devctl） ---------------- */

    fn devctl_visible(&self) -> bool {
        self.page == Page::Console
            && self.detail_app.as_deref().is_none_or(|id| self.dock.app(id).is_none())
            && self.console.has_kind(WidgetKind::DevProjects)
    }

    pub fn poll_devctl(&mut self, now: f64) -> bool {
        let visible = self.devctl_visible();
        self.devctl.poll(now, visible)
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
            self.devctl.action_error = Some(format!("找不到项目 {name}"));
            return;
        };
        let Some(url) = project.url.clone() else {
            self.devctl.action_error = Some(format!("{name} 没有配置端口或 URL"));
            return;
        };
        if let Err(e) = appdock_core::actions::open_url(&url) {
            // 外部打开 URL 失败保留错误提示，便于立即重试或复制地址。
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

    /// 插件组件是否声明隐藏宿主默认标题栏（由插件自行渲染可编辑标题）。
    pub fn widget_hide_header(&self, plugin_id: &str, widget_id: &str) -> bool {
        if WidgetKind::from_plugin(plugin_id, widget_id).is_some() {
            return false;
        }
        self.plugins
            .enabled_widget_def(plugin_id, widget_id)
            .is_some_and(|def| def.hide_header)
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
        self.page == Page::Plugin
            && self.detail_app.is_none()
            && self.detail_modal.is_none()
            && self.active_external_plugin_page().is_some()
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
                PluginActivityEvent::ActionFailed {
                    plugin_id,
                    plugin_name,
                    action,
                    error,
                } => {
                    changed |= self.notify(
                        Notice::error(
                            ActivitySource::plugin(&plugin_id, &plugin_name, false),
                            format!("插件操作失败：{plugin_name}"),
                            format!("{plugin_name} 操作失败：{error}"),
                            format!("操作：{action}\n错误：{error}"),
                        )
                        .key(format!("plugin-action-error-{plugin_id}-{action}")),
                    );
                }
                PluginActivityEvent::PreinstallFinished {
                    plugin_id,
                    plugin_name,
                    error,
                } => {
                    let draft = match error {
                        Some(err) => NewMessage::new(
                            ActivitySource::host("插件管理"),
                            ActivityLevel::Error,
                            format!("预安装插件失败：{plugin_id}"),
                            err,
                        )
                        .key(format!("plugin-preinstall-{plugin_id}")),
                        None => NewMessage::new(
                            ActivitySource::host("插件管理"),
                            ActivityLevel::Success,
                            format!("已预安装插件 {plugin_name}"),
                            format!("已按内置预安装列表从官方插件仓库安装 {plugin_id}"),
                        )
                        .key(format!("plugin-preinstall-{plugin_id}")),
                    };
                    changed |= self.activity.post_message(draft);
                }
            }
        }
        changed
    }

    pub fn poll_plugins(&mut self, now: f64) -> bool {
        let mut changed = self.sync_plugin_theme();
        changed |= self.sync_activity_storage_error();
        changed |= crate::components::console::widgets::poll_markdown_images();
        let visible = self.plugins_visible();
        let (polled_changed, toasts) = self.plugins.poll_messages();
        if polled_changed && self.clamp_console_plugin_sizes() {
            self.persist_console();
        }
        changed |= polled_changed;
        let events = self.plugins.drain_activity_events();
        changed |= self.apply_plugin_activity_events(events);
        for (kind, icon, text) in toasts {
            self.dock.push_toast(kind, icon, text);
        }
        let instances = self.plugin_instances();
        let ids: Vec<u64> = instances.iter().map(|(id, _, _)| *id).collect();
        self.plugins.retain_items(&ids);
        for (item_id, plugin_id, widget_id) in &instances {
            if self
                .plugins
                .ensure_render(*item_id, plugin_id, widget_id, now, visible)
            {
                changed = true;
            }
        }
        let active_page = if self.plugin_page_visible() {
            self.active_plugin_page.clone()
        } else {
            None
        };
        if let Some((plugin_id, page_id)) = active_page.as_ref() {
            if self
                .plugins
                .page_ensure_render(plugin_id, page_id, now, true)
            {
                changed = true;
            }
            if self.plugins.page_pending_visible(plugin_id, page_id, now) {
                changed = true;
            }
        }
        let page_pair = active_page
            .as_ref()
            .map(|(plugin_id, page_id)| (plugin_id.as_str(), page_id.as_str()));
        if self
            .plugins
            .flush_input_changes(now, &instances, page_pair)
        {
            changed = true;
        }
        changed
    }

    pub fn plugins_next_wake(&self, now: f64) -> Option<f64> {
        let mut wait: Option<f64> = None;
        let instances = self.plugin_instances();
        if self.plugins_visible() {
            wait = self.plugins.next_wake(now, &instances, true);
        }
        let page_pair = if self.plugin_page_visible() {
            self.active_plugin_page
                .as_ref()
                .map(|(plugin_id, page_id)| (plugin_id.as_str(), page_id.as_str()))
        } else {
            None
        };
        if let Some((plugin_id, page_id)) = page_pair
            && let Some(delta) = self
                .plugins
                .page_next_wake(plugin_id, page_id, now, true)
        {
            wait = Some(wait.map_or(delta, |cur: f64| cur.min(delta)));
        }
        if let Some(delta) = self
            .plugins
            .pending_input_next_wake(now, &instances, page_pair)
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
        self.console_close_picker();
        let now = self.dock.clock;
        self.plugins
            .force_render(item_id, plugin_id, widget_id, now);
    }

    pub fn plugin_input_changed(
        &mut self,
        target: &crate::components::console::widgets::PluginTarget,
        input_key: &str,
        action: String,
        args: Value,
        delay_ms: u32,
    ) {
        let instance = match target {
            crate::components::console::widgets::PluginTarget::Widget(item_id) => {
                crate::plugins::PluginInstanceKey::Widget(*item_id)
            }
            crate::components::console::widgets::PluginTarget::Page { plugin_id, page_id } => {
                crate::plugins::PluginInstanceKey::Page(crate::plugins::page_key(plugin_id, page_id))
            }
        };
        let now = self.dock.clock;
        self.plugins
            .schedule_input_change(instance, input_key, action, args, now, delay_ms);
    }

    pub fn plugin_widget_action(&mut self, item_id: u64, action: String, args: serde_json::Value) {
        self.plugin_select_open = None;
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
            Ok(()) => {
                self.resolve_notification(&format!("plugin-set-enabled-{plugin_id}"));
            }
            Err(e) => {
                let _ = self.notify(
                    Notice::error(
                        ActivitySource::host("插件管理"),
                        format!("设置插件状态失败：{plugin_id}"),
                        "设置插件状态失败，详情见活动中心",
                        e,
                    )
                    .key(format!("plugin-set-enabled-{plugin_id}")),
                );
            }
        }
    }

    pub fn plugin_reload(&mut self) {
        self.plugins.reload();
        self.repair_plugin_sources();
        self.report_plugin_load_errors(true);
        if self.clamp_console_plugin_sizes() {
            self.persist_console();
        }
    }

    /// 将已安装插件清单加载错误汇总到统一通知（列表只保留「加载失败」状态）。
    fn report_plugin_load_errors(&mut self, toast: bool) -> bool {
        let errors: Vec<String> = self
            .plugins
            .plugins
            .iter()
            .filter_map(|info| {
                info.error.as_ref().map(|err| {
                    format!(
                        "{}（{}）：{err}",
                        info.display_name(),
                        info.dir.display()
                    )
                })
            })
            .collect();
        if errors.is_empty() {
            return self.resolve_notification("plugin-load-errors");
        }
        let count = errors.len();
        self.notify(
            Notice::error(
                ActivitySource::host("插件管理"),
                format!("{count} 个插件加载失败"),
                "部分已安装插件加载失败，详情见活动中心",
                errors.join("\n"),
            )
            .key("plugin-load-errors")
            .toast(toast),
        )
    }

    pub fn plugin_open_dir(&mut self) {
        let dir = PluginState::plugins_dir();
        self.plugin_open_dir_at(&dir);
    }

    /// 打开指定插件的安装目录（插件详情页「打开目录」使用）。
    pub fn plugin_open_dir_at(&mut self, dir: &Path) {
        if let Err(e) = std::fs::create_dir_all(dir) {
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

    /// 弹出目录选择器，选中后把目录字符串填入添加插件来源框并立即扫描。
    pub fn plugin_pick_add_source_dir(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "选择本地插件目录".into(),
            ..rune::FileDialogOptions::new()
        };
        tx.open_folder(
            options,
            |s: &mut AppState, result, _tx| match result {
                Ok(Some(path)) => s.market.queue_add_source(&path.display().to_string()),
                Ok(None) => {}
                Err(e) => s.dock.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Folder,
                    format!("无法打开目录选择器：{e}"),
                ),
            },
        );
    }

    /// 无头场景 / 诊断用：同步渲染控制台里的插件组件与当前插件页面。
    /// 后台预热外部插件页面（不阻塞主线程）：应用启动后调用，首次打开 Git 等页面可立即显示。
    pub fn prefetch_plugin_pages(&mut self, now: f64) {
        self.plugins.prefetch_enabled_pages(now);
    }

    pub fn prime_plugins_blocking(&mut self, now: f64) {
        for (item_id, plugin_id, widget_id) in self.plugin_instances() {
            self.plugins
                .prime_render_blocking(item_id, &plugin_id, &widget_id, now);
        }
        if self.plugin_page_visible()
            && let Some((plugin_id, page_id)) = self.active_plugin_page.clone()
        {
            self.plugins
                .prime_page_render_blocking(&plugin_id, &page_id, now);
        }
    }

    /* ---------------- 插件市场 / GitHub 安装 ---------------- */

    pub fn poll_market(&mut self) -> bool {
        let (mut changed, effects) = self.market.poll_messages();
        if let Some(error) = self.market.add_input_error.take() {
            changed |= self.notify(
                Notice::error(
                    ActivitySource::host("插件管理"),
                    "插件来源无效",
                    "插件来源无效，详情见活动中心",
                    error,
                )
                .key("plugin-add-source-input-error"),
            );
        }
        if let Some(error) = self.market.add_history_error.take() {
            changed |= self.notify(
                Notice::error(
                    ActivitySource::host("插件管理"),
                    "扫描记录读写失败",
                    "扫描记录读写失败，详情见活动中心",
                    error,
                )
                .key("plugin-add-source-history-error"),
            );
        }
        for effect in effects {
            match effect {
                MarketEffect::Installed { source, manifest } => {
                    let id = manifest.id.clone();
                    self.plugins.reload();
                    if self.clamp_console_plugin_sizes() {
                        self.persist_console();
                    }
                    if let Err(e) = self.plugins.record_source(&id, &source, &manifest) {
                        changed |= self.notify(
                            Notice::error(
                                ActivitySource::host("插件管理"),
                                format!("插件 {} 来源记录保存失败", manifest.name),
                                "插件已安装，但保存来源记录失败，详情见活动中心",
                                e,
                            )
                            .key(format!("plugin-source-save-{id}")),
                        );
                    }
                    changed |= self.notify(
                        Notice::success(
                            ActivitySource::host("插件管理"),
                            format!("已安装插件 {}", manifest.name),
                            format!("已安装插件 {}", manifest.name),
                        )
                        .detail(format!("版本 v{}", manifest.version))
                        .key(format!("plugin-installed-{id}"))
                        .toast(false)
                        .activity(true),
                    );
                }
                MarketEffect::InstallFailed { error } => {
                    // 具体失败原因在插件市场安装区已内联展示，同时保留活动中心完整记录。
                    changed |= self.notify(
                        Notice::error(
                            ActivitySource::host("插件管理"),
                            "插件安装失败",
                            "插件安装失败，详情见插件市场与活动中心",
                            error,
                        )
                        .key("plugin-install-result"),
                    );
                }
                MarketEffect::UpdateCheckFailed { plugin_id, error } => {
                    changed |= self.notify(
                        Notice::error(
                            ActivitySource::host("插件管理"),
                            format!("检查插件 {plugin_id} 更新失败"),
                            format!("检查插件 {plugin_id} 更新失败，详情见活动中心"),
                            error,
                        )
                        .key(format!("plugin-update-check-{plugin_id}"))
                        .toast(false)
                        .action(ActivityAction::new(
                            "打开插件设置",
                            ActivityActionKind::OpenSettings,
                        )),
                    );
                }
                MarketEffect::UpdateAvailable { plugin_id, version } => {
                    changed |= self.notify(
                        Notice::info(
                            ActivitySource::host("插件管理"),
                            format!("发现插件 {plugin_id} 新版本"),
                            format!("发现插件 {plugin_id} 新版本"),
                        )
                        .detail(format!("版本 v{version} 已打开安装预览。"))
                        .key(format!("plugin-update-check-{plugin_id}"))
                        .toast(false)
                        .activity(true),
                    );
                }
                MarketEffect::UpdateUpToDate { plugin_id, version } => {
                    changed |= self.notify(
                        Notice::success(
                            ActivitySource::host("插件管理"),
                            format!("插件 {plugin_id} 已是最新版"),
                            format!("插件 {plugin_id} 已是最新版"),
                        )
                        .detail(format!("当前版本 v{version}。"))
                        .key(format!("plugin-update-check-{plugin_id}"))
                        .toast(false)
                        .activity(true),
                    );
                }
                MarketEffect::PendingInstalled { target, manifest } => {
                    let id = manifest.id.clone();
                    self.plugins.reload();
                    if self.clamp_console_plugin_sizes() {
                        self.persist_console();
                    }
                    match target {
                        PendingInstallTarget::GitHub { source } => {
                            if let Err(e) = self.plugins.record_source(&id, &source, &manifest) {
                                changed |= self.notify(
                                    Notice::error(
                                        ActivitySource::host("插件管理"),
                                        format!("插件 {} 来源记录保存失败", manifest.name),
                                        "插件已添加，但保存来源记录失败，详情见活动中心",
                                        e,
                                    )
                                    .key(format!("plugin-source-save-{id}")),
                                );
                            }
                        }
                        PendingInstallTarget::Local { .. } => {
                            if let Err(e) = self.plugins.mark_local_installed(&id) {
                                changed |= self.notify(
                                    Notice::error(
                                        ActivitySource::host("插件管理"),
                                        format!("插件 {} 本地来源记录保存失败", manifest.name),
                                        "插件已添加，但保存本地来源记录失败，详情见活动中心",
                                        e,
                                    )
                                    .key(format!("plugin-source-save-{id}")),
                                );
                            }
                        }
                    }
                    changed |= self.notify(
                        Notice::success(
                            ActivitySource::host("插件管理"),
                            format!("已添加插件 {}", manifest.name),
                            format!("已添加插件 {}", manifest.name),
                        )
                        .detail(format!("版本 v{}", manifest.version))
                        .key(format!("plugin-installed-{id}"))
                        .toast(false)
                        .activity(true),
                    );
                }
                MarketEffect::PendingInstallFailed { error } => {
                    changed |= self.notify(
                        Notice::error(
                            ActivitySource::host("插件管理"),
                            "插件添加失败",
                            "添加插件失败，详情见活动中心",
                            error,
                        )
                        .key("plugin-install-result"),
                    );
                }
                MarketEffect::SourceScanFailed { source, error } => {
                    changed |= self.notify(
                        Notice::error(
                            ActivitySource::host("插件管理"),
                            format!("插件来源扫描失败：{source}"),
                            "插件来源扫描失败，详情见活动中心",
                            format!("来源：{source}\n{error}"),
                        )
                        .key(format!("plugin-add-source-scan-error-{source}")),
                    );
                }
                MarketEffect::SourceScanWarnings { source, errors } => {
                    changed |= self.notify(
                        Notice::error(
                            ActivitySource::host("插件管理"),
                            format!("插件来源部分加载失败：{source}"),
                            "部分插件无法加载，详情见活动中心",
                            format!("来源：{source}\n{}", errors.join("\n")),
                        )
                        .key(format!("plugin-add-source-scan-warnings-{source}")),
                    );
                }
            }
        }
        if changed && self.market.index_loaded {
            let entries = self.market.index_entries.clone();
            if let Err(e) = self.plugins.repair_sources_from_entries(&entries) {
                changed |= self.notify(
                    Notice::error(
                        ActivitySource::host("插件管理"),
                        "补全插件来源记录失败",
                        "补全插件来源记录失败，详情见活动中心",
                        e,
                    )
                    .key("plugin-source-repair"),
                );
            }
        }
        changed
    }

    fn select_first_plugin_if_none(&mut self) {
        if self.market.detail_dir.is_none()
            && let Some(dir) = self.plugins.plugins.first().map(|info| info.dir.clone())
        {
            self.market.open_detail(dir);
        }
    }

    /// 从添加页返回插件列表，并尽量保持右侧详情可见。
    pub fn plugin_market_show_list(&mut self) {
        self.market.switch_tab(MarketTab::Installed);
        self.select_first_plugin_if_none();
    }

    pub fn plugin_market_open(&mut self, tab: MarketTab) {
        self.close_all_overlays();
        self.repair_plugin_sources();
        self.report_plugin_load_errors(false);
        self.market.open_dialog(tab);
        if self.market.tab == MarketTab::Installed {
            self.select_first_plugin_if_none();
        }
    }

    pub fn close_plugin_market(&mut self, _tx: &mut Tx) {
        self.market.close();
    }

    pub fn plugin_market_fetch_repo(&mut self) {
        self.market.fetch_repo_input();
    }

    pub fn plugin_market_install(&mut self) {
        self.market.install_preview();
    }

    pub fn plugin_check_update(&mut self, plugin_id: &str) {
        let Some(source) = self.plugins.source_as_github(plugin_id) else {
            let _ = self.notify(
                Notice::warning(
                    ActivitySource::host("插件管理"),
                    "无法检查插件更新",
                    "该插件没有记录 GitHub 来源，无法检查更新",
                    "该插件没有记录 GitHub 来源，无法检查更新",
                )
                .activity(false),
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
            let _ = self.notify(
                Notice::warning(
                    ActivitySource::host("插件管理"),
                    "无法检查插件更新",
                    format!("找不到插件 {plugin_id}"),
                    format!("找不到插件 {plugin_id}"),
                )
                .activity(false),
            );
            return;
        };
        let Some(manifest) = info.manifest else {
            let _ = self.notify(
                Notice::warning(
                    ActivitySource::host("插件管理"),
                    "无法检查插件更新",
                    "插件清单无效，无法检查更新",
                    "插件清单无效，无法检查更新",
                )
                .activity(false),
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
                self.market.close_detail();
                self.select_first_plugin_if_none();
                self.market.preview = None;
                let _ = self.notify(
                    Notice::success(
                        ActivitySource::host("插件管理"),
                        format!("已卸载插件 {plugin_id}"),
                        format!("已卸载插件 {plugin_id}"),
                    )
                    .detail("插件目录与来源记录已移除。")
                    .key(format!("plugin-uninstall-{plugin_id}"))
                    .toast(false)
                    .activity(true),
                );
            }
            Err(e) => {
                self.market.confirm_uninstall = None;
                let _ = self.notify(
                    Notice::error(
                        ActivitySource::host("插件管理"),
                        format!("卸载插件失败：{plugin_id}"),
                        "卸载插件失败，详情见活动中心",
                        e,
                    )
                    .key(format!("plugin-uninstall-{plugin_id}")),
                );
            }
        }
    }
}


impl AppState {
    /* ---------------- AI 接入（本地 MCP Server + OpenCode 配置） ---------------- */

    pub fn assistant_toggle(&mut self) {
        if self.assistant.open {
            self.assistant.open = false;
        } else {
            self.assistant_open();
        }
    }

    pub fn assistant_open(&mut self) {
        self.assistant.mascot_hovering = false;
        self.nav_menu_open = false;
        self.activity_open = false;
        self.settings_open = false;
        self.market.close();
        self.dock.close_drawer();
        self.assistant.open = true;
        self.assistant.auto_load_last_if_needed();
    }

    /// 关闭助手面板（不中断正在进行的请求；若有挂起权限请求则按拒绝处理）。
    pub fn assistant_close(&mut self) {
        self.assistant.open = false;
        self.assistant.model_menu_open = false;
        self.assistant.settings_open = false;
        self.assistant.history_open = false;
        self.assistant_choose_permission(None);
    }

    /// 打开/收起小坞专属设置面板，同时收起历史与模型菜单。
    pub fn assistant_toggle_settings(&mut self) {
        self.assistant.settings_open = !self.assistant.settings_open;
        if self.assistant.settings_open {
            self.assistant.model_menu_open = false;
            self.assistant.history_open = false;
        }
    }

    pub fn assistant_refresh_models(&mut self) {
        self.assistant.refresh_models();
    }

    pub fn assistant_toggle_history(&mut self) {
        if self.assistant.busy {
            self.assistant.error = Some("当前有请求正在进行，请先停止或等待完成后再切换历史会话".into());
            return;
        }
        self.assistant.history_open = !self.assistant.history_open;
        self.assistant.model_menu_open = false;
        self.assistant.settings_open = false;
        if self.assistant.history_open {
            self.assistant.refresh_sessions();
        }
    }

    pub fn assistant_refresh_sessions(&mut self) {
        self.assistant.refresh_sessions();
    }

    pub fn assistant_open_session(&mut self, session_id: String) {
        self.assistant.load_session(session_id);
    }

    /* ---------------- 小坞面板：自由拖动 ---------------- */

    fn assistant_panel_viewport(&self) -> crate::theme::Viewport {
        let vp = self.assistant.panel_viewport.get();
        crate::theme::Viewport::new(vp[0], vp[1])
    }

    pub fn assistant_panel_drag_start(&mut self, pointer: [f32; 2]) {
        let viewport = self.assistant_panel_viewport();
        let size = assistant::panel_size(viewport, self.assistant.panel_size);
        let original_pos = self.assistant.panel_pos;
        let pos = original_pos
            .map(|p| assistant::clamp_panel_pos(viewport, size, p))
            .unwrap_or_else(|| assistant::panel_center_pos(viewport, size));
        self.assistant.panel_live_offset.set([0.0, 0.0]);
        self.assistant.panel_drag = Some(assistant::PanelDrag {
            start_pointer: pointer,
            start_pos: pos,
            current_pos: pos,
            original_pos,
        });
    }

    pub fn assistant_panel_drag_move(&mut self, pointer: [f32; 2]) {
        let Some(drag) = self.assistant.panel_drag.clone() else {
            return;
        };
        let viewport = self.assistant_panel_viewport();
        let size = assistant::panel_size(viewport, self.assistant.panel_size);
        let dx = pointer[0] - drag.start_pointer[0];
        let dy = pointer[1] - drag.start_pointer[1];
        let pos = assistant::clamp_panel_pos(
            viewport,
            size,
            [drag.start_pos[0] + dx, drag.start_pos[1] + dy],
        );
        if let Some(drag) = self.assistant.panel_drag.as_mut() {
            drag.current_pos = pos;
        }
        self.assistant.panel_live_offset.set([
            pos[0] - drag.start_pos[0],
            pos[1] - drag.start_pos[1],
        ]);
    }

    pub fn assistant_panel_drag_end(&mut self, cancelled: bool) {
        let Some(drag) = self.assistant.panel_drag.take() else {
            return;
        };
        self.assistant.panel_live_offset.set([0.0, 0.0]);
        if cancelled {
            self.assistant.panel_pos = drag.original_pos;
        } else {
            self.assistant.panel_pos = Some(drag.current_pos);
            let viewport = self.assistant_panel_viewport();
            let size = assistant::panel_size(viewport, self.assistant.panel_size);
            assistant::save_panel_layout(drag.current_pos, size);
        }
    }

    pub fn assistant_panel_resize_start(&mut self, pointer: [f32; 2]) {
        let viewport = self.assistant_panel_viewport();
        let size = assistant::panel_size(viewport, self.assistant.panel_size);
        let original_pos = self.assistant.panel_pos;
        let original_size = self.assistant.panel_size;
        let pos = original_pos
            .map(|p| assistant::clamp_panel_pos(viewport, size, p))
            .unwrap_or_else(|| assistant::panel_center_pos(viewport, size));
        // 固定当前左上角：拖动右下角缩放时面板不应因居中基准变化而移动。
        self.assistant.panel_pos = Some(pos);
        self.assistant.panel_live_w.set(size[0]);
        self.assistant.panel_live_h.set(size[1]);
        self.assistant.panel_resize = Some(assistant::PanelResize {
            start_pointer: pointer,
            start_size: size,
            current_size: size,
            pos,
            original_size,
            original_pos,
        });
    }

    pub fn assistant_panel_resize_move(&mut self, pointer: [f32; 2]) {
        let Some(resize) = self.assistant.panel_resize.clone() else {
            return;
        };
        let viewport = self.assistant_panel_viewport();
        let dx = pointer[0] - resize.start_pointer[0];
        let dy = pointer[1] - resize.start_pointer[1];
        let size = assistant::clamp_panel_size_at(
            viewport,
            resize.pos,
            [resize.start_size[0] + dx, resize.start_size[1] + dy],
        );
        if let Some(resize) = self.assistant.panel_resize.as_mut() {
            resize.current_size = size;
        }
        self.assistant.panel_live_w.set(size[0]);
        self.assistant.panel_live_h.set(size[1]);
    }

    pub fn assistant_panel_resize_end(&mut self, cancelled: bool) {
        let Some(resize) = self.assistant.panel_resize.take() else {
            return;
        };
        let viewport = self.assistant_panel_viewport();
        if cancelled {
            self.assistant.panel_size = resize.original_size;
            self.assistant.panel_pos = resize.original_pos;
            let size = assistant::panel_size(viewport, resize.original_size);
            self.assistant.panel_live_w.set(size[0]);
            self.assistant.panel_live_h.set(size[1]);
        } else {
            let size = assistant::clamp_panel_size_at(viewport, resize.pos, resize.current_size);
            let pos = assistant::clamp_panel_pos(viewport, size, resize.pos);
            self.assistant.panel_size = Some(size);
            self.assistant.panel_pos = Some(pos);
            self.assistant.panel_live_w.set(size[0]);
            self.assistant.panel_live_h.set(size[1]);
            assistant::save_panel_layout(pos, size);
        }
    }

    /* ---------------- 小坞右下角形象：拖拽 / 靠边隐藏 ---------------- */

    pub fn mascot_drag_start(&mut self, pointer: [f32; 2]) {
        self.assistant.mascot_dragged = false;
        self.assistant.mascot_drag = Some(assistant::MascotDrag {
            start_pointer: pointer,
            start_right: self.assistant.mascot_right,
            start_bottom: self.assistant.mascot_bottom,
        });
    }

    pub fn mascot_drag_move(&mut self, pointer: [f32; 2]) {
        let Some(drag) = self.assistant.mascot_drag.clone() else {
            return;
        };
        let dx = pointer[0] - drag.start_pointer[0];
        let dy = pointer[1] - drag.start_pointer[1];
        if !self.assistant.mascot_dragged && dx.abs() < 3.0 && dy.abs() < 3.0 {
            return;
        }
        self.assistant.mascot_dragged = true;
        let root = self.console.root_rect;
        let win_w = if root[2] > 240.0 { root[2] } else { 1440.0 };
        let win_h = if root[1] + root[3] > 240.0 {
            root[1] + root[3]
        } else {
            900.0
        };
        self.assistant.mascot_right =
            (drag.start_right - dx).clamp(0.0, (win_w - 90.0).max(0.0));
        self.assistant.mascot_bottom =
            (drag.start_bottom - dy).clamp(0.0, (win_h - 140.0).max(0.0));
        self.assistant.mascot_docked = false;
        self.assistant.mascot_peek = false;
        self.assistant.mascot_hover_armed = true;
        self.assistant.mascot_tilt = if dx > 5.0 {
            -0.035
        } else if dx < -5.0 {
            0.035
        } else {
            0.0
        };
    }

    pub fn mascot_drag_end(&mut self, cancelled: bool) {
        let Some(_) = self.assistant.mascot_drag.take() else {
            return;
        };
        if cancelled {
            return;
        }
        self.assistant.mascot_tilt = 0.0;
        if self.assistant.mascot_dragged {
            // 贴近右边缘（72px 内）松手即自动贴边收起成小图标。
            if self.assistant.mascot_right <= 72.0 {
                self.assistant.mascot_docked = true;
                self.assistant.mascot_right = 0.0;
                self.assistant.mascot_peek = false;
                self.assistant.mascot_hover_armed = false;
            } else {
                self.assistant.mascot_docked = false;
                self.assistant.mascot_peek = false;
            }
            assistant::save_mascot_layout(
                self.assistant.mascot_right,
                self.assistant.mascot_bottom,
                self.assistant.mascot_docked,
            );
        }
    }

    /// 贴边收起态 / 展开态的悬停处理：收起后需先移出再悬停才展开，避免松手瞬间又弹开。
    pub fn mascot_hover(&mut self, inside: bool) {
        self.assistant.mascot_hovering = inside;
        if !self.assistant.mascot_docked || self.assistant.mascot_dragged {
            return;
        }
        if inside {
            if self.assistant.mascot_hover_armed && !self.assistant.mascot_peek {
                self.assistant.mascot_peek = true;
                self.assistant.mascot_hover_armed = false;
            }
        } else {
            self.assistant.mascot_peek = false;
            self.assistant.mascot_hover_armed = true;
        }
    }

    pub fn assistant_submit(&mut self) {
        if !self.assistant.busy && !self.assistant.input.text.trim().is_empty() {
            self.ai_turn_snapshot =
                Some((self.console.items.clone(), self.console.slots.clone()));
            self.ai_turn_undo_registered = false;
        }
        self.assistant.submit();
    }

    pub fn assistant_stop(&mut self) {
        self.assistant.stop();
        self.ai_turn_snapshot = None;
        self.ai_turn_undo_registered = false;
    }

    pub fn assistant_new_session(&mut self) {
        self.assistant.new_session();
        self.ai_turn_snapshot = None;
        self.ai_turn_undo_registered = false;
    }

    pub fn assistant_toggle_model_menu(&mut self) {
        self.assistant.model_menu_open = !self.assistant.model_menu_open;
        if self.assistant.model_menu_open {
            self.assistant.history_open = false;
            self.assistant.settings_open = false;
            self.assistant.refresh_models();
        }
    }

    /// 设置内置助手模型；空字符串表示跟随 OpenCode 默认。
    pub fn assistant_set_model(&mut self, model: String) {
        let model = model.trim().to_string();
        self.prefs.assistant_model = model.clone();
        self.save_prefs();
        self.assistant.model = if model.is_empty() {
            assistant::opencode_default_model()
        } else {
            Some(model)
        };
        self.assistant.model_menu_open = false;
    }

    pub fn assistant_choose_permission(&mut self, option_id: Option<String>) {
        self.assistant.choose_permission(option_id);
    }

    /// 处理内置助手的 ACP 事件流。
    pub fn poll_assistant(&mut self) -> bool {
        use assistant::{AssistantEvent, AssistantMessage, AssistantPermission, AssistantRole};
        let mut finished_error = false;
        let events = self.assistant.drain_events();
        if events.is_empty() {
            return false;
        }
        for ev in events {
            match ev {
                AssistantEvent::SessionId(id) => {
                    self.assistant.session_id = Some(id.clone());
                    assistant::save_session_id(&id);
                }
                AssistantEvent::Model(model) => {
                    self.assistant.model = Some(model);
                }
                AssistantEvent::Models(models) => {
                    self.assistant.models = models;
                    self.assistant.models_loading = false;
                }
                AssistantEvent::Sessions(sessions) => {
                    self.assistant.sessions = sessions;
                    self.assistant.sessions_loading = false;
                }
                AssistantEvent::HistoryLoaded {
                    session_id,
                    messages,
                    model,
                } => {
                    self.assistant.loading_history = false;
                    self.assistant.session_id = Some(session_id.clone());
                    self.assistant.messages = messages;
                    self.assistant.error = None;
                    self.assistant.auto_loaded = true;
                    if model.is_some() {
                        self.assistant.model = model;
                    }
                    assistant::save_session_id(&session_id);
                }
                AssistantEvent::TextDelta(delta) => {
                    if let Some(last) = self.assistant.messages.last_mut()
                        && last.role == AssistantRole::Assistant
                    {
                        last.text.push_str(&delta);
                    } else {
                        self.assistant.messages.push(AssistantMessage {
                            role: AssistantRole::Assistant,
                            text: delta,
                        });
                    }
                }
                AssistantEvent::ToolCall(label) => {
                    self.assistant.messages.push(AssistantMessage {
                        role: AssistantRole::Tool,
                        text: label,
                    });
                }
                AssistantEvent::Permission {
                    title,
                    options,
                    reply,
                } => {
                    if let Some(old) = self.assistant.permission.take()
                        && let Some(old_reply) = old.reply
                    {
                        let _ = old_reply.send(None);
                    }
                    self.assistant.permission = Some(AssistantPermission {
                        title,
                        options,
                        reply: Some(reply),
                    });
                }
                AssistantEvent::Finished => {
                    self.assistant.busy = false;
                    self.assistant.permission = None;
                    self.ai_turn_snapshot = None;
                    self.ai_turn_undo_registered = false;
                    if let Ok(mut slot) = self.assistant.child.lock()
                        && let Some(mut child) = slot.take()
                    {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
                AssistantEvent::Error(err) => {
                    self.assistant.busy = false;
                    self.assistant.loading_history = false;
                    self.assistant.sessions_loading = false;
                    self.assistant.models_loading = false;
                    self.assistant.error = Some(err);
                    self.ai_turn_snapshot = None;
                    self.ai_turn_undo_registered = false;
                    finished_error = true;
                    if let Some(perm) = self.assistant.permission.take()
                        && let Some(reply) = perm.reply
                    {
                        let _ = reply.send(None);
                    }
                    if let Ok(mut slot) = self.assistant.child.lock()
                        && let Some(mut child) = slot.take()
                    {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
            }
        }
        let _ = finished_error;
        true
    }

    pub fn set_ai_enabled(&mut self, on: bool) {
        self.prefs.ai_enabled = on;
        self.ai.set_enabled(on);
        self.save_prefs();
    }

    pub fn ai_link_opencode(&mut self) {
        let Some(url) = self.ai.url.clone() else {
            self.ai.status_message =
                Some("本地 MCP 服务尚未启动（无头模式或端口启动失败），无法接入 OpenCode".into());
            return;
        };
        let token = self.ai.token.clone();
        match ai::link_opencode(&url, &token) {
            Ok(msg) => self.ai.status_message = Some(msg),
            Err(err) => self.ai.status_message = Some(err),
        }
    }

    pub fn ai_unlink_opencode(&mut self) {
        match ai::unlink_opencode() {
            Ok(msg) => self.ai.status_message = Some(msg),
            Err(err) => self.ai.status_message = Some(err),
        }
    }

    pub fn ai_refresh_opencode_status(&mut self) {
        self.ai.status_message = Some(if self.ai.linked_opencode() {
            "OpenCode 配置中已存在 AppDock 接入项".into()
        } else {
            "OpenCode 配置中尚未接入 AppDock".into()
        });
    }

    /// 当前生效的 MCP 全局权限策略（来自设置页）。
    pub fn ai_permission_mode(&self) -> ai::McpPermissionMode {
        self.prefs.mcp_permission_mode
    }

    /// 设置页：切换 MCP 全局权限策略并持久化。
    pub fn set_mcp_permission_mode(&mut self, mode: ai::McpPermissionMode) {
        self.prefs.mcp_permission_mode = mode;
        self.save_prefs();
    }

    /// 设置页：设置/清除某个工具的覆盖（`Some("direct"|"confirm")` 或 `None` = 跟随全局）。
    pub fn set_mcp_tool_override(&mut self, tool: &str, value: Option<&str>) {
        let tool = tool.trim();
        if tool.is_empty() {
            return;
        }
        match value.map(str::trim) {
            Some(v @ ("direct" | "confirm")) => {
                self.prefs.mcp_tool_overrides.insert(tool.to_string(), v.to_string());
            }
            _ => {
                self.prefs.mcp_tool_overrides.remove(tool);
            }
        }
        self.save_prefs();
    }

    /// 某工具在当前策略与覆盖下的生效结果；`args` 用于处理按参数才需要确认的工具（如 apply_console_order 的 dry_run）。
    pub fn ai_tool_effective_permission(&self, name: &str, args: &Value) -> ai::EffectivePermission {
        let default_permission = if name == "apply_console_order" {
            let dry_run = args.get("dry_run").and_then(Value::as_bool).unwrap_or(true);
            if dry_run {
                ai::ToolPermission::ReadOnly
            } else {
                ai::ToolPermission::DirectHigh
            }
        } else if let Some((plugin_id, tool_name)) = self.plugins.mcp_tool_target(name) {
            let read_only = self.plugins.enabled_mcp_tools().iter().any(|(m, t)| {
                m.id == plugin_id && t.name == tool_name && t.read_only
            });
            if read_only {
                ai::ToolPermission::ReadOnly
            } else {
                ai::ToolPermission::DirectLow
            }
        } else {
            ai::builtin_tool_permission(name)
        };
        let raw = self.prefs.mcp_tool_overrides.get(name).map(String::as_str);
        ai::resolve_effective(name, default_permission, self.ai_permission_mode(), raw)
    }

    /// 是否无需确认直接执行（只读或生效权限为 Direct）。
    pub fn ai_is_direct(&self, name: &str, args: &Value) -> bool {
        self.ai_tool_effective_permission(name, args) == ai::EffectivePermission::Direct
    }

    /// 需要确认却直接调用了：返回给调用方的明确原因（应改用 plan_* + confirm_plan 或由用户在设置里放开）。
    fn ai_confirm_required_reason(&self, name: &str, args: &Value) -> Option<String> {
        match self.ai_tool_effective_permission(name, args) {
            ai::EffectivePermission::Direct => None,
            ai::EffectivePermission::Confirm => Some(format!(
                "工具「{name}」当前需要用户确认（MCP 权限策略：{}）；请改用对应的 plan_* 工具生成计划，或在 AppDock 设置 → AI 接入 → MCP 工具权限总览中调整",
                self.ai_permission_mode().label()
            )),
        }
    }

    /// 全权模式下对 plan_* / confirm_plan 直接执行而不弹确认。
    fn ai_execute_full_mode(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "confirm_plan" => {
                let plan_id = args
                    .get("plan_id")
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "缺少 plan_id".to_string())?;
                let Some(plan) = self.ai_plans.iter().find(|p| p.id == plan_id).cloned() else {
                    return Err("找不到该计划（可能已过期或已被使用）；请重新生成计划".into());
                };
                if plan.expires_at <= self.dock.clock {
                    self.ai_plans.retain(|p| p.id != plan_id);
                    return Err("该计划已过期，请重新生成计划".into());
                }
                if matches!(plan.kind, ai::AiPlanKind::Uninstall { .. }) && self.dock.modal_app.is_some() {
                    return Err("AppDock 当前有未处理的卸载确认窗口，请先处理".into());
                }
                self.ai_plans.retain(|p| p.id != plan_id);
                self.ai_layout_preview = None;
                self.ai_execute_plan(&plan, true);
                Ok(json!({
                    "status": "executed",
                    "plan_id": plan_id,
                    "title": plan.title,
                    "note": "全权负责模式：计划已自动执行（未弹确认），可在 AppDock 撤销并已记录活动。"
                }))
            }
            other => {
                let plan = self.ai_execute_tool(other, args)?;
                // plan_* 返回的是 plan 对象：在全权模式下立即执行并返回 executed 结果
                let plan_id = plan.get("plan_id").and_then(Value::as_str).unwrap_or("").to_string();
                if plan_id.is_empty() {
                    return Ok(plan);
                }
                let Some(p) = self.ai_plans.iter().find(|p| p.id == plan_id).cloned() else {
                    return Ok(plan);
                };
                self.ai_plans.retain(|p| p.id != plan_id);
                self.ai_layout_preview = None;
                self.ai_execute_plan(&p, true);
                Ok(json!({
                    "status": "executed",
                    "plan_id": plan_id,
                    "title": p.title,
                    "actions": p.lines,
                    "note": "全权负责模式：计划已自动执行（未弹确认），可在 AppDock 撤销并已记录活动。"
                }))
            }
        }
    }

    /// 主线程轮询本地 MCP 请求并执行领域工具（由宿主 poll 调用）。
    pub fn poll_ai(&mut self) -> bool {
        let mut changed = false;
        // 过期计划清理：等待确认中的计划过期则一并取消弹窗。
        let now = self.dock.clock;
        let expired_confirm = self.ai_confirm.as_ref().is_some_and(|id| {
            !self
                .ai_plans
                .iter()
                .any(|p| &p.id == id && p.expires_at > now)
        });
        if expired_confirm {
            self.ai_confirm = None;
            changed = true;
        }
        let before = self.ai_plans.len();
        self.ai_plans.retain(|p| p.expires_at > now);
        if self.ai_plans.len() != before {
            changed = true;
        }
        let requests = self.ai.drain_requests();
        if requests.is_empty() {
            return changed;
        }
        for req in requests {
            let before_items = self.console.items.clone();
            let before_slots = self.console.slots.clone();
            let mode = self.ai_permission_mode();
            let confirm_required = self.ai_confirm_required_reason(&req.name, &req.arguments);
            let result = if confirm_required.is_some() && mode == ai::McpPermissionMode::Full {
                // 全权负责：需要确认的工具在策略里自动确认直接执行
                self.ai_execute_full_mode(&req.name, &req.arguments)
            } else if let Some(blocked) = confirm_required {
                Err(blocked)
            } else {
                self.ai_execute_tool(&req.name, &req.arguments)
            };
            // 同一轮 AI 提问内的多次桌面修改合并为一条撤销记录，一次撤回到该轮开始前。
            if let Some(undo) = &self.console.undo
                && (undo.items != before_items || undo.slots != before_slots)
                && let Some((items, slots)) = self.ai_turn_snapshot.clone()
                && !self.ai_turn_undo_registered
            {
                self.ai_turn_undo_registered = true;
                self.console.undo = Some(ConsoleUndo {
                    label: "撤销本轮 AI 操作".into(),
                    items,
                    slots,
                    expires_at: self.dock.clock + 20.0,
                });
            }
            let _ = req.reply.send(result);
        }
        true
    }

    /// 当前等待 AppDock 原生确认的 AI 计划。
    pub fn ai_pending_plan(&self) -> Option<&ai::AiPlan> {
        let id = self.ai_confirm.as_ref()?;
        self.ai_plans.iter().find(|p| &p.id == id)
    }

    /// 是否显示无遮罩的内联确认条（排序预览或可撤销的桌面计划）。
    pub fn ai_inline_confirm_bar_visible(&self) -> bool {
        self.ai_pending_plan().is_some_and(|p| p.diff.is_some())
            || (self.ai_confirm.is_none()
                && self
                    .ai_layout_preview
                    .as_ref()
                    .is_some_and(|p| p.diff.is_some()))
    }

    /// 用户在原生确认框点击「确认执行」。
    pub fn ai_confirm_plan(&mut self) {
        let Some(id) = self.ai_confirm.take() else {
            return;
        };
        let Some(plan) = self.ai_plans.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        self.ai_plans.retain(|p| p.id != id);
        self.ai_execute_plan(&plan, false);
    }

    /// 执行一份已确认的计划；`auto` 为 true 表示在全权模式下未经用户确认自动执行。
    fn ai_execute_plan(&mut self, plan: &ai::AiPlan, auto: bool) {
        if auto {
            self.ai_record_activity(
                &format!("auto-plan-{}", plan.id),
                "全权负责：自动执行 AI 计划",
                format!("{}（未弹确认，可撤销）", plan.title),
            );
        }
        match &plan.kind {
            ai::AiPlanKind::Update { winget_ids } => {
                let mut started = Vec::new();
                for winget_id in winget_ids {
                    let exists = self
                        .dock
                        .update_entries()
                        .iter()
                        .any(|u| &u.winget_id == winget_id);
                    if exists {
                        self.dock.start_update(winget_id);
                        started.push(winget_id.clone());
                    }
                }
                self.ai_record_activity(
                    "confirm-updates",
                    "OpenCode 更新计划已确认",
                    format!("{}：开始执行 {} 项更新", plan.title, started.len()),
                );
            }
            ai::AiPlanKind::Uninstall { app_id } => {
                self.dock.modal_app = Some(app_id.clone());
                self.dock.confirm_uninstall();
                self.ai_record_activity(
                    "confirm-uninstall",
                    "OpenCode 卸载计划已确认",
                    plan.title.clone(),
                );
            }
            ai::AiPlanKind::StopApp { app_id } => {
                self.dock.stop_app(app_id);
                self.ai_record_activity(
                    "confirm-stop",
                    "OpenCode 结束运行计划已确认",
                    plan.title.clone(),
                );
            }
            ai::AiPlanKind::InstallPlugin { source, manifest } => match source {
                ai::AiPluginSource::Local { dir } => {
                    match appdock_core::github::install_local_plugin(
                        dir,
                        &PluginState::plugins_dir(),
                        Some(manifest),
                    ) {
                        Ok(installed) => {
                            self.plugins.reload();
                            if self.clamp_console_plugin_sizes() {
                                self.persist_console();
                            }
                            if let Err(e) =
                                self.plugins.mark_local_installed(&installed.id)
                            {
                                let _ = self.notify(
                                    Notice::error(
                                        ActivitySource::host("插件管理"),
                                        format!("插件 {} 本地来源记录保存失败", installed.name),
                                        "插件已添加，但保存本地来源记录失败，详情见活动中心",
                                        e,
                                    )
                                    .key(format!("plugin-source-save-{}", installed.id)),
                                );
                            }
                            let _ = self.notify(
                                Notice::success(
                                    ActivitySource::host("插件管理"),
                                    format!("已添加插件 {}", installed.name),
                                    format!("已添加插件 {}", installed.name),
                                )
                                .detail(format!(
                                    "版本 v{} · 来源：本地",
                                    installed.version
                                ))
                                .key(format!("plugin-installed-{}", installed.id))
                                .toast(false)
                                .activity(true),
                            );
                        }
                        Err(e) => {
                            let _ = self.notify(
                                Notice::error(
                                    ActivitySource::host("插件管理"),
                                    "插件安装失败",
                                    "插件安装失败，详情见活动中心",
                                    e,
                                )
                                .key("plugin-install-result"),
                            );
                        }
                    }
                }
                ai::AiPluginSource::GitHub { source } => {
                    if let Err(e) =
                        self.market.start_direct_install(source.clone(), manifest.clone())
                    {
                        let _ = self.notify(
                            Notice::error(
                                ActivitySource::host("插件管理"),
                                "插件安装失败",
                                "插件安装失败，详情见活动中心",
                                e,
                            )
                            .key("plugin-install-result"),
                        );
                    }
                }
            },
            ai::AiPlanKind::UpdatePlugin {
                plugin_id: _,
                source,
                manifest,
            } => {
                if let Err(e) =
                    self.market.start_direct_install(source.clone(), manifest.clone())
                {
                    let _ = self.notify(
                        Notice::error(
                            ActivitySource::host("插件管理"),
                            "插件更新失败",
                            "插件更新失败，详情见活动中心",
                            e,
                        )
                        .key("plugin-install-result"),
                    );
                }
            }
            ai::AiPlanKind::UninstallPlugin { plugin_id } => {
                self.plugin_uninstall(plugin_id);
            }
            ai::AiPlanKind::ConsoleOrder {
                order,
                page,
                allow_cross_page,
                lock_items,
            } => {
                match self.ai_apply_console_order(
                    &order,
                    *page,
                    *allow_cross_page,
                    &lock_items,
                ) {
                    Ok((changed, _)) => {
                        self.ai_record_activity(
                            "confirm-console-order",
                            "已确认桌面排序",
                            if changed {
                                "可在 AppDock 撤销条按本轮撤销"
                            } else {
                                "当前布局与计划一致，无需更改"
                            },
                        );
                    }
                    Err(err) => {
                        self.ai_record_activity("confirm-console-order-error", "应用桌面排序失败", err);
                    }
                }
                self.ai_layout_preview = None;
            }
            ai::AiPlanKind::MergeAppsToFolder { app_ids, name } => {
                match self.ai_apply_merge_apps(&app_ids, name.as_deref()) {
                    Ok(folder_id) => {
                        self.ai_record_activity(
                            "confirm-merge-apps",
                            "已确认合并桌面应用",
                            format!("新文件夹 item_id={folder_id}，可撤销"),
                        );
                    }
                    Err(err) => {
                        self.ai_record_activity("confirm-merge-apps-error", "合并桌面应用失败", err);
                    }
                }
                self.ai_layout_preview = None;
            }
            ai::AiPlanKind::AddWidget { target } => {
                match self.ai_apply_add_widget(target) {
                    Ok(item_id) => {
                        self.ai_record_activity(
                            "confirm-add-widget",
                            "已确认添加桌面组件",
                            format!("{}（item_id={item_id}），可撤销", target.title()),
                        );
                    }
                    Err(err) => {
                        self.ai_record_activity("confirm-add-widget-error", "添加桌面组件失败", err);
                    }
                }
                self.ai_layout_preview = None;
            }
        }
    }

    /// 用户在原生确认框点击「取消」（或按 Esc）。
    pub fn ai_cancel_confirm(&mut self) {
        let Some(id) = self.ai_confirm.take() else {
            return;
        };
        let plan = self.ai_plans.iter().find(|p| p.id == id);
        let title = plan.map(|p| p.title.clone()).unwrap_or_else(|| id.clone());
        if plan.is_some_and(|p| p.diff.is_some()) {
            self.ai_layout_preview = None;
        }
        self.ai_plans.retain(|p| p.id != id);
        self.ai_record_activity(
            "reject-plan",
            "已拒绝 OpenCode 请求",
            format!("{title} · 未执行任何更改"),
        );
    }

    fn ai_new_plan(
        &mut self,
        kind: ai::AiPlanKind,
        title: String,
        summary: String,
        lines: Vec<String>,
        risks: Vec<String>,
    ) -> Value {
        self.ai_plan_seq = self.ai_plan_seq.saturating_add(1);
        let id = format!("plan-{}", self.ai_plan_seq);
        let now = self.dock.clock;
        let expires_at = now + 600.0;
        self.ai_plans.push(ai::AiPlan {
            id: id.clone(),
            kind,
            title: title.clone(),
            summary: summary.clone(),
            lines: lines.clone(),
            risks: risks.clone(),
            diff: None,
            created_at: now,
            expires_at,
        });
        let inline = self.ai_plans.last().is_some_and(|p| {
            matches!(
                p.kind,
                ai::AiPlanKind::ConsoleOrder { .. }
                    | ai::AiPlanKind::MergeAppsToFolder { .. }
                    | ai::AiPlanKind::AddWidget { .. }
            )
        });
        json!({
            "plan_id": id,
            "status": "awaiting_confirmation",
            "title": title,
            "summary": summary,
            "actions": lines,
            "risks": risks,
            "expires_in_seconds": 600,
            "next_step": if inline {
                "调用 confirm_plan 提交本计划；届时会在 AppDock 桌面顶部显示内联确认条，由用户点「应用」或「取消」后才执行。"
            } else {
                "调用 confirm_plan 提交本计划；届时会在 AppDock 弹出原生确认框，由用户确认或取消后才执行。"
            }
        })
    }

    fn ai_record_activity(&mut self, key: &str, title: impl Into<String>, body: impl Into<String>) {
        let draft = NewMessage::new(
            ActivitySource::host("OpenCode"),
            ActivityLevel::Info,
            title,
            body,
        )
        .key(format!("ai-opencode-{key}"));
        let _ = self.activity.post_message(draft);
    }

    fn ai_u64_array_arg(args: &Value, key: &str) -> Result<Option<Vec<u64>>, String> {
        let Some(arr) = args.get(key) else {
            return Ok(None);
        };
        let arr = arr
            .as_array()
            .ok_or_else(|| format!("{key} 必须是整数数组"))?;
        let mut out = Vec::with_capacity(arr.len());
        for v in arr {
            out.push(
                v.as_u64()
                    .ok_or_else(|| format!("{key} 只能包含非负整数桌面项 ID"))?,
            );
        }
        Ok(Some(out))
    }

    fn ai_layout_metrics(&self, layout: &DeskLayout) -> Value {
        let capacity = layout.metrics.cols * layout.metrics.rows;
        let mut pages = Vec::new();
        let mut total_empty = 0usize;
        for (page, entries) in layout.pages.iter().enumerate() {
            let occupied: usize = entries.iter().map(|p| p.w * p.h).sum();
            let empty = capacity.saturating_sub(occupied);
            total_empty += empty;
            let compactness = if capacity == 0 {
                0.0
            } else {
                (occupied as f64 / capacity as f64 * 100.0).round() / 100.0
            };
            pages.push(json!({
                "page": page,
                "items": entries.len(),
                "occupied_cells": occupied,
                "capacity": capacity,
                "empty_cells": empty,
                "compactness": compactness,
            }));
        }
        json!({
            "page_count": layout.pages.len(),
            "total_empty_cells": total_empty,
            "pages": pages,
        })
    }

    fn ai_item_label(&self, id: u64) -> String {
        let Some(item) = self.console.item(id) else {
            return format!("项 #{id}");
        };
        match &item.kind {
            DeskItemKind::App { app_id } => self
                .dock
                .app(app_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| app_id.clone()),
            _ => item.title(),
        }
    }

    /// 把排序前后差异整理成内联确认条要展示的紧凑 diff。
    fn ai_layout_diff(
        &self,
        before: &DeskLayout,
        after: &DeskLayout,
        order: &[u64],
        page: Option<usize>,
        allow_cross_page: Option<bool>,
        lock_items: &[u64],
    ) -> ai::AiInlineDiff {
        let pos = |layout: &DeskLayout, id: u64| -> String {
            layout
                .placed(id)
                .map(|p| format!("第{}页({},{})", p.page + 1, p.x, p.y))
                .unwrap_or_else(|| "未放置".into())
        };
        let stat = |layout: &DeskLayout| -> (usize, usize, usize) {
            let occupied: usize = layout
                .pages
                .iter()
                .map(|p| p.iter().map(|i| i.w * i.h).sum::<usize>())
                .sum();
            let capacity = layout.pages.len() * layout.metrics.cols * layout.metrics.rows;
            (layout.pages.len(), occupied, capacity)
        };
        let (bp, bo, bc) = stat(before);
        let (ap, ao, ac) = stat(after);
        let mut summary = format!(
            "桌面项 {} 个 · 页数 {} → {} · 空槽 {} → {}",
            order.len(),
            bp,
            ap,
            bc.saturating_sub(bo),
            ac.saturating_sub(ao)
        );
        if !lock_items.is_empty() {
            summary.push_str(&format!(" · 锁定 {} 项", lock_items.len()));
        }
        let mut lines = Vec::new();
        for &id in order {
            let from = pos(before, id);
            let to = pos(after, id);
            if from == to {
                continue;
            }
            let cross = before.placed(id).map(|p| p.page) != after.placed(id).map(|p| p.page);
            lines.push(format!(
                "{}：{} {} → {}",
                if cross { "跨页" } else { "移动" },
                self.ai_item_label(id),
                from,
                to
            ));
        }
        if lines.len() > 5 {
            let rest = lines.len() - 5;
            lines.truncate(5);
            lines.push(format!("…另有 {rest} 项变更"));
        }
        if lines.is_empty() {
            lines.push("所有项落位保持不变".into());
        }
        let title = match page {
            Some(p) => format!("仅整理第 {} 页", p + 1),
            None if allow_cross_page == Some(false) => "保持每项当前所在页".into(),
            None => "应用桌面排序".into(),
        };
        ai::AiInlineDiff {
            title,
            summary,
            lines,
            note: "确认前不更改桌面；确认后可按本轮 AI 操作一次撤销".into(),
            apply_label: "应用排序".into(),
            quick_page: if page.is_none()
                && allow_cross_page != Some(false)
                && self.console.page < before.pages.len()
            {
                Some(self.console.page)
            } else {
                None
            },
        }
    }

    /// 在给定约束下解析最终全局顺序；锁定项保持原位，其余位置按请求的相对顺序填充。
    fn ai_resolve_order(
        &self,
        requested: &[u64],
        page: Option<usize>,
        allow_cross_page: Option<bool>,
        lock_items: &[u64],
    ) -> Result<Vec<u64>, String> {
        let current: Vec<u64> = self.console.items.iter().map(|i| i.id).collect();
        let layout = self.console.layout();
        for id in lock_items {
            if !current.contains(id) {
                return Err(format!("lock_items 包含未知桌面项 ID：{id}"));
            }
        }
        let resolve_group = |cur: &[u64], req: &[u64]| -> Result<Vec<u64>, String> {
            let mut sorted_cur = cur.to_vec();
            sorted_cur.sort_unstable();
            let mut sorted_req = req.to_vec();
            sorted_req.sort_unstable();
            if sorted_cur != sorted_req {
                return Err(format!(
                    "order 必须是当前桌面项 ID 的完整排列（期望 {:?}，收到 {:?}）",
                    cur, req
                ));
            }
            let mut pending: Vec<u64> = req
                .iter()
                .copied()
                .filter(|id| !lock_items.contains(id))
                .collect();
            let mut it = pending.drain(..);
            let mut out = Vec::with_capacity(cur.len());
            for &id in cur {
                out.push(if lock_items.contains(&id) {
                    id
                } else {
                    it.next().ok_or("排序约束冲突：锁定项过多")?
                });
            }
            Ok(out)
        };
        let mut out = current.clone();
        if let Some(p) = page {
            let placed = layout
                .pages
                .get(p)
                .ok_or_else(|| format!("页码 {p} 超出范围（当前 {} 页）", layout.pages.len()))?;
            let indices: Vec<usize> = placed.iter().map(|pl| pl.item_index).collect();
            let group_cur: Vec<u64> = indices.iter().map(|&i| current[i]).collect();
            let mut sorted_cur = group_cur.clone();
            sorted_cur.sort_unstable();
            let mut sorted_req = requested.to_vec();
            sorted_req.sort_unstable();
            let group_req: Vec<u64> = if requested.len() == group_cur.len()
                && sorted_req == sorted_cur
            {
                requested.to_vec()
            } else if requested.len() == current.len() {
                let mut sorted_all = current.clone();
                sorted_all.sort_unstable();
                if sorted_req != sorted_all {
                    return Err("order 必须是全部桌面项或指定页 item_id 的完整排列".into());
                }
                requested
                    .iter()
                    .copied()
                    .filter(|id| group_cur.contains(id))
                    .collect()
            } else {
                return Err(format!(
                    "指定第 {} 页时，order 必须包含该页全部桌面项：{:?}",
                    p + 1,
                    group_cur
                ));
            };
            let group_out = resolve_group(&group_cur, &group_req)?;
            for (i, &gidx) in indices.iter().enumerate() {
                out[gidx] = group_out[i];
            }
        } else if allow_cross_page == Some(false) {
            let mut sorted_req = requested.to_vec();
            sorted_req.sort_unstable();
            let mut sorted_cur = current.clone();
            sorted_cur.sort_unstable();
            if requested.len() != current.len() || sorted_req != sorted_cur {
                return Err("order 必须是当前全部桌面项 item_id 的完整排列".into());
            }
            for placed_page in &layout.pages {
                let indices: Vec<usize> = placed_page.iter().map(|pl| pl.item_index).collect();
                let group_cur: Vec<u64> = indices.iter().map(|&i| current[i]).collect();
                let group_req: Vec<u64> = requested
                    .iter()
                    .copied()
                    .filter(|id| group_cur.contains(id))
                    .collect();
                let group_out = resolve_group(&group_cur, &group_req)?;
                for (i, &gidx) in indices.iter().enumerate() {
                    out[gidx] = group_out[i];
                }
            }
        } else {
            out = resolve_group(&current, requested)?;
        }
        Ok(out)
    }

    fn ai_order_preview_layout(&self, order: &[u64]) -> DeskLayout {
        let mut items = Vec::with_capacity(order.len());
        for id in order {
            if let Some(item) = self.console.item(*id).cloned() {
                items.push(item);
            }
        }
        self.console.layout_for_items(&items)
    }

    /// 记录并启动物理上发生移动的桌面项的逐个缩放拖拽动画（不阻塞实际布局与落盘）。
    fn start_layout_tidy_animation(&mut self, before: &DeskLayout, after: &DeskLayout) {
        if !self.prefs.layout_tidy_animation || self.prefs.motion == MotionPref::Reduce {
            return;
        }
        struct PendingMove {
            item_id: u64,
            dx: f32,
            dy: f32,
            old_page: usize,
            new_page: usize,
            old_anchor: [f32; 2],
            new_anchor: [f32; 2],
            actual_old_anchor: [f32; 2],
            old_cells: Vec<(usize, usize)>,
            new_cells: Vec<(usize, usize)>,
        }
        let pitch = (after.metrics.cell + after.metrics.gap).max(1.0);
        let anchor = |layout: &DeskLayout, placed: &console::PlacedItem| -> [f32; 2] {
            let r = layout.item_rect(placed);
            let lx = r[0] - layout.grid_x;
            let ly = r[1] - layout.grid_y;
            // 头像悬浮在组件右上角，避免遮挡卡片主体。
            [lx + r[2] - 20.0, ly + 22.0]
        };
        let mut pending = Vec::new();
        for entries in &after.pages {
            for new in entries {
                let Some(old) = before.placed(new.item_id) else {
                    continue;
                };
                if old.page == new.page
                    && old.x == new.x
                    && old.y == new.y
                    && old.w == new.w
                    && old.h == new.h
                {
                    continue;
                }
                let new_rect = after.item_rect(new);
                let target_local_x = new.x as f32 * pitch;
                let target_local_y = new.y as f32 * pitch;
                let actual_old_anchor = anchor(before, old);
                let mut old_anchor = actual_old_anchor;
                let (dx, dy) = if old.page == new.page {
                    (
                        (old.x as f32 - new.x as f32) * pitch,
                        (old.y as f32 - new.y as f32) * pitch,
                    )
                } else {
                    // 跨页：组件从当前页边缘滑入目标页，小坞头像停在目标页边缘接应，避免在页外“消失”。
                    let page_blank = ((after.page_w - after.metrics.grid_w) * 0.5).max(0.0);
                    if old.page > new.page {
                        let start_x = after.metrics.grid_w + page_blank + 16.0;
                        let pet_x = after.metrics.grid_w + page_blank - TIDY_PET_W * 0.5 - 12.0;
                        old_anchor = [pet_x, target_local_y + 22.0];
                        (start_x - target_local_x, 0.0)
                    } else {
                        let start_x = -page_blank - new_rect[2] - 16.0;
                        let pet_x = -page_blank + TIDY_PET_W * 0.5 + 12.0;
                        old_anchor = [pet_x, target_local_y + 22.0];
                        (start_x - target_local_x, 0.0)
                    }
                };
                let mut old_cells = Vec::new();
                for gy in old.y..old.y + old.h {
                    for gx in old.x..old.x + old.w {
                        old_cells.push((old.page, gy * 64 + gx));
                    }
                }
                let mut new_cells = Vec::new();
                for gy in new.y..new.y + new.h {
                    for gx in new.x..new.x + new.w {
                        new_cells.push((new.page, gy * 64 + gx));
                    }
                }
                pending.push(PendingMove {
                    item_id: new.item_id,
                    dx,
                    dy,
                    old_page: old.page,
                    new_page: new.page,
                    old_anchor,
                    new_anchor: anchor(after, new),
                    actual_old_anchor,
                    old_cells,
                    new_cells,
                });
            }
        }
        if pending.is_empty() {
            return;
        }
        // 始终由小坞头像一件一件按顺序操作：优先挑选目标格位已经空出的组件，
        // 避免无关组件互相压住；形成互换循环时也顺序处理，不做并行搬运。
        let mut remaining: Vec<usize> = (0..pending.len()).collect();
        let mut safe_order = Vec::with_capacity(pending.len());
        while !remaining.is_empty() {
            let free_pos = remaining.iter().position(|&idx| {
                pending[idx].new_cells.iter().all(|cell| {
                    !remaining.iter().any(|&other| {
                        other != idx && pending[other].old_cells.iter().any(|c| c == cell)
                    })
                })
            });
            let idx = match free_pos {
                Some(pos) => remaining.remove(pos),
                None => remaining.remove(0),
            };
            safe_order.push(idx);
        }
        let speed = self.prefs.layout_tidy_speed.clamp(0.3, 2.5);
        let started_at = self.dock.clock;
        let appear_page = self.console.page.min(after.page_count().saturating_sub(1));
        let appear_anchor = [
            after.metrics.grid_w - TIDY_PET_W * 0.5 - 18.0,
            after.metrics.grid_h - TIDY_PET_H * 0.5 - 18.0,
        ];
        let mut moves = HashMap::new();
        let mut order = Vec::with_capacity(pending.len());
        let mut prev: Option<([f32; 2], usize)> = None;
        let mut t = TIDY_APPEAR_DUR;
        for idx in safe_order {
            let p = &pending[idx];
            let run_start = t;
            let grab_start = run_start + TIDY_RUN_DUR;
            let carry_start = grab_start + TIDY_GRAB_DUR;
            let place_start = carry_start + TIDY_CARRY_DUR;
            let place_end = place_start + TIDY_PLACE_DUR;
            let (run_from_anchor, run_from_page) = prev.unwrap_or((appear_anchor, appear_page));
            moves.insert(
                p.item_id,
                LayoutTidyMove {
                    item_id: p.item_id,
                    dx: p.dx,
                    dy: p.dy,
                    delay: carry_start / speed,
                    duration: TIDY_CARRY_DUR / speed,
                    old_page: p.old_page,
                    new_page: p.new_page,
                    old_anchor: p.old_anchor,
                    new_anchor: p.new_anchor,
                    actual_old_anchor: p.actual_old_anchor,
                    run_from_anchor,
                    run_from_page,
                    show_pet: true,
                    run_start,
                    grab_start,
                    carry_start,
                    place_start,
                    place_end,
                },
            );
            order.push(p.item_id);
            prev = Some((p.new_anchor, p.new_page));
            let version = self.layout_tidy_versions.entry(p.item_id).or_insert(0);
            *version = version.saturating_add(1);
            t = place_end;
        }
        let (last_anchor, last_page) = prev.expect("pending 非空");
        let cheer_start = t;
        let leave_start = cheer_start + TIDY_CHEER_DUR;
        let leave_end = leave_start + TIDY_LEAVE_DUR;
        let actual_total = leave_end / speed;
        self.layout_tidy_seq = self.layout_tidy_seq.wrapping_add(1);
        self.layout_tidy = Some(LayoutTidyAnim {
            id: self.layout_tidy_seq,
            started_at,
            until: started_at + actual_total as f64 + 0.12,
            speed,
            moves,
            order,
            appear_anchor,
            appear_page,
            last_anchor,
            last_page,
            cheer_start,
            leave_start,
            leave_end,
        });
    }

    fn ai_apply_console_order(
        &mut self,
        order: &[u64],
        page: Option<usize>,
        allow_cross_page: Option<bool>,
        lock_items: &[u64],
    ) -> Result<(bool, Value), String> {
        let final_order = self.ai_resolve_order(order, page, allow_cross_page, lock_items)?;
        let snapshot_items = self.console.items.clone();
        let snapshot_slots = self.console.slots.clone();
        let before_layout = self.console.layout();
        let current: Vec<u64> = snapshot_items.iter().map(|i| i.id).collect();
        let changed = current != final_order;
        if changed {
            let mut next_items = Vec::with_capacity(final_order.len());
            for id in &final_order {
                if let Some(item) = snapshot_items.iter().find(|i| &i.id == id).cloned() {
                    next_items.push(item);
                }
            }
            self.console.items = next_items;
            self.console.clear_slots();
            self.console.clamp_page();
            self.persist_console();
            self.set_console_undo(
                "OpenCode 调整了控制台顺序",
                snapshot_items,
                snapshot_slots,
            );
            self.ai_record_activity(
                "console-order",
                "OpenCode 调整了控制台顺序",
                "可在 AppDock 撤销条撤销",
            );
            let after_layout = self.console.layout();
            self.start_layout_tidy_animation(&before_layout, &after_layout);
        }
        let metrics = self.ai_layout_metrics(&self.console.layout());
        Ok((changed, metrics))
    }

    /// 用户在主界面预览条点击「应用」：按预览约束直接落位。
    pub fn ai_preview_apply(&mut self) {
        let Some(preview) = self.ai_layout_preview.take() else {
            return;
        };
        // 用户已直接应用预览，清理对应的待确认计划，避免之后重复确认。
        let is_add_widget = preview.add_widget.is_some();
        if is_add_widget {
            self.ai_plans
                .retain(|p| !matches!(p.kind, ai::AiPlanKind::AddWidget { .. }));
        } else {
            self.ai_plans
                .retain(|p| !matches!(p.kind, ai::AiPlanKind::ConsoleOrder { .. }));
        }
        if self.ai_pending_plan().is_none() {
            self.ai_confirm = None;
        }
        if let Some(target) = preview.add_widget {
            match self.ai_apply_add_widget(&target) {
                Ok(item_id) => {
                    if let Some((items, slots)) = self.ai_turn_snapshot.clone()
                        && !self.ai_turn_undo_registered
                    {
                        self.ai_turn_undo_registered = true;
                        self.console.undo = Some(ConsoleUndo {
                            label: "撤销本轮 AI 操作".into(),
                            items,
                            slots,
                            expires_at: self.dock.clock + 20.0,
                        });
                    }
                    self.ai_record_activity(
                        "console-preview-add-widget",
                        "已应用小坞新增组件预览",
                        format!("{}（item_id={item_id}），可撤销", target.title()),
                    );
                }
                Err(err) => {
                    self.ai_record_activity("console-preview-error", "添加桌面组件失败", err);
                }
            }
            return;
        }
        // 录制用预览：只带 placements（紧凑目标槽位）时不走 order 排序，而是按 placements
        // 写入槽位并播放真实整理动画（与 ai_apply_console_order 的应用语义一致）。
        if preview.order.is_empty() && !preview.placements.is_empty() {
            let before_layout = self.console.layout();
            let snapshot_items = self.console.items.clone();
            let snapshot_slots = self.console.slots.clone();
            let mut applied_slots = HashMap::new();
            for p in &preview.placements {
                applied_slots.insert(
                    p.item_id,
                    GridSlot {
                        page: p.page,
                        col: p.x,
                        row: p.y,
                    },
                );
            }
            // 动画期间保持「整理前」槽位，让每个组件从旧位置出发；动画结束时恢复应用后的槽位。
            self.console.slots = snapshot_slots.clone();
            self.console.clamp_page();
            let after_layout = self.console.layout_for_slots(&applied_slots);
            self.start_layout_tidy_animation(&before_layout, &after_layout);
            self.deferred_tidy_applied_slots = Some(applied_slots);
            return;
        }
        match self.ai_apply_console_order(
            &preview.order,
            preview.page,
            preview.allow_cross_page,
            &preview.lock_items,
        ) {
            Ok((changed, _)) => {
                if changed
                    && let Some((items, slots)) = self.ai_turn_snapshot.clone()
                    && !self.ai_turn_undo_registered
                {
                    self.ai_turn_undo_registered = true;
                    self.console.undo = Some(ConsoleUndo {
                        label: "撤销本轮 AI 操作".into(),
                        items,
                        slots,
                        expires_at: self.dock.clock + 20.0,
                    });
                }
                self.ai_record_activity(
                    "console-preview-apply",
                    "已应用小坞桌面排序预览",
                    if changed {
                        "可在 AppDock 撤销条撤销"
                    } else {
                        "当前布局与预览一致，无需更改"
                    },
                );
            }
            Err(err) => {
                self.ai_record_activity("console-preview-error", "应用桌面排序预览失败", err);
            }
        }
    }

    pub fn ai_preview_cancel(&mut self) {
        if self.ai_layout_preview.take().is_some() {
            self.ai_record_activity("console-preview-cancel", "已取消小坞桌面排序预览", "未更改桌面");
        }
        if self.ai_pending_plan().is_some_and(|p| p.diff.is_some()) {
            self.ai_cancel_confirm();
        }
    }

    /// 内联确认条上的「仅整理第 N 页」快捷按钮：把全局预览收窄为页级且不跨页。
    pub fn ai_preview_scope_page(&mut self, page: usize) {
        let Some(old) = self.ai_layout_preview.take() else {
            return;
        };
        if self.ai_pending_plan().is_some_and(|p| p.diff.is_some()) {
            self.ai_cancel_confirm();
        }
        let resolved = self.ai_resolve_order(
            &old.order,
            Some(page),
            Some(false),
            &old.lock_items,
        );
        let Ok(order) = resolved else {
            self.ai_record_activity("console-preview-scope-error", "收窄排序范围失败", resolved.err().unwrap_or_default());
            return;
        };
        let before = self.console.layout();
        let preview_layout = self.ai_order_preview_layout(&order);
        let diff = self.ai_layout_diff(
            &before,
            &preview_layout,
            &order,
            Some(page),
            Some(false),
            &old.lock_items,
        );
        let mut preview = AiLayoutPreview::from_layout(
            format!("小坞排序预览 · 第 {} 页", page + 1),
            &preview_layout,
        );
        preview.order = order;
        preview.page = Some(page);
        preview.allow_cross_page = Some(false);
        preview.lock_items = old.lock_items;
        preview.diff = Some(diff);
        self.ai_layout_preview = Some(preview);
    }

    fn ai_apply_merge_apps(
        &mut self,
        app_ids: &[u64],
        name: Option<&str>,
    ) -> Result<u64, String> {
        if app_ids.len() < 2 {
            return Err("合并文件夹至少需要 2 个 App 桌面项".into());
        }
        let snapshot_items = self.console.items.clone();
        let snapshot_slots = self.console.slots.clone();
        let first = app_ids[0];
        let second = app_ids[1];
        let Some(folder_id) = self.console.merge_apps_to_folder(first, second) else {
            return Err("所选桌面项必须是至少 2 个不同的 App（不能是文件夹或小组件）".into());
        };
        for &id in &app_ids[2..] {
            if !self.console.add_app_to_folder(folder_id, id) {
                return Err(format!("无法把桌面项 {id} 加入新文件夹"));
            }
        }
        if let Some(name) = name
            && !name.trim().is_empty()
        {
            self.console.rename_folder(folder_id, name.trim());
        }
        self.console.clamp_page();
        self.persist_console();
        self.set_console_undo("OpenCode 合并了桌面应用", snapshot_items, snapshot_slots);
        self.ai_record_activity(
            "console-merge-apps",
            "OpenCode 合并了桌面应用",
            "可在 AppDock 撤销条撤销",
        );
        Ok(folder_id)
    }

    fn ai_widget_insert_index(&self) -> usize {
        self.console
            .items
            .iter()
            .position(|i| matches!(i.kind, DeskItemKind::App { .. } | DeskItemKind::Folder { .. }))
            .unwrap_or(self.console.items.len())
    }

    fn ai_widget_catalog(&self) -> Vec<Value> {
        let count_plugin = |plugin_id: &str, widget_id: &str| -> usize {
            self.console
                .items
                .iter()
                .filter(|i| {
                    matches!(
                        &i.kind,
                        DeskItemKind::Plugin { plugin_id: p, widget_id: w }
                            if p == plugin_id && w == widget_id
                    )
                })
                .count()
        };
        let mut out: Vec<Value> = WidgetKind::ALL
            .into_iter()
            .map(|kind| {
                let p = kind.plugin();
                json!({
                    "widget": format!("{}:{}", p.plugin_id, p.widget_id),
                    "title": p.title,
                    "description": p.description,
                    "icon": p.icon,
                    "source": "builtin",
                    "default_size": [p.default_w, p.default_h],
                    "min_size": [p.min_w, p.min_h],
                    "on_desktop": count_plugin(p.plugin_id, p.widget_id),
                })
            })
            .collect();
        out.push(json!({
            "widget": "system",
            "title": "系统功能",
            "description": "扫描软件、主题、配置目录与项目仓库入口（最多 1 个）",
            "icon": "monitor",
            "source": "system",
            "default_size": [console::SYSTEM_DEFAULT_SIZE.0, console::SYSTEM_DEFAULT_SIZE.1],
            "min_size": [console::SYSTEM_MIN_SIZE.0, console::SYSTEM_MIN_SIZE.1],
            "on_desktop": self.console.items.iter().filter(|i| i.is_system()).count(),
        }));
        for (manifest, widget) in self.plugins.enabled_widgets() {
            if WidgetKind::from_plugin(&manifest.id, &widget.id).is_some() {
                continue;
            }
            out.push(json!({
                "widget": format!("{}:{}", manifest.id, widget.id),
                "title": widget.title,
                "description": widget.description,
                "icon": widget.icon,
                "source": "external",
                "default_size": [widget.default_w, widget.default_h],
                "min_size": [widget.min_w, widget.min_h],
                "on_desktop": count_plugin(&manifest.id, &widget.id),
            }));
        }
        out
    }

    fn ai_resolve_widget_target(&self, key: &str) -> Result<AiWidgetTarget, String> {
        let key = key.trim();
        if key.eq_ignore_ascii_case("system") {
            return Ok(AiWidgetTarget::System);
        }
        let Some((plugin_id, widget_id)) = key.split_once(':') else {
            return Err(format!("未知组件 key「{key}」；请先调用 list_widgets 获取 widget key"));
        };
        let (title, default_w, default_h, min_w, min_h) =
            if let Some(kind) = WidgetKind::from_plugin(plugin_id, widget_id) {
                let p = kind.plugin();
                (p.title.to_string(), p.default_w, p.default_h, p.min_w, p.min_h)
            } else if let Some(def) = self.plugins.enabled_widget_def(plugin_id, widget_id) {
                (
                    def.title.clone(),
                    def.default_w,
                    def.default_h,
                    def.min_w,
                    def.min_h,
                )
            } else {
                return Err(format!(
                    "组件「{plugin_id}:{widget_id}」不可用或插件已禁用；请先调用 list_widgets"
                ));
            };
        let min_w = min_w.max(console::PLUGIN_MIN_SIZE.0);
        let min_h = min_h.max(console::PLUGIN_MIN_SIZE.1);
        Ok(AiWidgetTarget::Plugin {
            plugin_id: plugin_id.to_string(),
            widget_id: widget_id.to_string(),
            title,
            default_w: default_w.clamp(min_w, 12),
            default_h: default_h.clamp(min_h, 12),
            min_w,
            min_h,
        })
    }

    fn ai_preview_add_widget(&mut self, target: AiWidgetTarget) -> Result<ai::AiInlineDiff, String> {
        if matches!(target, AiWidgetTarget::System) && self.console.has_system() {
            return Err("桌面上已经有「系统功能」卡片（最多 1 个）".into());
        }
        let preview_id = self.console.next_item_id.max(1);
        let new_item = match &target {
            AiWidgetTarget::System => DeskItem {
                id: preview_id,
                kind: DeskItemKind::System,
                w: console::SYSTEM_DEFAULT_SIZE.0,
                h: console::SYSTEM_DEFAULT_SIZE.1,
            },
            AiWidgetTarget::Plugin {
                plugin_id,
                widget_id,
                default_w,
                default_h,
                ..
            } => DeskItem {
                id: preview_id,
                kind: DeskItemKind::Plugin {
                    plugin_id: plugin_id.clone(),
                    widget_id: widget_id.clone(),
                },
                w: *default_w,
                h: *default_h,
            },
        };
        let mut items = self.console.items.clone();
        items.insert(self.ai_widget_insert_index(), new_item.clone());
        let before = self.console.layout();
        let after = self.console.layout_for_items(&items);
        let placed = after.placed(preview_id);
        let target_pos = placed
            .map(|p| format!("第{}页({},{}) {}×{}", p.page + 1, p.x, p.y, p.w, p.h))
            .unwrap_or_else(|| "自动分配槽位".into());
        let before_empty = before.pages.len() * before.metrics.cols * before.metrics.rows
            - before
                .pages
                .iter()
                .map(|p| p.iter().map(|i| i.w * i.h).sum::<usize>())
                .sum::<usize>();
        let after_empty = after.pages.len() * after.metrics.cols * after.metrics.rows
            - after
                .pages
                .iter()
                .map(|p| p.iter().map(|i| i.w * i.h).sum::<usize>())
                .sum::<usize>();
        let diff = ai::AiInlineDiff {
            title: "添加桌面组件".into(),
            summary: format!(
                "桌面项 {} → {} · 页数 {} → {} · 空槽 {} → {}",
                before.pages.iter().map(|p| p.len()).sum::<usize>(),
                after.pages.iter().map(|p| p.len()).sum::<usize>(),
                before.pages.len(),
                after.pages.len(),
                before_empty,
                after_empty
            ),
            lines: vec![format!("新增：{} {target_pos}", target.title())],
            note: "确认前不更改桌面；确认后可按本轮 AI 操作一次撤销".into(),
            apply_label: "添加组件".into(),
            quick_page: None,
        };
        let mut preview = AiLayoutPreview::from_layout("小坞新增组件预览".into(), &after);
        preview.order = items.iter().map(|i| i.id).collect();
        preview.add_widget = Some(target);
        preview.added_item_ids = vec![preview_id];
        preview.diff = Some(diff.clone());
        self.ai_layout_preview = Some(preview);
        Ok(diff)
    }

    fn ai_apply_add_widget(&mut self, target: &AiWidgetTarget) -> Result<u64, String> {
        if matches!(target, AiWidgetTarget::System) && self.console.has_system() {
            return Err("桌面上已经有「系统功能」卡片（最多 1 个）".into());
        }
        let snapshot_items = self.console.items.clone();
        let snapshot_slots = self.console.slots.clone();
        let item_id = match target {
            AiWidgetTarget::System => {
                self.console.freeze_slots();
                let id = self.console.alloc_id();
                let item = DeskItem {
                    id,
                    kind: DeskItemKind::System,
                    w: console::SYSTEM_DEFAULT_SIZE.0,
                    h: console::SYSTEM_DEFAULT_SIZE.1,
                };
                let idx = self.ai_widget_insert_index();
                self.console.items.insert(idx, item);
                id
            }
            AiWidgetTarget::Plugin {
                plugin_id,
                widget_id,
                default_w,
                default_h,
                min_w,
                min_h,
                ..
            } => self.console.add_plugin_widget(
                plugin_id,
                widget_id,
                *default_w,
                *default_h,
                *min_w,
                *min_h,
            ),
        };
        self.console.clamp_page();
        self.persist_console();
        self.set_console_undo("OpenCode 添加了桌面组件", snapshot_items, snapshot_slots);
        self.ai_record_activity(
            "console-add-widget",
            "OpenCode 添加了桌面组件",
            format!("{} · 可撤销", target.title()),
        );
        if let AiWidgetTarget::Plugin {
            plugin_id, widget_id, ..
        } = target
            && WidgetKind::from_plugin(plugin_id, widget_id).is_none()
        {
            self.plugins
                .force_render(item_id, plugin_id, widget_id, self.dock.clock);
        }
        Ok(item_id)
    }

    fn ai_app_json(&self, app: &AppItem) -> Value {
        let dock = &self.dock;
        let id = &app.id;
        json!({
            "app_id": id,
            "name": app.name,
            "publisher": app.publisher,
            "category": appdock_core::category_label(app.category),
            "version": app.version,
            "size_mb": app.size_mb,
            "running": dock.is_running(id),
            "launching": dock.launching.as_deref() == Some(id.as_str()),
            "updating": dock.is_app_upgrading(id) || dock.is_app_queued(id),
            "updatable": dock.update_for_app(id).is_some(),
            "uninstalling": dock.is_uninstalling(id),
            "on_desktop": self.console.app_on_desktop(id),
            "pinned_dock": self.console.is_pinned(id),
            "can_launch": app.can_launch(),
            "recent_rank": dock.recent_launches.iter().position(|x| x == id),
        })
    }

    fn ai_plugin_json(&self, info: &crate::plugins::PluginInfo) -> Value {
        let manifest = info.manifest.as_ref();
        let id = info.id().unwrap_or("");
        let source = if id.is_empty() {
            Value::Null
        } else if let Some(src) = self.plugins.source_for(id) {
            json!({
                "type": "github",
                "repo": src.repo,
                "ref": src.ref_,
                "subdir": src.subdir,
                "installed_version": src.installed_version,
            })
        } else if self.plugins.is_locally_installed(id) {
            json!({"type": "local"})
        } else {
            Value::Null
        };
        let widgets: Vec<Value> = manifest
            .map(|m| {
                m.widgets
                    .iter()
                    .map(|w| {
                        json!({
                            "id": w.id,
                            "title": w.title,
                            "description": w.description,
                            "icon": w.icon,
                            "min_w": w.min_w,
                            "min_h": w.min_h,
                            "default_w": w.default_w,
                            "default_h": w.default_h,
                            "refresh_secs": w.refresh_secs,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let pages: Vec<Value> = manifest
            .map(|m| {
                m.pages
                    .iter()
                    .map(|p| {
                        json!({
                            "id": p.id,
                            "title": p.title,
                            "description": p.description,
                            "icon": p.icon,
                            "refresh_secs": p.refresh_secs,
                            "fill": p.fill,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let themes: Vec<Value> = manifest
            .map(|m| {
                m.themes
                    .iter()
                    .map(|t| {
                        json!({
                            "id": t.id,
                            "name": t.name,
                            "description": t.description,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        json!({
            "plugin_id": if id.is_empty() { Value::Null } else { json!(id) },
            "name": info.display_name(),
            "version": manifest.map(|m| m.version.clone()),
            "description": manifest.map(|m| m.description.clone()).unwrap_or_default(),
            "author": manifest.map(|m| m.author.clone()).unwrap_or_default(),
            "api_version": manifest.map(|m| m.api_version),
            "enabled": info.enabled,
            "loadable": manifest.is_some(),
            "install_dir": info.dir.display().to_string(),
            "data_dir": if id.is_empty() {
                Value::Null
            } else {
                json!(appdock_core::plugins::default_plugin_data_dir(id).display().to_string())
            },
            "source": source,
            "entry": manifest.map(|m| m.entry.clone()).unwrap_or_default(),
            "widgets": widgets,
            "pages": pages,
            "themes": themes,
            "error": info.error,
            "settings": {
                "can_enable": manifest.is_some(),
                "enabled": info.enabled,
                "can_uninstall": !id.is_empty() && self.plugins.can_uninstall(id),
                "has_github_source": !id.is_empty() && self.plugins.source_for(id).is_some(),
            },
        })
    }

    fn ai_execute_tool(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        // 插件声明的 MCP 工具优先路由到所属插件；成功后刷新其桌面组件实例。
        if let Some((plugin_id, tool_name)) = self.plugins.mcp_tool_target(name) {
            let read_only = self.plugins.enabled_mcp_tools().iter().any(|(m, t)| {
                m.id == plugin_id && t.name == tool_name && t.read_only
            });
            let result = self.plugins.call_mcp_tool(&plugin_id, &tool_name, args)?;
            if !read_only {
                let now = self.dock.clock;
                let instances: Vec<(u64, String, String)> = self
                    .console
                    .items
                    .iter()
                    .filter_map(|item| match &item.kind {
                        DeskItemKind::Plugin {
                            plugin_id: pid,
                            widget_id,
                        } if pid == &plugin_id
                            && WidgetKind::from_plugin(pid, widget_id).is_none() =>
                        {
                            Some((item.id, pid.clone(), widget_id.clone()))
                        }
                        _ => None,
                    })
                    .collect();
                for (item_id, pid, widget_id) in instances {
                    self.plugins.force_render(item_id, &pid, &widget_id, now);
                }
            }
            self.ai_record_activity(
                &format!("plugin-mcp-{plugin_id}-{tool_name}"),
                format!("OpenCode 调用插件工具：{tool_name}"),
                if read_only {
                    format!("插件 {plugin_id} 已完成只读查询")
                } else {
                    format!("插件 {plugin_id} 已执行，相关组件已刷新")
                },
            );
            return Ok(result);
        }
        let str_arg = |key: &str| -> Option<String> {
            args.get(key)
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let u64_arg = |key: &str| -> Option<u64> { args.get(key).and_then(|v| v.as_u64()) };
        match name {
            "overview" => {
                let dock = &self.dock;
                let errors: Vec<Value> = self
                    .activity
                    .messages
                    .iter()
                    .rev()
                    .filter(|m| matches!(m.level, ActivityLevel::Warning | ActivityLevel::Error))
                    .take(3)
                    .map(|m| {
                        json!({
                            "level": m.level.label(),
                            "title": m.title,
                            "body": m.body,
                        })
                    })
                    .collect();
                Ok(json!({
                    "app": "AppDock",
                    "page": match self.page {
                        Page::Console => "console",
                        Page::Plugin if self.is_library_page() => "library",
                        Page::Plugin => "plugin",
                    },
                    "scanning": dock.scanning,
                    "scan_error": dock.last_error,
                    "apps_total": dock.active_count(),
                    "running_count": dock.running_count(),
                    "updatable_count": dock.updates_count(),
                    "updates_checking": dock.updates_checking,
                    "updating_now": dock.active_update.is_some() || !dock.update_queue.is_empty(),
                    "console_items": self.console.items.len(),
                    "console_pages": self.console.page_count(),
                    "undo_available": self.console.undo.is_some(),
                    "edit_mode": self.console.edit_mode,
                    "recent_errors": errors,
                }))
            }
            "list_apps" => {
                let query = args
                    .get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_lowercase();
                let filter = args
                    .get("filter")
                    .and_then(|v| v.as_str())
                    .unwrap_or("all");
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(30)
                    .clamp(1, 100) as usize;
                let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let matches = |app: &AppItem| {
                    if query.is_empty() {
                        return true;
                    }
                    let hay = format!(
                        "{} {} {} {}",
                        app.name,
                        app.publisher,
                        app.id,
                        appdock_core::category_label(app.category)
                    )
                    .to_lowercase();
                    hay.contains(&query)
                };
                let mut apps: Vec<&AppItem> = Vec::new();
                match filter {
                    "recent" => {
                        for id in &self.dock.recent_launches {
                            if let Some(app) = self.dock.app(id)
                                && matches(app)
                                && !apps.iter().any(|a| a.id == app.id)
                            {
                                apps.push(app);
                            }
                        }
                    }
                    "all" | "running" | "updatable" => {
                        for app in self.dock.active() {
                            let ok = matches(app)
                                && match filter {
                                    "running" => self.dock.is_running(&app.id),
                                    "updatable" => self.dock.update_for_app(&app.id).is_some(),
                                    _ => true,
                                };
                            if ok {
                                apps.push(app);
                            }
                        }
                        if filter == "all" {
                            apps.sort_by_key(|a| a.name.to_lowercase());
                        }
                    }
                    other => return Err(format!("不支持的 filter：{other}（可选 all / running / updatable / recent）")),
                }
                let total = apps.len();
                let page: Vec<Value> = apps
                    .into_iter()
                    .skip(offset)
                    .take(limit)
                    .map(|a| self.ai_app_json(a))
                    .collect();
                let mut out = json!({
                    "total": total,
                    "offset": offset,
                    "limit": limit,
                    "filter": filter,
                    "apps": page,
                });
                if total == 0 {
                    out["hint"] = json!("没有匹配的软件。可放宽 query，或调用 overview 查看扫描状态与错误。");
                } else if total > offset + limit {
                    out["hint"] = json!("结果已分页；可增大 offset 或使用更精确的 query。");
                }
                Ok(out)
            }
            "get_app" => {
                let Some(app_id) = str_arg("app_id") else {
                    return Err("缺少 app_id".into());
                };
                let Some(app) = self.dock.app(&app_id) else {
                    return Err(format!("找不到软件「{app_id}」；请先调用 list_apps 获取稳定 app_id。"));
                };
                let mut out = self.ai_app_json(app);
                out["summary"] = json!(app.summary());
                out["source"] = json!(app.source.label());
                out["install_dir"] = json!(app.install_dir);
                out["has_uninstall"] = json!(app.has_uninstall());
                Ok(out)
            }
            "list_plugins" => {
                let query = str_arg("query").unwrap_or_default().to_lowercase();
                let plugins: Vec<Value> = self
                    .plugins
                    .plugins
                    .iter()
                    .filter(|info| {
                        if query.is_empty() {
                            return true;
                        }
                        let name = info.display_name().to_lowercase();
                        let id = info.id().unwrap_or("").to_lowercase();
                        let description = info
                            .manifest
                            .as_ref()
                            .map(|m| m.description.to_lowercase())
                            .unwrap_or_default();
                        name.contains(&query) || id.contains(&query) || description.contains(&query)
                    })
                    .map(|info| self.ai_plugin_json(info))
                    .collect();
                Ok(json!({ "count": plugins.len(), "plugins": plugins }))
            }
            "get_plugin" => {
                let Some(plugin_id) = str_arg("plugin_id") else {
                    return Err("缺少 plugin_id".into());
                };
                let Some(info) = self
                    .plugins
                    .plugins
                    .iter()
                    .find(|p| p.id() == Some(plugin_id.as_str()))
                else {
                    return Err(format!(
                        "找不到已安装插件「{plugin_id}」；请先调用 list_plugins。"
                    ));
                };
                Ok(self.ai_plugin_json(info))
            }
            "scan_plugin_source" => {
                let Some(source) = str_arg("source") else {
                    return Err("缺少 source".into());
                };
                let candidates = ai_resolve_plugin_source(&source)?;
                let mut plugins = Vec::new();
                let mut errors = Vec::new();
                for candidate in candidates {
                    if let Some(error) = candidate.error {
                        errors.push(error);
                        continue;
                    }
                    let source_label = candidate.source_label();
                    let Some(manifest) = candidate.manifest else {
                        continue;
                    };
                    let installed_version = self
                        .plugins
                        .plugins
                        .iter()
                        .find(|p| p.id() == Some(manifest.id.as_str()))
                        .and_then(|p| p.manifest.as_ref())
                        .map(|m| m.version.clone());
                    let status = match installed_version.as_deref() {
                        Some(current)
                            if appdock_core::github::version_newer(
                                &manifest.version,
                                current,
                            ) =>
                        {
                            "updatable"
                        }
                        Some(_) => "installed",
                        None => "not_installed",
                    };
                    let origin = match &candidate.origin {
                        Some(AiPluginOrigin::Local { dir }) => {
                            json!({"type": "local", "path": dir.display().to_string()})
                        }
                        Some(AiPluginOrigin::GitHub { source }) => {
                            json!({"type": "github", "source": source.display()})
                        }
                        None => Value::Null,
                    };
                    plugins.push(json!({
                        "plugin_id": manifest.id,
                        "name": manifest.name,
                        "version": manifest.version,
                        "description": manifest.description,
                        "source": source_label,
                        "origin": origin,
                        "status": status,
                        "installed_version": installed_version,
                        "widgets": manifest.widgets.iter().map(|w| w.title.clone()).collect::<Vec<_>>(),
                        "pages": manifest.pages.iter().map(|p| p.title.clone()).collect::<Vec<_>>(),
                        "themes": manifest.themes.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
                    }));
                }
                Ok(json!({
                    "source": source,
                    "count": plugins.len(),
                    "plugins": plugins,
                    "errors": errors,
                }))
            }
            "open_plugin_folder" => {
                let Some(plugin_id) = str_arg("plugin_id") else {
                    return Err("缺少 plugin_id".into());
                };
                let Some(info) = self
                    .plugins
                    .plugins
                    .iter()
                    .find(|p| p.id() == Some(plugin_id.as_str()))
                    .cloned()
                else {
                    return Err(format!("找不到已安装插件「{plugin_id}」"));
                };
                std::fs::create_dir_all(&info.dir)
                    .map_err(|e| format!("无法访问插件目录 {}：{e}", info.dir.display()))?;
                appdock_core::actions::open_folder(&info.dir.display().to_string())?;
                Ok(json!({"ok": true, "plugin_id": plugin_id, "path": info.dir.display().to_string()}))
            }
            "reload_plugins" => {
                self.plugin_reload();
                Ok(json!({"ok": true, "count": self.plugins.plugins.len()}))
            }
            "set_plugin_enabled" => {
                let Some(plugin_id) = str_arg("plugin_id") else {
                    return Err("缺少 plugin_id".into());
                };
                let Some(enabled) = args.get("enabled").and_then(Value::as_bool) else {
                    return Err("缺少 enabled 布尔值".into());
                };
                let Some(info) = self
                    .plugins
                    .plugins
                    .iter()
                    .find(|p| p.id() == Some(plugin_id.as_str()))
                else {
                    return Err(format!(
                        "找不到已安装插件「{plugin_id}」；请先调用 list_plugins。"
                    ));
                };
                if info.manifest.is_none() {
                    return Err(format!("插件「{plugin_id}」清单无效，无法修改启用状态"));
                }
                self.plugins.set_enabled(&plugin_id, enabled)?;
                Ok(json!({"ok": true, "plugin_id": plugin_id, "enabled": enabled}))
            }
            "list_updates" => {
                let dock = &self.dock;
                let entries: Vec<Value> = dock
                    .update_entries()
                    .iter()
                    .map(|u| {
                        let state = if dock.active_update.as_deref() == Some(u.winget_id.as_str()) {
                            "updating"
                        } else if dock.is_queued(&u.winget_id) {
                            "queued"
                        } else {
                            "idle"
                        };
                        json!({
                            "winget_id": u.winget_id,
                            "app_id": u.app_id,
                            "name": u.name,
                            "current": u.current,
                            "available": u.available,
                            "state": state,
                            "error": u.error,
                        })
                    })
                    .collect();
                Ok(json!({
                    "updates_checking": dock.updates_checking,
                    "active_update": dock.active_update,
                    "queue_len": dock.update_queue.len(),
                    "count": entries.len(),
                    "updates": entries,
                    "note": "P0 仅提供查询；更新执行暂未开放给外部 AI。",
                }))
            }
            "list_recent_errors" => {
                let items: Vec<Value> = self
                    .activity
                    .messages
                    .iter()
                    .rev()
                    .filter(|m| matches!(m.level, ActivityLevel::Warning | ActivityLevel::Error))
                    .take(10)
                    .map(|m| {
                        json!({
                            "level": m.level.label(),
                            "title": m.title,
                            "body": m.body,
                            "source": m.source.label(),
                            "time": m.created_at,
                            "read": m.read,
                        })
                    })
                    .collect();
                Ok(json!({ "count": items.len(), "errors": items }))
            }
            "get_console_layout" => {
                let layout = self.console.layout();
                let pages: Vec<Value> = layout
                    .pages
                    .iter()
                    .enumerate()
                    .map(|(pi, entries)| {
                        let items: Vec<Value> = entries
                            .iter()
                            .filter_map(|p| {
                                let item = self.console.items.get(p.item_index)?;
                                let mut val = json!({
                                    "item_id": item.id,
                                    "x": p.x,
                                    "y": p.y,
                                    "w": p.w,
                                    "h": p.h,
                                });
                                match &item.kind {
                                    DeskItemKind::App { app_id } => {
                                        val["kind"] = json!("app");
                                        val["app_id"] = json!(app_id);
                                        val["name"] = json!(self
                                            .dock
                                            .app(app_id)
                                            .map(|a| a.name.clone())
                                            .unwrap_or_else(|| app_id.clone()));
                                    }
                                    DeskItemKind::Folder { name, apps } => {
                                        val["kind"] = json!("folder");
                                        val["name"] = json!(if name.trim().is_empty() { "文件夹" } else { name });
                                        val["members"] = json!(apps);
                                    }
                                    DeskItemKind::Plugin {
                                        plugin_id,
                                        widget_id,
                                    } => {
                                        val["kind"] = json!("widget");
                                        val["plugin_id"] = json!(plugin_id);
                                        val["widget_id"] = json!(widget_id);
                                        val["title"] = json!(self.widget_title(plugin_id, widget_id));
                                    }
                                    DeskItemKind::System => {
                                        val["kind"] = json!("system");
                                        val["title"] = json!("系统功能");
                                    }
                                }
                                Some(val)
                            })
                            .collect();
                        json!({ "page": pi, "items": items })
                    })
                    .collect();
                Ok(json!({
                    "active_page": self.console.page,
                    "pages": pages,
                    "dock_pinned": self
                        .console
                        .pinned_apps
                        .iter()
                        .filter(|id| self.dock.app(id).is_some())
                        .cloned()
                        .collect::<Vec<_>>(),
                    "wallpaper": {
                        "source": self.console.wallpaper_source.key(),
                        "brightness": self.console.wallpaper_brightness.key(),
                        "custom_path": self.console.wallpaper_custom,
                        "variant": self.console_legacy_wallpaper_variant(),
                        "soft": self.console.wallpaper_brightness == WallpaperBrightness::Soft,
                    },
                    "edit_mode": self.console.edit_mode,
                    "has_undo": self.console.undo.is_some(),
                }))
            }
            "launch_app" => {
                let Some(app_id) = str_arg("app_id") else {
                    return Err("缺少 app_id".into());
                };
                let Some(app) = self.dock.app(&app_id).cloned() else {
                    return Err(format!("找不到软件「{app_id}」；请先调用 list_apps。"));
                };
                if self.dock.is_running(&app_id) {
                    return Ok(json!({"ok": true, "app_id": app_id, "state": "already_running"}));
                }
                if self.dock.launching.as_deref() == Some(app_id.as_str()) {
                    return Ok(json!({"ok": true, "app_id": app_id, "state": "already_launching"}));
                }
                if self.dock.is_uninstalling(&app_id) || self.dock.is_app_upgrading(&app_id) {
                    return Err(format!("{} 正在更新或卸载中，暂时不能启动", app.name));
                }
                if !app.can_launch() {
                    return Err(format!("{} 没有可用的启动入口", app.name));
                }
                self.dock.launch(&app_id);
                Ok(json!({"ok": true, "app_id": app_id, "state": "launching"}))
            }
            "open_app_detail" => {
                let Some(app_id) = str_arg("app_id") else {
                    return Err("缺少 app_id".into());
                };
                if self.dock.app(&app_id).is_none() {
                    return Err(format!("找不到软件「{app_id}」"));
                }
                self.open_detail_modal(&app_id);
                Ok(json!({"ok": true, "app_id": app_id}))
            }
            "open_app_folder" => {
                let Some(app_id) = str_arg("app_id") else {
                    return Err("缺少 app_id".into());
                };
                let Some(app) = self.dock.app(&app_id).cloned() else {
                    return Err(format!("找不到软件「{app_id}」"));
                };
                if app.install_dir.trim().is_empty() && app.open_dir().is_none() {
                    return Err(format!("{} 没有记录安装目录", app.name));
                }
                self.dock.open_folder(&app_id);
                Ok(json!({"ok": true, "app_id": app_id}))
            }
            "scan_apps" => {
                if self.dock.scanning {
                    return Ok(json!({"ok": true, "state": "already_scanning"}));
                }
                self.dock.scan();
                Ok(json!({"ok": true, "state": "scanning"}))
            }
            "check_updates" => {
                if self.dock.updates_checking {
                    return Ok(json!({"ok": true, "state": "already_checking"}));
                }
                self.dock.check_updates();
                Ok(json!({"ok": true, "state": "checking"}))
            }
            "set_dock_pin" => {
                let Some(app_id) = str_arg("app_id") else {
                    return Err("缺少 app_id".into());
                };
                let Some(pinned) = args.get("pinned").and_then(|v| v.as_bool()) else {
                    return Err("缺少布尔参数 pinned".into());
                };
                let Some(app) = self.dock.app(&app_id).cloned() else {
                    return Err(format!("找不到软件「{app_id}」"));
                };
                if self.console.is_pinned(&app_id) == pinned {
                    return Ok(json!({"ok": true, "changed": false, "pinned": pinned}));
                }
                if !self.console_toggle_dock_pin(&app_id) {
                    return Err(format!("无法移动软件「{}」到 Dock", app.name));
                }
                self.ai_record_activity(
                    &format!("dock-pin-{app_id}"),
                    if pinned { "OpenCode 把软件移到了 Dock" } else { "OpenCode 把软件移出了 Dock" },
                    format!("{} · {}", app.name, if pinned { "移到 Dock" } else { "移出 Dock（放回桌面）" }),
                );
                Ok(json!({"ok": true, "changed": true, "app_id": app_id, "pinned": pinned}))
            }
            "list_widgets" => Ok(json!({ "widgets": self.ai_widget_catalog() })),
            "add_widget" => {
                let Some(key) = str_arg("widget") else {
                    return Err("缺少 widget 参数（来自 list_widgets 的 widget key）".into());
                };
                let target = self.ai_resolve_widget_target(&key)?;
                let item_id = self.ai_apply_add_widget(&target)?;
                Ok(json!({
                    "ok": true,
                    "changed": true,
                    "item_id": item_id,
                    "widget": key,
                    "title": target.title(),
                    "undoable": true,
                }))
            }
            "plan_add_widget" => {
                let Some(key) = str_arg("widget") else {
                    return Err("缺少 widget 参数（来自 list_widgets 的 widget key）".into());
                };
                let target = self.ai_resolve_widget_target(&key)?;
                let diff = self.ai_preview_add_widget(target.clone())?;
                let title = format!("添加桌面组件「{}」", target.title());
                let result = self.ai_new_plan(
                    ai::AiPlanKind::AddWidget { target },
                    title.clone(),
                    "OpenCode 请求向控制台桌面新增一个组件，需由你在桌面内联确认条点「添加组件」或「取消预览」。".into(),
                    diff.lines.clone(),
                    vec!["确认前不会更改桌面；确认后可按本轮 AI 操作一次撤销".into()],
                );
                if let Some(plan) = self.ai_plans.last_mut() {
                    plan.diff = Some(diff);
                }
                Ok(result)
            }
            "add_app_to_desktop" => {
                let Some(app_id) = str_arg("app_id") else {
                    return Err("缺少 app_id".into());
                };
                let Some(app) = self.dock.app(&app_id).cloned() else {
                    return Err(format!("找不到软件「{app_id}」"));
                };
                if self.console.app_on_desktop(&app_id) {
                    return Ok(json!({"ok": true, "changed": false, "already_on_desktop": true}));
                }
                self.console_add_app_to_desktop(&app_id);
                self.ai_record_activity(
                    &format!("add-desktop-{app_id}"),
                    "OpenCode 添加了桌面软件",
                    format!("{} 已添加到控制台桌面", app.name),
                );
                Ok(json!({"ok": true, "changed": true, "app_id": app_id}))
            }
            "remove_app_from_desktop" => {
                let Some(app_id) = str_arg("app_id") else {
                    return Err("缺少 app_id".into());
                };
                let Some(app) = self.dock.app(&app_id).cloned() else {
                    return Err(format!("找不到软件「{app_id}」"));
                };
                if !self.console.app_on_desktop(&app_id) {
                    return Err(format!("{} 不在控制台桌面上", app.name));
                }
                self.console_delete_app_from_desktop(&app_id);
                self.ai_record_activity(
                    &format!("remove-desktop-{app_id}"),
                    "OpenCode 从桌面移除了软件",
                    format!("{} · 可在 AppDock 撤销条撤销", app.name),
                );
                Ok(json!({"ok": true, "changed": true, "app_id": app_id, "undoable": true}))
            }
            "rename_folder" => {
                let Some(folder_id) = u64_arg("folder_id") else {
                    return Err("缺少整数参数 folder_id（来自 get_console_layout 的 item_id）".into());
                };
                let Some(name) = str_arg("name") else {
                    return Err("缺少 name".into());
                };
                let chars = name.chars().count();
                if chars == 0 || chars > 24 {
                    return Err("文件夹名称长度必须为 1–24 个字符".into());
                }
                let Some(item) = self.console.item(folder_id).cloned() else {
                    return Err(format!("找不到桌面项 {folder_id}"));
                };
                if !item.is_folder() {
                    return Err(format!("桌面项 {folder_id} 不是文件夹"));
                }
                if !self.console.rename_folder(folder_id, &name) {
                    return Err("重命名失败".into());
                }
                self.persist_console();
                let title = self.console.item(folder_id).map(|i| i.title()).unwrap_or_else(|| name.clone());
                self.ai_record_activity(
                    &format!("rename-folder-{folder_id}"),
                    "OpenCode 重命名了文件夹",
                    format!("文件夹 {folder_id} →「{title}」"),
                );
                Ok(json!({"ok": true, "folder_id": folder_id, "name": title}))
            }
            "dissolve_folder" => {
                let Some(folder_id) = u64_arg("folder_id") else {
                    return Err("缺少整数参数 folder_id".into());
                };
                let Some(item) = self.console.item(folder_id).cloned() else {
                    return Err(format!("找不到桌面项 {folder_id}"));
                };
                if !item.is_folder() {
                    return Err(format!("桌面项 {folder_id} 不是文件夹"));
                }
                let title = item.title();
                self.console_dissolve_folder(folder_id);
                self.ai_record_activity(
                    &format!("dissolve-folder-{folder_id}"),
                    "OpenCode 解散了文件夹",
                    format!("「{title}」· 可在 AppDock 撤销条撤销"),
                );
                Ok(json!({"ok": true, "folder_id": folder_id, "undoable": true}))
            }
            "remove_widget" => {
                let Some(item_id) = u64_arg("item_id") else {
                    return Err("缺少整数参数 item_id".into());
                };
                let Some(item) = self.console.item(item_id).cloned() else {
                    return Err(format!("找不到桌面项 {item_id}"));
                };
                if matches!(item.kind, DeskItemKind::App { .. } | DeskItemKind::Folder { .. }) {
                    return Err(format!(
                        "桌面项 {item_id} 是 App 或文件夹，请使用 remove_app_from_desktop / dissolve_folder"
                    ));
                }
                let title = item.title();
                self.console_remove_widget(item_id);
                self.ai_record_activity(
                    &format!("remove-widget-{item_id}"),
                    "OpenCode 移除了小组件",
                    format!("「{title}」· 可在 AppDock 撤销条撤销"),
                );
                Ok(json!({"ok": true, "item_id": item_id, "undoable": true}))
            }
            "set_wallpaper" => {
                let source = args.get("source").and_then(|v| v.as_u64());
                let brightness = args.get("brightness").and_then(|v| v.as_u64());
                let variant = args.get("variant").and_then(|v| v.as_u64());
                let soft = args.get("soft").and_then(|v| v.as_bool());
                let custom_path = args
                    .get("custom_path")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|path| !path.is_empty());
                if source.is_none()
                    && brightness.is_none()
                    && variant.is_none()
                    && soft.is_none()
                    && custom_path.is_none()
                {
                    return Err(
                        "至少提供 source（0–2）、brightness（0–2）、custom_path（字符串）或旧参数 variant/soft 之一"
                            .into(),
                    );
                }
                if let Some(path) = custom_path {
                    let file = PathBuf::from(path);
                    if !file.is_file() {
                        return Err(format!("自定义背景图片不存在：{path}"));
                    }
                    self.console_set_custom_wallpaper(Some(path.to_string()));
                }
                if let Some(v) = variant {
                    if v > 3 {
                        return Err(
                            "variant 只能是 0（标准）/ 1（通透）/ 2（纯色）/ 3（自定义图片）"
                                .into(),
                        );
                    }
                    if v == 3
                        && self
                            .console
                            .wallpaper_custom
                            .as_deref()
                            .map(str::trim)
                            .is_none_or(str::is_empty)
                    {
                        return Err("variant=3 需要先通过 custom_path 设置自定义背景图片".into());
                    }
                    self.console_set_wallpaper_variant(v as u8);
                }
                if let Some(value) = source {
                    let source = match value {
                        0 => WallpaperSource::System,
                        1 => WallpaperSource::Solid,
                        2 => {
                            if self
                                .console
                                .wallpaper_custom
                                .as_deref()
                                .map(str::trim)
                                .is_none_or(str::is_empty)
                            {
                                return Err("source=2（自定义图片）需要先通过 custom_path 设置图片".into());
                            }
                            WallpaperSource::Custom
                        }
                        _ => return Err("source 只能是 0（系统壁纸）/ 1（纯色背景）/ 2（自定义图片）".into()),
                    };
                    self.console_set_wallpaper_source(source);
                }
                if let Some(soft) = soft {
                    self.console_set_wallpaper_soft(soft);
                }
                if let Some(value) = brightness {
                    let brightness = match value {
                        0 => WallpaperBrightness::Clear,
                        1 => WallpaperBrightness::Standard,
                        2 => WallpaperBrightness::Soft,
                        _ => return Err("brightness 只能是 0（清亮）/ 1（标准）/ 2（柔和）".into()),
                    };
                    self.console_set_wallpaper_brightness(brightness);
                }
                let legacy_variant = self.console_legacy_wallpaper_variant();
                let legacy_soft = self.console.wallpaper_brightness == WallpaperBrightness::Soft;
                self.ai_record_activity(
                    "wallpaper",
                    "OpenCode 调整了控制台背景",
                    format!(
                        "背景 {} · 亮度 {}",
                        match self.console.wallpaper_source {
                            WallpaperSource::System => "系统壁纸",
                            WallpaperSource::Solid => "纯色背景",
                            WallpaperSource::Custom => "自定义图片",
                        },
                        self.console.wallpaper_brightness.label()
                    ),
                );
                Ok(json!({
                    "ok": true,
                    "source": self.console.wallpaper_source.key(),
                    "brightness": self.console.wallpaper_brightness.key(),
                    "variant": legacy_variant,
                    "soft": legacy_soft,
                    "custom_path": self.console.wallpaper_custom,
                }))
            }
            "apply_console_order" => {
                let Some(order) = Self::ai_u64_array_arg(args, "order")? else {
                    return Err("缺少整数数组参数 order".into());
                };
                let dry_run = args.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true);
                let page = match args.get("page") {
                    Some(v) => Some(
                        v.as_u64()
                            .ok_or("page 必须是非负整数（从 0 开始）")? as usize
                    ),
                    None => None,
                };
                let allow_cross_page = args
                    .get("allow_cross_page")
                    .and_then(|v| v.as_bool());
                let lock_items = Self::ai_u64_array_arg(args, "lock_items")?.unwrap_or_default();
                let final_order =
                    self.ai_resolve_order(&order, page, allow_cross_page, &lock_items)?;
                let current: Vec<u64> = self.console.items.iter().map(|i| i.id).collect();
                let changed = current != final_order;
                let before_layout = self.console.layout();
                let preview_layout = self.ai_order_preview_layout(&final_order);
                let metrics = self.ai_layout_metrics(&preview_layout);
                let diff = self.ai_layout_diff(
                    &before_layout,
                    &preview_layout,
                    &final_order,
                    page,
                    allow_cross_page,
                    &lock_items,
                );
                let brief = |s: &AppState, id: u64| -> Value {
                    let Some(item) = s.console.item(id) else {
                        return json!({"item_id": id});
                    };
                    let title = match &item.kind {
                        DeskItemKind::App { app_id } => s
                            .dock
                            .app(app_id)
                            .map(|a| a.name.clone())
                            .unwrap_or_else(|| app_id.clone()),
                        _ => item.title(),
                    };
                    json!({
                        "item_id": id,
                        "title": title,
                        "kind": match item.kind {
                            DeskItemKind::App { .. } => "app",
                            DeskItemKind::Folder { .. } => "folder",
                            DeskItemKind::Plugin { .. } => "widget",
                            DeskItemKind::System => "system",
                        }
                    })
                };
                let proposed_brief: Vec<Value> =
                    final_order.iter().map(|id| brief(self, *id)).collect();
                if dry_run {
                    let label = format!(
                        "小坞排序预览{}",
                        page.map(|p| format!(" · 第 {} 页", p + 1)).unwrap_or_default()
                    );
                    let mut preview = AiLayoutPreview::from_layout(label.clone(), &preview_layout);
                    preview.order = final_order.clone();
                    preview.page = page;
                    preview.allow_cross_page = allow_cross_page;
                    preview.lock_items = lock_items.clone();
                    preview.diff = Some(diff);
                    self.ai_layout_preview = Some(preview);
                    return Ok(json!({
                        "dry_run": true,
                        "changed": changed,
                        "order": final_order,
                        "proposed_order": proposed_brief,
                        "metrics": metrics,
                        "note": "已在 AppDock 主界面显示落位虚线框和内联确认条，用户可点「应用」或「取消」；也可调用 dry_run=false + confirm_plan 让用户在该确认条中确认。",
                    }));
                }
                if !changed {
                    self.ai_layout_preview = None;
                    return Ok(json!({
                        "dry_run": false,
                        "changed": false,
                        "applied": true,
                        "undoable": false,
                        "metrics": metrics,
                    }));
                }
                let scope = match page {
                    Some(p) => format!("仅第 {} 页", p + 1),
                    None if allow_cross_page == Some(false) => "保持每项当前所在页".into(),
                    None => "全局范围（可能合并 / 新增页面）".into(),
                };
                let mut lines = vec![
                    format!("桌面项 {} 个，范围：{}", final_order.len(), scope),
                    format!(
                        "预计 {} 页，空槽位 {} 个",
                        metrics["page_count"], metrics["total_empty_cells"]
                    ),
                ];
                if !lock_items.is_empty() {
                    lines.push(format!("锁定 {} 个桌面项位置不动", lock_items.len()));
                }
                let mut risks = Vec::new();
                if page.is_none() && allow_cross_page != Some(false) {
                    risks.push("全局排序可能跨页移动桌面项；如只想整理某一页，请指定 page 或 allow_cross_page=false".into());
                }
                risks.push("确认前不会更改桌面；确认后可按本轮 AI 操作一次撤销".into());
                // 让虚线落位预览保持可见，并和内联确认条共用同一份 diff。
                let label = format!(
                    "小坞排序预览{}",
                    page.map(|p| format!(" · 第 {} 页", p + 1)).unwrap_or_default()
                );
                let mut preview = AiLayoutPreview::from_layout(label, &preview_layout);
                preview.order = final_order.clone();
                preview.page = page;
                preview.allow_cross_page = allow_cross_page;
                preview.lock_items = lock_items.clone();
                preview.diff = Some(diff.clone());
                self.ai_layout_preview = Some(preview);
                let result = self.ai_new_plan(
                    ai::AiPlanKind::ConsoleOrder {
                        order: final_order,
                        page,
                        allow_cross_page,
                        lock_items,
                    },
                    "应用桌面排序".into(),
                    "OpenCode 请求调整控制台桌面顺序，需由你在桌面内联确认条中确认后执行。".into(),
                    lines,
                    risks,
                );
                if let Some(plan) = self.ai_plans.last_mut() {
                    plan.diff = Some(diff);
                }
                Ok(result)
            }
            "plan_merge_apps_to_folder" => {
                let Some(app_ids) = Self::ai_u64_array_arg(args, "app_ids")? else {
                    return Err("缺少整数数组参数 app_ids".into());
                };
                if app_ids.len() < 2 {
                    return Err("合并文件夹至少需要 2 个 App 桌面项 item_id".into());
                }
                let mut seen = std::collections::HashSet::new();
                let mut names = Vec::new();
                for &id in &app_ids {
                    if !seen.insert(id) {
                        return Err(format!("app_ids 包含重复桌面项 ID：{id}"));
                    }
                    let Some(item) = self.console.item(id) else {
                        return Err(format!("找不到桌面项 ID：{id}"));
                    };
                    let DeskItemKind::App { app_id } = &item.kind else {
                        return Err(format!("桌面项 {id} 不是 App，无法合并进文件夹"));
                    };
                    let name = self
                        .dock
                        .app(app_id)
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| app_id.clone());
                    names.push(name);
                }
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_string);
                let title = name
                    .clone()
                    .unwrap_or_else(|| format!("合并 {} 个应用", names.len()));
                let diff = ai::AiInlineDiff {
                    title: format!("合并应用为文件夹「{title}」"),
                    summary: format!(
                        "{} 个 App → 1 个文件夹 · 桌面项 {} → {}",
                        app_ids.len(),
                        self.console.items.len(),
                        self.console.items.len() - (app_ids.len() - 1)
                    ),
                    lines: vec![format!("归组：{}", names.join("、"))],
                    note: "确认前不更改桌面；确认后可按本轮 AI 操作一次撤销".into(),
                    apply_label: "合并文件夹".into(),
                    quick_page: None,
                };
                let result = self.ai_new_plan(
                    ai::AiPlanKind::MergeAppsToFolder { app_ids, name },
                    format!("合并应用为文件夹「{title}」"),
                    "OpenCode 请求把多个桌面 App 合并为一个文件夹，需由你在桌面内联确认条中确认后执行。".into(),
                    vec![format!("包含：{}", names.join("、"))],
                    vec!["确认前不会更改桌面；确认后可按本轮 AI 操作一次撤销".into()],
                );
                if let Some(plan) = self.ai_plans.last_mut() {
                    plan.diff = Some(diff);
                }
                Ok(result)
            }
            "plan_install_plugin" => {
                if self.market.installing {
                    return Err("已有插件安装或更新正在进行中，请稍后再试".into());
                }
                let Some(source_text) = str_arg("source") else {
                    return Err("缺少 source".into());
                };
                let want_id = str_arg("plugin_id");
                let candidates = ai_resolve_plugin_source(&source_text)?;
                let errors: Vec<String> = candidates
                    .iter()
                    .filter_map(|c| c.error.clone())
                    .collect();
                let mut valid: Vec<AiPluginCandidate> = candidates
                    .into_iter()
                    .filter(|c| c.manifest.is_some() && c.origin.is_some())
                    .collect();
                if valid.is_empty() {
                    let detail = if errors.is_empty() {
                        String::new()
                    } else {
                        format!("：{}", errors.join("；"))
                    };
                    return Err(format!("来源中没有可用插件{detail}"));
                }
                let chosen = if let Some(id) = want_id {
                    let found = valid
                        .iter()
                        .position(|c| {
                            c.manifest
                                .as_ref()
                                .is_some_and(|m| m.id == id)
                        })
                        .ok_or_else(|| {
                            let ids: Vec<&str> = valid
                                .iter()
                                .filter_map(|c| c.manifest.as_ref().map(|m| m.id.as_str()))
                                .collect();
                            format!(
                                "来源中找不到插件「{id}」；可用插件：{}",
                                ids.join("、")
                            )
                        })?;
                    valid.remove(found)
                } else if valid.len() == 1 {
                    valid.remove(0)
                } else {
                    let ids: Vec<&str> = valid
                        .iter()
                        .filter_map(|c| c.manifest.as_ref().map(|m| m.id.as_str()))
                        .collect();
                    return Err(format!(
                        "来源包含多个插件，请通过 plugin_id 指定要安装的插件：{}",
                        ids.join("、")
                    ));
                };
                let manifest = chosen.manifest.clone().expect("validated manifest");
                let source_label = chosen.source_label();
                let origin = chosen.origin.expect("validated origin");
                let plan_source = match origin {
                    AiPluginOrigin::Local { dir } => ai::AiPluginSource::Local { dir },
                    AiPluginOrigin::GitHub { source } => ai::AiPluginSource::GitHub { source },
                };
                let existing_version = self
                    .plugins
                    .plugins
                    .iter()
                    .find(|p| p.id() == Some(manifest.id.as_str()))
                    .and_then(|p| p.manifest.as_ref())
                    .map(|m| m.version.clone());
                let mut lines = vec![
                    format!("插件：{} v{}（{}）", manifest.name, manifest.version, manifest.id),
                    format!("来源：{source_label}"),
                    format!(
                        "入口：{}",
                        if manifest.entry.is_empty() {
                            "无（纯主题包不启动外部进程）".to_string()
                        } else {
                            manifest.entry.join(" ")
                        }
                    ),
                ];
                if let Some(current) = &existing_version {
                    lines.push(format!("本机已安装版本：v{current}，确认后将覆盖安装"));
                }
                let title = if existing_version.is_some() {
                    format!("覆盖安装插件 {}", manifest.name)
                } else {
                    format!("安装插件 {}", manifest.name)
                };
                let plan = self.ai_new_plan(
                    ai::AiPlanKind::InstallPlugin {
                        source: plan_source,
                        manifest,
                    },
                    title,
                    "插件安装属于高影响操作，需要在 AppDock 原生确认弹窗中由用户确认后才执行。".into(),
                    lines,
                    vec![
                        "插件将在本机以当前用户权限执行任意代码，请只安装可信来源".into(),
                        "确认前不会下载或复制任何插件文件".into(),
                    ],
                );
                Ok(plan)
            }
            "plan_update_plugin" => {
                if self.market.installing {
                    return Err("已有插件安装或更新正在进行中，请稍后再试".into());
                }
                let Some(plugin_id) = str_arg("plugin_id") else {
                    return Err("缺少 plugin_id".into());
                };
                let Some(info) = self
                    .plugins
                    .plugins
                    .iter()
                    .find(|p| p.id() == Some(plugin_id.as_str()))
                    .cloned()
                else {
                    return Err(format!(
                        "找不到已安装插件「{plugin_id}」；请先调用 list_plugins。"
                    ));
                };
                let Some(current) = info.manifest.clone() else {
                    return Err(format!("插件「{plugin_id}」清单无效，无法更新"));
                };
                let Some(source) = self.plugins.source_as_github(&plugin_id) else {
                    return Err(format!(
                        "插件「{plugin_id}」没有记录 GitHub 来源，无法通过 MCP 更新；本地来源请重新通过来源安装。"
                    ));
                };
                let latest = appdock_core::github::fetch_github_manifest(&source)
                    .map_err(|e| format!("读取插件「{plugin_id}」最新清单失败：{e}"))?;
                if latest.id != plugin_id {
                    return Err(format!(
                        "来源清单的插件 ID 为 {}，与已安装插件 {plugin_id} 不一致",
                        latest.id
                    ));
                }
                if let Some(reason) =
                    PluginMarketState::install_incompatible_reason(&source, &latest)
                {
                    return Err(format!("插件 {plugin_id} 无法更新：{reason}"));
                }
                if !appdock_core::github::version_newer(&latest.version, &current.version) {
                    return Ok(json!({
                        "status": "up_to_date",
                        "plugin_id": plugin_id,
                        "current_version": current.version,
                        "latest_version": latest.version,
                    }));
                }
                let plan = self.ai_new_plan(
                    ai::AiPlanKind::UpdatePlugin {
                        plugin_id: plugin_id.clone(),
                        source: source.clone(),
                        manifest: latest.clone(),
                    },
                    format!("更新插件 {}", info.display_name()),
                    "插件更新属于高影响操作，需要在 AppDock 原生确认弹窗中由用户确认后才执行。".into(),
                    vec![
                        format!("插件：{}（{}）", info.display_name(), plugin_id),
                        format!("版本：v{} → v{}", current.version, latest.version),
                        format!("来源：{}", source.display()),
                        "确认后将下载并替换插件目录，插件数据目录保留".into(),
                    ],
                    vec![
                        "更新内容来自 GitHub 仓库最新清单，插件将以当前用户权限执行".into(),
                        "确认前不会修改已安装插件".into(),
                    ],
                );
                Ok(plan)
            }
            "plan_uninstall_plugin" => {
                let Some(plugin_id) = str_arg("plugin_id") else {
                    return Err("缺少 plugin_id".into());
                };
                let Some(info) = self
                    .plugins
                    .plugins
                    .iter()
                    .find(|p| p.id() == Some(plugin_id.as_str()))
                    .cloned()
                else {
                    return Err(format!(
                        "找不到已安装插件「{plugin_id}」；请先调用 list_plugins。"
                    ));
                };
                if !self.plugins.can_uninstall(&plugin_id) {
                    return Err(format!(
                        "插件「{plugin_id}」不在 AppDock 受管插件目录中，无法通过 MCP 卸载"
                    ));
                }
                let mut lines = vec![
                    format!("插件：{}（{plugin_id}）", info.display_name()),
                    format!("安装目录：{}", info.dir.display()),
                    format!(
                        "数据目录：{}（卸载后保留）",
                        appdock_core::plugins::default_plugin_data_dir(&plugin_id).display()
                    ),
                    "确认后将删除该插件的受管安装目录与来源记录".into(),
                ];
                if let Some(manifest) = &info.manifest {
                    lines.insert(1, format!("版本：v{}", manifest.version));
                }
                let plan = self.ai_new_plan(
                    ai::AiPlanKind::UninstallPlugin {
                        plugin_id: plugin_id.clone(),
                    },
                    format!("卸载插件 {}", info.display_name()),
                    "卸载插件属于不可撤销操作，需要在 AppDock 原生确认弹窗中由用户确认后才执行。".into(),
                    lines,
                    vec![
                        "卸载会删除受管插件目录，无法在应用内恢复".into(),
                        "插件私有数据目录会保留，不会删除笔记等数据".into(),
                    ],
                );
                Ok(plan)
            }
            "plan_updates" => {
                let all = args.get("all").and_then(|v| v.as_bool()).unwrap_or(false);
                let want: Vec<String> = args
                    .get("winget_ids")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                if !all && want.is_empty() {
                    return Err("请提供 winget_ids 或 all=true".into());
                }
                let mut chosen: Vec<(String, String, String, String)> = Vec::new();
                {
                    let dock = &self.dock;
                    for u in dock.update_entries() {
                        let idle = dock.active_update.as_deref() != Some(u.winget_id.as_str())
                            && !dock.is_queued(&u.winget_id);
                        if idle && (all || want.contains(&u.winget_id)) {
                            chosen.push((
                                u.winget_id.clone(),
                                u.name.clone(),
                                u.current_label(),
                                u.available_label(),
                            ));
                        }
                    }
                }
                if !all {
                    for id in &want {
                        if !chosen.iter().any(|c| &c.0 == id) {
                            return Err(format!("winget_id「{id}」不在当前空闲可更新列表中；请先调用 list_updates"));
                        }
                    }
                }
                if chosen.is_empty() {
                    return Err("当前没有空闲的可更新软件（可能正在检查或更新中）".into());
                }
                let lines: Vec<String> = chosen
                    .iter()
                    .map(|(_, name, cur, av)| format!("{name}: {cur} → v{av}"))
                    .collect();
                let winget_ids: Vec<String> = chosen.iter().map(|c| c.0.clone()).collect();
                let summary = format!(
                    "将运行 winget 依次更新 {} 个软件；执行前需要用户在 AppDock 原生确认弹窗确认。",
                    winget_ids.len()
                );
                let plan = self.ai_new_plan(
                    ai::AiPlanKind::Update { winget_ids },
                    format!("更新 {} 个软件", chosen.len()),
                    summary,
                    lines,
                    vec![
                        "更新由 winget 执行，可能弹出管理员权限提示（UAC）".into(),
                        "不会自动结束正在运行的软件；部分软件更新后需要重启".into(),
                        "确认后任务进度在 AppDock 活动中心 / 更新中心查看".into(),
                    ],
                );
                Ok(plan)
            }
            "plan_uninstall_app" => {
                let Some(app_id) = str_arg("app_id") else {
                    return Err("缺少 app_id".into());
                };
                let Some(app) = self.dock.app(&app_id).cloned() else {
                    return Err(format!("找不到软件「{app_id}」；请先调用 list_apps。"));
                };
                if !app.has_uninstall() {
                    return Err(format!("{} 没有提供卸载程序，无法卸载", app.name));
                }
                if self.dock.is_uninstalling(&app_id) || self.dock.is_app_upgrading(&app_id) {
                    return Err(format!("{} 正在卸载或更新中，暂时不能再次卸载", app.name));
                }
                let mut lines = vec![format!("软件：{}", app.name)];
                if !app.publisher.trim().is_empty() {
                    lines.push(format!("发布者：{}", app.publisher));
                }
                if !app.version.trim().is_empty() {
                    lines.push(format!("当前版本：v{}", app.version.trim()));
                }
                lines.push("确认后将在 AppDock 原生确认之后运行软件自带的卸载程序，完成后自动重新扫描。".into());
                let plan = self.ai_new_plan(
                    ai::AiPlanKind::Uninstall { app_id: app_id.clone() },
                    format!("卸载 {}", app.name),
                    "卸载属于不可撤销操作，必须由用户确认后才会执行。".into(),
                    lines,
                    vec![
                        "卸载不可撤销，可能移除软件及其数据".into(),
                        "卸载程序由软件自身提供，可能弹出确认窗口或管理员权限提示（UAC）".into(),
                    ],
                );
                Ok(plan)
            }
            "plan_stop_app" => {
                let Some(app_id) = str_arg("app_id") else {
                    return Err("缺少 app_id".into());
                };
                let Some(app) = self.dock.app(&app_id).cloned() else {
                    return Err(format!("找不到软件「{app_id}」"));
                };
                if !self.dock.is_running(&app_id) {
                    return Err(format!("{} 当前没有在运行", app.name));
                }
                let plan = self.ai_new_plan(
                    ai::AiPlanKind::StopApp { app_id: app_id.clone() },
                    format!("结束运行 {}", app.name),
                    "将结束当前运行中的软件；如果软件有未保存内容可能丢失。".into(),
                    vec![
                        format!("软件：{}", app.name),
                        "当前状态：运行中".into(),
                        "确认后由 AppDock 结束该软件进程".into(),
                    ],
                    vec!["未保存的工作可能丢失；未确认前不会做任何更改".into()],
                );
                Ok(plan)
            }
            "confirm_plan" => {
                let Some(plan_id) = str_arg("plan_id") else {
                    return Err("缺少 plan_id".into());
                };
                let Some(plan) = self.ai_plans.iter().find(|p| p.id == plan_id).cloned() else {
                    return Err("找不到该计划（可能已过期或已被使用）；请重新生成计划".into());
                };
                if plan.expires_at <= self.dock.clock {
                    self.ai_plans.retain(|p| p.id != plan_id);
                    return Err("该计划已过期，请重新生成计划".into());
                }
                if let Some(current) = self.ai_confirm.clone() {
                    return Err(format!(
                        "已有待确认的 AI 请求（{current}）；请先在 AppDock 确认或取消"
                    ));
                }
                if matches!(plan.kind, ai::AiPlanKind::Uninstall { .. }) && self.dock.modal_app.is_some() {
                    return Err("AppDock 当前有未处理的卸载确认窗口，请先处理".into());
                }
                self.ai_confirm = Some(plan_id.clone());
                Ok(json!({
                    "status": "pending_confirmation",
                    "plan_id": plan_id,
                    "title": plan.title,
                    "note": "已在 AppDock 打开原生确认弹窗，等待用户点击确认或取消；确认前不会执行任何更改。"
                }))
            }
            other => Err(format!("未知工具「{other}」；请使用 tools/list 查看可用工具。")),
        }
    }
}

enum AiPluginOrigin {
    Local { dir: std::path::PathBuf },
    GitHub { source: appdock_core::github::GitHubSource },
}

struct AiPluginCandidate {
    origin: Option<AiPluginOrigin>,
    manifest: Option<appdock_core::plugins::PluginManifest>,
    error: Option<String>,
}

impl AiPluginCandidate {
    fn source_label(&self) -> String {
        match &self.origin {
            Some(AiPluginOrigin::Local { dir }) => format!("本地 · {}", dir.display()),
            Some(AiPluginOrigin::GitHub { source }) => format!("GitHub · {}", source.display()),
            None => "未知来源".into(),
        }
    }
}

fn ai_resolve_plugin_source(
    input: &str,
) -> Result<Vec<AiPluginCandidate>, String> {
    let trimmed = input.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return Err("插件来源不能为空".into());
    }
    if crate::plugin_market::should_scan_local_source(trimmed) {
        let path = crate::plugin_market::local_source_path(trimmed);
        let (_root, entries) = appdock_core::plugins::scan_local_plugin_dir(&path)
            .map_err(|e| format!("扫描本地插件来源失败：{e}"))?;
        return Ok(entries
            .into_iter()
            .map(|entry| AiPluginCandidate {
                origin: entry
                    .manifest
                    .as_ref()
                    .map(|_| AiPluginOrigin::Local { dir: entry.dir.clone() }),
                manifest: entry.manifest,
                error: entry.error,
            })
            .collect());
    }
    let source = appdock_core::github::GitHubSource::parse(trimmed)
        .map_err(|e| format!("无法识别为本地目录或 GitHub 地址：{e}"))?;
    let discovery = appdock_core::github::discover_repo_plugins(&source)?;
    let mut out: Vec<AiPluginCandidate> = discovery
        .plugins
        .into_iter()
        .map(|plugin| AiPluginCandidate {
            origin: Some(AiPluginOrigin::GitHub {
                source: plugin.source,
            }),
            manifest: Some(plugin.manifest),
            error: None,
        })
        .collect();
    for error in discovery.errors {
        out.push(AiPluginCandidate {
            origin: None,
            manifest: None,
            error: Some(error),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod preference_tests {
    use super::*;

    #[test]
    fn mcp_plugin_tools_scan_source_and_plan_local_install() {
        let base = std::env::temp_dir().join(format!(
            "appdock-mcp-plugin-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let plugin_dir = base.join("plugins").join("demo");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.json"),
            r#"{"id":"mcp.demo","name":"MCP 演示","version":"1.0.0","apiVersion":1,"entry":["node","main.js"],"widgets":[{"id":"main","title":"Main"}]}"#,
        )
        .unwrap();
        std::fs::write(
            base.join("appdock-plugins.json"),
            r#"{"schemaVersion":1,"plugins":[{"path":"plugins/demo"}]}"#,
        )
        .unwrap();

        let mut state = AppState::default();
        let scan = state
            .ai_execute_tool(
                "scan_plugin_source",
                &json!({"source": base.display().to_string()}),
            )
            .unwrap();
        assert_eq!(scan["count"], 1, "{scan}");
        assert_eq!(scan["plugins"][0]["plugin_id"], "mcp.demo", "{scan}");

        let plan = state
            .ai_execute_tool(
                "plan_install_plugin",
                &json!({"source": base.display().to_string()}),
            )
            .unwrap();
        assert_eq!(plan["status"], "awaiting_confirmation", "{plan}");
        assert!(plan["plan_id"].is_string(), "{plan}");

        let missing = state
            .ai_execute_tool("get_plugin", &json!({"plugin_id": "missing.plugin"}))
            .unwrap_err();
        assert!(missing.contains("找不到"), "{missing}");

        let _ = std::fs::remove_dir_all(&base);
    }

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
    fn plugin_action_failed_goes_to_global_toast_and_activity_center() {
        use crate::plugins::PluginActivityEvent;
        let mut s = AppState::default();
        s.activity.disable_persist();
        s.activity.messages.clear();
        s.dock.toasts.clear();
        let events = vec![PluginActivityEvent::ActionFailed {
            plugin_id: "weather.forecast".into(),
            plugin_name: "天气".into(),
            action: "add".into(),
            error: "[invalid_city] 请输入城市名，例如 上海".into(),
        }];
        assert!(s.apply_plugin_activity_events(events));
        // 全局 Toast：一条 warn 提示，带原因摘要
        assert!(
            s.dock
                .toasts
                .iter()
                .any(|t| t.kind == ToastKind::Warn
                    && t.text.contains("天气")
                    && t.text.contains("请输入城市名")),
            "action failure must push a global toast, got {:?}",
            s.dock.toasts
        );
        // 活动中心记录仍保留
        assert!(s
            .activity
            .messages
            .iter()
            .any(|m| m.key.as_deref() == Some("plugin-action-error-weather.forecast-add")
                && m.level == ActivityLevel::Error));
    }

    #[test]
    fn uninstall_flow_syncs_task_and_messages_to_activity_center() {
        let mut s = AppState::default();
        s.activity.disable_persist();
        s.activity.messages.clear();
        s.activity.tasks.clear();

        s.dock.uninstalling.push("reg-a".into());
        assert!(s.poll_host_activity());
        assert!(s
            .activity
            .tasks
            .iter()
            .any(|t| t.title == "卸载 reg-a" && t.is_active()));
        s.dock.uninstalling.clear();
        s.dock.uninstall_log.push(appdock_core::UninstallRecord {
            id: "reg-a".into(),
            name: "Alpha".into(),
            outcome: UninstallOutcome::Removed,
            at: 1.0,
        });
        assert!(s.poll_host_activity());
        assert_eq!(s.activity.active_task_count(), 0);
        assert!(s.activity.messages.iter().any(|m| {
            m.key.as_deref() == Some("uninstall-result-reg-a")
                && m.title == "已卸载 Alpha"
                && m.level == ActivityLevel::Success
        }));

        s.dock.uninstalling.push("reg-b".into());
        assert!(s.poll_host_activity());
        s.dock.uninstalling.clear();
        s.dock.uninstall_log.push(appdock_core::UninstallRecord {
            id: "reg-b".into(),
            name: "Beta".into(),
            outcome: UninstallOutcome::NotRemoved(Some("退出码 1".into())),
            at: 2.0,
        });
        assert!(s.poll_host_activity());
        assert!(s.activity.messages.iter().any(|m| {
            m.key.as_deref() == Some("uninstall-result-reg-b")
                && m.title == "卸载 Beta 失败"
                && m.level == ActivityLevel::Error
        }));
        assert!(s.dock.toasts.is_empty());
    }

    #[test]
    fn fullscreen_zoom_scales_existing_ui_by_window_size() {
        assert_eq!(theme::Viewport::new(1440.0, 900.0).fullscreen_zoom(), 1.0);
        assert_eq!(theme::Viewport::new(1280.0, 720.0).fullscreen_zoom(), 1.0);
        assert!((theme::Viewport::new(1920.0, 1080.0).fullscreen_zoom() - 1.2).abs() < 1e-6);
        assert!((theme::Viewport::new(2560.0, 1440.0).fullscreen_zoom() - 1.6).abs() < 1e-6);
        assert!((theme::Viewport::new(3440.0, 1440.0).fullscreen_zoom() - 1.6).abs() < 1e-6);
        assert_eq!(theme::Viewport::new(7680.0, 4320.0).fullscreen_zoom(), 2.4);
        assert_eq!(theme::Viewport::new(f32::NAN, 1080.0).fullscreen_zoom(), 1.0);
    }

    #[test]
    fn wallpaper_veil_depends_only_on_background_settings() {
        // 遮罩透明度只由背景亮度决定，不接收明暗/配色主题参数。
        assert_eq!(theme::wallpaper_veil_alpha(WallpaperBrightness::Clear), 0.0);
        assert_eq!(theme::wallpaper_veil_alpha(WallpaperBrightness::Standard), 0.14);
        assert_eq!(theme::wallpaper_veil_alpha(WallpaperBrightness::Soft), 0.30);
    }

    #[test]
    fn custom_wallpaper_loads_and_panel_exposes_custom_entry() {
        use rune::{Env, Runtime};

        let icon = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/icon.png");
        assert!(icon.is_file(), "test image exists: {}", icon.display());
        let mut s = AppState::default();
        s.console.wallpaper_source = WallpaperSource::Custom;
        s.console.wallpaper_custom = Some(icon.to_string_lossy().into_owned());
        assert!(s.wallpaper_pixels().is_some(), "custom image loads as background");

        s.console.wallpaper_source = WallpaperSource::Solid;
        assert!(s.wallpaper_pixels().is_none(), "solid background skips image loading");

        s.console.wallpaper_custom = Some("Z:\\definitely-missing\\bg.png".into());
        s.console.wallpaper_source = WallpaperSource::Custom;
        assert!(s.wallpaper_pixels().is_none(), "missing custom image falls back to none");

        let mut s = AppState::default();
        s.console.background_open = true;
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let keys: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.key)
            .collect();
        assert!(keys.iter().any(|key| key == "bg-variant-system"));
        assert!(keys.iter().any(|key| key == "bg-variant-2"));
        assert!(keys.iter().any(|key| key == "bg-variant-3"));
        assert!(keys.iter().any(|key| key == "bg-brightness-clear"));
        assert!(keys.iter().any(|key| key == "bg-brightness-standard"));
        assert!(keys.iter().any(|key| key == "bg-brightness-soft"));
        assert!(keys.iter().any(|key| key == "bg-custom-pick"));
    }

    #[test]
    fn ui_opacity_preference_validates_and_clamps() {
        assert_eq!(Preferences::default().ui_opacity, theme::DEFAULT_UI_OPACITY);
        assert_eq!(Preferences::parse("ui_opacity=0.5\n").ui_opacity, 0.5);
        assert_eq!(
            Preferences::parse("ui_opacity=0.05\n").ui_opacity,
            theme::MIN_UI_OPACITY
        );
        assert_eq!(Preferences::parse("ui_opacity=2\n").ui_opacity, 1.0);
        assert_eq!(
            Preferences::parse("ui_opacity=abc\n").ui_opacity,
            theme::DEFAULT_UI_OPACITY
        );
        assert_eq!(
            Preferences::parse("ui_opacity=NaN\n").ui_opacity,
            theme::DEFAULT_UI_OPACITY
        );
    }

    #[test]
    fn preferences_roundtrip_and_tolerate_noise() {
        let p = Preferences {
            theme: ThemeMode::Dark,
            color_theme: theme::ColorTheme::Forest,
            plugin_theme: Some(PluginThemeRef::new("theme.aurora", "aurora")),
            auto_check_updates: false,
            watch_running: true,
            show_store_apps: false,
            motion: MotionPref::Reduce,
            ui_opacity: 0.65,
            language: "en-US".to_string(),
            ai_enabled: false,
            assistant_model: String::new(),
            layout_tidy_animation: true,
            layout_tidy_speed: 0.7,
            telemetry_enabled: false,
            desktop_host: desktop_host::Host::WorkArea,
            desktop_display: Some((1920, 0)),
            preview_show_dock: false,
            preview_show_assistant: false,
            dock_reorder: false,
            dock_running: true,
            onboarding_done: false,
            mcp_permission_mode: ai::McpPermissionMode::Full,
            mcp_tool_overrides: std::collections::HashMap::from([
                ("plan_updates".to_string(), "direct".to_string()),
                ("add_widget".to_string(), "confirm".to_string()),
            ]),
        };
        let text = p.serialize();
        assert_eq!(Preferences::parse(&text), p);
        // Retired window-mode key is ignored without affecting the unified display host.
        assert_eq!(
            Preferences::parse("window_mode=desktop\n").desktop_host,
            desktop_host::Host::Application
        );

        let messy = "# comment\nunknown=1\ntheme=light\ncolor_theme=rose\nwatch_running=no\nshow_store_apps=maybe\nauto_check_updates=1\n";
        let parsed = Preferences::parse(messy);
        assert_eq!(parsed.theme, ThemeMode::Light);
        assert_eq!(parsed.color_theme, theme::ColorTheme::Rose);
        assert!(parsed.plugin_theme.is_none());
        assert!(!parsed.watch_running);
        assert!(parsed.auto_check_updates);
        // 非法值保持默认
        assert!(parsed.show_store_apps);
        assert_eq!(Preferences::parse("").theme, ThemeMode::System);
        assert!(Preferences::parse("").onboarding_done);
        assert!(!Preferences::parse("onboarding_done=0\n").onboarding_done);
        assert!(Preferences::parse("onboarding_done=1\n").onboarding_done);
        // 只有尚无 settings.ini 的全新安装才标记为待引导；旧配置缺少该键时视为已完成。
        assert!(
            !Preferences::load_from(Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "missing"
            )))
            .onboarding_done
        );
        assert!(Preferences::load_from(Ok(String::new())).onboarding_done);
        assert_eq!(
            Preferences::parse("plugin_theme=theme.aurora:aurora\n").plugin_theme,
            Some(PluginThemeRef::new("theme.aurora", "aurora"))
        );
        assert!(Preferences::parse("plugin_theme=broken\n").plugin_theme.is_none());
        assert_eq!(
            Preferences::parse("desktop_host=workarea\npreview_show_dock=0\npreview_show_assistant=no\n"),
            Preferences {
                desktop_host: desktop_host::Host::WorkArea,
                preview_show_dock: false,
                preview_show_assistant: false,
                ..Preferences::default()
            }
        );
        assert_eq!(
            Preferences::parse("desktop_host=unknown\n").desktop_host,
            desktop_host::Host::Application
        );
        // Retired compact-bar key is ignored without resetting the new desktop host.
        assert_eq!(
            Preferences::parse("secondary_fill=1\n").desktop_host,
            desktop_host::Host::Application
        );
        assert_eq!(
            Preferences::parse("desktop_display=1920,-120\n").desktop_display,
            Some((1920, -120))
        );
        assert_eq!(
            Preferences::parse("desktop_display=bad\n").desktop_display,
            None
        );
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
    fn missing_plugin_theme_falls_back_and_reports_once() {
        let mut s = AppState::default();
        s.activity.disable_persist();
        s.dock.toasts.clear();
        s.prefs.color_theme = theme::ColorTheme::Ocean;
        s.prefs.plugin_theme = Some(PluginThemeRef::new("missing.theme", "aurora"));
        assert!(s.active_plugin_theme().is_none());
        let err = s.plugin_theme_error().expect("missing plugin theme error");
        assert!(err.contains("missing.theme/aurora"), "err={err}");
        assert!(err.contains("未安装"), "err={err}");
        assert!(s.sync_plugin_theme());
        let toast = s
            .dock
            .toasts
            .iter()
            .find(|t| t.text == "插件主题不可用，已回退内置配色")
            .expect("fallback toast");
        assert!(!toast.sticky, "警告提示默认按 TTL 自动消失");
        // 同一个错误不重复提示，但错误清除时状态会变化且移除旧提示。
        assert!(!s.sync_plugin_theme());
        assert_eq!(s.dock.toasts.len(), 1);
        s.prefs.plugin_theme = None;
        assert!(s.sync_plugin_theme());
        assert!(s.plugin_theme_error().is_none());
        assert!(s.dock.toasts.is_empty());
    }

    #[test]
    fn activity_storage_errors_use_unified_notice() {
        let mut s = AppState::default();
        s.activity.disable_persist();
        s.dock.toasts.clear();
        s.activity.persist_error = Some("磁盘只读".into());
        assert!(s.sync_activity_storage_error());
        let toast = s
            .dock
            .toasts
            .iter()
            .find(|t| t.text == "活动记录读写失败，详情见提示")
            .expect("activity storage toast");
        assert!(toast.sticky);
        assert!(!s.sync_activity_storage_error());
        s.activity.persist_error = None;
        assert!(s.sync_activity_storage_error());
        assert!(s.dock.toasts.is_empty());
    }

    #[test]
    fn scans_local_plugin_directory_and_parent_for_preview() {
        let base = std::env::temp_dir().join(format!(
            "appdock-ui-local-dir-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&base);
        let single = base.join("single");
        let parent = base.join("parent");
        let child = parent.join("child");
        let broken = parent.join("broken");
        let empty = base.join("empty");
        std::fs::create_dir_all(&single).unwrap();
        std::fs::create_dir_all(&child).unwrap();
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::create_dir_all(&empty).unwrap();
        let base_manifest: Value = serde_json::from_str(
            r#"{"id":"local.single","name":"本地单插件","version":"1.0.0","apiVersion":1,"entry":["node","main.js"],"widgets":[{"id":"main","title":"Main"}]}"#,
        )
        .unwrap();
        std::fs::write(
            single.join("plugin.json"),
            serde_json::to_string(&base_manifest).unwrap(),
        )
        .unwrap();
        let child_manifest: Value = serde_json::from_str(
            r#"{"id":"local.child","name":"子目录插件","version":"2.0.0","apiVersion":1,"entry":["node","main.js"],"widgets":[{"id":"main","title":"Main"}]}"#,
        )
        .unwrap();
        std::fs::write(
            child.join("plugin.json"),
            serde_json::to_string(&child_manifest).unwrap(),
        )
        .unwrap();
        let broken_manifest: Value = serde_json::from_str(
            r#"{"id":"local.broken","name":"损坏插件","version":"1.0.0","apiVersion":1,"themes":[{"id":"t","name":"T","dark":{},"light":{}}]}"#,
        )
        .unwrap();
        std::fs::write(
            broken.join("plugin.json"),
            serde_json::to_string(&broken_manifest).unwrap(),
        )
        .unwrap();

        let (root, entries) = scan_local_plugin_dir(&single).unwrap();
        assert!(root.ends_with("single"));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].manifest.as_ref().unwrap().id, "local.single");

        let (_root, entries) = scan_local_plugin_dir(&parent).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().any(|e| e
            .manifest
            .as_ref()
            .is_some_and(|m| m.id == "local.child")));
        assert!(entries.iter().any(|e| {
            e.manifest.is_none()
                && e.error.as_deref().is_some_and(|err| err.contains("缺少"))
        }));

        let err = scan_local_plugin_dir(&empty).unwrap_err();
        assert!(err.contains("plugin.json"), "err={err}");

        // 多插件集合仓库根目录（appdock-plugins.json）也能直接添加。
        let repo = base.join("repo");
        let nested = repo.join("plugins").join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(
            repo.join("appdock-plugins.json"),
            r#"{"schemaVersion":1,"plugins":[{"path":"plugins/nested"}]}"#,
        )
        .unwrap();
        let nested_manifest: Value = serde_json::from_str(
            r#"{"id":"local.nested","name":"集合插件","version":"1.0.0","apiVersion":1,"entry":["node","main.js"],"widgets":[{"id":"main","title":"Main"}]}"#,
        )
        .unwrap();
        std::fs::write(
            nested.join("plugin.json"),
            serde_json::to_string(&nested_manifest).unwrap(),
        )
        .unwrap();
        let (repo_root, repo_entries) = scan_local_plugin_dir(&repo).unwrap();
        assert!(repo_root.ends_with("repo"));
        assert_eq!(repo_entries.len(), 1);
        assert_eq!(
            repo_entries[0].manifest.as_ref().unwrap().id,
            "local.nested"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn direct_drag_available_without_entering_edit_mode() {
        let mut s = AppState::default();
        s.console.items = vec![console::DeskItem {
            id: 99,
            kind: console::DeskItemKind::System,
            w: 3,
            h: 2,
        }];
        s.console.edit_mode = false;
        s.console.slots.clear();
        s.console.grid_size = console::GridSize::Medium;
        s.console.drag = None;
        s.console_begin_drag(99, [10.0, 10.0], true);
        let drag = s.console.drag.as_ref().expect("normal drag state");
        assert!(drag.active);
        assert_eq!(drag.item_id, 99);
        let mut tx = rune::Tx::default();
        s.console_update_drag([20.0, 10.0], &mut tx);
        s.console_end_drag(true, &mut tx);
        assert!(s.console.drag.is_none());
        assert!(!s.console.edit_mode);
    }

    /// 缩小放置测试环境：大档网格 10 列（宽度由调用方 root_rect 决定），行数按窗口高度推导。
    fn shrink_place_state() -> (AppState, rune::Tx, (), console::DeskLayout) {
        crate::theme::set_view_zoom(1.0);
        let mut s = AppState::default();
        s.console.root_rect = [0.0, 66.0, 2300.0, 1600.0];
        s.console.pinned_apps.clear();
        s.console.edit_mode = false;
        s.console.slots.clear();
        s.console.grid_size = console::GridSize::Large;
        s.console.page = 0;
        s.console.items = vec![
            console::DeskItem {
                id: 99,
                kind: console::WidgetKind::Music.item_kind(),
                w: 4,
                h: 3,
            },
            console::DeskItem {
                id: 100,
                kind: console::DeskItemKind::Folder {
                    name: "右侧".into(),
                    apps: vec!["a".into(), "b".into()],
                },
                w: 4,
                h: 2,
            },
        ];
        s.console.freeze_slots();
        let layout = s.console.layout();
        (s, rune::Tx::default(), (), layout)
    }

    #[test]
    fn shrink_place_requires_dwell_in_blocked_area_then_applies_smaller_size() {
        // 测试网格列数不低（≥4）：由窗口宽度推导。用大窗口确保能放下 4×3 的测试项。
        // 99 = 4x3 组件（最小 3x2）；100 = 4x3 文件夹固定在 (6,0)。
        // 期望落点 (2,0)：4x3 占 (2..6, 0..3) 压到 100 的 col 6（0..3 行），放不下；
        // 逐级缩小后的 3x2 占 (2..5, 0..2) 不压 → 可缩为 3x2。
        let (mut s, mut tx, _, _) = shrink_place_state();
        s.console.items[0].w = 4;
        s.console.items[0].h = 3;
        s.console.items[1].w = 4;
        s.console.items[1].h = 3;
        s.console.items[1].kind = console::DeskItemKind::Folder {
            name: "占位".into(),
            apps: vec!["a".into(), "b".into()],
        };
        let m = s.console.layout().metrics;
        assert!(m.cols >= 10 && m.rows >= 6, "实际 {}×{}", m.cols, m.rows);
        s.console.slots.clear();
        s.console.slots.insert(99, console::GridSlot { page: 0, col: 0, row: 0 });
        s.console.slots.insert(100, console::GridSlot { page: 0, col: 6, row: 0 });
        let layout = s.console.layout();
        let placed100 = layout.placed(100).expect("100 已落位").clone();
        assert_eq!((placed100.x, placed100.y, placed100.w, placed100.h), (6, 0, 4, 3));
        assert!(layout.placed(99).is_some());
        let pitch = layout.metrics.cell + layout.metrics.gap;
        // 期望格取第 4 列：4×3 占 (4..8) 压到 (6,0) 的 100 放不下；逐级缩到 3×2 占 (4..7)… 仍压到，
        // 所以取第 2 列：4×3 占 (2..6) 不压 100（6 起），原尺寸能放 → 不能触发缩小。
        // 正确选点：期望格 (3,0) 时 4×3 占 (3..7) 压到 100；3×3 占 (3..6) 不压 → 缩为 3×3。
        let pointer = [
            layout.grid_x + 3.0 * pitch + 12.0,
            layout.grid_y + 12.0,
        ];
        let start = [layout.grid_x + 12.0, layout.grid_y + 12.0];
        s.dock.clock = 10.0;
        s.console_begin_drag(99, start, true);
        s.console_update_drag(pointer, &mut tx);
        let drag = s.console.drag.as_ref().unwrap();
        // 期望格 (3,0)：4×3 占 (3..7) 压到 (6,0) 的 100，放不下；逐级缩一档 3×2 占 (3..6) 不压 → 3×2。
        let f = drag.shrink_fit.expect("期望格 (3,0) 处 4×3 放不下、3×2 可放");
        assert_eq!((f.0, f.1), (3, 2));
        assert_eq!((f.2.col, f.2.row), (3, 0));
        s.console_end_drag(true, &mut tx);

        // 期望格 (6,0)：落在 (6..10) 的 100 上，4×3、3×3、3×2 都会压到，
        // 连最小尺寸 3×2 都放不下 → shrink_fit = None、shrink_full。
        let (mut s, mut tx, _, _) = shrink_place_state();
        s.console.items[0].w = 4;
        s.console.items[0].h = 3;
        s.console.items[1].w = 4;
        s.console.items[1].h = 3;
        s.console.items[1].kind = console::DeskItemKind::Folder {
            name: "占位".into(),
            apps: vec!["a".into(), "b".into()],
        };
        s.console.slots.clear();
        s.console.slots.insert(99, console::GridSlot { page: 0, col: 0, row: 0 });
        s.console.slots.insert(100, console::GridSlot { page: 0, col: 6, row: 0 });
        let layout = s.console.layout();
        let pitch = layout.metrics.cell + layout.metrics.gap;
        // 期望格 (6,0)：取 12px 抓取偏移，保证换算稳定落在第 6 列（100 的正上方）。
        let pointer = [
            layout.grid_x + 6.0 * pitch + 12.0,
            layout.grid_y + 12.0,
        ];
        let start = [layout.grid_x + 12.0, layout.grid_y + 12.0];
        s.dock.clock = 10.0;
        s.console_begin_drag(99, start, true);
        s.console_update_drag(pointer, &mut tx);
        let drag = s.console.drag.as_ref().unwrap();
        assert!(
            drag.shrink_fit.is_none(),
            "期望格 (6,0) 连最小尺寸 3×2 都放不下，不应识别为可缩小，实际 {:?}",
            drag.shrink_fit
        );
        assert!(drag.shrink_full, "连最小尺寸也放不下应给出提示");
        s.console_end_drag(true, &mut tx);

        // 再验证可缩小的情形：期望格 (2,0)，4×3 放不下但 3×2 可放。
        let (mut s, mut tx, _, _) = shrink_place_state();
        s.console.items[0].w = 4;
        s.console.items[0].h = 3;
        s.console.items[1].w = 4;
        s.console.items[1].h = 3;
        s.console.items[1].kind = console::DeskItemKind::Folder {
            name: "占位".into(),
            apps: vec!["a".into(), "b".into()],
        };
        s.console.slots.clear();
        s.console.slots.insert(99, console::GridSlot { page: 0, col: 0, row: 0 });
        s.console.slots.insert(100, console::GridSlot { page: 0, col: 6, row: 0 });
        let layout = s.console.layout();
        let pitch = layout.metrics.cell + layout.metrics.gap;
        // 期望格 (3,0)：4×3 占 (3..7) 压到 100 的 col6，放不下；缩一档 3×2 占 (3..6) 不压。
        let pointer = [
            layout.grid_x + 3.0 * pitch + 12.0,
            layout.grid_y + 12.0,
        ];
        let start = [layout.grid_x + 12.0, layout.grid_y + 12.0];
        s.dock.clock = 10.0;
        s.console_begin_drag(99, start, true);
        s.console_update_drag(pointer, &mut tx);
        let drag = s.console.drag.as_ref().unwrap();
        let fit = drag.shrink_fit.unwrap_or_else(|| {
            panic!(
                "应识别为可缩小放置（期望格约 ({},{})，100 在 ({},{},{},{})）",
                (((pointer[0] - drag.grab_offset[0]) - layout.grid_x) / pitch).round(),
                (((pointer[1] - drag.grab_offset[1]) - layout.grid_y) / pitch).round(),
                layout.placed(100).unwrap().x,
                layout.placed(100).unwrap().y,
                layout.placed(100).unwrap().w,
                layout.placed(100).unwrap().h,
            )
        });
        assert_eq!((fit.0, fit.1), (3, 2), "期望格 (3,0) 处 4×3 放不下，3×2 可放");
        assert!(!drag.shrink_applied, "缩小放置必须等停留计时到点");

        // 未到停留时间：仍按原尺寸就近找空位，且不缩小。
        s.dock.clock = 10.0 + console::DRAG_SHRINK_DWELL * 0.5;
        assert!(!s.poll_console_drag_edge(&mut tx));
        let drag = s.console.drag.as_ref().unwrap();
        assert!(!drag.shrink_applied);
        let unsnapped = drag.snap_slot.expect("原尺寸就近空位");
        assert_ne!((unsnapped.col, unsnapped.row), (3, 0));

        // 停够时间：按缩小后的尺寸落在期望格 (3,0)。
        s.dock.clock = 10.0 + console::DRAG_SHRINK_DWELL + 0.01;
        assert!(s.poll_console_drag_edge(&mut tx));
        let drag = s.console.drag.as_ref().unwrap();
        assert!(drag.shrink_applied);
        let fit = drag.shrink_fit.unwrap();
        let slot = drag.snap_slot.expect("缩小落点预览");
        assert_eq!((slot.col, slot.row), (3, 0));
        assert!(
            layout.slot_fits(slot, fit.0 as usize, fit.1 as usize, Some(99)),
            "缩小落点必须放得下且不压到其他项"
        );

        // 松手后按缩小尺寸放置并持久化为 fit，其余项位置不变。
        let other_before = layout.placed(100).unwrap().clone();
        s.console_end_drag_inner(false, false, &mut tx);
        let item = s.console.item(99).unwrap();
        assert_eq!((item.w, item.h), (fit.0, fit.1));
        let after = s.console.layout();
        let landed = after.placed(99).unwrap().clone();
        assert_eq!(
            (landed.x, landed.y, landed.w, landed.h),
            (slot.col, slot.row, fit.0 as usize, fit.1 as usize)
        );
        let other_after = after.placed(100).unwrap();
        assert_eq!(
            (other_after.x, other_after.y, other_after.w, other_after.h),
            (other_before.x, other_before.y, other_before.w, other_before.h),
            "缩略放置不得移动其他项"
        );
    }

    #[test]
                fn shrink_place_moves_and_resets_timer() {
        // 10×7 网格：99 是音乐组件 3×3（最小 3×2），在 (0,0)；100 是 3×2 文件夹固定在第 4 列第 2 行起（占 4..6 列、2..3 行）。
        // 期望落点 (4,0)：3×3 占 (4..6, 0..2) 压到 100 的 (4..6, 2)，放不下；
        // 逐级压高成 3×2 占 (4..6, 0..1) 不压 100 → 可缩为 3×2。
        let (mut s, mut tx, _, _) = shrink_place_state();
        s.console.items[0].w = 3;
        s.console.items[0].h = 3;
        s.console.items[1].w = 3;
        s.console.items[1].h = 2;
        s.console.items[1].kind = console::DeskItemKind::Folder {
            name: "下侧".into(),
            apps: vec!["a".into(), "b".into()],
        };
        s.console.slots.clear();
        s.console.slots.insert(99, console::GridSlot { page: 0, col: 0, row: 0 });
        s.console.slots.insert(100, console::GridSlot { page: 0, col: 4, row: 2 });
        let layout = s.console.layout();
        let placed100 = layout.placed(100).expect("100 已落位").clone();
        assert_eq!((placed100.x, placed100.y, placed100.w, placed100.h), (4, 2, 3, 2));
        assert!(layout.placed(99).is_some());
        let m = layout.metrics;
        let pitch = m.cell + m.gap;
        let start = [layout.grid_x + 12.0, layout.grid_y + 12.0];
        let pointer = [layout.grid_x + 4.0 * pitch + 12.0, layout.grid_y + 12.0];
        s.dock.clock = 5.0;
        s.console_begin_drag(99, start, true);
        s.console_update_drag(pointer, &mut tx);
        let drag = s.console.drag.as_ref().unwrap();
        let fit = drag
            .shrink_fit
            .expect("期望格 (4,0) 处 3×3 放不下、3×2 可放");
        assert_eq!((fit.0, fit.1), (3, 2));
        assert_eq!((fit.2.col, fit.2.row), (4, 0));
        // 未到停留时间：仍按原尺寸就近找空位，不缩小。
        s.dock.clock = 5.0 + console::DRAG_SHRINK_DWELL * 0.5;
        assert!(!s.poll_console_drag_edge(&mut tx));
        assert!(!s.console.drag.as_ref().unwrap().shrink_applied);
        // 移动超过容差：缩小计时重置为移动时刻。
        s.console_update_drag([pointer[0] + 8.0, pointer[1]], &mut tx);
        let drag = s.console.drag.as_ref().unwrap();
        assert!(!drag.shrink_applied);
        // 移回原期望格（grab 已经过容差判断）：此时重新计时到 5.16。
        s.console_update_drag(pointer, &mut tx);
        s.dock.clock = 5.16 + console::DRAG_SHRINK_DWELL + 0.01;
        let ok = s.poll_console_drag_edge(&mut tx);
        assert!(ok, "final poll failed: since={:?} clock={} fit={:?}", s.console.drag.as_ref().unwrap().shrink_since, s.dock.clock, s.console.drag.as_ref().unwrap().shrink_fit);
        let drag = s.console.drag.as_ref().unwrap();
        assert!(drag.shrink_applied);
        let fit = drag.shrink_fit.unwrap();
        assert_eq!((fit.0, fit.1), (3, 2), "不低于音乐组件最小尺寸 3×2");
        let slot = drag.snap_slot.expect("缩小落点预览");
        assert_eq!((slot.col, slot.row), (4, 0));
        assert!(s.console.layout().slot_fits(slot, 3, 2, Some(99)));
        s.console_end_drag(true, &mut tx);
    }

    #[test]
    fn shrink_place_marks_area_full_when_min_cannot_fit() {
        // 10×7 网格：1（音乐 3×2，最小 3×2）在 (0,0)；右侧从 (2,0) 起每 3 列放一个 3×2 占位，
        // 一直铺到列 8；指针落在第 5 列，期望格 (5,0) 连最小尺寸 3×2 都压到占位 → shrink_full。
        let (mut s, mut tx, _, _) = shrink_place_state();
        s.console.items = vec![console::DeskItem {
            id: 1,
            kind: console::WidgetKind::Music.item_kind(),
            w: 3,
            h: 2,
        }];
        s.console.slots.insert(1, console::GridSlot { page: 0, col: 0, row: 0 });
        let mut next_id = 10;
        for col in (2..=8).step_by(3) {
            s.console.items.push(console::DeskItem {
                id: next_id,
                kind: console::DeskItemKind::Folder {
                    name: format!("f{next_id}"),
                    apps: vec!["a".into(), "b".into()],
                },
                w: 3,
                h: 2,
            });
            s.console.slots.insert(next_id, console::GridSlot { page: 0, col, row: 0 });
            next_id += 1;
        }
        let l2 = s.console.layout();
        let pitch = l2.metrics.cell + l2.metrics.gap;
        let pointer = [l2.grid_x + 5.0 * pitch + 8.0, l2.grid_y + 8.0];
        s.dock.clock = 1.0;
        s.console_begin_drag(1, [l2.grid_x + 8.0, l2.grid_y + 8.0], true);
        s.console_update_drag(pointer, &mut tx);
        s.dock.clock = 1.0 + console::DRAG_SHRINK_DWELL + 0.01;
        s.poll_console_drag_edge(&mut tx);
        let drag2 = s.console.drag.as_ref().unwrap();
        assert!(drag2.shrink_fit.is_none(), "最小尺寸也放不下时不能缩小");
        assert!(!drag2.shrink_applied);
        assert!(drag2.shrink_full, "连最小尺寸都放不下应提示");
        s.console_end_drag(true, &mut tx);
    }

    #[test]
    fn direct_drag_previews_grid_slot_without_auto_rearranging() {
        let mut s = AppState::default();
        s.console.root_rect = [0.0, 66.0, 1440.0, 834.0];
        s.console.pinned_apps.clear();
        s.console.edit_mode = false;
        s.console.slots.clear();
        s.console.grid_size = console::GridSize::Medium;
        s.console.items = vec![
            console::DeskItem {
                id: 99,
                kind: console::DeskItemKind::System,
                w: 3,
                h: 2,
            },
            console::DeskItem {
                id: 100,
                kind: console::WidgetKind::Music.item_kind(),
                w: 4,
                h: 2,
            },
            console::DeskItem {
                id: 101,
                kind: console::DeskItemKind::Plugin {
                    plugin_id: appdock_core::plugins::NOTES_PLUGIN_ID.into(),
                    widget_id: appdock_core::plugins::NOTES_WIDGET_ID.into(),
                },
                w: 3,
                h: 2,
            },
        ];
        let layout = s.console.layout();
        let pitch = layout.metrics.cell + layout.metrics.gap;
        let notes_before = layout.placed(101).unwrap().clone();
        // 指针落在右下空白格：仅预览吸附槽位，不重排 / 移动其他项。
        let pointer = [
            layout.grid_x + 10.0 * pitch + 8.0,
            layout.grid_y + 4.0 * pitch + 8.0,
        ];
        let mut tx = rune::Tx::default();
        s.console_begin_drag(99, [layout.grid_x + 8.0, layout.grid_y + 8.0], true);
        s.console_update_drag(pointer, &mut tx);
        let ids: Vec<u64> = s.console.items.iter().map(|i| i.id).collect();
        assert_eq!(ids, vec![99, 100, 101]);
        let after_preview = s.console.layout();
        let notes_after = after_preview.placed(101).unwrap();
        assert_eq!((notes_after.x, notes_after.y), (notes_before.x, notes_before.y));
        let drag = s.console.drag.as_ref().unwrap();
        let slot = drag.snap_slot.expect("grid snap preview");
        assert_eq!(slot.page, 0);
        assert_eq!((slot.col, slot.row), (9, 4));
        assert!(drag.merge_target.is_none());
        s.console_end_drag(true, &mut tx);
        let restored: Vec<u64> = s.console.items.iter().map(|i| i.id).collect();
        assert_eq!(restored, vec![99, 100, 101]);
        assert!(!s.console.edit_mode);
    }

    #[test]
    fn drag_to_right_edge_flips_to_new_page_and_drops_slot() {
        let mut s = AppState::default();
        s.console.root_rect = [0.0, 66.0, 1440.0, 834.0];
        s.console.pinned_apps.clear();
        s.console.edit_mode = false;
        s.console.slots.clear();
        s.console.grid_size = console::GridSize::Medium;
        s.console.page = 0;
        s.console.items = vec![console::DeskItem {
            id: 99,
            kind: console::DeskItemKind::App {
                app_id: "reg-edge".into(),
            },
            w: 1,
            h: 1,
        }];
        let layout = s.console.layout();
        let start = [
            layout.grid_x + layout.metrics.cell * 0.5,
            layout.grid_y + layout.metrics.cell * 0.5,
        ];
        s.dock.clock = 10.0;
        s.console_begin_drag(99, start, true);
        let mut tx = rune::Tx::default();
        let edge = [
            layout.root[0] + layout.root[2] - 10.0,
            layout.root[1] + 180.0,
        ];
        s.console_update_drag(edge, &mut tx);
        let drag = s.console.drag.as_ref().unwrap();
        assert_eq!(drag.edge_dir, 1);
        assert_eq!(drag.target_page, 0);
        // 未到停留时间不翻页。
        s.dock.clock = 10.0 + console::DRAG_PAGE_DWELL * 0.5;
        assert!(!s.poll_console_drag_edge(&mut tx));
        assert_eq!(s.console.page, 0);
        // 到点翻到临时新页并给出目标页槽位预览。
        s.dock.clock = 10.0 + console::DRAG_PAGE_DWELL + 0.01;
        assert!(s.poll_console_drag_edge(&mut tx));
        let drag = s.console.drag.as_ref().unwrap();
        assert_eq!(drag.target_page, 1);
        assert_eq!(s.console.page, 1);
        let slot = drag.snap_slot.expect("preview on new page");
        assert_eq!(slot.page, 1);
        // 贴边停留已消费，继续不动不会连续新建空白页。
        s.dock.clock += 1.0;
        assert!(!s.poll_console_drag_edge(&mut tx));
        assert_eq!(s.console.drag.as_ref().unwrap().target_page, 1);
        s.console_end_drag_inner(false, false, &mut tx);
        assert_eq!(s.console.page, 1);
        assert_eq!(s.console.page_count(), 2);
        let landed = s
            .console
            .layout()
            .placed(99)
            .cloned()
            .expect("placed on second page");
        assert_eq!(landed.page, 1);
        assert_eq!(s.console.slots.get(&99).map(|slot| slot.page), Some(1));
    }

    #[test]
    fn drag_edge_flip_cancel_restores_source_page_and_slot() {
        let mut s = AppState::default();
        s.console.root_rect = [0.0, 66.0, 1440.0, 834.0];
        s.console.pinned_apps.clear();
        s.console.edit_mode = false;
        s.console.slots.clear();
        s.console.grid_size = console::GridSize::Medium;
        s.console.page = 0;
        s.console.items = vec![console::DeskItem {
            id: 99,
            kind: console::DeskItemKind::App {
                app_id: "reg-cancel".into(),
            },
            w: 1,
            h: 1,
        }];
        let layout = s.console.layout();
        let start = [
            layout.grid_x + layout.metrics.cell * 0.5,
            layout.grid_y + layout.metrics.cell * 0.5,
        ];
        s.dock.clock = 5.0;
        s.console_begin_drag(99, start, true);
        let mut tx = rune::Tx::default();
        let edge = [
            layout.root[0] + 10.0,
            layout.root[1] + 180.0,
        ];
        // 移到右边缘后再翻页（先右后左）。
        s.console_update_drag(
            [layout.root[0] + layout.root[2] - 10.0, edge[1]],
            &mut tx,
        );
        s.dock.clock = 5.0 + console::DRAG_PAGE_DWELL + 0.01;
        assert!(s.poll_console_drag_edge(&mut tx));
        assert_eq!(s.console.drag.as_ref().unwrap().target_page, 1);
        // 离开热区再进入左边缘，计时重新开始后翻回第 1 页。
        s.console_update_drag(
            [layout.root[0] + layout.root[2] * 0.5, edge[1]],
            &mut tx,
        );
        s.console_update_drag(edge, &mut tx);
        assert_eq!(s.console.drag.as_ref().unwrap().edge_dir, -1);
        s.dock.clock += console::DRAG_PAGE_DWELL + 0.01;
        assert!(s.poll_console_drag_edge(&mut tx));
        assert_eq!(s.console.drag.as_ref().unwrap().target_page, 0);
        s.console_end_drag(true, &mut tx);
        assert_eq!(s.console.page, 0);
        assert_eq!(s.console.page_count(), 1);
        let restored = s.console.layout();
        assert_eq!(restored.placed(99).unwrap().page, 0);
        assert_eq!(s.console.slots.get(&99).map(|slot| slot.page), Some(0));
    }

    fn add_test_app(s: &mut AppState, id: &str, name: &str) {
        s.dock.items.push(appdock_core::AppItem::new_base(
            id.to_string(),
            name.to_string(),
            appdock_core::AppSource::Registry,
        ));
    }

    #[test]
    fn desktop_host_hidden_dock_releases_space_and_rejects_drops() {
        use crate::desktop_host::Host;
        let mut s = AppState::default();
        s.console.pinned_apps = vec!["sample".into()];
        s.console.desktop_session.hide_dock = true;
        s.switch_host_without_save(Host::WorkArea);
        let [x, y, w, h] = s.console_dock_drop_zone();
        let center = [x + w * 0.5, y + h * 0.5];
        assert!(!s.console.bottom_bar_reserved());
        assert!(!s.console_dock_drop_hit(center));
        s.console.edit_mode = true;
        assert!(s.console.bottom_bar_reserved());
        s.console.edit_mode = false;
        s.switch_host_without_save(Host::Application);
        assert!(!s.big_picture);
        assert!(!s.console.desktop_session.active());
        assert!(s.console.bottom_bar_reserved());
        assert!(s.console_dock_drop_hit(center));
        assert_eq!(s.console.pinned_apps, ["sample"]);
    }

    #[test]
    fn drag_app_to_dock_moves_it_out_of_desktop_into_dock_storage() {
        let mut s = AppState::default();
        s.dock.items.clear();
        add_test_app(&mut s, "reg-dock-move", "Dock App");
        s.console.root_rect = [0.0, 66.0, 1440.0, 834.0];
        s.console.edit_mode = false;
        s.console.grid_size = console::GridSize::Small;
        s.console.pinned_apps.clear();
        s.console.slots.clear();
        s.console.page = 0;
        s.console.items = vec![console::DeskItem {
            id: 99,
            kind: console::DeskItemKind::App {
                app_id: "reg-dock-move".into(),
            },
            w: 1,
            h: 1,
        }];
        let layout = s.console.layout();
        let start = [layout.grid_x + 8.0, layout.grid_y + 8.0];
        s.console_begin_drag(99, start, true);
        let zone = s.console_dock_drop_zone();
        let drop = [zone[0] + zone[2] * 0.5, zone[1] + zone[3] * 0.5];
        let mut tx = rune::Tx::default();
        s.console_update_drag(drop, &mut tx);
        let drag = s.console.drag.as_ref().expect("active drag");
        assert!(drag.dock_target, "App hovered over the Dock drop zone");
        assert!(drag.snap_slot.is_none(), "grid preview hidden over Dock");
        s.console_end_drag_inner(false, false, &mut tx);
        assert!(s.console.drag.is_none());
        assert!(!s.console.app_on_desktop("reg-dock-move"));
        assert!(s.console.is_pinned("reg-dock-move"));
        assert!(s.console.items.is_empty());
        // Moving it back out of the Dock restores a desktop item.
        assert_eq!(
            s.console_toggle_dock_pin_state("reg-dock-move"),
            Some(true)
        );
        assert!(!s.console.is_pinned("reg-dock-move"));
        assert!(s.console.app_on_desktop("reg-dock-move"));
    }

    #[test]
    fn drag_widget_to_bottom_does_not_target_dock() {
        let mut s = AppState::default();
        s.console.root_rect = [0.0, 66.0, 1440.0, 834.0];
        s.console.edit_mode = false;
        s.console.pinned_apps.clear();
        s.console.slots.clear();
        s.console.page = 0;
        s.console.items = vec![console::DeskItem {
            id: 99,
            kind: console::DeskItemKind::System,
            w: 3,
            h: 2,
        }];
        let layout = s.console.layout();
        let start = [layout.grid_x + 8.0, layout.grid_y + 8.0];
        s.console_begin_drag(99, start, true);
        let zone = s.console_dock_drop_zone();
        let drop = [zone[0] + zone[2] * 0.5, zone[1] + zone[3] * 0.5];
        let mut tx = rune::Tx::default();
        s.console_update_drag(drop, &mut tx);
        let drag = s.console.drag.as_ref().expect("active drag");
        assert!(!drag.dock_target);
        assert!(s.console.items.len() == 1);
        s.console_end_drag_inner(true, false, &mut tx);
    }

    #[test]
    fn dock_supports_more_than_four_apps_without_cap() {
        let mut s = AppState::default();
        s.dock.items.clear();
        s.console.pinned_apps.clear();
        for i in 0..8 {
            let id = format!("reg-dock-{i}");
            add_test_app(&mut s, &id, &format!("Dock App {i}"));
            s.console.pinned_apps.push(id);
        }
        assert_eq!(s.console_dock_pinned_count(), 8);
        let layout = console::dock_layout(1392.0, 8);
        assert_eq!(layout.icon, console::DOCK_ICON_MAX);
        assert_eq!(layout.max_scroll, 0.0);
        // Very many Apps scroll instead of failing a hard cap.
        let many = console::dock_layout(400.0, 40);
        assert!(many.icon >= console::DOCK_ICON_MIN);
        assert!(many.max_scroll > 0.0);
    }

    #[test]
    fn restart_workspace_root_detects_dev_target_layout() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "appdock-restart-root-test-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(base.join("apps").join("desktop")).expect("create test workspace");
        std::fs::write(base.join("Cargo.toml"), "[workspace]\n").expect("write workspace");
        std::fs::write(
            base.join("apps").join("desktop").join("Cargo.toml"),
            "[package]\nname = \"appdock-desktop\"\n",
        )
        .expect("write desktop manifest");
        let target_exe = base.join("target").join("debug").join("appdock-desktop.exe");
        assert_eq!(restart_workspace_root(&target_exe), Some(base.clone()));
        let external_exe = base.join("installed").join("appdock-desktop.exe");
        assert_eq!(restart_workspace_root(&external_exe), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn direct_resize_folder_and_widget_in_normal_mode_without_overlap() {
        let mut s = AppState::default();
        s.console.root_rect = [0.0, 66.0, 1440.0, 834.0];
        s.console.pinned_apps.clear();
        s.console.edit_mode = false;
        s.console.grid_size = console::GridSize::Medium;
        s.console.page = 0;
        s.console.slots = std::collections::HashMap::from([
            (
                1,
                console::GridSlot {
                    page: 0,
                    col: 0,
                    row: 0,
                },
            ),
            (
                2,
                console::GridSlot {
                    page: 0,
                    col: 3,
                    row: 0,
                },
            ),
            (
                3,
                console::GridSlot {
                    page: 0,
                    col: 0,
                    row: 2,
                },
            ),
        ]);
        s.console.items = vec![
            console::DeskItem {
                id: 1,
                kind: console::DeskItemKind::Folder {
                    name: "F".into(),
                    apps: vec!["a".into(), "b".into()],
                },
                w: 1,
                h: 1,
            },
            console::DeskItem {
                id: 2,
                kind: console::WidgetKind::Music.item_kind(),
                w: 3,
                h: 2,
            },
            console::DeskItem {
                id: 3,
                kind: console::DeskItemKind::App {
                    app_id: "c".into(),
                },
                w: 1,
                h: 1,
            },
        ];
        let pitch = s.console.metrics().cell + s.console.metrics().gap;

        // 普通态直接拖文件夹右下角：向右扩展一格成功，向下 3 格会压到下方 App 则保持原尺寸。
        s.console_begin_resize(1, [200.0, 200.0]);
        assert!(s.console.resize.is_some(), "普通态允许直接缩放");
        s.console_update_resize([200.0 + pitch, 200.0]);
        let folder = s.console.item(1).unwrap();
        assert_eq!((folder.w, folder.h), (2, 1));
        s.console_update_resize([200.0 + pitch, 200.0 + 2.0 * pitch]);
        let folder = s.console.item(1).unwrap();
        assert_eq!((folder.w, folder.h), (2, 1), "撞到其他项时保持上一合法尺寸");
        s.console_end_resize(true);
        assert_eq!((s.console.item(1).unwrap().w, s.console.item(1).unwrap().h), (1, 1));

        // 普通态直接拖小组件右下角。
        s.console_begin_resize(2, [300.0, 300.0]);
        assert!(s.console.resize.is_some());
        s.console_update_resize([300.0 + pitch, 300.0]);
        let widget = s.console.item(2).unwrap();
        assert_eq!((widget.w, widget.h), (4, 2));
        s.console_end_resize(true);
        let widget = s.console.item(2).unwrap();
        assert_eq!((widget.w, widget.h), (3, 2));
    }

    #[test]
    fn widget_resize_cap_follows_current_grid_rows_and_cols() {
        let mut s = AppState::default();
        s.console.root_rect = [0.0, 66.0, 1440.0, 834.0];
        s.console.pinned_apps.clear();
        s.console.edit_mode = false;
        s.console.grid_size = console::GridSize::Small;
        s.console.page = 0;
        s.console.slots.clear();
        s.console.items = vec![console::DeskItem {
            id: 1,
            kind: console::DeskItemKind::System,
            w: 3,
            h: 2,
        }];
        let metrics = s.console.metrics();
        assert!(metrics.rows > 6, "small grid should exceed the old 6-row cap");
        assert!(metrics.cols > 8, "small grid should exceed the old 8-col cap");
        let pitch = metrics.cell + metrics.gap;
        let far = 20.0 * pitch;

        s.console_begin_resize(1, [200.0, 200.0]);
        s.console_update_resize([200.0 + far, 200.0 + far]);
        let widget = s.console.item(1).unwrap();
        assert_eq!((widget.w, widget.h), (metrics.cols as u8, metrics.rows as u8));
        s.console_end_resize(true);
        assert_eq!((s.console.item(1).unwrap().w, s.console.item(1).unwrap().h), (3, 2));

        s.console.items[0].kind = console::DeskItemKind::Folder {
            name: "F".into(),
            apps: vec!["a".into(), "b".into()],
        };
        s.console.items[0].w = 2;
        s.console.items[0].h = 2;
        s.console_begin_resize(1, [200.0, 200.0]);
        s.console_update_resize([200.0 + far, 200.0 + far]);
        let folder = s.console.item(1).unwrap();
        assert_eq!((folder.w, folder.h), (metrics.cols as u8, metrics.rows as u8));
        s.console_end_resize(true);
    }

    #[test]
    fn widget_modal_accepts_system_and_plugin_and_escape_closes() {
        let mut s = AppState::default();
        s.console.items = vec![
            console::DeskItem {
                id: 1,
                kind: console::DeskItemKind::System,
                w: 3,
                h: 2,
            },
            console::DeskItem {
                id: 2,
                kind: console::DeskItemKind::Plugin {
                    plugin_id: "demo.plugin".into(),
                    widget_id: "demo".into(),
                },
                w: 2,
                h: 2,
            },
            console::DeskItem {
                id: 3,
                kind: console::DeskItemKind::Folder {
                    name: "F".into(),
                    apps: vec![],
                },
                w: 2,
                h: 2,
            },
        ];
        s.console_widget_modal = None;
        s.console_open_widget_modal(3);
        assert_eq!(s.console_widget_modal, None, "folder uses folder panel, not widget modal");
        s.console_open_widget_modal(2);
        assert_eq!(s.console_widget_modal, Some(2));
        s.console_open_widget_modal(1);
        assert_eq!(s.console_widget_modal, Some(1));
        let mut tx = Tx::default();
        assert!(s.console_escape(&mut tx));
        assert_eq!(s.console_widget_modal, None);
    }

    #[test]
    fn folder_drag_out_previews_grid_slot_and_cancel_keeps_app() {
        let mut s = AppState::default();
        s.console.root_rect = [0.0, 66.0, 1440.0, 834.0];
        s.console.pinned_apps.clear();
        s.console.edit_mode = false;
        s.console.slots.clear();
        s.console.grid_size = console::GridSize::Medium;
        s.console.page = 0;
        s.console.items = vec![console::DeskItem {
            id: 1,
            kind: console::DeskItemKind::Folder {
                name: "测试".into(),
                apps: vec!["reg-a".into()],
            },
            w: 2,
            h: 2,
        }];
        s.console.folder_panel = None;
        s.console.folder_direct_icons = true;
        s.console_folder_drag_begin(1, "reg-a".into(), [100.0, 100.0]);
        let layout = s.console.layout();
        let pitch = layout.metrics.cell + layout.metrics.gap;
        let pointer = [
            layout.grid_x + 8.0 * pitch + layout.metrics.cell * 0.5,
            layout.grid_y + 4.0 * pitch + layout.metrics.cell * 0.5,
        ];
        s.console_folder_drag_update(pointer);
        let slot = s
            .console
            .folder_drag
            .as_ref()
            .unwrap()
            .snap_slot
            .expect("folder drag grid preview");
        assert_eq!(slot.page, 0);
        assert_eq!((slot.col, slot.row), (8, 4));
        s.console_folder_drag_end(true);
        assert!(s.console.folder_drag.is_none());
        assert!(s.console.folder_panel.is_none());
        let still_inside = s
            .console
            .item(1)
            .is_some_and(|i| matches!(&i.kind, console::DeskItemKind::Folder { apps, .. } if apps.iter().any(|a| a == "reg-a")));
        assert!(still_inside);
    }

    #[test]
    fn library_is_registered_as_builtin_plugin_page() {
        let mut s = AppState::default();
        let pages = s.pages();
        let console = pages
            .iter()
            .find(|entry| matches!(entry.source, pages::PageSource::Builtin(pages::BuiltinPage::Console)))
            .expect("builtin console page");
        assert_eq!(console.title, "控制台");

        let library = pages
            .iter()
            .find(|entry| {
                matches!(
                    entry.source,
                    pages::PageSource::BuiltinPlugin(plugin)
                        if plugin.plugin_id == pages::LIBRARY_PAGE.plugin_id
                            && plugin.page_id == pages::LIBRARY_PAGE.page_id
                )
            })
            .expect("builtin library plugin page");
        assert_eq!(library.title, "软件库");
        assert!(library.is_builtin());
        assert!(library.id.contains("core.library"));
        assert!(pages::builtin_page_plugin("core.library", "library").is_some());
        assert!(!s.is_library_page());

        s.open_page_entry(library);
        assert_eq!(s.page, Page::Plugin);
        assert!(s.is_library_page());
        assert!(s.is_page_active(library));
        assert!(s.active_external_plugin_page().is_none());
    }

    #[test]
    fn update_center_only_opens_in_library_plugin_page() {
        let mut s = AppState::default();
        s.page = Page::Console;
        s.settings_open = true;
        s.open_update_center();
        assert!(s.is_library_page());
        assert!(s.dock.drawer_open);
        assert!(!s.settings_open);

        // 离开软件库页面会关闭更新中心，避免更新功能泄漏到控制台等其它页面。
        s.go_page(Page::Console);
        assert!(!s.dock.drawer_open);
        assert!(!s.is_library_page());
    }

    #[test]
    fn modal_open_keeps_topbar_live_and_draggable() {
        use rune::{Env, Runtime, TitlebarAction};

        fn click(rt: &mut Runtime<AppState>, x: f32, y: f32) {
            rt.pointer_move(x, y);
            rt.frame(0.016);
            rt.pointer_down(x, y);
            rt.frame(0.016);
            rt.pointer_up(x, y);
            rt.frame(0.016);
            rt.frame(0.016);
        }

        let mut s = AppState::default();
        s.console.pinned_apps.clear();
        s.settings_open = true;
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("topbar-modal-drag")),
            "顶栏保持可交互后不再需要透明拖拽覆盖层"
        );
        let topbar_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("topbar"))
            .expect("topbar exists")
            .rect;
        let backdrop_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("settings-backdrop"))
            .expect("settings backdrop exists")
            .rect;
        let topbar_height = crate::components::topbar::TOPBAR_HEIGHT;
        assert_eq!(topbar_rect, [0.0, 0.0, 1440.0, topbar_height]);
        assert_eq!(
            backdrop_rect,
            [0.0, topbar_height, 1440.0, 900.0 - topbar_height],
            "弹窗遮罩只覆盖顶栏以下的内容区"
        );

        // 标题栏空白区域：按住并移动应触发窗口拖动，且不能关闭弹窗。
        rt.pointer_move(500.0, 26.0);
        rt.pointer_down(500.0, 26.0);
        let mut action = rt.take_titlebar_action();
        if action.is_none() {
            rt.pointer_move(510.0, 26.0);
            action = rt.take_titlebar_action();
        }
        rt.pointer_up(510.0, 26.0);
        rt.frame(0.016);
        assert!(
            matches!(action, Some(TitlebarAction::Drag)),
            "dragging blank titlebar area should move the window: {action:?}"
        );
        assert!(rt.state.settings_open, "拖动标题栏不应关闭弹窗");

        // 弹窗打开时顶栏按钮可点：点插件管理会关闭设置并切到插件管理。
        let (px, py) = rt
            .find("topbar-plugins")
            .expect("topbar plugins button exists");
        click(&mut rt, px, py);
        assert!(!rt.state.settings_open);
        assert!(rt.state.market.open);

        // 再点设置会关闭插件管理并打开设置；再点一次设置可切换关闭。
        let (sx, sy) = rt
            .find("topbar-settings")
            .expect("topbar settings button exists");
        click(&mut rt, sx, sy);
        assert!(rt.state.settings_open);
        assert!(!rt.state.market.open);
        click(&mut rt, sx, sy);
        assert!(!rt.state.settings_open);

        // 重新打开设置后，点击顶栏以下遮罩区域仍能关闭弹窗。
        click(&mut rt, sx, sy);
        assert!(rt.state.settings_open);
        click(&mut rt, 80.0, 300.0);
        assert!(!rt.state.settings_open, "点击内容区遮罩应关闭弹窗");

        // 弹窗打开时仍可通过页面下拉切换页面，并自动关闭当前弹窗。
        click(&mut rt, sx, sy);
        assert!(rt.state.settings_open);
        let (nx, ny) = rt
            .find("nav-dropdown")
            .expect("topbar page selector exists");
        click(&mut rt, nx, ny);
        assert!(rt.state.nav_menu_open);
        for _ in 0..30 {
            rt.frame(0.016);
        }
        let (lx, ly) = rt
            .find("nav-menu-plugin:core.library:library")
            .expect("library page menu item exists");
        click(&mut rt, lx, ly);
        assert!(!rt.state.settings_open);
        assert!(!rt.state.nav_menu_open);
        assert!(rt.state.is_library_page());
    }
}
#[cfg(test)]
mod ai_desktop_order_tests {
    use super::*;

    fn sample_state(count: u64) -> AppState {
        let mut s = AppState::default();
        s.console.root_rect = [0.0, 66.0, 1440.0, 834.0];
        s.console.pinned_apps.clear();
        s.console.slots.clear();
        s.console.grid_size = console::GridSize::Medium;
        s.console.items = (1..=count)
            .map(|id| console::DeskItem {
                id,
                kind: console::DeskItemKind::System,
                w: 3,
                h: 2,
            })
            .collect();
        s
    }

    #[test]
    fn resolve_order_keeps_locked_items_in_place() {
        let s = sample_state(5);
        let out = s
            .ai_resolve_order(&[5, 4, 3, 2, 1], None, None, &[1, 3])
            .expect("锁定项应保持原位");
        assert_eq!(out, vec![1, 5, 3, 4, 2]);
    }

    #[test]
    fn resolve_order_page_scope_never_moves_other_pages() {
        let s = sample_state(40);
        let layout = s.console.layout();
        assert!(layout.pages.len() > 1);
        let page0: Vec<u64> = layout.pages[0].iter().map(|p| p.item_id).collect();
        let mut reversed = page0.clone();
        reversed.reverse();
        let out = s
            .ai_resolve_order(&reversed, Some(0), None, &[])
            .expect("页级排序应成功");
        let current: Vec<u64> = s.console.items.iter().map(|i| i.id).collect();
        for (idx, id) in current.iter().enumerate() {
            if !page0.contains(id) {
                assert_eq!(out[idx], *id, "非目标页项不应移动");
            }
        }
        assert_eq!(&out[..page0.len()], reversed.as_slice());
    }

    #[test]
    fn resolve_order_forbids_cross_page_when_requested() {
        let s = sample_state(40);
        let layout = s.console.layout();
        let page0: Vec<u64> = layout.pages[0].iter().map(|p| p.item_id).collect();
        let page0_set: std::collections::HashSet<u64> = page0.iter().copied().collect();
        let mut requested: Vec<u64> = Vec::new();
        for page in layout.pages.iter().skip(1).chain(layout.pages.iter().take(1)) {
            requested.extend(page.iter().map(|p| p.item_id));
        }
        let out = s
            .ai_resolve_order(&requested, None, Some(false), &[])
            .expect("禁止跨页应成功");
        let out_page0: Vec<u64> = (0..page0.len()).map(|i| out[i]).collect();
        assert!(
            out_page0.iter().all(|id| page0_set.contains(id)),
            "第 0 页应仍只包含原来的项"
        );
        assert_eq!(out.len(), s.console.items.len());
    }

    #[test]
    fn ai_layout_diff_describes_moves_and_page_metrics() {
        let s = sample_state(6);
        let before = s.console.layout();
        let mut order: Vec<u64> = s.console.items.iter().map(|i| i.id).collect();
        order.reverse();
        let after = s.ai_order_preview_layout(&order);
        let diff = s.ai_layout_diff(&before, &after, &order, None, None, &[]);
        assert!(diff.summary.contains("桌面项 6 个"));
        assert!(diff.lines.iter().any(|line| line.contains("移动：")));
        assert_eq!(diff.quick_page, Some(0));
    }

    #[test]
    fn widget_catalog_and_add_widget_preview_work() {
        let mut s = sample_state(1);
        let catalog = s.ai_widget_catalog();
        assert!(catalog.iter().any(|w| w["widget"] == "system"));
        assert!(catalog.iter().any(|w| w["widget"] == "core.dev-projects:projects"));
        let target = s
            .ai_resolve_widget_target("core.dev-projects:projects")
            .expect("dev-projects widget");
        let diff = s.ai_preview_add_widget(target).expect("preview add");
        assert!(diff.apply_label == "添加组件");
        assert!(diff.lines[0].starts_with("新增：本地项目"));
        let preview = s.ai_layout_preview.as_ref().expect("preview set");
        assert_eq!(preview.added_item_ids.len(), 1);
        assert!(preview.add_widget.is_some());
        assert!(s.ai_resolve_widget_target("unknown:widget").is_err());
    }

    #[test]
    fn tidy_animation_records_staggered_moves_and_respects_toggle() {
        let mut s = sample_state(9);
        s.prefs.layout_tidy_animation = true;
        s.prefs.motion = crate::MotionPref::Full;
        let before = s.console.layout();
        let mut items = s.console.items.clone();
        items.reverse();
        let after = s.console.layout_for_items(&items);
        s.start_layout_tidy_animation(&before, &after);
        let anim = s.layout_tidy.clone().expect("移动项应产生整理动画");
        assert!(!anim.moves.is_empty());
        assert_eq!(anim.order.len(), anim.moves.len());
        let first = anim
            .moves
            .get(&anim.order[0])
            .expect("首个移动项调度存在");
        // 先出场 1 个动作，随后每件依次小跑 / 抓起 / 搬运 / 放下。
        assert!((first.run_start - crate::TIDY_APPEAR_DUR).abs() < 0.001);
        assert!((first.grab_start - first.run_start - crate::TIDY_RUN_DUR).abs() < 0.001);
        assert!((first.carry_start - first.grab_start - crate::TIDY_GRAB_DUR).abs() < 0.001);
        assert!((first.place_start - first.carry_start - crate::TIDY_CARRY_DUR).abs() < 0.001);
        assert!((first.place_end - first.place_start - crate::TIDY_PLACE_DUR).abs() < 0.001);
        assert!((first.delay - first.carry_start / anim.speed).abs() < 0.001);
        assert!((first.duration - crate::TIDY_CARRY_DUR / anim.speed).abs() < 0.001);
        if let Some(second_id) = anim.order.get(1) {
            let second = anim.moves.get(second_id).expect("第二项调度存在");
            // 始终一件一件顺序操作，后一件在前一件落位后才开始。
            assert!((second.run_start - first.place_end).abs() < 0.001);
        }
        assert!(anim.until > anim.started_at + 0.5);
        assert_eq!(s.layout_tidy_versions.len(), anim.moves.len());

        // 关闭开关或选择减少动效时不再触发展示动画。
        s.layout_tidy = None;
        s.prefs.layout_tidy_animation = false;
        s.start_layout_tidy_animation(&before, &after);
        assert!(s.layout_tidy.is_none());
        s.prefs.layout_tidy_animation = true;
        s.prefs.motion = crate::MotionPref::Reduce;
        s.start_layout_tidy_animation(&before, &after);
        assert!(s.layout_tidy.is_none());
    }

}

#[cfg(test)]
mod onboarding_tests {
    use super::*;
    use crate::components::onboarding::OnboardingStep;
    use rune::{Env, Runtime};

    fn has_key(rt: &Runtime<AppState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|element| element.key.as_deref() == Some(key))
    }

    fn click(rt: &mut Runtime<AppState>, x: f32, y: f32) {
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        rt.frame(0.016);
    }

    #[test]
    fn onboarding_wizard_navigates_steps_without_writing_prefs() {
        let mut s = AppState::default();
        s.open_onboarding();
        assert!(s.onboarding.open);
        assert_eq!(s.onboarding.step, OnboardingStep::Welcome);

        // 下一步 / 上一步按固定顺序移动，不越过首尾，也不触碰偏好持久化。
        s.onboarding_next();
        assert_eq!(s.onboarding.step, OnboardingStep::Appearance);
        s.onboarding_next();
        assert_eq!(s.onboarding.step, OnboardingStep::Display);
        s.onboarding_next();
        assert_eq!(s.onboarding.step, OnboardingStep::Behavior);
        s.onboarding_back();
        assert_eq!(s.onboarding.step, OnboardingStep::Display);
        s.onboarding_go_to(OnboardingStep::QuickStart);
        assert_eq!(s.onboarding.step, OnboardingStep::QuickStart);
    }

    #[test]
    fn onboarding_survives_internal_overlay_resets() {
        let mut s = AppState::default();
        s.open_onboarding();
        // 启动恢复显示方式与切换页面会走 close_all_overlays；不能因此跳过引导或写入完成标记。
        s.close_all_overlays();
        assert!(s.onboarding.open, "内部浮层清理不应关闭引导向导");
        s.go_page(Page::Console);
        assert!(s.onboarding.open, "页面切换不应关闭引导向导");
    }

    #[test]
    fn onboarding_startup_renders_only_standalone_window() {
        let mut s = AppState::default();
        s.start_first_run_onboarding();
        assert!(s.onboarding.open && s.onboarding.startup);
        s.close_all_overlays();
        assert!(s.onboarding.open && s.onboarding.startup);
        let mut rt = Runtime::new(s, crate::view, (660.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(has_key(&rt, "onboarding-standalone"));
        assert!(has_key(&rt, "onboarding-titlebar"));
        assert!(has_key(&rt, "onboarding-panel"));
        assert!(has_key(&rt, "onboarding-next"));
        // 主界面内容在首次引导阶段完全不渲染。
        for main_key in [
            "topbar",
            "console-shell",
            "onboarding-backdrop",
            "onboarding-layer",
            "app-wallpaper",
            "assistant-mascot",
        ] {
            assert!(
                !has_key(&rt, main_key),
                "首次引导小窗不应渲染主界面元素 {main_key}"
            );
        }
        // 标题栏空白区域应可拖拽窗口。
        let titlebar = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("onboarding-titlebar"))
            .expect("titlebar exists")
            .rect;
        assert!(titlebar[3] > 20.0, "titlebar should have height: {titlebar:?}");
        let drag_x = titlebar[0] + titlebar[2] * 0.6;
        let drag_y = titlebar[1] + titlebar[3] * 0.5;
        rt.pointer_move(drag_x, drag_y);
        rt.frame(0.016);
        rt.pointer_down(drag_x, drag_y);
        rt.frame(0.016);
        let mut action = rt.take_titlebar_action();
        if action.is_none() {
            rt.pointer_move(drag_x + 40.0, drag_y);
            rt.frame(0.016);
            action = rt.take_titlebar_action();
        }
        rt.pointer_up(drag_x + 40.0, drag_y);
        rt.frame(0.016);
        assert!(
            matches!(action, Some(rune::TitlebarAction::Drag)),
            "dragging onboarding titlebar should move the window: {action:?} rect={titlebar:?}"
        );

        let (x, y) = rt.find("onboarding-next").expect("next button exists");
        click(&mut rt, x, y);
        assert_eq!(rt.state.onboarding.step, OnboardingStep::Appearance);
        assert!(has_key(&rt, "onboarding-standalone"));
    }

    #[test]
    fn onboarding_wizard_renders_all_steps_and_buttons() {
        for (step, expected_key) in [
            (OnboardingStep::Welcome, "onboarding-welcome"),
            (OnboardingStep::Appearance, "onboarding-theme-system"),
            (OnboardingStep::Display, "onboarding-host-application"),
            (OnboardingStep::Behavior, "onboarding-telemetry"),
            (OnboardingStep::QuickStart, "onboarding-quick-start"),
        ] {
            let mut s = AppState::default();
            s.open_onboarding();
            s.onboarding_go_to(step);
            let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(0.0);
            assert!(has_key(&rt, "onboarding-panel"), "{step:?} 应显示引导面板");
            assert!(has_key(&rt, "onboarding-next"), "{step:?} 应显示下一步按钮");
            assert!(has_key(&rt, "onboarding-skip"), "{step:?} 应显示跳过按钮");
            assert!(
                has_key(&rt, expected_key),
                "{step:?} 应渲染对应步骤的关键控件 {expected_key}"
            );
        }
    }

    #[test]
    fn onboarding_next_button_click_advances_step() {
        let mut s = AppState::default();
        s.open_onboarding();
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let (x, y) = rt.find("onboarding-next").expect("next button exists");
        click(&mut rt, x, y);
        assert_eq!(rt.state.onboarding.step, OnboardingStep::Appearance);
        assert!(has_key(&rt, "onboarding-back"), "第二步应出现上一步按钮");
    }

    #[test]
    fn settings_guide_section_reopens_onboarding() {
        let mut s = AppState::default();
        s.settings_open = true;
        s.settings_section = SettingsSection::Guide;
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let (x, y) = rt
            .find("settings-open-onboarding")
            .expect("guide section reopen button exists");
        click(&mut rt, x, y);
        assert!(!rt.state.settings_open);
        assert!(rt.state.onboarding.open);
        assert_eq!(rt.state.onboarding.step, OnboardingStep::Welcome);
    }
}
