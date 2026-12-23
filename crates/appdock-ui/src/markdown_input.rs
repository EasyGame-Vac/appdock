//! 编辑态 Markdown 结构化识别：把笔记输入框里的原始 Markdown 文本解析成
//! `TextEdit` 的行内 marks 与逐行 blocks（只影响显示与编辑行为，不改变文本）。
//!
//! 与预览的轻量 Markdown 渲染保持一致：标题、列表、引用、代码块、分隔线走 blocks，
//! 粗体、斜体、删除线、行内代码与链接走行内 marks。解析是单次线性扫描，
//! 分隔符用开关栈配对，未闭合的分隔符保持普通文本。

use rune::{Block, Mark, MarkRange, TextEdit};

/// 笔记插件的多行输入框才做 Markdown 结构化识别。
pub(crate) fn is_notes_plugin(plugin_id: &str) -> bool {
    plugin_id == appdock_core::plugins::NOTES_PLUGIN_ID
}

/// 重新解析 `edit` 的文本并设置 marks / blocks。
///
/// marks 与 blocks 只是显示属性，不是撤销步骤，文本本身保持不变。
pub(crate) fn refresh_markdown(edit: &mut TextEdit) {
    let (marks, blocks) = markdown_marks(&edit.text);
    edit.set_marks(marks);
    edit.set_blocks(blocks);
}

fn markdown_marks(text: &str) -> (Vec<MarkRange>, Vec<Block>) {
    (inline_marks(text), block_lines(text))
}

/* ---------------- 行内 marks ---------------- */

fn inline_marks(text: &str) -> Vec<MarkRange> {
    let mut marks = Vec::new();
    scan_inline(text, 0, &mut marks);
    marks.sort_by_key(|m| (m.start, m.end));
    marks
}

/// 扫描一段行内文本，把成对的 Markdown 分隔符转成 marks；`base` 是该段在全文中的字节偏移。
fn scan_inline(text: &str, base: usize, marks: &mut Vec<MarkRange>) {
    let bytes = text.as_bytes();
    let mut bold: Option<usize> = None;
    let mut italic: Option<usize> = None;
    let mut strike: Option<usize> = None;
    let mut code: Option<(usize, usize)> = None; // (内容起点, 反引号个数)
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 1 + text[i + 1..].chars().next().map_or(0, char::len_utf8);
            }
            b'`' => {
                let run = byte_run(bytes, i, b'`');
                match code {
                    Some((start, len)) if len == run => {
                        push_mark(marks, base + start, base + i, Mark::Code);
                        code = None;
                    }
                    None => code = Some((i + run, run)),
                    _ => {}
                }
                i += run;
            }
            b'*' | b'_' | b'~' => {
                let c = bytes[i];
                let run = byte_run(bytes, i, c).min(2);
                // `_` 夹在单词中间（snake_case）不算强调。
                if c == b'_' && is_intraword(bytes, i, run) {
                    i += run;
                    continue;
                }
                match (c, run) {
                    (b'~', 2) => toggle(marks, &mut strike, base + i, 2, Mark::Strike),
                    (b'~', _) => {}
                    (_, 2) => toggle(marks, &mut bold, base + i, 2, Mark::Bold),
                    _ => toggle(marks, &mut italic, base + i, 1, Mark::Italic),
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
                    scan_inline(label, base + i + 1, marks);
                    i = url_end;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
}

/// 切换一个成对分隔符：未打开时记录内容起点，已打开时生成区间。
///
/// `delim_start` 是分隔符在全文中的起点，`run` 是分隔符长度。
fn toggle(
    marks: &mut Vec<MarkRange>,
    open: &mut Option<usize>,
    delim_start: usize,
    run: usize,
    mark: Mark,
) {
    match open.take() {
        Some(start) if delim_start > start => push_mark(marks, start, delim_start, mark),
        Some(start) => *open = Some(start),
        None => *open = Some(delim_start + run),
    }
}

fn push_mark(marks: &mut Vec<MarkRange>, start: usize, end: usize, mark: Mark) {
    if end > start {
        marks.push(MarkRange::new(start..end, mark));
    }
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

/* ---------------- 逐行 blocks ---------------- */

fn block_lines(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut in_code = false;
    for line in text.split('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            blocks.push(Block::Code);
            continue;
        }
        if in_code {
            blocks.push(Block::Code);
            continue;
        }
        let hash = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hash)
            && trimmed
                .chars()
                .nth(hash)
                .is_some_and(|c| c == ' ' || c == '\t')
        {
            blocks.push(Block::Heading(hash as u8));
            continue;
        }
        if is_rule(trimmed) {
            blocks.push(Block::Rule);
            continue;
        }
        if trimmed.starts_with('>') {
            blocks.push(Block::Quote);
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let level = (indent / 2).min(3) as u8;
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
            blocks.push(Block::Bullet(level));
            continue;
        }
        if is_numbered_item(trimmed) {
            blocks.push(Block::Numbered(level));
            continue;
        }
        blocks.push(Block::Paragraph);
    }
    blocks
}

fn is_rule(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.len() >= 3
        && matches!(bytes[0], b'-' | b'*' | b'_')
        && bytes.iter().all(|b| *b == bytes[0])
}

fn is_numbered_item(line: &str) -> bool {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    digits > 0
        && line
            .chars()
            .nth(digits)
            .is_some_and(|c| c == '.' || c == ')')
        && line
            .chars()
            .nth(digits + 1)
            .is_some_and(|c| c == ' ' || c == '\t')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(text: &str) -> Vec<(usize, usize, Mark)> {
        inline_marks(text)
            .into_iter()
            .map(|m| (m.start, m.end, m.mark))
            .collect()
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
    fn inline_unclosed_and_escaped_delimiters_stay_plain() {
        assert!(marks("**unclosed").is_empty());
        assert!(marks(r"\*not italic\*").is_empty());
        assert!(marks("snake_case_name").is_empty());
    }

    #[test]
    fn inline_link_marks_label() {
        assert_eq!(
            marks("see [docs](https://example.com)"),
            vec![(5, 9, Mark::Link("https://example.com".into()))]
        );
    }

    #[test]
    fn inline_offsets_are_bytes_for_multibyte_text() {
        // “粗” 占 3 字节：**粗**
        assert_eq!(marks("**粗**"), vec![(2, 5, Mark::Bold)]);
    }

    #[test]
    fn blocks_cover_headings_lists_quotes_code_and_rules() {
        let blocks = block_lines("# h\n- item\n1. num\n> quote\n```\ncode\n```\n---\nplain");
        assert_eq!(
            blocks,
            vec![
                Block::Heading(1),
                Block::Bullet(0),
                Block::Numbered(0),
                Block::Quote,
                Block::Code,
                Block::Code,
                Block::Code,
                Block::Rule,
                Block::Paragraph,
            ]
        );
    }

    #[test]
    fn blocks_track_line_count() {
        assert_eq!(block_lines("a\nb\nc").len(), 3);
        assert_eq!(block_lines("").len(), 1);
    }

    #[test]
    fn refresh_sets_marks_and_keeps_text() {
        let mut edit = TextEdit::new("**粗体** 与 `代码`");
        refresh_markdown(&mut edit);
        assert_eq!(edit.text, "**粗体** 与 `代码`");
        assert_eq!(edit.marks().len(), 2);
        assert_eq!(edit.blocks().len(), 1);
    }
}
