//! AI 高影响动作的 AppDock 原生确认弹窗（来自 OpenCode 的请求）。
//! 外部 OpenCode 的自动授权不能绕过这里；只有用户点击「确认执行」后才真正执行。

use crate::i18n::text;
use rune::tok::TextStyle;
use rune::{Color, Cursor, El, Tx, col, el, icon, row};

use crate::AppState;
use crate::ai::AiPlan;
use crate::components::common::accent_ink;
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
