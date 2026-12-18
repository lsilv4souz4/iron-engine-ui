//! # iron-docking-ui: Material Design 3 Docking Subsystem
//!
//! Moved out of `iron-components`. `iron-components` re-exports this
//! crate at its old path (`iron_components::docking`, feature `docking`),
//! submodules included, so applications keep using that.
//!
//! Provides widgets and visual integration with the formal docking model:
//! - `DockWorkspaceView`: Host of the complete workspace layout.
//! - `DockTabGroup`: Tab group with support for selection, closing, dirty and drag.
//! - `DockSplitView`: Resizable dividers with normalized proportions.
//! - `PanelRegistry`: Registry and lifecycle of independent panels.
//! - `DockPanelDrag`: the payload of a panel drag (a drag session of the
//!   core), with the drop zones every workspace answers with.
//!
//! The `persistence-fs` feature (default on) adds `FileWorkspaceStorage`,
//! the only part of persistence that touches the file system.
//!
//! **Depends on:** `iron-controls` (context
//! menu, failure boundary), `iron-components-data` (internal MDI windows),
//! `iron-engine-core` (widget trait, layout, scene, events, locale), `md3-design`
//! (metrics), `iron-conductor` (background persistence), `iron-docking`
//! (docking model and serde snapshot), `iron-platform` (storage contracts)
//! and, with `persistence-fs`, `iron-platform-detect` (platform family of the
//! user-data directory).

/// Platform contracts and the choice of the system implementation (the
/// same ones that `iron_engine_ui::platform` exposes).
// Only the docking persistence uses it.
pub(crate) mod platform {
    pub use iron_platform::*;
    #[cfg(feature = "persistence-fs")]
    pub use iron_platform_detect::detect_family;
}

pub mod drag_drop;
pub mod host;
pub use host::{
    as_docking_host, as_docking_host_mut, find_docking_host, find_docking_host_mut, find_workspace,
    find_workspace_mut, DockingHost, PendingNativeUndock,
};
pub mod native;
pub mod native_drag;
pub use native_drag::{
    NativeClientGeometry, NativeDockGesture, NativeDockTarget, NativeDockingHandle,
    NativePanelFrame,
};
pub mod history;
pub use history::{DockHistoryController, DockHistoryError};
pub mod persistence;
pub mod registry;
pub use native::{NativeCloseOutcome, NativePanelOrigin, NativePanelTransfer};
#[cfg(feature = "persistence-fs")]
pub use persistence::FileWorkspaceStorage;
pub use persistence::{
    DockPersistenceController, DockPersistenceError, KeyValueWorkspaceStorage, PersistenceAction,
    PersistenceProblem, PersistenceStatus, WorkspaceStorage,
};
pub mod split_view;
pub mod tab_group;
pub mod workspace_view;

pub use drag_drop::{DockLanding, DockPanelDrag, DropCandidate};
pub use registry::{PanelFactoryError, PanelMetadata, PanelRegistry};
pub use split_view::DockSplitView;
pub use tab_group::{DockTabGroup, TabAction};
pub use workspace_view::{DockMoveError, DockWorkspaceView, RestoreLayoutError};
