//! Presentation host of the shared console. Window/Explorer ownership stays session-only,
//! while the selected host and preview visibility are persisted in settings.ini.
use crate::{AppState, Page, WindowMode};
use rune::Tx;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Host {
    #[default]
    Application,
    Floating,
    WorkArea,
}

impl Host {
    pub fn label(self) -> &'static str {
        match self {
            Self::Application => "应用窗口",
            Self::Floating => "桌面小窗",
            Self::WorkArea => "铺满工作区",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Application => "application",
            Self::Floating => "floating",
            Self::WorkArea => "workarea",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "application" | "window" | "app" => Some(Self::Application),
            "floating" | "small" => Some(Self::Floating),
            "workarea" | "work_area" | "fill" => Some(Self::WorkArea),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct DesktopSession {
    pub(crate) picker_window: Option<rune::WindowHandle>,
    pub(crate) focus_picker: bool,
    pub running_ids: Vec<String>,
    pub(crate) next_window_scan: f64,
    pub compact_height: f32,
    pub edge_dock: Option<rune::WindowHandle>,
    pub edge_pressed: bool,
    pub surfaces: crate::components::console::surface::Surfaces,
    host: Host,
    original_maximized: bool,
    pub hide_dock: bool,
    pub hide_assistant: bool,
}

impl DesktopSession {
    pub fn host(&self) -> Host {
        self.host
    }

    pub fn active(&self) -> bool {
        self.host != Host::Application
    }

    pub fn show_dock(&self) -> bool {
        !self.active() || !self.hide_dock
    }

    pub fn window_mode(&self, preference: WindowMode) -> WindowMode {
        if self.active() {
            WindowMode::DesktopBottom
        } else {
            preference
        }
    }

    // Keep the initial restore target across any number of preview-to-preview switches.
    fn switch(&mut self, next: Host, maximized: bool) -> bool {
        if self.host == next {
            return false;
        }
        if !self.active() {
            self.original_maximized = maximized;
        }
        self.host = next;
        let target = match next {
            Host::Application => self.original_maximized,
            Host::Floating => false,
            Host::WorkArea => true,
        };
        target != maximized
    }
}

impl AppState {
    pub fn secondary_error(&mut self, reason: String) {
        let _ = self.notify(
            crate::Notice::error(
                crate::ActivitySource::host("副屏底部栏"),
                "副屏底部栏切换失败",
                "请查看活动中心",
                reason,
            )
            .key("secondary-dock"),
        );
    }

    /// Mirror persisted preview visibility into the runtime session.
    pub fn sync_preview_preferences(&mut self) {
        self.console.desktop_session.hide_dock = !self.prefs.preview_show_dock;
        self.console.desktop_session.hide_assistant = !self.prefs.preview_show_assistant;
    }

    pub fn set_preview_show_dock(&mut self, show: bool) {
        if self
            .update_prefs(|prefs| prefs.preview_show_dock = show)
            .is_ok()
        {
            self.console.desktop_session.hide_dock = !show;
        }
    }

    pub fn set_preview_show_assistant(&mut self, show: bool) {
        if self
            .update_prefs(|prefs| prefs.preview_show_assistant = show)
            .is_ok()
        {
            self.console.desktop_session.hide_assistant = !show;
        }
    }

    fn apply_host(&mut self, next: Host, tx: &mut Tx) {
        if self
            .console
            .desktop_session
            .switch(next, tx.window_maximized())
        {
            tx.toggle_maximized();
        }
        if next == Host::Application {
            self.close_all_overlays();
        } else {
            self.go_page(Page::Console);
        }
    }

    pub fn switch_host(&mut self, next: Host, tx: &mut Tx) {
        if self.console.desktop_session.host() == next || self.big_picture {
            return;
        }
        if self
            .update_prefs(|prefs| prefs.desktop_host = next)
            .is_err()
        {
            return;
        }
        self.apply_host(next, tx);
    }

    /// Restore the persisted presentation host once after the window exists.
    pub fn restore_persisted_host(&mut self, tx: &mut Tx) -> bool {
        if self.embedded_desktop || self.big_picture {
            return false;
        }
        let target = self.prefs.desktop_host;
        if target == Host::Application || self.console.desktop_session.host() == target {
            return false;
        }
        self.apply_host(target, tx);
        true
    }

    #[cfg(test)]
    pub(crate) fn switch_host_without_save(&mut self, next: Host) {
        if self.console.desktop_session.host() == next {
            return;
        }
        let _ = self.console.desktop_session.switch(next, false);
        if next == Host::Application {
            self.close_all_overlays();
        } else {
            self.go_page(Page::Console);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_original_window_across_both_previews() {
        for initial in [false, true] {
            for preference in WindowMode::ALL {
                let mut session = DesktopSession::default();
                let mut maximized = initial;
                for host in [Host::WorkArea, Host::Floating, Host::WorkArea] {
                    maximized ^= session.switch(host, maximized);
                    assert_eq!(maximized, host == Host::WorkArea);
                    assert!(!session.switch(host, maximized));
                    assert_eq!(session.window_mode(preference), WindowMode::DesktopBottom);
                }
                maximized ^= session.switch(Host::Application, maximized);
                assert_eq!(maximized, initial);
                assert_eq!(session.window_mode(preference), preference);
            }
        }
    }

    #[test]
    fn persisted_host_keys_and_startup_restore() {
        for host in [Host::Application, Host::Floating, Host::WorkArea] {
            assert_eq!(Host::from_key(host.key()), Some(host));
        }
        assert_eq!(Host::from_key("unknown"), None);
        let mut s = AppState::default();
        s.prefs.desktop_host = Host::WorkArea;
        let mut tx = Tx::default();
        assert!(s.restore_persisted_host(&mut tx));
        assert_eq!(s.console.desktop_session.host(), Host::WorkArea);
        assert!(!s.restore_persisted_host(&mut tx));
    }

    #[test]
    fn preview_options_never_hide_application_dock() {
        let mut session = DesktopSession {
            hide_dock: true,
            ..Default::default()
        };
        assert!(session.show_dock());
        session.switch(Host::Floating, false);
        assert!(!session.show_dock());
        session.switch(Host::Application, false);
        assert!(session.show_dock());
    }
}
