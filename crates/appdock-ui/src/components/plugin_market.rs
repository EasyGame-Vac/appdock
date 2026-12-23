//! 插件管理弹窗：已安装插件与本地目录管理、官方索引发现、GitHub topic 探索、多插件仓库选择与安装/更新。

use appdock_core::github::{DiscoveredPlugin, GitHubRepoSummary, IndexEntry};
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, Icon, LoopSpec, ScrollSpec, Tx, col, el, icon, row, text, text_input};

use crate::AppState;
use crate::plugin_market::{LocalPluginPreview, MarketTab, PluginMarketState, RepoPluginsState};
use crate::plugins::PluginInfo;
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
        "code" => &crate::icons::CODE,
        "activity" => &crate::icons::ACTIVITY,
        "download" => &crate::icons::DOWNLOAD,
        "shield" => &crate::icons::SHIELD,
        _ => &crate::icons::SPARKLE,
    }
}

fn format_relative(ts: f64, now: f64) -> String {
    let delta = (now - ts).max(0.0);
    if delta < 5.0 {
        "刚刚".into()
    } else if delta < 60.0 {
        format!("{} 秒前", delta as u64)
    } else if delta < 3600.0 {
        format!("{} 分钟前", (delta / 60.0) as u64)
    } else if delta < 86_400.0 {
        format!("{} 小时前", (delta / 3600.0) as u64)
    } else {
        format!("{} 天前", (delta / 86_400.0) as u64)
    }
}

fn key_part(input: &str) -> String {
    input
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

fn notice_row(key: &str, title: &str, body: &str, danger: bool) -> El {
    let fg = if danger { danger_soft() } else { warn_soft() };
    let bg = if danger { danger_a(0.08) } else { warn_a(0.08) };
    let border = if danger { danger_a(0.24) } else { warn_a(0.24) };
    row().key(key)
        .w_full()
        .padding(9.0)
        .gap(8.0)
        .items_start()
        .radius(10.0)
        .fill(bg)
        .border(1.0, border)
        .child(
            icon(
                if danger {
                    &crate::icons::SHIELD
                } else {
                    &crate::icons::INFO
                },
                14.0,
            )
            .color(fg),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(title.to_string())
                        .font(TextStyle::new(12.0, 700.0))
                        .color(fg),
                )
                .child(
                    text(body.to_string())
                        .font(T_MICRO)
                        .color(text2())
                        .wrap()
                        .max_lines(3),
                ),
        )
}

fn tag_chip(
    key: impl Into<String>,
    label: String,
    active: bool,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key.into())
        .role("button")
        .label(format!("筛选标签：{label}"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(26.0)
        .px(9.0)
        .radius(8.0)
        .center()
        .fill(if active {
            accent_color().alpha(0.14)
        } else {
            overlay(0.04)
        })
        .border(
            1.0,
            if active {
                accent_color().alpha(0.24)
            } else {
                overlay(0.06)
            },
        )
        .hover_fill(overlay(0.08))
        .on_press(action)
        .child(
            text(label)
                .font(T_MICRO)
                .color(if active {
                    accent_color()
                } else {
                    text2()
                }),
        )
}

pub fn market_backdrop() -> El {
    el().key("market-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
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
        MarketTab::Installed => "market-tab-installed",
        MarketTab::Local => "market-tab-local",
        MarketTab::Discover => "market-tab-discover",
        MarketTab::Explore => "market-tab-explore",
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
            s.market.switch_tab(tab);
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
    let incompatible = PluginMarketState::entry_incompatible_reason(entry);
    let source = entry.source.clone();
    let entry_id = entry.id.clone();
    let version_label = match (&installed, &entry.version) {
        (Some(iv), Some(ev)) if PluginMarketState::is_update(ev, iv) => {
            format!("v{iv} → v{ev}")
        }
        (Some(iv), _) => format!("v{iv} · 已安装"),
        (None, Some(v)) => format!("v{v}"),
        (None, None) => String::new(),
    };
    let action_label = if incompatible.is_some() {
        "不兼容"
    } else if installed.is_some() {
        "查看 / 更新"
    } else {
        "安装"
    };
    let mut meta = entry.source.repo_label();
    if !entry.author.trim().is_empty() {
        meta = format!("{} · {}", entry.author.trim(), meta);
    }
    if !entry.tags.is_empty() {
        let tags = entry
            .tags
            .iter()
            .map(|t| format!("#{t}"))
            .collect::<Vec<_>>()
            .join(" ");
        meta = format!("{meta} · {tags}");
    }
    let row_key = format!("market-entry-{}", entry.id);
    let card = row()
        .key(row_key)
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
                )
                .child(
                    if let Some(reason) = &incompatible {
                        card_note(format!("不兼容：{reason}"), true)
                    } else {
                        card_note(format!("位置：{}", entry_type_label(entry)), false)
                    },
                ),
        )
        .child(small_button(
            format!("market-install-{}", entry.id),
            action_label,
            incompatible.is_none() && !s.market.preview_loading && !s.market.installing,
            installed.is_none(),
            move |s, _tx| {
                s.market.start_preview(source.clone(), Some(entry_id.clone()));
            },
        ));
    card
}

fn entry_type_label(entry: &IndexEntry) -> String {
    if let Some(subdir) = entry.source.subdir.as_deref() {
        format!("仓库子目录 {subdir}")
    } else {
        "仓库根目录".to_string()
    }
}

fn card_note(text_value: String, danger: bool) -> El {
    text(text_value)
        .font(T_MICRO)
        .color(if danger { danger_soft() } else { muted() })
        .truncate()
        .min_w(0.0)
}

fn discover_tab(s: &AppState) -> El {
    let index_url = PluginMarketState::index_url_label();
    let now = crate::activity::now_secs();
    let updated = s
        .market
        .index_cache_time
        .map(|ts| format!("上次更新：{}", format_relative(ts, now)))
        .unwrap_or_else(|| "尚未读取到有效索引".to_string());
    let top = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(format!("索引：{index_url}"))
                        .font(T_MICRO)
                        .color(muted())
                        .truncate()
                        .min_w(0.0),
                )
                .child(
                    text(updated)
                        .font(T_MICRO)
                        .color(muted())
                        .truncate(),
                ),
        )
        .child(small_button(
            "market-index-refresh",
            if s.market.index_loading {
                "刷新中…"
            } else {
                "刷新索引"
            },
            !s.market.index_loading,
            false,
            |s, _tx| s.market.refresh_index(),
        ));

    let mut root = col()
        .key("market-discover")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .transition(rise_transition())
        .child(top);

    if let Some(err) = &s.market.index_error
        && !s.market.index_entries.is_empty()
    {
        root = root.child(notice_row(
            "market-index-error",
            "索引刷新失败，当前显示缓存列表",
            err,
            true,
        ));
    }
    if let Some(err) = &s.market.index_cache_error {
        root = root.child(notice_row(
            "market-index-cache-warning",
            "索引缓存不可用",
            err,
            false,
        ));
    }

    if s.market.index_loading && s.market.index_entries.is_empty() {
        return root.child(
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
                .child(text("正在读取插件索引…").font(T_SMALL).color(muted())),
        );
    }
    if let Some(err) = &s.market.index_error
        && s.market.index_entries.is_empty()
    {
        return root.child(index_error_state(err));
    }
    if s.market.index_entries.is_empty() {
        return root.child(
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
                    text("可以到「GitHub 探索」查找带 appdock-plugin topic 的仓库，或在「GitHub 仓库」直接输入仓库地址。")
                        .font(T_SMALL)
                        .color(muted())
                        .align(Align::Center)
                        .wrap()
                        .max_w(520.0),
                ),
        );
    }

    let search = text_input(
        &s.market.index_query,
        TextStyle::new(12.5, 500.0).lh(19.0),
    )
    .key("market-index-search")
    .label("搜索插件")
    .placeholder("搜索插件名称、简介、作者、标签或 ID", muted())
    .color(foreground())
    .h(34.0)
    .px(10.0)
    .align_y(Align::Center)
    .grow(1.0)
    .min_w(0.0)
    .fill(overlay(0.04))
    .border(1.0, overlay(0.07))
    .radius(9.0)
    .on_edit(|s: &mut AppState| &mut s.market.index_query);

    let mut controls = col()
        .key("market-index-controls")
        .w_full()
        .gap(7.0)
        .child(search);

    let mut tags: Vec<String> = Vec::new();
    for entry in &s.market.index_entries {
        for tag in &entry.tags {
            if !tags.iter().any(|existing| existing == tag) {
                tags.push(tag.clone());
            }
        }
    }
    tags.sort();
    if !tags.is_empty() {
        let mut tag_row = row()
            .key("market-index-tags")
            .w_full()
            .flex_wrap()
            .gap(6.0)
            .items_center()
            .child(tag_chip(
                "market-tag-all",
                "全部".into(),
                s.market.index_tag.is_none(),
                |s: &mut AppState, _tx: &mut Tx| {
                    s.market.index_tag = None;
                },
            ));
        for (idx, tag) in tags.into_iter().enumerate() {
            let active = s.market.index_tag.as_deref() == Some(tag.as_str());
            let choice = tag.clone();
            tag_row = tag_row.child(tag_chip(
                format!("market-tag-{idx}"),
                tag,
                active,
                move |s: &mut AppState, _tx: &mut Tx| {
                    if s.market.index_tag.as_deref() == Some(choice.as_str()) {
                        s.market.index_tag = None;
                    } else {
                        s.market.index_tag = Some(choice.clone());
                    }
                },
            ));
        }
        controls = controls.child(tag_row);
    }
    root = root.child(controls);

    let query = s.market.index_query.text.trim().to_lowercase();
    let active_tag = s.market.index_tag.as_deref();
    let filtered: Vec<&IndexEntry> = s
        .market
        .index_entries
        .iter()
        .filter(|entry| {
            let tag_ok = active_tag
                .is_none_or(|tag| entry.tags.iter().any(|t| t == tag));
            if !tag_ok {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            entry.name.to_lowercase().contains(&query)
                || entry.id.to_lowercase().contains(&query)
                || entry.description.to_lowercase().contains(&query)
                || entry.author.to_lowercase().contains(&query)
                || entry.tags.iter().any(|t| t.to_lowercase().contains(&query))
        })
        .collect();

    if filtered.is_empty() {
        root.child(
            col()
                .key("market-index-no-match")
                .w_full()
                .grow(1.0)
                .items_center()
                .justify_center()
                .gap(8.0)
                .child(icon(&crate::icons::SEARCH, 24.0).color(muted()))
                .child(text("没有匹配的插件").font(T_EMPTY_TITLE).color(foreground()))
                .child(
                    text("尝试更换搜索关键词或清除标签筛选。")
                        .font(T_SMALL)
                        .color(muted()),
                ),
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
        for entry in filtered {
            list = list.child(index_row(s, entry));
        }
        root.child(list)
    }
}

fn installed_feature_text(manifest: &appdock_core::plugins::PluginManifest) -> String {
    let mut parts = Vec::new();
    for page in &manifest.pages {
        parts.push(format!("页面 · {}", page.title));
    }
    for widget in &manifest.widgets {
        parts.push(format!("组件 · {}", widget.title));
    }
    if !manifest.themes.is_empty() {
        let names: Vec<&str> = manifest.themes.iter().map(|t| t.name.as_str()).collect();
        parts.push(format!("主题 · {}", names.join("、")));
    }
    parts.join(" · ")
}

fn installed_status_pill(info: &PluginInfo) -> El {
    let accent = accent_color();
    let (label, fg, bg, border) = if info.manifest.is_none() {
        ("加载失败", danger_soft(), danger_a(0.10), danger_a(0.24))
    } else if info.enabled {
        ("已启用", accent, accent.alpha(0.12), accent.alpha(0.22))
    } else {
        ("已禁用", warn_soft(), warn_a(0.10), warn_a(0.24))
    };
    el().h(19.0)
        .px(6.0)
        .radius(6.0)
        .fill(bg)
        .border(1.0, border)
        .center()
        .child(text(label).font(T_MICRO).color(fg))
}

fn installed_plugin_icon(info: &PluginInfo, size: f32, radius: f32) -> El {
    let accent = accent_color();
    let theme_only = info.manifest.as_ref().is_some_and(|m| {
        m.pages.is_empty() && m.widgets.is_empty() && !m.themes.is_empty()
    });
    el().size(size, size)
        .radius(radius)
        .fill(accent.alpha(0.14))
        .border(1.0, accent.alpha(0.24))
        .center()
        .child(
            icon(
                if theme_only {
                    &crate::icons::DESIGN
                } else {
                    &crate::icons::TERMINAL
                },
                size * 0.48,
            )
            .color(accent),
        )
}

#[allow(dead_code)]
fn installed_plugin_card(s: &AppState, info: &PluginInfo) -> El {
    let accent = accent_color();
    let id = info.id().map(str::to_string);
    let card_key_id = id.clone().unwrap_or_else(|| {
        format!(
            "invalid-{}",
            info.dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
        )
    });
    let version = info
        .manifest
        .as_ref()
        .map(|m| format!("v{}", m.version))
        .unwrap_or_default();
    let description = info
        .manifest
        .as_ref()
        .map(|m| m.description.trim().to_string())
        .unwrap_or_default();
    let features = info
        .manifest
        .as_ref()
        .map(installed_feature_text)
        .unwrap_or_default();
    let mut title_row = row()
        .gap(6.0)
        .items_center()
        .child(
            text(info.display_name())
                .font(T_CARD_NAME)
                .color(foreground())
                .truncate(),
        );
    if !version.is_empty() {
        title_row = title_row.child(text(version).font(T_MICRO).color(muted()));
    }
    title_row = title_row.child(installed_status_pill(info));

    let mut info_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(title_row);
    if !description.is_empty() {
        info_col = info_col.child(
            text(description)
                .font(T_SMALL)
                .color(text2())
                .wrap()
                .max_lines(2),
        );
    }
    if !features.is_empty() {
        info_col = info_col.child(
            text(features)
                .font(T_MICRO)
                .color(text2())
                .wrap()
                .max_lines(2),
        );
    }
    if let Some(pid) = id.as_deref()
        && let Some(src) = s.plugins.source_for(pid)
    {
        info_col = info_col.child(
            text(format!(
                "来源：GitHub · {} · 已安装 v{}",
                src.repo, src.installed_version
            ))
            .font(T_MICRO)
            .color(accent)
            .truncate(),
        );
    }
    if let Some(err) = &info.error {
        info_col = info_col.child(
            text(format!("加载失败：{err}"))
                .font(T_SMALL)
                .color(danger_soft())
                .wrap()
                .max_lines(3),
        );
    }
    info_col = info_col.child(
        text(info.dir.display().to_string())
            .font(T_MICRO)
            .color(muted())
            .truncate(),
    );

    let mut actions = col().items_end().gap(5.0);
    if let Some(pid) = id.clone()
        && info.manifest.is_some()
    {
        let on = info.enabled;
        actions = actions.child(small_button(
            format!("market-installed-toggle-{pid}"),
            if on { "禁用" } else { "启用" },
            true,
            false,
            move |s: &mut AppState, _tx: &mut Tx| s.plugin_set_enabled(&pid, !on),
        ));
    }
    if let Some(pid) = id.clone()
        && s.plugins.source_for(&pid).is_some()
    {
        let checking = s.market.update_checking.as_deref() == Some(pid.as_str());
        let label = if checking { "检查中…" } else { "检查更新" };
        let button = if checking || s.market.update_checking.is_some() {
            small_button(
                format!("market-installed-update-{pid}"),
                label,
                false,
                false,
                |_s: &mut AppState, _tx: &mut Tx| {},
            )
        } else {
            let pid = pid.clone();
            small_button(
                format!("market-installed-update-{pid}"),
                label,
                true,
                false,
                move |s: &mut AppState, _tx: &mut Tx| s.plugin_check_update(&pid),
            )
        };
        actions = actions.child(button);
    }
    if let Some(pid) = id.clone()
        && s.plugins.can_uninstall(&pid)
    {
        if s.market.confirm_uninstall.as_deref() == Some(pid.as_str()) {
            let cancel_id = pid.clone();
            let confirm_id = pid.clone();
            actions = actions.child(
                row()
                    .gap(5.0)
                    .child(small_button(
                        format!("market-installed-uninstall-cancel-{pid}"),
                        "取消",
                        true,
                        false,
                        move |s: &mut AppState, _tx: &mut Tx| {
                            if s.market.confirm_uninstall.as_deref() == Some(cancel_id.as_str()) {
                                s.market.confirm_uninstall = None;
                            }
                        },
                    ))
                    .child(small_button(
                        format!("market-installed-uninstall-confirm-{pid}"),
                        "确认卸载",
                        true,
                        false,
                        move |s: &mut AppState, _tx: &mut Tx| s.plugin_uninstall(&confirm_id),
                    )),
            );
        } else {
            let pid = pid.clone();
            actions = actions.child(small_button(
                format!("market-installed-uninstall-{pid}"),
                "卸载",
                true,
                false,
                move |s: &mut AppState, _tx: &mut Tx| {
                    s.market.confirm_uninstall = Some(pid.clone());
                },
            ));
        }
    }

    row()
        .key(format!("market-installed-plugin-{card_key_id}"))
        .w_full()
        .padding(12.0)
        .gap(11.0)
        .items_start()
        .radius(14.0)
        .fill(overlay(0.035))
        .border(1.0, overlay(0.07))
        .child(installed_plugin_icon(info, 38.0, 11.0))
        .child(info_col)
        .child(actions)
}

/// 本地开发目录分组：目录级操作（移除目录）与其中插件的启停状态。
#[allow(dead_code)]
fn local_dir_group_card(index: usize, root: &std::path::Path, plugins: &[&PluginInfo]) -> El {
    let accent = accent_color();
    let valid_count = plugins
        .iter()
        .filter(|info| info.manifest.is_some())
        .count();
    let root_for_remove = root.to_path_buf();
    let mut card = col()
        .key(format!("market-local-dir-{index}"))
        .w_full()
        .padding(10.0)
        .gap(7.0)
        .radius(12.0)
        .fill(accent.alpha(0.045))
        .border(1.0, accent.alpha(0.20))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    el().size(30.0, 30.0)
                        .radius(9.0)
                        .fill(accent.alpha(0.12))
                        .border(1.0, accent.alpha(0.22))
                        .center()
                        .child(icon(&crate::icons::FOLDER, 15.0).color(accent)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text(format!("本地目录 · {valid_count} 个可用插件"))
                                .font(T_MICRO)
                                .color(muted()),
                        )
                        .child(
                            text(root.display().to_string())
                                .font(T_SMALL)
                                .color(foreground())
                                .truncate(),
                        ),
                )
                .child(small_button(
                    format!("market-local-dir-remove-{index}"),
                    "移除目录",
                    true,
                    false,
                    move |s: &mut AppState, _tx: &mut Tx| {
                        s.plugin_remove_local_dir(&root_for_remove)
                    },
                )),
        );
    if plugins.is_empty() {
        card = card.child(
            text("目录中没有发现插件：需要含 plugin.json 的插件目录、含 appdock-plugins.json 的仓库根目录，或其直接上级目录。")
                .font(T_SMALL)
                .color(danger_soft())
                .wrap(),
        );
    } else {
        for info in plugins {
            card = card.child(local_plugin_row(info));
        }
    }
    card
}

#[allow(dead_code)]
fn local_plugin_row(info: &PluginInfo) -> El {
    let id = info.id().map(str::to_string);
    let version = info
        .manifest
        .as_ref()
        .map(|m| format!("v{}", m.version))
        .unwrap_or_default();
    let description = info
        .manifest
        .as_ref()
        .map(|m| m.description.trim().to_string())
        .unwrap_or_default();
    let features = info
        .manifest
        .as_ref()
        .map(installed_feature_text)
        .unwrap_or_default();
    let key_id = id.clone().unwrap_or_else(|| {
        format!(
            "invalid-{}",
            info.dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
        )
    });
    let mut title_row = row()
        .gap(6.0)
        .items_center()
        .child(
            text(info.display_name())
                .font(T_SIDE_ITEM)
                .color(foreground())
                .truncate(),
        );
    if !version.is_empty() {
        title_row = title_row.child(text(version).font(T_MICRO).color(muted()));
    }
    title_row = title_row.child(installed_status_pill(info));

    let mut info_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(title_row);
    if !description.is_empty() {
        info_col = info_col.child(
            text(description)
                .font(T_SMALL)
                .color(text2())
                .wrap()
                .max_lines(2),
        );
    }
    if !features.is_empty() {
        info_col = info_col.child(
            text(features)
                .font(T_MICRO)
                .color(text2())
                .wrap()
                .max_lines(2),
        );
    }
    if let Some(err) = &info.error {
        info_col = info_col.child(
            text(format!("加载失败：{err}"))
                .font(T_SMALL)
                .color(danger_soft())
                .wrap()
                .max_lines(3),
        );
    }
    let mut actions = col().items_end().gap(5.0);
    if let Some(pid) = id.clone()
        && info.manifest.is_some()
    {
        let on = info.enabled;
        actions = actions.child(small_button(
            format!("market-local-toggle-{pid}"),
            if on { "禁用" } else { "启用" },
            true,
            false,
            move |s: &mut AppState, _tx: &mut Tx| s.plugin_set_enabled(&pid, !on),
        ));
    }
    row()
        .key(format!("market-local-plugin-{key_id}"))
        .w_full()
        .padding(8.0)
        .gap(9.0)
        .items_start()
        .radius(9.0)
        .fill(overlay(0.03))
        .border(1.0, overlay(0.05))
        .child(installed_plugin_icon(info, 28.0, 8.0))
        .child(info_col)
        .child(actions)
}

fn local_preview_card(s: &AppState, preview: &LocalPluginPreview) -> El {
    let accent = accent_color();
    let valid_count = preview
        .entries
        .iter()
        .filter(|entry| entry.manifest.is_some())
        .count();
    let invalid_count = preview.entries.len().saturating_sub(valid_count);
    let mut existing_managed: std::collections::HashSet<&str> =
        std::collections::HashSet::new();
    let mut existing_local: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for info in &s.plugins.plugins {
        if let Some(manifest) = &info.manifest {
            if s.plugins.local_dir_root_for(&info.dir).is_some() {
                existing_local.insert(manifest.id.as_str());
            } else {
                existing_managed.insert(manifest.id.as_str());
            }
        }
    }
    let mut seen_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut conflict_count = 0usize;
    let mut override_count = 0usize;
    let mut conflict_flags = Vec::with_capacity(preview.entries.len());
    let mut override_flags = Vec::with_capacity(preview.entries.len());
    for entry in &preview.entries {
        let (conflict, overrides) = if let Some(manifest) = &entry.manifest {
            let id = manifest.id.as_str();
            let batch_dup = !seen_ids.insert(id);
            let conflict = batch_dup || existing_local.contains(id);
            let overrides = !conflict && existing_managed.contains(id);
            if conflict {
                conflict_count += 1;
            }
            if overrides {
                override_count += 1;
            }
            (conflict, overrides)
        } else {
            (false, false)
        };
        conflict_flags.push(conflict);
        override_flags.push(overrides);
    }
    let mut card = col()
        .key("market-local-preview")
        .w_full()
        .padding(12.0)
        .gap(7.0)
        .radius(12.0)
        .fill(panel_muted_bg())
        .border(1.0, accent.alpha(0.28))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    el().size(32.0, 32.0)
                        .radius(9.0)
                        .fill(accent.alpha(0.12))
                        .border(1.0, accent.alpha(0.24))
                        .center()
                        .child(icon(&crate::icons::FOLDER, 16.0).color(accent)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("添加本地插件目录")
                                .font(T_CARD_NAME)
                                .color(foreground()),
                        )
                        .child(
                            text(preview.root.display().to_string())
                                .font(T_MICRO)
                                .color(muted())
                                .truncate(),
                        ),
                ),
        );
    for (idx, entry) in preview.entries.iter().enumerate() {
        if let Some(manifest) = &entry.manifest {
            let features = installed_feature_text(manifest);
            let entry_label = if manifest.entry.is_empty() {
                "纯主题包，无入口进程".to_string()
            } else {
                format!("入口：{}", manifest.entry.join(" "))
            };
            let meta = if features.is_empty() {
                entry_label
            } else {
                format!("{features} · {entry_label}")
            };
            let mut title_row = row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(
                    text(manifest.name.clone())
                        .font(T_SIDE_ITEM)
                        .color(foreground())
                        .truncate(),
                )
                .child(
                    text(format!("v{}", manifest.version))
                        .font(T_MICRO)
                        .color(muted()),
                );
            if conflict_flags.get(idx).copied().unwrap_or(false) {
                title_row = title_row.child(text("ID 冲突").font(T_MICRO).color(danger_soft()));
            } else if override_flags.get(idx).copied().unwrap_or(false) {
                title_row = title_row.child(
                    text("同 ID · 本地优先")
                        .font(T_MICRO)
                        .color(warn_soft()),
                );
            }
            card = card.child(
                col()
                    .key(format!("market-local-preview-plugin-{idx}"))
                    .w_full()
                    .gap(2.0)
                    .child(title_row)
                    .child(
                        text(if manifest.description.trim().is_empty() {
                            format!("插件目录：{}", entry.dir.display())
                        } else {
                            manifest.description.trim().to_string()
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
                            .wrap()
                            .max_lines(2),
                    ),
            );
        } else {
            card = card.child(
                col()
                    .key(format!("market-local-preview-error-{idx}"))
                    .w_full()
                    .gap(2.0)
                    .child(
                        text(format!("加载失败：{}", entry.dir.display()))
                            .font(T_SMALL)
                            .color(danger_soft())
                            .truncate(),
                    )
                    .child(
                        text(entry.error.clone().unwrap_or_default())
                            .font(T_MICRO)
                            .color(danger_soft())
                            .wrap()
                            .max_lines(3),
                    ),
            );
        }
    }
    let mut parts = vec![format!("将添加 {valid_count} 个插件")];
    if override_count > 0 {
        parts.push(format!(
            "{override_count} 个同 ID 已安装插件将优先使用本地版本（原安装保留，移除目录后恢复）"
        ));
    }
    if conflict_count > 0 {
        parts.push(format!(
            "{conflict_count} 个与已有本地目录或同批插件 ID 冲突，添加后会加载失败"
        ));
    }
    if invalid_count > 0 {
        parts.push(format!("{invalid_count} 个清单无效，添加后会显示加载失败"));
    }
    let mut note = format!("{}。", parts.join("；"));
    note.push_str(
        "本地插件以当前用户权限运行，源目录直接引用、不复制也不删除，修改后点「重新加载」生效。",
    );
    card.child(text(note).font(T_MICRO).color(muted()).wrap().max_lines(4))
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(6.0)
                .child(small_button(
                    "market-local-preview-cancel",
                    "取消",
                    true,
                    false,
                    |s: &mut AppState, _tx: &mut Tx| s.plugin_cancel_local_dir(),
                ))
                .child(small_button(
                    "market-local-preview-confirm",
                    format!("确认添加（{valid_count}）"),
                    true,
                    true,
                    |s: &mut AppState, _tx: &mut Tx| s.plugin_confirm_local_dir(),
                )),
        )
}

fn plugin_source_summary(s: &AppState, info: &PluginInfo) -> String {
    if let Some(id) = info.id()
        && let Some(src) = s.plugins.source_for(id)
    {
        let mut line = format!("GitHub · {}", src.repo);
        if let Some(r) = &src.ref_ {
            line.push('@');
            line.push_str(r);
        }
        if let Some(sub) = &src.subdir {
            line.push_str(" · ");
            line.push_str(sub);
        }
        return line;
    }
    if let Some(root) = s.plugins.local_dir_root_for(&info.dir) {
        return format!("本地目录 · {}", root.display());
    }
    "受管插件目录".to_string()
}

fn installed_plugin_row(s: &AppState, info: &PluginInfo) -> El {
    let dir = info.dir.clone();
    let key_dir = key_part(&dir.display().to_string());
    let selected = s
        .market
        .detail_dir
        .as_ref()
        .is_some_and(|selected| selected == &info.dir);
    let version = info
        .manifest
        .as_ref()
        .map(|m| format!("v{}", m.version))
        .unwrap_or_default();
    let mut source = plugin_source_summary(s, info);
    if !version.is_empty() {
        source = format!("{version} · {source}");
    }
    let mut title_row = row()
        .gap(6.0)
        .items_center()
        .child(
            text(info.display_name())
                .font(T_SIDE_ITEM)
                .color(foreground())
                .truncate(),
        );
    title_row = title_row.child(installed_status_pill(info));
    let mut info_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(title_row)
        .child(
            text(source)
                .font(T_MICRO)
                .color(muted())
                .truncate(),
        );
    if let Some(err) = &info.error {
        info_col = info_col.child(
            text(format!("加载失败：{err}"))
                .font(T_MICRO)
                .color(danger_soft())
                .wrap()
                .max_lines(2),
        );
    }

    row().key(format!("market-installed-plugin-{key_dir}"))
        .role("button")
        .label(format!("查看插件详情：{}", info.display_name()))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .padding(9.0)
        .gap(9.0)
        .items_center()
        .radius(12.0)
        .fill(if selected {
            accent_color().alpha(0.12)
        } else {
            overlay(0.025)
        })
        .border(
            1.0,
            if selected {
                accent_color().alpha(0.28)
            } else {
                overlay(0.05)
            },
        )
        .hover_fill(overlay(0.06))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.market.open_detail(dir.clone());
        })
        .child(installed_plugin_icon(info, 30.0, 9.0))
        .child(info_col)
}

fn detail_meta_line(label: &str, value: String) -> El {
    row()
        .w_full()
        .gap(6.0)
        .items_start()
        .child(text(format!("{label}：")).font(T_MICRO).color(muted()))
        .child(
            text(value)
                .font(T_MICRO)
                .color(foreground())
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
}

fn plugin_detail_view(s: &AppState) -> El {
    let accent = accent_color();
    let Some(dir) = s.market.detail_dir.as_ref() else {
        return col();
    };
    let Some(info) = s.plugins.plugins.iter().find(|p| p.dir == *dir) else {
        return col()
            .key("market-detail-missing")
            .w_full()
            .grow(1.0)
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(icon(&crate::icons::PUZZLE, 24.0).color(muted()))
            .child(
                text("插件已不在已安装列表中")
                    .font(T_EMPTY_TITLE)
                    .color(foreground()),
            )
            .child(small_button(
                "market-detail-missing-back",
                "返回插件列表",
                true,
                true,
                |s: &mut AppState, _tx: &mut Tx| s.market.close_detail(),
            ));
    };
    let pid = info.id().map(str::to_string);
    let version = info
        .manifest
        .as_ref()
        .map(|m| format!("v{}", m.version))
        .unwrap_or_default();
    let description = info
        .manifest
        .as_ref()
        .map(|m| m.description.trim().to_string())
        .unwrap_or_default();
    let author = info
        .manifest
        .as_ref()
        .map(|m| m.author.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "未提供".to_string());
    let plugin_id = info
        .manifest
        .as_ref()
        .map(|m| m.id.clone())
        .unwrap_or_else(|| "未知".to_string());
    let entry = info
        .manifest
        .as_ref()
        .map(|m| {
            if m.entry.is_empty() {
                "无（纯主题包不启动外部进程）".to_string()
            } else {
                m.entry.join(" ")
            }
        })
        .unwrap_or_else(|| "未知".to_string());
    let features = info
        .manifest
        .as_ref()
        .map(installed_feature_text)
        .unwrap_or_default();
    let source_line = plugin_source_summary(s, info);

    let mut info_card = col()
        .key("market-detail-info")
        .w_full()
        .padding(14.0)
        .gap(9.0)
        .radius(14.0)
        .fill(panel_muted_bg())
        .border(1.0, accent.alpha(0.22));
    let mut title_row = row()
        .gap(6.0)
        .items_center()
        .child(
            text(info.display_name())
                .font(T_SECTION)
                .color(foreground())
                .truncate(),
        );
    if !version.is_empty() {
        title_row = title_row.child(text(version).font(T_MICRO).color(muted()));
    }
    title_row = title_row.child(installed_status_pill(info));
    let mut heading_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(3.0)
        .child(title_row);
    if !description.is_empty() {
        heading_col = heading_col.child(
            text(description)
                .font(T_SMALL)
                .color(text2())
                .wrap()
                .max_lines(4),
        );
    }
    info_card = info_card.child(
        row()
            .w_full()
            .gap(11.0)
            .items_start()
            .child(installed_plugin_icon(info, 46.0, 13.0))
            .child(heading_col),
    );
    info_card = info_card
        .child(detail_meta_line("插件 ID", plugin_id))
        .child(detail_meta_line("作者", author))
        .child(detail_meta_line("来源", source_line))
        .child(detail_meta_line("安装目录", info.dir.display().to_string()))
        .child(detail_meta_line("入口命令", entry))
        .child(detail_meta_line(
            "提供功能",
            if features.is_empty() {
                "无".to_string()
            } else {
                features
            },
        ));
    if let Some(err) = &info.error {
        info_card = info_card.child(notice_row(
            "market-detail-error",
            "插件加载失败",
            err,
            true,
        ));
    }

    let has_source = pid
        .as_deref()
        .is_some_and(|id| s.plugins.source_for(id).is_some());
    let mut actions = row().w_full().flex_wrap().gap(8.0).items_center();
    if let Some(pid) = pid.clone()
        && info.manifest.is_some()
    {
        let on = info.enabled;
        actions = actions.child(small_button(
            format!("market-detail-toggle-{pid}"),
            if on { "禁用插件" } else { "启用插件" },
            true,
            false,
            move |s: &mut AppState, _tx: &mut Tx| s.plugin_set_enabled(&pid, !on),
        ));
    }
    if let Some(pid) = pid.clone() {
        if has_source {
            let checking = s.market.update_checking.as_deref() == Some(pid.as_str());
            let label = if checking { "检查中…" } else { "检查更新" };
            if checking || s.market.update_checking.is_some() {
                actions = actions.child(small_button(
                    format!("market-detail-update-{pid}"),
                    label,
                    false,
                    false,
                    |_s: &mut AppState, _tx: &mut Tx| {},
                ));
            } else {
                let check_pid = pid.clone();
                actions = actions.child(small_button(
                    format!("market-detail-update-{pid}"),
                    label,
                    true,
                    false,
                    move |s: &mut AppState, _tx: &mut Tx| s.plugin_check_update(&check_pid),
                ));
            }
        } else {
            actions = actions.child(small_button(
                format!("market-detail-update-{pid}"),
                "检查更新",
                false,
                false,
                |_s: &mut AppState, _tx: &mut Tx| {},
            ));
        }
    }
    let open_dir = info.dir.clone();
    actions = actions.child(small_button(
        "market-detail-open-dir",
        "打开目录",
        true,
        false,
        move |s: &mut AppState, _tx: &mut Tx| s.plugin_open_dir_at(&open_dir),
    ));
    actions = actions.child(small_button(
        "market-detail-reload",
        "重新加载插件",
        true,
        false,
        |s: &mut AppState, _tx: &mut Tx| s.plugin_reload(),
    ));

    let local_root = s
        .plugins
        .local_dir_root_for(&info.dir)
        .map(|p| p.to_path_buf());
    let mut uninstall_hint: Option<String> = None;
    if let Some(pid) = pid.clone() {
        if s.plugins.can_uninstall(&pid) {
            if s.market.confirm_uninstall.as_deref() == Some(pid.as_str()) {
                let cancel_pid = pid.clone();
                let confirm_pid = pid.clone();
                actions = actions
                    .child(small_button(
                        format!("market-detail-uninstall-cancel-{pid}"),
                        "取消",
                        true,
                        false,
                        move |s: &mut AppState, _tx: &mut Tx| {
                            if s.market.confirm_uninstall.as_deref() == Some(cancel_pid.as_str())
                            {
                                s.market.confirm_uninstall = None;
                            }
                        },
                    ))
                    .child(small_button(
                        format!("market-detail-uninstall-confirm-{pid}"),
                        "确认卸载",
                        true,
                        false,
                        move |s: &mut AppState, _tx: &mut Tx| s.plugin_uninstall(&confirm_pid),
                    ));
            } else {
                let target = pid.clone();
                actions = actions.child(small_button(
                    format!("market-detail-uninstall-{pid}"),
                    "卸载插件",
                    true,
                    false,
                    move |s: &mut AppState, _tx: &mut Tx| {
                        s.market.confirm_uninstall = Some(target.clone());
                    },
                ));
            }
        } else if let Some(root) = local_root {
            actions = actions.child(small_button(
                "market-detail-remove-local",
                "移除本地目录引用",
                true,
                false,
                move |s: &mut AppState, _tx: &mut Tx| {
                    s.plugin_remove_local_dir(&root);
                    s.market.close_detail();
                },
            ));
            uninstall_hint = Some(
                "该插件从本地目录直接引用；移除引用不会删除磁盘上的源文件。".to_string(),
            );
        }
    }

    let mut settings = col()
        .key("market-detail-settings")
        .w_full()
        .padding(14.0)
        .gap(9.0)
        .radius(14.0)
        .fill(overlay(0.03))
        .border(1.0, overlay(0.07))
        .child(
            text("插件设置")
                .font(T_CARD_NAME)
                .color(foreground()),
        )
        .child(
            text("宿主级设置：启用/禁用、检查更新、打开目录与卸载。")
                .font(T_MICRO)
                .color(muted())
                .wrap(),
        )
        .child(actions);
    if !has_source {
        settings = settings.child(
            text("该插件没有记录 GitHub 来源，无法检查更新；本地目录插件不参与 GitHub 更新检查。")
                .font(T_MICRO)
                .color(muted())
                .wrap(),
        );
    }
    if let Some(hint) = uninstall_hint {
        settings = settings.child(text(hint).font(T_MICRO).color(muted()).wrap());
    }
    if let Some(pid) = pid.as_deref()
        && s.market.confirm_uninstall.as_deref() == Some(pid)
    {
        settings = settings.child(
            text("确认卸载会删除受管插件目录与来源记录，插件数据目录保留。")
                .font(T_MICRO)
                .color(warn_soft())
                .wrap(),
        );
    }

    col()
        .key("market-plugin-detail")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .transition(rise_transition())
        .child(
            col()
                .key("market-detail-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(10.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(info_card)
                .child(settings),
        )
}

fn local_add_tab(s: &AppState) -> El {
    let accent = accent_color();
    let mut root = col()
        .key("market-add-local")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .transition(rise_transition())
        .child(
            col()
                .w_full()
                .padding(14.0)
                .gap(8.0)
                .radius(14.0)
                .fill(accent.alpha(0.045))
                .border(1.0, accent.alpha(0.20))
                .child(
                    text("从本地目录添加插件")
                        .font(T_CARD_NAME)
                        .color(foreground()),
                )
                .child(
                    text("选择含 plugin.json 的插件目录、含 appdock-plugins.json 的多插件仓库根目录，或其直接上级目录；确认预览后会直接引用源目录，不复制也不删除。")
                        .font(T_SMALL)
                        .color(text2())
                        .wrap()
                        .max_lines(3),
                )
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(small_button(
                            "market-local-pick",
                            "选择本地目录",
                            true,
                            true,
                            |s: &mut AppState, tx: &mut Tx| s.plugin_pick_local_dir(tx),
                        )),
                ),
        );
    if let Some(preview) = &s.market.local_preview {
        root = root.child(
            col()
                .key("market-local-preview-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(local_preview_card(s, preview)),
        );
    }
    root
}

fn installed_sidebar(s: &AppState) -> El {
    let total = s.plugins.plugins.len();
    let enabled_count = s
        .plugins
        .plugins
        .iter()
        .filter(|p| p.manifest.is_some() && p.enabled)
        .count();
    let local_dirs = s.plugins.local_dirs.len();
    let header = col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(icon(&crate::icons::PUZZLE, 15.0).color(accent_color()))
                .child(
                    text("已安装插件")
                        .font(T_SIDE_ITEM)
                        .color(foreground()),
                )
                .child(text(format!("{total}")).font(T_MICRO).color(muted())),
        )
        .child(
            text(format!(
                "已启用 {enabled_count} / {total} · 本地目录 {local_dirs} 个"
            ))
            .font(T_MICRO)
            .color(muted())
            .truncate(),
        )
        .child(
            small_button(
                "market-installed-add",
                "添加插件",
                true,
                true,
                |s: &mut AppState, _tx: &mut Tx| s.market.open_add(MarketTab::Local),
            )
            .w_full(),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(
                    small_button(
                        "market-installed-open-dir",
                        "打开目录",
                        true,
                        false,
                        |s: &mut AppState, _tx: &mut Tx| s.plugin_open_dir(),
                    )
                    .grow(1.0),
                )
                .child(
                    small_button(
                        "market-installed-reload",
                        "重新加载",
                        true,
                        false,
                        |s: &mut AppState, _tx: &mut Tx| s.plugin_reload(),
                    )
                    .grow(1.0),
                ),
        );

    let mut list = col()
        .key("market-installed-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if total == 0 {
        list = list.child(
            col()
                .key("market-installed-empty")
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .child(text("还没有插件").font(T_SIDE_ITEM).color(foreground()))
                .child(
                    text("点击上方「添加插件」从本地目录或 GitHub 安装。")
                        .font(T_MICRO)
                        .color(muted())
                        .wrap(),
                ),
        );
    } else {
        for info in &s.plugins.plugins {
            list = list.child(installed_plugin_row(s, info));
        }
    }
    list = list.child(
        text("内置插件（软件库、本地项目、音乐、系统媒体）随客户端提供，不在此管理。")
            .font(T_MICRO)
            .color(muted())
            .wrap(),
    );

    col()
        .key("market-installed")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .transition(rise_transition())
        .child(header)
        .child(list)
}

fn detail_empty_state() -> El {
    col()
        .key("market-detail-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .gap(8.0)
        .child(icon(&crate::icons::PUZZLE, 26.0).color(muted()))
        .child(
            text("选择左侧插件查看详情")
                .font(T_EMPTY_TITLE)
                .color(foreground()),
        )
        .child(
            text("插件详情会显示插件信息与宿主级设置，也可以点击左侧「添加插件」安装新插件。")
                .font(T_SMALL)
                .color(muted())
                .align(Align::Center)
                .wrap()
                .max_w(420.0),
        )
}

fn add_plugin_panel(s: &AppState) -> El {
    let tabs = row()
        .w_full()
        .h(38.0)
        .padding(3.0)
        .gap(3.0)
        .items_center()
        .radius(10.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.06))
        .child(tab_button(
            "本地添加",
            s.market.tab == MarketTab::Local,
            MarketTab::Local,
        ))
        .child(tab_button(
            "官方目录",
            s.market.tab == MarketTab::Discover,
            MarketTab::Discover,
        ))
        .child(tab_button(
            "GitHub 探索",
            s.market.tab == MarketTab::Explore,
            MarketTab::Explore,
        ))
        .child(tab_button(
            "仓库地址",
            s.market.tab == MarketTab::GitHub,
            MarketTab::GitHub,
        ));
    let content = match s.market.tab {
        MarketTab::Local => local_add_tab(s),
        MarketTab::Discover => discover_tab(s),
        MarketTab::Explore => explore_tab(s),
        MarketTab::GitHub => github_tab(s),
        MarketTab::Installed => local_add_tab(s),
    };
    col()
        .key("market-add-panel")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .transition(rise_transition())
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text("添加插件")
                                .font(T_SECTION)
                                .color(foreground()),
                        )
                        .child(
                            text("从本地目录、官方目录、GitHub 探索或仓库地址添加")
                                .font(T_MICRO)
                                .color(muted())
                                .truncate(),
                        ),
                )
                .child(small_button(
                    "market-add-back",
                    "返回插件详情",
                    true,
                    false,
                    |s: &mut AppState, _tx: &mut Tx| s.plugin_market_show_list(),
                )),
        )
        .child(tabs)
        .child(content)
}

fn index_error_state(err: &str) -> El {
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
            text(err.to_string())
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
            |s, _tx| s.market.refresh_index(),
        ))
}

fn discovered_plugin_row(
    key: String,
    button_key: String,
    plugin: &DiscoveredPlugin,
    button_label: &'static str,
) -> El {
    let m = &plugin.manifest;
    let mut features = Vec::new();
    for page in &m.pages {
        features.push(format!("页面 · {}", page.title));
    }
    for widget in &m.widgets {
        features.push(format!("组件 · {}", widget.title));
    }
    for theme in &m.themes {
        features.push(format!("主题 · {}", theme.name));
    }
    const EMPTY_FEATURE: &str = "仅声明元数据";
    let feature_text = if features.is_empty() {
        EMPTY_FEATURE.to_string()
    } else {
        features.join(" · ")
    };
    let path_label = plugin
        .source
        .subdir
        .clone()
        .unwrap_or_else(|| plugin.source.repo_label());
    let source = plugin.source.clone();
    let manifest = plugin.manifest.clone();
    row().key(key)
        .w_full()
        .padding(11.0)
        .gap(9.0)
        .items_center()
        .radius(12.0)
        .fill(overlay(0.03))
        .border(1.0, overlay(0.06))
        .child(
            el().size(34.0, 34.0)
                .radius(10.0)
                .fill(accent_color().alpha(0.12))
                .border(1.0, accent_color().alpha(0.20))
                .center()
                .child(icon(&crate::icons::SPARKLE, 16.0).color(accent_color())),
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
                            text(m.name.clone())
                                .font(T_CARD_NAME)
                                .color(foreground())
                                .truncate(),
                        )
                        .child(
                            text(format!("v{}", m.version))
                                .font(T_MICRO)
                                .color(muted())
                                .truncate(),
                        ),
                )
                .child(
                    text(if m.description.trim().is_empty() {
                        "（无简介）".to_string()
                    } else {
                        m.description.clone()
                    })
                    .font(T_SMALL)
                    .color(text2())
                    .wrap()
                    .max_lines(2),
                )
                .child(
                    text(format!("{feature_text} · {path_label}"))
                        .font(T_MICRO)
                        .color(muted())
                        .truncate(),
                ),
        )
        .child(small_button(
            button_key,
            button_label,
            true,
            false,
            move |s, _tx| {
                s.market.preview_plugin(source.clone(), manifest.clone());
            },
        ))
}

fn explore_repo_card(s: &AppState, index: usize, repo: &GitHubRepoSummary) -> El {
    let repo_key = key_part(&repo.full_name);
    let expanded = s.market.explore_expanded.get(&repo.full_name).cloned();
    let loading = matches!(expanded, Some(RepoPluginsState::Loading));
    let load_label = match &expanded {
        None => "查看插件",
        Some(RepoPluginsState::Loading) => "读取中…",
        Some(RepoPluginsState::Ready { .. }) | Some(RepoPluginsState::Error(_)) => "重新读取",
    };
    let updated = repo
        .updated_at
        .chars()
        .take(10)
        .collect::<String>();
    let meta = if repo.stars > 0 {
        format!("Star {} · 更新于 {updated}", repo.stars)
    } else {
        format!("更新于 {updated}")
    };
    let full_name = repo.full_name.clone();
    let mut card = col()
        .key(format!("market-explore-repo-{repo_key}"))
        .w_full()
        .padding(11.0)
        .gap(8.0)
        .radius(12.0)
        .fill(overlay(0.03))
        .border(1.0, overlay(0.07))
        .child(
            row()
                .w_full()
                .gap(9.0)
                .items_center()
                .child(
                    el().size(34.0, 34.0)
                        .radius(10.0)
                        .fill(accent_color().alpha(0.12))
                        .border(1.0, accent_color().alpha(0.20))
                        .center()
                        .child(icon(&crate::icons::SPARKLE, 16.0).color(accent_color())),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(repo.full_name.clone())
                                .font(T_CARD_NAME)
                                .color(foreground())
                                .truncate(),
                        )
                        .child(
                            text(if repo.description.trim().is_empty() {
                                "未提供仓库简介".to_string()
                            } else {
                                repo.description.clone()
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
                    format!("market-explore-load-{}-{index}", repo_key),
                    load_label,
                    !loading,
                    false,
                    move |s, _tx| {
                        s.market.load_explore_repo(&full_name);
                    },
                )),
        );
    if let Some(state) = expanded {
        match state {
            RepoPluginsState::Loading => {
                card = card.child(
                    row()
                        .key(format!("market-explore-loading-{repo_key}"))
                        .w_full()
                        .gap(7.0)
                        .items_center()
                        .child(
                            icon(&crate::icons::REFRESH, 13.0)
                                .color(muted())
                                .looping(LoopSpec::rotation(0.9).essential(true)),
                        )
                        .child(
                            text("正在读取仓库插件清单…")
                                .font(T_MICRO)
                                .color(muted()),
                        ),
                );
            }
            RepoPluginsState::Error(err) => {
                let err_key = format!("market-explore-error-{repo_key}");
                card = card.child(notice_row(
                    &err_key,
                    "读取该仓库的插件失败",
                    &err,
                    true,
                ));
            }
            RepoPluginsState::Ready { plugins, errors } => {
                for (idx, err) in errors.iter().enumerate() {
                    let err_key = format!("market-explore-plugin-error-{repo_key}-{idx}");
                    card = card.child(notice_row(
                        &err_key,
                        "仓库中有插件清单无法加载",
                        err,
                        false,
                    ));
                }
                if plugins.is_empty() {
                    card = card.child(
                        text("没有可安装的插件")
                            .font(T_MICRO)
                            .color(muted())
                            .px(2.0),
                    );
                } else {
                    for (idx, plugin) in plugins.iter().enumerate() {
                        card = card.child(discovered_plugin_row(
                            format!("market-explore-plugin-{repo_key}-{idx}"),
                            format!("market-explore-install-{repo_key}-{idx}"),
                            plugin,
                            "预览 / 安装",
                        ));
                    }
                }
            }
        }
    }
    card
}

fn explore_tab(s: &AppState) -> El {
    let now = crate::activity::now_secs();
    let updated = s
        .market
        .explore_cache_time
        .map(|ts| format!("上次更新：{}", format_relative(ts, now)))
        .unwrap_or_default();
    let meta_text = if s.market.explore_loaded || !s.market.explore_repos.is_empty() {
        format!(
            "GitHub topic: {} · 共 {} 个仓库 · 已加载 {}{}",
            appdock_core::github::PLUGIN_SEARCH_TOPIC,
            s.market.explore_total_count,
            s.market.explore_repos.len(),
            if updated.is_empty() {
                String::new()
            } else {
                format!(" · {updated}")
            }
        )
    } else {
        format!(
            "搜索所有添加 GitHub topic「{}」的公开插件仓库（未审核）",
            appdock_core::github::PLUGIN_SEARCH_TOPIC
        )
    };
    let top = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(
            text(meta_text)
                .font(T_MICRO)
                .color(muted())
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .child(small_button(
            "market-explore-refresh",
            if s.market.explore_loading {
                "搜索中…"
            } else {
                "刷新搜索"
            },
            !s.market.explore_loading,
            false,
            |s, _tx| s.market.refresh_explore(),
        ));

    let mut root = col()
        .key("market-explore")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .transition(rise_transition())
        .child(top);

    if let Some(err) = &s.market.explore_error
        && !s.market.explore_repos.is_empty()
    {
        root = root.child(notice_row(
            "market-explore-error",
            "搜索刷新失败，当前显示缓存列表",
            err,
            true,
        ));
    }
    if let Some(err) = &s.market.explore_cache_error {
        root = root.child(notice_row(
            "market-explore-cache-warning",
            "GitHub 探索缓存不可用",
            err,
            false,
        ));
    }

    if s.market.explore_loading && s.market.explore_repos.is_empty() {
        return root.child(
            col()
                .key("market-explore-loading")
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
                .child(
                    text("正在搜索 GitHub 上的 AppDock 插件仓库…")
                        .font(T_SMALL)
                        .color(muted()),
                ),
        );
    }
    if let Some(err) = &s.market.explore_error
        && s.market.explore_repos.is_empty()
    {
        return root.child(
            col()
                .key("market-explore-error")
                .w_full()
                .grow(1.0)
                .items_center()
                .justify_center()
                .gap(8.0)
                .padding(12.0)
                .child(icon(&crate::icons::SHIELD, 24.0).color(danger_soft()))
                .child(
                    text("搜索 GitHub 插件失败")
                        .font(T_EMPTY_TITLE)
                        .color(foreground()),
                )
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
                    "market-explore-retry",
                    "重试",
                    true,
                    false,
                    |s, _tx| s.market.refresh_explore(),
                )),
        );
    }
    if s.market.explore_repos.is_empty() {
        return root.child(
            col()
                .key("market-explore-empty")
                .w_full()
                .grow(1.0)
                .items_center()
                .justify_center()
                .gap(8.0)
                .child(icon(&crate::icons::SPARKLE, 24.0).color(muted()))
                .child(
                    text("还没有发现带 topic 的插件仓库")
                        .font(T_EMPTY_TITLE)
                        .color(foreground()),
                )
                .child(
                    text(format!(
                        "插件仓库在 GitHub 添加 topic「{}」并声明 {} 后就会出现在这里；也可以直接用「GitHub 仓库」输入地址安装。",
                        appdock_core::github::PLUGIN_SEARCH_TOPIC,
                        appdock_core::github::COLLECTION_MANIFEST_FILE
                    ))
                    .font(T_SMALL)
                    .color(muted())
                    .align(Align::Center)
                    .wrap()
                    .max_w(540.0),
                ),
        );
    }

    let mut list = col()
        .key("market-explore-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    for (idx, repo) in s.market.explore_repos.iter().enumerate() {
        list = list.child(explore_repo_card(s, idx, repo));
    }
    root = root.child(list);
    if s.market.can_load_more_explore() {
        root = root.child(
            row()
                .w_full()
                .justify_center()
                .child(small_button(
                    "market-explore-more",
                    "加载更多仓库",
                    true,
                    false,
                    |s, _tx| s.market.load_more_explore(),
                )),
        );
    }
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
        .align_y(Align::Center)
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
        if s.market.preview_loading {
            "读取中…"
        } else {
            "读取插件信息"
        },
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

    let hint = text(format!(
        "读取仓库根目录的 {}（可包含多个子插件，安装时选择）或兼容旧单插件 plugin.json；也支持 owner/repo@ref 或 /tree/<分支>/<子目录>。",
        appdock_core::github::COLLECTION_MANIFEST_FILE
    ))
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
            .child(
                text("正在读取仓库插件信息…")
                    .font(T_SMALL)
                    .color(muted()),
            )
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
                    .child(
                        text("读取插件信息失败")
                            .font(T_SIDE_ITEM)
                            .color(danger_soft()),
                    ),
            )
            .child(
                text(err.clone())
                    .font(T_SMALL)
                    .color(text2())
                    .wrap()
                    .max_lines(5),
            )
    } else if let Some(view) = &s.market.repo_discovery {
        let mut list = col()
            .key("market-repo-plugins")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(8.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                text(format!(
                    "发现 {} 个插件，请选择要预览并安装的插件：",
                    view.plugins.len()
                ))
                .font(T_SMALL)
                .color(text2()),
            );
        for (idx, err) in view.errors.iter().enumerate() {
            let err_key = format!("market-repo-plugin-error-{idx}");
            list = list.child(notice_row(
                &err_key,
                "仓库中有插件清单无法加载",
                err,
                false,
            ));
        }
        for (idx, plugin) in view.plugins.iter().enumerate() {
            list = list.child(discovered_plugin_row(
                format!("market-repo-plugin-{idx}"),
                format!("market-repo-plugin-select-{idx}"),
                plugin,
                "预览 / 安装",
            ));
        }
        list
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
        let entry_cmd = if m.entry.is_empty() {
            "（无：主题包不启动外部进程）".to_string()
        } else {
            m.entry.join(" ")
        };
        let mut features = Vec::new();
        for page in &m.pages {
            features.push(format!("页面 · {}", page.title));
        }
        for widget in &m.widgets {
            features.push(format!("组件 · {}", widget.title));
        }
        for theme in &m.themes {
            features.push(format!("主题 · {}", theme.name));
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
                                    if m.author.trim().is_empty() {
                                        "未知作者"
                                    } else {
                                        m.author.trim()
                                    },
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
                text(format!(
                    "本机已安装 v{iv}；确认后会替换原有插件目录，已保存的组件配置不会丢失。"
                ))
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
            .child(
                text("从 GitHub 仓库安装插件")
                    .font(T_EMPTY_TITLE)
                    .color(foreground()),
            )
            .child(
                text("输入仓库地址并读取插件信息；多插件仓库会先列出全部子插件，再选择要安装的那个。")
                    .font(T_SMALL)
                    .color(muted())
                    .align(Align::Center)
                    .wrap()
                    .max_w(460.0),
            )
    };

    let scroll_body = s.market.preview.is_some() || s.market.preview_error.is_some();
    let mut root = col()
        .key("market-github")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .transition(rise_transition())
        .child(input_row)
        .child(hint);
    if scroll_body {
        root = root.child(
            col()
                .key("market-github-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        );
    } else {
        root = root.child(body);
    }
    root
}

pub fn market_modal(s: &AppState, viewport: Viewport) -> El {
    if !s.market.open {
        return el().size(0.0, 0.0);
    }
    let (dialog_w, dialog_h) = viewport.fit_dialog(1060.0, 700.0);
    let pad = if viewport.is_compact() { 16.0 } else { 22.0 };
    let sidebar_w = if viewport.is_compact() { 220.0 } else { 268.0 };
    let close_btn = el().key("market-close")
        .role("button")
        .label("关闭插件管理")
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
                    text("PLUGINS")
                        .font(T_DRAWER_EYEBROW)
                        .color(accent_color()),
                )
                .child(
                    text("插件管理")
                        .font(TextStyle::new(22.0, 750.0).tracking(-0.3))
                        .color(foreground()),
                )
                .child(
                    text("左侧选择已安装插件查看详情与设置，或添加本地 / GitHub 插件")
                        .font(T_SMALL)
                        .color(muted()),
                ),
        )
        .child(close_btn);

    let sidebar = col()
        .key("market-sidebar-pane")
        .w(sidebar_w)
        .min_w(sidebar_w)
        .h_full()
        .min_h(0.0)
        .padding(12.0)
        .radius(16.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.06))
        .child(installed_sidebar(s));

    let in_add = s.market.tab != MarketTab::Installed;
    let right_content = if in_add {
        add_plugin_panel(s)
    } else if s.market.detail_dir.is_some() {
        plugin_detail_view(s)
    } else {
        detail_empty_state()
    };
    let right_pane = col()
        .key("market-right-pane")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .padding(14.0)
        .radius(16.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.06))
        .child(right_content);

    let body = row()
        .key("market-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .items_start()
        .child(sidebar)
        .child(right_pane);

    let footer = row()
        .w_full()
        .gap(7.0)
        .items_start()
        .child(icon(&crate::icons::SHIELD, 13.0).color(muted()))
        .child(
            text("插件会在本机以当前用户权限执行任意代码，请只安装你信任的来源；安装前会展示 plugin.json 预览。GitHub 探索结果未经过官方审核。")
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
        .label("插件管理")
        .w(dialog_w)
        .h(dialog_h)
        .min_h(0.0)
        .padding(pad)
        .gap(12.0)
        .radius(20.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .modal_tx(true, AppState::close_plugin_market)
        .on_escape(AppState::close_plugin_market)
        .child(header)
        .child(body)
        .child(footer);

    el().key("market-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(dialog)
}
