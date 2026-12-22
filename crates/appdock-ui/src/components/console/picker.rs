//! 统一「添加」面板：小组件 / 应用两个 Tab。
//! - 小组件页：内置小组件、可选「系统功能」卡片、插件小组件；点击添加后关闭面板。
//! - 应用页：搜索已安装软件，点击「添加」后条目变为「已添加」禁用态，面板保持打开可连续添加。

use appdock_core::AppItem;
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, LoopSpec, ScrollSpec, Tx, col, el, icon, row, text, text_input};

use crate::AppState;
use crate::components::common::accent_ink;
use crate::console::{PickerTab, WidgetKind};
use crate::icons;
use crate::theme::*;

fn accent_color() -> Color {
    crate::theme::accent()
}

pub fn widget_picker_backdrop() -> El {
    el().key("widget-picker-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.48))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.console_close_picker())
}

fn close_picker_button() -> El {
    el().key("widget-picker-close")
        .role("button")
        .label("关闭添加面板")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(32.0, 32.0)
        .radius(9.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.08))
        .press_scale(0.94)
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.console_close_picker())
        .child(icon(&icons::CLOSE, 15.0).color(text2()))
}

fn tab_button(label: &'static str, active: bool, tab: PickerTab) -> El {
    let key = match tab {
        PickerTab::Widgets => "picker-tab-widgets",
        PickerTab::Apps => "picker-tab-apps",
    };
    el().key(key)
        .role("button")
        .label(format!("切换到{label}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(32.0)
        .radius(8.0)
        .center()
        .fill(if active { panel_bg() } else { Color::TRANSPARENT })
        .border(1.0, if active { overlay(0.08) } else { Color::TRANSPARENT })
        .hover_fill(if active { panel_bg() } else { overlay(0.04) })
        .on_press(move |s: &mut AppState, tx: &mut Tx| s.console_set_picker_tab(tab, tx))
        .child(
            text(label)
                .font(T_BTN)
                .color(if active { foreground() } else { muted() }),
        )
}

fn add_pill(label: &'static str, enabled: bool, on_press: impl Fn(&mut AppState, &mut Tx) + 'static) -> El {
    let base = el().h(30.0)
        .px(12.0)
        .radius(8.0)
        .center()
        .fill(if enabled { accent_color() } else { overlay(0.06) })
        .border(1.0, if enabled { accent_color() } else { overlay(0.08) })
        .child(
            text(label)
                .font(T_BADGE)
                .color(if enabled { Color::WHITE } else { muted() }),
        );
    if enabled {
        base.role("button")
            .label(label)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .hover_brightness(1.06)
            .press_scale(0.96)
            .on_press(on_press)
    } else {
        base.opacity(0.65)
    }
}

fn widget_row(
    key: String,
    ic: &'static rune::Icon,
    color: Color,
    title: String,
    desc: String,
    sub: String,
    button: El,
) -> El {
    row().key(key)
        .w_full()
        .h(84.0)
        .px(14.0)
        .gap(12.0)
        .items_center()
        .radius(14.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.07))
        .child(
            el().size(44.0, 44.0)
                .radius(12.0)
                .fill(color.alpha(0.12))
                .border(1.0, color.alpha(0.18))
                .center()
                .child(icon(ic, 21.0).color(accent_ink(color))),
        )
        .child(
            col().grow(1.0).min_w(0.0).gap(2.0)
                .child(text(title).font(T_CARD_NAME).color(foreground()).truncate())
                .child(text(desc).font(T_MICRO).color(muted()).truncate())
                .child(text(sub).font(T_MICRO).color(muted()).truncate()),
        )
        .child(button)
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

fn widgets_tab(s: &AppState) -> El {
    let accent = accent_color();
    let mut main = col().w_full().gap(10.0);

    main = main.child(
        text("内置小组件")
            .font(TextStyle::new(12.0, 700.0))
            .color(text2())
            .pt(4.0),
    );
    for kind in WidgetKind::ALL {
        let count = s
            .console
            .items
            .iter()
            .filter(|i| i.kind.widget_plugin() == Some(kind))
            .count();
        let (color, ic): (Color, &'static rune::Icon) = match kind {
            WidgetKind::DevProjects => (hex(0x10b981), &icons::TERMINAL),
            WidgetKind::Notes => (hex(0xf59e0b), &icons::NOTE),
            WidgetKind::Music => (hex(0xa855f7), &icons::MUSIC),
            WidgetKind::MediaSession => (hex(0x0ea5e9), &icons::MEDIA),
        };
        let sub = if count > 0 {
            format!("已添加 {count} 个")
        } else {
            "尚未添加".to_string()
        };
        main = main.child(widget_row(
            format!("picker-widget-{}", kind.key()),
            ic,
            color,
            kind.title().to_string(),
            kind.description().to_string(),
            sub,
            add_pill(if count > 0 { "再添加" } else { "+ 添加" }, true, move |s, _tx| {
                s.console_add_widget(kind);
            }),
        ));
    }

    // 「系统功能」已降级为可选小组件。
    let system_present = s.console.has_system();
    main = main.child(widget_row(
        "picker-widget-system".into(),
        &icons::GRID,
        hex(0x0ea5e9),
        "系统功能".into(),
        "扫描软件、检查更新、更新中心、主题、配置目录与项目仓库快捷入口".into(),
        if system_present {
            "已添加".into()
        } else {
            "可选小组件，不再默认预置".into()
        },
        add_pill(
            if system_present { "已添加" } else { "+ 添加" },
            !system_present,
            |s, _tx| s.console_add_system(),
        ),
    ));

    let external = s.plugins.enabled_widgets();
    if !external.is_empty() {
        main = main.child(
            text("插件小组件")
                .font(TextStyle::new(12.0, 700.0))
                .color(text2())
                .pt(8.0),
        );
        for (manifest, widget) in external {
            let count = s
                .console
                .items
                .iter()
                .filter(|i| {
                    matches!(
                        &i.kind,
                        crate::console::DeskItemKind::Plugin { plugin_id, widget_id }
                            if plugin_id == &manifest.id && widget_id == &widget.id
                    )
                })
                .count();
            let sub = if count > 0 {
                format!("已添加 {count} 个 · 来自 {}", manifest.name)
            } else {
                format!(
                    "{} · 来自 {}",
                    if widget.description.trim().is_empty() {
                        "插件组件"
                    } else {
                        widget.description.as_str()
                    },
                    manifest.name
                )
            };
            let plugin_id = manifest.id.clone();
            let widget_id = widget.id.clone();
            main = main.child(widget_row(
                format!("picker-plugin-{plugin_id}-{widget_id}"),
                plugin_icon(&widget.icon),
                accent,
                widget.title.clone(),
                widget.description.clone(),
                sub,
                add_pill("+ 添加", true, move |s, _tx| {
                    s.console_add_plugin_widget(&plugin_id, &widget_id);
                }),
            ));
        }
    }
    el().key("picker-widgets-tab")
        .w_full()
        .transition(rise_transition())
        .child(main)
}

fn app_row(s: &AppState, app: &AppItem, on_desktop: bool) -> El {
    let app_id = app.id.clone();
    let publisher = app.publisher.trim().to_string();
    let meta = if publisher.is_empty() {
        appdock_core::category_label(app.category).to_string()
    } else {
        format!("{} · {}", publisher, appdock_core::category_label(app.category))
    };
    row().key(format!("picker-app-{}", app.id))
        .w_full()
        .h(56.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(11.0)
        .fill(overlay(0.02))
        .border(1.0, overlay(0.06))
        .child(crate::art::app_icon_tile(s, app, 34.0, 9.0, 12.0))
        .child(
            col().grow(1.0).min_w(0.0).gap(1.0)
                .child(text(app.name.clone()).font(T_CARD_NAME).color(foreground()).truncate())
                .child(text(meta).font(T_MICRO).color(muted()).truncate()),
        )
        .child(add_pill(
            if on_desktop { "已添加" } else { "添加" },
            !on_desktop,
            move |s, _tx| s.console_add_app_to_desktop(&app_id),
        ))
}

fn apps_tab(s: &AppState) -> El {
    let dock = &s.dock;
    if dock.scanning && dock.items.is_empty() {
        return col().w_full().h(240.0).items_center().justify_center().gap(10.0)
            .child(
                icon(&icons::REFRESH, 26.0)
                    .color(muted())
                    .looping(LoopSpec::rotation(0.9).essential(true)),
            )
            .child(
                text("正在扫描本机软件…")
                    .font(T_SECTION)
                    .color(foreground()),
            );
    }
    if dock.items.is_empty() {
        if let Some(err) = dock.last_error.clone() {
            return col().w_full().h(240.0).items_center().justify_center().gap(10.0)
                .child(icon(&icons::SHIELD, 26.0).color(danger_soft()))
                .child(text("软件扫描失败").font(T_SECTION).color(foreground()))
                .child(
                    text(err)
                        .font(T_SMALL)
                        .color(text2())
                        .align(Align::Center)
                        .wrap()
                        .max_w(460.0),
                )
                .child(
                    el().key("picker-rescan")
                        .role("button")
                        .label("重新扫描软件")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(36.0)
                        .px(16.0)
                        .radius(9.0)
                        .fill(accent_color())
                        .center()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.scan())
                        .child(text("重新扫描").font(T_BTN).color(Color::WHITE)),
                );
        }
        return col().w_full().h(240.0).items_center().justify_center().gap(10.0)
            .child(icon(&icons::GRID, 26.0).color(muted()))
            .child(text("还没有扫描到软件").font(T_SECTION).color(foreground()))
            .child(
                el().key("picker-scan")
                    .role("button")
                    .label("扫描本机软件")
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(36.0)
                    .px(16.0)
                    .radius(9.0)
                    .fill(accent_color())
                    .center()
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.dock.scan())
                    .child(text("扫描本机软件").font(T_BTN).color(Color::WHITE)),
            );
    }

    let query = s.console.picker_search.text.trim().to_lowercase();
    let mut apps: Vec<&AppItem> = dock.active().collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    let total = apps.len();
    let on_desktop_count = apps
        .iter()
        .filter(|a| s.console.app_on_desktop(&a.id))
        .count();
    let filtered: Vec<&AppItem> = apps
        .into_iter()
        .filter(|a| {
            query.is_empty()
                || a.name.to_lowercase().contains(&query)
                || a.publisher.to_lowercase().contains(&query)
                || a.id.to_lowercase().contains(&query)
                || appdock_core::category_label(a.category).to_lowercase().contains(&query)
        })
        .collect();

    let search = text_input(&s.console.picker_search, TextStyle::new(13.0, 500.0))
        .key("picker-app-search")
        .label("搜索已安装软件")
        .placeholder("搜索软件名称、发布者或 ID…", muted())
        .color(foreground())
        .h(40.0)
        .w_full()
        .px(12.0)
        .align_y(Align::Center)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.08))
        .radius(10.0)
        .on_edit(|s: &mut AppState| &mut s.console.picker_search);

    let mut list = col().w_full().gap(6.0);
    if filtered.is_empty() {
        list = list.child(
            col().w_full().h(200.0).items_center().justify_center().gap(10.0)
                .child(icon(&icons::SEARCH, 24.0).color(muted()))
                .child(
                    text(format!(
                        "没有找到与“{}”匹配的已安装软件",
                        s.console.picker_search.text.trim()
                    ))
                    .font(T_SECTION)
                    .color(foreground()),
                )
                .child(
                    el().key("picker-clear-search")
                        .role("button")
                        .label("清除搜索")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(34.0)
                        .px(14.0)
                        .radius(9.0)
                        .fill(overlay(0.06))
                        .border(1.0, overlay(0.09))
                        .hover_fill(overlay(0.10))
                        .center()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| {
                            s.console.picker_search.replace_text("");
                        })
                        .child(text("清除搜索").font(T_BTN).color(foreground())),
                ),
        );
    } else {
        for app in &filtered {
            list = list.child(app_row(s, app, s.console.app_on_desktop(&app.id)));
        }
    }

    let note = if total > 0 && on_desktop_count >= total && query.is_empty() {
        "所有已安装软件都在桌面上了"
    } else if query.is_empty() {
        "点击「添加」后条目变为「已添加」，可连续添加；关闭面板用 Esc 或右上角 ×"
    } else {
        "清除搜索可回到全部软件"
    };

    col().key("picker-apps-tab")
        .w_full()
        .gap(8.0)
        .transition(rise_transition())
        .child(search)
        .child(
            row().w_full().items_center().justify_between()
                .child(
                    text(format!("显示 {} / {} 个软件", filtered.len(), total))
                        .font(T_MICRO)
                        .color(muted()),
                )
                .child(text(note).font(T_MICRO).color(muted())),
        )
        .child(list)
}

pub fn widget_picker(s: &AppState, viewport: Viewport) -> El {
    let (sheet_w, sheet_h) = viewport.fit_dialog(1020.0, 720.0);
    let header = row().w_full().h(48.0).px(22.0).pt(6.0).items_center().justify_between()
        .child(el().size(32.0, 32.0))
        .child(
            text("添加")
                .font(TextStyle::new(16.5, 700.0))
                .color(foreground()),
        )
        .child(close_picker_button());
    let tabs = row().w_full().justify_center().pb(12.0)
        .child(
            row().w(340.0).h(38.0).padding(3.0).gap(3.0).items_center().radius(10.0)
                .fill(overlay(0.05)).border(1.0, overlay(0.06))
                .child(tab_button("小组件", s.console.picker_tab == PickerTab::Widgets, PickerTab::Widgets))
                .child(tab_button("应用", s.console.picker_tab == PickerTab::Apps, PickerTab::Apps)),
        );

    let body: El = match s.console.picker_tab {
        PickerTab::Widgets => widgets_tab(s),
        PickerTab::Apps => apps_tab(s),
    };
    let body_scroll = col().key("picker-body").w_full().grow(1.0).min_h(0.0)
        .pl(22.0).pr(22.0).pb(20.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(body);

    let sheet = col().key("widget-picker")
        .role("dialog")
        .label("添加")
        .w(sheet_w)
        .h(sheet_h)
        .min_h(0.0)
        .radius(20.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(22.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .child(header)
        .child(tabs)
        .child(body_scroll);

    col().key("widget-picker-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .justify_end()
        .items_center()
        .pb(if viewport.is_compact() {
            viewport.margin()
        } else {
            0.0
        })
        .transition(bottom_sheet_transition())
        .child(sheet)
}
