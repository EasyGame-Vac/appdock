//! 「笔记」组件：多行文本输入，内容变化时自动保存到本机配置目录。

use rune::tok::TextStyle;
use rune::{El, col, row, text, text_input};

use crate::AppState;
use crate::console::note_file_path;
use crate::theme::*;

pub fn render(s: &AppState, widget_id: u64) -> El {
    let Some(edit) = s.console.note(widget_id) else {
        return text("笔记状态未初始化")
            .font(T_SMALL)
            .color(danger_soft());
    };
    let chars = edit.text.chars().count();
    let input = text_input(edit, TextStyle::new(13.0, 400.0).lh(21.0))
        .key(format!("note-input-{widget_id}"))
        .label("笔记内容")
        .placeholder("写点什么… 内容会自动保存", muted())
        .color(foreground())
        .px(12.0)
        .py(10.0)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(panel_muted_bg())
        .border(1.0, overlay(0.07))
        .radius(10.0)
        .return_inserts_newline(true)
        .on_edit(move |s: &mut AppState| s.console.note_edit_mut(widget_id))
        .on_input_change(move |s: &mut AppState, _| s.console_save_note(widget_id));

    let (status_text, status_color) = if let Some(err) = &s.console.note_error {
        (format!("保存失败：{err}"), danger_soft())
    } else if chars == 0 {
        ("自动保存到本机".to_string(), muted())
    } else {
        (
            format!("已自动保存 · {chars} 字 · {}", note_file_path(widget_id).display()),
            muted(),
        )
    };

    col()
        .key(format!("note-widget-{widget_id}"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .child(input)
        .child(
            row().w_full().child(
                text(status_text)
                    .font(T_MICRO)
                    .color(status_color)
                    .truncate(),
            ),
        )
}
