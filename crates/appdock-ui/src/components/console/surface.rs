//! Secondary, non-editing desktop. Only its page and folder selection are local.
use crate::console::{DeskItemKind, dock_layout};
use crate::i18n::text;
use crate::theme::{self, T_SMALL, foreground, overlay, panel_bg};
use crate::{ActivitySource, AppState, Notice};
use rune::{
    Cursor, Cx, El, SharedWindowSpec, SurfaceFit, Tx, WindowHandle, WindowOptions, el, row, spacer,
};

#[derive(Default)]
pub struct Surfaces(std::collections::BTreeMap<String, Surface>);

struct Surface {
    next_check: f64,
    failures: u8,
    handle: WindowHandle,
    screen: Screen,
    placement: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    navigation: Navigation,
}

#[derive(Default)]
struct Navigation {
    page: usize,
    folder: Option<u64>,
    wheel: crate::ConsolePageWheelState,
}

#[derive(PartialEq)]
struct Screen {
    id: Option<rune::DisplayId>,
    area: ((i32, i32), (u32, u32)),
    scale: f64,
}

impl Screen {
    fn from_display(d: &rune::Display) -> Self {
        Self {
            id: d.id.clone(),
            area: d.work_area(),
            scale: d.scale,
        }
    }
}

fn screen_key((x, y): (i32, i32)) -> String {
    format!("desktop-surface-{x}-{y}")
}

impl Surfaces {
    pub fn contains(&self, position: (i32, i32)) -> bool {
        self.0.contains_key(&screen_key(position))
    }

    pub fn close_all(&self) {
        for surface in self.0.values() {
            surface.handle.close();
        }
    }

    pub fn close_changed(&self) {
        if self.0.is_empty() {
            return;
        }
        let displays = rune::displays();
        for (key, surface) in &self.0 {
            if !displays.iter().any(|d| {
                screen_key(d.position) == *key && Screen::from_display(d) == surface.screen
            }) {
                surface.handle.close();
            }
        }
    }
}

fn current<'a>(s: &'a mut AppState, tx: &Tx) -> &'a mut Surface {
    s.console
        .desktop_session
        .surfaces
        .0
        .get_mut(tx.window_key().expect("desktop window key"))
        .expect("registered desktop surface")
}

impl Navigation {
    fn page_by(&mut self, delta: isize, count: usize) {
        let last = count.saturating_sub(1);
        self.page = self.page.min(last).saturating_add_signed(delta).min(last);
        self.folder = None;
    }
}

fn failed(s: &mut AppState, reason: &str) {
    let _ = s.notify(
        Notice::error(
            ActivitySource::host("独立桌面"),
            "独立桌面不可用",
            "独立桌面不可用，详情见活动中心",
            reason.to_owned(),
        )
        .key("desktop-surface"),
    );
}

#[cfg(windows)]
fn lower(handle: &WindowHandle) -> Result<(), String> {
    handle.with_raw_handle(|raw| match raw.as_raw() {
        rune::raw_window_handle::RawWindowHandle::Win32(win) => {
            appdock_icons::place_desktop_surface(win.hwnd.get())
        }
        _ => Err("无法取得 Windows 窗口句柄".into()),
    })?
}

#[cfg(not(windows))]
fn lower(_: &WindowHandle) -> Result<(), String> {
    Err("独立桌面仅支持 Windows".into())
}

fn maintain(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let surface = current(s, tx);
    if now < surface.next_check {
        tx.wake_after(std::time::Duration::from_secs_f64(surface.next_check - now));
        return false;
    }
    #[cfg(windows)]
    let result = surface
        .handle
        .with_raw_handle(|raw| match raw.as_raw() {
            rune::raw_window_handle::RawWindowHandle::Win32(win) => {
                appdock_icons::maintain_surface(win.hwnd.get())
            }
            _ => Err("无法取得 Windows 窗口句柄".into()),
        })
        .and_then(|result| result);
    #[cfg(not(windows))]
    let result: Result<(), String> = Err("独立桌面仅支持 Windows".into());
    // Explorer can disappear briefly while restarting. Never show or restore a hidden window.
    match result {
        Ok(()) => surface.failures = 0,
        Err(reason) => {
            surface.failures += 1;
            if surface.failures >= 6 {
                failed(
                    s,
                    &format!("桌面层级连续校验失败，已请求关闭窗口：{reason}"),
                );
                tx.close_window();
                return true;
            }
        }
    }
    surface.next_check = now + 2.0;
    tx.wake_after(std::time::Duration::from_secs(2));
    false
}

pub fn toggle(s: &mut AppState, tx: &mut Tx, id: Option<rune::DisplayId>, position: (i32, i32)) {
    let key = screen_key(position);
    if let Some(surface) = s.console.desktop_session.surfaces.0.get(&key) {
        surface.handle.close();
        return;
    }
    let Some(display) = rune::displays()
        .into_iter()
        .find(|d| d.id == id && d.position == position)
    else {
        failed(s, "显示器已断开或位置发生变化，请重新选择");
        return;
    };
    let screen = Screen::from_display(&display);
    let (origin, size) = screen.area;
    if size.0 == 0 || size.1 == 0 {
        failed(s, "显示器工作区为空");
        return;
    }
    let mut options = WindowOptions::default()
        .windows(|w| w.tool_window(true).skip_taskbar(true).no_activate(true));
    options.borderless = true;
    options.resizable = false;
    options.position = Some(origin);
    options.physical_size = Some(size);
    options.min_size = Some((0.0, 0.0));
    let (send, receive) = std::sync::mpsc::channel();
    let spec = SharedWindowSpec::new(key.clone(), "AppDock Desktop", (1024.0, 768.0), view)
        .options(options)
        .open_inactive()
        .on_created(move |handle| {
            let _ = send.send(lower(&handle));
        })
        .poll(|s, now, tx| {
            let surface = current(s, tx);
            if let Some(receiver) = &surface.placement {
                let result = match receiver.try_recv() {
                    Ok(result) => result,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        tx.wake_after(std::time::Duration::from_millis(50));
                        return false;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        Err("窗口创建回调中断".into())
                    }
                };
                surface.placement = None;
                if let Err(reason) = result {
                    failed(s, &reason);
                    tx.close_window();
                    return true;
                }
            }
            maintain(s, now, tx)
        })
        .on_visibility(|s, visible, tx| {
            if visible {
                current(s, tx).next_check = 0.0;
            }
        })
        .on_open_failed(|s, reason, _| failed(s, reason))
        .on_close(|s, tx| {
            if s.console
                .app_menu
                .as_ref()
                .is_some_and(|m| m.owner.as_deref() == tx.window_key())
            {
                s.console_close_app_menu();
            }
            s.console
                .desktop_session
                .surfaces
                .0
                .remove(tx.window_key().expect("closed desktop window key"));
        })
        .on_focus(|s, focused, tx| {
            if !focused && let Err(reason) = lower(&current(s, tx).handle) {
                failed(s, &reason);
                tx.close_window();
            }
        });
    let handle = tx.open_shared_window(spec);
    s.console.desktop_session.surfaces.0.insert(
        key,
        Surface {
            next_check: 0.0,
            failures: 0,
            handle,
            screen,
            placement: Some(receive),
            navigation: Navigation::default(),
        },
    );
}

fn button(
    key: &'static str,
    label: &'static str,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .h(32.0)
        .px(12.0)
        .radius(10.0)
        .center()
        .fill(panel_bg().alpha(0.88))
        .hover_fill(overlay(0.25))
        .child(text(label).font(T_SMALL).color(foreground()))
        .on_press(action)
}

fn launcher(s: &AppState, ids: &[String], width: f32, height: f32, folder: bool) -> El {
    let layout = dock_layout(width - 60.0, ids.len());
    let side = layout.icon.min((height * 0.69).max(12.0));
    let content = (side + layout.gap) * ids.len() as f32 - layout.gap + 8.0;
    let mut bar = row()
        .key("surface-launcher")
        .gap(layout.gap)
        .items_center()
        .px(4.0)
        .w(layout.viewport_w.min(content))
        .h(height)
        .radius(22.0)
        .fill(panel_bg().alpha(0.86));
    if content > layout.viewport_w {
        bar = bar.scroll_x().scroll_x_wheel(true);
    }
    for id in ids {
        let Some(app) = s.dock.app(id) else {
            continue;
        };
        let dragging = s
            .console
            .dock_drag
            .as_ref()
            .is_some_and(|d| d.active && &d.app_id == id);
        let mut tile = el()
            .key(format!("surface-icon-{id}"))
            .role("button")
            .label(app.name.clone())
            .help(app.name.clone())
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .size(side, side)
            .shrink_by(0.0)
            .hover_group()
            .press_group()
            .hover_motion(theme::HOVER_IN, theme::HOVER_OUT)
            .press_motion(theme::PRESS_IN, theme::PRESS_OUT)
            .opacity(if dragging { 0.55 } else { 1.0 })
            .center()
            .child(
                super::app_icon::shell(
                    s,
                    app,
                    side,
                    &format!("surface-icon-visual-{id}"),
                    true,
                )
                .inert(),
            );
        if folder {
            let launch = id.clone();
            tile = super::app_icon::attach_menu(tile, id).on_press(move |s: &mut AppState, _: &mut Tx| {
                s.app_icon_press(&launch, None);
            });
        } else {
            tile = crate::bottom_bar::bind(
                tile,
                id,
                side + layout.gap,
                false,
                s.console.is_pinned(id),
            );
        }
        bar = bar.child(tile);
    }
    bar
}

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let (width, height) = cx.window_size();
    let session = &s.console.desktop_session;
    let surface = &session.surfaces.0[cx.window_key().expect("desktop view key")].navigation;
    let pins = if session.hide_dock {
        vec![]
    } else {
        super::dock_ids(s)
    };
    let folder = surface
        .folder
        .and_then(|id| s.console.item(id))
        .and_then(|item| match &item.kind {
            DeskItemKind::Folder { name, apps } => Some((name, apps)),
            _ => None,
        });
    let layout = s.console.surface_layout(
        [0.0, 52.0, width, height - 52.0],
        !pins.is_empty() || folder.is_some(),
    );
    let count = layout.page_count();
    let page = surface.page.min(count - 1);
    let has_bar = !pins.is_empty() || folder.is_some();
    let mut root = el()
        .key("surface")
        .w_full()
        .h_full()
        .fill(theme::bg())
        .on_wheel(
            move |s: &mut AppState, event: rune::WheelEvent, tx: &mut Tx| {
                if count <= 1 || (has_bar && event.y >= height - crate::console::DOCK_BAR_HEIGHT) {
                    return false;
                }
                let now = s.dock.clock;
                let nav = &mut current(s, tx).navigation;
                let delta = super::page_wheel_direction(&mut nav.wheel, &event, now);
                if delta != 0 {
                    nav.page_by(delta, count);
                }
                true
            },
        );
    if s.console.wallpaper_source != crate::console::WallpaperSource::Solid
        && let Some(image) = s.wallpaper_pixels()
    {
        root = root
            .child(
                el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .inert()
                    .pixels_fit(&image, SurfaceFit::Fill),
            )
            .child(
                el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .inert()
                    .fill(
                        rune::Color::BLACK
                            .alpha(theme::wallpaper_veil_alpha(s.console.wallpaper_brightness)),
                    ),
            );
    }
    for placed in &layout.pages[page] {
        let item = &s.console.items[placed.item_index];
        let [x, y, w, h] = layout.item_rect(placed);
        let mut tile = el()
            .key(format!("surface-tile-{}", item.id))
            .pin(Some(x), Some(y), None, None)
            .size(w, h)
            .clip_rounded(12.0)
            .child(super::items::render_ghost(s, item, w, h));
        match &item.kind {
            DeskItemKind::App { app_id } => {
                let launch = app_id.clone();
                tile = super::app_icon::attach_menu(tile, app_id)
                    .role("button")
                    .label(
                        s.dock
                            .app(app_id)
                            .map(|a| a.name.clone())
                            .unwrap_or_else(|| app_id.clone()),
                    )
                    .cursor(Cursor::Pointer)
                    .focusable(true)
                    .press_on_return()
                    .hover_group()
                    .press_group()
                    .hover_motion(theme::HOVER_IN, theme::HOVER_OUT)
                    .press_motion(theme::PRESS_IN, theme::PRESS_OUT)
                    .on_press(move |s: &mut AppState, _: &mut Tx| {
                        s.app_icon_press(&launch, None);
                    });
            }
            DeskItemKind::Folder { name, .. } => {
                let id = item.id;
                tile = tile
                    .role("button")
                    .label(name.clone())
                    .cursor(Cursor::Pointer)
                    .focusable(true)
                    .press_on_return()
                    .on_press(move |s: &mut AppState, tx: &mut Tx| {
                        current(s, tx).navigation.folder = Some(id)
                    });
            }
            _ => {}
        }
        root = root.child(tile);
    }
    let mut header = row()
        .pin(Some(18.0), Some(8.0), Some(18.0), None)
        .items_center()
        .gap(8.0);
    if let Some((name, _)) = folder {
        header = header
            .child(button("surface-back", "返回", |s, tx| {
                current(s, tx).navigation.folder = None
            }))
            .child(
                text(name.clone())
                    .font(T_SMALL)
                    .color(foreground())
                    .truncate()
                    .max_w(180.0),
            );
    }
    header = header
        .child(button("surface-files", "桌面文件", |s, _| {
            if let Err(reason) = std::process::Command::new("explorer.exe")
                .arg("shell:Desktop")
                .spawn()
            {
                let _ = s.notify(
                    Notice::error(
                        ActivitySource::host("独立桌面"),
                        "打开桌面文件失败",
                        "无法启动资源管理器",
                        reason.to_string(),
                    )
                    .key("surface-open-files"),
                );
            }
        }))
        .child(spacer());
    if count > 1 {
        header = header
            .child(button("surface-prev", "上一页", move |s, tx| {
                current(s, tx).navigation.page_by(-1, count)
            }))
            .child(
                text(format!("{} / {count}", page + 1))
                    .font(T_SMALL)
                    .color(foreground()),
            )
            .child(button("surface-next", "下一页", move |s, tx| {
                current(s, tx).navigation.page_by(1, count)
            }));
    }
    if s.console.items.is_empty() && pins.is_empty() {
        root = root.child(
            el().w_full()
                .h_full()
                .center()
                .inert()
                .child(text("在控制台添加应用和小组件后，这里会同步显示").color(foreground())),
        );
    }
    let ids = folder.map_or(&pins, |(_, apps)| apps);
    if !ids.is_empty() {
        root = root.child(
            row()
                .pin(Some(0.0), None, Some(0.0), Some(12.0))
                .justify_center()
                .child(launcher(s, ids, width, 72.0, folder.is_some())),
        );
    }
    if s.console.app_menu.as_ref().is_some_and(|m|m.owner.as_deref()==cx.window_key()) {
        root=root.child(super::overlays::app_action_menu_in(s,[0.0,0.0,width,height]));
    }
    root.child(
        header.child(button("surface-close", "关闭独立桌面", |_, tx| {
            tx.close_window()
        })),
    )
}

pub fn compact(s: &AppState, width: f32, height: f32, _owner: &str) -> El {
    let ids = super::dock_ids(s);
    let mut strip = row()
        .key("secondary-strip")
        .w_full()
        .h(height)
        .items_center()
        .justify_center()
        .fill(panel_bg());
    if ids.is_empty() {
        strip = strip.child(
            text("AppDock · 在控制台固定应用后显示于此")
                .font(T_SMALL)
                .color(foreground()),
        );
    } else {
        strip = strip.child(launcher(s, &ids, width, height, false));
    }
    strip
}

pub fn edge_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let (w, h) = cx.window_size();
    compact(s, w, h, "secondary-edge")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_navigation_clamps_after_removals_and_exits_folder() {
        let mut surface = Navigation {
            page: 5,
            folder: Some(42),
            ..Default::default()
        };
        surface.page_by(-1, 3);
        assert_eq!(surface.page, 1);
        assert!(surface.folder.is_none());
        surface.page_by(1, 1);
        assert_eq!(surface.page, 0);
        surface.page_by(-1, 1);
        assert_eq!(surface.page, 0);
    }

    #[test]
    fn surface_screens_keep_independent_gestures() {
        assert_ne!(screen_key((-1920, 0)), screen_key((1920, 0)));
        assert_ne!(screen_key((0, -1080)), screen_key((0, 1080)));
        let mut first = Navigation::default();
        let mut second = Navigation::default();
        let mut event = rune::WheelEvent::default();
        event.precise = true;
        event.phase = rune::GesturePhase::Moved;
        event.dx = -25.0;
        let scroll = |nav: &mut Navigation, time| {
            let delta = super::super::page_wheel_direction(&mut nav.wheel, &event, time);
            if delta != 0 {
                nav.page_by(delta, 4);
            }
        };
        scroll(&mut first, 1.0);
        scroll(&mut second, 1.01);
        assert_eq!((first.page, second.page), (0, 0));
        scroll(&mut first, 1.02);
        scroll(&mut first, 1.03);
        scroll(&mut first, 1.04);
        assert_eq!((first.page, second.page), (1, 0));
        scroll(&mut second, 1.05);
        assert_eq!((first.page, second.page), (1, 1));
    }
}
