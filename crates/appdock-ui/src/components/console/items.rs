//! 控制台桌面元素渲染：系统功能 / 小组件 / AppIcon / 文件夹，以及编辑态控件与拖拽回调。

use std::time::Duration;

use appdock_core::{ToastIcon, ToastKind};
use rune::tok::TextStyle;
use rune::{
    Align, Color, Cursor, Drag, El, Icon, Phase, Tx, col, el, icon, row, text,
};

use crate::AppState;
use crate::components::common::accent_ink;
use crate::components::console::widgets;
use crate::console::{DeskItem, DeskItemKind};
use crate::icons;
use crate::theme::*;

fn accent_color() -> Color {
    crate::theme::accent()
}
const CAPTION_H: f32 = 22.0;

fn edit_drag_handler(item_id: u64) -> impl Fn(&mut AppState, &mut Drag, &mut Tx) + 'static {
    move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
        Phase::Down => s.console_begin_drag(item_id, d.window_point(), true),
        Phase::Move => s.console_update_drag(d.window_point()),
        Phase::Up => s.console_end_drag(d.cancelled()),
    }
}

fn long_press_edit_handler(item_id: u64) -> impl Fn(&mut AppState, &mut Drag, &mut Tx) + 'static {
    move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
        Phase::Down => {
            // 先只进入拖拽状态，手势结束后由 console_end_drag 切到编辑态，避免重建元素打断长按拖动。
            s.console_begin_drag(item_id, d.window_point(), true);
        }
        Phase::Move => s.console_update_drag(d.window_point()),
        Phase::Up => s.console_end_drag(d.cancelled()),
    }
}

fn resize_drag_handler(item_id: u64) -> impl Fn(&mut AppState, &mut Drag, &mut Tx) + 'static {
    move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
        Phase::Down => s.console_begin_resize(item_id, d.window_point()),
        Phase::Move => s.console_update_resize(d.window_point()),
        Phase::Up => s.console_end_resize(d.cancelled()),
    }
}

fn resize_handle(item_id: u64) -> El {
    el().key(format!("desk-resize-{item_id}"))
        .role("button")
        .label("拖动调整大小")
        .focusable(true)
        .cursor(Cursor::ResizeNwse)
        .pin(None, None, Some(-7.0), Some(18.0))
        .size(24.0, 24.0)
        .radius(12.0)
        .fill(accent_color())
        .border(2.0, bg())
        .center()
        .shadow(4.0, 10.0, black(0.35))
        .on_drag(resize_drag_handler(item_id))
        .child(icon(&icons::NEXT, 11.0).color(Color::WHITE))
}

fn remove_badge(key: String, label: String, action: impl Fn(&mut AppState, &mut Tx) + 'static) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .pin(None, Some(-7.0), Some(-7.0), None)
        .size(26.0, 26.0)
        .radius(13.0)
        .fill(hex(0xff453a))
        .border(2.0, bg())
        .center()
        .shadow(4.0, 10.0, black(0.32))
        .on_press(action)
        .child(icon(&icons::CLOSE, 12.0).color(Color::WHITE))
}

fn app_remove_ring(
    key: String,
    label: String,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .pin(None, Some(-4.0), Some(-4.0), None)
        .size(21.0, 21.0)
        .radius(10.5)
        .fill(black(0.38))
        .border(2.0, white(0.95))
        .center()
        .shadow(3.0, 8.0, black(0.32))
        .on_press(action)
        .child(icon(&icons::CLOSE, 10.0).color(white(0.96)))
}

fn rename_badge(key: String, folder_id: u64) -> El {
    el().key(key)
        .role("button")
        .label("重命名文件夹")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .pin(None, Some(-7.0), None, Some(-7.0))
        .size(24.0, 24.0)
        .radius(12.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.16))
        .center()
        .shadow(4.0, 10.0, black(0.28))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.console_open_folder_rename(folder_id)
        })
        .child(text("✎").font(T_MICRO).color(foreground()))
}

fn app_badge(s: &AppState, app_id: &str, level: u8) -> Option<El> {
    let (color, label) = if s.dock.is_app_upgrading(app_id)
        || s.dock.launching.as_deref() == Some(app_id)
        || s.dock.is_uninstalling(app_id)
    {
        (accent_color(), "…")
    } else if s.dock.is_running(app_id) {
        (hex(0x34d399), "")
    } else if s.dock.update_for_app(app_id).is_some() {
        (hex(0xff453a), "!")
    } else {
        return None;
    };
    let base = match level {
        1 => 17.0,
        2 => 21.0,
        _ => 25.0,
    };
    let size = if label.is_empty() { 12.0 } else { base };
    let mut badge = el()
        .pin(None, Some(-4.0), Some(-4.0), None)
        .size(size, size)
        .radius(size * 0.5)
        .fill(color)
        .border(2.0, bg())
        .center();
    if !label.is_empty() {
        badge = badge.child(text(label).font(T_BADGE).color(Color::WHITE));
    }
    Some(badge)
}

fn render_app_item(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32, ghost: bool) -> El {
    let DeskItemKind::App { app_id } = &item.kind else {
        return el();
    };
    let Some(app) = s.dock.app(app_id) else {
        return el();
    };
    let item_id = item.id;
    let level = item.size_level();
    let editing = s.console.edit_mode && !ghost;
    let icon_side = (h_px - CAPTION_H - 12.0)
        .clamp(34.0, 340.0)
        .min((w_px - 12.0).max(34.0));
    let glyph_font = match level {
        1 => 17.0,
        2 => 48.0,
        _ => 82.0,
    };
    let name_font = TextStyle::new(
        match level {
            1 => 12.5,
            2 => 14.5,
            _ => 16.5,
        },
        500.0,
    );
    let mut shell = el().size(icon_side, icon_side).child(crate::art::app_icon_tile(
        s,
        app,
        icon_side,
        icon_side * 0.26,
        glyph_font,
    ));
    if let Some(b) = app_badge(s, &app.id, level) {
        shell = shell.child(b);
    }
    let inner = col()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .gap(6.0)
        .padding(4.0)
        .child(shell)
        .child(
            text(app.name.clone())
                .font(name_font)
                .color(foreground())
                .align(Align::Center)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    let is_source = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.item_id == item_id);
    let merge_target = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.merge_target == Some(item_id));
    let drop_target = s.console.drag.as_ref().and_then(|d| {
        if d.active && d.drop_target == Some(item_id) {
            Some(d.drop_after)
        } else {
            None
        }
    });
    let mut root = col()
        .key(format!("desk-item-{item_id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .radius(20.0)
        .child(inner);
    if merge_target {
        root = root
            .fill(accent_color().alpha(0.16))
            .border(2.0, accent_color());
    } else if let Some(after) = drop_target {
        root = root
            .fill(accent_color().alpha(0.08))
            .border(1.0, accent_color().alpha(0.45))
            .child(
                el().pin(
                    if after { None } else { Some(-6.0) },
                    Some(10.0),
                    if after { Some(-6.0) } else { None },
                    Some(10.0),
                )
                .w(4.0)
                .radius(2.0)
                .fill(accent_color()),
            );
    }
    if is_source {
        root = root.opacity(0.28);
    } else if merge_target {
        root = root.child(
            el().pin(Some(0.0), None, Some(0.0), Some(2.0))
                .h(22.0)
                .px(8.0)
                .radius(11.0)
                .fill(accent_color())
                .center()
                .child(text("合并为文件夹").font(T_MICRO).color(Color::WHITE)),
        );
    }
    if editing {
        let remove_app_id = app.id.clone();
        root = root
            .cursor(Cursor::Grab)
            .on_drag(edit_drag_handler(item_id))
            .child(app_remove_ring(
                format!("edit-app-remove-{item_id}"),
                format!("从桌面移除 {}", app.name),
                move |s: &mut AppState, _tx: &mut Tx| {
                    s.console_delete_app_from_desktop(&remove_app_id)
                },
            ))
            .child(resize_handle(item_id));
        return root;
    }

    let press_app_id = app.id.clone();
    let lp_app_id = app.id.clone();
    root.cursor(Cursor::Pointer)
        .role("button")
        .label(format!("{}，单击启动，长按更多操作", app.name))
        .focusable(true)
        .press_on_return()
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.console_app_press(item_id, &press_app_id)
        })
        .long_press_delay(Duration::from_millis(480))
        .on_long_press_drag(move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
            Phase::Down => s.console_open_app_menu(item_id, &lp_app_id),
            Phase::Move => {
                let pending = s
                    .console
                    .drag
                    .as_ref()
                    .is_some_and(|dr| dr.item_id == item_id && !dr.active);
                if pending {
                    if (d.dx * d.dx + d.dy * d.dy).sqrt() >= 10.0 {
                        s.console_activate_drag(item_id, d.window_point());
                    }
                } else if s
                    .console
                    .drag
                    .as_ref()
                    .is_some_and(|dr| dr.active && dr.item_id == item_id)
                {
                    s.console_update_drag(d.window_point());
                }
            }
            Phase::Up => {
                if s
                    .console
                    .drag
                    .as_ref()
                    .is_some_and(|dr| dr.active && dr.item_id == item_id)
                {
                    s.console_end_drag(d.cancelled());
                } else {
                    s.console.drag = None;
                }
            }
        })
        .on_drag(move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
            Phase::Down => {
                if s.console.edit_mode {
                    s.console_begin_drag(item_id, d.window_point(), true);
                } else {
                    let menu_for_this = s.console.menu_dismiss_item == Some(item_id)
                        || s
                            .console
                            .app_menu
                            .as_ref()
                            .is_some_and(|m| m.item_id == item_id);
                    if menu_for_this {
                        // 弹窗打开时再次按住该 App：先记录待拖拽，移动超过阈值才真正进入拖拽态，
                        // 单纯单击则由 on_press 消耗 menu_dismiss_item 抑制启动。
                        if s.console.app_menu.is_some() {
                            s.console.app_menu = None;
                        }
                        s.console_begin_drag(item_id, d.window_point(), false);
                    }
                }
            }
            Phase::Move => {
                let Some(drag) = s.console.drag.as_ref() else {
                    return;
                };
                if drag.item_id != item_id {
                    return;
                }
                if drag.active {
                    s.console_update_drag(d.window_point());
                } else if d.dx.abs() >= 4.0 || d.dy.abs() >= 4.0 {
                    s.console_activate_drag(item_id, d.window_point());
                }
            }
            Phase::Up => {
                let active = s
                    .console
                    .drag
                    .as_ref()
                    .is_some_and(|dr| dr.item_id == item_id && dr.active);
                if active {
                    s.console_end_drag(d.cancelled());
                } else if s
                    .console
                    .drag
                    .as_ref()
                    .is_some_and(|dr| dr.item_id == item_id)
                {
                    s.console.drag = None;
                }
            }
        })
}

fn render_folder_item(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32, ghost: bool) -> El {
    let DeskItemKind::Folder { name, apps } = &item.kind else {
        return el();
    };
    let item_id = item.id;
    let editing = s.console.edit_mode && !ghost;
    let level = item.size_level();
    let side = (h_px - CAPTION_H - 12.0)
        .clamp(40.0, 340.0)
        .min((w_px - 12.0).max(40.0));
    let cols = level as usize + 1;
    let pad = side * 0.09;
    let gap = match level {
        1 => 4.0,
        2 => 6.0,
        _ => 8.0,
    };
    let mini = ((side - pad * 2.0 - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(8.0);
    let cap = cols * cols;
    let overflow = apps.len() > cap;
    let shown_count = if overflow { cap - 1 } else { apps.len().min(cap) };
    let mut grid_col = col().gap(gap).items_center().justify_center();
    for r in 0..cols {
        let mut line = row().gap(gap).items_center().justify_center();
        for c in 0..cols {
            let idx = r * cols + c;
            let slot = if idx < shown_count {
                if let Some(app) = apps.get(idx).and_then(|id| s.dock.app(id)) {
                    crate::art::app_icon_tile(s, app, mini, mini * 0.28, mini * 0.42)
                } else {
                    el().size(mini, mini)
                }
            } else if idx == shown_count && overflow {
                let plus = apps.len() - shown_count;
                el().size(mini, mini)
                    .radius(mini * 0.28)
                    .fill(overlay(0.10))
                    .center()
                    .child(
                        text(format!("+{plus}"))
                            .font(TextStyle::new((mini * 0.30).max(10.0), 700.0))
                            .color(text2()),
                    )
            } else {
                el().size(mini, mini)
            };
            line = line.child(slot);
        }
        grid_col = grid_col.child(line);
    }
    let folder_tile = col()
        .key(format!("folder-tile-{item_id}"))
        .size(side, side)
        .padding(pad)
        .radius(side * 0.26)
        .fill(overlay(0.055))
        .border(1.0, overlay(0.14))
        .shadow(6.0, 18.0, black(0.22))
        .items_center()
        .justify_center()
        .child(grid_col);
    let inner = col()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .gap(6.0)
        .padding(4.0)
        .child(folder_tile)
        .child(
            text(if name.trim().is_empty() { "文件夹" } else { name })
                .font(TextStyle::new(12.5 + (level.saturating_sub(1) as f32) * 2.0, 500.0))
                .color(foreground())
                .align(Align::Center)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    let is_source = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.item_id == item_id);
    let merge_target = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.merge_target == Some(item_id));
    let mut root = col()
        .key(if ghost {
            format!("desk-drag-ghost-item-{item_id}")
        } else {
            format!("desk-item-{item_id}")
        })
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .radius(20.0)
        .child(inner);
    if ghost {
        return root;
    }
    if merge_target {
        root = root
            .fill(accent_color().alpha(0.16))
            .border(2.0, accent_color());
        if !editing {
            root = root.child(
                el().pin(Some(0.0), None, Some(0.0), Some(2.0))
                    .h(22.0)
                    .px(8.0)
                    .radius(11.0)
                    .fill(accent_color())
                    .center()
                    .child(text("移入文件夹").font(T_MICRO).color(Color::WHITE)),
            );
        }
    }
    if is_source {
        root = root.opacity(0.28);
    }
    let open_id = item_id;
    root = root
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("文件夹 {}，点击打开", if name.trim().is_empty() { "文件夹" } else { name }))
        .focusable(true)
        .press_on_return()
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            if s.console.menu_dismiss_item == Some(open_id) {
                s.console.menu_dismiss_item = None;
                return;
            }
            s.console_close_app_menu();
            s.console_open_folder_panel(open_id);
        });
    if editing {
        root = root
            .cursor(Cursor::Grab)
            .on_drag(edit_drag_handler(item_id))
            .child(rename_badge(format!("edit-folder-rename-{item_id}"), item_id))
            .child(remove_badge(
                format!("edit-folder-remove-{item_id}"),
                "解散文件夹".into(),
                move |s: &mut AppState, _tx: &mut Tx| s.console_dissolve_folder(item_id),
            ))
            .child(resize_handle(item_id));
    } else {
        root = root
            .long_press_delay(Duration::from_millis(320))
            .on_long_press_drag(long_press_edit_handler(item_id));
    }
    root
}

fn widget_body(s: &AppState, item: &DeskItem, card_height: f32) -> El {
    match &item.kind {
        DeskItemKind::Plugin {
            plugin_id,
            widget_id,
        } => widgets::render_plugin(s, item.id, plugin_id, widget_id, card_height),
        _ => el(),
    }
}

fn widget_header(item_id: u64, title: String, ic: &'static Icon) -> El {
    let accent = accent_color();
    row()
        .key(format!("desk-caption-{item_id}"))
        .w_full()
        .h(20.0)
        .gap(7.0)
        .items_center()
        .child(
            el().size(20.0, 20.0)
                .radius(6.0)
                .fill(accent.alpha(0.10))
                .center()
                .child(icon(ic, 11.5).color(accent)),
        )
        .child(
            text(title)
                .font(TextStyle::new(12.0, 650.0))
                .color(foreground())
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
}

fn render_widget_item(s: &AppState, item: &DeskItem, h_px: f32, ghost: bool) -> El {
    let (item_title, item_icon): (String, &'static Icon) = match &item.kind {
        DeskItemKind::Plugin {
            plugin_id,
            widget_id,
        } => (
            s.widget_title(plugin_id, widget_id),
            s.widget_icon(plugin_id, widget_id),
        ),
        _ => return el(),
    };
    let item_id = item.id;
    let editing = s.console.edit_mode && !ghost;
    let card_h = h_px;
    let body = widget_body(s, item, card_h);
    let body = if editing { body.inert() } else { body };
    let card_header = widget_header(item_id, item_title.clone(), item_icon);
    let card = col()
        .key(format!("widget-card-{item_id}"))
        .w_full()
        .h(card_h)
        .min_h(0.0)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(card_bg())
        .border(
            1.0,
            if editing {
                accent_color().alpha(0.45)
            } else {
                card_border()
            },
        )
        .shadow(6.0, 18.0, card_shadow())
        .padding(12.0)
        .gap(8.0)
        .child(card_header)
        .child(
            col().key(format!("widget-body-{item_id}"))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(body),
        );
    let inner = col()
        .key(format!("desk-inner-{item_id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .gap(0.0)
        .child(card);
    let is_source = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.item_id == item_id);
    let mut root = col()
        .key(if ghost {
            format!("desk-drag-ghost-item-{item_id}")
        } else {
            format!("desk-item-{item_id}")
        })
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(inner);
    if ghost {
        return root;
    }
    if is_source {
        root = root.opacity(0.28);
    }
    if editing {
        root = root
            .cursor(Cursor::Grab)
            .on_drag(edit_drag_handler(item_id))
            .child(remove_badge(
                format!("edit-widget-remove-{item_id}"),
                format!("移除{item_title}小组件"),
                move |s: &mut AppState, _tx: &mut Tx| s.console_remove_widget(item_id),
            ))
            .child(resize_handle(item_id));
    } else {
        root = root
            .long_press_delay(Duration::from_millis(320))
            .on_long_press_drag(long_press_edit_handler(item_id));
    }
    root
}

struct SystemTool {
    key: &'static str,
    title: &'static str,
    icon: &'static Icon,
    accent: Color,
}

fn system_tool_defs(theme_icon: &'static Icon) -> Vec<SystemTool> {
    vec![
        SystemTool { key: "system-scan", title: "扫描软件", icon: &icons::REFRESH, accent: hex(0x0ea5e9) },
        SystemTool { key: "system-check", title: "检查更新", icon: &icons::UPDATES, accent: hex(0x6366f1) },
        SystemTool { key: "system-updates", title: "更新中心", icon: &icons::DOWNLOAD, accent: hex(0xf59e0b) },
        SystemTool { key: "system-theme", title: "切换主题", icon: theme_icon, accent: hex(0xec4899) },
        SystemTool { key: "system-config", title: "配置目录", icon: &icons::FOLDER, accent: hex(0x10b981) },
        SystemTool { key: "system-repo", title: "项目仓库", icon: &icons::INFO, accent: hex(0x0ea5e9) },
    ]
}

fn render_system_tools(s: &AppState, w_px: f32, h_px: f32) -> El {
    let inner_w = (w_px - 28.0).max(120.0);
    let cols: usize = if inner_w >= 520.0 {
        6
    } else if inner_w >= 270.0 {
        3
    } else {
        2
    };
    let gap = 6.0f32;
    let tile_w = ((inner_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(48.0);
    let icon_s = if cols == 6 { 34.0 } else { 38.0 };
    let updates = s.dock.updates_count();
    let theme_icon = s.prefs.theme.icon();
    let tools = system_tool_defs(theme_icon);
    let mut grid = col().w_full().h_full().gap(10.0).items_center().justify_center();
    for chunk in tools.chunks(cols) {
        let mut line = row().w_full().gap(gap).items_center().justify_center();
        for tool in chunk {
            let key = tool.key.to_string();
            let title = tool.title;
            let accent = tool.accent;
            let icon_ref = tool.icon;
            let mut icon_box = el()
                .size(icon_s, icon_s)
                .radius(11.0)
                .fill(accent.alpha(0.12))
                .border(1.0, accent.alpha(0.20))
                .center()
                .child(icon(icon_ref, icon_s * 0.46).color(accent_ink(accent)));
            if title == "更新中心" && updates > 0 {
                icon_box = icon_box.child(
                    el().pin(None, Some(-5.0), Some(-5.0), None)
                        .h(17.0)
                        .min_w(17.0)
                        .px(5.0)
                        .radius(8.5)
                        .fill(danger())
                        .border(2.0, card_bg())
                        .center()
                        .child(text(updates.to_string()).font(T_BADGE).color(Color::WHITE)),
                );
            }
            let mut tile = col()
                .key(format!("{key}-tile"))
                .role("button")
                .label(format!("系统功能：{title}"))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w(tile_w)
                .items_center()
                .gap(6.0)
                .padding(6.0)
                .radius(10.0)
                .hover_fill(overlay(0.04))
                .press_scale(0.97)
                .child(icon_box)
                .child(
                    text(title)
                        .font(TextStyle::new(11.0, 550.0))
                        .color(text2())
                        .align(Align::Center)
                        .truncate(),
                );
            tile = match title {
                "扫描软件" => tile.on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.scan()),
                "检查更新" => tile.on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.check_updates()),
                "更新中心" => tile.on_press(|s: &mut AppState, _tx: &mut Tx| {
                    s.settings_open = false;
                    s.dock.open_drawer();
                }),
                "切换主题" => tile.on_press(|s: &mut AppState, tx: &mut Tx| {
                    let next = s.prefs.theme.cycle();
                    s.set_theme(next, tx);
                }),
                "配置目录" => tile.on_press(|s: &mut AppState, _tx: &mut Tx| {
                    let dir = crate::config_dir().display().to_string();
                    if let Err(e) = appdock_core::actions::open_folder(&dir) {
                        s.dock.push_toast(
                            ToastKind::Warn,
                            ToastIcon::Folder,
                            format!("无法打开配置目录：{e}"),
                        );
                    }
                }),
                "项目仓库" => tile.on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.open_project_page()),
                _ => tile,
            };
            line = line.child(tile);
        }
        if chunk.len() < cols {
            for _ in chunk.len()..cols {
                line = line.child(el().w(tile_w).h(1.0));
            }
        }
        grid = grid.child(line);
    }
    let _ = h_px;
    grid
}

fn render_system_item(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32, ghost: bool) -> El {
    let item_id = item.id;
    let editing = s.console.edit_mode && !ghost;
    let card_h = h_px;
    let tools = render_system_tools(s, w_px, card_h);
    let tools = if editing { tools.inert() } else { tools };
    let card_header = widget_header(item_id, "系统功能".into(), &icons::GRID);
    let card = col()
        .key("system-card")
        .w_full()
        .h(card_h)
        .min_h(0.0)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(card_bg())
        .border(
            1.0,
            if editing {
                accent_color().alpha(0.45)
            } else {
                card_border()
            },
        )
        .shadow(6.0, 18.0, card_shadow())
        .padding(12.0)
        .gap(8.0)
        .child(card_header)
        .child(
            col().key("system-card-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(tools),
        );
    let inner = col()
        .key(format!("desk-inner-{item_id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(card);
    let is_source = s
        .console
        .drag
        .as_ref()
        .is_some_and(|d| d.active && d.item_id == item_id);
    let mut root = col()
        .key(if ghost {
            format!("desk-drag-ghost-item-{item_id}")
        } else {
            format!("desk-item-{item_id}")
        })
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(inner);
    if ghost {
        return root;
    }
    if is_source {
        root = root.opacity(0.28);
    }
    if editing {
        root = root
            .cursor(Cursor::Grab)
            .on_drag(edit_drag_handler(item_id))
            .child(resize_handle(item_id));
    } else {
        root = root
            .long_press_delay(Duration::from_millis(320))
            .on_long_press_drag(long_press_edit_handler(item_id));
    }
    root
}

fn render_item_with(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32, ghost: bool) -> El {
    match &item.kind {
        DeskItemKind::App { .. } => render_app_item(s, item, w_px, h_px, ghost),
        DeskItemKind::Folder { .. } => render_folder_item(s, item, w_px, h_px, ghost),
        DeskItemKind::Plugin { .. } => render_widget_item(s, item, h_px, ghost),
        DeskItemKind::System => render_system_item(s, item, w_px, h_px, ghost),
    }
}

pub fn render_item(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32) -> El {
    render_item_with(s, item, w_px, h_px, false)
}

/// 拖拽时跟随指针的浮起预览：只保留元素视觉，不附带编辑角标、缩放手柄与交互。
pub fn render_ghost(s: &AppState, item: &DeskItem, w_px: f32, h_px: f32) -> El {
    render_item_with(s, item, w_px, h_px, true).inert()
}


