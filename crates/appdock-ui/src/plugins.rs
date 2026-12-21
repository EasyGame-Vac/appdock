//! 插件宿主状态：发现插件、启停配置、后台 render / action 调用与组件渲染缓存。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use appdock_core::github::GitHubSource;
use appdock_core::plugins::{
    self, PluginActionResponse, PluginManifest, PluginUiNode, PluginWidgetDef,
};
use appdock_core::{ToastIcon, ToastKind};
use rune::Waker;
use serde_json::{Value, json};

/// 单个插件的安装信息（包含加载失败的错误条目，确保错误可见）。
#[derive(Clone, Debug)]
pub struct PluginInfo {
    pub dir: PathBuf,
    pub manifest: Option<PluginManifest>,
    pub error: Option<String>,
    pub enabled: bool,
}

/// 从 GitHub 安装时记录的来源信息（用于展示来源与检查更新）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginSourceInfo {
    pub repo: String,
    pub ref_: Option<String>,
    pub subdir: Option<String>,
    pub installed_version: String,
}

impl PluginInfo {
    pub fn display_name(&self) -> String {
        if let Some(m) = &self.manifest {
            m.name.clone()
        } else {
            self.dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("未知插件")
                .to_string()
        }
    }

    pub fn id(&self) -> Option<&str> {
        self.manifest.as_ref().map(|m| m.id.as_str())
    }
}

/// 某个组件实例（DeskItem.id）的渲染 / 操作状态。
#[derive(Clone, Debug)]
pub struct WidgetRender {
    pub ui: Option<PluginUiNode>,
    pub loading: bool,
    pub error: Option<String>,
    pub action_error: Option<String>,
    pub pending_action: Option<String>,
    pub last_request: Option<f64>,
    pub refresh_secs: f64,
    seq: u64,
    in_flight: bool,
    force_render: bool,
}

impl WidgetRender {
    fn new(refresh_secs: f64) -> Self {
        Self {
            ui: None,
            loading: true,
            error: None,
            action_error: None,
            pending_action: None,
            last_request: None,
            refresh_secs,
            seq: 0,
            in_flight: false,
            force_render: false,
        }
    }
}

enum PluginMsg {
    Render {
        item_id: u64,
        seq: u64,
        result: Result<PluginUiNode, String>,
    },
    Action {
        item_id: u64,
        seq: u64,
        result: Result<PluginActionResponse, String>,
    },
}

pub struct PluginState {
    pub plugins: Vec<PluginInfo>,
    pub sources: HashMap<String, PluginSourceInfo>,
    disabled: HashSet<String>,
    pub renders: HashMap<u64, WidgetRender>,
    tx: Sender<PluginMsg>,
    rx: Receiver<PluginMsg>,
    waker: Option<Waker>,
}

impl Default for PluginState {
    fn default() -> Self {
        Self::load()
    }
}

fn disabled_config_path() -> PathBuf {
    crate::config_dir().join("plugins.ini")
}

fn sources_config_path() -> PathBuf {
    crate::config_dir().join("plugin-sources.json")
}

fn load_sources() -> HashMap<String, PluginSourceInfo> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(sources_config_path()) else {
        return out;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return out;
    };
    let Some(obj) = value.as_object() else {
        return out;
    };
    for (id, item) in obj {
        let Some(repo) = item.get("repo").and_then(Value::as_str) else {
            continue;
        };
        if repo.trim().is_empty() {
            continue;
        }
        out.insert(
            id.clone(),
            PluginSourceInfo {
                repo: repo.to_string(),
                ref_: item
                    .get("ref")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                subdir: item
                    .get("subdir")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                installed_version: item
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
        );
    }
    out
}

fn load_disabled() -> HashSet<String> {
    let mut set = HashSet::new();
    let Ok(text) = std::fs::read_to_string(disabled_config_path()) else {
        return set;
    };
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "disabled"
        {
            let id = value.trim();
            if !id.is_empty() {
                set.insert(id.to_string());
            }
        }
    }
    set
}

impl PluginState {
    pub fn load() -> Self {
        let (tx, rx) = channel();
        let disabled = load_disabled();
        let mut state = Self {
            plugins: Vec::new(),
            sources: load_sources(),
            disabled,
            renders: HashMap::new(),
            tx,
            rx,
            waker: None,
        };
        state.discover();
        state
    }

    fn discover(&mut self) {
        let entries = plugins::discover_plugins();
        self.plugins = entries
            .into_iter()
            .map(|entry| {
                let enabled = entry
                    .manifest
                    .as_ref()
                    .is_some_and(|m| !self.disabled.contains(&m.id));
                PluginInfo {
                    dir: entry.dir,
                    manifest: entry.manifest,
                    error: entry.error,
                    enabled,
                }
            })
            .collect();
    }

    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    pub fn source_for(&self, plugin_id: &str) -> Option<&PluginSourceInfo> {
        self.sources.get(plugin_id)
    }

    pub fn source_as_github(&self, plugin_id: &str) -> Option<GitHubSource> {
        let info = self.sources.get(plugin_id)?;
        GitHubSource::parse(&info.repo)
            .ok()
            .map(|mut source| {
                if info.ref_.is_some() {
                    source.ref_ = info.ref_.clone();
                }
                if info.subdir.is_some() {
                    source.subdir = info.subdir.clone();
                }
                source
            })
    }

    pub fn save_sources(&self) -> Result<(), String> {
        let dir = crate::config_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("无法创建配置目录 {}：{e}", dir.display()))?;
        let mut obj = serde_json::Map::new();
        for (id, src) in &self.sources {
            let mut item = serde_json::Map::new();
            item.insert("repo".into(), json!(src.repo));
            if let Some(r) = &src.ref_ {
                item.insert("ref".into(), json!(r));
            }
            if let Some(sub) = &src.subdir {
                item.insert("subdir".into(), json!(sub));
            }
            item.insert("version".into(), json!(src.installed_version));
            obj.insert(id.clone(), Value::Object(item));
        }
        let text = serde_json::to_string_pretty(&Value::Object(obj))
            .map_err(|e| format!("序列化插件来源失败：{e}"))?;
        std::fs::write(sources_config_path(), text)
            .map_err(|e| format!("无法写入插件来源记录：{e}"))
    }

    pub fn record_source(
        &mut self,
        plugin_id: &str,
        source: &GitHubSource,
        manifest: &PluginManifest,
    ) -> Result<(), String> {
        self.sources.insert(
            plugin_id.to_string(),
            PluginSourceInfo {
                repo: source.repo_label(),
                ref_: source.ref_.clone(),
                subdir: source.subdir.clone(),
                installed_version: manifest.version.clone(),
            },
        );
        self.save_sources()
    }

    pub fn remove_source(&mut self, plugin_id: &str) {
        if self.sources.remove(plugin_id).is_some() {
            let _ = self.save_sources();
        }
    }

    /// 只有位于受管插件目录（`%APPDATA%\AppDock\plugins`）内的插件才允许从这里卸载。
    pub fn can_uninstall(&self, plugin_id: &str) -> bool {
        let Some(info) = self.plugins.iter().find(|p| p.id() == Some(plugin_id)) else {
            return false;
        };
        let managed = plugins::default_plugins_dir();
        info.dir.parent().is_some_and(|p| {
            p.to_string_lossy().eq_ignore_ascii_case(&managed.to_string_lossy())
        })
    }

    pub fn uninstall(&mut self, plugin_id: &str) -> Result<(), String> {
        let Some(info) = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id))
            .cloned()
        else {
            return Err(format!("找不到插件 {plugin_id}"));
        };
        if !self.can_uninstall(plugin_id) {
            return Err("该插件不在 AppDock 受管插件目录中，无法在这里卸载".into());
        }
        std::fs::remove_dir_all(&info.dir)
            .map_err(|e| format!("删除插件目录 {} 失败：{e}", info.dir.display()))?;
        if let Some(pos) = self.plugins.iter().position(|p| p.id() == Some(plugin_id)) {
            self.plugins.remove(pos);
        }
        self.disabled.remove(plugin_id);
        if self.sources.remove(plugin_id).is_some() {
            let _ = self.save_sources();
        }
        let _ = self.save_disabled();
        self.renders.clear();
        Ok(())
    }

    /// 默认插件目录（供设置界面展示与打开）。
    pub fn plugins_dir() -> PathBuf {
        plugins::default_plugins_dir()
    }

    /// 重新扫描插件目录；不改变已保存的启用/禁用配置。
    pub fn reload(&mut self) {
        self.discover();
        self.renders.clear();
    }

    fn save_disabled(&self) -> Result<(), String> {
        let dir = crate::config_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("无法创建配置目录 {}：{e}", dir.display()))?;
        let mut ids: Vec<&String> = self.disabled.iter().collect();
        ids.sort();
        let mut out = String::from("version=1\n");
        for id in ids {
            out.push_str(&format!("disabled={id}\n"));
        }
        let path = disabled_config_path();
        std::fs::write(&path, out).map_err(|e| format!("无法写入 {}：{e}", path.display()))
    }

    pub fn set_enabled(&mut self, plugin_id: &str, on: bool) -> Result<(), String> {
        let Some(info) = self
            .plugins
            .iter_mut()
            .find(|p| p.id() == Some(plugin_id))
        else {
            return Err(format!("找不到插件 {plugin_id}"));
        };
        if info.manifest.is_none() {
            return Err("插件清单无效，无法启用".into());
        }
        if on {
            self.disabled.remove(plugin_id);
        } else {
            self.disabled.insert(plugin_id.to_string());
        }
        info.enabled = on;
        self.renders.clear();
        self.save_disabled()
    }

    pub fn enabled_widgets(&self) -> Vec<(&PluginManifest, &PluginWidgetDef)> {
        let mut out = Vec::new();
        for info in &self.plugins {
            if !info.enabled {
                continue;
            }
            if let Some(m) = &info.manifest {
                for w in &m.widgets {
                    out.push((m, w));
                }
            }
        }
        out
    }

    pub fn first_widget(&self) -> Option<(String, String)> {
        self.enabled_widgets()
            .into_iter()
            .next()
            .map(|(m, w)| (m.id.clone(), w.id.clone()))
    }

    pub fn enabled_widget_def(
        &self,
        plugin_id: &str,
        widget_id: &str,
    ) -> Option<&PluginWidgetDef> {
        let info = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id) && p.enabled)?;
        info.manifest.as_ref()?.widget(widget_id)
    }

    /// 组件无法渲染时的明确原因（插件缺失 / 禁用 / 清单错误 / 组件不存在）。
    pub fn widget_blocked_reason(&self, plugin_id: &str, widget_id: &str) -> Option<String> {
        let Some(info) = self.plugins.iter().find(|p| p.id() == Some(plugin_id)) else {
            return Some(format!(
                "插件 {plugin_id} 未安装或目录已移除（期望组件：{widget_id}）"
            ));
        };
        let Some(manifest) = &info.manifest else {
            return Some(
                info.error
                    .clone()
                    .unwrap_or_else(|| "插件清单无效".to_string()),
            );
        };
        if !info.enabled {
            return Some(format!("插件 {} 已禁用", manifest.name));
        }
        if manifest.widget(widget_id).is_none() {
            return Some(format!(
                "插件 {} 未声明组件 {widget_id}",
                manifest.name
            ));
        }
        None
    }

    pub fn widget_title(&self, plugin_id: &str, widget_id: &str) -> String {
        self.plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id))
            .and_then(|p| p.manifest.as_ref())
            .map(|m| m.widget_title(widget_id))
            .unwrap_or_else(|| widget_id.to_string())
    }

    /* ---------------- 后台请求 ---------------- */

    pub fn forget_item(&mut self, item_id: u64) {
        self.renders.remove(&item_id);
    }

    pub fn retain_items(&mut self, items: &[u64]) {
        let set: HashSet<u64> = items.iter().copied().collect();
        self.renders.retain(|id, _| set.contains(id));
    }

    fn start_render_job(
        &mut self,
        item_id: u64,
        manifest: PluginManifest,
        widget_id: String,
        now: f64,
    ) -> bool {
        let refresh_secs = manifest
            .widget(&widget_id)
            .map(|w| w.refresh_secs)
            .unwrap_or(0.0);
        let entry = self
            .renders
            .entry(item_id)
            .or_insert_with(|| WidgetRender::new(refresh_secs));
        if entry.in_flight || entry.pending_action.is_some() {
            return false;
        }
        entry.refresh_secs = refresh_secs;
        entry.in_flight = true;
        entry.loading = entry.ui.is_none();
        entry.last_request = Some(now);
        entry.force_render = false;
        entry.seq = entry.seq.saturating_add(1);
        let seq = entry.seq;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = plugins::run_render(
                &manifest,
                &widget_id,
                &format!("w-{item_id}"),
                Duration::from_secs(10),
            );
            let _ = tx.send(PluginMsg::Render {
                item_id,
                seq,
                result,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
        true
    }

    /// 按需触发渲染：首次、refreshSecs 到期或上一次 action 成功后的刷新。
    pub fn ensure_render(
        &mut self,
        item_id: u64,
        plugin_id: &str,
        widget_id: &str,
        now: f64,
        allowed: bool,
    ) -> bool {
        if !allowed {
            return false;
        }
        if self.widget_blocked_reason(plugin_id, widget_id).is_some() {
            return false;
        }
        let Some(manifest) = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id) && p.enabled)
            .and_then(|p| p.manifest.clone())
        else {
            return false;
        };
        let Some(def) = manifest.widget(widget_id).cloned() else {
            return false;
        };
        let due = {
            let entry = self
                .renders
                .entry(item_id)
                .or_insert_with(|| WidgetRender::new(def.refresh_secs));
            entry.refresh_secs = def.refresh_secs;
            if entry.in_flight || entry.pending_action.is_some() {
                return false;
            }
            if entry.force_render {
                true
            } else {
                match entry.last_request {
                    None => true,
                    Some(at) => {
                        if entry.error.is_some() {
                            def.refresh_secs > 0.0
                                && now - at >= def.refresh_secs.max(6.0)
                        } else if def.refresh_secs > 0.0 {
                            now - at >= def.refresh_secs
                        } else {
                            false
                        }
                    }
                }
            }
        };
        if !due {
            return false;
        }
        self.start_render_job(item_id, manifest, widget_id.to_string(), now)
    }

    /// 手动重试 / 首次添加后立即渲染（不受 refreshSecs 限制）。
    pub fn force_render(
        &mut self,
        item_id: u64,
        plugin_id: &str,
        widget_id: &str,
        now: f64,
    ) -> bool {
        if self.widget_blocked_reason(plugin_id, widget_id).is_some() {
            return false;
        }
        let Some(manifest) = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id) && p.enabled)
            .and_then(|p| p.manifest.clone())
        else {
            return false;
        };
        let refresh_secs = manifest
            .widget(widget_id)
            .map(|w| w.refresh_secs)
            .unwrap_or(0.0);
        {
            let entry = self
                .renders
                .entry(item_id)
                .or_insert_with(|| WidgetRender::new(refresh_secs));
            if entry.in_flight || entry.pending_action.is_some() {
                return false;
            }
            entry.error = None;
            entry.action_error = None;
        }
        self.start_render_job(item_id, manifest, widget_id.to_string(), now)
    }

    pub fn start_action(
        &mut self,
        item_id: u64,
        plugin_id: &str,
        widget_id: &str,
        action: String,
        args: Value,
        _now: f64,
    ) -> bool {
        if self.widget_blocked_reason(plugin_id, widget_id).is_some() {
            return false;
        }
        let Some(manifest) = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id) && p.enabled)
            .and_then(|p| p.manifest.clone())
        else {
            return false;
        };
        let refresh_secs = manifest
            .widget(widget_id)
            .map(|w| w.refresh_secs)
            .unwrap_or(0.0);
        let entry = self
            .renders
            .entry(item_id)
            .or_insert_with(|| WidgetRender::new(refresh_secs));
        if entry.pending_action.is_some() {
            return false;
        }
        // 若恰好在自动刷新中，作废旧的 render 请求，优先执行用户操作。
        entry.in_flight = false;
        entry.loading = false;
        entry.force_render = false;
        entry.pending_action = Some(action.clone());
        entry.action_error = None;
        entry.seq = entry.seq.saturating_add(1);
        let seq = entry.seq;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let widget_id = widget_id.to_string();
        thread::spawn(move || {
            let result = plugins::run_action(
                &manifest,
                &widget_id,
                &format!("w-{item_id}"),
                &action,
                &args,
                Duration::from_secs(30),
            );
            let _ = tx.send(PluginMsg::Action {
                item_id,
                seq,
                result,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
        true
    }

    pub fn poll_messages(&mut self) -> (bool, Vec<(ToastKind, ToastIcon, String)>) {
        let mut changed = false;
        let mut toasts = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(PluginMsg::Render {
                    item_id,
                    seq,
                    result,
                }) => {
                    let Some(entry) = self.renders.get_mut(&item_id) else {
                        continue;
                    };
                    if entry.seq != seq {
                        continue;
                    }
                    entry.in_flight = false;
                    entry.loading = false;
                    changed = true;
                    match result {
                        Ok(ui) => {
                            entry.ui = Some(ui);
                            entry.error = None;
                        }
                        Err(e) => {
                            entry.error = Some(e);
                        }
                    }
                }
                Ok(PluginMsg::Action {
                    item_id,
                    seq,
                    result,
                }) => {
                    let Some(entry) = self.renders.get_mut(&item_id) else {
                        continue;
                    };
                    if entry.seq != seq {
                        continue;
                    }
                    entry.pending_action = None;
                    changed = true;
                    match result {
                        Ok(resp) => {
                            entry.action_error = None;
                            if let Some(toast) = resp.toast {
                                toasts.push((ToastKind::Ok, ToastIcon::Check, toast));
                            }
                            if let Some(ui) = resp.ui {
                                entry.ui = Some(ui);
                                entry.error = None;
                            } else {
                                entry.force_render = true;
                            }
                        }
                        Err(e) => {
                            entry.action_error = Some(e.clone());
                            toasts.push((
                                ToastKind::Warn,
                                ToastIcon::Info,
                                format!("插件操作失败：{e}"),
                            ));
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        (changed, toasts)
    }

    /// 距离下一次自动刷新最近的等待时间（秒）。
    pub fn next_wake(
        &self,
        now: f64,
        instances: &[(u64, String, String)],
        visible: bool,
    ) -> Option<f64> {
        if !visible {
            return None;
        }
        let mut wait: Option<f64> = None;
        for (item_id, plugin_id, widget_id) in instances {
            if self.widget_blocked_reason(plugin_id, widget_id).is_some() {
                continue;
            }
            let Some(def) = self.enabled_widget_def(plugin_id, widget_id) else {
                continue;
            };
            let Some(entry) = self.renders.get(item_id) else {
                // 尚未创建渲染状态：立即让 poll 触发首次渲染
                return Some(0.0);
            };
            if entry.in_flight || entry.pending_action.is_some() {
                continue;
            }
            let due = if entry.force_render || entry.last_request.is_none() || entry.ui.is_none() {
                now
            } else if entry.error.is_some() {
                if def.refresh_secs > 0.0 {
                    entry.last_request.unwrap_or(now) + def.refresh_secs.max(6.0)
                } else {
                    continue;
                }
            } else if def.refresh_secs > 0.0 {
                entry.last_request.unwrap_or(now) + def.refresh_secs
            } else {
                continue;
            };
            let delta = (due - now).max(0.0);
            wait = Some(wait.map_or(delta, |cur: f64| cur.min(delta)));
        }
        wait
    }

    /// 无头场景 / 诊断用：同步渲染单个插件组件。
    pub fn prime_render_blocking(
        &mut self,
        item_id: u64,
        plugin_id: &str,
        widget_id: &str,
        now: f64,
    ) {
        if self.widget_blocked_reason(plugin_id, widget_id).is_some() {
            return;
        }
        let Some(manifest) = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id) && p.enabled)
            .and_then(|p| p.manifest.clone())
        else {
            return;
        };
        let refresh_secs = manifest
            .widget(widget_id)
            .map(|w| w.refresh_secs)
            .unwrap_or(0.0);
        let result = plugins::run_render(
            &manifest,
            widget_id,
            &format!("w-{item_id}"),
            Duration::from_secs(10),
        );
        let mut entry = WidgetRender::new(refresh_secs);
        entry.loading = false;
        entry.last_request = Some(now);
        match result {
            Ok(ui) => {
                entry.ui = Some(ui);
                entry.error = None;
            }
            Err(e) => {
                entry.error = Some(e);
            }
        }
        self.renders.insert(item_id, entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires APPDOCK_PLUGIN_DIRS pointing to a valid mock plugin"]
    fn plugin_state_lists_and_renders_external_plugin() {
        let mut state = PluginState::load();
        assert!(
            state.enabled_widgets().len() > 0,
            "expected at least one enabled plugin widget"
        );
        let (pid, wid) = state.first_widget().unwrap();
        assert!(state.widget_blocked_reason(&pid, &wid).is_none());
        state.prime_render_blocking(42, &pid, &wid, 0.0);
        let render = state.renders.get(&42).expect("render state");
        assert!(render.error.is_none(), "render error: {:?}", render.error);
        assert!(render.ui.is_some());
    }
}
