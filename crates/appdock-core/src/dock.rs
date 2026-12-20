//! AppDock 的运行时状态与动作。所有交互都由这里的纯 Rust 方法完成，
//! 组件只负责读取状态和转发事件。

use crate::data::{AppItem, category_label, fmt_mb, seed_items};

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

#[derive(Clone, Debug)]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub icon: ToastIcon,
    pub text: String,
    pub created: f64,
}

#[derive(Clone, Debug)]
pub struct UpdatedEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub latest: String,
}

#[derive(Clone, Copy, Debug)]
struct PendingCheck {
    at: f64,
    id: &'static str,
}

/// 更新进度速度：百分比 / 秒。
const UPDATE_RATE: f32 = 46.0;
const LAUNCH_DELAY: f64 = 0.95;
const CHECK_DELAY: f64 = 0.9;
const CHECK_ALL_DELAY: f64 = 0.95;
const SCAN_DELAY: f64 = 1.3;
const TOAST_TTL: f64 = 3.2;

pub struct Dock {
    pub items: Vec<AppItem>,
    pub selected: &'static str,
    pub scope: Scope,
    pub query: String,
    pub running: Vec<&'static str>,
    pub launching: Option<&'static str>,
    launch_done_at: f64,
    pub updated_log: Vec<UpdatedEntry>,
    pub drawer_open: bool,
    pub modal_app: Option<&'static str>,
    pub toasts: Vec<Toast>,
    next_toast_id: u64,
    pub scanning: bool,
    scan_done_at: f64,
    pub last_scan: String,
    pending_check: Option<PendingCheck>,
    pending_check_all: Option<f64>,
    pub clock: f64,
    last_tick: f64,
}

impl Default for Dock {
    fn default() -> Self {
        Self::new()
    }
}

impl Dock {
    pub fn new() -> Self {
        Self {
            items: seed_items(),
            selected: "steam",
            scope: Scope::Category("all"),
            query: String::new(),
            running: vec!["discord"],
            launching: None,
            launch_done_at: 0.0,
            updated_log: Vec::new(),
            drawer_open: false,
            modal_app: None,
            toasts: Vec::new(),
            next_toast_id: 1,
            scanning: false,
            scan_done_at: 0.0,
            last_scan: "2 分钟前".into(),
            pending_check: None,
            pending_check_all: None,
            clock: 0.0,
            last_tick: 0.0,
        }
    }

    /* ---------------- 查询 ---------------- */

    pub fn app(&self, id: &str) -> Option<&AppItem> {
        self.items.iter().find(|a| a.id == id)
    }

    pub fn app_mut(&mut self, id: &str) -> Option<&mut AppItem> {
        self.items.iter_mut().find(|a| a.id == id)
    }

    pub fn selected_app(&self) -> Option<&AppItem> {
        self.app(self.selected).filter(|a| !a.removed)
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.running.iter().any(|r| *r == id)
    }

    pub fn active(&self) -> impl Iterator<Item = &AppItem> {
        self.items.iter().filter(|a| !a.removed)
    }

    pub fn active_count(&self) -> usize {
        self.active().count()
    }

    pub fn visible_items(&self) -> Vec<&AppItem> {
        let q = self.query.trim().to_lowercase();
        self.active()
            .filter(|a| match self.scope {
                Scope::Category(cat) => cat == "all" || a.cat == cat,
                Scope::Updates => a.has_update,
                Scope::Running => self.is_running(a.id),
            })
            .filter(|a| {
                if q.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {} {} {} {} {}",
                    a.id,
                    a.name,
                    a.sub,
                    a.desc,
                    a.tags.join(" "),
                    category_label(a.cat)
                )
                .to_lowercase();
                hay.contains(&q)
            })
            .collect()
    }

    pub fn category_count(&self, key: &str) -> usize {
        if key == "all" {
            self.active_count()
        } else {
            self.active().filter(|a| a.cat == key).count()
        }
    }

    pub fn updates(&self) -> Vec<&AppItem> {
        self.active().filter(|a| a.has_update).collect()
    }

    pub fn updates_count(&self) -> usize {
        self.active().filter(|a| a.has_update).count()
    }

    pub fn updates_total_mb(&self) -> u32 {
        self.active()
            .filter(|a| a.has_update)
            .map(|a| a.update_mb)
            .sum()
    }

    pub fn updates_summary(&self) -> String {
        let pending = self.updates();
        if pending.is_empty() {
            "所有软件都是最新版本".into()
        } else {
            format!(
                "{} 个应用可更新 · 共 {}",
                pending.len(),
                fmt_mb(self.updates_total_mb())
            )
        }
    }

    pub fn running_count(&self) -> usize {
        self.active().filter(|a| self.is_running(a.id)).count()
    }

    pub fn total_gb(&self) -> f32 {
        self.active().map(|a| a.size_gb).sum()
    }

    pub fn category_gb(&self, key: &str) -> f32 {
        self.active()
            .filter(|a| a.cat == key)
            .map(|a| a.size_gb)
            .sum()
    }

    pub fn scope_is_category(&self, key: &str) -> bool {
        matches!(self.scope, Scope::Category(k) if k == key)
    }

    pub fn scope_is(&self, scope: Scope) -> bool {
        self.scope == scope
    }

    pub fn library_title(&self) -> String {
        if !self.query.trim().is_empty() {
            return "搜索结果".into();
        }
        match self.scope {
            Scope::Category("all") => "我的软件".into(),
            Scope::Category(key) => category_label(key).into(),
            Scope::Updates => "可更新软件".into(),
            Scope::Running => "正在运行".into(),
        }
    }

    pub fn library_sub(&self, visible_count: usize) -> String {
        let up = self.updates_count();
        let mut parts: Vec<String> = Vec::new();
        if !self.query.trim().is_empty() {
            parts.push(format!("“{}”的匹配结果", self.query.trim()));
        }
        parts.push(format!("{visible_count} 个应用"));
        if up > 0 && self.scope != Scope::Updates {
            parts.push(format!("{up} 个可更新"));
        }
        parts.join(" · ")
    }

    /* ---------------- 选择 / 筛选 ---------------- */

    pub fn select(&mut self, id: &'static str) {
        if self.app(id).is_some_and(|a| !a.removed) {
            self.selected = id;
        }
    }

    pub fn set_category(&mut self, key: &'static str) {
        self.scope = Scope::Category(key);
    }

    pub fn toggle_filter(&mut self, filter: Scope) {
        if self.scope == filter {
            self.scope = Scope::Category("all");
        } else {
            self.scope = filter;
        }
    }

    pub fn set_query(&mut self, q: String) {
        self.query = q;
    }

    pub fn open_drawer(&mut self) {
        self.drawer_open = true;
    }

    pub fn close_drawer(&mut self) {
        self.drawer_open = false;
    }

    pub fn toggle_drawer(&mut self) {
        self.drawer_open = !self.drawer_open;
    }

    /* ---------------- Toast ---------------- */

    pub fn push_toast(&mut self, kind: ToastKind, icon: ToastIcon, text: impl Into<String>) {
        if self.toasts.len() >= 4 {
            self.toasts.remove(0);
        }
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            kind,
            icon,
            text: text.into(),
            created: self.clock,
        });
    }

    /* ---------------- 启动 / 结束运行 ---------------- */

    pub fn launch(&mut self, id: &'static str) {
        if self.launching.is_some() {
            return;
        }
        let Some(app) = self.app(id) else { return };
        if app.removed || app.is_updating() || self.is_running(id) {
            return;
        }
        self.launching = Some(id);
        self.launch_done_at = self.clock + LAUNCH_DELAY;
    }

    pub fn stop_app(&mut self, id: &'static str) {
        let was_running = self.is_running(id);
        self.running.retain(|r| *r != id);
        if was_running && let Some(name) = self.app(id).map(|a| a.name) {
            self.push_toast(ToastKind::Info, ToastIcon::Stop, format!("已结束 {name}"));
        }
    }

    /// 主按钮：启动 / 结束运行 / 开始更新；启动中或更新中忽略。
    pub fn primary_action(&mut self) {
        let Some(app) = self.selected_app() else {
            return;
        };
        let id = app.id;
        let updating = app.is_updating();
        let running = self.is_running(id);
        let launching = self.launching == Some(id);
        let has_update = app.has_update;
        if updating || launching {
            return;
        }
        if running {
            self.stop_app(id);
        } else if has_update {
            self.start_update(id);
        } else {
            self.launch(id);
        }
    }

    /* ---------------- 更新 ---------------- */

    pub fn start_update(&mut self, id: &'static str) {
        let Some(app) = self.app_mut(id) else { return };
        if app.removed || !app.has_update || app.progress.is_some() {
            return;
        }
        app.progress = Some(0.0);
        let name = app.name;
        self.push_toast(
            ToastKind::Info,
            ToastIcon::Download,
            format!("开始更新 {name}"),
        );
    }

    pub fn update_all(&mut self) {
        let ids: Vec<&'static str> = self
            .active()
            .filter(|a| a.has_update && a.progress.is_none())
            .map(|a| a.id)
            .collect();
        if ids.is_empty() {
            self.push_toast(ToastKind::Ok, ToastIcon::Check, "所有软件都是最新版本");
            return;
        }
        for id in &ids {
            if let Some(app) = self.app_mut(id) {
                app.progress = Some(0.0);
            }
        }
        self.push_toast(
            ToastKind::Info,
            ToastIcon::Download,
            format!("开始更新 {} 个应用", ids.len()),
        );
    }

    /* ---------------- 检查更新 / 扫描 ---------------- */

    pub fn check_one(&mut self, id: &'static str) {
        if self.pending_check.is_some() {
            return;
        }
        let Some(name) = self.app(id).filter(|a| !a.removed).map(|a| a.name) else {
            return;
        };
        self.push_toast(
            ToastKind::Info,
            ToastIcon::Refresh,
            format!("正在检查 {name} 的更新…"),
        );
        self.pending_check = Some(PendingCheck {
            at: self.clock + CHECK_DELAY,
            id,
        });
    }

    pub fn check_all(&mut self) {
        if self.pending_check_all.is_some() {
            return;
        }
        self.push_toast(
            ToastKind::Info,
            ToastIcon::Refresh,
            "正在检查全部软件的更新…",
        );
        self.pending_check_all = Some(self.clock + CHECK_ALL_DELAY);
    }

    pub fn scan(&mut self) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        self.scan_done_at = self.clock + SCAN_DELAY;
        self.push_toast(
            ToastKind::Info,
            ToastIcon::Search,
            "正在扫描开始菜单与注册表…",
        );
    }

    /* ---------------- 目录 / 卸载 ---------------- */

    pub fn open_folder(&mut self, id: &'static str) {
        if let Some(path) = self.app(id).filter(|a| !a.removed).map(|a| a.path) {
            self.push_toast(
                ToastKind::Info,
                ToastIcon::Folder,
                format!("已打开安装目录：{path}（演示）"),
            );
        }
    }

    pub fn open_modal(&mut self, id: &'static str) {
        let Some(app) = self.app(id) else { return };
        if app.removed || app.is_updating() {
            return;
        }
        self.modal_app = Some(id);
    }

    pub fn close_modal(&mut self) {
        self.modal_app = None;
    }

    pub fn confirm_uninstall(&mut self) {
        let Some(id) = self.modal_app.take() else {
            return;
        };
        let Some(app) = self.app_mut(id) else { return };
        if app.removed {
            return;
        }
        app.removed = true;
        app.progress = None;
        let name = app.name;
        self.running.retain(|r| *r != id);
        if self.launching == Some(id) {
            self.launching = None;
        }
        self.updated_log.retain(|e| e.id != id);
        if self.selected == id {
            self.selected = self
                .items
                .iter()
                .find(|a| !a.removed)
                .map(|a| a.id)
                .unwrap_or("");
        }
        self.push_toast(
            ToastKind::Info,
            ToastIcon::Trash,
            format!("已卸载 {name}（演示）"),
        );
    }

    /* ---------------- 逐帧推进 ---------------- */

    fn finish_update(&mut self, id: &'static str) {
        let done = self.app_mut(id).and_then(|app| {
            app.progress = None;
            if app.removed {
                return None;
            }
            app.version = app.latest.clone();
            app.has_update = false;
            Some((app.name, app.latest.clone()))
        });
        if let Some((name, latest)) = done {
            self.updated_log.insert(
                0,
                UpdatedEntry {
                    id,
                    name,
                    latest: latest.clone(),
                },
            );
            self.updated_log.truncate(8);
            self.push_toast(
                ToastKind::Ok,
                ToastIcon::Check,
                format!("{name} 已更新至 v{latest}"),
            );
        }
    }

    /// 推进计时器、更新进度与 Toast 过期。返回 `true` 表示有可见状态变化，需要重绘。
    pub fn tick(&mut self, now: f64) -> bool {
        let dt = (now - self.last_tick).clamp(0.0, 1.0) as f32;
        self.last_tick = now;
        self.clock = now;
        let mut changed = false;

        // 启动动画完成
        if let Some(id) = self.launching
            && now >= self.launch_done_at
        {
            self.launching = None;
            let mut launched = None;
            if let Some(app) = self.app_mut(id)
                && !app.removed
            {
                app.last_used = "刚刚".into();
                launched = Some(app.name);
            }
            if let Some(name) = launched {
                if !self.running.contains(&id) {
                    self.running.push(id);
                }
                self.push_toast(ToastKind::Ok, ToastIcon::Play, format!("已启动 {name}"));
                changed = true;
            }
        }

        // 扫描完成
        if self.scanning && now >= self.scan_done_at {
            self.scanning = false;
            self.last_scan = "刚刚".into();
            let n = self.active_count();
            let up = self.updates_count();
            let msg = if up > 0 {
                format!("扫描完成：{n} 个应用，发现 {up} 个可更新")
            } else {
                format!("扫描完成：{n} 个应用，全部已是最新")
            };
            self.push_toast(ToastKind::Ok, ToastIcon::Check, msg);
            changed = true;
        }

        // 单个检查更新完成
        if let Some(p) = self.pending_check
            && now >= p.at
        {
            self.pending_check = None;
            if let Some(app) = self.app(p.id).filter(|a| !a.removed) {
                if app.has_update {
                    let msg = format!("{} 发现新版本 v{}", app.name, app.latest);
                    self.push_toast(ToastKind::Warn, ToastIcon::Download, msg);
                } else {
                    let msg = format!("{} 已是最新版本", app.name);
                    self.push_toast(ToastKind::Ok, ToastIcon::Check, msg);
                }
                changed = true;
            }
        }

        // 全部检查更新完成
        if let Some(at) = self.pending_check_all
            && now >= at
        {
            self.pending_check_all = None;
            let n = self.updates_count();
            if n > 0 {
                self.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Download,
                    format!("检查完成：{n} 个应用有新版本"),
                );
            } else {
                self.push_toast(
                    ToastKind::Ok,
                    ToastIcon::Check,
                    "检查完成：所有软件都是最新版本",
                );
            }
            changed = true;
        }

        // 更新进度
        if dt > 0.0 {
            let mut completed: Vec<&'static str> = Vec::new();
            let mut progressed = false;
            for app in &mut self.items {
                let Some(p) = app.progress else { continue };
                let next = (p + dt * UPDATE_RATE).min(100.0);
                if next >= 100.0 {
                    completed.push(app.id);
                } else if next > p {
                    app.progress = Some(next);
                    progressed = true;
                }
            }
            if progressed {
                changed = true;
            }
            for id in completed {
                self.finish_update(id);
                changed = true;
            }
        }

        // Toast 过期
        let before = self.toasts.len();
        self.toasts.retain(|t| now - t.created < TOAST_TTL);
        if self.toasts.len() != before {
            changed = true;
        }

        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_progress_and_completion() {
        let mut d = Dock::new();
        assert!(d.app("vscode").unwrap().has_update);
        d.start_update("vscode");
        assert_eq!(d.app("vscode").unwrap().progress, Some(0.0));

        let mut changed = false;
        for i in 1..=60 {
            changed |= d.tick(i as f64 / 60.0);
        }
        let p = d.app("vscode").unwrap().progress.unwrap();
        assert!((40.0..55.0).contains(&p), "progress after 1s: {p}");

        for i in 61..=200 {
            changed |= d.tick(i as f64 / 60.0);
        }
        let app = d.app("vscode").unwrap();
        assert!(!app.has_update);
        assert_eq!(app.version, "1.108.0");
        assert_eq!(app.progress, None);
        assert_eq!(d.updates_count(), 4);
        assert_eq!(d.updated_log.first().unwrap().id, "vscode");
        assert!(changed);
    }

    #[test]
    fn update_all_finishes_everything() {
        let mut d = Dock::new();
        assert_eq!(d.updates_count(), 5);
        assert_eq!(d.updates_total_mb(), 1562);
        d.update_all();
        for i in 1..=220 {
            d.tick(i as f64 / 60.0);
        }
        assert_eq!(d.updates_count(), 0);
        assert_eq!(d.updated_log.len(), 5);
        assert_eq!(d.updates_summary(), "所有软件都是最新版本");
    }

    #[test]
    fn launch_then_stop_toggles_running() {
        let mut d = Dock::new();
        d.launch("steam");
        assert_eq!(d.launching, Some("steam"));
        for i in 1..=70 {
            d.tick(i as f64 / 60.0);
        }
        assert!(d.is_running("steam"));
        assert_eq!(d.running_count(), 2);
        assert_eq!(d.app("steam").unwrap().last_used, "刚刚");
        d.stop_app("steam");
        assert!(!d.is_running("steam"));
    }

    #[test]
    fn uninstall_reselects_and_updates_counts() {
        let mut d = Dock::new();
        d.select("steam");
        d.open_modal("steam");
        d.confirm_uninstall();
        assert!(d.app("steam").unwrap().removed);
        assert_eq!(d.active_count(), 13);
        assert_eq!(d.selected, "discord");
        assert!(d.modal_app.is_none());
        assert!(d.toasts.last().unwrap().text.contains("已卸载 Steam"));
    }

    #[test]
    fn filters_and_search() {
        let mut d = Dock::new();
        d.set_category("media");
        assert_eq!(d.visible_items().len(), 4);
        d.set_category("all");
        d.set_query("docker".into());
        assert_eq!(d.visible_items().len(), 1);
        assert_eq!(d.visible_items()[0].id, "docker");
        d.set_query(String::new());
        d.toggle_filter(Scope::Updates);
        assert_eq!(d.visible_items().len(), 5);
        d.toggle_filter(Scope::Updates);
        assert!(d.scope_is_category("all"));
    }
}
