//! # iron_engine HTML5 module
//!
//! HTML5 tag semantics, form validation API (ValidityState)
//! and the Top-Layer/Popover manager.

pub mod forms;
pub mod pattern;
#[doc(hidden)]
pub mod tags;
/// Not used by the library: modal and menus manage their own layer.
#[doc(hidden)]
pub mod top_layer;

pub use forms::{Html5FormValidator, ValidityState};
#[doc(hidden)]
pub use tags::HtmlTag;
#[doc(hidden)]
pub use top_layer::{TopLayerEntry, TopLayerId, TopLayerKind, TopLayerManager};
