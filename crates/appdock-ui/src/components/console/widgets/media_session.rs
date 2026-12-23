//! 「系统媒体」组件：通过 Windows SMTC 桥接显示 QQ 音乐 / 汽水音乐等客户端的
//! 当前曲目、歌手、播放状态、封面与进度，并提供播放 / 暂停 / 上一首 / 下一首控制。

use appdock_media::MediaPlaybackState;
use rune::{Color, Cursor, El, Tx, col, el, icon, row, spacer, text};

use crate::AppState;
use crate::icons;
use crate::theme::*;

fn format_time(secs: f64) -> String {
    let secs = secs.max(0.0).floor() as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn transport_button(
    item_id: u64,
    key: &'static str,
    ic: &'static rune::Icon,
    label: &'static str,
    enabled: bool,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let button = el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(enabled)
        .press_on_return()
        .size(34.0, 34.0)
        .radius(17.0);
    if enabled {
        super::observe_card_press(
            item_id,
            button
                .cursor(Cursor::Pointer)
                .fill(overlay(0.04))
                .border(1.0, overlay(0.06))
                .hover_fill(overlay(0.09))
                .press_scale(0.94)
                .center()
                .on_press(action)
                .child(icon(ic, 14.5).color(text2())),
        )
    } else {
        button
            .fill(overlay(0.03))
            .opacity(0.35)
            .center()
            .child(icon(ic, 14.5).color(muted()))
    }
}

pub fn render(s: &AppState, item_id: u64, _card_height: f32) -> El {
    let snap = s.media_snapshot();
    let accent = crate::theme::accent();
    let accent2 = accent_2();

    /* ---------- 封面 / 占位图标 ---------- */
    let cover = if let Some(pixels) = s.media_thumbnail_pixels() {
        el().key("media-session-cover")
            .size(46.0, 46.0)
            .radius(12.0)
            .clip_rounded(12.0)
            .pixels(&pixels)
    } else {
        el().key("media-session-cover")
            .size(46.0, 46.0)
            .radius(12.0)
            .fill(accent)
            .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
            .shadow(5.0, 14.0, accent.alpha(0.24))
            .center()
            .child(icon(&icons::MEDIA, 21.0).color(Color::WHITE))
    };

    /* ---------- 标题与状态文案 ---------- */
    let (title, subtitle, subtitle_color) = if !snap.supported {
        (
            "系统媒体".to_string(),
            "当前平台不支持系统媒体控制桥接".to_string(),
            danger_soft(),
        )
    } else if let Some(err) = &snap.error {
        let t = if snap.has_session && !snap.title.trim().is_empty() {
            snap.title.clone()
        } else {
            "系统媒体".to_string()
        };
        (t, err.clone(), danger_soft())
    } else if !snap.initialized && !snap.has_session {
        (
            "系统媒体".to_string(),
            "正在连接系统媒体…".to_string(),
            muted(),
        )
    } else if !snap.has_session {
        (
            "系统媒体".to_string(),
            "未检测到正在播放的媒体会话".to_string(),
            muted(),
        )
    } else {
        let title = if snap.title.trim().is_empty() {
            "未知曲目".to_string()
        } else {
            snap.title.clone()
        };
        let mut sub = snap.artist.trim().to_string();
        if sub.is_empty() {
            sub = snap.app_name.clone();
        } else if !snap.app_name.is_empty() {
            sub = format!("{} · {}", sub, snap.app_name);
        }
        if !snap.album.trim().is_empty() {
            sub = format!("{} · {}", sub, snap.album.trim());
        }
        (title, sub, muted())
    };

    let now_playing = row()
        .key("media-session-now")
        .w_full()
        .gap(11.0)
        .items_center()
        .child(cover)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(title)
                        .font(T_CARD_NAME)
                        .color(foreground())
                        .truncate(),
                )
                .child(
                    text(subtitle)
                        .font(T_MICRO)
                        .color(subtitle_color)
                        .truncate(),
                ),
        );

    if !snap.has_session || !snap.initialized {
        let hint = if !snap.initialized && snap.supported && snap.error.is_none() {
            "正在读取 Windows 系统媒体会话…".to_string()
        } else if !snap.supported {
            "目前仅在 Windows 上通过系统媒体控制（SMTC）桥接第三方音乐客户端。".to_string()
        } else {
            "在 QQ 音乐 / 汽水音乐等客户端开始播放后，会自动显示曲目、封面与进度，并支持播放 / 暂停 / 切歌。"
                .to_string()
        };
        let hint_color = if snap.error.is_some() {
            danger_soft()
        } else {
            muted()
        };
        return col()
            .key("media-session-widget")
            .w_full()
            .h_full()
            .min_h(0.0)
            .gap(8.0)
            .child(now_playing)
            .child(
                col()
                    .key("media-session-empty")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .gap(6.0)
                    .padding(10.0)
                    .radius(10.0)
                    .fill(overlay(0.025))
                    .border(1.0, overlay(0.05))
                    .justify_center()
                    .child(
                        row()
                            .gap(7.0)
                            .items_center()
                            .child(icon(&icons::MEDIA, 14.0).color(muted()))
                            .child(
                                text(hint)
                                    .font(T_MICRO)
                                    .color(hint_color)
                                    .wrap()
                                    .max_lines(3)
                                    .grow(1.0)
                                    .min_w(0.0),
                            ),
                    ),
            );
    }

    /* ---------- 进度条 ---------- */
    let duration = snap.duration_secs.max(0.0);
    let position = snap.live_position_secs();
    let frac = if duration > 0.0 {
        (position / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let progress_fill = if frac > 0.0 {
        el().key("media-session-progress-fill")
            .h(4.0)
            .w_frac(frac)
            .radius(2.0)
            .fill(accent)
    } else {
        el().key("media-session-progress-fill")
            .h(4.0)
            .w(0.0)
            .fill(Color::TRANSPARENT)
    };
    let progress = col()
        .key("media-session-progress")
        .w_full()
        .gap(4.0)
        .child(
            el().key("media-session-progress-track")
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(overlay(0.10))
                .child(progress_fill),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .child(text(format_time(position)).font(T_MICRO).color(muted()))
                .child(text(format_time(duration)).font(T_MICRO).color(muted())),
        );

    /* ---------- 控制按钮 ---------- */
    let playing = snap.state == MediaPlaybackState::Playing;
    let prev_btn = transport_button(
        item_id,
        "media-session-prev",
        &icons::PREV,
        "上一首",
        snap.can_prev,
        |s, tx| {
            s.media_previous();
            tx.wake_after(std::time::Duration::from_millis(180));
        },
    );
    let next_btn = transport_button(
        item_id,
        "media-session-next",
        &icons::NEXT,
        "下一首",
        snap.can_next,
        |s, tx| {
            s.media_next();
            tx.wake_after(std::time::Duration::from_millis(180));
        },
    );
    let play_btn = if snap.can_toggle {
        super::observe_card_press(
            item_id,
            el().key("media-session-toggle")
                .role("button")
                .label(if playing { "暂停" } else { "播放" })
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .size(42.0, 42.0)
                .radius(21.0)
                .fill(accent)
                .linear_gradient(2.2, [(0.0, accent), (1.0, accent2)])
                .shadow(6.0, 16.0, accent.alpha(0.26))
                .hover_brightness(1.06)
                .press_scale(0.94)
                .center()
                .on_press(|s: &mut AppState, tx: &mut Tx| {
                    s.media_toggle_play_pause();
                    tx.wake_after(std::time::Duration::from_millis(180));
                })
                .child(
                    icon(if playing { &icons::PAUSE } else { &icons::PLAY }, 16.0)
                        .color(Color::WHITE),
                ),
        )
    } else {
        el().key("media-session-toggle")
            .role("button")
            .label("当前会话不支持播放控制")
            .size(42.0, 42.0)
            .radius(21.0)
            .fill(overlay(0.05))
            .opacity(0.45)
            .center()
            .child(
                icon(if playing { &icons::PAUSE } else { &icons::PLAY }, 16.0).color(muted()),
            )
    };

    let state_label = match snap.state {
        MediaPlaybackState::Playing => "正在播放",
        MediaPlaybackState::Paused => "已暂停",
        MediaPlaybackState::Stopped => "已停止",
        MediaPlaybackState::Other => "已就绪",
    };
    let state_color = if playing { ok_soft() } else { muted() };

    let controls = row()
        .key("media-session-controls")
        .w_full()
        .items_center()
        .gap(8.0)
        .child(prev_btn)
        .child(play_btn)
        .child(next_btn)
        .child(spacer())
        .child(text(state_label).font(T_MICRO).color(state_color));

    let mut root = col()
        .key("media-session-widget")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .child(now_playing);
    if duration > 0.0 {
        root = root.child(progress);
    }
    root.child(controls)
}
