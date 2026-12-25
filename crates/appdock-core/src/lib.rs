//! AppDock 的核心领域层：本机软件采集、winget 更新、运行状态与交互动作（不依赖任何 UI 框架）。

#![forbid(unsafe_code)]

pub mod actions;
pub mod data;
pub mod dock;
pub mod github;
pub mod plugins;
pub mod profile;
pub mod running;
pub mod scan;
pub mod scan_cache;
pub mod wallpaper;
pub mod winget;
pub mod offline;
pub mod telemetry;

pub use data::{
    AppItem, AppSource, CATEGORIES, Category, IconImage, Launch, Palette, Pattern, category_color,
    category_label, fmt_mb, format_size_mb,
};
pub use dock::{
    Dock, MAX_VISIBLE_TOASTS, PAGE_SIZE, Scope, Toast, ToastIcon, ToastKind, ToastOptions,
    UninstallOutcome, UninstallRecord, UpdatedEntry,
};
pub use winget::UpdateInfo;
pub use offline::{ClientState, IdentityState, NetworkState, SyncState, LocalCapability, SyncTelemetry};
pub use telemetry::{TelemetryEvent, TelemetryQueue, TelemetrySettings, TelemetryStore};
