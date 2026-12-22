//! 系统媒体控制（SMTC）桥接状态：后台线程在 `appdock-media` 中轮询，
//! 这里缓存最新快照与封面解码后的 Rune 纹理，界面只读缓存。

use std::sync::Arc;

use appdock_media::{MediaBridge, MediaCommand, MediaSnapshot};
use rune::Pixels;

pub struct MediaSessionState {
    bridge: Option<MediaBridge>,
    snapshot: MediaSnapshot,
    thumbnail_bytes: Option<Arc<[u8]>>,
    thumbnail_pixels: Option<Pixels>,
}

impl Default for MediaSessionState {
    fn default() -> Self {
        Self {
            bridge: None,
            snapshot: MediaSnapshot::default(),
            thumbnail_bytes: None,
            thumbnail_pixels: None,
        }
    }
}

impl MediaSessionState {
    pub fn started(&self) -> bool {
        self.bridge.is_some()
    }

    pub fn snapshot(&self) -> &MediaSnapshot {
        &self.snapshot
    }

    pub fn thumbnail_pixels(&self) -> Option<&Pixels> {
        self.thumbnail_pixels.as_ref()
    }

    fn ensure_started(&mut self) {
        if self.bridge.is_some() {
            return;
        }
        let bridge = MediaBridge::start();
        self.snapshot = bridge.snapshot();
        self.bridge = Some(bridge);
    }

    /// 读取后台线程最新快照并更新封面缓存；返回界面是否需要重绘。
    pub fn poll(&mut self) -> bool {
        self.ensure_started();
        let Some(bridge) = self.bridge.as_ref() else {
            return false;
        };
        let next = bridge.snapshot();
        let changed = next.differs(&self.snapshot);
        if changed {
            self.snapshot = next;
            self.sync_thumbnail();
        }
        changed
    }

    fn sync_thumbnail(&mut self) {
        let wanted = self.snapshot.thumbnail.clone();
        let same = match (&self.thumbnail_bytes, &wanted) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.thumbnail_pixels = wanted
            .as_deref()
            .and_then(|bytes| decode_thumbnail(bytes));
        self.thumbnail_bytes = wanted;
    }

    pub fn send(&mut self, command: MediaCommand) {
        self.ensure_started();
        if let Some(bridge) = self.bridge.as_ref() {
            bridge.send(command);
        }
    }
}

fn decode_thumbnail(bytes: &[u8]) -> Option<Pixels> {
    const SIZE: u32 = 160;
    let rgba = rune::raster_rgba_cover(bytes, SIZE, rune::ImageLimits::new()).ok()?;
    Some(Pixels::from_rgba(SIZE, SIZE, rgba))
}
