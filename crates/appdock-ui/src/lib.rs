//! AppDock 的组件层：主题 token、图标、封面生成与可组合的 Rune 组件。
//!
//! 组件都是普通的 Rust 函数：`fn(&AppState, ...) -> El`。它们不持有自己的状态，
//! 所有状态集中在 [`AppState`]（核心状态在 `appdock_core::Dock`），事件只做状态变更。

#![forbid(unsafe_code)]

pub mod art;
pub mod components;
pub mod icons;
pub mod theme;

use appdock_core::Dock;
use rune::{TextEdit, Tx};

pub use components::view;

/// 整个客户端的状态：核心领域状态 + 仅属于 UI 的输入框状态。
pub struct AppState {
    pub dock: Dock,
    pub search: TextEdit,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            dock: Dock::new(),
            search: TextEdit::default(),
        }
    }
}

impl AppState {
    /// 供弹窗的 `modal_tx` / `on_escape` 回调使用。
    pub fn close_modal(&mut self, _tx: &mut Tx) {
        self.dock.close_modal();
    }

    /// 供抽屉的回调使用（保留统一签名）。
    pub fn close_drawer(&mut self, _tx: &mut Tx) {
        self.dock.close_drawer();
    }
}
