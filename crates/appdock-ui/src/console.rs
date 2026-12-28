//! 控制台（Console）状态模型：手机桌面式统一网格（系统功能 / 小组件 / AppIcon / 文件夹）、
//! 文件夹组合、布局持久化与本地音乐播放；笔记已抽离为外部插件 notes.notes。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use appdock_core::plugins::{NOTES_PLUGIN_ID, NOTES_WIDGET_ID};
use rune::{AudioClip, AudioClipPlayer, AudioOutputState, TextEdit};

/// 内置控制台小组件插件描述符（in-process：原生 Rust 渲染，不走外部插件进程）。
#[derive(Clone, Copy, Debug)]
pub struct BuiltinWidgetPlugin {
    pub kind: WidgetKind,
    pub plugin_id: &'static str,
    pub plugin_name: &'static str,
    pub widget_id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub icon: &'static str,
    pub min_w: u8,
    pub min_h: u8,
    pub default_w: u8,
    pub default_h: u8,
}

/// 桌面小组件类型（现作为内置小部件插件注册；持久化仍兼容旧 `widget=` 键）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetKind {
    DevProjects,
    Music,
    MediaSession,
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 3] = [
        WidgetKind::DevProjects,
        WidgetKind::Music,
        WidgetKind::MediaSession,
    ];

    pub const PLUGINS: [BuiltinWidgetPlugin; 3] = [
        BuiltinWidgetPlugin {
            kind: WidgetKind::DevProjects,
            plugin_id: "core.dev-projects",
            plugin_name: "本地项目",
            widget_id: "projects",
            title: "本地项目",
            description: "devctl 本地项目启停、重启、日志与端口总览",
            icon: "terminal",
            min_w: 3,
            min_h: 2,
            default_w: 4,
            default_h: 2,
        },
        BuiltinWidgetPlugin {
            kind: WidgetKind::Music,
            plugin_id: "core.music",
            plugin_name: "音乐",
            widget_id: "music",
            title: "音乐",
            description: "本地音频播放器：播放列表、进度、音量与切歌",
            icon: "music",
            min_w: 3,
            min_h: 2,
            default_w: 4,
            default_h: 2,
        },
        BuiltinWidgetPlugin {
            kind: WidgetKind::MediaSession,
            plugin_id: "core.media-session",
            plugin_name: "系统媒体",
            widget_id: "media",
            title: "系统媒体",
            description: "系统媒体控制桥接（SMTC）：显示 QQ 音乐 / 汽水音乐等的播放信息与封面，支持播放 / 暂停 / 切歌",
            icon: "media",
            min_w: 3,
            min_h: 2,
            default_w: 4,
            default_h: 2,
        },
    ];

    pub fn plugin(self) -> BuiltinWidgetPlugin {
        Self::PLUGINS
            .into_iter()
            .find(|plugin| plugin.kind == self)
            .expect("every WidgetKind has a built-in plugin descriptor")
    }

    pub fn from_plugin(plugin_id: &str, widget_id: &str) -> Option<Self> {
        Self::PLUGINS
            .into_iter()
            .find(|plugin| plugin.plugin_id == plugin_id && plugin.widget_id == widget_id)
            .map(|plugin| plugin.kind)
    }

    pub fn plugin_id(self) -> &'static str {
        self.plugin().plugin_id
    }

    pub fn plugin_name(self) -> &'static str {
        self.plugin().plugin_name
    }

    pub fn widget_id(self) -> &'static str {
        self.plugin().widget_id
    }

    pub fn icon(self) -> &'static str {
        self.plugin().icon
    }

    pub fn key(self) -> &'static str {
        match self {
            WidgetKind::DevProjects => "dev_projects",
            WidgetKind::Music => "music",
            WidgetKind::MediaSession => "media_session",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    pub fn title(self) -> &'static str {
        self.plugin().title
    }

    pub fn description(self) -> &'static str {
        self.plugin().description
    }

    pub fn min_size(self) -> (u8, u8) {
        let plugin = self.plugin();
        (plugin.min_w, plugin.min_h)
    }

    pub fn default_size(self) -> (u8, u8) {
        let plugin = self.plugin();
        (plugin.default_w, plugin.default_h)
    }

    pub fn item_kind(self) -> DeskItemKind {
        DeskItemKind::Plugin {
            plugin_id: self.plugin_id().to_string(),
            widget_id: self.widget_id().to_string(),
        }
    }
}

pub const SYSTEM_MIN_SIZE: (u8, u8) = (3, 2);
pub const SYSTEM_DEFAULT_SIZE: (u8, u8) = (3, 2);
/// 插件组件的通用最小尺寸（更具体的尺寸由插件清单在添加时决定，加载时按此下限兜底）。
pub const PLUGIN_MIN_SIZE: (u8, u8) = (2, 2);
/// 配置存储的兜底上限（覆盖所有网格档位/窗口下可能出现的最大行列数）；
/// 桌面元素实际的缩放上限由当前网格的 `DeskMetrics.cols / rows` 决定。
pub const MAX_WIDGET_W: u8 = 18;
pub const MAX_WIDGET_H: u8 = 16;
pub const MAX_ICON_LEVEL: u8 = 3;

/// 桌面元素种类（桌面上只允许：系统功能、插件小组件、AppIcon、文件夹）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeskItemKind {
    /// 系统功能：默认存在、不可移除，内部固定 6 个功能键。
    System,
    /// 插件小组件：由 plugin_id + widget_id 定位；内置小组件插件（core.*）与外部插件共用该形态。
    Plugin { plugin_id: String, widget_id: String },
    /// 本机软件图标：1×1 / 2×2 / 3×3。
    App { app_id: String },
    /// 多个 AppIcon 合并成的文件夹：任意 n×m 网格尺寸（不超过当前网格的行列数），可自定义名称。
    Folder { name: String, apps: Vec<String> },
}

impl DeskItemKind {
    /// 若该项属于某个内置小组件插件，返回对应的内置插件类型。
    pub fn widget_plugin(&self) -> Option<WidgetKind> {
        match self {
            DeskItemKind::Plugin {
                plugin_id,
                widget_id,
            } => WidgetKind::from_plugin(plugin_id, widget_id),
            _ => None,
        }
    }
}

/// 桌面上一个占格元素。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeskItem {
    pub id: u64,
    pub kind: DeskItemKind,
    pub w: u8,
    pub h: u8,
}

impl DeskItem {
    pub fn is_app(&self) -> bool {
        matches!(self.kind, DeskItemKind::App { .. })
    }

    pub fn is_folder(&self) -> bool {
        matches!(self.kind, DeskItemKind::Folder { .. })
    }

    pub fn is_system(&self) -> bool {
        matches!(self.kind, DeskItemKind::System)
    }

    pub fn is_square(&self) -> bool {
        (self.is_app() || self.is_folder()) && self.w == self.h
    }

    /// 该元素允许的最小网格尺寸（与原地缩放的下限一致）：
    /// 系统功能 `SYSTEM_MIN_SIZE`，内置 / 外部插件组件取其最小尺寸（兜底 `PLUGIN_MIN_SIZE`），
    /// 文件夹可缩到 1×1，App 图标固定 1×1。
    pub fn min_size(&self, plugin_min: Option<(u8, u8)>) -> (u8, u8) {
        match &self.kind {
            DeskItemKind::App { .. } => (1, 1),
            DeskItemKind::Folder { .. } => (1, 1),
            DeskItemKind::System => SYSTEM_MIN_SIZE,
            DeskItemKind::Plugin { .. } => plugin_min.unwrap_or(PLUGIN_MIN_SIZE),
        }
    }

    pub fn size_level(&self) -> u8 {
        self.w.clamp(1, MAX_ICON_LEVEL)
    }

    pub fn title(&self) -> String {
        match &self.kind {
            DeskItemKind::System => "系统功能".into(),
            DeskItemKind::Plugin {
                plugin_id,
                widget_id,
            } => WidgetKind::from_plugin(plugin_id, widget_id)
                .map(|kind| kind.title().to_string())
                .unwrap_or_else(|| widget_id.clone()),
            DeskItemKind::App { .. } => "应用".into(),
            DeskItemKind::Folder { name, .. } => {
                if name.trim().is_empty() {
                    "文件夹".into()
                } else {
                    name.clone()
                }
            }
        }
    }

    /// 按元素类型修正尺寸：App/文件夹保持 1~3 的方形档位；小组件/系统功能保持 n×m 范围。
    pub fn clamp_size(&mut self) {
        match &self.kind {
            DeskItemKind::App { .. } => {
                // App 图标尺寸由全局网格档位统一决定，自身恒为 1×1。
                self.w = 1;
                self.h = 1;
            }
            DeskItemKind::Folder { .. } => {
                self.w = self.w.clamp(1, MAX_WIDGET_W);
                self.h = self.h.clamp(1, MAX_WIDGET_H);
            }
            DeskItemKind::System => {
                self.w = self.w.clamp(SYSTEM_MIN_SIZE.0, MAX_WIDGET_W);
                self.h = self.h.clamp(SYSTEM_MIN_SIZE.1, MAX_WIDGET_H);
            }
            DeskItemKind::Plugin {
                plugin_id,
                widget_id,
            } => {
                let (min_w, min_h) = WidgetKind::from_plugin(plugin_id, widget_id)
                    .map(WidgetKind::min_size)
                    .unwrap_or(PLUGIN_MIN_SIZE);
                self.w = self.w.clamp(min_w, MAX_WIDGET_W);
                self.h = self.h.clamp(min_h, MAX_WIDGET_H);
            }
        }
    }
}

/// 背景图片来源：系统壁纸 / 纯色背景 / 自定义图片。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WallpaperSource {
    #[default]
    System,
    Solid,
    Custom,
}

impl WallpaperSource {
    pub fn key(self) -> &'static str {
        match self {
            WallpaperSource::System => "system",
            WallpaperSource::Solid => "solid",
            WallpaperSource::Custom => "custom",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "system" => Some(WallpaperSource::System),
            "solid" => Some(WallpaperSource::Solid),
            "custom" => Some(WallpaperSource::Custom),
            _ => None,
        }
    }
}

/// 背景亮度（背景暗色遮罩强度）：清亮 0% / 标准 14% / 柔和 30%。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WallpaperBrightness {
    Clear,
    #[default]
    Standard,
    Soft,
}

impl WallpaperBrightness {
    pub const ALL: [WallpaperBrightness; 3] = [
        WallpaperBrightness::Clear,
        WallpaperBrightness::Standard,
        WallpaperBrightness::Soft,
    ];

    pub fn key(self) -> &'static str {
        match self {
            WallpaperBrightness::Clear => "clear",
            WallpaperBrightness::Standard => "standard",
            WallpaperBrightness::Soft => "soft",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "clear" | "bright" => Some(WallpaperBrightness::Clear),
            "standard" => Some(WallpaperBrightness::Standard),
            "soft" => Some(WallpaperBrightness::Soft),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WallpaperBrightness::Clear => "清亮",
            WallpaperBrightness::Standard => "标准",
            WallpaperBrightness::Soft => "柔和",
        }
    }

    pub fn veil_alpha(self) -> f32 {
        match self {
            WallpaperBrightness::Clear => 0.0,
            WallpaperBrightness::Standard => 0.14,
            WallpaperBrightness::Soft => 0.30,
        }
    }
}

/// 控制台桌面网格的全局标准档位：小 / 中 / 大。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GridSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl GridSize {
    pub const ALL: [GridSize; 3] = [GridSize::Small, GridSize::Medium, GridSize::Large];

    pub fn key(self) -> &'static str {
        match self {
            GridSize::Small => "small",
            GridSize::Medium => "medium",
            GridSize::Large => "large",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "small" | "s" => Some(GridSize::Small),
            "medium" | "m" => Some(GridSize::Medium),
            "large" | "l" => Some(GridSize::Large),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GridSize::Small => "小",
            GridSize::Medium => "中",
            GridSize::Large => "大",
        }
    }

    pub fn desc(self) -> &'static str {
        match self {
            GridSize::Small => "更紧凑，更多行列",
            GridSize::Medium => "默认标准",
            GridSize::Large => "图标更大，行列更少",
        }
    }
}

fn nearest_fit_in_occ(
    occ: &HashSet<(usize, usize)>,
    cols: usize,
    rows: usize,
    w: usize,
    h: usize,
    desired_col: usize,
    desired_row: usize,
) -> Option<(usize, usize)> {
    let max_col = cols.saturating_sub(w);
    let max_row = rows.saturating_sub(h);
    let dc = desired_col.min(max_col);
    let dr = desired_row.min(max_row);
    let mut best: Option<((usize, usize, usize), usize, usize)> = None;
    for row in 0..=max_row {
        for col in 0..=max_col {
            let fits = (0..h)
                .all(|dy| (0..w).all(|dx| !occ.contains(&(col + dx, row + dy))));
            if !fits {
                continue;
            }
            let key = (col.abs_diff(dc).pow(2) + row.abs_diff(dr).pow(2), row, col);
            if best.is_none_or(|(best_key, _, _)| key < best_key) {
                best = Some((key, col, row));
            }
        }
    }
    best.map(|(_, col, row)| (col, row))
}

/// 网格度量与分页。
#[derive(Clone, Copy, Debug)]
pub struct DeskMetrics {
    pub cols: usize,
    pub rows: usize,
    pub cell: f32,
    pub gap: f32,
    pub grid_w: f32,
    pub grid_h: f32,
}

/// 桌面项的网格槽位（手机桌面式吸附：只能落在整数行 / 列，不做自动整理）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSlot {
    pub page: usize,
    pub col: usize,
    pub row: usize,
}

#[derive(Clone, Debug)]
pub struct PlacedItem {
    pub item_index: usize,
    pub item_id: u64,
    pub page: usize,
    /// 网格单元格坐标（手机桌面式吸附：项只能落在整数网格槽位）。
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

#[derive(Clone, Debug)]
pub struct DeskLayout {
    pub root: [f32; 4],
    pub metrics: DeskMetrics,
    pub grid_x: f32,
    pub grid_y: f32,
    pub page_w: f32,
    pub pages: Vec<Vec<PlacedItem>>,
}

/// AI 桌面排序预览的目标落位（不修改当前真实布局）。
#[derive(Clone, Debug)]
pub struct AiPreviewPlacement {
    pub item_id: u64,
    pub page: usize,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// AI 新增桌面组件的目标（内置 / 外部插件统一为 core.* 或插件 ID + widget ID）。
#[derive(Clone, Debug)]
pub enum AiWidgetTarget {
    System,
    Plugin {
        plugin_id: String,
        widget_id: String,
        title: String,
        default_w: u8,
        default_h: u8,
        min_w: u8,
        min_h: u8,
    },
}

impl AiWidgetTarget {
    pub fn title(&self) -> String {
        match self {
            AiWidgetTarget::System => "系统功能".into(),
            AiWidgetTarget::Plugin { title, .. } => title.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AiLayoutPreview {
    pub label: String,
    pub order: Vec<u64>,
    pub page: Option<usize>,
    pub allow_cross_page: Option<bool>,
    pub lock_items: Vec<u64>,
    pub placements: Vec<AiPreviewPlacement>,
    pub diff: Option<crate::ai::AiInlineDiff>,
    pub add_widget: Option<AiWidgetTarget>,
    pub added_item_ids: Vec<u64>,
}

impl AiLayoutPreview {
    pub fn from_layout(label: String, layout: &DeskLayout) -> Self {
        let placements = layout
            .pages
            .iter()
            .enumerate()
            .flat_map(|(page, items)| {
                items.iter().map(move |p| AiPreviewPlacement {
                    item_id: p.item_id,
                    page,
                    x: p.x,
                    y: p.y,
                    w: p.w,
                    h: p.h,
                })
            })
            .collect();
        Self {
            label,
            order: Vec::new(),
            page: None,
            allow_cross_page: None,
            lock_items: Vec::new(),
            placements,
            diff: None,
            add_widget: None,
            added_item_ids: Vec::new(),
        }
    }
}

/// 拖拽期望落点：按指针位置换算出的整数网格坐标，再夹到网格可用范围。
pub fn desired_slot_for(
    metrics: &DeskMetrics,
    grid_x: f32,
    grid_y: f32,
    w: u8,
    h: u8,
    left: f32,
    top: f32,
) -> (usize, usize) {
    let pitch = (metrics.cell + metrics.gap).max(1.0);
    let w = w as usize;
    let h = h as usize;
    let max_col = metrics.cols.saturating_sub(w);
    let max_row = metrics.rows.saturating_sub(h);
    let col = ((left - grid_x) / pitch)
        .round()
        .clamp(0.0, max_col as f32) as usize;
    let row = ((top - grid_y) / pitch)
        .round()
        .clamp(0.0, max_row as f32) as usize;
    (col, row)
}

impl DeskLayout {
    /// 指定页上被其他项占用的格子（排除 `exclude`）。
    pub fn occupied_cells(&self, page: usize, exclude: Option<u64>) -> HashSet<(usize, usize)> {
        let mut occ: HashSet<(usize, usize)> = HashSet::new();
        if let Some(entries) = self.pages.get(page) {
            for p in entries {
                if Some(p.item_id) == exclude {
                    continue;
                }
                for dy in 0..p.h {
                    for dx in 0..p.w {
                        occ.insert((p.x + dx, p.y + dy));
                    }
                }
            }
        }
        occ
    }

    /// 期望位置能否放下指定尺寸。
    pub fn slot_fits(&self, slot: GridSlot, w: usize, h: usize, exclude: Option<u64>) -> bool {
        let m = &self.metrics;
        if slot.col + w > m.cols || slot.row + h > m.rows {
            return false;
        }
        let occ = self.occupied_cells(slot.page, exclude);
        (0..h).all(|dy| (0..w).all(|dx| !occ.contains(&(slot.col + dx, slot.row + dy))))
    }

    /// 在指定页上、从期望尺寸开始逐步缩小，找能放进“期望位置”的最小逐级可行尺寸。
    /// 从原尺寸往最小尺寸逐级压缩（先压高 h-1，再压宽 w-1，交替到下限），
    /// 返回第一个能在期望格放下的尺寸；连最小尺寸都放不下时返回 `None`。
    pub fn shrink_fit_slot(
        &self,
        page: usize,
        item_id: u64,
        start_w: u8,
        start_h: u8,
        min_w: u8,
        min_h: u8,
        desired_col: usize,
        desired_row: usize,
    ) -> Option<(u8, u8, GridSlot)> {
        let m = &self.metrics;
        let occ = self.occupied_cells(page, Some(item_id));
        let max_w = m.cols.clamp(1, u8::MAX as usize) as u8;
        let max_h = m.rows.clamp(1, u8::MAX as usize) as u8;
        let w0 = start_w.clamp(1, max_w);
        let h0 = start_h.clamp(1, max_h);
        let min_w = min_w.clamp(1, w0);
        let min_h = min_h.clamp(1, h0);
        let mut w = w0;
        let mut h = h0;
        let mut next_w = false;
        loop {
            let max_col = m.cols.saturating_sub(w as usize);
            let max_row = m.rows.saturating_sub(h as usize);
            let col = desired_col.min(max_col);
            let row = desired_row.min(max_row);
            let mut fits = true;
            for yy in 0..h as usize {
                for xx in 0..w as usize {
                    if occ.contains(&(col + xx, row + yy)) {
                        fits = false;
                    }
                }
                if !fits { break; }
            }
            if fits {
                return Some((w, h, GridSlot { page, col, row }));
            }
            if w == min_w && h == min_h {
                return None;
            }
            if h > min_h && !next_w {
                h -= 1;
                next_w = true;
            } else if w > min_w {
                w -= 1;
                next_w = false;
            } else if h > min_h {
                h -= 1;
                next_w = false;
            }
        }
    }
pub fn item_rect(&self, p: &PlacedItem) -> [f32; 4] {
        let pitch = self.metrics.cell + self.metrics.gap;
        let x = self.grid_x + p.x as f32 * pitch;
        let y = self.grid_y + p.y as f32 * pitch;
        let w = p.w as f32 * self.metrics.cell + p.w.saturating_sub(1) as f32 * self.metrics.gap;
        let h = p.h as f32 * self.metrics.cell + p.h.saturating_sub(1) as f32 * self.metrics.gap;
        [x, y, w, h]
    }

    pub fn placed(&self, item_id: u64) -> Option<&PlacedItem> {
        self.pages.iter().flatten().find(|p| p.item_id == item_id)
    }

    pub fn page_count(&self) -> usize {
        self.pages.len().max(1)
    }

    pub fn hit_test(&self, page: usize, wx: f32, wy: f32, exclude: Option<u64>) -> Option<&PlacedItem> {
        let entries = self.pages.get(page)?;
        entries.iter().find(|p| {
            if Some(p.item_id) == exclude {
                return false;
            }
            let [x, y, w, h] = self.item_rect(p);
            wx >= x - 4.0 && wx <= x + w + 4.0 && wy >= y - 4.0 && wy <= y + h + 4.0
        })
    }
}

/// 桌面项操作菜单的目标类型（App / 文件夹 / 小组件共用一套菜单状态）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeskMenuTarget {
    App { app_id: String },
    Folder,
    Widget,
}

/// 桌面项操作菜单状态：锚定到对象矩形或指针位置（Dock / 指针右键）。
#[derive(Clone, Debug)]
pub struct AppMenuState {
    pub owner: Option<String>,
    #[cfg(windows)]
    pub windows: Vec<appdock_icons::dock_windows::Window>,
    pub target: DeskMenuTarget,
    pub item_id: Option<u64>,
    pub anchor: [f32; 4],
}

/// Bottom Dock sizing: icons shrink to fit, then scroll horizontally when still overflowing.
pub const DOCK_BAR_HEIGHT: f32 = 84.0;
pub const DOCK_ICON_MAX: f32 = 52.0;
pub const DOCK_ICON_MIN: f32 = 36.0;
pub const DOCK_GAP_MAX: f32 = 10.0;
pub const DOCK_GAP_MIN: f32 = 4.0;
/// Temporary drop strip shown near the bottom while dragging an App when the Dock is empty.
pub const DOCK_DROP_STRIP_WIDTH: f32 = 300.0;
pub const DOCK_DROP_STRIP_HEIGHT: f32 = 56.0;
pub const DOCK_DROP_STRIP_BOTTOM: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockLayout {
    pub icon: f32,
    pub gap: f32,
    /// Natural width of the row including 4px padding on both sides.
    pub content_w: f32,
    pub viewport_w: f32,
    pub max_scroll: f32,
}

/// Computes a Dock row layout for `count` Apps within `avail_w` logical points.
/// There is no fixed item cap: spacing tightens first, then icons shrink to a readable minimum,
/// and anything beyond that scrolls horizontally.
pub fn dock_layout(avail_w: f32, count: usize) -> DockLayout {
    let count = count.max(1);
    let n = count as f32;
    let avail = avail_w.max(120.0);
    let natural = |icon: f32, gap: f32| n * icon + (n - 1.0).max(0.0) * gap + 8.0;
    let mut icon = DOCK_ICON_MAX;
    let mut gap = DOCK_GAP_MAX;
    if natural(icon, gap) > avail {
        if n > 1.0 {
            let need = avail - n * icon - 8.0;
            gap = (need / (n - 1.0)).clamp(DOCK_GAP_MIN, DOCK_GAP_MAX);
        }
    }
    if natural(icon, gap) > avail {
        gap = DOCK_GAP_MIN;
        let need = avail - (n - 1.0) * gap - 8.0;
        icon = (need / n).clamp(DOCK_ICON_MIN, DOCK_ICON_MAX);
    }
    let content_w = natural(icon, gap);
    let viewport_w = content_w.min(avail);
    DockLayout {
        icon,
        gap,
        content_w,
        viewport_w,
        max_scroll: (content_w - viewport_w).max(0.0),
    }
}

/// 跨页拖拽：指针进入控制台左右边缘热区并停留该秒数后翻页。
pub const DRAG_EDGE_ZONE: f32 = 48.0;
pub const DRAG_PAGE_DWELL: f64 = 0.32;
/// 拖拽缩小放置：指针在原尺寸放不下的区域停住该秒数后，才缩小到能放下的尺寸。
pub const DRAG_SHRINK_DWELL: f64 = 0.32;
/// 停留判定容差（像素）：指针抖动不超过该范围仍算停住，不重置缩小计时。
pub const DRAG_SHRINK_SLOP: f32 = 6.0;
/// 分页槽位上限（与 `console.ini` `slot=` 解析一致）。
pub const MAX_DESKTOP_PAGES: usize = 64;

/// 桌面拖拽状态（排序 / 合并文件夹 / 跨页翻页）。
#[derive(Clone, Debug)]
pub struct DeskDrag {
    pub item_id: u64,
    pub active: bool,
    pub snapshot: Vec<DeskItem>,
    pub pointer: [f32; 2],
    pub merge_target: Option<u64>,
    /// 松手时吸附到的最近空闲网格槽位；叠到可合并 App / 文件夹上时为 `None`。
    pub snap_slot: Option<GridSlot>,
    /// 跟随指针的拖拽预览尺寸（起点处桌面项占用的像素框）。
    pub ghost_size: [f32; 2],
    /// 指针在预览框内的抓取偏移，避免拖动时图标跳到指针正上方。
    pub grab_offset: [f32; 2],
    /// 拖拽开始项所在的页，取消时回到这里。
    pub from_page: usize,
    /// 当前落点预览所在页；可临时指向新页（`layout.page_count()`），松手后落盘为新页。
    pub target_page: usize,
    /// 当前指针贴着的边缘方向：-1 左、0 无、1 右。
    pub edge_dir: i8,
    /// True when an App item is hovering over the bottom Dock drop zone.
    pub dock_target: bool,
    /// 本次进入边缘热区的时间；翻页后置 `None`，需离开热区再进入才重新计时。
    pub edge_since: Option<f64>,
    /// 缩小放置停留计时起点：指针在原尺寸放不下的区域停住时开始计时，
    /// 到点后若仍在该处才把落点高亮 / ghost 缩小到能放进该位置的尺寸。
    pub shrink_since: Option<f64>,
    /// 最近一次记录缩小计时的指针位置（用于判断是否仍在同一处停留）。
    pub shrink_anchor: [f32; 2],
    /// 当前停留目标能否通过缩小放置；已缩小时为 `Some((缩小后宽, 缩小后高, 落点槽位))`，
    /// 尺寸与槽位存同一份，避免分开存导致不同步。
    pub shrink_fit: Option<(u8, u8, GridSlot)>,
    /// 缩小停留已到点：落点预览按缩小后的尺寸显示，松手按缩小后尺寸放下。
    pub shrink_applied: bool,
    /// 指针所在位置连该组件的最小尺寸都放不下（仅作提示，不改变落点行为）。
    pub shrink_full: bool,
}

/// 从文件夹面板直接拖出 App 到桌面的拖拽状态。
#[derive(Clone, Debug)]
pub struct FolderDrag {
    pub folder_id: u64,
    pub app_id: String,
    pub pointer: [f32; 2],
    pub snap_slot: Option<GridSlot>,
    pub dock_hover: bool,
}

/// 底部 Dock 内拖拽排序状态。
#[derive(Clone, Debug)]
pub struct DockDrag {
    pub app_id: String,
    /// 指针按下时的起点，用于计算排序位移。
    pub origin: [f32; 2],
    /// 当前指针位置，用于跟手拖拽预览。
    pub pointer: [f32; 2],
    pub active: bool,
    pub pitch: f32,
    pub desktop: bool,
    pub preview: Vec<String>,
}

/// 桌面项调整大小状态。
#[derive(Clone, Debug)]
pub struct DeskResize {
    pub item_id: u64,
    pub start_pointer: [f32; 2],
    pub start_w: u8,
    pub start_h: u8,
    pub snapshot_item: DeskItem,
    /// 调整大小开始时的完整布局快照：拖动中其他项保持原位，松手后再统一补位。
    pub snapshot_items: Vec<DeskItem>,
    pub changed: bool,
}

/// 最近一次可撤销操作（移除 App / 小组件、解散文件夹等）的快照。
#[derive(Clone, Debug)]
pub struct ConsoleUndo {
    pub label: String,
    pub items: Vec<DeskItem>,
    pub slots: HashMap<u64, GridSlot>,
    pub expires_at: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerTab {
    Widgets,
    Apps,
}

/// 统一「添加」面板的筛选类型：全部（软件 + 小组件）、只软件、只小组件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerFilter {
    All,
    Apps,
    Widgets,
}

/// 保存下来的桌面布局 + 窗口大小：用于让“按窗口大小自适应”的桌面布局可跨窗口/跨设备恢复。
/// 布局包含：当前页、网格尺寸档位、每个桌面项的尺寸与槽位、固定到 Dock 的软件列表；
/// 窗口大小包含：窗口内容区逻辑宽高（px）。
#[derive(Clone, Debug, PartialEq)]
pub struct SavedLayout {
    pub window_width: u32,
    pub window_height: u32,
    pub page: usize,
    pub grid_size: GridSize,
    pub items: Vec<DeskItem>,
    pub slots: HashMap<u64, GridSlot>,
    pub pinned_apps: Vec<String>,
}

impl SavedLayout {
    /// 从控制台状态 + 当前窗口尺寸生成一份可长期保存的快照。
    pub fn capture(&self, window_w: f32, window_h: f32) -> Self {
        let window_width = window_w.round().clamp(1.0, 100_000.0) as u32;
        let window_height = window_h.round().clamp(1.0, 100_000.0) as u32;
        Self {
            window_width,
            window_height,
            page: self.page,
            grid_size: self.grid_size,
            items: self.items.clone(),
            slots: self.slots.clone(),
            pinned_apps: self.pinned_apps.clone(),
        }
    }
}

impl ConsoleState {
    /// 生成当前布局 + 窗口大小的可保存快照。
    pub fn to_saved_layout(&self, window_w: f32, window_h: f32) -> SavedLayout {
        let window_width = window_w.round().clamp(1.0, 100_000.0) as u32;
        let window_height = window_h.round().clamp(1.0, 100_000.0) as u32;
        SavedLayout {
            window_width,
            window_height,
            page: self.page,
            grid_size: self.grid_size,
            items: self.items.clone(),
            slots: self.slots.clone(),
            pinned_apps: self.pinned_apps.clone(),
        }
    }
}

/// 把保存的布局与窗口大小写回控制台状态（只改内存，由调用方负责持久化与通知窗口）。
impl ConsoleState {
    pub fn apply_saved_layout(&mut self, saved: &SavedLayout) {
        let mut items = saved.items.clone();
        if items.is_empty() {
            items = default_items(None);
        }
        self.items = sanitize_items(items);
        let ids: HashSet<u64> = self.items.iter().map(|i| i.id).collect();
        self.slots = saved.slots.clone();
        self.slots.retain(|id, _| ids.contains(id));
        self.grid_size = saved.grid_size;
        self.pinned_apps = saved.pinned_apps.clone();
        self.page = saved.page.min(MAX_DESKTOP_PAGES);
        self.clamp_page();
        self.next_item_id = self
            .items
            .iter()
            .map(|i| i.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .max(1);
        self.drag = None;
        self.folder_drag = None;
        self.resize = None;
        self.app_menu = None;
        self.desktop_menu = None;
        self.undo = None;
    }
}

#[derive(Clone, Debug)]
pub struct MusicTrack {
    pub path: String,
    pub title: String,
}

impl MusicTrack {
    pub fn from_path(path: &str) -> Self {
        let title = Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("未知曲目")
            .to_string();
        Self {
            path: path.to_string(),
            title,
        }
    }
}

/// 当前已解码并打开的曲目（播放 / 暂停由 [`AudioClipPlayer`] 管理）。
pub struct ActiveMusic {
    pub player: AudioClipPlayer,
    pub track_index: usize,
    pub title: String,
    pub duration_secs: f64,
    pub position_secs: f64,
}

pub struct ConsoleState {
    pub desktop_session: crate::desktop_host::DesktopSession,
    pub items: Vec<DeskItem>,
    /// 显式网格槽位（按桌面项 id 存储）。未记录槽位的新项只做一次性兜底摆放；
    /// 已有槽位的项不会被自动整理 / 补位移动。
    pub slots: HashMap<u64, GridSlot>,
    /// 全局网格标准档位（小 / 中 / 大）：决定单元格、行列密度和图标标准尺寸。
    pub grid_size: GridSize,
    /// 桌面文件夹预览里的 App 图标是否可直接点击启动 / 拖出到桌面。
    pub folder_direct_icons: bool,
    pub next_item_id: u64,
    pub picker_open: bool,
    pub picker_filter: PickerFilter,
    /// 统一「添加」面板的搜索框（同时过滤软件与小组件，输入即过滤，不丢焦点）。
    pub picker_search: TextEdit,
    pub page: usize,
    pub edit_mode: bool,
    pub wallpaper_source: WallpaperSource,
    pub wallpaper_brightness: WallpaperBrightness,
    /// 自定义背景图片的本地文件路径（仅 `wallpaper_source == Custom` 时使用）。
    pub wallpaper_custom: Option<String>,
    /// 背景设置面板是否打开（普通态空白右键菜单 / 编辑工具栏「背景」）。
    pub background_open: bool,
    /// 最近一次可撤销操作；`None` 表示没有可撤销项。
    pub undo: Option<ConsoleUndo>,
    /// 控制台内容区域在窗口中的实际矩形（由 console-root 的 on_layout 写入）。
    pub root_rect: [f32; 4],
    pub pinned_apps: Vec<String>,
    pub drag: Option<DeskDrag>,
    pub folder_drag: Option<FolderDrag>,
    pub dock_drag: Option<DockDrag>,
    pub dock_drag_suppress: Option<String>,
    pub resize: Option<DeskResize>,
    pub app_menu: Option<AppMenuState>,
    /// 桌面空白处右键功能菜单的窗口坐标；`None` 表示未打开。
    pub desktop_menu: Option<[f32; 2]>,
    /// 弹窗打开时点到桌面项的意图：该次按压用于关闭弹窗并抑制主操作。
    pub menu_dismiss_item: Option<u64>,
    pub folder_panel: Option<u64>,
    pub rename_folder: Option<u64>,
    pub rename_input: TextEdit,
    /// 文件夹重命名弹窗内的校验错误（例如名称为空）。
    pub rename_error: Option<String>,
    /// 每个笔记小组件实例的输入状态由外部插件 notes.notes 保存到插件数据目录；
    /// 这里保留的音乐状态自动保存。
    pub music_tracks: Vec<MusicTrack>,
    pub current_track: Option<usize>,
    pub music_player: Option<ActiveMusic>,
    pub music_volume: f32,
    pub music_muted: bool,
    pub music_error: Option<String>,
    /// 最近一次保存的「桌面布局 + 窗口大小」，用于恢复或跨窗口还原。
    pub saved_layout: Option<SavedLayout>,
    /// 最近一次从界面观察到的窗口内容区逻辑尺寸 `[w, h]`（`view` 写入）。
    pub observed_window: std::cell::Cell<[f32; 2]>,
    /// 正在等待应用窗口大小的目标值；`on_window_geometry` 对齐后清空。
    pub pending_window_size: Option<[f32; 2]>,
}

fn config_path() -> PathBuf {
    crate::config_dir().join("console.ini")
}

fn playlist_path() -> PathBuf {
    crate::config_dir().join("music-playlist.txt")
}

fn notes_plugin_kind() -> DeskItemKind {
    DeskItemKind::Plugin {
        plugin_id: NOTES_PLUGIN_ID.to_string(),
        widget_id: NOTES_WIDGET_ID.to_string(),
    }
}

impl Default for ConsoleState {
    fn default() -> Self {
        Self::load()
    }
}

fn default_widget_id(kind: WidgetKind) -> u64 {
    match kind {
        WidgetKind::DevProjects => 2,
        WidgetKind::Music => 4,
        WidgetKind::MediaSession => 5,
    }
}

/// 已下线的内置组件（「常用软件」等）：加载旧配置时静默清理。
fn is_retired_widget(plugin_id: &str, widget_id: &str) -> bool {
    let plugin = plugin_id.to_lowercase();
    let widget = widget_id.to_lowercase();
    widget == "quick_apps"
        || plugin.contains("quick-apps")
        || plugin.contains("quick_apps")
}

/// 默认桌面项：内置小组件 + 预安装官方笔记插件；旧配置迁移的笔记组件保留原 id。
/// 默认桌面项（服务初始化与「恢复默认布局」共用）。
pub fn default_desktop_items() -> Vec<DeskItem> {
    default_items(None)
}

fn default_items(note_id: Option<u64>) -> Vec<DeskItem> {
    let note_id = note_id.unwrap_or(3);
    vec![
        DeskItem {
            id: default_widget_id(WidgetKind::DevProjects),
            kind: WidgetKind::DevProjects.item_kind(),
            w: WidgetKind::DevProjects.default_size().0,
            h: WidgetKind::DevProjects.default_size().1,
        },
        DeskItem {
            id: note_id,
            kind: notes_plugin_kind(),
            w: 3,
            h: 2,
        },
        DeskItem {
            id: default_widget_id(WidgetKind::Music),
            kind: WidgetKind::Music.item_kind(),
            w: WidgetKind::Music.default_size().0,
            h: WidgetKind::Music.default_size().1,
        },
    ]
}

fn sanitize_items(raw: Vec<DeskItem>) -> Vec<DeskItem> {
    let mut used_ids: HashSet<u64> = HashSet::new();
    let mut used_apps: HashSet<String> = HashSet::new();
    let mut out: Vec<DeskItem> = Vec::new();
    let mut has_system = false;
    for mut item in raw {
        if item.id == 0 || used_ids.contains(&item.id) {
            item.id = used_ids.iter().copied().max().unwrap_or(0).saturating_add(1);
        }
        match item.kind.clone() {
            DeskItemKind::System => {
                if has_system {
                    continue;
                }
                has_system = true;
                item.kind = DeskItemKind::System;
                item.clamp_size();
                used_ids.insert(item.id);
                out.push(item);
            }
            DeskItemKind::Plugin {
                plugin_id,
                widget_id,
            } => {
                let plugin_id = plugin_id.trim().to_string();
                let widget_id = widget_id.trim().to_string();
                if plugin_id.is_empty()
                    || widget_id.is_empty()
                    || is_retired_widget(&plugin_id, &widget_id)
                {
                    continue;
                }
                item.kind = DeskItemKind::Plugin {
                    plugin_id,
                    widget_id,
                };
                item.clamp_size();
                used_ids.insert(item.id);
                out.push(item);
            }
            DeskItemKind::App { app_id } => {
                let app_id = app_id.trim().to_string();
                if app_id.is_empty() || !used_apps.insert(app_id.clone()) {
                    continue;
                }
                item.kind = DeskItemKind::App { app_id };
                item.clamp_size();
                used_ids.insert(item.id);
                out.push(item);
            }
            DeskItemKind::Folder { name, apps } => {
                let mut members: Vec<String> = Vec::new();
                for id in apps {
                    let id = id.trim().to_string();
                    if id.is_empty() || !used_apps.insert(id.clone()) {
                        continue;
                    }
                    members.push(id);
                }
                let clean_name = {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        "文件夹".to_string()
                    } else {
                        trimmed.chars().take(24).collect()
                    }
                };
                if members.len() >= 2 {
                    item.kind = DeskItemKind::Folder {
                        name: clean_name,
                        apps: members,
                    };
                    item.clamp_size();
                    used_ids.insert(item.id);
                    out.push(item);
                } else if members.len() == 1 {
                    item.kind = DeskItemKind::App {
                        app_id: members.remove(0),
                    };
                    item.clamp_size();
                    used_ids.insert(item.id);
                    out.push(item);
                }
            }
        }
    }
    out
}

impl ConsoleState {
    pub fn load() -> Self {
        let mut state = Self {
            desktop_session: Default::default(),
            items: Vec::new(),
            slots: HashMap::new(),
            grid_size: GridSize::Medium,
            folder_direct_icons: true,
            next_item_id: 1,
            picker_open: false,
            picker_filter: PickerFilter::All,
            picker_search: TextEdit::default(),
            page: 0,
            edit_mode: false,
            wallpaper_source: WallpaperSource::System,
            wallpaper_brightness: WallpaperBrightness::Standard,
            wallpaper_custom: None,
            background_open: false,
            undo: None,
            root_rect: [0.0, 66.0, 1440.0, 834.0],
            pinned_apps: Vec::new(),
            drag: None,
            folder_drag: None,
            dock_drag: None,
            dock_drag_suppress: None,
            resize: None,
            app_menu: None,
            desktop_menu: None,
            menu_dismiss_item: None,
            folder_panel: None,
            rename_folder: None,
            rename_input: TextEdit::default(),
            rename_error: None,
            music_tracks: Self::load_playlist(),
            current_track: None,
            music_player: None,
            music_volume: 0.8,
            music_muted: false,
            music_error: None,
            saved_layout: None,
            observed_window: std::cell::Cell::new([1440.0, 900.0]),
            pending_window_size: None,
        };

        let mut loaded = false;
        if let Ok(text) = std::fs::read_to_string(config_path())
            && let Some(parsed) = Self::parse_config(&text)
        {
            state.items = sanitize_items(parsed.items);
            let ids: HashSet<u64> = state.items.iter().map(|i| i.id).collect();
            state.slots = parsed.slots;
            state.slots.retain(|id, _| ids.contains(id));
            state.grid_size = parsed.grid_size;
            state.folder_direct_icons = parsed.folder_direct_icons;
            state.wallpaper_source = parsed.wallpaper_source;
            state.wallpaper_brightness = parsed.wallpaper_brightness;
            state.wallpaper_custom = parsed.wallpaper_custom;
            state.pinned_apps = parsed.pinned_apps;
            state.music_volume = parsed.music_volume.clamp(0.0, 1.0);
            state.music_muted = parsed.music_muted;
            state.saved_layout = parsed.saved_layout;
            loaded = true;
        }
        if !loaded {
            state.items = default_items(None);
        }
        state.next_item_id = state
            .items
            .iter()
            .map(|w| w.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .max(1);
        state
    }

    fn load_playlist() -> Vec<MusicTrack> {
        let Ok(text) = std::fs::read_to_string(playlist_path()) else {
            return Vec::new();
        };
        let mut tracks: Vec<MusicTrack> = Vec::new();
        for line in text.lines() {
            let path = line.trim();
            if path.is_empty() {
                continue;
            }
            if tracks.iter().any(|t| t.path == path) {
                continue;
            }
            tracks.push(MusicTrack::from_path(path));
        }
        tracks
    }

    fn parse_config(text: &str) -> Option<ParsedConfig> {
        let mut version: Option<u32> = None;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=')
                && key.trim() == "version"
            {
                version = value.trim().parse().ok();
                break;
            }
        }
        match version? {
            1 => Self::parse_legacy_config(text),
            2 => Self::parse_v2_config(text),
            _ => None,
        }
    }

    /// 旧版（version=1，卡片式控制台）迁移：保留音乐设置、固定列表与笔记文件 ID。
    fn parse_legacy_config(text: &str) -> Option<ParsedConfig> {
        let mut pinned = Vec::new();
        let mut note_id: Option<u64> = None;
        let mut music_volume = 0.8f32;
        let mut music_muted = false;
        for raw in text.lines() {
            let line = raw.trim();
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key.trim() {
                "widget" => {
                    if let Some((id, kind)) = value.split_once(':')
                        && kind.trim() == "notes"
                        && let Ok(id) = id.trim().parse::<u64>()
                    {
                        note_id.get_or_insert(id);
                    }
                }
                "pin" => {
                    let id = value.trim();
                    if !id.is_empty() && !pinned.iter().any(|p: &String| p == id) {
                        pinned.push(id.to_string());
                    }
                }
                "music_volume" => {
                    if let Ok(v) = value.trim().parse::<f32>() {
                        music_volume = v;
                    }
                }
                "music_muted" => {
                    music_muted = matches!(value.trim(), "1" | "true" | "yes" | "on");
                }
                _ => {}
            }
        }
        Some(ParsedConfig {
            items: default_items(note_id),
            slots: HashMap::new(),
            grid_size: GridSize::Medium,
            folder_direct_icons: true,
            wallpaper_source: WallpaperSource::System,
            wallpaper_brightness: WallpaperBrightness::Standard,
            wallpaper_custom: None,
            pinned_apps: pinned,
            music_volume,
            music_muted,
            saved_layout: None,
        })
    }

    fn parse_v2_config(text: &str) -> Option<ParsedConfig> {
        let mut items: Vec<DeskItem> = Vec::new();
        let mut slots: HashMap<u64, GridSlot> = HashMap::new();
        let mut grid_size = GridSize::Medium;
        let mut folder_direct_icons = true;
        let mut wallpaper_source: Option<WallpaperSource> = None;
        let mut wallpaper_brightness: Option<WallpaperBrightness> = None;
        let mut legacy_variant: Option<u8> = None;
        let mut legacy_soft: Option<bool> = None;
        let mut wallpaper_custom: Option<String> = None;
        let mut pinned_apps: Vec<String> = Vec::new();
        let mut music_volume = 0.8f32;
        let mut music_muted = false;
        let mut saved_layout: Option<SavedLayout> = None;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key.trim() {
                "system" => {
                    let mut it = value.splitn(3, ':');
                    let (Some(id), Some(w), Some(h)) = (it.next(), it.next(), it.next()) else {
                        continue;
                    };
                    if let (Ok(id), Ok(w), Ok(h)) = (
                        id.trim().parse::<u64>(),
                        w.trim().parse::<u8>(),
                        h.trim().parse::<u8>(),
                    ) {
                        items.push(DeskItem {
                            id,
                            kind: DeskItemKind::System,
                            w,
                            h,
                        });
                    }
                }
                "widget" => {
                    let mut it = value.splitn(4, ':');
                    let (Some(id), Some(kind), Some(w), Some(h)) =
                        (it.next(), it.next(), it.next(), it.next())
                    else {
                        continue;
                    };
                    let kind_key = kind.trim();
                    // 旧版内置笔记（widget=<id>:notes:<w>:<h>）迁移为外部 notes 插件组件，保留原 id / 尺寸 / 槽位。
                    if kind_key == "notes" {
                        if let (Ok(id), Ok(w), Ok(h)) = (
                            id.trim().parse::<u64>(),
                            w.trim().parse::<u8>(),
                            h.trim().parse::<u8>(),
                        ) {
                            items.push(DeskItem {
                                id,
                                kind: notes_plugin_kind(),
                                w,
                                h,
                            });
                        }
                        continue;
                    }
                    let Some(kind) = WidgetKind::from_key(kind_key) else {
                        continue;
                    };
                    if let (Ok(id), Ok(w), Ok(h)) = (
                        id.trim().parse::<u64>(),
                        w.trim().parse::<u8>(),
                        h.trim().parse::<u8>(),
                    ) {
                        items.push(DeskItem {
                            id,
                            kind: kind.item_kind(),
                            w,
                            h,
                        });
                    }
                }
                "plugin" => {
                    let mut it = value.splitn(5, ':');
                    let (Some(id), Some(w), Some(h), Some(plugin_id), Some(widget_id)) =
                        (it.next(), it.next(), it.next(), it.next(), it.next())
                    else {
                        continue;
                    };
                    if let (Ok(id), Ok(w), Ok(h)) = (
                        id.trim().parse::<u64>(),
                        w.trim().parse::<u8>(),
                        h.trim().parse::<u8>(),
                    ) {
                        let plugin_id = plugin_id.trim();
                        let widget_id = widget_id.trim();
                        if !plugin_id.is_empty() && !widget_id.is_empty() {
                            items.push(DeskItem {
                                id,
                                kind: DeskItemKind::Plugin {
                                    plugin_id: plugin_id.to_string(),
                                    widget_id: widget_id.to_string(),
                                },
                                w,
                                h,
                            });
                        }
                    }
                }
                "app" => {
                    let mut it = value.splitn(4, ':');
                    let (Some(id), Some(w), Some(h), Some(app_id)) =
                        (it.next(), it.next(), it.next(), it.next())
                    else {
                        continue;
                    };
                    if let (Ok(id), Ok(w), Ok(h)) = (
                        id.trim().parse::<u64>(),
                        w.trim().parse::<u8>(),
                        h.trim().parse::<u8>(),
                    ) {
                        let app_id = app_id.trim();
                        if !app_id.is_empty() {
                            items.push(DeskItem {
                                id,
                                kind: DeskItemKind::App {
                                    app_id: app_id.to_string(),
                                },
                                w,
                                h,
                            });
                        }
                    }
                }
                "folder" => {
                    let mut it = value.splitn(4, ':');
                    let (Some(id), Some(w), Some(h), Some(name)) =
                        (it.next(), it.next(), it.next(), it.next())
                    else {
                        continue;
                    };
                    if let (Ok(id), Ok(w), Ok(h)) = (
                        id.trim().parse::<u64>(),
                        w.trim().parse::<u8>(),
                        h.trim().parse::<u8>(),
                    ) {
                        items.push(DeskItem {
                            id,
                            kind: DeskItemKind::Folder {
                                name: name.trim().to_string(),
                                apps: Vec::new(),
                            },
                            w,
                            h,
                        });
                    }
                }
                "folder_app" => {
                    if let Some((folder_id, app_id)) = value.split_once(':')
                        && let Ok(folder_id) = folder_id.trim().parse::<u64>()
                        && let Some(item) = items.iter_mut().find(|i| i.id == folder_id)
                        && let DeskItemKind::Folder { apps, .. } = &mut item.kind
                    {
                        let app_id = app_id.trim();
                        if !app_id.is_empty() && !apps.iter().any(|a| a == app_id) {
                            apps.push(app_id.to_string());
                        }
                    }
                }
                "place" => {
                    // 旧版自由坐标 / 连续坐标配置：手机桌面式只认整数网格槽位，忽略历史连续坐标。
                }
                "slot" => {
                    let mut it = value.splitn(5, ':');
                    let (Some(id), Some(page), Some(col), Some(row)) =
                        (it.next(), it.next(), it.next(), it.next())
                    else {
                        continue;
                    };
                    if let (Ok(id), Ok(page), Ok(col), Ok(row)) = (
                        id.trim().parse::<u64>(),
                        page.trim().parse::<usize>(),
                        col.trim().parse::<usize>(),
                        row.trim().parse::<usize>(),
                    ) {
                        slots.insert(
                            id,
                            GridSlot {
                                page: page.min(64),
                                col: col.min(256),
                                row: row.min(256),
                            },
                        );
                    }
                }
                "grid_size" => {
                    if let Some(size) = GridSize::from_key(value) {
                        grid_size = size;
                    }
                }
                "folder_direct" => {
                    folder_direct_icons = matches!(
                        value.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    );
                }
                "wallpaper_source" => {
                    if let Some(source) = WallpaperSource::from_key(value) {
                        wallpaper_source = Some(source);
                    }
                }
                "wallpaper_brightness" => {
                    if let Some(brightness) = WallpaperBrightness::from_key(value) {
                        wallpaper_brightness = Some(brightness);
                    }
                }
                // 兼容旧配置：wallpaper_variant=0/1/2/3 与 wallpaper_soft=0/1。
                "wallpaper_variant" => {
                    legacy_variant = Some(
                        value
                            .trim()
                            .parse::<u8>()
                            .map(|v| v.min(3))
                            .unwrap_or(0),
                    );
                }
                "wallpaper_soft" => {
                    legacy_soft = Some(matches!(
                        value.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    ));
                }
                "wallpaper_custom" => {
                    let path = value.trim();
                    wallpaper_custom = if path.is_empty() {
                        None
                    } else {
                        Some(path.to_string())
                    };
                }
                "hidden" => {
                    // 旧版 v2 配置的已隐藏列表：桌面 App 改为用户手动添加后不再使用该字段。
                }
                "pin" => {
                    let id = value.trim();
                    if !id.is_empty() && !pinned_apps.iter().any(|a| a == id) {
                        pinned_apps.push(id.to_string());
                    }
                }
                "music_volume" => {
                    if let Ok(v) = value.trim().parse::<f32>() {
                        music_volume = v;
                    }
                }
                "music_muted" => {
                    music_muted = matches!(value.trim(), "1" | "true" | "yes" | "on");
                }
                "saved_layout" => {
                    saved_layout = parse_saved_layout(value.trim());
                }
                _ => {}
            }
        }
        let items = sanitize_items(items);
        let ids: HashSet<u64> = items.iter().map(|i| i.id).collect();
        slots.retain(|id, _| ids.contains(id));
        let legacy_soft = legacy_soft.unwrap_or(false);
        let (legacy_source, legacy_brightness) = match legacy_variant.unwrap_or(0) {
            0 => (
                WallpaperSource::System,
                if legacy_soft {
                    WallpaperBrightness::Soft
                } else {
                    WallpaperBrightness::Standard
                },
            ),
            1 => (
                WallpaperSource::System,
                if legacy_soft {
                    WallpaperBrightness::Soft
                } else {
                    WallpaperBrightness::Clear
                },
            ),
            2 => (WallpaperSource::Solid, WallpaperBrightness::Standard),
            _ => (
                WallpaperSource::Custom,
                if legacy_soft {
                    WallpaperBrightness::Soft
                } else {
                    WallpaperBrightness::Standard
                },
            ),
        };
        let wallpaper_source = wallpaper_source.unwrap_or(legacy_source);
        let wallpaper_brightness = wallpaper_brightness.unwrap_or(legacy_brightness);
        Some(ParsedConfig {
            items,
            slots,
            grid_size,
            folder_direct_icons,
            wallpaper_source,
            wallpaper_brightness,
            wallpaper_custom,
            pinned_apps,
            music_volume,
            music_muted,
            saved_layout,
        })
    }

    pub(crate) fn commit_dock_order(&mut self,order:Vec<String>,save:impl FnOnce(&Self)->Result<(),String>)->Result<(),String>{
        let old=std::mem::replace(&mut self.pinned_apps,order);
        if let Err(e)=save(self){self.pinned_apps=old;return Err(e);}
        Ok(())
    }

    pub fn save_config(&self) -> Result<(), String> {
        let dir = crate::config_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("无法创建配置目录 {}：{e}", dir.display()))?;
        let path = config_path();
        std::fs::write(&path, self.config_text())
            .map_err(|e| format!("无法写入 {}：{e}", path.display()))
    }

    pub(crate) fn config_text(&self) -> String {
        let mut out = format!(
            "version=2\ngrid_size={}\nfolder_direct={}\nwallpaper_source={}\nwallpaper_brightness={}\nwallpaper_custom={}\n",
            self.grid_size.key(),
            u8::from(self.folder_direct_icons),
            self.wallpaper_source.key(),
            self.wallpaper_brightness.key(),
            self.wallpaper_custom.as_deref().unwrap_or("")
        );
        for item in &self.items {
            match &item.kind {
                DeskItemKind::System => {
                    out.push_str(&format!("system={}:{}:{}\n", item.id, item.w, item.h));
                }
                DeskItemKind::Plugin {
                    plugin_id,
                    widget_id,
                } => {
                    if let Some(kind) = WidgetKind::from_plugin(plugin_id, widget_id) {
                        out.push_str(&format!(
                            "widget={}:{}:{}:{}\n",
                            item.id,
                            kind.key(),
                            item.w,
                            item.h
                        ));
                    } else {
                        out.push_str(&format!(
                            "plugin={}:{}:{}:{}:{}\n",
                            item.id, item.w, item.h, plugin_id, widget_id
                        ));
                    }
                }
                DeskItemKind::App { app_id } => {
                    out.push_str(&format!("app={}:{}:{}:{}\n", item.id, item.w, item.h, app_id));
                }
                DeskItemKind::Folder { name, apps } => {
                    out.push_str(&format!(
                        "folder={}:{}:{}:{}\n",
                        item.id, item.w, item.h, name
                    ));
                    for app in apps {
                        out.push_str(&format!("folder_app={}:{}\n", item.id, app));
                    }
                }
            }
        }
        for item in &self.items {
            if let Some(slot) = self.slots.get(&item.id) {
                out.push_str(&format!(
                    "slot={}:{}:{}:{}\n",
                    item.id, slot.page, slot.col, slot.row
                ));
            }
        }
        for app in &self.pinned_apps {
            out.push_str(&format!("pin={app}\n"));
        }
        out.push_str(&format!("music_volume={:.2}\n", self.music_volume));
        out.push_str(&format!("music_muted={}\n", u8::from(self.music_muted)));
        if let Some(saved) = &self.saved_layout {
            out.push_str(&format!("saved_layout={}\n", encode_saved_layout(saved)));
        }
        out
    }

    pub fn save_playlist(&self) -> Result<(), String> {
        let dir = crate::config_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("无法创建配置目录 {}：{e}", dir.display()))?;
        let mut out = String::new();
        for track in &self.music_tracks {
            out.push_str(&track.path);
            out.push('\n');
        }
        let path = playlist_path();
        std::fs::write(&path, out).map_err(|e| format!("无法写入 {}：{e}", path.display()))
    }

    /* ---------------- 网格布局 ---------------- */

    /// 底部 Dock / 编辑工具栏是否占用 88px：普通态且没有任何 Dock 固定项时不占位。
    pub fn bottom_bar_reserved(&self) -> bool {
        self.edit_mode || (self.desktop_session.show_dock() && (!self.pinned_apps.is_empty() || !self.desktop_session.running_ids.is_empty()))
    }

    pub fn metrics(&self) -> DeskMetrics {
        self.metrics_for(self.root_rect, self.bottom_bar_reserved(), crate::theme::view_zoom())
    }

    fn metrics_for(&self, root: [f32; 4], reserve_bar: bool, zoom: f32) -> DeskMetrics {
        // 与 console_view 实际结构一致：窗口根区域只扣底部 22px 分页圆点和
        // Dock / 编辑工具栏（84px）；控制台没有额外顶栏或 12px 上下留白。
        const DOTS_H: f32 = 22.0;
        const BOTTOM_BAR_H: f32 = 84.0;
        const PAGE_PAD_V: f32 = 8.0;
        let dock_h = if reserve_bar {
            BOTTOM_BAR_H
        } else {
            0.0
        };
        // 全屏模式对整页做了 zoom 缩放；网格必须先按缩放前的窗口像素计算列数/格宽，
        // 再除回逻辑像素，否则全屏与最大化窗口在相同分辨率下会得到不同列数和卡片高度。
        let zoom = zoom.clamp(0.1, 4.0);
        let root_w = (root[2] * zoom).max(360.0);
        let root_h = (root[3] * zoom).max(204.0);
        let pager_h = (root_h - (DOTS_H + dock_h) * zoom).max(160.0);
        let avail_w = (root_w - 56.0).max(320.0);
        // 全局网格三档：小 / 中 / 大。单元格保持正方形，行列数随可用空间自动推导。
        let (target, gap_raw, max_cols, max_rows) = match self.grid_size {
            GridSize::Small => (
                80.0,
                if avail_w < 900.0 { 10.0 } else { 12.0 },
                18usize,
                16usize,
            ),
            GridSize::Medium => (
                98.0,
                if avail_w < 900.0 { 12.0 } else { 16.0 },
                14usize,
                12usize,
            ),
            GridSize::Large => (
                130.0,
                if avail_w < 900.0 { 14.0 } else { 18.0 },
                10usize,
                10usize,
            ),
        };
        let cols =
            (((avail_w + gap_raw) / (target + gap_raw)).floor() as usize).clamp(4, max_cols);
        let cell_raw =
            (avail_w - gap_raw * (cols.saturating_sub(1) as f32)) / cols as f32;
        let inner_h = (pager_h - PAGE_PAD_V * zoom).max(120.0);
        let rows =
            (((inner_h + gap_raw) / (cell_raw + gap_raw)).floor() as usize).clamp(2, max_rows);
        let cell = cell_raw / zoom;
        let gap = gap_raw / zoom;
        let grid_w = cols as f32 * cell + (cols - 1) as f32 * gap;
        let grid_h = rows as f32 * cell + (rows - 1) as f32 * gap;
        DeskMetrics {
            cols,
            rows,
            cell,
            gap,
            grid_w,
            grid_h,
        }
    }

    pub fn layout(&self) -> DeskLayout {
        self.layout_for_items(&self.items)
    }

    /// 按给定槽位映射计算布局（不修改 `self.slots`；录制/动画规划用）。
    pub fn layout_for_slots(&self, slots: &HashMap<u64, GridSlot>) -> DeskLayout {
        self.layout_inner(&self.items, Some(slots))
    }

    /// 按给定 items 计算网格布局：记录在 `slots` 的项严格落在指定整数格位；
    /// 未记录槽位的新项 / 旧配置只做一次性兜底排布，绝不移动已有槽位的项。
    pub fn layout_for_items(&self, items: &[DeskItem]) -> DeskLayout {
        self.layout_inner(items, None)
    }

    fn layout_inner(&self, items: &[DeskItem], slots_override: Option<&HashMap<u64, GridSlot>>) -> DeskLayout {
        self.layout_in(items, slots_override.unwrap_or(&self.slots), self.root_rect,
            self.bottom_bar_reserved(), crate::theme::view_zoom())
    }

    pub(crate) fn surface_layout(&self, root: [f32; 4], dock: bool) -> DeskLayout {
        self.layout_in(&self.items, &self.slots, root, dock, 1.0)
    }

    fn layout_in(&self, items: &[DeskItem], slots_ref: &HashMap<u64, GridSlot>,
        root: [f32; 4], reserve_bar: bool, zoom: f32) -> DeskLayout {
        let metrics = self.metrics_for(root, reserve_bar, zoom);
        let cols = metrics.cols;
        let rows = metrics.rows;
        let bottom_h = if reserve_bar { DOCK_BAR_HEIGHT } else { 0.0 };
        let pager_h = (root[3] - 22.0 - bottom_h).max(220.0);
        let grid_x = root[0] + (root[2] - metrics.grid_w) / 2.0;
        let grid_y = root[1] + (pager_h - metrics.grid_h) / 2.0;
        let mut pages: Vec<Vec<PlacedItem>> = vec![Vec::new()];
        let mut occ: Vec<HashSet<(usize, usize)>> = vec![HashSet::new()];
        let mut fixed_ids: HashSet<u64> = HashSet::new();

        // 第一遍：显式网格槽位（夹回当前窗口可用范围；冲突时退回兜底）。
        for (index, item) in items.iter().enumerate() {
            let Some(slot) = slots_ref.get(&item.id).copied() else {
                continue;
            };
            let w = (item.w as usize).clamp(1, cols);
            let h = (item.h as usize).clamp(1, rows);
            let page = slot.page.min(64);
            let col = slot.col.min(cols.saturating_sub(w));
            let row = slot.row.min(rows.saturating_sub(h));
            while pages.len() <= page {
                pages.push(Vec::new());
                occ.push(HashSet::new());
            }
            let fits = (0..h).all(|dy| {
                (0..w).all(|dx| !occ[page].contains(&(col + dx, row + dy)))
            });
            if !fits {
                continue;
            }
            for dy in 0..h {
                for dx in 0..w {
                    occ[page].insert((col + dx, row + dy));
                }
            }
            pages[page].push(PlacedItem {
                item_index: index,
                item_id: item.id,
                page,
                x: col,
                y: row,
                w,
                h,
            });
            fixed_ids.insert(item.id);
        }

        // 第二遍：没有槽位的项用首次适配兜底，已有槽位的项保持不动。
        for (index, item) in items.iter().enumerate() {
            if fixed_ids.contains(&item.id) {
                continue;
            }
            let (mut w, mut h) = (
                (item.w as usize).clamp(1, cols),
                (item.h as usize).clamp(1, rows),
            );
            let mut pi = 0usize;
            loop {
                if pi >= pages.len() {
                    pages.push(Vec::new());
                    occ.push(HashSet::new());
                }
                let mut spot: Option<(usize, usize)> = None;
                'search: for y in 0..=rows.saturating_sub(h) {
                    for x in 0..=cols.saturating_sub(w) {
                        let mut fits = true;
                        for dy in 0..h {
                            for dx in 0..w {
                                if occ[pi].contains(&(x + dx, y + dy)) {
                                    fits = false;
                                    break;
                                }
                            }
                            if !fits {
                                break;
                            }
                        }
                        if fits {
                            spot = Some((x, y));
                            break 'search;
                        }
                    }
                }
                if let Some((x, y)) = spot {
                    for dy in 0..h {
                        for dx in 0..w {
                            occ[pi].insert((x + dx, y + dy));
                        }
                    }
                    pages[pi].push(PlacedItem {
                        item_index: index,
                        item_id: item.id,
                        page: pi,
                        x,
                        y,
                        w,
                        h,
                    });
                    break;
                }
                pi += 1;
                if pi > 200 {
                    // 兜底：把放不下的元素强制缩小到单格，避免死循环。
                    w = 1;
                    h = 1;
                    pi = 0;
                }
            }
        }
        DeskLayout {
            root,
            metrics,
            grid_x,
            grid_y,
            page_w: root[2].max(360.0),
            pages,
        }
    }

    /// 切换全局网格标准（小 / 中 / 大）：按当前布局的归一化相对位置换算槽位；
    /// 只有撞格 / 越界的项才就近找空闲格，不整体整理其他项。
    pub fn set_grid_size(&mut self, size: GridSize) -> bool {
        if self.grid_size == size {
            return false;
        }
        let old_layout = self.layout();
        let old_cols = old_layout.metrics.cols.max(1) as f32;
        let old_rows = old_layout.metrics.rows.max(1) as f32;
        let captures: Vec<(u64, usize, f32, f32)> = self
            .items
            .iter()
            .map(|item| {
                if let Some(p) = old_layout.placed(item.id) {
                    (
                        item.id,
                        p.page.min(64),
                        (p.x as f32 + p.w as f32 * 0.5) / old_cols,
                        (p.y as f32 + p.h as f32 * 0.5) / old_rows,
                    )
                } else {
                    (item.id, 0, 0.0, 0.0)
                }
            })
            .collect();

        self.grid_size = size;
        let metrics = self.metrics();
        let cols = metrics.cols;
        let rows = metrics.rows;
        let mut occ: Vec<HashSet<(usize, usize)>> = vec![HashSet::new()];
        let mut new_slots: HashMap<u64, GridSlot> = HashMap::new();
        for (id, old_page, nx, ny) in captures {
            let Some(item) = self.item(id).cloned() else {
                continue;
            };
            let w = (item.w as usize).clamp(1, cols);
            let h = (item.h as usize).clamp(1, rows);
            let desired_col = (nx * cols as f32 - w as f32 * 0.5)
                .round()
                .clamp(0.0, cols.saturating_sub(w) as f32) as usize;
            let desired_row = (ny * rows as f32 - h as f32 * 0.5)
                .round()
                .clamp(0.0, rows.saturating_sub(h) as f32) as usize;
            let page = old_page.min(64);
            if occ.len() <= page {
                occ.resize_with(page + 1, HashSet::new);
            }
            let mut chosen: Option<(usize, usize, usize)> = None;
            if let Some((col, row)) =
                nearest_fit_in_occ(&occ[page], cols, rows, w, h, desired_col, desired_row)
            {
                chosen = Some((page, col, row));
            } else {
                for extra in 1..=200usize {
                    let p = page + extra;
                    if occ.len() <= p {
                        occ.resize_with(p + 1, HashSet::new);
                    }
                    if let Some((col, row)) =
                        nearest_fit_in_occ(&occ[p], cols, rows, w, h, desired_col, desired_row)
                    {
                        chosen = Some((p, col, row));
                        break;
                    }
                }
            }
            let (pg, col, row) = chosen.unwrap_or((page, 0, 0));
            if occ.len() <= pg {
                occ.resize_with(pg + 1, HashSet::new);
            }
            for dy in 0..h {
                for dx in 0..w {
                    occ[pg].insert((col + dx, row + dy));
                }
            }
            new_slots.insert(
                id,
                GridSlot {
                    page: pg,
                    col,
                    row,
                },
            );
        }
        self.slots = new_slots;
        true
    }

    /// 把当前布局的槽位固化到 `slots`（只补缺失项）：之后增删、拖动只改目标项，
    /// 不会自动整理或移动其他桌面项。
    pub fn freeze_slots(&mut self) {
        self.freeze_and_layout();
    }

    fn freeze_and_layout(&mut self) -> DeskLayout {
        let layout = self.layout();
        let mut add: Vec<(u64, GridSlot)> = Vec::new();
        for placed in layout.pages.iter().flatten() {
            if !self.slots.contains_key(&placed.item_id) {
                add.push((
                    placed.item_id,
                    GridSlot {
                        page: placed.page,
                        col: placed.x,
                        row: placed.y,
                    },
                ));
            }
        }
        for (id, slot) in add {
            self.slots.insert(id, slot);
        }
        layout
    }

    pub fn retain_slots(&mut self) {
        let ids: HashSet<u64> = self.items.iter().map(|i| i.id).collect();
        self.slots.retain(|id, _| ids.contains(id));
    }

    pub fn clear_slots(&mut self) {
        self.slots.clear();
    }

    /// 把桌面项放到指定整数网格槽位（越界自动夹回），返回槽位或尺寸是否变化。
    /// `size` 为 `Some((w, h))` 时同时应用缩小放置后的新尺寸（由调用方保证不小于最小尺寸）。
    pub fn place_item_at_slot(
        &mut self,
        layout: &DeskLayout,
        item_id: u64,
        slot: GridSlot,
    ) -> bool {
        self.place_item_at_slot_with_size(layout, item_id, slot, None)
    }

    pub fn place_item_at_slot_with_size(
        &mut self,
        layout: &DeskLayout,
        item_id: u64,
        slot: GridSlot,
        size: Option<(u8, u8)>,
    ) -> bool {
        let Some(item) = self.item(item_id).cloned() else {
            return false;
        };
        let m = &layout.metrics;
        let (w, h) = match size {
            Some((w, h)) => (w as usize, h as usize),
            None => (item.w as usize, item.h as usize),
        };
        let w = w.clamp(1, m.cols);
        let h = h.clamp(1, m.rows);
        let normalized = GridSlot {
            page: slot.page.min(64),
            col: slot.col.min(m.cols.saturating_sub(w)),
            row: slot.row.min(m.rows.saturating_sub(h)),
        };
        let slot_changed = self.slots.get(&item_id).copied() != Some(normalized);
        let size_changed = size.is_some_and(|(nw, nh)| nw != item.w || nh != item.h);
        if slot_changed {
            self.slots.insert(item_id, normalized);
        }
        if size_changed
            && let Some(item) = self.item_mut(item_id)
        {
            item.w = w as u8;
            item.h = h as u8;
        }
        slot_changed || size_changed
    }

    /// 在指定页为给定尺寸找到离期望格最近的空闲整数槽位（不移动任何其他项）。
    pub fn nearest_free_slot_for(
        &self,
        layout: &DeskLayout,
        page: usize,
        w: u8,
        h: u8,
        desired_col: usize,
        desired_row: usize,
        exclude: Option<u64>,
    ) -> Option<GridSlot> {
        let m = &layout.metrics;
        let w = (w as usize).clamp(1, m.cols);
        let h = (h as usize).clamp(1, m.rows);
        let max_col = m.cols.saturating_sub(w);
        let max_row = m.rows.saturating_sub(h);
        let mut occ: HashSet<(usize, usize)> = HashSet::new();
        // 目标页尚未落盘（拖到新页）时按空页处理。
        if let Some(entries) = layout.pages.get(page) {
            for p in entries {
                if Some(p.item_id) == exclude {
                    continue;
                }
                for dy in 0..p.h {
                    for dx in 0..p.w {
                        occ.insert((p.x + dx, p.y + dy));
                    }
                }
            }
        }
        let dc = desired_col.min(max_col);
        let dr = desired_row.min(max_row);
        let mut best: Option<((usize, usize, usize), usize, usize)> = None;
        for row in 0..=max_row {
            for col in 0..=max_col {
                let fits = (0..h)
                    .all(|dy| (0..w).all(|dx| !occ.contains(&(col + dx, row + dy))));
                if !fits {
                    continue;
                }
                let key = (col.abs_diff(dc).pow(2) + row.abs_diff(dr).pow(2), row, col);
                if best.is_none_or(|(best_key, _, _)| key < best_key) {
                    best = Some((key, col, row));
                }
            }
        }
        best.map(|(_, col, row)| GridSlot { page, col, row })
    }

    /// 在指定页找到离期望格最近的空闲整数槽位（不移动任何其他项）。
    pub fn nearest_free_slot(
        &self,
        layout: &DeskLayout,
        item_id: u64,
        page: usize,
        desired_col: usize,
        desired_row: usize,
    ) -> Option<GridSlot> {
        let item = self.item(item_id)?;
        self.nearest_free_slot_for(
            layout,
            page,
            item.w,
            item.h,
            desired_col,
            desired_row,
            Some(item_id),
        )
    }

    pub fn set_window_rect(&mut self, rect: [f32; 4]) -> bool {
        let changed = (self.root_rect[0] - rect[0]).abs() > 0.5
            || (self.root_rect[1] - rect[1]).abs() > 0.5
            || (self.root_rect[2] - rect[2]).abs() > 0.5
            || (self.root_rect[3] - rect[3]).abs() > 0.5;
        if changed {
            self.root_rect = rect;
        }
        changed
    }

    pub fn page_count(&self) -> usize {
        self.layout().page_count()
    }

    pub fn clamp_page(&mut self) -> usize {
        let pages = self.page_count();
        if self.page >= pages {
            self.page = pages.saturating_sub(1);
        }
        self.page
    }

    /* ---------------- 桌面项管理 ---------------- */

    pub(crate) fn alloc_id(&mut self) -> u64 {
        let id = self.next_item_id.max(1);
        self.next_item_id = id.saturating_add(1);
        id
    }

    pub fn item(&self, id: u64) -> Option<&DeskItem> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: u64) -> Option<&mut DeskItem> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    pub fn has_kind(&self, kind: WidgetKind) -> bool {
        self.items
            .iter()
            .any(|i| i.kind.widget_plugin() == Some(kind))
    }

    pub fn has_system(&self) -> bool {
        self.items.iter().any(|i| i.is_system())
    }

    /// 「系统功能」作为可选小组件手动添加（最多一个）。
    pub fn add_system(&mut self) -> Option<u64> {
        if self.has_system() {
            return None;
        }
        self.freeze_slots();
        let id = self.alloc_id();
        self.items.push(DeskItem {
            id,
            kind: DeskItemKind::System,
            w: SYSTEM_DEFAULT_SIZE.0,
            h: SYSTEM_DEFAULT_SIZE.1,
        });
        Some(id)
    }

    pub fn add_widget(&mut self, kind: WidgetKind) -> u64 {
        self.freeze_slots();
        let id = self.alloc_id();
        let (w, h) = kind.default_size();
        self.items.push(DeskItem {
            id,
            kind: kind.item_kind(),
            w,
            h,
        });
        id
    }

    pub fn add_plugin_widget(
        &mut self,
        plugin_id: &str,
        widget_id: &str,
        default_w: u8,
        default_h: u8,
        min_w: u8,
        min_h: u8,
    ) -> u64 {
        self.freeze_slots();
        let id = self.alloc_id();
        let min_w = min_w.max(PLUGIN_MIN_SIZE.0);
        let min_h = min_h.max(PLUGIN_MIN_SIZE.1);
        let w = default_w.clamp(min_w, MAX_WIDGET_W);
        let h = default_h.clamp(min_h, MAX_WIDGET_H);
        let item = DeskItem {
            id,
            kind: DeskItemKind::Plugin {
                plugin_id: plugin_id.to_string(),
                widget_id: widget_id.to_string(),
            },
            w,
            h,
        };
        // 新插件组件插在普通 App 图标之前，避免添加后落到最后几页看不到。
        let insert_at = self
            .items
            .iter()
            .position(|i| matches!(i.kind, DeskItemKind::App { .. } | DeskItemKind::Folder { .. }))
            .unwrap_or(self.items.len());
        self.items.insert(insert_at, item);
        id
    }

    pub fn remove_item(&mut self, id: u64) -> Option<DeskItemKind> {
        let idx = self.items.iter().position(|i| i.id == id)?;
        self.freeze_slots();
        let item = self.items.remove(idx);
        self.slots.remove(&id);
        if self.app_menu.as_ref().is_some_and(|m| m.item_id == Some(id)) {
            self.app_menu = None;
        }
        if self.folder_panel == Some(id) {
            self.folder_panel = None;
        }
        if self.rename_folder == Some(id) {
            self.rename_folder = None;
        }
        Some(item.kind)
    }

    pub fn app_item_status(&self, app_id: &str) -> Option<(u64, bool)> {
        // (item_id, in_folder)
        for item in &self.items {
            match &item.kind {
                DeskItemKind::App { app_id: id } if id == app_id => return Some((item.id, false)),
                DeskItemKind::Folder { apps, .. } if apps.iter().any(|id| id == app_id) => {
                    return Some((item.id, true));
                }
                _ => {}
            }
        }
        None
    }

    pub fn app_on_desktop(&self, app_id: &str) -> bool {
        self.app_item_status(app_id).is_some()
    }

    /// 从桌面移除 App（可随时从软件库详情或「添加小部件 → 添加应用」重新添加）。
    /// 不删除 App 本身，也允许之后再次手动添加到桌面。
    pub fn hide_app(&mut self, app_id: &str) -> bool {
        self.freeze_slots();
        let mut changed = false;
        let mut out: Vec<DeskItem> = Vec::new();
        for mut item in self.items.drain(..) {
            match item.kind.clone() {
                DeskItemKind::App { app_id: id } if id == app_id => {
                    changed = true;
                    if self.app_menu.as_ref().is_some_and(|m| m.item_id == Some(item.id)) {
                        self.app_menu = None;
                    }
                }
                DeskItemKind::Folder { name, apps } if apps.iter().any(|id| id == app_id) => {
                    changed = true;
                    if self.folder_panel == Some(item.id) {
                        self.folder_panel = None;
                    }
                    let rest: Vec<String> = apps.into_iter().filter(|id| id != app_id).collect();
                    if rest.len() >= 2 {
                        item.kind = DeskItemKind::Folder { name, apps: rest };
                        out.push(item);
                    } else if rest.len() == 1 {
                        item.kind = DeskItemKind::App {
                            app_id: rest.into_iter().next().unwrap(),
                        };
                        item.clamp_size();
                        out.push(item);
                    }
                }
                _ => out.push(item),
            }
        }
        self.items = out;
        self.retain_slots();
        changed
    }

    pub fn restore_app(&mut self, app_id: &str) -> bool {
        if self.app_on_desktop(app_id) {
            return false;
        }
        let layout = self.freeze_and_layout();
        let pages = layout.page_count();
        let current = self.page.min(pages - 1);
        // Keep row-major placement, starting with the visible page. Only grow after
        // checking every existing page, including holes before the current one.
        let slot = (current..pages).chain(0..current).find_map(|page| {
            let occupied = layout.occupied_cells(page, None);
            (0..layout.metrics.rows).find_map(|row| {
                (0..layout.metrics.cols)
                    .find(|&col| !occupied.contains(&(col, row)))
                    .map(|col| GridSlot { page, col, row })
            })
        }).unwrap_or(GridSlot { page: pages, col: 0, row: 0 });
        let id = self.alloc_id();
        self.slots.insert(id, slot);
        self.items.push(DeskItem {
            id,
            kind: DeskItemKind::App {
                app_id: app_id.to_string(),
            },
            w: 1,
            h: 1,
        });
        true
    }

    /// 与 Dock 扫描结果同步：只移除已经卸载、不再存在的 App，不会自动添加新软件。
    /// 桌面 AppIcon 由用户从软件库详情或「添加小部件 → 添加应用」手动添加。
    pub fn sync_apps(&mut self, present: &[String]) -> bool {
        self.freeze_slots();
        let present_set: HashSet<&str> = present.iter().map(|s| s.as_str()).collect();
        let mut changed = false;
        let mut out: Vec<DeskItem> = Vec::new();
        for mut item in self.items.drain(..) {
            match item.kind.clone() {
                DeskItemKind::App { app_id } => {
                    if present_set.contains(app_id.as_str()) {
                        out.push(item);
                    } else {
                        changed = true;
                    }
                }
                DeskItemKind::Folder { name, apps } => {
                    let rest: Vec<String> = apps
                        .iter()
                        .filter(|id| present_set.contains(id.as_str()))
                        .cloned()
                        .collect();
                    if rest.len() != apps.len() || rest.len() < 2 {
                        changed = true;
                    }
                    if rest.len() >= 2 {
                        item.kind = DeskItemKind::Folder { name, apps: rest };
                        out.push(item);
                    } else if rest.len() == 1 {
                        item.kind = DeskItemKind::App {
                            app_id: rest.into_iter().next().unwrap(),
                        };
                        item.clamp_size();
                        out.push(item);
                    }
                }
                _ => out.push(item),
            }
        }
        self.items = out;
        self.retain_slots();
        let before_pins = self.pinned_apps.len();
        self.pinned_apps
            .retain(|id| present_set.contains(id.as_str()));
        if self.pinned_apps.len() != before_pins {
            changed = true;
        }
        changed
    }

    pub fn merge_apps_to_folder(&mut self, target_id: u64, dragged_id: u64) -> Option<u64> {
        if target_id == dragged_id {
            return None;
        }
        let target_idx = self.items.iter().position(|i| i.id == target_id)?;
        let dragged_idx = self.items.iter().position(|i| i.id == dragged_id)?;
        let (target_app, target_level) = match &self.items[target_idx].kind {
            DeskItemKind::App { app_id } => (app_id.clone(), self.items[target_idx].size_level()),
            _ => return None,
        };
        let dragged_app = match &self.items[dragged_idx].kind {
            DeskItemKind::App { app_id } => app_id.clone(),
            _ => return None,
        };
        self.freeze_slots();
        let folder_id = self.alloc_id();
        let inherited = self.slots.remove(&target_id);
        self.slots.remove(&dragged_id);
        if let Some(slot) = inherited {
            self.slots.insert(folder_id, slot);
        }
        let folder = DeskItem {
            id: folder_id,
            kind: DeskItemKind::Folder {
                name: "文件夹".into(),
                apps: vec![target_app, dragged_app],
            },
            w: target_level,
            h: target_level,
        };
        self.items[target_idx] = folder;
        self.items.remove(dragged_idx);
        Some(folder_id)
    }

    pub fn add_app_to_folder(&mut self, folder_id: u64, app_item_id: u64) -> bool {
        let Some(folder_idx) = self.items.iter().position(|i| i.id == folder_id) else {
            return false;
        };
        if !self.items[folder_idx].is_folder() {
            return false;
        }
        let Some(app_idx) = self.items.iter().position(|i| i.id == app_item_id) else {
            return false;
        };
        let DeskItemKind::App { app_id } = self.items[app_idx].kind.clone() else {
            return false;
        };
        self.freeze_slots();
        if let DeskItemKind::Folder { apps, .. } = &mut self.items[folder_idx].kind
            && !apps.iter().any(|id| id == &app_id)
        {
            apps.push(app_id);
        }
        self.slots.remove(&app_item_id);
        self.items.remove(app_idx);
        true
    }

    pub fn dissolve_folder(&mut self, folder_id: u64) -> bool {
        let Some(idx) = self.items.iter().position(|i| i.id == folder_id) else {
            return false;
        };
        self.freeze_slots();
        let item = self.items.remove(idx);
        let DeskItemKind::Folder { apps, .. } = item.kind else {
            self.items.insert(idx, item);
            return false;
        };
        let mut folder_slot = self.slots.remove(&folder_id);
        let mut insert_at = idx;
        for app_id in apps {
            let id = self.alloc_id();
            if let Some(slot) = folder_slot.take() {
                self.slots.insert(id, slot);
            }
            self.items.insert(
                insert_at,
                DeskItem {
                    id,
                    kind: DeskItemKind::App { app_id },
                    w: 1,
                    h: 1,
                },
            );
            insert_at += 1;
        }
        if self.folder_panel == Some(folder_id) {
            self.folder_panel = None;
        }
        if self.rename_folder == Some(folder_id) {
            self.rename_folder = None;
        }
        true
    }

    /// 文件夹面板里把某个 App 移回桌面；文件夹只剩 1 个时自动解散为 AppIcon。
    pub fn remove_app_from_folder(&mut self, folder_id: u64, app_id: &str) -> bool {
        let Some(idx) = self.items.iter().position(|i| i.id == folder_id) else {
            return false;
        };
        self.freeze_slots();
        if let DeskItemKind::Folder { apps, .. } = &mut self.items[idx].kind {
            if !apps.iter().any(|id| id == app_id) {
                return false;
            }
            apps.retain(|id| id != app_id);
        } else {
            return false;
        }
        let out_id = self.alloc_id();
        self.items.insert(
            idx + 1,
            DeskItem {
                id: out_id,
                kind: DeskItemKind::App {
                    app_id: app_id.to_string(),
                },
                w: 1,
                h: 1,
            },
        );
        let remaining = match &self.items[idx].kind {
            DeskItemKind::Folder { apps, .. } => apps.clone(),
            _ => Vec::new(),
        };
        if remaining.len() <= 1 {
            let mut insert_at = idx;
            let folder_kind = self.items[idx].kind.clone();
            if let DeskItemKind::Folder { apps, .. } = folder_kind {
                for id in apps {
                    let new_id = self.alloc_id();
                    self.items.insert(
                        insert_at,
                        DeskItem {
                            id: new_id,
                            kind: DeskItemKind::App { app_id: id },
                            w: 1,
                            h: 1,
                        },
                    );
                    insert_at += 1;
                }
            }
            self.items.remove(insert_at);
            if self.folder_panel == Some(folder_id) {
                self.folder_panel = None;
            }
        }
        self.retain_slots();
        true
    }

    pub fn rename_folder(&mut self, folder_id: u64, name: &str) -> bool {
        let trimmed: String = name.trim().chars().take(24).collect();
        if trimmed.is_empty() {
            return false;
        }
        let Some(item) = self.items.iter_mut().find(|i| i.id == folder_id) else {
            return false;
        };
        if let DeskItemKind::Folder { name: n, .. } = &mut item.kind {
            *n = trimmed;
            true
        } else {
            false
        }
    }

    /* ---------------- 固定 / 音乐 ---------------- */

    pub fn is_pinned(&self, app_id: &str) -> bool {
        self.pinned_apps.iter().any(|id| id == app_id)
    }

    pub fn toggle_pin(&mut self, app_id: &str) -> bool {
        if let Some(pos) = self.pinned_apps.iter().position(|id| id == app_id) {
            self.pinned_apps.remove(pos);
            false
        } else {
            self.pinned_apps.push(app_id.to_string());
            true
        }
    }

    pub fn music_add_paths(&mut self, paths: &[PathBuf]) -> usize {
        let mut added = 0usize;
        for path in paths {
            let Some(text) = path.to_str() else { continue };
            if text.trim().is_empty() || self.music_tracks.iter().any(|t| t.path == text) {
                continue;
            }
            self.music_tracks.push(MusicTrack::from_path(text));
            added += 1;
        }
        if added > 0 && self.current_track.is_none() && !self.music_tracks.is_empty() {
            self.current_track = Some(0);
        }
        added
    }

    fn set_output_gain(&self, player: &AudioClipPlayer) {
        player.set_volume(self.music_volume);
        player.set_muted(self.music_muted);
    }

    pub fn music_play_index(&mut self, index: usize) -> Result<(), String> {
        let Some(track) = self.music_tracks.get(index).cloned() else {
            return Err("播放列表里没有这首歌".into());
        };
        if let Some(old) = self.music_player.take() {
            old.player.stop();
        }
        self.music_error = None;
        let clip = AudioClip::from_file(&track.path)
            .map_err(|e| format!("无法解码「{}」：{e}", track.title))?;
        let player = AudioClipPlayer::open(clip)
            .map_err(|e| format!("无法打开音频输出设备：{e}"))?;
        self.set_output_gain(&player);
        let duration_secs = player.duration().as_secs_f64();
        player.play();
        self.current_track = Some(index);
        self.music_player = Some(ActiveMusic {
            player,
            track_index: index,
            title: track.title,
            duration_secs,
            position_secs: 0.0,
        });
        Ok(())
    }

    pub fn music_toggle(&mut self) -> Result<(), String> {
        if let Some(active) = self.music_player.as_ref() {
            if active.player.is_playing() {
                active.player.pause();
            } else {
                active.player.play();
            }
            return Ok(());
        }
        if self.music_tracks.is_empty() {
            return Err("播放列表为空，请先添加本地音乐".into());
        }
        let index = self
            .current_track
            .filter(|i| *i < self.music_tracks.len())
            .unwrap_or(0);
        self.music_play_index(index)
    }

    pub fn music_next(&mut self) -> Result<(), String> {
        if self.music_tracks.is_empty() {
            return Err("播放列表为空，请先添加本地音乐".into());
        }
        let cur = self
            .music_player
            .as_ref()
            .map(|a| a.track_index)
            .or(self.current_track)
            .unwrap_or(0);
        let next = (cur + 1) % self.music_tracks.len();
        self.music_play_index(next)
    }

    pub fn music_prev(&mut self) -> Result<(), String> {
        if self.music_tracks.is_empty() {
            return Err("播放列表为空，请先添加本地音乐".into());
        }
        let cur = self
            .music_player
            .as_ref()
            .map(|a| a.track_index)
            .or(self.current_track)
            .unwrap_or(0);
        let len = self.music_tracks.len();
        let prev = (cur + len - 1) % len;
        self.music_play_index(prev)
    }

    pub fn music_stop(&mut self) {
        if let Some(active) = self.music_player.take() {
            active.player.stop();
        }
    }

    pub fn music_remove_track(&mut self, index: usize) {
        if index >= self.music_tracks.len() {
            return;
        }
        let active_index = self.music_player.as_ref().map(|a| a.track_index);
        let remove_active = active_index == Some(index);
        if remove_active {
            self.music_stop();
            self.current_track = None;
        } else {
            if let Some(active) = self.music_player.as_mut()
                && active.track_index > index
            {
                active.track_index -= 1;
            }
            self.current_track = match self.current_track {
                Some(cur) if cur == index => None,
                Some(cur) if cur > index => Some(cur - 1),
                other => other,
            };
        }
        self.music_tracks.remove(index);
        if let Some(cur) = self.current_track
            && cur >= self.music_tracks.len()
        {
            self.current_track = if self.music_tracks.is_empty() {
                None
            } else {
                Some(self.music_tracks.len() - 1)
            };
        }
        if self.music_tracks.is_empty() {
            self.current_track = None;
        }
    }

    pub fn music_adjust_volume(&mut self, delta: f32) {
        self.music_volume = (self.music_volume + delta).clamp(0.0, 1.0);
        if let Some(active) = self.music_player.as_ref() {
            active.player.set_volume(self.music_volume);
        }
    }

    pub fn music_toggle_mute(&mut self) {
        self.music_muted = !self.music_muted;
        if let Some(active) = self.music_player.as_ref() {
            active.player.set_muted(self.music_muted);
        }
    }

    pub fn music_is_playing(&self) -> bool {
        self.music_player
            .as_ref()
            .is_some_and(|active| active.player.is_playing())
    }

    pub fn poll_music(&mut self) -> bool {
        let mut ended = false;
        let mut device_lost: Option<String> = None;
        let mut playing = false;
        if let Some(active) = self.music_player.as_mut() {
            let rate = active.player.sample_rate().max(1) as f64;
            active.position_secs = (active.player.frame_position() as f64 / rate)
                .clamp(0.0, active.duration_secs.max(0.0));
            if active.player.is_playing() {
                playing = true;
            }
            match active.player.state() {
                AudioOutputState::Ended => ended = true,
                AudioOutputState::DeviceLost(err) => device_lost = Some(err),
                _ => {}
            }
        }
        if let Some(err) = device_lost {
            self.music_player = None;
            self.music_error = Some(format!("音频输出设备不可用：{err}"));
            return true;
        }
        if ended {
            let count = self.music_tracks.len();
            if count == 0 {
                self.music_player = None;
            } else {
                let cur = self
                    .music_player
                    .as_ref()
                    .map(|a| a.track_index)
                    .unwrap_or(0);
                let next = (cur + 1) % count;
                if let Err(e) = self.music_play_index(next) {
                    self.music_error = Some(e);
                }
            }
            return true;
        }
        playing
    }
}

#[derive(Debug, PartialEq)]
struct ParsedConfig {
    items: Vec<DeskItem>,
    slots: HashMap<u64, GridSlot>,
    grid_size: GridSize,
    folder_direct_icons: bool,
    wallpaper_source: WallpaperSource,
    wallpaper_brightness: WallpaperBrightness,
    wallpaper_custom: Option<String>,
    pinned_apps: Vec<String>,
    music_volume: f32,
    music_muted: bool,
    saved_layout: Option<SavedLayout>,
}

/// 把保存的布局编码成一行紧凑文本写入 `console.ini`（`saved_layout=...`），
/// 字段用 `|` 分隔，桌面项用 `;` 分隔，槽位用 `,` 分隔。
fn encode_saved_layout(saved: &SavedLayout) -> String {
    let items = saved
        .items
        .iter()
        .map(|item| match &item.kind {
            DeskItemKind::System => format!("s:{}:{}:{}", item.id, item.w, item.h),
            DeskItemKind::App { app_id } => format!("a:{}:{}:{}:{}", item.id, item.w, item.h, app_id),
            DeskItemKind::Plugin { plugin_id, widget_id } => {
                format!("p:{}:{}:{}:{}:{}", item.id, item.w, item.h, plugin_id, widget_id)
            }
            DeskItemKind::Folder { name, apps } => format!(
                "f:{}:{}:{}:{}:{}",
                item.id,
                item.w,
                item.h,
                name,
                apps.join(",")
            ),
        })
        .collect::<Vec<_>>()
        .join(";");
    let slots = saved
        .slots
        .iter()
        .map(|(id, slot)| format!("{id}:{}:{}:{}", slot.page, slot.col, slot.row))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{}|{}|{}|{}|{}|{}|{}",
        saved.window_width,
        saved.window_height,
        saved.page,
        saved.grid_size.key(),
        items,
        slots,
        saved.pinned_apps.join(",")
    )
}

fn parse_saved_layout(text: &str) -> Option<SavedLayout> {
    let mut parts = text.splitn(7, '|');
    let window_width = parts.next()?.trim().parse::<u32>().ok()?;
    let window_height = parts.next()?.trim().parse::<u32>().ok()?;
    let page = parts.next()?.trim().parse::<usize>().ok()?;
    let grid_size = GridSize::from_key(parts.next()?.trim()).unwrap_or(GridSize::Medium);
    let items_text = parts.next().unwrap_or("");
    let slots_text = parts.next().unwrap_or("");
    let pins_text = parts.next().unwrap_or("");
    if window_width == 0 || window_height == 0 {
        return None;
    }
    let mut items: Vec<DeskItem> = Vec::new();
    for raw in items_text.split(';').filter(|s| !s.is_empty()) {
        let fields: Vec<&str> = raw.split(':').collect();
        let (Some(kind), Some(id), Some(w), Some(h)) = (
            fields.first().copied(),
            fields.get(1).and_then(|s| s.trim().parse::<u64>().ok()),
            fields.get(2).and_then(|s| s.trim().parse::<u8>().ok()),
            fields.get(3).and_then(|s| s.trim().parse::<u8>().ok()),
        ) else {
            continue;
        };
        let item = match kind {
            "s" => DeskItem {
                id,
                kind: DeskItemKind::System,
                w,
                h,
            },
            "a" => {
                let Some(app_id) = fields.get(4).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                    continue;
                };
                DeskItem {
                    id,
                    kind: DeskItemKind::App {
                        app_id: app_id.to_string(),
                    },
                    w,
                    h,
                }
            }
            "p" => {
                let Some(plugin_id) = fields.get(4).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let Some(widget_id) = fields.get(5).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                    continue;
                };
                DeskItem {
                    id,
                    kind: DeskItemKind::Plugin {
                        plugin_id: plugin_id.to_string(),
                        widget_id: widget_id.to_string(),
                    },
                    w,
                    h,
                }
            }
            "f" => {
                let name = fields.get(4).map(|s| s.trim()).unwrap_or("文件夹");
                let apps = fields
                    .get(5)
                    .map(|s| {
                        s.split(',')
                            .map(str::trim)
                            .filter(|a| !a.is_empty())
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                DeskItem {
                    id,
                    kind: DeskItemKind::Folder {
                        name: name.to_string(),
                        apps,
                    },
                    w,
                    h,
                }
            }
            _ => continue,
        };
        items.push(item);
    }
    let mut slots: HashMap<u64, GridSlot> = HashMap::new();
    for raw in slots_text.split(',').filter(|s| !s.is_empty()) {
        let fields: Vec<&str> = raw.split(':').collect();
        let (Some(id), Some(page), Some(col), Some(row)) = (
            fields.first().and_then(|s| s.trim().parse::<u64>().ok()),
            fields.get(1).and_then(|s| s.trim().parse::<usize>().ok()),
            fields.get(2).and_then(|s| s.trim().parse::<usize>().ok()),
            fields.get(3).and_then(|s| s.trim().parse::<usize>().ok()),
        ) else {
            continue;
        };
        slots.insert(
            id,
            GridSlot {
                page: page.min(64),
                col: col.min(256),
                row: row.min(256),
            },
        );
    }
    let pinned_apps = pins_text
        .split(',')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    Some(SavedLayout {
        window_width,
        window_height,
        page,
        grid_size,
        items,
        slots,
        pinned_apps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_kind_roundtrip() {
        for kind in WidgetKind::ALL {
            assert_eq!(WidgetKind::from_key(kind.key()), Some(kind));
            let plugin = kind.plugin();
            assert!(plugin.plugin_id.starts_with("core."));
            assert_eq!(
                WidgetKind::from_plugin(plugin.plugin_id, plugin.widget_id),
                Some(kind)
            );
            assert!(kind.item_kind().widget_plugin() == Some(kind));
        }
        assert_eq!(WidgetKind::from_key("quick_apps"), None);
        assert_eq!(WidgetKind::from_plugin("core.notes", "other"), None);
    }

    #[test]
    fn default_desktop_includes_preinstalled_notes_plugin() {
        let items = default_items(None);
        assert_eq!(items.len(), 3);
        assert!(items
            .iter()
            .any(|i| i.id == 3 && i.kind == notes_plugin_kind()));
    }

    #[test]
    fn parse_legacy_config_migrates_defaults_and_settings() {
        let parsed = ConsoleState::parse_config(
            "version=1\nwidget=3:notes\npin=reg-a\nmusic_volume=0.5\nmusic_muted=1\n",
        )
        .unwrap();
        assert_eq!(parsed.items.len(), 3);
        assert!(parsed.items.iter().any(|i| i.id == 3
            && i.kind
                == DeskItemKind::Plugin {
                    plugin_id: NOTES_PLUGIN_ID.into(),
                    widget_id: NOTES_WIDGET_ID.into(),
                }));
        assert!(!parsed.items.iter().any(|i| i.is_system()), "系统功能卡不再默认预置");
        assert!(parsed.pinned_apps.contains(&"reg-a".to_string()));
        assert!(parsed.music_muted);
        assert_eq!(ConsoleState::parse_config("garbage"), None);
    }

    #[test]
    fn parse_config_reads_wallpaper_settings_and_roundtrips() {
        // 旧版 wallpaper_variant / wallpaper_soft 迁移。
        let old_solid = ConsoleState::parse_config(
            "version=2\nwallpaper_variant=2\nwallpaper_soft=1\n",
        )
        .unwrap();
        assert_eq!(old_solid.wallpaper_source, WallpaperSource::Solid);
        assert_eq!(old_solid.wallpaper_brightness, WallpaperBrightness::Standard);

        let old_clear = ConsoleState::parse_config(
            "version=2\nwallpaper_variant=1\nwallpaper_soft=0\n",
        )
        .unwrap();
        assert_eq!(old_clear.wallpaper_source, WallpaperSource::System);
        assert_eq!(old_clear.wallpaper_brightness, WallpaperBrightness::Clear);

        let old_custom = ConsoleState::parse_config(
            "version=2\nwallpaper_variant=3\nwallpaper_custom=C:\\Pics\\my bg.png\n",
        )
        .unwrap();
        assert_eq!(old_custom.wallpaper_source, WallpaperSource::Custom);
        assert_eq!(old_custom.wallpaper_brightness, WallpaperBrightness::Standard);
        assert_eq!(old_custom.wallpaper_custom.as_deref(), Some("C:\\Pics\\my bg.png"));

        let legacy_v1 = ConsoleState::parse_config("version=1\n").unwrap();
        assert_eq!(legacy_v1.wallpaper_source, WallpaperSource::System);
        assert_eq!(legacy_v1.wallpaper_brightness, WallpaperBrightness::Standard);
        assert!(legacy_v1.wallpaper_custom.is_none());

        let explicit = ConsoleState::parse_config(
            "version=2\nwallpaper_source=system\nwallpaper_brightness=clear\n",
        )
        .unwrap();
        assert_eq!(explicit.wallpaper_source, WallpaperSource::System);
        assert_eq!(explicit.wallpaper_brightness, WallpaperBrightness::Clear);

        let mut state = ConsoleState::load();
        state.wallpaper_source = WallpaperSource::Custom;
        state.wallpaper_brightness = WallpaperBrightness::Soft;
        state.wallpaper_custom = Some("D:\\背景\\custom.jpg".into());
        let text = state.config_text();
        assert!(text.contains("wallpaper_source=custom"));
        assert!(text.contains("wallpaper_brightness=soft"));
        assert!(text.contains("wallpaper_custom=D:\\背景\\custom.jpg"));
        let reparsed = ConsoleState::parse_config(&text).unwrap();
        assert_eq!(reparsed.wallpaper_source, WallpaperSource::Custom);
        assert_eq!(reparsed.wallpaper_brightness, WallpaperBrightness::Soft);
        assert_eq!(reparsed.wallpaper_custom.as_deref(), Some("D:\\背景\\custom.jpg"));
    }

    #[test]
    fn parse_v2_reads_all_item_kinds_and_preserves_folder_name() {
        let text = "version=2\n\
            system=1:3:2\n\
            widget=2:dev_projects:4:2\n\
            widget=3:notes:3:2\n\
            widget=4:music:4:2\n\
            folder=9:2:2:开发:工具\n\
            folder_app=9:wechat\n\
            folder_app=9:vscode\n\
            app=10:2:2:chrome\n\
            hidden=old-app\n\
            music_volume=0.4\n\
            music_muted=1\n";
        let parsed = ConsoleState::parse_v2_config(text).unwrap();
        assert_eq!(parsed.items.len(), 6);
        let folder = parsed
            .items
            .iter()
            .find(|i| i.id == 9)
            .expect("folder exists");
        assert_eq!(
            folder.kind,
            DeskItemKind::Folder {
                name: "开发:工具".into(),
                apps: vec!["wechat".into(), "vscode".into()]
            }
        );
        assert_eq!((folder.w, folder.h), (2, 2));
        let notes = parsed.items.iter().find(|i| i.id == 3).unwrap();
        assert_eq!(
            notes.kind,
            DeskItemKind::Plugin {
                plugin_id: NOTES_PLUGIN_ID.into(),
                widget_id: NOTES_WIDGET_ID.into(),
            }
        );
        assert_eq!((notes.w, notes.h), (3, 2), "旧内置笔记迁移到同名外部插件组件并保留尺寸");
        let app = parsed.items.iter().find(|i| i.id == 10).unwrap();
        assert_eq!((app.w, app.h), (1, 1), "App 图标统一 1×1，大小由全局网格决定");
        assert_eq!(parsed.music_volume, 0.4);
        assert!(parsed.music_muted);
    }

    #[test]
    fn saved_layout_roundtrips_through_config_text() {
        let mut source = ConsoleState {
            desktop_session: Default::default(),
            items: Vec::new(),
            slots: HashMap::new(),
            grid_size: GridSize::Large,
            folder_direct_icons: true,
            next_item_id: 1,
            picker_open: false,
            picker_filter: PickerFilter::All,
            picker_search: TextEdit::default(),
            page: 1,
            edit_mode: false,
            wallpaper_source: WallpaperSource::System,
            wallpaper_brightness: WallpaperBrightness::Standard,
            wallpaper_custom: None,
            background_open: false,
            undo: None,
            root_rect: [0.0, 66.0, 1440.0, 834.0],
            pinned_apps: vec!["chrome".into(), "vscode".into()],
            drag: None,
            folder_drag: None,
            dock_drag: None,
            dock_drag_suppress: None,
            resize: None,
            app_menu: None,
            desktop_menu: None,
            menu_dismiss_item: None,
            folder_panel: None,
            rename_folder: None,
            rename_input: TextEdit::default(),
            rename_error: None,
            music_tracks: Vec::new(),
            current_track: None,
            music_player: None,
            music_volume: 0.8,
            music_muted: false,
            music_error: None,
            saved_layout: None,
            observed_window: std::cell::Cell::new([1280.0, 720.0]),
            pending_window_size: None,
        };
        source.items = sanitize_items(vec![
            DeskItem {
                id: 10,
                kind: DeskItemKind::App {
                    app_id: "chrome".into(),
                },
                w: 1,
                h: 1,
            },
            DeskItem {
                id: 11,
                kind: DeskItemKind::Folder {
                    name: "开发".into(),
                    apps: vec!["wechat".into(), "vscode".into()],
                },
                w: 2,
                h: 2,
            },
        ]);
        source.slots.insert(
            10,
            GridSlot {
                page: 0,
                col: 3,
                row: 2,
            },
        );
        source.slots.insert(
            11,
            GridSlot {
                page: 1,
                col: 1,
                row: 4,
            },
        );
        let saved = source.to_saved_layout(1280.0, 720.0);
        source.saved_layout = Some(saved.clone());
        let text = source.config_text();
        assert!(text.contains("saved_layout="), "config text keeps saved layout");
        let parsed = ConsoleState::parse_config(&text).expect("saved layout config parses");
        assert_eq!(parsed.saved_layout, Some(saved));
        let restored = parsed.saved_layout.unwrap();
        assert_eq!(restored.window_width, 1280);
        assert_eq!(restored.window_height, 720);
        assert_eq!(restored.grid_size, GridSize::Large);
    }

    #[test]
    fn sanitize_converts_small_folders_without_forcing_system() {
        let items = sanitize_items(vec![
            DeskItem {
                id: 5,
                kind: DeskItemKind::Folder {
                    name: "开发".into(),
                    apps: vec!["wechat".into(), "wechat".into()],
                },
                w: 2,
                h: 2,
            },
            DeskItem {
                id: 6,
                kind: DeskItemKind::App {
                    app_id: "wechat".into(),
                },
                w: 3,
                h: 1,
            },
        ]);
        assert!(!items.iter().any(|i| i.is_system()), "系统功能卡不再强制补入");
        assert_eq!(
            items[0].kind,
            DeskItemKind::App {
                app_id: "wechat".into()
            }
        );
        assert_eq!((items[0].w, items[0].h), (1, 1));
        // 重复的 App 项会被丢弃
        assert_eq!(items.len(), 1);

        // 系统功能卡可作为可选小组件手动添加，最多一个。
        let mut state = ConsoleState {
            desktop_session: Default::default(),
            items: default_items(Some(3)),
            slots: HashMap::new(),
            grid_size: GridSize::Medium,
            folder_direct_icons: true,
            next_item_id: 9,
            picker_open: false,
            picker_filter: PickerFilter::All,
            picker_search: TextEdit::default(),
            page: 0,
            edit_mode: false,
            wallpaper_source: WallpaperSource::System,
            wallpaper_brightness: WallpaperBrightness::Standard,
            wallpaper_custom: None,
            background_open: false,
            undo: None,
            root_rect: [0.0, 66.0, 1440.0, 834.0],
            pinned_apps: Vec::new(),
            drag: None,
            folder_drag: None,
            dock_drag: None,
            dock_drag_suppress: None,
            resize: None,
            app_menu: None,
            desktop_menu: None,
            menu_dismiss_item: None,
            folder_panel: None,
            rename_folder: None,
            rename_input: TextEdit::default(),
            rename_error: None,
            music_tracks: Vec::new(),
            current_track: None,
            music_player: None,
            music_volume: 0.8,
            music_muted: false,
            music_error: None,
            saved_layout: None,
            observed_window: std::cell::Cell::new([1440.0, 900.0]),
            pending_window_size: None,
        };
        assert!(state.add_system().is_some());
        assert!(state.has_system());
        assert!(state.add_system().is_none());
    }

    #[test]
    fn layout_packs_default_desktop_with_12_cols_and_full_height_rows() {
        let mut state = ConsoleState {
            desktop_session: Default::default(),
            items: default_items(Some(3)),
            slots: HashMap::new(),
            grid_size: GridSize::Medium,
            folder_direct_icons: true,
            next_item_id: 5,
            picker_open: false,
            picker_filter: PickerFilter::All,
            picker_search: TextEdit::default(),
            page: 0,
            edit_mode: false,
            wallpaper_source: WallpaperSource::System,
            wallpaper_brightness: WallpaperBrightness::Standard,
            wallpaper_custom: None,
            background_open: false,
            undo: None,
            root_rect: [0.0, 66.0, 1440.0, 834.0],
            pinned_apps: Vec::new(),
            drag: None,
            folder_drag: None,
            dock_drag: None,
            dock_drag_suppress: None,
            resize: None,
            app_menu: None,
            desktop_menu: None,
            menu_dismiss_item: None,
            folder_panel: None,
            rename_folder: None,
            rename_input: TextEdit::default(),
            rename_error: None,
            music_tracks: Vec::new(),
            current_track: None,
            music_player: None,
            music_volume: 0.8,
            music_muted: false,
            music_error: None,
            saved_layout: None,
            observed_window: std::cell::Cell::new([1440.0, 900.0]),
            pending_window_size: None,
        };
        let layout = state.layout();
        assert_eq!(layout.metrics.cols, 12);
        // 无 Dock 固定项时不再为底部 Dock 预留高度：实际可用区可排满 7 行，
        // 上下仅剩不足一格宽的空隙（不再被旧顶栏 / 留白常量扣出大块死区）。
        assert_eq!(layout.metrics.rows, 7);
        let pager_h = state.root_rect[3] - 22.0;
        assert!((pager_h - layout.metrics.grid_h) < (layout.metrics.cell + layout.metrics.gap));
        assert_eq!(layout.pages.len(), 1);
        assert!(!state.has_system());
        let projects = layout.pages[0].iter().find(|p| p.item_id == 2).unwrap();
        assert_eq!((projects.x, projects.y, projects.w, projects.h), (0, 0, 4, 2));
        let notes = layout.pages[0].iter().find(|p| p.item_id == 3).unwrap();
        assert_eq!((notes.x, notes.y, notes.w, notes.h), (4, 0, 3, 2));
        let music = layout.pages[0].iter().find(|p| p.item_id == 4).unwrap();
        assert_eq!((music.x, music.y), (7, 0));
        // 默认桌面不自动展示所有软件，sync_apps 只清理已不存在的 App。
        let present: Vec<String> = ["wechat", "vscode", "chrome"].map(String::from).to_vec();
        assert!(!state.sync_apps(&present));
        assert!(!state.app_on_desktop("wechat"));
        assert!(state.restore_app("wechat"));
        assert!(state.restore_app("vscode"));
        assert!(state.app_on_desktop("wechat"));
        assert!(state.hide_app("vscode"));
        assert!(!state.app_on_desktop("vscode"));
        assert!(state.restore_app("vscode"));
        assert!(state.app_on_desktop("vscode"));
    }

    #[test]
    fn merge_and_dissolve_folder_and_sizes() {
        let mut state = ConsoleState {
            desktop_session: Default::default(),
            items: default_items(Some(3)),
            slots: HashMap::new(),
            grid_size: GridSize::Medium,
            folder_direct_icons: true,
            next_item_id: 5,
            picker_open: false,
            picker_filter: PickerFilter::All,
            picker_search: TextEdit::default(),
            page: 0,
            edit_mode: false,
            wallpaper_source: WallpaperSource::System,
            wallpaper_brightness: WallpaperBrightness::Standard,
            wallpaper_custom: None,
            background_open: false,
            undo: None,
            root_rect: [0.0, 66.0, 1440.0, 834.0],
            pinned_apps: Vec::new(),
            drag: None,
            folder_drag: None,
            dock_drag: None,
            dock_drag_suppress: None,
            resize: None,
            app_menu: None,
            desktop_menu: None,
            menu_dismiss_item: None,
            folder_panel: None,
            rename_folder: None,
            rename_input: TextEdit::default(),
            rename_error: None,
            music_tracks: Vec::new(),
            current_track: None,
            music_player: None,
            music_volume: 0.8,
            music_muted: false,
            music_error: None,
            saved_layout: None,
            observed_window: std::cell::Cell::new([1440.0, 900.0]),
            pending_window_size: None,
        };
        state.restore_app("wechat");
        state.restore_app("vscode");
        state.restore_app("chrome");
        let wechat = state.app_item_status("wechat").unwrap().0;
        let vscode = state.app_item_status("vscode").unwrap().0;
        let chrome = state.app_item_status("chrome").unwrap().0;
        let folder_id = state.merge_apps_to_folder(vscode, wechat).unwrap();
        assert!(state.item(folder_id).unwrap().is_folder());
        assert!(state.app_item_status("wechat").unwrap().1);
        assert!(state.add_app_to_folder(folder_id, chrome));
        if let DeskItemKind::Folder { apps, .. } = &state.item(folder_id).unwrap().kind {
            assert_eq!(apps.len(), 3);
        } else {
            panic!("folder missing");
        }
        assert!(state.rename_folder(folder_id, "开发工具"));
        assert_eq!(state.item(folder_id).unwrap().title(), "开发工具");
        assert!(state.remove_app_from_folder(folder_id, "chrome"));
        assert!(state.app_on_desktop("chrome"));
        assert!(state.dissolve_folder(folder_id));
        assert!(state.app_on_desktop("wechat"));
        assert!(state.app_on_desktop("vscode"));
    }

    #[test]
    fn layout_snaps_every_item_to_grid_cells_and_ignores_legacy_place_lines() {
        let mut state = ConsoleState {
            desktop_session: Default::default(),
            items: default_items(Some(3)),
            slots: HashMap::new(),
            grid_size: GridSize::Medium,
            folder_direct_icons: true,
            next_item_id: 5,
            picker_open: false,
            picker_filter: PickerFilter::All,
            picker_search: TextEdit::default(),
            page: 0,
            edit_mode: false,
            wallpaper_source: WallpaperSource::System,
            wallpaper_brightness: WallpaperBrightness::Standard,
            wallpaper_custom: None,
            background_open: false,
            undo: None,
            root_rect: [0.0, 66.0, 1440.0, 834.0],
            pinned_apps: Vec::new(),
            drag: None,
            folder_drag: None,
            dock_drag: None,
            dock_drag_suppress: None,
            resize: None,
            app_menu: None,
            desktop_menu: None,
            menu_dismiss_item: None,
            folder_panel: None,
            rename_folder: None,
            rename_input: TextEdit::default(),
            rename_error: None,
            music_tracks: Vec::new(),
            current_track: None,
            music_player: None,
            music_volume: 0.8,
            music_muted: false,
            music_error: None,
            saved_layout: None,
            observed_window: std::cell::Cell::new([1440.0, 900.0]),
            pending_window_size: None,
        };
        let layout = state.layout();
        let pitch = layout.metrics.cell + layout.metrics.gap;
        for placed in layout.pages.iter().flatten() {
            let rect = layout.item_rect(placed);
            assert!((rect[0] - (layout.grid_x + placed.x as f32 * pitch)).abs() < 0.01);
            assert!((rect[1] - (layout.grid_y + placed.y as f32 * pitch)).abs() < 0.01);
        }

        // 拖放只移动目标项并吸附到整数网格槽位，其他项不自动整理。
        state.freeze_slots();
        let before = state.layout();
        let notes_before = before.placed(3).unwrap().clone();
        let music_before = before.placed(4).unwrap().clone();
        assert!(state.place_item_at_slot(
            &before,
            2,
            GridSlot {
                page: 0,
                col: 8,
                row: 4,
            }
        ));
        let moved = state.layout();
        let projects = moved.placed(2).unwrap();
        assert_eq!((projects.x, projects.y), (8, 4));
        let notes_after = moved.placed(3).unwrap();
        let music_after = moved.placed(4).unwrap();
        assert_eq!((notes_after.x, notes_after.y), (notes_before.x, notes_before.y));
        assert_eq!((music_after.x, music_after.y), (music_before.x, music_before.y));

        // 最近空闲格吸附不会覆盖其他项。
        let snap = state.nearest_free_slot(&moved, 2, 0, 3, 0).unwrap();
        assert_eq!(snap.page, 0);
        assert!((snap.col, snap.row) != (3, 0));

        let text = state.config_text();
        assert!(text.contains("slot=2:0:8:4"));
        let parsed = ConsoleState::parse_config(&text).expect("slot config parses");
        assert_eq!(
            parsed.slots.get(&2),
            Some(&GridSlot {
                page: 0,
                col: 8,
                row: 4
            })
        );

        // 模拟旧版自由坐标配置：忽略 place 行，仅恢复整数 slot 行。
        let legacy = format!("{}place=2:0:0.12345:0.54321\n", state.config_text());
        let parsed = ConsoleState::parse_config(&legacy).expect("legacy config parses");
        assert!(parsed.slots.contains_key(&2));
        state.slots = parsed.slots;
        state.items = sanitize_items(parsed.items);
        let legacy_text = state.config_text();
        assert!(!legacy_text.contains("place="));
        let resized = state.layout();
        let projects = resized.pages[0].iter().find(|p| p.item_id == 2).unwrap();
        assert_eq!((projects.x, projects.y), (8, 4));
    }

    #[test]
    fn grid_size_tiers_scale_grid_and_remap_slots_without_losing_items() {
        let mut state = ConsoleState {
            desktop_session: Default::default(),
            items: vec![
                DeskItem {
                    id: 10,
                    kind: DeskItemKind::App {
                        app_id: "a".into(),
                    },
                    w: 1,
                    h: 1,
                },
                DeskItem {
                    id: 11,
                    kind: DeskItemKind::App {
                        app_id: "b".into(),
                    },
                    w: 1,
                    h: 1,
                },
            ],
            slots: HashMap::from([
                (
                    10,
                    GridSlot {
                        page: 0,
                        col: 10,
                        row: 5,
                    },
                ),
                (
                    11,
                    GridSlot {
                        page: 0,
                        col: 0,
                        row: 0,
                    },
                ),
            ]),
            grid_size: GridSize::Medium,
            folder_direct_icons: true,
            next_item_id: 12,
            picker_open: false,
            picker_filter: PickerFilter::All,
            picker_search: TextEdit::default(),
            page: 0,
            edit_mode: false,
            wallpaper_source: WallpaperSource::System,
            wallpaper_brightness: WallpaperBrightness::Standard,
            wallpaper_custom: None,
            background_open: false,
            undo: None,
            root_rect: [0.0, 66.0, 1440.0, 834.0],
            pinned_apps: Vec::new(),
            drag: None,
            folder_drag: None,
            dock_drag: None,
            dock_drag_suppress: None,
            resize: None,
            app_menu: None,
            desktop_menu: None,
            menu_dismiss_item: None,
            folder_panel: None,
            rename_folder: None,
            rename_input: TextEdit::default(),
            rename_error: None,
            music_tracks: Vec::new(),
            current_track: None,
            music_player: None,
            music_volume: 0.8,
            music_muted: false,
            music_error: None,
            saved_layout: None,
            observed_window: std::cell::Cell::new([1440.0, 900.0]),
            pending_window_size: None,
        };
        let medium = state.layout();
        assert_eq!((medium.metrics.cols, medium.metrics.rows), (12, 7));
        assert!(state.set_grid_size(GridSize::Large));
        let large = state.layout();
        assert_eq!((large.metrics.cols, large.metrics.rows), (9, 5));
        assert!(large.metrics.cell > medium.metrics.cell);
        assert_eq!(state.slots.len(), 2);
        assert_eq!(large.placed(10).unwrap().page, 0);
        assert_eq!(large.placed(11).unwrap().page, 0);
        let text = state.config_text();
        assert!(text.contains("grid_size=large"));
        let parsed = ConsoleState::parse_config(&text).expect("grid config parses");
        assert_eq!(parsed.grid_size, GridSize::Large);
        assert_eq!(parsed.slots.len(), 2);
        assert!(parsed.folder_direct_icons);

        state.folder_direct_icons = false;
        let direct_text = state.config_text();
        assert!(direct_text.contains("folder_direct=0"));
        let parsed_direct = ConsoleState::parse_config(&direct_text).expect("direct config parses");
        assert!(!parsed_direct.folder_direct_icons);
        state.folder_direct_icons = true;

        assert!(state.set_grid_size(GridSize::Small));
        let small = state.layout();
        assert_eq!((small.metrics.cols, small.metrics.rows), (15, 8));
        assert!(small.metrics.cell < medium.metrics.cell);
        assert_eq!(state.slots.len(), 2);
        let a = small.placed(10).unwrap();
        let b = small.placed(11).unwrap();
        let overlaps = a.x < b.x + b.w
            && b.x < a.x + a.w
            && a.y < b.y + b.h
            && b.y < a.y + a.h;
        assert!(!overlaps, "网格切档后槽位不能重叠");
        assert!(!state.set_grid_size(GridSize::Small));
    }

    #[test]
    fn folders_support_rectangular_sizes() {
        let mut folder = DeskItem {
            id: 1,
            kind: DeskItemKind::Folder {
                name: "宽文件夹".into(),
                apps: vec!["a".into(), "b".into()],
            },
            w: 4,
            h: 2,
        };
        folder.clamp_size();
        assert_eq!((folder.w, folder.h), (4, 2));
        assert!(!folder.is_square());

        let mut too_big = folder.clone();
        too_big.w = 99;
        too_big.h = 99;
        too_big.clamp_size();
        assert_eq!((too_big.w, too_big.h), (MAX_WIDGET_W, MAX_WIDGET_H));

        let mut app = DeskItem {
            id: 2,
            kind: DeskItemKind::App { app_id: "a".into() },
            w: 2,
            h: 1,
        };
        app.clamp_size();
        assert_eq!((app.w, app.h), (1, 1), "App 不再单项缩放，固定 1×1");
        assert!(app.is_square());
    }

    #[test]
    fn music_track_title_uses_file_stem() {
        let track = MusicTrack::from_path(r"C:\Music\夜的第七章.mp3");
        assert_eq!(track.title, "夜的第七章");
    }
}

#[cfg(test)]
mod plugin_size_tests {
    use super::*;

    #[test]
    fn surface_layout_isolated_from_console_geometry_and_slots() {
        let mut c = test_console_state();
        c.items.clear();
        c.slots.clear();
        for i in 0..72 { c.restore_app(&format!("app{i}")); }
        let original = c.layout();
        let slots = c.slots.clone();
        let rect = [0.0, 52.0, 800.0, 548.0];
        let layout = c.surface_layout(rect, true);
        assert_eq!(layout.root, rect);
        assert!(layout.page_count() > 1);
        assert_eq!(layout.pages.iter().flatten().count(), c.items.len());
        for page in &layout.pages {
            let mut cells = HashSet::new();
            for item in page {
                for x in item.x..item.x+item.w {
                    for y in item.y..item.y+item.h { assert!(cells.insert((x,y))); }
                }
            }
        }
        assert_eq!(c.slots, slots);
        assert_eq!(c.root_rect, original.root);
        assert_eq!(c.layout().page_count(), original.page_count());
    }

    #[test]
    fn dock_save_failure_restores_order() {
        let mut c=test_console_state();
        c.pinned_apps=vec!["a".into(),"b".into()];
        let swapped=vec!["b".into(),"a".into()];
        assert!(c.commit_dock_order(swapped.clone(),|_|Err("disk full".into())).is_err());
        assert_eq!(c.pinned_apps,["a","b"]);
        c.commit_dock_order(swapped,|state|{assert_eq!(state.pinned_apps,["b","a"]);Ok(())}).unwrap();
        assert_eq!(c.pinned_apps,["b","a"]);
    }

    #[test]
    fn add_app_prefers_visible_page_and_persists_each_slot() {
        let mut s = test_console_state();
        s.items.clear();
        s.slots.clear();
        s.restore_app("anchor");
        let anchor = s.app_item_status("anchor").unwrap().0;
        s.slots.insert(anchor, GridSlot { page: 2, col: 0, row: 0 });
        s.page = 2;
        for (id, col) in [("first", 1), ("second", 2)] {
            assert!(s.restore_app(id));
            let item = s.app_item_status(id).unwrap().0;
            assert_eq!(s.slots[&item], GridSlot { page: 2, col, row: 0 });
            assert_eq!(s.layout().placed(item).unwrap().page, 2);
            let saved = ConsoleState::parse_config(&s.config_text()).unwrap();
            assert_eq!(saved.slots[&item], s.slots[&item]);
        }
        assert!(!s.restore_app("first"));
        assert_eq!(s.slots[&anchor], GridSlot { page: 2, col: 0, row: 0 });
        assert_eq!(s.page, 2);
    }

    #[test]
    fn add_app_scans_forward_then_wraps_then_grows() {
        let mut s = test_console_state();
        s.items.clear();
        s.slots.clear();
        let m = s.metrics();
        for page in 0..3 {
            let id = s.alloc_id();
            s.items.push(DeskItem { id, kind: DeskItemKind::System, w: m.cols as u8, h: m.rows as u8 });
            s.slots.insert(id, GridSlot { page, col: 0, row: 0 });
        }
        s.page = 1;
        for (first, last, expected) in [(1, 1, 2), (1, m.cols, 0), (m.cols, m.cols, 3)] {
            s.items[0].w = first as u8;
            s.items[2].w = last as u8;
            assert!(s.restore_app("sample"));
            let item = s.app_item_status("sample").unwrap().0;
            assert_eq!(s.layout().placed(item).unwrap().page, expected);
            assert!(s.hide_app("sample"));
        }
    }

    fn test_console_state() -> ConsoleState {
        ConsoleState {
            desktop_session: Default::default(),
            items: default_items(Some(3)),
            slots: HashMap::new(),
            grid_size: GridSize::Medium,
            folder_direct_icons: true,
            next_item_id: 5,
            picker_open: false,
            picker_filter: PickerFilter::All,
            picker_search: TextEdit::default(),
            page: 0,
            edit_mode: false,
            wallpaper_source: WallpaperSource::System,
            wallpaper_brightness: WallpaperBrightness::Standard,
            wallpaper_custom: None,
            background_open: false,
            undo: None,
            root_rect: [0.0, 66.0, 1440.0, 834.0],
            pinned_apps: Vec::new(),
            drag: None,
            folder_drag: None,
            dock_drag: None,
            dock_drag_suppress: None,
            resize: None,
            app_menu: None,
            desktop_menu: None,
            menu_dismiss_item: None,
            folder_panel: None,
            rename_folder: None,
            rename_input: TextEdit::default(),
            rename_error: None,
            music_tracks: Vec::new(),
            current_track: None,
            music_player: None,
            music_volume: 0.8,
            music_muted: false,
            music_error: None,
            saved_layout: None,
            observed_window: std::cell::Cell::new([1440.0, 900.0]),
            pending_window_size: None,
        }
    }

    #[test]
    fn plugin_widget_creation_respects_manifest_min_size() {
        let mut state = test_console_state();
        let id = state.add_plugin_widget("demo.plugin", "workbench", 2, 2, 4, 3);
        let item = state.item(id).expect("plugin item inserted");
        assert_eq!((item.w, item.h), (4, 3));
        let id2 = state.add_plugin_widget("demo.plugin", "repos", 5, 5, 1, 1);
        let item2 = state.item(id2).expect("plugin item inserted");
        // 清单最小尺寸低于通用下限时按 PLUGIN_MIN_SIZE 兜底
        assert_eq!((item2.w, item2.h), (5, 5));
        let id3 = state.add_plugin_widget("demo.plugin", "small", 1, 1, 1, 1);
        let item3 = state.item(id3).expect("plugin item inserted");
        assert_eq!((item3.w, item3.h), PLUGIN_MIN_SIZE);
    }

    #[test]
    fn dock_layout_adapts_and_scrolls_without_item_cap() {
        let twenty = dock_layout(1392.0, 20);
        assert_eq!(twenty.icon, DOCK_ICON_MAX);
        assert_eq!(twenty.gap, DOCK_GAP_MAX);
        assert_eq!(twenty.max_scroll, 0.0);
        let twenty_four = dock_layout(1392.0, 24);
        assert_eq!(twenty_four.icon, DOCK_ICON_MAX);
        assert!(twenty_four.gap < DOCK_GAP_MAX);
        assert_eq!(twenty_four.max_scroll, 0.0);
        let forty = dock_layout(900.0, 40);
        assert_eq!(forty.icon, DOCK_ICON_MIN);
        assert_eq!(forty.gap, DOCK_GAP_MIN);
        assert!(forty.max_scroll > 0.0);
        assert_eq!(forty.viewport_w, 900.0);
        let hundred = dock_layout(900.0, 100);
        assert!(hundred.max_scroll > forty.max_scroll);
    }

    #[test]
    fn grid_metrics_keep_physical_card_size_when_fullscreen_zoom_changes() {
        let mut state = test_console_state();
        state.grid_size = GridSize::Small;
        state.pinned_apps = vec!["pin".into()];
        // 最大化窗口：1920×1080 客户区，zoom = 1。
        state.root_rect = [0.0, 52.0, 1920.0, 1028.0];
        crate::theme::set_view_zoom(1.0);
        let normal = state.metrics();
        let normal_note_h = 4.0 * normal.cell + 3.0 * normal.gap;
        // 全屏模式：同一 1920×1080 屏幕按 1.2 缩放为 1600×900 逻辑尺寸。
        state.root_rect = [0.0, 52.0, 1600.0, 848.0];
        crate::theme::set_view_zoom(1.2);
        let zoomed = state.metrics();
        let zoomed_note_h = (4.0 * zoomed.cell + 3.0 * zoomed.gap) * 1.2;
        crate::theme::set_view_zoom(1.0);
        assert_eq!(normal.cols, zoomed.cols, "column count should not change with zoom");
        assert_eq!(normal.rows, zoomed.rows, "row count should not change with zoom");
        assert!(
            (normal.cell - zoomed.cell * 1.2).abs() < 0.05,
            "cell pixel size should stay stable: {} vs {}",
            normal.cell,
            zoomed.cell * 1.2
        );
        assert!(
            (normal_note_h - zoomed_note_h).abs() < 0.2,
            "4-row note pixel height should stay stable: {normal_note_h} vs {zoomed_note_h}"
        );
    }
}
