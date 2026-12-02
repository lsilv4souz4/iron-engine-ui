//! "Syntax highlighting" page: editors with incremental highlighting.
//!
//! Uses only the public API (`iron_engine_ui::prelude`). Nothing here ticks or
//! animates at rest: the highlight re-tokenizes only when the text changes.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{column, section, Playground, GAP_INLINE};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::syntax::Token;

pub const PAGE: Page = Page::new("syntax_highlighting",syntax_highlighting_demo,GallerySection::Components,"Documents and code","Syntax highlighting","Editors with incremental highlighting for nineteen languages and a Language::Custom tokenizer.","let editor = Md3CodeEditor::from_text(source)\n    .with_language(Language::Rust)\n    .with_title(\"main.rs\")\n    .with_height(CssValue::Dp(200.0));\nlet log = Md3CodeEditor::from_text(text)\n    .with_language(Language::Custom(Arc::new(LogHighlighter)));").with_playground(build_syntax_playground);

/// Lines with `ERROR` are invalid; lines with `WARN` use the keyword color.
struct LogHighlighter;

impl Highlighter for LogHighlighter {
    fn name(&self) -> &str {
        "Log"
    }
    fn tokenize_line(&self, line: &str, state: LineState, out: &mut Vec<Token>) -> LineState {
        if line.starts_with("ERROR") {
            out.push(Token::new(0, line.len(), TokenKind::Invalid));
        } else if line.starts_with("WARN") {
            out.push(Token::new(0, line.len(), TokenKind::Keyword));
        }
        state
    }
}

/// "Syntax highlighting" page: one editor per built-in language and a custom
/// tokenizer (`Language::Custom`).
pub fn syntax_highlighting_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Md3Text::new(tr(
        "Each editor uses the incremental highlighting of its language (Language::...).",
    )));

    let samples: [(&str, Language, &str); 9] = [
        (
            "Rust",
            Language::Rust,
            r#"use std::collections::HashMap;

/// Counts words.
fn count(text: &str) -> HashMap<&str, u32> {
    let mut map = HashMap::new();
    for word in text.split_whitespace() {
        *map.entry(word).or_insert(0) += 1;
    }
    map
}"#,
        ),
        (
            "JSON",
            Language::Json,
            r#"{
  "name": "iron-gallery",
  "version": 12,
  "active": true,
  "tags": ["ui", "text", null]
}"#,
        ),
        (
            "TOML",
            Language::Toml,
            r#"[package]
name = "iron-gallery"
version = "0.12.0"

[dependencies]
iron-layout = "0.1.0"
"#,
        ),
        (
            "Markdown",
            Language::Markdown,
            r#"# Title
Text with **bold**, *italic* and `code`.
- item one
- [link](https://m3.material.io)
> quote"#,
        ),
        (
            "TypeScript",
            Language::TypeScript,
            r#"interface User {
  name: string;
  age?: number;
}

export function greet(u: User): string {
  return `Hello, ${u.name}!`;
}"#,
        ),
        (
            "Python",
            Language::Python,
            r#"from dataclasses import dataclass

@dataclass
class Point:
    x: float = 0.0
    y: float = 0.0

def distance(a: Point, b: Point) -> float:
    return (a.x - b.x) ** 2 + (a.y - b.y) ** 2"#,
        ),
        (
            "SQL",
            Language::Sql,
            r#"SELECT customer, SUM(total) AS revenue
FROM orders
WHERE created_at >= '2026-01-01'
GROUP BY customer
ORDER BY revenue DESC
LIMIT 10;"#,
        ),
        (
            "HTML",
            Language::Html,
            r#"<!doctype html>
<section class="card">
  <h1>Hello</h1>
  <!-- comment -->
  <a href="https://m3.material.io">Material</a>
</section>"#,
        ),
        (
            "CSS",
            Language::Css,
            r#".card {
  color: var(--md-sys-color-primary);
  padding: 16px;
  border-radius: 12px;
}
.card:hover { opacity: 0.9; }"#,
        ),
    ];
    for (title, language, code) in samples {
        col.add_child(section(
            title,
            "",
            Md3CodeEditor::from_text(code)
                .with_language(language)
                .with_title(title)
                .with_height(CssValue::Dp(200.0)),
        ));
    }

    let mut more = column(GAP_INLINE);
    for (title, ident, code) in MORE_SAMPLES {
        more.add_child(
            Md3CodeEditor::from_text(code)
                .with_language(more_language(ident))
                .with_title(title)
                .with_height(CssValue::Dp(132.0)),
        );
    }
    col.add_child(section(
        tr("More languages: C, C++, C#, Java, Go, Kotlin, Swift, PHP, Bash and YAML (XML uses the HTML highlighting)."),
        "",
        more,
    ));

    col.add_child(edit_api_section());

    let log = "INFO server started\nWARN disk is 90% full\nERROR connection refused\nINFO retrying";
    col.add_child(section(
        tr("Custom language: LogHighlighter through Language::Custom. ERROR in red, WARN highlighted."),
        "",
        Md3CodeEditor::from_text(log)
            .with_language(Language::Custom(std::sync::Arc::new(LogHighlighter)))
            .with_title("Log")
            .with_height(CssValue::Dp(140.0)),
    ));
    Box::new(col)
}

/// Initial text of the editor in the "Editing API" section.
const EDIT_SAMPLE: &str = "/// Sums the items.
fn sum(items: &[u32]) -> u32 {
    let mut total = 0;
    for x in items {
        total += x; // accumulate
    }
    total
}";

/// Lines of the large document in the "Editing API" section.
pub const BIG_LINES: usize = 100_000;

/// Operations of the buttons in the "Editing API" section, all through the
/// public API of `Md3CodeEditor` (outside the undo history, like a value that
/// comes from the app).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditOp {
    /// `set_text` with the sample.
    Restore,
    /// `replace_lines(1..2, ...)`: replaces the signature with two lines.
    ReplaceSignature,
    /// `insert_lines(0, ...)`: a block comment at the top (changes the
    /// highlight state of the following lines until it closes).
    InsertComment,
    /// `remove_lines(0..1)`: deletes the first line.
    RemoveFirst,
    /// `set_line(last, ...)`: replaces the last line.
    SetLast,
    /// `set_text` with [`BIG_LINES`] lines.
    Big,
}

/// Button labels, in order.
pub const EDIT_BUTTONS: [(&str, EditOp); 6] = [
    ("set_text: sample", EditOp::Restore),
    ("replace_lines: signature", EditOp::ReplaceSignature),
    ("insert_lines: /* comment", EditOp::InsertComment),
    ("remove_lines: first line", EditOp::RemoveFirst),
    ("set_line: last line", EditOp::SetLast),
    ("set_text: 100k lines", EditOp::Big),
];

/// A document of [`BIG_LINES`] lines of Rust, with comments, strings and
/// numbers so the highlighter has work to do.
pub fn big_document() -> String {
    let mut out = String::with_capacity(BIG_LINES * 48);
    for i in 0..BIG_LINES {
        match i % 4 {
            0 => out.push_str(&format!("// block {}\n", i / 4)),
            1 => out.push_str(&format!("fn f{i}(x: u32) -> u32 {{\n")),
            2 => out.push_str(&format!("    x + {i} // \"text {i}\"\n")),
            _ => out.push_str("}\n"),
        }
    }
    out.pop();
    out
}

/// Applies `op` to the editor.
pub fn apply_edit(editor: &mut Md3CodeEditor, op: EditOp) {
    match op {
        EditOp::Restore => editor.set_text(EDIT_SAMPLE),
        EditOp::ReplaceSignature => editor.replace_lines(
            1..2,
            ["#[inline]", "fn sum(items: &[u32]) -> u32 { // replaced"],
        ),
        EditOp::InsertComment => editor.insert_lines(0, ["/* open comment", "still inside */"]),
        EditOp::RemoveFirst => editor.remove_lines(0..1),
        EditOp::SetLast => {
            let last = editor.lines().len().saturating_sub(1);
            editor.set_line(last, "} // end: \"ok\" 42");
        }
        EditOp::Big => editor.set_text(&big_document()),
    }
}

/// Section with the editor and the buttons of the editing API.
fn edit_api_section() -> FlexContainer {
    // The click writes the request into a signal the observer declares as a
    // layout input (applied once per click; a `Cell` polled on every layout
    // kept the page from resting).
    let request = Signal::new(None::<EditOp>);
    let mut buttons = crate::demos::common::wrap_row(8.0);
    for (label, op) in EDIT_BUTTONS {
        buttons.add_child(
            Md3Button::new(tr(label), ButtonVariant::Tonal)
                .with_on_click(move || request.set(Some(op))),
        );
    }
    let status = Md3Text::new("");
    let editor = StateObserver::for_text(
        Md3CodeEditor::from_text(EDIT_SAMPLE)
            .with_language(Language::Rust)
            .with_title("editing.rs")
            .with_height(CssValue::Dp(240.0)),
        &status,
        |e| {
            let undo = e.can_undo();
            if is_pt() {
                format!(
                    "{} linhas · revisão {} · {} linhas tokenizadas até agora{}",
                    e.lines().len(),
                    e.revision(),
                    e.tokenized_lines(),
                    if undo {
                        " · Ctrl+Z desfaz a digitação"
                    } else {
                        ""
                    }
                )
            } else {
                format!(
                    "{} lines · revision {} · {} lines tokenized so far{}",
                    e.lines().len(),
                    e.revision(),
                    e.tokenized_lines(),
                    if undo { " · Ctrl+Z undoes typing" } else { "" }
                )
            }
        },
    )
    .with_layout_input(
        move || request.get(),
        |e: &mut Md3CodeEditor, op| {
            if let Some(op) = op {
                apply_edit(e, op);
            }
        },
    );
    let mut body = column(GAP_INLINE);
    body.add_child(buttons);
    body.add_child(editor);
    body.add_child(status);
    section(
        tr("Editing API: set_text, replace_lines, insert_lines, remove_lines and set_line. Only the replaced range is copied and re-highlighted; with 100 thousand lines, type to feel the response."),
        "",
        body,
    )
}

/// Short snippets of the C family, shell and YAML languages.
const MORE_SAMPLES: [(&str, &str, &str); 10] = [
    (
        "C",
        "C",
        "#include <stdio.h>
int main(void) {
    printf(\"hi\n\");
    return 0;
}",
    ),
    (
        "C++",
        "Cpp",
        "#include <vector>
template <typename T>
auto sum(const std::vector<T>& v) -> T;",
    ),
    (
        "C#",
        "CSharp",
        "public record Person(string Name);
var p = new Person(\"Ana\"); // C#",
    ),
    (
        "Java",
        "Java",
        "@Override
public final String toString() {
    return \"hi\";
}",
    ),
    (
        "Go",
        "Go",
        "func sum(a, b int) (int, error) {
    return a + b, nil
}",
    ),
    (
        "Kotlin",
        "Kotlin",
        "data class Point(val x: Int, val y: Int)
fun main() = println(Point(1, 2))",
    ),
    (
        "Swift",
        "Swift",
        "struct Task {
    let title: String
    var done = false
}",
    ),
    (
        "PHP",
        "Php",
        "function total(array $items): float {
    return array_sum($items);
}",
    ),
    (
        "Bash",
        "Bash",
        "for f in *.md; do
  echo \"$f\" # list
done",
    ),
    (
        "YAML",
        "Yaml",
        "app:
  name: Iron # comment
  port: 8080
  debug: true",
    ),
];

fn more_language(ident: &str) -> Language {
    match ident {
        "C" => Language::C,
        "Cpp" => Language::Cpp,
        "CSharp" => Language::CSharp,
        "Java" => Language::Java,
        "Go" => Language::Go,
        "Kotlin" => Language::Kotlin,
        "Swift" => Language::Swift,
        "Php" => Language::Php,
        "Bash" => Language::Bash,
        _ => Language::Yaml,
    }
}

/// Language labels of the playground, in the selector order.
const PLAY_LABELS: [&str; 19] = [
    "Rust",
    "JSON",
    "TOML",
    "Markdown",
    "TypeScript",
    "Python",
    "SQL",
    "HTML",
    "CSS",
    "C",
    "C++",
    "C#",
    "Java",
    "Go",
    "Kotlin",
    "Swift",
    "PHP",
    "Bash",
    "YAML",
];

/// Label, variant name, language and short snippet for a selector index.
fn play_sample(index: usize) -> (&'static str, &'static str, Language, &'static str) {
    match index {
        1 => (
            "JSON",
            "Json",
            Language::Json,
            "{\n  \"active\": true,\n  \"tags\": [\"ui\"]\n}",
        ),
        2 => (
            "TOML",
            "Toml",
            Language::Toml,
            "[package]\nname = \"demo\"\nversion = \"1.0.0\"",
        ),
        3 => (
            "Markdown",
            "Markdown",
            Language::Markdown,
            "# Title\nText with **bold**.\n- item",
        ),
        4 => (
            "TypeScript",
            "TypeScript",
            Language::TypeScript,
            "const greeting: string = `hi, ${name}`;",
        ),
        5 => (
            "Python",
            "Python",
            Language::Python,
            "def add(a, b):\n    return a + b",
        ),
        6 => (
            "SQL",
            "Sql",
            Language::Sql,
            "SELECT name FROM customers LIMIT 10;",
        ),
        7 => (
            "HTML",
            "Html",
            Language::Html,
            "<section class=\"card\">hi</section>",
        ),
        8 => ("CSS", "Css", Language::Css, ".card {\n  padding: 16px;\n}"),
        9..=18 => match MORE_SAMPLES.get(index - 9) {
            Some(&(title, ident, code)) => (title, ident, more_language(ident), code),
            None => play_sample(0),
        },
        _ => (
            "Rust",
            "Rust",
            Language::Rust,
            "fn main() {\n    println!(\"hi\");\n}",
        ),
    }
}

/// Highlight playground: built-in language and read-only mode.
pub fn build_syntax_playground() -> Box<dyn Widget> {
    let language = Signal::new(0usize);
    let readonly = Signal::new(false);
    let numbers = Signal::new(true);
    let key = move || {
        (
            language.try_get().unwrap_or(0),
            readonly.try_get().unwrap_or(false),
            numbers.try_get().unwrap_or(true),
        )
    };
    Playground::new(key, |&(index, readonly, numbers)| {
        let (title, _, language, code) = play_sample(index);
        Box::new(
            Md3CodeEditor::from_text(code)
                .with_language(language)
                .with_title(title)
                .with_readonly(readonly)
                .with_line_numbers(numbers)
                .with_height(CssValue::Dp(200.0)),
        )
    })
    .select(tr("Language"), &PLAY_LABELS, language)
    .switch(tr("Read-only"), readonly)
    .switch(tr("Line numbers"), numbers)
    .code(move || {
        let (index, readonly, numbers) = key();
        let (title, ident, _, _) = play_sample(index);
        format!(
            "let editor = Md3CodeEditor::from_text(source)\n    .with_language(Language::{ident})\n    .with_title(\"{title}\")\n    .with_readonly({readonly})\n    .with_line_numbers({numbers});"
        )
    })
    .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    /// Text and color of each piece drawn by the editor.
    fn painted(editor: Md3CodeEditor) -> Vec<(String, [u32; 4], i32, i32)> {
        let mut root: Box<dyn Widget> = Box::new(editor);
        let mut frame = Frame::default();
        frame.draw(&mut root);
        frame
            .text
            .iter()
            .map(|t| {
                (
                    t.text.to_string(),
                    t.color.map(f32::to_bits),
                    t.x.round() as i32,
                    t.baseline_y.round() as i32,
                )
            })
            .collect()
    }

    fn fresh(text: &str) -> Md3CodeEditor {
        Md3CodeEditor::from_text(text)
            .with_language(Language::Rust)
            .with_title("editing.rs")
            .with_height(CssValue::Dp(240.0))
    }

    /// After each button (in sequence, on the same already painted editor),
    /// the drawn highlight equals that of a new editor with the same text.
    #[test]
    fn edit_buttons_keep_the_highlight_equal_to_a_fresh_editor() {
        let mut editor = fresh(EDIT_SAMPLE);
        let mut root: Box<dyn Widget> = Box::new(fresh(EDIT_SAMPLE));
        Frame::default().draw(&mut root);
        for (label, op) in EDIT_BUTTONS
            .into_iter()
            .chain([("again: comment", EditOp::InsertComment)])
        {
            if let Some(e) = root.as_any_mut().downcast_mut::<Md3CodeEditor>() {
                apply_edit(e, op);
                apply_edit(&mut editor, op);
            }
            let mut frame = Frame::default();
            frame.draw(&mut root);
            let incremental: Vec<_> = frame
                .text
                .iter()
                .map(|t| {
                    (
                        t.text.to_string(),
                        t.color.map(f32::to_bits),
                        t.x.round() as i32,
                        t.baseline_y.round() as i32,
                    )
                })
                .collect();
            let text = editor.text();
            assert_eq!(incremental, painted(fresh(&text)), "after {label}");
        }
        assert_eq!(editor.lines().len(), BIG_LINES + 2);
    }

    #[test]
    fn edit_ops_change_only_what_they_say() {
        let mut e = fresh(EDIT_SAMPLE);
        apply_edit(&mut e, EditOp::InsertComment);
        assert_eq!(e.lines()[0], "/* open comment");
        apply_edit(&mut e, EditOp::RemoveFirst);
        assert_eq!(e.lines()[0], "still inside */");
        apply_edit(&mut e, EditOp::Restore);
        assert_eq!(e.text(), EDIT_SAMPLE);
        apply_edit(&mut e, EditOp::ReplaceSignature);
        assert_eq!(e.lines()[1], "#[inline]");
        assert_eq!(e.lines().len(), EDIT_SAMPLE.lines().count() + 1);
        apply_edit(&mut e, EditOp::SetLast);
        assert_eq!(
            e.lines().last().map(String::as_str),
            Some("} // end: \"ok\" 42")
        );
        apply_edit(&mut e, EditOp::Big);
        assert_eq!(e.lines().len(), BIG_LINES);
    }

    #[test]
    fn syntax_playground_builds_and_lays_out() {
        let mut root = build_syntax_playground();
        let mut frame = Frame::default();
        frame.draw(&mut root);
        assert!(frame.text.iter().any(|t| t.text == "Properties"));
    }

    /// An edit button leaves its request in a signal the observer
    /// declares as a layout input: the section rests, each click edits once
    /// (the same request twice edits twice) on the next frame, and it rests
    /// again. Before, a `Cell` polled on every layout kept the page busy.
    #[test]
    fn edit_requests_apply_once_per_click_and_the_section_rests() {
        use crate::demos::common::test_frame::{button_id, RestHost};
        let mut host = RestHost::new(edit_api_section());
        host.assert_rests("edit section");
        let lines = |host: &RestHost| {
            host.host.root_widget().and_then(|root| {
                fn editor(w: &dyn Widget) -> Option<usize> {
                    if let Some(o) = w.downcast_ref::<StateObserver<Md3CodeEditor>>() {
                        return Some(o.inner().lines().len());
                    }
                    w.children().iter().find_map(|c| editor(c.as_ref()))
                }
                editor(root)
            })
        };
        let start = lines(&host).unwrap_or(0);
        let button = host
            .host
            .root_widget()
            .and_then(|root| button_id(root, "remove_lines: first line"));
        for removed in 1..=2 {
            host.click(button);
            host.frames(1);
            assert_eq!(
                lines(&host),
                Some(start - removed),
                "click {removed} edited once on the next frame"
            );
        }
        host.assert_rests("edit section after the clicks");
    }
}
