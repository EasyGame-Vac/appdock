//! 统一「添加」面板：软件与小组件合并到同一个面板、同一套图标网格。
//! - 顶部固定：标题、统一搜索框（过滤软件 + 小组件）、分段筛选（全部 / 软件 / 小组件）。
//! - 结果区：图标卡片网格，切换筛选条件只替换结果，不换面板。
//! - 点击软件卡片：加入桌面，卡片变为「已在桌面」禁用态，面板保持打开可连续添加。
//! - 点击小组件卡片：添加组件，面板保持打开，卡片显示已添加数量；系统功能卡只允许添加一次。

use appdock_core::AppItem;
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, LoopSpec, ScrollSpec, Tx, col, el, icon, row, text, text_input};

use crate::AppState;
use crate::components::common::accent_ink;
use crate::console::{PickerFilter, WidgetKind};
use crate::icons;
use crate::theme::*;

fn accent_color() -> Color {
    crate::theme::accent()
}

/// 图标网格卡片的最小列宽（用于 auto_fill_columns 自适应列数）。
const CARD_MIN_W: f32 = 150.0;

pub fn widget_picker_backdrop() -> El {
    el().key("widget-picker-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.48))
        .transition(backdrop_fade())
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

/// 分段筛选按钮：全部 / 软件 / 小组件。
fn filter_tab(filter: PickerFilter, count: usize, active: bool) -> El {
    let (key, label) = match filter {
        PickerFilter::All => ("picker-filter-all", "全部"),
        PickerFilter::Apps => ("picker-filter-apps", "软件"),
        PickerFilter::Widgets => ("picker-filter-widgets", "小组件"),
    };
    el().key(key)
        .role("button")
        .label(format!("筛选：{label}"))
        .checked(active)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(32.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .justify_center()
        .radius(8.0)
        .fill(if active { panel_bg() } else { Color::TRANSPARENT })
        .border(1.0, if active { overlay(0.10) } else { Color::TRANSPARENT })
        .hover_fill(if active { panel_bg() } else { overlay(0.05) })
        .press_scale(0.97)
        .on_press(move |s: &mut AppState, tx: &mut Tx| s.console_set_picker_filter(filter, tx))
        .child(
            text(label)
                .font(T_BTN)
                .color(if active { foreground() } else { muted() }),
        )
        .child(
            text(count.to_string())
                .font(TextStyle::new(10.5, 600.0))
                .color(if active { accent_ink(accent_color()) } else { muted() }),
        )
}

/// 卡片上的操作提示胶囊：仅做状态展示，整卡可点击；`enabled` 表示该卡片当前可添加。
fn action_hint(label: &'static str, enabled: bool, primary: bool) -> El {
    let accent = accent_color();
    el().h(28.0)
        .px(12.0)
        .radius(8.0)
        .center()
        .fill(if !enabled {
            overlay(0.06)
        } else if primary {
            accent
        } else {
            accent.alpha(0.14)
        })
        .border(
            1.0,
            if !enabled {
                overlay(0.08)
            } else if primary {
                accent
            } else {
                accent.alpha(0.35)
            },
        )
        .opacity(if enabled { 1.0 } else { 0.65 })
        .inert()
        .child(
            text(label)
                .font(T_BADGE)
                .color(if !enabled {
                    muted()
                } else if primary {
                    Color::WHITE
                } else {
                    accent_ink(accent)
                }),
        )
}

/// 软件卡片：图标 + 名称 + 分类/发布者 + 底部状态按钮，整卡点击添加。
fn app_card(s: &AppState, app: &AppItem, on_desktop: bool, on_dock: bool) -> El {
    let app_id = app.id.clone();
    let publisher = app.publisher.trim();
    let meta = if publisher.is_empty() {
        appdock_core::category_label(app.category).to_string()
    } else {
        format!("{} · {}", publisher, appdock_core::category_label(app.category))
    };
    let (button_label, button_enabled, primary) = if on_desktop {
        ("已在桌面", false, false)
    } else if on_dock {
        ("移回桌面", true, false)
    } else {
        ("添加到桌面", true, true)
    };
    let mut card = col().key(format!("picker-app-{}", app.id))
        .w_full()
        .h(176.0)
        .padding(12.0)
        .gap(8.0)
        .items_center()
        .justify_start()
        .radius(14.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.07))
        .hover_fill(overlay(0.05))
        .hover_border(overlay(0.14));
    if !on_desktop {
        card = card
            .role("button")
            .label(format!("把 {} 添加到桌面", app.name))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .press_scale(0.97)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                s.console_add_app_to_desktop(&app_id);
            });
    } else {
        card = card.opacity(0.72);
    }
    card = card
        .child(crate::art::app_icon_tile(s, app, 52.0, 14.0, 18.0))
        .child(
            text(app.name.clone())
                .font(T_CARD_NAME)
                .color(foreground())
                .align(Align::Center)
                .w_full()
                .truncate(),
        )
        .child(
            text(meta)
                .font(T_MICRO)
                .color(muted())
                .align(Align::Center)
                .w_full()
                .truncate(),
        )
        .child(el().grow(1.0).min_h(0.0))
        .child(action_hint(button_label, button_enabled, primary));
    card
}

/// 小组件卡片：图标 + 名称 + 来源 + 已添加数量 + 底部状态按钮，整卡点击添加。
fn widget_card(
    key: String,
    ic: &'static rune::Icon,
    color: Color,
    title: String,
    sub: String,
    button: El,
    enabled: bool,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let mut card = col().key(key)
        .w_full()
        .h(176.0)
        .padding(12.0)
        .gap(8.0)
        .items_center()
        .justify_start()
        .radius(14.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.07))
        .hover_fill(overlay(0.05))
        .hover_border(overlay(0.14));
    if enabled {
        card = card
            .role("button")
            .label(format!("添加小组件 {title}"))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .press_scale(0.97)
            .on_press(on_press);
    } else {
        card = card.opacity(0.72);
    }
    card.child(
        el().size(52.0, 52.0)
            .radius(15.0)
            .fill(color.alpha(0.12))
            .border(1.0, color.alpha(0.18))
            .center()
            .child(icon(ic, 24.0).color(accent_ink(color))),
    )
    .child(
        text(title)
            .font(T_CARD_NAME)
            .color(foreground())
            .align(Align::Center)
            .w_full()
            .truncate(),
    )
    .child(
        text(sub)
            .font(T_MICRO)
            .color(muted())
            .align(Align::Center)
            .w_full()
            .truncate(),
    )
    .child(el().grow(1.0).min_h(0.0))
    .child(button)
}

/// 网格容器：自适应列数的等宽卡片网格。
fn card_grid() -> El {
    el().key("picker-grid")
        .w_full()
        .auto_fill_columns(CARD_MIN_W)
        .gap(10.0)
        .items_start()
        .transition(rise_transition())
}

fn empty_state(ic: &'static rune::Icon, title: String, clear_search: bool) -> El {
    let mut box_col = col()
        .w_full()
        .h(200.0)
        .items_center()
        .justify_center()
        .gap(10.0)
        .child(icon(ic, 24.0).color(muted()))
        .child(
            text(title)
                .font(T_SECTION)
                .color(foreground())
                .align(Align::Center)
                .wrap(),
        );
    if clear_search {
        box_col = box_col.child(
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
        );
    }
    box_col
}

/// 软件结果网格；软件尚未扫描完成时给出加载 / 失败 / 扫描入口。
fn apps_grid(s: &AppState, query: &str) -> El {
    let dock = &s.dock;
    if dock.scanning && dock.items.is_empty() {
        return col().w_full().h(200.0).items_center().justify_center().gap(10.0)
            .child(
                icon(&icons::REFRESH, 26.0)
                    .color(muted())
                    .looping(LoopSpec::rotation(0.9).essential(true)),
            )
            .child(text("正在扫描本机软件…").font(T_SECTION).color(foreground()));
    }
    if dock.items.is_empty() {
        if let Some(err) = dock.last_error.clone() {
            return col().w_full().h(200.0).items_center().justify_center().gap(10.0)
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
        return col().w_full().h(200.0).items_center().justify_center().gap(10.0)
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

    let mut apps: Vec<&AppItem> = dock.active().collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    let filtered: Vec<&AppItem> = apps
        .into_iter()
        .filter(|a| {
            query.is_empty()
                || a.name.to_lowercase().contains(query)
                || a.publisher.to_lowercase().contains(query)
                || a.id.to_lowercase().contains(query)
                || appdock_core::category_label(a.category).to_lowercase().contains(query)
        })
        .collect();

    if filtered.is_empty() {
        return empty_state(
            &icons::SEARCH,
            format!("没有找到与“{}”匹配的软件", query),
            !query.is_empty(),
        );
    }
    let mut grid = card_grid();
    for app in &filtered {
        grid = grid.child(app_card(
            s,
            app,
            s.console.app_on_desktop(&app.id),
            s.console.is_pinned(&app.id),
        ));
    }
    grid
}

/// 小组件结果网格：内置小组件、系统功能卡、插件小组件。
fn widgets_grid(s: &AppState, query: &str) -> El {
    let accent = accent_color();
    let matches = |title: &str, extra: &str| {
        query.is_empty()
            || title.to_lowercase().contains(query)
            || extra.to_lowercase().contains(query)
    };
    let mut grid = card_grid();
    let mut shown = 0usize;

    for kind in WidgetKind::ALL {
        if !matches(kind.title(), kind.description()) {
            continue;
        }
        shown += 1;
        let count = s
            .console
            .items
            .iter()
            .filter(|i| i.kind.widget_plugin() == Some(kind))
            .count();
        let (color, ic): (Color, &'static rune::Icon) = match kind {
            WidgetKind::DevProjects => (hex(0x10b981), &icons::TERMINAL),
            WidgetKind::Music => (hex(0xa855f7), &icons::MUSIC),
            WidgetKind::MediaSession => (hex(0x0ea5e9), &icons::MEDIA),
        };
        let sub = if count > 0 {
            format!("已添加 {count} 个")
        } else {
            "尚未添加".to_string()
        };
        grid = grid.child(widget_card(
            format!("picker-widget-{}", kind.key()),
            ic,
            color,
            kind.title().to_string(),
            sub,
            action_hint("+ 添加", true, true),
            true,
            move |s, _tx| {
                s.console_add_widget(kind);
            },
        ));
    }

    // 「系统功能」已降级为可选小组件。
    let system_present = s.console.has_system();
    if matches("系统功能", "聚焦搜索 快捷入口") {
        shown += 1;
        grid = grid.child(widget_card(
            "picker-widget-system".into(),
            &icons::GRID,
            hex(0x0ea5e9),
            "系统功能".into(),
            if system_present {
                "已添加".into()
            } else {
                "尚未添加".into()
            },
            action_hint(
                if system_present { "已添加" } else { "+ 添加" },
                !system_present,
                true,
            ),
            !system_present,
            |s, _tx| s.console_add_system(),
        ));
    }

    for (manifest, widget) in s.plugins.enabled_widgets() {
        if !matches(&widget.title, &format!("{} {}", manifest.name, widget.description)) {
            continue;
        }
        shown += 1;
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
            format!("来自 {} · 已添加 {count} 个", manifest.name)
        } else {
            format!("来自 {}", manifest.name)
        };
        let plugin_id = manifest.id.clone();
        let widget_id = widget.id.clone();
        grid = grid.child(widget_card(
            format!("picker-plugin-{plugin_id}-{widget_id}"),
            plugin_icon(&widget.icon),
            accent,
            widget.title.clone(),
            sub,
            action_hint("+ 添加", true, true),
            true,
            move |s, _tx| {
                s.console_add_plugin_widget(&plugin_id, &widget_id);
            },
        ));
    }

    if shown == 0 {
        return empty_state(
            &icons::SEARCH,
            format!("没有找到与“{}”匹配的小组件", query),
            !query.is_empty(),
        );
    }
    grid
}

fn picker_counts(s: &AppState) -> (usize, usize) {
    let apps = s.dock.active().count();
    let widgets = WidgetKind::ALL.len() + 1 + s.plugins.enabled_widgets().len();
    (apps, widgets)
}

fn picker_sheet(s: &AppState, sheet_w: f32, sheet_h: f32) -> El {
    let filter = s.console.picker_filter;
    let query = s.console.picker_search.text.trim().to_lowercase();
    let (app_count, widget_count) = picker_counts(s);
    let total_count = app_count + widget_count;

    let header = row().w_full().h(52.0).px(22.0).pt(6.0).items_center().justify_between()
        .child(el().size(32.0, 32.0))
        .child(
            text("添加")
                .font(TextStyle::new(16.5, 700.0))
                .color(foreground()),
        )
        .child(close_picker_button());

    let search = text_input(&s.console.picker_search, TextStyle::new(13.0, 500.0))
        .key("picker-search")
        .label("搜索软件或小组件")
        .placeholder("搜索软件或小组件…", muted())
        .color(foreground())
        .h(40.0)
        .w_full()
        .px(12.0)
        .align_y(Align::Center)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.08))
        .radius(10.0)
        .on_edit(|s: &mut AppState| &mut s.console.picker_search);

    let filters = row().w_full().items_center()
        .child(
            row().w(400.0).h(38.0).padding(3.0).gap(3.0).items_center().radius(10.0)
                .fill(overlay(0.05)).border(1.0, overlay(0.06))
                .child(filter_tab(PickerFilter::All, total_count, filter == PickerFilter::All))
                .child(filter_tab(PickerFilter::Apps, app_count, filter == PickerFilter::Apps))
                .child(filter_tab(PickerFilter::Widgets, widget_count, filter == PickerFilter::Widgets)),
        );

    let controls = col().key("picker-controls").w_full().px(22.0).pb(12.0).gap(10.0)
        .child(search)
        .child(filters);

    let mut body = col().key("picker-results").w_full().gap(14.0).transition(rise_transition());
    if matches!(filter, PickerFilter::All | PickerFilter::Apps) {
        body = body.child(
            col().w_full().gap(8.0)
                .child(
                    text(format!("软件 · {app_count}"))
                        .font(TextStyle::new(12.0, 700.0))
                        .color(text2()),
                )
                .child(apps_grid(s, &query)),
        );
    }
    if matches!(filter, PickerFilter::All | PickerFilter::Widgets) {
        body = body.child(
            col().w_full().gap(8.0)
                .child(
                    text(format!("小组件 · {widget_count}"))
                        .font(TextStyle::new(12.0, 700.0))
                        .color(text2()),
                )
                .child(widgets_grid(s, &query)),
        );
    }

    // 固定头部：标题、统一搜索、分段筛选；只有结果区滚动。
    let fixed_header = col().key("picker-header").w_full()
        .child(header)
        .child(controls);

    let body_scroll = col().key("picker-body").w_full().grow(1.0).min_h(0.0)
        .pl(22.0).pr(22.0).pb(20.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(body);

    col().key("widget-picker")
        .role("dialog")
        .label("添加")
        .w(sheet_w)
        .h(sheet_h)
        .min_h(0.0)
        .radius(20.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(22.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .child(fixed_header)
        .child(body_scroll)
}

pub fn widget_picker(s: &AppState, viewport: Viewport) -> El {
    let (sheet_w, sheet_h) = viewport.fit_dialog(1020.0, 720.0);
    let sheet = picker_sheet(s, sheet_w, sheet_h);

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

// A child of Explorer does not own the foreground top-level window. Give the
// picker its own activatable HWND and IME context, sharing only the app state.
fn picker_window_view(s: &AppState, cx: &mut rune::Cx<AppState>) -> El {
    let (w, h) = cx.window_size();
    el().w_full().h_full().fill(modal_bg()).child(picker_sheet(s, w, h))
}

fn picker_poll(s: &mut AppState, _: f64, tx: &mut Tx) -> bool {
    if !s.console.picker_open {
        tx.close_window();
        return false;
    }
    if std::mem::take(&mut s.console.desktop_session.focus_picker) {
        tx.focus("picker-search", true);
        return true;
    }
    false
}

fn picker_failed(s: &mut AppState, reason: &str, _: &mut Tx) {
    s.console_close_picker();
    let _ = s.notify(crate::Notice::error(crate::ActivitySource::host("控制台"),
        "打开添加面板失败", "无法打开添加面板，请查看活动中心", reason.to_owned()).key("desktop-picker"));
}

impl AppState {
    pub fn show_picker(&mut self, tx: &mut Tx) {
        let embedded_host = self.embedded_desktop
            || self.console.desktop_session.host() == crate::desktop_host::Host::WorkArea;
        if !embedded_host {
            self.console_open_picker();
            tx.focus("picker-search", true);
            return;
        }
        if let Some(window) = &self.console.desktop_session.picker_window {
            self.console.picker_open = true;
            self.console.desktop_session.focus_picker = true;
            window.open();
            return;
        }
        let screen = if self.embedded_desktop {
            let mut screens = rune::displays().into_iter().filter(|d| !d.primary);
            let (Some(screen), None) = (screens.next(), screens.next()) else {
                return picker_failed(self, "无法确定唯一副屏", tx);
            };
            screen
        } else {
            let Some(screen) = self.target_display() else {
                return picker_failed(self, "未检测到可用显示器", tx);
            };
            screen
        };
        let ((x, y), (width, height)) = screen.work_area();
        let scale = screen.scale;
        let w = ((1020.0 * scale) as u32).min(width.saturating_sub(32));
        let h = ((720.0 * scale) as u32).min(height.saturating_sub(32));
        if w == 0 || h == 0 { return picker_failed(self, "目标屏幕工作区过小", tx); }
        let mut options = rune::WindowOptions::default();
        options.borderless = true;
        options.resizable = false;
        options.min_size = Some((0.0, 0.0));
        options.physical_size = Some((w,h));
        options.position = Some((x+((width-w)/2) as i32, y+(height-h) as i32));
        let spec = rune::SharedWindowSpec::new("desktop-picker", "AppDock · 添加", (1020.0,720.0), picker_window_view)
            .options(options)
            .poll(picker_poll)
            .on_key(|s, event, tx| {
                if !matches!(event.key, rune::Key::Escape) {return false;}
                s.console_close_picker();
                tx.close_window();
                true
            })
            .on_open_failed(picker_failed)
            .on_close(|s, _| {
                s.console.desktop_session.picker_window = None;
                s.console.desktop_session.focus_picker = false;
                s.console_close_picker();
            });
        self.console_open_picker();
        self.console.desktop_session.focus_picker = true;
        self.console.desktop_session.picker_window = Some(tx.open_shared_window(spec));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_ime_preedit_commit_and_close() {
        let mut s=AppState::default();
        s.console_open_picker();
        s.console.desktop_session.focus_picker=true;
        let mut rt=rune::Runtime::new(s,picker_window_view,(1020.0,720.0),rune::Env::new(true,1.0));
        rt.set_window_key(Some("desktop-picker"));
        rt.frame(0.0);
        rt.update(|s,tx| {picker_poll(s,0.0,tx);});
        rt.frame(0.016);
        rt.ime(rune::Ime::Preedit("weixin".into(),Some((6,6)),vec![]));
        rt.frame(0.016);
        rt.ime(rune::Ime::Commit("微信".into()));
        rt.frame(0.016);
        assert_eq!(rt.state.console.picker_search.text,"微信");
        rt.state.console_close_picker();
        assert!(rt.state.console.picker_search.text.is_empty());
    }
}
