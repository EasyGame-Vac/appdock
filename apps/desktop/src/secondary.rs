use appdock_icons::secondary::{Guard, observe};
use appdock_ui::{AppState, components::console::surface::edge_view};
use rune::{SharedWindowSpec, Tx, WindowOptions};
use std::{
    cell::RefCell,
    io::{BufRead, Write},
    process::{ChildStdin, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

// A pipe is held only by the embedded console. EOF (including a crash) drops the guard.
pub fn guard() -> Result<(), String> {
    let mut lines = std::io::stdin().lock().lines();
    let line = lines
        .next()
        .ok_or("missing display")?
        .map_err(|e| e.to_string())?;
    let mut parts = line.split_whitespace();
    let pid = parts
        .next()
        .ok_or("missing process")?
        .parse::<u32>()
        .map_err(|e| e.to_string())?;
    let bounds = parts
        .map(str::parse::<i32>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?
        .try_into()
        .map_err(|_| "invalid display")?;
    drop(lines);
    let mut guard = Guard::start(bounds)?;
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let mut fill = false;
    let mut active = false;
    loop {
        let update = match receive.recv_timeout(Duration::from_millis(120)) {
            Ok(cmd) => {
                fill = match cmd.as_str() {
                    "fill" => true,
                    "compact" => false,
                    _ => return Err("invalid mode".into()),
                };
                true
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => false,
        };
        if !guard.attached(pid) {
            if active {
                return Ok(());
            }
            continue;
        }
        guard.apply(fill)?;
        if !active || update {
            println!("{} {}", u8::from(fill), guard.reserved());
        }
        active = true;
    }
}

struct Controller {
    scale: f32,
    input: ChildStdin,
    replies: mpsc::Receiver<String>,
    requested: Option<bool>,
    applied: Option<(bool, i32)>,
    next: f64,
    edge: bool,
    hide_after: f64,
}

impl Controller {
    fn start(bounds: [i32; 4], scale: f32) -> std::io::Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--secondary-guard")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().expect("piped guard input");
        let output = child.stdout.take().expect("piped guard output");
        let (send, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(output)
                .lines()
                .map_while(Result::ok)
            {
                if send.send(line).is_err() {
                    break;
                }
            }
            let _ = child.wait();
        });
        let [l, t, r, b] = bounds;
        writeln!(input, "{} {l} {t} {r} {b}", std::process::id())?;
        Ok(Self {
            scale,
            input,
            replies,
            requested: None,
            applied: None,
            next: 0.0,
            edge: false,
            hide_after: 0.0,
        })
    }
    fn tick(
        &mut self,
        s: &mut AppState,
        now: f64,
        tx: &mut Tx,
        bounds: [i32; 4],
    ) -> Result<bool, String> {
        let scale = self.scale;
        let fill = s.prefs.secondary_fill;
        if self.requested != Some(fill) {
            writeln!(self.input, "{}", if fill { "fill" } else { "compact" })
                .map_err(|e| e.to_string())?;
            self.requested = Some(fill);
            self.next = 0.0;
        }
        if now < self.next {
            return Ok(false);
        }
        self.next = now + 0.12;
        tx.wake_after(Duration::from_millis(125));
        loop {
            match self.replies.try_recv() {
                Ok(line) => {
                    let Some((mode, height)) = line.split_once(' ') else {
                        return Err(line);
                    };
                    if !matches!(mode, "0" | "1") {
                        return Err(line);
                    }
                    self.applied = Some((
                        mode == "1",
                        height.parse::<i32>().map_err(|_| "工作区返回异常")?,
                    ));
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => return Err("副屏任务栏守护进程已退出".into()),
            }
        }
        let Some((active, reserved)) = self.applied else {
            return Ok(false);
        };
        let (maximized, fullscreen, point) = observe(bounds);
        let held = s.console.desktop_session.edge_pressed;
        let session = &mut s.console.desktop_session;
        let height = if maximized && !active {
            reserved as f32 / scale
        } else {
            0.0
        };
        let changed = height != session.compact_height;
        session.compact_height = height;
        let [l, _, r, b] = bounds;
        let width = ((420.0 * scale) as i32).min(r - l);
        let x = l + (r - l - width) / 2;
        let h = (68.0 * scale) as i32;
        let hit = edge_hit([x, b, width, h], point, self.edge);
        let menu = session
            .dock_menu
            .as_ref()
            .is_some_and(|m| m.owner == "secondary-edge");
        let reveal = active
            && !fullscreen
            && edge_visible(
                self.edge,
                (maximized || menu) && hit,
                held,
                menu,
                now,
                &mut self.hide_after,
            );
        if !reveal && menu {
            session.dock_menu = None;
        }
        if reveal != self.edge {
            self.edge = reveal;
            if let Some(handle) = &session.edge_dock {
                if reveal { handle.show() } else { handle.hide() }
            } else if reveal {
                let mut options = WindowOptions::default()
                    .windows(|w| w.no_activate(true).tool_window(true).skip_taskbar(true));
                options.borderless = true;
                options.resizable = false;
                options.always_on_top = true;
                options.min_size = Some((0.0, 0.0));
                options.position = Some((x, b - h));
                options.physical_size = Some((width as u32, h as u32));
                let spec = SharedWindowSpec::new(
                    "secondary-edge",
                    "AppDock Dock",
                    (420.0, 68.0),
                    edge_view,
                )
                .options(options)
                .open_inactive()
                .on_open_failed(|s, e, _| s.secondary_error(e.into()))
                .on_close(|s, _| {
                    s.console.desktop_session.edge_dock = None;
                    if s.console.desktop_session.edge_pressed {
                        s.console_dock_drag_end(true);
                    }
                    s.console.desktop_session.edge_pressed = false;
                    if s.console
                        .desktop_session
                        .dock_menu
                        .as_ref()
                        .is_some_and(|m| m.owner == "secondary-edge")
                    {
                        s.console.desktop_session.dock_menu = None;
                    }
                });
                session.edge_dock = Some(tx.open_shared_window(spec));
            }
        }
        Ok(changed)
    }
}

fn edge_visible(shown: bool, hit: bool, held: bool, menu: bool, now: f64, until: &mut f64) -> bool {
    if hit || (shown && held) {
        *until = now + 0.40;
    }
    hit || (shown && (held || menu || now < *until))
}

#[test]
fn dock_edge_waits_for_release_and_menu_close() {
    let mut until = 0.0;
    assert!(!edge_visible(false, false, true, false, 0.0, &mut until));
    assert!(edge_visible(false, true, false, false, 0.0, &mut until));
    assert!(edge_visible(true, false, true, false, 2.0, &mut until));
    assert!(edge_visible(true, false, false, false, 2.2, &mut until));
    assert!(edge_visible(true, false, false, true, 5.0, &mut until));
    assert!(!edge_visible(true, false, false, false, 5.1, &mut until));
}

fn edge_hit([x, b, width, h]: [i32; 4], point: Option<(i32, i32)>, shown: bool) -> bool {
    let depth = if shown { h + 6 } else { 3 };
    point.is_some_and(|(px, py)| (x..x + width).contains(&px) && (b - depth..b).contains(&py))
}

#[test]
fn dock_edge_requires_bottom_center_then_tracks_the_panel() {
    let area = [-1170, 1080, 420, 68];
    assert!(!edge_hit(area, Some((0, 1079)), false));
    assert!(!edge_hit(area, Some((-960, 1030)), false));
    assert!(edge_hit(area, Some((-960, 1079)), false));
    assert!(edge_hit(area, Some((-960, 1030)), true));
    assert!(!edge_hit(area, Some((-960, 999)), true));
    assert!(!edge_hit(area, None, true));
}

thread_local! {static CONTROLLER:RefCell<Option<Result<Controller,()>>>=const { RefCell::new(None) };}
pub fn poll(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let Some(&((x, y), (w, h))) = super::EMBEDDED_SCREEN.get() else {
        return false;
    };
    let bounds = [x, y, x + w as i32, y + h as i32];
    CONTROLLER.with_borrow_mut(|state| {
        if state.is_none() {
            let Some(screen) = rune::displays()
                .into_iter()
                .find(|d| !d.primary && d.position == (x, y))
            else {
                return false;
            };
            *state = Some(
                Controller::start(bounds, screen.scale as f32)
                    .map_err(|e| s.secondary_error(e.to_string())),
            );
        }
        let Some(Ok(controller)) = state else {
            return false;
        };
        match controller.tick(s, now, tx, bounds) {
            Ok(changed) => changed,
            Err(reason) => {
                *state = Some(Err(()));
                s.console.desktop_session.compact_height = 0.0;
                if let Some(handle) = s.console.desktop_session.edge_dock.take() {
                    handle.close();
                }
                s.secondary_error(reason);
                true
            }
        }
    })
}
