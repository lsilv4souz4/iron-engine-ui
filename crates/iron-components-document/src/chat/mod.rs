//! # iron-components-chat
//!
//! Material Design 3 chat components of Iron Engine UI,
//! moved out of `iron-components`. `iron-components` re-exports this
//! crate at its old path (`iron_components::widgets::chat`) and every item
//! (`iron_components::widgets::Md3MessageList`, …), so applications keep
//! using those.
//!
//! Five pieces that share one model, `ChatMessage` (author, time, content,
//! state, reactions, attachments and the quoted reply):
//!
//! - `Md3MessageList`: the virtual history that follows the newest message,
//!   offers "N new messages" when scrolled up and loads older ones at the top;
//! - `Md3ChatMessage`: avatar, name, time, quote, bubble and attachments;
//! - `Md3ChatBubble`: the body, aligned by author, grouped in runs, with
//!   state, Retry, reactions and a Copy/Reply context menu;
//! - `Md3ChatMarker`: day separator, unread line and typing indicator;
//! - `Md3Attachment`: a file card with preview, size, upload progress and
//!   actions.
//!
//! Every default text comes from `UiStrings` (`chat_*`, `attachment_*`,
//! `copy_action`), resolved in layout.
//!
//! **Depends on:** `iron-controls` (buttons, icon button, menus, popup host, chips,
//! text, images, avatar, progress, virtual list), `iron-components-document`
//! (Markdown body), `iron-engine-core` (widget trait, layout, scene, events, locale),
//! `md3-design` (colors, calendar dates and springs) and `md3-icons`
//! (symbols).

mod attachment;
mod bubble;
mod list;
mod marker;
mod message;
mod model;

pub use attachment::Md3Attachment;
pub use bubble::{bubble_corner_radii, Md3ChatBubble, BUBBLE_JOINED_RADIUS, BUBBLE_RADIUS};
pub use list::{Md3MessageList, STICK_SLOP};
pub use marker::{ChatMarkerKind, Md3ChatMarker};
pub use message::Md3ChatMessage;
pub use model::{
    chat_date_label, format_file_size, AttachmentInfo, AttachmentKind, ChatAuthor, ChatContent,
    ChatMessage, ChatReaction, ChatReply, ChatTimestamp, GroupPosition, MessageState,
};
