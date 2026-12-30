//! AppDock 自更新：通过 Rune 的 [`rune_update`] 检查 GitHub Releases 上经 Ed25519 签名的
//! `latest.json`，后台下载并校验更新包，退出后在 `--apply-update` 助手中换包并重启。

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rune::{Tx, Waker};
use rune_update::config::UpdaterConfig;
use rune_update::machine::View;
use rune_update::model::BuildChannel;
use rune_update::service::{Answer, Snapshot, Ticket, UpdaterService};
use rune_update::store::{FileUpdateStore, UpdateStore};
use rune_update::transport::{HttpRequest, HttpResponse, Transport, TransportError, UreqTransport};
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
                format!("新版本 v{version} 自动下载失败，可重试或前往下载页")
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

/// 请求头阶段失败时的重试等待间隔（第一次失败后等待 2s、5s、10s 再重试）。
const REQUEST_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
];
/// 下载流中断后的续传等待间隔（按连续失败次数循环使用）。
const STREAM_RETRY_DELAYS: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(6),
    Duration::from_secs(10),
];
/// 单次下载流最多允许的续传尝试次数（有实际字节进展后会重置退避间隔）。
const STREAM_RETRY_BUDGET: u32 = 8;
/// 只有大于该大小的响应才落盘保存 `.part` 断点文件，避免把 `latest.json` 等小响应缓存起来。
const CACHE_MIN_BYTES: u64 = 1024 * 1024;

/// 包裹 Rune 自带传输的容错层：请求失败自动重试，下载流中断用 HTTP Range 续传，
/// 大文件把已下载字节保存为 `.part`，下次启动/重试时从断点继续；最终仍由更新引擎
/// 做完整个文件的 SHA-256 与签名校验。
struct ResilientTransport {
    inner: Arc<dyn Transport>,
    cache_dir: PathBuf,
    request_delays: Vec<Duration>,
    stream_delays: Vec<Duration>,
    stream_budget: u32,
    cache_min_bytes: u64,
}

impl ResilientTransport {
    fn new(inner: Arc<dyn Transport>) -> Self {
        let cache_dir = local_data_dir().join("update-downloads");
        // 清理超过 7 天的旧版本断点文件，避免版本切换后永久残留。
        if let Ok(entries) = std::fs::read_dir(&cache_dir) {
            let now = std::time::SystemTime::now();
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("part") {
                    continue;
                }
                let stale = entry
                    .metadata()
                    .ok()
                    .and_then(|meta| meta.modified().ok())
                    .and_then(|modified| now.duration_since(modified).ok())
                    .is_some_and(|age| age > Duration::from_secs(7 * 24 * 60 * 60));
                if stale {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        Self {
            inner,
            cache_dir,
            request_delays: REQUEST_RETRY_DELAYS.to_vec(),
            stream_delays: STREAM_RETRY_DELAYS.to_vec(),
            stream_budget: STREAM_RETRY_BUDGET,
            cache_min_bytes: CACHE_MIN_BYTES,
        }
    }

    #[cfg(test)]
    fn with_options(
        inner: Arc<dyn Transport>,
        cache_dir: PathBuf,
        request_delays: Vec<Duration>,
        stream_delays: Vec<Duration>,
        stream_budget: u32,
        cache_min_bytes: u64,
    ) -> Self {
        Self {
            inner,
            cache_dir,
            request_delays,
            stream_delays,
            stream_budget,
            cache_min_bytes,
        }
    }

    fn cache_path(&self, url: &str) -> PathBuf {
        self.cache_dir.join(format!("{:016x}.part", fnv1a64(url)))
    }

    fn get_header_with_retry(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut attempt = 0usize;
        loop {
            match self.inner.get(req) {
                Ok(resp) => return Ok(resp),
                Err(error)
                    if is_transient_transport_error(&error)
                        && attempt < self.request_delays.len() =>
                {
                    let delay = self.request_delays[attempt];
                    if !delay.is_zero() {
                        std::thread::sleep(delay);
                    }
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn open_cache_fresh(&self, path: &Path) -> io::Result<File> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
    }

    fn open_cache_append(&self, path: &Path) -> io::Result<File> {
        OpenOptions::new().append(true).open(path)
    }

    /// 已有 `.part` 断点时尝试带 Range 续传；`Ok(None)` 表示断点不可用/服务端不支持，
    /// 由调用方清掉旧断点重下；`Err` 会保留断点，等待下次重试继续。
    fn try_resume_cached(
        &self,
        req: &HttpRequest,
        cache_path: &Path,
        existing: u64,
    ) -> Result<Option<HttpResponse>, TransportError> {
        let mut range_req = req.clone();
        range_req
            .headers
            .retain(|(name, _)| !name.eq_ignore_ascii_case("range"));
        range_req
            .headers
            .push(("Range".to_owned(), format!("bytes={existing}-")));
        let resp = self.get_header_with_retry(&range_req)?;
        match resp.status {
            206 => {
                let Some((start, end, total)) = resp
                    .header("content-range")
                    .and_then(parse_content_range)
                else {
                    return Ok(None);
                };
                if start != existing || end < start || end >= total {
                    return Ok(None);
                }
                let Ok(prefix) = File::open(cache_path) else {
                    return Ok(None);
                };
                if prefix.metadata().ok().map(|meta| meta.len()) != Some(existing) {
                    return Ok(None);
                }
                let Ok(cache) = self.open_cache_append(cache_path) else {
                    return Ok(None);
                };
                let body = ResumableBody {
                    inner: Arc::clone(&self.inner),
                    request: req.clone(),
                    network: Some(resp.body),
                    prefix: Some(prefix),
                    cache: Some(cache),
                    cache_path: Some(cache_path.to_path_buf()),
                    total: Some(total),
                    emitted: 0,
                    retry_delays: Arc::new(self.stream_delays.clone()),
                    retry_delay_index: 0,
                    retry_budget: self.stream_budget,
                    done: false,
                };
                Ok(Some(HttpResponse {
                    status: 200,
                    headers: resp.headers,
                    body: Box::new(body),
                }))
            }
            200 => {
                // 服务端不支持 Range，只能清掉旧断点按完整响应重新下载。
                let total = content_length(&resp);
                if let Ok(cache) = self.open_cache_fresh(cache_path) {
                    Ok(Some(self.cached_response(
                        req,
                        resp,
                        total,
                        cache_path.to_path_buf(),
                        cache,
                    )))
                } else {
                    Ok(Some(self.plain_response(req, resp, total)))
                }
            }
            _ => Ok(None),
        }
    }

    fn cached_response(
        &self,
        req: &HttpRequest,
        resp: HttpResponse,
        total: Option<u64>,
        cache_path: PathBuf,
        cache: File,
    ) -> HttpResponse {
        let body = ResumableBody {
            inner: Arc::clone(&self.inner),
            request: req.clone(),
            network: Some(resp.body),
            prefix: None,
            cache: Some(cache),
            cache_path: Some(cache_path),
            total,
            emitted: 0,
            retry_delays: Arc::new(self.stream_delays.clone()),
            retry_delay_index: 0,
            retry_budget: self.stream_budget,
            done: false,
        };
        HttpResponse {
            status: resp.status,
            headers: resp.headers,
            body: Box::new(body),
        }
    }

    fn plain_response(
        &self,
        req: &HttpRequest,
        resp: HttpResponse,
        total: Option<u64>,
    ) -> HttpResponse {
        let body = ResumableBody {
            inner: Arc::clone(&self.inner),
            request: req.clone(),
            network: Some(resp.body),
            prefix: None,
            cache: None,
            cache_path: None,
            total,
            emitted: 0,
            retry_delays: Arc::new(self.stream_delays.clone()),
            retry_delay_index: 0,
            retry_budget: self.stream_budget,
            done: false,
        };
        HttpResponse {
            status: resp.status,
            headers: resp.headers,
            body: Box::new(body),
        }
    }
}

impl Transport for ResilientTransport {
    fn get(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let cache_path = self.cache_path(&req.url);
        let existing = std::fs::metadata(&cache_path)
            .ok()
            .filter(|meta| meta.is_file())
            .map(|meta| meta.len())
            .unwrap_or(0);
        if existing > 0 {
            match self.try_resume_cached(req, &cache_path, existing)? {
                Some(resp) => return Ok(resp),
                None => {
                    let _ = std::fs::remove_file(&cache_path);
                }
            }
        }

        let resp = self.get_header_with_retry(req)?;
        let total = content_length(&resp);
        if resp.status == 200 && total.is_some_and(|size| size >= self.cache_min_bytes) {
            if let Ok(cache) = self.open_cache_fresh(&cache_path) {
                return Ok(self.cached_response(
                    req,
                    resp,
                    total,
                    cache_path.clone(),
                    cache,
                ));
            }
        }
        Ok(self.plain_response(req, resp, total))
    }
}

/// 可续传的响应体：先输出本地 `.part` 已保存的前缀，再读取网络并实时追加到缓存文件；
/// 网络断开/提前 EOF 时用 Range 从当前已输出偏移继续，不影响外层按序哈希校验。
struct ResumableBody {
    inner: Arc<dyn Transport>,
    request: HttpRequest,
    network: Option<Box<dyn Read + Send>>,
    prefix: Option<File>,
    cache: Option<File>,
    cache_path: Option<PathBuf>,
    total: Option<u64>,
    emitted: u64,
    retry_delays: Arc<Vec<Duration>>,
    retry_delay_index: usize,
    retry_budget: u32,
    done: bool,
}

impl ResumableBody {
    fn finish_cleanup(&mut self) {
        self.done = true;
        self.network = None;
        self.prefix = None;
        self.cache = None;
        if let Some(path) = self.cache_path.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    fn reconnect(&mut self, mut last_error: io::Error) -> io::Result<()> {
        if self.retry_budget == 0 {
            return Err(last_error);
        }
        if let Some(cache) = self.cache.as_mut() {
            let _ = cache.flush();
        }
        let offset = self.emitted;
        let mut range_req = self.request.clone();
        range_req
            .headers
            .retain(|(name, _)| !name.eq_ignore_ascii_case("range"));
        range_req
            .headers
            .push(("Range".to_owned(), format!("bytes={offset}-")));

        loop {
            if self.retry_budget == 0 {
                return Err(last_error);
            }
            let delay = if self.retry_delays.is_empty() {
                Duration::ZERO
            } else {
                self.retry_delays[self.retry_delay_index % self.retry_delays.len()]
            };
            self.retry_delay_index += 1;
            self.retry_budget -= 1;
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }

            let resp = match self.inner.get(&range_req) {
                Ok(resp) => resp,
                Err(error) if is_transient_transport_error(&error) => {
                    last_error = io::Error::new(io::ErrorKind::Other, error.to_string());
                    continue;
                }
                Err(error) => {
                    return Err(io::Error::new(io::ErrorKind::Other, error.to_string()));
                }
            };
            match resp.status {
                206 => {
                    let Some((start, end, total)) = resp
                        .header("content-range")
                        .and_then(parse_content_range)
                    else {
                        last_error = io::Error::new(
                            io::ErrorKind::InvalidData,
                            "invalid Content-Range on resumed download",
                        );
                        continue;
                    };
                    if start != offset || end < start || end >= total {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!(
                                "resumed download range mismatch: requested {offset}, got {start}-{end}/{total}"
                            ),
                        ));
                    }
                    if let Some(expected) = self.total
                        && expected != total
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!(
                                "resumed download size changed: expected {expected}, got {total}"
                            ),
                        ));
                    }
                    self.total = Some(total);
                    self.network = Some(resp.body);
                    return Ok(());
                }
                200 => {
                    // 服务端忽略 Range 返回整包：丢弃已经输出过的前缀字节后继续。
                    let total = content_length(&resp);
                    let mut body = resp.body;
                    if offset > 0
                        && let Err(error) = discard_bytes(&mut body, offset)
                    {
                        last_error = error;
                        continue;
                    }
                    if self.total.is_none() {
                        self.total = total;
                    }
                    self.network = Some(body);
                    return Ok(());
                }
                status if (500..=599).contains(&status) => {
                    last_error = io::Error::new(
                        io::ErrorKind::Other,
                        format!("update download HTTP status {status}"),
                    );
                    continue;
                }
                status => {
                    return Err(io::Error::new(
                        io::ErrorKind::Other,
                        format!("update download HTTP status {status}"),
                    ));
                }
            }
        }
    }
}

impl Read for ResumableBody {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.done {
            return Ok(0);
        }
        loop {
            if let Some(prefix) = self.prefix.as_mut() {
                match prefix.read(buf) {
                    Ok(0) => self.prefix = None,
                    Ok(n) => {
                        self.emitted += n as u64;
                        return Ok(n);
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error),
                }
            }
            let Some(network) = self.network.as_mut() else {
                self.finish_cleanup();
                return Ok(0);
            };
            match network.read(buf) {
                Ok(0) => {
                    let Some(total) = self.total else {
                        self.finish_cleanup();
                        return Ok(0);
                    };
                    if self.emitted < total {
                        let error = io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            format!(
                                "update download ended at {} of {} bytes",
                                self.emitted, total
                            ),
                        );
                        self.reconnect(error)?;
                        continue;
                    }
                    self.finish_cleanup();
                    return Ok(0);
                }
                Ok(n) => {
                    if let Some(cache) = self.cache.as_mut() {
                        cache.write_all(&buf[..n]).map_err(|error| {
                            io::Error::new(
                                io::ErrorKind::Other,
                                format!("saving update download progress: {error}"),
                            )
                        })?;
                    }
                    self.emitted += n as u64;
                    self.retry_delay_index = 0;
                    return Ok(n);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    self.reconnect(io::Error::new(
                        io::ErrorKind::Other,
                        format!("update download interrupted: {error}"),
                    ))?;
                }
            }
        }
    }
}

impl Drop for ResumableBody {
    fn drop(&mut self) {
        let complete = self.total.is_some_and(|total| self.emitted >= total);
        if !self.done && self.cache_path.is_some() && complete {
            self.finish_cleanup();
        }
    }
}

fn is_transient_transport_error(error: &TransportError) -> bool {
    matches!(
        error,
        TransportError::Network(_) | TransportError::Tls(_) | TransportError::Io(_)
    )
}

fn content_length(resp: &HttpResponse) -> Option<u64> {
    resp.header("content-length")?.trim().parse::<u64>().ok()
}

/// 解析 `Content-Range: bytes start-end/total`；`total` 为 `*` 时返回 `None`。
fn parse_content_range(value: &str) -> Option<(u64, u64, u64)> {
    let rest = value.trim().strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let start = start.trim().parse::<u64>().ok()?;
    let end = end.trim().parse::<u64>().ok()?;
    let total = total.trim().parse::<u64>().ok()?;
    (end >= start && total > end).then_some((start, end, total))
}

fn discard_bytes<R: Read>(reader: &mut R, mut remaining: u64) -> io::Result<()> {
    let mut buf = [0u8; 64 * 1024];
    while remaining > 0 {
        let want = remaining.min(buf.len() as u64) as usize;
        match reader.read(&mut buf[..want]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "download response ended before resuming offset",
                ));
            }
            Ok(n) => remaining -= n as u64,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn fnv1a64(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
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
    let transport: Arc<dyn Transport> =
        Arc::new(ResilientTransport::new(Arc::new(UreqTransport::new())));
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

    struct RecordingTransport {
        calls: std::sync::Mutex<Vec<(String, Vec<(String, String)>)>>,
        reply: Box<
            dyn Fn(&HttpRequest) -> Result<HttpResponse, TransportError> + Send + Sync,
        >,
    }

    impl Transport for RecordingTransport {
        fn get(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
            self.calls
                .lock()
                .unwrap()
                .push((req.url.clone(), req.headers.clone()));
            (self.reply)(req)
        }
    }

    fn temp_cache_dir(label: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "appdock-update-transport-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    struct TruncatedBody {
        bytes: Vec<u8>,
        sent: usize,
        fail_at: usize,
    }

    impl Read for TruncatedBody {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.sent >= self.fail_at {
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    "EOF inside TLS record",
                ));
            }
            let remaining = (self.fail_at - self.sent).min(self.bytes.len() - self.sent);
            if remaining == 0 {
                return Ok(0);
            }
            let n = remaining.min(buf.len());
            buf[..n].copy_from_slice(&self.bytes[self.sent..self.sent + n]);
            self.sent += n;
            Ok(n)
        }
    }

    #[test]
    fn transport_retries_transient_header_failures() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_for_reply = Arc::clone(&calls);
        let fake = Arc::new(RecordingTransport {
            calls: std::sync::Mutex::new(Vec::new()),
            reply: Box::new(move |_| {
                let attempt = calls_for_reply.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if attempt < 2 {
                    Err(TransportError::Network("connection reset".into()))
                } else {
                    Ok(HttpResponse {
                        status: 200,
                        headers: vec![("content-length".into(), "2".into())],
                        body: Box::new(io::Cursor::new(b"ok".to_vec())),
                    })
                }
            }),
        });
        let dir = temp_cache_dir("retry");
        let transport = ResilientTransport::with_options(
            fake,
            dir.clone(),
            vec![Duration::ZERO, Duration::ZERO, Duration::ZERO],
            vec![Duration::ZERO],
            2,
            1 << 20,
        );
        let req = HttpRequest {
            url: "https://example.test/latest.json".into(),
            headers: vec![("User-Agent".into(), "AppDock/test".into())],
            timeout: None,
        };
        let resp = transport.get(&req).expect("retry should eventually succeed");
        assert_eq!(resp.status, 200);
        let mut body_reader = resp.body;
        let mut body_text = String::new();
        body_reader.read_to_string(&mut body_text).unwrap();
        assert_eq!(body_text, "ok");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[test]
    fn transport_resumes_interrupted_stream_with_range() {
        let fake = Arc::new(RecordingTransport {
            calls: std::sync::Mutex::new(Vec::new()),
            reply: Box::new(move |req| {
                let range = header_value(&req.headers, "range").map(str::to_owned);
                match range {
                    None => Ok(HttpResponse {
                        status: 200,
                        headers: vec![("content-length".into(), "10".into())],
                        body: Box::new(TruncatedBody {
                            bytes: b"0123456789".to_vec(),
                            sent: 0,
                            fail_at: 4,
                        }),
                    }),
                    Some(range) => {
                        assert_eq!(range, "bytes=4-");
                        Ok(HttpResponse {
                            status: 206,
                            headers: vec![
                                ("content-length".into(), "6".into()),
                                ("content-range".into(), "bytes 4-9/10".into()),
                            ],
                            body: Box::new(io::Cursor::new(b"456789".to_vec())),
                        })
                    }
                }
            }),
        });
        let dir = temp_cache_dir("range");
        let transport = ResilientTransport::with_options(
            Arc::clone(&fake) as Arc<dyn Transport>,
            dir,
            Vec::new(),
            vec![Duration::ZERO, Duration::ZERO],
            4,
            1 << 20,
        );
        let req = HttpRequest {
            url: "https://example.test/payload.zip".into(),
            headers: vec![],
            timeout: None,
        };
        let resp = transport.get(&req).expect("initial response");
        let mut body_reader = resp.body;
        let mut out = String::new();
        body_reader.read_to_string(&mut out).unwrap();
        assert_eq!(out, "0123456789");
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(header_value(&calls[1].1, "range"), Some("bytes=4-"));
    }

    #[test]
    fn transport_persists_partial_download_and_resumes_next_launch() {
        let dir = temp_cache_dir("partial");
        let payload = b"abcdefgh";
        let first = Arc::new(RecordingTransport {
            calls: std::sync::Mutex::new(Vec::new()),
            reply: Box::new(|_| {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![("content-length".into(), "8".into())],
                    body: Box::new(io::Cursor::new(payload.to_vec())),
                })
            }),
        });
        let t1 = ResilientTransport::with_options(
            first,
            dir.clone(),
            Vec::new(),
            vec![Duration::ZERO],
            2,
            4,
        );
        let req = HttpRequest {
            url: "https://example.test/big.bin".into(),
            headers: vec![],
            timeout: None,
        };
        let resp = t1.get(&req).expect("first launch response");
        let mut body = resp.body;
        let mut prefix = [0u8; 3];
        body.read_exact(&mut prefix).unwrap();
        drop(body);
        let parts: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(parts.len(), 1, "partial file should be kept");
        assert_eq!(parts[0].metadata().unwrap().len(), 3);

        let second_calls = Arc::new(std::sync::Mutex::new(Vec::<(String, Vec<(String, String)>)>::new()));
        let calls_clone = Arc::clone(&second_calls);
        let second = Arc::new(RecordingTransport {
            calls: std::sync::Mutex::new(Vec::new()),
            reply: Box::new(move |req| {
                calls_clone.lock().unwrap().push((req.url.clone(), req.headers.clone()));
                let range = header_value(&req.headers, "range").expect("resume request carries Range");
                assert_eq!(range, "bytes=3-");
                Ok(HttpResponse {
                    status: 206,
                    headers: vec![
                        ("content-length".into(), "5".into()),
                        ("content-range".into(), "bytes 3-7/8".into()),
                    ],
                    body: Box::new(io::Cursor::new(b"defgh".to_vec())),
                })
            }),
        });
        let t2 = ResilientTransport::with_options(
            second,
            dir.clone(),
            Vec::new(),
            vec![Duration::ZERO],
            2,
            4,
        );
        let resp = t2.get(&req).expect("resume from persisted partial");
        let mut reader = resp.body;
        let mut out = String::new();
        reader.read_to_string(&mut out).unwrap();
        assert_eq!(out, "abcdefgh");
        assert_eq!(second_calls.lock().unwrap().len(), 1);
        let remaining = std::fs::read_dir(&dir).unwrap().flatten().count();
        assert_eq!(remaining, 0, "completed partial file should be removed");
        let _ = std::fs::remove_dir_all(&dir);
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
