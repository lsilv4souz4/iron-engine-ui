//! # Containers, Data and Floating MDI Windows
//!
//! Md3Card and Md3InternalWindow.
//! All internal subdivision operates natively as Flexbox in the layout engine.

use iron_core::layout::NodeId;
use md3_design::color::Argb;
use md3_design::tokens::{CornerRadius4, Elevation};

use iron_core::core::dirty::{Dirty, RetainedContainer};
use iron_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_core::core::{
    metrics::{TypeRole, UiMetrics},
    theme::ThemeManager,
};
use iron_core::css::flexbox::FlexDivStyle;
use iron_core::css::values::{CssContext, CssValue};
use iron_core::js::events::{DomEvent, DomEventKind};
use iron_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_core::locale::{Locale, UiStrings};
use iron_core::scene::instance::GpuPrimitiveInstance;

mod card;
mod card_impl;
mod card_widget;

mod enums;
mod window;
mod window_impl;
mod window_widget;

pub use card::*;

pub use enums::*;
pub use window::*;
