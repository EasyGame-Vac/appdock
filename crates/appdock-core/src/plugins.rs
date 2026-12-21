//! 插件系统核心：插件清单、发现、外部进程协议（stdin/stdout JSON）与声明式 UI 校验。
//!
//! 插件是本地受信任的外部进程（Node / Python / exe 均可），AppDock 只通过 `plugin.json`
//! 与协议 JSON 交互，不加载动态库、不嵌入脚本引擎。

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const PLUGIN_API_VERSION: u32 = 1;
pub const PLUGIN_UI_MAX_NODES: usize = 500;
pub const PLUGIN_UI_MAX_DEPTH: usize = 12;
pub const PLUGIN_TEXT_MAX_CHARS: usize = 4096;

/// 声明式 UI 可用的内置图标名白名单（与 UI 层 `icons` 映射保持一致）。
pub const ALLOWED_ICONS: &[&str] = &[
    "terminal",
    "folder",
    "refresh",
    "play",
    "stop",
    "download",
    "note",
    "music",
    "grid",
    "sparkle",
    "info",
    "shield",
    "close",
    "plus",
    "arrow-right",
    "arrow-left",
    "console",
    "updates",
    "activity",
    "clock",
    "system",
    "code",
    "design",
    "media",
    "gamepad",
    "monitor",
    "sun",
    "moon",
    "gear",
    "bell",
    "search",
    "check",
    "trash",
    "volume",
    "volume-off",
    "pin",
    "prev",
    "next",
    "pause",
];

/* ---------------- 清单（plugin.json） ---------------- */

#[derive(Clone, Debug, PartialEq)]
pub struct PluginWidgetDef {
    pub id: String,
    pub title: String,
    pub description: String,
    pub icon: String,
    pub min_w: u8,
    pub min_h: u8,
    pub default_w: u8,
    pub default_h: u8,
    pub refresh_secs: f64,
}

#[derive(Clone, Debug)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub api_version: u32,
    pub entry: Vec<String>,
    pub widgets: Vec<PluginWidgetDef>,
    pub dir: PathBuf,
}

impl PluginManifest {
    pub fn widget(&self, widget_id: &str) -> Option<&PluginWidgetDef> {
        self.widgets.iter().find(|w| w.id == widget_id)
    }

    pub fn widget_title(&self, widget_id: &str) -> String {
        self.widget(widget_id)
            .map(|w| w.title.clone())
            .unwrap_or_else(|| widget_id.to_string())
    }
}

#[derive(Clone, Debug)]
pub struct PluginCatalogEntry {
    pub dir: PathBuf,
    /// 清单解析成功时存在。
    pub manifest: Option<PluginManifest>,
    /// 目录 / 清单 / 版本不合法时的明确错误。
    pub error: Option<String>,
}

/// 默认插件目录：`%APPDATA%\AppDock\plugins`（与其他 AppDock 配置同目录）。
pub fn default_plugins_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("AppDock").join("plugins")
}

/// 插件搜索目录：默认目录 + 环境变量 `APPDOCK_PLUGIN_DIRS`（平台路径分隔符分隔）。
pub fn plugin_search_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![default_plugins_dir()];
    if let Some(raw) = std::env::var_os("APPDOCK_PLUGIN_DIRS") {
        for path in std::env::split_paths(&raw) {
            if !path.as_os_str().is_empty() && !dirs.iter().any(|d| d == &path) {
                dirs.push(path);
            }
        }
    }
    dirs
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !s.starts_with('.')
}

fn parse_u8_field(v: &Value, key: &str, default: u8, min: u8, max: u8) -> Result<u8, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(x) => {
            let n = x
                .as_u64()
                .ok_or_else(|| format!("字段 {key} 必须是整数"))?;
            if n < min as u64 || n > max as u64 {
                return Err(format!("字段 {key} 超出范围（{min}..={max}）"));
            }
            Ok(n as u8)
        }
    }
}

pub fn parse_manifest(value: &Value, dir: &Path) -> Result<PluginManifest, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "plugin.json 顶层必须是对象".to_string())?;
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| valid_id(s))
        .ok_or_else(|| "plugin.json 缺少合法 id（只允许字母数字、点、下划线、中划线）".to_string())?;
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "plugin.json 缺少 name".to_string())?;
    let version = obj
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("0.0.0")
        .trim()
        .to_string();
    let description = obj
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let author = obj
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let api_version = obj
        .get("apiVersion")
        .and_then(Value::as_u64)
        .ok_or_else(|| "plugin.json 缺少 apiVersion".to_string())? as u32;
    if api_version != PLUGIN_API_VERSION {
        return Err(format!(
            "不支持的插件 API 版本 {api_version}（当前 AppDock 支持 {PLUGIN_API_VERSION}）"
        ));
    }
    let entry_arr = obj
        .get("entry")
        .and_then(Value::as_array)
        .ok_or_else(|| "plugin.json 缺少 entry 数组".to_string())?;
    let mut entry: Vec<String> = Vec::new();
    for item in entry_arr {
        let part = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "entry 必须是非空字符串数组".to_string())?;
        entry.push(part.to_string());
    }
    if entry.is_empty() {
        return Err("entry 不能为空（例如 [\"node\", \"main.js\"]）".into());
    }

    let widgets_arr = obj
        .get("widgets")
        .and_then(Value::as_array)
        .ok_or_else(|| "plugin.json 缺少 widgets 数组".to_string())?;
    let mut widgets: Vec<PluginWidgetDef> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    for item in widgets_arr {
        let wid = item
            .get("id")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| valid_id(s))
            .ok_or_else(|| "widget 缺少合法 id".to_string())?;
        if !seen_ids.insert(wid.clone()) {
            return Err(format!("widget id 重复：{wid}"));
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("widget {wid} 缺少 title"))?;
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let icon = item
            .get("icon")
            .and_then(Value::as_str)
            .unwrap_or("sparkle")
            .trim()
            .to_string();
        if !ALLOWED_ICONS.contains(&icon.as_str()) {
            return Err(format!("widget {wid} 使用了未知图标：{icon}"));
        }
        let min_w = parse_u8_field(item, "minW", 2, 1, 8)?;
        let min_h = parse_u8_field(item, "minH", 2, 1, 6)?;
        let default_w = parse_u8_field(item, "defaultW", min_w.max(4), min_w, 8)?;
        let default_h = parse_u8_field(item, "defaultH", min_h.max(2), min_h, 6)?;
        let refresh_secs = match item.get("refreshSecs") {
            None | Some(Value::Null) => 0.0,
            Some(x) => {
                let n = x
                    .as_f64()
                    .ok_or_else(|| format!("widget {wid} 的 refreshSecs 必须是数字"))?;
                if !(0.0..=3600.0).contains(&n) {
                    return Err(format!("widget {wid} 的 refreshSecs 超出范围（0..=3600）"));
                }
                n
            }
        };
        widgets.push(PluginWidgetDef {
            id: wid,
            title,
            description,
            icon,
            min_w,
            min_h,
            default_w,
            default_h,
            refresh_secs,
        });
    }

    Ok(PluginManifest {
        id,
        name,
        version,
        description,
        author,
        api_version,
        entry,
        widgets,
        dir: dir.to_path_buf(),
    })
}

pub fn load_manifest_from_dir(dir: &Path) -> Result<PluginManifest, String> {
    let path = dir.join("plugin.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("无法读取 {}：{e}", path.display()))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{} 不是合法 JSON：{e}", path.display()))?;
    parse_manifest(&value, dir)
}

fn scan_candidate_dirs(root: &Path, explicit: bool, out: &mut Vec<PathBuf>) -> Option<String> {
    if root.join("plugin.json").is_file() {
        out.push(root.to_path_buf());
        return None;
    }
    let Ok(read) = std::fs::read_dir(root) else {
        if explicit {
            return Some(format!("插件目录不存在或无法读取：{}", root.display()));
        }
        return None;
    };
    let mut dirs: Vec<PathBuf> = read
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.is_dir() && p.join("plugin.json").is_file())
        .collect();
    dirs.sort();
    out.extend(dirs);
    None
}

/// 扫描插件目录并解析清单；错误插件也会作为带 `error` 的条目返回，不静默丢弃。
pub fn discover_plugins() -> Vec<PluginCatalogEntry> {
    let default_dir = default_plugins_dir();
    let extra_raw = std::env::var_os("APPDOCK_PLUGIN_DIRS");
    let mut search: Vec<(PathBuf, bool)> = vec![(default_dir.clone(), false)];
    if let Some(raw) = extra_raw {
        for path in std::env::split_paths(&raw) {
            if !path.as_os_str().is_empty() {
                search.push((path, true));
            }
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut entries: Vec<PluginCatalogEntry> = Vec::new();
    for (root, explicit) in search {
        if let Some(err) = scan_candidate_dirs(&root, explicit, &mut candidates) {
            entries.push(PluginCatalogEntry {
                dir: root,
                manifest: None,
                error: Some(err),
            });
        }
    }

    let mut seen_ids: std::collections::HashMap<String, PathBuf> = std::collections::HashMap::new();
    for dir in candidates {
        match load_manifest_from_dir(&dir) {
            Ok(manifest) => {
                if let Some(prev) = seen_ids.get(&manifest.id) {
                    entries.push(PluginCatalogEntry {
                        dir: dir.clone(),
                        manifest: None,
                        error: Some(format!(
                            "插件 ID 重复：{}（已由 {} 提供）",
                            manifest.id,
                            prev.display()
                        )),
                    });
                } else {
                    seen_ids.insert(manifest.id.clone(), dir.clone());
                    entries.push(PluginCatalogEntry {
                        dir,
                        manifest: Some(manifest),
                        error: None,
                    });
                }
            }
            Err(e) => entries.push(PluginCatalogEntry {
                dir,
                manifest: None,
                error: Some(e),
            }),
        }
    }
    entries
}

/* ---------------- 外部进程协议 ---------------- */

fn run_plugin_process(
    manifest: &PluginManifest,
    request: &Value,
    timeout: Duration,
) -> Result<(ExitStatus, String, String), String> {
    let program = manifest
        .entry
        .first()
        .ok_or_else(|| "插件 entry 为空".to_string())?;
    let mut cmd = Command::new(program);
    cmd.args(&manifest.entry[1..])
        .current_dir(&manifest.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动插件进程（{}）：{e}", manifest.entry.join(" ")))?;
    let payload = format!("{request}\n");
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(payload.as_bytes())
            .map_err(|e| format!("写入插件 stdin 失败：{e}"))?;
    }
    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "无法获取插件标准输出".to_string())?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "无法获取插件错误输出".to_string())?;
    let out_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let err_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });

    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = out_reader.join().unwrap_or_default();
                let err = err_reader.join().unwrap_or_default();
                return Ok((
                    status,
                    String::from_utf8_lossy(&out).into_owned(),
                    String::from_utf8_lossy(&err).into_owned(),
                ));
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("插件执行超时（{} 秒）", timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(40));
            }
            Err(e) => return Err(format!("等待插件进程结束失败：{e}")),
        }
    }
}

fn run_plugin_json(
    manifest: &PluginManifest,
    request: &Value,
    timeout: Duration,
) -> Result<Value, String> {
    let (status, stdout, stderr) = run_plugin_process(manifest, request, timeout)?;
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        let err = stderr.trim();
        if !status.success() {
            return Err(if err.is_empty() {
                format!("插件退出码 {}", status.code().unwrap_or(-1))
            } else {
                format!("插件执行失败：{err}")
            });
        }
        return Err("插件没有返回 JSON 输出".into());
    }
    let value: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(e) => {
            let err = stderr.trim();
            let preview: String = trimmed.chars().take(160).collect();
            return Err(if err.is_empty() {
                format!("插件返回非法 JSON（{e}）：{preview}")
            } else {
                format!("插件返回非法 JSON（{e}）：{preview}；stderr：{err}")
            });
        }
    };
    if value.get("ok").and_then(Value::as_bool) == Some(false) {
        let message = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("插件返回失败");
        return Err(message.to_string());
    }
    if !status.success() {
        let err = stderr.trim();
        return Err(if err.is_empty() {
            format!("插件退出码 {}", status.code().unwrap_or(-1))
        } else {
            format!("插件退出码 {}：{err}", status.code().unwrap_or(-1))
        });
    }
    Ok(value)
}

pub fn run_render(
    manifest: &PluginManifest,
    widget_id: &str,
    instance_id: &str,
    timeout: Duration,
) -> Result<PluginUiNode, String> {
    let request = json!({
        "method": "render",
        "pluginId": manifest.id,
        "widgetId": widget_id,
        "instanceId": instance_id,
        "state": {}
    });
    let value = run_plugin_json(manifest, &request, timeout)?;
    parse_render_response(&value)
}

pub fn run_action(
    manifest: &PluginManifest,
    widget_id: &str,
    instance_id: &str,
    action: &str,
    args: &Value,
    timeout: Duration,
) -> Result<PluginActionResponse, String> {
    let request = json!({
        "method": "action",
        "pluginId": manifest.id,
        "widgetId": widget_id,
        "instanceId": instance_id,
        "action": action,
        "args": args,
        "state": {}
    });
    let value = run_plugin_json(manifest, &request, timeout)?;
    parse_action_response(&value)
}

/* ---------------- 声明式 UI ---------------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginTone {
    Default,
    Muted,
    Ok,
    Warn,
    Danger,
    Accent,
}

impl PluginTone {
    pub fn parse(s: Option<&str>) -> Result<Self, String> {
        match s.unwrap_or("default") {
            "default" => Ok(PluginTone::Default),
            "muted" => Ok(PluginTone::Muted),
            "ok" => Ok(PluginTone::Ok),
            "warn" => Ok(PluginTone::Warn),
            "danger" => Ok(PluginTone::Danger),
            "accent" => Ok(PluginTone::Accent),
            other => Err(format!("未知 tone：{other}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginTextSize {
    Body,
    Small,
    Micro,
    Title,
}

impl PluginTextSize {
    fn parse(s: Option<&str>) -> Result<Self, String> {
        match s.unwrap_or("body") {
            "body" => Ok(PluginTextSize::Body),
            "small" => Ok(PluginTextSize::Small),
            "micro" => Ok(PluginTextSize::Micro),
            "title" => Ok(PluginTextSize::Title),
            other => Err(format!("未知 text size：{other}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginAlign {
    Start,
    Center,
    End,
    Stretch,
}

impl PluginAlign {
    fn parse(s: Option<&str>, default: Self) -> Result<Self, String> {
        match s {
            None => Ok(default),
            Some("start") => Ok(PluginAlign::Start),
            Some("center") => Ok(PluginAlign::Center),
            Some("end") => Ok(PluginAlign::End),
            Some("stretch") => Ok(PluginAlign::Stretch),
            Some(other) => Err(format!("未知 align：{other}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginLayout {
    pub gap: f32,
    pub align: PluginAlign,
    pub justify: PluginAlign,
    pub wrap: bool,
    pub grow: bool,
    pub children: Vec<PluginUiNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PluginUiNode {
    Col(PluginLayout),
    Row(PluginLayout),
    Spacer,
    Divider,
    Text {
        text: String,
        tone: PluginTone,
        size: PluginTextSize,
        grow: bool,
        truncate: bool,
        wrap: bool,
        max_lines: Option<u32>,
    },
    Badge {
        text: String,
        tone: PluginTone,
        dot: bool,
    },
    Icon {
        name: String,
        size: f32,
        tone: PluginTone,
    },
    Progress {
        value: f32,
        tone: PluginTone,
    },
    Button {
        key: String,
        label: String,
        icon: Option<String>,
        tone: PluginTone,
        disabled: bool,
        action: String,
        args: Value,
        grow: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginActionResponse {
    pub toast: Option<String>,
    pub ui: Option<PluginUiNode>,
}

fn check_ok(value: &Value, context: &str) -> Result<(), String> {
    match value.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(()),
        Some(false) => {
            let message = value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("插件返回失败");
            Err(message.to_string())
        }
        None => Err(format!("{context} 响应缺少 ok 字段")),
    }
}

fn truncate_text(s: &str, context: &str) -> Result<String, String> {
    if s.chars().count() > PLUGIN_TEXT_MAX_CHARS {
        return Err(format!(
            "{context} 文本超过限制（最多 {PLUGIN_TEXT_MAX_CHARS} 字符）"
        ));
    }
    Ok(s.to_string())
}

fn required_text(obj: &Value, key: &str, context: &str) -> Result<String, String> {
    let s = obj
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{context} 缺少字符串字段 {key}"))?;
    truncate_text(s, context)
}

fn parse_icon_name(obj: &Value, key: &str, required: bool) -> Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => {
            if required {
                Err(format!("缺少图标字段 {key}"))
            } else {
                Ok(None)
            }
        }
        Some(Value::String(s)) => {
            if !ALLOWED_ICONS.contains(&s.as_str()) {
                return Err(format!("未知图标名：{s}"));
            }
            Ok(Some(s.clone()))
        }
        Some(_) => Err(format!("字段 {key} 必须是图标名字符串")),
    }
}

fn parse_children(
    obj: &Value,
    depth: usize,
    count: &mut usize,
) -> Result<Vec<PluginUiNode>, String> {
    let arr = obj
        .get("children")
        .and_then(Value::as_array)
        .ok_or_else(|| "布局节点缺少 children 数组".to_string())?;
    let mut out = Vec::with_capacity(arr.len());
    for child in arr {
        out.push(parse_ui_node(child, depth + 1, count)?);
    }
    Ok(out)
}

fn parse_layout(obj: &Value, is_row: bool, depth: usize, count: &mut usize) -> Result<PluginLayout, String> {
    let gap = match obj.get("gap") {
        None | Some(Value::Null) => 6.0,
        Some(x) => x.as_f64().ok_or_else(|| "gap 必须是数字".to_string())?.clamp(0.0, 32.0) as f32,
    };
    let default_align = PluginAlign::Stretch;
    let align = PluginAlign::parse(obj.get("align").and_then(Value::as_str), default_align)?;
    let justify = PluginAlign::parse(
        obj.get("justify").and_then(Value::as_str),
        if is_row {
            PluginAlign::Start
        } else {
            PluginAlign::Start
        },
    )?;
    let wrap = obj.get("wrap").and_then(Value::as_bool).unwrap_or(false) && is_row;
    let grow = obj.get("grow").and_then(Value::as_bool).unwrap_or(false);
    let children = parse_children(obj, depth, count)?;
    Ok(PluginLayout {
        gap,
        align,
        justify,
        wrap,
        grow,
        children,
    })
}

fn parse_ui_node(node: &Value, depth: usize, count: &mut usize) -> Result<PluginUiNode, String> {
    if depth > PLUGIN_UI_MAX_DEPTH {
        return Err(format!("插件 UI 嵌套超过 {PLUGIN_UI_MAX_DEPTH} 层限制"));
    }
    *count += 1;
    if *count > PLUGIN_UI_MAX_NODES {
        return Err(format!("插件 UI 节点超过 {PLUGIN_UI_MAX_NODES} 个限制"));
    }
    let ty = node
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "插件 UI 节点缺少 type".to_string())?;
    match ty {
        "col" => Ok(PluginUiNode::Col(parse_layout(node, false, depth, count)?)),
        "row" => Ok(PluginUiNode::Row(parse_layout(node, true, depth, count)?)),
        "spacer" => Ok(PluginUiNode::Spacer),
        "divider" => Ok(PluginUiNode::Divider),
        "text" => {
            let text = required_text(node, "text", "text 节点")?;
            let tone = PluginTone::parse(node.get("tone").and_then(Value::as_str))?;
            let size = PluginTextSize::parse(node.get("size").and_then(Value::as_str))?;
            let grow = node.get("grow").and_then(Value::as_bool).unwrap_or(false);
            let truncate = node.get("truncate").and_then(Value::as_bool).unwrap_or(false);
            let wrap = node.get("wrap").and_then(Value::as_bool).unwrap_or(!truncate);
            let max_lines = match node.get("maxLines") {
                None | Some(Value::Null) => None,
                Some(x) => {
                    let n = x
                        .as_u64()
                        .ok_or_else(|| "maxLines 必须是整数".to_string())?;
                    if n == 0 || n > 20 {
                        return Err("maxLines 超出范围（1..=20）".into());
                    }
                    Some(n as u32)
                }
            };
            Ok(PluginUiNode::Text {
                text,
                tone,
                size,
                grow,
                truncate,
                wrap,
                max_lines,
            })
        }
        "badge" => Ok(PluginUiNode::Badge {
            text: required_text(node, "text", "badge 节点")?,
            tone: PluginTone::parse(node.get("tone").and_then(Value::as_str))?,
            dot: node.get("dot").and_then(Value::as_bool).unwrap_or(false),
        }),
        "icon" => {
            let name = parse_icon_name(node, "name", true)?.unwrap_or_default();
            let size = match node.get("size") {
                None | Some(Value::Null) => 16.0,
                Some(x) => x
                    .as_f64()
                    .ok_or_else(|| "icon size 必须是数字".to_string())?
                    .clamp(8.0, 64.0) as f32,
            };
            let tone = PluginTone::parse(node.get("tone").and_then(Value::as_str))?;
            Ok(PluginUiNode::Icon { name, size, tone })
        }
        "progress" => {
            let value = node
                .get("value")
                .and_then(Value::as_f64)
                .ok_or_else(|| "progress 缺少数字字段 value".to_string())?
                .clamp(0.0, 1.0) as f32;
            let tone = PluginTone::parse(node.get("tone").and_then(Value::as_str))?;
            Ok(PluginUiNode::Progress { value, tone })
        }
        "button" => {
            let label = required_text(node, "label", "button 节点")?;
            if label.trim().is_empty() {
                return Err("button label 不能为空".into());
            }
            let action = node
                .get("action")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "button 缺少非空 action".to_string())?
                .to_string();
            let key = node
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(64)
                .collect::<String>();
            let icon = parse_icon_name(node, "icon", false)?;
            let tone = PluginTone::parse(node.get("tone").and_then(Value::as_str))?;
            let disabled = node.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            let args = node.get("args").cloned().unwrap_or_else(|| json!({}));
            if !args.is_object() && !args.is_null() {
                return Err("button args 必须是对象".into());
            }
            let grow = node.get("grow").and_then(Value::as_bool).unwrap_or(false);
            Ok(PluginUiNode::Button {
                key,
                label,
                icon,
                tone,
                disabled,
                action,
                args,
                grow,
            })
        }
        other => Err(format!("未知插件 UI 节点类型：{other}")),
    }
}

pub fn parse_render_response(value: &Value) -> Result<PluginUiNode, String> {
    check_ok(value, "render")?;
    let ui = value
        .get("ui")
        .ok_or_else(|| "render 响应缺少 ui 字段".to_string())?;
    let mut count = 0usize;
    parse_ui_node(ui, 0, &mut count)
}

pub fn parse_action_response(value: &Value) -> Result<PluginActionResponse, String> {
    check_ok(value, "action")?;
    let toast = value
        .get("toast")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.chars().take(512).collect::<String>());
    let ui = match value.get("ui") {
        None | Some(Value::Null) => None,
        Some(node) => {
            let mut count = 0usize;
            Some(parse_ui_node(node, 0, &mut count)?)
        }
    };
    Ok(PluginActionResponse { toast, ui })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest_json() -> Value {
        json!({
            "id": "demo.plugin",
            "name": "Demo",
            "version": "1.0.0",
            "description": "demo plugin",
            "author": "tester",
            "apiVersion": 1,
            "entry": ["node", "main.js"],
            "widgets": [
                {
                    "id": "main",
                    "title": "演示组件",
                    "description": "desc",
                    "icon": "terminal",
                    "minW": 2,
                    "minH": 2,
                    "defaultW": 4,
                    "defaultH": 2,
                    "refreshSecs": 5
                }
            ]
        })
    }

    #[test]
    fn parses_valid_manifest() {
        let m = parse_manifest(&manifest_json(), Path::new("/tmp/demo")).unwrap();
        assert_eq!(m.id, "demo.plugin");
        assert_eq!(m.widgets.len(), 1);
        let w = &m.widgets[0];
        assert_eq!(w.id, "main");
        assert_eq!((w.min_w, w.default_w), (2, 4));
        assert_eq!(w.refresh_secs, 5.0);
    }

    #[test]
    fn rejects_bad_manifest_fields() {
        let mut bad = manifest_json();
        bad["apiVersion"] = json!(99);
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("API 版本"));
        let mut bad = manifest_json();
        bad["widgets"][0]["icon"] = json!("not-a-real-icon");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("未知图标"));
        let mut bad = manifest_json();
        bad["entry"] = json!([]);
        assert!(parse_manifest(&bad, Path::new(".")).is_err());
    }

    #[test]
    fn parses_and_limits_declarative_ui() {
        let value = json!({
            "ok": true,
            "ui": {
                "type": "col",
                "gap": 8,
                "children": [
                    {"type": "row", "gap": 6, "children": [
                        {"type": "text", "text": "hello", "grow": true},
                        {"type": "badge", "text": "ok", "tone": "ok", "dot": true}
                    ]},
                    {"type": "button", "label": "停止", "action": "stop", "args": {"name": "game"}, "tone": "danger", "icon": "stop"}
                ]
            }
        });
        let ui = parse_render_response(&value).unwrap();
        match ui {
            PluginUiNode::Col(layout) => assert_eq!(layout.children.len(), 2),
            _ => panic!("expected col"),
        }
        let bad = json!({"ok": true, "ui": {"type": "html"}});
        assert!(parse_render_response(&bad).unwrap_err().contains("未知插件 UI"));
        let bad = json!({"ok": true, "ui": {"type": "button", "label": "x", "action": "a", "args": [1]}});
        assert!(parse_render_response(&bad).is_err());
        assert!(parse_render_response(&json!({"ok": false, "error": "boom"})).unwrap_err().contains("boom"));
    }

    #[test]
    fn parses_action_response_with_optional_toast_and_ui() {
        let resp = parse_action_response(&json!({"ok": true, "toast": "done"})).unwrap();
        assert_eq!(resp.toast.as_deref(), Some("done"));
        assert!(resp.ui.is_none());
        let resp = parse_action_response(&json!({
            "ok": true,
            "ui": {"type": "text", "text": "refreshed"}
        }))
        .unwrap();
        assert!(resp.ui.is_some());
        assert!(parse_action_response(&json!({"ok": true, "toast": "x", "ui": {"type": "bad"}})).is_err());
    }
}
