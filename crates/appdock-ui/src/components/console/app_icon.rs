//! Shared interactive app icon: visual shell and menu bindings.
//!
//! Desktop, folder previews and the Dock all render the same icon shell and route
//! right-click / long-press through the same menu entry point.

use std::time::Duration;

use rune::{Color, El, PointerPress, Tx, el};

use crate::AppState;
use crate::theme::accent;

pub(crate) const LONG_PRESS_MS: u64 = 480;

/// One icon shell for every surface: glow, rounded press feedback and real/fallback artwork.
pub(crate) fn shell(
    s: &AppState,
    app: &appdock_core::AppItem,
    size: f32,
    key: &str,
) -> El {
    let accent = accent();
    let halo = el()
        .key(format!("{key}-glow"))
        .pin(Some(-3.0), Some(-3.0), None, None)
        .size(size + 6.0, size + 6.0)
        .radius(size * 0.30 + 3.0)
        .fill(accent.alpha(0.16))
        .shadow(8.0, 16.0, accent.alpha(0.22))
        .inert()
        .group_opacity(0.0, 1.0);
    el()
        .key(format!("{key}-shell"))
        .size(size, size)
        .origin(0.5, 1.0)
        .radius(size * 0.28)
        .border(1.0, Color::TRANSPARENT)
        .group_border(accent.alpha(0.18))
        .press_border(accent.alpha(0.30))
        .group_scale(1.06)
        .group_press_scale(0.88)
        .press_brightness(0.94)
        .child(halo)
        .child(crate::art::app_icon_tile(s, app, size, size * 0.28, size * 0.345))
}

/// Right-click and long-press open the same app action menu for the window that owns the icon.
pub(crate) fn attach_menu(el: El, app_id: &str) -> El {
    let context = app_id.to_owned();
    let long = app_id.to_owned();
    el.on_secondary_press(
        move |s: &mut AppState, p: PointerPress, tx: &mut Tx| {
            s.open_icon_menu(&context, [p.x, p.y, 0.0, 0.0], tx.window_key());
        },
    )
    .long_press_delay(Duration::from_millis(LONG_PRESS_MS))
    .on_long_press(move |s: &mut AppState, p, tx: &mut Tx| {
        s.open_icon_menu(&long, [p.window_x, p.window_y, 0.0, 0.0], tx.window_key());
    })
}
