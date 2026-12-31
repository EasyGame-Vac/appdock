//! Presentation host of the shared console. Window/Explorer ownership stays session-only,
//! while the selected host, target display and preview visibility are persisted in settings.ini.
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
    /// Content frame of the normal application window before entering a preview host.
    restore_frame: Option<[f32; 4]>,
    /// Whether the normal application window was maximized before entering a preview host.
    restore_maximized: bool,
    /// Defer OS maximize by a couple of polls after an explicit frame move so Windows
    /// maximizes on the display the window was just moved to.
    pending_maximize_frames: u8,
    /// 切到「铺满工作区」后延迟重设的位置与层级目标（等任务栏/窗口重绘稳定后兜底一次）。
    pending_workarea: Option<[i32; 4]>,
    pending_workarea_frames: u8,
    /// 当前铺满工作区的目标矩形；用于启动/恢复/外部几何变化后持续校准。
    active_work_area: Option<[i32; 4]>,
    next_workarea_check: f64,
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

    pub fn window_mode(&self) -> WindowMode {
        if self.active() {
            WindowMode::DesktopBottom
        } else {
            WindowMode::Normal
        }
    }
}

/// Compute the content frame for a preview host in Rune's top-down logical desktop points.
/// `work` and `scale` come from the target display / current window.
fn frame_for_host(
    work: ((i32, i32), (u32, u32)),
    scale: f32,
    host: Host,
    restore: Option<[f32; 4]>,
    fallback_size: (f32, f32),
) -> Option<[f32; 4]> {
    if host == Host::Application {
        return None;
    }
    let ((x, y), (w, h)) = work;
    if w == 0 || h == 0 {
        return None;
    }
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let (lx, ly) = (x as f32 / scale, y as f32 / scale);
    let (lw, lh) = (w as f32 / scale, h as f32 / scale);
    match host {
        Host::Application => None,
        Host::WorkArea => Some([lx, ly, lw, lh]),
        Host::Floating => {
            let (base_w, base_h) = restore
                .map(|f| (f[2], f[3]))
                .unwrap_or(fallback_size);
            let (base_w, base_h) = if base_w <= 1.0 || base_h <= 1.0 {
                (1280.0, 800.0)
            } else {
                (base_w, base_h)
            };
            let width = base_w.clamp(320.0_f32.min(lw), lw);
            let height = base_h.clamp(240.0_f32.min(lh), lh);
            Some([
                lx + (lw - width) * 0.5,
                ly + (lh - height) * 0.5,
                width,
                height,
            ])
        }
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

    /// Display selected for desktop preview; falls back to the primary display if missing.
    pub fn target_display(&self) -> Option<rune::Display> {
        let displays = rune::displays();
        if let Some(position) = self.prefs.desktop_display
            && let Some(display) = displays.iter().find(|d| d.position == position)
        {
            return Some(display.clone());
        }
        displays
            .iter()
            .find(|d| d.primary)
            .or_else(|| displays.first())
            .cloned()
    }

    pub fn set_desktop_display(&mut self, position: (i32, i32), tx: &mut Tx) {
        if self
            .update_prefs(|prefs| prefs.desktop_display = Some(position))
            .is_err()
        {
            return;
        }
        if !self.big_picture && self.console.desktop_session.active() {
            let host = self.console.desktop_session.host();
            self.place_for_host(host, tx, false);
        }
    }

    /// Place the main window for `host` on the selected display's usable work area.
    fn place_for_host(&mut self, next: Host, tx: &mut Tx, capture_restore: bool) -> bool {
        if next == Host::Application {
            let restore = self.console.desktop_session.restore_frame.take();
            let restore_maximized = self.console.desktop_session.restore_maximized;
            self.console.desktop_session.restore_maximized = false;
            self.console.desktop_session.pending_maximize_frames = 0;
            self.console.desktop_session.pending_workarea = None;
            self.console.desktop_session.pending_workarea_frames = 0;
            self.console.desktop_session.active_work_area = None;
            self.console.desktop_session.next_workarea_check = 0.0;
            let _ = appdock_icons::restore_main_window_style();
            self.console.desktop_session.host = Host::Application;
            if let Some(frame) = restore {
                tx.set_window_frame(frame);
                if restore_maximized {
                    self.console.desktop_session.pending_maximize_frames = 2;
                }
            }
            self.close_all_overlays();
            return true;
        }
        if !appdock_icons::main_window_ready() {
            return false;
        }
        let Some(display) = self.target_display() else {
            let _ = self.notify(
                crate::Notice::error(
                    crate::ActivitySource::host("桌面预览"),
                    "无法切换显示方式",
                    "未检测到可用显示器",
                    "未检测到可用显示器，请检查显示连接后重试",
                )
                .key("desktop-host-display"),
            );
            return false;
        };
        if capture_restore && self.console.desktop_session.host == Host::Application {
            self.console.desktop_session.restore_frame = appdock_icons::main_window_frame();
            self.console.desktop_session.restore_maximized = tx.window_maximized();
        }
        let work = display.work_area();
        self.console.desktop_session.pending_workarea = None;
        self.console.desktop_session.pending_workarea_frames = 0;
        if next == Host::WorkArea {
            let ((wx, wy), (ww, wh)) = work;
            if ww == 0 || wh == 0 {
                let _ = self.notify(
                    crate::Notice::error(
                        crate::ActivitySource::host("桌面预览"),
                        "无法切换显示方式",
                        "目标显示器的可用工作区为空",
                        "目标显示器的可用工作区为空",
                    )
                    .key("desktop-host-display"),
                );
                return false;
            }
            let rect = [wx, wy, ww as i32, wh as i32];
            if let Err(reason) = appdock_icons::set_main_window_work_area(rect) {
                let _ = self.notify(
                    crate::Notice::error(
                        crate::ActivitySource::host("桌面预览"),
                        "无法切换显示方式",
                        "无法将窗口铺满目标工作区",
                        reason,
                    )
                    .key("desktop-host-display"),
                );
                return false;
            }
            self.console.desktop_session.host = next;
            self.console.desktop_session.pending_maximize_frames = 0;
            self.console.desktop_session.active_work_area = Some(rect);
            self.console.desktop_session.next_workarea_check = 0.0;
            // 延迟几帧再重设一次位置/层级，避免切换瞬间任务栏透明重绘或层级错位。
            self.console.desktop_session.pending_workarea = Some(rect);
            self.console.desktop_session.pending_workarea_frames = 3;
            self.go_page(Page::Console);
            return true;
        }
        let _ = appdock_icons::restore_main_window_style();
        let scale = appdock_icons::main_window_scale().unwrap_or(display.scale as f32);
        let restore = self.console.desktop_session.restore_frame;
        let observed = self.console.observed_window.get();
        let fallback_size = (observed[0], observed[1]);
        let frame = frame_for_host(work, scale, next, restore, fallback_size);
        let Some(frame) = frame else {
            let _ = self.notify(
                crate::Notice::error(
                    crate::ActivitySource::host("桌面预览"),
                    "无法切换显示方式",
                    "目标显示器的可用工作区为空",
                    "目标显示器的可用工作区为空",
                )
                .key("desktop-host-display"),
            );
            return false;
        };
        self.console.desktop_session.host = next;
        self.console.desktop_session.active_work_area = None;
        self.console.desktop_session.next_workarea_check = 0.0;
        tx.set_window_frame(frame);
        self.go_page(Page::Console);
        true
    }

    /// Complete a deferred OS maximize and reassert the work-area frame/z-order after it lands.
    pub fn poll_desktop_host(&mut self, tx: &mut Tx, now: f64) -> bool {
        let session = &mut self.console.desktop_session;
        let mut changed = false;
        if session.pending_maximize_frames > 0 {
            session.pending_maximize_frames -= 1;
            if session.pending_maximize_frames == 0 && !tx.window_maximized() {
                tx.toggle_maximized();
                changed = true;
            } else {
                tx.wake_after(std::time::Duration::from_millis(16));
                changed = true;
            }
        }
        if session.pending_workarea_frames > 0 {
            session.pending_workarea_frames -= 1;
            if session.pending_workarea_frames == 0 {
                if session.host == Host::WorkArea
                    && let Some(rect) = session.pending_workarea.take()
                {
                    let _ = appdock_icons::reassert_main_window_work_area(rect);
                    changed = true;
                }
            } else {
                tx.wake_after(std::time::Duration::from_millis(16));
                changed = true;
            }
        }
        if session.host == Host::WorkArea
            && !self.big_picture
            && !self.embedded_desktop
            && let Some(rect) = session.active_work_area
        {
            if now >= session.next_workarea_check {
                session.next_workarea_check = now + 0.25;
                match appdock_icons::enforce_main_window_work_area(rect) {
                    Ok(true) => changed = true,
                    Ok(false) => {}
                    Err(_) => {}
                }
            }
            tx.wake_after(std::time::Duration::from_millis(200));
        }
        changed
    }

    pub fn switch_host(&mut self, next: Host, tx: &mut Tx) {
        if self.console.desktop_session.host() == next || self.big_picture {
            return;
        }
        let previous = self.prefs.desktop_host;
        if self
            .update_prefs(|prefs| prefs.desktop_host = next)
            .is_err()
        {
            return;
        }
        if !self.place_for_host(next, tx, true) {
            self.prefs.desktop_host = previous;
        }
    }

    /// Restore the persisted presentation host once the window and displays are ready.
    /// Returns `true` when the persisted host is already satisfied or was applied; `false`
    /// means the caller should retry on a later frame.
    pub fn restore_persisted_host(&mut self, tx: &mut Tx) -> bool {
        if self.embedded_desktop || self.big_picture {
            return false;
        }
        let target = self.prefs.desktop_host;
        if target == Host::Application || self.console.desktop_session.host() == target {
            return true;
        }
        self.place_for_host(target, tx, true)
    }

    #[cfg(test)]
    pub(crate) fn switch_host_without_save(&mut self, next: Host) {
        if self.console.desktop_session.host() == next {
            return;
        }
        self.console.desktop_session.host = next;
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
    fn preview_frames_use_exact_work_area_and_center_floating() {
        let work = ((1920, 0), (1920, 1032));
        let restore = Some([100.0, 100.0, 1200.0, 800.0]);
        assert_eq!(
            frame_for_host(work, 1.0, Host::WorkArea, restore, (1440.0, 900.0)),
            Some([1920.0, 0.0, 1920.0, 1032.0])
        );
        let floating = frame_for_host(work, 1.0, Host::Floating, restore, (1440.0, 900.0))
            .expect("floating frame");
        assert_eq!(floating, [2280.0, 116.0, 1200.0, 800.0]);
        assert_eq!(
            frame_for_host(work, 1.0, Host::Application, restore, (1440.0, 900.0)),
            None
        );
        assert_eq!(
            frame_for_host(((0, 0), (1920, 1032)), 1.5, Host::WorkArea, restore, (1.0, 1.0)),
            Some([0.0, 0.0, 1280.0, 688.0])
        );
    }

    #[test]
    fn persisted_host_keys_roundtrip() {
        for host in [Host::Application, Host::Floating, Host::WorkArea] {
            assert_eq!(Host::from_key(host.key()), Some(host));
        }
        assert_eq!(Host::from_key("unknown"), None);
    }

    #[test]
    fn preview_options_never_hide_application_dock() {
        let mut session = DesktopSession {
            hide_dock: true,
            ..Default::default()
        };
        assert!(session.show_dock());
        session.host = Host::Floating;
        assert!(!session.show_dock());
        session.host = Host::Application;
        assert!(session.show_dock());
    }
}
