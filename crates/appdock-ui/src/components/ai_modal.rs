//! AI 高影响动作的 AppDock 原生确认弹窗（来自 OpenCode 的请求）。
//! 外部 OpenCode 的自动授权不能绕过这里；只有用户点击「确认执行」后才真正执行。

use crate::i18n::text;
use rune::tok::TextStyle;
use rune::{Color, Curve, Cursor, Easing, El, ScrollSpec, Transition, Tx, col, el, icon, row};

use crate::AppState;
use crate::ai::AiPlan;
use crate::components::common::accent_ink;
use crate::components::topbar::TOPBAR_HEIGHT;
use crate::icons;
use crate::theme::*;

pub fn ai_confirm_backdrop() -> El {
    el().key("ai-confirm-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .backdrop_blur(10.0)
        .fill(scrim(0.62))
        .transition(backdrop_fade())
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.ai_cancel_confirm())
}

/// 可撤销桌面操作的统一内联确认条：由虚线落位预览与 diff 驱动，无全屏遮罩、不覆盖小坞对话。
pub fn ai_inline_confirm_bar(s: &AppState) -> El {
    let (diff, pending) = match s.ai_pending_plan() {
        Some(plan) if plan.diff.is_some() => (plan.diff.clone().expect("checked"), true),
        _ => match &s.ai_layout_preview {
            Some(preview) if preview.diff.is_some() => {
                (preview.diff.clone().expect("checked"), false)
            }
            _ => return el().size(0.0, 0.0),
        },
    };
    let title = diff.title.clone();
    let summary = diff.summary.clone();
    let note = diff.note.clone();
    let quick_page = diff.quick_page;
    let apply_label = crate::i18n::tr(&diff.apply_label);
    let cancel_label = crate::i18n::tr("取消预览");

    let mut diff_lines = col().w_full().gap(4.0);
    for line in &diff.lines {
        diff_lines = diff_lines.child(
            row().w_full().items_start().gap(7.0)
                .child(el().size(4.0, 4.0).radius(2.0).fill(accent()).mt(6.0))
                .child(
                    text(line.clone())
                        .font(T_MICRO)
                        .color(text2())
                        .wrap()
                        .min_w(0.0)
                        .grow(1.0),
                ),
        );
    }

    let mut buttons = row().w_full().gap(8.0).items_center();
    if let Some(page) = quick_page {
        buttons = buttons.child(
            el().key("ai-inline-quick-page")
                .role("button")
                .label(format!("仅整理第 {} 页", page + 1))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(30.0)
                .px(10.0)
                .radius(8.0)
                .fill(overlay(0.06))
                .border(1.0, overlay(0.12))
                .hover_fill(overlay(0.10))
                .center()
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.ai_preview_scope_page(page))
                .child(
                    text(format!("仅整理第 {} 页", page + 1))
                        .font(T_MICRO)
                        .color(foreground()),
                ),
        );
    }
    buttons = buttons
        .child(
            el().key("ai-inline-cancel")
                .role("button")
                .label(cancel_label.clone())
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(30.0)
                .px(12.0)
                .radius(8.0)
                .fill(overlay(0.06))
                .border(1.0, overlay(0.12))
                .hover_fill(overlay(0.10))
                .center()
                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    if pending {
                        s.ai_cancel_confirm();
                    } else {
                        s.ai_preview_cancel();
                    }
                })
                .child(text(cancel_label).font(T_SMALL).color(text2())),
        )
        .child(
            el().key("ai-inline-apply")
                .role("button")
                .label(apply_label.clone())
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .grow(1.0)
                .h(30.0)
                .px(12.0)
                .radius(8.0)
                .fill(accent())
                .hover_brightness(1.06)
                .press_scale(0.98)
                .center()
                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    if pending {
                        s.ai_confirm_plan();
                    } else {
                        s.ai_preview_apply();
                    }
                })
                .child(text(apply_label).font(T_SMALL).color(Color::WHITE)),
        );

    col().key("ai-inline-confirm-bar")
        .pin(None, Some(TOPBAR_HEIGHT + 12.0), Some(28.0), None)
        .w(420.0)
        .max_h(320.0)
        .padding(14.0)
        .gap(8.0)
        .radius(16.0)
        .backdrop_blur(12.0)
        .fill(modal_bg_solid().alpha(0.92))
        .border(1.0, accent().alpha(0.42))
        .shadow(16.0, 42.0, black(0.34))
        .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
        .transition_motion(
            Curve::tween(0.16, Easing::EASE_OUT),
            Curve::tween(0.10, Easing::EASE_IN),
        )
        .child(
            row().w_full().items_center().gap(8.0)
                .child(icon(&icons::SPARKLE, 15.0).color(accent_ink(accent())))
                .child(
                    text(format!("{} · 来自 OpenCode", title))
                        .font(TextStyle::new(13.0, 700.0))
                        .color(foreground())
                        .truncate(),
                ),
        )
        .child(text(summary).font(T_SMALL).color(foreground()).wrap())
        .child(
            col().w_full().max_h(140.0).gap(0.0)
                .padding(10.0)
                .radius(10.0)
                .fill(overlay(0.04))
                .border(1.0, overlay(0.08))
                .scroll(ScrollSpec { stick_bottom: false })
                .child(diff_lines),
        )
        .child(text(note).font(T_MICRO).color(muted()).wrap())
        .child(buttons)
}

pub fn ai_confirm_dialog(s: &AppState, viewport: Viewport) -> El {
    let Some(plan) = s.ai_pending_plan() else {
        return el().size(0.0, 0.0);
    };
    let (dialog_w, dialog_h) = viewport.fit_dialog(560.0, 620.0);
    let dialog = build_dialog(plan, dialog_w, dialog_h);
    el().key("ai-confirm-layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .transition(modal_transition())
        .child(dialog)
}

fn build_dialog(plan: &AiPlan, dialog_w: f32, dialog_h: f32) -> El {
    let cancel = el().key("ai-confirm-cancel")
        .role("button")
        .label("取消并拒绝请求")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(40.0)
        .radius(10.0)
        .fill(overlay(0.05))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.10))
        .press_scale(0.98)
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.ai_cancel_confirm())
        .child(text("取消").font(T_BTN).color(foreground()));
    let confirm = el().key("ai-confirm-ok")
        .role("button")
        .label("确认执行")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(40.0)
        .radius(10.0)
        .fill(crate::theme::danger())
        .hover_brightness(1.07)
        .press_scale(0.98)
        .center()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.ai_confirm_plan())
        .child(text("确认执行").font(T_BTN).color(Color::WHITE));

    let mut content = col().w_full().gap(10.0).child(
        text(plan.summary.clone())
            .font(T_MODAL_BODY)
            .color(text2())
            .wrap(),
    );
    if !plan.lines.is_empty() {
        let mut lines = col()
            .w_full()
            .gap(5.0)
            .padding(12.0)
            .radius(12.0)
            .fill(overlay(0.04))
            .border(1.0, overlay(0.08));
        for line in &plan.lines {
            lines = lines.child(
                row().w_full().gap(8.0).items_start()
                    .child(el().size(5.0, 5.0).radius(2.5).fill(muted()).mt(6.0))
                    .child(
                        text(line.clone())
                            .font(T_SMALL)
                            .color(foreground())
                            .wrap()
                            .min_w(0.0)
                            .grow(1.0),
                    ),
            );
        }
        content = content.child(lines);
    }
    if !plan.risks.is_empty() {
        let mut risks = col()
            .w_full()
            .gap(5.0)
            .padding(12.0)
            .radius(12.0)
            .fill(danger_a(0.08))
            .border(1.0, danger_a(0.24));
        for risk in &plan.risks {
            risks = risks.child(
                text(format!("• {risk}"))
                    .font(T_MICRO)
                    .color(danger_soft())
                    .wrap(),
            );
        }
        content = content.child(risks);
    }

    col().key("ai-confirm-dialog")
        .role("dialog")
        .label(format!("来自 OpenCode 的请求：{}", plan.title))
        .w(dialog_w)
        .max_h(dialog_h)
        .padding(24.0)
        .gap(12.0)
        .radius(20.0)
        .fill(modal_bg())
        .border(1.0, overlay(0.12))
        .shadow(20.0, 60.0, black(if is_dark() { 0.60 } else { 0.22 }))
        .child(
            row().w_full().items_center().gap(10.0)
                .child(
                    el().size(36.0, 36.0).radius(10.0)
                        .fill(accent().alpha(0.14))
                        .border(1.0, accent().alpha(0.24))
                        .center()
                        .child(icon(&icons::ACTIVITY, 18.0).color(accent_ink(accent()))),
                )
                .child(
                    col().grow(1.0).min_w(0.0).gap(2.0)
                        .child(
                            text("来自 OpenCode 的请求")
                                .font(T_MICRO)
                                .color(accent_ink(accent())),
                        )
                        .child(
                            text(plan.title.clone())
                                .font(TextStyle::new(18.0, 750.0))
                                .color(foreground())
                                .wrap(),
                        ),
                ),
        )
        .child(content)
        .child(
            row().w_full().gap(10.0).mt(6.0)
                .child(cancel)
                .child(confirm),
        )
}
