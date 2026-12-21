//! 手机式底部「添加小部件」面板：推荐分类 / 可视化预览 / 快捷功能 / 已隐藏应用。

use appdock_core::{ToastIcon, ToastKind};
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, ScrollSpec, Tx, col, el, icon, row, spacer, text};

use crate::AppState;
use crate::components::common::dot;
use crate::console::{PickerCategory, PickerTab, WidgetKind};
use crate::icons;
use crate::theme::*;

const ACCENT: u32 = 0x3b82f6;

pub fn widget_picker_backdrop() -> El {
    el().key("widget-picker-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(scrim(0.48))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.console.picker_open = false)
}

fn close_picker_button() -> El {
    el().key("widget-picker-close")
        .role("button")
        .label("关闭添加小部件")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(34.0, 34.0)
        .radius(17.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.10))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.console.picker_open = false)
        .child(icon(&icons::CLOSE, 15.0).color(text2()))
}

fn tab_button(label: &'static str, active: bool, tab: PickerTab) -> El {
    el().key(format!("picker-tab-{}", if matches!(tab, PickerTab::Recommended) { "rec" } else { "quick" }))
        .role("button")
        .label(format!("切换到{label}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(34.0)
        .radius(17.0)
        .center()
        .fill(if active { overlay(0.11) } else { Color::TRANSPARENT })
        .border(1.0, if active { overlay(0.10) } else { Color::TRANSPARENT })
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.console.picker_tab = tab;
        })
        .child(
            text(label)
                .font(T_BTN)
                .color(if active { foreground() } else { muted() }),
        )
}

fn preview_stage_projects(s: &AppState) -> El {
    let mut list = col().w_full().gap(6.0);
    if s.devctl.projects.is_empty() {
        list = list.child(
            text(if s.devctl.loading { "正在读取本地项目…" } else { "还没有登记项目" })
                .font(T_MICRO)
                .color(muted()),
        );
    } else {
        for p in s.devctl.projects.iter().take(2) {
            let online = p.is_online();
            list = list.child(
                row().w_full()
                    .h(30.0)
                    .px(9.0)
                    .gap(7.0)
                    .items_center()
                    .radius(10.0)
                    .fill(overlay(0.055))
                    .border(1.0, overlay(0.07))
                    .child(icon(&icons::TERMINAL, 12.0).color(if online { ok() } else { muted() }))
                    .child(
                        text(p.name.clone())
                            .font(T_MICRO)
                            .color(foreground())
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(dot(if online { ok() } else { muted() }, 6.0))
                    .child(
                        text(if online { "online" } else { "offline" })
                            .font(T_BADGE)
                            .color(if online { ok_soft() } else { muted() }),
                    ),
            );
        }
    }
    let online = s.devctl.projects.iter().filter(|p| p.is_online()).count();
    col().w_full().h_full().padding(12.0).gap(6.0)
        .fill(hex(0x10b981).alpha(0.08))
        .linear_gradient(2.4, [(0.0, hex(0x10b981).alpha(0.20)), (1.0, hex(0x0ea5e9).alpha(0.08))])
        .child(list)
        .child(spacer())
        .child(
            row().w_full().justify_between().items_center()
                .child(text("devctl CLI").font(T_MICRO).color(muted()))
                .child(text(format!("{online}/{} 在线", s.devctl.projects.len())).font(T_MICRO).color(muted())),
        )
}

fn preview_stage_note(s: &AppState) -> El {
    let note_text = s
        .console
        .items
        .iter()
        .find_map(|i| match i.kind {
            crate::console::DeskItemKind::Widget(WidgetKind::Notes) => {
                s.console.note(i.id).map(|e| e.text.clone())
            }
            _ => None,
        })
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "随手记点想法，自动保存到本机…".into());
    let preview: String = note_text.lines().take(4).collect::<Vec<_>>().join("\n");
    col().w_full().h_full().padding(12.0)
        .fill(hex(0xf59e0b).alpha(0.08))
        .linear_gradient(2.4, [(0.0, hex(0xf59e0b).alpha(0.22)), (1.0, hex(0xf59e0b).alpha(0.05))])
        .child(
            col().w_full().h_full().padding(11.0).gap(5.0).radius(12.0)
                .fill(overlay(0.06)).border(1.0, overlay(0.08))
                .child(text(preview).font(T_MICRO).color(text2()).wrap().max_lines(5)),
        )
}

fn preview_stage_music(s: &AppState) -> El {
    let playing = s.console.music_is_playing();
    let current = s
        .console
        .music_player
        .as_ref()
        .map(|a| a.title.clone())
        .or_else(|| {
            s.console
                .music_tracks
                .get(s.console.current_track.unwrap_or(0))
                .map(|t| t.title.clone())
        })
        .unwrap_or_else(|| "未播放".into());
    let status = if s.console.music_tracks.is_empty() {
        "添加本地音乐开始播放"
    } else if playing {
        "正在播放"
    } else {
        "已暂停"
    };
    let cover = el().size(38.0, 38.0).radius(11.0)
        .fill(hex(0xec4899))
        .linear_gradient(2.2, [(0.0, hex(0xec4899)), (1.0, hex(0x8b5cf6))])
        .center()
        .child(icon(&icons::MUSIC, 18.0).color(Color::WHITE));
    let mut rows = col().gap(4.0);
    for t in s.console.music_tracks.iter().take(2) {
        rows = rows.child(
            row().w_full().h(20.0).px(7.0).gap(8.0).items_center().radius(6.0).fill(overlay(0.05))
                .child(text(t.title.clone()).font(T_MICRO).color(text2()).truncate().grow(1.0).min_w(0.0)),
        );
    }
    col().w_full().h_full().padding(12.0).gap(8.0)
        .fill(hex(0xec4899).alpha(0.08))
        .linear_gradient(2.4, [(0.0, hex(0xec4899).alpha(0.20)), (1.0, hex(0x8b5cf6).alpha(0.12))])
        .child(
            row().w_full().items_center().gap(9.0)
                .child(cover)
                .child(
                    col().grow(1.0).min_w(0.0).gap(1.0)
                        .child(text(current).font(T_CARD_NAME).color(foreground()).truncate())
                        .child(text(status).font(T_MICRO).color(muted()).truncate()),
                ),
        )
        .child(el().w_full().h(4.0).radius(2.0).fill(overlay(0.10)).child(el().h(4.0).w_frac(0.34).radius(2.0).fill(hex(0xec4899))))
        .child(rows)
}

fn preview_stage(s: &AppState, kind: WidgetKind) -> El {
    let (key, visual) = match kind {
        WidgetKind::DevProjects => ("preview-projects", preview_stage_projects(s)),
        WidgetKind::Notes => ("preview-notes", preview_stage_note(s)),
        WidgetKind::Music => ("preview-music", preview_stage_music(s)),
    };
    el().key(key)
        .role("button")
        .label(format!("添加{}小组件", kind.title()))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(156.0)
        .radius(20.0)
        .clip_rounded(20.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.08))
        .hover_border(hex(ACCENT).alpha(0.45))
        .press_scale(0.985)
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.console_add_widget(kind))
        .child(visual)
}

fn preview_card(s: &AppState, kind: WidgetKind) -> El {
    let count = s
        .console
        .items
        .iter()
        .filter(|i| matches!(i.kind, crate::console::DeskItemKind::Widget(k) if k == kind))
        .count();
    let sub = if count > 0 {
        format!("已添加 {count} 个")
    } else {
        kind.description().to_string()
    };
    let add_btn = el().role("button")
        .label(format!("添加{}", kind.title()))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(11.0)
        .radius(14.0)
        .fill(if count > 0 { overlay(0.08) } else { hex(ACCENT) })
        .center()
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.console_add_widget(kind))
        .child(
            text("+ 添加")
                .font(T_BADGE)
                .color(if count > 0 { text2() } else { Color::WHITE }),
        );
    col().key(format!("picker-preview-{}", kind.key()))
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .child(preview_stage(s, kind))
        .child(
            row().w_full().gap(8.0).items_center()
                .child(
                    col().grow(1.0).min_w(0.0).gap(1.0)
                        .child(text(kind.title()).font(T_CARD_NAME).color(foreground()).truncate())
                        .child(text(sub).font(T_MICRO).color(muted()).truncate()),
                )
                .child(add_btn),
        )
}

fn plugin_icon(name: &str) -> &'static rune::Icon {
    match name {
        "terminal" => &icons::TERMINAL,
        "folder" => &icons::FOLDER,
        "refresh" => &icons::REFRESH,
        "play" => &icons::PLAY,
        "stop" => &icons::STOP,
        "download" => &icons::DOWNLOAD,
        "note" => &icons::NOTE,
        "music" => &icons::MUSIC,
        "info" => &icons::INFO,
        "shield" => &icons::SHIELD,
        "console" => &icons::CONSOLE,
        "activity" => &icons::ACTIVITY,
        "clock" => &icons::CLOCK,
        "system" => &icons::SYSTEM,
        "code" => &icons::CODE,
        "design" => &icons::DESIGN,
        "media" => &icons::MEDIA,
        _ => &icons::SPARKLE,
    }
}

fn plugin_card(
    plugin_id: String,
    widget_id: String,
    title: String,
    description: String,
    icon_name: String,
    plugin_name: String,
    count: usize,
) -> El {
    let sub = if count > 0 {
        format!("已添加 {count} 个")
    } else if description.trim().is_empty() {
        format!("来自插件 {plugin_name}")
    } else {
        description
    };
    row()
        .key(format!("picker-plugin-{plugin_id}-{widget_id}"))
        .role("button")
        .label(format!("添加插件组件 {title}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(64.0)
        .px(12.0)
        .gap(11.0)
        .items_center()
        .radius(16.0)
        .fill(overlay(0.035))
        .border(1.0, overlay(0.07))
        .hover_fill(overlay(0.075))
        .hover_border(hex(ACCENT).alpha(0.35))
        .press_scale(0.99)
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.console_add_plugin_widget(&plugin_id, &widget_id)
        })
        .child(
            el().size(38.0, 38.0)
                .radius(11.0)
                .fill(hex(0x8f86ff).alpha(0.16))
                .border(1.0, hex(0x8f86ff).alpha(0.28))
                .center()
                .child(icon(plugin_icon(&icon_name), 18.0).color(hex(0xa5b4fc))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .font(T_CARD_NAME)
                        .color(foreground())
                        .truncate(),
                )
                .child(
                    text(sub)
                        .font(T_MICRO)
                        .color(muted())
                        .truncate(),
                ),
        )
        .child(
            el().h(28.0)
                .px(11.0)
                .radius(14.0)
                .fill(hex(ACCENT))
                .center()
                .child(text("+ 添加").font(T_BADGE).color(Color::WHITE)),
        )
}

fn plugin_section(s: &AppState) -> El {
    let widgets = s.plugins.enabled_widgets();
    if widgets.is_empty() {
        return col();
    }
    let total = widgets.len();
    let mut list = col().w_full().gap(8.0);
    for (manifest, widget) in widgets {
        let count = s
            .console
            .items
            .iter()
            .filter(|i| {
                matches!(&i.kind, crate::console::DeskItemKind::Plugin { plugin_id, widget_id }
                    if plugin_id == &manifest.id && widget_id == &widget.id)
            })
            .count();
        list = list.child(plugin_card(
            manifest.id.clone(),
            widget.id.clone(),
            widget.title.clone(),
            widget.description.clone(),
            widget.icon.clone(),
            manifest.name.clone(),
            count,
        ));
    }
    col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    text("插件组件")
                        .font(TextStyle::new(13.0, 700.0))
                        .color(text2()),
                )
                .child(
                    text(format!("{total} 个可用"))
                        .font(T_MICRO)
                        .color(muted()),
                ),
        )
        .child(list)
}

fn category_card(
    key: &'static str,
    title: &'static str,
    count_label: String,
    color_a: u32,
    color_b: u32,
    ic: &'static rune::Icon,
    active: bool,
    category: PickerCategory,
) -> El {
    let card = row()
        .key(key)
        .role("button")
        .label(format!("分类：{title}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(60.0)
        .px(12.0)
        .gap(11.0)
        .items_center()
        .radius(18.0)
        .fill(overlay(0.035))
        .border(1.0, if active { hex(ACCENT) } else { overlay(0.07) })
        .hover_fill(overlay(0.07))
        .press_scale(0.99)
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.console.picker_category = category;
        })
        .child(
            el().size(40.0, 40.0)
                .radius(12.0)
                .fill(hex(color_a))
                .linear_gradient(2.2, [(0.0, hex(color_a)), (1.0, hex(color_b))])
                .center()
                .shadow(4.0, 12.0, hex(color_a).alpha(0.28))
                .child(icon(ic, 18.0).color(Color::WHITE)),
        )
        .child(
            col().grow(1.0).min_w(0.0).gap(1.0)
                .child(text(title).font(TextStyle::new(13.5, 600.0)).color(foreground()).truncate())
                .child(text(count_label).font(T_MICRO).color(muted()).truncate()),
        );
    card
}

fn app_drawer_list(s: &AppState) -> El {
    let available: Vec<_> = s
        .dock
        .items
        .iter()
        .filter(|a| !s.console.app_on_desktop(&a.id))
        .collect();
    if available.is_empty() {
        return col().w_full().padding(26.0).items_center().gap(6.0)
            .child(icon(&icons::CHECK, 24.0).color(muted()))
            .child(text("所有已安装软件都在桌面上了").font(T_SECTION).color(foreground()))
            .child(
                text("本机扫描到的软件已经全部添加到桌面；也可以在「软件库」中打开任一软件查看详情")
                    .font(T_SMALL)
                    .color(muted())
                    .align(Align::Center)
                    .wrap()
                    .max_w(380.0),
            );
    }
    let mut grid = col().w_full().gap(10.0);
    for chunk in available.chunks(2) {
        let mut line = row().w_full().gap(10.0).items_center();
        for app in chunk {
            let app_id = app.id.clone();
            line = line.child(
                row().grow(1.0).min_w(0.0).padding(10.0).gap(10.0).items_center().radius(14.0)
                    .fill(overlay(0.04)).border(1.0, overlay(0.07))
                    .child(crate::art::app_icon_tile(s, app, 38.0, 10.0, 12.0))
                    .child(
                        col().grow(1.0).min_w(0.0).gap(1.0)
                            .child(text(app.name.clone()).font(T_CARD_NAME).color(foreground()).truncate())
                            .child(text(format!("{} · 未在桌面", app.category)).font(T_MICRO).color(muted()).truncate()),
                    )
                    .child(
                        el().role("button")
                            .label(format!("把 {} 添加到桌面", app.name))
                            .focusable(true)
                            .press_on_return()
                            .cursor(Cursor::Pointer)
                            .h(28.0)
                            .px(10.0)
                            .radius(14.0)
                            .fill(hex(ACCENT))
                            .center()
                            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                                s.console_add_app_to_desktop(&app_id)
                            })
                            .child(text("添加到桌面").font(T_BADGE).color(Color::WHITE)),
                    ),
            );
        }
        if chunk.len() < 2 {
            line = line.child(spacer());
        }
        grid = grid.child(line);
    }
    grid
}

fn quick_tool_row(
    key: &'static str,
    ic: &'static rune::Icon,
    color_a: u32,
    color_b: u32,
    title: &'static str,
    desc: String,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    row().key(key)
        .role("button")
        .label(format!("{title}，{desc}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .min_w(0.0)
        .h(58.0)
        .px(12.0)
        .gap(11.0)
        .items_center()
        .radius(16.0)
        .fill(overlay(0.035))
        .border(1.0, overlay(0.07))
        .hover_fill(overlay(0.075))
        .press_scale(0.99)
        .on_press(action)
        .child(
            el().size(38.0, 38.0)
                .radius(11.0)
                .fill(hex(color_a))
                .linear_gradient(2.2, [(0.0, hex(color_a)), (1.0, hex(color_b))])
                .center()
                .child(icon(ic, 17.0).color(Color::WHITE)),
        )
        .child(
            col().grow(1.0).min_w(0.0).gap(1.0)
                .child(text(title).font(T_CARD_NAME).color(foreground()).truncate())
                .child(text(desc).font(T_MICRO).color(muted()).truncate()),
        )
}

fn quick_tab(s: &AppState) -> El {
    let rows: Vec<El> = vec![
        quick_tool_row("picker-quick-scan", &icons::REFRESH, 0x0ea5e9, 0x2563eb, "扫描软件", "重新读取本机已安装软件".into(), |s, _tx| s.dock.scan()),
        quick_tool_row("picker-quick-check", &icons::UPDATES, 0x6366f1, 0x8b5cf6, "检查更新", "通过 winget 检查可用更新".into(), |s, _tx| s.dock.check_updates()),
        quick_tool_row("picker-quick-updates", &icons::DOWNLOAD, 0xf59e0b, 0xea580c, "更新中心", format!("{} 个可用更新", s.dock.updates_count()), |s, _tx| { s.console.picker_open = false; s.settings_open = false; s.dock.open_drawer(); }),
        quick_tool_row("picker-quick-theme", &icons::SUN, 0xec4899, 0xbe185d, "切换主题", format!("当前：{}", s.prefs.theme.label()), |s, tx| { let next = s.prefs.theme.cycle(); s.set_theme(next, tx); }),
        quick_tool_row("picker-quick-config", &icons::FOLDER, 0x10b981, 0x059669, "配置目录", "打开本机配置文件夹".into(), |s, _tx| { let dir = crate::config_dir().display().to_string(); if let Err(e) = appdock_core::actions::open_folder(&dir) { s.dock.push_toast(ToastKind::Warn, ToastIcon::Folder, format!("无法打开配置目录：{e}")); } }),
        quick_tool_row("picker-quick-repo", &icons::INFO, 0x0ea5e9, 0x0284c7, "项目仓库", "GitHub · EasyGame-Vac/appdock".into(), |s, _tx| s.dock.open_project_page()),
    ];
    let mut grid = col().w_full().gap(9.0);
    for chunk in rows.chunks(2) {
        let mut line = row().w_full().gap(10.0).items_center();
        for row_el in chunk {
            line = line.child(row_el.clone());
        }
        if chunk.len() < 2 {
            line = line.child(spacer());
        }
        grid = grid.child(line);
    }
    col().w_full().gap(12.0)
        .child(
            row().w_full().padding(14.0).gap(12.0).items_center().radius(18.0)
                .fill(hex(ACCENT).alpha(0.06)).border(1.0, hex(ACCENT).alpha(0.16))
                .child(
                    col().w_full().gap(3.0)
                        .child(text("系统功能 · 常驻桌面").font(T_CARD_NAME).color(foreground()))
                        .child(
                            text("系统功能是固定桌面小组件，默认存在且不可移除；可在编辑桌面时调整位置与 n×m 大小")
                                .font(T_MICRO)
                                .color(muted())
                                .wrap(),
                        ),
                ),
        )
        .child(grid)
}

pub fn widget_picker(s: &AppState) -> El {
    let grip = row().w_full().justify_center().pt(10.0).pb(4.0)
        .child(el().w(58.0).h(5.0).radius(2.5).fill(overlay(0.20)));
    let add_app_btn = el().key("picker-add-apps")
        .role("button")
        .label("添加应用到桌面")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(34.0, 34.0)
        .radius(17.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.10))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.console.picker_tab = PickerTab::Recommended;
            s.console.picker_category = PickerCategory::AddApps;
        })
        .child(icon(&icons::PLUS, 15.0).color(text2()));
    let header = row().w_full().h(46.0).px(24.0).items_center().justify_between()
        .child(add_app_btn)
        .child(text("添加小部件").font(T_MODAL_TITLE).color(foreground()))
        .child(close_picker_button());
    let tabs = row().w_full().justify_center().pb(12.0)
        .child(
            row().w(420.0).h(42.0).padding(4.0).gap(4.0).items_center().radius(21.0)
                .fill(overlay(0.04)).border(1.0, overlay(0.08))
                .child(tab_button("推荐", s.console.picker_tab == PickerTab::Recommended, PickerTab::Recommended))
                .child(tab_button("快捷功能", s.console.picker_tab == PickerTab::Quick, PickerTab::Quick)),
        );

    let body: El = if s.console.picker_tab == PickerTab::Quick {
        col().key("picker-quick-tab").w_full().padding(2.0).child(quick_tab(s))
    } else {
        let active = s.console.picker_category;
        let available_count = s
            .dock
            .items
            .iter()
            .filter(|a| !s.console.app_on_desktop(&a.id))
            .count();
        let plugin_count = s.plugins.enabled_widgets().len();
        let cats = col().w_full().gap(10.0).pb(14.0)
            .child(
                row().w_full().gap(10.0)
                    .child(category_card("picker-cat-all", "全部小组件", format!("{} 个小组件", 3 + plugin_count), 0xfbbf24, 0xf59e0b, &icons::GRID, active == PickerCategory::All, PickerCategory::All))
                    .child(category_card("picker-cat-tools", "效率工具", format!("{} 个小组件", 1 + plugin_count), 0x34d399, 0x10b981, &icons::TERMINAL, active == PickerCategory::Tools, PickerCategory::Tools)),
            )
            .child(
                row().w_full().gap(10.0)
                    .child(category_card("picker-cat-life", "记录与音乐", "2 个小组件".into(), 0xc084fc, 0xa855f7, &icons::NOTE, active == PickerCategory::Life, PickerCategory::Life))
                    .child(category_card("picker-cat-addapps", "添加应用", format!("{available_count} 个可添加"), 0xfb7185, 0xe11d48, &icons::PLUS, active == PickerCategory::AddApps, PickerCategory::AddApps)),
            );
        let kinds: Vec<WidgetKind> = match active {
            PickerCategory::All => vec![WidgetKind::DevProjects, WidgetKind::Notes, WidgetKind::Music],
            PickerCategory::Tools => vec![WidgetKind::DevProjects],
            PickerCategory::Life => vec![WidgetKind::Notes, WidgetKind::Music],
            PickerCategory::AddApps => Vec::new(),
        };
        let section_title = match active {
            PickerCategory::All => "推荐小组件".to_string(),
            PickerCategory::Tools => "效率工具 · 小组件预览".to_string(),
            PickerCategory::Life => "记录与音乐 · 小组件预览".to_string(),
            PickerCategory::AddApps => "可添加的应用".to_string(),
        };
        let mut main = col().w_full().gap(12.0);
        if active == PickerCategory::AddApps {
            main = main.child(app_drawer_list(s));
        } else {
            let mut preview_grid = col().w_full().gap(16.0);
            for chunk in kinds.chunks(2) {
                let mut line = row().w_full().gap(16.0).items_start();
                for kind in chunk {
                    line = line.child(preview_card(s, *kind));
                }
                if chunk.len() < 2 {
                    line = line.child(spacer());
                }
                preview_grid = preview_grid.child(line);
            }
            main = main.child(preview_grid);
            if !s.plugins.enabled_widgets().is_empty() {
                main = main.child(plugin_section(s).mt(16.0));
            }
        }
        let reset_hint = if available_count > 0 && active != PickerCategory::AddApps {
            format!("有 {available_count} 个已安装应用未在桌面 · 可在「添加应用」中添加")
        } else {
            String::new()
        };
        col().key("picker-recommended-tab").w_full().gap(0.0)
            .child(cats)
            .child(
                row().w_full().pb(8.0).items_center().justify_between()
                    .child(text(section_title).font(TextStyle::new(13.0, 700.0)).color(text2()))
                    .child(text(reset_hint).font(T_MICRO).color(muted())),
            )
            .child(main)
    };
    let body_scroll = col().key("picker-body").w_full().grow(1.0).min_h(0.0)
        .pl(24.0).pr(24.0).pb(20.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(body);

    let sheet = col().key("widget-picker")
        .role("dialog")
        .label("添加小部件")
        .w(1040.0)
        .h(760.0)
        .radius(30.0)
        .fill(modal_bg())
        .linear_gradient(std::f32::consts::PI, [(0.0, modal_bg()), (1.0, modal_bg_deep())])
        .border(1.0, overlay(0.12))
        .shadow(22.0, 60.0, black(0.50))
        .child(grip)
        .child(header)
        .child(tabs)
        .child(body_scroll);

    col().key("widget-picker-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .justify_end()
        .items_center()
        .child(sheet)
}
