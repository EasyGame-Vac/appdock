//! 插件市场 / GitHub 安装状态：官方索引发现、直接输入 GitHub 仓库、
//! 拉取 plugin.json 预览、确认安装/更新与检查更新。

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;

use appdock_core::github::{self, GitHubSource, IndexEntry};
use appdock_core::plugins::PluginManifest;
use appdock_core::{ToastIcon, ToastKind};
use rune::{TextEdit, Waker};

use crate::plugins::PluginState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketTab {
    Discover,
    GitHub,
}

#[derive(Clone, Debug)]
pub struct InstallPreview {
    pub source: GitHubSource,
    pub manifest: PluginManifest,
    pub update_of: Option<String>,
}

pub enum MarketEffect {
    Toast(ToastKind, ToastIcon, String),
    Installed {
        source: GitHubSource,
        manifest: PluginManifest,
    },
}

enum MarketMsg {
    Index(Result<Vec<IndexEntry>, String>),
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
}

pub struct PluginMarketState {
    pub open: bool,
    pub tab: MarketTab,
    pub index_entries: Vec<IndexEntry>,
    pub index_loaded: bool,
    pub index_loading: bool,
    pub index_error: Option<String>,
    pub repo_input: TextEdit,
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
            tab: MarketTab::Discover,
            index_entries: Vec::new(),
            index_loaded: false,
            index_loading: false,
            index_error: None,
            repo_input: TextEdit::default(),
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

    pub fn is_update(latest: &str, current: &str) -> bool {
        github::version_newer(latest, current)
    }

    pub fn open_dialog(&mut self, tab: MarketTab) {
        self.open = true;
        self.tab = tab;
        self.preview = None;
        self.preview_loading = false;
        self.preview_error = None;
        self.install_error = None;
        if tab == MarketTab::Discover && !self.index_loaded && !self.index_loading {
            self.refresh_index();
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.preview = None;
        self.preview_loading = false;
        self.preview_error = None;
        self.install_error = None;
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
            let result = github::fetch_index();
            let _ = tx.send(MarketMsg::Index(result));
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn fetch_repo_input(&mut self) {
        let text = self.repo_input.text.trim().to_string();
        match GitHubSource::parse(&text) {
            Ok(source) => self.start_preview(source, None),
            Err(e) => {
                self.preview = None;
                self.preview_loading = false;
                self.preview_error = Some(e);
            }
        }
    }

    pub fn start_preview(&mut self, source: GitHubSource, expected_id: Option<String>) {
        // 允许新预览覆盖旧请求：token 自增后，旧请求即使晚到也会被 `poll_messages` 丢弃。
        // 预览与确认安装统一展示在「GitHub 仓库」页，从发现页点击安装也会自动切过去。
        self.tab = MarketTab::GitHub;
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

    /// 输入框内容变化时作废正在进行的预览请求与旧预览结果。
    pub fn invalidate_preview(&mut self) {
        self.preview_token = self.preview_token.saturating_add(1);
        self.preview = None;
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
                        Ok(entries) => {
                            self.index_entries = entries;
                            self.index_error = None;
                        }
                        Err(e) => {
                            self.index_entries.clear();
                            self.index_error = Some(e);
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
                            effects.push(MarketEffect::Installed { source, manifest });
                        }
                        Err(e) => {
                            self.install_error = Some(e.clone());
                            effects.push(MarketEffect::Toast(
                                ToastKind::Warn,
                                ToastIcon::Info,
                                format!("插件安装失败：{e}"),
                            ));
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
                            effects.push(MarketEffect::Toast(
                                ToastKind::Warn,
                                ToastIcon::Info,
                                format!(
                                    "检查更新失败：仓库中的插件 id 为 {}，与已安装插件 {plugin_id} 不一致",
                                    manifest.id
                                ),
                            ));
                        }
                        Ok(manifest) => {
                            if github::version_newer(&manifest.version, &current_version) {
                                self.open = true;
                                self.tab = MarketTab::GitHub;
                                self.preview = Some(InstallPreview {
                                    source,
                                    manifest: manifest.clone(),
                                    update_of: Some(plugin_id),
                                });
                                self.preview_error = None;
                                self.install_error = None;
                                effects.push(MarketEffect::Toast(
                                    ToastKind::Info,
                                    ToastIcon::Download,
                                    format!(
                                        "发现新版本：{} v{}",
                                        manifest.name, manifest.version
                                    ),
                                ));
                            } else {
                                effects.push(MarketEffect::Toast(
                                    ToastKind::Info,
                                    ToastIcon::Check,
                                    format!("已是最新版本 v{current_version}"),
                                ));
                            }
                        }
                        Err(e) => effects.push(MarketEffect::Toast(
                            ToastKind::Warn,
                            ToastIcon::Info,
                            format!("检查更新失败：{e}"),
                        )),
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
        match github::fetch_index() {
            Ok(entries) => {
                self.index_entries = entries;
                self.index_error = None;
            }
            Err(e) => {
                self.index_entries.clear();
                self.index_error = Some(e);
            }
        }
    }
}
