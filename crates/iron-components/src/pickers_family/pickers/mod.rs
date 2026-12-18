//! # Advanced MD3 Pickers: Color, Date and Time Pickers
//!
//! Md3ColorPicker (HCT / Tone swatches), Md3DatePicker (42-cell grid in any
//! calendar system),
//! and Md3TimePicker (polar trigonometric 12h/24h clock).
//! All implement the `Widget` trait for direct integration into layout trees.

use iron_engine_core::layout::NodeId;
use std::sync::Arc;

use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::core::{
    metrics::{TypeRole, TypeStyle, UiMetrics},
    theme::ThemeManager,
};
use iron_engine_core::text::layout::{wrap_lines_weighted, TextLayout};

use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use md3_design::motion::{CalendarDate, DialMode, MonthGrid, TimeDialEngine};

pub use crate::pickers_family::color_picker::Md3ColorPicker;

/// Calendar texts and date formats live in the core
/// (`iron_engine_core::locale`); the old paths remain valid.
pub use iron_engine_core::locale::{CalendarLocale, DateFormat, DateOrder};

mod calendar;
mod date_picker;
mod date_picker_impl;
mod date_picker_widget;
mod time_picker;
mod time_picker_dial;
mod time_picker_impl;
mod time_picker_widget;
mod time_text;
mod wheel;

pub(crate) use calendar::*;
pub use date_picker::*;
use date_picker_widget::*;
pub use time_picker::*;
use time_text::*;
pub use wheel::{
    DateWheelChangeCallback, Md3DateWheel, Md3TimeWheel, Md3Wheel, TimeWheelChangeCallback,
    WheelChangeCallback,
};
