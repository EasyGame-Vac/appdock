use crate::{ActivitySource, AppState, Notice};
use rune::{El, Tx};

impl AppState {
    pub fn bar_error(&mut self, reason: String) {
        let _ = self.notify(
            Notice::error(
                ActivitySource::host("底部栏"),
                "底部栏操作失败",
                reason.clone(),
                reason,
            )
            .key("dock-action"),
        );
    }

    pub fn poll_bar_windows(&mut self, now: f64) -> bool {
        let session = &mut self.console.desktop_session;
        if !self.prefs.dock_running || !self.prefs.watch_running {
            return !std::mem::take(&mut session.running_ids).is_empty();
        }
        if now < session.next_window_scan {
            return false;
        }
        session.next_window_scan = now + 1.0;
        #[cfg(windows)]
        {
            let pids: Vec<_> = self.dock.running.values().flatten().copied().collect();
            let windows = appdock_icons::dock_windows::list(&pids);
            let ids: Vec<_> = self
                .dock
                .items
                .iter()
                .filter(|app| {
                    self.dock
                        .running
                        .get(&app.id)
                        .is_some_and(|pids| windows.iter().any(|w| pids.contains(&w.pid)))
                })
                .map(|a| a.id.clone())
                .collect();
            if session.running_ids != ids {
                session.running_ids = ids;
                return true;
            }
        }
        false
    }

    #[cfg(windows)]
    pub(crate) fn app_windows(&self, id:&str)->Vec<appdock_icons::dock_windows::Window> {
        use appdock_icons::dock_windows::{Target, for_app};
        let app=self.dock.app(id).expect("validated application icon");
        let target=match &app.launch {
            _ if app.edge_browser()=>Target::Edge,
            Some(appdock_core::Launch::Exe{path,args}) if args.trim().is_empty()=>Target::Executable(path),
            Some(appdock_core::Launch::ShellApp{app_id})=>Target::Shell(app_id),
            _=>Target::Processes,
        };
        for_app(target,self.dock.running.get(id).map(Vec::as_slice).unwrap_or_default())
    }

    pub(crate) fn activate_icon(&mut self, id: &str) {
        if self.dock.app(id).is_none() {
            self.bar_error("软件已不在应用库中".into());
            return;
        }
        #[cfg(windows)]
        if let Some(w) = self.app_windows(id).first() {
            if let Err(e) = w.activate() {
                self.bar_error(e);
            }
            return;
        }
        if !self.dock.app(id).is_some_and(|a| a.can_launch()) {
            self.bar_error("应用没有可用的启动入口".into());
        } else if self.dock.launching.is_some()
            || self.dock.is_uninstalling(id)
            || self.dock.is_app_upgrading(id)
        {
            self.bar_error("应用正在启动或维护，请稍后重试".into());
        } else {
            self.dock.open_from_icon(id);
        }
    }

    pub(crate) fn dock_drop_back(&mut self, point: [f32; 2]) -> bool {
        let Some(d) = self.console.dock_drag.as_ref() else {
            return false;
        };
        if !d.desktop || !d.active || !self.prefs.dock_reorder {
            return false;
        }
        let id = d.app_id.clone();
        let layout = self.console.layout();
        let m = &layout.metrics;
        if point[0] < layout.grid_x
            || point[1] < layout.grid_y
            || point[0] >= layout.grid_x + m.grid_w
            || point[1] >= layout.grid_y + m.grid_h
        {
            return false;
        }
        let (col, row) = crate::console::desired_slot_for(
            m,
            layout.grid_x,
            layout.grid_y,
            1,
            1,
            point[0] - m.cell / 2.0,
            point[1] - m.cell / 2.0,
        );
        let slot = crate::console::GridSlot {
            page: self.console.page,
            col,
            row,
        };
        self.console_dock_drag_end(true);
        if !layout.slot_fits(slot, 1, 1, None)
            || !self.console.is_pinned(&id)
            || self.console.app_on_desktop(&id)
        {
            self.bar_error("该位置无法放置，请拖到桌面空格".into());
            return true;
        }
        let old = (
            self.console.pinned_apps.clone(),
            self.console.items.clone(),
            self.console.slots.clone(),
        );
        self.console.toggle_pin(&id);
        self.console.restore_app(&id);
        let (item, _) = self
            .console
            .app_item_status(&id)
            .expect("restored dock app");
        self.console.slots.insert(item, slot);
        if let Err(e) = self.console.save_config() {
            (
                self.console.pinned_apps,
                self.console.items,
                self.console.slots,
            ) = old;
            self.bar_error(e);
        }
        true
    }
}

pub(crate) fn bind(button: El, id: &str, pitch: f32, desktop: bool, pinned: bool) -> El {
    let launch = id.to_owned();
    let drag = launch.clone();
    let button = crate::components::console::app_icon::attach_menu(
        button.click_slop(6.0).on_press(move |s: &mut AppState, _: &mut Tx| {
            if s.console.dock_drag_suppress.take().as_deref() == Some(&launch) {
                return;
            }
            s.app_icon_press(&launch, None);
        }),
        id,
    );
    if !pinned {
        return button.on_drag(|s: &mut AppState, d: &mut rune::Drag, tx: &mut Tx| {
            if tx.window_key() == Some("secondary-edge") {
                s.console.desktop_session.edge_pressed = !matches!(d.phase, rune::Phase::Up);
            }
        });
    }
    button.on_drag(
        move |s: &mut AppState, d: &mut rune::Drag, tx: &mut Tx| match d.phase {
            rune::Phase::Down => {
                if tx.window_key() == Some("secondary-edge") {
                    s.console.desktop_session.edge_pressed = true;
                }
                s.console_dock_drag_begin(drag.clone(), d.window_point(), pitch, desktop);
            }
            rune::Phase::Move => s.console_dock_drag_update(d.window_point()),
            rune::Phase::Up => {
                s.console.desktop_session.edge_pressed = false;
                if !d.cancelled() {
                    s.console_dock_drag_update(d.window_point());
                    if s.dock_drop_back(d.window_point()) {
                        return;
                    }
                }
                s.console_dock_drag_end(d.cancelled());
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    fn fake() -> AppState {
        let mut s = AppState::default();
        s.dock.toasts.clear();
        s.dock.items.clear();
        s.console.pinned_apps = vec!["a".into(), "b".into(), "c".into()];
        s.prefs.dock_reorder = true;
        for id in ["a", "b", "c"] {
            s.dock.items.push(appdock_core::AppItem::new_base(
                id.into(),
                id.into(),
                appdock_core::AppSource::Registry,
            ));
        }
        s
    }
    #[test]
    fn dock_menu_selects_live_windows_only() {
        let mut s = fake();
        s.dock.running.insert("a".into(), vec![0]);
        s.console_launch_app("a");
        assert_eq!(s.dock.toasts.len(), 1);
        assert!(s.dock.launching.is_none());
        assert!(s.console.app_menu.is_none());
    }

    #[test]
    fn dock_menu_is_scoped_to_the_window_that_opened_it() {
        let mut s = fake();
        s.open_icon_menu("b",[80.,120.,0.,0.],Some("desktop-surface-1-0"));
        assert_eq!(s.console.app_menu.as_ref().unwrap().owner.as_deref(),Some("desktop-surface-1-0"));
        s.open_icon_menu("b",[90.,120.,0.,0.],Some("main"));
        assert!(s.console.app_menu.as_ref().unwrap().owner.is_none());
        s.close_all_overlays();
        assert!(s.console.app_menu.is_none());
    }

    #[test]
    fn dock_reorder_preference_and_click_threshold() {
        let mut s = fake();
        s.prefs.dock_reorder = false;
        s.console_dock_drag_begin("a".into(), [10., 10.], 40., false);
        s.console_dock_drag_update([15., 10.]);
        assert!(!s.console.dock_drag.as_ref().unwrap().active);
        s.console_dock_drag_update([120., 10.]);
        s.console_dock_drag_end(false);
        assert_eq!(s.console.pinned_apps, ["a", "b", "c"]);
        assert_eq!(s.console.dock_drag_suppress.as_deref(), Some("a"));
    }

    #[test]
    fn dock_drag_slow_movement_and_cancel() {
        let mut s = fake();
        for pitch in [32., 54., 76.] {
            s.console_dock_drag_begin("a".into(), [17., 20.], pitch, false);
            for x in 1..=pitch as usize {
                s.console_dock_drag_update([17. + x as f32, 20.]);
            }
            assert_eq!(
                s.console.dock_drag.as_ref().unwrap().preview,
                ["b", "a", "c"]
            );
            s.console_dock_drag_end(true);
            assert_eq!(s.console.pinned_apps, ["a", "b", "c"]);
        }
    }

    #[test]
    fn dock_edge_and_compact_hit_test() {
        for (width, height) in [(420., 68.), (1600., 40.)] {
            let mut s = fake();
            s.console.dock_drag_suppress = Some("marker".into());
            let mut rt = Runtime::new(
                s,
                crate::components::console::surface::edge_view,
                (width, height),
                Env::new(true, 1.0),
            );
            rt.set_window_key(Some("secondary-edge"));
            rt.frame(0.0);
            rt.frame(0.02);
            let center = |key: &str| {
                let r = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect;
                (r[0] + r[2] / 2., r[1] + r[3] / 2.)
            };
            let (x, y) = center("surface-icon-a");
            let (end, _) = center("surface-icon-c");
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.frame(0.016);
            assert_eq!(rt.state.console.dock_drag.as_ref().unwrap().app_id, "a");
            rt.pointer_move(end, y);
            rt.frame(0.016);
            assert_eq!(
                rt.state.console.dock_drag.as_ref().unwrap().preview,
                ["b", "c", "a"]
            );
            rt.pointer_move(x, y);
            rt.frame(0.016);
            rt.pointer_up(x, y);
            rt.frame(0.016);
            assert!(rt.state.console.dock_drag.is_none());
            assert_eq!(rt.state.console.pinned_apps, ["a", "b", "c"]);
            let before = rt.state.dock.toasts.len();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.016);
            assert!(
                rt.state.dock.toasts.len() > before,
                "a synthetic app without a launch target should report an error"
            );
        }
    }
}
