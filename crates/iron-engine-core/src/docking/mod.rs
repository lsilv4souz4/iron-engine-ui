//! Pure mathematical and topological docking core.
//!
//! Provides renderer-independent, windowing-independent docking structures:
//! - Stable identifiers (`PanelId`, `NodeId`)
//! - Binary / N-ary split trees (`DockNode`, `SplitAxis`)
//! - Tab groups (`TabGroupModel`)
//! - Workspace model & floating window bounds
//! - Atomic commands & invariant preservation (`DockCommand`)
//! - Undo/redo and layout-change observer with the reason (`DockHistory`)

pub mod commands;
pub mod history;
pub mod model;
#[cfg(feature = "docking-persistence")]
pub mod persistence;

pub use commands::{DockCommand, InvariantError};
pub use history::{DockHistory, LayoutChange, LayoutChangeReason, DEFAULT_HISTORY_LIMIT};
pub use model::{
    DockNode, DockRect, DockZone, FloatingWindowModel, NodeIndex, PanelId, SplitAxis,
    TabGroupModel, WorkspaceModel,
};
#[cfg(feature = "docking-persistence")]
pub use persistence::{PersistenceError, PersistenceErrorKind, WorkspaceSnapshot, CURRENT_VERSION};
