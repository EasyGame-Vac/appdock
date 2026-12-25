//! AppDock AI 接入（P0）：本地 MCP Server（Streamable HTTP）+ OpenCode 一键接入/断开。
//!
//! - 服务器线程只负责 HTTP / JSON-RPC 协议；工具执行统一投递到 Rune 主线程（`poll_ai`），
//!   与 UI 共用同一份 AppState 与动作语义，不产生影子写入实例。
//! - 只读查询和可撤销设置可直接调用；高影响动作（软件更新/卸载/结束运行、插件安装/更新/卸载）
//!   必须通过 `plan_*` + `confirm_plan` 在 AppDock 原生弹窗确认后执行。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel, sync_channel};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::Waker;
use serde_json::{Value, json};

pub const SERVER_NAME: &str = "appdock";
pub const DEFAULT_PORT: u16 = 47321;
const MAX_BODY: usize = 1024 * 1024;

pub struct AiRequest {
    pub name: String,
    pub arguments: Value,
    pub reply: SyncSender<Result<Value, String>>,
}

/// C 类高影响动作的计划：必须先由 `confirm_plan` 在 AppDock 原生弹窗确认，用户点击后才执行。
#[derive(Clone, Debug)]
pub enum AiPlanKind {
    Update { winget_ids: Vec<String> },
    Uninstall { app_id: String },
    StopApp { app_id: String },
    InstallPlugin {
        source: AiPluginSource,
        manifest: appdock_core::plugins::PluginManifest,
    },
    UpdatePlugin {
        plugin_id: String,
        source: appdock_core::github::GitHubSource,
        manifest: appdock_core::plugins::PluginManifest,
    },
    UninstallPlugin {
        plugin_id: String,
    },
    ConsoleOrder {
        order: Vec<u64>,
        page: Option<usize>,
        allow_cross_page: Option<bool>,
        lock_items: Vec<u64>,
    },
    MergeAppsToFolder {
        app_ids: Vec<u64>,
        name: Option<String>,
    },
    AddWidget {
        target: crate::console::AiWidgetTarget,
    },
}

#[derive(Clone, Debug)]
pub enum AiPluginSource {
    Local { dir: PathBuf },
    GitHub { source: appdock_core::github::GitHubSource },
}

/// 可撤销桌面操作的「内联确认条」差异内容；有值时不再弹全屏居中模态。
#[derive(Clone, Debug)]
pub struct AiInlineDiff {
    pub title: String,
    pub summary: String,
    pub lines: Vec<String>,
    pub note: String,
    pub apply_label: String,
    /// 全局排序时提供一键改为「仅整理当前页」的快捷按钮。
    pub quick_page: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct AiPlan {
    pub id: String,
    pub kind: AiPlanKind,
    pub title: String,
    pub summary: String,
    pub lines: Vec<String>,
    pub risks: Vec<String>,
    pub diff: Option<AiInlineDiff>,
    pub created_at: f64,
    pub expires_at: f64,
}

pub struct AiState {
    tx: Option<Sender<AiRequest>>,
    rx: Option<Receiver<AiRequest>>,
    enabled_flag: Arc<AtomicBool>,
    waker: Option<Waker>,
    pub enabled: bool,
    pub started: bool,
    pub port: Option<u16>,
    pub url: Option<String>,
    pub token: String,
    pub config_note: String,
    pub status_message: Option<String>,
}

impl Default for AiState {
    fn default() -> Self {
        Self {
            tx: None,
            rx: None,
            enabled_flag: Arc::new(AtomicBool::new(true)),
            waker: None,
            enabled: true,
            started: false,
            port: None,
            url: None,
            token: String::new(),
            config_note: String::new(),
            status_message: None,
        }
    }
}

impl AiState {
    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        self.enabled_flag.store(on, Ordering::Relaxed);
    }

    pub fn drain_requests(&mut self) -> Vec<AiRequest> {
        let Some(rx) = &self.rx else {
            return Vec::new();
        };
        let mut out = Vec::new();
        loop {
            match rx.try_recv() {
                Ok(req) => out.push(req),
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        out
    }

    /// 启动本地 MCP HTTP 服务（只应在真实窗口模式调用；无头场景 / 测试不启动）。
    /// 端口优先使用固定 `DEFAULT_PORT`，被占用时退回临时端口；token 持久化在
    /// `%APPDATA%\AppDock\ai-bridge.ini`，保证 OpenCode 配置跨重启有效。
    pub fn start(&mut self, dir: &Path) {
        if self.started {
            return;
        }
        self.started = true;
        let (token, saved_port) = load_or_create_bridge(dir);
        self.token = token.clone();
        let listener = match TcpListener::bind(("127.0.0.1", DEFAULT_PORT)) {
            Ok(l) => l,
            Err(_) => match TcpListener::bind(("127.0.0.1", 0)) {
                Ok(l) => l,
                Err(e) => {
                    self.config_note = format!("本地 MCP 服务启动失败：{e}");
                    return;
                }
            },
        };
        let _ = saved_port;
        let port = match listener.local_addr() {
            Ok(addr) => addr.port(),
            Err(e) => {
                self.config_note = format!("无法获取本地 MCP 端口：{e}");
                return;
            }
        };
        self.port = Some(port);
        let url = format!("http://127.0.0.1:{port}/mcp");
        self.url = Some(url.clone());
        save_bridge(dir, port, &token);

        let (tx, rx) = channel::<AiRequest>();
        self.tx = Some(tx.clone());
        self.rx = Some(rx);
        let enabled = self.enabled_flag.clone();
        let waker = self.waker.clone();
        let token_thread = token.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                let tx = tx.clone();
                let token = token_thread.clone();
                let enabled = enabled.clone();
                let waker = waker.clone();
                thread::spawn(move || {
                    handle_connection(stream, &token, &enabled, &tx, &waker);
                });
            }
        });
        self.config_note = "本地 MCP 服务运行中（仅本机回环 127.0.0.1，需要本地随机令牌）".into();
    }

    pub fn linked_opencode(&self) -> bool {
        opencode_linked()
    }
}

/* ---------------- 持久化 bridge 信息 ---------------- */

fn bridge_path(dir: &Path) -> PathBuf {
    dir.join("ai-bridge.ini")
}

fn random_token() -> String {
    let mut seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15)
        ^ (std::process::id() as u64).rotate_left(17);
    let mut out = String::new();
    for _ in 0..32 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        out.push(char::from_digit(((seed & 0xf) as u32) % 16, 16).unwrap_or('0'));
    }
    out
}

fn load_or_create_bridge(dir: &Path) -> (String, Option<u16>) {
    let mut token = String::new();
    let mut port = None;
    if let Ok(text) = std::fs::read_to_string(bridge_path(dir)) {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "token" if v.trim().len() >= 16 => token = v.trim().to_string(),
                    "port" => port = v.trim().parse::<u16>().ok(),
                    _ => {}
                }
            }
        }
    }
    if token.is_empty() {
        token = random_token();
    }
    (token, port)
}

fn save_bridge(dir: &Path, port: u16, token: &str) {
    let _ = std::fs::create_dir_all(dir);
    let text = format!("port={port}\ntoken={token}\n");
    let _ = std::fs::write(bridge_path(dir), text);
}

/* ---------------- HTTP / MCP 协议处理 ---------------- */

fn read_http(stream: &mut TcpStream) -> Result<(String, String, HashMap<String, String>, Vec<u8>), String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("连接提前关闭".into());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_bytes(&buf, b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 64 * 1024 {
            return Err("请求头过大".into());
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end - 4]).to_string();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("").to_string();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if len > MAX_BODY {
        return Err("请求体过大".into());
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < len {
        let n = stream.read(&mut tmp).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(len);
    Ok((method, path, headers, body))
}

fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn write_http(stream: &mut TcpStream, status: &str, extra_headers: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n{extra_headers}Connection: close\r\n\r\n{body}",
        body.as_bytes().len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn handle_connection(
    mut stream: TcpStream,
    token: &str,
    enabled: &Arc<AtomicBool>,
    tx: &Sender<AiRequest>,
    waker: &Option<Waker>,
) {
    let Ok((method, path, headers, body)) = read_http(&mut stream) else {
        write_http(&mut stream, "400 Bad Request", "", &json!({"error":"bad request"}).to_string());
        return;
    };
    if path != "/mcp" {
        write_http(&mut stream, "404 Not Found", "", &json!({"error":"not found"}).to_string());
        return;
    }
    if method == "GET" || method == "DELETE" {
        write_http(&mut stream, "405 Method Not Allowed", "Allow: POST\r\n", "");
        return;
    }
    if method != "POST" {
        write_http(&mut stream, "405 Method Not Allowed", "Allow: POST\r\n", "");
        return;
    }
    let auth_ok = headers
        .get("authorization")
        .is_some_and(|h| h == &format!("Bearer {token}"));
    if !auth_ok {
        write_http(
            &mut stream,
            "401 Unauthorized",
            "WWW-Authenticate: Bearer realm=\"appdock\"\r\n",
            &json!({"error":"unauthorized"}).to_string(),
        );
        return;
    }
    let Ok(req) = serde_json::from_slice::<Value>(&body) else {
        write_http(
            &mut stream,
            "400 Bad Request",
            "",
            &json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}).to_string(),
        );
        return;
    };
    let id = req.get("id").cloned();
    let rpc_method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);

    // JSON-RPC notification（无 id）：按 Streamable HTTP 规范返回 202 无内容。
    if id.is_none() || rpc_method.starts_with("notifications/") {
        write_http(
            &mut stream,
            "202 Accepted",
            "Mcp-Session-Id: appdock-local\r\n",
            "",
        );
        return;
    }
    let id = id.unwrap_or(Value::Null);
    let extra = "Mcp-Session-Id: appdock-local\r\n";
    let response = match rpc_method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2025-03-26");
            json!({
                "jsonrpc":"2.0",
                "id": id,
                "result": {
                    "protocolVersion": requested,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") },
                    "instructions": "AppDock 本地控制台工具：只读查询与可撤销动作可直接使用；优先使用稳定 App ID，名称重名/模糊时先向用户确认；不要直接编辑 AppDock 配置文件。更新/卸载/结束运行必须先用 plan_* 生成计划，再调用 confirm_plan 由用户在 AppDock 原生确认框中确认，未确认前不会执行。"
                }
            })
        }
        "ping" => json!({"jsonrpc":"2.0","id":id,"result":{}}),
        "tools/list" => json!({"jsonrpc":"2.0","id":id,"result":{"tools": mcp_tools_runtime()}}),
        "tools/call" => {
            if !enabled.load(Ordering::Relaxed) {
                json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":"AppDock AI 接入已在设置中关闭"}],"isError":true}})
            } else {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                let (reply_tx, reply_rx) = sync_channel::<Result<Value, String>>(1);
                if tx.send(AiRequest { name: name.clone(), arguments, reply: reply_tx }).is_err() {
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"AppDock 主线程不可用"}})
                } else {
                    if let Some(wake) = waker {
                        wake();
                    }
                    match reply_rx.recv_timeout(Duration::from_secs(30)) {
                        Ok(Ok(value)) => {
                            let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
                            json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":text}],"isError":false}})
                        }
                        Ok(Err(err)) => {
                            json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":err}],"isError":true}})
                        }
                        Err(_) => json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"AppDock 工具执行超时"}}),
                    }
                }
            }
        }
        other => json!({
            "jsonrpc":"2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("Method not found: {other}")}
        }),
    };
    write_http(&mut stream, "200 OK", extra, &response.to_string());
}

/// 运行期 MCP 工具列表：内置 AppDock 工具 + 已启用插件通过 `mcpTools` 声明的工具。
pub fn mcp_tools_runtime() -> Vec<Value> {
    let mut tools = mcp_tools();
    tools.extend(crate::plugins::runtime_mcp_tool_values());
    tools
}

/// MCP 工具的默认权限档位（工具本身的固有属性，不随用户策略变化）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolPermission {
    /// 读取信息，不改变 AppDock 或系统状态。
    ReadOnly,
    /// 低风险直接操作（打开界面/启动软件/加组件/设置壁纸等），可撤销或无破坏。
    DirectLow,
    /// 高风险直接操作（移除/解散/重排等批量或破坏性但仍可撤销的操作）。
    DirectHigh,
    /// 默认需要用户确认（计划类、安装/卸载/更新/结束运行等）。
    Confirm,
}

impl ToolPermission {
    /// 序列化到 `settings.ini` 的稳定键名。
    pub fn key(self) -> &'static str {
        match self {
            ToolPermission::ReadOnly => "read_only",
            ToolPermission::DirectLow => "direct_low",
            ToolPermission::DirectHigh => "direct_high",
            ToolPermission::Confirm => "confirm",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ToolPermission::ReadOnly => "只读",
            ToolPermission::DirectLow => "直接执行",
            ToolPermission::DirectHigh => "谨慎执行",
            ToolPermission::Confirm => "需要确认",
        }
    }

    /// 该档位在用户策略下是否需要确认。
    pub fn needs_confirm(self, mode: McpPermissionMode) -> bool {
        match self {
            ToolPermission::ReadOnly => false,
            ToolPermission::DirectLow => false,
            ToolPermission::DirectHigh => mode != McpPermissionMode::Full,
            ToolPermission::Confirm => mode != McpPermissionMode::Full,
        }
    }
}

/// 用户的 MCP 权限策略（设置页单选，持久化到 `settings.ini` 的 `mcp_permission_mode`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpPermissionMode {
    /// 询问（默认）：DirectLow 直接执行；DirectHigh 与 Confirm 需要确认。
    Ask,
    /// 谨慎：只有 ReadOnly 与 DirectLow 直接执行；其余都需要确认。
    Cautious,
    /// 全权负责：所有工具都直接执行，包括计划类与 confirm_plan（仍保留撤销与活动记录）。
    Full,
}

impl McpPermissionMode {
    pub fn key(self) -> &'static str {
        match self {
            McpPermissionMode::Ask => "ask",
            McpPermissionMode::Cautious => "cautious",
            McpPermissionMode::Full => "full",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            McpPermissionMode::Ask => "询问（默认）",
            McpPermissionMode::Cautious => "谨慎",
            McpPermissionMode::Full => "全权负责",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            McpPermissionMode::Ask => "普通操作直接执行；移除/解散/重排与计划类操作需要你确认。",
            McpPermissionMode::Cautious => "只直接执行只读与低风险操作（加组件、设壁纸、启动软件等）；移除/解散/重排与计划类都需要确认。",
            McpPermissionMode::Full => "所有 MCP 工具都直接执行，包括更新/卸载软件、安装/卸载插件、结束运行与 confirm_plan；操作仍会记录到活动中心并按轮次可撤销。",
        }
    }

    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("full") => McpPermissionMode::Full,
            Some("cautious") => McpPermissionMode::Cautious,
            _ => McpPermissionMode::Ask,
        }
    }
}

/// 生效权限：用户按工具覆盖后的档位（仅用于显示与决策）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectivePermission {
    /// 直接执行（只读或免确认）。
    Direct,
    /// 需要用户确认。
    Confirm,
}

impl EffectivePermission {
    pub fn label(self) -> &'static str {
        match self {
            EffectivePermission::Direct => "直接执行",
            EffectivePermission::Confirm => "需要确认",
        }
    }
}

/// 单个 MCP 工具的权限总览条目（面板展示用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolPermissionEntry {
    pub name: String,
    pub title: String,
    /// 工具默认档位。
    pub permission: ToolPermission,
    /// 当前用户策略下的生效结果。
    pub effective: EffectivePermission,
    /// 用户是否对该工具设置了覆盖。
    pub overridden: bool,
    pub detail: String,
}

/// 内置 MCP 工具的权限分类（唯一来源）：面板和描述生成都看这里。
pub const MCP_TOOL_PERMISSIONS: &[(&str, &str, ToolPermission, &str)] = &[
    ("overview", "整体概况", ToolPermission::ReadOnly, "读取扫描状态、软件数量与最近错误"),
    ("list_apps", "软件列表", ToolPermission::ReadOnly, "查询已安装软件"),
    ("get_app", "软件详情", ToolPermission::ReadOnly, "读取单个软件信息"),
    ("list_updates", "可更新列表", ToolPermission::ReadOnly, "读取可用更新"),
    ("list_recent_errors", "最近错误", ToolPermission::ReadOnly, "读取活动中心错误"),
    ("get_console_layout", "桌面布局", ToolPermission::ReadOnly, "读取控制台桌面布局"),
    ("list_widgets", "组件列表", ToolPermission::ReadOnly, "列出可添加的小组件"),
    ("list_plugins", "插件列表", ToolPermission::ReadOnly, "列出已安装插件"),
    ("get_plugin", "插件详情", ToolPermission::ReadOnly, "读取单个插件信息"),
    ("scan_plugin_source", "扫描插件来源", ToolPermission::ReadOnly, "扫描本地/GitHub 插件但不安装"),
    ("launch_app", "启动软件", ToolPermission::DirectLow, "启动指定软件"),
    ("open_app_detail", "打开软件详情", ToolPermission::DirectLow, "打开软件详情弹窗"),
    ("open_app_folder", "打开安装目录", ToolPermission::DirectLow, "在资源管理器中打开目录"),
    ("scan_apps", "扫描软件", ToolPermission::DirectLow, "触发重新扫描本机软件"),
    ("check_updates", "检查更新", ToolPermission::DirectLow, "触发检查软件更新"),
    ("set_dock_pin", "固定/移出 Dock", ToolPermission::DirectLow, "把软件移到 Dock 或移出"),
    ("add_app_to_desktop", "添加桌面软件", ToolPermission::DirectLow, "把软件放到控制台桌面"),
    ("add_widget", "添加桌面组件", ToolPermission::DirectLow, "直接把组件加到控制台桌面"),
    ("set_wallpaper", "设置壁纸", ToolPermission::DirectLow, "设置控制台背景"),
    ("open_plugin_folder", "打开插件目录", ToolPermission::DirectLow, "在资源管理器中打开插件目录"),
    ("reload_plugins", "重新加载插件", ToolPermission::DirectLow, "重新扫描并加载插件"),
    ("set_plugin_enabled", "启用/禁用插件", ToolPermission::DirectLow, "切换插件启用状态"),
    ("remove_app_from_desktop", "移除桌面软件", ToolPermission::DirectHigh, "从桌面移除软件（可撤销）"),
    ("remove_widget", "移除桌面组件", ToolPermission::DirectHigh, "从桌面移除组件（可撤销）"),
    ("rename_folder", "重命名文件夹", ToolPermission::DirectHigh, "重命名桌面文件夹"),
    ("dissolve_folder", "解散文件夹", ToolPermission::DirectHigh, "解散桌面文件夹（可撤销）"),
    ("apply_console_order", "整理排序", ToolPermission::DirectHigh, "dry_run=false 时按顺序整理桌面"),
    ("plan_add_widget", "计划添加组件", ToolPermission::Confirm, "生成确认计划（旧接口）"),
    ("plan_merge_apps_to_folder", "计划合并文件夹", ToolPermission::Confirm, "生成合并计划并确认"),
    ("plan_install_plugin", "计划安装插件", ToolPermission::Confirm, "生成安装计划并确认"),
    ("plan_update_plugin", "计划更新插件", ToolPermission::Confirm, "生成更新计划并确认"),
    ("plan_uninstall_plugin", "计划卸载插件", ToolPermission::Confirm, "生成卸载计划并确认"),
    ("plan_updates", "计划更新软件", ToolPermission::Confirm, "生成更新计划并确认"),
    ("plan_uninstall_app", "计划卸载软件", ToolPermission::Confirm, "生成卸载计划并确认"),
    ("plan_stop_app", "计划结束软件", ToolPermission::Confirm, "生成结束运行计划并确认"),
    ("confirm_plan", "提交计划", ToolPermission::Confirm, "把计划交给用户确认"),
];

/// 查询内置工具默认权限；未知名字落到 `Confirm`（最保守）。
pub fn builtin_tool_permission(name: &str) -> ToolPermission {
    MCP_TOOL_PERMISSIONS
        .iter()
        .find(|(n, ..)| *n == name)
        .map(|(_, _, permission, _)| *permission)
        .unwrap_or(ToolPermission::Confirm)
}

/// 按工具覆盖设置：`name -> "direct" | "confirm"`（`settings.ini` 的 `mcp_tool_override_<name>`）。
/// 未覆盖时返回 `None`，由工具默认档位 + 全局策略决定。
pub fn tool_override(raw: Option<&str>) -> Option<EffectivePermission> {
    match raw.map(str::trim) {
        Some("direct") => Some(EffectivePermission::Direct),
        Some("confirm") => Some(EffectivePermission::Confirm),
        _ => None,
    }
}

/// 生效权限：覆盖优先，其次按默认档位 + 全局策略。
pub fn resolve_effective(
    _name: &str,
    permission: ToolPermission,
    mode: McpPermissionMode,
    override_value: Option<&str>,
) -> EffectivePermission {
    // 只读工具永远直接执行；覆盖也不能把它变成需要确认（没有意义且容易误导）。
    if permission == ToolPermission::ReadOnly {
        return EffectivePermission::Direct;
    }
    if let Some(o) = tool_override(override_value) {
        return o;
    }
    if permission.needs_confirm(mode) {
        EffectivePermission::Confirm
    } else {
        EffectivePermission::Direct
    }
}

/// 一个工具在用户面板中的一行：默认档位、生效结果、覆盖值。
pub fn tool_permission_overview(
    mode: McpPermissionMode,
    overrides: &std::collections::HashMap<String, String>,
) -> Vec<ToolPermissionEntry> {
    let mut out: Vec<ToolPermissionEntry> = MCP_TOOL_PERMISSIONS
        .iter()
        .map(|(name, title, permission, detail)| {
            let raw = overrides.get(*name).map(String::as_str);
            ToolPermissionEntry {
                name: (*name).to_string(),
                title: (*title).to_string(),
                permission: *permission,
                effective: resolve_effective(name, *permission, mode, raw),
                overridden: tool_override(raw).is_some(),
                detail: (*detail).to_string(),
            }
        })
        .collect();
    let disabled = crate::plugins::load_disabled_plugin_ids();
    for entry in appdock_core::plugins::discover_plugins() {
        let Some(manifest) = entry.manifest else {
            continue;
        };
        if disabled.contains(&manifest.id) {
            continue;
        }
        for tool in &manifest.mcp_tools {
            let name = crate::plugins::mcp_tool_host_name(&manifest.id, &tool.name);
            let permission = if tool.read_only {
                ToolPermission::ReadOnly
            } else {
                ToolPermission::DirectLow
            };
            let raw = overrides.get(&name).map(String::as_str);
            out.push(ToolPermissionEntry {
                name,
                title: format!("{}（{}）", tool.title, manifest.name),
                permission,
                effective: resolve_effective("", permission, mode, raw),
                overridden: tool_override(raw).is_some(),
                detail: if tool.description.is_empty() {
                    format!("插件 {} 提供的工具", manifest.id)
                } else {
                    format!("插件 {}：{}", manifest.id, tool.description)
                },
            });
        }
    }
    out
}

fn tool(
    name: &str,
    _permission: ToolPermission,
    description: &str,
    read_only: bool,
    destructive: bool,
    schema: Value,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema,
        "annotations": {
            "readOnlyHint": read_only,
            "destructiveHint": destructive,
            "openWorldHint": false
        }
    })
}

pub fn mcp_tools() -> Vec<Value> {
    let app_id = json!({"type":"string","description":"AppDock 的稳定软件 ID（来自 list_apps）"});
    let plugin_id = json!({"type":"string","description":"已安装插件的稳定 ID（来自 list_plugins / scan_plugin_source）"});
    let plugin_source = json!({"type":"string","description":"本地插件目录路径或 GitHub 地址（owner/repo、仓库 URL 或 /tree/<ref>/<subdir>）"});
    let no_args = json!({"type":"object","properties":{},"additionalProperties":false});
    vec![
        tool(
            "overview",
    ToolPermission::ReadOnly,
            "获取 AppDock 整体概况：扫描状态、软件总数、运行中/可更新数量、当前页面、最近错误摘要。",
            true,
            false,
            no_args.clone(),
        ),
        tool(
            "list_apps",
    ToolPermission::ReadOnly,
            "按名称/发布者/分类/ID 查询已安装软件，可按运行中、可更新、最近启动筛选，分页返回。",
            true,
            false,
            json!({
                "type":"object",
                "properties":{
                    "query":{"type":"string","description":"可选：按名称、发布者、分类或 ID 模糊筛选"},
                    "filter":{"type":"string","enum":["all","running","updatable","recent"],"description":"可选筛选，默认 all"},
                    "limit":{"type":"integer","minimum":1,"maximum":100,"description":"返回数量上限，默认 30"},
                    "offset":{"type":"integer","minimum":0,"description":"分页偏移，默认 0"}
                },
                "additionalProperties":false
            }),
        ),
        tool(
            "get_app",
    ToolPermission::ReadOnly,
            "获取单个软件的详细信息（版本、大小、状态、安装目录、启动/卸载能力、是否在桌面/在 Dock）。",
            true,
            false,
            json!({"type":"object","properties":{"app_id": app_id},"required":["app_id"],"additionalProperties":false}),
        ),
        tool(
            "list_updates",
    ToolPermission::ReadOnly,
            "列出当前可更新软件（winget 条目）及更新进行中/排队状态。",
            true,
            false,
            no_args.clone(),
        ),
        tool(
            "list_recent_errors",
    ToolPermission::ReadOnly,
            "列出活动中心最近的警告/错误消息，用于解释扫描、更新、启动等问题。",
            true,
            false,
            no_args.clone(),
        ),
        tool(
            "get_console_layout",
    ToolPermission::ReadOnly,
            "读取控制台桌面布局摘要：各页对象类型/位置/尺寸、Dock 固定项、壁纸与遮罩。",
            true,
            false,
            no_args.clone(),
        ),
        tool(
            "launch_app",
    ToolPermission::DirectLow,
            "启动指定 App（已在运行或正在启动/更新/卸载时不会重复启动，返回当前状态）。",
            false,
            false,
            json!({"type":"object","properties":{"app_id": app_id},"required":["app_id"],"additionalProperties":false}),
        ),
        tool(
            "open_app_detail",
    ToolPermission::DirectLow,
            "在 AppDock 中打开指定软件的详情弹窗。",
            false,
            false,
            json!({"type":"object","properties":{"app_id": app_id},"required":["app_id"],"additionalProperties":false}),
        ),
        tool(
            "open_app_folder",
    ToolPermission::DirectLow,
            "打开指定软件的安装目录。",
            false,
            false,
            json!({"type":"object","properties":{"app_id": app_id},"required":["app_id"],"additionalProperties":false}),
        ),
        tool(
            "scan_apps",
    ToolPermission::DirectLow,
            "触发重新扫描本机已安装软件（结果进入活动中心任务）。",
            false,
            false,
            no_args.clone(),
        ),
        tool(
            "check_updates",
    ToolPermission::DirectLow,
            "触发检查软件更新（结果进入更新中心与活动中心任务）。",
            false,
            false,
            no_args.clone(),
        ),
        tool(
            "set_dock_pin",
    ToolPermission::DirectLow,
            "把软件移到控制台底部 Dock 存放，或从 Dock 移出并放回桌面（不设数量上限；同一软件不会同时出现在桌面和 Dock）。",
            false,
            false,
            json!({
                "type":"object",
                "properties":{
                    "app_id": app_id,
                    "pinned":{"type":"boolean","description":"true 移到 Dock，false 移出 Dock 并放回桌面"}
                },
                "required":["app_id","pinned"],
                "additionalProperties":false
            }),
        ),
        tool(
            "add_app_to_desktop",
    ToolPermission::DirectLow,
            "把指定 App 放到控制台桌面（若它在底部 Dock 中则同时移出 Dock）。",
            false,
            false,
            json!({"type":"object","properties":{"app_id": app_id},"required":["app_id"],"additionalProperties":false}),
        ),
        tool(
            "list_widgets",
    ToolPermission::ReadOnly,
            "列出可添加到控制台桌面的小组件（内置 / 外部插件 / 系统功能卡）及当前桌面数量，返回 widget key、标题、图标、默认与最小尺寸。",
            true,
            false,
            no_args.clone(),
        ),
        tool(
            "add_widget",
    ToolPermission::DirectLow,
            "把小组件直接添加到控制台桌面（直接生效，可撤销；不需要确认）。widget 来自 list_widgets 的 key（如 \"system\"、\"core.dev-projects:projects\"、\"notes.notes:notes\"、\"crypto.ticker:ticker\"）。重复添加会按实例再放一个。",
            false,
            false,
            json!({
                "type":"object",
                "properties":{
                    "widget":{"type":"string","description":"list_widgets 返回的 widget key"}
                },
                "required":["widget"],
                "additionalProperties":false
            }),
        ),
        tool(
            "plan_add_widget",
    ToolPermission::Confirm,
            "旧接口：生成添加小组件的确认计划（需用户确认）。新代码请改用 add_widget 直接添加。",
            false,
            false,
            json!({
                "type":"object",
                "properties":{
                    "widget":{"type":"string","description":"list_widgets 返回的 widget key"}
                },
                "required":["widget"],
                "additionalProperties":false
            }),
        ),
        tool(
            "remove_app_from_desktop",
    ToolPermission::DirectHigh,
            "从控制台桌面移除指定 App（仅移出桌面，可在 AppDock 撤销条撤销；不卸载软件）。",
            false,
            false,
            json!({"type":"object","properties":{"app_id": app_id},"required":["app_id"],"additionalProperties":false}),
        ),
        tool(
            "rename_folder",
    ToolPermission::DirectHigh,
            "重命名控制台桌面上的文件夹（1–24 个字符）。",
            false,
            false,
            json!({
                "type":"object",
                "properties":{
                    "folder_id":{"type":"integer","description":"文件夹桌面项 ID（来自 get_console_layout）"},
                    "name":{"type":"string","description":"新名称（1–24 个字符）"}
                },
                "required":["folder_id","name"],
                "additionalProperties":false
            }),
        ),
        tool(
            "dissolve_folder",
    ToolPermission::DirectHigh,
            "解散控制台桌面上的文件夹，把成员还原为桌面 App（可在 AppDock 撤销条撤销）。",
            false,
            true,
            json!({
                "type":"object",
                "properties":{"folder_id":{"type":"integer"}},
                "required":["folder_id"],
                "additionalProperties":false
            }),
        ),
        tool(
            "remove_widget",
    ToolPermission::DirectHigh,
            "从控制台桌面移除一个小组件 / 系统功能卡（可在 AppDock 撤销条撤销）。",
            false,
            true,
            json!({
                "type":"object",
                "properties":{"item_id":{"type":"integer","description":"桌面项 ID（来自 get_console_layout）"}},
                "required":["item_id"],
                "additionalProperties":false
            }),
        ),
        tool(
            "set_wallpaper",
    ToolPermission::DirectLow,
            "设置控制台背景：source（0 系统壁纸 / 1 纯色背景 / 2 自定义图片）与 brightness（0 清亮 / 1 标准 / 2 柔和）；可传 custom_path 指定本地自定义图片路径；兼容旧参数 variant/soft；即时生效并保存。",
            false,
            false,
            json!({
                "type":"object",
                "properties":{
                    "source":{"type":"integer","minimum":0,"maximum":2,"description":"0=系统壁纸，1=纯色背景，2=自定义图片"},
                    "brightness":{"type":"integer","minimum":0,"maximum":2,"description":"0=清亮，1=标准，2=柔和"},
                    "custom_path":{"type":"string","description":"source=2 时使用的本地图片路径（png/jpg/jpeg/bmp/webp）"},
                    "variant":{"type":"integer","minimum":0,"maximum":3,"description":"旧参数：0 标准 / 1 通透 / 2 纯色 / 3 自定义图片"},
                    "soft":{"type":"boolean","description":"旧参数：true=柔和，false=清透"}
                },
                "additionalProperties":false
            }),
        ),
        tool(
            "apply_console_order",
    ToolPermission::DirectHigh,
            "预览或应用控制台桌面对象顺序（排序）。默认 dry_run=true 在主界面显示落位预览并返回每页紧凑度；dry_run=false 生成原生确认计划，确认后应用且可按轮次撤销。支持 page 限定单页、allow_cross_page=false 禁止跨页、lock_items 锁定指定桌面项位置。",
            false,
            false,
            json!({
                "type":"object",
                "properties":{
                    "order":{"type":"array","items":{"type":"integer"},"description":"目标顺序：默认需给出全部桌面项 ID 的完整排列；指定 page 时给出该页 item_id 的排列"},
                    "dry_run":{"type":"boolean","description":"默认 true 仅显示落位预览；false 生成确认计划"},
                    "page":{"type":"integer","minimum":0,"description":"可选：只整理指定页（从 0 开始），保持其他页不变"},
                    "allow_cross_page":{"type":"boolean","description":"false 时保持每个桌面项所在页不变"},
                    "lock_items":{"type":"array","items":{"type":"integer"},"description":"可选：这些 item_id 保持当前槽位不动"}
                },
                "required":["order"],
                "additionalProperties":false
            }),
        ),
        tool(
            "plan_merge_apps_to_folder",
    ToolPermission::Confirm,
            "为把多个桌面 App 合并成一个文件夹生成计划（不执行）。必须至少 2 个 App 桌面项 item_id（来自 get_console_layout），再调用 confirm_plan 由用户在 AppDock 原生弹窗确认后执行。",
            true,
            false,
            json!({
                "type":"object",
                "properties":{
                    "app_ids":{"type":"array","items":{"type":"integer"},"minItems":2,"description":"要合并的 App 桌面项 item_id（至少 2 个）"},
                    "name":{"type":"string","description":"可选：新文件夹名称（1–24 个字符）"}
                },
                "required":["app_ids"],
                "additionalProperties":false
            }),
        ),
        tool(
            "list_plugins",
    ToolPermission::ReadOnly,
            "列出已安装的外部插件（ID、名称、版本、启用状态、来源、安装目录、提供能力）。",
            true,
            false,
            json!({
                "type":"object",
                "properties":{
                    "query":{"type":"string","description":"可选：按插件 ID、名称或简介模糊筛选"}
                },
                "additionalProperties":false
            }),
        ),
        tool(
            "get_plugin",
    ToolPermission::ReadOnly,
            "获取单个已安装插件的详情（清单信息、来源、安装目录、数据目录、宿主级设置与各项能力）。",
            true,
            false,
            json!({"type":"object","properties":{"plugin_id":plugin_id},"required":["plugin_id"],"additionalProperties":false}),
        ),
        tool(
            "scan_plugin_source",
    ToolPermission::ReadOnly,
            "扫描本地目录或 GitHub 地址中的全部插件但不安装，返回每个插件的 ID、版本、能力及是否已安装/可更新状态。",
            true,
            false,
            json!({"type":"object","properties":{"source":plugin_source},"required":["source"],"additionalProperties":false}),
        ),
        tool(
            "open_plugin_folder",
    ToolPermission::DirectLow,
            "在文件管理器中打开指定已安装插件的安装目录。",
            false,
            false,
            json!({"type":"object","properties":{"plugin_id":plugin_id},"required":["plugin_id"],"additionalProperties":false}),
        ),
        tool(
            "reload_plugins",
    ToolPermission::DirectLow,
            "重新扫描并加载已安装插件（用于本地开发目录或手动修改插件文件后）。",
            false,
            false,
            no_args.clone(),
        ),
        tool(
            "set_plugin_enabled",
    ToolPermission::DirectLow,
            "启用或禁用指定已安装插件（宿主级设置，直接生效并持久化）。",
            false,
            false,
            json!({
                "type":"object",
                "properties":{
                    "plugin_id":plugin_id,
                    "enabled":{"type":"boolean","description":"true 启用，false 禁用"}
                },
                "required":["plugin_id","enabled"],
                "additionalProperties":false
            }),
        ),
        tool(
            "plan_install_plugin",
    ToolPermission::Confirm,
            "为从本地目录或 GitHub 地址安装插件生成计划（不执行）。来源包含多个插件时必须指定 plugin_id；必须再调用 confirm_plan 由用户确认后才会下载/复制安装。",
            true,
            false,
            json!({
                "type":"object",
                "properties":{
                    "source":plugin_source,
                    "plugin_id":{"type":"string","description":"可选：来源包含多个插件时指定要安装的插件 ID"}
                },
                "required":["source"],
                "additionalProperties":false
            }),
        ),
        tool(
            "plan_update_plugin",
    ToolPermission::Confirm,
            "为更新已安装的 GitHub 来源插件生成计划（先读取最新清单校验版本）；必须再调用 confirm_plan 由用户确认后才会下载安装。",
            true,
            false,
            json!({"type":"object","properties":{"plugin_id":plugin_id},"required":["plugin_id"],"additionalProperties":false}),
        ),
        tool(
            "plan_uninstall_plugin",
    ToolPermission::Confirm,
            "为卸载已安装的受管插件生成计划（不执行）；必须再调用 confirm_plan 由用户确认后才会删除插件目录。",
            true,
            false,
            json!({"type":"object","properties":{"plugin_id":plugin_id},"required":["plugin_id"],"additionalProperties":false}),
        ),
        tool(
            "plan_updates",
    ToolPermission::Confirm,
            "为软件更新生成计划（不执行）。返回 plan_id 与影响清单；必须再调用 confirm_plan，由用户在 AppDock 原生弹窗确认后才会执行。",
            true,
            false,
            json!({
                "type":"object",
                "properties":{
                    "winget_ids":{"type":"array","items":{"type":"string"},"description":"要更新的 winget_id 列表（来自 list_updates）"},
                    "all":{"type":"boolean","description":"true 表示全部当前可更新且空闲的软件"}
                },
                "additionalProperties":false
            }),
        ),
        tool(
            "plan_uninstall_app",
    ToolPermission::Confirm,
            "为卸载软件生成计划（不执行）。必须再调用 confirm_plan，由用户在 AppDock 原生弹窗确认后才会运行软件自带卸载程序。",
            true,
            false,
            json!({"type":"object","properties":{"app_id":app_id},"required":["app_id"],"additionalProperties":false}),
        ),
        tool(
            "plan_stop_app",
    ToolPermission::Confirm,
            "为结束运行中的软件生成计划（不执行）。必须再调用 confirm_plan，由用户在 AppDock 原生弹窗确认后才会结束运行。",
            true,
            false,
            json!({"type":"object","properties":{"app_id":app_id},"required":["app_id"],"additionalProperties":false}),
        ),
        tool(
            "confirm_plan",
    ToolPermission::Confirm,
            "提交已生成的高影响计划：在 AppDock 打开原生确认弹窗并等待用户确认/取消（返回 pending_confirmation，不立即执行）。同一计划只能确认一次；外部 OpenCode 的自动授权不能绕过 AppDock 确认。",
            false,
            true,
            json!({"type":"object","properties":{"plan_id":{"type":"string"}},"required":["plan_id"],"additionalProperties":false}),
        ),
    ]
}

/* ---------------- OpenCode 全局配置接入（mcp.servers.appdock） ---------------- */

pub fn opencode_config_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)?;
    let dir = home.join(".config").join("opencode");
    let jsonc = dir.join("opencode.jsonc");
    if jsonc.exists() {
        Some(jsonc)
    } else {
        Some(dir.join("opencode.json"))
    }
}

fn load_opencode_config(path: &Path) -> Result<Value, String> {
    if !path.exists() {
        return Ok(json!({
            "$schema": "https://opencode.ai/config.json"
        }));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("读取 OpenCode 配置失败（{}）：{e}", path.display()))?;
    if text.trim().is_empty() {
        return Ok(json!({"$schema": "https://opencode.ai/config.json"}));
    }
    serde_json::from_str::<Value>(&text).map_err(|e| {
        format!(
            "OpenCode 配置不是纯 JSON，无法安全自动修改（{}）：{e}。请手动在 mcp.servers.appdock 添加远程 MCP，或使用 opencode mcp add。",
            path.display()
        )
    })
}

fn save_opencode_config(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建 OpenCode 配置目录（{}）：{e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("写入 OpenCode 配置失败（{}）：{e}", path.display()))
}

pub fn opencode_linked() -> bool {
    let Some(path) = opencode_config_path() else {
        return false;
    };
    let Ok(cfg) = load_opencode_config(&path) else {
        return false;
    };
    cfg.pointer("/mcp/servers/appdock")
        .and_then(|v| v.get("url"))
        .and_then(|v| v.as_str())
        .is_some()
}

pub fn link_opencode(url: &str, token: &str) -> Result<String, String> {
    let Some(path) = opencode_config_path() else {
        return Err("找不到用户主目录，无法定位 OpenCode 配置".into());
    };
    let mut cfg = load_opencode_config(&path)?;
    let obj = cfg.as_object_mut().ok_or_else(|| "OpenCode 配置根节点不是对象".to_string())?;
    obj.entry("$schema".to_string())
        .or_insert_with(|| json!("https://opencode.ai/config.json"));
    let mcp = obj
        .entry("mcp".to_string())
        .or_insert_with(|| json!({}));
    let mcp_obj = mcp.as_object_mut().ok_or_else(|| "OpenCode 配置 mcp 字段不是对象".to_string())?;
    let servers = mcp_obj
        .entry("servers".to_string())
        .or_insert_with(|| json!({}));
    let servers_obj = servers
        .as_object_mut()
        .ok_or_else(|| "OpenCode 配置 mcp.servers 不是对象".to_string())?;
    servers_obj.insert(
        "appdock".to_string(),
        json!({
            "type": "remote",
            "url": url,
            "oauth": false,
            "codemode": false,
            "protocol": "legacy",
            "headers": { "Authorization": format!("Bearer {token}") }
        }),
    );
    save_opencode_config(&path, &cfg)?;
    Ok(format!("已将 AppDock 接入 OpenCode 全局配置：{}", path.display()))
}

pub fn unlink_opencode() -> Result<String, String> {
    let Some(path) = opencode_config_path() else {
        return Err("找不到用户主目录，无法定位 OpenCode 配置".into());
    };
    if !path.exists() {
        return Ok("OpenCode 配置尚不存在，无需断开".into());
    }
    let mut cfg = load_opencode_config(&path)?;
    let removed = cfg
        .pointer_mut("/mcp/servers")
        .and_then(|v| v.as_object_mut())
        .and_then(|servers| servers.remove("appdock"))
        .is_some();
    if removed {
        save_opencode_config(&path, &cfg)?;
        Ok(format!("已从 OpenCode 配置移除 AppDock：{}", path.display()))
    } else {
        Ok("OpenCode 配置中没有 AppDock 接入项".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(port: u16, token: &str, body: &str) -> String {
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    }

    #[test]
    fn mcp_tools_include_plugin_management_tools() {
        let tools = mcp_tools();
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|tool| tool.get("name").and_then(Value::as_str))
            .collect();
        for expected in [
            "list_plugins",
            "get_plugin",
            "scan_plugin_source",
            "set_plugin_enabled",
            "open_plugin_folder",
            "reload_plugins",
            "plan_install_plugin",
            "plan_update_plugin",
            "plan_uninstall_plugin",
        ] {
            assert!(names.contains(&expected), "missing MCP tool: {expected}");
        }
    }

    #[test]
    fn mcp_http_initialize_tools_list_and_auth() {
        let dir = std::env::temp_dir().join(format!("appdock-ai-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut state = AiState::default();
        state.start(&dir);
        let port = state.port.expect("bridge must bind");
        let token = state.token.clone();

        let init = post(
            port,
            &token,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
        );
        assert!(init.contains("200 OK"), "{init}");
        assert!(init.contains("\"serverInfo\""), "{init}");
        assert!(init.contains("Mcp-Session-Id"), "{init}");

        let list = post(
            port,
            &token,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        );
        assert!(list.contains("200 OK"), "{list}");
        assert!(list.contains("list_apps") && list.contains("launch_app"), "{list}");
        assert!(list.contains("remove_app_from_desktop"), "{list}");

        let bad = post(port, "wrong-token", r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#);
        assert!(bad.contains("401 Unauthorized"), "{bad}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn permission_resolution_follows_mode_and_override() {
        use std::collections::HashMap;
        let ask = McpPermissionMode::Ask;
        let cautious = McpPermissionMode::Cautious;
        let full = McpPermissionMode::Full;

        // 默认询问：只读 / 低风险直接执行；高风险与计划类需要确认
        assert_eq!(resolve_effective("overview", ToolPermission::ReadOnly, ask, None), EffectivePermission::Direct);
        assert_eq!(resolve_effective("add_widget", ToolPermission::DirectLow, ask, None), EffectivePermission::Direct);
        assert_eq!(resolve_effective("remove_widget", ToolPermission::DirectHigh, ask, None), EffectivePermission::Confirm);
        assert_eq!(resolve_effective("plan_updates", ToolPermission::Confirm, ask, None), EffectivePermission::Confirm);

        // 谨慎：低风险也直接执行，高风险仍需确认（除覆盖）
        assert_eq!(resolve_effective("add_widget", ToolPermission::DirectLow, cautious, None), EffectivePermission::Direct);
        assert_eq!(resolve_effective("remove_app_from_desktop", ToolPermission::DirectHigh, cautious, None), EffectivePermission::Confirm);

        // 全权负责：全部直接执行
        assert_eq!(resolve_effective("plan_updates", ToolPermission::Confirm, full, None), EffectivePermission::Direct);
        assert_eq!(resolve_effective("confirm_plan", ToolPermission::Confirm, full, None), EffectivePermission::Direct);

        // 覆盖优先于默认与全局策略
        assert_eq!(resolve_effective("plan_updates", ToolPermission::Confirm, ask, Some("direct")), EffectivePermission::Direct);
        assert_eq!(resolve_effective("add_widget", ToolPermission::DirectLow, full, Some("confirm")), EffectivePermission::Confirm);
        assert_eq!(resolve_effective("overview", ToolPermission::ReadOnly, full, Some("confirm")), EffectivePermission::Direct);

        // 面板总览反映覆盖与生效结果
        let mut overrides = HashMap::new();
        overrides.insert("plan_updates".to_string(), "direct".to_string());
        overrides.insert("add_widget".to_string(), "confirm".to_string());
        let rows = tool_permission_overview(ask, &overrides);
        let row = |name: &str| rows.iter().find(|r| r.name == name).cloned().expect("tool row");
        assert_eq!(row("plan_updates").effective, EffectivePermission::Direct);
        assert!(row("plan_updates").overridden);
        assert_eq!(row("add_widget").effective, EffectivePermission::Confirm);
        assert_eq!(row("remove_widget").effective, EffectivePermission::Confirm);
        assert!(!row("remove_widget").overridden);
        assert_eq!(row("remove_widget").permission, ToolPermission::DirectHigh);
    }
}
