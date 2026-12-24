//! Prototype of the Iron Engine UI inspector (feature `inspector`).
//! Its only consumers are the in-app panel and `iron-mcp`.
//!
//! Reads only what `iron-engine-core` already produces (accessibility tree and diagnostic
//! counters) and installs no hook: nothing runs unless someone calls it.
//!
//! - [`Snapshot`]: snapshot of the tree, with a point picker ([`Snapshot::pick`]).
//! - [`audit_tree`]: accessibility and Material Design 3 rules over a tree,
//!   [`audit`] over a snapshot alone.
//! - [`IdleReport`]: what moved between two snapshots of counters.
//! - [`diff`]: what changed between two snapshots.
//! - [`Snapshot::to_text`] and [`Snapshot::to_json`]: export.

mod audit;
mod contrast;
mod diff;
mod idle;
mod json;
mod scene_audit;
mod scrolled;
mod snapshot;
mod stack;
mod timeline;
mod tree_facts;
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
pub use scene_audit::{
    audit_scene, audit_tree, MarkKind, MarkSample, SceneSamples, NONTEXT_MIN_RATIO,
};
pub use snapshot::{NodeView, Rect, Snapshot};
pub(crate) use stack::note as note_stack;
pub use timeline::{percentile, FrameSummary, FRAME_BUDGET_MS};
pub use widget_tree::{short_type_name, WidgetRow, WidgetTree, MAX_WIDGET_ROWS};

/// `file:line` with the last folders of the path: enough to find a line of
/// code, the same on every machine.
pub fn place(at: &std::panic::Location<'_>) -> String {
    let file = at.file().replace('\\', "/");
    let parts: Vec<&str> = file.rsplit('/').take(4).collect();
    let short: Vec<&str> = parts.into_iter().rev().collect();
    format!("{}:{}", short.join("/"), at.line())
}

/// The crates whose widgets build parts of their own: a line in one of them
/// is not where the app built the widget.
const LIBRARY_CRATES: [&str; 9] = [
    "iron-controls",
    "iron-components",
    "iron-components-data",
    "iron-components-document",
    "iron-engine-core",
    "iron-engine-ui",
    "iron-scene3d",
    "iron-semantics",
    "md3-charts",
];

/// Whether `file` is code of the app, as opposed to Rust's own library or a
/// crate of this engine (from the workspace, `crates/iron-controls/...`, or
/// from the registry, `iron-controls-0.5.0/...`).
pub fn is_app_file(file: &str) -> bool {
    let file = file.replace('\\', "/");
    // Rust's own library, as built (`/rustc/<hash>/library/core/...`) or
    // from the installed sources (`.../rustlib/src/rust/library/core/...`).
    if file.starts_with("/rustc/")
        || ["core", "std", "alloc"].iter().any(|lib| {
            file.starts_with(&format!("library/{lib}/"))
                || file.contains(&format!("/library/{lib}/"))
        })
    {
        return false;
    }
    !file.split('/').any(|part| {
        LIBRARY_CRATES.iter().any(|name| {
            part.strip_prefix(name).is_some_and(|rest| {
                rest.is_empty()
                    || (rest.starts_with('-')
                        && rest[1..].starts_with(|c: char| c.is_ascii_digit()))
            })
        })
    })
}
