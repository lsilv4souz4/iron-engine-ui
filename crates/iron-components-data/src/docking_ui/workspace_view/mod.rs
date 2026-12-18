//! # Docking Workspace Host (WorkspaceView)
//!
//! Connects the conceptual and invariants model (`iron_engine_core::docking::WorkspaceModel`)
//! to the visual lifecycle, events, metadata persistence and drag-and-drop.

use crate::containers::Md3InternalWindow;
use crate::docking_ui::drag_drop::{DockLanding, DockPanelDrag};
use crate::docking_ui::registry::PanelRegistry;
use crate::docking_ui::split_view::DockSplitView;
use crate::docking_ui::tab_group::DockTabGroup;
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::docking::{DockCommand, DockNode, NodeIndex, PanelId, WorkspaceModel};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use std::collections::HashMap;

mod builder;
mod error;
mod groups;
mod harvest;
mod history;
mod host;
mod keyboard_move;
mod mdi;
mod native_api;
mod occlusion;
mod panel_drag;
mod panels;
mod sync;
mod widget;

pub use error::*;
use occlusion::*;
pub use widget::*;
