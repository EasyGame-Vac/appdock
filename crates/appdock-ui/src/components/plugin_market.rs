//! 插件管理弹窗：左侧已安装插件列表 + 右侧详情 / 待添加插件来源扫描列表。

use std::collections::HashMap;

use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, LoopSpec, ScrollSpec, Tx, col, el, icon, row, text, text_input};

use crate::AppState;
use crate::plugin_market::{MarketTab, PluginMarketState};
use crate::plugins::PluginInfo;
use crate::theme::*;

fn accent_color() -> Color {
    crate::theme::accent()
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

    if let Some(pid) = pid.clone()
        && s.plugins.can_uninstall(&pid)
    {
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
                        if s.market.confirm_uninstall.as_deref() == Some(cancel_pid.as_str()) {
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
            text("该插件没有记录 GitHub 来源（例如从本地来源添加），无法检查更新。")
                .font(T_MICRO)
                .color(muted())
                .wrap(),
        );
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

fn installed_sidebar(s: &AppState) -> El {
    let total = s.plugins.plugins.len();
    let enabled_count = s
        .plugins
        .plugins
        .iter()
        .filter(|p| p.manifest.is_some() && p.enabled)
        .count();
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
            text(format!("已启用 {enabled_count} / {total}"))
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

fn pending_origin_label(origin: &crate::plugin_market::PendingPluginOrigin) -> String {
    match origin {
        crate::plugin_market::PendingPluginOrigin::Local { dir } => {
            format!("本地 · {}", dir.display())
        }
        crate::plugin_market::PendingPluginOrigin::GitHub { source } => {
            format!("GitHub · {}", source.display())
        }
    }
}

fn pending_plugin_row(
    s: &AppState,
    entry: &crate::plugin_market::PendingPluginEntry,
    key_base: String,
    same_id_count: usize,
) -> El {
    let Some(manifest) = &entry.manifest else {
        return row()
            .key(format!("{key_base}-invalid"))
            .w_full()
            .padding(10.0)
            .gap(8.0)
            .items_start()
            .radius(12.0)
            .fill(danger_a(0.05))
            .border(1.0, danger_a(0.16))
            .child(icon(&crate::icons::SHIELD, 16.0).color(danger_soft()))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text("无效插件")
                            .font(T_SIDE_ITEM)
                            .color(danger_soft()),
                    )
                    .child(
                        text(pending_origin_label(&entry.origin))
                            .font(T_MICRO)
                            .color(muted())
                            .truncate(),
                    )
                    .child(
                        text(
                            entry
                                .error
                                .clone()
                                .unwrap_or_else(|| "plugin.json 校验失败".to_string()),
                        )
                        .font(T_MICRO)
                        .color(text2())
                        .wrap()
                        .max_lines(3),
                    ),
            );
    };
    let id = manifest.id.as_str();
    let installed_version = s
        .plugins
        .plugins
        .iter()
        .find(|p| p.id() == Some(id))
        .and_then(|p| p.manifest.as_ref())
        .map(|m| m.version.clone());
    let update_available = installed_version
        .as_deref()
        .is_some_and(|iv| PluginMarketState::is_update(&manifest.version, iv));
    let already_added = installed_version.is_some() && !update_available;
    let conflict = same_id_count > 1;
    let (status_label, status_fg, status_bg, status_border) = if conflict {
        (
            "来源冲突",
            danger_soft(),
            danger_a(0.10),
            danger_a(0.24),
        )
    } else if update_available {
        ("可更新", warn_soft(), warn_a(0.10), warn_a(0.24))
    } else if already_added {
        (
            "已添加",
            accent_color(),
            accent_color().alpha(0.12),
            accent_color().alpha(0.22),
        )
    } else {
        ("未添加", text2(), overlay(0.05), overlay(0.08))
    };
    let features = installed_feature_text(manifest);
    let description = manifest.description.trim().to_string();
    let mut title_row = row()
        .gap(6.0)
        .items_center()
        .child(
            text(manifest.name.clone())
                .font(T_CARD_NAME)
                .color(foreground())
                .truncate(),
        )
        .child(
            text(format!("v{}", manifest.version))
                .font(T_MICRO)
                .color(muted()),
        )
        .child(
            el().h(19.0)
                .px(6.0)
                .radius(6.0)
                .fill(status_bg)
                .border(1.0, status_border)
                .center()
                .child(text(status_label).font(T_MICRO).color(status_fg)),
        );
    if conflict {
        title_row = title_row.child(
            text("多个来源提供同一 ID，请移除其中一个来源")
                .font(T_MICRO)
                .color(danger_soft())
                .truncate(),
        );
    }
    let mut body = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(title_row);
    if !description.is_empty() {
        body = body.child(
            text(description)
                .font(T_SMALL)
                .color(text2())
                .wrap()
                .max_lines(2),
        );
    }
    body = body.child(
        text(format!(
            "{}{} · {}",
            if features.is_empty() {
                String::new()
            } else {
                format!("{features} · ")
            },
            pending_origin_label(&entry.origin),
            id
        ))
        .font(T_MICRO)
        .color(muted())
        .truncate(),
    );

    let button_label = if conflict {
        "来源冲突"
    } else if already_added {
        "已添加"
    } else if update_available {
        "更新"
    } else {
        "添加"
    };
    let enabled = !conflict && !already_added && !s.market.installing;
    let entry_for_click = entry.clone();
    let action = small_button(
        format!("{key_base}-action"),
        button_label,
        enabled,
        !already_added && !conflict,
        move |s: &mut AppState, _tx: &mut Tx| {
            if !s.market.installing {
                s.market.install_pending(entry_for_click.clone());
            }
        },
    );

    row()
        .key(format!("{key_base}-row"))
        .w_full()
        .padding(10.0)
        .gap(9.0)
        .items_start()
        .radius(12.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.05))
        .child(
            el().size(32.0, 32.0)
                .radius(9.0)
                .fill(accent_color().alpha(0.12))
                .border(1.0, accent_color().alpha(0.20))
                .center()
                .child(icon(&crate::icons::SPARKLE, 15.0).color(accent_color())),
        )
        .child(body)
        .child(action)
}

fn add_plugin_panel(s: &AppState) -> El {
    let input = text_input(&s.market.add_input, TextStyle::new(12.5, 500.0))
        .key("market-add-source-input")
        .label("插件来源")
        .placeholder("输入本地目录或 GitHub 地址，例如 D:\\Self\\appdock-plugins 或 https://github.com/EasyGame-Vac/appdock-plugins", muted())
        .color(foreground())
        .h(36.0)
        .px(12.0)
        .align_y(Align::Center)
        .grow(1.0)
        .min_w(0.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.07))
        .radius(9.0)
        .on_edit(|s: &mut AppState| &mut s.market.add_input)
        .on_submit(|s: &mut AppState, _tx: &mut Tx| s.market.submit_add_source());

    let mut root = col()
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
                            text("输入本地目录或 GitHub 地址，自动扫描该来源里的所有插件并加入待添加列表")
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
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(input)
                .child(small_button(
                    "market-add-source-scan",
                    "扫描",
                    true,
                    true,
                    |s: &mut AppState, _tx: &mut Tx| s.market.submit_add_source(),
                )),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .flex_wrap()
                .child(small_button(
                    "market-add-pick-local",
                    "选择本地目录",
                    true,
                    false,
                    |s: &mut AppState, tx: &mut Tx| s.plugin_pick_add_source_dir(tx),
                ))
                .child(small_button(
                    "market-add-official-repo",
                    "添加官方插件仓库",
                    true,
                    false,
                    |s: &mut AppState, _tx: &mut Tx| {
                        s.market.queue_add_source(
                            "https://github.com/EasyGame-Vac/appdock-plugins",
                        );
                    },
                ))
                .child(
                    text("来源仅用于本次扫描，不会记录为本地插件目录。")
                        .font(T_MICRO)
                        .color(muted())
                        .wrap(),
                ),
        );
    if let Some(err) = &s.market.add_input_error {
        root = root.child(notice_row(
            "market-add-input-error",
            "来源无效",
            err,
            true,
        ));
    }
    if let Some(err) = &s.market.install_error {
        root = root.child(notice_row(
            "market-add-install-error",
            "添加插件失败",
            err,
            true,
        ));
    }

    let mut id_counts: HashMap<&str, usize> = HashMap::new();
    for source in &s.market.add_sources {
        for entry in &source.entries {
            if let Some(manifest) = &entry.manifest {
                *id_counts.entry(manifest.id.as_str()).or_insert(0) += 1;
            }
        }
    }

    let mut list = col()
        .key("market-add-pending-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if s.market.add_sources.is_empty() {
        list = list.child(
            col()
                .key("market-add-pending-empty")
                .w_full()
                .padding(18.0)
                .items_center()
                .justify_center()
                .gap(6.0)
                .radius(14.0)
                .fill(overlay(0.025))
                .border(1.0, overlay(0.06))
                .child(icon(&crate::icons::PUZZLE, 24.0).color(muted()))
                .child(
                    text("还没有待添加插件")
                        .font(T_EMPTY_TITLE)
                        .color(foreground()),
                )
                .child(
                    text("在上方输入本地目录或 GitHub 地址后点击「扫描」，发现的插件会显示在这里，并根据是否已安装标记状态。")
                        .font(T_SMALL)
                        .color(muted())
                        .align(Align::Center)
                        .wrap()
                        .max_w(460.0),
                ),
        );
    }
    for source in &s.market.add_sources {
        let source_key = format!("market-add-source-{}", source.id);
        let summary = if source.loading {
            "正在扫描来源…".to_string()
        } else if !source.error.is_none() {
            "扫描失败".to_string()
        } else {
            format!("发现 {} 个插件", source.entries.len())
        };
        let source_id = source.id;
        let mut card = col()
            .key(source_key.clone())
            .w_full()
            .padding(12.0)
            .gap(8.0)
            .radius(14.0)
            .fill(panel_muted_bg())
            .border(1.0, overlay(0.08))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(icon(&crate::icons::FOLDER, 16.0).color(accent_color()))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(source.input.clone())
                                    .font(T_SIDE_ITEM)
                                    .color(foreground())
                                    .truncate(),
                            )
                            .child(text(summary).font(T_MICRO).color(muted())),
                    )
                    .child(small_button(
                        format!("market-add-source-remove-{source_id}"),
                        "移除来源",
                        true,
                        false,
                        move |s: &mut AppState, _tx: &mut Tx| {
                            s.market.remove_add_source(source_id);
                        },
                    )),
            );
        if source.loading {
            card = card.child(
                row()
                    .gap(7.0)
                    .items_center()
                    .child(
                        icon(&crate::icons::REFRESH, 15.0)
                            .color(muted())
                            .looping(LoopSpec::rotation(0.9).essential(true)),
                    )
                    .child(
                        text("正在读取来源中的插件…")
                            .font(T_SMALL)
                            .color(muted()),
                    ),
            );
        }
        if let Some(err) = &source.error {
            card = card.child(notice_row(
                &format!("market-add-source-error-{source_id}"),
                "扫描来源失败",
                err,
                true,
            ));
        }
        for (idx, err) in source.errors.iter().enumerate() {
            card = card.child(notice_row(
                &format!("market-add-source-{source_id}-plugin-error-{idx}"),
                "来源中有插件无法加载",
                err,
                true,
            ));
        }
        for (idx, entry) in source.entries.iter().enumerate() {
            let same_id_count = entry
                .manifest
                .as_ref()
                .map(|m| *id_counts.get(m.id.as_str()).unwrap_or(&1))
                .unwrap_or(0);
            card = card.child(pending_plugin_row(
                s,
                entry,
                format!("market-add-pending-{source_id}-{idx}"),
                same_id_count,
            ));
        }
        list = list.child(card);
    }
    root.child(list)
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
