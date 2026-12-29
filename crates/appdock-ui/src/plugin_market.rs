//! 插件管理 / GitHub 发现状态：
//! 官方索引发现（带本地缓存/搜索/兼容性）、GitHub topic 探索、多插件仓库选择与安装预览。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;

use appdock_core::github::{
    self, DiscoveredPlugin, GitHubPluginSearch, GitHubRepoSummary, GitHubSource, IndexEntry,
    RepoDiscovery,
};
use appdock_core::plugins::PluginManifest;
use rune::{TextEdit, Waker};
use serde_json::{Value, json};

use crate::plugins::PluginState;

// 旧「发现插件 / GitHub 探索」状态保留给无头诊断场景；当前添加插件界面统一使用来源字符串扫描。
#[allow(dead_code)]
const INDEX_CACHE_TTL_SECS: f64 = 6.0 * 3600.0;
#[allow(dead_code)]
const EXPLORE_CACHE_TTL_SECS: f64 = 30.0 * 60.0;
pub const EXPLORE_PAGE_SIZE: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketTab {
    /// 已安装插件列表（插件界面默认入口）。
    Installed,
    /// 添加插件：从本地目录添加。
    Local,
    /// 添加插件：官方目录发现。
    Discover,
    /// 添加插件：GitHub topic 探索。
    Explore,
    /// 添加插件：GitHub 仓库地址。
    GitHub,
    /// 官方目录中的语言包：纯数据插件，一键安装。
    LocalePacks,
}

#[derive(Clone, Debug)]
pub struct InstallPreview {
    pub source: GitHubSource,
    pub manifest: PluginManifest,
    pub update_of: Option<String>,
}

/// 多插件仓库发现结果视图（根目录 `appdock-plugins.json` 或根 `plugin.json`）。
#[derive(Clone, Debug)]
pub struct RepoDiscoveryView {
    pub plugins: Vec<DiscoveredPlugin>,
    pub errors: Vec<String>,
}

/// GitHub 探索列表中某个仓库的展开状态。
#[derive(Clone, Debug)]
pub enum RepoPluginsState {
    Loading,
    Ready {
        plugins: Vec<DiscoveredPlugin>,
        errors: Vec<String>,
    },
    Error(String),
}

/// 已添加待安装条目的来源目标。
#[derive(Clone, Debug)]
pub enum PendingInstallTarget {
    Local { source_dir: PathBuf },
    GitHub { source: GitHubSource },
}

/// 待添加插件条目的来源。
#[derive(Clone, Debug)]
pub enum PendingPluginOrigin {
    Local { dir: PathBuf },
    GitHub { source: GitHubSource },
}

/// 待添加插件列表中的一项。
#[derive(Clone, Debug)]
pub struct PendingPluginEntry {
    pub origin: PendingPluginOrigin,
    pub manifest: Option<PluginManifest>,
    pub error: Option<String>,
}

/// 用户输入的一个待添加来源（本地目录或 GitHub 地址）及其扫描出的插件。
#[derive(Clone, Debug)]
pub struct AddPluginSource {
    pub id: u64,
    pub input: String,
    pub loading: bool,
    pub error: Option<String>,
    pub errors: Vec<String>,
    pub entries: Vec<PendingPluginEntry>,
}

pub enum MarketEffect {
    /// 插件安装失败（error 为完整原始错误）。
    InstallFailed { error: String },
    /// 检查插件更新失败。
    UpdateCheckFailed { plugin_id: String, error: String },
    /// 检查插件更新发现可安装的新版本。
    UpdateAvailable { plugin_id: String, version: String },
    /// 检查插件更新确认已是最新版本。
    UpdateUpToDate { plugin_id: String, version: String },
    Installed {
        source: GitHubSource,
        manifest: PluginManifest,
    },
    /// 待添加列表中的插件安装成功（本地来源或 GitHub 来源）。
    PendingInstalled {
        target: PendingInstallTarget,
        manifest: PluginManifest,
    },
    /// 待添加列表中的插件安装失败。
    PendingInstallFailed { error: String },
    /// 添加插件来源扫描失败。
    SourceScanFailed { source: String, error: String },
    /// 添加插件来源中部分插件无法加载。
    SourceScanWarnings { source: String, errors: Vec<String> },
}

enum MarketMsg {
    Index(Result<(Vec<IndexEntry>, String), String>),
    RepoDiscovery {
        token: u64,
        result: Result<RepoDiscovery, String>,
    },
    Preview {
        token: u64,
        result: Result<(GitHubSource, PluginManifest), String>,
    },
    Install {
        source: GitHubSource,
        result: Result<PluginManifest, String>,
    },
    UpdateCheck {
        plugin_id: String,
        source: GitHubSource,
        current_version: String,
        result: Result<PluginManifest, String>,
    },
    Explore {
        page: u32,
        append: bool,
        result: Result<(GitHubPluginSearch, String), String>,
    },
    ExploreRepo {
        full_name: String,
        result: Result<RepoDiscovery, String>,
    },
    AddSourceScanned {
        source_id: u64,
        result: Result<RepoDiscovery, String>,
    },
    PendingInstalled {
        target: PendingInstallTarget,
        result: Result<PluginManifest, String>,
    },
}

fn now_secs() -> f64 {
    crate::activity::now_secs()
}

fn add_sources_history_path() -> PathBuf {
    crate::config_dir().join("plugin-add-sources.json")
}

fn parse_add_source_history(text: &str) -> Result<Vec<String>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("不是合法 JSON：{e}"))?;
    let arr = value
        .get("sources")
        .and_then(Value::as_array)
        .ok_or_else(|| "缺少 sources 数组".to_string())?;
    let mut out = Vec::new();
    for item in arr {
        let input = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "sources 数组只能包含非空字符串".to_string())?;
        if !out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(input)) {
            out.push(input.to_string());
        }
    }
    Ok(out)
}

fn load_add_sources_history() -> Result<Vec<String>, String> {
    let path = add_sources_history_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => parse_add_source_history(&text)
            .map_err(|e| format!("{} 内容无效：{e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("读取 {} 失败：{e}", path.display())),
    }
}

fn save_add_sources_history(inputs: &[String]) -> Result<(), String> {
    let dir = crate::config_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("无法创建配置目录 {}：{e}", dir.display()))?;
    let text = serde_json::to_string_pretty(&json!({
        "schemaVersion": 1,
        "sources": inputs,
    }))
    .map_err(|e| format!("序列化扫描记录失败：{e}"))?;
    std::fs::write(add_sources_history_path(), text)
        .map_err(|e| format!("无法写入扫描记录：{e}"))
}

fn looks_like_local_path(input: &str) -> bool {
    let trimmed = input.trim();
    let bytes = trimmed.as_bytes();
    let has_drive_prefix = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    trimmed.starts_with("file://")
        || trimmed.starts_with('.')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.starts_with("~/")
        || trimmed.contains(":\\")
        || has_drive_prefix
}

pub(crate) fn should_scan_local_source(input: &str) -> bool {
    let trimmed = input.trim().trim_matches('"');
    if trimmed.starts_with("file://") {
        return true;
    }
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("github.com/")
    {
        return false;
    }
    local_source_path(trimmed).exists() || looks_like_local_path(trimmed)
}

pub(crate) fn local_source_path(input: &str) -> PathBuf {
    let trimmed = input.trim().trim_matches('"');
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        return PathBuf::from(rest);
    }
    PathBuf::from(trimmed)
}

fn index_cache_path() -> PathBuf {
    crate::config_dir().join("plugin-index-cache.json")
}

fn explore_cache_path() -> PathBuf {
    crate::config_dir().join("plugin-explore-cache.json")
}

fn read_optional_cache(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("无法读取缓存 {}：{e}", path.display())),
    }
}

fn write_cache(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("无法创建缓存目录 {}：{e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| format!("无法序列化缓存：{e}"))?;
    std::fs::write(path, text).map_err(|e| format!("无法写入缓存 {}：{e}", path.display()))
}

fn load_index_cache() -> Result<Option<(Vec<IndexEntry>, f64)>, String> {
    let Some(text) = read_optional_cache(&index_cache_path())? else {
        return Ok(None);
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("插件索引缓存不是合法 JSON：{e}"))?;
    let url = value.get("url").and_then(Value::as_str).unwrap_or("");
    if url != github::index_url() {
        return Ok(None);
    }
    let fetched_at = value
        .get("fetched_at")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let raw = value
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| "插件索引缓存缺少 text".to_string())?;
    let entries = github::parse_index(raw)
        .map_err(|e| format!("插件索引缓存内容无效：{e}"))?;
    Ok(Some((entries, fetched_at)))
}

fn save_index_cache(raw: &str) -> Result<(), String> {
    write_cache(
        &index_cache_path(),
        &serde_json::json!({
            "url": github::index_url(),
            "fetched_at": now_secs(),
            "text": raw,
        }),
    )
}

#[allow(dead_code)]
fn load_explore_cache() -> Result<Option<(GitHubPluginSearch, f64)>, String> {
    let Some(text) = read_optional_cache(&explore_cache_path())? else {
        return Ok(None);
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("GitHub 探索缓存不是合法 JSON：{e}"))?;
    let topic = value.get("topic").and_then(Value::as_str).unwrap_or("");
    if topic != github::PLUGIN_SEARCH_TOPIC {
        return Ok(None);
    }
    let fetched_at = value
        .get("fetched_at")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let raw = value
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| "GitHub 探索缓存缺少 text".to_string())?;
    let search = github::parse_plugin_search(raw)
        .map_err(|e| format!("GitHub 探索缓存内容无效：{e}"))?;
    Ok(Some((search, fetched_at)))
}

fn save_explore_cache(raw: &str) -> Result<(), String> {
    write_cache(
        &explore_cache_path(),
        &serde_json::json!({
            "topic": github::PLUGIN_SEARCH_TOPIC,
            "fetched_at": now_secs(),
            "text": raw,
        }),
    )
}

pub struct PluginMarketState {
    pub open: bool,
    pub tab: MarketTab,
    /// 当前查看详情的已安装插件目录；`Some` 时弹窗显示插件详情而非列表/添加页。
    pub detail_dir: Option<PathBuf>,
    pub index_entries: Vec<IndexEntry>,
    pub index_loaded: bool,
    pub index_loading: bool,
    pub index_error: Option<String>,
    pub index_query: TextEdit,
    pub index_tag: Option<String>,
    pub index_cache_time: Option<f64>,
    pub index_cache_error: Option<String>,
    pub explore_repos: Vec<GitHubRepoSummary>,
    pub explore_total_count: u64,
    pub explore_page: u32,
    pub explore_loaded: bool,
    pub explore_loading: bool,
    pub explore_error: Option<String>,
    pub explore_cache_time: Option<f64>,
    pub explore_cache_error: Option<String>,
    pub explore_expanded: HashMap<String, RepoPluginsState>,
    pub repo_discovery: Option<RepoDiscoveryView>,
    pub repo_input: TextEdit,
    /// 添加插件的来源输入框。
    pub add_input: TextEdit,
    pub add_input_error: Option<String>,
    /// 扫描来源历史的读写错误（不静默忽略）。
    pub add_history_error: Option<String>,
    /// 用户输入过的全部来源（含扫描失败/无效输入，去重有序），用于持久化扫描记录。
    add_source_history: Vec<String>,
    /// 单元测试可关闭落盘，避免污染真实 `%APPDATA%`。
    history_persistence: bool,
    /// 当前待添加插件列表对应的来源卡片；关闭弹窗后清空，下次打开时从历史自动重新扫描。
    pub add_sources: Vec<AddPluginSource>,
    /// 非消息线程直接产生的通知效果（由下一次 `poll_messages` 交给 AppState 统一分发）。
    pending_effects: Vec<MarketEffect>,
    pub preview: Option<InstallPreview>,
    pub preview_loading: bool,
    pub preview_error: Option<String>,
    preview_token: u64,
    pub installing: bool,
    pub install_error: Option<String>,
    pub update_checking: Option<String>,
    pub confirm_uninstall: Option<String>,
    add_source_next_id: u64,
    tx: Sender<MarketMsg>,
    rx: Receiver<MarketMsg>,
    waker: Option<Waker>,
}

impl Default for PluginMarketState {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginMarketState {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            open: false,
            tab: MarketTab::Installed,
            detail_dir: None,
            index_entries: Vec::new(),
            index_loaded: false,
            index_loading: false,
            index_error: None,
            index_query: TextEdit::default(),
            index_tag: None,
            index_cache_time: None,
            index_cache_error: None,
            explore_repos: Vec::new(),
            explore_total_count: 0,
            explore_page: 0,
            explore_loaded: false,
            explore_loading: false,
            explore_error: None,
            explore_cache_time: None,
            explore_cache_error: None,
            explore_expanded: HashMap::new(),
            repo_discovery: None,
            repo_input: TextEdit::default(),
            add_input: TextEdit::default(),
            add_input_error: None,
            add_history_error: None,
            add_source_history: Vec::new(),
            history_persistence: true,
            add_sources: Vec::new(),
            pending_effects: Vec::new(),
            preview: None,
            preview_loading: false,
            preview_error: None,
            preview_token: 0,
            installing: false,
            install_error: None,
            update_checking: None,
            confirm_uninstall: None,
            add_source_next_id: 0,
            tx,
            rx,
            waker: None,
        }
    }

    /// 扫描输入框中的本地目录 / GitHub 地址，并把发现的插件加入待添加列表。
    pub fn submit_add_source(&mut self) {
        let raw = self.add_input.text.trim().to_string();
        let cleaned = raw.trim_matches('"').trim().to_string();
        if cleaned.is_empty() {
            self.add_input_error = Some("请输入本地目录或 GitHub 地址".into());
            return;
        }
        self.add_input_error = None;
        if let Some(index) = self
            .add_sources
            .iter()
            .position(|source| source.input.eq_ignore_ascii_case(&cleaned))
        {
            let existing = &self.add_sources[index];
            let retryable = existing.error.is_some()
                || (existing.entries.is_empty() && !existing.loading);
            if retryable {
                self.add_sources.remove(index);
            } else {
                // 已在待添加列表中：重复扫描视为幂等操作，不显示错误提示。
                self.add_input = TextEdit::default();
                return;
            }
        }
        if !self
            .add_source_history
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&cleaned))
        {
            self.add_source_history.push(cleaned.clone());
        }
        self.persist_add_sources_history();
        match self.scan_add_source(&cleaned, false) {
            Ok(()) => {
                self.add_input = TextEdit::default();
            }
            Err(e) => {
                self.add_input_error = Some(e);
            }
        }
    }

    fn scan_add_source(&mut self, cleaned: &str, persist_history: bool) -> Result<(), String> {
        if self
            .add_sources
            .iter()
            .any(|source| source.input.eq_ignore_ascii_case(cleaned))
        {
            return Ok(());
        }
        let local_path = local_source_path(cleaned);
        if should_scan_local_source(cleaned) {
            let (_root, entries) = appdock_core::plugins::scan_local_plugin_dir(&local_path)
                .map_err(|e| format!("无法扫描本地目录：{e}"))?;
            let errors: Vec<String> = entries
                .iter()
                .filter_map(|entry| {
                    entry
                        .error
                        .as_ref()
                        .map(|error| format!("{}：{error}", entry.dir.display()))
                })
                .collect();
            let entries = entries
                .into_iter()
                .map(|entry| PendingPluginEntry {
                    origin: PendingPluginOrigin::Local { dir: entry.dir },
                    manifest: entry.manifest,
                    error: entry.error,
                })
                .collect();
            self.add_source_next_id = self.add_source_next_id.saturating_add(1);
            self.add_sources.push(AddPluginSource {
                id: self.add_source_next_id,
                input: cleaned.to_string(),
                loading: false,
                error: None,
                errors: errors.clone(),
                entries,
            });
            if !errors.is_empty() {
                self.pending_effects.push(MarketEffect::SourceScanWarnings {
                    source: cleaned.to_string(),
                    errors,
                });
            }
            if persist_history {
                self.persist_add_sources_history();
            }
            return Ok(());
        }
        let source = GitHubSource::parse(cleaned)
            .map_err(|e| format!("无法识别为本地目录或 GitHub 地址：{e}"))?;
        self.add_source_next_id = self.add_source_next_id.saturating_add(1);
        let source_id = self.add_source_next_id;
        self.add_sources.push(AddPluginSource {
            id: source_id,
            input: cleaned.to_string(),
            loading: true,
            error: None,
            errors: Vec::new(),
            entries: Vec::new(),
        });
        if persist_history {
            self.persist_add_sources_history();
        }
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = github::discover_repo_plugins(&source);
            let _ = tx.send(MarketMsg::AddSourceScanned { source_id, result });
            if let Some(wake) = &wake {
                wake();
            }
        });
        Ok(())
    }

    fn restore_add_sources_history(&mut self) {
        match load_add_sources_history() {
            Ok(inputs) => {
                self.add_source_history = inputs.clone();
                for input in inputs {
                    if let Err(error) = self.scan_add_source(&input, false) {
                        self.add_source_next_id = self.add_source_next_id.saturating_add(1);
                        self.add_sources.push(AddPluginSource {
                            id: self.add_source_next_id,
                            input: input.clone(),
                            loading: false,
                            error: Some(error.clone()),
                            errors: Vec::new(),
                            entries: Vec::new(),
                        });
                        self.pending_effects.push(MarketEffect::SourceScanFailed {
                            source: input,
                            error,
                        });
                    }
                }
            }
            Err(e) => {
                self.add_history_error = Some(format!("读取扫描记录失败：{e}"));
            }
        }
    }

    fn persist_add_sources_history(&mut self) {
        if !self.history_persistence {
            return;
        }
        let inputs = self.add_source_history.clone();
        match save_add_sources_history(&inputs) {
            Ok(()) => self.add_history_error = None,
            Err(e) => self.add_history_error = Some(format!("保存扫描记录失败：{e}")),
        }
    }

    /// 手动重新扫描已记录的添加来源；同一会话内重新打开添加页默认复用上次结果。
    pub fn refresh_add_sources(&mut self) {
        self.add_sources.clear();
        self.add_history_error = None;
        self.restore_add_sources_history();
    }

    /// 填入一个来源字符串并立即扫描（用于「选择本地目录」与官方仓库快捷入口）。
    pub fn queue_add_source(&mut self, input: &str) {
        self.add_input = TextEdit::default();
        self.add_input.replace_text(input);
        self.submit_add_source();
    }

    pub fn remove_add_source(&mut self, source_id: u64) {
        let removed_input = self
            .add_sources
            .iter()
            .find(|source| source.id == source_id)
            .map(|source| source.input.clone());
        self.add_sources.retain(|source| source.id != source_id);
        if let Some(input) = removed_input {
            self.add_source_history
                .retain(|existing| !existing.eq_ignore_ascii_case(&input));
        }
        self.install_error = None;
        self.persist_add_sources_history();
    }

    /// 安装待添加列表中的一个插件（本地来源复制到受管目录，GitHub 来源下载安装）。
    pub fn install_pending(&mut self, entry: PendingPluginEntry) {
        if self.installing {
            return;
        }
        let Some(manifest) = entry.manifest else {
            return;
        };
        let target = match entry.origin {
            PendingPluginOrigin::Local { dir } => PendingInstallTarget::Local { source_dir: dir },
            PendingPluginOrigin::GitHub { source } => PendingInstallTarget::GitHub { source },
        };
        self.installing = true;
        self.install_error = None;
        let target_for_thread = target.clone();
        let expected = manifest.clone();
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = match &target_for_thread {
                PendingInstallTarget::Local { source_dir } => github::install_local_plugin(
                    source_dir,
                    &PluginState::plugins_dir(),
                    Some(&expected),
                ),
                PendingInstallTarget::GitHub { source } => github::install_github_plugin(
                    source,
                    &PluginState::plugins_dir(),
                    Some(&expected),
                ),
            };
            let _ = tx.send(MarketMsg::PendingInstalled {
                target: target_for_thread,
                result,
            });
            if let Some(wake) = &wake {
                wake();
            }
        });
    }

    /// 从官方目录条目一键安装（或更新）纯数据语言包。
    ///
    /// 与通用插件安装流程分开：安装前校验远端清单 id / locales 声明，
    /// 安装成功后保留插件市场窗口以便继续查看安装状态。
    pub fn install_locale_entry(&mut self, entry: IndexEntry) {
        if self.installing {
            return;
        }
        if entry.locale.is_none() {
            self.install_error = Some("该条目不是语言包".into());
            return;
        }
        if let Some(reason) = Self::entry_incompatible_reason(&entry) {
            self.install_error = Some(reason);
            return;
        }
        self.installing = true;
        self.install_error = None;
        let expected_id = entry.id.clone();
        let source = entry.source.clone();
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = github::fetch_github_manifest(&source).and_then(|manifest| {
                if manifest.id != expected_id {
                    return Err(format!(
                        "仓库中的插件 id 为 {}，与目录条目 {} 不一致",
                        manifest.id, expected_id
                    ));
                }
                if manifest.locales.is_empty() {
                    return Err(format!("插件 {} 未声明 locales，不是语言包", expected_id));
                }
                github::install_github_plugin(&source, &PluginState::plugins_dir(), Some(&manifest))
            });
            let _ = tx.send(MarketMsg::Install {
                source: source.clone(),
                result,
            });
            if let Some(wake) = &wake {
                wake();
            }
        });
    }

    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    pub fn index_url_label() -> String {
        github::index_url()
    }

    /// 只读取已缓存的官方索引条目（不触发网络请求），用于补全已安装插件的 GitHub 来源。
    pub fn cached_index_entries() -> Result<Option<Vec<IndexEntry>>, String> {
        Ok(load_index_cache()?.map(|(entries, _)| entries))
    }

    pub fn is_update(latest: &str, current: &str) -> bool {
        github::version_newer(latest, current)
    }

    /// 索引条目的宿主兼容性：不兼容返回明确原因。
    pub fn entry_incompatible_reason(entry: &IndexEntry) -> Option<String> {
        appdock_core::plugins::plugin_incompatible_reason(
            entry.api_version,
            entry.min_app_version.as_deref(),
        )
    }

    /// 若 GitHub 来源对应官方索引条目，返回索引声明的宿主兼容性原因。
    /// 匹配时忽略 `ref`，因为本地记录的来源可能只写了 `owner/repo:subdir`。
    pub fn cached_index_incompatible_reason(source: &GitHubSource) -> Option<String> {
        let entries = Self::cached_index_entries().ok().flatten()?;
        let entry = entries.iter().find(|e| {
            e.source.owner == source.owner
                && e.source.repo == source.repo
                && e.source.subdir == source.subdir
        })?;
        Self::entry_incompatible_reason(entry)
    }

    /// 清单 / 官方索引任意一处声明不兼容时，统一拦截安装或更新。
    pub fn install_incompatible_reason(
        source: &GitHubSource,
        manifest: &PluginManifest,
    ) -> Option<String> {
        manifest
            .incompatible_reason()
            .or_else(|| Self::cached_index_incompatible_reason(source))
            .map(|reason| {
                format!(
                    "插件 {} v{} 与当前 AppDock 不兼容：{reason}",
                    manifest.id, manifest.version
                )
            })
    }

    pub fn open_dialog(&mut self, tab: MarketTab) {
        self.open = true;
        self.detail_dir = None;
        self.add_input = TextEdit::default();
        self.add_input_error = None;
        self.add_history_error = None;
        self.preview = None;
        self.preview_loading = false;
        self.preview_error = None;
        self.install_error = None;
        self.repo_discovery = None;
        self.confirm_uninstall = None;
        self.switch_tab(tab);
    }

    pub fn open_detail(&mut self, dir: PathBuf) {
        self.tab = MarketTab::Installed;
        self.detail_dir = Some(dir);
        self.confirm_uninstall = None;
    }

    pub fn close_detail(&mut self) {
        self.detail_dir = None;
        self.confirm_uninstall = None;
    }

    pub fn open_add(&mut self, _tab: MarketTab) {
        self.detail_dir = None;
        self.confirm_uninstall = None;
        self.add_input_error = None;
        self.tab = MarketTab::Local;
        if self.add_sources.is_empty() {
            self.restore_add_sources_history();
        }
    }

    pub fn switch_tab(&mut self, tab: MarketTab) {
        self.detail_dir = None;
        self.confirm_uninstall = None;
        self.tab = match tab {
            MarketTab::Installed => MarketTab::Installed,
            MarketTab::LocalePacks => MarketTab::LocalePacks,
            _ => MarketTab::Local,
        };
        if self.tab == MarketTab::LocalePacks {
            self.ensure_index_loaded();
            if !self.index_loading {
                // 缓存可能来自加入语言包条目之前；先展示缓存再后台刷新一次。
                self.refresh_index();
            }
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.detail_dir = None;
        self.add_input = TextEdit::default();
        self.add_input_error = None;
        self.add_history_error = None;
        self.preview = None;
        self.preview_loading = false;
        self.preview_error = None;
        self.install_error = None;
        self.repo_discovery = None;
        self.confirm_uninstall = None;
    }

    #[allow(dead_code)]
    fn ensure_index_loaded(&mut self) {
        if self.index_loading || self.index_loaded {
            return;
        }
        let now = now_secs();
        let mut fresh = false;
        match load_index_cache() {
            Ok(Some((entries, fetched_at))) => {
                self.index_entries = entries;
                self.index_loaded = true;
                self.index_cache_time = Some(fetched_at);
                let age = now - fetched_at;
                if age >= 0.0 && age < INDEX_CACHE_TTL_SECS {
                    fresh = true;
                }
            }
            Ok(None) => {}
            Err(e) => self.index_cache_error = Some(e),
        }
        if !fresh {
            self.refresh_index();
        }
    }

    pub fn refresh_index(&mut self) {
        if self.index_loading {
            return;
        }
        self.index_loading = true;
        self.index_error = None;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = github::fetch_index_raw()
                .and_then(|raw| github::parse_index(&raw).map(|entries| (entries, raw)));
            let _ = tx.send(MarketMsg::Index(result));
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    #[allow(dead_code)]
    fn ensure_explore_loaded(&mut self) {
        if self.explore_loaded || self.explore_loading {
            return;
        }
        let now = now_secs();
        let mut fresh = false;
        match load_explore_cache() {
            Ok(Some((search, fetched_at))) => {
                self.explore_repos = search.repos;
                self.explore_total_count = search.total_count;
                self.explore_page = 1;
                self.explore_loaded = true;
                self.explore_cache_time = Some(fetched_at);
                let age = now - fetched_at;
                if age >= 0.0 && age < EXPLORE_CACHE_TTL_SECS {
                    fresh = true;
                }
            }
            Ok(None) => {}
            Err(e) => self.explore_cache_error = Some(e),
        }
        if !fresh {
            self.refresh_explore();
        }
    }

    pub fn refresh_explore(&mut self) {
        self.start_explore_page(1, false);
    }

    pub fn load_more_explore(&mut self) {
        if self.explore_loading {
            return;
        }
        self.start_explore_page(self.explore_page.max(1) + 1, true);
    }

    fn start_explore_page(&mut self, page: u32, append: bool) {
        if self.explore_loading {
            return;
        }
        self.explore_loading = true;
        self.explore_error = None;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = github::fetch_plugin_search_raw(page, EXPLORE_PAGE_SIZE)
                .and_then(|raw| {
                    github::parse_plugin_search(&raw).map(|search| (search, raw))
                });
            let _ = tx.send(MarketMsg::Explore {
                page,
                append,
                result,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn can_load_more_explore(&self) -> bool {
        self.explore_loaded
            && !self.explore_loading
            && (self.explore_repos.len() as u64) < self.explore_total_count
    }

    pub fn load_explore_repo(&mut self, full_name: &str) {
        if matches!(
            self.explore_expanded.get(full_name),
            Some(RepoPluginsState::Loading)
        ) {
            return;
        }
        let source = match GitHubSource::parse(full_name) {
            Ok(source) => source,
            Err(e) => {
                self.explore_expanded
                    .insert(full_name.to_string(), RepoPluginsState::Error(e));
                return;
            }
        };
        self.explore_expanded
            .insert(full_name.to_string(), RepoPluginsState::Loading);
        let key = full_name.to_string();
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = github::discover_repo_plugins(&source);
            let _ = tx.send(MarketMsg::ExploreRepo {
                full_name: key,
                result,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn fetch_repo_input(&mut self) {
        let text = self.repo_input.text.trim().to_string();
        match GitHubSource::parse(&text) {
            Ok(source) => self.start_repo_discovery(source),
            Err(e) => {
                self.preview = None;
                self.repo_discovery = None;
                self.preview_loading = false;
                self.preview_error = Some(e);
            }
        }
    }

    /// 读取指定 GitHub 仓库的插件集合（`appdock-plugins.json`）或兼容单插件根 `plugin.json`。
    pub fn start_repo_discovery(&mut self, source: GitHubSource) {
        self.detail_dir = None;
        self.tab = MarketTab::GitHub;
        self.preview = None;
        self.repo_discovery = None;
        self.preview_error = None;
        self.install_error = None;
        self.preview_loading = true;
        self.preview_token = self.preview_token.saturating_add(1);
        let token = self.preview_token;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = github::discover_repo_plugins(&source);
            let _ = tx.send(MarketMsg::RepoDiscovery { token, result });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn start_preview(&mut self, source: GitHubSource, expected_id: Option<String>) {
        // 允许新预览覆盖旧请求：token 自增后，旧请求即使晚到也会被 `poll_messages` 丢弃。
        // 预览与确认安装统一展示在「GitHub 仓库」页，从发现页点击安装也会自动切过去。
        self.detail_dir = None;
        self.tab = MarketTab::GitHub;
        self.repo_discovery = None;
        self.preview = None;
        self.preview_error = None;
        self.install_error = None;
        self.preview_loading = true;
        self.preview_token = self.preview_token.saturating_add(1);
        let token = self.preview_token;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let src_for_msg = source.clone();
        thread::spawn(move || {
            let result = github::fetch_github_manifest(&source).and_then(|m| {
                if let Some(expected) = expected_id.as_deref()
                    && m.id != expected
                {
                    return Err(format!(
                        "仓库中 plugin.json 的 id 为 {}，与索引 / 预期中的 {} 不一致",
                        m.id, expected
                    ));
                }
                Ok((src_for_msg, m))
            });
            let _ = tx.send(MarketMsg::Preview { token, result });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    /// 直接展示已发现并校验过的插件（多插件仓库选择或 GitHub 探索展开结果）。
    pub fn preview_plugin(&mut self, source: GitHubSource, manifest: PluginManifest) {
        self.detail_dir = None;
        self.tab = MarketTab::GitHub;
        self.preview_token = self.preview_token.saturating_add(1);
        self.preview_loading = false;
        self.preview_error = None;
        self.install_error = None;
        self.repo_discovery = None;
        self.preview = Some(InstallPreview {
            source,
            manifest,
            update_of: None,
        });
    }

    /// 输入框内容变化时作废正在进行的预览/发现请求与旧预览结果。
    pub fn invalidate_preview(&mut self) {
        self.preview_token = self.preview_token.saturating_add(1);
        self.preview = None;
        self.repo_discovery = None;
        self.preview_loading = false;
        self.preview_error = None;
        self.install_error = None;
    }

    pub fn install_preview(&mut self) {
        if self.installing {
            return;
        }
        let Some(preview) = self.preview.clone() else {
            return;
        };
        self.installing = true;
        self.install_error = None;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let source = preview.source.clone();
        let expected = preview.manifest.clone();
        let src_for_msg = source.clone();
        thread::spawn(move || {
            let result = github::install_github_plugin(
                &source,
                &PluginState::plugins_dir(),
                Some(&expected),
            )
            .map_err(|e| e.to_string());
            let _ = tx.send(MarketMsg::Install {
                source: src_for_msg,
                result,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    /// 由 MCP 计划确认后直接安装/更新指定 GitHub 插件，不经过插件市场预览界面。
    pub fn start_direct_install(
        &mut self,
        source: GitHubSource,
        expected: PluginManifest,
    ) -> Result<(), String> {
        if self.installing {
            return Err("已有插件安装或更新正在进行中，请稍后再试".into());
        }
        self.installing = true;
        self.install_error = None;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let src_for_msg = source.clone();
        thread::spawn(move || {
            let result = github::install_github_plugin(
                &source,
                &PluginState::plugins_dir(),
                Some(&expected),
            )
            .map_err(|e| e.to_string());
            let _ = tx.send(MarketMsg::Install {
                source: src_for_msg,
                result,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
        Ok(())
    }

    pub fn check_update(&mut self, plugin_id: String, source: GitHubSource, current_version: String) {
        if self.update_checking.is_some() {
            return;
        }
        self.update_checking = Some(plugin_id.clone());
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let src_for_msg = source.clone();
        thread::spawn(move || {
            let result = github::fetch_github_manifest(&source);
            let _ = tx.send(MarketMsg::UpdateCheck {
                plugin_id,
                source: src_for_msg,
                current_version,
                result,
            });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn poll_messages(&mut self) -> (bool, Vec<MarketEffect>) {
        let mut changed = false;
        let mut effects = std::mem::take(&mut self.pending_effects);
        loop {
            match self.rx.try_recv() {
                Ok(MarketMsg::Index(result)) => {
                    changed = true;
                    self.index_loading = false;
                    self.index_loaded = true;
                    match result {
                        Ok((entries, raw)) => {
                            self.index_entries = entries;
                            self.index_error = None;
                            self.index_cache_time = Some(now_secs());
                            match save_index_cache(&raw) {
                                Ok(()) => self.index_cache_error = None,
                                Err(e) => self.index_cache_error = Some(e),
                            }
                        }
                        Err(e) => {
                            // 保留已有缓存列表，刷新失败通过顶部错误条提示。
                            self.index_error = Some(e);
                        }
                    }
                }
                Ok(MarketMsg::RepoDiscovery { token, result }) => {
                    if token != self.preview_token {
                        continue;
                    }
                    changed = true;
                    self.preview_loading = false;
                    match result {
                        Ok(mut discovery) => {
                            if discovery.errors.is_empty() && discovery.plugins.len() == 1 {
                                let plugin = discovery.plugins.remove(0);
                                self.repo_discovery = None;
                                if let Some(reason) = Self::install_incompatible_reason(
                                    &plugin.source,
                                    &plugin.manifest,
                                ) {
                                    self.preview = None;
                                    self.preview_error = Some(reason);
                                } else {
                                    self.preview = Some(InstallPreview {
                                        source: plugin.source,
                                        manifest: plugin.manifest,
                                        update_of: None,
                                    });
                                    self.preview_error = None;
                                }
                            } else {
                                self.preview = None;
                                self.preview_error = None;
                                self.repo_discovery = Some(RepoDiscoveryView {
                                    plugins: discovery.plugins,
                                    errors: discovery.errors,
                                });
                            }
                        }
                        Err(e) => {
                            self.preview = None;
                            self.repo_discovery = None;
                            self.preview_error = Some(e);
                        }
                    }
                }
                Ok(MarketMsg::Preview { token, result }) => {
                    if token != self.preview_token {
                        continue;
                    }
                    changed = true;
                    self.preview_loading = false;
                    match result {
                        Ok((source, manifest)) => {
                            if let Some(reason) =
                                Self::install_incompatible_reason(&source, &manifest)
                            {
                                self.preview = None;
                                self.preview_error = Some(reason);
                            } else {
                                self.preview = Some(InstallPreview {
                                    source,
                                    manifest,
                                    update_of: None,
                                });
                                self.preview_error = None;
                            }
                        }
                        Err(e) => {
                            self.preview = None;
                            self.preview_error = Some(e);
                        }
                    }
                }
                Ok(MarketMsg::Install { source, result }) => {
                    changed = true;
                    self.installing = false;
                    match result {
                        Ok(manifest) => {
                            self.install_error = None;
                            if self.tab != MarketTab::LocalePacks {
                                self.open = false;
                            }
                            self.preview = None;
                            self.repo_discovery = None;
                            effects.push(MarketEffect::Installed { source, manifest });
                        }
                        Err(e) => {
                            self.install_error = Some(e.clone());
                            effects.push(MarketEffect::InstallFailed { error: e });
                        }
                    }
                }
                Ok(MarketMsg::UpdateCheck {
                    plugin_id,
                    source,
                    current_version,
                    result,
                }) => {
                    changed = true;
                    if self.update_checking.as_deref() == Some(plugin_id.as_str()) {
                        self.update_checking = None;
                    }
                    match result {
                        Ok(manifest) if manifest.id != plugin_id => {
                            effects.push(MarketEffect::UpdateCheckFailed {
                                plugin_id,
                                error: format!(
                                    "仓库中的插件 id 为 {}，与已安装插件不一致",
                                    manifest.id
                                ),
                            });
                        }
                        Ok(manifest) => {
                            if let Some(reason) =
                                Self::install_incompatible_reason(&source, &manifest)
                            {
                                effects.push(MarketEffect::UpdateCheckFailed {
                                    plugin_id,
                                    error: reason,
                                });
                            } else if github::version_newer(&manifest.version, &current_version) {
                                let version = manifest.version.clone();
                                self.open = true;
                                self.detail_dir = None;
                                self.tab = MarketTab::GitHub;
                                self.repo_discovery = None;
                                self.preview = Some(InstallPreview {
                                    source,
                                    manifest,
                                    update_of: Some(plugin_id.clone()),
                                });
                                self.preview_error = None;
                                self.install_error = None;
                                effects.push(MarketEffect::UpdateAvailable {
                                    plugin_id,
                                    version,
                                });
                            } else {
                                effects.push(MarketEffect::UpdateUpToDate {
                                    plugin_id,
                                    version: current_version,
                                });
                            }
                        }
                        Err(e) => effects.push(MarketEffect::UpdateCheckFailed {
                            plugin_id,
                            error: e,
                        }),
                    }
                }
                Ok(MarketMsg::Explore {
                    page,
                    append,
                    result,
                }) => {
                    changed = true;
                    self.explore_loading = false;
                    self.explore_loaded = true;
                    match result {
                        Ok((search, raw)) => {
                            if append {
                                let mut seen: HashSet<String> = self
                                    .explore_repos
                                    .iter()
                                    .map(|repo| repo.full_name.clone())
                                    .collect();
                                for repo in search.repos {
                                    if seen.insert(repo.full_name.clone()) {
                                        self.explore_repos.push(repo);
                                    }
                                }
                            } else {
                                self.explore_repos = search.repos;
                                self.explore_page = page.max(1);
                                self.explore_cache_time = Some(now_secs());
                                match save_explore_cache(&raw) {
                                    Ok(()) => self.explore_cache_error = None,
                                    Err(e) => self.explore_cache_error = Some(e),
                                }
                            }
                            self.explore_total_count = search.total_count;
                            self.explore_error = None;
                        }
                        Err(e) => {
                            // 保留已有列表，错误在 Explore 顶部显示。
                            self.explore_error = Some(e);
                        }
                    }
                }
                Ok(MarketMsg::ExploreRepo { full_name, result }) => {
                    changed = true;
                    let state = match result {
                        Ok(discovery) => RepoPluginsState::Ready {
                            plugins: discovery.plugins,
                            errors: discovery.errors,
                        },
                        Err(e) => RepoPluginsState::Error(e),
                    };
                    self.explore_expanded.insert(full_name, state);
                }
                Ok(MarketMsg::AddSourceScanned { source_id, result }) => {
                    changed = true;
                    let Some(source) = self
                        .add_sources
                        .iter_mut()
                        .find(|source| source.id == source_id)
                    else {
                        continue;
                    };
                    source.loading = false;
                    let source_input = source.input.clone();
                    match result {
                        Ok(discovery) => {
                            source.error = None;
                            source.errors = discovery.errors;
                            if !source.errors.is_empty() {
                                effects.push(MarketEffect::SourceScanWarnings {
                                    source: source_input,
                                    errors: source.errors.clone(),
                                });
                            }
                            source.entries = discovery
                                .plugins
                                .into_iter()
                                .map(|plugin| PendingPluginEntry {
                                    origin: PendingPluginOrigin::GitHub {
                                        source: plugin.source,
                                    },
                                    manifest: Some(plugin.manifest),
                                    error: None,
                                })
                                .collect();
                        }
                        Err(e) => {
                            effects.push(MarketEffect::SourceScanFailed {
                                source: source_input,
                                error: e.clone(),
                            });
                            source.error = Some(e);
                            source.errors.clear();
                            source.entries.clear();
                        }
                    }
                }
                Ok(MarketMsg::PendingInstalled { target, result }) => {
                    changed = true;
                    self.installing = false;
                    match result {
                        Ok(manifest) => {
                            self.install_error = None;
                            effects.push(MarketEffect::PendingInstalled { target, manifest });
                        }
                        Err(e) => {
                            self.install_error = Some(e.clone());
                            effects.push(MarketEffect::PendingInstallFailed { error: e });
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        (changed, effects)
    }

    /// 无头场景 / 诊断用：同步读取插件索引。
    pub fn prime_index_blocking(&mut self) {
        self.index_loading = false;
        self.index_loaded = true;
        match github::fetch_index_raw()
            .and_then(|raw| github::parse_index(&raw).map(|entries| (entries, raw)))
        {
            Ok((entries, raw)) => {
                self.index_entries = entries;
                self.index_error = None;
                self.index_cache_time = Some(now_secs());
                match save_index_cache(&raw) {
                    Ok(()) => self.index_cache_error = None,
                    Err(e) => self.index_cache_error = Some(e),
                }
            }
            Err(e) => self.index_error = Some(e),
        }
    }

    /// 无头场景 / 诊断用：同步发现指定 GitHub 仓库中的插件（支持多插件集合清单）。
    pub fn prime_repo_blocking(&mut self, source: GitHubSource) {
        self.tab = MarketTab::GitHub;
        self.preview_loading = false;
        self.preview = None;
        self.repo_discovery = None;
        self.preview_error = None;
        match github::discover_repo_plugins(&source) {
            Ok(mut discovery) => {
                if discovery.errors.is_empty() && discovery.plugins.len() == 1 {
                    let plugin = discovery.plugins.remove(0);
                    self.preview = Some(InstallPreview {
                        source: plugin.source,
                        manifest: plugin.manifest,
                        update_of: None,
                    });
                } else {
                    self.repo_discovery = Some(RepoDiscoveryView {
                        plugins: discovery.plugins,
                        errors: discovery.errors,
                    });
                }
            }
            Err(e) => self.preview_error = Some(e),
        }
    }

    /// 无头场景 / 诊断用：同步搜索 GitHub topic 插件仓库。
    pub fn prime_explore_blocking(&mut self) {
        self.explore_loading = false;
        self.explore_loaded = true;
        match github::fetch_plugin_search_raw(1, EXPLORE_PAGE_SIZE).and_then(|raw| {
            github::parse_plugin_search(&raw).map(|search| (search, raw))
        }) {
            Ok((search, raw)) => {
                self.explore_repos = search.repos;
                self.explore_total_count = search.total_count;
                self.explore_page = 1;
                self.explore_error = None;
                self.explore_cache_time = Some(now_secs());
                match save_explore_cache(&raw) {
                    Ok(()) => self.explore_cache_error = None,
                    Err(e) => self.explore_cache_error = Some(e),
                }
            }
            Err(e) => self.explore_error = Some(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index_entry(api_version: u32, min_app_version: Option<&str>) -> IndexEntry {
        IndexEntry {
            id: "demo.test".into(),
            name: "Demo".into(),
            description: String::new(),
            author: String::new(),
            source: GitHubSource::parse("owner/repo").unwrap(),
            version: Some("1.0.0".into()),
            icon: None,
            api_version,
            min_app_version: min_app_version.map(str::to_string),
            tags: Vec::new(),
            locale: None,
        }
    }

    #[test]
    fn reports_incompatible_api_or_min_app_version() {
        assert!(PluginMarketState::entry_incompatible_reason(&index_entry(1, None)).is_none());
        let api = PluginMarketState::entry_incompatible_reason(&index_entry(2, None)).unwrap();
        assert!(api.contains("apiVersion 2"), "{api}");
        let old = PluginMarketState::entry_incompatible_reason(&index_entry(1, Some("99.0.0"))).unwrap();
        assert!(old.contains("99.0.0"), "{old}");
        assert!(PluginMarketState::entry_incompatible_reason(&index_entry(1, Some("0.0.1"))).is_none());
    }

    #[test]
    fn rejects_manifest_declaring_newer_min_app_version() {
        let source = GitHubSource::parse("owner-compat-check/repo-test").unwrap();
        let raw = json!({
            "id": "demo.test",
            "name": "Demo",
            "version": "1.9.1",
            "apiVersion": 1,
            "minAppVersion": "99.0.0",
            "entry": ["node", "main.mjs"],
            "pages": [{"id": "git", "title": "Git"}]
        });
        let manifest =
            appdock_core::plugins::parse_manifest(&raw, std::path::Path::new("/tmp/demo")).unwrap();
        let reason = PluginMarketState::install_incompatible_reason(&source, &manifest).unwrap();
        assert!(reason.contains("需要 AppDock >= v99.0.0"), "{reason}");

        let mut compatible = raw.clone();
        compatible["minAppVersion"] = json!("0.1.0");
        let manifest = appdock_core::plugins::parse_manifest(
            &compatible,
            std::path::Path::new("/tmp/demo"),
        )
        .unwrap();
        assert!(PluginMarketState::install_incompatible_reason(&source, &manifest).is_none());
    }

    #[test]
    fn defaults_to_installed_tab_and_opens_add_flow() {
        let mut state = PluginMarketState::new();
        assert_eq!(state.tab, MarketTab::Installed);
        state.open_add(MarketTab::Discover);
        assert_eq!(state.tab, MarketTab::Local);
        state.switch_tab(MarketTab::Installed);
        assert_eq!(state.tab, MarketTab::Installed);
        // 预置 loading，避免测试访问真实缓存/网络。
        state.index_loading = true;
        state.switch_tab(MarketTab::LocalePacks);
        assert_eq!(state.tab, MarketTab::LocalePacks);
        state.switch_tab(MarketTab::Local);
        assert_eq!(state.tab, MarketTab::Local);
    }

    #[test]
    fn distinguishes_local_paths_from_github_urls() {
        assert!(!should_scan_local_source(
            "https://github.com/EasyGame-Vac/appdock-plugins"
        ));
        assert!(!should_scan_local_source(
            "http://github.com/EasyGame-Vac/appdock-plugins"
        ));
        assert!(!should_scan_local_source(
            "github.com/EasyGame-Vac/appdock-plugins"
        ));
        assert!(!should_scan_local_source("EasyGame-Vac/appdock-plugins"));
        assert!(should_scan_local_source("file:///D:/Self/appdock-plugins"));
        assert!(looks_like_local_path(r"D:\Self\appdock-plugins"));
        assert!(looks_like_local_path("D:/Self/appdock-plugins"));
        assert!(looks_like_local_path("./plugins"));
        assert!(looks_like_local_path(r"\\server\share\plugins"));
    }

    #[test]
    fn detail_and_add_flow_return_to_installed_list() {
        let mut state = PluginMarketState::new();
        state.open_dialog(MarketTab::Installed);
        state.open_detail(PathBuf::from(r"C:\plugins\demo"));
        assert_eq!(state.detail_dir.as_deref(), Some(Path::new(r"C:\plugins\demo")));
        state.open_add(MarketTab::Local);
        assert!(state.detail_dir.is_none());
        assert_eq!(state.tab, MarketTab::Local);
        state.open_detail(PathBuf::from(r"C:\plugins\demo"));
        state.switch_tab(MarketTab::Installed);
        assert!(state.detail_dir.is_none());
        assert_eq!(state.tab, MarketTab::Installed);
        state.open_add(MarketTab::Installed);
        assert_eq!(state.tab, MarketTab::Local);
    }

    #[test]
    fn reopens_add_panel_with_cached_sources() {
        let mut state = PluginMarketState::new();
        state.history_persistence = false;
        state.add_sources.push(AddPluginSource {
            id: 1,
            input: "D:\\plugins".into(),
            loading: false,
            error: None,
            errors: Vec::new(),
            entries: Vec::new(),
        });
        state.open_dialog(MarketTab::Installed);
        state.close();
        state.open_add(MarketTab::Local);
        assert_eq!(state.add_sources.len(), 1);
        assert_eq!(state.add_sources[0].input, "D:\\plugins");
    }

    #[test]
    fn parses_add_source_history_and_dedupes() {
        let inputs = parse_add_source_history(
            r#"{"schemaVersion":1,"sources":["D:\\plugins","https://github.com/o/r"," D:\\plugins ",""]}"#,
        );
        assert!(inputs.is_err(), "empty source should be rejected");
        let inputs = parse_add_source_history(
            r#"{"schemaVersion":1,"sources":["D:\\plugins","https://github.com/o/r","D:\\PLUGINS"]}"#,
        )
        .unwrap();
        assert_eq!(inputs, vec!["D:\\plugins", "https://github.com/o/r"]);
        assert!(parse_add_source_history("{}").is_err());
    }

    #[test]
    fn scans_local_source_into_pending_list_and_removes_it() {
        let base = std::env::temp_dir().join(format!(
            "appdock-pending-source-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let plugin = base.join("plugins").join("demo");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(
            plugin.join("plugin.json"),
            r#"{"id":"pending.demo","name":"待添加演示","version":"1.0.0","apiVersion":1,"entry":["node","main.js"],"widgets":[{"id":"main","title":"Main"}]}"#,
        )
        .unwrap();
        std::fs::write(
            base.join("appdock-plugins.json"),
            r#"{"schemaVersion":1,"plugins":[{"path":"plugins/demo"}]}"#,
        )
        .unwrap();

        let mut state = PluginMarketState::new();
        state.history_persistence = false;
        state
            .scan_add_source(&base.display().to_string(), false)
            .unwrap();
        assert_eq!(state.add_sources.len(), 1);
        let source = &state.add_sources[0];
        assert_eq!(source.entries.len(), 1);
        assert_eq!(
            source.entries[0].manifest.as_ref().map(|m| m.id.as_str()),
            Some("pending.demo")
        );
        assert!(matches!(
            source.entries[0].origin,
            PendingPluginOrigin::Local { .. }
        ));
        state.add_input.replace_text(&base.display().to_string());
        state.submit_add_source();
        assert_eq!(state.add_sources.len(), 1);
        assert!(state.add_input_error.is_none());
        assert!(state.add_input.text.is_empty());
        let source_id = state.add_sources[0].id;
        state.remove_add_source(source_id);
        assert!(state.add_sources.is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }
}
