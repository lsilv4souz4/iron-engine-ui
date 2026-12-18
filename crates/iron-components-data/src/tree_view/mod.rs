//! # Tree
//!
//! [`Md3TreeView`] shows a hierarchy coming from a lazy [`TreeProvider`]
//!  — [`VecTreeProvider`] is the eager adapter for an
//! in-memory tree:
//!
//! - **virtualized**: the visible nodes (roots and children of expanded nodes)
//!   form a flattened list, shown by a fixed-height [`VirtualList`]. Only
//!   the visible window (plus the overscan) has widgets; 100,000 flattened
//!   nodes mount a few dozen rows;
//! - **lazy loading**: a node with [`ChildState::Unloaded`] children requests
//!   them on expansion through [`TreeProvider::request_children`] with a
//!   [`ChildReply`] (the conductor's `ReplySender`). The provider answers when
//!   it wants (a conductor timer, an executor, another thread); the
//!   row shows a loading indicator until the reply. A `ChildReply`
//!   dropped without a reply collapses the node;
//! - **MD3 visuals**: list item rows with per-level indentation
//!   (`ComponentMetrics::tree_indent`), a chevron that rotates on an Expressive spring,
//!   optional level guides, selection in `secondary_container`;
//! - **selection** none, single or multiple ([`TreeSelection`]) and optional
//!   **tri-state checkbox**: checking a node checks all loaded
//!   descendants; each ancestor becomes checked, unchecked or
//!   indeterminate according to its children;
//! - **APG treeview keyboard**: Up/Down move, Right expands or goes to the
//!   first child, Left collapses or goes to the parent, `*` expands siblings,
//!   Home/End, PageUp/PageDown, type-ahead search, Enter activates and Space
//!   toggles the selection (or the checkbox);
//! - **accessibility**: `Tree` role (multi-select in multiple mode) with the
//!   focused item as active descendant; each mounted row (and the focused one) is a
//!   virtual `TreeItem` node with level, expanded, selected/checked and
//!   set position;
//! - **rest**: with no spring, no pending load and no reactive value, `tick`
//!   returns `false`.
//!
//! ```
//! use iron_components_data::tree_view::{Md3TreeView, TreeNode, TreeSelection, VecTreeProvider};
//! let provider = VecTreeProvider::new(vec![
//!     TreeNode::new("src").with_children(vec![TreeNode::new("main.rs"), TreeNode::new("lib.rs")]),
//!     TreeNode::new("Cargo.toml"),
//! ]);
//! let mut tree = Md3TreeView::new(provider).with_selection(TreeSelection::Single);
//! assert_eq!(tree.visible_len(), 2);
//! tree.expand(0, true);
//! assert_eq!(tree.visible_len(), 4);
//! assert_eq!(tree.visible_label(1).as_deref(), Some("main.rs"));
//! ```

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Wake;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleToggled};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained, RetainedContainer};
use iron_engine_core::core::id_hash::IdBuildHasher;
use iron_engine_core::core::keyboard::{KeyCode, TypeAhead};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, HostWake, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    tick_child, EventResponse, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::ellipsize_weighted;
use iron_engine_runtime::conductor::{Reply, ReplySender};
use md3_design::motion::SpringPreset;
use md3_icons::Md3IconPaths;

use crate::data_grid::{CellValue, SortDirection};
use iron_controls::accordion::chevron_path;
use iron_controls::selection::CheckState;
use iron_controls::virtual_list::{ItemExtent, VirtualItemProvider, VirtualList};
use iron_controls::widget_kit::expressive_support::ExpressiveSpring;

mod a11y;
mod builder;
mod commands;
mod drag;
mod helpers;
mod input;
mod node;
mod provider;
mod queries;
mod reply;
mod row_store;
mod row_widget;
mod shared;
mod shared_impl;
mod tree_rows;
mod types;
mod widget;

pub(crate) use drag::*;
pub use drag::{DropPosition, TreeDrop, TreeNodeDrag};
pub(crate) use helpers::*;
pub use node::*;
pub use provider::*;
pub(crate) use reply::*;
pub(crate) use row_store::*;
pub(crate) use row_widget::*;
pub(crate) use shared::*;
use tree_rows::*;
pub use types::*;
pub use widget::*;
