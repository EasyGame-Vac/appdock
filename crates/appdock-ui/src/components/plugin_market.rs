//! 插件市场弹窗：官方索引发现 + 直接输入 GitHub 仓库安装/更新。

use appdock_core::github::IndexEntry;
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, Icon, LoopSpec, ScrollSpec, Tx, col, el, icon, row, text, text_input};

use crate::AppState;
use crate::plugin_market::MarketTab;
use crate::theme::*;

fn accent_color() -> Color {
    crate::theme::accent()
}

fn entry_icon(name: Option<&str>) -> &'static Icon {
    match name.unwrap_or("sparkle") {
        "terminal" => &crate::icons::TERMINAL,
        "folder" => &crate::icons::FOLDER,
        "note" => &crate::icons::NOTE,
        "music" => &crate::icons::MUSIC,
        "grid" => &crate::icons::GRID,
        "info" => &crate::icons::INFO,
        "system" => &crate::icons::SYSTEM,
        _ => &crate::icons::SPARKLE,
    }
}

pub fn market_backdrop() -> El {
    el().key("market-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(scrim(0.62))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, tx: &mut Tx| s.close_plugin_market(tx))
}

fn small_button(
    key: impl Into<String>,
    label: impl Into<String>,
    enabled: bool,
    primary: bool,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let key: String = key.into();
    let label: String = label.into();
    let base = el().key(key)
        .h(32.0)
        .px(12.0)
        .radius(9.0)
        .center()
        .child(
            text(label.clone())
                .font(T_BTN)
                .color(if !enabled {
                    muted()
                } else if primary {
                    Color::WHITE
                } else {
                    foreground()
                }),
        );
    if !enabled {
        return base
            .fill(overlay(0.04))
            .border(1.0, overlay(0.06))
            .opacity(0.6);
    }
    let base = base
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .press_scale(0.97)
        .on_press(action);
    if primary {
        base.fill(accent_color())
            .border(1.0, accent_color())
            .hover_brightness(1.06)
    } else {
        base.fill(overlay(0.04))
            .border(1.0, overlay(0.07))
            .hover_fill(overlay(0.08))
    }
}

fn tab_button(label: &'static str, active: bool, tab: MarketTab) -> El {
    let key = match tab {
        MarketTab::Discover => "market-tab-discover",
        MarketTab::GitHub => "market-tab-github",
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
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.market.tab = tab;
            if tab == MarketTab::Discover && !s.market.index_loaded && !s.market.index_loading {
                s.market.refresh_index();
            }
        })
        .child(
            text(label)
                .font(T_BTN)
                .color(if active { foreground() } else { muted() }),
        )
}

fn index_row(s: &AppState, entry: &IndexEntry) -> El {
    let installed = s
        .plugins
        .plugins
        .iter()
        .find(|p| p.id() == Some(entry.id.as_str()))
        .and_then(|p| p.manifest.as_ref())
        .map(|m| m.version.clone());
    let source = entry.source.clone();
    let entry_id = entry.id.clone();
    let version_label = match (&installed, &entry.version) {
        (Some(iv), _) => format!("v{iv} · 已安装"),
        (None, Some(v)) => format!("v{v}"),
        (None, None) => String::new(),
    };
    let action_label = if installed.is_some() { "查看 / 更新" } else { "安装" };
    let mut meta = format!("{}", entry.source.repo_label());
    if !entry.author.trim().is_empty() {
        meta = format!("{} · {}", entry.author.trim(), meta);
    }
    row()
        .key(format!("market-entry-{}", entry.id))
        .w_full()
        .padding(12.0)
        .gap(11.0)
        .items_center()
        .radius(14.0)
        .fill(overlay(0.035))
        .border(1.0, overlay(0.07))
        .child(
            el().size(38.0, 38.0)
                .radius(11.0)
                .fill(accent_color().alpha(0.14))
                .border(1.0, accent_color().alpha(0.24))
                .center()
                .child(icon(entry_icon(entry.icon.as_deref()), 18.0).color(accent_color())),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(
                            text(entry.name.clone())
                                .font(T_CARD_NAME)
                                .color(foreground())
                                .truncate(),
                        )
                        .child(
                            text(version_label)
                                .font(T_MICRO)
                                .color(if installed.is_some() { ok_soft() } else { muted() })
                                .truncate(),
                        ),
                )
                .child(
                    text(if entry.description.trim().is_empty() {
                        meta.clone()
                    } else {
                        entry.description.clone()
                    })
                    .font(T_SMALL)
                    .color(text2())
                    .wrap()
                    .max_lines(2),
                )
                .child(
                    text(meta)
                        .font(T_MICRO)
                        .color(muted())
                        .truncate(),
                ),
        )
        .child(small_button(
            format!("market-install-{}", entry.id),
            action_label,
            !s.market.preview_loading && !s.market.installing,
            installed.is_none(),
            move |s, _tx| {
                s.market.start_preview(source.clone(), Some(entry_id.clone()));
            },
        ))
}

fn discover_tab(s: &AppState) -> El {
    let index_url = crate::plugin_market::PluginMarketState::index_url_label();
    let top = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(
            text(format!("索引：{index_url}"))
                .font(T_MICRO)
                .color(muted())
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .child(small_button(
            "market-index-refresh",
            if s.market.index_loading { "读取中…" } else { "刷新索引" },
            !s.market.index_loading,
            false,
            |s, _tx| s.plugin_market_refresh_index(),
        ));

    let body: El = if s.market.index_loading && s.market.index_entries.is_empty() {
        col()
            .key("market-index-loading")
            .w_full()
            .grow(1.0)
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(
                icon(&crate::icons::REFRESH, 22.0)
                    .color(muted())
                    .looping(LoopSpec::rotation(0.9).essential(true)),
            )
            .child(text("正在读取插件索引…").font(T_SMALL).color(muted()))
    } else if let Some(err) = &s.market.index_error {
        col()
            .key("market-index-error")
            .w_full()
            .grow(1.0)
            .items_center()
            .justify_center()
            .gap(8.0)
            .padding(12.0)
            .child(icon(&crate::icons::SHIELD, 24.0).color(danger_soft()))
            .child(text("读取插件索引失败").font(T_EMPTY_TITLE).color(foreground()))
            .child(
                text(err.clone())
                    .font(T_SMALL)
                    .color(text2())
                    .align(Align::Center)
                    .wrap()
                    .max_lines(4)
                    .max_w(560.0),
            )
            .child(small_button(
                "market-index-retry",
                "重试",
                true,
                false,
                |s, _tx| s.plugin_market_refresh_index(),
            ))
    } else if s.market.index_entries.is_empty() {
        col()
            .key("market-index-empty")
            .w_full()
            .grow(1.0)
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(icon(&crate::icons::SPARKLE, 24.0).color(muted()))
            .child(text("索引里还没有插件").font(T_EMPTY_TITLE).color(foreground()))
            .child(
                text("可以在「GitHub 仓库」标签页直接输入插件仓库地址安装。")
                    .font(T_SMALL)
                    .color(muted()),
            )
    } else {
        let mut list = col()
            .key("market-index-list")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(8.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            });
        for entry in &s.market.index_entries {
            list = list.child(index_row(s, entry));
        }
        list
    };

    let mut root = col()
        .key("market-discover")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .transition(rise_transition())
        .child(top);
    root = root.child(body);
    root
}

fn github_tab(s: &AppState) -> El {
    let input = text_input(&s.market.repo_input, TextStyle::new(12.5, 500.0))
        .key("market-repo-input")
        .label("GitHub 仓库地址")
        .placeholder("owner/repo 或 https://github.com/owner/repo", muted())
        .color(foreground())
        .h(36.0)
        .px(12.0)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.07))
        .radius(9.0)
        .on_edit(|s: &mut AppState| &mut s.market.repo_input)
        .on_input_change(|s: &mut AppState, _| {
            s.market.invalidate_preview();
        })
        .on_submit(|s: &mut AppState, _tx: &mut Tx| s.plugin_market_fetch_repo());

    let fetch_btn = small_button(
        "market-fetch-repo",
        if s.market.preview_loading { "读取中…" } else { "读取插件信息" },
        !s.market.preview_loading && !s.market.installing,
        true,
        |s, _tx| s.plugin_market_fetch_repo(),
    );

    let input_row = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(input)
        .child(fetch_btn);

    let hint = text("支持 owner/repo、仓库首页 URL，或 /tree/<分支>/<子目录>；会先读取仓库根目录（或子目录）的 plugin.json 预览，确认后再下载安装。")
        .font(T_MICRO)
        .color(muted())
        .wrap()
        .max_lines(2);

    let body: El = if s.market.preview_loading {
        col()
            .key("market-preview-loading")
            .w_full()
            .grow(1.0)
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(
                icon(&crate::icons::REFRESH, 22.0)
                    .color(muted())
                    .looping(LoopSpec::rotation(0.9).essential(true)),
            )
            .child(text("正在读取 plugin.json…").font(T_SMALL).color(muted()))
    } else if let Some(err) = &s.market.preview_error {
        col()
            .key("market-preview-error")
            .w_full()
            .padding(14.0)
            .gap(6.0)
            .radius(14.0)
            .fill(danger_a(0.08))
            .border(1.0, danger_a(0.24))
            .child(
                row()
                    .gap(6.0)
                    .items_center()
                    .child(icon(&crate::icons::SHIELD, 15.0).color(danger_soft()))
                    .child(text("读取插件信息失败").font(T_SIDE_ITEM).color(danger_soft())),
            )
            .child(
                text(err.clone())
                    .font(T_SMALL)
                    .color(text2())
                    .wrap()
                    .max_lines(5),
            )
    } else if let Some(preview) = &s.market.preview {
        let m = &preview.manifest;
        let installed_version = s
            .plugins
            .plugins
            .iter()
            .find(|p| p.id() == Some(m.id.as_str()))
            .and_then(|p| p.manifest.as_ref())
            .map(|pm| pm.version.clone());
        let action_label = if s.market.installing {
            "正在下载安装…"
        } else if let Some(iv) = &installed_version {
            if crate::plugin_market::PluginMarketState::is_update(&m.version, iv) {
                "更新安装"
            } else {
                "重新安装 / 覆盖"
            }
        } else {
            "确认安装到本机"
        };
        let entry_cmd = m.entry.join(" ");
        let mut features = Vec::new();
        for page in &m.pages {
            features.push(format!("页面 · {}", page.title));
        }
        for widget in &m.widgets {
            features.push(format!("组件 · {}", widget.title));
        }
        let widgets_text = features.join(" · ");
        let mut card = col()
            .key("market-preview")
            .w_full()
            .padding(14.0)
            .gap(8.0)
            .radius(12.0)
            .fill(panel_muted_bg())
            .border(1.0, accent_color().alpha(0.26))
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .items_center()
                    .child(
                        el().size(38.0, 38.0)
                            .radius(9.0)
                            .fill(accent_color().alpha(0.10))
                            .border(1.0, accent_color().alpha(0.18))
                            .center()
                            .child(icon(&crate::icons::SPARKLE, 18.0).color(accent_color())),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                row()
                                    .gap(7.0)
                                    .items_center()
                                    .child(
                                        text(m.name.clone())
                                            .font(T_SECTION)
                                            .color(foreground())
                                            .truncate(),
                                    )
                                    .child(
                                        el().h(22.0)
                                            .px(7.0)
                                            .radius(7.0)
                                            .fill(overlay(0.06))
                                            .border(1.0, overlay(0.08))
                                            .center()
                                            .child(
                                                text(format!("v{}", m.version))
                                                    .font(T_VER)
                                                    .color(text2()),
                                            ),
                                    ),
                            )
                            .child(
                                text(format!(
                                    "{} · {} · id: {}",
                                    if m.author.trim().is_empty() { "未知作者" } else { m.author.trim() },
                                    preview.source.display(),
                                    m.id
                                ))
                                .font(T_MICRO)
                                .color(muted())
                                .truncate(),
                            ),
                    ),
            );
        if !m.description.trim().is_empty() {
            card = card.child(
                text(m.description.clone())
                    .font(T_SMALL)
                    .color(text2())
                    .wrap()
                    .max_lines(3),
            );
        }
        card = card
            .child(
                row()
                    .gap(6.0)
                    .items_center()
                    .child(text("入口命令").font(T_MICRO).color(muted()))
                    .child(
                        text(entry_cmd)
                            .font(T_MICRO.mono())
                            .color(foreground())
                            .truncate()
                            .min_w(0.0)
                            .grow(1.0),
                    ),
            )
            .child(
                row()
                    .gap(6.0)
                    .items_center()
                    .child(text("提供功能").font(T_MICRO).color(muted()))
                    .child(
                        text(if widgets_text.is_empty() {
                            "（无）".into()
                        } else {
                            widgets_text
                        })
                        .font(T_MICRO)
                        .color(foreground())
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                    ),
            );
        if let Some(iv) = &installed_version {
            card = card.child(
                text(format!("本机已安装 v{iv}；确认后会替换原有插件目录，已保存的组件配置不会丢失。"))
                    .font(T_MICRO)
                    .color(warn_soft())
                    .wrap()
                    .max_lines(2),
            );
        }
        let install_btn = small_button(
            "market-install",
            action_label,
            !s.market.installing,
            true,
            |s, _tx| s.plugin_market_install(),
        );
        card = card.child(
            row()
                .w_full()
                .justify_end()
                .items_center()
                .gap(8.0)
                .child(install_btn),
        );
        if let Some(err) = &s.market.install_error {
            card = card.child(
                text(format!("安装失败：{err}"))
                    .font(T_SMALL)
                    .color(danger_soft())
                    .wrap()
                    .max_lines(4),
            );
        }
        card
    } else {
        col()
            .key("market-github-empty")
            .w_full()
            .grow(1.0)
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(icon(&crate::icons::TERMINAL, 24.0).color(muted()))
            .child(text("从 GitHub 仓库安装插件").font(T_EMPTY_TITLE).color(foreground()))
            .child(
                text("输入仓库地址并读取 plugin.json，确认插件信息与入口命令后再安装。")
                    .font(T_SMALL)
                    .color(muted())
                    .align(Align::Center)
                    .wrap()
                    .max_w(440.0),
            )
    };

    col()
        .key("market-github")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .transition(rise_transition())
        .child(input_row)
        .child(hint)
        .child(body)
}

pub fn market_modal(s: &AppState) -> El {
    if !s.market.open {
        return el().size(0.0, 0.0);
    }
    let close_btn = el().key("market-close")
        .role("button")
        .label("关闭插件市场")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(32.0, 32.0)
        .radius(9.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.08))
        .center()
        .on_press(|s: &mut AppState, tx: &mut Tx| s.close_plugin_market(tx))
        .child(icon(&crate::icons::CLOSE, 15.0).color(text2()));

    let header = row()
        .w_full()
        .justify_between()
        .items_start()
        .gap(12.0)
        .child(
            col()
                .gap(4.0)
                .child(
                    text("PLUGIN MARKET")
                        .font(T_DRAWER_EYEBROW)
                        .color(accent_color()),
                )
                .child(
                    text("插件市场")
                        .font(TextStyle::new(22.0, 750.0).tracking(-0.3))
                        .color(foreground()),
                )
                .child(
                    text("从官方索引发现插件，或直接从 GitHub 仓库安装 / 更新")
                        .font(T_SMALL)
                        .color(muted()),
                ),
        )
        .child(close_btn);

    let tabs = row()
        .w_full()
        .h(38.0)
        .padding(3.0)
        .gap(3.0)
        .items_center()
        .radius(10.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.06))
        .child(tab_button("发现插件", s.market.tab == MarketTab::Discover, MarketTab::Discover))
        .child(tab_button("GitHub 仓库", s.market.tab == MarketTab::GitHub, MarketTab::GitHub));

    let content = if s.market.tab == MarketTab::Discover {
        discover_tab(s)
    } else {
        github_tab(s)
    };

    let footer = row()
        .w_full()
        .gap(7.0)
        .items_start()
        .child(icon(&crate::icons::SHIELD, 13.0).color(muted()))
        .child(
            text("插件会在本机以当前用户权限执行任意代码，请只安装你信任的来源；安装前会展示 plugin.json 预览。")
                .font(T_MICRO)
                .color(muted())
                .wrap()
                .max_lines(2)
                .min_w(0.0)
                .grow(1.0),
        );

    let dialog = col()
        .key("market-dialog")
        .role("dialog")
        .label("插件市场")
        .w(860.0)
        .h(680.0)
        .padding(22.0)
        .gap(12.0)
        .radius(20.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .modal_tx(true, AppState::close_plugin_market)
        .on_escape(AppState::close_plugin_market)
        .child(header)
        .child(tabs)
        .child(content)
        .child(footer);

    el().key("market-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(dialog)
}
