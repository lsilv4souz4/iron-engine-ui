//! "Markdown" page: editor with preview, viewer and generated HTML.
//!
//! Uses only the public API (`iron_engine_ui::prelude`). The Markdown is
//! parsed again only when the text changes.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{section, Playground};
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("markdown",markdown_demo,GallerySection::Components,"Documents and code","Markdown","CommonMark parser with GFM tables, strikethrough and task lists, with a viewer and a live editor.","let editor = Md3MarkdownEditor::new(text)\n    .with_height(420.0);\nlet viewer = Md3Markdown::new(md)\n    .with_image_resolver(resolver)
    .with_code_copy(true);").with_playground(build_markdown_playground);

/// Sample document for the Markdown editor.
const SAMPLE: &str = r##"# Iron Engine guide

This text shows **bold**, *italic*, ~~strikethrough~~ and `inline code`.

## Code

```rust
fn greet(name: &str) -> String {
    format!("Hello, {name}!")
}
```

```json
{
  "library": "iron-engine-ui",
  "version": 12
}
```

> A block quote
> with two lines.

Nested list:

- First item
  - Subitem with detail
  - Another subitem
- Second item

Numbered list:

1. Write the Markdown
2. See the preview
3. Adjust the layout

Tasks:

- [x] CommonMark parser
- [ ] Review the table

See the [Material guide](https://m3.material.io) or <https://commonmark.org>.

| Feature | Status | Version |
|:--------|:------:|--------:|
| Tables  | done   | 12      |
| Tasks   | done   | 12      |

---

![Gradient](gradient)
"##;

/// Text of a short, read-only README.
const README: &str = r##"# Iron Engine UI

A **Material Design 3** component library for desktop apps.

- Its own rendering, with no embedded browser
- Syntax highlighting and rich text

Documentation: [Material 3](https://m3.material.io).
"##;

/// Code blocks for the header with the language and the copy button.
const CODE: &str = r##"```rust
fn main() {
    println!("Hello!");
}
```

```
cargo run -p iron-gallery
```
"##;

/// The five GitHub alerts (`> [!NOTE]` etc.).
const ALERTS: &str = r##"> [!NOTE]
> Useful information, even for those who only skim.

> [!TIP]
> Advice to do better or faster.

> [!IMPORTANT]
> Something essential for the reader to reach the goal.

> [!WARNING]
> Needs immediate attention to avoid problems.

> [!CAUTION]
> Warns about risks or consequences of an action.
"##;

/// Resolves `gradient` to a 160x80 gradient generated in code; other sources
/// have no image.
fn gradient(src: &str) -> Option<ImageSource> {
    if src != "gradient" {
        return None;
    }
    let (w, h) = (160u32, 80u32);
    let mut bytes: Vec<u8> = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let r = (x * 255 / (w - 1)) as u8;
            let g = (y * 255 / (h - 1)) as u8;
            bytes.extend_from_slice(&[r, g, 160, 255]);
        }
    }
    Some(ImageSource::rgba(w, h, bytes))
}

/// "Markdown" page: editor with a live preview, read-only viewer and HTML
/// generated from Markdown.
pub fn markdown_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Md3Text::new(
        tr("CommonMark parser with GFM tables, strikethrough and task lists. The editor shows the live preview."),
    ));

    col.add_child(section(
        tr("Editor"),
        "",
        Md3MarkdownEditor::new(SAMPLE)
            .with_height(420.0)
            .with_image_resolver(gradient),
    ));

    col.add_child(section(
        tr("Read-only viewer"),
        "",
        Md3Markdown::new(README)
            .with_image_resolver(gradient)
            .with_on_link(|href| println!("link: {href}")),
    ));

    col.add_child(section(
        tr("Code blocks with a header"),
        tr("With with_code_copy(true), each code block shows the fence language (when there is one) and a Copy code button: keyboard focus, accessible name and a 48 dp target. On copy, the screen reader announces Code copied and the icon turns into a check mark."),
        Md3Markdown::new(CODE).with_code_copy(true),
    ));

    col.add_child(section(
        tr("GitHub alerts"),
        tr("`> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]` and `[!CAUTION]` (the marker is case-insensitive) become a box with a colored border, an icon and a title in the interface language. The colors come only from theme roles and the screen reader announces the alert type."),
        Md3Markdown::new(ALERTS),
    ));

    col.add_child(section(
        tr("HTML generated with markdown_to_html"),
        "",
        Md3Text::new(markdown_to_html(
            "**hi** _world_\n\n> [!NOTE]\n> Alert in HTML.",
        ))
        .with_selectable(true),
    ));
    Box::new(col)
}

/// Markdown playground: editor with preview or viewer, and the editor height.
pub fn build_markdown_playground() -> Box<dyn Widget> {
    let component = Signal::new(0usize);
    let height = Signal::new(420.0f32);
    let key = move || {
        (
            component.try_get().unwrap_or(0),
            height.try_get().unwrap_or(420.0),
        )
    };
    Playground::new(key, |&(index, height)| {
        let widget: Box<dyn Widget> = if index == 1 {
            Box::new(Md3Markdown::new(README).with_image_resolver(gradient))
        } else {
            Box::new(
                Md3MarkdownEditor::new(SAMPLE)
                    .with_height(height)
                    .with_image_resolver(gradient),
            )
        };
        widget
    })
    .select(tr("Component"), &[tr("Editor"), tr("Viewer")], component)
    .slider(tr("Editor height (dp)"), 200.0, 600.0, height)
    .code(move || {
        let (index, height) = key();
        if index == 1 {
            "let viewer = Md3Markdown::new(md)\n    .with_image_resolver(resolver);".to_string()
        } else {
            format!("let editor = Md3MarkdownEditor::new(text)\n    .with_height({height:.0});")
        }
    })
    .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;
    use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;

    #[test]
    fn markdown_playground_builds_and_lays_out() {
        let mut root = build_markdown_playground();
        let mut frame = Frame::default();
        frame.draw(&mut root);
        assert!(frame.text.iter().any(|t| t.text == "Properties"));
    }

    /// The page shows the five GitHub alerts with a localized title and the
    /// type on the accessibility node; the generated HTML has the GitHub
    /// class; the page is idle at rest. The titles come from the library,
    /// whose default locale is pt-BR.
    #[test]
    fn markdown_page_shows_the_five_github_alerts() {
        use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibilityTree};
        use iron_engine_ui::core::widget::RenderOutput;
        use iron_engine_ui::layout::LayoutEngine;
        use std::collections::HashMap;
        let mut root = markdown_demo();
        let (mut text, mut boxes) = (Vec::new(), HashMap::new());
        render_widget_tree(
            &mut root,
            &mut LayoutEngine::new(),
            &CssContext::new(1280.0, 4000.0),
            &ThemeManager::default(),
            1280.0,
            4000.0,
            &mut RenderOutput::new(
                &mut Vec::new(),
                &mut text,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut boxes,
            ),
        );
        let tree = AccessibilityTree::build_from_tree(root.as_ref(), &boxes);
        for title in ["Note", "Tip", "Important", "Warning", "Caution"] {
            assert!(text.iter().any(|t| t.text == title), "title {title}");
            assert!(
                tree.nodes.values().any(
                    |n| n.role == AccessibilityRole::Group && n.label.as_deref() == Some(title)
                ),
                "group {title}"
            );
        }
        assert!(markdown_to_html(ALERTS).contains("markdown-alert-caution"));
        assert!((0..20).any(|_| !root.tick(1.0)), "the page settles");
        assert!(!root.tick(1.0), "idle at rest");
    }

    /// The code blocks example has the language label and "Copy code"
    /// buttons (library text, default locale en-US) that copy through the
    /// widget clipboard and announce the confirmation; idle afterwards.
    #[test]
    fn code_blocks_example_copies_with_confirmation() -> Result<(), String> {
        use crate::demos::common::test_frame::{find_id, Frame};
        use iron_engine_ui::core::accessibility::take_announcements;
        use iron_engine_ui::js::events::DomEvent;
        use iron_engine_ui::services::{
            install_widget_clipboard, widget_clipboard, ClipboardService,
        };
        use iron_engine_ui::widgets::Md3IconButton;
        let mut root: Box<dyn Widget> = Box::new(Md3Markdown::new(CODE).with_code_copy(true));
        let mut frame = Frame::default();
        frame.draw(&mut root);
        assert!(
            frame.text.iter().any(|t| t.text == "rust"),
            "language label"
        );
        let id =
            find_id::<Md3IconButton>(root.as_ref(), |b| b.accessible_name == "Copy code 1 of 2")
                .ok_or("Copy code button")?;
        install_widget_clipboard(ClipboardService::new_isolated());
        let _ = take_announcements();
        let r = frame.boxes.get(&id).copied().ok_or("button box")?;
        assert!(r.width >= 48.0 && r.height >= 48.0, "48 dp target");
        let (x, y) = (r.x + r.width * 0.5, r.y + r.height * 0.5);
        root.dispatch_event_to_target(id, &DomEvent::pointer_down(x, y, 0), r);
        root.dispatch_event_to_target(id, &DomEvent::pointer_up(x, y, 0), r);
        root.dispatch_event_to_target(id, &DomEvent::click(x, y), r);
        assert_eq!(
            widget_clipboard().get_text().ok().as_deref(),
            Some(
                "fn main() {
    println!(\"Hello!\");
}"
            )
        );
        assert!(take_announcements().iter().any(|a| a.text == "Code copied"));
        assert!((0..20).any(|_| !root.tick(1.0)), "settles");
        assert!(!root.tick(1.0), "idle at rest");
        Ok(())
    }
}
