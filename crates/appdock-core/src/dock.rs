//! AppDock 的运行时状态与动作。所有交互都由这里的纯 Rust 方法完成，
//! 组件只负责读取状态和转发事件。
//!
//! 本机扫描、winget 更新检查/升级、卸载都在后台线程执行，通过 channel 回到
//! [`Dock::tick`] 里统一更新状态；UI 线程不做阻塞 IO。

use std::collections::{HashMap, VecDeque};
use std::process::Child;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;

use crate::actions::{self, Launched};
use crate::data::{AppItem, AppSource, category_label, format_size_mb};
use crate::running::{self, RUNNING_POLL_SECS, RunningMatcher};
use crate::scan;
use crate::winget::{self, UpdateInfo, UpdateCancel, UpgradeOutcome};

/// 每页展示的卡片数量，避免软件数量多时一次性构建整棵组件树。
pub const PAGE_SIZE: usize = 24;

/// 后台线程完成工作后用来唤醒 UI 的回调（由桌面壳传入 Rune 的 `Waker`）。
pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

const LAUNCH_DELAY: f64 = 0.55;
/// 普通操作反馈的自动消失时间（秒）。
const TOAST_TTL: f64 = 3.2;
/// 警告/错误类提示的默认自动消失时间（秒）；完整信息应同时写入活动中心。
const TOAST_WARN_TTL: f64 = 6.5;
/// 右下角同时展示的最大 Toast 数；超出时优先淘汰过期的普通提示。
pub const MAX_VISIBLE_TOASTS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Category(&'static str),
    Updates,
    Running,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Ok,
    Warn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastIcon {
    Info,
    Check,
    Download,
    Play,
    Stop,
    Trash,
    Folder,
    Search,
    Refresh,
}

/// Toast 推送选项：统一通知入口用它传递业务 key、显式常驻和自定义时长。
#[derive(Clone, Debug, Default)]
pub struct ToastOptions {
    /// 业务标识；同一 key 在有效期内的提示合并，并可用于成功后的精确清理。
    pub key: Option<String>,
    /// 是否常驻直到手动关闭；默认 false，警告/错误也按 TTL 自动消失。
    pub sticky: bool,
    /// 自定义自动消失秒数；sticky 时忽略。
    pub ttl: Option<f64>,
}

impl ToastOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn sticky(mut self, sticky: bool) -> Self {
        self.sticky = sticky;
        self
    }

    pub fn ttl(mut self, ttl: f64) -> Self {
        self.ttl = Some(ttl);
        self
    }
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub icon: ToastIcon,
    pub text: String,
    /// 业务标识（可选），用于精确去重与清理。
    pub key: Option<String>,
    pub created: f64,
    /// 相同内容/同一 key 的提示在过期前重复出现时累加，界面显示 ×N。
    pub count: u32,
    /// 显式设置的常驻提示，直到用户手动关闭；普通警告/错误默认不常驻。
    pub sticky: bool,
    /// 指针悬停时暂停自动消失计时。
    pub paused: bool,
    deadline: f64,
    remaining: f64,
}

#[derive(Clone, Debug)]
pub struct UpdatedEntry {
    pub name: String,
    pub latest: String,
}

/// 卸载流程的最终结果，由 `AppState` 同步到活动中心。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UninstallOutcome {
    Removed,
    /// 卸载程序报错，或流程结束后仍检测到软件；`Some` 为卸载程序错误。
    NotRemoved(Option<String>),
    /// 卸载流程结束，但重新扫描失败。
    ScanFailed(String),
}

#[derive(Clone, Debug)]
pub struct UninstallRecord {
    pub id: String,
    pub name: String,
    pub outcome: UninstallOutcome,
    pub at: f64,
}

enum WorkerMsg {
    Scan(Result<Vec<AppItem>, String>),
    Uninstall {
        id: String,
        name: String,
        run: Result<(), String>,
        scan: Result<Vec<AppItem>, String>,
    },
    Updates(Result<Vec<UpdateInfo>, String>),
    Upgrade {
        seq: u64,
        winget_id: String,
        name: String,
        version: String,
        result: Result<UpgradeOutcome, String>,
    },
    Running(HashMap<String, Vec<u32>>),
    Stopped {
        name: String,
        killed: usize,
        error: Option<String>,
    },
}

pub struct Dock {
    pub items: Vec<AppItem>,
    pub selected: String,
    pub scope: Scope,
    pub query: String,
    pub page: usize,
    /// 当前检测到正在运行的软件：app_id -> 进程 PID 列表（由后台进程轮询更新）。
    pub running: HashMap<String, Vec<u32>>,
    running_scanning: bool,
    rescan_running: bool,
    next_running_scan: f64,
    matcher: Arc<RunningMatcher>,
    pub auto_check_updates: bool,
    pub watch_running: bool,
    pub show_store_apps: bool,
    pub launching: Option<String>,
    /// 最近通过 AppDock 启动过的软件 ID（最新在前），供控制台「常用软件」组件使用。
    pub recent_launches: Vec<String>,
    launch_child: Option<Child>,
    launch_done_at: f64,
    pub updated_log: Vec<UpdatedEntry>,
    pub drawer_open: bool,
    pub modal_app: Option<String>,
    pub toasts: Vec<Toast>,
    next_toast_id: u64,
    pub scanning: bool,
    scan_notice: bool,
    scan_refresh: bool,
    queued_scan: Option<(bool, bool)>,
    pub last_scan_at: Option<f64>,
    pub last_error: Option<String>,
    pub updates: Vec<UpdateInfo>,
    pub updates_checking: bool,
    pub updates_checked_at: Option<f64>,
    pub updates_error: Option<String>,
    pub active_update: Option<String>,
    pub update_queue: VecDeque<String>,
    pub uninstalling: Vec<String>,
    update_cancel: Option<Arc<UpdateCancel>>,
    update_seq: u64,
    /// 用户手动停止了更新队列（供活动中心区分“已取消”和“失败”）。
    pub update_cancelled: bool,
    /// 卸载流程结果日志（按完成顺序追加），由 UI 同步到活动中心后清空消费游标。
    pub uninstall_log: Vec<UninstallRecord>,
    ignore_scans: usize,
    pub clock: f64,
    last_tick: f64,
    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,
    waker: Option<WakeFn>,
}

impl Default for Dock {
    fn default() -> Self {
        Self::new()
    }
}

impl Dock {
    /// 创建空白状态；桌面壳在 `AppSpec::setup` 里注入 waker 后调用 [`Dock::start_initial_scan`]。
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self::blank(tx, rx)
    }

    /// 注入 UI 唤醒回调：后台线程发送完 channel 消息后调用它，Rune 才会安排下一帧 `poll`。
    pub fn set_waker(&mut self, waker: WakeFn) {
        self.waker = Some(waker);
    }

    /// 首次启动扫描（真实读取本机软件，在后台线程执行）。
    /// 即使已从缓存恢复软件列表，只要还没完成真实扫描，也要在后台刷新一次。
    pub fn start_initial_scan(&mut self) {
        if self.initial_scan_due() {
            self.start_scan(true, true);
        }
    }

    fn initial_scan_due(&self) -> bool {
        !self.scanning && self.last_scan_at.is_none()
    }

    /// 用上次扫描缓存填充首帧软件列表；不更新 `last_scan_at`，后台扫描仍会执行并覆盖校正。
    pub fn hydrate_cached_items(&mut self, items: Vec<AppItem>) {
        if items.is_empty() {
            return;
        }
        self.set_items(items);
    }

    /// 用给定软件列表构造不触发扫描的实例（仅供单元测试使用）。
    #[cfg(test)]
    fn with_items(items: Vec<AppItem>) -> Self {
        let (tx, rx) = channel();
        let mut dock = Self::blank(tx, rx);
        dock.set_items(items);
        dock.next_running_scan = f64::INFINITY;
        dock
    }

    fn blank(tx: Sender<WorkerMsg>, rx: Receiver<WorkerMsg>) -> Self {
        Self {
            items: Vec::new(),
            selected: String::new(),
            scope: Scope::Category("all"),
            query: String::new(),
            page: 0,
            running: HashMap::new(),
            running_scanning: false,
            rescan_running: false,
            next_running_scan: 0.0,
            matcher: Arc::new(RunningMatcher::default()),
            auto_check_updates: true,
            watch_running: true,
            show_store_apps: true,
            launching: None,
            recent_launches: Vec::new(),
            launch_child: None,
            launch_done_at: 0.0,
            updated_log: Vec::new(),
            drawer_open: false,
            modal_app: None,
            toasts: Vec::new(),
            next_toast_id: 1,
            scanning: false,
            scan_notice: true,
            scan_refresh: false,
            queued_scan: None,
            last_scan_at: None,
            last_error: None,
            updates: Vec::new(),
            updates_checking: false,
            updates_checked_at: None,
            updates_error: None,
            active_update: None,
            update_queue: VecDeque::new(),
            uninstalling: Vec::new(),
            update_cancel: None,
            update_seq: 0,
            update_cancelled: false,
            uninstall_log: Vec::new(),
            ignore_scans: 0,
            clock: 0.0,
            last_tick: 0.0,
            tx,
            rx,
            waker: None,
        }
    }

    /* ---------------- 查询 ---------------- */

    pub fn app(&self, id: &str) -> Option<&AppItem> {
        self.items.iter().find(|a| a.id == id)
    }

    pub fn selected_app(&self) -> Option<&AppItem> {
        self.app(&self.selected)
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.running.get(id).is_some_and(|pids| !pids.is_empty())
    }

    pub fn is_uninstalling(&self, id: &str) -> bool {
        self.uninstalling.iter().any(|u| u == id)
    }

    fn item_visible(&self, a: &AppItem) -> bool {
        self.show_store_apps || a.source != AppSource::StoreApp
    }

    pub fn active(&self) -> impl Iterator<Item = &AppItem> {
        let show_store = self.show_store_apps;
        self.items
            .iter()
            .filter(move |a| show_store || a.source != AppSource::StoreApp)
    }

    pub fn active_count(&self) -> usize {
        self.active().count()
    }

    fn matched_items(&self) -> Vec<&AppItem> {
        let q = self.query.trim().to_lowercase();
        self.active()
            .filter(|a| match self.scope {
                Scope::Category(cat) => cat == "all" || a.category == cat,
                Scope::Updates => self.update_for_app(&a.id).is_some(),
                Scope::Running => self.is_running(&a.id),
            })
            .filter(|a| {
                if q.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {} {} {} {} {}",
                    a.name,
                    a.publisher,
                    a.version,
                    a.install_dir,
                    a.source.label(),
                    category_label(a.category)
                )
                .to_lowercase();
                hay.contains(&q)
            })
            .collect()
    }

    pub fn visible_total(&self) -> usize {
        self.matched_items().len()
    }

    pub fn page_count(&self) -> usize {
        self.visible_total().div_ceil(PAGE_SIZE).max(1)
    }

    pub fn current_page(&self) -> usize {
        self.page.min(self.page_count() - 1)
    }

    pub fn visible_items(&self) -> Vec<&AppItem> {
        let matched = self.matched_items();
        let page = self.page.min(matched.len().div_ceil(PAGE_SIZE).max(1) - 1);
        matched
            .into_iter()
            .skip(page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .collect()
    }

    pub fn set_page(&mut self, page: usize) {
        self.page = page.min(self.page_count() - 1);
    }

    pub fn prev_page(&mut self) {
        let cur = self.current_page();
        self.page = cur.saturating_sub(1);
    }

    pub fn next_page(&mut self) {
        let cur = self.current_page();
        self.page = (cur + 1).min(self.page_count() - 1);
    }

    pub fn category_count(&self, key: &str) -> usize {
        if key == "all" {
            self.active_count()
        } else {
            self.active().filter(|a| a.category == key).count()
        }
    }

    pub fn updates_count(&self) -> usize {
        self.updates.len()
    }

    /// 软件库里能对应到更新条目的软件数量（同一应用多个 winget 包只算一个）。
    pub fn matched_updates_count(&self) -> usize {
        self.items
            .iter()
            .filter(|a| self.update_for_app(&a.id).is_some())
            .count()
    }

    pub fn unmatched_updates_count(&self) -> usize {
        self.updates.iter().filter(|u| u.app_id.is_none()).count()
    }

    pub fn update_entries(&self) -> &[UpdateInfo] {
        &self.updates
    }

    pub fn update_for_app(&self, app_id: &str) -> Option<&UpdateInfo> {
        self.updates
            .iter()
            .find(|u| u.app_id.as_deref() == Some(app_id))
    }

    pub fn is_queued(&self, winget_id: &str) -> bool {
        self.update_queue.iter().any(|q| q == winget_id)
    }

    pub fn active_update_info(&self) -> Option<&UpdateInfo> {
        let id = self.active_update.as_deref()?;
        self.updates.iter().find(|u| u.winget_id == id)
    }

    pub fn is_app_upgrading(&self, app_id: &str) -> bool {
        self.active_update_info()
            .is_some_and(|u| u.app_id.as_deref() == Some(app_id))
    }

    pub fn is_app_queued(&self, app_id: &str) -> bool {
        self.updates
            .iter()
            .any(|u| u.app_id.as_deref() == Some(app_id) && self.is_queued(&u.winget_id))
    }

    pub fn updates_summary(&self) -> String {
        if self.updates_checking {
            return "正在通过 winget 检查更新…".into();
        }
        if let Some(err) = &self.updates_error {
            if self.updates.is_empty() {
                return format!("检查更新失败：{err}");
            }
            return format!("{} 个应用可更新 · 上次检查失败：{err}", self.updates.len());
        }
        if self.updates_checked_at.is_none() {
            return "尚未检查更新".into();
        }
        if self.updates.is_empty() {
            return "所有软件都是最新版本".into();
        }
        format!("{} 个应用可更新 · 由 winget 提供", self.updates.len())
    }

    pub fn running_count(&self) -> usize {
        self.active().filter(|a| self.is_running(&a.id)).count()
    }

    pub fn total_size_mb(&self) -> u64 {
        self.active().filter_map(|a| a.size_mb).sum()
    }

    pub fn category_size_mb(&self, key: &str) -> u64 {
        self.active()
            .filter(|a| a.category == key)
            .filter_map(|a| a.size_mb)
            .sum()
    }

    pub fn size_known_count(&self) -> usize {
        self.active().filter(|a| a.size_mb.is_some()).count()
    }

    pub fn size_unknown_count(&self) -> usize {
        self.active().filter(|a| a.size_mb.is_none()).count()
    }

    pub fn total_size_label(&self) -> String {
        format_size_mb(self.total_size_mb())
    }

    pub fn scope_is_category(&self, key: &str) -> bool {
        matches!(self.scope, Scope::Category(k) if k == key)
    }

    pub fn scope_is(&self, scope: Scope) -> bool {
        self.scope == scope
    }

    pub fn library_sub(&self, matched_count: usize) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.query.trim().is_empty() {
            parts.push(format!("“{}”的匹配结果", self.query.trim()));
        }
        parts.push(format!("{matched_count} 个应用"));
        if self.scope == Scope::Updates {
            let extra = self.unmatched_updates_count();
            if extra > 0 {
                parts.push(format!("另有 {extra} 个仅 winget 可更新，见更新中心"));
            } else if self.updates.len() > matched_count {
                parts.push(format!(
                    "更新中心共 {} 项（含同一应用多个版本）",
                    self.updates.len()
                ));
            }
        } else if !self.updates.is_empty() && self.updates_checked_at.is_some() {
            parts.push(format!("{} 个可更新", self.updates.len()));
        }
        parts.join(" · ")
    }

    fn relative_time(seconds: f64) -> String {
        let s = seconds.max(0.0);
        if s < 5.0 {
            "刚刚".into()
        } else if s < 60.0 {
            format!("{} 秒前", s.floor() as i64)
        } else if s < 3600.0 {
            format!("{} 分钟前", (s / 60.0).floor() as i64)
        } else {
            format!("{} 小时前", (s / 3600.0).floor() as i64)
        }
    }

    pub fn last_scan_label(&self) -> String {
        if self.scanning {
            return "扫描中…".into();
        }
        match self.last_scan_at {
            Some(at) => Self::relative_time(self.clock - at),
            None => "尚未扫描".into(),
        }
    }

    pub fn last_check_label(&self) -> String {
        if self.updates_checking {
            return "检查中…".into();
        }
        match self.updates_checked_at {
            Some(at) => Self::relative_time(self.clock - at),
            None => "尚未检查".into(),
        }
    }

    /* ---------------- 选择 / 筛选 ---------------- */

    pub fn select(&mut self, id: &str) {
        if self.app(id).is_some() {
            self.selected = id.to_string();
        }
    }

    pub fn set_category(&mut self, key: &'static str) {
        self.scope = Scope::Category(key);
        self.page = 0;
    }

    pub fn toggle_filter(&mut self, filter: Scope) {
        if self.scope == filter {
            self.scope = Scope::Category("all");
        } else {
            self.scope = filter;
        }
        self.page = 0;
    }

    pub fn set_query(&mut self, q: String) {
        self.query = q;
        self.page = 0;
    }

    pub fn open_drawer(&mut self) {
        self.drawer_open = true;
    }

    pub fn close_drawer(&mut self) {
        self.drawer_open = false;
    }

    /* ---------------- Toast ---------------- */

    /// 推送一条普通 Toast：默认不常驻，成功/信息 3.2 秒、警告 6.5 秒自动消失；
    /// 相同类型/文案在过期前合并为 ×N；最多同时显示 [`MAX_VISIBLE_TOASTS`] 条。
    pub fn push_toast(&mut self, kind: ToastKind, icon: ToastIcon, text: impl Into<String>) {
        self.push_toast_with_options(kind, icon, text, ToastOptions::default());
    }

    /// 推送一条显式常驻 Toast，直到用户手动关闭。
    pub fn push_sticky_toast(&mut self, kind: ToastKind, icon: ToastIcon, text: impl Into<String>) {
        self.push_toast_with_options(
            kind,
            icon,
            text,
            ToastOptions::default().sticky(true),
        );
    }

    /// 带选项的 Toast 推送：支持业务 key 去重/清理、显式常驻和自定义 TTL。
    pub fn push_toast_with_options(
        &mut self,
        kind: ToastKind,
        icon: ToastIcon,
        text: impl Into<String>,
        options: ToastOptions,
    ) {
        let text = text.into();
        let sticky = options.sticky;
        let default_ttl = match kind {
            ToastKind::Warn => TOAST_WARN_TTL,
            ToastKind::Info | ToastKind::Ok => TOAST_TTL,
        };
        let ttl = if sticky {
            f64::INFINITY
        } else {
            options.ttl.unwrap_or(default_ttl).max(0.5)
        };
        let key = options.key;
        let existing = if let Some(key) = key.as_deref() {
            self.toasts
                .iter_mut()
                .find(|toast| toast.key.as_deref() == Some(key))
        } else {
            self.toasts
                .iter_mut()
                .find(|toast| toast.kind == kind && toast.text == text)
        };
        if let Some(toast) = existing {
            toast.kind = kind;
            toast.icon = icon;
            toast.text = text;
            toast.key = key;
            toast.sticky = sticky;
            toast.count = toast.count.saturating_add(1);
            toast.remaining = ttl;
            if !toast.paused {
                toast.deadline = self.clock + ttl;
            }
            return;
        }
        while self.toasts.len() >= MAX_VISIBLE_TOASTS {
            if let Some(index) = self.toasts.iter().position(|toast| !toast.sticky) {
                self.toasts.remove(index);
            } else {
                self.toasts.remove(0);
            }
        }
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            kind,
            icon,
            text,
            key,
            created: self.clock,
            count: 1,
            sticky,
            paused: false,
            deadline: self.clock + ttl,
            remaining: ttl,
        });
    }

    /// 关闭指定 Toast（点击关闭按钮时调用）。
    pub fn dismiss_toast(&mut self, id: u64) -> bool {
        let before = self.toasts.len();
        self.toasts.retain(|toast| toast.id != id);
        self.toasts.len() != before
    }

    /// 按业务 key 关闭 Toast（成功/状态恢复后精确清理旧失败提示）。
    pub fn dismiss_toasts_by_key(&mut self, key: &str) -> usize {
        let before = self.toasts.len();
        self.toasts
            .retain(|toast| toast.key.as_deref() != Some(key));
        before - self.toasts.len()
    }

    /// 关闭文案以 `prefix` 开头的 Toast（兼容没有 key 的旧提示）。
    pub fn dismiss_toasts_with_prefix(&mut self, prefix: &str) -> usize {
        let before = self.toasts.len();
        self.toasts.retain(|toast| !toast.text.starts_with(prefix));
        before - self.toasts.len()
    }

    /// 指针进入/离开 Toast 时暂停或恢复自动消失计时（错误提示本身常驻，不需暂停）。
    pub fn set_toast_hover(&mut self, id: u64, hovered: bool) {
        let now = self.clock;
        let Some(toast) = self.toasts.iter_mut().find(|toast| toast.id == id) else {
            return;
        };
        if toast.sticky {
            return;
        }
        if hovered && !toast.paused {
            toast.paused = true;
            toast.remaining = (toast.deadline - now).max(0.0);
        } else if !hovered && toast.paused {
            toast.paused = false;
            toast.deadline = now + toast.remaining;
        }
    }

    /* ---------------- 扫描 ---------------- */

    /// 手动重新扫描（右上角「扫描软件」按钮）。
    pub fn scan(&mut self) {
        if self.scanning {
            return;
        }
        self.start_scan(true, true);
    }

    fn start_scan(&mut self, notice: bool, refresh_updates: bool) {
        if self.scanning {
            self.queued_scan = Some((notice, refresh_updates));
            return;
        }
        self.scanning = true;
        self.scan_notice = notice;
        self.scan_refresh = refresh_updates;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = scan::scan_installed();
            let _ = tx.send(WorkerMsg::Scan(result));
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    fn default_selection(&self) -> String {
        // 首次进入优先选一个可启动的注册表软件（通常有完整信息与更合适的站台展示）。
        self.active()
            .find(|a| a.can_launch() && a.source == AppSource::Registry)
            .or_else(|| self.active().find(|a| a.can_launch()))
            .or_else(|| self.active().next())
            .map(|a| a.id.clone())
            .unwrap_or_default()
    }

    pub fn set_auto_check_updates(&mut self, on: bool) {
        self.auto_check_updates = on;
    }

    pub fn set_watch_running(&mut self, on: bool) {
        self.watch_running = on;
        if on {
            self.next_running_scan = 0.0;
        } else {
            self.running.clear();
            self.rescan_running = false;
            self.next_running_scan = f64::INFINITY;
        }
    }

    pub fn set_show_store_apps(&mut self, on: bool) {
        self.show_store_apps = on;
        if !on {
            if let Some(a) = self.app(&self.selected)
                && !self.item_visible(a)
            {
                self.selected = self.default_selection();
            }
            if let Some(modal) = self.modal_app.clone()
                && self.app(&modal).is_none_or(|a| !self.item_visible(a))
            {
                self.modal_app = None;
            }
            let page = self.current_page();
            self.page = page;
        }
    }

    fn set_items(&mut self, items: Vec<AppItem>) {
        self.items = items;
        self.last_error = None;
        self.matcher = Arc::new(RunningMatcher::build(&self.items));
        if !self
            .items
            .iter()
            .any(|a| a.id == self.selected && self.item_visible(a))
        {
            self.selected = self.default_selection();
        }
        if let Some(modal) = &self.modal_app
            && !self.items.iter().any(|a| a.id == *modal)
        {
            self.modal_app = None;
        }
        if let Some(lid) = &self.launching
            && !self.items.iter().any(|a| a.id == *lid)
        {
            self.launching = None;
            self.launch_child = None;
        }
        self.running
            .retain(|id, _| self.items.iter().any(|a| a.id == *id));
        self.recent_launches
            .retain(|id| self.items.iter().any(|a| a.id == *id));
        let mut updates = std::mem::take(&mut self.updates);
        winget::assign_app_ids(&self.items, &mut updates);
        self.updates = updates;
        let page = self.current_page();
        self.page = page;
    }

    /// 同步完成首次扫描与更新检查，仅供无头场景/诊断使用；正常界面走异步线程。
    pub fn prime_blocking(&mut self) {
        if self.scanning {
            // 忽略 Dock::new() 启动的那次后台异步扫描结果，避免场景里重复检查。
            self.ignore_scans += 1;
            self.scanning = false;
        }
        if self.items.is_empty() {
            match scan::scan_installed() {
                Ok(items) => {
                    self.set_items(items);
                    self.last_scan_at = Some(self.clock);
                }
                Err(e) => {
                    self.last_error = Some(e);
                }
            }
        }
        if self.updates_checked_at.is_none() && self.updates_error.is_none() {
            match winget::check_updates() {
                Ok(mut list) => {
                    winget::assign_app_ids(&self.items, &mut list);
                    self.updates = list;
                    self.updates_checked_at = Some(self.clock);
                    self.updates_error = None;
                }
                Err(e) => {
                    self.updates_error = Some(e);
                }
            }
        }
        // 无头场景不自动轮询真实进程，保证快照可复现
        self.next_running_scan = f64::INFINITY;
    }

    /* ---------------- 启动 / 结束运行 ---------------- */

    pub fn launch(&mut self, id: &str) {
        self.launch_inner(id, false);
    }

    /// Explicit icon click after a fresh lookup found no activatable window.
    pub fn open_from_icon(&mut self, id: &str) {
        self.launch_inner(id, true);
    }

    fn launch_inner(&mut self, id: &str, allow_background: bool) {
        if self.launching.is_some() {
            return;
        }
        let Some(app) = self.app(id) else { return };
        if (self.is_running(id) && !allow_background)
            || self.is_uninstalling(id) || self.is_app_upgrading(id) {
            return;
        }
        let name = app.name.clone();
        if !app.can_launch() {
            // UI 已禁用无启动入口的按钮/仅在控制台图标点击时给出明确失败反馈。
            return;
        }
        match actions::spawn_launch(app) {
            Ok(Launched::Tracked(child)) => {
                self.record_launch(id);
                self.launching = Some(id.to_string());
                self.launch_child = Some(child);
                self.launch_done_at = self.clock + LAUNCH_DELAY;
            }
            Ok(Launched::Detached) => {
                self.record_launch(id);
                self.request_running_rescan();
            }
            Err(e) => {
                self.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Info,
                    format!("启动 {name} 失败：{e}"),
                );
            }
        }
    }

    /// 结束该软件当前所有被检测到的进程（不论是否由 AppDock 启动），在后台线程执行避免卡界面。
    pub fn stop_app(&mut self, id: &str) {
        let Some(pids) = self.running.get(id).cloned() else {
            return;
        };
        if pids.is_empty() {
            return;
        }
        let name = self.app(id).map(|a| a.name.clone()).unwrap_or_default();
        // 立刻从运行中列表移除，避免重复点击；结果由后台线程回报并重新扫描确认
        self.running.remove(id);
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let mut killed = 0usize;
            let mut last_err: Option<String> = None;
            for pid in &pids {
                match actions::kill_process_tree(*pid) {
                    Ok(()) => killed += 1,
                    Err(e) => last_err = Some(e),
                }
            }
            let error = if killed == 0 { last_err } else { None };
            let _ = tx.send(WorkerMsg::Stopped {
                name,
                killed,
                error,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    fn record_launch(&mut self, id: &str) {
        self.recent_launches.retain(|item| item != id);
        self.recent_launches.insert(0, id.to_string());
        self.recent_launches.truncate(12);
    }

    fn handle_stopped(&mut self, name: String, killed: usize, error: Option<String>) -> bool {
        if !name.is_empty() && killed == 0
            && let Some(err) = error
        {
            self.push_toast(
                ToastKind::Warn,
                ToastIcon::Stop,
                format!("结束 {name} 失败：{err}"),
            );
        }
        self.request_running_rescan();
        true
    }

    fn request_running_rescan(&mut self) {
        if !self.watch_running || !self.next_running_scan.is_finite() {
            return;
        }
        self.next_running_scan = 0.0;
        if self.running_scanning {
            self.rescan_running = true;
        }
    }

    fn start_running_scan(&mut self) {
        if !self.watch_running || self.running_scanning || self.items.is_empty() {
            return;
        }
        self.running_scanning = true;
        let matcher = self.matcher.clone();
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = running::scan_running(&matcher);
            let _ = tx.send(WorkerMsg::Running(result));
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    fn handle_running(&mut self, result: HashMap<String, Vec<u32>>) -> bool {
        self.running_scanning = false;
        if !self.watch_running {
            self.rescan_running = false;
            self.running.clear();
            return false;
        }
        if self.rescan_running {
            self.rescan_running = false;
            self.next_running_scan = 0.0;
        }
        let filtered: HashMap<String, Vec<u32>> = result
            .into_iter()
            .filter(|(id, pids)| !pids.is_empty() && self.items.iter().any(|a| a.id == *id))
            .collect();
        let changed = filtered != self.running;
        self.running = filtered;
        changed
    }

    /// 主按钮：更新 > 结束运行 > 启动；无启动入口时按钮在界面中禁用。
    pub fn primary_action(&mut self) {
        let Some(id) = self.selected_app().map(|a| a.id.clone()) else {
            return;
        };
        if self.is_uninstalling(&id) || self.is_app_upgrading(&id) {
            return;
        }
        if self.is_running(&id) {
            self.stop_app(&id);
            return;
        }
        if let Some(u) = self.update_for_app(&id) {
            let wid = u.winget_id.clone();
            if !self.is_queued(&wid) {
                self.start_update(&wid);
            }
            return;
        }
        if self.app(&id).is_some_and(|a| a.can_launch()) {
            self.launch(&id);
        }
    }

    /* ---------------- 更新（winget） ---------------- */

    /// 手动检查更新（进度与结果由更新中心和活动中心呈现）。
    pub fn check_updates(&mut self) {
        self.start_check_updates();
    }

    fn start_check_updates(&mut self) {
        if self.updates_checking {
            return;
        }
        self.updates_checking = true;
        self.updates_error = None;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = winget::check_updates();
            let _ = tx.send(WorkerMsg::Updates(result));
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn start_update(&mut self, winget_id: &str) {
        if !self.updates.iter().any(|u| u.winget_id == winget_id) {
            return;
        }
        if self.active_update.as_deref() == Some(winget_id)
            || self.update_queue.iter().any(|q| q == winget_id)
        {
            return;
        }
        if let Some(u) = self.updates.iter_mut().find(|u| u.winget_id == winget_id) {
            u.error = None;
        }
        if self.active_update.is_none() {
            self.begin_upgrade(winget_id.to_string(), true);
        } else {
            self.update_queue.push_back(winget_id.to_string());
        }
    }

    pub fn update_all(&mut self) {
        if self.updates.is_empty() {
            if !self.updates_checking
                && (self.updates_checked_at.is_none() || self.updates_error.is_some())
            {
                self.check_updates();
            }
            return;
        }
        let ids: Vec<String> = self
            .updates
            .iter()
            .map(|u| u.winget_id.clone())
            .filter(|id| {
                self.active_update.as_deref() != Some(id.as_str())
                    && !self.update_queue.iter().any(|q| q == id)
            })
            .collect();
        if ids.is_empty() {
            return;
        }
        self.update_cancelled = false;
        for id in ids {
            if let Some(u) = self.updates.iter_mut().find(|u| u.winget_id == id) {
                u.error = None;
            }
            if self.active_update.is_none() {
                self.begin_upgrade(id, false);
            } else {
                self.update_queue.push_back(id);
            }
        }
    }

    /// 是否有正在执行或排队中的 winget 更新。
    pub fn has_update_work(&self) -> bool {
        self.active_update.is_some() || !self.update_queue.is_empty()
    }

    /// 停止当前更新并清空剩余队列：终止正在运行的 winget 进程树，迟到的后台结果会被丢弃。
    pub fn cancel_updates(&mut self) -> bool {
        if !self.has_update_work() {
            return false;
        }
        self.update_seq = self.update_seq.wrapping_add(1);
        if let Some(token) = self.update_cancel.take() {
            token.cancel();
        }
        self.active_update = None;
        self.update_queue.clear();
        self.update_cancelled = true;
        self.push_toast(ToastKind::Info, ToastIcon::Stop, "已停止更新队列");
        true
    }

    /// 取消队列中的某一项（不影响正在执行的更新）。
    pub fn cancel_queued_update(&mut self, winget_id: &str) -> bool {
        let Some(pos) = self.update_queue.iter().position(|q| q == winget_id) else {
            return false;
        };
        self.update_queue.remove(pos);
        true
    }

    /// 应用退出时停止 winget 更新并终止子进程树，避免残留 winget/安装器继续占用系统。
    pub fn shutdown_updates(&mut self) {
        self.update_seq = self.update_seq.wrapping_add(1);
        if let Some(token) = self.update_cancel.take() {
            token.cancel();
        }
        self.active_update = None;
        self.update_queue.clear();
    }

    fn begin_upgrade(&mut self, winget_id: String, _notice: bool) {
        let Some(u) = self.updates.iter().find(|u| u.winget_id == winget_id) else {
            self.active_update = None;
            return;
        };
        let name = u.name.clone();
        let version = u.available.clone();
        if let Some(u) = self.updates.iter_mut().find(|u| u.winget_id == winget_id) {
            u.error = None;
        }
        self.update_cancelled = false;
        self.update_seq = self.update_seq.wrapping_add(1);
        let seq = self.update_seq;
        let cancel = Arc::new(UpdateCancel::new());
        self.update_cancel = Some(cancel.clone());
        self.active_update = Some(winget_id.clone());
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = winget::upgrade_with_cancel(&winget_id, &cancel);
            let _ = tx.send(WorkerMsg::Upgrade {
                seq,
                winget_id,
                name,
                version,
                result,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    fn handle_upgrade(
        &mut self,
        seq: u64,
        winget_id: String,
        name: String,
        version: String,
        result: Result<UpgradeOutcome, String>,
    ) -> bool {
        // 已取消/已被新一轮更新取代的旧任务结果直接丢弃，不能污染当前队列状态。
        if seq != self.update_seq || self.active_update.as_deref() != Some(winget_id.as_str()) {
            return false;
        }
        self.update_cancel = None;
        match result {
            Ok(UpgradeOutcome::Cancelled) => {
                self.active_update = None;
                self.update_cancelled = true;
            }
            Ok(UpgradeOutcome::Updated) => {
                self.updates.retain(|u| u.winget_id != winget_id);
                self.updated_log.insert(
                    0,
                    UpdatedEntry {
                        name: name.clone(),
                        latest: version.clone(),
                    },
                );
                self.updated_log.truncate(8);
                self.active_update = None;
                self.start_scan(false, false);
            }
            Err(e) => {
                if let Some(u) = self.updates.iter_mut().find(|u| u.winget_id == winget_id) {
                    u.error = Some(e.clone());
                }
                self.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Download,
                    format!("更新 {name} 失败：{e}"),
                );
                self.active_update = None;
            }
        }
        if self.active_update.is_none()
            && !self.update_cancelled
            && let Some(next) = self.update_queue.pop_front()
        {
            self.begin_upgrade(next, false);
        }
        true
    }

    /* ---------------- 目录 / 卸载 ---------------- */

    pub fn open_folder(&mut self, id: &str) {
        let Some(app) = self.app(id) else { return };
        let Some(dir) = app.open_dir() else {
            return;
        };
        if let Err(e) = actions::open_folder(&dir) {
            self.push_toast(ToastKind::Warn, ToastIcon::Folder, e);
        }
    }

    /// 打开项目 GitHub 主页（设置面板里的「关于」使用）。
    pub fn open_project_page(&mut self) {
        if let Err(e) = actions::open_url("https://github.com/EasyGame-Vac/appdock") {
            self.push_toast(ToastKind::Warn, ToastIcon::Info, e);
        }
    }

    pub fn open_modal(&mut self, id: &str) {
        let Some(app) = self.app(id) else { return };
        if self.is_uninstalling(id) || self.is_app_upgrading(id) {
            return;
        }
        if !app.has_uninstall() {
            return;
        }
        self.modal_app = Some(id.to_string());
    }

    pub fn close_modal(&mut self) {
        self.modal_app = None;
    }

    pub fn confirm_uninstall(&mut self) {
        let Some(id) = self.modal_app.take() else {
            return;
        };
        if self.is_uninstalling(&id) || self.is_app_upgrading(&id) {
            return;
        }
        let Some(app) = self.app(&id) else { return };
        let name = app.name.clone();
        let Some(command) = app.uninstall_command().map(str::to_string) else {
            self.push_toast(
                ToastKind::Warn,
                ToastIcon::Trash,
                format!("{name} 没有提供卸载命令"),
            );
            return;
        };
        match actions::spawn_uninstall(&command) {
            Ok(mut child) => {
                self.uninstalling.push(id.clone());
                self.push_toast(
                    ToastKind::Info,
                    ToastIcon::Trash,
                    format!("已启动 {name} 的卸载程序，完成后自动重新扫描"),
                );
                let tx = self.tx.clone();
                let wake = self.waker.clone();
                thread::spawn(move || {
                    let run = match child.wait() {
                        Ok(status) if status.success() => Ok(()),
                        Ok(status) => {
                            Err(format!("卸载程序退出码 {}", status.code().unwrap_or(-1)))
                        }
                        Err(e) => Err(format!("等待卸载程序失败：{e}")),
                    };
                    let scan_result = scan::scan_installed();
                    let _ = tx.send(WorkerMsg::Uninstall {
                        id,
                        name,
                        run,
                        scan: scan_result,
                    });
                    if let Some(wake) = wake {
                        wake();
                    }
                });
            }
            Err(e) => {
                self.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Trash,
                    format!("无法启动 {name} 的卸载程序：{e}"),
                );
            }
        }
    }

    /* ---------------- 逐帧推进 ---------------- */

    fn handle_scan(&mut self, result: Result<Vec<AppItem>, String>) -> bool {
        self.scanning = false;
        let refresh = self.scan_refresh;
        match result {
            Ok(items) => {
                self.set_items(items);
                self.last_scan_at = Some(self.clock);
                self.request_running_rescan();
                if refresh && self.auto_check_updates && !self.updates_checking {
                    self.start_check_updates();
                }
            }
            Err(e) => {
                self.last_error = Some(e);
            }
        }
        if let Some((notice, refresh)) = self.queued_scan.take() {
            self.start_scan(notice, refresh);
        }
        true
    }

    fn handle_updates(&mut self, result: Result<Vec<UpdateInfo>, String>) -> bool {
        self.updates_checking = false;
        match result {
            Ok(mut list) => {
                winget::assign_app_ids(&self.items, &mut list);
                self.updates = list;
                self.updates_checked_at = Some(self.clock);
                self.updates_error = None;
                // 丢弃队列里已不存在的更新项
                let valid: Vec<String> = self.updates.iter().map(|u| u.winget_id.clone()).collect();
                self.update_queue.retain(|q| valid.contains(q));
                if self.active_update.is_none()
                    && !self.update_cancelled
                    && let Some(next) = self.update_queue.pop_front()
                {
                    self.begin_upgrade(next, false);
                }
            }
            Err(e) => {
                self.updates_error = Some(e);
            }
        }
        true
    }

    fn handle_uninstall(
        &mut self,
        id: String,
        name: String,
        run: Result<(), String>,
        scan_result: Result<Vec<AppItem>, String>,
    ) -> bool {
        self.uninstalling.retain(|u| u != &id);
        match scan_result {
            Ok(items) => {
                let still_installed = items.iter().any(|a| a.id == id || a.name == name);
                self.set_items(items);
                self.last_scan_at = Some(self.clock);
                self.request_running_rescan();
                let outcome = if still_installed {
                    match run {
                        Err(e) => UninstallOutcome::NotRemoved(Some(e)),
                        Ok(()) => UninstallOutcome::NotRemoved(None),
                    }
                } else {
                    UninstallOutcome::Removed
                };
                self.uninstall_log.push(UninstallRecord {
                    id,
                    name,
                    outcome,
                    at: self.clock,
                });
                if !self.updates_checking {
                    self.start_check_updates();
                }
            }
            Err(e) => {
                self.last_error = Some(e.clone());
                self.uninstall_log.push(UninstallRecord {
                    id,
                    name,
                    outcome: UninstallOutcome::ScanFailed(e),
                    at: self.clock,
                });
            }
        }
        true
    }

    /// 距离下一次需要自动 `poll` 的时间（秒）。Rune 窗口空闲时不跑帧，
    /// 桌面壳在每次 `poll` 后用 `Tx::wake_after` 预约这段时间，计时器与动画才会到点触发。
    pub fn next_wake_in(&self) -> Option<f64> {
        let mut wait: Option<f64> = None;
        let mut consider = |w: f64| {
            let w = w.max(0.0);
            wait = Some(wait.map_or(w, |cur: f64| cur.min(w)));
        };
        if self.launching.is_some() {
            consider(self.launch_done_at - self.clock);
        }
        if let Some(exp) = self
            .toasts
            .iter()
            .filter(|t| !t.paused && t.deadline.is_finite())
            .map(|t| t.deadline)
            .reduce(f64::min)
        {
            consider(exp - self.clock);
        }
        if self.active_update.is_some() {
            consider(1.0 / 60.0);
        }
        if self.watch_running && !self.items.is_empty() && self.next_running_scan.is_finite() {
            consider(self.next_running_scan - self.clock);
        }
        wait
    }

    /// 推进后台消息、启动延迟、运行中进程、Toast 过期与更新动画。
    /// 返回 `true` 表示有可见状态变化，需要重绘。
    pub fn tick(&mut self, now: f64) -> bool {
        self.last_tick = now;
        self.clock = now;
        let mut changed = false;

        loop {
            match self.rx.try_recv() {
                Ok(WorkerMsg::Scan(r)) => {
                    if self.ignore_scans > 0 {
                        self.ignore_scans -= 1;
                    } else {
                        changed = true;
                        changed |= self.handle_scan(r);
                    }
                }
                Ok(WorkerMsg::Uninstall {
                    id,
                    name,
                    run,
                    scan: scan_result,
                }) => {
                    changed = true;
                    changed |= self.handle_uninstall(id, name, run, scan_result);
                }
                Ok(WorkerMsg::Updates(r)) => {
                    changed = true;
                    changed |= self.handle_updates(r);
                }
                Ok(WorkerMsg::Upgrade {
                    seq,
                    winget_id,
                    name,
                    version,
                    result,
                }) => {
                    if self.handle_upgrade(seq, winget_id, name, version, result) {
                        changed = true;
                    }
                }
                Ok(WorkerMsg::Running(r)) => {
                    if self.handle_running(r) {
                        changed = true;
                    }
                }
                Ok(WorkerMsg::Stopped {
                    name,
                    killed,
                    error,
                }) => {
                    changed = true;
                    changed |= self.handle_stopped(name, killed, error);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }

        // 启动动画完成：真实进程状态交给后台轮询确认
        if self.launching.is_some() && now >= self.launch_done_at {
            let id = self.launching.take().unwrap_or_default();
            self.launch_child.take();
            if self.app(&id).is_some() {
                changed = true;
                self.request_running_rescan();
            }
        }

        // 定时扫描系统进程，更新「运行中」软件
        if self.watch_running
            && !self.items.is_empty()
            && !self.running_scanning
            && now >= self.next_running_scan
            && self.next_running_scan.is_finite()
        {
            self.next_running_scan = now + RUNNING_POLL_SECS;
            self.start_running_scan();
        }

        // 更新动画（CTA / 抽屉进度条）
        if self.active_update.is_some() {
            changed = true;
        }

        // Toast 过期（常驻错误与悬停暂停的提示保留）
        let before = self.toasts.len();
        self.toasts
            .retain(|t| t.paused || now < t.deadline);
        if self.toasts.len() != before {
            changed = true;
        }

        changed
    }
}

#[cfg(test)]
pub(crate) fn test_item(id: &str, name: &str, category: &'static str) -> AppItem {
    let mut a = AppItem::new_base(id.into(), name.into(), crate::data::AppSource::Registry);
    a.category = category;
    a.publisher = "Test Publisher".into();
    a.version = "1.0".into();
    a.install_dir = "C:\\Program Files\\Test".into();
    a.uninstall = "C:\\Program Files\\Test\\uninstall.exe".into();
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update_for(name: &str, available: &str) -> UpdateInfo {
        UpdateInfo {
            winget_id: format!("Vendor.{name}"),
            name: name.into(),
            current: "1.0".into(),
            available: available.into(),
            source: "winget".into(),
            app_id: None,
            error: None,
        }
    }

    #[test]
    fn filters_search_and_pagination() {
        let mut items = Vec::new();
        for i in 0..30 {
            let cat = if i % 3 == 0 { "dev" } else { "system" };
            items.push(test_item(&format!("reg-{i}"), &format!("Tool {i:02}"), cat));
        }
        items[7].name = "Docker Desktop".into();
        let mut d = Dock::with_items(items);
        assert_eq!(d.visible_total(), 30);
        assert_eq!(d.page_count(), 2);
        assert_eq!(d.visible_items().len(), PAGE_SIZE);
        d.set_page(1);
        assert_eq!(d.visible_items().len(), 6);
        d.set_category("dev");
        assert_eq!(d.page, 0);
        assert_eq!(d.visible_total(), 10);
        assert_eq!(d.category_count("dev"), 10);
        d.set_category("all");
        d.set_query("docker".into());
        assert_eq!(d.visible_total(), 1);
        assert_eq!(d.visible_items()[0].name, "Docker Desktop");
        d.set_query("test publisher".into());
        assert_eq!(d.visible_total(), 30);
        d.set_query(String::new());
        d.toggle_filter(Scope::Running);
        assert!(d.visible_items().is_empty());
        d.toggle_filter(Scope::Running);
        assert!(d.scope_is_category("all"));
    }

    #[test]
    fn scan_result_replaces_items_and_keeps_selection() {
        let a = test_item("reg-a", "Alpha", "system");
        let b = test_item("reg-b", "Beta", "system");
        let mut d = Dock::with_items(vec![a.clone(), b.clone()]);
        d.select("reg-b");
        d.tx.send(WorkerMsg::Scan(Ok(vec![
            test_item("reg-c", "Gamma", "system"),
            b.clone(),
            a.clone(),
        ])))
        .unwrap();
        assert!(d.tick(0.1));
        assert_eq!(d.active_count(), 3);
        assert_eq!(d.selected, "reg-b");
        assert!(d.last_scan_at.is_some());
        // 扫描结果同步到活动中心，不再额外弹 Toast。
        assert!(d.toasts.is_empty());
    }

    #[test]
    fn scan_failure_sets_error_and_keeps_old_items() {
        let a = test_item("reg-a", "Alpha", "system");
        let mut d = Dock::with_items(vec![a]);
        d.tx.send(WorkerMsg::Scan(Err("PowerShell 不可用".into())))
            .unwrap();
        assert!(d.tick(0.1));
        assert_eq!(d.active_count(), 1);
        assert_eq!(d.last_error.as_deref(), Some("PowerShell 不可用"));
        assert!(d.toasts.is_empty());
    }

    #[test]
    fn updates_match_apps_and_summary_is_real() {
        let a = test_item("reg-a", "Bandizip", "system");
        let b = test_item("reg-b", "微信", "system");
        let mut d = Dock::with_items(vec![a, b]);
        d.tx.send(WorkerMsg::Updates(Ok(vec![
            update_for("Bandizip", "8.02"),
            update_for("微信", "4.0"),
            update_for("Unmatched App", "2.0"),
        ])))
        .unwrap();
        assert!(d.tick(0.1));
        assert_eq!(d.updates_count(), 3);
        assert_eq!(d.matched_updates_count(), 2);
        assert_eq!(d.unmatched_updates_count(), 1);
        assert_eq!(
            d.update_for_app("reg-a").map(|u| u.available.as_str()),
            Some("8.02")
        );
        assert_eq!(d.update_for_app("reg-b").unwrap().name, "微信");
        assert!(d.updates_summary().contains("3 个应用可更新"));
        d.toggle_filter(Scope::Updates);
        assert_eq!(d.visible_total(), 2);
        assert!(d.library_sub(2).contains("另有 1 个仅 winget 可更新"));
    }

    #[test]
    fn default_selection_prefers_launchable_registry_app() {
        let mut a = test_item("reg-a", "Store First", "system");
        a.source = crate::data::AppSource::StoreApp;
        a.launch = Some(crate::data::Launch::ShellApp {
            app_id: "Pkg!App".into(),
        });
        let b = test_item("reg-b", "No Launch", "system");
        let mut c = test_item("reg-c", "Registry Launcher", "dev");
        c.launch = Some(crate::data::Launch::Exe {
            path: "C:\\Program Files\\Test\\app.exe".into(),
            args: String::new(),
        });
        let d = Dock::with_items(vec![a, b, c]);
        assert_eq!(d.selected, "reg-c");
    }

    #[test]
    fn duplicate_winget_packages_for_one_app_count_once() {
        let a = test_item("reg-a", "微信", "system");
        let d_items = vec![a];
        let mut d = Dock::with_items(d_items);
        d.tx.send(WorkerMsg::Updates(Ok(vec![
            update_for("微信", "3.9.12.57"),
            UpdateInfo {
                winget_id: "Tencent.WeChat.Universal".into(),
                name: "微信".into(),
                current: "4.1.15.56".into(),
                available: "4.2.1.57".into(),
                source: "winget".into(),
                app_id: None,
                error: None,
            },
        ])))
        .unwrap();
        assert!(d.tick(0.1));
        assert_eq!(d.updates_count(), 2);
        assert_eq!(d.matched_updates_count(), 1);
        d.toggle_filter(Scope::Updates);
        assert_eq!(d.visible_total(), 1);
        assert!(d.library_sub(1).contains("更新中心共 2 项"));
    }

    #[test]
    fn running_results_mark_apps_and_filter_scope() {
        let a = test_item("reg-a", "Alpha", "system");
        let b = test_item("reg-b", "Beta", "system");
        let mut d = Dock::with_items(vec![a, b]);
        let mut map = HashMap::new();
        map.insert("reg-a".to_string(), vec![111u32, 112]);
        map.insert("ghost".to_string(), vec![222u32]);
        d.tx.send(WorkerMsg::Running(map)).unwrap();
        assert!(d.tick(0.1));
        assert!(d.is_running("reg-a"));
        assert!(!d.is_running("reg-b"));
        assert!(!d.is_running("ghost"));
        assert_eq!(d.running_count(), 1);
        d.toggle_filter(Scope::Running);
        assert_eq!(d.visible_total(), 1);
        assert_eq!(d.visible_items()[0].id, "reg-a");

        // 进程退出后更新为空
        d.tx.send(WorkerMsg::Running(HashMap::new())).unwrap();
        assert!(d.tick(0.2));
        assert_eq!(d.running_count(), 0);
        assert_eq!(d.visible_total(), 0);
    }

    #[test]
    fn settings_controls_filter_items_and_disable_background_checks() {
        let reg = test_item("r1", "Reg Tool", "system");
        let mut store = test_item("s1", "Store Tool", "system");
        store.source = crate::data::AppSource::StoreApp;
        let mut d = Dock::with_items(vec![reg.clone(), store]);
        assert_eq!(d.active_count(), 2);
        assert_eq!(d.selected, "r1");
        d.select("s1");
        d.set_show_store_apps(false);
        assert_eq!(d.active_count(), 1);
        assert_eq!(d.visible_total(), 1);
        // 选中的 Store 应用被隐藏时自动切回可见软件
        assert_eq!(d.selected, "r1");
        d.set_show_store_apps(true);
        assert_eq!(d.active_count(), 2);

        d.running.insert("r1".into(), vec![1]);
        d.set_watch_running(false);
        assert!(!d.is_running("r1"));
        d.tx.send(WorkerMsg::Running(HashMap::from([(
            "r1".to_string(),
            vec![1u32],
        )])))
        .unwrap();
        d.tick(0.1);
        assert!(!d.is_running("r1"));

        let mut d2 = Dock::with_items(vec![reg]);
        d2.set_auto_check_updates(false);
        d2.scan_refresh = true;
        d2.tx
            .send(WorkerMsg::Scan(Ok(vec![test_item("r2", "Reg2", "system")])))
            .unwrap();
        assert!(d2.tick(0.1));
        assert!(!d2.updates_checking);
        assert_eq!(d2.active_count(), 1);
    }

    #[test]
    fn missing_launch_target_does_not_enter_launching() {
        let a = test_item("reg-a", "NoLaunch", "system");
        let mut d = Dock::with_items(vec![a]);
        d.launch("reg-a");
        assert!(d.launching.is_none());
        assert!(d.running.is_empty());
        assert!(d.toasts.is_empty());
    }

    #[test]
    fn modal_requires_uninstall_command() {
        let mut a = test_item("reg-a", "NoUninstall", "system");
        a.uninstall.clear();
        a.quiet_uninstall.clear();
        let mut d = Dock::with_items(vec![a]);
        assert!(!d.app("reg-a").unwrap().has_uninstall());
        d.open_modal("reg-a");
        assert!(d.modal_app.is_none());
        assert!(d.toasts.is_empty());
    }

    #[test]
    fn cached_items_hydrate_without_marking_scan_complete() {
        let a = test_item("reg-a", "Alpha", "system");
        let mut d = Dock::new();
        assert!(d.initial_scan_due());
        d.hydrate_cached_items(vec![a]);
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.items[0].name, "Alpha");
        assert_eq!(d.selected, "reg-a");
        assert!(d.last_scan_at.is_none());
        assert!(d.scanning == false);
        // 缓存不是“扫描完成”：后台真实扫描仍会执行并覆盖校正。
        assert!(d.initial_scan_due());
        d.hydrate_cached_items(Vec::new());
        assert_eq!(d.items.len(), 1);
    }

    #[test]
    fn toasts_expire_and_trigger_redraw() {
        let a = test_item("reg-a", "Alpha", "system");
        let mut d = Dock::with_items(vec![a]);
        d.push_toast(ToastKind::Info, ToastIcon::Info, "hello");
        let wait = d.next_wake_in().unwrap();
        assert!((3.1..=3.2).contains(&wait), "toast wake wait: {wait}");
        assert!(!d.tick(0.1));
        assert_eq!(d.toasts.len(), 1);
        assert!(d.tick(4.0));
        assert!(d.toasts.is_empty());
        assert!(d.next_wake_in().is_none());
    }

    #[test]
    fn toasts_dedupe_cap_ttl_sticky_and_hover_pause() {
        let mut d = Dock::with_items(vec![test_item("reg-a", "Alpha", "system")]);
        d.push_toast(ToastKind::Info, ToastIcon::Info, "same");
        d.push_toast(ToastKind::Info, ToastIcon::Info, "same");
        assert_eq!(d.toasts.len(), 1);
        assert_eq!(d.toasts[0].count, 2);

        // 警告默认不常驻，按较长 TTL 自动消失；完整信息由活动中心持久保存。
        d.push_toast(ToastKind::Warn, ToastIcon::Info, "boom");
        assert!(d.toasts.iter().any(|t| t.kind == ToastKind::Warn && !t.sticky));
        d.tick(0.1);
        let hovered_id = d
            .toasts
            .iter()
            .find(|t| t.kind == ToastKind::Info)
            .map(|t| t.id)
            .unwrap();
        d.set_toast_hover(hovered_id, true);
        assert!(d.toasts.iter().any(|t| t.id == hovered_id && t.paused));
        d.tick(3.0);
        // 悬停暂停普通提示，但警告提示不暂停。
        assert!(d.toasts.iter().any(|t| t.id == hovered_id));
        assert!(d.toasts.iter().any(|t| t.kind == ToastKind::Warn));
        d.tick(7.0);
        // 警告提示在 6.5s 后自动消失，而悬停中的普通提示仍保留。
        assert!(d.toasts.iter().any(|t| t.id == hovered_id));
        assert!(!d.toasts.iter().any(|t| t.kind == ToastKind::Warn));
        d.set_toast_hover(hovered_id, false);
        d.tick(20.0);
        assert!(!d.toasts.iter().any(|t| t.id == hovered_id));

        // 显式 sticky 才常驻；相同 key 合并并可按 key 精确清理。
        d.push_sticky_toast(ToastKind::Warn, ToastIcon::Info, "sticky");
        assert!(d.toasts.iter().any(|t| t.sticky));
        d.push_toast_with_options(
            ToastKind::Warn,
            ToastIcon::Info,
            "failed once",
            ToastOptions::new().key("plugin-op"),
        );
        d.push_toast_with_options(
            ToastKind::Warn,
            ToastIcon::Info,
            "failed twice",
            ToastOptions::new().key("plugin-op"),
        );
        assert_eq!(
            d.toasts
                .iter()
                .filter(|t| t.key.as_deref() == Some("plugin-op"))
                .count(),
            1
        );
        assert_eq!(
            d.toasts
                .iter()
                .find(|t| t.key.as_deref() == Some("plugin-op"))
                .unwrap()
                .count,
            2
        );
        d.tick(100.0);
        assert!(d.toasts.iter().any(|t| t.sticky));
        assert!(d.toasts.iter().all(|t| t.key.as_deref() != Some("plugin-op")));

        // 相同 key 的未过期提示可以被精确清理。
        d.push_toast_with_options(
            ToastKind::Warn,
            ToastIcon::Info,
            "failed again",
            ToastOptions::new().key("plugin-op"),
        );
        assert_eq!(d.dismiss_toasts_by_key("plugin-op"), 1);
        assert!(d.toasts.iter().all(|t| t.key.as_deref() != Some("plugin-op")));

        // 超出上限时淘汰旧的普通提示；全部常驻时淘汰最早一条。
        for i in 0..6 {
            d.push_toast(ToastKind::Warn, ToastIcon::Info, format!("err-{i}"));
        }
        assert_eq!(d.toasts.len(), MAX_VISIBLE_TOASTS);
        assert!(d.dismiss_toast(d.toasts[0].id));
        assert_eq!(d.toasts.len(), MAX_VISIBLE_TOASTS - 1);

        d.toasts.clear();
        d.push_toast(ToastKind::Warn, ToastIcon::Info, "uninstall failed: locked");
        d.push_toast(ToastKind::Info, ToastIcon::Info, "unrelated");
        assert_eq!(d.dismiss_toasts_with_prefix("uninstall failed:"), 1);
        assert!(d.toasts.iter().all(|t| !t.text.starts_with("uninstall failed:")));
        assert!(d.toasts.iter().any(|t| t.text == "unrelated"));
    }

    #[test]
    fn sizes_are_summed_per_category() {
        let mut a = test_item("reg-a", "Alpha", "dev");
        a.size_mb = Some(300);
        let mut b = test_item("reg-b", "Beta", "dev");
        b.size_mb = Some(700);
        let mut c = test_item("reg-c", "Gamma", "media");
        c.size_mb = None;
        let d = Dock::with_items(vec![a, b, c]);
        assert_eq!(d.total_size_mb(), 1000);
        assert_eq!(d.category_size_mb("dev"), 1000);
        assert_eq!(d.category_size_mb("media"), 0);
        assert_eq!(d.size_known_count(), 2);
        assert_eq!(d.size_unknown_count(), 1);
        assert_eq!(d.total_size_label(), "1000 MB");
    }

    #[test]
    fn cancel_updates_stops_queue_and_ignores_stale_results() {
        let mut d = Dock::with_items(vec![]);
        d.updates = vec![update_for("Alpha", "2.0"), update_for("Beta", "2.0")];
        d.active_update = Some("Vendor.Alpha".into());
        d.update_queue.push_back("Vendor.Beta".into());
        d.update_seq = 7;

        assert!(d.has_update_work());
        assert!(d.cancel_updates());
        assert!(!d.has_update_work());
        assert!(d.update_cancelled);
        assert!(!d.cancel_updates(), "second cancel should be a no-op");

        // 迟到的旧升级结果（旧 seq）必须被丢弃，不能清掉更新项或弹成功记录。
        d.tx
            .send(WorkerMsg::Upgrade {
                seq: 7,
                winget_id: "Vendor.Alpha".into(),
                name: "Alpha".into(),
                version: "2.0".into(),
                result: Ok(UpgradeOutcome::Updated),
            })
            .unwrap();
        assert!(!d.tick(0.1));
        assert_eq!(d.updates.len(), 2);
        assert!(d.updated_log.is_empty());
        assert!(d.active_update.is_none());
    }

    #[test]
    fn cancel_queued_update_only_removes_that_queue_entry() {
        let mut d = Dock::with_items(vec![]);
        d.updates = vec![
            update_for("Alpha", "2.0"),
            update_for("Beta", "2.0"),
            update_for("Gamma", "2.0"),
        ];
        d.active_update = Some("Vendor.Alpha".into());
        d.update_queue.push_back("Vendor.Beta".into());
        d.update_queue.push_back("Vendor.Gamma".into());
        assert!(d.cancel_queued_update("Vendor.Beta"));
        assert_eq!(
            d.update_queue.iter().cloned().collect::<Vec<_>>(),
            vec!["Vendor.Gamma".to_string()]
        );
        assert!(d.active_update.is_some());
        assert!(!d.cancel_queued_update("Vendor.Beta"));
    }
}
