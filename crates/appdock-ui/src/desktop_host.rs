//! Session-only presentation of the shared console. Never change Explorer or saved window preferences.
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
}

#[derive(Default)]
pub struct DesktopSession {
    pub compact_height: f32,
    pub edge_dock: Option<rune::WindowHandle>,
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

    pub fn set_secondary_fill(&mut self, fill: bool) {
        let previous = self.prefs.secondary_fill;
        self.prefs.secondary_fill = fill;
        if let Err(reason) = self.prefs.save() {
            self.prefs.secondary_fill = previous;
            self.secondary_error(reason.to_string());
        }
    }

    pub fn switch_host(&mut self, next: Host, tx: &mut Tx) {
        if self.console.desktop_session.host() == next || self.big_picture {
            return;
        }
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
