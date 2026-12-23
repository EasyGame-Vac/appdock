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
use appdock_core::plugins::{PLUGIN_API_VERSION, PluginCatalogEntry, PluginManifest};
use rune::{TextEdit, Waker};
use serde_json::Value;

use crate::plugins::PluginState;

const INDEX_CACHE_TTL_SECS: f64 = 6.0 * 3600.0;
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
}

#[derive(Clone, Debug)]
pub struct InstallPreview {
    pub source: GitHubSource,
    pub manifest: PluginManifest,
    pub update_of: Option<String>,
}

/// 从本地目录添加插件前的确认预览：根目录与其中发现的插件清单。
#[derive(Clone, Debug)]
pub struct LocalPluginPreview {
    pub root: PathBuf,
    pub entries: Vec<PluginCatalogEntry>,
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
}

fn now_secs() -> f64 {
    crate::activity::now_secs()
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
    pub local_preview: Option<LocalPluginPreview>,
    pub preview: Option<InstallPreview>,
    pub preview_loading: bool,
    pub preview_error: Option<String>,
    preview_token: u64,
    pub installing: bool,
    pub install_error: Option<String>,
    pub update_checking: Option<String>,
    pub confirm_uninstall: Option<String>,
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
            local_preview: None,
            preview: None,
            preview_loading: false,
            preview_error: None,
            preview_token: 0,
            installing: false,
            install_error: None,
            update_checking: None,
            confirm_uninstall: None,
            tx,
            rx,
            waker: None,
        }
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
        if entry.api_version != PLUGIN_API_VERSION {
            return Some(format!(
                "需要 apiVersion {}，当前 AppDock 支持 {}",
                entry.api_version, PLUGIN_API_VERSION
            ));
        }
        if let Some(min) = &entry.min_app_version
            && github::version_newer(min, crate::update::CURRENT_VERSION)
        {
            return Some(format!(
                "需要 AppDock >= v{min}，当前 v{}",
                crate::update::CURRENT_VERSION
            ));
        }
        None
    }

    pub fn open_dialog(&mut self, tab: MarketTab) {
        self.open = true;
        self.detail_dir = None;
        self.local_preview = None;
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
        self.local_preview = None;
    }

    pub fn close_detail(&mut self) {
        self.detail_dir = None;
        self.confirm_uninstall = None;
    }

    pub fn open_add(&mut self, tab: MarketTab) {
        self.detail_dir = None;
        self.confirm_uninstall = None;
        self.switch_tab(if tab == MarketTab::Installed {
            MarketTab::Local
        } else {
            tab
        });
    }

    pub fn switch_tab(&mut self, tab: MarketTab) {
        if tab != MarketTab::Local {
            self.local_preview = None;
        }
        self.detail_dir = None;
        self.confirm_uninstall = None;
        self.tab = tab;
        match tab {
            MarketTab::Installed => {}
            MarketTab::Local => {}
            MarketTab::Discover => self.ensure_index_loaded(),
            MarketTab::Explore => self.ensure_explore_loaded(),
            MarketTab::GitHub => {}
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.detail_dir = None;
        self.local_preview = None;
        self.preview = None;
        self.preview_loading = false;
        self.preview_error = None;
        self.install_error = None;
        self.repo_discovery = None;
        self.confirm_uninstall = None;
    }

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
        let mut effects = Vec::new();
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
                                self.preview = Some(InstallPreview {
                                    source: plugin.source,
                                    manifest: plugin.manifest,
                                    update_of: None,
                                });
                                self.preview_error = None;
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
                            self.preview = Some(InstallPreview {
                                source,
                                manifest,
                                update_of: None,
                            });
                            self.preview_error = None;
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
                            self.open = false;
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
                            if github::version_newer(&manifest.version, &current_version) {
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
    fn defaults_to_installed_tab_and_keeps_it_selectable() {
        let mut state = PluginMarketState::new();
        assert_eq!(state.tab, MarketTab::Installed);
        state.switch_tab(MarketTab::GitHub);
        assert_eq!(state.tab, MarketTab::GitHub);
        state.switch_tab(MarketTab::Installed);
        assert_eq!(state.tab, MarketTab::Installed);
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
}
