//! 「音乐」组件：本地音频播放（MP3 / FLAC / WAV / M4A / OGG 等），带播放列表与音量控制。

use crate::i18n::text;
use appdock_core::{ToastIcon, ToastKind};
use rune::{Color, Cursor, El, ScrollSpec, Tx, col, el, icon, row, spacer};

use crate::AppState;
use crate::icons;
use crate::theme::*;

fn format_time(secs: f64) -> String {
    let secs = secs.max(0.0).floor() as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn round_button(
    item_id: u64,
    key: String,
    ic: &'static rune::Icon,
    label: String,
    size: f32,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    super::observe_card_press(
        item_id,
        el().key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .size(size, size)
            .radius(9.0)
            .fill(overlay(0.04))
            .border(1.0, overlay(0.06))
            .hover_fill(overlay(0.09))
            .press_scale(0.94)
            .center()
            .on_press(action)
            .child(icon(ic, size * 0.42).color(text2())),
    )
}

fn small_text_button(
    item_id: u64,
    key: &'static str,
    label: &'static str,
    glyph: &'static str,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    super::observe_card_press(
        item_id,
        el().key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .size(26.0, 26.0)
            .radius(8.0)
            .fill(overlay(0.04))
            .border(1.0, overlay(0.06))
            .hover_fill(overlay(0.09))
            .center()
            .on_press(action)
            .child(text(glyph).font(T_BTN).color(text2())),
    )
}

pub fn render(s: &AppState, item_id: u64, card_height: f32) -> El {
    let console = &s.console;
    let active = console.music_player.as_ref();
    let playing = active.is_some_and(|a| a.player.is_playing());
    let current_index = active
        .map(|a| a.track_index)
        .or(console.current_track);
    let now_title = active
        .map(|a| a.title.clone())
        .or_else(|| {
            current_index
                .and_then(|i| console.music_tracks.get(i))
                .map(|t| t.title.clone())
        })
        .unwrap_or_else(|| "未播放".into());

    let (state_text, state_color) = if let Some(err) = &console.music_error {
        (format!("播放出错：{err}"), danger_soft())
    } else if console.music_tracks.is_empty() {
        ("添加本地音乐文件开始播放".into(), muted())
    } else if let Some(active) = active {
        let pos = format_time(active.position_secs);
        let dur = format_time(active.duration_secs);
        if playing {
            (
                format!("正在播放 · {pos} / {dur}"),
                ok_soft(),
            )
        } else {
            (format!("已暂停 · {pos} / {dur}"), muted())
        }
    } else if current_index.is_some() {
        ("已选择曲目，点击播放开始".into(), muted())
    } else {
        ("点击播放开始".into(), muted())
    };

    let accent = crate::theme::accent();
    let accent2 = accent_2();
    let disc = el().size(46.0, 46.0)
        .radius(12.0)
        .fill(accent)
        .linear_gradient(
            2.2,
            [(0.0, accent), (1.0, accent2)],
        )
        .shadow(5.0, 14.0, accent.alpha(0.24))
        .center()
        .child(icon(&icons::MUSIC, 21.0).color(Color::WHITE));

    let now_playing = row()
        .key("music-now")
        .w_full()
        .gap(11.0)
        .items_center()
        .child(disc)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(now_title)
                        .font(T_CARD_NAME)
                        .color(foreground())
                        .truncate(),
                )
                .child(
                    text(state_text)
                        .font(T_MICRO)
                        .color(state_color)
                        .truncate(),
                ),
        );

    let duration = active.map(|a| a.duration_secs).unwrap_or(0.0);
    let position = active.map(|a| a.position_secs).unwrap_or(0.0);
    let frac = if duration > 0.0 {
        (position / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let progress_fill = if frac > 0.0 {
        el().key("music-progress-fill")
            .h(4.0)
            .w_frac(frac)
            .radius(2.0)
            .fill(crate::theme::accent())
    } else {
        el().key("music-progress-fill")
            .h(4.0)
            .w(0.0)
            .fill(Color::TRANSPARENT)
    };
    let progress = col()
        .key("music-progress")
        .w_full()
        .gap(4.0)
        .child(
            el().key("music-progress-track")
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

    let has_tracks = !console.music_tracks.is_empty();
    let prev_btn = if has_tracks {
        round_button(item_id, "music-prev".into(), &icons::PREV, "上一首".into(), 34.0, |s, _tx| {
            s.console_music_prev()
        })
    } else {
        el().key("music-prev")
            .size(34.0, 34.0)
            .radius(17.0)
            .fill(overlay(0.03))
            .opacity(0.35)
            .center()
            .child(icon(&icons::PREV, 15.0).color(muted()))
    };
    let next_btn = if has_tracks {
        round_button(item_id, "music-next".into(), &icons::NEXT, "下一首".into(), 34.0, |s, _tx| {
            s.console_music_next()
        })
    } else {
        el().key("music-next")
            .size(34.0, 34.0)
            .radius(17.0)
            .fill(overlay(0.03))
            .opacity(0.35)
            .center()
            .child(icon(&icons::NEXT, 15.0).color(muted()))
    };
    let play_btn = super::observe_card_press(
        item_id,
        el().key("music-toggle")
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
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.console_music_toggle())
            .child(
                icon(if playing { &icons::PAUSE } else { &icons::PLAY }, 16.0)
                    .color(Color::WHITE),
            ),
    );

    let mute_btn = round_button(
        item_id,
        "music-mute".into(),
        if console.music_muted {
            &icons::VOLUME_OFF
        } else {
            &icons::VOLUME
        },
        if console.music_muted {
            "取消静音".into()
        } else {
            "静音".into()
        },
        30.0,
        |s, _tx| s.console_music_toggle_mute(),
    );
    let volume_label = format!("{}%", (console.music_volume * 100.0).round() as i32);
    let controls = row()
        .key("music-controls")
        .w_full()
        .items_center()
        .gap(8.0)
        .child(prev_btn)
        .child(play_btn)
        .child(next_btn)
        .child(spacer())
        .child(mute_btn)
        .child(small_text_button(item_id, "music-vol-down", "减小音量", "−", |s, _tx| {
            s.console_music_adjust_volume(-0.1)
        }))
        .child(
            text(volume_label)
                .font(T_MICRO)
                .color(text2())
                .w(36.0)
                .align(rune::Align::Center),
        )
        .child(small_text_button(item_id, "music-vol-up", "增大音量", "+", |s, _tx| {
            s.console_music_adjust_volume(0.1)
        }));

    /* ---------- 播放列表 ---------- */
    let playlist: El = if has_tracks {
        let mut list = col()
            .key("music-playlist")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(3.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .on_wheel(|_s: &mut AppState, e: rune::WheelEvent, tx: &mut Tx| {
                let vertical = e.dy.abs() > 0.01 && e.dy.abs() >= e.dx.abs();
                if vertical && !e.touch {
                    tx.forward_wheel_to("music-playlist");
                }
                false
            });
        for (index, track) in console.music_tracks.iter().enumerate() {
            let is_current = current_index == Some(index);
            let play_row = super::observe_card_press(
                item_id,
                row().key(format!("music-track-{index}"))
                    .role("button")
                    .label(format!("播放 {}", track.title))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .w_full()
                    .h(34.0)
                    .px(8.0)
                    .gap(8.0)
                    .items_center()
                    .radius(9.0)
                    .fill(if is_current {
                        crate::theme::accent().alpha(0.12)
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(overlay(0.05))
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| s.console_music_play(index))
                    .child(icon(&icons::MUSIC, 13.0).color(if is_current {
                        crate::theme::accent()
                    } else {
                        muted()
                    }))
                    .child(
                        text(track.title.clone())
                            .font(T_SMALL)
                            .color(if is_current {
                                foreground()
                            } else {
                                text2()
                            })
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    ),
            );
            let remove_row = super::observe_card_press(
                item_id,
                row().key(format!("music-remove-{index}"))
                    .role("button")
                    .label(format!("移除 {}", track.title))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .size(24.0, 24.0)
                    .radius(12.0)
                    .center()
                    .hover_fill(overlay(0.10))
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| s.console_music_remove_track(index))
                    .child(icon(&icons::CLOSE, 11.0).color(muted())),
            );
            let row_with_remove = row()
                .w_full()
                .gap(2.0)
                .items_center()
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(play_row),
                )
                .child(remove_row);
            list = list.child(row_with_remove);
        }
        list
    } else {
        col()
            .key("music-playlist-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .justify_center()
            .gap(6.0)
            .child(icon(&icons::MUSIC, 22.0).color(muted()))
            .child(
                text("还没有音乐，点击下方按钮添加本地音频文件")
                    .font(T_MICRO)
                    .color(muted())
                    .align(rune::Align::Center)
                    .wrap()
                    .max_w(280.0),
            )
    };

    let add_btn = super::observe_card_press(
        item_id,
        el().key("music-add")
            .role("button")
            .label("添加本地音乐")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .w_full()
            .h(32.0)
            .radius(9.0)
            .gap(6.0)
            .center()
            .fill(overlay(0.04))
            .border(1.0, overlay(0.07))
            .hover_fill(overlay(0.08))
            .press_scale(0.985)
            .on_press(|_s: &mut AppState, tx: &mut Tx| {
                let options = rune::FileDialogOptions {
                    title: "添加本地音乐".into(),
                    ..rune::FileDialogOptions::new()
                }
                .filter(
                    "音频文件",
                    &["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus", "aiff"],
                );
                tx.open_files(options, |s: &mut AppState, result, _tx| match result {
                    Ok(Some(paths)) => s.console_add_music(paths),
                    Ok(None) => {}
                    Err(e) => s.dock.push_toast(
                        ToastKind::Warn,
                        ToastIcon::Info,
                        format!("无法打开文件选择器：{e}"),
                    ),
                });
            })
            .child(icon(&icons::PLUS, 13.0).color(text2()))
            .child(text("添加本地音乐").font(T_BTN).color(foreground())),
    );

    // 2 行高的默认卡片放不下播放列表：保留正在播放 / 进度 / 控制 / 添加音乐，
    // 加高到 3 行以上再显示播放列表，避免文字与按钮重叠。
    let compact = card_height < 300.0;
    let mut root = col()
        .key("music-widget")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(if compact { 4.0 } else { 9.0 })
        .child(now_playing)
        .child(progress)
        .child(controls);
    if !compact {
        root = root.child(playlist);
    }
    root.child(add_btn)
}
