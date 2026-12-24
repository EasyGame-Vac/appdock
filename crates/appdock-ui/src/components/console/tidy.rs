//! 整理桌面时的小坞帧动画播放层：出场、小跑、抓起、搬运、放下、欢呼、离场。
//!
//! 所有动作都由透明 PNG 序列硬切播放；小坞与组件共用同一搬运时间轴：
//! 外层过渡负责水平/基准位移，内层序列负责缩放、倾斜与上拱弧线，保证二者始终贴合。

use rune::tok::TextStyle;
use rune::{Beat, Curve, Easing, El, Sequence, SurfaceFit, Transition, col, el};

use crate::console::DeskLayout;
use crate::i18n::text;
use crate::theme::{accent, foreground, panel_bg};
use crate::{
    AppState, TIDY_CARRY_DUR, TIDY_CHEER_DUR, TIDY_GRAB_DUR, TIDY_PET_H, TIDY_PET_W, TIDY_RUN_DUR,
    TidyFrameAction, xiaowu_tidy_pixels,
};

/// 一段硬切帧轨道：第 `frame` 帧（共 `frames` 帧）在对应时间段 opacity=1，其余为 0。
const fn frame_beats(dur: f64, frame: usize, frames: usize) -> [Beat; 5] {
    let slot = dur / frames as f64;
    let start = frame as f64 * slot;
    let end = start + slot;
    let hold_start = if frame == 0 { 0.0005 } else { start - 0.0005 };
    let show_at = if frame == 0 { 0.001 } else { start };
    [
        Beat::new(0.0).opacity(0.0).easing(Easing::LINEAR),
        Beat::new(hold_start).opacity(0.0).easing(Easing::LINEAR),
        Beat::new(show_at).opacity(1.0).easing(Easing::LINEAR),
        Beat::new(end - 0.001).opacity(1.0).easing(Easing::LINEAR),
        Beat::new(end).opacity(0.0).easing(Easing::LINEAR),
    ]
}

const fn beats4(dur: f64) -> [[Beat; 5]; 4] {
    [
        frame_beats(dur, 0, 4),
        frame_beats(dur, 1, 4),
        frame_beats(dur, 2, 4),
        frame_beats(dur, 3, 4),
    ]
}

const fn beats6(dur: f64) -> [[Beat; 5]; 6] {
    [
        frame_beats(dur, 0, 6),
        frame_beats(dur, 1, 6),
        frame_beats(dur, 2, 6),
        frame_beats(dur, 3, 6),
        frame_beats(dur, 4, 6),
        frame_beats(dur, 5, 6),
    ]
}

static BEATS_4_024: [[Beat; 5]; 4] = beats4(TIDY_GRAB_DUR as f64);
static BEATS_4_028: [[Beat; 5]; 4] = beats4(TIDY_CHEER_DUR as f64);
static BEATS_6_030: [[Beat; 5]; 6] = beats6(TIDY_RUN_DUR as f64);

fn action_beats(action: TidyFrameAction) -> &'static [[Beat; 5]] {
    match action {
        TidyFrameAction::Run | TidyFrameAction::Carry => &BEATS_6_030,
        TidyFrameAction::Cheer => &BEATS_4_028,
        _ => &BEATS_4_024,
    }
}

/// 小跑时的小幅上下颠簸（一个循环正好覆盖 4/6 帧小跑窗口）。
static RUN_BOB_BEATS: [Beat; 3] = [
    Beat::new(0.0).translate(0.0, 0.0).easing(Easing::EASE_IN_OUT),
    Beat::new(TIDY_RUN_DUR as f64 * 0.5)
        .translate(0.0, -6.0)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(TIDY_RUN_DUR as f64)
        .translate(0.0, 0.0)
        .easing(Easing::EASE_IN_OUT),
];

/// 搬运期间组件与小坞共同上拱的弧线（相对基准位置的额外竖直位移）。
static CARRY_ARC_BEATS: [Beat; 3] = [
    Beat::new(0.0).translate(0.0, 0.0).easing(Easing::EASE_IN_OUT),
    Beat::new(TIDY_CARRY_DUR as f64 * 0.5)
        .translate(0.0, -16.0)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(TIDY_CARRY_DUR as f64)
        .translate(0.0, 0.0)
        .easing(Easing::EASE_IN_OUT),
];

/// 被整理组件从抓取、搬运到落位回弹的完整姿态序列。
/// 时间从 grab_start 开始计：grab 阶段缩小抬起 → carry 阶段跟随弧线 → place 阶段压扁回弹。
const PICK_GRAB_END: f64 = TIDY_GRAB_DUR as f64;
const PICK_CARRY_MID: f64 = PICK_GRAB_END + TIDY_CARRY_DUR as f64 * 0.5;
const PICK_ARRIVE: f64 = PICK_GRAB_END + TIDY_CARRY_DUR as f64;
static ITEM_PICK_BEATS: [Beat; 8] = [
    Beat::new(0.0)
        .scale(1.0)
        .translate(0.0, 0.0)
        .rotate(0.0)
        .easing(Easing::EASE_OUT),
    Beat::new(0.10)
        .scale(0.72)
        .translate(0.0, -8.0)
        .rotate(-0.035)
        .easing(Easing::EASE_OUT),
    Beat::new(PICK_GRAB_END)
        .scale(0.72)
        .translate(0.0, -8.0)
        .rotate(0.0)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(PICK_CARRY_MID)
        .scale(0.76)
        .translate(0.0, -24.0)
        .rotate(0.025)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(PICK_ARRIVE)
        .scale(0.80)
        .translate(0.0, 0.0)
        .rotate(0.0)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(PICK_ARRIVE + 0.08)
        .scale(1.04)
        .translate(0.0, 2.0)
        .rotate(0.0)
        .easing(Easing::EASE_OUT),
    Beat::new(PICK_ARRIVE + 0.15)
        .scale(0.97)
        .translate(0.0, 0.0)
        .rotate(0.0)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(PICK_ARRIVE + 0.22)
        .scale(1.0)
        .translate(0.0, 0.0)
        .rotate(0.0)
        .easing(Easing::EASE_OUT),
];

static BUBBLE_BEATS: [Beat; 5] = [
    Beat::new(0.0)
        .opacity(0.0)
        .scale(0.92)
        .easing(Easing::LINEAR),
    Beat::new(0.06)
        .opacity(1.0)
        .scale(1.03)
        .easing(Easing::EASE_OUT),
    Beat::new(0.12)
        .opacity(1.0)
        .scale(1.0)
        .easing(Easing::EASE_OUT),
    Beat::new(0.42)
        .opacity(1.0)
        .scale(1.0)
        .easing(Easing::LINEAR),
    Beat::new(0.54)
        .opacity(0.0)
        .scale(0.96)
        .easing(Easing::EASE_IN),
];

fn frame_layer(action: TidyFrameAction, frame: usize, start_at: f32, key: String) -> El {
    let beats = &action_beats(action)[frame];
    el().key(key)
        .pin(Some(0.0), Some(0.0), None, None)
        .size(TIDY_PET_W, TIDY_PET_H)
        .pixels_fit(&xiaowu_tidy_pixels(action, frame), SurfaceFit::Fit)
        .sequence(Sequence::new(beats).delay(start_at as f64))
}

/// 给被整理组件套一层抓取缩放/抬起/弧线/落位回弹序列。
pub(super) fn item_pick_scale(el: El, grab_start: f32, speed: f32) -> El {
    el.w_full()
        .h_full()
        .sequence(
            Sequence::new(&ITEM_PICK_BEATS)
                .release()
                .delay(grab_start as f64),
        )
        .time_scale(speed)
}

fn action_layers(
    mut actor: El,
    action: TidyFrameAction,
    start_at: f32,
    key_prefix: &str,
) -> El {
    for frame in 0..action.frame_count() {
        actor = actor.child(frame_layer(
            action,
            frame,
            start_at,
            format!("{key_prefix}-{frame}"),
        ));
    }
    actor
}

fn bubble(label: &'static str, left: f32, top: f32, start_at: f32, key: String, speed: f32) -> El {
    el().key(key)
        .pin(Some(left), Some(top), None, None)
        .px(11.0)
        .py(6.0)
        .radius(12.0)
        .fill(panel_bg().alpha(0.94))
        .border(1.0, accent().alpha(0.42))
        .shadow(8.0, 20.0, rune::Color::BLACK.alpha(0.22))
        .inert()
        .time_scale(speed)
        .sequence(Sequence::new(&BUBBLE_BEATS).delay(start_at as f64))
        .child(
            text(label)
                .font(TextStyle::new(11.5, 650.0))
                .color(foreground())
                .nowrap(),
        )
}

/// 当前页需要叠加的小坞整理帧动画元素（直接作为 grid 的绝对定位子节点）。
pub(super) fn page_overlays(s: &AppState, layout: &DeskLayout, pi: usize) -> Vec<El> {
    let Some(anim) = s.layout_tidy.as_ref() else {
        return Vec::new();
    };
    if s.dock.clock < anim.started_at || s.dock.clock > anim.until {
        return Vec::new();
    }
    let page_w = layout.page_w;
    let mut out = Vec::new();

    // 开场：在右下角现身并冒出气泡，末帧衔接第一件的小跑。
    if pi == anim.appear_page {
        let top = [
            anim.appear_anchor[0] - TIDY_PET_W * 0.5,
            anim.appear_anchor[1] - TIDY_PET_H * 0.5,
        ];
        let actor = col()
            .key(format!("tidy-pet-appear-{}", anim.id))
            .pin(Some(top[0]), Some(top[1]), None, None)
            .w(TIDY_PET_W)
            .h(TIDY_PET_H)
            .inert()
            .time_scale(anim.speed);
        out.push(action_layers(
            actor,
            TidyFrameAction::Appear,
            0.0,
            &format!("tidy-appear-{}", anim.id),
        ));
        out.push(bubble(
            "我来整理啦",
            (anim.appear_anchor[0] - 40.0).max(8.0),
            (anim.appear_anchor[1] - TIDY_PET_H * 0.5 - 28.0).max(8.0),
            0.0,
            format!("tidy-bubble-start-{}", anim.id),
            anim.speed,
        ));
    }

    let active_page = s.console.page.min(layout.page_count().saturating_sub(1));
    let page_blank = ((layout.page_w - layout.metrics.grid_w) * 0.5).max(0.0);
    for item_id in &anim.order {
        let Some(mv) = anim.moves.get(item_id) else {
            continue;
        };
        if !mv.show_pet {
            continue;
        }
        let on_target_page = mv.new_page == pi;
        // 跨页移动且当前停留在旧页时，在旧页显示小坞把组件拖向页边缘的离场动画；
        // 若停在目标页，则在目标页边缘接应并滑入目标落位。
        let exit_on_source_page = mv.old_page != mv.new_page
            && mv.old_page == pi
            && pi == active_page
            && mv.new_page != active_page;
        if !on_target_page && !exit_on_source_page {
            continue;
        }
        let old_dest = if on_target_page {
            mv.old_anchor
        } else {
            mv.actual_old_anchor
        };
        let edge_anchor = if mv.new_page > mv.old_page {
            [
                layout.metrics.grid_w + page_blank - TIDY_PET_W * 0.5 - 12.0,
                old_dest[1],
            ]
        } else {
            [
                -page_blank + TIDY_PET_W * 0.5 + 12.0,
                old_dest[1],
            ]
        };
        let dest_anchor = if on_target_page {
            mv.new_anchor
        } else {
            edge_anchor
        };
        let from_dest = [
            mv.run_from_anchor[0] + (mv.run_from_page as f32 - pi as f32) * page_w,
            mv.run_from_anchor[1],
        ];

        // 小跑：从上一件落位处（首件为出场位置）跑到当前组件旧位置，叠加小颠簸。
        let run_top = [
            old_dest[0] - TIDY_PET_W * 0.5,
            old_dest[1] - TIDY_PET_H * 0.5,
        ];
        let run_off = [from_dest[0] - old_dest[0], from_dest[1] - old_dest[1]];
        let run_actor = col()
            .key(format!("tidy-pet-run-{}-{}", anim.id, item_id))
            .pin(Some(run_top[0]), Some(run_top[1]), None, None)
            .w(TIDY_PET_W)
            .h(TIDY_PET_H)
            .inert()
            .time_scale(anim.speed)
            .transition(Transition::offset(run_off[0], run_off[1]))
            .transition_motion(
                Curve::tween(TIDY_RUN_DUR, Easing::EASE_IN_OUT),
                Curve::tween(0.12, Easing::EASE_IN),
            )
            .enter_delay(mv.run_start);
        let mut run_bob = col()
            .w_full()
            .h_full()
            .sequence(Sequence::new(&RUN_BOB_BEATS).repeating());
        run_bob = action_layers(
            run_bob,
            TidyFrameAction::Run,
            mv.run_start,
            &format!("tidy-run-{}-{}", anim.id, item_id),
        );
        out.push(run_actor.child(run_bob));

        // 抓起 → 搬运 → 放下：与组件使用相同外层位移时间轴，内层叠加相同弧线。
        let new_top = [
            dest_anchor[0] - TIDY_PET_W * 0.5,
            dest_anchor[1] - TIDY_PET_H * 0.5,
        ];
        let carry_off = [
            old_dest[0] - dest_anchor[0],
            old_dest[1] - dest_anchor[1],
        ];
        let carry_actor = col()
            .key(format!("tidy-pet-carry-{}-{}", anim.id, item_id))
            .pin(Some(new_top[0]), Some(new_top[1]), None, None)
            .w(TIDY_PET_W)
            .h(TIDY_PET_H)
            .inert()
            .time_scale(anim.speed)
            .transition(Transition::offset(carry_off[0], carry_off[1]))
            .transition_motion(
                Curve::tween(TIDY_CARRY_DUR, Easing::EASE_IN_OUT),
                Curve::tween(0.12, Easing::EASE_IN),
            )
            .enter_delay(mv.carry_start);
        let carry_arc = col()
            .w_full()
            .h_full()
            .sequence(
                Sequence::new(&CARRY_ARC_BEATS)
                    .release()
                    .delay(mv.carry_start as f64),
            );
        let mut carry_inner = action_layers(
            carry_arc,
            TidyFrameAction::Grab,
            mv.grab_start,
            &format!("tidy-grab-{}-{}", anim.id, item_id),
        );
        carry_inner = action_layers(
            carry_inner,
            TidyFrameAction::Carry,
            mv.carry_start,
            &format!("tidy-carry-{}-{}", anim.id, item_id),
        );
        carry_inner = action_layers(
            carry_inner,
            TidyFrameAction::Place,
            mv.place_start,
            &format!("tidy-place-{}-{}", anim.id, item_id),
        );
        out.push(carry_actor.child(carry_inner));
    }

    // 收尾：最后一件落位后原地欢呼并告别。
    if pi == anim.last_page {
        let top = [
            anim.last_anchor[0] - TIDY_PET_W * 0.5,
            anim.last_anchor[1] - TIDY_PET_H * 0.5,
        ];
        let actor = col()
            .key(format!("tidy-pet-finish-{}", anim.id))
            .pin(Some(top[0]), Some(top[1]), None, None)
            .w(TIDY_PET_W)
            .h(TIDY_PET_H)
            .inert()
            .time_scale(anim.speed);
        let actor = action_layers(
            actor,
            TidyFrameAction::Cheer,
            anim.cheer_start,
            &format!("tidy-cheer-{}", anim.id),
        );
        let actor = action_layers(
            actor,
            TidyFrameAction::Leave,
            anim.leave_start,
            &format!("tidy-leave-{}", anim.id),
        );
        out.push(actor);
        out.push(bubble(
            "整理好啦",
            (anim.last_anchor[0] - 34.0).max(8.0),
            (anim.last_anchor[1] - TIDY_PET_H * 0.5 - 26.0).max(8.0),
            anim.cheer_start,
            format!("tidy-bubble-done-{}", anim.id),
            anim.speed,
        ));
    }

    out
}
