//! The `tests/support` helpers themselves detect what they promise.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
use iron_engine_ui::js::events::DomEventKind;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;

fn scratch_dir(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("iron-r9-support-{name}-{}", std::process::id()))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn snapshot_records_once_then_rejects_a_change_unless_updating() -> Result<(), String> {
    let dir = scratch_dir("snap");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        compare_snapshot(&dir, "scene.txt", "a\nb\n", false)?,
        SnapshotOutcome::Recorded
    );
    assert_eq!(
        compare_snapshot(&dir, "scene.txt", "a\nb\n", false)?,
        SnapshotOutcome::Matched
    );
    let err = compare_snapshot(&dir, "scene.txt", "a\nc\n", false)
        .err()
        .ok_or("the divergence should fail")?;
    assert!(err.contains("line 2"), "{err}");
    assert_eq!(
        compare_snapshot(&dir, "scene.txt", "a\nc\n", true)?,
        SnapshotOutcome::Updated
    );
    assert_eq!(
        compare_snapshot(&dir, "scene.txt", "a\nc\n", false)?,
        SnapshotOutcome::Matched
    );
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn tree_validation_reports_dangling_descendants_and_unnamed_controls() {
    let r = LayoutRect::new(0.0, 0.0, 10.0, 10.0);
    let root = WidgetId::next();
    let list = WidgetId::next();
    let mut tree = AccessibilityTree::new();
    tree.insert_node(
        AccessibleNode::new(root, AccessibilityRole::Window, r),
        None,
    );
    let mut node = AccessibleNode::new(list, AccessibilityRole::ListBox, r).with_focusable(true);
    node.active_descendant = Some(WidgetId::next());
    tree.insert_node(node, Some(root));
    let err = A11yQuery::from_tree(tree)
        .assert_tree_valid()
        .err()
        .unwrap_or_default();
    assert!(err.contains("active descendant"), "{err}");
    assert!(err.contains("focusable without a name"), "{err}");
}

#[test]
fn key_dsl_parses_chords_text_and_ime() -> Result<(), String> {
    let e = KeyDsl::press("Ctrl+Shift+P")?;
    assert!(matches!(
        e.kind,
        DomEventKind::KeyDown {
            key_code: 80,
            ctrl: true,
            shift: true,
            alt: false
        }
    ));
    assert!(e.modifiers.ctrl && e.modifiers.shift);
    assert!(matches!(
        KeyDsl::press("Alt+F4")?.kind,
        DomEventKind::KeyDown {
            key_code: 115,
            alt: true,
            ..
        }
    ));
    assert!(KeyDsl::press("Ctrl+Nada").is_err());
    assert!(KeyDsl::press("Ctrl").is_err());
    assert_eq!(KeyDsl::type_text("ab").len(), 2);
    let ime = KeyDsl::ime(&["n", "ni"], "に");
    assert_eq!(ime.len(), 4);
    assert!(matches!(&ime[3].kind, DomEventKind::TextInput(t) if t == "に"));
    Ok(())
}

#[test]
fn matrix_covers_three_densities_at_both_text_scales() {
    let m = matrix();
    assert_eq!(m.len(), 6);
    assert!(m
        .iter()
        .any(|c| c.text_scale == 2.0 && c.density == UiDensity::Compact));
}

/// Widget that never rests: `assert_idle` must reject it.
#[derive(Debug)]
struct Restless(WidgetId);

impl Widget for Restless {
    fn id(&self) -> WidgetId {
        self.0
    }
    fn layout(
        &mut self,
        engine: &mut iron_engine_ui::layout::LayoutEngine,
        _ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        engine.fallback_leaf_node()
    }
    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn tick(&mut self, _dt: f32) -> bool {
        true
    }
}

#[test]
fn assert_idle_rejects_a_widget_that_keeps_ticking() {
    let mut w = Restless(WidgetId::next());
    assert!(assert_idle(&mut w, LayoutRect::new(0.0, 0.0, 10.0, 10.0)).is_err());
}
