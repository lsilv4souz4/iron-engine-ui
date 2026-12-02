//! "Chat" page: message list, grouped bubbles, date, unread and typing
//! markers, and attachments. It only composes public APIs.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::CalendarDate;

pub const PAGE: Page = Page::new("chat",build_chat_demo,GallerySection::Components,"Screen patterns","Chat","A message list that follows the latest message, with bubbles, reactions, sending and attachments.","let messages = Signal::new(vec![\n    ChatMessage::text(\"m1\", ChatAuthor::new(\"alice\", \"Alice\"), time, \"Hi!\"),\n]);\nlet list = Md3MessageList::new(messages)\n    .with_load_older(|| load_more());");

fn at(day: u8, hour: u8, minute: u8) -> ChatTimestamp {
    ChatTimestamp::new(CalendarDate::new(2026, 11, day), hour, minute)
}

/// Sample conversation: yesterday and today, with reactions, an attachment and a failed send.
pub fn sample_messages() -> Vec<ChatMessage> {
    let alice = ChatAuthor::new("alice", "Alice");
    let me = ChatAuthor::me("me", "Me");
    vec![
        ChatMessage::text(
            "m1",
            alice.clone(),
            at(3, 18, 2),
            "Did you manage to see the report?",
        ),
        ChatMessage::text(
            "m2",
            me.clone(),
            at(3, 18, 5),
            "Not yet, I will look tomorrow morning.",
        )
        .with_state(MessageState::Read),
        ChatMessage::text(
            "m3",
            alice.clone(),
            at(4, 9, 12),
            "Good morning! I sent the new version.",
        )
        .with_attachments(vec![
            AttachmentInfo::new("a1", "quarterly-report.pdf").with_size(1_258_291)
        ]),
        ChatMessage::text(
            "m4",
            alice.clone(),
            at(4, 9, 13),
            "I only changed the charts on page 3.",
        )
        .with_reactions(vec![ChatReaction::new("👍", 1, true)]),
        ChatMessage::text("m5", me.clone(), at(4, 9, 20), "Perfect, thank you!")
            .with_state(MessageState::Read),
        ChatMessage::text("m6", me, at(4, 9, 21), "I will approve it today.")
            .with_state(MessageState::Failed),
    ]
}

pub fn build_chat_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Label::new(tr(
        "Scroll up to see the older messages; the failed message offers \"Try again\".",
    )));
    col.add_child(section(
        tr("Message list"),
        "",
        Md3MessageList::new(sample_messages())
            .with_unread_from(Some("m3".to_owned()))
            .with_today(CalendarDate::new(2026, 11, 4))
            .with_height(420.0),
    ));
    // The "typing" marker animates while visible; the page shows only the
    // static ones so it can return to rest.
    let mut markers = FlexContainer::col();
    markers.add_child(Md3ChatMarker::date(CalendarDate::new(2026, 10, 28)));
    markers.add_child(Md3ChatMarker::unread());
    col.add_child(section(tr("Markers"), "", markers));
    col.add_child(section(
        tr("Attachment uploading"),
        "",
        Md3Attachment::new(
            AttachmentInfo::new("a2", "presentation.mp4")
                .with_size(48_000_000)
                .with_progress(0.4),
        )
        .with_on_cancel(|_| {}),
    ));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn page_shows_messages_and_the_attachment() {
        let mut root = build_chat_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        let texts: Vec<&str> = f.text.iter().map(|t| t.text.as_str()).collect();
        assert!(
            texts.iter().any(|t| t.contains("presentation.mp4")),
            "{texts:?}"
        );
    }
}
