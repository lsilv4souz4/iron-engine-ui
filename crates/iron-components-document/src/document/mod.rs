//! # Document editor
//!
//! [`Md3DocumentEditor`]: multi-paragraph rich-text editing over the
//! [`DocumentModel`] (vector of paragraphs with history by inverse steps;
//! the decision against a rope is documented in [`model`]).
//!
//! - Typing, mouse selection (drag, Shift+click) and keyboard
//!   (arrows, Ctrl+arrows by word, Home/End of the visual line, Ctrl+Home/End,
//!   PageUp/PageDown), undo/redo (Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z) with
//!   merging of continuous typing.
//! - Find and replace (Ctrl+F, Ctrl+H, F3/Shift+F3) with case
//!   sensitivity and whole word.
//! - Automatic line wrapping (can be turned off) and **virtual scrolling**: only the
//!   visible paragraphs are laid out; heights are kept in a
//!   Fenwick tree ([`HeightIndex`]) with an estimate for those not yet measured, so
//!   opening and scrolling 100 thousand lines costs O(visible + log n) per frame.
//! - IME (pre-edit at the caret, candidate area), RTL paragraphs (detection
//!   by the first strong letter; arrows follow visual order).
//! - Styles through the rich-text model (Ctrl+B/I/U, headings, lists) and
//!   export to HTML, Markdown and plain text.
//! - Nothing runs at rest: the caret blinks via `run_after` only with focus and stops
//!   after 5 s without typing.

mod find_bar;
pub mod model;

pub use model::{DocumentModel, FindOptions, HeightIndex};

use crate::rich_text::layout::{block_role, RichLayout};
use crate::rich_text::{Block, BlockKind, ContentPolicy, HtmlMode, RichPos, RichText, SpanStyle};
use find_bar::{FindAction, FindBar, FindField};
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::theme::{TextDirection, ThemeManager};
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::edit::CaretBlink;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

mod builder;
mod caret;
mod code;
mod commands;
mod edit;
mod editor;
mod find;
mod images;
mod keys;
mod layout;
mod paint;
mod queries;
mod support;
mod table;
mod widget;

pub use editor::*;
use support::*;

#[cfg(test)]
mod tests;
