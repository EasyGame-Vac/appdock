//! 编辑态 Markdown 实时排版：把声明了 markdown 的多行输入框里的原始 Markdown 文本解析成
//! `TextEdit` 的行内 marks、逐行 blocks 与隐藏区间（只影响显示与编辑行为，不改变文本）。
//!
//! 与飞书文档的编辑体验对齐：标题 `## `、无序列表 `- `、有序列表 `1. `、引用 `> ` 以及行内
//! `**粗体**` / `*斜体*` / `` `代码` `` / `~~删除~~` / `[链接](url)` 的分隔符在显示时隐藏，
//! 由 Rune 的富文本 blocks / marks 直接呈现（标题变大加粗、列表显示圆点或编号、引用显示竖线）。
//! 代码围栏与分隔线仍保留原样并用弱化色显示，避免隐藏后难以编辑。
//! 解析是单次线性扫描，分隔符用开关栈配对，未闭合的分隔符保持普通文本。

use rune::{Block, Key, KeyEvent, Mark, MarkRange, TextEdit};
use std::ops::Range;

const MAX_LIST_LEVEL: u8 = 3;

/// 处理 Markdown 编辑态的按键习惯：回车续写列表 / 引用、空列表项回车退出列表，
/// 以及行首退格退出或减少列表层级。返回 `None` 表示交给 Rune 的默认输入处理。
pub(crate) fn apply_editing_key(edit: &mut TextEdit, ev: &KeyEvent) -> Option<bool> {
    if ev.mods != rune::Mods::NONE {
        return None;
    }
    if matches!(&ev.key, Key::Enter) {
        return handle_markdown_enter(edit);
    }
    if matches!(&ev.key, Key::Backspace) {
        return handle_markdown_backspace(edit);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrefixKind {
    Heading,
    List,
    Task,
    Quote,
}

struct LinePrefix {
    line_start: usize,
    content_start: usize,
    indent_bytes: usize,
    indent_cols: usize,
    kind: PrefixKind,
    continuation: String,
    empty_content: bool,
}

fn detect_line_prefix(text: &str, at: usize) -> Option<LinePrefix> {
    let byte = at.min(text.len());
    let line_start = text[..byte].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[byte..].find('\n').map_or(text.len(), |i| byte + i);
    let line = &text[line_start..line_end];
    let leading = line.trim_start();
    let indent_bytes = line.len() - leading.len();
    let indent = &line[..indent_bytes];
    let indent_cols = indent_cols(indent);
    let base = line_start + indent_bytes;
    let bytes = leading.as_bytes();
    if let Some(task) = task_marker_info(leading) {
        let content_start = base + task.len;
        return Some(LinePrefix {
            line_start,
            content_start,
            indent_bytes,
            indent_cols,
            kind: PrefixKind::Task,
            continuation: format!("{indent}{} [ ] ", &leading[..1]),
            empty_content: line[content_start - line_start..].trim().is_empty(),
        });
    }
    let hash = bytes.iter().take_while(|b| **b == b'#').count();
    if (1..=6).contains(&hash) && matches!(bytes.get(hash), Some(b' ' | b'\t')) {
        let content_start = base + hash + 1;
        return Some(LinePrefix {
            line_start,
            content_start,
            indent_bytes,
            indent_cols,
            kind: PrefixKind::Heading,
            continuation: String::new(),
            empty_content: line[content_start - line_start..].trim().is_empty(),
        });
    }
    if bytes.first() == Some(&b'>') {
        let mut j = 0usize;
        while bytes.get(j) == Some(&b'>') {
            j += 1;
            if matches!(bytes.get(j), Some(b' ' | b'\t')) {
                j += 1;
            }
        }
        let mut continuation = format!("{indent}{}", &leading[..j]);
        if !continuation.ends_with([' ', '\t']) {
            continuation.push(' ');
        }
        let content_start = base + j;
        return Some(LinePrefix {
            line_start,
            content_start,
            indent_bytes,
            indent_cols,
            kind: PrefixKind::Quote,
            continuation,
            empty_content: line[content_start - line_start..].trim().is_empty(),
        });
    }
    if let Some(marker) = unordered_marker_len(leading) {
        let content_start = base + marker;
        return Some(LinePrefix {
            line_start,
            content_start,
            indent_bytes,
            indent_cols,
            kind: PrefixKind::List,
            continuation: format!("{indent}{}", &leading[..marker]),
            empty_content: line[content_start - line_start..].trim().is_empty(),
        });
    }
    if let Some(marker) = ordered_marker_len(leading) {
        let content_start = base + marker;
        let digits = marker - 2;
        let delim = bytes.get(digits).copied().unwrap_or(b'.') as char;
        let ws = bytes.get(digits + 1).copied().unwrap_or(b' ') as char;
        return Some(LinePrefix {
            line_start,
            content_start,
            indent_bytes,
            indent_cols,
            kind: PrefixKind::List,
            continuation: format!("{indent}1{delim}{ws}"),
            empty_content: line[content_start - line_start..].trim().is_empty(),
        });
    }
    None
}

fn handle_markdown_enter(edit: &mut TextEdit) -> Option<bool> {
    let (a, b) = edit.range();
    if a != b {
        return None;
    }
    let prefix = detect_line_prefix(&edit.text, a)?;
    if prefix.kind == PrefixKind::Heading {
        if prefix.empty_content {
            remove_prefix(edit, &prefix);
            return Some(true);
        }
        return None;
    }
    if prefix.empty_content {
        remove_prefix(edit, &prefix);
    } else {
        edit.insert(&format!("\n{}", prefix.continuation));
    }
    Some(true)
}

fn handle_markdown_backspace(edit: &mut TextEdit) -> Option<bool> {
    let (a, b) = edit.range();
    if a != b {
        return None;
    }
    let prefix = detect_line_prefix(&edit.text, a)?;
    if a != prefix.content_start {
        return None;
    }
    if matches!(prefix.kind, PrefixKind::List | PrefixKind::Task) && prefix.indent_cols >= 2 {
        let indent = &edit.text[prefix.line_start..prefix.line_start + prefix.indent_bytes];
        let remove = indent_bytes_for_cols(indent, 2);
        if remove > 0 {
            // 先清除隐藏区间，避免跨隐藏范围的选区被吸附到标记末尾而多删。
            edit.clear_concealed();
            edit.set_selection(prefix.line_start, prefix.line_start + remove);
            edit.insert("");
            edit.set_caret(prefix.content_start - remove);
            return Some(true);
        }
    }
    remove_prefix(edit, &prefix);
    Some(true)
}

fn remove_prefix(edit: &mut TextEdit, prefix: &LinePrefix) {
    edit.clear_concealed();
    edit.set_selection(prefix.line_start, prefix.content_start);
    edit.insert("");
    edit.set_caret(prefix.line_start);
}

fn indent_bytes_for_cols(indent: &str, cols: usize) -> usize {
    let mut used = 0usize;
    let mut bytes = 0usize;
    for c in indent.chars() {
        let w = if c == '\t' { 2 } else { 1 };
        bytes += c.len_utf8();
        used += w;
        if used >= cols {
            break;
        }
    }
    bytes
}

/// 点击任务行的复选框区域时切换原始 Markdown 的 `[ ]` / `[x]`。
///
/// `offset` 是 Rune `InputPress` 给出的模型字节偏移；只有落在任务前缀内才处理，
/// 避免点击正文时误切换。
pub(crate) fn toggle_task_checkbox(edit: &mut TextEdit, offset: usize) -> bool {
    let byte = offset.min(edit.text.len());
    let line_start = edit.text[..byte].rfind('\n').map_or(0, |i| i + 1);
    let line_end = edit.text[byte..].find('\n').map_or(edit.text.len(), |i| byte + i);
    let line = &edit.text[line_start..line_end];
    let leading = line.trim_start();
    let indent = line.len() - leading.len();
    let Some(task) = task_marker_info(leading) else {
        return false;
    };
    let content_start = line_start + indent + task.len;
    if byte >= content_start {
        return false;
    }
    let inner_start = line_start + indent + task.inner.start;
    let inner_end = line_start + indent + task.inner.end;
    let replacement = if task.checked { " " } else { "x" };
    let old_anchor = edit.anchor;
    let old_focus = edit.focus;
    let delta = replacement.len() as isize - (inner_end - inner_start) as isize;
    let new_len = (edit.text.len() as isize + delta).max(0) as usize;
    let adjust = |pos: usize| -> usize {
        if pos >= inner_end {
            ((pos as isize + delta).max(0) as usize).min(new_len)
        } else if pos > inner_start {
            (inner_start + replacement.len()).min(new_len)
        } else {
            pos.min(new_len)
        }
    };
    let anchor = adjust(old_anchor);
    let focus = adjust(old_focus);
    edit.clear_concealed();
    edit.clear_replacements();
    edit.set_selection(inner_start, inner_end);
    edit.insert(replacement);
    edit.set_selection(anchor, focus);
    true
}

/// 重新解析 `edit` 的文本并设置 marks / blocks / concealed ranges。
///
/// marks、blocks、隐藏区间与替换文本只是显示属性，不是撤销步骤，文本本身保持不变。
pub(crate) fn refresh_markdown(edit: &mut TextEdit) {
    if !edit.allows_mark(&Mark::Color(String::new())) {
        let owned = std::mem::take(edit).allow_color(true);
        *edit = owned;
    }
    let parsed = parse_markdown(&edit.text, &muted_marker_hex());
    edit.set_blocks(parsed.blocks);
    edit.set_marks(parsed.marks);
    edit.set_concealed(parsed.concealed);
    edit.set_replacements(parsed.replacements);
}

fn color_hex(color: rune::Color) -> String {
    let mut hex = color.hex();
    if hex.len() > 7 {
        hex.truncate(7);
    }
    hex
}

fn muted_marker_hex() -> String {
    color_hex(crate::theme::muted())
}

struct ParsedMarkdown {
    blocks: Vec<Block>,
    marks: Vec<MarkRange>,
    concealed: Vec<Range<usize>>,
    replacements: Vec<(Range<usize>, String)>,
}

fn parse_markdown(text: &str, muted: &str) -> ParsedMarkdown {
    let mut blocks = Vec::new();
    let mut marks = Vec::new();
    let mut concealed = Vec::new();
    let mut replacements = Vec::new();
    let mut in_code = false;
    let mut line_start = 0usize;
    for line in text.split('\n') {
        let line_end = line_start + line.len();
        let leading = line.trim_start();
        let indent = line.len() - leading.len();
        let base = line_start + indent;
        let trimmed = leading.trim_end();
        let fenced = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        if fenced {
            in_code = !in_code;
            blocks.push(Block::Paragraph);
            push_marker(&mut marks, muted, line_start + indent, base + trimmed.len());
            line_start = line_end + 1;
            continue;
        }
        if in_code {
            blocks.push(Block::Code);
            line_start = line_end + 1;
            continue;
        }
        let bytes = leading.as_bytes();
        let hash = bytes.iter().take_while(|b| **b == b'#').count();
        if (1..=6).contains(&hash) && matches!(bytes.get(hash), Some(b' ' | b'\t')) {
            let content = base + hash + 1;
            concealed.push(line_start..content);
            blocks.push(Block::Heading(hash as u8));
            scan_inline(&line[content - line_start..], content, &mut marks, &mut concealed);
            line_start = line_end + 1;
            continue;
        }
        if is_rule(trimmed) {
            blocks.push(Block::Paragraph);
            push_marker(&mut marks, muted, base, base + trimmed.len());
            line_start = line_end + 1;
            continue;
        }
        if bytes.first() == Some(&b'>') {
            let mut j = 0usize;
            while bytes.get(j) == Some(&b'>') {
                j += 1;
                if matches!(bytes.get(j), Some(b' ' | b'\t')) {
                    j += 1;
                }
            }
            let content = base + j;
            concealed.push(line_start..content);
            blocks.push(Block::Quote);
            scan_inline(&line[content - line_start..], content, &mut marks, &mut concealed);
            line_start = line_end + 1;
            continue;
        }
        if let Some(task) = task_marker_info(leading) {
            let content = base + task.len;
            replacements.push((
                line_start..content,
                format!(
                    "{}{}",
                    &line[..indent],
                    if task.checked { "√ " } else { "□ " }
                ),
            ));
            let box_color = color_hex(if task.checked {
                crate::theme::accent()
            } else {
                crate::theme::muted()
            });
            push_marker(&mut marks, &box_color, line_start, content);
            blocks.push(Block::Paragraph);
            if task.checked && line_end > content {
                push_mark(&mut marks, content, line_end, Mark::Strike);
                push_marker(&mut marks, muted, content, line_end);
            }
            scan_inline(
                &line[content - line_start..],
                content,
                &mut marks,
                &mut concealed,
            );
            line_start = line_end + 1;
            continue;
        }
        let level = (indent_cols(line) / 2).min(MAX_LIST_LEVEL as usize) as u8;
        if let Some(marker) = unordered_marker_len(leading) {
            let content = base + marker;
            concealed.push(line_start..content);
            blocks.push(Block::Bullet(level));
            scan_inline(&line[content - line_start..], content, &mut marks, &mut concealed);
            line_start = line_end + 1;
            continue;
        }
        if let Some(marker) = ordered_marker_len(leading) {
            let content = base + marker;
            concealed.push(line_start..content);
            blocks.push(Block::Numbered(level));
            scan_inline(&line[content - line_start..], content, &mut marks, &mut concealed);
            line_start = line_end + 1;
            continue;
        }
        blocks.push(Block::Paragraph);
        scan_inline(line, line_start, &mut marks, &mut concealed);
        line_start = line_end + 1;
    }
    marks.sort_by_key(|m| (m.start, m.end));
    concealed.sort_by_key(|r| (r.start, r.end));
    replacements.sort_by_key(|(r, _)| (r.start, r.end));
    ParsedMarkdown {
        blocks,
        marks,
        concealed,
        replacements,
    }
}

fn indent_cols(line: &str) -> usize {
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(|c| if c == '\t' { 2 } else { 1 })
        .sum()
}

#[derive(Clone)]
struct TaskMarker {
    len: usize,
    checked: bool,
    /// `[` 与 `]` 之间内容的字节范围，相对 `leading` 行首。
    inner: Range<usize>,
}

/// 识别任务列表前缀：`- [ ] ` / `- [x] ` / `- [X] `，同时兼容无内部空格的 `- [] `。
fn task_marker_info(line: &str) -> Option<TaskMarker> {
    let bytes = line.as_bytes();
    if !matches!(bytes.first(), Some(b'-' | b'*' | b'+'))
        || !matches!(bytes.get(1), Some(b' ' | b'\t'))
        || bytes.get(2) != Some(&b'[')
    {
        return None;
    }
    let inner_start = 3usize;
    let (checked, inner_end, close_at) = match bytes.get(inner_start) {
        Some(b' ') => (false, inner_start + 1, inner_start + 1),
        Some(b'x' | b'X') => (true, inner_start + 1, inner_start + 1),
        Some(b']') => (false, inner_start, inner_start),
        _ => return None,
    };
    if bytes.get(close_at) != Some(&b']') {
        return None;
    }
    let mut len = close_at + 1;
    if matches!(bytes.get(len), Some(b' ' | b'\t')) {
        len += 1;
    }
    Some(TaskMarker {
        len,
        checked,
        inner: inner_start..inner_end,
    })
}

fn unordered_marker_len(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    if matches!(bytes.first(), Some(b'-' | b'*' | b'+'))
        && matches!(bytes.get(1), Some(b' ' | b'\t'))
    {
        return Some(2);
    }
    None
}

fn ordered_marker_len(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digits)
        && matches!(bytes.get(digits), Some(b'.' | b')'))
        && matches!(bytes.get(digits + 1), Some(b' ' | b'\t'))
    {
        return Some(digits + 2);
    }
    None
}

fn is_rule(trimmed: &str) -> bool {
    let mut chars = trimmed.chars().filter(|c| *c != ' ' && *c != '\t');
    let Some(first) = chars.next() else {
        return false;
    };
    if !matches!(first, '-' | '*' | '_') {
        return false;
    }
    let mut count = 1;
    for c in chars {
        if c != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

/* ---------------- 行内 marks 与隐藏区间 ---------------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmphasisKind {
    ch: u8,
    len: usize,
    bold: bool,
    italic: bool,
    strike: bool,
}

#[derive(Clone, Copy)]
struct EmphasisOpen {
    kind: EmphasisKind,
    content_start: usize,
    delim_start: usize,
}

fn emphasis_kind(c: u8, run: usize) -> Option<EmphasisKind> {
    match c {
        b'~' if run >= 2 => Some(EmphasisKind {
            ch: c,
            len: run,
            bold: false,
            italic: false,
            strike: true,
        }),
        b'*' | b'_' if run > 0 => Some(EmphasisKind {
            ch: c,
            len: run,
            bold: run >= 2,
            italic: run == 1 || (run >= 3 && run % 2 == 1),
            strike: false,
        }),
        _ => None,
    }
}

fn scan_inline(
    text: &str,
    base: usize,
    marks: &mut Vec<MarkRange>,
    concealed: &mut Vec<Range<usize>>,
) {
    let bytes = text.as_bytes();
    let mut emphasis: Vec<EmphasisOpen> = Vec::new();
    let mut code: Option<(usize, usize, usize)> = None; // (内容起点, 反引号个数, 起始分隔符偏移)
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 1 + text[i + 1..].chars().next().map_or(0, char::len_utf8);
            }
            b'`' => {
                let run = byte_run(bytes, i, b'`');
                match code {
                    Some((start, len, open_at)) if len == run => {
                        push_mark(marks, base + start, base + i, Mark::Code);
                        push_conceal(concealed, base + open_at, base + open_at + len);
                        push_conceal(concealed, base + i, base + i + run);
                        code = None;
                    }
                    None => code = Some((i + run, run, i)),
                    _ => {}
                }
                i += run;
            }
            b'*' | b'_' | b'~' => {
                let c = bytes[i];
                let run = byte_run(bytes, i, c);
                // `_` 夹在单词中间（snake_case）不算强调。
                if c == b'_' && is_intraword(bytes, i, run) {
                    i += run;
                    continue;
                }
                let Some(kind) = emphasis_kind(c, run) else {
                    i += run.max(1);
                    continue;
                };
                if let Some(pos) = emphasis.iter().rposition(|o| o.kind == kind) {
                    let open = emphasis[pos];
                    emphasis.truncate(pos);
                    let close_start = base + i;
                    let close_end = close_start + run;
                    if kind.bold {
                        push_mark(
                            marks,
                            open.content_start,
                            close_start,
                            Mark::Bold,
                        );
                    }
                    if kind.italic {
                        push_mark(
                            marks,
                            open.content_start,
                            close_start,
                            Mark::Italic,
                        );
                    }
                    if kind.strike {
                        push_mark(
                            marks,
                            open.content_start,
                            close_start,
                            Mark::Strike,
                        );
                    }
                    push_conceal(
                        concealed,
                        open.delim_start,
                        open.delim_start + open.kind.len,
                    );
                    push_conceal(concealed, close_start, close_end);
                } else {
                    emphasis.push(EmphasisOpen {
                        kind,
                        content_start: base + i + run,
                        delim_start: base + i,
                    });
                }
                i += run;
            }
            b'[' => {
                if let Some((label_end, url_end)) = find_link(text, i) {
                    let label = &text[i + 1..label_end];
                    push_mark(
                        marks,
                        base + i + 1,
                        base + label_end,
                        Mark::Link(text[label_end + 2..url_end - 1].to_string()),
                    );
                    push_conceal(concealed, base + i, base + i + 1);
                    push_conceal(concealed, base + label_end, base + url_end);
                    scan_inline(label, base + i + 1, marks, concealed);
                    i = url_end;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
}

fn push_mark(marks: &mut Vec<MarkRange>, start: usize, end: usize, mark: Mark) {
    if end > start {
        marks.push(MarkRange::new(start..end, mark));
    }
}

fn push_conceal(concealed: &mut Vec<Range<usize>>, start: usize, end: usize) {
    if end > start {
        concealed.push(start..end);
    }
}

fn push_marker(marks: &mut Vec<MarkRange>, muted: &str, start: usize, end: usize) {
    push_mark(marks, start, end, Mark::Color(muted.to_string()));
}

fn byte_run(bytes: &[u8], at: usize, b: u8) -> usize {
    bytes[at..].iter().take_while(|c| **c == b).count()
}

fn is_intraword(bytes: &[u8], at: usize, run: usize) -> bool {
    let before = at > 0 && bytes[at - 1].is_ascii_alphanumeric();
    let after = bytes
        .get(at + run)
        .is_some_and(|b| b.is_ascii_alphanumeric());
    before && after
}

/// `[label](url)`：返回 `(label 结束 ']' 的下标, url 结束 ')' 之后的下标)`。
fn find_link(text: &str, open: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let label_end = (open + 1..bytes.len()).find(|&j| bytes[j] == b']')?;
    if bytes.get(label_end + 1) != Some(&b'(') {
        return None;
    }
    let url_end = (label_end + 2..bytes.len()).find(|&j| bytes[j] == b')')?;
    Some((label_end, url_end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> ParsedMarkdown {
        parse_markdown(text, "#808080")
    }

    fn marks(text: &str) -> Vec<(usize, usize, Mark)> {
        parsed(text)
            .marks
            .into_iter()
            .filter(|m| !matches!(m.mark, Mark::Color(_)))
            .map(|m| (m.start, m.end, m.mark))
            .collect()
    }

    fn concealed_text(text: &str) -> Vec<&str> {
        parsed(text)
            .concealed
            .into_iter()
            .map(|r| &text[r])
            .collect()
    }

    fn display(text: &str) -> String {
        let mut edit = TextEdit::new(text);
        refresh_markdown(&mut edit);
        edit.display().0
    }

    #[test]
    fn inline_bold_italic_code_strike() {
        assert_eq!(marks("**bold**"), vec![(2, 6, Mark::Bold)]);
        assert_eq!(marks("*it*"), vec![(1, 3, Mark::Italic)]);
        assert_eq!(marks("`code`"), vec![(1, 5, Mark::Code)]);
        assert_eq!(marks("~~gone~~"), vec![(2, 6, Mark::Strike)]);
        assert_eq!(
            marks("**a *b* c**"),
            vec![(2, 9, Mark::Bold), (5, 6, Mark::Italic)]
        );
    }

    #[test]
    fn inline_three_and_four_star_emphasis_work() {
        let both = parsed("***both***");
        assert_eq!(
            both.marks
                .iter()
                .filter(|m| !matches!(m.mark, Mark::Color(_)))
                .map(|m| (m.start, m.end, m.mark.clone()))
                .collect::<Vec<_>>(),
            vec![
                (3, 7, Mark::Bold),
                (3, 7, Mark::Italic),
            ]
        );
        assert_eq!(concealed_text("***both***"), vec!["***", "***"]);
        assert_eq!(display("***both***"), "both");

        assert_eq!(marks("****four****"), vec![(4, 8, Mark::Bold)]);
        assert_eq!(concealed_text("****four****"), vec!["****", "****"]);
        assert_eq!(display("****four****"), "four");

        assert_eq!(marks("__bold__"), vec![(2, 6, Mark::Bold)]);
        assert_eq!(concealed_text("__bold__"), vec!["__", "__"]);
        assert_eq!(display("__bold__"), "bold");
    }

    #[test]
    fn inline_unclosed_and_escaped_delimiters_stay_plain() {
        assert!(marks("**unclosed").is_empty());
        assert!(marks(r"\*not italic\*").is_empty());
        assert!(marks("snake_case_name").is_empty());
        assert!(concealed_text("**unclosed").is_empty());
        assert!(concealed_text(r"\*not italic\*").is_empty());
        assert_eq!(display("**unclosed"), "**unclosed");
    }

    #[test]
    fn inline_link_marks_label() {
        assert_eq!(
            marks("see [docs](https://example.com)"),
            vec![(5, 9, Mark::Link("https://example.com".into()))]
        );
        assert_eq!(
            concealed_text("see [docs](https://example.com)"),
            vec!["[", "](https://example.com)"]
        );
    }

    #[test]
    fn inline_offsets_are_bytes_for_multibyte_text() {
        // “粗” 占 3 字节：**粗**
        assert_eq!(marks("**粗**"), vec![(2, 5, Mark::Bold)]);
        assert_eq!(concealed_text("**粗**"), vec!["**", "**"]);
    }

    #[test]
    fn headings_lists_and_quotes_hide_markers_and_set_blocks() {
        let src = "## 1231\n- 12\n  - 子项\n1. 21\n> 引用";
        let out = parsed(src);
        assert_eq!(
            out.blocks,
            vec![
                Block::Heading(2),
                Block::Bullet(0),
                Block::Bullet(1),
                Block::Numbered(0),
                Block::Quote,
            ]
        );
        assert_eq!(
            out.concealed
                .iter()
                .map(|r| &src[r.clone()])
                .collect::<Vec<_>>(),
            vec!["## ", "- ", "  - ", "1. ", "> "]
        );
        assert_eq!(display(src), "1231\n12\n子项\n21\n引用");
    }

    #[test]
    fn lists_render_without_duplicate_marks_and_inline_formatting_is_hidden() {
        let src = "- **粗体** 与 `代码`\n1. [文档](https://example.com)";
        let out = parsed(src);
        assert_eq!(out.blocks, vec![Block::Bullet(0), Block::Numbered(0)]);
        assert_eq!(display(src), "粗体 与 代码\n文档");
        let content: Vec<(usize, usize, Mark)> = out
            .marks
            .iter()
            .filter(|m| !matches!(m.mark, Mark::Color(_)))
            .map(|m| (m.start, m.end, m.mark.clone()))
            .collect();
        assert_eq!(content.len(), 3);
        assert!(content.iter().any(|(_, _, m)| matches!(m, Mark::Bold)));
        assert!(content.iter().any(|(_, _, m)| matches!(m, Mark::Code)));
        assert!(content
            .iter()
            .any(|(_, _, m)| matches!(m, Mark::Link(url) if url == "https://example.com")));
    }

    #[test]
    fn code_fences_stay_visible_and_keep_code_block_style() {
        let src = "```js\n**raw**\n```\n## 标题";
        let out = parsed(src);
        assert_eq!(
            out.blocks,
            vec![
                Block::Paragraph,
                Block::Code,
                Block::Paragraph,
                Block::Heading(2),
            ]
        );
        assert_eq!(out.concealed, vec![18..21]);
        assert_eq!(display(src), "```js\n**raw**\n```\n标题");
        assert!(out
            .marks
            .iter()
            .any(|m| matches!(&m.mark, Mark::Color(hex) if hex == "#808080")));
    }

    #[test]
    fn task_items_render_checkboxes_and_completed_style() {
        let src = "- [ ] todo\n- [x] done\n- [] compact";
        let out = parsed(src);
        assert_eq!(
            out.blocks,
            vec![Block::Paragraph, Block::Paragraph, Block::Paragraph]
        );
        assert!(out.concealed.is_empty());
        assert_eq!(display(src), "□ todo\n√ done\n□ compact");
        let replacements: Vec<&str> = out
            .replacements
            .iter()
            .map(|(_, text)| text.as_str())
            .collect();
        assert_eq!(replacements, vec!["□ ", "√ ", "□ "]);
        let struck: Vec<&str> = out
            .marks
            .iter()
            .filter(|m| matches!(m.mark, Mark::Strike))
            .map(|m| &src[m.start..m.end])
            .collect();
        assert_eq!(struck, vec!["done"]);
    }

    #[test]
    fn task_checkbox_click_toggles_raw_markdown_and_preserves_caret() {
        let mut edit = TextEdit::new("- [ ] todo");
        refresh_markdown(&mut edit);
        edit.set_caret(edit.text.len());
        assert!(toggle_task_checkbox(&mut edit, 2));
        refresh_markdown(&mut edit);
        assert_eq!(edit.text, "- [x] todo");
        assert_eq!(edit.display().0, "√ todo");
        assert_eq!(edit.focus, edit.text.len());

        assert!(toggle_task_checkbox(&mut edit, 2));
        refresh_markdown(&mut edit);
        assert_eq!(edit.text, "- [ ] todo");
        assert_eq!(edit.display().0, "□ todo");

        assert!(toggle_task_checkbox(&mut edit, 0));
        refresh_markdown(&mut edit);
        assert_eq!(edit.text, "- [x] todo");
        assert_eq!(edit.display().0, "√ todo");

        // 点击正文区域不切换。
        let text_end = edit.text.len();
        assert!(!toggle_task_checkbox(&mut edit, text_end - 1));
        assert_eq!(edit.text, "- [x] todo");
    }

    #[test]
    fn task_items_continue_on_enter_and_exit_on_empty_or_backspace() {
        let mut edit = TextEdit::new("- [x] done");
        refresh_markdown(&mut edit);
        edit.set_caret(edit.text.len());
        assert_eq!(press(&mut edit, Key::Enter), Some(true));
        assert_eq!(edit.text, "- [x] done\n- [ ] ");
        assert_eq!(edit.display().0, "√ done\n□ ");
        assert_eq!(edit.blocks(), &[Block::Paragraph, Block::Paragraph]);

        let mut empty = TextEdit::new("- [ ] ");
        refresh_markdown(&mut empty);
        empty.set_caret(empty.text.len());
        assert_eq!(press(&mut empty, Key::Enter), Some(true));
        assert_eq!(empty.text, "");
        assert_eq!(empty.blocks(), &[Block::Paragraph]);

        let mut back = TextEdit::new("- [ ] todo");
        refresh_markdown(&mut back);
        back.set_caret(6);
        assert_eq!(press(&mut back, Key::Backspace), Some(true));
        assert_eq!(back.text, "todo");
        assert_eq!(back.blocks(), &[Block::Paragraph]);
    }

    fn press(edit: &mut TextEdit, key: Key) -> Option<bool> {
        let ev = KeyEvent {
            key,
            mods: rune::Mods::NONE,
        };
        let out = apply_editing_key(edit, &ev);
        if out == Some(true) {
            refresh_markdown(edit);
        }
        out
    }

    #[test]
    fn enter_continues_lists_and_quotes_and_exits_empty_items() {
        let mut edit = TextEdit::new("- 123");
        refresh_markdown(&mut edit);
        edit.set_caret(edit.text.len());
        assert_eq!(press(&mut edit, Key::Enter), Some(true));
        assert_eq!(edit.text, "- 123\n- ");
        assert_eq!(edit.display().0, "123\n");
        assert_eq!(edit.blocks(), &[Block::Bullet(0), Block::Bullet(0)]);
        edit.insert("456");
        refresh_markdown(&mut edit);
        assert_eq!(edit.display().0, "123\n456");

        let mut ordered = TextEdit::new("1. 123");
        refresh_markdown(&mut ordered);
        ordered.set_caret(ordered.text.len());
        assert_eq!(press(&mut ordered, Key::Enter), Some(true));
        assert_eq!(ordered.text, "1. 123\n1. ");
        assert_eq!(ordered.display().0, "123\n");
        assert_eq!(
            ordered.blocks(),
            &[Block::Numbered(0), Block::Numbered(0)]
        );

        let mut nested = TextEdit::new("  - 123");
        refresh_markdown(&mut nested);
        nested.set_caret(nested.text.len());
        assert_eq!(press(&mut nested, Key::Enter), Some(true));
        assert_eq!(nested.text, "  - 123\n  - ");
        assert_eq!(
            nested.blocks(),
            &[Block::Bullet(1), Block::Bullet(1)]
        );

        let mut quote = TextEdit::new("> 引用");
        refresh_markdown(&mut quote);
        quote.set_caret(quote.text.len());
        assert_eq!(press(&mut quote, Key::Enter), Some(true));
        assert_eq!(quote.text, "> 引用\n> ");
        assert_eq!(quote.display().0, "引用\n");
        assert_eq!(quote.blocks(), &[Block::Quote, Block::Quote]);

        let mut empty = TextEdit::new("- ");
        refresh_markdown(&mut empty);
        empty.set_caret(empty.text.len());
        assert_eq!(press(&mut empty, Key::Enter), Some(true));
        assert_eq!(empty.text, "");
        assert_eq!(empty.blocks(), &[Block::Paragraph]);

        let mut empty_heading = TextEdit::new("## ");
        refresh_markdown(&mut empty_heading);
        empty_heading.set_caret(empty_heading.text.len());
        assert_eq!(press(&mut empty_heading, Key::Enter), Some(true));
        assert_eq!(empty_heading.text, "");
        assert_eq!(empty_heading.blocks(), &[Block::Paragraph]);
    }

    #[test]
    fn backspace_at_content_start_removes_or_outdents_marker() {
        let mut heading = TextEdit::new("## asd");
        refresh_markdown(&mut heading);
        heading.set_caret(3);
        assert_eq!(press(&mut heading, Key::Backspace), Some(true));
        assert_eq!(heading.text, "asd");
        assert_eq!(heading.blocks(), &[Block::Paragraph]);
        assert_eq!(heading.display().0, "asd");

        let mut list = TextEdit::new("- 123");
        refresh_markdown(&mut list);
        list.set_caret(2);
        assert_eq!(press(&mut list, Key::Backspace), Some(true));
        assert_eq!(list.text, "123");
        assert_eq!(list.blocks(), &[Block::Paragraph]);

        let mut nested = TextEdit::new("  - 123");
        refresh_markdown(&mut nested);
        nested.set_caret(4);
        assert_eq!(press(&mut nested, Key::Backspace), Some(true));
        assert_eq!(nested.text, "- 123");
        assert_eq!(nested.blocks(), &[Block::Bullet(0)]);
        assert_eq!(nested.display().0, "123");

        let mut quote = TextEdit::new("> hi");
        refresh_markdown(&mut quote);
        quote.set_caret(2);
        assert_eq!(press(&mut quote, Key::Backspace), Some(true));
        assert_eq!(quote.text, "hi");
        assert_eq!(quote.blocks(), &[Block::Paragraph]);

        let mut middle = TextEdit::new("- 123");
        refresh_markdown(&mut middle);
        middle.set_caret(middle.text.len());
        let ev = KeyEvent {
            key: Key::Backspace,
            mods: rune::Mods::NONE,
        };
        assert_eq!(apply_editing_key(&mut middle, &ev), None);
    }

    #[test]
    fn refresh_sets_blocks_marks_and_conceal_without_changing_text() {
        let src = "## 标题\n**粗体** 与 `代码`\n- 列表";
        let mut edit = TextEdit::new(src);
        refresh_markdown(&mut edit);
        assert_eq!(edit.text, src);
        assert!(edit.allows_mark(&Mark::Color(String::new())));
        assert_eq!(
            edit.blocks(),
            &[
                Block::Heading(2),
                Block::Paragraph,
                Block::Bullet(0)
            ]
        );
        assert_eq!(edit.display().0, "标题\n粗体 与 代码\n列表");
        assert!(!edit.concealed().is_empty());
    }
}
