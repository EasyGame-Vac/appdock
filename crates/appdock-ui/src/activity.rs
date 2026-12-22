//! 活动中心：消息中心 + 后台任务队列（宿主统一状态、去重、限额与持久化）。
//!
//! 消息用于需要事后回看的提示；任务用于有过程、可取消/可查看结果的工作。
//! 内置功能与内置小部件插件直接调用本模块；外部插件通过插件协议上报。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_MESSAGES: usize = 200;
pub const MAX_TASKS: usize = 100;
pub const MAX_TASK_LOGS: usize = 160;
const MAX_TITLE_CHARS: usize = 120;
const MAX_BODY_CHARS: usize = 2000;
const MAX_STATUS_CHARS: usize = 400;
const MAX_ACTION_LABEL_CHARS: usize = 24;

pub fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActivitySource {
    Host { label: String },
    BuiltinPlugin { plugin_id: String, name: String },
    ExternalPlugin { plugin_id: String, name: String },
}

impl ActivitySource {
    pub fn host(label: impl Into<String>) -> Self {
        Self::Host {
            label: label.into(),
        }
    }

    pub fn plugin(plugin_id: &str, name: &str, builtin: bool) -> Self {
        if builtin {
            Self::BuiltinPlugin {
                plugin_id: plugin_id.to_string(),
                name: name.to_string(),
            }
        } else {
            Self::ExternalPlugin {
                plugin_id: plugin_id.to_string(),
                name: name.to_string(),
            }
        }
    }

    pub fn label(&self) -> String {
        match self {
            ActivitySource::Host { label } => label.clone(),
            ActivitySource::BuiltinPlugin { name, .. } => format!("{name} · 内置插件"),
            ActivitySource::ExternalPlugin { name, .. } => format!("{name} · 插件"),
        }
    }

    fn identity(&self) -> String {
        match self {
            ActivitySource::Host { label } => format!("host:{label}"),
            ActivitySource::BuiltinPlugin { plugin_id, .. } => format!("builtin:{plugin_id}"),
            ActivitySource::ExternalPlugin { plugin_id, .. } => format!("plugin:{plugin_id}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityLevel {
    Info,
    Success,
    Warning,
    Error,
}

impl ActivityLevel {
    pub fn label(self) -> &'static str {
        match self {
            ActivityLevel::Info => "提示",
            ActivityLevel::Success => "成功",
            ActivityLevel::Warning => "警告",
            ActivityLevel::Error => "错误",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActivityActionKind {
    OpenConsole,
    OpenLibrary,
    OpenSettings,
    OpenUpdateCenter,
    OpenActivityTasks,
    OpenPluginPage { plugin_id: String, page_id: String },
    PluginWidgetAction {
        item_id: u64,
        action: String,
        #[serde(default)]
        args: Value,
    },
    PluginPageAction {
        plugin_id: String,
        page_id: String,
        action: String,
        #[serde(default)]
        args: Value,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActivityAction {
    pub label: String,
    pub action: ActivityActionKind,
}

impl ActivityAction {
    pub fn new(label: impl Into<String>, action: ActivityActionKind) -> Self {
        Self {
            label: truncate_chars(&label.into(), MAX_ACTION_LABEL_CHARS),
            action,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityMessage {
    pub id: String,
    pub source: ActivitySource,
    #[serde(default)]
    pub key: Option<String>,
    pub level: ActivityLevel,
    pub title: String,
    pub body: String,
    pub created_at: f64,
    pub updated_at: f64,
    pub read: bool,
    #[serde(default)]
    pub actions: Vec<ActivityAction>,
}

#[derive(Clone, Debug)]
pub struct NewMessage {
    pub source: ActivitySource,
    pub key: Option<String>,
    pub level: ActivityLevel,
    pub title: String,
    pub body: String,
    pub actions: Vec<ActivityAction>,
}

impl NewMessage {
    pub fn new(
        source: ActivitySource,
        level: ActivityLevel,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            source,
            key: None,
            level,
            title: title.into(),
            body: body.into(),
            actions: Vec::new(),
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn action(mut self, action: ActivityAction) -> Self {
        self.actions.push(action);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Running,
    Succeeded,
    Failed(String),
    Cancelled,
}

impl TaskStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, TaskStatus::Queued | TaskStatus::Running)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityTask {
    pub id: String,
    pub source: ActivitySource,
    #[serde(default)]
    pub key: Option<String>,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    pub status: TaskStatus,
    #[serde(default)]
    pub status_text: String,
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub logs: Vec<String>,
    pub created_at: f64,
    pub updated_at: f64,
    #[serde(default)]
    pub finished_at: Option<f64>,
    #[serde(default)]
    pub cancelable: bool,
    #[serde(default)]
    pub actions: Vec<ActivityAction>,
}

impl ActivityTask {
    pub fn is_active(&self) -> bool {
        self.status.is_active()
    }
}

#[derive(Clone, Debug)]
pub struct NewTask {
    pub source: ActivitySource,
    pub key: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub cancelable: bool,
}

impl NewTask {
    pub fn new(source: ActivitySource, title: impl Into<String>) -> Self {
        Self {
            source,
            key: None,
            title: title.into(),
            subtitle: String::new(),
            cancelable: false,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    pub fn cancelable(mut self, cancelable: bool) -> Self {
        self.cancelable = cancelable;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityTab {
    Messages,
    Tasks,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityState {
    #[serde(default)]
    pub messages: Vec<ActivityMessage>,
    #[serde(default)]
    pub tasks: Vec<ActivityTask>,
    #[serde(default)]
    next_message_id: u64,
    #[serde(default)]
    next_task_id: u64,
    #[serde(skip)]
    pub persist_error: Option<String>,
    #[serde(skip)]
    load_error: Option<String>,
    /// 单测可关闭落盘，避免覆盖真实用户配置；正常运行为 true。
    #[serde(skip)]
    persist_enabled: bool,
}

impl Default for ActivityState {
    fn default() -> Self {
        Self {
            messages: Vec::new(),
            tasks: Vec::new(),
            next_message_id: 0,
            next_task_id: 0,
            persist_error: None,
            load_error: None,
            persist_enabled: true,
        }
    }
}

fn activity_path() -> PathBuf {
    crate::config_dir().join("activity.json")
}

fn truncate_chars(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn sanitize_progress(progress: Option<f32>) -> Option<f32> {
    progress.map(|p| p.clamp(0.0, 1.0))
}

impl ActivityState {
    pub fn load() -> Self {
        let path = activity_path();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                let mut state = Self::default();
                state.load_error = Some(format!("活动记录读取失败：{e}"));
                return state;
            }
        };
        let mut state: Self = match serde_json::from_str(&text) {
            Ok(state) => state,
            Err(e) => {
                let mut state = Self::default();
                state.load_error = Some(format!("活动记录读取失败：{e}"));
                return state;
            }
        };
        state.persist_enabled = true;
        let now = now_secs();
        let mut interrupted = false;
        for task in &mut state.tasks {
            if task.status.is_active() {
                task.status = TaskStatus::Failed("应用退出，任务已中断".into());
                task.status_text = "应用退出，任务已中断".into();
                task.progress = None;
                task.finished_at = Some(now);
                task.updated_at = now;
                interrupted = true;
            }
        }
        if interrupted {
            state.trim();
            state.persist();
        }
        state
    }

    #[cfg(test)]
    pub(crate) fn disable_persist(&mut self) {
        self.persist_enabled = false;
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    pub fn persist(&mut self) {
        if !self.persist_enabled {
            return;
        }
        let path = activity_path();
        if let Some(dir) = path.parent()
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            self.persist_error = Some(format!("无法创建活动记录目录：{e}"));
            return;
        }
        match serde_json::to_string_pretty(self) {
            Ok(text) => {
                if let Err(e) = std::fs::write(&path, text) {
                    self.persist_error = Some(format!("无法保存活动记录：{e}"));
                } else {
                    self.persist_error = None;
                }
            }
            Err(e) => self.persist_error = Some(format!("无法序列化活动记录：{e}")),
        }
    }

    fn trim(&mut self) {
        self.messages.sort_by(|a, b| {
            b.updated_at
                .partial_cmp(&a.updated_at)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if self.messages.len() > MAX_MESSAGES {
            self.messages.truncate(MAX_MESSAGES);
        }
        self.tasks.sort_by(|a, b| {
            b.updated_at
                .partial_cmp(&a.updated_at)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if self.tasks.len() > MAX_TASKS {
            let mut kept: Vec<ActivityTask> = Vec::with_capacity(MAX_TASKS);
            let overflow = self.tasks.len() - MAX_TASKS;
            let mut removed = 0usize;
            for task in self.tasks.drain(..) {
                if removed < overflow && !task.is_active() {
                    removed += 1;
                    continue;
                }
                kept.push(task);
            }
            if kept.len() > MAX_TASKS {
                kept.truncate(MAX_TASKS);
            }
            self.tasks = kept;
        }
        for task in &mut self.tasks {
            if task.logs.len() > MAX_TASK_LOGS {
                let drop = task.logs.len() - MAX_TASK_LOGS;
                task.logs.drain(0..drop);
            }
        }
    }

    pub fn unread_count(&self) -> usize {
        self.messages.iter().filter(|m| !m.read).count()
    }

    pub fn active_task_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.is_active()).count()
    }

    pub fn post_message(&mut self, draft: NewMessage) -> bool {
        let now = now_secs();
        let source_identity = draft.source.identity();
        let key = draft
            .key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string);
        let title = truncate_chars(&draft.title, MAX_TITLE_CHARS);
        let body = truncate_chars(&draft.body, MAX_BODY_CHARS);
        let actions: Vec<ActivityAction> = draft.actions.into_iter().take(4).collect();
        if let Some(key) = key.as_deref()
            && let Some(existing) = self.messages.iter_mut().find(|message| {
                message.key.as_deref() == Some(key)
                    && message.source.identity() == source_identity
            })
        {
            let changed = existing.title != title
                || existing.body != body
                || existing.level != draft.level
                || existing.actions != actions;
            if !changed {
                // 相同 key 且内容未变：保持去重与已读状态，避免插件 render 周期刷新反复变未读。
                return false;
            }
            existing.title = title;
            existing.body = body;
            existing.level = draft.level;
            existing.actions = actions;
            existing.updated_at = now;
            existing.read = false;
            self.trim();
            self.persist();
            return true;
        }
        self.next_message_id = self.next_message_id.saturating_add(1).max(1);
        self.messages.push(ActivityMessage {
            id: format!("msg-{}", self.next_message_id),
            source: draft.source,
            key,
            level: draft.level,
            title,
            body,
            created_at: now,
            updated_at: now,
            read: false,
            actions,
        });
        self.trim();
        self.persist();
        true
    }

    pub fn mark_message_read(&mut self, id: &str) -> bool {
        if let Some(message) = self.messages.iter_mut().find(|m| m.id == id)
            && !message.read
        {
            message.read = true;
            self.persist();
            return true;
        }
        false
    }

    pub fn mark_all_messages_read(&mut self) -> bool {
        let mut changed = false;
        for message in &mut self.messages {
            if !message.read {
                message.read = true;
                changed = true;
            }
        }
        if changed {
            self.persist();
        }
        changed
    }

    pub fn dismiss_message(&mut self, id: &str) -> bool {
        let before = self.messages.len();
        self.messages.retain(|m| m.id != id);
        let changed = self.messages.len() != before;
        if changed {
            self.persist();
        }
        changed
    }

    pub fn clear_read_messages(&mut self) -> bool {
        let before = self.messages.len();
        self.messages.retain(|m| !m.read);
        let changed = self.messages.len() != before;
        if changed {
            self.persist();
        }
        changed
    }

    /// 开始任务；若同来源同 key 的任务仍处于活动状态则复用并更新它。
    pub fn start_task(&mut self, draft: NewTask) -> String {
        let now = now_secs();
        let source_identity = draft.source.identity();
        let key = draft
            .key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string);
        let title = truncate_chars(&draft.title, MAX_TITLE_CHARS);
        let subtitle = truncate_chars(&draft.subtitle, MAX_BODY_CHARS);
        if let Some(key) = key.as_deref()
            && let Some(existing) = self.tasks.iter_mut().find(|task| {
                task.is_active()
                    && task.key.as_deref() == Some(key)
                    && task.source.identity() == source_identity
            })
        {
            existing.title = title;
            existing.subtitle = subtitle;
            existing.cancelable = draft.cancelable;
            existing.updated_at = now;
            let id = existing.id.clone();
            self.persist();
            return id;
        }
        self.next_task_id = self.next_task_id.saturating_add(1).max(1);
        let id = format!("task-{}", self.next_task_id);
        self.tasks.push(ActivityTask {
            id: id.clone(),
            source: draft.source,
            key,
            title,
            subtitle,
            status: TaskStatus::Running,
            status_text: "进行中…".into(),
            progress: None,
            logs: Vec::new(),
            created_at: now,
            updated_at: now,
            finished_at: None,
            cancelable: draft.cancelable,
            actions: Vec::new(),
        });
        self.trim();
        self.persist();
        id
    }

    /// 外部插件任务由宿主预先分配稳定任务 ID 后登记。
    pub fn start_plugin_task(&mut self, id: String, draft: NewTask) -> String {
        let now = now_secs();
        let title = truncate_chars(&draft.title, MAX_TITLE_CHARS);
        let subtitle = truncate_chars(&draft.subtitle, MAX_BODY_CHARS);
        if let Some(existing) = self.tasks.iter_mut().find(|task| task.id == id) {
            existing.title = title;
            existing.subtitle = subtitle;
            existing.status = TaskStatus::Running;
            existing.status_text = "进行中…".into();
            existing.progress = None;
            existing.logs.clear();
            existing.updated_at = now;
            existing.finished_at = None;
            existing.cancelable = draft.cancelable;
        } else {
            self.tasks.push(ActivityTask {
                id: id.clone(),
                source: draft.source,
                key: draft.key,
                title,
                subtitle,
                status: TaskStatus::Running,
                status_text: "进行中…".into(),
                progress: None,
                logs: Vec::new(),
                created_at: now,
                updated_at: now,
                finished_at: None,
                cancelable: draft.cancelable,
                actions: Vec::new(),
            });
        }
        self.trim();
        self.persist();
        id
    }

    pub fn has_task(&self, id: &str) -> bool {
        self.tasks.iter().any(|task| task.id == id)
    }

    pub fn task_is_active(&self, id: &str) -> bool {
        self.tasks
            .iter()
            .find(|task| task.id == id)
            .is_some_and(ActivityTask::is_active)
    }

    pub fn update_task(&mut self, id: &str, progress: Option<f32>, status_text: impl Into<String>) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) else {
            return false;
        };
        if !task.is_active() {
            return false;
        }
        task.status = TaskStatus::Running;
        task.progress = sanitize_progress(progress);
        task.status_text = truncate_chars(&status_text.into(), MAX_STATUS_CHARS);
        task.updated_at = now_secs();
        true
    }

    pub fn append_task_log(&mut self, id: &str, line: impl Into<String>) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) else {
            return false;
        };
        let text = truncate_chars(&line.into(), 500);
        if text.is_empty() {
            return false;
        }
        task.logs.push(text);
        if task.logs.len() > MAX_TASK_LOGS {
            let drop = task.logs.len() - MAX_TASK_LOGS;
            task.logs.drain(0..drop);
        }
        task.updated_at = now_secs();
        true
    }

    pub fn finish_task(
        &mut self,
        id: &str,
        status: TaskStatus,
        status_text: impl Into<String>,
    ) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) else {
            return false;
        };
        if !task.is_active() {
            return false;
        }
        if let TaskStatus::Failed(reason) = &status {
            task.logs
                .push(truncate_chars(&format!("错误：{reason}"), 500));
        }
        task.status = status;
        task.status_text = truncate_chars(&status_text.into(), MAX_STATUS_CHARS);
        if !task.status.is_active() {
            task.progress = None;
            task.finished_at = Some(now_secs());
        }
        task.updated_at = now_secs();
        self.persist();
        true
    }

    pub fn remove_task(&mut self, id: &str) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|task| task.id != id || task.is_active());
        let changed = self.tasks.len() != before;
        if changed {
            self.persist();
        }
        changed
    }

    pub fn clear_finished_tasks(&mut self) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(ActivityTask::is_active);
        let changed = self.tasks.len() != before;
        if changed {
            self.persist();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> ActivityState {
        let mut state = ActivityState::default();
        state.persist_enabled = false;
        state
    }

    #[test]
    fn messages_upsert_dedupe_and_unread_lifecycle() {
        let mut state = test_state();
        let source = ActivitySource::host("测试");
        let draft = NewMessage::new(source.clone(), ActivityLevel::Warning, "标题", "正文")
            .key("same-key");
        assert!(state.post_message(draft.clone()));
        assert!(!state.post_message(draft));
        assert_eq!(state.messages.len(), 1);
        assert_eq!(state.unread_count(), 1);
        let id = state.messages[0].id.clone();
        assert!(state.mark_message_read(&id));
        assert_eq!(state.unread_count(), 0);
        let updated = NewMessage::new(source, ActivityLevel::Error, "新标题", "新正文")
            .key("same-key");
        assert!(state.post_message(updated));
        assert_eq!(state.messages.len(), 1);
        assert_eq!(state.messages[0].title, "新标题");
        assert_eq!(state.messages[0].level, ActivityLevel::Error);
        assert_eq!(state.unread_count(), 1);
        assert!(state.mark_message_read(&id));
        assert!(!state.post_message(draft_same_as_current(&state)));
        assert!(state.messages[0].read);
        assert!(state.clear_read_messages());
        assert!(state.messages.is_empty());
    }

    fn draft_same_as_current(state: &ActivityState) -> NewMessage {
        let message = &state.messages[0];
        NewMessage {
            source: message.source.clone(),
            key: message.key.clone(),
            level: message.level,
            title: message.title.clone(),
            body: message.body.clone(),
            actions: message.actions.clone(),
        }
    }

    #[test]
    fn tasks_reuse_active_key_and_finish_helpers() {
        let mut state = test_state();
        let source = ActivitySource::host("测试");
        let id = state.start_task(NewTask::new(source.clone(), "任务").key("job"));
        let same = state.start_task(NewTask::new(source.clone(), "任务2").key("job"));
        assert_eq!(id, same);
        assert_eq!(state.active_task_count(), 1);
        assert!(state.update_task(&id, Some(2.0), "处理中"));
        let task = state.tasks.iter().find(|t| t.id == id).unwrap();
        assert_eq!(task.progress, Some(1.0));
        assert!(state.finish_task(&id, TaskStatus::Succeeded, "完成"));
        assert_eq!(state.active_task_count(), 0);
        assert!(state.clear_finished_tasks());
        assert!(state.tasks.is_empty());
    }
}
