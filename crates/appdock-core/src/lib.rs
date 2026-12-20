//! AppDock 的核心领域层：软件目录、运行状态与交互动作（不依赖任何 UI 框架）。

#![forbid(unsafe_code)]

pub mod data;
pub mod dock;

pub use data::{
    AppItem, CATEGORIES, Category, Palette, Pattern, category_color, category_label, fmt_mb,
};
pub use dock::{Dock, Scope, Toast, ToastIcon, ToastKind, UpdatedEntry};
