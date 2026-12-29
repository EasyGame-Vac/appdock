//! 插件宿主状态：发现插件、启停配置、后台 render / action 调用与组件渲染缓存。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use appdock_core::github::{self, GitHubSource, IndexEntry};
use appdock_core::plugins::{
    self, HostContext, PluginActionResponse, PluginManifest, PluginMcpToolDef, PluginMenu,
    PluginMessage, PluginPageDef, PluginRenderResponse, PluginTaskEvent, PluginTaskOutcome,
    PluginTaskSpec, PluginThemeDef, PluginUiNode, PluginWidgetDef,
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

pub(crate) fn page_key(plugin_id: &str, page_id: &str) -> String {
    format!("{plugin_id}:{page_id}")
}

/// 在声明式 UI 树中查找并翻转指定 key 的 checkbox（用于宿主乐观勾选）。
fn toggle_checkbox_node(node: &mut PluginUiNode, key: &str) -> bool {
    match node {
        PluginUiNode::Checkbox {
            key: node_key,
            checked,
            ..
        } if node_key == key => {
            *checked = !*checked;
            true
        }
        PluginUiNode::Col(layout) | PluginUiNode::Row(layout) => layout
            .children
            .iter_mut()
            .any(|child| toggle_checkbox_node(child, key)),
        PluginUiNode::Dialog(dialog) => dialog
            .children
            .iter_mut()
            .any(|child| toggle_checkbox_node(child, key)),
        PluginUiNode::Split(split) => split
            .children
            .iter_mut()
            .any(|child| toggle_checkbox_node(child, key)),
        _ => false,
    }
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
    /// 顶级插件页面由 render/action 返回的顶栏工具栏（仅页面使用）。
    pub topbar: Option<PluginUiNode>,
    /// 顶级插件页面顶栏菜单（仅页面使用，例如 文件 / 编辑 / 视图 / 仓库 / 分支 / 帮助）。
    pub menus: Vec<PluginMenu>,
    pub loading: bool,
    pub error: Option<String>,
    pub action_error: Option<String>,
    pub pending_action: Option<String>,
    /// 后台 action（如输入防抖自动保存）：不显示 pending 提示、不禁用输入与按钮。
    pub pending_background: bool,
    /// 当前 action 开始的时间点（用于延迟显示“正在执行”提示，避免快速操作闪烁）。
    pub pending_since: Option<f64>,
    /// 宿主对 checkbox 做乐观翻转前的 UI 快照；action 失败时回滚，成功/刷新后丢弃。
    optimistic_ui: Option<PluginUiNode>,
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
            topbar: None,
            menus: Vec::new(),
            loading: true,
            error: None,
            action_error: None,
            pending_action: None,
            pending_background: false,
            pending_since: None,
            optimistic_ui: None,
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

/// 插件向活动中心上报的事件（由 AppState::poll_plugins 消费并写入 ActivityState）。
#[derive(Clone, Debug)]
pub enum PluginActivityEvent {
    Messages {
        plugin_id: String,
        plugin_name: String,
        item_id: Option<u64>,
        page_id: Option<String>,
        messages: Vec<PluginMessage>,
    },
    TaskStarted {
        task_id: String,
        plugin_id: String,
        plugin_name: String,
        title: String,
        subtitle: String,
        cancelable: bool,
    },
    TaskProgress {
        task_id: String,
        progress: Option<f32>,
        message: Option<String>,
    },
    TaskLog {
        task_id: String,
        line: String,
    },
    TaskFinished {
        task_id: String,
        result: Result<PluginTaskOutcome, String>,
        cancelled: bool,
    },
    PreinstallFinished {
        plugin_id: String,
        plugin_name: String,
        error: Option<String>,
    },
    /// 插件 action 失败：页面/组件内联展示错误，同时由宿主写入活动中心完整详情。
    ActionFailed {
        plugin_id: String,
        plugin_name: String,
        action: String,
        error: String,
    },
}

#[derive(Clone, Debug)]
struct WidgetContext {
    plugin_id: String,
    plugin_name: String,
    widget_id: String,
    item_id: u64,
}

#[derive(Clone, Debug)]
struct PageContext {
    plugin_id: String,
    plugin_name: String,
    page_id: String,
}

enum PluginMsg {
    Render {
        item_id: u64,
        seq: u64,
        result: Result<PluginRenderResponse, String>,
    },
    Action {
        item_id: u64,
        seq: u64,
        action: String,
        result: Result<PluginActionResponse, String>,
    },
    PageRender {
        key: String,
        seq: u64,
        result: Result<PluginRenderResponse, String>,
    },
    PageAction {
        key: String,
        seq: u64,
        action: String,
        result: Result<PluginActionResponse, String>,
    },
    TaskProgress {
        task_id: String,
        progress: Option<f32>,
        message: Option<String>,
    },
    TaskLog {
        task_id: String,
        line: String,
    },
    TaskFinished {
        task_id: String,
        result: Result<PluginTaskOutcome, String>,
        cancelled: bool,
    },
    PreinstallResult {
        plugin_id: String,
        source: GitHubSource,
        result: Result<PluginManifest, String>,
    },
}

fn collect_input_defs(node: &PluginUiNode, out: &mut Vec<(String, String, bool, bool)>) {
    match node {
        PluginUiNode::Col(layout) | PluginUiNode::Row(layout) => {
            for child in &layout.children {
                collect_input_defs(child, out);
            }
        }
        PluginUiNode::Dialog(dialog) => {
            for child in &dialog.children {
                collect_input_defs(child, out);
            }
        }
        PluginUiNode::Split(split) => {
            for child in &split.children {
                collect_input_defs(child, out);
            }
        }
        PluginUiNode::Input {
            key,
            value,
            multiline,
            markdown,
            ..
        } => {
            if !out.iter().any(|(existing, _, _, _)| existing == key) {
                out.push((key.clone(), value.clone(), *multiline, *markdown));
            }
        }
        _ => {}
    }
}

fn sanitize_mcp_ident(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// 插件 MCP 工具在宿主本地 MCP Server 中的暴露名（统一 `appdock_` 前缀，符合助手工具允许列表）。
pub fn mcp_tool_host_name(plugin_id: &str, tool_name: &str) -> String {
    format!(
        "appdock_plugin_{}_{}",
        sanitize_mcp_ident(plugin_id),
        sanitize_mcp_ident(tool_name)
    )
}

/// 读取当前已禁用插件 ID（权限总览面板用）。
pub fn load_disabled_plugin_ids() -> HashSet<String> {
    load_disabled()
}

/// 供 MCP HTTP 线程在 `tools/list` 时动态读取当前磁盘上已启用插件声明的工具。
/// 与 `PluginState` 的启用状态使用同一份 `plugins.ini`，避免跨线程共享可变宿主状态。
pub fn runtime_mcp_tool_values() -> Vec<Value> {
    let disabled = load_disabled();
    let mut out = Vec::new();
    for entry in plugins::discover_plugins() {
        let Some(manifest) = entry.manifest else {
            continue;
        };
        if disabled.contains(&manifest.id) {
            continue;
        }
        for tool in &manifest.mcp_tools {
            let description = if tool.description.is_empty() {
                format!("插件「{}」工具：{}", manifest.name, tool.title)
            } else {
                format!("插件「{}」：{}", manifest.name, tool.description)
            };
            out.push(json!({
                "name": mcp_tool_host_name(&manifest.id, &tool.name),
                "description": description,
                "inputSchema": tool.input_schema,
                "annotations": {
                    "readOnlyHint": tool.read_only,
                    "destructiveHint": tool.destructive,
                    "openWorldHint": false
                }
            }));
        }
    }
    out
}

pub struct PluginState {
    pub plugins: Vec<PluginInfo>,
    pub sources: HashMap<String, PluginSourceInfo>,
    disabled: HashSet<String>,
    /// 通过本地来源安装的插件 ID（与 GitHub 来源记录区分，避免来源补全后误判为可检查更新）。
    local_installed: HashSet<String>,
    /// 预安装列表是否已在本进程启动过，避免重复触发后台安装。
    preinstall_started: bool,
    /// 正在后台预安装的插件 ID（用于默认桌面组件显示准备中而非缺失错误）。
    preinstall_pending: HashSet<String>,
    /// 是否已在后台预热全部已启用插件页，避免首次进入页面等待渲染。
    pages_prefetched: bool,
    pub renders: HashMap<u64, WidgetRender>,
    /// 顶级插件页面的渲染 / 操作状态，key 为 `plugin_id:page_id`。
    pub page_renders: HashMap<String, WidgetRender>,
    /// 每个插件实例（组件或页面）的输入框状态（key 对应插件 `input` 节点的 key）。
    inputs: HashMap<PluginInstanceKey, HashMap<String, TextEdit>>,
    /// 全局单调递增的请求序号：`renders.clear()` 后也不会复用旧序号，避免迟到的旧结果写进新状态。
    next_seq: u64,
    next_task_id: u64,
    widget_context: HashMap<u64, WidgetContext>,
    page_context: HashMap<String, PageContext>,
    /// 输入框防抖变更 action：`(实例, 输入 key)` -> 待触发的后台 action。
    pending_input_changes: HashMap<(PluginInstanceKey, String), PendingInputChange>,
    task_cancels: HashMap<String, Arc<AtomicBool>>,
    /// 每个运行中任务所属插件 ID：停用/卸载插件时只取消该插件自己的任务。
    task_owners: HashMap<String, String>,
    task_handles: HashMap<String, thread::JoinHandle<()>>,
    pending_activity: Vec<PluginActivityEvent>,
    tx: Sender<PluginMsg>,
    rx: Receiver<PluginMsg>,
    waker: Option<Waker>,
}

#[derive(Clone, Debug)]
struct PendingInputChange {
    action: String,
    args: Value,
    due: f64,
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

fn local_installed_config_path() -> PathBuf {
    crate::config_dir().join("plugin-local-installed.json")
}

fn load_local_installed() -> HashSet<String> {
    let path = local_installed_config_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return HashSet::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return HashSet::new();
    };
    value
        .get("plugins")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn save_local_installed(ids: &HashSet<String>) -> Result<(), String> {
    let dir = crate::config_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("无法创建配置目录 {}：{e}", dir.display()))?;
    let mut sorted: Vec<&String> = ids.iter().collect();
    sorted.sort();
    let text = serde_json::to_string_pretty(&json!({
        "schemaVersion": 1,
        "plugins": sorted,
    }))
    .map_err(|e| format!("序列化本地安装记录失败：{e}"))?;
    std::fs::write(local_installed_config_path(), text)
        .map_err(|e| format!("无法写入本地安装记录：{e}"))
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

fn preinstalled_config_path() -> PathBuf {
    crate::config_dir().join("plugin-preinstalled.json")
}

fn load_preinstalled_ids() -> Result<HashSet<String>, String> {
    let path = preinstalled_config_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashSet::new()),
        Err(e) => return Err(format!("读取 {} 失败：{e}", path.display())),
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{} 不是合法 JSON：{e}", path.display()))?;
    let arr = value
        .get("plugins")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{} 缺少 plugins 数组", path.display()))?;
    let mut out = HashSet::new();
    for item in arr {
        if let Some(id) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            out.insert(id.to_string());
        }
    }
    Ok(out)
}

fn save_preinstalled_ids(ids: &HashSet<String>) -> Result<(), String> {
    let dir = crate::config_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("无法创建配置目录 {}：{e}", dir.display()))?;
    let mut sorted: Vec<&String> = ids.iter().collect();
    sorted.sort();
    let text = serde_json::to_string_pretty(&json!({
        "schemaVersion": 1,
        "plugins": sorted,
    }))
    .map_err(|e| format!("序列化预安装插件记录失败：{e}"))?;
    let path = preinstalled_config_path();
    std::fs::write(&path, text).map_err(|e| format!("无法写入 {}：{e}", path.display()))
}

fn mark_preinstalled(plugin_id: &str) -> Result<(), String> {
    let mut ids = load_preinstalled_ids()?;
    if ids.insert(plugin_id.to_string()) {
        save_preinstalled_ids(&ids)?;
    }
    Ok(())
}

fn install_preinstall_entry(def: &plugins::PreinstallPlugin) -> Result<PluginManifest, String> {
    let manifest = github::fetch_github_manifest(&def.source)
        .map_err(|e| format!("获取预安装插件 {} 清单失败：{e}", def.id))?;
    if manifest.id != def.id {
        return Err(format!(
            "预安装来源 plugin.json 的 id 为 {}，与列表中的 {} 不一致",
            manifest.id, def.id
        ));
    }
    github::install_github_plugin(
        &def.source,
        &PluginState::plugins_dir(),
        Some(&manifest),
    )
    .map_err(|e| format!("安装预安装插件 {} 失败：{e}", def.id))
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
            local_installed: load_local_installed(),
            preinstall_started: false,
            preinstall_pending: HashSet::new(),
            pages_prefetched: false,
            renders: HashMap::new(),
            page_renders: HashMap::new(),
            inputs: HashMap::new(),
            next_seq: 0,
            next_task_id: (crate::activity::now_secs() * 1000.0) as u64,
            widget_context: HashMap::new(),
            page_context: HashMap::new(),
            pending_input_changes: HashMap::new(),
            task_cancels: HashMap::new(),
            task_owners: HashMap::new(),
            task_handles: HashMap::new(),
            pending_activity: Vec::new(),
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

    /// 按内置 `preinstall-plugins.json` 列表在后台从 GitHub 安装尚未安装的官方插件。
    /// 已安装、已禁用或已记录过的插件不会重复安装；失败会通过活动中心与 Toast 暴露。
    pub fn start_preinstall_plugins(&mut self) -> Result<(), String> {
        if self.preinstall_started {
            return Ok(());
        }
        self.preinstall_started = true;
        let defs = plugins::preinstall_plugins()?;
        let mut done = load_preinstalled_ids()?;
        let existing: HashSet<String> = self
            .plugins
            .iter()
            .filter_map(|info| info.id().map(str::to_string))
            .collect();
        let mut pending = Vec::new();
        let mut mark_done_changed = false;
        for def in defs {
            if done.contains(&def.id) {
                continue;
            }
            if existing.contains(&def.id) {
                done.insert(def.id);
                mark_done_changed = true;
            } else {
                pending.push(def);
            }
        }
        if mark_done_changed {
            save_preinstalled_ids(&done)?;
        }
        if pending.is_empty() {
            return Ok(());
        }
        for def in &pending {
            self.preinstall_pending.insert(def.id.clone());
        }
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            for def in pending {
                let result = match install_preinstall_entry(&def) {
                    Ok(manifest) => match mark_preinstalled(&def.id) {
                        Ok(()) => Ok(manifest),
                        Err(e) => Err(format!(
                            "{} 已安装，但记录预安装状态失败：{e}",
                            def.id
                        )),
                    },
                    Err(e) => Err(e),
                };
                let _ = tx.send(PluginMsg::PreinstallResult {
                    plugin_id: def.id,
                    source: def.source,
                    result,
                });
                if let Some(wake) = &wake {
                    wake();
                }
            }
        });
        Ok(())
    }

    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    /// 该插件是否仍在后台预安装中。
    pub fn preinstall_pending(&self, plugin_id: &str) -> bool {
        self.preinstall_pending.contains(plugin_id)
    }

    pub fn drain_activity_events(&mut self) -> Vec<PluginActivityEvent> {
        std::mem::take(&mut self.pending_activity)
    }

    /// 取消正在运行的外部插件任务进程（协作式 kill）。
    pub fn cancel_task(&mut self, task_id: &str) -> bool {
        let Some(flag) = self.task_cancels.get(task_id) else {
            return false;
        };
        flag.store(true, Ordering::Relaxed);
        true
    }

    pub fn cancel_all_tasks(&mut self) {
        for flag in self.task_cancels.values() {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// 应用退出前取消任务并短暂等待子进程被 kill，避免遗留长期运行的外部进程。
    pub fn shutdown_tasks(&mut self) {
        self.cancel_all_tasks();
        let deadline = std::time::Instant::now() + Duration::from_millis(800);
        while std::time::Instant::now() < deadline
            && !self.task_handles.values().all(thread::JoinHandle::is_finished)
        {
            thread::sleep(Duration::from_millis(8));
        }
        for (_, handle) in self.task_handles.drain() {
            if handle.is_finished() {
                let _ = handle.join();
            }
        }
    }

    fn cancel_plugin_tasks(&mut self, plugin_id: &str) {
        for (task_id, owner) in &self.task_owners {
            if owner == plugin_id
                && let Some(flag) = self.task_cancels.get(task_id)
            {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }

    /// 重新扫描后，取消属于已消失或已禁用插件的任务。
    fn cancel_orphan_tasks(&mut self) {
        let enabled: HashSet<String> = self
            .plugins
            .iter()
            .filter(|p| p.enabled)
            .filter_map(|p| p.id().map(str::to_string))
            .collect();
        for (task_id, owner) in &self.task_owners {
            if !enabled.contains(owner)
                && let Some(flag) = self.task_cancels.get(task_id)
            {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }

    fn push_context_messages(
        &mut self,
        widget: Option<&WidgetContext>,
        page: Option<&PageContext>,
        messages: Vec<PluginMessage>,
    ) {
        if messages.is_empty() {
            return;
        }
        if let Some(ctx) = widget {
            self.pending_activity.push(PluginActivityEvent::Messages {
                plugin_id: ctx.plugin_id.clone(),
                plugin_name: ctx.plugin_name.clone(),
                item_id: Some(ctx.item_id),
                page_id: None,
                messages,
            });
        } else if let Some(ctx) = page {
            self.pending_activity.push(PluginActivityEvent::Messages {
                plugin_id: ctx.plugin_id.clone(),
                plugin_name: ctx.plugin_name.clone(),
                item_id: None,
                page_id: Some(ctx.page_id.clone()),
                messages,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_plugin_task(
        &mut self,
        manifest: PluginManifest,
        plugin_name: String,
        item_id: Option<u64>,
        widget_id: Option<String>,
        page_id: Option<String>,
        spec: PluginTaskSpec,
        state: Value,
    ) -> String {
        self.next_task_id = self.next_task_id.saturating_add(1);
        let task_id = format!("plugin-task-{}", self.next_task_id);
        let cancel = Arc::new(AtomicBool::new(false));
        self.task_cancels.insert(task_id.clone(), cancel.clone());
        self.task_owners
            .insert(task_id.clone(), manifest.id.clone());
        self.pending_activity.push(PluginActivityEvent::TaskStarted {
            task_id: task_id.clone(),
            plugin_id: manifest.id.clone(),
            plugin_name,
            title: spec.title.clone(),
            subtitle: spec.subtitle.clone(),
            cancelable: spec.cancelable,
        });
        let instance_id = item_id.map(|id| format!("w-{id}"));
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let task_id_thread = task_id.clone();
        let host_context = HostContext::current(crate::theme::is_dark());
        let handle = thread::spawn(move || {
            let tx_emit = tx.clone();
            let wake_emit = wake.clone();
            let tid_emit = task_id_thread.clone();
            let mut emit = |event: PluginTaskEvent| {
                let msg = match event {
                    PluginTaskEvent::Progress { progress, message } => PluginMsg::TaskProgress {
                        task_id: tid_emit.clone(),
                        progress,
                        message,
                    },
                    PluginTaskEvent::Log(line) => PluginMsg::TaskLog {
                        task_id: tid_emit.clone(),
                        line,
                    },
                };
                let _ = tx_emit.send(msg);
                if let Some(wake) = &wake_emit {
                    wake();
                }
            };
            let result = plugins::run_task(
                &manifest,
                &task_id_thread,
                widget_id.as_deref(),
                page_id.as_deref(),
                instance_id.as_deref(),
                &spec.action,
                &spec.args,
                &state,
                &host_context,
                cancel.clone(),
                Duration::from_secs(600),
                &mut emit,
            );
            let cancelled = cancel.load(Ordering::Relaxed);
            let _ = tx.send(PluginMsg::TaskFinished {
                task_id: task_id_thread,
                result,
                cancelled,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
        self.task_handles.insert(task_id.clone(), handle);
        task_id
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

    /// 按内置预安装列表为已安装但缺少来源记录的官方插件补全 `plugin-sources.json`。
    pub fn repair_sources_from_preinstall(&mut self) -> Result<bool, String> {
        let defs = plugins::preinstall_plugins()?;
        let mut changed = false;
        for def in defs {
            if self.sources.contains_key(&def.id) || self.local_installed.contains(&def.id) {
                continue;
            }
            let Some(info) = self.plugins.iter().find(|p| p.id() == Some(def.id.as_str())) else {
                continue;
            };
            let Some(manifest) = &info.manifest else {
                continue;
            };
            self.sources.insert(
                def.id.clone(),
                PluginSourceInfo {
                    repo: def.source.repo_label(),
                    ref_: def.source.ref_.clone(),
                    subdir: def.source.subdir.clone(),
                    installed_version: manifest.version.clone(),
                },
            );
            changed = true;
        }
        if changed {
            self.save_sources()?;
        }
        Ok(changed)
    }

    /// 用官方目录条目为已安装但缺少来源记录的插件补全 `plugin-sources.json`。
    pub fn repair_sources_from_entries(
        &mut self,
        entries: &[IndexEntry],
    ) -> Result<bool, String> {
        let mut changed = false;
        for entry in entries {
            if self.sources.contains_key(&entry.id) || self.local_installed.contains(&entry.id) {
                continue;
            }
            let Some(info) = self.plugins.iter().find(|p| p.id() == Some(entry.id.as_str())) else {
                continue;
            };
            let Some(manifest) = &info.manifest else {
                continue;
            };
            self.sources.insert(
                entry.id.clone(),
                PluginSourceInfo {
                    repo: entry.source.repo_label(),
                    ref_: entry.source.ref_.clone(),
                    subdir: entry.source.subdir.clone(),
                    installed_version: manifest.version.clone(),
                },
            );
            changed = true;
        }
        if changed {
            self.save_sources()?;
        }
        Ok(changed)
    }

    pub fn is_locally_installed(&self, plugin_id: &str) -> bool {
        self.local_installed.contains(plugin_id)
    }

    /// 记录插件从本地来源安装：清除 GitHub 来源并记录本地安装标记。
    pub fn mark_local_installed(&mut self, plugin_id: &str) -> Result<(), String> {
        let source_changed = self.sources.remove(plugin_id).is_some();
        if source_changed {
            self.save_sources()?;
        }
        if self.local_installed.insert(plugin_id.to_string()) {
            save_local_installed(&self.local_installed)?;
        }
        Ok(())
    }

    pub fn record_source(
        &mut self,
        plugin_id: &str,
        source: &GitHubSource,
        manifest: &PluginManifest,
    ) -> Result<(), String> {
        if self.local_installed.remove(plugin_id) {
            save_local_installed(&self.local_installed)?;
        }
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
        if self.local_installed.remove(plugin_id) {
            let _ = save_local_installed(&self.local_installed);
        }
        let _ = self.save_disabled();
        self.cancel_plugin_tasks(plugin_id);
        self.renders.clear();
        self.page_renders.clear();
        self.inputs.clear();
        self.widget_context.clear();
        self.page_context.clear();
        self.pending_input_changes.clear();
        crate::i18n::reload_external();
        Ok(())
    }

    /// 默认插件目录（供设置界面展示与打开）。
    pub fn plugins_dir() -> PathBuf {
        plugins::default_plugins_dir()
    }

    /// 重新扫描插件目录；不改变已保存的启用/禁用配置。
    pub fn reload(&mut self) {
        self.discover();
        self.cancel_orphan_tasks();
        self.renders.clear();
        self.page_renders.clear();
        self.inputs.clear();
        self.widget_context.clear();
        self.page_context.clear();
        self.pending_input_changes.clear();
        crate::i18n::reload_external();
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
        if !on {
            self.cancel_plugin_tasks(plugin_id);
        }
        self.renders.clear();
        self.page_renders.clear();
        self.inputs.clear();
        self.widget_context.clear();
        self.page_context.clear();
        self.pending_input_changes.clear();
        Ok(())
    }

    /// 已启用插件声明的 MCP 工具（本地内存状态，供工具调用路由）。
    pub fn enabled_mcp_tools(&self) -> Vec<(&PluginManifest, &PluginMcpToolDef)> {
        let mut out = Vec::new();
        for info in &self.plugins {
            if !info.enabled {
                continue;
            }
            if let Some(m) = &info.manifest {
                for t in &m.mcp_tools {
                    out.push((m, t));
                }
            }
        }
        out
    }

    pub fn mcp_tool_target(&self, host_name: &str) -> Option<(String, String)> {
        self.enabled_mcp_tools().into_iter().find_map(|(m, t)| {
            (mcp_tool_host_name(&m.id, &t.name) == host_name)
                .then_some((m.id.clone(), t.name.clone()))
        })
    }

    /// 在当前已启用插件中校验并同步执行一个 MCP 工具；失败返回明确错误。
    pub fn call_mcp_tool(
        &self,
        plugin_id: &str,
        tool: &str,
        args: &Value,
    ) -> Result<Value, String> {
        let info = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id))
            .ok_or_else(|| format!("找不到插件：{plugin_id}"))?;
        if !info.enabled {
            return Err(format!("插件 {plugin_id} 已禁用，无法调用其 MCP 工具"));
        }
        let manifest = info
            .manifest
            .clone()
            .ok_or_else(|| format!("插件 {plugin_id} 清单无效"))?;
        if !manifest.mcp_tools.iter().any(|t| t.name == tool) {
            return Err(format!("插件 {plugin_id} 未声明 MCP 工具：{tool}"));
        }
        if !args.is_null() && !args.is_object() {
            return Err("MCP 工具参数必须是 JSON 对象".into());
        }
        let args = if args.is_null() { json!({}) } else { args.clone() };
        plugins::run_mcp(
            &manifest,
            tool,
            &args,
            &HostContext::current(crate::theme::is_dark()),
            Duration::from_secs(15),
        )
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

    /* ---------------- 自定义主题 ---------------- */

    /// 自定义主题无法使用时的明确原因（插件缺失 / 清单无效 / 禁用 / 主题不存在）。
    pub fn theme_blocked_reason(&self, plugin_id: &str, theme_id: &str) -> Option<String> {
        let Some(info) = self.plugins.iter().find(|p| p.id() == Some(plugin_id)) else {
            // 清单解析失败时拿不到 id，按插件目录名（通常等于插件 id）尽量保留原始错误。
            if let Some(bad) = self.plugins.iter().find(|p| {
                p.manifest.is_none()
                    && p.dir.file_name().and_then(|s| s.to_str()) == Some(plugin_id)
            }) {
                return Some(
                    bad.error
                        .clone()
                        .unwrap_or_else(|| "插件清单无效".to_string()),
                );
            }
            return Some(format!("插件 {plugin_id} 未安装或目录已移除"));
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
        if manifest.theme(theme_id).is_none() {
            return Some(format!("插件 {} 未声明主题 {theme_id}", manifest.name));
        }
        None
    }

    /// 取出已启用插件声明的主题及其清单；不可用时返回具体原因。
    pub fn enabled_theme(
        &self,
        plugin_id: &str,
        theme_id: &str,
    ) -> Result<(&PluginThemeDef, &PluginManifest), String> {
        if let Some(reason) = self.theme_blocked_reason(plugin_id, theme_id) {
            return Err(reason);
        }
        let manifest = self
            .plugins
            .iter()
            .find(|p| p.id() == Some(plugin_id))
            .and_then(|p| p.manifest.as_ref())
            .ok_or_else(|| format!("插件 {plugin_id} 未安装"))?;
        let theme = manifest
            .theme(theme_id)
            .ok_or_else(|| format!("插件 {} 未声明主题 {theme_id}", manifest.name))?;
        Ok((theme, manifest))
    }

    /// 所有已启用插件提供的自定义主题（供设置页配色主题列表展示）。
    pub fn enabled_themes(&self) -> Vec<(&PluginThemeDef, &PluginManifest)> {
        let mut out = Vec::new();
        for info in &self.plugins {
            if !info.enabled {
                continue;
            }
            if let Some(manifest) = &info.manifest {
                for theme in &manifest.themes {
                    out.push((theme, manifest));
                }
            }
        }
        out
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
    /// 当前界面不再包含的输入框移除。声明了 `markdown: true` 的多行输入框在创建时识别一次
    /// Markdown，保证首次打开就有结构化样式（之后的识别在编辑回调里做）。
    fn sync_inputs_from_ui(&mut self, instance: &PluginInstanceKey, ui: &PluginUiNode) {
        let mut found: Vec<(String, String, bool, bool)> = Vec::new();
        collect_input_defs(ui, &mut found);
        let keep: HashSet<String> = found.iter().map(|(key, _, _, _)| key.clone()).collect();
        let entry = self.inputs.entry(instance.clone()).or_default();
        entry.retain(|key, _| keep.contains(key));
        for (key, value, multiline, markdown) in found {
            entry.entry(key).or_insert_with(|| {
                let mut edit = TextEdit::new(value);
                if markdown && multiline {
                    crate::markdown_input::refresh_markdown(&mut edit);
                }
                edit
            });
        }
        self.pending_input_changes
            .retain(|(pending_instance, key), _| pending_instance != instance || keep.contains(key));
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
                if edit.focused {
                    edit.anchor = 0;
                    edit.focus = edit.text.len();
                }
            }
        }
    }

    /* ---------------- 后台请求 ---------------- */

    pub fn forget_item(&mut self, item_id: u64) {
        self.renders.remove(&item_id);
        self.inputs.remove(&PluginInstanceKey::Widget(item_id));
        self.pending_input_changes.retain(|(instance, _), _| {
            !matches!(instance, PluginInstanceKey::Widget(id) if *id == item_id)
        });
    }

    pub fn retain_items(&mut self, items: &[u64]) {
        let set: HashSet<u64> = items.iter().copied().collect();
        self.renders.retain(|id, _| set.contains(id));
        self.inputs.retain(|key, _| match key {
            PluginInstanceKey::Widget(id) => set.contains(id),
            PluginInstanceKey::Page(_) => true,
        });
        self.pending_input_changes.retain(|(key, _), _| match key {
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
        self.widget_context.insert(
            item_id,
            WidgetContext {
                plugin_id: manifest.id.clone(),
                plugin_name: manifest.name.clone(),
                widget_id: widget_id.clone(),
                item_id,
            },
        );
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let host_context = HostContext::current(crate::theme::is_dark());
        thread::spawn(move || {
            let result = plugins::run_render(
                &manifest,
                &widget_id,
                &format!("w-{item_id}"),
                &state,
                &host_context,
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
        self.start_action_inner(item_id, plugin_id, widget_id, action, args, now, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn start_action_inner(
        &mut self,
        item_id: u64,
        plugin_id: &str,
        widget_id: &str,
        action: String,
        args: Value,
        now: f64,
        background: bool,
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
        entry.pending_background = background;
        entry.pending_since = if background { None } else { Some(now) };
        entry.action_error = None;
        entry.seq = seq;
        let state = self.input_state_value(&PluginInstanceKey::Widget(item_id));
        self.widget_context.insert(
            item_id,
            WidgetContext {
                plugin_id: manifest.id.clone(),
                plugin_name: manifest.name.clone(),
                widget_id: widget_id.to_string(),
                item_id,
            },
        );
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let widget_id = widget_id.to_string();
        let host_context = HostContext::current(crate::theme::is_dark());
        thread::spawn(move || {
            let result = plugins::run_action(
                &manifest,
                &widget_id,
                &format!("w-{item_id}"),
                &action,
                &args,
                &state,
                &host_context,
                Duration::from_secs(30),
            );
            let _ = tx.send(PluginMsg::Action {
                item_id,
                seq,
                action,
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
                        Ok(response) => {
                            self.sync_inputs_from_ui(
                                &PluginInstanceKey::Widget(item_id),
                                &response.ui,
                            );
                            if let Some(entry) = self.renders.get_mut(&item_id) {
                                entry.ui = Some(response.ui);
                                entry.error = None;
                            }
                            let ctx = self.widget_context.get(&item_id).cloned();
                            self.push_context_messages(ctx.as_ref(), None, response.messages);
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
                    action,
                    result,
                }) => {
                    let accepted = match self.renders.get_mut(&item_id) {
                        Some(entry) if entry.seq == seq => {
                            entry.pending_action = None;
                            entry.pending_background = false;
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
                        Ok(PluginActionResponse {
                            toast,
                            ui,
                            state,
                            messages,
                            task,
                            topbar: _,
                            menus: _,
                        }) => {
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
                            let ctx = self.widget_context.get(&item_id).cloned();
                            if !messages.is_empty() {
                                self.push_context_messages(ctx.as_ref(), None, messages);
                            }
                            if let Some(spec) = task
                                && let Some(ctx) = ctx
                            {
                                let manifest = self
                                    .plugins
                                    .iter()
                                    .find(|p| p.id() == Some(&ctx.plugin_id) && p.enabled)
                                    .and_then(|p| p.manifest.clone());
                                if let Some(manifest) = manifest {
                                    let state_value = self
                                        .input_state_value(&PluginInstanceKey::Widget(item_id));
                                    self.spawn_plugin_task(
                                        manifest,
                                        ctx.plugin_name,
                                        Some(item_id),
                                        Some(ctx.widget_id),
                                        None,
                                        spec,
                                        state_value,
                                    );
                                } else {
                                    // 组件内联错误条会展示 action_error，不再额外弹右下角 Toast。
                                    if let Some(entry) = self.renders.get_mut(&item_id) {
                                        entry.action_error = Some(format!(
                                            "无法启动插件任务：插件 {} 已禁用或已移除",
                                            ctx.plugin_name
                                        ));
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            if let Some(entry) = self.renders.get_mut(&item_id) {
                                entry.action_error = Some(e.clone());
                            }
                            let ctx = self.widget_context.get(&item_id).cloned();
                            if let Some(ctx) = ctx {
                                self.pending_activity.push(PluginActivityEvent::ActionFailed {
                                    plugin_id: ctx.plugin_id,
                                    plugin_name: ctx.plugin_name,
                                    action,
                                    error: e,
                                });
                            }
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
                        Ok(response) => {
                            self.sync_inputs_from_ui(&instance, &response.ui);
                            if let Some(entry) = self.page_renders.get_mut(&key) {
                                entry.ui = Some(response.ui);
                                entry.topbar = response.topbar;
                                entry.menus = response.menus;
                                entry.error = None;
                                entry.optimistic_ui = None;
                            }
                            let ctx = self.page_context.get(&key).cloned();
                            self.push_context_messages(None, ctx.as_ref(), response.messages);
                        }
                        Err(e) => {
                            if let Some(entry) = self.page_renders.get_mut(&key) {
                                entry.error = Some(e);
                            }
                        }
                    }
                }
                Ok(PluginMsg::PageAction {
                    key,
                    seq,
                    action,
                    result,
                }) => {
                    let accepted = match self.page_renders.get_mut(&key) {
                        Some(entry) if entry.seq == seq => {
                            entry.pending_action = None;
                            entry.pending_background = false;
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
                        Ok(PluginActionResponse {
                            toast,
                            ui,
                            state,
                            messages,
                            task,
                            topbar,
                            menus,
                        }) => {
                            if let Some(entry) = self.page_renders.get_mut(&key) {
                                entry.action_error = None;
                                entry.optimistic_ui = None;
                            }
                            if let Some(toast) = toast {
                                toasts.push((ToastKind::Ok, ToastIcon::Check, toast));
                            }
                            if let Some(ui) = ui {
                                self.sync_inputs_from_ui(&instance, &ui);
                                if let Some(entry) = self.page_renders.get_mut(&key) {
                                    entry.ui = Some(ui);
                                    entry.topbar = topbar;
                                    entry.menus = menus;
                                    entry.error = None;
                                }
                            } else if let Some(entry) = self.page_renders.get_mut(&key) {
                                entry.force_render = true;
                                // 未返回 ui 时保持旧页面与旧工具栏，等待自动 render 刷新。
                            }
                            if let Some(patch) = state {
                                self.apply_input_state(&instance, &patch);
                            }
                            let ctx = self.page_context.get(&key).cloned();
                            if !messages.is_empty() {
                                self.push_context_messages(None, ctx.as_ref(), messages);
                            }
                            if let Some(spec) = task
                                && let Some(ctx) = ctx
                            {
                                let manifest = self
                                    .plugins
                                    .iter()
                                    .find(|p| p.id() == Some(&ctx.plugin_id) && p.enabled)
                                    .and_then(|p| p.manifest.clone());
                                if let Some(manifest) = manifest {
                                    let state_value = self.input_state_value(&instance);
                                    self.spawn_plugin_task(
                                        manifest,
                                        ctx.plugin_name,
                                        None,
                                        None,
                                        Some(ctx.page_id),
                                        spec,
                                        state_value,
                                    );
                                } else {
                                    if let Some(entry) = self.page_renders.get_mut(&key) {
                                        entry.action_error = Some(format!(
                                            "无法启动插件任务：插件 {} 已禁用或已移除",
                                            ctx.plugin_name
                                        ));
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            if let Some(entry) = self.page_renders.get_mut(&key) {
                                if let Some(previous) = entry.optimistic_ui.take() {
                                    entry.ui = Some(previous);
                                }
                                entry.action_error = Some(e.clone());
                            }
                            let ctx = self.page_context.get(&key).cloned();
                            if let Some(ctx) = ctx {
                                self.pending_activity.push(PluginActivityEvent::ActionFailed {
                                    plugin_id: ctx.plugin_id,
                                    plugin_name: ctx.plugin_name,
                                    action,
                                    error: e,
                                });
                            }
                        }
                    }
                }
                Ok(PluginMsg::TaskProgress {
                    task_id,
                    progress,
                    message,
                }) => {
                    self.pending_activity
                        .push(PluginActivityEvent::TaskProgress {
                            task_id,
                            progress,
                            message,
                        });
                    changed = true;
                }
                Ok(PluginMsg::TaskLog { task_id, line }) => {
                    self.pending_activity
                        .push(PluginActivityEvent::TaskLog { task_id, line });
                    changed = true;
                }
                Ok(PluginMsg::TaskFinished {
                    task_id,
                    result,
                    cancelled,
                }) => {
                    self.task_cancels.remove(&task_id);
                    self.task_owners.remove(&task_id);
                    if let Some(handle) = self.task_handles.remove(&task_id)
                        && handle.is_finished()
                    {
                        let _ = handle.join();
                    }
                    if let Ok(outcome) = &result
                        && let Some(toast) = &outcome.toast
                        && !toast.trim().is_empty()
                    {
                        toasts.push((ToastKind::Ok, ToastIcon::Check, toast.clone()));
                    }
                    self.pending_activity
                        .push(PluginActivityEvent::TaskFinished {
                            task_id,
                            result,
                            cancelled,
                        });
                    changed = true;
                }
                Ok(PluginMsg::PreinstallResult {
                    plugin_id,
                    source,
                    result,
                }) => {
                    changed = true;
                    self.preinstall_pending.remove(&plugin_id);
                    match result {
                        Ok(manifest) => {
                            self.reload();
                            let plugin_name = manifest.name.clone();
                            if let Err(e) = self.record_source(&plugin_id, &source, &manifest) {
                                toasts.push((
                                    ToastKind::Warn,
                                    ToastIcon::Info,
                                    format!(
                                        "预安装插件 {plugin_name} 已安装，但记录来源失败：{e}"
                                    ),
                                ));
                            }
                            self.pending_activity.push(
                                PluginActivityEvent::PreinstallFinished {
                                    plugin_id,
                                    plugin_name,
                                    error: None,
                                },
                            );
                        }
                        Err(error) => {
                            toasts.push((
                                ToastKind::Warn,
                                ToastIcon::Info,
                                format!("预安装插件 {plugin_id} 失败"),
                            ));
                            self.pending_activity.push(
                                PluginActivityEvent::PreinstallFinished {
                                    plugin_id: plugin_id.clone(),
                                    plugin_name: plugin_id,
                                    error: Some(error),
                                },
                            );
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
        let context = WidgetContext {
            plugin_id: manifest.id.clone(),
            plugin_name: manifest.name.clone(),
            widget_id: widget_id.to_string(),
            item_id,
        };
        self.widget_context.insert(item_id, context.clone());
        let result = plugins::run_render(
            &manifest,
            widget_id,
            &format!("w-{item_id}"),
            &state,
            &HostContext::current(crate::theme::is_dark()),
            Duration::from_secs(10),
        );
        let mut entry = WidgetRender::new(refresh_secs);
        entry.loading = false;
        entry.last_request = Some(now);
        match result {
            Ok(response) => {
                self.sync_inputs_from_ui(&PluginInstanceKey::Widget(item_id), &response.ui);
                entry.ui = Some(response.ui);
                entry.error = None;
                self.push_context_messages(Some(&context), None, response.messages);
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
        self.page_context.insert(
            key.clone(),
            PageContext {
                plugin_id: plugin_id.to_string(),
                plugin_name: manifest.name.clone(),
                page_id: page_id.to_string(),
            },
        );
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let page_id_owned = page_id.to_string();
        let host_context = HostContext::current(crate::theme::is_dark());
        thread::spawn(move || {
            let result = plugins::run_page_render(
                &manifest,
                &page_id_owned,
                &state,
                &host_context,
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

    /// 应用启动后在后台预热所有已启用外部插件页面，用户首次进入时可直接显示已有渲染结果。
    pub fn prefetch_enabled_pages(&mut self, now: f64) -> bool {
        if self.pages_prefetched {
            return false;
        }
        self.pages_prefetched = true;
        let mut jobs = Vec::new();
        for info in &self.plugins {
            if !info.enabled {
                continue;
            }
            let Some(manifest) = info.manifest.clone() else {
                continue;
            };
            for page in &manifest.pages {
                jobs.push((manifest.id.clone(), page.id.clone(), manifest.clone()));
            }
        }
        let mut started = false;
        for (plugin_id, page_id, manifest) in jobs {
            let key = page_key(&plugin_id, &page_id);
            if !self.page_renders.contains_key(&key)
                && self.start_page_render_job(&plugin_id, &page_id, manifest, now)
            {
                started = true;
            }
        }
        started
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

    /// 勾选类操作先在宿主侧翻转 checkbox，插件响应返回后再用权威 UI 覆盖；
    /// action 失败会回滚到操作前 UI，让高频勾选不必等待插件进程往返。
    pub fn page_toggle_checkbox_optimistic(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        checkbox_key: &str,
    ) -> bool {
        let key = page_key(plugin_id, page_id);
        let Some(entry) = self.page_renders.get_mut(&key) else {
            return false;
        };
        let Some(current) = entry.ui.as_mut() else {
            return false;
        };
        let mut patched = current.clone();
        if !toggle_checkbox_node(&mut patched, checkbox_key) {
            return false;
        }
        let previous = std::mem::replace(current, patched);
        entry.optimistic_ui = Some(previous);
        true
    }

    pub fn page_start_action(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        action: String,
        args: Value,
        now: f64,
    ) -> bool {
        self.page_start_action_inner(plugin_id, page_id, action, args, now, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn page_start_action_inner(
        &mut self,
        plugin_id: &str,
        page_id: &str,
        action: String,
        args: Value,
        now: f64,
        background: bool,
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
        entry.pending_background = background;
        entry.pending_since = if background { None } else { Some(now) };
        entry.action_error = None;
        entry.optimistic_ui = None;
        entry.seq = seq;
        let state = self.input_state_value(&PluginInstanceKey::Page(key.clone()));
        self.page_context.insert(
            key.clone(),
            PageContext {
                plugin_id: plugin_id.to_string(),
                plugin_name: manifest.name.clone(),
                page_id: page_id.to_string(),
            },
        );
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let page_id_owned = page_id.to_string();
        let host_context = HostContext::current(crate::theme::is_dark());
        thread::spawn(move || {
            let result = plugins::run_page_action(
                &manifest,
                &page_id_owned,
                &action,
                &args,
                &state,
                &host_context,
                Duration::from_secs(30),
            );
            let _ = tx.send(PluginMsg::PageAction {
                key,
                seq,
                action,
                result,
            });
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
                .map(|since| (since + 0.35 - now).max(0.0))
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
            && entry.pending_since.is_some_and(|since| now - since >= 0.35)
    }

    /// 记录输入框变更的防抖后台 action；同一实例的同一输入框只保留最后一次。
    pub fn schedule_input_change(
        &mut self,
        instance: PluginInstanceKey,
        input_key: &str,
        action: String,
        args: Value,
        now: f64,
        delay_ms: u32,
    ) {
        if action.trim().is_empty() {
            return;
        }
        let delay = delay_ms.clamp(100, 10_000) as f64 / 1000.0;
        self.pending_input_changes.insert(
            (instance, input_key.to_string()),
            PendingInputChange {
                action,
                args,
                due: now + delay,
            },
        );
    }

    /// 距离下一次需要触发输入防抖后台 action 的等待时间。
    pub fn pending_input_next_wake(
        &self,
        now: f64,
        widgets: &[(u64, String, String)],
        page: Option<(&str, &str)>,
    ) -> Option<f64> {
        let mut wait: Option<f64> = None;
        for ((instance, _), pending) in &self.pending_input_changes {
            let busy = match instance {
                PluginInstanceKey::Widget(item_id) => {
                    if !widgets.iter().any(|(id, _, _)| id == item_id) {
                        continue;
                    }
                    self.renders
                        .get(item_id)
                        .is_some_and(|e| e.pending_action.is_some() || e.in_flight)
                }
                PluginInstanceKey::Page(key) => {
                    let Some((pid, pg)) = page else {
                        continue;
                    };
                    if *key != page_key(pid, pg) {
                        continue;
                    }
                    self.page_renders
                        .get(key)
                        .is_some_and(|e| e.pending_action.is_some() || e.in_flight)
                }
            };
            if busy {
                continue;
            }
            let delta = (pending.due - now).max(0.0);
            wait = Some(wait.map_or(delta, |cur: f64| cur.min(delta)));
        }
        wait
    }

    /// 应用退出前同步落盘所有待触发的输入变更 action（防抖窗口内关闭应用不丢字）。
    /// 若已有后台保存/渲染正在进行，先等待其结束，确保最后写入的是最新文本。
    pub fn flush_pending_input_changes_blocking(
        &mut self,
        widgets: &[(u64, String, String)],
        page: Option<(&str, &str)>,
    ) {
        if self.pending_input_changes.is_empty() {
            return;
        }
        let host_context = HostContext::current(crate::theme::is_dark());
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            let _ = self.poll_messages();
            let busy = self.pending_input_changes.keys().any(|(instance, _)| match instance {
                PluginInstanceKey::Widget(item_id) => self
                    .renders
                    .get(item_id)
                    .is_some_and(|e| e.pending_action.is_some() || e.in_flight),
                PluginInstanceKey::Page(key) => self
                    .page_renders
                    .get(key)
                    .is_some_and(|e| e.pending_action.is_some() || e.in_flight),
            });
            if !busy || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        let pending = std::mem::take(&mut self.pending_input_changes);
        for ((instance, _), change) in pending {
            let state = self.input_state_value(&instance);
            match &instance {
                PluginInstanceKey::Widget(item_id) => {
                    let Some((plugin_id, widget_id)) = widgets
                        .iter()
                        .find(|(id, _, _)| id == item_id)
                        .map(|(_, plugin_id, widget_id)| (plugin_id.clone(), widget_id.clone()))
                    else {
                        continue;
                    };
                    let Some(manifest) = self
                        .plugins
                        .iter()
                        .find(|p| p.id() == Some(plugin_id.as_str()) && p.enabled)
                        .and_then(|p| p.manifest.clone())
                    else {
                        continue;
                    };
                    if let Err(e) = plugins::run_action(
                        &manifest,
                        &widget_id,
                        &format!("w-{item_id}"),
                        &change.action,
                        &change.args,
                        &state,
                        &host_context,
                        Duration::from_secs(5),
                    ) {
                        eprintln!("AppDock: 退出前保存插件输入失败（{plugin_id}）：{e}");
                    }
                }
                PluginInstanceKey::Page(key_text) => {
                    let Some((plugin_id, page_id)) = page else {
                        continue;
                    };
                    if *key_text != page_key(plugin_id, page_id) {
                        continue;
                    }
                    let Some(manifest) = self
                        .plugins
                        .iter()
                        .find(|p| p.id() == Some(plugin_id) && p.enabled)
                        .and_then(|p| p.manifest.clone())
                    else {
                        continue;
                    };
                    if let Err(e) = plugins::run_page_action(
                        &manifest,
                        page_id,
                        &change.action,
                        &change.args,
                        &state,
                        &host_context,
                        Duration::from_secs(5),
                    ) {
                        eprintln!("AppDock: 退出前保存插件输入失败（{plugin_id}）：{e}");
                    }
                }
            }
        }
    }

    /// 触发到期的输入框防抖后台 action；后台执行不改变输入/按钮禁用状态。
    pub fn flush_input_changes(
        &mut self,
        now: f64,
        widgets: &[(u64, String, String)],
        page: Option<(&str, &str)>,
    ) -> bool {
        let keys: Vec<(PluginInstanceKey, String)> = self
            .pending_input_changes
            .iter()
            .filter(|(_, pending)| pending.due <= now)
            .map(|(key, _)| key.clone())
            .collect();
        let mut started = false;
        for key in keys {
            let Some(pending) = self.pending_input_changes.get(&key).cloned() else {
                continue;
            };
            match &key.0 {
                PluginInstanceKey::Widget(item_id) => {
                    let Some((plugin_id, widget_id)) = widgets
                        .iter()
                        .find(|(id, _, _)| id == item_id)
                        .map(|(_, plugin_id, widget_id)| (plugin_id.clone(), widget_id.clone()))
                    else {
                        self.pending_input_changes.remove(&key);
                        continue;
                    };
                    if self.widget_blocked_reason(&plugin_id, &widget_id).is_some() {
                        self.pending_input_changes.remove(&key);
                        continue;
                    }
                    if self
                        .renders
                        .get(item_id)
                        .is_some_and(|e| e.pending_action.is_some() || e.in_flight)
                    {
                        continue;
                    }
                    if self.start_action_inner(
                        *item_id,
                        &plugin_id,
                        &widget_id,
                        pending.action,
                        pending.args,
                        now,
                        true,
                    ) {
                        started = true;
                    }
                    self.pending_input_changes.remove(&key);
                }
                PluginInstanceKey::Page(key_str) => {
                    let Some((pid, pg)) = page else {
                        self.pending_input_changes.remove(&key);
                        continue;
                    };
                    if *key_str != page_key(pid, pg) {
                        self.pending_input_changes.remove(&key);
                        continue;
                    }
                    if self.page_blocked_reason(pid, pg).is_some() {
                        self.pending_input_changes.remove(&key);
                        continue;
                    }
                    if self
                        .page_renders
                        .get(key_str)
                        .is_some_and(|e| e.pending_action.is_some() || e.in_flight)
                    {
                        continue;
                    }
                    if self.page_start_action_inner(
                        pid,
                        pg,
                        pending.action,
                        pending.args,
                        now,
                        true,
                    ) {
                        started = true;
                    }
                    self.pending_input_changes.remove(&key);
                }
            }
        }
        started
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
        let context = PageContext {
            plugin_id: manifest.id.clone(),
            plugin_name: manifest.name.clone(),
            page_id: page_id.to_string(),
        };
        self.page_context.insert(key.clone(), context.clone());
        let result = plugins::run_page_render(
            &manifest,
            page_id,
            &state,
            &HostContext::current(crate::theme::is_dark()),
            Duration::from_secs(10),
        );
        let mut entry = WidgetRender::new(refresh_secs);
        entry.loading = false;
        entry.last_request = Some(now);
        match result {
            Ok(response) => {
                self.sync_inputs_from_ui(&instance, &response.ui);
                entry.ui = Some(response.ui);
                entry.topbar = response.topbar;
                entry.menus = response.menus;
                entry.error = None;
                self.push_context_messages(None, Some(&context), response.messages);
            }
            Err(e) => {
                entry.error = Some(e);
            }
        }
        self.page_renders.insert(key, entry);
    }
}

#[cfg(test)]
impl PluginState {
    pub(crate) fn test_insert_widget_render(&mut self, item_id: u64, ui: PluginUiNode) {
        let mut entry = WidgetRender::new(0.0);
        entry.loading = false;
        entry.ui = Some(ui);
        self.renders.insert(item_id, entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use appdock_core::plugins::{PluginAlign, PluginDialog, PluginLayout, PluginSurface};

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
            radius: None,
            scroll: false,
            surface: PluginSurface::None,
            drag: None,

            click: None,

            children: vec![PluginUiNode::Input {
                key: "commitMessage".into(),
                value: "draft".into(),
                placeholder: "提交信息".into(),
                label: "提交信息".into(),
                multiline: true,
                submit_action: Some("commit".into()),
                submit_args: json!({}),
                change_action: None,
                change_args: json!({}),
                change_delay_ms: 600,
                grow: false,
                markdown: false,
                compact: false,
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
            radius: None,
            scroll: false,
            surface: PluginSurface::None,
            drag: None,

            click: None,

            children: vec![PluginUiNode::Input {
                key: key.into(),
                value: String::new(),
                placeholder: String::new(),
                label: String::new(),
                multiline: false,
                submit_action: None,
                submit_args: json!({}),
                change_action: None,
                change_args: json!({}),
                change_delay_ms: 600,
                grow: false,
                markdown: false,
                compact: false,
            }],
        })
    }

    #[test]
    fn markdown_multiline_input_gets_marks_only_when_declared() {
        let mut state = PluginState::load();
        let instance = PluginInstanceKey::Page("demo.plugin:main".into());
        let ui = PluginUiNode::Col(PluginLayout {
            gap: 0.0,
            align: PluginAlign::Stretch,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            radius: None,
            scroll: false,
            surface: PluginSurface::None,
            drag: None,
            click: None,
            children: vec![
                PluginUiNode::Input {
                    key: "text".into(),
                    value: "# 标题\n**粗体**".into(),
                    placeholder: String::new(),
                    label: String::new(),
                    multiline: true,
                    submit_action: None,
                    submit_args: json!({}),
                    change_action: None,
                    change_args: json!({}),
                    change_delay_ms: 600,
                    grow: true,
                    markdown: true,
                    compact: false,
                },
                PluginUiNode::Input {
                    key: "plain".into(),
                    value: "# 标题\n**粗体**".into(),
                    placeholder: String::new(),
                    label: String::new(),
                    multiline: true,
                    submit_action: None,
                    submit_args: json!({}),
                    change_action: None,
                    change_args: json!({}),
                    change_delay_ms: 600,
                    grow: true,
                    markdown: false,
                    compact: false,
                },
            ],
        });
        state.sync_inputs_from_ui(&instance, &ui);
        let edit = state.page_input("demo.plugin", "main", "text").unwrap();
        assert_eq!(edit.text, "# 标题\n**粗体**");
        assert_eq!(edit.blocks(), &[rune::Block::Heading(1), rune::Block::Paragraph]);
        assert_eq!(
            edit.marks()
                .iter()
                .filter(|m| !matches!(m.mark, rune::Mark::Color(_)))
                .count(),
            1,
            "粗体应生成一条行内 mark"
        );
        assert!(
            !edit.concealed().is_empty(),
            "标题和粗体语法标记应被隐藏"
        );

        // 未声明 markdown 的多行输入不做 Markdown 结构化识别。
        let edit = state.page_input("demo.plugin", "main", "plain").unwrap();
        assert!(edit.marks().is_empty());
        assert_eq!(
            edit.blocks(),
            &[rune::Block::Paragraph, rune::Block::Paragraph]
        );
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
        state.widget_context.insert(
            7,
            WidgetContext {
                plugin_id: "demo.plugin".into(),
                plugin_name: "Demo".into(),
                widget_id: "main".into(),
                item_id: 7,
            },
        );
        let mut patch = serde_json::Map::new();
        patch.insert("commitMessage".into(), json!(""));
        let _ = state.tx.send(PluginMsg::Action {
            item_id: 7,
            seq: 3,
            action: "test".into(),
            result: Ok(PluginActionResponse {
                toast: Some("已提交".into()),
                ui: Some(input_ui("commitMessage")),
                state: Some(patch),
                messages: vec![PluginMessage {
                    key: Some("commit-done".into()),
                    level: appdock_core::plugins::PluginMessageLevel::Success,
                    title: "提交完成".into(),
                    body: "commit 已提交".into(),
                    actions: vec![],
                }],
                task: None,
                topbar: None,
                menus: Vec::new(),
            }),
        });
        let (changed, toasts) = state.poll_messages();
        assert!(changed);
        assert_eq!(toasts.len(), 1);
        let events = state.drain_activity_events();
        assert!(matches!(
            events.as_slice(),
            [PluginActivityEvent::Messages { messages, .. }]
                if messages.len() == 1 && messages[0].key.as_deref() == Some("commit-done")
        ));
        let render = state.renders.get(&7).unwrap();
        assert!(render.pending_action.is_none());
        assert!(render.ui.is_some());
        assert_eq!(state.input(7, "commitMessage").unwrap().text, "");

        // 过期序号的响应不得覆盖新状态。
        let _ = state.tx.send(PluginMsg::Action {
            item_id: 7,
            seq: 2,
            action: "test".into(),
            result: Ok(PluginActionResponse {
                toast: Some("过期".into()),
                ui: None,
                state: None,
                messages: Vec::new(),
                task: None,
                topbar: None,
                menus: Vec::new(),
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
            action: "test".into(),
            result: Ok(PluginActionResponse {
                toast: Some("已提交".into()),
                ui: Some(input_ui("commitMessage")),
                state: Some(patch),
                messages: Vec::new(),
                task: None,
                topbar: None,
                menus: Vec::new(),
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
            result: Ok(PluginRenderResponse {
                ui: input_ui("commitMessage"),
                messages: Vec::new(),
                topbar: None,
                menus: Vec::new(),
            }),
        });
        let (changed, toasts) = state.poll_messages();
        assert!(!changed);
        assert!(toasts.is_empty());
    }

    #[test]
    fn page_render_and_action_update_topbar() {
        let render = appdock_core::plugins::parse_render_response(&json!({
            "ok": true,
            "ui": {"type": "text", "text": "page"},
            "topbar": {
                "type": "row",
                "gap": 6,
                "children": [
                    {"type": "button", "key": "refresh", "label": "刷新", "action": "refresh"}
                ]
            }
        }))
        .unwrap();
        let mut state = PluginState::load();
        let key = page_key("git.projects", "git");
        let mut entry = WidgetRender::new(15.0);
        entry.seq = 1;
        state.page_renders.insert(key.clone(), entry);
        let _ = state.tx.send(PluginMsg::PageRender {
            key: key.clone(),
            seq: 1,
            result: Ok(render),
        });
        let (changed, _) = state.poll_messages();
        assert!(changed);
        assert!(state.page_state("git.projects", "git").unwrap().topbar.is_some());

        let mut entry = WidgetRender::new(15.0);
        entry.seq = 2;
        entry.pending_action = Some("rename".into());
        state.page_renders.insert(key.clone(), entry);
        let action = appdock_core::plugins::parse_action_response(&json!({
            "ok": true,
            "ui": {"type": "text", "text": "page2"}
        }))
        .unwrap();
        assert!(action.topbar.is_none());
        let _ = state.tx.send(PluginMsg::PageAction {
            key: key.clone(),
            seq: 2,
            action: "test".into(),
            result: Ok(action),
        });
        let (changed, _) = state.poll_messages();
        assert!(changed);
        assert!(state.page_state("git.projects", "git").unwrap().topbar.is_none());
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
    #[cfg(windows)]
    fn spawned_plugin_task_can_be_cancelled_and_reports_finish() {
        let dir = std::env::temp_dir().join(format!(
            "appdock-ui-task-cancel-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("task.bat"),
            "@echo off\r\necho {\"event\":\"log\",\"text\":\"working\"}\r\nping -n 8 127.0.0.1 >nul\r\necho {\"event\":\"done\",\"message\":\"late\"}\r\n",
        )
        .unwrap();
        let manifest_json: Value = serde_json::from_str(
            r#"{"id":"test.cancel","name":"取消测试","version":"1.0.0","apiVersion":1,"entry":["cmd","/C","task.bat"],"widgets":[{"id":"main","title":"Main"}]}"#,
        )
        .unwrap();
        let manifest = plugins::parse_manifest(&manifest_json, &dir).unwrap();
        let mut state = PluginState::load();
        let task_id = state.spawn_plugin_task(
            manifest,
            "取消测试".into(),
            None,
            Some("main".into()),
            None,
            PluginTaskSpec {
                title: "取消任务".into(),
                subtitle: "测试取消流式任务".into(),
                action: "run".into(),
                args: json!({}),
                cancelable: true,
            },
            json!({}),
        );
        assert!(state.cancel_task(&task_id));
        let started = std::time::Instant::now();
        let mut finished = None;
        while started.elapsed() < Duration::from_secs(5) {
            let _ = state.poll_messages();
            for event in state.drain_activity_events() {
                if let PluginActivityEvent::TaskFinished {
                    task_id: id,
                    result,
                    cancelled,
                } = event
                    && id == task_id
                {
                    finished = Some((result, cancelled));
                }
            }
            if finished.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let (result, cancelled) = finished.expect("task should finish after cancel");
        assert!(cancelled);
        assert!(result.unwrap_err().contains("取消"));
        assert!(started.elapsed() < Duration::from_secs(4));
        assert!(!state.task_cancels.contains_key(&task_id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn checkbox_ui(checked: bool) -> PluginUiNode {
        PluginUiNode::Col(PluginLayout {
            gap: 4.0,
            align: PluginAlign::Stretch,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            radius: None,
            scroll: false,
            surface: PluginSurface::None,
            drag: None,

            click: None,

            children: vec![
                PluginUiNode::Spacer,
                PluginUiNode::Checkbox {
                    key: "file-check-0".into(),
                    checked,
                    label: "包含在本次提交中 a.txt".into(),
                    action: "toggleInclude".into(),
                    args: json!({ "path": "a.txt" }),
                    disabled: false,
                },
            ],
        })
    }

    fn checkbox_checked(node: &PluginUiNode) -> Option<bool> {
        match node {
            PluginUiNode::Checkbox { key, checked, .. } if key == "file-check-0" => Some(*checked),
            PluginUiNode::Col(layout) | PluginUiNode::Row(layout) => {
                layout.children.iter().find_map(checkbox_checked)
            }
            _ => None,
        }
    }

    fn pending_checkbox_state(checked: bool, seq: u64) -> (PluginState, String) {
        let mut state = PluginState::load();
        let key = "git.projects:git".to_string();
        let mut entry = WidgetRender::new(15.0);
        entry.loading = false;
        entry.ui = Some(checkbox_ui(checked));
        entry.pending_action = Some("toggleInclude".into());
        entry.seq = seq;
        state.page_renders.insert(key.clone(), entry);
        (state, key)
    }

    #[test]
    fn dialog_children_inputs_and_checkboxes_are_tracked() {
        let mut state = PluginState::load();
        let key = "git.projects:git".to_string();
        let dialog = PluginDialog {
            key: "add-repo".into(),
            title: "添加仓库".into(),
            icon: Some("plus".into()),
            tone: appdock_core::plugins::PluginTone::Accent,
            width: 620.0,
            dismiss_action: Some("toggleAdd".into()),
            dismiss_args: json!({}),
            children: vec![
                PluginUiNode::Input {
                    key: "repoPath".into(),
                    value: "D:/repo".into(),
                    placeholder: String::new(),
                    label: "路径".into(),
                    multiline: false,
                    submit_action: None,
                    submit_args: json!({}),
                    change_action: Some("save".into()),
                    change_args: json!({}),
                    change_delay_ms: 600,
                    grow: false,
                    markdown: false,
                    compact: false,
                },
                PluginUiNode::Checkbox {
                    key: "dialog-check".into(),
                    checked: false,
                    label: "包含".into(),
                    action: "toggleInclude".into(),
                    args: json!({}),
                    disabled: false,
                },
            ],
        };
        let mut entry = WidgetRender::new(15.0);
        entry.loading = false;
        entry.ui = Some(PluginUiNode::Col(PluginLayout {
            gap: 4.0,
            align: PluginAlign::Stretch,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            radius: None,
            scroll: false,
            surface: PluginSurface::None,
            drag: None,

            click: None,

            children: vec![PluginUiNode::Dialog(dialog)],
        }));
        entry.pending_action = Some("toggleInclude".into());
        entry.seq = 4;
        state.page_renders.insert(key, entry);
        let instance = PluginInstanceKey::Page("git.projects:git".into());
        let ui = state.page_state("git.projects", "git").unwrap().ui.clone().unwrap();
        state.sync_inputs_from_ui(&instance, &ui);
        assert_eq!(
            state
                .page_input("git.projects", "git", "repoPath")
                .map(|e| e.text.clone()),
            Some("D:/repo".to_string())
        );
        assert!(state.page_toggle_checkbox_optimistic("git.projects", "git", "dialog-check"));
        let render = state.page_state("git.projects", "git").unwrap();
        fn find_dialog_checkbox(node: &PluginUiNode) -> Option<bool> {
            match node {
                PluginUiNode::Dialog(dialog) => dialog.children.iter().find_map(find_dialog_checkbox),
                PluginUiNode::Checkbox { key, checked, .. } if key == "dialog-check" => Some(*checked),
                PluginUiNode::Col(l) | PluginUiNode::Row(l) => {
                    l.children.iter().find_map(find_dialog_checkbox)
                }
                _ => None,
            }
        }
        assert_eq!(
            render.ui.as_ref().and_then(find_dialog_checkbox),
            Some(true)
        );
    }

    #[test]
    fn input_change_debounce_reschedules_and_prunes_when_input_disappears() {
        let mut state = PluginState::load();
        let instance = PluginInstanceKey::Widget(9);
        let widgets = vec![(9_u64, "notes.notes".to_string(), "notes".to_string())];
        state.schedule_input_change(
            instance.clone(),
            "text",
            "save".into(),
            json!({}),
            10.0,
            600,
        );
        let wait = state
            .pending_input_next_wake(10.0, &widgets, None)
            .unwrap();
        assert!((wait - 0.6).abs() < 0.001, "wait={wait}");
        // 继续输入会重置防抖计时：10.3 + 0.8 = 11.1
        state.schedule_input_change(
            instance.clone(),
            "text",
            "save".into(),
            json!({}),
            10.3,
            800,
        );
        let wait = state
            .pending_input_next_wake(10.8, &widgets, None)
            .unwrap();
        assert!((wait - 0.3).abs() < 0.001, "wait={wait}");
        // 新 UI 不再包含该输入框（例如弹窗关闭/组件移除）时丢弃待触发保存。
        state.sync_inputs_from_ui(&instance, &input_ui("other"));
        assert!(
            state
                .pending_input_next_wake(10.8, &widgets, None)
                .is_none()
        );
    }

    #[test]
    fn optimistic_checkbox_flips_immediately_and_rolls_back_on_error() {
        let (mut state, key) = pending_checkbox_state(false, 7);
        assert!(state.page_toggle_checkbox_optimistic("git.projects", "git", "file-check-0"));
        assert_eq!(
            checkbox_checked(&state.page_state("git.projects", "git").unwrap().ui.clone().unwrap()),
            Some(true)
        );
        assert!(!state.page_toggle_checkbox_optimistic("git.projects", "git", "missing"));
        let _ = state.tx.send(PluginMsg::PageAction {
            key,
            seq: 7,
            action: "test".into(),
            result: Err("git 操作失败".into()),
        });
        let (changed, _) = state.poll_messages();
        assert!(changed);
        let render = state.page_state("git.projects", "git").unwrap();
        assert_eq!(checkbox_checked(render.ui.as_ref().unwrap()), Some(false));
        assert_eq!(render.action_error.as_deref(), Some("git 操作失败"));
        assert!(render.pending_action.is_none());
    }

    #[test]
    fn optimistic_checkbox_is_replaced_by_authoritative_ui_on_success() {
        let (mut state, key) = pending_checkbox_state(true, 9);
        assert!(state.page_toggle_checkbox_optimistic("git.projects", "git", "file-check-0"));
        assert_eq!(
            checkbox_checked(&state.page_state("git.projects", "git").unwrap().ui.clone().unwrap()),
            Some(false)
        );
        // 插件权威结果即使与乐观翻转不同，宿主最终也以插件返回的 UI 为准。
        let _ = state.tx.send(PluginMsg::PageAction {
            key,
            seq: 9,
            action: "test".into(),
            result: Ok(PluginActionResponse {
                toast: None,
                ui: Some(checkbox_ui(true)),
                state: None,
                messages: vec![],
                task: None,
                topbar: None,
                menus: Vec::new(),
            }),
        });
        let (changed, toasts) = state.poll_messages();
        assert!(changed);
        assert!(toasts.is_empty());
        let render = state.page_state("git.projects", "git").unwrap();
        assert_eq!(checkbox_checked(render.ui.as_ref().unwrap()), Some(true));
        assert!(render.action_error.is_none());
        assert!(render.pending_action.is_none());
    }

    fn theme_manifest() -> PluginManifest {
        let palette = |accent: &str| {
            json!({
                "bg": "#0b1020", "topbar": "#0f172a", "sidebar": "#0a0f1c",
                "drawerBg": "#111827", "drawerBgDeep": "#0b1120",
                "modalBg": "#131c2e", "modalBgDeep": "#0d1424",
                "toastBg": "#121a2b", "text": "#e6edf7", "text2": "#b3c0d4",
                "muted": "#7a8aa3", "ink": "#080c14", "accent": accent,
                "accent2": "#818cf8", "warn": "#fbbf24", "warnSoft": "#fde68a",
                "ok": "#34d399", "okSoft": "#a7f3d0", "danger": "#f87171",
                "dangerSoft": "#fecaca", "overlayRgb": "#ffffff",
                "overlayGain": 1.0, "scrim": "#020617", "scrimGain": 0.5
            })
        };
        let manifest = json!({
            "id": "theme.aurora",
            "name": "极光主题",
            "version": "1.0.0",
            "apiVersion": 1,
            "themes": [{
                "id": "aurora",
                "name": "极光",
                "description": "冷调极光",
                "dark": palette("#22d3ee"),
                "light": palette("#0284c7")
            }]
        });
        plugins::parse_manifest(&manifest, std::path::Path::new(".")).unwrap()
    }

    #[test]
    fn plugin_theme_lookup_reports_missing_disabled_and_unknown_theme() {
        let manifest = theme_manifest();
        let mut state = PluginState::load();
        state.plugins = vec![PluginInfo {
            dir: std::path::PathBuf::from("."),
            manifest: Some(manifest),
            error: None,
            enabled: true,
        }];
        let (theme, owner) = state.enabled_theme("theme.aurora", "aurora").unwrap();
        assert_eq!(theme.name, "极光");
        assert_eq!(owner.id, "theme.aurora");
        assert_eq!(state.enabled_themes().len(), 1);
        assert!(state.theme_blocked_reason("theme.aurora", "aurora").is_none());

        let err = state.enabled_theme("theme.aurora", "missing").unwrap_err();
        assert!(err.contains("未声明主题"), "err={err}");
        let err = state.enabled_theme("missing.theme", "aurora").unwrap_err();
        assert!(err.contains("未安装"), "err={err}");

        state.plugins[0].enabled = false;
        let err = state.enabled_theme("theme.aurora", "aurora").unwrap_err();
        assert!(err.contains("已禁用"), "err={err}");
        assert!(state.enabled_themes().is_empty());

        state.plugins[0].enabled = true;
        state.plugins[0].dir = std::path::PathBuf::from("theme.aurora");
        state.plugins[0].manifest = None;
        state.plugins[0].error = Some("plugin.json 非法".into());
        let err = state.enabled_theme("theme.aurora", "aurora").unwrap_err();
        assert!(err.contains("plugin.json 非法"), "err={err}");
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
