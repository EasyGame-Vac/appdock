//! 统一提示与通知入口。
//!
//! 约定见 `docs/notification-design.md`：
//! - L1 Toast：只放短摘要，按统一 TTL 自动消失（显式 `sticky` 才常驻）；
//! - L2 活动中心：保存完整错误/详情、去重 key 与可执行动作；
//! - 业务代码通过 [`Notice`] 描述事件语义，由 [`AppState::notify`] 统一分发，
//!   不再各自拼接 `push_toast` + `post_message`。

use appdock_core::{ToastIcon, ToastKind, ToastOptions};

use crate::AppState;
use crate::activity::{ActivityAction, ActivityLevel, ActivitySource, NewMessage};

/// 一条统一通知：短摘要（Toast）与完整详情（活动中心）在同一处描述。
#[derive(Clone, Debug)]
pub struct Notice {
    pub level: ActivityLevel,
    pub source: ActivitySource,
    pub key: Option<String>,
    /// 活动中心标题。
    pub title: String,
    /// Toast 短摘要（建议 ≤ 30 个中文字符，单行展示）。
    pub summary: String,
    /// 活动中心完整正文；未设置时回退为 `summary`。
    pub detail: Option<String>,
    pub toast: bool,
    pub activity: bool,
    pub sticky: bool,
    pub toast_icon: ToastIcon,
    pub actions: Vec<ActivityAction>,
}

impl Notice {
    fn base(
        level: ActivityLevel,
        source: ActivitySource,
        title: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        // 成功/信息默认只弹 Toast；失败默认 Toast + 活动中心完整详情。
        let (toast, activity) = match level {
            ActivityLevel::Success | ActivityLevel::Info => (true, false),
            ActivityLevel::Warning | ActivityLevel::Error => (true, true),
        };
        let toast_icon = match level {
            ActivityLevel::Success => ToastIcon::Check,
            _ => ToastIcon::Info,
        };
        Self {
            level,
            source,
            key: None,
            title: title.into(),
            summary: summary.into(),
            detail: None,
            toast,
            activity,
            sticky: false,
            toast_icon,
            actions: Vec::new(),
        }
    }

    pub fn info(
        source: ActivitySource,
        title: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self::base(ActivityLevel::Info, source, title, summary)
    }

    pub fn success(
        source: ActivitySource,
        title: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self::base(ActivityLevel::Success, source, title, summary)
    }

    pub fn warning(
        source: ActivitySource,
        title: impl Into<String>,
        summary: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self::base(ActivityLevel::Warning, source, title, summary).detail(detail)
    }

    pub fn error(
        source: ActivitySource,
        title: impl Into<String>,
        summary: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self::base(ActivityLevel::Error, source, title, summary).detail(detail)
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn action(mut self, action: ActivityAction) -> Self {
        self.actions.push(action);
        self
    }

    pub fn toast(mut self, enabled: bool) -> Self {
        self.toast = enabled;
        self
    }

    pub fn activity(mut self, enabled: bool) -> Self {
        self.activity = enabled;
        self
    }

    pub fn sticky(mut self, sticky: bool) -> Self {
        self.sticky = sticky;
        self
    }

    pub fn toast_icon(mut self, icon: ToastIcon) -> Self {
        self.toast_icon = icon;
        self
    }

    pub fn toast_kind(&self) -> ToastKind {
        match self.level {
            ActivityLevel::Success => ToastKind::Ok,
            ActivityLevel::Info => ToastKind::Info,
            ActivityLevel::Warning | ActivityLevel::Error => ToastKind::Warn,
        }
    }
}

impl AppState {
    /// 统一通知入口：按 [`Notice`] 配置分发到 Toast 与活动中心。
    ///
    /// 成功/信息通知若带 `key`，会先清理同 key 的旧失败 Toast，并更新活动中心同 key 消息。
    pub fn notify(&mut self, notice: Notice) -> bool {
        let key = notice.key.clone();
        let is_resolve = matches!(notice.level, ActivityLevel::Success | ActivityLevel::Info);
        if is_resolve
            && let Some(key) = key.as_deref()
        {
            self.dock.dismiss_toasts_by_key(key);
        }
        if notice.toast {
            let options = ToastOptions {
                key: key.clone(),
                sticky: notice.sticky,
                ttl: None,
            };
            self.dock.push_toast_with_options(
                notice.toast_kind(),
                notice.toast_icon,
                notice.summary.clone(),
                options,
            );
        }
        if !notice.activity {
            return false;
        }
        let body = notice.detail.unwrap_or_else(|| notice.summary.clone());
        let mut draft = NewMessage::new(notice.source, notice.level, notice.title, body);
        if let Some(key) = key {
            draft = draft.key(key);
        }
        for action in notice.actions {
            draft = draft.action(action);
        }
        self.activity.post_message(draft)
    }

    /// 仅清理某个业务 key 的 Toast（没有新的活动消息时使用）。
    pub fn resolve_notification(&mut self, key: &str) -> bool {
        self.dock.dismiss_toasts_by_key(key) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_defaults_follow_level_contract() {
        let ok = Notice::success(ActivitySource::host("插件管理"), "已保存", "已保存");
        assert!(ok.toast);
        assert!(!ok.activity);
        assert_eq!(ok.toast_kind(), ToastKind::Ok);

        let err = Notice::error(
            ActivitySource::host("插件管理"),
            "保存失败",
            "保存失败，详情见活动中心",
            "完整错误详情",
        );
        assert!(err.toast);
        assert!(err.activity);
        assert_eq!(err.toast_kind(), ToastKind::Warn);
        assert_eq!(err.detail.as_deref(), Some("完整错误详情"));
    }
}
