//! 插件系统核心：插件清单、发现、外部进程协议（stdin/stdout JSON）与声明式 UI 校验。
//!
//! 插件是本地受信任的外部进程（Node / Python / exe 均可），AppDock 只通过 `plugin.json`
//! 与协议 JSON 交互，不加载动态库、不嵌入脚本引擎。

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const PLUGIN_API_VERSION: u32 = 1;
pub const PLUGIN_UI_MAX_NODES: usize = 1600;
pub const PLUGIN_UI_MAX_DEPTH: usize = 12;
pub const PLUGIN_TEXT_MAX_CHARS: usize = 4096;
/// 输入框初始值 / 回传值上限：笔记等长文本输入需要明显高于普通文本节点。
pub const PLUGIN_INPUT_VALUE_MAX_CHARS: usize = 128 * 1024;
/// 插件 stdout 上限（协议 JSON）；超过视为协议错误并返回明确错误。
pub const PLUGIN_STDOUT_MAX_BYTES: usize = 1024 * 1024;
/// 插件 stderr 上限；超出部分丢弃并在末尾标注截断。
pub const PLUGIN_STDERR_MAX_BYTES: usize = 64 * 1024;
/// 子进程退出后，等待 stdout/stderr 管道关闭的宽限时间（防止孙进程继承管道导致永久阻塞）。
const PIPE_CLOSE_GRACE: Duration = Duration::from_secs(2);
pub const PLUGIN_MESSAGES_MAX: usize = 8;
pub const PLUGIN_MESSAGE_ACTIONS_MAX: usize = 4;
const PLUGIN_MESSAGE_TITLE_MAX: usize = 120;
const PLUGIN_MESSAGE_BODY_MAX: usize = 2000;
const PLUGIN_TASK_LINE_MAX_BYTES: usize = 32 * 1024;
/// 单个插件最多可声明多少套自定义主题（每套含深色 / 浅色两套调色板）。
pub const PLUGIN_THEMES_MAX: usize = 16;
pub const PLUGIN_THEME_NAME_MAX_CHARS: usize = 48;
pub const PLUGIN_THEME_DESC_MAX_CHARS: usize = 240;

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
    "branch",
    "design",
    "media",
    "gamepad",
    "monitor",
    "sun",
    "moon",
    "gear",
    "bell",
    "search",
    "filter",
    "chevron-down",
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
    /// `true` 时宿主不绘制卡片默认标题栏（图标 + 组件名），由插件自行渲染可编辑标题等内容。
    pub hide_header: bool,
}

/// 插件页声明的键盘快捷键：命中时向该插件页派发对应 `action`。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginKeyShortcut {
    /// Rune 和弦写法，例如 `mod+z`、`mod+shift+z`、`ctrl+enter`。
    pub chord: String,
    pub action: String,
    pub args: Value,
}

/// 插件提供的独立页面（与「控制台」「软件库」同级的顶级导航入口）。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginPageDef {
    pub id: String,
    pub title: String,
    pub description: String,
    pub icon: String,
    pub refresh_secs: f64,
    /// `true` 时宿主给页面一个占满剩余高度、不滚动的容器，由插件自行用布局 `scroll` 控制滚动区域。
    pub fill: bool,
    /// 页面级键盘快捷键（最多 32 个）。
    pub shortcuts: Vec<PluginKeyShortcut>,
}

/// 单页最多声明的键盘快捷键数量。
pub const PLUGIN_PAGE_SHORTCUTS_MAX: usize = 32;

/// 单个插件可声明的最多语言包数量。
pub const PLUGIN_LOCALES_MAX: usize = 16;
/// 单个插件最多可声明多少个 MCP 工具。
pub const PLUGIN_MCP_TOOLS_MAX: usize = 16;

/// 插件向 AppDock 本地 MCP Server 暴露的工具声明。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginMcpToolDef {
    pub name: String,
    pub title: String,
    pub description: String,
    pub input_schema: Value,
    pub read_only: bool,
    pub destructive: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub api_version: u32,
    /// 插件使用到的 UI 协议特性所需的最低 AppDock 版本（对应 `minAppVersion`）。
    pub min_app_version: Option<String>,
    pub entry: Vec<String>,
    pub widgets: Vec<PluginWidgetDef>,
    pub pages: Vec<PluginPageDef>,
    pub themes: Vec<PluginThemeDef>,
    /// 纯数据语言包声明：语言标签列表，对应插件目录下 `locales/<locale>.json`。
    /// 仅声明 `locales` 的插件不需要 `entry`，也不会启动外部进程。
    pub locales: Vec<String>,
    /// 可选：插件通过宿主 MCP Server 暴露的操作（`method: "mcp"` 协议）。
    pub mcp_tools: Vec<PluginMcpToolDef>,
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

    pub fn page(&self, page_id: &str) -> Option<&PluginPageDef> {
        self.pages.iter().find(|p| p.id == page_id)
    }

    pub fn page_title(&self, page_id: &str) -> String {
        self.page(page_id)
            .map(|p| p.title.clone())
            .unwrap_or_else(|| page_id.to_string())
    }

    pub fn theme(&self, theme_id: &str) -> Option<&PluginThemeDef> {
        self.themes.iter().find(|t| t.id == theme_id)
    }

    /// 比较两份清单的协议内容是否一致（忽略所在目录 `dir`）。
    /// 安装前用预览清单校验实际下载到的清单，避免预览后仓库内容变化导致安装内容与确认内容不一致。
    pub fn same_definition(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.version == other.version
            && self.description == other.description
            && self.author == other.author
            && self.api_version == other.api_version
            && self.min_app_version == other.min_app_version
            && self.entry == other.entry
            && self.widgets == other.widgets
            && self.pages == other.pages
            && self.themes == other.themes
            && self.locales == other.locales
            && self.mcp_tools == other.mcp_tools
    }

    /// 检查清单与当前 AppDock 的兼容性；不兼容时返回可直接展示的原因。
    pub fn incompatible_reason(&self) -> Option<String> {
        plugin_incompatible_reason(self.api_version, self.min_app_version.as_deref())
    }
}

/// 检查插件协议版本 / 最低宿主版本与当前 AppDock 的兼容性。
///
/// `apiVersion` 是清单与协议主版本；`minAppVersion` 声明插件使用到的 UI 协议特性
/// 所需的最低 AppDock 版本（例如 `row` / `tab` 按钮变体或新增的 `surface`）。
pub fn plugin_incompatible_reason(
    api_version: u32,
    min_app_version: Option<&str>,
) -> Option<String> {
    if api_version != PLUGIN_API_VERSION {
        return Some(format!(
            "需要 apiVersion {api_version}，当前 AppDock 支持 {PLUGIN_API_VERSION}"
        ));
    }
    if let Some(min) = min_app_version
        && crate::github::version_newer(min, env!("CARGO_PKG_VERSION"))
    {
        return Some(format!(
            "需要 AppDock >= v{min}，当前 v{}",
            env!("CARGO_PKG_VERSION")
        ));
    }
    None
}

/// 识别「插件使用了宿主尚不支持的 UI 协议特性」导致的解析失败，
/// 供错误卡片给出升级 / 回退提示；不改变宿主 Fail Fast 解析行为。
pub fn is_ui_protocol_error(error: &str) -> bool {
    const MARKERS: &[&str] = &[
        "未知 variant",
        "未知 surface",
        "未知 align",
        "未知图标名",
        "插件 UI 节点超过",
        "不支持的插件 API 版本",
    ];
    MARKERS.iter().any(|marker| error.contains(marker))
}

/// 自定义主题的完整调色板；字段与 UI 层 `theme::Palette` 一一对应。
/// 颜色均为 `#RRGGBB` 解析后的 0xRRGGBB；`*_gain` 范围 0..=2。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PluginPalette {
    pub bg: u32,
    pub topbar: u32,
    pub sidebar: u32,
    pub drawer_bg: u32,
    pub drawer_bg_deep: u32,
    pub modal_bg: u32,
    pub modal_bg_deep: u32,
    pub toast_bg: u32,
    pub text: u32,
    pub text_2: u32,
    pub muted: u32,
    pub ink: u32,
    pub accent: u32,
    pub accent_2: u32,
    pub warn: u32,
    pub warn_soft: u32,
    pub ok: u32,
    pub ok_soft: u32,
    pub danger: u32,
    pub danger_soft: u32,
    pub overlay_rgb: u32,
    pub overlay_gain: f32,
    pub scrim: u32,
    pub scrim_gain: f32,
}

/// 插件在 `plugin.json` 中声明的自定义主题；必须同时提供深色与浅色调色板。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginThemeDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub dark: PluginPalette,
    pub light: PluginPalette,
}

/// 当前选择的插件主题标识（保存在 `settings.ini` 的 `plugin_theme=<plugin_id>:<theme_id>`）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PluginThemeRef {
    pub plugin_id: String,
    pub theme_id: String,
}

impl PluginThemeRef {
    pub fn new(plugin_id: impl Into<String>, theme_id: impl Into<String>) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            theme_id: theme_id.into(),
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let (plugin_id, theme_id) = raw.trim().split_once(':')?;
        let plugin_id = plugin_id.trim();
        let theme_id = theme_id.trim();
        if valid_id(plugin_id) && valid_id(theme_id) {
            Some(Self::new(plugin_id, theme_id))
        } else {
            None
        }
    }

    pub fn storage_key(&self) -> String {
        format!("{}:{}", self.plugin_id, self.theme_id)
    }
}

impl std::fmt::Display for PluginThemeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.storage_key())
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

/// 默认插件目录：`<数据目录>\plugins`（发布版 `%APPDATA%\AppDock`，开发版 `%APPDATA%\AppDockDev`）。
pub fn default_plugins_dir() -> PathBuf {
    crate::profile::roaming_data_dir().join("plugins")
}

pub const PREINSTALL_PLUGINS_FILE: &str = "preinstall-plugins.json";
const PREINSTALL_PLUGINS_JSON: &str = include_str!("../../../preinstall-plugins.json");
const PREINSTALL_PLUGINS_MAX: usize = 32;

/// 预安装插件条目：只指向 GitHub 插件地址，不内嵌插件源码或入口脚本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreinstallPlugin {
    pub id: String,
    pub source: crate::github::GitHubSource,
}

/// 解析仓库根目录的 `preinstall-plugins.json`（随客户端编译，启动时后台安装到受管插件目录）。
pub fn parse_preinstall_plugins(text: &str) -> Result<Vec<PreinstallPlugin>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("不是合法 JSON：{e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "根节点必须是 JSON 对象".to_string())?;
    if let Some(schema) = obj.get("schemaVersion") {
        let schema = schema
            .as_u64()
            .ok_or_else(|| "schemaVersion 必须是整数".to_string())?;
        if schema != 1 {
            return Err(format!(
                "不支持的预安装列表版本 {schema}（当前支持 1）"
            ));
        }
    }
    let arr = obj
        .get("plugins")
        .and_then(Value::as_array)
        .ok_or_else(|| "缺少 plugins 数组".to_string())?;
    if arr.len() > PREINSTALL_PLUGINS_MAX {
        return Err(format!(
            "插件数量超过上限（最多 {PREINSTALL_PLUGINS_MAX} 个）"
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut seen = HashSet::new();
    for (idx, item) in arr.iter().enumerate() {
        let pos = idx + 1;
        let obj = item
            .as_object()
            .ok_or_else(|| format!("第 {pos} 项必须是对象"))?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("第 {pos} 项缺少非空字符串 id"))?;
        if !valid_id(id) || id.starts_with("core.") {
            return Err(format!("第 {pos} 项 id 不合法：{id}"));
        }
        if !seen.insert(id.to_string()) {
            return Err(format!("存在重复的预安装插件 id：{id}"));
        }
        let source_text = obj
            .get("source")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("第 {pos} 项缺少非空字符串 source（GitHub 地址）"))?;
        let source = crate::github::GitHubSource::parse(source_text)
            .map_err(|e| format!("第 {pos} 项 source 无效：{e}"))?;
        out.push(PreinstallPlugin {
            id: id.to_string(),
            source,
        });
    }
    Ok(out)
}

pub fn preinstall_plugins() -> Result<Vec<PreinstallPlugin>, String> {
    parse_preinstall_plugins(PREINSTALL_PLUGINS_JSON)
        .map_err(|e| format!("{PREINSTALL_PLUGINS_FILE} 无效：{e}"))
}

/// 官方笔记插件（源码位于 `EasyGame-Vac/appdock-plugins` 仓库 `plugins/notes`）的稳定 ID / 组件 ID；
/// 旧配置迁移与桌面组件引用共用。
pub const NOTES_PLUGIN_ID: &str = "notes.notes";
pub const NOTES_WIDGET_ID: &str = "notes";

/// 插件数据目录：`<数据目录>\plugin-data\<plugin-id>`（发布版 / 开发版目录分离）。
/// 与插件安装目录分离，插件更新/卸载后数据保留；宿主通过 `APPDOCK_PLUGIN_DATA_DIR` 传给插件进程。
pub fn default_plugin_data_dir(plugin_id: &str) -> PathBuf {
    crate::profile::roaming_data_dir()
        .join("plugin-data")
        .join(plugin_id)
}

/// 规范化本地插件来源目录路径。
fn normalize_local_plugin_dir(path: &Path) -> Result<PathBuf, String> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("无法获取当前目录：{e}"))?
            .join(path)
    };
    let canonical = std::fs::canonicalize(&absolute)
        .map_err(|e| format!("无法访问目录 {}：{e}", absolute.display()))?;
    if !canonical.is_dir() {
        return Err(format!("{} 不是目录", absolute.display()));
    }
    let raw = canonical.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return Ok(PathBuf::from(format!(r"\\{rest}")));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        return Ok(PathBuf::from(rest));
    }
    Ok(canonical)
}

fn path_within(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    {
        let path = path.to_string_lossy().to_lowercase();
        let root = root
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase();
        path == root
            || path.starts_with(&format!("{root}\\"))
            || path.starts_with(&format!("{root}/"))
    }
    #[cfg(not(windows))]
    {
        path.starts_with(root)
    }
}

/// 扫描用户输入的本地插件来源目录：支持直接含 plugin.json 的插件目录、
/// 含 appdock-plugins.json 的多插件集合仓库目录，或其直接上级目录。
/// 每个候选目录都会校验清单；返回目录根与候选条目（含加载失败条目）。
pub fn scan_local_plugin_dir(
    path: &Path,
) -> Result<(PathBuf, Vec<PluginCatalogEntry>), String> {
    let root = normalize_local_plugin_dir(path)?;
    if let Ok(default_dir) = normalize_local_plugin_dir(&default_plugins_dir())
        && path_within(&root, &default_dir)
    {
        return Err(format!(
            "目录 {} 位于 AppDock 受管插件目录内，不能作为本地插件来源",
            root.display()
        ));
    }
    let candidates = local_plugin_candidate_dirs(&root)?;
    if candidates.is_empty() {
        return Err(format!(
            "目录 {} 中没有找到可添加的插件：需要含 plugin.json 的插件目录、含 appdock-plugins.json 的多插件仓库根目录，或其直接上级目录",
            root.display()
        ));
    }
    let mut entries = Vec::with_capacity(candidates.len());
    for dir in candidates {
        match load_manifest_from_dir(&dir) {
            Ok(manifest) => entries.push(PluginCatalogEntry {
                dir,
                manifest: Some(manifest),
                error: None,
            }),
            Err(error) => entries.push(PluginCatalogEntry {
                dir,
                manifest: None,
                error: Some(error),
            }),
        }
    }
    Ok((root, entries))
}

fn same_path(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

#[derive(Clone, Debug)]
struct PluginSearchRoot {
    path: PathBuf,
    explicit: bool,
    /// 默认插件目录是低优先级“回退层”：同 ID 插件已被本地目录提供时静默让位，不报重复错误。
    fallback: bool,
}

fn push_search_root(
    roots: &mut Vec<PluginSearchRoot>,
    path: PathBuf,
    explicit: bool,
    fallback: bool,
) {
    if path.as_os_str().is_empty() {
        return;
    }
    if !roots.iter().any(|existing| same_path(&existing.path, &path)) {
        roots.push(PluginSearchRoot {
            path,
            explicit,
            fallback,
        });
    }
}

/// 插件搜索根目录顺序：环境变量 `APPDOCK_PLUGIN_DIRS` → 默认插件目录。
fn plugin_search_roots() -> Vec<PluginSearchRoot> {
    let mut roots = Vec::new();
    if let Some(raw) = std::env::var_os("APPDOCK_PLUGIN_DIRS") {
        for path in std::env::split_paths(&raw) {
            push_search_root(&mut roots, path, true, false);
        }
    }
    push_search_root(&mut roots, default_plugins_dir(), false, true);
    roots
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !s.starts_with('.')
}

fn parse_page_shortcuts(page: &Value, page_id: &str) -> Result<Vec<PluginKeyShortcut>, String> {
    let arr = match page.get("shortcuts") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(arr)) => arr.as_slice(),
        Some(_) => return Err(format!("page {page_id} 的 shortcuts 必须是数组")),
    };
    if arr.len() > PLUGIN_PAGE_SHORTCUTS_MAX {
        return Err(format!(
            "page {page_id} 的 shortcuts 最多 {PLUGIN_PAGE_SHORTCUTS_MAX} 项"
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut seen = HashSet::new();
    for (index, item) in arr.iter().enumerate() {
        let label = format!("page {page_id} shortcuts[{index}]");
        let chord = item
            .get("chord")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 64 && !s.chars().any(char::is_control))
            .ok_or_else(|| format!("{label} 缺少合法 chord（非空字符串，最多 64 字符）"))?;
        let normalized = chord.to_ascii_lowercase();
        if !seen.insert(normalized) {
            return Err(format!("{label} 的 chord 重复：{chord}"));
        }
        let action = item
            .get("action")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 128)
            .ok_or_else(|| format!("{label} 缺少合法 action（非空字符串，最多 128 字符）"))?;
        let args = match item.get("args") {
            None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
            Some(v @ Value::Object(_)) => v.clone(),
            Some(_) => return Err(format!("{label} 的 args 必须是对象")),
        };
        out.push(PluginKeyShortcut {
            chord: chord.to_string(),
            action: action.to_string(),
            args,
        });
    }
    Ok(out)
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
    if id.starts_with("core.") {
        return Err("插件 id 不能使用保留前缀 core.（内置插件命名空间）".into());
    }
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
    let min_app_version = match obj.get("minAppVersion") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(Value::String(_)) => return Err("plugin.json 的 minAppVersion 不能为空".into()),
        Some(_) => return Err("plugin.json 的 minAppVersion 必须是字符串".into()),
    };

    let widgets_arr = match obj.get("widgets") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(arr)) => arr.as_slice(),
        Some(_) => return Err("plugin.json 的 widgets 必须是数组".into()),
    };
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
        let hide_header = match item.get("hideHeader") {
            None | Some(Value::Null) => false,
            Some(x) => x
                .as_bool()
                .ok_or_else(|| format!("widget {wid} 的 hideHeader 必须是布尔值"))?,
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
            hide_header,
        });
    }

    let pages_arr = match obj.get("pages") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(arr)) => arr.as_slice(),
        Some(_) => return Err("plugin.json 的 pages 必须是数组".into()),
    };
    let mut pages: Vec<PluginPageDef> = Vec::new();
    let mut seen_page_ids: HashSet<String> = HashSet::new();
    for item in pages_arr {
        let pid = item
            .get("id")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| valid_id(s))
            .ok_or_else(|| "page 缺少合法 id".to_string())?;
        if !seen_page_ids.insert(pid.clone()) {
            return Err(format!("page id 重复：{pid}"));
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("page {pid} 缺少 title"))?;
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
            return Err(format!("page {pid} 使用了未知图标：{icon}"));
        }
        let refresh_secs = match item.get("refreshSecs") {
            None | Some(Value::Null) => 0.0,
            Some(x) => {
                let n = x
                    .as_f64()
                    .ok_or_else(|| format!("page {pid} 的 refreshSecs 必须是数字"))?;
                if !(0.0..=3600.0).contains(&n) {
                    return Err(format!("page {pid} 的 refreshSecs 超出范围（0..=3600）"));
                }
                n
            }
        };
        let shortcuts = parse_page_shortcuts(item, &pid)?;
        pages.push(PluginPageDef {
            id: pid,
            title,
            description,
            icon,
            refresh_secs,
            fill: item.get("fill").and_then(Value::as_bool).unwrap_or(false),
            shortcuts,
        });
    }

    let themes = parse_themes(obj)?;

    let locales_arr = match obj.get("locales") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(arr)) => arr.as_slice(),
        Some(_) => return Err("plugin.json 的 locales 必须是语言标签字符串数组".into()),
    };
    let mut locales: Vec<String> = Vec::new();
    for item in locales_arr {
        let tag = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "locales 只能包含非空语言标签字符串".to_string())?;
        if !appdock_i18n::valid_locale_tag(tag) {
            return Err(format!("locales 包含无效语言标签：{tag}"));
        }
        if locales
            .iter()
            .any(|existing| appdock_i18n::normalize_tag(existing) == appdock_i18n::normalize_tag(tag))
        {
            return Err(format!("locales 语言标签重复：{tag}"));
        }
        if locales.len() >= PLUGIN_LOCALES_MAX {
            return Err(format!("locales 最多声明 {PLUGIN_LOCALES_MAX} 种语言"));
        }
        locales.push(tag.to_string());
    }

    let mcp_arr = match obj.get("mcpTools") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(arr)) => arr.as_slice(),
        Some(_) => return Err("plugin.json 的 mcpTools 必须是数组".into()),
    };
    if mcp_arr.len() > PLUGIN_MCP_TOOLS_MAX {
        return Err(format!(
            "plugin.json 的 mcpTools 最多声明 {PLUGIN_MCP_TOOLS_MAX} 个工具"
        ));
    }
    let mut mcp_tools: Vec<PluginMcpToolDef> = Vec::with_capacity(mcp_arr.len());
    for item in mcp_arr {
        let tool_obj = item
            .as_object()
            .ok_or_else(|| "mcpTools 条目必须是对象".to_string())?;
        let tname = tool_obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 48
                    && s.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            })
            .ok_or_else(|| {
                "mcpTools 条目缺少合法 name（1..=48 位小写字母、数字或下划线）".to_string()
            })?
            .to_string();
        if mcp_tools.iter().any(|t| t.name == tname) {
            return Err(format!("mcpTools 工具名重复：{tname}"));
        }
        let ttitle = tool_obj
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&tname)
            .to_string();
        if ttitle.chars().count() > 80 {
            return Err(format!("mcpTools 工具 {tname} 的 title 过长（最多 80 字符）"));
        }
        let tdesc = tool_obj
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if tdesc.chars().count() > 500 {
            return Err(format!(
                "mcpTools 工具 {tname} 的 description 过长（最多 500 字符）"
            ));
        }
        let schema = tool_obj
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
        if !schema.is_object() {
            return Err(format!("mcpTools 工具 {tname} 的 inputSchema 必须是对象"));
        }
        let bool_field = |key: &str| -> Result<bool, String> {
            match tool_obj.get(key) {
                None | Some(Value::Null) => Ok(false),
                Some(v) => v.as_bool().ok_or_else(|| {
                    format!("mcpTools 工具 {tname} 的 {key} 必须是布尔值")
                }),
            }
        };
        let read_only = bool_field("readOnly")?;
        let destructive = bool_field("destructive")?;
        if read_only && destructive {
            return Err(format!(
                "mcpTools 工具 {tname} 不能同时声明 readOnly 与 destructive"
            ));
        }
        mcp_tools.push(PluginMcpToolDef {
            name: tname,
            title: ttitle,
            description: tdesc,
            input_schema: schema,
            read_only,
            destructive,
        });
    }

    let mut entry: Vec<String> = Vec::new();
    match obj.get("entry") {
        None | Some(Value::Null) => {}
        Some(Value::Array(arr)) => {
            for item in arr {
                let part = item
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "entry 必须是非空字符串数组".to_string())?;
                entry.push(part.to_string());
            }
        }
        Some(_) => return Err("entry 必须是字符串数组".into()),
    }

    if !widgets.is_empty() && !pages.is_empty() {
        return Err(
            "插件只能选择一种形态：声明 widgets（控制台小组件）或 pages（全局页面），不能同时声明"
                .into(),
        );
    }
    let has_ui = !widgets.is_empty() || !pages.is_empty() || !mcp_tools.is_empty();
    if has_ui && entry.is_empty() {
        return Err(
            "声明了 widgets / pages / mcpTools 的插件必须提供非空 entry（例如 [\"node\", \"main.js\"]）"
                .into(),
        );
    }
    if !has_ui && themes.is_empty() && locales.is_empty() {
        return Err(
            "plugin.json 至少需要声明一个 widgets、pages、mcpTools、themes 或 locales 条目".into(),
        );
    }

    Ok(PluginManifest {
        id,
        name,
        version,
        description,
        author,
        api_version,
        min_app_version,
        entry,
        widgets,
        pages,
        themes,
        locales,
        mcp_tools,
        dir: dir.to_path_buf(),
    })
}

fn parse_palette(value: &Value, context: &str) -> Result<PluginPalette, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| format!("{context} 必须是对象"))?;
    const ALLOWED: &[&str] = &[
        "bg",
        "topbar",
        "sidebar",
        "drawerBg",
        "drawerBgDeep",
        "modalBg",
        "modalBgDeep",
        "toastBg",
        "text",
        "text2",
        "muted",
        "ink",
        "accent",
        "accent2",
        "warn",
        "warnSoft",
        "ok",
        "okSoft",
        "danger",
        "dangerSoft",
        "overlayRgb",
        "overlayGain",
        "scrim",
        "scrimGain",
    ];
    for key in obj.keys() {
        if !ALLOWED.contains(&key.as_str()) {
            return Err(format!("{context} 包含未知字段：{key}"));
        }
    }
    let color = |key: &str| -> Result<u32, String> {
        let raw = obj
            .get(key)
            .ok_or_else(|| format!("{context} 缺少颜色字段 {key}"))?;
        parse_hex_color(raw, &format!("{context}.{key}"))
    };
    let gain = |key: &str| -> Result<f32, String> {
        let raw = obj
            .get(key)
            .ok_or_else(|| format!("{context} 缺少数字字段 {key}"))?;
        let n = raw
            .as_f64()
            .ok_or_else(|| format!("{context}.{key} 必须是数字"))?;
        if !n.is_finite() || !(0.0..=2.0).contains(&n) {
            return Err(format!("{context}.{key} 超出范围（0..=2）"));
        }
        Ok(n as f32)
    };
    Ok(PluginPalette {
        bg: color("bg")?,
        topbar: color("topbar")?,
        sidebar: color("sidebar")?,
        drawer_bg: color("drawerBg")?,
        drawer_bg_deep: color("drawerBgDeep")?,
        modal_bg: color("modalBg")?,
        modal_bg_deep: color("modalBgDeep")?,
        toast_bg: color("toastBg")?,
        text: color("text")?,
        text_2: color("text2")?,
        muted: color("muted")?,
        ink: color("ink")?,
        accent: color("accent")?,
        accent_2: color("accent2")?,
        warn: color("warn")?,
        warn_soft: color("warnSoft")?,
        ok: color("ok")?,
        ok_soft: color("okSoft")?,
        danger: color("danger")?,
        danger_soft: color("dangerSoft")?,
        overlay_rgb: color("overlayRgb")?,
        overlay_gain: gain("overlayGain")?,
        scrim: color("scrim")?,
        scrim_gain: gain("scrimGain")?,
    })
}

fn parse_hex_color(value: &Value, context: &str) -> Result<u32, String> {
    let raw = value
        .as_str()
        .ok_or_else(|| format!("{context} 必须是 #RRGGBB 字符串"))?
        .trim();
    let hex = raw
        .strip_prefix('#')
        .ok_or_else(|| format!("{context} 必须是 #RRGGBB 字符串（收到 {raw}）"))?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{context} 必须是 #RRGGBB 格式（收到 {raw}）"));
    }
    u32::from_str_radix(hex, 16).map_err(|_| format!("{context} 不是合法颜色：{raw}"))
}

fn parse_themes(obj: &serde_json::Map<String, Value>) -> Result<Vec<PluginThemeDef>, String> {
    let arr = match obj.get("themes") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(arr)) => arr.as_slice(),
        Some(_) => return Err("plugin.json 的 themes 必须是数组".into()),
    };
    if arr.len() > PLUGIN_THEMES_MAX {
        return Err(format!(
            "plugin.json 的 themes 最多声明 {PLUGIN_THEMES_MAX} 套主题"
        ));
    }
    let mut themes = Vec::with_capacity(arr.len());
    let mut seen_ids: HashSet<String> = HashSet::new();
    for item in arr {
        let theme = item
            .as_object()
            .ok_or_else(|| "themes 条目必须是对象".to_string())?;
        let id = theme
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| valid_id(s))
            .ok_or_else(|| {
                "主题缺少合法 id（只允许字母数字、点、下划线、中划线）".to_string()
            })?
            .to_string();
        if !seen_ids.insert(id.clone()) {
            return Err(format!("主题 id 重复：{id}"));
        }
        let name = theme
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("主题 {id} 缺少 name"))?;
        if name.chars().count() > PLUGIN_THEME_NAME_MAX_CHARS {
            return Err(format!(
                "主题 {id} 的 name 超过限制（最多 {PLUGIN_THEME_NAME_MAX_CHARS} 字符）"
            ));
        }
        let description = theme
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if description.chars().count() > PLUGIN_THEME_DESC_MAX_CHARS {
            return Err(format!(
                "主题 {id} 的 description 超过限制（最多 {PLUGIN_THEME_DESC_MAX_CHARS} 字符）"
            ));
        }
        let dark_raw = theme
            .get("dark")
            .ok_or_else(|| format!("主题 {id} 缺少 dark 调色板"))?;
        let light_raw = theme
            .get("light")
            .ok_or_else(|| format!("主题 {id} 缺少 light 调色板"))?;
        let dark = parse_palette(dark_raw, &format!("主题 {id} 的 dark 调色板"))?;
        let light = parse_palette(light_raw, &format!("主题 {id} 的 light 调色板"))?;
        themes.push(PluginThemeDef {
            id,
            name: name.to_string(),
            description,
            dark,
            light,
        });
    }
    Ok(themes)
}

/// 校验清单声明的数据语言包文件：每个语言标签都必须在 `locales/*.json` 中找到有效译文。
fn validate_declared_locales(manifest: &PluginManifest) -> Result<(), String> {
    if manifest.locales.is_empty() {
        return Ok(());
    }
    let locale_dir = manifest.dir.join("locales");
    let entries = std::fs::read_dir(&locale_dir).map_err(|e| {
        format!(
            "插件 {} 声明了语言包，但无法读取语言包目录 {}：{e}",
            manifest.id,
            locale_dir.display()
        )
    })?;
    let mut found: HashSet<String> = HashSet::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("读取语言包目录失败：{e}"))?;
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let info = appdock_i18n::validate_locale_pack_file(&path).map_err(|e| {
            format!(
                "插件 {} 的语言包 {} 无效：{e}",
                manifest.id,
                path.display()
            )
        })?;
        found.insert(appdock_i18n::normalize_tag(&info.code));
    }
    for declared in &manifest.locales {
        let normalized = appdock_i18n::normalize_tag(declared);
        if !found.contains(&normalized) {
            return Err(format!(
                "插件 {} 声明了语言包 {declared}，但 locales 目录中缺少对应的有效 .json 文件",
                manifest.id
            ));
        }
    }
    Ok(())
}

pub fn load_manifest_from_dir(dir: &Path) -> Result<PluginManifest, String> {
    let path = dir.join("plugin.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("无法读取 {}：{e}", path.display()))?;
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("{} 不是合法 JSON：{e}", path.display()))?;
    let manifest = parse_manifest(&value, dir)?;
    validate_declared_locales(&manifest)?;
    Ok(manifest)
}

/// 解析一个搜索根目录下的插件候选目录：支持单插件目录（根目录有 plugin.json）、
/// 多插件集合仓库（根目录有 appdock-plugins.json）或直接包含插件子目录的上级目录。
pub fn local_plugin_candidate_dirs(root: &Path) -> Result<Vec<PathBuf>, String> {
    if root.join("plugin.json").is_file() {
        return Ok(vec![root.to_path_buf()]);
    }
    let collection = root.join(crate::github::COLLECTION_MANIFEST_FILE);
    if collection.is_file() {
        let text = std::fs::read_to_string(&collection)
            .map_err(|e| format!("无法读取 {}：{e}", collection.display()))?;
        let parsed = crate::github::parse_collection(text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("{}：{e}", root.display()))?;
        return Ok(parsed
            .plugins
            .into_iter()
            .map(|plugin| root.join(plugin.path))
            .collect());
    }
    let read = std::fs::read_dir(root)
        .map_err(|e| format!("插件目录不存在或无法读取：{}（{e}）", root.display()))?;
    let mut dirs: Vec<PathBuf> = read
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| {
            // 忽略 .staging-* / .backup-* 等安装临时目录，避免崩溃残留被识别成重复插件。
            let hidden = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'));
            !hidden && p.is_dir() && p.join("plugin.json").is_file()
        })
        .collect();
    dirs.sort();
    Ok(dirs)
}

fn scan_candidate_dirs(root: &Path, explicit: bool, out: &mut Vec<PathBuf>) -> Option<String> {
    match local_plugin_candidate_dirs(root) {
        Ok(mut dirs) => {
            out.append(&mut dirs);
            None
        }
        Err(e) => {
            if explicit {
                Some(e)
            } else {
                None
            }
        }
    }
}

/// 从给定搜索根目录扫描并解析插件清单；错误插件也会作为带 `error` 的条目返回，不静默丢弃。
/// 更高优先级目录（本地目录 / 开发目录）与默认目录出现同 ID 时，默认目录副本被覆盖跳过。
fn discover_from_roots(search: &[PluginSearchRoot]) -> Vec<PluginCatalogEntry> {
    let mut entries: Vec<PluginCatalogEntry> = Vec::new();
    let mut seen_ids: std::collections::HashMap<String, (PathBuf, bool)> =
        std::collections::HashMap::new();

    for root in search {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(err) = scan_candidate_dirs(&root.path, root.explicit, &mut candidates) {
            entries.push(PluginCatalogEntry {
                dir: root.path.clone(),
                manifest: None,
                error: Some(err),
            });
        }
        for dir in candidates {
            match load_manifest_from_dir(&dir) {
                Ok(manifest) => {
                    if let Some((prev_dir, prev_fallback)) = seen_ids.get(&manifest.id) {
                        if root.fallback && !*prev_fallback {
                            // 本地开发目录优先，默认目录里的已安装副本让位（不删除、恢复后再出现）。
                            continue;
                        }
                        entries.push(PluginCatalogEntry {
                            dir: dir.clone(),
                            manifest: None,
                            error: Some(format!(
                                "插件 ID 重复：{}（已由 {} 提供）",
                                manifest.id,
                                prev_dir.display()
                            )),
                        });
                    } else {
                        seen_ids.insert(manifest.id.clone(), (dir.clone(), root.fallback));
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
    }
    entries
}

/// 扫描插件目录并解析清单；错误插件也会作为带 `error` 的条目返回，不静默丢弃。
pub fn discover_plugins() -> Vec<PluginCatalogEntry> {
    discover_from_roots(&plugin_search_roots())
}

/* ---------------- 外部进程协议 ---------------- */

struct PipeCapture {
    bytes: Vec<u8>,
    truncated: bool,
}

/// 在独立线程中持续读取管道，最多保留 `limit` 字节（超出部分继续读走但丢弃，避免子进程写阻塞）。
fn spawn_pipe_reader<R: Read + Send + 'static>(
    mut pipe: R,
    limit: usize,
) -> std::sync::mpsc::Receiver<PipeCapture> {
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut truncated = false;
        let mut buf = [0u8; 8192];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if bytes.len() >= limit {
                        truncated = true;
                        continue;
                    }
                    let remain = limit - bytes.len();
                    if n > remain {
                        bytes.extend_from_slice(&buf[..remain]);
                        truncated = true;
                    } else {
                        bytes.extend_from_slice(&buf[..n]);
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = tx.send(PipeCapture { bytes, truncated });
    });
    rx
}

fn recv_pipe(
    rx: &std::sync::mpsc::Receiver<PipeCapture>,
    deadline: Instant,
    label: &str,
) -> Result<PipeCapture, String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    match rx.recv_timeout(remaining) {
        Ok(capture) => Ok(capture),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(format!(
            "插件进程已结束，但{label}管道在 {} 秒内未关闭（可能有子进程继承了句柄）",
            PIPE_CLOSE_GRACE.as_secs()
        )),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            Err(format!("读取插件{label}失败：输出线程异常结束"))
        }
    }
}

/// 解析插件入口程序：入口是插件目录内的相对文件时转为绝对路径，避免 Windows
/// CreateProcess 按父进程工作目录搜索入口文件而报 `program not found`；
/// `node` / `python` 等由 PATH 解析的命令保持原样。
fn plugin_entry_command(program: &str, plugin_dir: &Path) -> Command {
    let path = Path::new(program);
    if path.is_absolute() {
        return Command::new(path);
    }
    let candidate = plugin_dir.join(path);
    if candidate.is_file() || program.contains('/') || program.contains('\\') {
        Command::new(candidate)
    } else {
        Command::new(program)
    }
}

fn run_plugin_process(
    manifest: &PluginManifest,
    request: &Value,
    timeout: Duration,
) -> Result<(ExitStatus, String, String), String> {
    let program = manifest
        .entry
        .first()
        .ok_or_else(|| "插件 entry 为空".to_string())?;
    let data_dir = default_plugin_data_dir(&manifest.id);
    std::fs::create_dir_all(&data_dir)
        .map_err(|e| format!("无法创建插件数据目录 {}：{e}", data_dir.display()))?;
    let mut cmd = plugin_entry_command(program, &manifest.dir);
    cmd.args(&manifest.entry[1..])
        .current_dir(&manifest.dir)
        .env("APPDOCK_PLUGIN_DATA_DIR", &data_dir)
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
    if let Some(mut stdin) = child.stdin.take()
        && let Err(e) = stdin.write_all(payload.as_bytes())
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("写入插件 stdin 失败：{e}"));
    }
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "无法获取插件标准输出".to_string())?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "无法获取插件错误输出".to_string())?;
    let out_rx = spawn_pipe_reader(stdout_pipe, PLUGIN_STDOUT_MAX_BYTES);
    let err_rx = spawn_pipe_reader(stderr_pipe, PLUGIN_STDERR_MAX_BYTES);

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("插件执行超时（{} 秒）", timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("等待插件进程结束失败：{e}"));
            }
        }
    };

    // 子进程已退出：读取线程必须在宽限期内收尾，否则视为管道未关闭并返回明确错误。
    let deadline = Instant::now() + PIPE_CLOSE_GRACE;
    let out = recv_pipe(&out_rx, deadline, "标准输出")?;
    let err = recv_pipe(&err_rx, deadline, "标准错误")?;

    if out.truncated {
        return Err(format!(
            "插件标准输出超过上限（{} KB）",
            PLUGIN_STDOUT_MAX_BYTES / 1024
        ));
    }
    let mut stderr_text = String::from_utf8_lossy(&err.bytes).into_owned();
    if err.truncated {
        stderr_text.push_str("\n…（stderr 已截断）");
    }
    Ok((
        status,
        String::from_utf8_lossy(&out.bytes).into_owned(),
        stderr_text,
    ))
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
        return match parse_plugin_error(&value) {
            Ok(Some(err)) => Err(err.display()),
            Ok(None) => Err("插件返回失败".into()),
            Err(e) => Err(format!("插件错误响应无效：{e}")),
        };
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

/// 宿主传给插件的只读上下文（`hostVersion` / `locale` / `themeMode`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostContext {
    pub host_version: String,
    pub locale: String,
    pub theme_mode: String,
}

impl HostContext {
    /// 采集当前宿主上下文；`dark` 为当前是否深色主题。
    pub fn current(dark: bool) -> Self {
        Self {
            host_version: env!("CARGO_PKG_VERSION").to_string(),
            locale: appdock_i18n::current_locale(),
            theme_mode: if dark { "dark" } else { "light" }.to_string(),
        }
    }

    /// 测试用稳定上下文，避免依赖本机区域设置。
    pub fn for_tests() -> Self {
        Self {
            host_version: env!("CARGO_PKG_VERSION").to_string(),
            locale: "zh-CN".to_string(),
            theme_mode: "dark".to_string(),
        }
    }
}

fn attach_host_context(request: &mut Value, context: &HostContext) {
    if let Some(obj) = request.as_object_mut() {
        obj.insert("hostVersion".into(), json!(context.host_version));
        obj.insert("locale".into(), json!(context.locale));
        obj.insert("themeMode".into(), json!(context.theme_mode));
    }
}

fn widget_render_request(
    manifest: &PluginManifest,
    widget_id: &str,
    instance_id: &str,
    state: &Value,
    context: &HostContext,
) -> Value {
    let mut request = json!({
        "method": "render",
        "pluginId": manifest.id,
        "widgetId": widget_id,
        "instanceId": instance_id,
        "state": state
    });
    attach_host_context(&mut request, context);
    request
}

fn widget_action_request(
    manifest: &PluginManifest,
    widget_id: &str,
    instance_id: &str,
    action: &str,
    args: &Value,
    state: &Value,
    context: &HostContext,
) -> Value {
    let mut request = json!({
        "method": "action",
        "pluginId": manifest.id,
        "widgetId": widget_id,
        "instanceId": instance_id,
        "action": action,
        "args": args,
        "state": state
    });
    attach_host_context(&mut request, context);
    request
}

fn page_render_request(
    manifest: &PluginManifest,
    page_id: &str,
    state: &Value,
    context: &HostContext,
) -> Value {
    let mut request = json!({
        "method": "render",
        "pluginId": manifest.id,
        "pageId": page_id,
        "state": state
    });
    attach_host_context(&mut request, context);
    request
}

fn page_action_request(
    manifest: &PluginManifest,
    page_id: &str,
    action: &str,
    args: &Value,
    state: &Value,
    context: &HostContext,
) -> Value {
    let mut request = json!({
        "method": "action",
        "pluginId": manifest.id,
        "pageId": page_id,
        "action": action,
        "args": args,
        "state": state
    });
    attach_host_context(&mut request, context);
    request
}

pub fn run_render(
    manifest: &PluginManifest,
    widget_id: &str,
    instance_id: &str,
    state: &Value,
    context: &HostContext,
    timeout: Duration,
) -> Result<PluginRenderResponse, String> {
    let request = widget_render_request(manifest, widget_id, instance_id, state, context);
    let value = run_plugin_json(manifest, &request, timeout)?;
    parse_render_response(&value)
}

pub fn run_action(
    manifest: &PluginManifest,
    widget_id: &str,
    instance_id: &str,
    action: &str,
    args: &Value,
    state: &Value,
    context: &HostContext,
    timeout: Duration,
) -> Result<PluginActionResponse, String> {
    let request =
        widget_action_request(manifest, widget_id, instance_id, action, args, state, context);
    let value = run_plugin_json(manifest, &request, timeout)?;
    parse_action_response(&value)
}

/* ---------------- 插件页面（顶级界面）协议 ---------------- */

pub fn run_page_render(
    manifest: &PluginManifest,
    page_id: &str,
    state: &Value,
    context: &HostContext,
    timeout: Duration,
) -> Result<PluginRenderResponse, String> {
    let request = page_render_request(manifest, page_id, state, context);
    let value = run_plugin_json(manifest, &request, timeout)?;
    parse_render_response(&value)
}

pub fn run_page_action(
    manifest: &PluginManifest,
    page_id: &str,
    action: &str,
    args: &Value,
    state: &Value,
    context: &HostContext,
    timeout: Duration,
) -> Result<PluginActionResponse, String> {
    let request = page_action_request(manifest, page_id, action, args, state, context);
    let value = run_plugin_json(manifest, &request, timeout)?;
    parse_action_response(&value)
}

/* ---------------- 插件 MCP 工具协议（method: "mcp"） ---------------- */

fn mcp_request(
    manifest: &PluginManifest,
    tool: &str,
    args: &Value,
    context: &HostContext,
) -> Value {
    let mut request = json!({
        "method": "mcp",
        "pluginId": manifest.id,
        "tool": tool,
        "args": args
    });
    attach_host_context(&mut request, context);
    request
}

/// 调用插件声明的 MCP 工具：插件以 `method: "mcp"` 接收请求，返回 `{ok: true, result}` 或标准结构化错误。
pub fn run_mcp(
    manifest: &PluginManifest,
    tool: &str,
    args: &Value,
    context: &HostContext,
    timeout: Duration,
) -> Result<Value, String> {
    if !manifest.mcp_tools.iter().any(|t| t.name == tool) {
        return Err(format!("插件 {} 未声明 MCP 工具：{tool}", manifest.id));
    }
    let request = mcp_request(manifest, tool, args, context);
    let value = run_plugin_json(manifest, &request, timeout)?;
    match value.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(value.get("result").cloned().unwrap_or(Value::Null)),
        Some(false) => unreachable!("run_plugin_json 已将 ok=false 转为 Err"),
        None => Err("插件 MCP 响应缺少 ok 字段".into()),
    }
}

/* ---------------- 插件流式任务协议（NDJSON） ---------------- */

fn task_request(
    manifest: &PluginManifest,
    task_id: &str,
    widget_id: Option<&str>,
    page_id: Option<&str>,
    instance_id: Option<&str>,
    action: &str,
    args: &Value,
    state: &Value,
    context: &HostContext,
) -> Value {
    let mut request = if let Some(widget_id) = widget_id {
        json!({
            "method": "task",
            "taskId": task_id,
            "pluginId": manifest.id,
            "widgetId": widget_id,
            "instanceId": instance_id.unwrap_or(""),
            "action": action,
            "args": args,
            "state": state
        })
    } else {
        json!({
            "method": "task",
            "taskId": task_id,
            "pluginId": manifest.id,
            "pageId": page_id.unwrap_or(""),
            "action": action,
            "args": args,
            "state": state
        })
    };
    attach_host_context(&mut request, context);
    request
}

#[derive(Debug)]
enum TaskLineAction {
    Continue,
    Done,
}

fn handle_task_line(
    line: &str,
    outcome: &mut PluginTaskOutcome,
    emit: &mut dyn FnMut(PluginTaskEvent),
) -> Result<TaskLineAction, String> {
    let value: Value = serde_json::from_str(line).map_err(|e| {
        let preview: String = line.chars().take(160).collect();
        format!("插件任务输出非法 JSON（{e}）：{preview}")
    })?;
    let event = value
        .get("event")
        .and_then(Value::as_str)
        .ok_or_else(|| "插件任务输出缺少 event 字段".to_string())?;
    match event {
        "progress" => {
            let progress = value
                .get("progress")
                .and_then(Value::as_f64)
                .map(|p| p.clamp(0.0, 1.0) as f32);
            let message = value
                .get("message")
                .and_then(Value::as_str)
                .map(|s| s.chars().take(400).collect::<String>());
            emit(PluginTaskEvent::Progress { progress, message });
            Ok(TaskLineAction::Continue)
        }
        "log" => {
            let text = value
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "插件任务 log 事件缺少 text".to_string())?;
            emit(PluginTaskEvent::Log(text.chars().take(500).collect()));
            Ok(TaskLineAction::Continue)
        }
        "done" => {
            outcome.message = value
                .get("message")
                .and_then(Value::as_str)
                .map(|s| s.chars().take(400).collect());
            outcome.toast = value
                .get("toast")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.chars().take(512).collect());
            Ok(TaskLineAction::Done)
        }
        "error" => {
            let err = parse_error_metadata(&value, "插件任务执行失败")?;
            Err(err.display())
        }
        other => Err(format!("未知插件任务事件：{other}")),
    }
}

/// 启动插件的长驻任务进程，读取 stdout 的 NDJSON 事件：
/// `progress` / `log` 通过 `emit` 回调上报，`done` 返回成功结果，`error`/非零退出/超时/取消返回明确错误。
#[allow(clippy::too_many_arguments)]
pub fn run_task(
    manifest: &PluginManifest,
    task_id: &str,
    widget_id: Option<&str>,
    page_id: Option<&str>,
    instance_id: Option<&str>,
    action: &str,
    args: &Value,
    state: &Value,
    context: &HostContext,
    cancel: Arc<AtomicBool>,
    timeout: Duration,
    emit: &mut dyn FnMut(PluginTaskEvent),
) -> Result<PluginTaskOutcome, String> {
    let program = manifest
        .entry
        .first()
        .ok_or_else(|| "插件 entry 为空".to_string())?;
    let data_dir = default_plugin_data_dir(&manifest.id);
    std::fs::create_dir_all(&data_dir)
        .map_err(|e| format!("无法创建插件数据目录 {}：{e}", data_dir.display()))?;
    let mut cmd = plugin_entry_command(program, &manifest.dir);
    cmd.args(&manifest.entry[1..])
        .current_dir(&manifest.dir)
        .env("APPDOCK_PLUGIN_DATA_DIR", &data_dir)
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
        .map_err(|e| format!("无法启动插件任务进程（{}）：{e}", manifest.entry.join(" ")))?;
    let request = task_request(
        manifest, task_id, widget_id, page_id, instance_id, action, args, state, context,
    );
    let payload = format!("{request}\n");
    if let Some(mut stdin) = child.stdin.take()
        && let Err(e) = stdin.write_all(payload.as_bytes())
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("写入插件任务 stdin 失败：{e}"));
    }
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "无法获取插件任务标准输出".to_string())?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "无法获取插件任务错误输出".to_string())?;
    let err_rx = spawn_pipe_reader(stderr_pipe, PLUGIN_STDERR_MAX_BYTES);
    let (line_tx, line_rx) = std::sync::mpsc::channel::<Result<String, String>>();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout_pipe);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if n > PLUGIN_TASK_LINE_MAX_BYTES {
                        let _ = line_tx.send(Err(format!(
                            "插件任务单行输出超过上限（{} KB）",
                            PLUGIN_TASK_LINE_MAX_BYTES / 1024
                        )));
                        break;
                    }
                    let text = String::from_utf8_lossy(&buf).trim().to_string();
                    if !text.is_empty() && line_tx.send(Ok(text)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = line_tx.send(Err(format!("读取插件任务输出失败：{e}")));
                    break;
                }
            }
        }
    });

    let started = Instant::now();
    let mut outcome = PluginTaskOutcome::default();
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("任务已取消".into());
        }
        // 每轮最多消费固定数量的事件，确保高频输出时仍能及时响应取消与超时。
        for _ in 0..256 {
            match line_rx.try_recv() {
                Ok(Ok(line)) => match handle_task_line(&line, &mut outcome, emit)? {
                    TaskLineAction::Continue => {}
                    TaskLineAction::Done => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Ok(outcome);
                    }
                },
                Ok(Err(e)) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                // 进程退出前可能还有少量未消费的行：在短宽限内排空并处理 done/error。
                let deadline = Instant::now() + Duration::from_millis(300);
                loop {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match line_rx.recv_timeout(remaining) {
                        Ok(Ok(line)) => {
                            match handle_task_line(&line, &mut outcome, emit)? {
                                TaskLineAction::Continue => {}
                                TaskLineAction::Done => return Ok(outcome),
                            }
                        }
                        Ok(Err(e)) => return Err(e),
                        Err(_) => break,
                    }
                }
                let stderr = match err_rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(capture) => {
                        let mut text =
                            String::from_utf8_lossy(&capture.bytes).trim().to_string();
                        if capture.truncated {
                            text.push_str("\n…（stderr 已截断）");
                        }
                        text
                    }
                    Err(_) => String::new(),
                };
                if status.success() {
                    return Err("插件任务进程已退出，但没有返回 done/error 事件".into());
                }
                return Err(if stderr.is_empty() {
                    format!("插件任务退出码 {}", status.code().unwrap_or(-1))
                } else {
                    format!(
                        "插件任务退出码 {}：{stderr}",
                        status.code().unwrap_or(-1)
                    )
                });
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "插件任务执行超时（{} 秒）",
                        timeout.as_secs()
                    ));
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("等待插件任务进程结束失败：{e}"));
            }
        }
    }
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
    /// 深色标题栏 / 面板上的主文字色（随主题自动适配对比色）。
    Header,
    /// 深色标题栏 / 面板上的次要文字色。
    HeaderMuted,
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
            "header" => Ok(PluginTone::Header),
            "header-muted" => Ok(PluginTone::HeaderMuted),
            other => Err(format!("未知 tone：{other}")),
        }
    }
}

/// 布局容器语义表面（由宿主主题决定实际颜色）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginSurface {
    None,
    /// 卡片 / 列表行表面（低对比填充与细边框，可配合 `radius` 使用）。
    Card,
    /// 面板 / 卡片表面（带细边框）。
    Panel,
    /// 次级面板 / 侧栏表面。
    Muted,
    /// 标题栏表面（深色或高对比，配套 header / header-muted 文字色）。
    Header,
    /// 整页侧栏表面：插件页根 `row` 的第一个子节点标记为此表面时，由宿主按标准
    /// 「通高侧栏 + 主内容区」页面壳渲染（侧栏贴边、主内容区使用统一留白）。
    Sidebar,
    /// 段式顶栏面板：与 Panel 同材质与圆角，但不裁剪子节点，允许内部下拉浮层延伸到面板外。
    Bar,
    /// 列表选中行表面（强调色浅底与细边框）。
    Selected,
    /// 新增行 / 正向 diff 行浅底。
    OkTint,
    /// 删除行 / 负向 diff 行浅底。
    DangerTint,
}

impl PluginSurface {
    fn parse(s: Option<&str>) -> Result<Self, String> {
        match s {
            None => Ok(PluginSurface::None),
            Some("card") => Ok(PluginSurface::Card),
            Some("panel") => Ok(PluginSurface::Panel),
            Some("muted") => Ok(PluginSurface::Muted),
            Some("header") => Ok(PluginSurface::Header),
            Some("sidebar") => Ok(PluginSurface::Sidebar),
            Some("bar") => Ok(PluginSurface::Bar),
            Some("selected") => Ok(PluginSurface::Selected),
            Some("ok-tint") => Ok(PluginSurface::OkTint),
            Some("danger-tint") => Ok(PluginSurface::DangerTint),
            Some(other) => Err(format!("未知 surface：{other}")),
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

/// 声明式布局的拖拽重排配置：`source` 节点作为拖拽手柄，带 `action` 的节点作为放置目标。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginDrag {
    pub group: String,
    pub id: String,
    pub source: bool,
    pub label: Option<String>,
    pub action: Option<String>,
    pub args: Value,
}

/// 声明式布局的点击动作：点击整个布局区域时向插件派发 action。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginClick {
    pub action: String,
    pub args: Value,
    /// 可选：点击后把焦点移到当前插件界面中 key 匹配的输入框（并全选内容）。
    pub focus: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginLayout {
    pub gap: f32,
    pub align: PluginAlign,
    pub justify: PluginAlign,
    pub wrap: bool,
    pub grow: bool,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub pad_x: Option<f32>,
    pub pad_y: Option<f32>,
    pub radius: Option<f32>,
    pub scroll: bool,
    pub surface: PluginSurface,
    pub drag: Option<PluginDrag>,
    pub click: Option<PluginClick>,
    pub children: Vec<PluginUiNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PluginUiNode {
    Col(PluginLayout),
    Row(PluginLayout),
    Spacer,
    Divider,
    /// 纵向分隔线（1px 宽，撑满所在行高度），用于贴合布局的左右分栏之间。
    VDivider,
    Text {
        text: String,
        tone: PluginTone,
        size: PluginTextSize,
        grow: bool,
        truncate: bool,
        wrap: bool,
        max_lines: Option<u32>,
        mono: bool,
        background: Option<PluginTone>,
        /// `true` 时按轻量 Markdown 渲染（标题、列表、粗体、行内代码、代码块等）。
        markdown: bool,
    },
    Input {
        key: String,
        value: String,
        placeholder: String,
        label: String,
        multiline: bool,
        submit_action: Option<String>,
        submit_args: Value,
        /// 输入内容变化并停止输入 `change_delay_ms` 后，宿主自动派发的防抖 action（后台执行，不冻结输入）。
        change_action: Option<String>,
        change_args: Value,
        change_delay_ms: u32,
        grow: bool,
        /// `multiline: true` 时启用 Markdown 结构化识别（标题、列表、代码块等 blocks 与行内 marks），
        /// 只影响编辑器的显示，不改变文本内容。
        markdown: bool,
        /// `true` 时单行输入使用紧凑轻量样式（更矮、无重边框，适合卡片内嵌小输入）。
        compact: bool,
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
        /// 段式控件副标题（`variant: "segment"` 时显示在标签下方）。
        caption: Option<String>,
        icon: Option<String>,
        tone: PluginTone,
        disabled: bool,
        action: String,
        args: Value,
        grow: bool,
        /// `grow: true` 时的弹性权重，缺省为 1。
        grow_weight: Option<f32>,
        /// 控件外观：`default` 为常规控件，`segment` 为顶栏段式控件。
        variant: PluginControlVariant,
        /// 段式控件是否在左侧绘制与相邻段之间的分隔线。
        divider: bool,
        primary: bool,
        align_start: bool,
        /// 只显示图标（`label` 仍用作可访问名称），用于 28×28 图标按钮。
        icon_only: bool,
    },
    Checkbox {
        key: String,
        checked: bool,
        label: String,
        action: String,
        args: Value,
        disabled: bool,
    },
    /// 宿主级模态弹窗：页面渲染为居中卡片 + 遮罩，不参与正文排版；控件仍走同一 input/action 协议。
    Dialog(PluginDialog),
    /// 宿主下拉选择框：收起为单行选择器，展开时在下方浮层列出选项；选择后派发 action。
    Select(PluginSelect),
    /// 可拖拽分隔布局：两个子节点之间带分隔手柄，拖拽调整尺寸（`vertical` 分隔线左右拖，
    /// `horizontal` 分隔线上下拖）；首次渲染使用 `value`，拖拽结束后派发持久化 action。
    Split(PluginSplit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginSplitOrientation {
    /// 竖直分隔线（左右两栏），拖拽调整第一个子节点宽度。
    Vertical,
    /// 水平分隔线（上下两区），拖拽调整第二个子节点高度。
    Horizontal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginSplit {
    pub key: String,
    pub orientation: PluginSplitOrientation,
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub action: Option<String>,
    pub args: Value,
    pub children: Vec<PluginUiNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginSelectOption {
    pub value: String,
    pub label: String,
    pub badge: Option<String>,
    pub tone: PluginTone,
    pub icon: Option<String>,
    pub disabled: bool,
    /// 选中该选项时覆盖/补充节点 args 的参数；宿主还会附带 `value`。
    pub args: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginControlVariant {
    Default,
    Segment,
    /// 扁平列表行按钮（无边框，悬停浅底，选中用 `tone: "accent"`）。
    Row,
    /// 下划线标签页按钮（激活用 `tone: "accent"`）。
    Tab,
}

impl PluginControlVariant {
    fn parse(value: Option<&Value>, context: &str) -> Result<Self, String> {
        match value {
            None | Some(Value::Null) => Ok(Self::Default),
            Some(Value::String(s)) if s == "default" => Ok(Self::Default),
            Some(Value::String(s)) if s == "segment" => Ok(Self::Segment),
            Some(Value::String(s)) if s == "row" => Ok(Self::Row),
            Some(Value::String(s)) if s == "tab" => Ok(Self::Tab),
            Some(Value::String(other)) => Err(format!(
                "{context} 未知 variant：{other}（支持 default / segment / row / tab）"
            )),
            Some(_) => Err(format!("{context} variant 必须是字符串")),
        }
    }
}

fn parse_control_caption(node: &Value, context: &str) -> Result<Option<String>, String> {
    let Some(raw) = node.get("caption") else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let caption = raw
        .as_str()
        .ok_or_else(|| format!("{context} caption 必须是字符串"))?
        .trim();
    if caption.is_empty() {
        return Ok(None);
    }
    if caption.chars().count() > 32 {
        return Err(format!("{context} caption 过长（最多 32 字符）"));
    }
    Ok(Some(caption.to_string()))
}

fn parse_grow_weight(node: &Value, context: &str) -> Result<Option<f32>, String> {
    let Some(raw) = node.get("growWeight") else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let weight = raw
        .as_f64()
        .filter(|value| value.is_finite() && *value > 0.0 && *value <= 10.0)
        .ok_or_else(|| format!("{context} growWeight 必须是 0~10 之间的正数"))?;
    Ok(Some(weight as f32))
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginSelect {
    pub key: String,
    pub value: String,
    pub placeholder: String,
    /// 段式选择器的顶部说明文字（`variant: "segment"` 时显示在值上方）。
    pub caption: Option<String>,
    pub action: String,
    pub args: Value,
    pub options: Vec<PluginSelectOption>,
    pub grow: bool,
    pub grow_weight: Option<f32>,
    pub variant: PluginControlVariant,
    pub divider: bool,
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginDialog {
    pub key: String,
    pub title: String,
    pub icon: Option<String>,
    pub tone: PluginTone,
    pub width: f32,
    /// 点击遮罩 / 关闭按钮 / Esc 时派发的 action；缺省时弹窗不可通过宿主关闭。
    pub dismiss_action: Option<String>,
    pub dismiss_args: Value,
    pub children: Vec<PluginUiNode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginMessageLevel {
    Info,
    Success,
    Warning,
    Error,
}

impl PluginMessageLevel {
    fn parse(raw: Option<&str>) -> Result<Self, String> {
        match raw.unwrap_or("info").trim().to_ascii_lowercase().as_str() {
            "info" => Ok(PluginMessageLevel::Info),
            "success" | "ok" => Ok(PluginMessageLevel::Success),
            "warn" | "warning" => Ok(PluginMessageLevel::Warning),
            "error" | "danger" => Ok(PluginMessageLevel::Error),
            other => Err(format!("插件消息未知 level：{other}")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginMessageAction {
    pub label: String,
    pub action: String,
    pub args: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginMessage {
    pub key: Option<String>,
    pub level: PluginMessageLevel,
    pub title: String,
    pub body: String,
    pub actions: Vec<PluginMessageAction>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PluginMenuItem {
    Separator,
    Action {
        label: String,
        action: String,
        args: Value,
        disabled: bool,
        checked: bool,
    },
}

/// 插件页顶栏菜单：宿主渲染到应用顶栏，只在当前插件页激活时显示。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginMenu {
    pub id: String,
    pub title: String,
    pub items: Vec<PluginMenuItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginRenderResponse {
    pub ui: PluginUiNode,
    pub messages: Vec<PluginMessage>,
    /// 顶级插件页面的顶部工具栏（必须是单行 `row` 节点），由宿主渲染在顶栏动态入口区；小组件忽略。
    pub topbar: Option<PluginUiNode>,
    /// 顶级插件页面的顶栏菜单（文件 / 编辑 / 视图 等），仅当前页面激活时显示。
    pub menus: Vec<PluginMenu>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginTaskSpec {
    pub title: String,
    pub subtitle: String,
    pub action: String,
    pub args: Value,
    pub cancelable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginActionResponse {
    pub toast: Option<String>,
    pub ui: Option<PluginUiNode>,
    /// action 成功后对宿主输入框状态的补丁：字符串写入 / null 清空。
    pub state: Option<serde_json::Map<String, Value>>,
    pub messages: Vec<PluginMessage>,
    /// action 成功后请求宿主启动的流式任务（`method: task`）。
    pub task: Option<PluginTaskSpec>,
    /// 顶级插件页面顶栏工具栏；若同时返回 `ui` 而未带 topbar，则清空旧工具栏。
    pub topbar: Option<PluginUiNode>,
    /// 顶级插件页面顶栏菜单；若同时返回 `ui` 而未带 menus，则清空旧菜单。
    pub menus: Vec<PluginMenu>,
}

/// 插件流式任务进程向 stdout 发出的过程事件（NDJSON，每行一个对象）。
#[derive(Clone, Debug, PartialEq)]
pub enum PluginTaskEvent {
    Progress {
        progress: Option<f32>,
        message: Option<String>,
    },
    Log(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginTaskOutcome {
    pub message: Option<String>,
    pub toast: Option<String>,
}

/// 结构化插件错误信息：`code` / `retryable` / `details` 均为可选字段。
#[derive(Clone, Debug, PartialEq)]
pub struct PluginErrorInfo {
    pub message: String,
    pub code: Option<String>,
    pub retryable: Option<bool>,
    pub details: Option<Value>,
}

impl PluginErrorInfo {
    /// 供现有 UI 错误文本使用的展示形式：有 code 时前置 `[code] `。
    pub fn display(&self) -> String {
        match &self.code {
            Some(code) => format!("[{code}] {}", self.message),
            None => self.message.clone(),
        }
    }
}

fn parse_error_metadata(value: &Value, default_message: &str) -> Result<PluginErrorInfo, String> {
    let message = value
        .get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_message)
        .to_string();
    let code = match value.get("code") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let code = raw.trim();
            if code.is_empty()
                || code.len() > 64
                || !code
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            {
                return Err(format!(
                    "error code 不合法（需 1..=64 位字母数字或 _-.）：{raw}"
                ));
            }
            Some(code.to_string())
        }
        Some(_) => return Err("error code 必须是字符串".into()),
    };
    let retryable = match value.get("retryable") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_bool()
                .ok_or_else(|| "error retryable 必须是布尔值".to_string())?,
        ),
    };
    let details = value.get("details").filter(|v| !v.is_null()).cloned();
    Ok(PluginErrorInfo {
        message,
        code,
        retryable,
        details,
    })
}

/// 解析 `{ "ok": false }` 响应中的结构化错误；非失败响应返回 `Ok(None)`。
pub fn parse_plugin_error(value: &Value) -> Result<Option<PluginErrorInfo>, String> {
    if value.get("ok").and_then(Value::as_bool) == Some(false) {
        Ok(Some(parse_error_metadata(value, "插件返回失败")?))
    } else {
        Ok(None)
    }
}

fn check_ok(value: &Value, context: &str) -> Result<(), String> {
    match value.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(()),
        Some(false) => match parse_plugin_error(value) {
            Ok(Some(err)) => Err(err.display()),
            Ok(None) => Err("插件返回失败".into()),
            Err(e) => Err(format!("插件错误响应无效：{e}")),
        },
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
    let parse_opt_size = |key: &str| -> Result<Option<f32>, String> {
        match obj.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(x) => {
                let n = x
                    .as_f64()
                    .ok_or_else(|| format!("字段 {key} 必须是数字"))?;
                Ok(Some(n.clamp(16.0, 2000.0) as f32))
            }
        }
    };
    let parse_opt_pad = |key: &str| -> Result<Option<f32>, String> {
        match obj.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(x) => {
                let n = x
                    .as_f64()
                    .ok_or_else(|| format!("字段 {key} 必须是数字"))?;
                Ok(Some(n.clamp(0.0, 240.0) as f32))
            }
        }
    };
    let parse_opt_radius = |key: &str| -> Result<Option<f32>, String> {
        match obj.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(x) => {
                let n = x
                    .as_f64()
                    .ok_or_else(|| format!("字段 {key} 必须是数字"))?;
                Ok(Some(n.clamp(0.0, 64.0) as f32))
            }
        }
    };
    let width = parse_opt_size("width")?;
    let height = parse_opt_size("height")?;
    let pad_x = parse_opt_pad("padX")?;
    let pad_y = parse_opt_pad("padY")?;
    let radius = parse_opt_radius("radius")?;
    let scroll = obj.get("scroll").and_then(Value::as_bool).unwrap_or(false);
    let surface = PluginSurface::parse(obj.get("surface").and_then(Value::as_str))?;
    let drag = parse_layout_drag(obj)?;
    let click = parse_layout_click(obj)?;
    let children = parse_children(obj, depth, count)?;
    Ok(PluginLayout {
        gap,
        align,
        justify,
        wrap,
        grow,
        width,
        height,
        pad_x,
        pad_y,
        radius,
        scroll,
        surface,
        drag,
        click,
        children,
    })
}

fn parse_layout_click(obj: &Value) -> Result<Option<PluginClick>, String> {
    let action = match obj.get("action") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 128 {
                return Err("布局 action 必须是非空字符串（最多 128 字符）".into());
            }
            Some(trimmed.to_string())
        }
        Some(_) => return Err("布局 action 必须是字符串".into()),
    };
    let args = match obj.get("args") {
        None | Some(Value::Null) => json!({}),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => return Err("布局 args 必须是对象".into()),
    };
    let focus = match obj.get("focus") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 128 {
                return Err("布局 focus 必须是非空字符串（最多 128 字符）".into());
            }
            Some(trimmed.to_string())
        }
        Some(_) => return Err("布局 focus 必须是字符串".into()),
    };
    match action {
        Some(action) => Ok(Some(PluginClick { action, args, focus })),
        None => {
            if obj.get("args").is_some() {
                return Err("布局 args 需要同时提供 action".into());
            }
            if focus.is_some() {
                return Err("布局 focus 需要同时提供 action".into());
            }
            Ok(None)
        }
    }
}

fn parse_drag_id(obj: &Value, key: &str) -> Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || !valid_id(trimmed) {
                Err(format!(
                    "{key} 必须是合法标识（字母数字、点、下划线、中划线，且不超过 64 字符）"
                ))
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(_) => Err(format!("{key} 必须是字符串")),
    }
}

fn parse_layout_drag(obj: &Value) -> Result<Option<PluginDrag>, String> {
    let source = obj.get("dragSource").and_then(Value::as_bool).unwrap_or(false);
    let label = match obj.get("dragLabel") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.chars().take(80).collect()),
        Some(_) => return Err("dragLabel 必须是字符串".into()),
    };
    let action = match obj.get("dragAction") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 128 {
                return Err("dragAction 必须是非空字符串（最多 128 字符）".into());
            }
            Some(trimmed.to_string())
        }
        Some(_) => return Err("dragAction 必须是字符串".into()),
    };
    let has_drag = obj.get("dragGroup").is_some()
        || obj.get("dragId").is_some()
        || obj.get("dragSource").is_some()
        || label.is_some()
        || action.is_some()
        || obj.get("dragArgs").is_some();
    if !has_drag {
        return Ok(None);
    }
    let group = parse_drag_id(obj, "dragGroup")?
        .ok_or_else(|| "拖拽节点缺少 dragGroup".to_string())?;
    let id = parse_drag_id(obj, "dragId")?
        .ok_or_else(|| "拖拽节点缺少 dragId".to_string())?;
    if !source && action.is_none() {
        return Err("拖拽节点需要 dragSource=true 或提供 dragAction".into());
    }
    let mut args = obj.get("dragArgs").cloned().unwrap_or_else(|| json!({}));
    if args.is_null() {
        args = json!({});
    }
    if !args.is_object() {
        return Err("dragArgs 必须是对象".into());
    }
    Ok(Some(PluginDrag {
        group,
        id,
        source,
        label,
        action,
        args,
    }))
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
        "vdivider" => Ok(PluginUiNode::VDivider),
        "split" => {
            let key = node
                .get("key")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .chars()
                .take(64)
                .collect::<String>();
            let orientation = match node.get("orientation").and_then(Value::as_str) {
                None | Some("vertical") => PluginSplitOrientation::Vertical,
                Some("horizontal") => PluginSplitOrientation::Horizontal,
                Some(other) => {
                    return Err(format!("split 未知 orientation：{other}（支持 vertical / horizontal）"));
                }
            };
            let read_f32 = |field: &str| -> Result<Option<f32>, String> {
                match node.get(field) {
                    None | Some(Value::Null) => Ok(None),
                    Some(value) => value
                        .as_f64()
                        .filter(|number| number.is_finite())
                        .map(|number| Some(number as f32))
                        .ok_or_else(|| format!("split {field} 必须是数字")),
                }
            };
            let value = read_f32("value")?.unwrap_or(320.0);
            let min = read_f32("min")?.unwrap_or(160.0);
            let max = read_f32("max")?.unwrap_or(720.0);
            if min < 0.0 || max <= min {
                return Err(format!("split min/max 范围不合法：min={min}, max={max}"));
            }
            let action = match node.get("action") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => {
                    let text = text.trim();
                    if text.is_empty() {
                        None
                    } else if text.chars().count() > 128 {
                        return Err("split action 过长".into());
                    } else {
                        Some(text.to_string())
                    }
                }
                Some(_) => return Err("split action 必须是字符串".into()),
            };
            let args = node.get("args").cloned().unwrap_or_else(|| json!({}));
            if !args.is_object() && !args.is_null() {
                return Err("split args 必须是对象".into());
            }
            let raw_children = node
                .get("children")
                .and_then(Value::as_array)
                .ok_or_else(|| "split 缺少 children 数组".to_string())?;
            if raw_children.len() != 2 {
                return Err("split 必须正好包含 2 个子节点".into());
            }
            let mut children = Vec::with_capacity(2);
            for child in raw_children {
                children.push(parse_ui_node(child, depth + 1, count)?);
            }
            return Ok(PluginUiNode::Split(PluginSplit {
                key,
                orientation,
                value: value.clamp(min, max),
                min,
                max,
                action,
                args,
                children,
            }));
        }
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
            let mono = node.get("mono").and_then(Value::as_bool).unwrap_or(false);
            let background = match node.get("background") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(PluginTone::parse(Some(s))?),
                Some(_) => return Err("text background 必须是 tone 字符串".into()),
            };
            let markdown = match node.get("markdown") {
                None | Some(Value::Null) => false,
                Some(x) => x
                    .as_bool()
                    .ok_or_else(|| "text markdown 必须是布尔值".to_string())?,
            };
            Ok(PluginUiNode::Text {
                text,
                tone,
                size,
                grow,
                truncate,
                wrap,
                max_lines,
                mono,
                background,
                markdown,
            })
        }
        "input" => {
            let key = node
                .get("key")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| valid_id(s))
                .ok_or_else(|| {
                    "input 缺少合法 key（只允许字母数字、点、下划线、中划线，且不超过 64 字符）"
                        .to_string()
                })?
                .to_string();
            let value = match node.get("value") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => {
                    if s.chars().count() > PLUGIN_INPUT_VALUE_MAX_CHARS {
                        return Err(format!(
                            "input value 文本超过限制（最多 {PLUGIN_INPUT_VALUE_MAX_CHARS} 字符）"
                        ));
                    }
                    s.clone()
                }
                Some(_) => return Err("input value 必须是字符串".into()),
            };
            let placeholder = match node.get("placeholder") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => s.chars().take(256).collect(),
                Some(_) => return Err("input placeholder 必须是字符串".into()),
            };
            let label = match node.get("label") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => s.chars().take(256).collect(),
                Some(_) => return Err("input label 必须是字符串".into()),
            };
            let multiline = node.get("multiline").and_then(Value::as_bool).unwrap_or(false);
            let submit_action = match node.get("submitAction") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => {
                    let trimmed = s.trim();
                    if trimmed.is_empty() {
                        return Err("input submitAction 不能为空字符串".into());
                    }
                    Some(trimmed.to_string())
                }
                Some(_) => return Err("input submitAction 必须是字符串".into()),
            };
            let submit_args = node.get("submitArgs").cloned().unwrap_or_else(|| json!({}));
            if !submit_args.is_object() && !submit_args.is_null() {
                return Err("input submitArgs 必须是对象".into());
            }
            let change_action = match node.get("changeAction") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => {
                    let trimmed = s.trim();
                    if trimmed.is_empty() {
                        return Err("input changeAction 不能为空字符串".into());
                    }
                    Some(trimmed.to_string())
                }
                Some(_) => return Err("input changeAction 必须是字符串".into()),
            };
            let change_args = node.get("changeArgs").cloned().unwrap_or_else(|| json!({}));
            if !change_args.is_object() && !change_args.is_null() {
                return Err("input changeArgs 必须是对象".into());
            }
            let change_delay_ms = match node.get("changeDelayMs") {
                None | Some(Value::Null) => 600,
                Some(x) => {
                    let n = x
                        .as_f64()
                        .ok_or_else(|| "input changeDelayMs 必须是数字".to_string())?;
                    if !n.is_finite() {
                        return Err("input changeDelayMs 必须是有限数字".into());
                    }
                    n.clamp(100.0, 10000.0).round() as u32
                }
            };
            let grow = node.get("grow").and_then(Value::as_bool).unwrap_or(false);
            let markdown = match node.get("markdown") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(value)) => *value,
                Some(_) => return Err("input markdown 必须是布尔值".into()),
            };
            let compact = match node.get("compact") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(value)) => *value,
                Some(_) => return Err("input compact 必须是布尔值".into()),
            };
            Ok(PluginUiNode::Input {
                key,
                value,
                placeholder,
                label,
                multiline,
                submit_action,
                submit_args,
                change_action,
                change_args,
                change_delay_ms,
                grow,
                markdown,
                compact,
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
            let caption = parse_control_caption(node, "button")?;
            let icon = parse_icon_name(node, "icon", false)?;
            let tone = PluginTone::parse(node.get("tone").and_then(Value::as_str))?;
            let disabled = node.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            let args = node.get("args").cloned().unwrap_or_else(|| json!({}));
            if !args.is_object() && !args.is_null() {
                return Err("button args 必须是对象".into());
            }
            let grow = node.get("grow").and_then(Value::as_bool).unwrap_or(false);
            let grow_weight = parse_grow_weight(node, "button")?;
            let variant = PluginControlVariant::parse(node.get("variant"), "button")?;
            let divider = node.get("divider").and_then(Value::as_bool).unwrap_or(false);
            let primary = node.get("primary").and_then(Value::as_bool).unwrap_or(false);
            let align_start = match node.get("align").and_then(Value::as_str) {
                None | Some("center") => false,
                Some("start") => true,
                Some(other) => return Err(format!("button 未知 align：{other}")),
            };
            let icon_only = node.get("iconOnly").and_then(Value::as_bool).unwrap_or(false);
            if icon_only && icon.is_none() {
                return Err("button iconOnly 需要同时提供 icon".into());
            }
            Ok(PluginUiNode::Button {
                key,
                label,
                caption,
                icon,
                tone,
                disabled,
                action,
                args,
                grow,
                grow_weight,
                variant,
                divider,
                primary,
                align_start,
                icon_only,
            })
        }
        "checkbox" => {
            let checked = node.get("checked").and_then(Value::as_bool).unwrap_or(false);
            let label = required_text(node, "label", "checkbox 节点")?;
            if label.trim().is_empty() {
                return Err("checkbox label 不能为空".into());
            }
            let action = node
                .get("action")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "checkbox 缺少非空 action".to_string())?
                .to_string();
            let key = node
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(64)
                .collect::<String>();
            let args = node.get("args").cloned().unwrap_or_else(|| json!({}));
            if !args.is_object() && !args.is_null() {
                return Err("checkbox args 必须是对象".into());
            }
            let disabled = node.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            Ok(PluginUiNode::Checkbox {
                key,
                checked,
                label,
                action,
                args,
                disabled,
            })
        }
        "dialog" => {
            let key = match node.get("key").and_then(Value::as_str).map(str::trim) {
                None | Some("") => "dialog".to_string(),
                Some(s) if valid_id(s) => s.to_string(),
                Some(_) => {
                    return Err(
                        "dialog key 不合法（只允许字母数字、点、下划线、中划线，且不超过 64 字符）"
                            .into(),
                    );
                }
            };
            let title = required_text(node, "title", "dialog 节点")?;
            if title.trim().is_empty() {
                return Err("dialog title 不能为空".into());
            }
            let icon = parse_icon_name(node, "icon", false)?;
            let tone = PluginTone::parse(node.get("tone").and_then(Value::as_str))?;
            let width = match node.get("width") {
                None | Some(Value::Null) => 560.0,
                Some(x) => x
                    .as_f64()
                    .ok_or_else(|| "dialog width 必须是数字".to_string())?
                    .clamp(320.0, 900.0) as f32,
            };
            let dismiss_action = match node.get("dismissAction") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => {
                    let trimmed = s.trim();
                    if trimmed.is_empty() {
                        return Err("dialog dismissAction 不能为空字符串".into());
                    }
                    Some(trimmed.to_string())
                }
                Some(_) => return Err("dialog dismissAction 必须是字符串".into()),
            };
            let dismiss_args = node.get("dismissArgs").cloned().unwrap_or_else(|| json!({}));
            if !dismiss_args.is_object() && !dismiss_args.is_null() {
                return Err("dialog dismissArgs 必须是对象".into());
            }
            let children = parse_children(node, depth, count)?;
            Ok(PluginUiNode::Dialog(PluginDialog {
                key,
                title,
                icon,
                tone,
                width,
                dismiss_action,
                dismiss_args,
                children,
            }))
        }
        "select" => {
            let key = node
                .get("key")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| valid_id(s))
                .ok_or_else(|| {
                    "select 缺少合法 key（只允许字母数字、点、下划线、中划线，且不超过 64 字符）"
                        .to_string()
                })?
                .to_string();
            let value = match node.get("value") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => truncate_text(s, "select value")?,
                Some(_) => return Err("select value 必须是字符串".into()),
            };
            let placeholder = match node.get("placeholder") {
                None | Some(Value::Null) => "请选择".to_string(),
                Some(Value::String(s)) => s.chars().take(256).collect(),
                Some(_) => return Err("select placeholder 必须是字符串".into()),
            };
            let action = node
                .get("action")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "select 缺少非空 action".to_string())?
                .to_string();
            let args = node.get("args").cloned().unwrap_or_else(|| json!({}));
            if !args.is_object() && !args.is_null() {
                return Err("select args 必须是对象".into());
            }
            let raw_options = node
                .get("options")
                .and_then(Value::as_array)
                .ok_or_else(|| "select 缺少 options 数组".to_string())?;
            if raw_options.len() > 200 {
                return Err("select options 最多 200 项".into());
            }
            let mut options: Vec<PluginSelectOption> = Vec::with_capacity(raw_options.len());
            for (index, item) in raw_options.iter().enumerate() {
                if !item.is_object() {
                    return Err(format!("select option[{index}] 必须是对象"));
                }
                let ctx = format!("select option[{index}]");
                let opt_value = required_text(item, "value", &ctx)?;
                if opt_value.trim().is_empty() {
                    return Err(format!("{ctx} value 不能为空"));
                }
                if options.iter().any(|existing| existing.value == opt_value) {
                    return Err(format!("select option value 重复：{opt_value}"));
                }
                let label = required_text(item, "label", &ctx)?;
                if label.trim().is_empty() {
                    return Err(format!("{ctx} label 不能为空"));
                }
                let badge = match item.get("badge") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(s)) => Some(s.chars().take(60).collect()),
                    Some(_) => return Err(format!("{ctx} badge 必须是字符串")),
                };
                let tone = PluginTone::parse(item.get("tone").and_then(Value::as_str))?;
                let icon = parse_icon_name(item, "icon", false)?;
                let disabled = item.get("disabled").and_then(Value::as_bool).unwrap_or(false);
                let opt_args = match item.get("args") {
                    None | Some(Value::Null) => None,
                    Some(v) if v.is_object() => Some(v.clone()),
                    Some(_) => return Err(format!("{ctx} args 必须是对象")),
                };
                options.push(PluginSelectOption {
                    value: opt_value,
                    label,
                    badge,
                    tone,
                    icon,
                    disabled,
                    args: opt_args,
                });
            }
            Ok(PluginUiNode::Select(PluginSelect {
                key,
                value,
                placeholder,
                caption: parse_control_caption(node, "select")?,
                action,
                args,
                options,
                grow: node.get("grow").and_then(Value::as_bool).unwrap_or(true),
                grow_weight: parse_grow_weight(node, "select")?,
                variant: PluginControlVariant::parse(node.get("variant"), "select")?,
                divider: node.get("divider").and_then(Value::as_bool).unwrap_or(false),
                disabled: node.get("disabled").and_then(Value::as_bool).unwrap_or(false),
            }))
        }
        other => Err(format!("未知插件 UI 节点类型：{other}")),
    }
}

fn parse_messages(value: &Value, context: &str) -> Result<Vec<PluginMessage>, String> {
    let Some(raw) = value.get("messages") else {
        return Ok(Vec::new());
    };
    if raw.is_null() {
        return Ok(Vec::new());
    }
    let arr = raw
        .as_array()
        .ok_or_else(|| format!("{context} 响应 messages 必须是数组"))?;
    if arr.len() > PLUGIN_MESSAGES_MAX {
        return Err(format!(
            "{context} 响应 messages 最多 {PLUGIN_MESSAGES_MAX} 条"
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| format!("{context} 响应 messages 项必须是对象"))?;
        let key = match obj.get("key") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if valid_id(s.trim()) => Some(s.trim().to_string()),
            Some(_) => return Err("插件消息 key 不合法（只允许字母数字、点、下划线、中划线）".into()),
        };
        let level = match obj.get("level") {
            None | Some(Value::Null) => PluginMessageLevel::Info,
            Some(Value::String(s)) => PluginMessageLevel::parse(Some(s))?,
            Some(_) => return Err("插件消息 level 必须是字符串".into()),
        };
        let title = required_text(item, "title", "插件消息")?;
        if title.trim().is_empty() {
            return Err("插件消息 title 不能为空".into());
        }
        if title.chars().count() > PLUGIN_MESSAGE_TITLE_MAX {
            return Err(format!(
                "插件消息 title 超过限制（最多 {PLUGIN_MESSAGE_TITLE_MAX} 字符）"
            ));
        }
        let body = match obj.get("body") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => {
                if s.chars().count() > PLUGIN_MESSAGE_BODY_MAX {
                    return Err(format!(
                        "插件消息 body 超过限制（最多 {PLUGIN_MESSAGE_BODY_MAX} 字符）"
                    ));
                }
                s.clone()
            }
            Some(_) => return Err("插件消息 body 必须是字符串".into()),
        };
        let mut actions = Vec::new();
        if let Some(raw_actions) = obj.get("actions") {
            if !raw_actions.is_null() {
                let arr = raw_actions
                    .as_array()
                    .ok_or_else(|| "插件消息 actions 必须是数组".to_string())?;
                if arr.len() > PLUGIN_MESSAGE_ACTIONS_MAX {
                    return Err(format!(
                        "插件消息 actions 最多 {PLUGIN_MESSAGE_ACTIONS_MAX} 项"
                    ));
                }
                for action in arr {
                    let label = required_text(action, "label", "插件消息 action")?;
                    if label.trim().is_empty() || label.chars().count() > 24 {
                        return Err("插件消息 action label 必须为 1..=24 个字符".into());
                    }
                    let action_name = action
                        .get("action")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && s.chars().count() <= 64)
                        .ok_or_else(|| "插件消息 action 缺少非空 action（最多 64 字符）".to_string())?
                        .to_string();
                    let args = action.get("args").cloned().unwrap_or_else(|| json!({}));
                    if !args.is_object() && !args.is_null() {
                        return Err("插件消息 action args 必须是对象".into());
                    }
                    actions.push(PluginMessageAction {
                        label: label.trim().to_string(),
                        action: action_name,
                        args,
                    });
                }
            }
        }
        out.push(PluginMessage {
            key,
            level,
            title: title.trim().to_string(),
            body: body.trim().to_string(),
            actions,
        });
    }
    Ok(out)
}

fn parse_task_spec(value: &Value, context: &str) -> Result<Option<PluginTaskSpec>, String> {
    let Some(raw) = value.get("task") else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let obj = raw
        .as_object()
        .ok_or_else(|| format!("{context} 响应 task 必须是对象"))?;
    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= PLUGIN_MESSAGE_TITLE_MAX)
        .ok_or_else(|| "插件任务 title 必须为 1..=120 个字符".to_string())?
        .to_string();
    let subtitle = match obj.get("subtitle") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => truncate_text(s, "插件任务 subtitle")?,
        Some(_) => return Err("插件任务 subtitle 必须是字符串".into()),
    };
    let action = obj
        .get("action")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 64)
        .ok_or_else(|| "插件任务缺少非空 action（最多 64 字符）".to_string())?
        .to_string();
    let args = obj.get("args").cloned().unwrap_or_else(|| json!({}));
    if !args.is_object() && !args.is_null() {
        return Err("插件任务 args 必须是对象".into());
    }
    let cancelable = match obj.get("cancelable") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("插件任务 cancelable 必须是布尔值".into()),
    };
    Ok(Some(PluginTaskSpec {
        title,
        subtitle,
        action,
        args,
        cancelable,
    }))
}

fn parse_topbar_node(
    value: &Value,
    context: &str,
    count: &mut usize,
) -> Result<Option<PluginUiNode>, String> {
    match value.get("topbar") {
        None | Some(Value::Null) => Ok(None),
        Some(node) => {
            let parsed = parse_ui_node(node, 0, count)?;
            if !matches!(parsed, PluginUiNode::Row(_)) {
                return Err(format!("{context} 响应 topbar 必须是 row 节点"));
            }
            Ok(Some(parsed))
        }
    }
}

fn parse_menus(
    value: &Value,
    context: &str,
    count: &mut usize,
) -> Result<Vec<PluginMenu>, String> {
    let Some(raw) = value.get("menus") else {
        return Ok(Vec::new());
    };
    if raw.is_null() {
        return Ok(Vec::new());
    }
    let list = raw
        .as_array()
        .ok_or_else(|| format!("{context} 响应 menus 必须是数组"))?;
    if list.len() > 8 {
        return Err(format!("{context} 响应 menus 最多 8 个菜单"));
    }
    let mut menus = Vec::with_capacity(list.len());
    for (mi, menu) in list.iter().enumerate() {
        let title = menu
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{context} 响应 menus[{mi}] 缺少非空 title"))?;
        if title.chars().count() > 24 {
            return Err(format!("{context} 响应 menus[{mi}].title 过长（最多 24 字符）"));
        }
        let id = menu
            .get("key")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| title.to_string());
        if !valid_id(&id) {
            return Err(format!("{context} 响应 menus[{mi}].key 不合法：{id}"));
        }
        let entries = menu
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{context} 响应 menus[{mi}]（{title}）缺少 items 数组"))?;
        if entries.len() > 32 {
            return Err(format!("{context} 响应 menus[{mi}]（{title}）条目过多（最多 32 项）"));
        }
        let mut items = Vec::with_capacity(entries.len());
        for (ii, item) in entries.iter().enumerate() {
            let separator = item.get("separator").and_then(Value::as_bool) == Some(true)
                || item.get("type").and_then(Value::as_str) == Some("separator");
            if separator {
                if !items.is_empty() && !matches!(items.last(), Some(PluginMenuItem::Separator)) {
                    items.push(PluginMenuItem::Separator);
                }
                continue;
            }
            let label = item
                .get("label")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    format!("{context} 响应 menu {id} 的 items[{ii}] 缺少非空 label")
                })?;
            if label.chars().count() > 48 {
                return Err(format!("{context} 响应 menu {id} 的菜单项文字过长（最多 48 字符）"));
            }
            let action = item
                .get("action")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    format!("{context} 响应 menu {id} 的菜单项「{label}」缺少 action")
                })?;
            if action.chars().count() > 128 {
                return Err(format!("{context} 响应 menu {id} 的 action 过长"));
            }
            let args = item.get("args").cloned().unwrap_or_else(|| json!({}));
            if !args.is_object() && !args.is_null() {
                return Err(format!("{context} 响应 menu {id} 的 args 必须是对象"));
            }
            let disabled = item.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            let checked = item.get("checked").and_then(Value::as_bool).unwrap_or(false);
            *count += 1;
            if *count > PLUGIN_UI_MAX_NODES {
                return Err(format!("插件 UI 节点超过 {PLUGIN_UI_MAX_NODES} 个限制"));
            }
            items.push(PluginMenuItem::Action {
                label: label.to_string(),
                action: action.to_string(),
                args,
                disabled,
                checked,
            });
        }
        while matches!(items.last(), Some(PluginMenuItem::Separator)) {
            items.pop();
        }
        menus.push(PluginMenu {
            id,
            title: title.to_string(),
            items,
        });
    }
    Ok(menus)
}

pub fn parse_render_response(value: &Value) -> Result<PluginRenderResponse, String> {
    check_ok(value, "render")?;
    let ui = value
        .get("ui")
        .ok_or_else(|| "render 响应缺少 ui 字段".to_string())?;
    let mut count = 0usize;
    let ui = parse_ui_node(ui, 0, &mut count)?;
    let messages = parse_messages(value, "render")?;
    let topbar = parse_topbar_node(value, "render", &mut count)?;
    let menus = parse_menus(value, "render", &mut count)?;
    Ok(PluginRenderResponse {
        ui,
        messages,
        topbar,
        menus,
    })
}

pub fn parse_action_response(value: &Value) -> Result<PluginActionResponse, String> {
    check_ok(value, "action")?;
    let toast = value
        .get("toast")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.chars().take(512).collect::<String>());
    let mut count = 0usize;
    let ui = match value.get("ui") {
        None | Some(Value::Null) => None,
        Some(node) => Some(parse_ui_node(node, 0, &mut count)?),
    };
    let state = match value.get("state") {
        None | Some(Value::Null) => None,
        Some(Value::Object(obj)) => {
            if obj.len() > 64 {
                return Err("action 响应 state 字段过多（最多 64 项）".into());
            }
            for (k, v) in obj {
                if !valid_id(k) {
                    return Err(format!("action 响应 state 键不合法：{k}"));
                }
                match v {
                    Value::String(s) => {
                        truncate_text(s, "action 响应 state")?;
                    }
                    Value::Null => {}
                    _ => {
                        return Err(format!("action 响应 state.{k} 必须是字符串或 null"));
                    }
                }
            }
            Some(obj.clone())
        }
        Some(_) => return Err("action 响应 state 字段必须是对象".into()),
    };
    let messages = parse_messages(value, "action")?;
    let task = parse_task_spec(value, "action")?;
    let topbar = parse_topbar_node(value, "action", &mut count)?;
    let menus = parse_menus(value, "action", &mut count)?;
    Ok(PluginActionResponse {
        toast,
        ui,
        state,
        messages,
        task,
        topbar,
        menus,
    })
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
    fn parses_min_app_version_and_gates_incompatible_manifest() {
        let mut raw = manifest_json();
        raw["minAppVersion"] = json!("99.0.0");
        let m = parse_manifest(&raw, Path::new("/tmp/demo")).unwrap();
        assert_eq!(m.min_app_version.as_deref(), Some("99.0.0"));
        let reason = m.incompatible_reason().unwrap();
        assert!(reason.contains("需要 AppDock >= v99.0.0"), "{reason}");
        assert!(is_ui_protocol_error(
            "button 未知 variant：tab（支持 default / segment / row / tab）"
        ));
        assert!(!is_ui_protocol_error("仓库存在未解决冲突"));

        let mut compatible = manifest_json();
        compatible["minAppVersion"] = json!("0.1.0");
        let m = parse_manifest(&compatible, Path::new("/tmp/demo")).unwrap();
        assert!(m.incompatible_reason().is_none());

        let mut empty = manifest_json();
        empty["minAppVersion"] = json!("  ");
        assert!(parse_manifest(&empty, Path::new("/tmp/demo")).is_err());

        let api = plugin_incompatible_reason(2, None).unwrap();
        assert!(api.contains("apiVersion 2"), "{api}");
    }

    #[test]
    fn parses_messages_and_task_spec_from_action_and_render() {
        let render = json!({
            "ok": true,
            "ui": {"type": "text", "text": "hi"},
            "messages": [{
                "key": "sync-note",
                "level": "warning",
                "title": "同步提醒",
                "body": "有 2 个仓库等待同步",
                "actions": [
                    {"label": "立即同步", "action": "sync", "args": {"force": true}}
                ]
            }]
        });
        let response = parse_render_response(&render).unwrap();
        assert_eq!(response.messages.len(), 1);
        assert_eq!(response.messages[0].key.as_deref(), Some("sync-note"));
        assert_eq!(response.messages[0].level, PluginMessageLevel::Warning);
        assert_eq!(response.messages[0].actions.len(), 1);
        assert_eq!(response.messages[0].actions[0].args, json!({"force": true}));

        let action = json!({
            "ok": true,
            "toast": "已开始",
            "messages": [{"level": "ok", "title": "任务已排队"}],
            "task": {
                "title": "导出报告",
                "subtitle": "生成中",
                "action": "export-run",
                "args": {"format": "csv"},
                "cancelable": false
            }
        });
        let response = parse_action_response(&action).unwrap();
        assert_eq!(response.messages.len(), 1);
        assert_eq!(response.messages[0].level, PluginMessageLevel::Success);
        assert_eq!(response.messages[0].body, "");
        let task = response.task.unwrap();
        assert_eq!(task.title, "导出报告");
        assert_eq!(task.subtitle, "生成中");
        assert_eq!(task.action, "export-run");
        assert_eq!(task.args, json!({"format": "csv"}));
        assert!(!task.cancelable);

        let mut too_many = json!({
            "ok": true,
            "ui": {"type": "text", "text": "hi"},
            "messages": []
        });
        for i in 0..=PLUGIN_MESSAGES_MAX {
            too_many["messages"].as_array_mut().unwrap().push(json!({
                "title": format!("m{i}")
            }));
        }
        assert!(parse_render_response(&too_many).unwrap_err().contains("最多"));

        let bad_level = json!({
            "ok": true,
            "ui": {"type": "text", "text": "hi"},
            "messages": [{"title": "x", "level": "fatal"}]
        });
        assert!(parse_render_response(&bad_level).unwrap_err().contains("level"));

        let bad_task = json!({
            "ok": true,
            "task": {"title": "t", "action": "run", "cancelable": "yes"}
        });
        assert!(
            parse_action_response(&bad_task)
                .unwrap_err()
                .contains("cancelable")
        );
        let bad_level_type = json!({
            "ok": true,
            "ui": {"type": "text", "text": "hi"},
            "messages": [{"title": "x", "level": 3}]
        });
        assert!(
            parse_render_response(&bad_level_type)
                .unwrap_err()
                .contains("level")
        );
    }

    #[test]
    fn parses_page_topbar_row_and_rejects_non_row() {
        let render = json!({
            "ok": true,
            "ui": {"type": "text", "text": "page"},
            "topbar": {
                "type": "row",
                "gap": 8,
                "align": "center",
                "children": [
                    {"type": "button", "key": "refresh", "label": "刷新", "action": "refresh", "icon": "refresh"}
                ]
            }
        });
        let response = parse_render_response(&render).unwrap();
        let Some(PluginUiNode::Row(layout)) = response.topbar else {
            panic!("expected topbar row");
        };
        assert_eq!(layout.children.len(), 1);

        let action = json!({
            "ok": true,
            "toast": "已刷新",
            "topbar": {
                "type": "row",
                "gap": 6,
                "children": [
                    {"type": "button", "key": "add", "label": "添加仓库", "action": "add"}
                ]
            }
        });
        let response = parse_action_response(&action).unwrap();
        assert!(matches!(response.topbar, Some(PluginUiNode::Row(_))));

        let missing = json!({"ok": true, "ui": {"type": "text", "text": "page"}});
        assert!(parse_render_response(&missing).unwrap().topbar.is_none());

        let bad = json!({
            "ok": true,
            "ui": {"type": "text", "text": "page"},
            "topbar": {"type": "text", "text": "not a row"}
        });
        let err = parse_render_response(&bad).unwrap_err();
        assert!(err.contains("topbar") && err.contains("row"), "{err}");
    }

    #[test]
    fn parses_plugin_menus_and_separators() {
        let render = json!({
            "ok": true,
            "ui": {"type": "text", "text": "page"},
            "menus": [{
                "key": "view",
                "title": "View",
                "items": [
                    {"label": "变更", "action": "setTab", "args": {"tab": "changes"}, "checked": true},
                    {"separator": true},
                    {"label": "历史", "action": "setTab", "args": {"tab": "history"}},
                    {"label": "刷新", "action": "refresh", "disabled": true},
                    {"separator": true}
                ]
            }]
        });
        let response = parse_render_response(&render).unwrap();
        assert_eq!(response.menus.len(), 1);
        let menu = &response.menus[0];
        assert_eq!(menu.id, "view");
        assert_eq!(menu.title, "View");
        assert_eq!(menu.items.len(), 4);
        assert!(matches!(menu.items[1], PluginMenuItem::Separator));
        match &menu.items[0] {
            PluginMenuItem::Action {
                label,
                action,
                args,
                disabled,
                checked,
            } => {
                assert_eq!(label, "变更");
                assert_eq!(action, "setTab");
                assert_eq!(args["tab"], "changes");
                assert!(!disabled);
                assert!(checked);
            }
            other => panic!("expected action, got {other:?}"),
        }
        match &menu.items[3] {
            PluginMenuItem::Action { disabled, checked, .. } => {
                assert!(disabled);
                assert!(!checked);
            }
            other => panic!("expected action, got {other:?}"),
        }

        let missing = json!({"ok": true, "ui": {"type": "text", "text": "page"}});
        assert!(parse_render_response(&missing).unwrap().menus.is_empty());

        let action = json!({
            "ok": true,
            "menus": [{"title": "File", "items": [{"label": "刷新", "action": "refresh"}]}]
        });
        let resp = parse_action_response(&action).unwrap();
        assert_eq!(resp.menus.len(), 1);
        assert_eq!(resp.menus[0].id, "File");

        for (bad, needle) in [
            (
                json!({"ok": true, "ui": {"type": "text", "text": "p"}, "menus": {}}),
                "menus",
            ),
            (
                json!({"ok": true, "ui": {"type": "text", "text": "p"}, "menus": [{"items": []}]}),
                "title",
            ),
            (
                json!({"ok": true, "ui": {"type": "text", "text": "p"}, "menus": [{"title": "File"}]}),
                "items",
            ),
            (
                json!({"ok": true, "ui": {"type": "text", "text": "p"}, "menus": [{"title": "File", "items": [{"label": "刷新"}]}]}),
                "action",
            ),
            (
                json!({"ok": true, "ui": {"type": "text", "text": "p"}, "menus": [{"title": "File", "items": [{"label": "刷新", "action": "refresh", "args": []}]}]}),
                "args",
            ),
        ] {
            let err = parse_render_response(&bad).unwrap_err();
            assert!(err.contains(needle), "expected {needle:?} in {err:?}");
        }
    }

    #[test]
    fn parses_dialog_node_and_validates_fields() {
        let value = json!({
            "ok": true,
            "ui": {
                "type": "col",
                "children": [
                    {"type": "text", "text": "page"},
                    {
                        "type": "dialog",
                        "key": "add-repo",
                        "title": "添加仓库",
                        "icon": "plus",
                        "tone": "accent",
                        "width": 620,
                        "dismissAction": "closeAdd",
                        "dismissArgs": {"from": "modal"},
                        "children": [
                            {"type": "input", "key": "repoPath", "label": "路径"},
                            {"type": "button", "label": "添加", "action": "addRepo"}
                        ]
                    }
                ]
            }
        });
        let response = parse_render_response(&value).unwrap();
        let PluginUiNode::Col(layout) = response.ui else {
            panic!("expected col");
        };
        assert_eq!(layout.children.len(), 2);
        let PluginUiNode::Dialog(dialog) = &layout.children[1] else {
            panic!("expected dialog");
        };
        assert_eq!(dialog.key, "add-repo");
        assert_eq!(dialog.title, "添加仓库");
        assert_eq!(dialog.icon.as_deref(), Some("plus"));
        assert_eq!(dialog.tone, PluginTone::Accent);
        assert_eq!(dialog.width, 620.0);
        assert_eq!(dialog.dismiss_action.as_deref(), Some("closeAdd"));
        assert_eq!(dialog.dismiss_args["from"], "modal");
        assert_eq!(dialog.children.len(), 2);

        let minimal = json!({
            "ok": true,
            "ui": {"type": "dialog", "title": "确认", "children": []}
        });
        let response = parse_render_response(&minimal).unwrap();
        let PluginUiNode::Dialog(dialog) = response.ui else {
            panic!("expected dialog");
        };
        assert_eq!(dialog.key, "dialog");
        assert_eq!(dialog.width, 560.0);
        assert_eq!(dialog.tone, PluginTone::Default);
        assert!(dialog.dismiss_action.is_none());

        for (bad, needle) in [
            (
                json!({"ok": true, "ui": {"type": "dialog", "children": []}}),
                "title",
            ),
            (
                json!({"ok": true, "ui": {"type": "dialog", "title": "  ", "children": []}}),
                "title",
            ),
            (
                json!({"ok": true, "ui": {"type": "dialog", "title": "x", "key": "bad key!", "children": []}}),
                "key",
            ),
            (
                json!({"ok": true, "ui": {"type": "dialog", "title": "x", "dismissAction": " ", "children": []}}),
                "dismissAction",
            ),
            (
                json!({"ok": true, "ui": {"type": "dialog", "title": "x", "dismissArgs": [], "children": []}}),
                "dismissArgs",
            ),
            (
                json!({"ok": true, "ui": {"type": "dialog", "title": "x"}}),
                "children",
            ),
        ] {
            let err = parse_render_response(&bad).unwrap_err();
            assert!(err.contains(needle), "expected `{needle}` in: {err}");
        }
    }

    #[test]
    fn parses_split_node_and_validates_children() {
        let value = json!({
            "ok": true,
            "ui": {
                "type": "split",
                "key": "sidebar-split",
                "orientation": "vertical",
                "value": 336,
                "min": 240,
                "max": 720,
                "action": "setSplit",
                "args": {"name": "sidebarWidth"},
                "children": [
                    {"type": "text", "text": "left"},
                    {"type": "text", "text": "right"}
                ]
            }
        });
        let response = parse_render_response(&value).unwrap();
        let PluginUiNode::Split(split) = response.ui else {
            panic!("expected split");
        };
        assert_eq!(split.key, "sidebar-split");
        assert_eq!(split.orientation, PluginSplitOrientation::Vertical);
        assert_eq!(split.value, 336.0);
        assert_eq!(split.min, 240.0);
        assert_eq!(split.max, 720.0);
        assert_eq!(split.action.as_deref(), Some("setSplit"));
        assert_eq!(split.args["name"], "sidebarWidth");
        assert_eq!(split.children.len(), 2);
        for (bad, needle) in [
            (
                json!({"ok": true, "ui": {"type": "split", "children": [{"type": "text", "text": "a"}]}}),
                "2 个子节点",
            ),
            (
                json!({"ok": true, "ui": {"type": "split", "orientation": "diagonal", "children": [{"type": "text", "text": "a"}, {"type": "text", "text": "b"}]}}),
                "orientation",
            ),
            (
                json!({"ok": true, "ui": {"type": "split", "min": 300, "max": 200, "children": [{"type": "text", "text": "a"}, {"type": "text", "text": "b"}]}}),
                "min/max",
            ),
        ] {
            let err = parse_render_response(&bad).unwrap_err();
            assert!(err.contains(needle), "expected {needle:?} in {err:?}");
        }
    }

    #[test]
    fn parses_select_node_and_validates_fields() {
        let value = json!({
            "ok": true,
            "ui": {
                "type": "select",
                "key": "repo-select",
                "value": "D:/repo",
                "placeholder": "选择仓库",
                "action": "selectRepo",
                "args": {"from": "header"},
                "grow": true,
                "growWeight": 1.75,
                "variant": "segment",
                "caption": "Current repository",
                "divider": true,
                "options": [
                    {"value": "D:/repo", "label": "repo", "badge": "3", "tone": "accent", "args": {"path": "D:/repo"}},
                    {"value": "D:/other", "label": "other", "icon": "folder", "disabled": true}
                ]
            }
        });
        let response = parse_render_response(&value).unwrap();
        let PluginUiNode::Select(select) = response.ui else {
            panic!("expected select");
        };
        assert_eq!(select.key, "repo-select");
        assert_eq!(select.value, "D:/repo");
        assert_eq!(select.placeholder, "选择仓库");
        assert_eq!(select.action, "selectRepo");
        assert!(select.grow);
        assert_eq!(select.grow_weight, Some(1.75));
        assert_eq!(select.variant, PluginControlVariant::Segment);
        assert_eq!(select.caption.as_deref(), Some("Current repository"));
        assert!(select.divider);
        assert!(!select.disabled);
        assert_eq!(select.options.len(), 2);
        assert_eq!(select.options[0].badge.as_deref(), Some("3"));
        assert_eq!(select.options[0].tone, PluginTone::Accent);
        assert_eq!(select.options[0].args.as_ref().unwrap()["path"], "D:/repo");
        assert_eq!(select.options[1].icon.as_deref(), Some("folder"));
        assert!(select.options[1].disabled);

        let minimal = json!({
            "ok": true,
            "ui": {"type": "select", "key": "pick", "action": "pick", "options": []}
        });
        let response = parse_render_response(&minimal).unwrap();
        let PluginUiNode::Select(select) = response.ui else {
            panic!("expected select");
        };
        assert_eq!(select.placeholder, "请选择");
        assert!(select.grow);
        assert_eq!(select.variant, PluginControlVariant::Default);
        assert!(select.caption.is_none());
        assert!(select.grow_weight.is_none());
        assert!(!select.divider);
        assert!(select.options.is_empty());

        for (bad, needle) in [
            (
                json!({"ok": true, "ui": {"type": "select", "key": "pick", "action": "a", "options": [{"value": "x"}]}}),
                "label",
            ),
            (
                json!({"ok": true, "ui": {"type": "select", "key": "pick", "action": "a", "options": [{"value": " ", "label": "x"}]}}),
                "value",
            ),
            (
                json!({"ok": true, "ui": {"type": "select", "key": "pick", "action": "a", "options": [{"value": "x", "label": "A"}, {"value": "x", "label": "B"}]}}),
                "重复",
            ),
            (
                json!({"ok": true, "ui": {"type": "select", "key": "pick", "action": "a", "options": [{"value": "x", "label": "A", "badge": 1}]}}),
                "badge",
            ),
            (
                json!({"ok": true, "ui": {"type": "select", "key": "pick", "action": "a", "options": [{"value": "x", "label": "A", "args": []}]}}),
                "args",
            ),
            (
                json!({"ok": true, "ui": {"type": "select", "key": "bad key", "action": "a", "options": []}}),
                "key",
            ),
            (
                json!({"ok": true, "ui": {"type": "select", "key": "pick", "action": "a"}}),
                "options",
            ),
            (
                json!({"ok": true, "ui": {"type": "select", "key": "pick", "action": " ", "options": []}}),
                "action",
            ),
            (
                json!({"ok": true, "ui": {"type": "select", "key": "pick", "action": "a", "variant": "huge", "options": []}}),
                "variant",
            ),
            (
                json!({"ok": true, "ui": {"type": "select", "key": "pick", "action": "a", "growWeight": 0, "options": []}}),
                "growWeight",
            ),
        ] {
            let err = parse_render_response(&bad).unwrap_err();
            assert!(err.contains(needle), "expected `{needle}` in: {err}");
        }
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
    fn parses_page_only_manifest_and_rejects_empty_or_bad_pages() {
        let mut value = manifest_json();
        value.as_object_mut().unwrap().remove("widgets");
        value["pages"] = json!([
            {
                "id": "git",
                "title": "Git",
                "description": "version control",
                "icon": "code",
                "refreshSecs": 15
            }
        ]);
        let manifest = parse_manifest(&value, Path::new(".")).unwrap();
        assert!(manifest.widgets.is_empty());
        assert_eq!(manifest.pages.len(), 1);
        let page = &manifest.pages[0];
        assert_eq!(page.id, "git");
        assert_eq!(page.title, "Git");
        assert_eq!(page.icon, "code");
        assert_eq!(page.refresh_secs, 15.0);
        assert!(!page.fill);
        assert_eq!(manifest.page_title("git"), "Git");
        let mut filled = value.clone();
        filled["pages"][0]["fill"] = json!(true);
        assert!(parse_manifest(&filled, Path::new(".")).unwrap().pages[0].fill);

        let mut with_shortcuts = value.clone();
        with_shortcuts["pages"][0]["shortcuts"] = json!([
            {"chord": "mod+z", "action": "undo"},
            {"chord": "mod+y", "action": "redo", "args": {"source": "shortcut"}}
        ]);
        let shortcut_manifest = parse_manifest(&with_shortcuts, Path::new(".")).unwrap();
        assert_eq!(shortcut_manifest.pages[0].shortcuts.len(), 2);
        assert_eq!(shortcut_manifest.pages[0].shortcuts[0].chord, "mod+z");
        assert_eq!(shortcut_manifest.pages[0].shortcuts[1].args["source"], "shortcut");
        let mut duplicate_shortcut = with_shortcuts.clone();
        duplicate_shortcut["pages"][0]["shortcuts"][1]["chord"] = json!("MOD+Z");
        assert!(parse_manifest(&duplicate_shortcut, Path::new(".")).unwrap_err().contains("重复"));
        let mut bad_shortcut = with_shortcuts.clone();
        bad_shortcut["pages"][0]["shortcuts"][0]["action"] = json!("");
        assert!(parse_manifest(&bad_shortcut, Path::new(".")).is_err());
        let mut bad_shortcut_args = with_shortcuts;
        bad_shortcut_args["pages"][0]["shortcuts"][0]["args"] = json!([1]);
        assert!(parse_manifest(&bad_shortcut_args, Path::new(".")).unwrap_err().contains("args"));

        let mut bad = value.clone();
        bad["pages"][0]["icon"] = json!("not-a-real-icon");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("未知图标"));
        let mut dup = value.clone();
        let page_copy = dup["pages"][0].clone();
        dup["pages"].as_array_mut().unwrap().push(page_copy);
        assert!(parse_manifest(&dup, Path::new(".")).unwrap_err().contains("重复"));
        let mut empty = value;
        empty.as_object_mut().unwrap().remove("pages");
        assert!(parse_manifest(&empty, Path::new(".")).unwrap_err().contains("至少需要"));
        let mut mixed = manifest_json();
        mixed["pages"] = json!([{"id": "main", "title": "主页面"}]);
        assert!(parse_manifest(&mixed, Path::new(".")).unwrap_err().contains("只能选择一种形态"));
    }

    fn theme_palette_json(accent: &str) -> Value {
        json!({
            "bg": "#0b1020",
            "topbar": "#0f172a",
            "sidebar": "#0a0f1c",
            "drawerBg": "#111827",
            "drawerBgDeep": "#0b1120",
            "modalBg": "#131c2e",
            "modalBgDeep": "#0d1424",
            "toastBg": "#121a2b",
            "text": "#e6edf7",
            "text2": "#b3c0d4",
            "muted": "#7a8aa3",
            "ink": "#080c14",
            "accent": accent,
            "accent2": "#818cf8",
            "warn": "#fbbf24",
            "warnSoft": "#fde68a",
            "ok": "#34d399",
            "okSoft": "#a7f3d0",
            "danger": "#f87171",
            "dangerSoft": "#fecaca",
            "overlayRgb": "#ffffff",
            "overlayGain": 1.0,
            "scrim": "#020617",
            "scrimGain": 0.5
        })
    }

    fn theme_only_manifest_json() -> Value {
        json!({
            "id": "theme.aurora",
            "name": "极光主题",
            "version": "1.0.0",
            "description": "插件提供的自定义主题",
            "author": "tester",
            "apiVersion": 1,
            "themes": [
                {
                    "id": "aurora",
                    "name": "极光",
                    "description": "冷调极光",
                    "dark": theme_palette_json("#22d3ee"),
                    "light": theme_palette_json("#0284c7")
                },
                {
                    "id": "ember",
                    "name": "余烬",
                    "dark": theme_palette_json("#fb923c"),
                    "light": theme_palette_json("#ea580c")
                }
            ]
        })
    }

    #[test]
    fn parses_preinstall_plugin_list_and_embedded_notes_entry() {
        let list = parse_preinstall_plugins(
            r#"{
              "schemaVersion": 1,
              "plugins": [
                {
                  "id": "notes.notes",
                  "source": "https://github.com/EasyGame-Vac/appdock-plugins/tree/main/plugins/notes"
                }
              ]
            }"#,
        )
        .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "notes.notes");
        assert_eq!(list[0].source.repo_label(), "EasyGame-Vac/appdock-plugins");
        assert_eq!(list[0].source.ref_.as_deref(), Some("main"));
        assert_eq!(list[0].source.subdir.as_deref(), Some("plugins/notes"));

        let embedded = preinstall_plugins().expect("embedded preinstall list is valid");
        let notes = embedded
            .iter()
            .find(|entry| entry.id == NOTES_PLUGIN_ID)
            .expect("embedded preinstall list includes notes");
        assert_eq!(notes.source.repo_label(), "EasyGame-Vac/appdock-plugins");
        assert_eq!(notes.source.subdir.as_deref(), Some("plugins/notes"));
        let theme = embedded
            .iter()
            .find(|entry| entry.id == "theme.aurora")
            .expect("embedded preinstall list includes theme-aurora");
        assert_eq!(theme.source.repo_label(), "EasyGame-Vac/appdock-plugins");
        assert_eq!(theme.source.ref_.as_deref(), Some("main"));
        assert_eq!(theme.source.subdir.as_deref(), Some("plugins/theme-aurora"));

        assert!(parse_preinstall_plugins(r#"{"plugins":"bad"}"#).is_err());
        assert!(
            parse_preinstall_plugins(
                r#"{"plugins":[{"id":"core.x","source":"owner/repo"}]}"#
            )
            .unwrap_err()
            .contains("id")
        );
        assert!(
            parse_preinstall_plugins(
                r#"{"plugins":[{"id":"a.b","source":"owner/repo"},{"id":"a.b","source":"owner/repo"}]}"#
            )
            .unwrap_err()
            .contains("重复")
        );
        assert!(
            parse_preinstall_plugins(
                r#"{"plugins":[{"id":"a.b","source":"https://example.com/a/b"}]}"#
            )
            .unwrap_err()
            .contains("source")
        );
    }

    #[test]
    fn parses_locale_only_manifest_and_validates_locale_files() {
        let value = json!({
            "id": "locale.ja-JP",
            "name": "日本語",
            "version": "1.0.0",
            "description": "Japanese language pack",
            "author": "tester",
            "apiVersion": 1,
            "locales": ["ja-JP"]
        });
        let manifest = parse_manifest(&value, Path::new(".")).unwrap();
        assert!(manifest.entry.is_empty());
        assert!(manifest.widgets.is_empty());
        assert!(manifest.pages.is_empty());
        assert!(manifest.themes.is_empty());
        assert_eq!(manifest.locales, vec!["ja-JP"]);

        let mut bad = value.clone();
        bad["locales"] = json!(["x"]);
        assert!(parse_manifest(&bad, Path::new(".")).is_err());
        let mut bad = value.clone();
        bad["locales"] = json!(["ja-JP", "ja_jp"]);
        assert!(parse_manifest(&bad, Path::new(".")).is_err());
        let mut missing = value.clone();
        missing.as_object_mut().unwrap().remove("locales");
        assert!(parse_manifest(&missing, Path::new(".")).is_err());

        let dir = std::env::temp_dir().join(format!(
            "appdock-locale-manifest-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("locales")).unwrap();
        std::fs::write(
            dir.join("plugin.json"),
            serde_json::to_string_pretty(&value).unwrap(),
        )
        .unwrap();
        let pack = json!({
            "locale": "ja-JP",
            "name": "日本語",
            "messages": { "设置": "設定" }
        });
        std::fs::write(
            dir.join("locales").join("ja-JP.json"),
            serde_json::to_string_pretty(&pack).unwrap(),
        )
        .unwrap();
        let loaded = load_manifest_from_dir(&dir).unwrap();
        assert_eq!(loaded.locales, vec!["ja-JP"]);
        std::fs::remove_file(dir.join("locales").join("ja-JP.json")).unwrap();
        assert!(load_manifest_from_dir(&dir).unwrap_err().contains("ja-JP"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_theme_only_manifest_and_validates_palettes() {
        let manifest = parse_manifest(&theme_only_manifest_json(), Path::new(".")).unwrap();
        assert!(manifest.entry.is_empty());
        assert!(manifest.widgets.is_empty());
        assert!(manifest.pages.is_empty());
        assert_eq!(manifest.themes.len(), 2);
        let aurora = manifest.theme("aurora").unwrap();
        assert_eq!(aurora.name, "极光");
        assert_eq!(aurora.description, "冷调极光");
        assert_eq!(aurora.dark.accent, 0x22d3ee);
        assert_eq!(aurora.light.accent, 0x0284c7);
        assert_eq!(aurora.dark.overlay_gain, 1.0);
        assert_eq!(aurora.dark.scrim_gain, 0.5);
        assert!(manifest.theme("missing").is_none());
        assert_eq!(
            PluginThemeRef::parse("theme.aurora:aurora").map(|r| r.storage_key()),
            Some("theme.aurora:aurora".to_string())
        );
        assert!(PluginThemeRef::parse("theme.aurora").is_none());
        assert!(PluginThemeRef::parse("bad id:aurora").is_none());
        assert_eq!(
            PluginThemeRef::new("theme.aurora", "aurora").to_string(),
            "theme.aurora:aurora"
        );

        // 主题可与组件 / 页面共存，但仍需要合法 entry。
        let mut with_widget = manifest_json();
        with_widget["themes"] = theme_only_manifest_json()["themes"].clone();
        let both = parse_manifest(&with_widget, Path::new(".")).unwrap();
        assert_eq!(both.themes.len(), 2);
        with_widget["entry"] = json!([]);
        assert!(parse_manifest(&with_widget, Path::new(".")).is_err());

        let mut bad = theme_only_manifest_json();
        bad["themes"][0].as_object_mut().unwrap().remove("dark");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("dark"));
        let mut bad = theme_only_manifest_json();
        bad["themes"][0]["dark"]["accent"] = json!("22d3ee");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("accent"));
        let mut bad = theme_only_manifest_json();
        bad["themes"][0]["dark"]["bg"] = json!("#12345");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("bg"));
        let mut bad = theme_only_manifest_json();
        bad["themes"][0]["dark"].as_object_mut().unwrap().remove("bg");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("缺少颜色字段 bg"));
        let mut bad = theme_only_manifest_json();
        bad["themes"][0]["dark"]["overlayGain"] = json!(3);
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("overlayGain"));
        let mut bad = theme_only_manifest_json();
        bad["themes"][0]["dark"]["unknown"] = json!("#ffffff");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("未知字段"));
        let mut bad = theme_only_manifest_json();
        bad["themes"][1]["id"] = json!("aurora");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("重复"));
        let mut bad = theme_only_manifest_json();
        bad["themes"][0]["id"] = json!("bad id");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("id"));
        let mut bad = theme_only_manifest_json();
        bad["themes"][0]["name"] = json!("");
        assert!(parse_manifest(&bad, Path::new(".")).unwrap_err().contains("name"));
        let mut too_many = theme_only_manifest_json();
        let mut arr = Vec::new();
        for i in 0..=PLUGIN_THEMES_MAX {
            let mut item = theme_only_manifest_json()["themes"][0].clone();
            item["id"] = json!(format!("theme-{i}"));
            arr.push(item);
        }
        too_many["themes"] = Value::Array(arr);
        assert!(parse_manifest(&too_many, Path::new(".")).unwrap_err().contains("最多"));

        let a = parse_manifest(&theme_only_manifest_json(), Path::new("a")).unwrap();
        let b = parse_manifest(&theme_only_manifest_json(), Path::new("b")).unwrap();
        assert!(a.same_definition(&b));
        let mut changed = theme_only_manifest_json();
        changed["themes"][0]["dark"]["accent"] = json!("#000000");
        let c = parse_manifest(&changed, Path::new("a")).unwrap();
        assert!(!a.same_definition(&c));
    }

    #[test]
    fn discovers_plugins_from_explicit_local_root_and_parent_dir() {
        let base = std::env::temp_dir().join(format!(
            "appdock-local-dir-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&base);
        let single = base.join("single");
        let child = base.join("parent").join("child");
        std::fs::create_dir_all(&single).unwrap();
        std::fs::create_dir_all(&child).unwrap();
        let mut single_manifest = manifest_json();
        single_manifest["id"] = json!("local.single");
        std::fs::write(
            single.join("plugin.json"),
            serde_json::to_string(&single_manifest).unwrap(),
        )
        .unwrap();
        let mut child_manifest = manifest_json();
        child_manifest["id"] = json!("local.child");
        std::fs::write(
            child.join("plugin.json"),
            serde_json::to_string(&child_manifest).unwrap(),
        )
        .unwrap();

        let entries = discover_from_roots(&[
            PluginSearchRoot {
                path: single.clone(),
                explicit: true,
                fallback: false,
            },
            PluginSearchRoot {
                path: base.join("parent"),
                explicit: true,
                fallback: false,
            },
            PluginSearchRoot {
                path: base.join("missing"),
                explicit: true,
                fallback: false,
            },
        ]);
        let ids: Vec<&str> = entries
            .iter()
            .filter_map(|entry| entry.manifest.as_ref().map(|m| m.id.as_str()))
            .collect();
        assert!(ids.contains(&"local.single"), "ids={ids:?}");
        assert!(ids.contains(&"local.child"), "ids={ids:?}");
        assert!(entries
            .iter()
            .any(|entry| entry.error.as_deref().is_some_and(|e| e.contains("不存在"))));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn discovers_local_multi_plugin_collection_root() {
        let base = std::env::temp_dir().join(format!(
            "appdock-local-collection-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&base);
        let plugin_dir = base.join("plugins").join("demo");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        let mut manifest = manifest_json();
        manifest["id"] = json!("local.demo");
        std::fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();
        std::fs::write(
            base.join("appdock-plugins.json"),
            r#"{"schemaVersion":1,"plugins":[{"path":"plugins/demo"},{"path":"plugins/missing"}]}"#,
        )
        .unwrap();
        let candidates = local_plugin_candidate_dirs(&base).unwrap();
        assert_eq!(candidates.len(), 2);

        let entries = discover_from_roots(&[PluginSearchRoot {
            path: base.clone(),
            explicit: true,
            fallback: false,
        }]);
        assert!(entries.iter().any(|entry| entry
            .manifest
            .as_ref()
            .is_some_and(|m| m.id == "local.demo")));
        assert!(entries.iter().any(|entry| {
            entry.manifest.is_none()
                && entry
                    .error
                    .as_deref()
                    .is_some_and(|err| err.contains("plugin.json"))
        }));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn local_dir_overrides_managed_plugin_with_same_id() {
        let base = std::env::temp_dir().join(format!(
            "appdock-local-override-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&base);
        let local = base.join("local");
        let managed = base.join("managed");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&managed).unwrap();
        let mut local_manifest = manifest_json();
        local_manifest["id"] = json!("same.plugin");
        local_manifest["version"] = json!("2.0.0");
        std::fs::write(
            local.join("plugin.json"),
            serde_json::to_string(&local_manifest).unwrap(),
        )
        .unwrap();
        let mut managed_manifest = manifest_json();
        managed_manifest["id"] = json!("same.plugin");
        managed_manifest["version"] = json!("1.0.0");
        std::fs::write(
            managed.join("plugin.json"),
            serde_json::to_string(&managed_manifest).unwrap(),
        )
        .unwrap();

        let entries = discover_from_roots(&[
            PluginSearchRoot {
                path: local.clone(),
                explicit: true,
                fallback: false,
            },
            PluginSearchRoot {
                path: managed.clone(),
                explicit: false,
                fallback: true,
            },
        ]);
        let valid: Vec<_> = entries
            .iter()
            .filter_map(|entry| entry.manifest.as_ref())
            .collect();
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0].version, "2.0.0");
        assert!(entries.iter().all(|entry| entry.error.is_none()));

        // 同一目录层内部的重复 ID 仍然明确报错。
        let managed_dup = base.join("managed-dup");
        std::fs::create_dir_all(&managed_dup).unwrap();
        std::fs::write(
            managed_dup.join("plugin.json"),
            serde_json::to_string(&managed_manifest).unwrap(),
        )
        .unwrap();
        let entries = discover_from_roots(&[
            PluginSearchRoot {
                path: managed,
                explicit: false,
                fallback: true,
            },
            PluginSearchRoot {
                path: managed_dup,
                explicit: true,
                fallback: false,
            },
        ]);
        assert!(entries
            .iter()
            .any(|entry| entry.error.as_deref().is_some_and(|e| e.contains("重复"))));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_layout_sizing_scroll_and_button_variants() {
        let value = json!({
            "ok": true,
            "ui": {
                "type": "row",
                "width": 250,
                "padX": 8,
                "grow": true,
                "scroll": true,
                "surface": "card",
                "radius": 10,
                "children": [
                    {"type": "col", "padY": 4, "children": []},
                    {
                        "type": "button",
                        "label": "提交",
                        "icon": "refresh",
                        "iconOnly": true,
                        "action": "commit",
                        "primary": true,
                        "align": "start",
                        "grow": true
                    }
                ]
            }
        });
        let response = parse_render_response(&value).unwrap();
        let PluginUiNode::Row(layout) = response.ui else {
            panic!("expected row");
        };
        assert_eq!(layout.width, Some(250.0));
        assert_eq!(layout.pad_x, Some(8.0));
        assert_eq!(layout.radius, Some(10.0));
        assert!(matches!(layout.surface, PluginSurface::Card));
        assert!(layout.grow);
        assert!(layout.scroll);
        assert!(matches!(&layout.children[0], PluginUiNode::Col(c) if c.pad_y == Some(4.0)));
        match &layout.children[1] {
            PluginUiNode::Button {
                primary,
                align_start,
                grow,
                icon_only,
                ..
            } => {
                assert!(*primary);
                assert!(*align_start);
                assert!(*grow);
                assert!(*icon_only);
            }
            other => panic!("expected button, got {other:?}"),
        }
        let bad = json!({
            "ok": true,
            "ui": {"type": "button", "label": "x", "action": "a", "align": "end"}
        });
        assert!(parse_render_response(&bad).unwrap_err().contains("align"));
        let bad = json!({
            "ok": true,
            "ui": {"type": "button", "label": "x", "iconOnly": true, "action": "a"}
        });
        assert!(parse_render_response(&bad).unwrap_err().contains("iconOnly"));

        let checkbox = json!({
            "ok": true,
            "ui": {
                "type": "checkbox",
                "key": "file",
                "checked": true,
                "label": "暂存 README.md",
                "action": "toggleStage",
                "args": {"path": "README.md"}
            }
        });
        let node = parse_render_response(&checkbox).unwrap().ui;
        match node {
            PluginUiNode::Checkbox {
                checked,
                action,
                args,
                ..
            } => {
                assert!(checked);
                assert_eq!(action, "toggleStage");
                assert_eq!(args, json!({"path": "README.md"}));
            }
            other => panic!("expected checkbox, got {other:?}"),
        }
        let bad = json!({
            "ok": true,
            "ui": {"type": "checkbox", "label": "x", "action": "a", "args": [1]}
        });
        assert!(parse_render_response(&bad).is_err());
    }

    #[test]
    fn parses_layout_drag_target_and_source_fields() {
        let value = json!({
            "ok": true,
            "ui": {
                "type": "row",
                "dragGroup": "notes",
                "dragId": "n-a",
                "dragAction": "reorder",
                "dragArgs": {"scope": "notes"},
                "children": [
                    {
                        "type": "col",
                        "dragSource": true,
                        "dragGroup": "notes",
                        "dragId": "n-a",
                        "dragLabel": "第一篇",
                        "children": []
                    }
                ]
            }
        });
        let PluginUiNode::Row(row) = parse_render_response(&value).unwrap().ui else {
            panic!("expected row");
        };
        let drag = row.drag.expect("drag target parsed");
        assert_eq!(drag.group, "notes");
        assert_eq!(drag.id, "n-a");
        assert!(!drag.source);
        assert_eq!(drag.action.as_deref(), Some("reorder"));
        assert_eq!(drag.args, json!({"scope": "notes"}));
        let PluginUiNode::Col(handle) = &row.children[0] else {
            panic!("expected handle col");
        };
        let source = handle.drag.as_ref().expect("drag source parsed");
        assert!(source.source);
        assert_eq!(source.group, "notes");
        assert_eq!(source.id, "n-a");
        assert_eq!(source.label.as_deref(), Some("第一篇"));
        assert!(source.action.is_none());

        let missing_group = json!({
            "ok": true,
            "ui": {"type": "row", "dragId": "n-a", "dragSource": true, "children": []}
        });
        assert!(parse_render_response(&missing_group).unwrap_err().contains("dragGroup"));
        let bad_args = json!({
            "ok": true,
            "ui": {"type": "row", "dragGroup": "notes", "dragId": "n-a", "dragAction": "reorder", "dragArgs": [], "children": []}
        });
        assert!(parse_render_response(&bad_args).unwrap_err().contains("dragArgs"));
        let no_mode = json!({
            "ok": true,
            "ui": {"type": "row", "dragGroup": "notes", "dragId": "n-a", "children": []}
        });
        assert!(parse_render_response(&no_mode).unwrap_err().contains("dragSource=true"));
    }

    #[test]
    fn parses_layout_click_actions_and_markdown_text() {
        let value = json!({
            "ok": true,
            "ui": {
                "type": "col",
                "action": "editSingle",
                "args": {"from": "preview"},
                "children": [
                    {"type": "text", "text": "## 标题\n**重点**", "markdown": true}
                ]
            }
        });
        let PluginUiNode::Col(layout) = parse_render_response(&value).unwrap().ui else {
            panic!("expected col");
        };
        let click = layout.click.expect("click action parsed");
        assert_eq!(click.action, "editSingle");
        assert_eq!(click.args, json!({"from": "preview"}));
        assert!(matches!(
            &layout.children[0],
            PluginUiNode::Text { markdown: true, .. }
        ));

        let bad_markdown = json!({
            "ok": true,
            "ui": {"type": "text", "text": "x", "markdown": "yes"}
        });
        assert!(parse_render_response(&bad_markdown).unwrap_err().contains("markdown"));
        let bad_click = json!({
            "ok": true,
            "ui": {"type": "col", "action": 7, "children": []}
        });
        assert!(parse_render_response(&bad_click).unwrap_err().contains("action"));
        let orphan_args = json!({
            "ok": true,
            "ui": {"type": "col", "args": {"a": 1}, "children": []}
        });
        assert!(parse_render_response(&orphan_args).unwrap_err().contains("action"));
        let with_focus = json!({
            "ok": true,
            "ui": {"type": "col", "action": "selectCell", "focus": "formula", "children": []}
        });
        let focused = parse_render_response(&with_focus).unwrap().ui;
        let PluginUiNode::Col(focused_layout) = focused else {
            panic!("expected col");
        };
        assert_eq!(
            focused_layout.click.expect("click").focus.as_deref(),
            Some("formula")
        );
        let bad_focus = json!({
            "ok": true,
            "ui": {"type": "col", "action": "selectCell", "focus": "", "children": []}
        });
        assert!(parse_render_response(&bad_focus).unwrap_err().contains("focus"));
        let orphan_focus = json!({
            "ok": true,
            "ui": {"type": "col", "focus": "formula", "children": []}
        });
        assert!(parse_render_response(&orphan_focus).unwrap_err().contains("focus"));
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
        let ui = parse_render_response(&value).unwrap().ui;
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

    #[test]
    fn parses_input_nodes_mono_text_and_action_state() {
        let value = json!({
            "ok": true,
            "ui": {
                "type": "col",
                "children": [
                    {"type": "text", "text": "diff", "mono": true},
                    {
                        "type": "input",
                        "key": "commitMessage",
                        "value": "",
                        "placeholder": "提交信息",
                        "label": "提交信息",
                        "multiline": true,
                        "submitAction": "commit",
                        "submitArgs": {"draft": true},
                        "changeAction": "saveDraft",
                        "changeArgs": {"silent": true},
                        "changeDelayMs": 800,
                        "grow": true,
                        "markdown": true
                    }
                ]
            }
        });
        let plugin_node = parse_render_response(&value).unwrap().ui;
        let PluginUiNode::Col(layout) = plugin_node else {
            panic!("expected col");
        };
        assert!(matches!(
            &layout.children[0],
            PluginUiNode::Text { mono: true, .. }
        ));
        match &layout.children[1] {
            PluginUiNode::Input {
                key,
                multiline,
                submit_action,
                submit_args,
                change_action,
                change_args,
                change_delay_ms,
                grow,
                markdown,
                ..
            } => {
                assert_eq!(key, "commitMessage");
                assert!(*multiline);
                assert_eq!(submit_action.as_deref(), Some("commit"));
                assert_eq!(submit_args, &json!({"draft": true}));
                assert_eq!(change_action.as_deref(), Some("saveDraft"));
                assert_eq!(change_args, &json!({"silent": true}));
                assert_eq!(*change_delay_ms, 800);
                assert!(*grow);
                assert!(*markdown);
            }
            other => panic!("expected input, got {other:?}"),
        }

        let bad = json!({"ok": true, "ui": {"type": "input", "key": "bad key"}});
        assert!(parse_render_response(&bad).unwrap_err().contains("合法 key"));
        let bad = json!({"ok": true, "ui": {"type": "input", "key": "x", "submitAction": "  "}});
        assert!(parse_render_response(&bad).is_err());
        let bad = json!({"ok": true, "ui": {"type": "input", "key": "x", "changeAction": "  "}});
        assert!(parse_render_response(&bad).unwrap_err().contains("changeAction"));
        let bad = json!({"ok": true, "ui": {"type": "input", "key": "x", "changeArgs": []}});
        assert!(parse_render_response(&bad).unwrap_err().contains("changeArgs"));
        let bad = json!({"ok": true, "ui": {"type": "input", "key": "x", "changeDelayMs": "fast"}});
        assert!(parse_render_response(&bad).unwrap_err().contains("changeDelayMs"));
        let bad = json!({"ok": true, "ui": {"type": "input", "key": "x", "markdown": "yes"}});
        assert!(parse_render_response(&bad).unwrap_err().contains("markdown"));
        let default_delay = json!({
            "ok": true,
            "ui": {"type": "input", "key": "x", "changeAction": "save", "changeDelayMs": 1}
        });
        let PluginUiNode::Input {
            change_delay_ms, ..
        } = parse_render_response(&default_delay).unwrap().ui
        else {
            panic!("expected input");
        };
        assert_eq!(change_delay_ms, 100); // 下限保护，避免每个按键都触发插件进程

        let resp = parse_action_response(&json!({
            "ok": true,
            "state": {"commitMessage": "", "note": null}
        }))
        .unwrap();
        let state = resp.state.unwrap();
        assert_eq!(state.get("commitMessage"), Some(&json!("")));
        assert_eq!(state.get("note"), Some(&Value::Null));
        assert!(
            parse_action_response(&json!({"ok": true, "state": {"x": 1}}))
                .unwrap_err()
                .contains("字符串或 null")
        );
        assert!(parse_action_response(&json!({"ok": true, "state": []})).is_err());
    }
}

#[cfg(test)]
mod process_tests {
    use super::*;
    use serde_json::json;

    fn manifest_json() -> Value {
        json!({
            "id": "demo.plugin",
            "name": "Demo",
            "version": "1.0.0",
            "apiVersion": 1,
            "entry": ["node", "main.js"],
            "widgets": [{"id": "main", "title": "演示"}]
        })
    }

    #[test]
    fn manifest_definition_comparison_ignores_dir() {
        let a = parse_manifest(&manifest_json(), Path::new("a")).unwrap();
        let b = parse_manifest(&manifest_json(), Path::new("b")).unwrap();
        assert!(a.same_definition(&b));
        let mut changed = manifest_json();
        changed["entry"] = json!(["node", "other.js"]);
        let c = parse_manifest(&changed, Path::new("a")).unwrap();
        assert!(!a.same_definition(&c));
    }

    #[cfg(windows)]
    fn temp_plugin_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "appdock-plugin-unit-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(windows)]
    fn command_manifest(dir: &Path, command: &str) -> PluginManifest {
        let mut m = parse_manifest(&manifest_json(), dir).unwrap();
        m.entry = vec!["cmd".into(), "/C".into(), command.into()];
        m
    }

    #[test]
    #[cfg(windows)]
    fn process_runner_renders_command_plugin_and_enforces_timeout() {
        let dir = temp_plugin_dir("render");
        std::fs::write(
            dir.join("response.json"),
            r#"{"ok":true,"ui":{"type":"text","text":"hi"}}"#,
        )
        .unwrap();
        let manifest = command_manifest(&dir, "type response.json");
        let ui = run_render(
            &manifest,
            "main",
            "w-1",
            &json!({}),
            &HostContext::for_tests(),
            Duration::from_secs(5),
        )
        .unwrap()
        .ui;
        assert!(matches!(ui, PluginUiNode::Text { text, .. } if text == "hi"));

        let slow = command_manifest(&dir, "ping -n 10 127.0.0.1");
        let started = Instant::now();
        let err = run_render(
            &slow,
            "main",
            "w-1",
            &json!({}),
            &HostContext::for_tests(),
            Duration::from_millis(200),
        )
        .unwrap_err();
        assert!(err.contains("超时"), "unexpected error: {err}");
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn process_runner_rejects_oversized_stdout() {
        let dir = temp_plugin_dir("bigout");
        let big = vec![b'x'; PLUGIN_STDOUT_MAX_BYTES + 4096];
        std::fs::write(dir.join("big.txt"), big).unwrap();
        let manifest = command_manifest(&dir, "type big.txt");
        let err = run_render(
            &manifest,
            "main",
            "w-1",
            &json!({}),
            &HostContext::for_tests(),
            Duration::from_secs(10),
        )
        .unwrap_err();
        assert!(err.contains("超过上限"), "unexpected error: {err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn process_task_streams_progress_logs_and_done() {
        let dir = temp_plugin_dir("task-ok");
        std::fs::write(
            dir.join("task.bat"),
            concat!(
                "@echo off\r\n",
                "echo {\"event\":\"log\",\"text\":\"start\"}\r\n",
                "echo {\"event\":\"progress\",\"progress\":0.5,\"message\":\"half\"}\r\n",
                "echo {\"event\":\"log\",\"text\":\"more\"}\r\n",
                "echo {\"event\":\"done\",\"message\":\"all done\",\"toast\":\"ok toast\"}\r\n",
            ),
        )
        .unwrap();
        let manifest = command_manifest(&dir, "task.bat");
        let mut events = Vec::new();
        let mut emit = |event: PluginTaskEvent| events.push(event);
        let outcome = run_task(
            &manifest,
            "t-1",
            Some("main"),
            None,
            Some("w-1"),
            "export",
            &json!({}),
            &json!({}),
            &HostContext::for_tests(),
            Arc::new(AtomicBool::new(false)),
            Duration::from_secs(5),
            &mut emit,
        )
        .unwrap();
        drop(emit);
        assert_eq!(outcome.message.as_deref(), Some("all done"));
        assert_eq!(outcome.toast.as_deref(), Some("ok toast"));
        assert_eq!(events.len(), 3);
        assert_eq!(
            events[1],
            PluginTaskEvent::Progress {
                progress: Some(0.5),
                message: Some("half".into())
            }
        );
        assert_eq!(events[2], PluginTaskEvent::Log("more".into()));

        std::fs::write(
            dir.join("err.bat"),
            "@echo off\r\necho {\"event\":\"error\",\"error\":\"boom\"}\r\n",
        )
        .unwrap();
        let err_manifest = command_manifest(&dir, "err.bat");
        let err = run_task(
            &err_manifest,
            "t-2",
            Some("main"),
            None,
            None,
            "export",
            &json!({}),
            &json!({}),
            &HostContext::for_tests(),
            Arc::new(AtomicBool::new(false)),
            Duration::from_secs(5),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(err.contains("boom"), "unexpected error: {err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn process_task_cancel_kills_process() {
        let dir = temp_plugin_dir("task-cancel");
        std::fs::write(
            dir.join("slow.bat"),
            "@echo off\r\nping -n 8 127.0.0.1 >nul\r\necho {\"event\":\"done\"}\r\n",
        )
        .unwrap();
        let manifest = command_manifest(&dir, "slow.bat");
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_thread = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            cancel_thread.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let err = run_task(
            &manifest,
            "t-3",
            Some("main"),
            None,
            None,
            "export",
            &json!({}),
            &json!({}),
            &HostContext::for_tests(),
            cancel,
            Duration::from_secs(10),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(err.contains("取消"), "unexpected error: {err}");
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn process_runner_times_out_when_descendant_keeps_pipe_open() {
        let dir = temp_plugin_dir("pipe");
        std::fs::write(
            dir.join("response.json"),
            r#"{"ok":true,"ui":{"type":"text","text":"hi"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("hang.bat"),
            "@echo off\r\nstart /B ping -n 5 127.0.0.1\r\ntype response.json\r\n",
        )
        .unwrap();
        let manifest = command_manifest(&dir, "hang.bat");
        let started = Instant::now();
        let err = run_render(
            &manifest,
            "main",
            "w-1",
            &json!({}),
            &HostContext::for_tests(),
            Duration::from_secs(10),
        )
        .unwrap_err();
        assert!(err.contains("未关闭"), "unexpected error: {err}");
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_relative_plugin_executable_against_plugin_dir() {
        let dir = temp_plugin_dir("entry");
        let exe = dir.join("custom-plugin.exe");
        std::fs::write(&exe, b"").unwrap();
        let resolved = plugin_entry_command("custom-plugin.exe", &dir);
        assert_eq!(resolved.get_program(), exe.as_os_str());
        let node = plugin_entry_command("node", &dir);
        assert_eq!(node.get_program(), "node");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_context_is_attached_to_all_plugin_requests() {
        let manifest = parse_manifest(&manifest_json(), Path::new(".")).unwrap();
        let context = HostContext {
            host_version: "9.9.9".into(),
            locale: "en-US".into(),
            theme_mode: "light".into(),
        };
        let state = json!({"field": "value"});
        let requests = [
            widget_render_request(&manifest, "main", "w-1", &state, &context),
            widget_action_request(
                &manifest,
                "main",
                "w-1",
                "run",
                &json!({"a": 1}),
                &state,
                &context,
            ),
            page_render_request(&manifest, "board", &state, &context),
            page_action_request(
                &manifest,
                "board",
                "run",
                &json!({"a": 1}),
                &state,
                &context,
            ),
            task_request(
                &manifest,
                "task-1",
                Some("main"),
                None,
                Some("w-1"),
                "run",
                &json!({}),
                &state,
                &context,
            ),
            task_request(
                &manifest,
                "task-2",
                None,
                Some("board"),
                None,
                "run",
                &json!({}),
                &state,
                &context,
            ),
        ];
        for request in requests {
            assert_eq!(request["hostVersion"], "9.9.9", "{request}");
            assert_eq!(request["locale"], "en-US", "{request}");
            assert_eq!(request["themeMode"], "light", "{request}");
        }
    }

    #[test]
    fn structured_error_code_metadata_is_validated_and_displayed() {
        let error = parse_plugin_error(&json!({
            "ok": false,
            "error": "冲突",
            "code": "git_conflict",
            "retryable": true,
            "details": {"files": ["README.md"]}
        }))
        .unwrap()
        .expect("error info");
        assert_eq!(error.message, "冲突");
        assert_eq!(error.code.as_deref(), Some("git_conflict"));
        assert_eq!(error.retryable, Some(true));
        assert_eq!(
            error.details.as_ref().and_then(|d| d.get("files")),
            Some(&json!(["README.md"]))
        );
        assert_eq!(error.display(), "[git_conflict] 冲突");

        assert!(parse_plugin_error(&json!({"ok": false, "code": "bad code"})).is_err());
        assert!(parse_plugin_error(&json!({"ok": false, "code": 1})).is_err());
        assert!(parse_plugin_error(&json!({"ok": false, "retryable": "yes"})).is_err());
        assert!(parse_plugin_error(&json!({"ok": true})).unwrap().is_none());
    }

    #[test]
    fn contract_task_event_fixture_and_structured_error_event() {
        let fixture = include_str!("../tests/fixtures/plugin-contract/task_events.ndjson");
        let mut outcome = PluginTaskOutcome::default();
        let mut events = Vec::new();
        for line in fixture.lines() {
            match handle_task_line(line, &mut outcome, &mut |event| events.push(event)).unwrap() {
                TaskLineAction::Continue => {}
                TaskLineAction::Done => break,
            }
        }
        assert_eq!(outcome.message.as_deref(), Some("检查完成"));
        assert_eq!(outcome.toast.as_deref(), Some("完成"));
        assert_eq!(events.len(), 3);
        assert_eq!(
            events[0],
            PluginTaskEvent::Progress {
                progress: Some(0.25),
                message: Some("检查中".into())
            }
        );
        assert_eq!(events[1], PluginTaskEvent::Log("step 1".into()));

        let mut err_outcome = PluginTaskOutcome::default();
        let err = handle_task_line(
            r#"{"event":"error","error":"冲突","code":"git_conflict","retryable":false,"details":{"file":"a"}}"#,
            &mut err_outcome,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(err, "[git_conflict] 冲突");
    }
}