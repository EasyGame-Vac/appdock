//! 本地遥测领域模型。队列只保存白名单事件，不包含桌面或软件清单。

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_QUEUE_EVENTS: usize = 1_000;
pub const BATCH_SIZE: usize = 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TelemetryEvent {
    pub event_type: String,
    pub occurred_at: String,
    pub properties: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetrySettings {
    pub enabled: bool,
    pub install_id: String,
}

impl TelemetrySettings {
    pub fn new(install_id: String) -> Self {
        assert!(!install_id.trim().is_empty(), "install id must not be empty");
        Self { enabled: true, install_id }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TelemetryQueue {
    events: VecDeque<TelemetryEvent>,
}

#[derive(Debug)]
pub enum TelemetryError { Io(String), Json(String), Http(String), Rejected(u16) }

impl std::fmt::Display for TelemetryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Io(e) => write!(f, "telemetry storage: {e}"), Self::Json(e) => write!(f, "telemetry data: {e}"), Self::Http(e) => write!(f, "telemetry http: {e}"), Self::Rejected(code) => write!(f, "telemetry rejected: HTTP {code}") }
    }
}

impl std::error::Error for TelemetryError {}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TelemetryStore {
    pub settings: TelemetrySettings,
    pub queue: TelemetryQueue,
    pub next_retry_unix: i64,
    pub retry_count: u32,
    pub installation_recorded: bool,
    #[serde(skip)] path: PathBuf,
}

#[derive(Serialize)] struct Upload<'a> { install_id: &'a str, client_version: &'a str, platform: &'a str, architecture: &'a str, events: &'a [TelemetryEvent] }

impl TelemetryStore {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self, TelemetryError> {
        let dir = data_dir.as_ref().join("telemetry");
        fs::create_dir_all(&dir).map_err(|e| TelemetryError::Io(e.to_string()))?;
        let path = dir.join("state.json");
        if let Ok(bytes) = fs::read(&path) {
            let mut store: Self = serde_json::from_slice(&bytes).map_err(|e| TelemetryError::Json(e.to_string()))?;
            store.path = path;
            return Ok(store);
        }
        let store = Self { settings: TelemetrySettings::new(Uuid::new_v4().to_string()), queue: TelemetryQueue::default(), next_retry_unix: 0, retry_count: 0, installation_recorded: false, path };
        store.save()?;
        Ok(store)
    }

    pub fn enqueue(&mut self, event: TelemetryEvent) -> Result<(), TelemetryError> {
        self.queue.push(event, &self.settings); self.save()
    }

    pub fn record_installation(&mut self, event: TelemetryEvent) -> Result<bool, TelemetryError> {
        if self.installation_recorded { return Ok(false); }
        self.installation_recorded = true;
        self.queue.push(event, &self.settings);
        self.save()?;
        Ok(true)
    }

    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), TelemetryError> {
        self.settings.enabled = enabled;
        if !enabled { self.queue.clear(); }
        self.save()
    }

    pub fn save(&self) -> Result<(), TelemetryError> {
        let temp = self.path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| TelemetryError::Json(e.to_string()))?;
        fs::write(&temp, bytes).map_err(|e| TelemetryError::Io(e.to_string()))?;
        fs::rename(temp, &self.path).map_err(|e| TelemetryError::Io(e.to_string()))
    }

    pub fn upload(&mut self, endpoint: &str, client_version: &str, platform: &str, architecture: &str, now_unix: i64) -> Result<bool, TelemetryError> {
        if !self.settings.enabled || self.queue.is_empty() || now_unix < self.next_retry_unix { return Ok(false); }
        let batch = self.queue.events.iter().take(BATCH_SIZE).cloned().collect::<Vec<_>>();
        let body = Upload { install_id: &self.settings.install_id, client_version, platform, architecture, events: &batch };
        let response = reqwest::blocking::Client::new().post(endpoint).json(&body).send();
        match response {
            Ok(response) if response.status().is_success() => {
                self.queue.events.drain(..batch.len()); self.retry_count = 0; self.next_retry_unix = 0; self.save()?; Ok(true)
            }
            Ok(response) => {
                let status = response.status().as_u16();
                self.retry_count = self.retry_count.saturating_add(1);
                let retry_after = response.headers().get(reqwest::header::RETRY_AFTER)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.parse::<i64>().ok())
                    .filter(|seconds| *seconds >= 0);
                self.next_retry_unix = now_unix + retry_after.unwrap_or_else(|| retry_delay(self.retry_count));
                self.save()?;
                if status == 400 || status == 413 { self.queue.events.drain(..batch.len()); self.save()?; }
                Err(TelemetryError::Rejected(status))
            }
            Err(error) => {
                self.retry_count = self.retry_count.saturating_add(1);
                self.next_retry_unix = now_unix + retry_delay(self.retry_count);
                self.save()?; Err(TelemetryError::Http(error.to_string()))
            }
        }
    }
}

fn retry_delay(attempt: u32) -> i64 { 2_i64.saturating_pow(attempt.min(8)).min(300) }

impl TelemetryQueue {
    pub fn push(&mut self, event: TelemetryEvent, settings: &TelemetrySettings) {
        if !settings.enabled { return; }
        if self.events.len() >= MAX_QUEUE_EVENTS { self.events.pop_front(); }
        self.events.push_back(event);
    }

    pub fn len(&self) -> usize { self.events.len() }
    pub fn is_empty(&self) -> bool { self.events.is_empty() }
    pub fn ready_for_batch(&self) -> bool { self.events.len() >= BATCH_SIZE }

    pub fn take_batch(&mut self, max: usize) -> Vec<TelemetryEvent> {
        let count = max.min(self.events.len());
        self.events.drain(..count).collect()
    }

    pub fn clear(&mut self) { self.events.clear(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event() -> TelemetryEvent { TelemetryEvent { event_type: "app.started".into(), occurred_at: "2026-12-25T00:00:00Z".into(), properties: serde_json::json!({"source":"shortcut"}) } }

    #[test]
    fn disabled_settings_do_not_collect() {
        let mut queue = TelemetryQueue::default();
        queue.push(event(), &TelemetrySettings { enabled: false, install_id: "i".into() });
        assert!(queue.is_empty());
    }

    #[test]
    fn queue_drops_oldest_above_limit() {
        let settings = TelemetrySettings::new("i".into());
        let mut queue = TelemetryQueue::default();
        for _ in 0..=MAX_QUEUE_EVENTS { queue.push(event(), &settings); }
        assert_eq!(queue.len(), MAX_QUEUE_EVENTS);
    }
}
