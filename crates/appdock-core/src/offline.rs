//! 本地优先客户端状态机。该模块不访问网络，也不依赖 UI，便于所有本地功能复用。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityState { SignedOut, SignedIn, SessionExpired }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkState { Unknown, Online, Offline }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncState { Unavailable, Idle, Pending, Syncing, Conflict, Error }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalCapability {
    SoftwareManagement,
    DesktopEditing,
    LocalPlugins,
    LocalNotes,
    LocalAi,
    Wallpaper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncTelemetry {
    Enabled,
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientState {
    pub identity: IdentityState,
    pub network: NetworkState,
    pub sync: SyncState,
    pub sync_enabled: bool,
    pub account_id: Option<String>,
    pub last_sync_telemetry: Option<SyncTelemetry>,
}

impl Default for ClientState {
    fn default() -> Self {
        Self { identity: IdentityState::SignedOut, network: NetworkState::Unknown,
            sync: SyncState::Unavailable, sync_enabled: false, account_id: None, last_sync_telemetry: None }
    }
}

impl ClientState {
    pub fn local_available(&self, _: LocalCapability) -> bool { true }

    pub fn sign_in(&mut self, account_id: String) {
        assert!(!account_id.trim().is_empty(), "account id must not be empty");
        self.identity = IdentityState::SignedIn;
        self.account_id = Some(account_id);
        self.sync = if self.sync_enabled { SyncState::Pending } else { SyncState::Unavailable };
    }

    pub fn sign_out(&mut self) {
        self.identity = IdentityState::SignedOut;
        self.account_id = None;
        self.sync = SyncState::Unavailable;
        self.sync_enabled = false;
    }

    pub fn session_expired(&mut self) {
        self.identity = IdentityState::SessionExpired;
        self.account_id = None;
        self.sync = SyncState::Unavailable;
    }

    pub fn set_network(&mut self, network: NetworkState) { self.network = network; }

    pub fn set_sync_enabled(&mut self, enabled: bool) {
        self.sync_enabled = enabled;
        self.last_sync_telemetry = enabled.then_some(SyncTelemetry::Enabled);
        self.sync = if enabled && self.identity == IdentityState::SignedIn {
            SyncState::Pending
        } else { SyncState::Unavailable };
    }

    pub fn begin_sync(&mut self) -> bool {
        if self.identity == IdentityState::SignedIn && self.network == NetworkState::Online
            && self.sync_enabled && matches!(self.sync, SyncState::Idle | SyncState::Pending) {
            self.sync = SyncState::Syncing; true
        } else { false }
    }

    pub fn finish_sync(&mut self) { assert_eq!(self.sync, SyncState::Syncing); self.sync = SyncState::Idle; self.last_sync_telemetry = Some(SyncTelemetry::Completed); }
    pub fn sync_error(&mut self) { self.sync = SyncState::Error; self.last_sync_telemetry = Some(SyncTelemetry::Failed); }
    pub fn conflict(&mut self) { self.sync = SyncState::Conflict; }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_never_blocks_local_capabilities() {
        let mut state = ClientState::default();
        assert!(state.local_available(LocalCapability::DesktopEditing));
        assert!(!state.begin_sync());
    }
    #[test]
    fn sync_requires_all_preconditions() {
        let mut state = ClientState::default();
        state.sign_in("u".into()); state.set_sync_enabled(true);
        assert!(!state.begin_sync());
        state.set_network(NetworkState::Online);
        assert!(state.begin_sync());
    }
}
