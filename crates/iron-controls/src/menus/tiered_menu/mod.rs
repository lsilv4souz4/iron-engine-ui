//! # Tiered, panel and mega menus
//!
//! Three variants that reuse the cascading-menu state machine
//! ([`menu_cascade`](super::menu_cascade)) and react to the keyboard like the
//! menu bar:
//!
//! - [`Md3TieredMenu`]: vertical list with side submenus. Static (the
//!   list stays on the page and the submenus come out in the overlay) or popup (a
//!   tonal button opens the list anchored with `Anchored::MENU`). Up/Down, Home/End,
//!   Right opens the submenu, Left/Escape close one level, Enter/Space
//!   activate, letters use a mnemonic or type-ahead search; safe triangle
//!   with the pointer.
//! - [`Md3PanelMenu`]: accordion navigation menu. Each section is an item of the
//!   [`Md3Accordion`] (the same expansion engine as the accordion) whose body is
//!   a static `Md3TieredMenu`; the headers follow the APG accordion pattern and the
//!   list of each section, the APG menu pattern.
//! - [`Md3MegaMenu`]: category bar (like the menu bar) that opens a
//!   single overlay with columns of grouped items. Up/Down move within the
//!   column, Left/Right switch columns and, at the ends, categories;
//!   Escape closes; Enter activates.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::anchored::Anchored;
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::keyboard::{KeyCode, RovingFocus, TypeAhead};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::menu::Md3MenuItem;
use super::menu_cascade::{
    activate_path, active_id, cascade_link, find_item, focusable, item_node, item_rects, items_at,
    level_nodes, level_size, paint_cascade, paint_cascade_text, paint_level, paint_level_text,
    paint_surface, parse_mnemonic, push_popup_hit_boxes, separator_node, toggle, Highlight,
    LevelPaint, LevelRoot, MenuCascade, MenuIds, MenuMetrics, MenuOutcome, MENU_NODE,
};
use super::menu_cascade::{cascade_hot, row_state, ItemState, MenuRowKey, RowFade, RowStyle};
use super::menu_nav::search_labels;
use crate::accordion::{AccordionItem, Md3Accordion};
use crate::widget_kit::expressive_support::{
    shape, state_layer, styled_label_command, styled_text_width,
};
use crate::widget_kit::menu_nodes::{link_trigger, MenuLink};
use crate::widget_kit::state_fade::StateMix;
use md3_design::app_style::{InteractionState, StyleSlot};

type ActionCallback = dyn Fn(&str);

const TRIGGER_PAD: f32 = 16.0;
const BAR_INSET: f32 = 4.0;
const TITLE_PAD: f32 = 12.0;
const COLUMN_GAP: f32 = 8.0;

mod mega;
mod mega_pointer;
mod model;
mod nav;
mod panel;
mod tiered;

pub use mega::Md3MegaMenu;
pub use model::{MegaMenuCategory, MegaMenuColumn, PanelMenuSection};
pub use panel::Md3PanelMenu;
pub use tiered::Md3TieredMenu;
