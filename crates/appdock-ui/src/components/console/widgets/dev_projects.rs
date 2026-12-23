//! 「本地项目」组件：展示 devctl 登记的项目，支持启动 / 停止 / 重启、打开地址、查看日志。

use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, El, Icon, LoopSpec, ScrollSpec, Tx, col, el, icon, row, text};

use crate::AppState;
use crate::components::common::{accent_ink, dot};
use crate::devctl::{DevLogsView, DevProject};
use crate::icons;
use crate::theme::*;

const LOG_FONT: TextStyle = TextStyle::new(11.0, 400.0).lh(16.0).mono();

fn format_uptime(ms: u64) -> String {
    let secs = ms / 1000;
    if secs < 60 {
        format!("运行 {} 秒", secs.max(1))
    } else if secs < 3600 {
        format!("运行 {} 分钟", secs / 60)
    } else if secs < 86400 {
        format!("运行 {} 小时", secs / 3600)
    } else {
        format!("运行 {} 天", secs / 86400)
    }
}

fn status_info(s: &AppState, project: &DevProject) -> (String, Color) {
    if let Some(op) = s.devctl.pending.get(&project.name) {
        return (op.progress().to_string(), warn_soft());
    }
    match project.status.as_str() {
        "online" => {
            if project.ready == Some(false) {
                ("在线 · 未就绪".into(), warn_soft())
            } else {
                ("在线".into(), ok_soft())
            }
        }
        "stopped" => ("已停止".into(), muted()),
        "errored" => ("异常".into(), danger_soft()),
        "launching" => ("启动中".into(), warn_soft()),
        "stopping" => ("停止中".into(), warn_soft()),
        "waiting restart" | "waiting_restart" => ("等待重启".into(), warn_soft()),
        other => (other.to_string(), text2()),
    }
}

fn icon_action(
    item_id: u64,
    key: String,
    ic: &'static Icon,
    label: String,
    enabled: bool,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    let base = el().key(key)
        .size(28.0, 28.0)
        .radius(8.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .center();
    if enabled {
        super::observe_card_press(
            item_id,
            base.role("button")
                .label(label)
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .hover_fill(overlay(0.10))
                .press_scale(0.94)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| action(s))
                .child(icon(ic, 12.0).color(text2())),
        )
    } else {
        base.opacity(0.36).child(icon(ic, 12.0).color(muted()))
    }
}

fn refresh_button(item_id: u64, key: String, label: String, loading: bool) -> El {
    let base = el().key(key)
        .size(28.0, 28.0)
        .radius(8.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .center()
        .child({
            let ic = icon(&icons::REFRESH, 13.0).color(if loading { muted() } else { text2() });
            if loading {
                ic.looping(LoopSpec::rotation(0.9).essential(true))
            } else {
                ic
            }
        });
    if loading {
        base.opacity(0.55)
    } else {
        super::observe_card_press(
            item_id,
            base.role("button")
                .label(label)
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .hover_fill(overlay(0.10))
                .press_scale(0.94)
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.devctl_refresh()),
        )
    }
}

fn primary_action(s: &AppState, item_id: u64, project: &DevProject, accent: Color) -> El {
    let name = project.name.clone();
    let key = format!("devproj-{}-toggle", project.name);
    if let Some(op) = s.devctl.pending.get(&project.name) {
        return el().key(key)
            .h(28.0)
            .min_w(78.0)
            .px(9.0)
            .radius(8.0)
            .gap(5.0)
            .center()
            .fill(warn_a(0.10))
            .border(1.0, warn_a(0.26))
            .child(
                icon(&icons::REFRESH, 11.0)
                    .color(warn_soft())
                    .looping(LoopSpec::rotation(0.9).essential(true)),
            )
            .child(text(op.progress()).font(T_MICRO).color(warn_soft()));
    }
    if project.is_online() {
        let stop_name = name.clone();
        super::observe_card_press(
            item_id,
            el().key(key)
                .role("button")
                .label(format!("停止 {name}"))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(28.0)
                .min_w(66.0)
                .px(10.0)
                .radius(8.0)
                .gap(5.0)
                .center()
                .fill(danger_a(0.10))
                .border(1.0, danger_a(0.28))
                .hover_fill(danger_a(0.18))
                .press_scale(0.96)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.devctl_stop(&stop_name))
                .child(icon(&icons::STOP, 11.0).color(danger_soft()))
                .child(text("停止").font(T_BTN).color(danger_soft())),
        )
    } else {
        let start_name = name.clone();
        super::observe_card_press(
            item_id,
            el().key(key)
                .role("button")
                .label(format!("启动 {name}"))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(28.0)
                .min_w(66.0)
                .px(10.0)
                .radius(8.0)
                .gap(5.0)
                .center()
                .fill(accent.alpha(0.12))
                .border(1.0, accent.alpha(0.28))
                .hover_fill(accent.alpha(0.20))
                .press_scale(0.96)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.devctl_start(&start_name))
                .child(icon(&icons::PLAY, 11.0).color(accent_ink(accent)))
                .child(text("启动").font(T_BTN).color(accent_ink(accent))),
        )
    }
}

fn project_row(s: &AppState, item_id: u64, project: &DevProject) -> El {
    let accent = crate::theme::accent();
    let pending = s.devctl.pending.contains_key(&project.name);
    let (status_text, status_color) = status_info(s, project);
    let mut meta = if let Some(port) = project.port {
        format!("端口 {port}")
    } else if !project.cmd.trim().is_empty() {
        project.cmd.clone()
    } else {
        project.dir.clone()
    };
    if project.is_online()
        && let Some(ms) = project.uptime_ms
    {
        meta.push_str(&format!(" · {}", format_uptime(ms)));
    }
    if let Some(restarts) = project.restarts
        && restarts > 0
    {
        meta.push_str(&format!(" · 重启 {restarts} 次"));
    }

    let restart_name = project.name.clone();
    let open_name = project.name.clone();
    let logs_name = project.name.clone();

    row()
        .key(format!("devproj-{}", project.name))
        .w_full()
        .h(62.0)
        .px(10.0)
        .gap(7.0)
        .items_center()
        .radius(10.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.05))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(project.name.clone())
                        .font(T_CARD_NAME)
                        .color(foreground())
                        .truncate(),
                )
                .child(
                    row()
                        .w_full()
                        .gap(4.0)
                        .items_center()
                        .child(dot(status_color, 5.0))
                        .child(text(status_text).font(T_MICRO).color(status_color))
                        .child(
                            text(format!(" · {meta}"))
                                .font(T_MICRO)
                                .color(muted())
                                .truncate()
                                .min_w(0.0)
                                .grow(1.0),
                        ),
                ),
        )
        .child(primary_action(s, item_id, project, accent))
        .child(icon_action(
            item_id,
            format!("devproj-{}-restart", project.name),
            &icons::REFRESH,
            format!("重启 {}", project.name),
            !pending,
            move |s| s.devctl_restart(&restart_name),
        ))
        .child(icon_action(
            item_id,
            format!("devproj-{}-open", project.name),
            &icons::ARROW_RIGHT,
            format!("打开 {}", project.name),
            project.url.is_some(),
            move |s| s.devctl_open_project(&open_name),
        ))
        .child(icon_action(
            item_id,
            format!("devproj-{}-logs", project.name),
            &icons::NOTE,
            format!("查看 {} 日志", project.name),
            project.managed && !pending,
            move |s| s.devctl_open_logs(&logs_name),
        ))
}

pub fn render(s: &AppState, item_id: u64) -> El {
    let dev = &s.devctl;
    let online = dev.projects.iter().filter(|p| p.is_online()).count();
    // 列表已有内容时的周期后台刷新不显示「刷新中」提示，避免界面每隔几秒跳动。
    let show_loading = dev.loading && dev.projects.is_empty();
    let summary = if show_loading {
        "正在读取本地项目…".to_string()
    } else if !dev.projects.is_empty() {
        format!("{} 个项目 · {} 个在线", dev.projects.len(), online)
    } else if dev.error.is_some() {
        "读取失败".into()
    } else if !dev.loaded {
        "等待读取…".into()
    } else {
        "还没有项目".into()
    };

    let header = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(
            text(summary)
                .font(T_MICRO)
                .color(muted())
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .child(refresh_button(
            item_id,
            "devctl-refresh".into(),
            "刷新本地项目".into(),
            show_loading,
        ));

    let body: El = if dev.projects.is_empty() {
        if !dev.loaded || (dev.loading && dev.error.is_none()) {
            col()
                .key("devctl-loading")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .items_center()
                .justify_center()
                .gap(8.0)
                .child(
                    icon(&icons::REFRESH, 24.0)
                        .color(muted())
                        .looping(LoopSpec::rotation(0.9).essential(true)),
                )
                .child(
                    text("正在读取本地项目…")
                        .font(T_SMALL)
                        .color(muted()),
                )
        } else if let Some(err) = &dev.error {
            col()
                .key("devctl-error")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .items_center()
                .justify_center()
                .gap(4.0)
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(icon(&icons::SHIELD, 15.0).color(danger_soft()))
                        .child(
                            text("无法读取本地项目")
                                .font(rune::tok::TextStyle::new(13.0, 700.0))
                                .color(foreground()),
                        ),
                )
                .child(
                    text(err.clone())
                        .font(T_MICRO)
                        .color(text2())
                        .align(Align::Center)
                        .wrap()
                        .max_lines(3)
                        .max_w(390.0),
                )
                .child(
                    text("首次使用需在 devctl 目录执行 npm install，并运行 devctl init 初始化配置。")
                        .font(T_MICRO)
                        .color(muted())
                        .align(Align::Center)
                        .wrap()
                        .max_lines(2)
                        .max_w(360.0),
                )
                .child(super::observe_card_press(
                    item_id,
                    el().key("devctl-retry")
                        .role("button")
                        .label("重新读取本地项目")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(26.0)
                        .px(10.0)
                        .radius(7.0)
                        .gap(5.0)
                        .center()
                        .fill(overlay(0.04))
                        .border(1.0, overlay(0.07))
                        .hover_fill(overlay(0.08))
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.devctl_refresh())
                        .child(icon(&icons::REFRESH, 11.0).color(text2()))
                        .child(text("重新读取").font(T_MICRO).color(foreground())),
                ))
        } else {
            col()
                .key("devctl-empty")
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .gap(4.0)
                .child(icon(&icons::TERMINAL, 20.0).color(muted()))
                .child(
                    text("还没有登记项目")
                        .font(rune::tok::TextStyle::new(14.0, 700.0))
                        .color(foreground()),
                )
                .child(
                    text("在项目目录执行 devctl up 登记并启动项目，或用 devctl add 添加后点击刷新。")
                        .font(T_MICRO)
                        .color(muted())
                        .align(Align::Center)
                        .wrap()
                        .max_w(320.0),
                )
                .child(super::observe_card_press(
                    item_id,
                    el().key("devctl-empty-refresh")
                        .role("button")
                        .label("刷新本地项目")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(28.0)
                        .px(11.0)
                        .radius(8.0)
                        .gap(5.0)
                        .center()
                        .fill(overlay(0.04))
                        .border(1.0, overlay(0.07))
                        .hover_fill(overlay(0.08))
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.devctl_refresh())
                        .child(icon(&icons::REFRESH, 12.0).color(text2()))
                        .child(text("刷新").font(T_MICRO).color(foreground())),
                ))
        }
    } else {
        let mut list = col()
            .key("devctl-list")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(6.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            });
        for project in &dev.projects {
            list = list.child(project_row(s, item_id, project));
        }
        let mut root = col()
            .key("devctl-projects")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(6.0);
        if let Some(err) = &dev.error {
            root = root.child(
                row()
                    .key("devctl-stale-error")
                    .w_full()
                    .padding(8.0)
                    .gap(6.0)
                    .items_center()
                    .radius(10.0)
                    .fill(warn_a(0.10))
                    .border(1.0, warn_a(0.24))
                    .child(icon(&icons::INFO, 12.0).color(warn_soft()))
                    .child(
                        text(format!("刷新失败：{err}（显示上次结果）"))
                            .font(T_MICRO)
                            .color(warn_soft())
                            .wrap()
                            .max_lines(2)
                            .min_w(0.0)
                            .grow(1.0),
                    ),
            );
        }
        root = root.child(list);
        root
    };

    let mut root = col()
        .key("dev-projects-widget")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(6.0)
        .child(header);
    if let Some(err) = &dev.action_error {
        root = root.child(
            row()
                .key("devctl-action-error")
                .w_full()
                .padding(8.0)
                .gap(6.0)
                .items_center()
                .radius(10.0)
                .fill(danger_a(0.10))
                .border(1.0, danger_a(0.26))
                .child(icon(&icons::INFO, 12.0).color(danger_soft()))
                .child(
                    text(err.clone())
                        .font(T_MICRO)
                        .color(danger_soft())
                        .wrap()
                        .max_lines(3)
                        .min_w(0.0)
                        .grow(1.0),
                )
                .child(
                    el().key("devctl-action-error-close")
                        .role("button")
                        .label("关闭操作失败提示")
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .size(22.0, 22.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(overlay(0.10))
                        .on_press(|s: &mut AppState, _tx: &mut Tx| {
                            s.devctl.action_error = None;
                        })
                        .child(icon(&icons::CLOSE, 11.0).color(danger_soft())),
                ),
        );
    }
    root.child(body)
}

/* ---------------- 日志弹窗 ---------------- */

pub fn devctl_logs_backdrop() -> El {
    el().key("devctl-logs-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.64))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, tx: &mut Tx| s.close_devctl_logs(tx))
}

fn log_section(title: &'static str, lines: &[String], color: Color, empty_text: &'static str) -> El {
    let mut section = col().w_full().gap(3.0).child(
        text(title)
            .font(T_SIDE_LABEL)
            .color(muted())
            .pb(2.0),
    );
    if lines.is_empty() {
        section = section.child(
            text(empty_text)
                .font(LOG_FONT)
                .color(muted()),
        );
    } else {
        for (index, line) in lines.iter().enumerate() {
            section = section.child(
                text(line.clone())
                    .key(format!("log-{title}-{index}"))
                    .font(LOG_FONT)
                    .color(color)
                    .w_full()
                    .wrap(),
            );
        }
    }
    section
}

fn logs_body(logs: &DevLogsView) -> El {
    if logs.loading {
        return col()
            .key("devlogs-loading")
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(
                icon(&icons::REFRESH, 22.0)
                    .color(muted())
                    .looping(LoopSpec::rotation(0.9).essential(true)),
            )
            .child(text("正在读取日志…").font(T_SMALL).color(muted()));
    }
    if let Some(err) = &logs.error {
        return col()
            .key("devlogs-error")
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(icon(&icons::SHIELD, 22.0).color(danger_soft()))
            .child(
                text("读取日志失败")
                    .font(T_EMPTY_TITLE)
                    .color(foreground()),
            )
            .child(
                text(err.clone())
                    .font(T_SMALL)
                    .color(text2())
                    .align(Align::Center)
                    .wrap()
                    .max_lines(5)
                    .max_w(520.0),
            )
            .child(
                el().key("devlogs-retry")
                    .role("button")
                    .label("重新读取日志")
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(32.0)
                    .px(13.0)
                    .radius(16.0)
                    .gap(6.0)
                    .center()
                    .fill(overlay(0.06))
                    .border(1.0, overlay(0.09))
                    .hover_fill(overlay(0.10))
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.devctl_refresh_logs())
                    .child(icon(&icons::REFRESH, 13.0).color(text2()))
                    .child(text("重试").font(T_BTN).color(foreground())),
            );
    }
    if logs.out.is_empty() && logs.err.is_empty() {
        return col()
            .key("devlogs-empty")
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .child(text("暂无日志输出").font(T_SMALL).color(muted()));
    }
    col()
        .key("devlogs-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(4.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(12.0)
        .child(log_section(
            "标准输出 OUT",
            &logs.out,
            text2(),
            "（无标准输出）",
        ))
        .child(log_section(
            "错误输出 ERR",
            &logs.err,
            danger_soft(),
            "（无错误输出）",
        ))
}

pub fn devctl_logs_modal(s: &AppState, viewport: Viewport) -> El {
    let Some(logs) = &s.devctl.logs else {
        return el().size(0.0, 0.0);
    };
    let (dialog_w, dialog_h) = viewport.fit_dialog(760.0, 600.0);
    let close_btn = el().key("devlogs-close")
        .role("button")
        .label("关闭日志")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(34.0, 34.0)
        .radius(17.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.10))
        .center()
        .on_press(|s: &mut AppState, tx: &mut Tx| s.close_devctl_logs(tx))
        .child(icon(&icons::CLOSE, 15.0).color(text2()));

    let refresh_btn = if logs.loading {
        el().key("devlogs-refresh")
            .h(34.0)
            .px(12.0)
            .radius(17.0)
            .gap(5.0)
            .center_y()
            .fill(overlay(0.04))
            .border(1.0, overlay(0.06))
            .opacity(0.55)
            .child(
                icon(&icons::REFRESH, 13.0)
                    .color(muted())
                    .looping(LoopSpec::rotation(0.9).essential(true)),
            )
            .child(text("读取中…").font(T_BTN).color(muted()))
    } else {
        el().key("devlogs-refresh")
            .role("button")
            .label("刷新日志")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(34.0)
            .px(12.0)
            .radius(17.0)
            .gap(5.0)
            .center_y()
            .fill(overlay(0.05))
            .border(1.0, overlay(0.08))
            .hover_fill(overlay(0.10))
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.devctl_refresh_logs())
            .child(icon(&icons::REFRESH, 13.0).color(text2()))
            .child(text("刷新").font(T_BTN).color(foreground()))
    };

    let header = row()
        .w_full()
        .justify_between()
        .items_start()
        .gap(12.0)
        .child(
            col()
                .gap(5.0)
                .child(
                    text("DEVCTL LOGS")
                        .font(T_DRAWER_EYEBROW)
                        .color(accent_ink(hex(0x5be39b))),
                )
                .child(
                    text(format!("{} · 日志", logs.name))
                        .font(T_MODAL_TITLE)
                        .color(foreground()),
                )
                .child(
                    text("最近 120 行标准输出与错误输出")
                        .font(T_SMALL)
                        .color(muted()),
                ),
        )
        .child(row().gap(8.0).items_center().child(refresh_btn).child(close_btn));

    let dialog = col()
        .key("devlogs-dialog")
        .role("dialog")
        .label(format!("{} 日志", logs.name))
        .w(dialog_w)
        .h(dialog_h)
        .min_h(0.0)
        .padding(if viewport.is_compact() { 16.0 } else { 22.0 })
        .gap(14.0)
        .radius(24.0)
        .fill(modal_bg())
        .linear_gradient(
            std::f32::consts::PI,
            [(0.0, modal_bg()), (1.0, modal_bg_deep())],
        )
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(0.55))
        .modal_tx(true, AppState::close_devctl_logs)
        .on_escape(AppState::close_devctl_logs)
        .child(header)
        .child(
            col()
                .key("devlogs-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(12.0)
                .radius(14.0)
                .fill(overlay(0.035))
                .border(1.0, overlay(0.07))
                .child(logs_body(logs)),
        );

    el().key("devlogs-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(dialog)
}
