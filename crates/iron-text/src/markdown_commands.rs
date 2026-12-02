//! Pure text transformations for the toolbar of the Markdown
//! editor.
//!
//! No function here knows about widgets: they receive the text, the selection (byte
//! range) and the command, and return the new text with the new selection. They never
//! panic: out-of-range offsets are clamped to the length of the
//! text and moved to the nearest preceding character boundary.

use std::ops::Range;

/// Command of the Markdown editor toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MarkdownCommand {
    /// Bold, with two asterisks.
    Bold,
    /// Italic, with one asterisk.
    Italic,
    /// ATX heading: cycles through none, `#`, `##` and `###`.
    Heading,
    /// Bulleted list (`- `).
    BulletList,
    /// Numbered list (`1. `, `2. `, ...).
    NumberedList,
    /// Link `[text](url)`.
    Link,
    /// Inline code (backtick) or fenced block, depending on the selection.
    Code,
    /// Quote (`> `).
    Quote,
    /// Strikethrough, with two tildes (`~~`, GFM).
    Strikethrough,
    /// Task list (`- [ ] `, GFM).
    TaskList,
    /// Horizontal rule (`---`) after the current line.
    HorizontalRule,
    /// 2×2 table (GFM) after the current line; the first header is selected.
    Table,
}

/// Applies `cmd` to `text` with the selection `sel` (byte range, in any order).
///
/// Returns the new text and the new selection (byte range, `start <= end`).
/// Out-of-range offsets or ones that do not fall on a character boundary are
/// moved to the previous valid boundary; an inverted range is reordered.
pub fn apply_markdown_command(
    text: &str,
    sel: Range<usize>,
    cmd: MarkdownCommand,
) -> (String, Range<usize>) {
    let (lo, hi) = normalize_selection(text, sel);
    match cmd {
        MarkdownCommand::Bold => toggle_inline(text, lo, hi, "**", false),
        MarkdownCommand::Italic => toggle_inline(text, lo, hi, "*", true),
        MarkdownCommand::Code => code(text, lo, hi),
        MarkdownCommand::Heading => heading(text, lo, hi),
        MarkdownCommand::BulletList => list(text, lo, hi, Style::Bullets),
        MarkdownCommand::NumberedList => list(text, lo, hi, Style::Numbered),
        MarkdownCommand::Quote => list(text, lo, hi, Style::Quote),
        MarkdownCommand::Link => link(text, lo, hi),
        MarkdownCommand::Strikethrough => toggle_inline(text, lo, hi, "~~", false),
        MarkdownCommand::TaskList => list(text, lo, hi, Style::Task),
        MarkdownCommand::HorizontalRule => block_after(text, hi, "---", 0..0),
        MarkdownCommand::Table => block_after(
            text,
            hi,
            "| Column | Column |\n| --- | --- |\n|  |  |",
            2..8,
        ),
    }
}

/// Line style handled by [`list`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Bullets,
    Numbered,
    Quote,
    Task,
}

/// Slices `text[a..b]` without panicking; returns `""` if the range is invalid.
fn slice(text: &str, a: usize, b: usize) -> &str {
    text.get(a..b).unwrap_or("")
}

/// Moves `pos` to the nearest valid character boundary, without going past the end.
fn clamp_boundary(text: &str, pos: usize) -> usize {
    let mut p = pos.min(text.len());
    // Index 0 is always a boundary, so the loop ends without underflow.
    while !text.is_char_boundary(p) {
        p -= 1;
    }
    p
}

/// Clamps both ends of the selection and returns the range in ascending order.
fn normalize_selection(text: &str, sel: Range<usize>) -> (usize, usize) {
    let a = clamp_boundary(text, sel.start);
    let b = clamp_boundary(text, sel.end);
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Start of the line that contains `pos`.
fn line_start(text: &str, pos: usize) -> usize {
    slice(text, 0, pos).rfind('\n').map_or(0, |i| i + 1)
}

/// Position of the `\n` that ends the line starting at `pos`, or the end of the text.
fn newline_of_line(text: &str, pos: usize) -> usize {
    slice(text, pos, text.len())
        .find('\n')
        .map_or(text.len(), |i| pos + i)
}

/// End of the content of the line starting at `pos`: the `\n`, or the `\r` before
/// it in CRLF text, so that the line ending is never part of the content.
fn line_end(text: &str, pos: usize) -> usize {
    let nl = newline_of_line(text, pos);
    if nl > pos && nl < text.len() && text.as_bytes().get(nl - 1) == Some(&b'\r') {
        nl - 1
    } else {
        nl
    }
}

/// Splits the `\r` that ends a CRLF line from the line content.
fn split_cr(line: &str) -> (&str, &str) {
    match line.strip_suffix('\r') {
        Some(content) => (content, "\r"),
        None => (line, ""),
    }
}

/// Splits the indentation (spaces and tabs) from the rest of the line.
fn split_indent(line: &str) -> (&str, &str) {
    let rest = line.trim_start_matches([' ', '\t']);
    let indent = line.len() - rest.len();
    (line.get(..indent).unwrap_or(""), rest)
}

/// Line ending used by the text: `\r\n` if the text has CRLF, else `\n`.
fn text_line_ending(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// `true` for a line that opens or closes a code fence: up to three spaces, then
/// ``` or ~~~.
fn is_fence(line: &str) -> bool {
    let (content, _) = split_cr(line);
    let rest = content.trim_start_matches(' ');
    content.len() - rest.len() <= 3 && (rest.starts_with("```") || rest.starts_with("~~~"))
}

/// Start of the line after the one whose content ends at `end`, if there is one.
fn next_line(text: &str, end: usize) -> Option<usize> {
    slice(text, end, text.len()).find('\n').map(|i| end + i + 1)
}

/// Number of `byte` characters right before `pos`.
fn run_before(text: &str, pos: usize, byte: u8) -> usize {
    slice(text, 0, pos)
        .bytes()
        .rev()
        .take_while(|&b| b == byte)
        .count()
}

/// Number of `byte` characters right from `pos` on.
fn run_after(text: &str, pos: usize, byte: u8) -> usize {
    slice(text, pos, text.len())
        .bytes()
        .take_while(|&b| b == byte)
        .count()
}

/// Byte range of the lines touched by the selection `lo..hi`, without the trailing `\n`.
///
/// A selection that ends exactly at the start of a line (right after a
/// `\n`) does not touch that line, unless the selection is empty.
fn line_span(text: &str, lo: usize, hi: usize) -> (usize, usize) {
    let start = line_start(text, lo);
    let ref_end = if hi > lo && text.as_bytes().get(hi - 1) == Some(&b'\n') {
        hi - 1
    } else {
        hi
    };
    let last_line_start = line_start(text, ref_end);
    (start, line_end(text, last_line_start))
}

/// Replaces `text[a..b]` with `replacement`; returns the text and the range of `replacement`.
fn replace_range(text: &str, a: usize, b: usize, replacement: &str) -> (String, Range<usize>) {
    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(slice(text, 0, a));
    out.push_str(replacement);
    out.push_str(slice(text, b, text.len()));
    (out, a..a + replacement.len())
}

/// `true` if the `*` at position `p` forms a sequence of exactly one `*`.
fn lone_asterisk(bytes: &[u8], p: usize) -> bool {
    bytes.get(p) == Some(&b'*')
        && (p == 0 || bytes.get(p - 1) != Some(&b'*'))
        && bytes.get(p + 1) != Some(&b'*')
}

/// Bold, italic and inline code over `lo..hi`.
///
/// If the markers are already right before and right after the selection (or the
/// selection itself starts and ends with them), they are removed. Otherwise the
/// selection is wrapped; with an empty selection, the cursor stays between the pair.
fn toggle_inline(
    text: &str,
    lo: usize,
    hi: usize,
    marker: &str,
    italic: bool,
) -> (String, Range<usize>) {
    let bytes = text.as_bytes();
    let m = marker.len();
    let sel = slice(text, lo, hi);
    let (outside, inside) = if italic {
        // Italic takes one `*` off each side when the run of `*` around the selection
        // is odd (`*x*`, `***x***`). An even run (`**x**`) is wrapped, as before.
        let run = run_before(text, lo, b'*');
        (
            run % 2 == 1 && run == run_after(text, hi, b'*'),
            sel.len() >= 3 && lone_asterisk(bytes, lo) && lone_asterisk(bytes, hi - 1),
        )
    } else {
        (
            lo >= m && slice(text, lo - m, lo) == marker && slice(text, hi, hi + m) == marker,
            sel.len() > 2 * m && sel.starts_with(marker) && sel.ends_with(marker),
        )
    };

    if outside {
        let (new_text, _) = replace_range(text, lo - m, hi + m, sel);
        (new_text, lo - m..hi - m)
    } else if inside {
        let inner = slice(text, lo + m, hi - m);
        let (new_text, _) = replace_range(text, lo, hi, inner);
        (new_text, lo..lo + inner.len())
    } else {
        // Spaces at the edges of the selection stay outside the markers, so the
        // closing marker follows a character that is not a space.
        let trimmed = sel.trim_matches(char::is_whitespace);
        let (start, body) = if trimmed.is_empty() {
            (lo, sel)
        } else {
            let before = sel.len() - sel.trim_start_matches(char::is_whitespace).len();
            (lo + before, trimmed)
        };
        let replacement = format!("{marker}{body}{marker}");
        let (new_text, _) = replace_range(text, start, start + body.len(), &replacement);
        (new_text, start + m..start + m + body.len())
    }
}

/// Code: inline backtick for a one-line selection; fenced block for a
/// multi-line selection.
fn code(text: &str, lo: usize, hi: usize) -> (String, Range<usize>) {
    let (begin, end) = line_span(text, lo, hi);
    if slice(text, begin, end).contains('\n') {
        return fence(text, begin, end);
    }
    let inner = slice(text, lo, hi);
    let inside = inner.len() > 2 && inner.starts_with('`') && inner.ends_with('`');
    if inside || !inner.contains('`') {
        return toggle_inline(text, lo, hi, "`", false);
    }
    // The selection has backticks. A run of the same length right around it takes
    // the span off; otherwise the selection is wrapped in a longer run.
    let before = run_before(text, lo, b'`');
    if before > 0 && before == run_after(text, hi, b'`') {
        let (new_text, _) = replace_range(text, lo - before, hi + before, inner);
        return (new_text, lo - before..hi - before);
    }
    wrap_with_long_backticks(text, lo, hi, inner)
}

/// Wraps `inner` in a backtick run one longer than the longest run inside it. A
/// space goes inside the delimiters when the content starts or ends with a backtick.
fn wrap_with_long_backticks(
    text: &str,
    lo: usize,
    hi: usize,
    inner: &str,
) -> (String, Range<usize>) {
    let longest = inner
        .split(|c: char| c != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let marker = "`".repeat(longest + 1);
    let padding = if inner.starts_with('`') || inner.ends_with('`') {
        " "
    } else {
        ""
    };
    let replacement = format!("{marker}{padding}{inner}{padding}{marker}");
    let (new_text, _) = replace_range(text, lo, hi, &replacement);
    let start = lo + marker.len() + padding.len();
    (new_text, start..start + inner.len())
}

/// Wraps the lines `begin..end` in a code fence, or removes the fence if
/// it is already right before and right after the lines. The fence uses the
/// line ending of the text, so CRLF text stays CRLF.
fn fence(text: &str, begin: usize, end: usize) -> (String, Range<usize>) {
    const FENCE: &str = "```";
    let eol = text_line_ending(text);
    let body = slice(text, begin, end);
    if begin > 0 {
        let begin_before = line_start(text, begin - 1);
        if let Some(begin_after) = next_line(text, end) {
            let end_after = line_end(text, begin_after);
            if split_cr(slice(text, begin_before, begin - 1)).0 == FENCE
                && split_cr(slice(text, begin_after, end_after)).0 == FENCE
            {
                let (new_text, _) = replace_range(text, begin_before, end_after, body);
                return (new_text, begin_before..begin_before + body.len());
            }
        }
    }
    let replacement = format!("{FENCE}{eol}{body}{eol}{FENCE}");
    let (new_text, _) = replace_range(text, begin, end, &replacement);
    let inner_start = begin + FENCE.len() + eol.len();
    (new_text, inner_start..inner_start + body.len())
}

/// Level of an ATX heading (`#` to `######` followed by a space), or 0.
fn heading_level(line: &str) -> usize {
    let n = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&n) && line.as_bytes().get(n) == Some(&b' ') {
        n
    } else {
        0
    }
}

/// Removes the heading prefix `#... `, if any.
fn strip_heading(line: &str) -> &str {
    let n = heading_level(line);
    if n == 0 {
        line
    } else {
        line.get(n + 1..).unwrap_or(line)
    }
}

/// Cycles the heading level on the touched lines: none -> `#` -> `##` -> `###`
/// -> none. The level is read from the first line that can be a heading; levels
/// above 3 go back to none. Blank lines and the lines of a code fence (fence lines
/// included) keep their text, so they never become empty headings. A blank
/// line alone still gets the prefix, so the empty document can start a heading.
fn heading(text: &str, lo: usize, hi: usize) -> (String, Range<usize>) {
    let (begin, end) = line_span(text, lo, hi);
    let lines: Vec<&str> = slice(text, begin, end).split('\n').collect();
    // Whether the first selected line is inside a fence opened earlier in the text.
    let mut inside_fence = slice(text, 0, begin)
        .split('\n')
        .filter(|l| is_fence(l))
        .count()
        % 2
        == 1;
    let mut targets = Vec::with_capacity(lines.len());
    for line in &lines {
        let (content, _) = split_cr(line);
        let fence_line = is_fence(line);
        let blank = content.is_empty() && lines.len() > 1;
        targets.push(!fence_line && !inside_fence && !blank);
        if fence_line {
            inside_fence = !inside_fence;
        }
    }
    let current = lines
        .iter()
        .zip(&targets)
        .find(|(_, target)| **target)
        .map_or(0, |(line, _)| heading_level(split_cr(line).0));
    let new_level = match current {
        0 => 1,
        1 | 2 => current + 1,
        _ => 0,
    };
    let prefix = if new_level > 0 {
        let marks = "#".repeat(new_level);
        format!("{marks} ")
    } else {
        String::new()
    };
    let new_lines: Vec<String> = lines
        .iter()
        .zip(&targets)
        .map(|(line, &target)| {
            if target {
                let (content, cr) = split_cr(line);
                format!("{prefix}{}{cr}", strip_heading(content))
            } else {
                (*line).to_owned()
            }
        })
        .collect();
    replace_range(text, begin, end, &new_lines.join("\n"))
}

/// `true` if the line already starts with the style's prefix.
fn has_prefix(line: &str, style: Style) -> bool {
    match style {
        Style::Bullets => line.starts_with("- "),
        Style::Numbered => numbered_prefix_len(line) > 0,
        Style::Quote => line.starts_with("> "),
        Style::Task => line.starts_with("- [ ] ") || line.starts_with("- [x] "),
    }
}

/// Removes the style's prefix, if any.
fn remove_prefix(line: &str, style: Style) -> &str {
    match style {
        Style::Bullets => {
            let rest = line.strip_prefix("- ").unwrap_or(line);
            // A task line loses its checkbox together with its bullet.
            rest.strip_prefix("[ ] ")
                .or_else(|| rest.strip_prefix("[x] "))
                .unwrap_or(rest)
        }
        Style::Numbered => line.get(numbered_prefix_len(line)..).unwrap_or(line),
        Style::Quote => line.strip_prefix("> ").unwrap_or(line),
        Style::Task => line.get(6..).unwrap_or(line),
    }
}

/// Size of the `N. ` prefix at the start of the line, or 0 if there is none.
fn numbered_prefix_len(line: &str) -> usize {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && line.get(digits..).is_some_and(|r| r.starts_with(". ")) {
        digits + 2
    } else {
        0
    }
}

/// Removes any list marker (`- `, `* `, `+ ` or `N. `) from the start.
fn without_marker(line: &str) -> &str {
    let stripped = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "));
    match stripped {
        Some(rest) => rest,
        None => line.get(numbered_prefix_len(line)..).unwrap_or(line),
    }
}

/// Toggles the list/quote prefix on the touched lines.
///
/// If all non-empty lines already have the prefix, it is removed. Otherwise
/// it is added (swapping list markers when changing between
/// bullets and numbering). Empty lines do not receive a prefix. Numbering
/// follows the order of the lines that received a prefix.
fn list(text: &str, lo: usize, hi: usize, style: Style) -> (String, Range<usize>) {
    let (begin, end) = line_span(text, lo, hi);
    let lines: Vec<&str> = slice(text, begin, end).split('\n').collect();
    // Each line as (indentation, content, CR): the marker goes after the indentation,
    // and the CR of a CRLF line goes back at the end.
    let parts: Vec<(&str, &str, &str)> = lines
        .iter()
        .map(|line| {
            let (content, cr) = split_cr(line);
            let (indent, rest) = split_indent(content);
            (indent, rest, cr)
        })
        .collect();
    let has_content = parts.iter().any(|(_, rest, _)| !rest.is_empty());
    let remove = has_content
        && parts
            .iter()
            .filter(|(_, rest, _)| !rest.is_empty())
            .all(|(_, rest, _)| has_prefix(rest, style));
    let mut number = 0usize;
    let new_lines: Vec<String> = parts
        .iter()
        .map(|&(indent, rest, cr)| {
            // A blank line gets no marker; it keeps only its indentation and CR.
            if rest.is_empty() {
                return format!("{indent}{cr}");
            }
            let body_text = if remove {
                remove_prefix(rest, style).to_owned()
            } else {
                match style {
                    Style::Bullets => format!("- {}", without_marker(rest)),
                    Style::Numbered => {
                        number += 1;
                        format!("{number}. {}", without_marker(rest))
                    }
                    Style::Quote => format!("> {rest}"),
                    Style::Task => format!("- [ ] {}", without_marker(rest)),
                }
            };
            format!("{indent}{body_text}{cr}")
        })
        .collect();
    replace_range(text, begin, end, &new_lines.join("\n"))
}

/// Link: a one-line selection becomes `[sel](url)` with `url` selected;
/// an empty selection inserts `[label](url)` with `label` selected.
fn link(text: &str, lo: usize, hi: usize) -> (String, Range<usize>) {
    let sel = slice(text, lo, hi);
    if sel.is_empty() {
        let (new_text, _) = replace_range(text, lo, hi, "[label](url)");
        // "[" takes one byte; "label" takes the next five.
        return (new_text, lo + 1..lo + 6);
    }
    let replacement = format!("[{sel}](url)");
    let (new_text, _) = replace_range(text, lo, hi, &replacement);
    // "[" + selection + "](" places the start of "url".
    let url = lo + sel.len() + 3;
    (new_text, url..url + 3)
}

/// Inserts the block `block` as its own paragraph after the line that contains
/// `pos`; `sel` is the new selection, relative to the start of the block (empty = cursor
/// after it).
fn block_after(text: &str, pos: usize, block: &str, sel: Range<usize>) -> (String, Range<usize>) {
    // Uses the position of the `\n`, as before: CRLF line endings are not handled
    // for blocks yet.
    let end = newline_of_line(text, pos);
    // Empty line: the block takes its place; otherwise a blank line separates.
    let before = if slice(text, line_start(text, end), end).is_empty() {
        ""
    } else {
        "\n\n"
    };
    let replacement = format!("{before}{block}\n");
    let (new_text, _) = replace_range(text, end, end, &replacement);
    let base = end + before.len();
    let sel = if sel.is_empty() {
        let c = base + block.len() + 1;
        c..c
    } else {
        base + sel.start..base + sel.end
    };
    (new_text, sel)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text of the range `r` in `s`, or an error marker if invalid.
    fn excerpt(s: &str, r: &Range<usize>) -> String {
        s.get(r.clone()).unwrap_or("<invalido>").to_owned()
    }

    #[test]
    fn bold_wraps_selection() {
        let (t, r) = apply_markdown_command("ola mundo", 0..3, MarkdownCommand::Bold);
        assert_eq!(t, "**ola** mundo");
        assert_eq!(excerpt(&t, &r), "ola");
    }

    #[test]
    fn bold_removes_surrounding_markers() {
        let (t, r) = apply_markdown_command("**ola** mundo", 2..5, MarkdownCommand::Bold);
        assert_eq!(t, "ola mundo");
        assert_eq!(r, 0..3);
    }

    #[test]
    fn bold_removes_markers_inside_selection() {
        let (t, r) = apply_markdown_command("**ola** mundo", 0..7, MarkdownCommand::Bold);
        assert_eq!(t, "ola mundo");
        assert_eq!(r, 0..3);
    }

    #[test]
    fn italic_wraps_and_undoes() {
        let (t, r) = apply_markdown_command("ola", 0..3, MarkdownCommand::Italic);
        assert_eq!(t, "*ola*");
        assert_eq!(excerpt(&t, &r), "ola");
        let (t2, r2) = apply_markdown_command(&t, r, MarkdownCommand::Italic);
        assert_eq!(t2, "ola");
        assert_eq!(r2, 0..3);
    }

    #[test]
    fn italic_ignores_bold_markers() {
        // The surrounding `**` are not an italic: the command wraps instead of removing.
        let (t, _) = apply_markdown_command("**ola**", 2..5, MarkdownCommand::Italic);
        assert_eq!(t, "***ola***");
    }

    #[test]
    fn inline_code_wraps_and_undoes() {
        let (t, r) = apply_markdown_command("x = 1", 0..5, MarkdownCommand::Code);
        assert_eq!(t, "`x = 1`");
        assert_eq!(excerpt(&t, &r), "x = 1");
        let (t2, _) = apply_markdown_command(&t, r, MarkdownCommand::Code);
        assert_eq!(t2, "x = 1");
    }

    #[test]
    fn empty_selection_inserts_pair_and_undoes() {
        let (t, r) = apply_markdown_command("ab", 1..1, MarkdownCommand::Bold);
        assert_eq!(t, "a****b");
        assert_eq!(r, 3..3);
        let (t2, r2) = apply_markdown_command(&t, r, MarkdownCommand::Bold);
        assert_eq!(t2, "ab");
        assert_eq!(r2, 1..1);
    }

    #[test]
    fn multiline_code_creates_fence_and_undoes() {
        let (t, r) = apply_markdown_command("a\nb\nc", 0..3, MarkdownCommand::Code);
        assert_eq!(t, "```\na\nb\n```\nc");
        assert_eq!(excerpt(&t, &r), "a\nb");
        let (t2, r2) = apply_markdown_command(&t, r, MarkdownCommand::Code);
        assert_eq!(t2, "a\nb\nc");
        assert_eq!(r2, 0..3);
    }

    #[test]
    fn heading_cycles_levels() {
        let (t1, r1) = apply_markdown_command("titulo", 0..0, MarkdownCommand::Heading);
        assert_eq!(t1, "# titulo");
        assert_eq!(r1, 0..8);
        let (t2, r2) = apply_markdown_command(&t1, r1, MarkdownCommand::Heading);
        assert_eq!(t2, "## titulo");
        let (t3, r3) = apply_markdown_command(&t2, r2, MarkdownCommand::Heading);
        assert_eq!(t3, "### titulo");
        let (t4, _) = apply_markdown_command(&t3, r3, MarkdownCommand::Heading);
        assert_eq!(t4, "titulo");
    }

    #[test]
    fn multiline_heading_applies_same_level() {
        let (t, r) = apply_markdown_command("a\nb", 0..3, MarkdownCommand::Heading);
        assert_eq!(t, "# a\n# b");
        assert_eq!(r, 0..7);
    }

    #[test]
    fn bullet_list_toggles() {
        let (t, r) = apply_markdown_command("a\nb", 0..3, MarkdownCommand::BulletList);
        assert_eq!(t, "- a\n- b");
        assert_eq!(r, 0..7);
        let (t2, r2) = apply_markdown_command(&t, r, MarkdownCommand::BulletList);
        assert_eq!(t2, "a\nb");
        assert_eq!(r2, 0..3);
    }

    #[test]
    fn numbered_list_numbers_sequentially() {
        let (t, r) = apply_markdown_command("a\nb\nc", 0..5, MarkdownCommand::NumberedList);
        assert_eq!(t, "1. a\n2. b\n3. c");
        assert_eq!(r, 0..14);
        let (t2, _) = apply_markdown_command(&t, r, MarkdownCommand::NumberedList);
        assert_eq!(t2, "a\nb\nc");
    }

    #[test]
    fn list_swaps_marker_between_types() {
        let (t, r) = apply_markdown_command("1. a\n2. b\n3. c", 0..14, MarkdownCommand::BulletList);
        assert_eq!(t, "- a\n- b\n- c");
        let (t2, _) = apply_markdown_command(&t, r, MarkdownCommand::NumberedList);
        assert_eq!(t2, "1. a\n2. b\n3. c");
    }

    #[test]
    fn quote_toggles() {
        let (t, r) = apply_markdown_command("x", 0..1, MarkdownCommand::Quote);
        assert_eq!(t, "> x");
        assert_eq!(r, 0..3);
        let (t2, _) = apply_markdown_command(&t, r, MarkdownCommand::Quote);
        assert_eq!(t2, "x");
    }

    #[test]
    fn link_selects_url() {
        let (t, r) = apply_markdown_command("veja aqui", 5..9, MarkdownCommand::Link);
        assert_eq!(t, "veja [aqui](url)");
        assert_eq!(excerpt(&t, &r), "url");
    }

    #[test]
    fn link_empty_selection_inserts_text() {
        let (t, r) = apply_markdown_command("ab", 1..1, MarkdownCommand::Link);
        assert_eq!(t, "a[label](url)b");
        assert_eq!(excerpt(&t, &r), "label");
    }

    #[test]
    fn reversed_range_equals_forward() {
        let forward = apply_markdown_command("ola mundo", 0..3, MarkdownCommand::Bold);
        // Built from fields: clippy rejects the literal `3..0`.
        let reversed_sel = Range { start: 3, end: 0 };
        let reversed = apply_markdown_command("ola mundo", reversed_sel, MarkdownCommand::Bold);
        assert_eq!(forward, reversed);
    }

    #[test]
    fn offsets_out_of_range_and_not_on_boundary() {
        // "ação": byte 2 falls in the middle of "ç" (bytes 1..3); 100 is past the end.
        let (t, r) = apply_markdown_command("ação", 2..100, MarkdownCommand::Bold);
        assert_eq!(t, "a**ção**");
        assert_eq!(excerpt(&t, &r), "ção");

        // "日本": the range 1..2 does not fall on a boundary; it becomes a cursor at byte 0.
        let (t, r) = apply_markdown_command("日本", 1..2, MarkdownCommand::Bold);
        assert_eq!(t, "****日本");
        assert_eq!(r, 2..2);

        // An offset past the end becomes a cursor at the end of the text.
        let (t, r) = apply_markdown_command("ab", 50..60, MarkdownCommand::Italic);
        assert_eq!(t, "ab**");
        assert_eq!(r, 3..3);
    }

    #[test]
    fn empty_document_does_not_panic() {
        let (t, r) = apply_markdown_command("", 0..0, MarkdownCommand::Bold);
        assert_eq!((t.as_str(), r), ("****", 2..2));
        let (t, r) = apply_markdown_command("", 0..0, MarkdownCommand::Heading);
        assert_eq!((t.as_str(), r), ("# ", 0..2));
        let (t, r) = apply_markdown_command("", 0..0, MarkdownCommand::Link);
        assert_eq!((t.as_str(), r), ("[label](url)", 1..6));
        let (t, r) = apply_markdown_command("", 0..0, MarkdownCommand::BulletList);
        assert_eq!((t.as_str(), r), ("", 0..0));
        let (t, r) = apply_markdown_command("", 0..0, MarkdownCommand::Code);
        assert_eq!((t.as_str(), r), ("``", 1..1));
    }

    #[test]
    fn applying_twice_restores_text() {
        let comandos = [
            MarkdownCommand::Bold,
            MarkdownCommand::Italic,
            MarkdownCommand::Code,
            MarkdownCommand::Quote,
            MarkdownCommand::BulletList,
            MarkdownCommand::NumberedList,
        ];
        for cmd in comandos {
            let original = "ola mundo";
            let (t1, r1) = apply_markdown_command(original, 0..4, cmd);
            let (t2, _) = apply_markdown_command(&t1, r1, cmd);
            assert_eq!(t2, original, "command {cmd:?} did not restore the text");
        }
    }

    #[test]
    fn strikethrough_and_task_toggle() {
        let (t, r) = apply_markdown_command("ola mundo", 0..3, MarkdownCommand::Strikethrough);
        assert_eq!(t, "~~ola~~ mundo");
        assert_eq!(excerpt(&t, &r), "ola");
        let original = "comprar pão\n- lavar";
        let (t, _) = apply_markdown_command(original, 0..original.len(), MarkdownCommand::TaskList);
        assert_eq!(t, "- [ ] comprar pão\n- [ ] lavar");
        let (t, _) = apply_markdown_command(&t, 0..t.len(), MarkdownCommand::TaskList);
        assert_eq!(t, "comprar pão\nlavar");
    }

    #[test]
    fn line_and_table_enter_as_own_block() {
        let (t, r) = apply_markdown_command("Texto", 2..2, MarkdownCommand::HorizontalRule);
        assert_eq!(t, "Texto\n\n---\n");
        assert_eq!(r, t.len()..t.len());
        let (t, r) = apply_markdown_command("Texto\n\nfim", 0..0, MarkdownCommand::Table);
        assert_eq!(
            t,
            "Texto\n\n| Column | Column |\n| --- | --- |\n|  |  |\n\n\nfim"
        );
        assert_eq!(excerpt(&t, &r), "Column");
    }

    // Regression tests for the Markdown editor commands. Each case has an LF
    // and a CRLF variant.

    /// In CRLF text a blank line keeps its line ending and gets no marker.
    #[test]
    fn m1_list_crlf_blank_line_gets_no_marker() {
        let lf = "a\n\nb";
        let (t, _) = apply_markdown_command(lf, 0..lf.len(), MarkdownCommand::BulletList);
        assert_eq!(t, "- a\n\n- b");
        let crlf = "a\r\n\r\nb";
        let (t, _) = apply_markdown_command(crlf, 0..crlf.len(), MarkdownCommand::BulletList);
        assert_eq!(t, "- a\r\n\r\n- b");
        let (t, _) = apply_markdown_command(crlf, 0..crlf.len(), MarkdownCommand::Quote);
        assert_eq!(t, "> a\r\n\r\n> b");
        let (t, _) = apply_markdown_command(crlf, 0..crlf.len(), MarkdownCommand::Heading);
        assert_eq!(t, "# a\r\n\r\n# b");
    }

    /// A fence typed around CRLF lines is recognised, so the command removes it.
    #[test]
    fn m2_crlf_fence_is_removed_when_command_repeats() {
        let lf = "a\nb\nc";
        let (t, r) = apply_markdown_command(lf, 0..3, MarkdownCommand::Code);
        assert_eq!(t, "```\na\nb\n```\nc");
        let (t, _) = apply_markdown_command(&t, r, MarkdownCommand::Code);
        assert_eq!(t, "a\nb\nc");
        let crlf = "a\r\nb\r\nc";
        let (t, r) = apply_markdown_command(crlf, 0..4, MarkdownCommand::Code);
        assert_eq!(t, "```\r\na\r\nb\r\n```\r\nc");
        assert_eq!(excerpt(&t, &r), "a\r\nb");
        let (t, _) = apply_markdown_command(&t, r, MarkdownCommand::Code);
        assert_eq!(t, "a\r\nb\r\nc");
    }

    /// Spaces at the edges of the selection stay outside the markers.
    #[test]
    fn m3_bold_with_edge_spaces_stays_outside_markers() {
        let (t, r) = apply_markdown_command(" ola ", 0..5, MarkdownCommand::Bold);
        assert_eq!(t, " **ola** ");
        assert_eq!(excerpt(&t, &r), "ola");
        let (t, r) = apply_markdown_command(" ola\r\nb", 0..6, MarkdownCommand::Bold);
        assert_eq!(t, " **ola**\r\nb");
        assert_eq!(excerpt(&t, &r), "ola");
    }

    /// The list marker goes after the indentation, and a task line that loses
    /// its bullet also loses its checkbox.
    #[test]
    fn m4_indent_stays_before_marker_and_task_leaves_whole() {
        let (t, _) = apply_markdown_command("  a", 0..3, MarkdownCommand::BulletList);
        assert_eq!(t, "  - a");
        let indented = "  a\r\nb";
        let (t, _) =
            apply_markdown_command(indented, 0..indented.len(), MarkdownCommand::BulletList);
        assert_eq!(t, "  - a\r\n- b");
        let tarefa = "- [ ] a";
        let (t, _) = apply_markdown_command(tarefa, 0..tarefa.len(), MarkdownCommand::BulletList);
        assert_eq!(t, "a");
        let tarefas = "- [ ] a\r\n- [x] b";
        let (t, _) = apply_markdown_command(tarefas, 0..tarefas.len(), MarkdownCommand::BulletList);
        assert_eq!(t, "a\r\nb");
    }

    /// Blank lines and the lines of a code fence are not turned into headings.
    #[test]
    fn m5_heading_skips_blank_line_and_fence_lines() {
        let (t, _) = apply_markdown_command("a\n\nb", 0..4, MarkdownCommand::Heading);
        assert_eq!(t, "# a\n\n# b");
        let fenced = "x\n```\ny\n```\nz";
        let (t, _) = apply_markdown_command(fenced, 0..fenced.len(), MarkdownCommand::Heading);
        assert_eq!(t, "# x\n```\ny\n```\n# z");
        let fenced_crlf = "x\r\n```\r\ny\r\n```\r\nz";
        let (t, _) =
            apply_markdown_command(fenced_crlf, 0..fenced_crlf.len(), MarkdownCommand::Heading);
        assert_eq!(t, "# x\r\n```\r\ny\r\n```\r\n# z");
    }

    /// Code over text that has a backtick uses a longer backtick run, so the
    /// span is not broken; the same command takes it off again.
    #[test]
    fn m6_code_with_backtick_uses_longer_fence() {
        let (t, r) = apply_markdown_command("a`b", 0..3, MarkdownCommand::Code);
        assert_eq!(t, "``a`b``");
        assert_eq!(excerpt(&t, &r), "a`b");
        let (t, r) = apply_markdown_command("a`b\r\nc", 0..3, MarkdownCommand::Code);
        assert_eq!(t, "``a`b``\r\nc");
        assert_eq!(excerpt(&t, &r), "a`b");
        let (t, _) = apply_markdown_command(&t, r, MarkdownCommand::Code);
        assert_eq!(t, "a`b\r\nc");
    }

    /// Italic inside `***x***` removes only its own asterisk.
    #[test]
    fn m7_italic_inside_bold_undoes_only_its_asterisk() {
        let (t, r) = apply_markdown_command("***x***", 3..4, MarkdownCommand::Italic);
        assert_eq!(t, "**x**");
        assert_eq!(r, 2..3);
        let (t, _) = apply_markdown_command("***x***\r\nb", 3..4, MarkdownCommand::Italic);
        assert_eq!(t, "**x**\r\nb");
    }
}
