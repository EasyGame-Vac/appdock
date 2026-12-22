//! Windows 系统媒体控制（SMTC）桥接：
//! 只读取当前系统媒体会话的曲目信息、播放状态、进度与封面，并发送播放控制指令；
//! 不抓取音频流、不依赖任何音乐平台的私有接口。

#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaPlaybackState {
    Playing,
    Paused,
    Stopped,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaCommand {
    TogglePlayPause,
    Next,
    Previous,
}

#[derive(Clone, Debug)]
pub struct MediaSnapshot {
    /// 当前平台是否支持 SMTC 桥接。
    pub supported: bool,
    /// 后台线程是否已经完成第一次会话查询。
    pub initialized: bool,
    pub has_session: bool,
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub state: MediaPlaybackState,
    pub can_toggle: bool,
    pub can_next: bool,
    pub can_prev: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    /// 系统媒体会话返回的封面原始字节（通常为 PNG/JPEG），由 UI 层解码缓存。
    pub thumbnail: Option<Arc<[u8]>>,
    pub error: Option<String>,
    /// 本次快照采样时刻，用于把 `position_secs` 外推到当前时刻。
    pub updated_at: Option<Instant>,
}

impl Default for MediaSnapshot {
    fn default() -> Self {
        Self {
            supported: cfg!(windows),
            initialized: !cfg!(windows),
            has_session: false,
            app_id: String::new(),
            app_name: String::new(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            state: MediaPlaybackState::Other,
            can_toggle: false,
            can_next: false,
            can_prev: false,
            position_secs: 0.0,
            duration_secs: 0.0,
            thumbnail: None,
            error: None,
            updated_at: None,
        }
    }
}

impl MediaSnapshot {
    /// 按当前时刻外推的播放进度（仅在播放中增加，且不超过总时长）。
    pub fn live_position_secs(&self) -> f64 {
        let mut pos = self.position_secs.max(0.0);
        if self.state == MediaPlaybackState::Playing
            && let Some(at) = self.updated_at
        {
            pos += at.elapsed().as_secs_f64();
        }
        if self.duration_secs > 0.0 {
            pos = pos.min(self.duration_secs);
        }
        pos
    }

    /// 是否需要让界面重绘（忽略纯采样时间戳变化；播放进度变化也会触发重绘）。
    pub fn differs(&self, other: &Self) -> bool {
        let thumb_changed = match (&self.thumbnail, &other.thumbnail) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        self.supported != other.supported
            || self.initialized != other.initialized
            || self.has_session != other.has_session
            || self.app_id != other.app_id
            || self.app_name != other.app_name
            || self.title != other.title
            || self.artist != other.artist
            || self.album != other.album
            || self.state != other.state
            || self.can_toggle != other.can_toggle
            || self.can_next != other.can_next
            || self.can_prev != other.can_prev
            || (self.duration_secs - other.duration_secs).abs() > 0.05
            || (self.position_secs - other.position_secs).abs() > 0.05
            || thumb_changed
            || self.error != other.error
    }
}

/// 后台 SMTC 会话桥接句柄：轮询状态并接收控制指令。
pub struct MediaBridge {
    snapshot: Arc<Mutex<MediaSnapshot>>,
    commands: Sender<MediaCommand>,
    stop: Arc<AtomicBool>,
}

impl MediaBridge {
    pub fn start() -> Self {
        let snapshot = Arc::new(Mutex::new(MediaSnapshot::default()));
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));

        #[cfg(windows)]
        {
            let snap = snapshot.clone();
            let stop_flag = stop.clone();
            let _ = thread::Builder::new()
                .name("appdock-media-smtc".into())
                .spawn(move || windows_worker(snap, rx, stop_flag));
        }
        #[cfg(not(windows))]
        {
            if let Ok(mut guard) = snapshot.lock() {
                guard.supported = false;
                guard.initialized = true;
            }
            let _ = rx;
        }

        Self {
            snapshot,
            commands: tx,
            stop,
        }
    }

    pub fn snapshot(&self) -> MediaSnapshot {
        self.snapshot
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn send(&self, command: MediaCommand) {
        let _ = self.commands.send(command);
    }
}

impl Drop for MediaBridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// 把系统返回的 SourceAppUserModelId 归一成用户可读的名称。
pub fn friendly_source_name(app_id: &str) -> String {
    let raw = app_id.trim();
    if raw.is_empty() {
        return "系统媒体".into();
    }
    let lower = raw.to_lowercase();
    if lower.contains("qqmusic") || raw.contains("QQ音乐") || lower.contains("tencent.qqmusic") {
        return "QQ音乐".into();
    }
    if lower.contains("qishui")
        || lower.contains("soda")
        || lower.contains("luna")
        || raw.contains("汽水")
    {
        return "汽水音乐".into();
    }
    if lower.contains("cloudmusic") || lower.contains("netease") {
        return "网易云音乐".into();
    }
    if lower.contains("kugou") {
        return "酷狗音乐".into();
    }
    if lower.contains("kuwo") {
        return "酷我音乐".into();
    }
    if lower.contains("spotify") {
        return "Spotify".into();
    }
    if lower.contains("douyin") {
        return "抖音".into();
    }
    raw.rsplit(['\\', '/'])
        .next()
        .unwrap_or(raw)
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .to_string()
}

#[cfg(windows)]
fn windows_worker(
    snapshot: Arc<Mutex<MediaSnapshot>>,
    rx: Receiver<MediaCommand>,
    stop: Arc<AtomicBool>,
) {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    };
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    // WinRT 会话管理器在 MTA 线程上工作最稳定；失败（例如线程已初始化）不阻断后续调用。
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

    let mut manager: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
    let mut pending: Vec<MediaCommand> = Vec::new();
    let mut last_error: Option<String> = None;
    let mut last_session_app = String::new();
    let mut thumb_key = String::new();
    let mut thumb_cache: Option<Arc<[u8]>> = None;

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        while let Ok(cmd) = rx.try_recv() {
            pending.push(cmd);
        }

        if manager.is_none() {
            let result = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .and_then(|op| op.get());
            match result {
                Ok(m) => manager = Some(m),
                Err(e) => {
                    publish(
                        &snapshot,
                        MediaSnapshot {
                            supported: true,
                            initialized: true,
                            error: Some(format!("无法连接 Windows 系统媒体服务：{e}")),
                            ..MediaSnapshot::default()
                        },
                    );
                    if wait_or_stop(&rx, &stop, &mut pending, Duration::from_millis(1500)) {
                        break;
                    }
                    continue;
                }
            }
        }

        let mgr = manager.as_ref().expect("manager checked above");
        let session = mgr.GetCurrentSession().ok();

        // 先执行控制指令，再读取最新状态，避免界面下一帧仍显示旧状态。
        if !pending.is_empty() {
            if let Some(sess) = session.as_ref() {
                for cmd in pending.drain(..) {
                    let outcome = match cmd {
                        MediaCommand::TogglePlayPause => sess
                            .TryTogglePlayPauseAsync()
                            .and_then(|op| op.get()),
                        MediaCommand::Next => sess.TrySkipNextAsync().and_then(|op| op.get()),
                        MediaCommand::Previous => {
                            sess.TrySkipPreviousAsync().and_then(|op| op.get())
                        }
                    };
                    match outcome {
                        Ok(true) => last_error = None,
                        Ok(false) => {
                            last_error = Some("媒体客户端未接受该控制指令".into());
                        }
                        Err(e) => last_error = Some(format!("媒体控制失败：{e}")),
                    }
                }
            } else {
                pending.clear();
                last_error = Some("当前没有可控制的系统媒体会话".into());
            }
        }

        let now = Instant::now();
        let mut snap = MediaSnapshot {
            supported: true,
            initialized: true,
            ..MediaSnapshot::default()
        };

        if let Some(sess) = session.as_ref() {
            snap.has_session = true;
            let app_id = sess
                .SourceAppUserModelId()
                .map(|h| h.to_string())
                .unwrap_or_default();
            if app_id != last_session_app {
                last_session_app = app_id.clone();
                last_error = None;
                thumb_key.clear();
                thumb_cache = None;
            }
            snap.app_name = friendly_source_name(&app_id);
            snap.app_id = app_id;

            if let Ok(info) = sess.GetPlaybackInfo() {
                let status = info.PlaybackStatus().unwrap_or(PlaybackStatus::Closed);
                let mut play_enabled = false;
                let mut pause_enabled = false;
                if let Ok(controls) = info.Controls() {
                    play_enabled = controls.IsPlayEnabled().unwrap_or(false);
                    pause_enabled = controls.IsPauseEnabled().unwrap_or(false);
                    let toggle = controls.IsPlayPauseToggleEnabled().unwrap_or(true);
                    snap.can_toggle = toggle || play_enabled || pause_enabled;
                    snap.can_next = controls.IsNextEnabled().unwrap_or(false);
                    snap.can_prev = controls.IsPreviousEnabled().unwrap_or(false);
                }
                let status = if status == PlaybackStatus::Playing {
                    MediaPlaybackState::Playing
                } else if status == PlaybackStatus::Paused {
                    MediaPlaybackState::Paused
                } else if status == PlaybackStatus::Stopped || status == PlaybackStatus::Closed {
                    MediaPlaybackState::Stopped
                } else if pause_enabled && !play_enabled {
                    // 部分客户端（如 QQ 音乐）只上报 Opened/Changing，用可用控制按钮推断播放状态。
                    MediaPlaybackState::Playing
                } else if play_enabled && !pause_enabled {
                    MediaPlaybackState::Paused
                } else {
                    MediaPlaybackState::Other
                };
                snap.state = status;
            }

            if let Ok(timeline) = sess.GetTimelineProperties() {
                let start = time_span_secs(timeline.StartTime());
                let end = time_span_secs(timeline.EndTime());
                let pos = time_span_secs(timeline.Position());
                let duration = (end - start).max(0.0);
                if duration > 0.0 {
                    snap.duration_secs = duration;
                    snap.position_secs = (pos - start).clamp(0.0, duration);
                }
            }

            if let Ok(props) = sess.TryGetMediaPropertiesAsync().and_then(|op| op.get()) {
                snap.title = props.Title().map(|h| h.to_string()).unwrap_or_default();
                snap.artist = props.Artist().map(|h| h.to_string()).unwrap_or_default();
                snap.album = props
                    .AlbumTitle()
                    .map(|h| h.to_string())
                    .unwrap_or_default();
                let key = format!(
                    "{}|{}|{}|{}",
                    snap.app_id, snap.title, snap.artist, snap.album
                );
                if key != thumb_key {
                    thumb_key = key;
                    thumb_cache = None;
                    if let Ok(thumb) = props.Thumbnail() {
                        thumb_cache = read_stream_bytes(&thumb);
                    }
                }
                snap.thumbnail = thumb_cache.clone();
            }
        } else {
            last_session_app.clear();
            thumb_key.clear();
            thumb_cache = None;
        }

        snap.error = last_error.clone();
        snap.updated_at = Some(now);
        publish(&snapshot, snap);

        if wait_or_stop(&rx, &stop, &mut pending, Duration::from_millis(500)) {
            break;
        }
    }
}

#[cfg(windows)]
fn time_span_secs(span: windows::core::Result<windows::Foundation::TimeSpan>) -> f64 {
    span.map(|s| s.Duration as f64 / 10_000_000.0)
        .unwrap_or(0.0)
}

#[cfg(windows)]
fn read_stream_bytes(stream_ref: &windows::Storage::Streams::IRandomAccessStreamReference) -> Option<Arc<[u8]>> {
    use windows::Storage::Streams::DataReader;

    let stream = stream_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()? as usize;
    if size == 0 || size > 8 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()? as usize;
    if loaded == 0 || loaded > size {
        return None;
    }
    let mut bytes = vec![0u8; loaded];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes.into())
}

#[cfg(windows)]
fn publish(snapshot: &Arc<Mutex<MediaSnapshot>>, snap: MediaSnapshot) {
    if let Ok(mut guard) = snapshot.lock() {
        *guard = snap;
    }
}

#[cfg(windows)]
fn wait_or_stop(
    rx: &Receiver<MediaCommand>,
    stop: &Arc<AtomicBool>,
    pending: &mut Vec<MediaCommand>,
    timeout: Duration,
) -> bool {
    if stop.load(Ordering::Relaxed) {
        return true;
    }
    match rx.recv_timeout(timeout) {
        Ok(cmd) => pending.push(cmd),
        Err(mpsc::RecvTimeoutError::Timeout) => {}
        Err(mpsc::RecvTimeoutError::Disconnected) => return true,
    }
    stop.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_names() {
        assert_eq!(friendly_source_name("QQMusic.exe"), "QQ音乐");
        assert_eq!(friendly_source_name("C:\\Program Files\\Tencent\\QQMusic\\QQMusic.exe"), "QQ音乐");
        assert_eq!(friendly_source_name("com.ss.android.luna"), "汽水音乐");
        assert_eq!(friendly_source_name("com.squirrel.spotify.Spotify"), "Spotify");
        assert_eq!(friendly_source_name("SomePlayer.exe"), "SomePlayer");
        assert_eq!(friendly_source_name(""), "系统媒体");
    }

    #[test]
    fn live_position_extrapolates_only_while_playing() {
        let mut snap = MediaSnapshot {
            position_secs: 10.0,
            duration_secs: 100.0,
            state: MediaPlaybackState::Playing,
            updated_at: Some(Instant::now() - Duration::from_millis(500)),
            ..MediaSnapshot::default()
        };
        let pos = snap.live_position_secs();
        assert!((10.4..=10.7).contains(&pos), "unexpected live position {pos}");
        snap.state = MediaPlaybackState::Paused;
        assert_eq!(snap.live_position_secs(), 10.0);
    }
}
