//! 插件宿主状态：发现插件、启停配置、后台 render / action 调用与组件渲染缓存。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use appdock_core::github::GitHubSource;
use appdock_core::plugins::{
    self, PluginActionResponse, PluginManifest, PluginPageDef, PluginUiNode, PluginWidgetDef,
};
use appdock_core::{ToastIcon, ToastKind};
use rune::{TextEdit, Waker};
use serde_json::{Value, json};

/// 插件实例键：控制台小组件实例（item_id）或顶级插件页面（`plugin_id:page_id`）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PluginInstanceKey {
    Widget(u64),
    Page(String),
}

fn page_key(plugin_id: &str, page_id: &str) -> String {
    format!("{plugin_id}:{page_id}")
}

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
    /// 当前 action 开始的时间点（用于延迟显示“正在执行”提示，避免快速操作闪烁）。
    pub pending_since: Option<f64>,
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
            pending_since: None,
            last_request: None,
            refresh_secs,
            seq: 0,
            in_flight: false,
            force_render: false,
        }
    }
}

/// 该组件下一次应该发起 render 的时间点（`None` 表示不会自动发起）。
///
/// `ensure_render` 与 `next_wake` 共用同一套判定，避免两边对“失败后何时重试”理解不一致：
/// 典型错误是 `ui` 为空且处于错误状态、`refreshSecs == 0` 时，`next_wake` 仍返回 0 导致主循环空转。
fn render_due_time(entry: &WidgetRender, refresh_secs: f64, now: f64) -> Option<f64> {
    if entry.in_flight || entry.pending_action.is_some() {
        return None;
    }
    if entry.force_render {
        return Some(now);
    }
    let Some(last) = entry.last_request else {
        return Some(now);
    };
    let due = if entry.error.is_some() {
        // 失败后按更长的退避间隔重试；refreshSecs == 0 表示只允许手动重试。
        if refresh_secs > 0.0 {
            last + refresh_secs.max(6.0)
        } else {
            return None;
        }
    } else if refresh_secs > 0.0 {
        last + refresh_secs
    } else {
        return None;
    };
    Some(due.max(now))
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
    PageRender {
        key: String,
        seq: u64,
        result: Result<PluginUiNode, String>,
    },
    PageAction {
        key: String,
        seq: u64,
        result: Result<PluginActionResponse, String>,
    },
}

fn collect_input_defs(node: &PluginUiNode, out: &mut Vec<(String, String)>) {
    match node {
        PluginUiNode::Col(layout) | PluginUiNode::Row(layout) => {
            for child in &layout.children {
                collect_input_defs(child, out);
            }
        }
        PluginUiNode::Input { key, value, .. } => {
            if !out.iter().any(|(existing, _)| existing == key) {
                out.push((key.clone(), value.clone()));
            }
        }
        _ => {}
    }
}

pub struct PluginState {
    pub plugins: Vec<PluginInfo>,
    pub sources: HashMap<String, PluginSourceInfo>,
    disabled: HashSet<String>,
    pub renders: HashMap<u64, WidgetRender>,
    /// 顶级插件页面的渲染 / 操作状态，key 为 `plugin_id:page_id`。
    pub page_renders: HashMap<String, WidgetRender>,
    /// 每个插件实例（组件或页面）的输入框状态（key 对应插件 `input` 节点的 key）。
    inputs: HashMap<PluginInstanceKey, HashMap<String, TextEdit>>,
    /// 全局单调递增的请求序号：`renders.clear()` 后也不会复用旧序号，避免迟到的旧结果写进新状态。
    next_seq: u64,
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
            page_renders: HashMap::new(),
            inputs: HashMap::new(),
            next_seq: 0,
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
        self.page_renders.clear();
        self.inputs.clear();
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
        self.page_renders.clear();
        self.inputs.clear();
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
        let Some(idx) = self
            .plugins
            .iter()
            .position(|p| p.id() == Some(plugin_id))
        else {
            return Err(format!("找不到插件 {plugin_id}"));
        };
        if self.plugins[idx].manifest.is_none() {
            return Err("插件清单无效，无法启用".into());
        }
        if on {
            self.disabled.remove(plugin_id);
        } else {
            self.disabled.insert(plugin_id.to_string());
        }
        if let Err(e) = self.save_disabled() {
            // 写配置失败时回滚内存状态，避免界面显示与实际持久化不一致。
            if on {
                self.disabled.insert(plugin_id.to_string());
            } else {
                self.disabled.remove(plugin_id);
            }
            return Err(e);
        }
        self.plugins[idx].enabled = on;
        self.renders.clear();
        self.page_renders.clear();
        self.inputs.clear();
        Ok(())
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

    pub fn enabled_pages(&self) -> Vec<(&PluginManifest, &PluginPageDef)> {
        let mut out = Vec::new();
        for info in &self.plugins {
            if !info.enabled {
                continue;
            }
            if let Some(m) = &info.manifest {
                for p in &m.pages {
                    out.push((m, p));
                }
            }
        }
        out
    }

    pub fn first_page(&self) -> Option<(String, String)> {
        self.enabled_pages()
            .into_iter()
            .next()
            .map(|(m, p)| (m.id.clone(), p.id.clone()))
    }

    pub fn enabled_page_def(
        &self,
        plugin_id: &str,
        page_id: &str,
    ) -> Option<&PluginPageDef> {
        let info = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id) && p.enabled)?;
        info.manifest.as_ref()?.page(page_id)
    }

    pub fn page_state(&self, plugin_id: &str, page_id: &str) -> Option<&WidgetRender> {
        self.page_renders.get(&page_key(plugin_id, page_id))
    }

    /// 页面无法渲染时的明确原因（插件缺失 / 禁用 / 清单错误 / 页面不存在）。
    pub fn page_blocked_reason(&self, plugin_id: &str, page_id: &str) -> Option<String> {
        let Some(info) = self.plugins.iter().find(|p| p.id() == Some(plugin_id)) else {
            return Some(format!(
                "插件 {plugin_id} 未安装或目录已移除（期望页面：{page_id}）"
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
        if manifest.page(page_id).is_none() {
            return Some(format!("插件 {} 未声明页面 {page_id}", manifest.name));
        }
        None
    }

    pub fn page_title(&self, plugin_id: &str, page_id: &str) -> String {
        self.plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id))
            .and_then(|p| p.manifest.as_ref())
            .map(|m| m.page_title(page_id))
            .unwrap_or_else(|| page_id.to_string())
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

    /// 组件清单声明的最小尺寸（与通用下限 `PLUGIN_MIN_SIZE` 取较大值）；插件缺失或组件不存在时返回 None。
    pub fn widget_min_size(&self, plugin_id: &str, widget_id: &str) -> Option<(u8, u8)> {
        let def = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id))?
            .manifest
            .as_ref()?
            .widget(widget_id)?;
        Some((
            def.min_w.max(crate::console::PLUGIN_MIN_SIZE.0),
            def.min_h.max(crate::console::PLUGIN_MIN_SIZE.1),
        ))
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

    /* ---------------- 输入框状态 ---------------- */

    /// 读取组件输入框内容（供渲染层展示）。
    pub fn input(&self, item_id: u64, key: &str) -> Option<&TextEdit> {
        self.input_for(&PluginInstanceKey::Widget(item_id), key)
    }

    /// 取得可编辑的组件输入框（`text_input` 的 `on_edit` 使用）；缺失时按默认空内容创建。
    pub fn input_edit_mut(&mut self, item_id: u64, key: &str) -> &mut TextEdit {
        self.input_edit_for(&PluginInstanceKey::Widget(item_id), key)
    }

    pub fn page_input(&self, plugin_id: &str, page_id: &str, key: &str) -> Option<&TextEdit> {
        self.input_for(&PluginInstanceKey::Page(page_key(plugin_id, page_id)), key)
    }

    pub fn page_input_edit_mut(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        key: &str,
    ) -> &mut TextEdit {
        self.input_edit_for(&PluginInstanceKey::Page(page_key(plugin_id, page_id)), key)
    }

    fn input_for(&self, instance: &PluginInstanceKey, key: &str) -> Option<&TextEdit> {
        self.inputs.get(instance)?.get(key)
    }

    fn input_edit_for(&mut self, instance: &PluginInstanceKey, key: &str) -> &mut TextEdit {
        self.inputs
            .entry(instance.clone())
            .or_default()
            .entry(key.to_string())
            .or_insert_with(|| TextEdit::new(""))
    }

    fn input_state_value(&self, instance: &PluginInstanceKey) -> Value {
        let mut map = serde_json::Map::new();
        if let Some(inputs) = self.inputs.get(instance) {
            for (key, edit) in inputs {
                map.insert(key.clone(), Value::String(edit.text.clone()));
            }
        }
        Value::Object(map)
    }

    /// 按插件 UI 树同步输入框：新输入框用节点的 `value` 初始化，已有输入框保留用户输入，
    /// 当前界面不再包含的输入框移除。
    fn sync_inputs_from_ui(&mut self, instance: &PluginInstanceKey, ui: &PluginUiNode) {
        let mut found: Vec<(String, String)> = Vec::new();
        collect_input_defs(ui, &mut found);
        let keep: HashSet<String> = found.iter().map(|(key, _)| key.clone()).collect();
        let entry = self.inputs.entry(instance.clone()).or_default();
        entry.retain(|key, _| keep.contains(key));
        for (key, value) in found {
            entry.entry(key).or_insert_with(|| TextEdit::new(value));
        }
    }

    /// 应用 action 响应里的 `state` 补丁（字符串写入 / null 清空）；只更新当前界面的输入框。
    fn apply_input_state(&mut self, instance: &PluginInstanceKey, patch: &serde_json::Map<String, Value>) {
        let Some(inputs) = self.inputs.get_mut(instance) else {
            return;
        };
        for (key, value) in patch {
            let text = match value {
                Value::String(s) => s.as_str(),
                Value::Null => "",
                _ => continue,
            };
            if let Some(edit) = inputs.get_mut(key) {
                edit.replace_text(text);
            }
        }
    }

    /* ---------------- 后台请求 ---------------- */

    pub fn forget_item(&mut self, item_id: u64) {
        self.renders.remove(&item_id);
        self.inputs.remove(&PluginInstanceKey::Widget(item_id));
    }

    pub fn retain_items(&mut self, items: &[u64]) {
        let set: HashSet<u64> = items.iter().copied().collect();
        self.renders.retain(|id, _| set.contains(id));
        self.inputs.retain(|key, _| match key {
            PluginInstanceKey::Widget(id) => set.contains(id),
            PluginInstanceKey::Page(_) => true,
        });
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
        if self
            .renders
            .get(&item_id)
            .is_some_and(|e| e.in_flight || e.pending_action.is_some())
        {
            return false;
        }
        self.next_seq = self.next_seq.saturating_add(1);
        let seq = self.next_seq;
        let entry = self
            .renders
            .entry(item_id)
            .or_insert_with(|| WidgetRender::new(refresh_secs));
        entry.refresh_secs = refresh_secs;
        entry.in_flight = true;
        entry.loading = entry.ui.is_none();
        entry.last_request = Some(now);
        entry.force_render = false;
        entry.seq = seq;
        let state = self.input_state_value(&PluginInstanceKey::Widget(item_id));
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = plugins::run_render(
                &manifest,
                &widget_id,
                &format!("w-{item_id}"),
                &state,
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
            render_due_time(entry, def.refresh_secs, now).is_some_and(|at| at <= now)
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
        if self
            .renders
            .get(&item_id)
            .is_some_and(|e| e.pending_action.is_some())
        {
            return false;
        }
        self.next_seq = self.next_seq.saturating_add(1);
        let seq = self.next_seq;
        let entry = self
            .renders
            .entry(item_id)
            .or_insert_with(|| WidgetRender::new(refresh_secs));
        // 若恰好在自动刷新中，作废旧的 render 请求，优先执行用户操作。
        entry.in_flight = false;
        entry.loading = false;
        entry.force_render = false;
        entry.pending_action = Some(action.clone());
        entry.pending_since = Some(now);
        entry.action_error = None;
        entry.seq = seq;
        let state = self.input_state_value(&PluginInstanceKey::Widget(item_id));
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
                &state,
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
                    let accepted = match self.renders.get_mut(&item_id) {
                        Some(entry) if entry.seq == seq => {
                            entry.in_flight = false;
                            entry.loading = false;
                            true
                        }
                        _ => false,
                    };
                    if !accepted {
                        continue;
                    }
                    changed = true;
                    match result {
                        Ok(ui) => {
                            self.sync_inputs_from_ui(&PluginInstanceKey::Widget(item_id), &ui);
                            if let Some(entry) = self.renders.get_mut(&item_id) {
                                entry.ui = Some(ui);
                                entry.error = None;
                            }
                        }
                        Err(e) => {
                            if let Some(entry) = self.renders.get_mut(&item_id) {
                                entry.error = Some(e);
                            }
                        }
                    }
                }
                Ok(PluginMsg::Action {
                    item_id,
                    seq,
                    result,
                }) => {
                    let accepted = match self.renders.get_mut(&item_id) {
                        Some(entry) if entry.seq == seq => {
                            entry.pending_action = None;
                            entry.pending_since = None;
                            true
                        }
                        _ => false,
                    };
                    if !accepted {
                        continue;
                    }
                    changed = true;
                    match result {
                        Ok(PluginActionResponse { toast, ui, state }) => {
                            if let Some(entry) = self.renders.get_mut(&item_id) {
                                entry.action_error = None;
                            }
                            if let Some(toast) = toast {
                                toasts.push((ToastKind::Ok, ToastIcon::Check, toast));
                            }
                            if let Some(ui) = ui {
                                self.sync_inputs_from_ui(&PluginInstanceKey::Widget(item_id), &ui);
                                if let Some(entry) = self.renders.get_mut(&item_id) {
                                    entry.ui = Some(ui);
                                    entry.error = None;
                                }
                            } else if let Some(entry) = self.renders.get_mut(&item_id) {
                                entry.force_render = true;
                            }
                            if let Some(patch) = state {
                                self.apply_input_state(&PluginInstanceKey::Widget(item_id), &patch);
                            }
                        }
                        Err(e) => {
                            if let Some(entry) = self.renders.get_mut(&item_id) {
                                entry.action_error = Some(e.clone());
                            }
                            toasts.push((
                                ToastKind::Warn,
                                ToastIcon::Info,
                                format!("插件操作失败：{e}"),
                            ));
                        }
                    }
                }
                Ok(PluginMsg::PageRender { key, seq, result }) => {
                    let accepted = match self.page_renders.get_mut(&key) {
                        Some(entry) if entry.seq == seq => {
                            entry.in_flight = false;
                            entry.loading = false;
                            true
                        }
                        _ => false,
                    };
                    if !accepted {
                        continue;
                    }
                    changed = true;
                    let instance = PluginInstanceKey::Page(key.clone());
                    match result {
                        Ok(ui) => {
                            self.sync_inputs_from_ui(&instance, &ui);
                            if let Some(entry) = self.page_renders.get_mut(&key) {
                                entry.ui = Some(ui);
                                entry.error = None;
                            }
                        }
                        Err(e) => {
                            if let Some(entry) = self.page_renders.get_mut(&key) {
                                entry.error = Some(e);
                            }
                        }
                    }
                }
                Ok(PluginMsg::PageAction { key, seq, result }) => {
                    let accepted = match self.page_renders.get_mut(&key) {
                        Some(entry) if entry.seq == seq => {
                            entry.pending_action = None;
                            entry.pending_since = None;
                            true
                        }
                        _ => false,
                    };
                    if !accepted {
                        continue;
                    }
                    changed = true;
                    let instance = PluginInstanceKey::Page(key.clone());
                    match result {
                        Ok(PluginActionResponse { toast, ui, state }) => {
                            if let Some(entry) = self.page_renders.get_mut(&key) {
                                entry.action_error = None;
                            }
                            if let Some(toast) = toast {
                                toasts.push((ToastKind::Ok, ToastIcon::Check, toast));
                            }
                            if let Some(ui) = ui {
                                self.sync_inputs_from_ui(&instance, &ui);
                                if let Some(entry) = self.page_renders.get_mut(&key) {
                                    entry.ui = Some(ui);
                                    entry.error = None;
                                }
                            } else if let Some(entry) = self.page_renders.get_mut(&key) {
                                entry.force_render = true;
                            }
                            if let Some(patch) = state {
                                self.apply_input_state(&instance, &patch);
                            }
                        }
                        Err(e) => {
                            if let Some(entry) = self.page_renders.get_mut(&key) {
                                entry.action_error = Some(e.clone());
                            }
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
            let Some(due) = render_due_time(entry, def.refresh_secs, now) else {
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
        let state = self.input_state_value(&PluginInstanceKey::Widget(item_id));
        let result = plugins::run_render(
            &manifest,
            widget_id,
            &format!("w-{item_id}"),
            &state,
            Duration::from_secs(10),
        );
        let mut entry = WidgetRender::new(refresh_secs);
        entry.loading = false;
        entry.last_request = Some(now);
        match result {
            Ok(ui) => {
                self.sync_inputs_from_ui(&PluginInstanceKey::Widget(item_id), &ui);
                entry.ui = Some(ui);
                entry.error = None;
            }
            Err(e) => {
                entry.error = Some(e);
            }
        }
        self.renders.insert(item_id, entry);
    }

    /* ---------------- 顶级插件页面 ---------------- */

    fn start_page_render_job(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        manifest: PluginManifest,
        now: f64,
    ) -> bool {
        let key = page_key(plugin_id, page_id);
        let refresh_secs = manifest
            .page(page_id)
            .map(|p| p.refresh_secs)
            .unwrap_or(0.0);
        if self
            .page_renders
            .get(&key)
            .is_some_and(|e| e.in_flight || e.pending_action.is_some())
        {
            return false;
        }
        self.next_seq = self.next_seq.saturating_add(1);
        let seq = self.next_seq;
        let entry = self
            .page_renders
            .entry(key.clone())
            .or_insert_with(|| WidgetRender::new(refresh_secs));
        entry.refresh_secs = refresh_secs;
        entry.in_flight = true;
        entry.loading = entry.ui.is_none();
        entry.last_request = Some(now);
        entry.force_render = false;
        entry.seq = seq;
        let instance = PluginInstanceKey::Page(key.clone());
        let state = self.input_state_value(&instance);
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let page_id_owned = page_id.to_string();
        thread::spawn(move || {
            let result = plugins::run_page_render(
                &manifest,
                &page_id_owned,
                &state,
                Duration::from_secs(10),
            );
            let _ = tx.send(PluginMsg::PageRender { key, seq, result });
            if let Some(wake) = wake {
                wake();
            }
        });
        true
    }

    pub fn page_ensure_render(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        now: f64,
        allowed: bool,
    ) -> bool {
        if !allowed || self.page_blocked_reason(plugin_id, page_id).is_some() {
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
        let Some(def) = manifest.page(page_id).cloned() else {
            return false;
        };
        let key = page_key(plugin_id, page_id);
        let due = {
            let entry = self
                .page_renders
                .entry(key)
                .or_insert_with(|| WidgetRender::new(def.refresh_secs));
            entry.refresh_secs = def.refresh_secs;
            render_due_time(entry, def.refresh_secs, now).is_some_and(|at| at <= now)
        };
        if !due {
            return false;
        }
        self.start_page_render_job(plugin_id, page_id, manifest, now)
    }

    pub fn page_force_render(&mut self, plugin_id: &str, page_id: &str, now: f64) -> bool {
        if self.page_blocked_reason(plugin_id, page_id).is_some() {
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
            .page(page_id)
            .map(|p| p.refresh_secs)
            .unwrap_or(0.0);
        let key = page_key(plugin_id, page_id);
        {
            let entry = self
                .page_renders
                .entry(key)
                .or_insert_with(|| WidgetRender::new(refresh_secs));
            if entry.in_flight || entry.pending_action.is_some() {
                return false;
            }
            entry.error = None;
            entry.action_error = None;
        }
        self.start_page_render_job(plugin_id, page_id, manifest, now)
    }

    pub fn page_start_action(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        action: String,
        args: Value,
        now: f64,
    ) -> bool {
        if self.page_blocked_reason(plugin_id, page_id).is_some() {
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
            .page(page_id)
            .map(|p| p.refresh_secs)
            .unwrap_or(0.0);
        let key = page_key(plugin_id, page_id);
        if self
            .page_renders
            .get(&key)
            .is_some_and(|e| e.pending_action.is_some())
        {
            return false;
        }
        self.next_seq = self.next_seq.saturating_add(1);
        let seq = self.next_seq;
        let entry = self
            .page_renders
            .entry(key.clone())
            .or_insert_with(|| WidgetRender::new(refresh_secs));
        entry.in_flight = false;
        entry.loading = false;
        entry.force_render = false;
        entry.pending_action = Some(action.clone());
        entry.pending_since = Some(now);
        entry.action_error = None;
        entry.seq = seq;
        let state = self.input_state_value(&PluginInstanceKey::Page(key.clone()));
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let page_id_owned = page_id.to_string();
        thread::spawn(move || {
            let result = plugins::run_page_action(
                &manifest,
                &page_id_owned,
                &action,
                &args,
                &state,
                Duration::from_secs(30),
            );
            let _ = tx.send(PluginMsg::PageAction { key, seq, result });
            if let Some(wake) = wake {
                wake();
            }
        });
        true
    }

    pub fn page_next_wake(&self, plugin_id: &str, page_id: &str, now: f64, visible: bool) -> Option<f64> {
        if !visible || self.page_blocked_reason(plugin_id, page_id).is_some() {
            return None;
        }
        let def = self.enabled_page_def(plugin_id, page_id)?;
        let Some(entry) = self.page_renders.get(&page_key(plugin_id, page_id)) else {
            return Some(0.0);
        };
        if entry.pending_action.is_some() {
            return entry
                .pending_since
                .map(|since| (since + 0.18 - now).max(0.0))
                .filter(|delay| *delay > 0.0);
        }
        let due = render_due_time(entry, def.refresh_secs, now)?;
        Some((due - now).max(0.0))
    }

    /// 页面 action 是否已经慢到需要显示「正在执行」提示（避免快速操作闪烁）。
    pub fn page_pending_visible(&self, plugin_id: &str, page_id: &str, now: f64) -> bool {
        let Some(entry) = self.page_renders.get(&page_key(plugin_id, page_id)) else {
            return false;
        };
        entry.pending_action.is_some()
            && entry.pending_since.is_some_and(|since| now - since >= 0.18)
    }

    /// 无头场景 / 诊断用：同步渲染插件页面。
    pub fn prime_page_render_blocking(&mut self, plugin_id: &str, page_id: &str, now: f64) {
        if self.page_blocked_reason(plugin_id, page_id).is_some() {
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
            .page(page_id)
            .map(|p| p.refresh_secs)
            .unwrap_or(0.0);
        let key = page_key(plugin_id, page_id);
        let instance = PluginInstanceKey::Page(key.clone());
        let state = self.input_state_value(&instance);
        let result = plugins::run_page_render(&manifest, page_id, &state, Duration::from_secs(10));
        let mut entry = WidgetRender::new(refresh_secs);
        entry.loading = false;
        entry.last_request = Some(now);
        match result {
            Ok(ui) => {
                self.sync_inputs_from_ui(&instance, &ui);
                entry.ui = Some(ui);
                entry.error = None;
            }
            Err(e) => {
                entry.error = Some(e);
            }
        }
        self.page_renders.insert(key, entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use appdock_core::plugins::{PluginAlign, PluginLayout, PluginSurface};

    fn settled_entry(ui: bool, error: Option<&str>, last: f64, refresh: f64) -> WidgetRender {
        let mut entry = WidgetRender::new(refresh);
        entry.loading = false;
        entry.last_request = Some(last);
        entry.error = error.map(str::to_string);
        if ui {
            entry.ui = Some(PluginUiNode::Spacer);
        }
        entry
    }

    #[test]
    fn plugin_inputs_sync_and_apply_state_patch() {
        let mut state = PluginState::load();
        let ui = PluginUiNode::Col(PluginLayout {
            gap: 6.0,
            align: PluginAlign::Stretch,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            scroll: false,
            surface: PluginSurface::None,
            children: vec![PluginUiNode::Input {
                key: "commitMessage".into(),
                value: "draft".into(),
                placeholder: "提交信息".into(),
                label: "提交信息".into(),
                multiline: true,
                submit_action: Some("commit".into()),
                submit_args: json!({}),
                grow: false,
            }],
        });
        let widget = PluginInstanceKey::Widget(7);
        state.sync_inputs_from_ui(&widget, &ui);
        assert_eq!(state.input(7, "commitMessage").unwrap().text, "draft");
        state
            .input_edit_mut(7, "commitMessage")
            .replace_text("hello");
        // 重新渲染同步 UI 时保留用户已输入内容。
        state.sync_inputs_from_ui(&widget, &ui);
        assert_eq!(state.input(7, "commitMessage").unwrap().text, "hello");
        let mut patch = serde_json::Map::new();
        patch.insert("commitMessage".into(), json!(""));
        state.apply_input_state(&widget, &patch);
        assert_eq!(state.input(7, "commitMessage").unwrap().text, "");
        assert_eq!(state.input_state_value(&widget), json!({"commitMessage": ""}));
    }

    fn input_ui(key: &str) -> PluginUiNode {
        PluginUiNode::Col(PluginLayout {
            gap: 6.0,
            align: PluginAlign::Stretch,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            scroll: false,
            surface: PluginSurface::None,
            children: vec![PluginUiNode::Input {
                key: key.into(),
                value: String::new(),
                placeholder: String::new(),
                label: String::new(),
                multiline: false,
                submit_action: None,
                submit_args: json!({}),
                grow: false,
            }],
        })
    }

    #[test]
    fn action_message_updates_ui_state_and_clears_pending() {
        let mut state = PluginState::load();
        let widget = PluginInstanceKey::Widget(7);
        state.sync_inputs_from_ui(&widget, &input_ui("commitMessage"));
        state
            .input_edit_mut(7, "commitMessage")
            .replace_text("draft commit");
        let mut entry = WidgetRender::new(0.0);
        entry.pending_action = Some("commit".into());
        entry.seq = 3;
        state.renders.insert(7, entry);
        let mut patch = serde_json::Map::new();
        patch.insert("commitMessage".into(), json!(""));
        let _ = state.tx.send(PluginMsg::Action {
            item_id: 7,
            seq: 3,
            result: Ok(PluginActionResponse {
                toast: Some("已提交".into()),
                ui: Some(input_ui("commitMessage")),
                state: Some(patch),
            }),
        });
        let (changed, toasts) = state.poll_messages();
        assert!(changed);
        assert_eq!(toasts.len(), 1);
        let render = state.renders.get(&7).unwrap();
        assert!(render.pending_action.is_none());
        assert!(render.ui.is_some());
        assert_eq!(state.input(7, "commitMessage").unwrap().text, "");

        // 过期序号的响应不得覆盖新状态。
        let _ = state.tx.send(PluginMsg::Action {
            item_id: 7,
            seq: 2,
            result: Ok(PluginActionResponse {
                toast: Some("过期".into()),
                ui: None,
                state: None,
            }),
        });
        let (changed, toasts) = state.poll_messages();
        assert!(!changed);
        assert!(toasts.is_empty());
    }

    #[test]
    fn page_action_message_updates_ui_state_and_clears_pending() {
        let mut state = PluginState::load();
        let key = page_key("git.projects", "git");
        let instance = PluginInstanceKey::Page(key.clone());
        state.sync_inputs_from_ui(&instance, &input_ui("commitMessage"));
        state
            .page_input_edit_mut("git.projects", "git", "commitMessage")
            .replace_text("draft commit");
        let mut entry = WidgetRender::new(15.0);
        entry.pending_action = Some("commit".into());
        entry.seq = 5;
        state.page_renders.insert(key.clone(), entry);
        let mut patch = serde_json::Map::new();
        patch.insert("commitMessage".into(), json!(""));
        let _ = state.tx.send(PluginMsg::PageAction {
            key: key.clone(),
            seq: 5,
            result: Ok(PluginActionResponse {
                toast: Some("已提交".into()),
                ui: Some(input_ui("commitMessage")),
                state: Some(patch),
            }),
        });
        let (changed, toasts) = state.poll_messages();
        assert!(changed);
        assert_eq!(toasts.len(), 1);
        let render = state.page_state("git.projects", "git").unwrap();
        assert!(render.pending_action.is_none());
        assert!(render.ui.is_some());
        assert_eq!(
            state
                .page_input("git.projects", "git", "commitMessage")
                .unwrap()
                .text,
            ""
        );
        // 过期页面响应被忽略。
        let _ = state.tx.send(PluginMsg::PageRender {
            key,
            seq: 4,
            result: Ok(input_ui("commitMessage")),
        });
        let (changed, toasts) = state.poll_messages();
        assert!(!changed);
        assert!(toasts.is_empty());
    }

    #[test]
    fn failed_initial_render_does_not_request_immediate_wake() {
        let mut entry = settled_entry(false, Some("boom"), 10.0, 0.0);
        // ui 为空 + 错误 + refreshSecs=0：不自动重试，也不应返回当前时间导致空转
        assert_eq!(render_due_time(&entry, 0.0, 10.0), None);
        assert_eq!(render_due_time(&entry, 0.0, 999.0), None);
        // refreshSecs>0：按 max(refreshSecs, 6) 退避
        assert_eq!(render_due_time(&entry, 5.0, 10.0), Some(16.0));
        assert_eq!(render_due_time(&entry, 5.0, 20.0), Some(20.0));
        // 进行中不调度
        entry.in_flight = true;
        assert_eq!(render_due_time(&entry, 5.0, 10.0), None);
    }

    #[test]
    fn due_time_matches_manual_force_and_periodic_refresh() {
        let mut entry = settled_entry(true, None, 10.0, 5.0);
        assert_eq!(render_due_time(&entry, 5.0, 10.0), Some(15.0));
        assert_eq!(render_due_time(&entry, 5.0, 20.0), Some(20.0));
        entry.force_render = true;
        assert_eq!(render_due_time(&entry, 5.0, 12.0), Some(12.0));
        let initial = WidgetRender::new(0.0);
        assert_eq!(render_due_time(&initial, 0.0, 7.0), Some(7.0));
    }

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
