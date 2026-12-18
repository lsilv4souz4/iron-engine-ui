//! # Treegrid
//!
//! [`Md3TreeGrid`] joins the tree view and the data grid columns:
//! the tree column (chosen by id) expands and collapses like
//! [`Md3TreeView`](crate::tree_view::Md3TreeView) — indentation per level, spring
//! chevron, lazy children through the [`TreeProvider`] (the reply wakes the
//! widget, no polling), optional tri-state checkbox — and the other columns
//! are grid cells ([`Column`], formatter and alignment), with values
//! from [`TreeProvider::cell`].
//!
//! - **virtualized**: the visible rows (flattened list) go through a fixed-height
//!   [`VirtualList`]; 100,000 rows mount a few dozen;
//! - **sorting** by column (click or Enter on the header): ascending,
//!   descending, unsorted, **within each group of siblings** (the
//!   hierarchy is kept); sorted lists are cached per parent;
//! - **APG treegrid keyboard**: cell mode (default) — arrows move cell by
//!   cell; in the tree column, Right expands a collapsed row and
//!   Left collapses an expanded one (or goes to the parent); Home/End within the row,
//!   Ctrl+Home/Ctrl+End at the extremes; row mode
//!   ([`Md3TreeGrid::with_row_navigation`]) — Up/Down move the row,
//!   Right expands or goes to the first child, Left collapses or goes to the
//!   parent, Home/End on the first and last row. In both: PageUp/PageDown,
//!   Enter activates (without a handler, toggles expansion; on the header, sorts),
//!   Space toggles the checkbox or the selection, `*` expands the siblings;
//! - **accessibility**: `TreeGrid` role; each mounted row (and the focused one) is
//!   a `Row` with level, expanded, set position and selection; `GridCell`
//!   cells and `ColumnHeader` headers with `aria-sort`; the active descendant
//!   is the cell (cell mode) or the row (row mode);
//! - **filters** ([`Md3TreeGrid::set_filter`]): the data grid's
//!   [`ColumnFilter`](crate::data_grid_model::ColumnFilter) per column; a
//!   matching node is listed with its ancestors, shown open, over the user's
//!   own expansion (clearing the filters brings it back);
//! - **cell editing** ([`Md3TreeGrid::with_on_cell_edit`]): the data grid's
//!   editor ([`Column::with_editor`]) and keys — Enter or F2 opens it, Enter
//!   commits, Escape cancels, Tab and Shift+Tab move to the next editable
//!   cell — written through [`TreeProvider::set_cell`];
//! - **export** ([`Md3TreeGrid::export_csv`], [`Md3TreeGrid::export_xlsx`]):
//!   the rows as displayed, depth first, the tree column indented by level;
//! - **rest**: with no spring, no reply arriving and no animated load
//!   indicator, `tick` returns `false`.
//!
//! ```
//! use iron_components_data::data_grid::Column;
//! use iron_components_data::tree_grid::Md3TreeGrid;
//! use iron_components_data::tree_view::{TreeNode, VecTreeProvider};
//! let provider = VecTreeProvider::new(vec![TreeNode::new("Project")
//!     .with_cell("custo", 1200i64)
//!     .with_children(vec![TreeNode::new("Foundation").with_cell("custo", 700i64)])]);
//! let mut grid = Md3TreeGrid::new(
//!     vec![Column::new("nome", "Item"), Column::new("custo", "Cost")],
//!     "nome",
//!     provider,
//! );
//! assert_eq!(grid.visible_len(), 1);
//! grid.expand(0, true);
//! assert_eq!(grid.visible_len(), 2);
//! assert_eq!(grid.cell_text(1, 1), "700");
//! ```

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleLive, AccessibleNode, AccessibleSort, AccessibleToggled,
};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::keyboard::{KeyCode, TypeAhead};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::HostWake;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    tick_child, EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, CalendarLocale, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::data_grid::{
    angle_of, arrow_path, column_style, finite_dp, fixed_cell_style, format_cell, CellAlign,
    CellValue, Column, ColumnWidth, GridTextCell, RowHeight, ScrollBand, SortDirection, ARROW_DP,
    CELL_PAD, COLUMN_OVERSCAN,
};
use crate::data_grid_model::{resolve_widths, WidthRequest};
use crate::paginator::Md3Paginator;
use crate::tree_view::{
    DropCallback, NodeId, TreeDragState, TreeDrop, TreeProvider, TreeRowWidget, TreeSelection,
    TreeShared, GLYPH,
};
use iron_controls::selection::CheckState;
use iron_controls::virtual_list::{ItemExtent, VirtualItemProvider, VirtualList};
use iron_controls::widget_kit::expressive_support::{
    state_layer, styled_label_command, styled_text_width,
};
use iron_controls::widget_kit::pagination::Pagination;

mod a11y;
mod builder;
mod cols;
mod commands;
mod drag;
mod edit;
mod export;
mod filter;
mod hscroll;
mod input;
mod layout;
mod paging;
mod provider;
mod queries;
#[cfg(test)]
mod tests;
mod widget;

pub use crate::grid_common::{GridExportError, GridExportFormat};
use cols::*;
pub use edit::TreeCellEdit;
use edit::*;
pub use export::EXPORT_INDENT;
use hscroll::*;
use provider::*;
pub use widget::*;
