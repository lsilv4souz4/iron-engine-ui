//! Prototype of the Iron Engine UI inspector (feature `inspector`).
//! Its only consumers are the in-app panel and `iron-mcp`.
//!
//! Reads only what `iron-engine-core` already produces (accessibility tree and diagnostic
//! counters) and installs no hook: nothing runs unless someone calls it.
//!
//! - [`Snapshot`]: snapshot of the tree, with a point picker ([`Snapshot::pick`]).
//! - [`audit`]: accessibility and Material Design 3 rules.
//! - [`IdleReport`]: what moved between two snapshots of counters.
//! - [`diff`]: what changed between two snapshots.
//! - [`Snapshot::to_text`] and [`Snapshot::to_json`]: export.

mod audit;
mod contrast;
mod diff;
mod idle;
mod json;
mod scene_audit;
mod snapshot;
mod timeline;
mod widget_tree;

pub use audit::{
    audit, project_audit_config, set_project_audit_config, AuditConfig, AuditReport, Finding, Rule,
    Severity,
};
pub use contrast::{
    background_at, blend, check_contrast, contrast_ratio, estimate_text_rect, minimum_ratio,
    relative_luminance, text_sample_point, ContrastIssue, PaintedRect, TextSample,
};
pub use diff::{diff, Change, SnapshotDiff};
pub use idle::IdleReport;
pub use scene_audit::{audit_scene, MarkKind, MarkSample, SceneSamples, NONTEXT_MIN_RATIO};
pub use snapshot::{NodeView, Rect, Snapshot};
pub use timeline::{percentile, FrameSummary, FRAME_BUDGET_MS};
pub use widget_tree::{short_type_name, WidgetRow, WidgetTree, MAX_WIDGET_ROWS};
