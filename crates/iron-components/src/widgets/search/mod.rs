//! # Material 3 search bar and search view
//!
//! `Md3SearchBar` is the search bar (56 dp pill, `surface_container_high`,
//! 24 dp leading icon, Body Large text, trailing icons and optional avatar)
//! and, when activated, opens the **search view** on the overlay layer:
//!
//! * **Docked**: the panel grows over the bar itself (28 dp corner,
//!   56 dp header), with a divider and the suggestions list below (maximum
//!   height of 240 dp, scrollable by wheel and keyboard).
//! * **Full screen**: covers the window, 72 dp header with a back arrow
//!   in place of the leading icon.
//!
//! The suggestions use [`Md3List`] (items of 1 to 3 lines, icons, avatar).
//! Editing is single-line and goes through the shared core
//! [`TextEditState`], as in the text field: IME composition,
//! selection (Shift+arrows, Ctrl+A, pointer drag), widget clipboard
//! (Ctrl+C/X/V), undo/redo (Ctrl+Z/Y) and a caret blinking by
//! timer (zero work at rest).
//!
//! Keyboard: Enter/Space or typing opens; Enter submits the query and closes;
//! down arrow moves into the suggestions (arrows, Home, End, Enter choose), up
//! arrow on the first returns to the field; Escape closes. While open, the
//! view traps focus (focus scope) and gives it back on close. The callbacks
//! fire once per user action; `set_query`, `set_expanded` and
//! `set_suggestions` are silent. Measurements from `ComponentMetrics::search`
//! (Compose tokens `SearchBarTokens` and `SearchViewTokens`).

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;
use md3_icons::Md3IconPaths;

use crate::prelude::*;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::interaction::{KeyboardFocusScope, WidgetHitBox};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle};
use iron_engine_core::core::{
    graph::{Owner, Signal},
    reactive::WidgetWakeBinding,
};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::LayoutEngine;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::text::edit::{
    key_commands, CaretBlink, EditCommand, EditOutcome, LineLayout, TextEditState, TextPos,
};
use iron_engine_core::text::layout::{CaretAffinity, TextCaret};

use super::expressive_support::{
    centered, disabled_content_with, is_activation_key, key_code, shape, state_layer,
    styled_label_command, styled_text_width, InteractionFlags, KEY_DOWN, KEY_END, KEY_ENTER,
    KEY_ESCAPE, KEY_HOME, KEY_UP,
};

use iron_controls::widget_kit::state_fade::{StateFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, StyleOverride, VariantMode};
use md3_design::app_style::{InteractionState, StyleSlot};

type HostWake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Line measurement by the same per-grapheme width sum that painting uses
/// (weighted Body Large), so the caret and the selection land on the text.
mod bar;
mod builder;
mod editing;
mod events;
mod geometry;
mod input;
mod line;
mod paint;
mod part;
mod queries;
mod state;
mod types;
mod widget;

pub use bar::*;
use line::*;
use part::*;
pub use types::*;
