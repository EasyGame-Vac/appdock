//! 活动中心居中弹窗：消息中心（未读提示、动作）与后台任务（进度、日志、取消）。

use crate::i18n::text;
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, LoopSpec, ScrollSpec, Tx, col, el, icon, row};

use crate::activity::{self, ActivityLevel, ActivityMessage, ActivityTab, ActivityTask, TaskStatus};
use crate::components::common::accent_ink;
use crate::icons;
use crate::theme::*;
use crate::AppState;

const ACTIVITY_W: f32 = 840.0;
const ACTIVITY_H: f32 = 640.0;

fn truncate(s: &str, max: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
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

fn format_elapsed(secs: f64) -> String {
    let secs = secs.max(0.0);
    if secs < 60.0 {
        format!("{} 秒", secs.round() as u64)
    } else if secs < 3600.0 {
        format!("{} 分 {} 秒", (secs / 60.0) as u64, (secs % 60.0) as u64)
    } else {
        format!("{} 小时 {} 分", (secs / 3600.0) as u64, ((secs % 3600.0) / 60.0) as u64)
    }
}

fn level_style(level: ActivityLevel) -> (&'static rune::Icon, Color) {
    match level {
        ActivityLevel::Info => (&icons::INFO, accent()),
        ActivityLevel::Success => (&icons::CHECK, ok_soft()),
        ActivityLevel::Warning => (&icons::BELL, warn_soft()),
        ActivityLevel::Error => (&icons::CLOSE, danger_soft()),
    }
}

fn status_style(status: &TaskStatus) -> (&'static rune::Icon, Color, bool) {
    match status {
        TaskStatus::Queued => (&icons::CLOCK, muted(), false),
        TaskStatus::Running => (&icons::REFRESH, accent(), true),
        TaskStatus::Succeeded => (&icons::CHECK, ok_soft(), false),
        TaskStatus::Failed(_) => (&icons::CLOSE, danger_soft(), false),
        TaskStatus::Cancelled => (&icons::CLOSE, muted(), false),
    }
}

fn status_label(status: &TaskStatus) -> &'static str {
    match status {
        TaskStatus::Queued => "排队中",
        TaskStatus::Running => "进行中",
        TaskStatus::Succeeded => "已完成",
        TaskStatus::Failed(_) => "失败",
        TaskStatus::Cancelled => "已取消",
    }
}

pub fn activity_backdrop() -> El {
    el().key("activity-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.62))
        .transition(overlay_fade())
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_activity())
}

fn small_action(
    key: String,
    label: &'static str,
    primary: bool,
    danger: bool,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let accent = accent();
    let fg = if danger {
        danger_soft()
    } else if primary {
        accent_ink(accent)
    } else {
        text2()
    };
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(10.0)
        .radius(8.0)
        .center()
        .fill(if primary {
            accent.alpha(0.12)
        } else if danger {
            danger_a(0.10)
        } else {
            overlay(0.045)
        })
        .border(
            1.0,
            if primary {
                accent.alpha(0.24)
            } else if danger {
                danger_a(0.24)
            } else {
                overlay(0.08)
            },
        )
        .hover_fill(overlay(0.09))
        .press_scale(0.97)
        .on_press(action)
        .child(text(label).font(T_BTN).color(fg))
}

fn icon_action(
    key: String,
    ic: &'static rune::Icon,
    label: &'static str,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(26.0, 26.0)
        .radius(7.0)
        .center()
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.10))
        .press_scale(0.95)
        .on_press(action)
        .child(icon(ic, 13.0).color(text2()))
}

fn message_card(message: &ActivityMessage, now: f64) -> El {
    let (ic, color) = level_style(message.level);
    let action_id = message.id.clone();
    let dismiss_id = message.id.clone();
    let read_id = message.id.clone();
    let mut head = row()
        .w_full()
        .gap(7.0)
        .items_center()
        .child(
            el().size(26.0, 26.0)
                .radius(8.0)
                .fill(color.alpha(0.14))
                .border(1.0, color.alpha(0.24))
                .center()
                .child(icon(ic, 13.0).color(color)),
        )
        .child(
            text(message.title.clone())
                .font(TextStyle::new(13.0, 700.0))
                .color(foreground())
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if !message.read {
        head = head.child(
            el().key(format!("activity-unread-dot-{action_id}"))
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(accent()),
        );
    }
    if !message.read {
        head = head.child(icon_action(
            format!("activity-message-read-{action_id}"),
            &icons::CHECK,
            "标为已读",
            move |s: &mut AppState, _tx: &mut Tx| {
                s.activity.mark_message_read(&read_id);
            },
        ));
    }
    head = head.child(icon_action(
        format!("activity-message-dismiss-{action_id}"),
        &icons::CLOSE,
        "关闭消息",
        move |s: &mut AppState, _tx: &mut Tx| {
            s.activity.dismiss_message(&dismiss_id);
        },
    ));

    let mut card = col()
        .key(format!("activity-message-{}", message.id))
        .w_full()
        .padding(12.0)
        .gap(7.0)
        .radius(12.0)
        .fill(if message.read {
            panel_muted_bg()
        } else {
            accent().alpha(if is_dark() { 0.10 } else { 0.06 })
        })
        .border(
            1.0,
            if message.read {
                card_border()
            } else {
                accent().alpha(0.22)
            },
        )
        .child(head);
    if !message.body.trim().is_empty() {
        card = card.child(
            text(message.body.clone())
                .font(TextStyle::new(12.0, 400.0).lh(18.0))
                .color(text2())
                .wrap(),
        );
    }
    card = card.child(
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                text(message.source.label())
                    .font(T_MICRO)
                    .color(muted())
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                text(format_relative(message.updated_at, now))
                    .font(T_MICRO)
                    .color(muted()),
            ),
    );
    if !message.actions.is_empty() || !message.body.trim().is_empty() {
        let mut actions = row().w_full().gap(6.0).items_center();
        if !message.body.trim().is_empty() {
            let body = message.body.clone();
            let copy_id = message.id.clone();
            actions = actions.child(small_action(
                format!("activity-message-copy-{}", message.id),
                "复制详情",
                false,
                false,
                move |s: &mut AppState, _tx: &mut Tx| {
                    s.activity.mark_message_read(&copy_id);
                    match crate::copy_text_to_clipboard(&body) {
                        Ok(()) => {
                            let _ = s.notify(crate::notifications::Notice::success(
                                crate::activity::ActivitySource::host("活动中心"),
                                "已复制详情",
                                "已复制详情",
                            ));
                        }
                        Err(e) => {
                            let _ = s.notify(
                                crate::notifications::Notice::error(
                                    crate::activity::ActivitySource::host("活动中心"),
                                    "复制详情失败",
                                    "复制详情失败，详情见活动中心",
                                    e,
                                )
                                .key("activity-copy-error"),
                            );
                        }
                    }
                },
            ));
        }
        for (index, action) in message.actions.iter().enumerate() {
            let label = truncate(&action.label, 18);
            let action_kind = action.action.clone();
            let msg_id = message.id.clone();
            actions = actions.child(
                el().key(format!("activity-message-action-{}-{index}", message.id))
                    .role("button")
                    .label(format!("消息操作：{label}"))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(28.0)
                    .px(10.0)
                    .radius(8.0)
                    .center()
                    .fill(accent().alpha(0.12))
                    .border(1.0, accent().alpha(0.24))
                    .hover_fill(accent().alpha(0.18))
                    .press_scale(0.97)
                    .on_press(move |s: &mut AppState, tx: &mut Tx| {
                        s.activity.mark_message_read(&msg_id);
                        s.run_activity_action(&action_kind, tx);
                    })
                    .child(text(label).font(T_BTN).color(accent_ink(accent()))),
            );
        }
        card = card.child(actions);
    }
    card
}

fn task_card(task: &ActivityTask, now: f64) -> El {
    let (ic, color, spin) = status_style(&task.status);
    let mut status_icon = icon(ic, 14.0).color(color);
    if spin {
        status_icon = status_icon.looping(LoopSpec::rotation(0.9).essential(true));
    }
    let task_id = task.id.clone();
    let dismiss_id = task.id.clone();
    let mut head = row()
        .w_full()
        .gap(7.0)
        .items_center()
        .child(
            el().size(26.0, 26.0)
                .radius(8.0)
                .fill(color.alpha(0.14))
                .border(1.0, color.alpha(0.24))
                .center()
                .child(status_icon),
        )
        .child(
            col().grow(1.0).min_w(0.0).gap(1.0)
                .child(
                    text(task.title.clone())
                        .font(TextStyle::new(13.0, 700.0))
                        .color(foreground())
                        .truncate(),
                )
                .child(
                    text(format!(
                        "{} · {}",
                        task.source.label(),
                        status_label(&task.status)
                    ))
                    .font(T_MICRO)
                    .color(muted())
                    .truncate(),
                ),
        );
    if task.is_active() && task.cancelable {
        let cancel_id = task.id.clone();
        head = head.child(icon_action(
            format!("activity-task-cancel-{task_id}"),
            &icons::CLOSE,
            "取消任务",
            move |s: &mut AppState, _tx: &mut Tx| {
                // 按钮只在任务仍活动且声明可取消时显示；取消请求失败通常意味着任务刚结束，
                // 后续 poll 会更新任务状态，不再额外弹 Toast。
                let _ = s.cancel_activity_task(&cancel_id);
            },
        ));
    }
    if !task.is_active() {
        head = head.child(icon_action(
            format!("activity-task-remove-{dismiss_id}"),
            &icons::CLOSE,
            "移除任务记录",
            move |s: &mut AppState, _tx: &mut Tx| {
                s.activity.remove_task(&dismiss_id);
            },
        ));
    }

    let mut card = col()
        .key(format!("activity-task-{}", task.id))
        .w_full()
        .padding(12.0)
        .gap(7.0)
        .radius(12.0)
        .fill(panel_muted_bg())
        .border(1.0, if task.is_active() { color.alpha(0.24) } else { card_border() })
        .child(head);
    if !task.subtitle.trim().is_empty() {
        card = card.child(
            text(task.subtitle.clone())
                .font(T_MICRO)
                .color(muted())
                .wrap()
                .max_lines(3),
        );
    }
    if !task.status_text.trim().is_empty() {
        let fg = match task.status {
            TaskStatus::Failed(_) => danger_soft(),
            TaskStatus::Cancelled => muted(),
            _ => text2(),
        };
        card = card.child(
            text(task.status_text.clone())
                .font(T_SMALL)
                .color(fg)
                .wrap()
                .max_lines(4),
        );
    }
    if task.is_active() || task.progress.is_some() {
        let frac = task.progress.unwrap_or(0.0).clamp(0.0, 1.0);
        let mut bar = el()
            .w_full()
            .h(5.0)
            .radius(2.5)
            .fill(overlay(0.10));
        if frac > 0.0 {
            bar = bar.child(
                el().key(format!("activity-task-progress-{}", task.id))
                    .h(5.0)
                    .w_frac(frac)
                    .radius(2.5)
                    .fill(accent()),
            );
        }
        card = card.child(bar);
    }
    if !task.logs.is_empty() {
        let tail: Vec<String> = task
            .logs
            .iter()
            .rev()
            .take(3)
            .rev()
            .map(|line| truncate(line, 160))
            .collect();
        card = card.child(
            col()
                .key(format!("activity-task-logs-{}", task.id))
                .w_full()
                .padding(8.0)
                .gap(2.0)
                .radius(8.0)
                .fill(panel_bg())
                .border(1.0, overlay(0.06))
                .child(
                    text(tail.join("\n"))
                        .font(TextStyle::new(10.5, 400.0).lh(15.0).mono())
                        .color(text2())
                        .wrap()
                        .max_lines(6),
                ),
        );
    }
    let time_text = if let Some(finished_at) = task.finished_at {
        format!(
            "耗时 {} · {}",
            format_elapsed(finished_at - task.created_at),
            format_relative(task.updated_at, now)
        )
    } else {
        format!("已运行 {}", format_elapsed((now - task.created_at).max(0.0)))
    };
    card = card.child(
        row().w_full().justify_end()
            .child(text(time_text).font(T_MICRO).color(muted())),
    );
    card
}

fn tab_button(
    s: &AppState,
    tab: ActivityTab,
    key: &'static str,
    label: &'static str,
    count: usize,
) -> El {
    let active = s.activity_tab == tab;
    row()
        .key(key)
        .role("button")
        .label(format!("{label}，{count} 项"))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(36.0)
        .gap(6.0)
        .items_center()
        .justify_center()
        .radius(9.0)
        .fill(if active { accent().alpha(0.14) } else { Color::TRANSPARENT })
        .border(
            1.0,
            if active {
                accent().alpha(0.28)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if active {
            accent().alpha(0.16)
        } else {
            overlay(0.06)
        })
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.activity_tab = tab;
        })
        .child(
            text(format!("{label} ({count})"))
                .font(T_BTN)
                .color(if active {
                    accent_ink(accent())
                } else {
                    text2()
                }),
        )
}

pub fn activity_panel(s: &AppState, viewport: Viewport) -> El {
    let (dialog_w, dialog_h) = viewport.fit_dialog(ACTIVITY_W, ACTIVITY_H);
    let now = activity::now_secs();
    let accent = accent();
    let unread = s.activity.unread_count();
    let active_tasks = s.activity.active_task_count();
    let subtitle = if unread == 0 && active_tasks == 0 {
        String::new()
    } else {
        format!("{unread} 条未读消息 · {active_tasks} 个任务运行中")
    };

    let close_btn = el().key("activity-close")
        .role("button")
        .label("关闭活动中心")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(34.0, 34.0)
        .radius(9.0)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.09))
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_activity())
        .child(icon(&icons::CLOSE, 16.0).color(text2()));

    let header = row()
        .w_full()
        .pt(20.0)
        .px(22.0)
        .pb(10.0)
        .justify_between()
        .items_start()
        .gap(12.0)
        .child(
            col().gap(4.0)
                .child(
                    text("ACTIVITY CENTER")
                        .font(T_DRAWER_EYEBROW)
                        .color(accent_ink(accent)),
                )
                .child(
                    text("活动中心")
                        .font(TextStyle::new(22.0, 750.0).tracking(-0.3))
                        .color(foreground()),
                )
                .child(text(subtitle).font(T_DRAWER_SUB).color(muted())),
        )
        .child(close_btn);

    let tabs = row()
        .w_full()
        .px(22.0)
        .pb(10.0)
        .gap(4.0)
        .items_center()
        .child(tab_button(
            s,
            ActivityTab::Messages,
            "activity-tab-messages",
            "消息",
            unread,
        ))
        .child(tab_button(
            s,
            ActivityTab::Tasks,
            "activity-tab-tasks",
            "任务",
            active_tasks,
        ));

    let mut body = col()
        .key("activity-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .px(18.0)
        .pt(4.0)
        .pb(22.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    if let Some(err) = s
        .activity
        .persist_error
        .as_deref()
        .or_else(|| s.activity.load_error())
    {
        body = body.child(
            row().key("activity-error")
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .items_center()
                .radius(10.0)
                .fill(danger_a(0.12))
                .border(1.0, danger_a(0.24))
                .child(icon(&icons::CLOSE, 14.0).color(danger_soft()))
                .child(
                    text(format!("活动记录读写失败：{err}"))
                        .font(T_SMALL)
                        .color(danger_soft())
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        );
    }

    if s.activity_tab == ActivityTab::Messages {
        let has_unread = unread > 0;
        let has_read = s.activity.messages.iter().any(|m| m.read);
        if has_unread || has_read {
            let mut tools = row().key("activity-message-tools").w_full().gap(6.0).items_center();
            if has_unread {
                tools = tools.child(small_action(
                    "activity-mark-all-read".into(),
                    "全部已读",
                    false,
                    false,
                    |s: &mut AppState, _tx: &mut Tx| {
                        s.activity.mark_all_messages_read();
                    },
                ));
            }
            if has_read {
                tools = tools.child(small_action(
                    "activity-clear-read".into(),
                    "清空已读",
                    false,
                    false,
                    |s: &mut AppState, _tx: &mut Tx| {
                        s.activity.clear_read_messages();
                    },
                ));
            }
            body = body.child(tools);
        }
        if s.activity.messages.is_empty() {
            body = body.child(
                col().key("activity-messages-empty").w_full().py(56.0).gap(8.0).items_center()
                    .child(
                        el().size(48.0, 48.0)
                            .radius(13.0)
                            .fill(accent.alpha(0.10))
                            .border(1.0, accent.alpha(0.18))
                            .center()
                            .child(icon(&icons::BELL, 22.0).color(accent_ink(accent))),
                    )
                    .child(text("暂无消息").font(T_EMPTY_TITLE).color(foreground())),
            );
        } else {
            for message in &s.activity.messages {
                body = body.child(message_card(message, now));
            }
        }
    } else {
        let has_finished = s.activity.tasks.iter().any(|t| !t.is_active());
        if has_finished {
            body = body.child(
                row().key("activity-task-tools")
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(small_action(
                        "activity-clear-finished-tasks".into(),
                        "清除已完成",
                        false,
                        false,
                        |s: &mut AppState, _tx: &mut Tx| {
                            s.activity.clear_finished_tasks();
                        },
                    )),
            );
        }
        if s.activity.tasks.is_empty() {
            body = body.child(
                col().key("activity-tasks-empty").w_full().py(56.0).gap(8.0).items_center()
                    .child(
                        el().size(48.0, 48.0)
                            .radius(13.0)
                            .fill(accent.alpha(0.10))
                            .border(1.0, accent.alpha(0.18))
                            .center()
                            .child(icon(&icons::ACTIVITY, 22.0).color(accent_ink(accent))),
                    )
                    .child(text("暂无任务").font(T_EMPTY_TITLE).color(foreground())),
            );
        } else {
            let active: Vec<&ActivityTask> =
                s.activity.tasks.iter().filter(|t| t.is_active()).collect();
            let finished: Vec<&ActivityTask> = s
                .activity
                .tasks
                .iter()
                .filter(|t| !t.is_active())
                .collect();
            if !active.is_empty() {
                body = body.child(
                    text("进行中")
                        .key("activity-section-active")
                        .font(T_SIDE_LABEL)
                        .color(muted())
                        .px(2.0),
                );
                for task in active {
                    body = body.child(task_card(task, now));
                }
            }
            if !finished.is_empty() {
                body = body.child(
                    text("最近完成")
                        .key("activity-section-finished")
                        .font(T_SIDE_LABEL)
                        .color(muted())
                        .px(2.0),
                );
                for task in finished {
                    body = body.child(task_card(task, now));
                }
            }
        }
    }

    let dialog = col()
        .key("activity-dialog")
        .role("dialog")
        .label("活动中心")
        .w(dialog_w)
        .h(dialog_h)
        .min_h(0.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .radius(20.0)
        .shadow(20.0, 60.0, black(if is_dark() { 0.55 } else { 0.20 }))
        .modal_tx(true, |s: &mut AppState, _tx: &mut Tx| s.close_activity())
        .on_escape(|s: &mut AppState, _tx: &mut Tx| s.close_activity())
        .child(header)
        .child(tabs)
        .child(body);

    el().key("activity-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(dialog)
}
