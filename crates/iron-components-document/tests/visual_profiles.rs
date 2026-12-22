//! The visual profiles on the document family: each widget takes its sizes
//! from the theme, follows a change of profile on a mounted instance and
//! paints the first picture again when the built-in profile comes back.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components_document::chat::{
    AttachmentInfo, ChatAuthor, ChatMessage, ChatTimestamp, Md3Attachment, Md3ChatMarker,
    Md3ChatMessage, Md3MessageList,
};
use iron_components_document::diff_view::Md3DiffView;
use iron_components_document::document::Md3DocumentEditor;
use iron_components_document::rich_text::Md3Markdown;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use md3_design::motion::CalendarDate;
use md3_design::{DesignConfig, ProfileKind};
use state_contract::Stage;

fn theme_of(kind: ProfileKind) -> ThemeManager {
    let profile = kind.profile().expect("a factory profile");
    ThemeManager::from_config(DesignConfig::default().with_profile(&profile)).expect("valid")
}

type Make = fn() -> Box<dyn Widget>;

fn message(id: &str, name: &str, text: &str) -> ChatMessage {
    ChatMessage::text(
        id,
        ChatAuthor::new(name, name),
        ChatTimestamp::new(CalendarDate::new(2026, 11, 4), 14, 5),
        text,
    )
}

const MARKDOWN: &str = "# Title\n\nA paragraph.\n\n- first\n- second\n\n```rust\nlet x = 1;\n```\n\n> [!NOTE]\n> Mind the gap.\n";

const ALL: [(&str, Make); 8] = [
    ("chat message", || {
        // The second message of a run keeps the avatar spacer.
        Box::new(Md3ChatMessage::new(message("m1", "Ana", "Hello there")))
    }),
    ("attachment", || {
        Box::new(Md3Attachment::new(
            AttachmentInfo::new("a1", "report.pdf").with_size(2048),
        ))
    }),
    ("typing marker", || {
        Box::new(Md3ChatMarker::typing("Ana".to_owned()))
    }),
    ("message list", || {
        Box::new(Md3MessageList::new(vec![
            message("m1", "Ana", "First"),
            message("m2", "Ana", "Second"),
            message("m3", "Bo", "Third"),
        ]))
    }),
    ("diff view", || {
        Box::new(Md3DiffView::from_texts(
            "one\ntwo\nthree\nfour\n".to_owned(),
            "one\n2\nthree\nfour\nfive\n".to_owned(),
        ))
    }),
    ("markdown", || {
        Box::new(Md3Markdown::new(MARKDOWN).with_code_copy(true))
    }),
    ("markdown without copy", || {
        Box::new(Md3Markdown::new(MARKDOWN))
    }),
    ("document with find bar", || {
        let mut editor = Md3DocumentEditor::from_markdown(MARKDOWN);
        editor.open_find(true);
        Box::new(editor)
    }),
];

/// Box and primitives of `make()` laid out for the first time with `theme`.
fn fresh(
    make: Make,
    theme: &ThemeManager,
) -> (
    iron_engine_core::layout::engine::LayoutRect,
    Vec<iron_engine_core::scene::instance::GpuPrimitiveInstance>,
) {
    let stage = Stage::boxed(make(), theme);
    (stage.rect, stage.paint_all(theme))
}

#[test]
fn a_mounted_widget_follows_the_profile_and_comes_back() {
    let first = theme_of(ProfileKind::Md3Default);
    for (name, make) in ALL {
        let stage = Stage::boxed(make(), &first);
        let (rect, picture) = (stage.rect, stage.paint_all(&first));
        let mut root = stage.root;
        for kind in [
            ProfileKind::Md3Glass,
            ProfileKind::Md3Crisp,
            ProfileKind::Md3Minimal,
        ] {
            let theme = theme_of(kind);
            let stage = Stage::boxed(root, &theme);
            let (new_rect, born) = fresh(make, &theme);
            assert_eq!(stage.rect, new_rect, "{name} in {kind:?}");
            let prims = stage.paint_all(&theme);
            assert_eq!(prims.len(), born.len(), "{name} in {kind:?}");
            for (a, b) in prims.iter().zip(&born) {
                if name == "typing marker" {
                    // The dots jump on their own springs: only the vertical
                    // place moves between two pictures, never the size.
                    assert_eq!(a.bounds[0], b.bounds[0], "{name} in {kind:?}");
                    assert_eq!(a.bounds[2..], b.bounds[2..], "{name} in {kind:?}");
                } else {
                    assert_eq!(a.bounds, b.bounds, "{name} in {kind:?}");
                }
            }
            root = stage.root;
        }
        let back = Stage::boxed(root, &first);
        assert_eq!(back.rect, rect, "{name}");
        if name == "typing marker" {
            assert_eq!(back.paint_all(&first).len(), picture.len(), "{name}");
        } else {
            assert_eq!(back.paint_all(&first), picture, "{name}");
        }
    }
}

#[test]
fn the_attachment_card_takes_its_preview_size_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let preview = theme.component_metrics().chat.attachment_preview;
        let card = Stage::new(
            Md3Attachment::new(AttachmentInfo::new("a1", "report.pdf").with_size(2048)),
            &theme,
        );
        assert!(card.rect.height >= preview, "{kind:?}");
    }
}

#[test]
fn the_find_bar_takes_its_row_height_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let row = theme.component_metrics().find_bar.row;
        let mut with = Md3DocumentEditor::from_markdown("text");
        with.open_find(false);
        let with = Stage::new(with, &theme);
        let without = Stage::new(Md3DocumentEditor::from_markdown("text"), &theme);
        // The bar is part of the painted area but the box is the same: the
        // text view starts one row lower, which shows in the primitives.
        assert_eq!(with.rect, without.rect, "{kind:?}");
        let bar = with
            .paint_all(&theme)
            .into_iter()
            .any(|p| (p.bounds[3] - row).abs() < 0.01 && p.bounds[1] == with.rect.y);
        assert!(bar, "a primitive as tall as one row in {kind:?}");
    }
}
