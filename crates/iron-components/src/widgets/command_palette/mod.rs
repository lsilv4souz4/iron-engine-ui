//! # Command palette
//!
//! - [`CommandRegistry`]: table of [`Command`] (id, title, section,
//!   keywords, shortcut, icon, `enabled` as [`Prop<bool>`] and action).
//!   `run(id)` runs an enabled command and puts it at the front of the recents
//!   (most recent first, bounded). Each command's shortcut goes into a global
//!   core [`ShortcutRegistry`], so the same chord runs the
//!   command while the palette is closed.
//! - [`PaletteSource`]: sources of palette items. The registry is the
//!   default source; others (files, symbols) are added through
//!   [`Md3CommandPalette::with_source`].
//! - [`fuzzy_match`]: in-house subsequence scoring, no crates. Bonus
//!   for word start, camelCase and consecutive characters; penalty
//!   for gaps. Returns the matched positions (bold in the list). Common
//!   Latin accents and letter case are ignored.
//! - [`Md3CommandPalette`]: lightweight modal (scrim and surface near the top) with
//!   a search field ([`Md3TextField`]) and results in a [`VirtualList`]. APG
//!   combobox plus listbox: focus stays in the field; Up/Down, PageUp/PageDown
//!   and Home/End move the active descendant; Enter runs and closes; Esc closes.
//!   An empty query shows the recents and then the sections. Each query
//!   announces "n commands". Disabled commands appear dimmed and do not
//!   run. Opens with Ctrl+K and Ctrl+Shift+P (configurable) in
//!   `handle_global_shortcut`.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleHasPopup, AccessibleLive, AccessibleNode,
};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::interaction::{
    request_focus_after_layout, KeyboardFocusScope, WidgetHitBox,
};
use iron_engine_core::core::keyboard::{
    KeyChord, KeyCode, KeyPlatform, ShortcutRegistry, ShortcutScope,
};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::inputs::Md3TextField;
use super::kbd::{KbdSize, Md3Kbd};
use super::modal::{Md3Modal, ModalController};
use super::virtual_list::{ItemExtent, VirtualItemProvider, VirtualList};

mod builder;
mod command;
mod commands;
mod config;
mod consts;
mod error;
mod fuzzy;
mod input;
mod item;
mod provider;
mod queries;
mod registry;
mod requery;
mod row;
mod row_widget;
mod state;
#[cfg(test)]
mod tests;
mod widget;

pub use command::*;
pub use consts::*;
pub use error::*;
pub use fuzzy::*;
use input::*;
pub use item::*;
use provider::*;
pub use registry::*;
pub use row::*;
use row_widget::*;
use state::*;
pub use widget::*;
