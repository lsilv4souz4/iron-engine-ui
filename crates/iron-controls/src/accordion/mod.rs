//! # Accordion and disclosure
//!
//! [`Md3Accordion`] stacks sections that open and close; [`Md3Disclosure`] is a
//! single section on its own. Both use the same expansion engine, reused by the
//! panels (`panel.rs`).
//!
//! - Header as a Material 3 list item: title in Title Medium, optional supporting
//!   text in Body Medium, optional leading icon, state layer (hover, focus,
//!   pressed) and a chevron that rotates on an Expressive spring.
//! - Body with a spring-animated height: the height goes from 0 to the measured
//!   content height and settles (`tick() == false`). With reduced motion, it jumps.
//! - Collapsed content leaves the layout and the accessibility tree: a closed
//!   section exposes only the header as a child.
//! - APG accordion: each header is a button with `expanded` and `controls` (the
//!   body, a group named by the title); Enter and Space toggle; Up, Down, Home
//!   and End move focus between the headers
//!   (`iron_engine_core::core::interaction::request_focus`).
//! - Several open by default (P-37); `with_exclusive(true)` keeps only one.
//! - Retained layout contract and zero work at rest.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use iron_engine_core::layout::{AlignItems, JustifyContent, NodeId};
use md3_design::color::Argb;
use md3_design::motion::SpringPreset;
use md3_design::tokens::Elevation;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::interaction::request_focus;
use iron_engine_core::core::keyboard::{KeyCode, RovingFocus};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    tick_child, EventResponse, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::ellipsize_weighted;

use crate::widget_kit::expressive_support::{disabled_content_with, shape, ExpressiveSpring};
use crate::widget_kit::state_layer::StateLayer;

#[macro_use]
mod macros;
// Shared with iron-components.
#[doc(hidden)]
pub use crate::{delegate_section, section_methods};

mod accordion_impl;
mod body;
mod chevron;
mod disclosure;
mod header;
mod header_widget;
mod item;
mod section;
mod section_impl;
mod section_widget;
mod types;
mod widget;

pub(crate) use body::*;
pub use disclosure::*;
pub(crate) use header::*;
pub use item::*;
pub(crate) use types::*;
pub use widget::*;
// Shared with iron-components.
#[doc(hidden)]
pub use chevron::chevron_path;
// Shared with iron-components.
#[doc(hidden)]
pub use section::ExpansionSection;
// Shared with iron-components.
#[doc(hidden)]
pub use types::ExpansionLook;
