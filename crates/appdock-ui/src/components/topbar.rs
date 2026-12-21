//! 顶栏：仅保留左上角全局页面切换下拉，其余功能归属各自页面。

use rune::{Color, Cursor, El, Icon, Tx, col, el, icon, row, spacer, text};

use crate::components::common::accent_ink;
use crate::components::console::widgets::plugin_icon;
use crate::icons;
use crate::theme::*;
use crate::AppState;

pub fn topbar(s: &AppState) -> El {
    /* ---------- 左上角：切换全局内容下拉（内置页面与插件页面统一登记） ---------- */
    let pages = s.pages();
    let current_page = pages.iter().find(|entry| s.is_page_active(entry));
    let current_label = current_page
        .map(|entry| entry.title.clone())
        .unwrap_or_else(|| "控制台".into());
    let current_sub = current_page
        .map(|entry| {
            if entry.is_builtin() {
                "内置页面".to_string()
            } else {
                entry.subtitle.clone()
            }
        })
        .unwrap_or_else(|| "内置页面".into());
    let current_icon: &'static Icon = current_page
        .map(|entry| plugin_icon(&entry.icon))
        .unwrap_or(&icons::CONSOLE);
    let accent = crate::theme::accent();

    let page_switch = row()
        .key("nav-dropdown")
        .role("button")
        .label(format!("切换页面：{current_label}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w(236.0)
        .h(40.0)
        .px(7.0)
        .gap(9.0)
        .items_center()
        .radius(11.0)
        .fill(overlay(if s.nav_menu_open { 0.08 } else { 0.045 }))
        .border(
            1.0,
            if s.nav_menu_open {
                accent.alpha(0.36)
            } else {
                overlay(0.08)
            },
        )
        .hover_fill(overlay(0.08))
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.nav_menu_open = !s.nav_menu_open;
        })
        .child(
            el().size(28.0, 28.0)
                .radius(8.0)
                .fill(if s.nav_menu_open {
                    accent.alpha(0.16)
                } else {
                    accent.alpha(0.10)
                })
                .center()
                .child(icon(current_icon, 15.0).color(accent_ink(accent))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(current_label)
                        .font(T_NAV)
                        .color(foreground())
                        .truncate(),
                )
                .child(text(current_sub).font(T_MICRO).color(muted()).truncate()),
        )
        .child(icon(&icons::CHEVRON_DOWN, 14.0).color(muted()));

    row()
        .key("topbar")
        .w_full()
        .h(56.0)
        .px(18.0)
        .gap(14.0)
        .items_center()
        .fill(topbar_bg().alpha(0.86))
        .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.08))
        .child(page_switch)
        .child(spacer())
}

pub fn nav_menu_backdrop() -> El {
    el().key("nav-menu-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(Color::TRANSPARENT)
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.nav_menu_open = false;
        })
}

fn nav_menu_item(
    key: String,
    ic: &'static Icon,
    title: String,
    subtitle: Option<String>,
    selected: bool,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let accent = crate::theme::accent();
    let mut body = col().grow(1.0).min_w(0.0).gap(1.0).child(
        text(title.clone())
            .font(T_NAV)
            .color(foreground())
            .truncate(),
    );
    if let Some(subtitle) = subtitle {
        body = body.child(
            text(subtitle)
                .font(T_MICRO)
                .color(muted())
                .truncate(),
        );
    }
    let mut item = row()
        .key(key)
        .role("button")
        .label(title)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(48.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(9.0)
        .fill(if selected {
            accent.alpha(0.09)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(overlay(0.055))
        .on_press(on_press)
        .child(
            el().size(30.0, 30.0)
                .radius(8.0)
                .fill(if selected {
                    accent.alpha(0.15)
                } else {
                    overlay(0.045)
                })
                .center()
                .child(icon(ic, 15.0).color(if selected {
                    accent_ink(accent)
                } else {
                    text2()
                })),
        )
        .child(body);
    if selected {
        item = item.child(icon(&icons::CHECK, 14.0).color(accent_ink(accent)));
    }
    item
}

pub fn nav_menu(s: &AppState) -> El {
    let mut list = col().w_full().gap(2.0);
    for entry in s.pages() {
        let selected = s.is_page_active(&entry);
        let ic = plugin_icon(&entry.icon);
        let callback_entry = entry.clone();
        list = list.child(nav_menu_item(
            format!("nav-menu-{}", entry.id),
            ic,
            entry.title.clone(),
            Some(entry.subtitle.clone()),
            selected,
            move |s: &mut AppState, _tx: &mut Tx| {
                s.open_page_entry(&callback_entry);
            },
        ));
    }
    list = list
        .child(el().w_full().h(1.0).my(4.0).fill(overlay(0.08)))
        .child(nav_menu_item(
            "nav-menu-settings".into(),
            &icons::GEAR,
            "设置".into(),
            Some("外观、更新与插件".into()),
            s.settings_open,
            |s: &mut AppState, _tx: &mut Tx| {
                s.nav_menu_open = false;
                s.console.picker_open = false;
                s.dock.close_drawer();
                s.settings_open = true;
            },
        ));

    col()
        .key("nav-menu")
        .role("dialog")
        .label("切换页面")
        .pin(Some(18.0), Some(64.0), None, None)
        .w(272.0)
        .padding(6.0)
        .gap(2.0)
        .radius(14.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(18.0, 48.0, black(if is_dark() { 0.50 } else { 0.18 }))
        .child(
            row()
                .w_full()
                .h(28.0)
                .px(8.0)
                .items_center()
                .justify_between()
                .child(text("全局页面").font(T_SIDE_LABEL).color(muted()))
                .child(text("Esc").font(T_KBD).color(muted())),
        )
        .child(list)
}
