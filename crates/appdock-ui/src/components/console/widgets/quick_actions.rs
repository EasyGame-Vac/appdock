//! 「常用功能」组件：手机桌面工具 App 风格的快捷图标网格。

use appdock_core::{ToastIcon, ToastKind};
use rune::{Color, Cursor, El, Icon, Tx, col, el, icon, text};

use crate::AppState;
use crate::console::CardSize;
use crate::icons;
use crate::theme::*;

fn action_tile(
    key: &'static str,
    ic: &'static Icon,
    title: &'static str,
    desc: String,
    accent: Color,
    size: f32,
    badge: Option<usize>,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let mut icon_box = el()
        .size(size, size)
        .radius(size * 0.28)
        .fill(accent)
        .linear_gradient(
            2.2,
            [(0.0, accent), (1.0, accent.alpha(0.55))],
        )
        .shadow(size * 0.12, size * 0.32, accent.alpha(0.30))
        .center()
        .child(icon(ic, size * 0.44).color(hex(0x0b1a2b)));
    if let Some(n) = badge
        && n > 0
    {
        icon_box = icon_box.child(
            el().pin(None, Some(-4.0), Some(-4.0), None)
                .h(18.0)
                .px(5.0)
                .radius(9.0)
                .fill(hex(0xf59e0b))
                .center()
                .child(text(n.to_string()).font(T_BADGE).color(hex(0x17120a))),
        );
    }
    col()
        .key(key)
        .role("button")
        .label(format!("{title}，{desc}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .items_center()
        .gap(6.0)
        .padding(6.0)
        .radius(14.0)
        .hover_fill(overlay(0.06))
        .press_scale(0.96)
        .on_press(on_press)
        .child(icon_box)
        .child(
            text(title)
                .font(T_MICRO)
                .color(foreground())
                .truncate(),
        )
        .child(
            text(desc)
                .font(T_MICRO)
                .color(muted())
                .truncate()
                .max_w(size + 26.0),
        )
}

pub fn render(s: &AppState) -> El {
    let updates = s.dock.updates_count();
    let theme_label = format!("当前：{}", s.prefs.theme.label());
    let (size, tile_min, gap) = match s.console.card_size {
        CardSize::Small => (40.0, 76.0, 8.0),
        CardSize::Medium => (50.0, 92.0, 10.0),
        CardSize::Large => (62.0, 112.0, 14.0),
    };

    let mut grid = el()
        .key("console-action-grid")
        .w_full()
        .auto_fill_columns(tile_min)
        .gap(gap)
        .items_start();

    grid = grid.child(action_tile(
        "action-scan",
        &icons::REFRESH,
        "扫描软件",
        "重新读取本机已安装软件".into(),
        hex(0x3b82f6),
        size,
        None,
        |s, _tx| s.dock.scan(),
    ));
    grid = grid.child(action_tile(
        "action-check-updates",
        &icons::UPDATES,
        "检查更新",
        if s.dock.updates_checking {
            "正在通过 winget 检查…".into()
        } else {
            "通过 winget 查询可用更新".into()
        },
        hex(0x8b5cf6),
        size,
        None,
        |s, _tx| s.dock.check_updates(),
    ));
    grid = grid.child(action_tile(
        "action-update-center",
        &icons::DOWNLOAD,
        "更新中心",
        if updates > 0 {
            format!("{updates} 个可用更新")
        } else {
            "查看更新与已更新记录".into()
        },
        hex(0xf59e0b),
        size,
        Some(updates),
        |s, _tx| {
            s.settings_open = false;
            s.dock.open_drawer();
        },
    ));
    grid = grid.child(action_tile(
        "action-theme",
        s.prefs.theme.icon(),
        "切换主题",
        theme_label,
        hex(0xec4899),
        size,
        None,
        |s, tx| {
            let next = s.prefs.theme.cycle();
            s.set_theme(next, tx);
        },
    ));
    grid = grid.child(action_tile(
        "action-config-dir",
        &icons::FOLDER,
        "配置目录",
        "打开本机配置文件夹".into(),
        hex(0x10b981),
        size,
        None,
        |s, _tx| {
            let dir = crate::config_dir().display().to_string();
            if let Err(e) = appdock_core::actions::open_folder(&dir) {
                s.dock.push_toast(
                    ToastKind::Warn,
                    ToastIcon::Folder,
                    format!("无法打开配置目录：{e}"),
                );
            }
        },
    ));
    grid = grid.child(action_tile(
        "action-github",
        &icons::INFO,
        "项目仓库",
        "GitHub · EasyGame-Vac/appdock".into(),
        hex(0x0ea5e9),
        size,
        None,
        |s, _tx| s.dock.open_project_page(),
    ));

    col()
        .key("quick-actions")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(grid)
}
