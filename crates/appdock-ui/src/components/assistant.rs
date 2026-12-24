//! 内置 AI 助手面板（ACP）：原生 Rune UI，按需呼出，不做默认常驻。

use crate::i18n::text;
use rune::tok::TextStyle;
use rune::{Align, Color, Cursor, Curve, Drag, Easing, El, Phase, ScrollSpec, SurfaceFit, Tx, col, el, icon, row, text_input};

use crate::AppState;
use crate::assistant::{
    AssistantRole, binary_status_label, clamp_panel_pos, opencode_default_model,
    panel_center_pos, panel_size,
};
use crate::components::common::{accent_ink, dot};
use crate::icons;
use crate::theme::*;

/// 小坞浮窗固定使用磨砂玻璃底，不跟随全局「界面不透明度」，避免低透明度时背景文字直接穿透。
const ASSISTANT_GLASS_ALPHA: f32 = 0.90;
const ASSISTANT_MENU_ALPHA: f32 = 0.96;
const ASSISTANT_GLASS_BLUR: f32 = 14.0;

fn assistant_glass_bg() -> Color {
    modal_bg_solid().alpha(ASSISTANT_GLASS_ALPHA)
}

fn assistant_menu_bg() -> Color {
    modal_bg_solid().alpha(ASSISTANT_MENU_ALPHA)
}

fn assistant_glass_border() -> Color {
    if is_dark() {
        Color::WHITE.alpha(0.12)
    } else {
        Color::BLACK.alpha(0.10)
    }
}

fn mascot_collapsed_icon(s: &AppState) -> El {
    let a = &s.assistant;
    el().key("xiaowu-mascot-icon")
        .role("button")
        .label("小坞 · AppDock 助手（已收起），悬停展开，点击对话，可拖动")
        .help("小坞 · 悬停展开 · 点击对话 · 拖动移出")
        .help_delay(0.35)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .pin(None, None, Some(8.0), Some(a.mascot_bottom + 8.0))
        .size(52.0, 52.0)
        .center()
        .radius(16.0)
        .frame_motion(Curve::tween(0.22, Easing::EASE_OUT))
        .transition(rune::Transition::scale(0.86).combined(rune::Transition::opacity()))
        .transition_motion(
            Curve::tween(0.16, Easing::EASE_OUT),
            Curve::tween(0.10, Easing::EASE_IN),
        )
        .hover_scale(1.08)
        .hover_motion(
            Curve::tween(0.14, Easing::EASE_OUT),
            Curve::tween(0.18, Easing::EASE_OUT),
        )
        .press_scale(0.94)
        .press_motion(
            Curve::tween(0.08, Easing::EASE_OUT),
            Curve::tween(0.18, Easing::EASE_OUT),
        )
        .on_hover_change(|s: &mut AppState, inside, _tx| s.mascot_hover(inside))
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            if s.assistant.mascot_dragged {
                s.assistant.mascot_dragged = false;
            } else {
                s.assistant_toggle();
            }
        })
        .on_drag(|s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
            Phase::Down => s.mascot_drag_start(d.window_point()),
            Phase::Move => s.mascot_drag_move(d.window_point()),
            Phase::Up => s.mascot_drag_end(d.cancelled()),
        })
        .child(
            el().size(48.0, 48.0)
                .radius(15.0)
                .clip_rounded(15.0)
                .child(
                    el().size(48.0, 48.0)
                        .pixels(&crate::xiaowu_face_pixels()),
                ),
        )
}

/// 右下角小坞全身像入口：待机呼吸漂浮、悬停唤醒、拖拽倾斜与回弹；
/// 贴边收起成头像图标，悬停轻弹展开，点击打开/收起小坞面板。
pub fn mascot_button(s: &AppState) -> El {
    let a = &s.assistant;
    let collapsed = a.mascot_docked && !a.mascot_peek && !a.mascot_dragged;
    if collapsed {
        return mascot_collapsed_icon(s);
    }
    let accent_c = accent();
    let dragging = a.mascot_dragged;
    let hovering = a.mascot_hovering;

    // 悬停唤醒：整体上浮 3px、放大到 1.035 并轻微倾斜；拖动时改为 1.03 + 方向倾斜。
    let body_scale = if dragging {
        1.03
    } else if hovering {
        1.035
    } else {
        1.0
    };
    let body_offset_y = if hovering && !dragging { -3.0 } else { 0.0 };
    let body_rotate = if dragging {
        a.mascot_tilt
    } else if hovering {
        0.026
    } else {
        0.0
    };

    // 顶部「小坞」标签：默认淡隐，悬停或拖动时 120ms 淡入。
    let bubble = row().h(26.0).px(11.0).radius(13.0)
        .fill(panel_bg().alpha(0.92))
        .border(1.0, accent_c.alpha(0.40))
        .shadow(6.0, 16.0, black(0.25))
        .center()
        .opacity(if hovering || dragging { 1.0 } else { 0.0 })
        .opacity_motion(Curve::tween(0.12, Easing::EASE_OUT))
        .child(el().size(6.0, 6.0).radius(3.0).fill(accent_c))
        .child(
            text("小坞")
                .font(TextStyle::new(12.0, 650.0))
                .color(foreground())
                .pl(5.0),
        );

    // 待机呼吸循环挂在内层容器上，拖动时暂停，避免与拖拽缩放打架。
    let mut portrait = el().size(132.0, 284.0);
    if !dragging {
        portrait = portrait.looping(mascot_idle_loop());
    }
    // 悬停时播放 4 帧挥手序列（1→2→3→2，0.18s/帧循环）；其余状态显示第 0 帧待机。
    if hovering && !dragging {
        for frame in 1..=3 {
            portrait = portrait.child(
                el().key(format!("xiaowu-wave-{frame}"))
                    .pin(Some(0.0), Some(0.0), None, None)
                    .size(132.0, 284.0)
                    .pixels_fit(&crate::xiaowu_wave_pixels(frame), SurfaceFit::Fit)
                    .looping(mascot_wave_loop(frame)),
            );
        }
    } else {
        portrait = portrait.child(
            el().key("xiaowu-frame-0")
                .size(132.0, 284.0)
                .pixels_fit(&crate::xiaowu_wave_pixels(0), SurfaceFit::Fit),
        );
    }

    // 从贴边收起态被悬停唤醒时，全身像带一次轻弹入场。
    let wake_key = if a.mascot_docked {
        "xiaowu-art-peek"
    } else {
        "xiaowu-art-free"
    };
    let mut art = col().key(wake_key).items_center().child(bubble).child(portrait);
    if a.mascot_docked {
        art = art.sequence(mascot_peek_wake());
    }

    let body = col()
        .items_center()
        .origin(0.5, 1.0)
        .offset(0.0, body_offset_y)
        .offset_motion(Curve::tween(0.18, Easing::EASE_OUT))
        .scale(body_scale)
        .scale_motion(Curve::tween(0.18, Easing::EASE_OUT))
        .rotate(body_rotate)
        .rotate_motion(Curve::tween(0.22, Easing::EASE_OUT))
        .child(art);

    let root = el().key("xiaowu-mascot")
        .role("button")
        .label("小坞 · AppDock 助手，可拖动，点击对话")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .pin(None, None, Some(a.mascot_right), Some(a.mascot_bottom))
        .w(176.0)
        .h(324.0)
        .justify_end()
        .items_center()
        .radius(14.0)
        .frame_motion(Curve::tween(0.22, Easing::EASE_OUT))
        .transition(rune::Transition::offset(0.0, 10.0).combined(rune::Transition::opacity()))
        .transition_motion(
            Curve::tween(0.18, Easing::EASE_OUT),
            Curve::tween(0.14, Easing::EASE_IN),
        )
        .press_scale(0.97)
        .press_motion(
            Curve::tween(0.08, Easing::EASE_OUT),
            Curve::tween(0.2, Easing::EASE_OUT),
        )
        .on_hover_change(|s: &mut AppState, inside, _tx| s.mascot_hover(inside))
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            if s.assistant.mascot_dragged {
                s.assistant.mascot_dragged = false;
            } else {
                s.assistant_toggle();
            }
        })
        .on_drag(|s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
            Phase::Down => s.mascot_drag_start(d.window_point()),
            Phase::Move => s.mascot_drag_move(d.window_point()),
            Phase::Up => s.mascot_drag_end(d.cancelled()),
        })
        .child(body);

    if a.mascot_dragged && a.mascot_right <= 72.0 && !a.mascot_docked {
        root.child(
            el().pin(None, Some(150.0), Some(-8.0), None)
                .w(6.0)
                .h(64.0)
                .radius(3.0)
                .fill(accent_c.alpha(0.75))
                .inert(),
        )
    } else {
        root
    }
}

fn permission_label(option_id: &str, name: &str) -> String {
    let hay = format!("{option_id} {name}").to_lowercase();
    if hay.contains("always") {
        "始终允许".into()
    } else if hay.contains("reject") || hay.contains("deny") || hay.contains("cancel") {
        "拒绝".into()
    } else if hay.contains("once") || hay.contains("allow") {
        "允许一次".into()
    } else {
        name.to_string()
    }
}

fn assistant_toggle_switch(on: bool, accent: Color) -> El {
    let mut track = el()
        .w(40.0)
        .h(22.0)
        .radius(11.0)
        .padding(2.5)
        .items_center()
        .fill(if on { accent } else { overlay(0.18) })
        .border(1.0, if on { accent } else { overlay(0.10) });
    track = if on {
        track.justify_end()
    } else {
        track.justify_start()
    };
    track.child(
        el().size(17.0, 17.0)
            .radius(8.5)
            .fill(white(0.98))
            .shadow(2.0, 5.0, black(0.24)),
    )
}

fn assistant_setting_toggle(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    on: bool,
    accent: Color,
    action: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .role("switch")
        .label(crate::i18n::tr(title))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .px(10.0)
        .py(9.0)
        .radius(10.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.07))
        .hover_fill(overlay(0.06))
        .on_press(move |s: &mut AppState, _tx: &mut Tx| action(s))
        .child(
            row()
                .w_full()
                .items_center()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(
                            text(title)
                                .font(TextStyle::new(12.5, 650.0))
                                .color(foreground()),
                        )
                        .child(
                            text(description)
                                .font(T_MICRO)
                                .color(muted())
                                .wrap(),
                        ),
                )
                .child(assistant_toggle_switch(on, accent)),
        )
}

fn suggestion_card(label: String, prompt: String) -> El {
    let p = prompt;
    let key = format!(
        "assistant-suggest-{:x}",
        label.bytes().fold(1469598103934665603u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211))
    );
    el().key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(44.0)
        .px(14.0)
        .radius(11.0)
        .center_y()
        .fill(overlay(0.04))
        .border(1.0, overlay(0.08))
        .hover_fill(overlay(0.08))
        .press_scale(0.985)
        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
            s.assistant.input.replace_text(&p);
            s.assistant_submit();
        })
        .child(text(label).font(T_SMALL).color(foreground()))
}

/// 去掉常见行内 Markdown 标记，留下可读文本（粗体/斜体/行内代码/链接）。
fn strip_inline_md(input: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // 链接 [label](url) → label (url)
        if chars[i] == '[' {
            if let Some(close) = (i + 1..chars.len()).find(|&k| chars[k] == ']')
                && close + 1 < chars.len()
                && chars[close + 1] == '('
                && let Some(end) = (close + 2..chars.len()).find(|&k| chars[k] == ')')
            {
                let label: String = chars[i + 1..close].iter().collect();
                let url: String = chars[close + 2..end].iter().collect();
                if label == url || url.is_empty() {
                    out.push_str(&label);
                } else {
                    out.push_str(&format!("{label}（{url}）"));
                }
                i = end + 1;
                continue;
            }
        }
        // 粗体 / 行内代码标记
        if (chars[i] == '*' || chars[i] == '_' || chars[i] == '`')
            && i + 1 < chars.len()
            && chars[i + 1] == chars[i]
        {
            i += 2;
            continue;
        }
        if chars[i] == '`' {
            i += 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out.replace("**", "").replace("__", "")
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|')
        && t.chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
        && t.contains('-')
}

fn md_line(text_content: &str, size: f32, weight: f32, color: Color, wrap: bool) -> El {
    let t = text(text_content.to_string())
        .font(TextStyle::new(size, weight))
        .color(color);
    if wrap { t.wrap().w_full() } else { t }
}

/// 轻量 Markdown 渲染：标题、粗体、无序/有序列表、代码块、引用、分隔线、表格行。
fn markdown_body(raw: &str) -> El {
    let lines: Vec<&str> = raw.lines().collect();
    let mut col_el = col().w_full().gap(4.0);
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            let mut code_lines: Vec<String> = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i].trim_end().to_string());
                i += 1;
            }
            i += 1;
            col_el = col_el.child(
                el().w_full().padding(9.0).radius(8.0)
                    .fill(overlay(0.06))
                    .border(1.0, overlay(0.08))
                    .child(
                        text(code_lines.join("\n"))
                            .font(TextStyle::new(12.0, 500.0))
                            .color(foreground())
                            .wrap()
                            .w_full(),
                    ),
            );
            continue;
        }
        if trimmed.is_empty() {
            col_el = col_el.child(el().h(3.0));
            i += 1;
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            col_el = col_el.child(el().w_full().h(1.0).fill(overlay(0.08)).mt(2.0).mb(2.0));
            i += 1;
            continue;
        }
        if is_table_separator(trimmed) {
            i += 1;
            continue;
        }
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            let cells: Vec<String> = trimmed
                .trim_matches('|')
                .split('|')
                .map(|c| strip_inline_md(c.trim()))
                .collect();
            col_el = col_el.child(
                row().w_full().items_start().gap(8.0)
                    .children(cells.into_iter().map(|c| {
                        el().grow(1.0).min_w(0.0).child(
                            text(c).font(T_MICRO).color(text2()).wrap().w_full(),
                        )
                    })),
            );
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('#') {
            let rest = rest.trim_start_matches('#').trim();
            if !rest.is_empty() {
                let level = trimmed.chars().take_while(|c| *c == '#').count();
                let (size, weight) = match level {
                    1 => (15.0, 750.0),
                    2 => (14.0, 700.0),
                    _ => (13.0, 650.0),
                };
                col_el = col_el.child(md_line(
                    &strip_inline_md(rest),
                    size,
                    weight,
                    foreground(),
                    true,
                ));
                i += 1;
                continue;
            }
        }
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            col_el = col_el.child(
                row().w_full().items_start().gap(7.0)
                    .child(el().size(5.0, 5.0).radius(2.5).fill(muted()).mt(6.0))
                    .child(
                        el().grow(1.0).min_w(0.0).child(md_line(
                            &strip_inline_md(rest),
                            12.5,
                            500.0,
                            foreground(),
                            true,
                        )),
                    ),
            );
            i += 1;
            continue;
        }
        // 有序列表：`1. ` / `1) `
        let mut numbered = None;
        if let Some(dot) = trimmed.find(['.', ')']) {
            let head = &trimmed[..dot];
            if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) {
                let rest = trimmed[dot + 1..].trim_start();
                if !rest.is_empty() {
                    numbered = Some((head.to_string(), rest));
                }
            }
        }
        if let Some((num, rest)) = numbered {
            col_el = col_el.child(
                row().w_full().items_start().gap(7.0)
                    .child(
                        text(format!("{num}."))
                            .font(T_SMALL)
                            .color(muted())
                            .w(22.0),
                    )
                    .child(
                        el().grow(1.0).min_w(0.0).child(md_line(
                            &strip_inline_md(rest),
                            12.5,
                            500.0,
                            foreground(),
                            true,
                        )),
                    ),
            );
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            col_el = col_el.child(
                row().w_full().items_start().gap(8.0)
                    .child(el().w(2.0).h(16.0).radius(1.0).fill(overlay(0.22)).mt(1.0))
                    .child(
                        el().grow(1.0).min_w(0.0).child(md_line(
                            &strip_inline_md(rest.trim()),
                            12.0,
                            450.0,
                            muted(),
                            true,
                        )),
                    ),
            );
            i += 1;
            continue;
        }
        col_el = col_el.child(md_line(
            &strip_inline_md(trimmed),
            12.5,
            500.0,
            foreground(),
            true,
        ));
        i += 1;
    }
    col_el
}

fn tool_group_view(tools: &[String], expanded: bool) -> El {
    let count = tools.len();
    let titles: Vec<String> = tools
        .iter()
        .map(|t| t.strip_prefix("调用工具：").unwrap_or(t.as_str()).to_string())
        .collect();
    let summary = if count == 1 {
        format!("执行过程 · {}", titles[0])
    } else {
        format!("执行过程 · {} 步", count)
    };
    let header = el().key("assistant-tools-toggle")
        .role("button")
        .label(if expanded { "收起工具调用" } else { "展开工具调用" })
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(30.0)
        .px(10.0)
        .radius(8.0)
        .fill(overlay(0.025))
        .border(1.0, overlay(0.06))
        .hover_fill(overlay(0.06))
        .press_scale(0.99)
        .items_center()
        .justify_between()
        .child(
            row().gap(7.0).items_center().min_w(0.0)
                .child(icon(&icons::TERMINAL, 12.0).color(muted()))
                .child(
                    text(summary)
                        .font(T_MICRO)
                        .color(muted())
                        .truncate(),
                ),
        )
        .child(
            text(if expanded { "收起" } else { "展开" })
                .font(T_MICRO)
                .color(muted()),
        )
        .on_press(|s: &mut AppState, _tx: &mut Tx| {
            s.assistant.show_tools = !s.assistant.show_tools;
        });
    let mut group = col().w_full().gap(4.0).child(header);
    if expanded {
        for (idx, title) in titles.iter().enumerate() {
            group = group.child(
                row().w_full().items_start().gap(7.0).px(10.0).pb(2.0)
                    .child(
                        text(format!("{}.", idx + 1))
                            .font(T_MICRO)
                            .color(muted())
                            .min_w(16.0),
                    )
                    .child(
                        text(title.clone())
                            .font(T_MICRO)
                            .color(text2())
                            .wrap()
                            .min_w(0.0)
                            .grow(1.0),
                    ),
            );
        }
    }
    group
}

fn message_view(role: AssistantRole, raw: &str, busy: bool) -> El {
    let (tag, color, _align) = match role {
        AssistantRole::User => ("你", accent_ink(accent()), Align::End),
        AssistantRole::Assistant => ("OpenCode", ok_soft(), Align::Start),
        AssistantRole::Tool => ("工具", muted(), Align::Start),
        AssistantRole::Error => ("错误", danger_soft(), Align::Start),
    };
    let body_text = if raw.is_empty() && busy && role == AssistantRole::Assistant {
        "正在思考…".to_string()
    } else {
        raw.to_string()
    };
    let inner: El = if role == AssistantRole::Assistant {
        markdown_body(&body_text)
    } else {
        text(body_text)
            .font(T_SMALL)
            .color(if role == AssistantRole::Error {
                danger_soft()
            } else {
                foreground()
            })
            .wrap()
            .w_full()
    };
    col().w_full()
        .items_start()
        .gap(3.0)
        .child(text(tag).font(T_MICRO).color(color))
        .child(
            el().w_full()
                .padding(10.0)
                .radius(11.0)
                .fill(match role {
                    AssistantRole::User => accent().alpha(0.10),
                    AssistantRole::Error => danger_a(0.08),
                    _ => overlay(0.04),
                })
                .border(1.0, match role {
                    AssistantRole::Error => danger_a(0.22),
                    _ => overlay(0.07),
                })
                .child(inner),
        )
}

fn panel_resize_handle() -> El {
    let dot = || el().size(2.5, 2.5).radius(1.25).fill(overlay(0.24));
    let grip = col().gap(2.0).items_end()
        .child(row().gap(2.0).child(dot()).child(dot()))
        .child(row().gap(2.0).child(dot()));
    el().key("assistant-resize")
        .role("button")
        .label(crate::i18n::tr("拖动右下角调整小坞大小"))
        .help(crate::i18n::tr("拖动右下角调整小坞大小"))
        .help_delay(0.35)
        .focusable(true)
        .cursor(Cursor::ResizeNwse)
        .pin(None, None, Some(4.0), Some(4.0))
        .size(
            crate::assistant::PANEL_RESIZE_HANDLE,
            crate::assistant::PANEL_RESIZE_HANDLE,
        )
        .radius(8.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(overlay(0.08))
        .center()
        .on_press(|_: &mut AppState, _: &mut Tx| {})
        .on_drag(|s: &mut AppState, d: &mut Drag, tx: &mut Tx| match d.phase {
            Phase::Down => s.assistant_panel_resize_start(d.window_point()),
            Phase::Move => {
                s.assistant_panel_resize_move(d.window_point());
                tx.live_only();
            }
            Phase::Up => {
                s.assistant_panel_resize_end(d.cancelled());
                tx.instant();
            }
        })
        .child(grip)
}

#[allow(unused_mut)]
pub fn assistant_panel(s: &AppState, viewport: Viewport) -> El {
    // 缩放过程中若有其他原因重跑 view（如 Live 尺寸触发的布局脏标记、轮询唤醒），
    // 必须沿用当前缩放尺寸，不能回退到松手前持久化的尺寸，否则会一帧大、一帧小地闪烁。
    let size = s
        .assistant
        .panel_resize
        .as_ref()
        .map(|r| r.current_size)
        .unwrap_or_else(|| panel_size(viewport, s.assistant.panel_size));
    let (w, h) = (size[0], size[1]);
    if s.assistant.panel_live_w.get() != w {
        s.assistant.panel_live_w.set(w);
    }
    if s.assistant.panel_live_h.get() != h {
        s.assistant.panel_live_h.set(h);
    }
    s.assistant.panel_viewport.set([viewport.width, viewport.height]);
    let pos = clamp_panel_pos(
        viewport,
        size,
        s.assistant
            .panel_pos
            .unwrap_or_else(|| panel_center_pos(viewport, size)),
    );
    let a = &s.assistant;
    let accent_c = accent();
    let model_label = a
        .model
        .clone()
        .or_else(opencode_default_model)
        .unwrap_or_else(|| "未知（由 OpenCode 配置决定）".to_string());

    let mut header = row().w_full().items_center().justify_between().gap(10.0)
        .cursor(Cursor::Grab)
        .help(crate::i18n::tr("按住拖动小坞"))
        .help_delay(0.35)
        .on_drag(|s: &mut AppState, d: &mut Drag, tx: &mut Tx| match d.phase {
            Phase::Down => s.assistant_panel_drag_start(d.window_point()),
            Phase::Move => {
                s.assistant_panel_drag_move(d.window_point());
                tx.live_only();
            }
            Phase::Up => {
                s.assistant_panel_drag_end(d.cancelled());
                // 松手时把布局 pin 切换为新位置必须瞬时完成，否则会重播一次从旧位到新位的过渡动画。
                tx.instant();
            }
        })
        .child(
            row().gap(8.0).items_center().grow(1.0).min_w(0.0)
                .child(
                    el().size(36.0, 36.0).radius(10.0)
                        .fill(accent_c.alpha(0.14))
                        .border(1.0, accent_c.alpha(0.24))
                        .center()
                        .child(icon(&icons::SPARKLE, 18.0).color(accent_ink(accent_c))),
                )
                .child(
                    text("小坞").font(TextStyle::new(17.0, 750.0)).color(foreground()),
                )
                .child(
                    el().key("assistant-model-toggle")
                        .role("button")
                        .label(format!("{}，当前：{model_label}", crate::i18n::tr("切换模型")))
                        .help(format!("{} · {}：{model_label}", crate::i18n::tr("切换模型"), crate::i18n::tr("当前模型")))
                        .help_delay(0.35)
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .h(30.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .px(8.0)
                        .gap(5.0)
                        .radius(8.0)
                        .fill(if a.model_menu_open { accent_c.alpha(0.14) } else { overlay(0.05) })
                        .border(1.0, if a.model_menu_open { accent_c.alpha(0.32) } else { overlay(0.10) })
                        .hover_fill(overlay(0.10))
                        .center_y()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_toggle_model_menu())
                        .child(icon(&icons::SPARKLE, 11.0).color(accent_ink(accent_c)))
                        .child(
                            text(model_label.clone())
                                .font(T_MICRO)
                                .color(foreground())
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            icon(&icons::CHEVRON_DOWN, 11.0)
                                .color(muted())
                                .rotate(if a.model_menu_open {
                                    std::f32::consts::PI
                                } else {
                                    0.0
                                }),
                        ),
                ),
        )
        .child(
            row().gap(6.0).items_center()
                .child(
                    el().key("assistant-settings-toggle")
                        .role("button")
                        .label(crate::i18n::tr("小坞设置"))
                        .help(crate::i18n::tr("小坞设置"))
                        .help_delay(0.35)
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .size(32.0, 32.0)
                        .radius(9.0)
                        .fill(if a.settings_open { accent_c.alpha(0.14) } else { overlay(0.04) })
                        .border(1.0, if a.settings_open { accent_c.alpha(0.30) } else { overlay(0.07) })
                        .hover_fill(overlay(0.08))
                        .center()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_toggle_settings())
                        .child(icon(&icons::GEAR, 15.0).color(if a.settings_open {
                            accent_ink(accent_c)
                        } else {
                            text2()
                        })),
                )
                .child(
                    el().key("assistant-history-toggle")
                        .role("button")
                        .label(crate::i18n::tr("查看历史会话"))
                        .help(crate::i18n::tr("历史会话"))
                        .help_delay(0.35)
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .size(32.0, 32.0)
                        .radius(9.0)
                        .fill(if a.history_open { accent_c.alpha(0.14) } else { overlay(0.04) })
                        .border(1.0, if a.history_open { accent_c.alpha(0.30) } else { overlay(0.07) })
                        .hover_fill(overlay(0.08))
                        .center()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_toggle_history())
                        .child(icon(&icons::CLOCK, 15.0).color(if a.history_open {
                            accent_ink(accent_c)
                        } else {
                            text2()
                        })),
                )
                .child(
                    el().key("assistant-new-session")
                        .role("button")
                        .label(crate::i18n::tr("新会话"))
                        .help(crate::i18n::tr("新会话"))
                        .help_delay(0.35)
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .size(32.0, 32.0)
                        .radius(9.0)
                        .fill(overlay(0.04))
                        .border(1.0, overlay(0.07))
                        .hover_fill(overlay(0.08))
                        .center()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_new_session())
                        .child(icon(&icons::PLUS, 15.0).color(text2())),
                )
                .child(
                    el().key("assistant-close")
                        .role("button")
                        .label(crate::i18n::tr("关闭小坞"))
                        .help(crate::i18n::tr("关闭小坞"))
                        .help_delay(0.35)
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .size(32.0, 32.0)
                        .radius(9.0)
                        .fill(overlay(0.04))
                        .border(1.0, overlay(0.06))
                        .hover_fill(overlay(0.08))
                        .center()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_close())
                        .child(icon(&icons::CLOSE, 15.0).color(text2())),
                ),
        );

    let mut history_menu: Option<El> = None;
    if a.history_open {
        let mut list = col().w_full().gap(2.0);
        let head = row().w_full().items_center().justify_between().px(4.0)
            .child(
                text("历史会话 · 工作区 ai-workspace")
                    .font(T_MICRO)
                    .color(muted()),
            )
            .child(
                el().key("assistant-history-refresh")
                    .role("button")
                    .label("刷新历史会话")
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(26.0)
                    .px(10.0)
                    .radius(7.0)
                    .fill(overlay(0.06))
                    .border(1.0, overlay(0.09))
                    .hover_fill(overlay(0.11))
                    .center()
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_refresh_sessions())
                    .child(text("刷新").font(T_MICRO).color(foreground())),
            );
        list = list.child(head);
        if a.sessions.is_empty() {
            list = list.child(
                text(if a.sessions_loading {
                    "正在读取 OpenCode 会话列表…"
                } else {
                    "没有历史会话"
                })
                .font(T_SMALL)
                .color(muted())
                .wrap()
                .px(6.0)
                .py(8.0),
            );
        } else {
            let mut sessions_col = col().w_full().gap(2.0);
            for session in &a.sessions {
                let selected = a.session_id.as_deref() == Some(session.id.as_str());
                let id = session.id.clone();
                let meta = session
                    .updated_at
                    .as_ref()
                    .map(|t| format!(" · {t}"))
                    .unwrap_or_default();
                sessions_col = sessions_col.child(
                    el().key(format!("assistant-session-{}", session.id))
                        .role("button")
                        .label(format!("打开历史会话 {}", session.title))
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .w_full()
                        .h(40.0)
                        .px(10.0)
                        .gap(8.0)
                        .radius(8.0)
                        .center_y()
                        .fill(if selected { accent_c.alpha(0.12) } else { Color::TRANSPARENT })
                        .hover_fill(overlay(0.07))
                        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                            s.assistant_open_session(id.clone())
                        })
                        .child(
                            text(format!("{}{}", session.title, meta))
                                .font(T_SMALL)
                                .color(if selected { accent_ink(accent_c) } else { foreground() })
                                .truncate()
                                .grow(1.0)
                                .min_w(0.0),
                        )
                        .child(
                            text(if selected { "当前" } else { "" })
                                .font(T_MICRO)
                                .color(accent_ink(accent_c)),
                        ),
                );
            }
            list = list.child(
                col().w_full().max_h(200.0).gap(0.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(sessions_col),
            );
        }
        history_menu = Some(
            col().w_full().padding(10.0).gap(4.0).radius(12.0)
                .fill(assistant_menu_bg())
                .border(1.0, assistant_glass_border())
                .shadow(10.0, 24.0, black(0.24))
                .child(list),
        );
    }

    let mut model_menu: Option<El> = None;
    if a.model_menu_open {
        let current_value = s.prefs.assistant_model.trim().to_string();
        let mut list = col().w_full().gap(2.0);
        let default_selected = current_value.is_empty();
        list = list.child(
            el().key("assistant-model-default")
                .role("button")
                .label("跟随 OpenCode 默认")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w_full()
                .h(36.0)
                .px(10.0)
                .radius(8.0)
                .center_y()
                .fill(if default_selected { accent_c.alpha(0.12) } else { Color::TRANSPARENT })
                .hover_fill(overlay(0.07))
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_set_model(String::new()))
                .child(
                    text(if default_selected {
                        "跟随 OpenCode 默认（当前）"
                    } else {
                        "跟随 OpenCode 默认"
                    })
                    .font(T_SMALL)
                    .color(if default_selected { accent_ink(accent_c) } else { text2() }),
                ),
        );
        if a.models.is_empty() {
            let msg = if a.models_loading {
                "正在读取 OpenCode 可用模型…"
            } else {
                "没有读取到模型列表"
            };
            list = list.child(
                row().w_full().items_center().justify_between().gap(8.0).px(10.0).py(6.0)
                    .child(text(msg).font(T_MICRO).color(muted()).wrap().min_w(0.0).grow(1.0))
                    .child(
                        el().key("assistant-models-refresh")
                            .role("button")
                            .label("刷新模型列表")
                            .focusable(true)
                            .press_on_return()
                            .cursor(Cursor::Pointer)
                            .h(28.0)
                            .px(10.0)
                            .radius(8.0)
                            .fill(overlay(0.06))
                            .border(1.0, overlay(0.09))
                            .hover_fill(overlay(0.11))
                            .center()
                            .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_refresh_models())
                            .child(text("刷新").font(T_MICRO).color(foreground())),
                    ),
            );
        } else {
            let mut models_col = col().w_full().gap(2.0);
            for model in &a.models {
                let selected = current_value == *model;
                let m = model.clone();
                models_col = models_col.child(
                    el().key(format!("assistant-model-{model}"))
                        .role("button")
                        .label(format!("使用模型 {model}"))
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .w_full()
                        .h(34.0)
                        .px(10.0)
                        .radius(8.0)
                        .center_y()
                        .fill(if selected { accent_c.alpha(0.12) } else { Color::TRANSPARENT })
                        .hover_fill(overlay(0.07))
                        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                            s.assistant_set_model(m.clone())
                        })
                        .child(
                            text(model.clone())
                                .font(T_SMALL)
                                .color(if selected { accent_ink(accent_c) } else { foreground() })
                                .truncate(),
                        ),
                );
            }
            list = list.child(
                col().w_full().max_h(200.0).gap(0.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(models_col),
            );
        }

        model_menu = Some(
            col().w_full().padding(10.0).gap(4.0).radius(12.0)
                .fill(assistant_menu_bg())
                .border(1.0, assistant_glass_border())
                .shadow(10.0, 24.0, black(0.24))
                .child(list),
        );
    }

    let mut settings_menu: Option<El> = None;
    if a.settings_open {
        settings_menu = Some(
            col().key("assistant-settings")
                .w_full()
                .padding(12.0)
                .gap(8.0)
                .radius(12.0)
                .fill(assistant_menu_bg())
                .border(1.0, assistant_glass_border())
                .shadow(10.0, 24.0, black(0.24))
                .child(
                    row().w_full().items_center().gap(8.0)
                        .child(icon(&icons::GEAR, 14.0).color(accent_ink(accent_c)))
                        .child(
                            text("小坞设置")
                                .font(TextStyle::new(13.0, 700.0))
                                .color(foreground()),
                        ),
                )
                .child(
                    col().w_full().gap(5.0)
                        .child(
                            text("桌面整理")
                                .font(TextStyle::new(11.0, 700.0).tracking(1.2))
                                .color(muted())
                                .px(2.0),
                        )
                        .child(assistant_setting_toggle(
                            "assistant-pref-layout-tidy-animation",
                            "整理桌面动画（逐个缩放拖拽）",
                            "整理排序时，小坞头像会逐个把移动的组件缩小搬到目标位置（减少动效时不播放）。",
                            s.prefs.layout_tidy_animation,
                            accent_c,
                            |s| s.set_layout_tidy_animation(!s.prefs.layout_tidy_animation),
                        ))
                        .child(
                            col().w_full().gap(5.0).px(10.0).py(8.0)
                                .radius(10.0)
                                .fill(overlay(0.025))
                                .border(1.0, overlay(0.07))
                                .child(
                                    row().w_full().items_center().justify_between()
                                        .child(
                                            text("整理动画速度")
                                                .font(TextStyle::new(12.0, 650.0))
                                                .color(foreground()),
                                        )
                                        .child(
                                            text(format!("{:.2}×", s.prefs.layout_tidy_speed))
                                                .font(T_MICRO)
                                                .color(accent_ink(accent_c)),
                                        ),
                                )
                                .child({
                                    let mut seg = row()
                                        .w_full()
                                        .gap(3.0)
                                        .padding(3.0)
                                        .radius(9.0)
                                        .fill(overlay(0.05))
                                        .border(1.0, overlay(0.06));
                                    for (label, value) in [
                                        ("慢速", 0.6f32),
                                        ("标准", 0.85f32),
                                        ("快速", 1.2f32),
                                    ] {
                                        let selected = (s.prefs.layout_tidy_speed - value).abs() < 0.01;
                                        seg = seg.child(
                                            el().key(format!("assistant-pref-layout-tidy-speed-{value}"))
                                                .role("button")
                                                .label(crate::i18n::tr(label))
                                                .focusable(true)
                                                .press_on_return()
                                                .cursor(Cursor::Pointer)
                                                .grow(1.0)
                                                .h(28.0)
                                                .radius(7.0)
                                                .center()
                                                .fill(if selected { accent_c.alpha(0.16) } else { Color::TRANSPARENT })
                                                .border(1.0, if selected { accent_c.alpha(0.32) } else { Color::TRANSPARENT })
                                                .hover_fill(overlay(0.06))
                                                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                                                    s.set_layout_tidy_speed(value)
                                                })
                                                .child(
                                                    text(label)
                                                        .font(T_MICRO)
                                                        .color(if selected { accent_ink(accent_c) } else { text2() }),
                                                ),
                                        );
                                    }
                                    seg
                                }),
                        ),
                ),
        );
    }

    let mut body = col().key("assistant-messages").w_full().grow(1.0).min_h(0.0).gap(10.0)
        .scroll(ScrollSpec { stick_bottom: true });
    if a.loading_history {
        body = body.child(
            col().w_full().h(240.0).items_center().justify_center().gap(10.0)
                .child(
                    icon(&icons::REFRESH, 24.0)
                        .color(muted())
                        .looping(rune::LoopSpec::rotation(0.9).essential(true)),
                )
                .child(text("正在加载历史会话…").font(T_SMALL).color(text2())),
        );
    } else if a.messages.is_empty() {
        body = body.child(
            col().w_full().items_center().gap(8.0).pt(26.0)
                .child(
                    text("我是小坞，可以用自然语言帮你查看和管理 AppDock")
                        .font(T_SMALL)
                        .color(text2())
                        .align(Align::Center),
                )

        );

        for sug in crate::assistant::suggestions_for_state(s) {
            body = body.child(suggestion_card(sug.label, sug.prompt));
        }
    } else {
        let mut idx = 0usize;
        while idx < a.messages.len() {
            let msg = &a.messages[idx];
            if msg.role == AssistantRole::Tool {
                // 连续的 Tool 消息折叠为一个紧凑分组，默认收起。
                let mut end = idx + 1;
                while end < a.messages.len() && a.messages[end].role == AssistantRole::Tool {
                    end += 1;
                }
                let tools: Vec<String> = a.messages[idx..end]
                    .iter()
                    .map(|m| m.text.clone())
                    .collect();
                body = body.child(tool_group_view(&tools, a.show_tools));
                idx = end;
            } else {
                body = body.child(message_view(msg.role, &msg.text, a.busy));
                idx += 1;
            }
        }
    }
    if let Some(perm) = &a.permission {
        let mut card = col().w_full().gap(8.0).padding(12.0).radius(12.0)
            .fill(accent_c.alpha(0.08))
            .border(1.0, accent_c.alpha(0.30))
            .child(
                row().gap(7.0).items_center()
                    .child(dot(accent_c, 6.0))
                    .child(
                        text(format!("请求权限：{}", perm.title))
                            .font(T_SMALL)
                            .color(foreground())
                            .truncate(),
                    ),
            );
        let mut buttons = row().w_full().flex_wrap().gap(8.0);
        for (idx, (option_id, name)) in perm.options.iter().enumerate() {
            let id = option_id.clone();
            let label = permission_label(option_id, name);
            let is_reject = label == "拒绝";
            buttons = buttons.child(
                el().key(format!("assistant-perm-{idx}"))
                    .role("button")
                    .label(label.clone())
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(34.0)
                    .px(12.0)
                    .radius(9.0)
                    .fill(if is_reject { overlay(0.04) } else { overlay(0.06) })
                    .border(1.0, overlay(0.10))
                    .hover_fill(overlay(0.12))
                    .press_scale(0.97)
                    .center()
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.assistant_choose_permission(Some(id.clone()))
                    })
                    .child(
                        text(label)
                            .font(T_BTN)
                            .color(if is_reject { text2() } else { foreground() }),
                    ),
            );
        }
        // Agent 没有提供选项时才补一个兜底拒绝按钮，避免出现两个「拒绝」。
        if perm.options.is_empty() {
            buttons = buttons.child(
                el().key("assistant-perm-cancel")
                    .role("button")
                    .label("拒绝请求")
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .h(34.0)
                    .px(12.0)
                    .radius(9.0)
                    .fill(overlay(0.04))
                    .border(1.0, overlay(0.08))
                    .hover_fill(overlay(0.10))
                    .center()
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_choose_permission(None))
                    .child(text("拒绝").font(T_BTN).color(text2())),
            );
        }
        card = card.child(buttons);
        body = body.child(card);
    }
    if let Some(err) = &a.error {
        body = body.child(
            col().w_full().padding(10.0).radius(10.0)
                .fill(danger_a(0.08))
                .border(1.0, danger_a(0.22))
                .child(text(err.clone()).font(T_MICRO).color(danger_soft()).wrap()),
        );
    }

    let input = text_input(&a.input, TextStyle::new(13.0, 500.0))
        .key("assistant-input")
        .label("给 AI 助手发消息")
        .placeholder(crate::i18n::tr("让小坞帮你查看或管理 AppDock…（Enter 发送）"), muted())
        .color(foreground())
        .h(44.0)
        .w_full()
        .px(12.0)
        .align_y(Align::Center)
        .fill(overlay(0.04))
        .border(1.0, overlay(0.09))
        .radius(11.0)
        .on_edit(|s: &mut AppState| &mut s.assistant.input)
        .on_submit(|s: &mut AppState, _tx: &mut Tx| s.assistant_submit());
    let can_send = !a.busy && !a.input.text.trim().is_empty();
    let send_btn = {
        let btn = el().key("assistant-send")
            .role(if can_send { "button" } else { "row" })
            .label("发送")
            .focusable(can_send)
            .press_on_return()
            .cursor(if can_send { Cursor::Pointer } else { Cursor::Default })
            .h(44.0)
            .px(16.0)
            .radius(11.0)
            .center()
            .fill(if can_send { accent_c } else { overlay(0.06) })
            .child(
                text("发送")
                    .font(T_BTN)
                    .color(if can_send { Color::WHITE } else { muted() }),
            );
        if can_send {
            btn.hover_brightness(1.06)
                .press_scale(0.97)
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_submit())
        } else {
            btn.opacity(0.6)
        }
    };
    let mut input_row = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(el().grow(1.0).min_w(0.0).child(input))
        .child(send_btn);
    if a.busy {
        input_row = input_row.child(
            el().key("assistant-stop")
                .role("button")
                .label("停止当前请求")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(44.0)
                .px(14.0)
                .radius(11.0)
                .fill(danger_a(0.14))
                .border(1.0, danger_a(0.30))
                .hover_fill(danger_a(0.20))
                .center()
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.assistant_stop())
                .child(text("停止").font(T_BTN).color(danger_soft())),
        );
    }
    let status_line = if a.busy {
        "OpenCode 正在处理…（可随时停止）".to_string()
    } else {
        binary_status_label()
    };

    col().key("assistant-panel")
        .role("dialog")
        .label("小坞")
        .pin(Some(pos[0]), Some(pos[1]), None, None)
        .live_offset(&s.assistant.panel_live_offset)
        .w(w)
        .h(h)
        .live_width(&s.assistant.panel_live_w)
        .live_height(&s.assistant.panel_live_h)
        .min_h(0.0)
        .padding(16.0)
        .gap(10.0)
        .radius(18.0)
        .backdrop_blur(ASSISTANT_GLASS_BLUR)
        .fill(assistant_glass_bg())
        .border(1.0, assistant_glass_border())
        .shadow(22.0, 60.0, black(if is_dark() { 0.62 } else { 0.26 }))
        .transition(modal_transition())
        .modal_exempt(true)
        // 浮窗自身必须成为面板区域的命中目标：空白/内边距/文字区域不能穿透点到后面的桌面项；
        // 子控件（输入框、按钮、滚动区、标题拖动、右下角缩放）仍是各自更靠前的命中目标。
        .on_background_press(|_: &mut AppState, _: &mut Tx| {})
        .on_secondary_press(|_: &mut AppState, _: rune::PointerPress, _: &mut Tx| {})
        .on_escape(|s: &mut AppState, _tx: &mut Tx| s.assistant_close())
        .child(header)
        .child({
            let mut c = col().w_full().gap(8.0);
            if let Some(menu) = settings_menu { c = c.child(menu); }
            if let Some(menu) = history_menu { c = c.child(menu); }
            if let Some(menu) = model_menu { c = c.child(menu); }
            c
        })
        .child(body)
        .child(input_row)
        .child(text(status_line).font(T_MICRO).color(muted()).truncate())
        .child(panel_resize_handle())
}
