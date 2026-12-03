//! The document components expose the content policy as a property.
//! Safe by default; what the app frees shows; a change reads the document
//! again once and nothing at rest; the document editor gives embedded HTML back.

use crate::document::Md3DocumentEditor;
use crate::rich_text::{
    ContentPolicy, HtmlMode, Md3Markdown, Md3MarkdownEditor, Md3RichText, RichText,
};
use iron_engine_core::core::dirty::{marks, Dirty};
use iron_engine_core::core::widget::Widget;

const HOSTILE: &str = "Intro <script>alert(1)</script> end.\n\n\
<div onclick=\"steal()\">inside <b>strong</b></div>\n\n\
[click](javascript:alert(1)) and [safe](https://example.com).\n";

fn text_of(doc: &RichText) -> String {
    doc.plain_text()
}

fn link_targets(doc: &RichText) -> Vec<String> {
    doc.links().into_iter().map(|l| l.2).collect()
}

fn clear(w: &dyn Widget) {
    if let Some(f) = w.dirty_flags() {
        f.clear(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }
}

fn dirty(w: &dyn Widget) -> bool {
    w.dirty_flags()
        .is_some_and(|f| f.is_dirty(Dirty::LAYOUT) || f.is_dirty(Dirty::PAINT))
}

// ------------------------------------------------------------ Md3Markdown

#[test]
fn viewer_default_hides_script_and_javascript_links() {
    let w = Md3Markdown::new(HOSTILE);
    let text = text_of(w.content());
    assert!(!text.contains("alert(1)"), "script content shown: {text}");
    assert!(!text.contains("<script"), "{text}");
    assert!(
        !text.contains("onclick") && !text.contains("steal"),
        "{text}"
    );
    assert!(text.contains("inside") && text.contains("strong"), "{text}");
    assert_eq!(
        link_targets(w.content()),
        ["https://example.com"],
        "javascript: is not a link"
    );
    assert_eq!(*w.content_policy(), ContentPolicy::default());
}

#[test]
fn viewer_shows_what_the_app_frees() {
    let freed = ContentPolicy::default().allow_link_scheme("javascript");
    let w = Md3Markdown::new(HOSTILE).with_content_policy(freed);
    assert_eq!(
        link_targets(w.content()),
        ["javascript:alert(1)", "https://example.com"]
    );
    // HTML as text: the tags show as source text.
    let text_mode = ContentPolicy::default().with_html_mode(HtmlMode::Text);
    let w = Md3Markdown::new("a <b>b</b>").with_content_policy(text_mode);
    assert!(
        text_of(w.content()).contains("<b>"),
        "{}",
        text_of(w.content())
    );
    // Extended autolink: off by default, on by the same property.
    let md = "see www.example.com/a now";
    assert!(link_targets(Md3Markdown::new(md).content()).is_empty());
    let on = ContentPolicy::default().with_extended_autolink(true);
    assert_eq!(
        link_targets(Md3Markdown::new(md).with_content_policy(on).content()),
        ["http://www.example.com/a"]
    );
}

#[test]
fn viewer_policy_change_reads_again_once_and_nothing_at_rest() {
    let mut w = Md3Markdown::new(HOSTILE);
    assert!(link_targets(w.content()).len() == 1);
    clear(&w);
    // Same policy: nothing is read, nothing is marked.
    let before = marks();
    w.set_content_policy(ContentPolicy::default());
    assert_eq!(marks(), before, "same policy marked something");
    assert!(!dirty(&w));
    // A new policy: read again, marked.
    w.set_content_policy(ContentPolicy::default().allow_link_scheme("javascript"));
    assert_eq!(link_targets(w.content()).len(), 2);
    assert!(dirty(&w), "a new policy must mark the widget");
    // The same new policy again: at rest.
    clear(&w);
    let before = marks();
    w.set_content_policy(ContentPolicy::default().allow_link_scheme("javascript"));
    assert_eq!(marks(), before, "same policy marked something");
    assert!(!dirty(&w));
    // A policy that changes nothing visible marks nothing either.
    let before = marks();
    w.set_content_policy(
        ContentPolicy::default()
            .allow_link_scheme("javascript")
            .allow_link_scheme("gopher"),
    );
    assert_eq!(marks(), before, "an invisible change marked something");
}

// ------------------------------------------------------ Md3MarkdownEditor

#[test]
fn markdown_editor_policy_goes_to_the_preview_and_keeps_the_source() -> Result<(), String> {
    let mut ed = Md3MarkdownEditor::new(HOSTILE);
    let preview = ed.preview().ok_or("preview")?;
    assert_eq!(link_targets(preview.content()), ["https://example.com"]);
    ed.set_content_policy(ContentPolicy::default().allow_link_scheme("javascript"));
    let preview = ed.preview().ok_or("preview")?;
    assert_eq!(link_targets(preview.content()).len(), 2);
    assert_eq!(ed.text(), HOSTILE, "the source is never changed");
    let ed = Md3MarkdownEditor::new(HOSTILE)
        .with_content_policy(ContentPolicy::default().with_extended_autolink(true));
    assert_eq!(
        ed.content_policy().map(|p| p.extended_autolink()),
        Some(true)
    );
    Ok(())
}

// ------------------------------------------------------------ Md3RichText

#[test]
fn rich_text_from_html_follows_the_policy_once() {
    let html = "<p><a href=\"javascript:alert(1)\">x</a> <a href=\"https://e.com\">y</a></p>";
    let mut w = Md3RichText::from_html(html);
    assert_eq!(link_targets(w.content()), ["https://e.com"]);
    clear(&w);
    let before = marks();
    w.set_content_policy(ContentPolicy::default());
    assert_eq!(marks(), before);
    w.set_content_policy(ContentPolicy::default().allow_link_scheme("javascript"));
    assert_eq!(link_targets(w.content()).len(), 2);
    assert_eq!(marks() - before, 1, "one mark for one change");
    assert!(dirty(&w));
    // Back to the default: read again from the HTML kept, not from the first read.
    w.set_content_policy(ContentPolicy::default());
    assert_eq!(link_targets(w.content()), ["https://e.com"]);
}

#[test]
fn rich_text_with_app_content_ignores_the_policy_for_that_content() {
    let doc = RichText::from_html("<p><a href=\"https://e.com\">y</a></p>");
    let mut w = Md3RichText::new(doc.clone());
    w.set_content_policy(ContentPolicy::default().allow_link_scheme("javascript"));
    assert_eq!(*w.content(), doc, "nothing to read again");
}

// ------------------------------------------------------ Md3DocumentEditor

/// Markdown with embedded HTML that the default policy allows and that it
/// does not allow: all of it must come back as it went in.
const WITH_HTML: &[&str] = &[
    "# Title\n\n<div class=\"x\">\nallowed block\n</div>\n\nafter\n",
    "text <sub>2</sub> and <b>bold</b> inline\n",
    "<script>alert(1)</script>\n\nnot allowed above\n",
    "<iframe src=\"https://e.com\"></iframe>\n\ntext\n",
    "a <span onclick=\"x()\">b</span> c\n",
    "<!-- a comment\nin two lines -->\n\ntext\n",
    "<details>\n<summary>s</summary>\n\nbody\n\n</details>\n",
    "for <img src=\"https://e.com/a.png\" onerror=\"x()\"> end\n",
    "> quote\n>\n> <div>in a quote</div>\n",
    "- item <u>u</u>\n- <kbd>k</kbd>\n",
];

#[test]
fn editor_gives_embedded_html_back_unchanged() {
    for md in WITH_HTML {
        let e = Md3DocumentEditor::from_markdown(md);
        assert_eq!(e.to_markdown(), *md, "default policy");
        // Whatever the policy says about HTML, the source comes back.
        for mode in [HtmlMode::Text, HtmlMode::Sanitized, HtmlMode::Raw] {
            let policy = ContentPolicy::default().with_html_mode(mode);
            let e = Md3DocumentEditor::from_markdown(md).with_content_policy(policy);
            assert_eq!(e.to_markdown(), *md, "{mode:?}");
        }
    }
}

#[test]
fn editor_html_survives_an_edit_elsewhere() {
    let md = "intro\n\n<div>\nblock\n</div>\n\nend <sub>x</sub>\n";
    let mut e = Md3DocumentEditor::from_markdown(md);
    e.set_selection(
        crate::rich_text::RichPos::new(0, 5),
        crate::rich_text::RichPos::new(0, 5),
    );
    e.insert_text("!");
    assert_eq!(
        e.to_markdown(),
        "intro!\n\n<div>\nblock\n</div>\n\nend <sub>x</sub>\n"
    );
}

#[test]
fn editor_policy_reads_again_only_while_unedited() {
    let md = "[a](javascript:x) www.example.com\n";
    let mut e = Md3DocumentEditor::from_markdown(md);
    assert!(link_targets(&e.to_rich_text()).is_empty());
    clear(&e);
    let before = marks();
    e.set_content_policy(ContentPolicy::default());
    assert_eq!(marks(), before, "same policy: nothing at rest");
    e.set_content_policy(
        ContentPolicy::default()
            .allow_link_scheme("javascript")
            .with_extended_autolink(true),
    );
    assert_eq!(
        link_targets(&e.to_rich_text()),
        ["javascript:x", "http://www.example.com"]
    );
    assert!(dirty(&e));
    // After an edit the user's work is kept: the policy is stored, not applied.
    e.set_selection(
        crate::rich_text::RichPos::new(0, 0),
        crate::rich_text::RichPos::new(0, 0),
    );
    e.insert_text("Z");
    let edited = e.to_rich_text();
    e.set_content_policy(ContentPolicy::default());
    assert_eq!(e.to_rich_text(), edited);
    assert_eq!(*e.content_policy(), ContentPolicy::default());
}

#[test]
fn editor_html_import_uses_the_policy_link_rule() {
    let html = "<p><a href=\"javascript:x\">a</a></p>";
    let mut e = Md3DocumentEditor::from_html(html);
    assert!(link_targets(&e.to_rich_text()).is_empty());
    e.set_content_policy(ContentPolicy::default().allow_link_scheme("javascript"));
    assert_eq!(link_targets(&e.to_rich_text()), ["javascript:x"]);
}
