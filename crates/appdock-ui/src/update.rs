//! AppDock 自更新：通过 Rune 的 [`rune_update`] 检查 GitHub Releases 上经 Ed25519 签名的
//! `latest.json`，后台下载并校验更新包，退出后在 `--apply-update` 助手中换包并重启。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rune::{Tx, Waker};
use rune_update::config::UpdaterConfig;
use rune_update::machine::View;
use rune_update::model::BuildChannel;
use rune_update::service::{Answer, Snapshot, Ticket, UpdaterService};
use rune_update::store::{FileUpdateStore, UpdateStore};
use rune_update::transport::{Transport, UreqTransport};
use rune_update::trust::{SignatureMode, TrustPolicy};

pub const APP_NAME: &str = "AppDock";
pub const APP_ID: &str = "com.easygame.appdock";
pub const APP_SLUG: &str = "appdock";
pub const ARTIFACT: &str = "desktop";
pub const BUILD_CHANNEL: &str = "stable";
pub const FEED_CHANNEL: &str = "stable";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_OWNER: &str = "EasyGame-Vac";
pub const REPO_NAME: &str = "appdock";
pub const PUBLISHER: &str = "EasyGame-Vac";
pub const HOMEPAGE: &str = "https://github.com/EasyGame-Vac/appdock";
pub const EXE_NAME: &str = "appdock-desktop.exe";

/// Ed25519 公钥（`rune-update-sign keygen` 生成，私钥种子只保存在本机与 GitHub Secrets）。
pub const UPDATE_PUBLIC_KEY_HEX: &str = "5eb993ee1f5809eceae3138e1f70de38d603804694d2c33df7a4c820d3502f5d";

const fn hex_nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

const fn decode_public_key(hex: &str) -> [u8; 32] {
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = (hex_nibble(bytes[i * 2]) << 4) | hex_nibble(bytes[i * 2 + 1]);
        i += 1;
    }
    out
}

pub const UPDATE_PUBLIC_KEY: [u8; 32] = decode_public_key(UPDATE_PUBLIC_KEY_HEX);

/// 当前通道是否允许启动发布版自更新。
///
/// 开发版使用独立的 App 身份与数据目录，禁止拉取/安装 stable 更新包，避免覆盖
/// 开发构建或把发布版数据写入开发目录。
pub fn self_update_supported() -> bool {
    self_update_supported_for(appdock_core::profile::channel())
}

/// 纯函数版本：只有 stable 通道启用自更新。
pub fn self_update_supported_for(channel: appdock_core::profile::Channel) -> bool {
    !channel.is_dev()
}

/// 更新器状态（UI 展示用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppUpdateStatus {
    Idle,
    Checking,
    Downloading {
        version: String,
        downloaded: u64,
        total: u64,
        step: &'static str,
    },
    UpToDate,
    Ready {
        version: String,
    },
    DownloadRequired {
        version: String,
    },
    Installing {
        version: String,
    },
    Installed {
        version: String,
    },
    Error(String),
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppUpdateUi {
    pub status: AppUpdateStatus,
}

impl Default for AppUpdateUi {
    fn default() -> Self {
        Self {
            status: AppUpdateStatus::Idle,
        }
    }
}

impl AppUpdateUi {
    pub fn is_busy(&self) -> bool {
        matches!(
            self.status,
            AppUpdateStatus::Checking
                | AppUpdateStatus::Downloading { .. }
                | AppUpdateStatus::Installing { .. }
        )
    }

    pub fn progress_fraction(&self) -> Option<f32> {
        match &self.status {
            AppUpdateStatus::Downloading { total, downloaded, .. } if *total > 0 => {
                Some((*downloaded as f32 / *total as f32).clamp(0.0, 1.0))
            }
            _ => None,
        }
    }

    pub fn status_text(&self) -> String {
        match &self.status {
            AppUpdateStatus::Idle => "尚未检查更新，点击右侧按钮检查 GitHub Releases".into(),
            AppUpdateStatus::Checking => "正在检查 GitHub Releases 上的新版本…".into(),
            AppUpdateStatus::Downloading { version, downloaded, total, step } => {
                let percent = if *total > 0 {
                    ((*downloaded as f64 / *total as f64) * 100.0).clamp(0.0, 100.0) as u32
                } else {
                    0
                };
                let step_label = match *step {
                    "downloading" => "下载",
                    "patching" => "应用增量补丁",
                    "unpacking" => "解包",
                    "verifying" => "校验签名",
                    _ => step,
                };
                format!("正在{step_label} v{version}… {percent}%")
            }
            AppUpdateStatus::UpToDate => format!("已是最新版本 v{CURRENT_VERSION}"),
            AppUpdateStatus::Ready { version } => {
                format!("新版本 v{version} 已下载并通过签名校验，重启即可更新")
            }
            AppUpdateStatus::DownloadRequired { version } => {
                format!("发现新版本 v{version}，将以浏览器下载安装包")
            }
            AppUpdateStatus::Installing { version } => {
                format!("正在准备重启并安装 v{version}…")
            }
            AppUpdateStatus::Installed { version } => format!("已更新到 v{version}"),
            AppUpdateStatus::Error(message) => format!("更新检查失败：{message}"),
            AppUpdateStatus::Disabled => {
                if appdock_core::profile::is_dev() {
                    "开发版不启用自更新，请在发布版中检查更新".into()
                } else {
                    "当前构建未启用自动更新".into()
                }
            }
        }
    }
}

/// AppDock 的产品身份：安装器、自更新归属校验和 `--apply-update` 刷新显示版本共用同一份定义。
#[cfg(windows)]
pub fn product_spec() -> rune_update::win_install::ProductSpec {
    rune_update::win_install::ProductSpec::new(APP_NAME, APP_ID, EXE_NAME, CURRENT_VERSION)
        .with_shortcut_basename("AppDock")
        .with_folder("AppDock")
        .with_scheme("")
        .with_app_artifact(APP_SLUG, ARTIFACT)
        .with_channels(BUILD_CHANNEL, FEED_CHANNEL)
        .with_publisher(PUBLISHER)
        .with_homepage(HOMEPAGE)
}

pub fn local_data_dir() -> PathBuf {
    appdock_core::profile::local_data_dir()
}

fn store_path() -> PathBuf {
    local_data_dir().join("updater-state.json")
}

fn updater_config() -> UpdaterConfig {
    let mut cfg = UpdaterConfig::new(APP_NAME, CURRENT_VERSION);
    cfg.app_slug = APP_SLUG.to_owned();
    cfg.bundle_id = APP_ID.to_owned();
    cfg.build_channel = BuildChannel::Stable;
    cfg.feed_channel = FEED_CHANNEL.to_owned();
    cfg.trust = TrustPolicy {
        ed25519_public_keys: vec![UPDATE_PUBLIC_KEY],
        signature_mode: SignatureMode::Required,
        enforce_monotonic_sequence: true,
        ..Default::default()
    };
    cfg.user_agent = Some(format!("{APP_NAME}/{CURRENT_VERSION}"));
    cfg.initial_delay = Duration::from_secs(12);
    cfg.check_interval = Duration::from_secs(6 * 60 * 60);
    cfg.auto_check = true;
    cfg
}

fn release_feed() -> rune_update::feed::GitHubReleasesFeed {
    let feed = rune_update::feed::GitHubReleasesFeed::latest_download(REPO_OWNER, REPO_NAME);
    // 仅调试构建支持指向本地 HTTP 镜像（如 127.0.0.1 上的测试 feed）；正式构建始终走 GitHub。
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("APPDOCK_UPDATE_WEB_BASE") {
        let base = base.trim();
        if !base.is_empty() {
            return feed.with_web_base(base);
        }
    }
    feed
}

#[cfg(windows)]
fn build_platform(
    exe: PathBuf,
    config: UpdaterConfig,
    store: Arc<dyn UpdateStore>,
) -> Option<Arc<dyn rune_update::platform::Platform>> {
    use rune_update::feed::Feed;
    use rune_update::windows::{WindowsOptions, WindowsPlatform};

    let feed: Arc<dyn Feed> = Arc::new(release_feed());
    let transport: Arc<dyn Transport> = Arc::new(UreqTransport::new());
    let opts = WindowsOptions {
        product: Some(product_spec()),
        ..Default::default()
    };
    let platform = WindowsPlatform::build(
        &exe,
        config,
        feed,
        transport,
        Some(store),
        None,
        opts,
    )?;
    Some(platform as Arc<dyn rune_update::platform::Platform>)
}

#[cfg(not(windows))]
fn build_platform(
    _exe: PathBuf,
    _config: UpdaterConfig,
    _store: Arc<dyn UpdateStore>,
) -> Option<Arc<dyn rune_update::platform::Platform>> {
    None
}

/// 正在运行的自更新服务（归 `AppState` 所有，只在 UI 线程上轮询）。
pub struct AppUpdater {
    service: UpdaterService,
    pending_check: Option<Ticket>,
    pending_install: Option<Ticket>,
}

impl AppUpdater {
    pub fn start(waker: Waker) -> Option<Self> {
        if !self_update_supported() {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        let config = updater_config();
        let store: Arc<dyn UpdateStore> = Arc::new(FileUpdateStore::new(store_path()));
        let make_config = config.clone();
        let make_store = Arc::clone(&store);
        let make = Box::new(move || build_platform(exe, make_config, make_store));
        let service = UpdaterService::start(
            &config,
            make,
            Some(store),
            None,
            None,
            Some(waker),
        );
        Some(Self {
            service,
            pending_check: None,
            pending_install: None,
        })
    }

    pub fn request_check(&mut self, ui: &mut AppUpdateUi) {
        if ui.is_busy() || matches!(ui.status, AppUpdateStatus::Ready { .. }) {
            return;
        }
        ui.status = AppUpdateStatus::Checking;
        self.pending_check = Some(self.service.check());
    }

    pub fn request_install(&mut self, ui: &mut AppUpdateUi) {
        let version = match &ui.status {
            AppUpdateStatus::Ready { version }
            | AppUpdateStatus::DownloadRequired { version } => version.clone(),
            _ => return,
        };
        ui.status = AppUpdateStatus::Installing { version };
        self.pending_install = Some(self.service.install());
    }

    pub fn on_quit(&mut self) {
        let _ = self.service.quitting();
    }

    /// 推进更新状态机并同步 UI 状态；返回 `true` 表示界面需要重绘。
    /// 更新就绪/失败等结果由 `AppState::poll_host_activity` 写入活动中心。
    pub fn poll(&mut self, ui: &mut AppUpdateUi, tx: &mut Tx) -> bool {
        let mut dirty = self.service.poll();

        if let Some(ticket) = self.pending_check.take() {
            match self.service.take_answer(ticket) {
                Some(Answer::Checked(_)) | Some(Answer::Installed(_)) => {}
                None => self.pending_check = Some(ticket),
            }
        }
        if let Some(ticket) = self.pending_install.take() {
            match self.service.take_answer(ticket) {
                Some(Answer::Installed(Ok(()))) => {}
                Some(Answer::Installed(Err(message))) => {
                    ui.status = AppUpdateStatus::Error(message);
                    dirty = true;
                }
                Some(Answer::Checked(_)) => {}
                None => self.pending_install = Some(ticket),
            }
        }

        // AppDock 没有未保存文档，更新器询问退出同意时直接批准，由它启动 `--apply-update` 助手。
        if let Some(attempt) = self.service.pending_quit_consent() {
            self.service.approve_quit(attempt);
            dirty = true;
        }

        let snapshot = self.service.snapshot().clone();
        if let Some(next) = map_snapshot(&snapshot)
            && next != ui.status
        {
            ui.status = next;
            if std::env::var_os("APPDOCK_UPDATE_DEBUG").is_some() {
                eprintln!("appdock-update: {}", ui.status_text());
            }
            dirty = true;
        }

        if self.service.take_handoff_quit() {
            tx.quit();
        }

        dirty
    }
}

fn map_snapshot(snapshot: &Snapshot) -> Option<AppUpdateStatus> {
    Some(match &snapshot.state {
        View::Starting => AppUpdateStatus::Checking,
        View::Disabled => AppUpdateStatus::Disabled,
        View::Idle => AppUpdateStatus::Idle,
        View::Checking => AppUpdateStatus::Checking,
        View::Downloading(version) => {
            let (downloaded, total, step) = snapshot
                .progress
                .map(|p| (p.downloaded, p.total, p.step.as_str()))
                .unwrap_or((0, 0, "downloading"));
            AppUpdateStatus::Downloading {
                version: version.clone(),
                downloaded,
                total,
                step,
            }
        }
        View::UpToDate => AppUpdateStatus::UpToDate,
        View::Installed(version) => AppUpdateStatus::Installed {
            version: version.clone(),
        },
        View::Ready(version) => AppUpdateStatus::Ready {
            version: version.clone(),
        },
        View::DownloadRequired(version) => AppUpdateStatus::DownloadRequired {
            version: version.clone(),
        },
        View::Installing(version) => AppUpdateStatus::Installing {
            version: version.clone(),
        },
        View::Error(message) => AppUpdateStatus::Error(message.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_banner_matches_rune_updater_contract() {
        let banner = format!("{APP_SLUG} {CURRENT_VERSION} ({BUILD_CHANNEL})");
        assert_eq!(banner, format!("appdock {} (stable)", CURRENT_VERSION));
    }

    #[test]
    fn embedded_public_key_is_32_bytes_hex() {
        assert_eq!(UPDATE_PUBLIC_KEY_HEX.len(), 64);
        assert_ne!(UPDATE_PUBLIC_KEY, [0u8; 32]);
    }

    #[test]
    fn only_stable_channel_uses_self_update() {
        use appdock_core::profile::Channel;
        assert!(self_update_supported_for(Channel::Stable));
        assert!(!self_update_supported_for(Channel::Dev));
    }

    #[test]
    fn status_text_reports_progress() {
        let ui = AppUpdateUi {
            status: AppUpdateStatus::Downloading {
                version: "0.2.0".into(),
                downloaded: 50,
                total: 100,
                step: "downloading",
            },
        };
        assert!(ui.status_text().contains("50%"));
        assert_eq!(ui.progress_fraction(), Some(0.5));
        assert!(ui.is_busy());
    }
}
