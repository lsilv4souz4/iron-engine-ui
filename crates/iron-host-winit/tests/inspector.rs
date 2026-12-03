//! Tests of the inspector prototype, with hand-built trees.
#![cfg(feature = "inspector")]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibleNode, AccessibleRange,
};
use iron_engine_core::core::diagnostics::FrameCounters;
use iron_engine_core::core::WidgetId;
use iron_engine_core::layout::LayoutRect;
use iron_host_winit::inspector::{audit, diff, AuditConfig, IdleReport, Rule, Severity, Snapshot};

fn rect(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
    LayoutRect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn node(id: u64, role: AccessibilityRole, r: LayoutRect) -> AccessibleNode {
    AccessibleNode::new(WidgetId(id), role, r)
}

/// 400×300 window with a good button, a small unlabeled button, and a password field.
fn sample() -> AccessibilityTree {
    let mut t = AccessibilityTree::new();
    t.insert_node(
        node(1, AccessibilityRole::Window, rect(0.0, 0.0, 400.0, 300.0)).with_label("Window"),
        None,
    );
    t.insert_node(
        node(2, AccessibilityRole::Button, rect(10.0, 10.0, 100.0, 48.0))
            .with_label("Save")
            .with_focusable(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        node(3, AccessibilityRole::Button, rect(120.0, 10.0, 24.0, 24.0)).with_focusable(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        node(4, AccessibilityRole::Button, rect(20.0, 20.0, 60.0, 30.0)).with_label("Inner"),
        Some(WidgetId(2)),
    );
    t
}

#[test]
fn snapshot_follows_tree_order_with_depth() {
    let s = Snapshot::capture(&sample());
    let ids: Vec<u64> = s.nodes.iter().map(|n| n.id).collect();
    assert_eq!(ids, vec![1, 2, 4, 3]);
    let depths: Vec<usize> = s.nodes.iter().map(|n| n.depth).collect();
    assert_eq!(depths, vec![0, 1, 2, 1]);
    assert_eq!(s.find(4).and_then(|n| n.parent), Some(2));
}

#[test]
fn picker_takes_the_deepest_node() {
    let s = Snapshot::capture(&sample());
    assert_eq!(s.pick(30.0, 30.0).map(|n| n.id), Some(4));
    assert_eq!(s.pick(15.0, 15.0).map(|n| n.id), Some(2));
    assert_eq!(s.pick(300.0, 200.0).map(|n| n.id), Some(1));
    assert_eq!(s.pick(500.0, 500.0).map(|n| n.id), None);
    let path: Vec<u64> = s.path(4).iter().map(|n| n.id).collect();
    assert_eq!(path, vec![1, 2, 4]);
}

#[test]
fn picker_ignores_hidden_nodes() {
    let mut t = sample();
    if let Some(n) = t.nodes.get_mut(&WidgetId(4)) {
        n.hidden = true;
    }
    let s = Snapshot::capture(&t);
    assert_eq!(s.pick(30.0, 30.0).map(|n| n.id), Some(2));
}

#[test]
fn auditor_finds_missing_label_and_small_target() {
    let report = audit(&Snapshot::capture(&sample()), AuditConfig::default());
    let on3: Vec<Rule> = report
        .findings
        .iter()
        .filter(|f| f.node == 3)
        .map(|f| f.rule)
        .collect();
    assert!(on3.contains(&Rule::MissingLabel));
    assert!(on3.contains(&Rule::SmallTarget));
    // The good button gives no accessibility finding.
    assert!(!report.findings.iter().any(|f| f.node == 2));
    // Errors come before warnings.
    let sev: Vec<Severity> = report.findings.iter().map(|f| f.severity).collect();
    let mut sorted = sev.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(sev, sorted);
}

#[test]
fn auditor_covers_states_and_ranges() {
    let mut t = AccessibilityTree::new();
    t.insert_node(
        node(1, AccessibilityRole::Window, rect(0.0, 0.0, 400.0, 300.0)),
        None,
    );
    let mut focused_disabled = node(2, AccessibilityRole::Button, rect(0.0, 0.0, 48.0, 48.0))
        .with_label("A")
        .with_focusable(true)
        .with_disabled(true);
    focused_disabled.is_focused = true;
    t.insert_node(focused_disabled, Some(WidgetId(1)));
    t.insert_node(
        node(3, AccessibilityRole::Button, rect(0.0, 60.0, 48.0, 48.0))
            .with_label("B")
            .with_focusable(true)
            .with_hidden(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        node(4, AccessibilityRole::Slider, rect(0.0, 120.0, 200.0, 48.0))
            .with_label("Volume")
            .with_range(AccessibleRange::new(150.0, 0.0, 100.0)),
        Some(WidgetId(1)),
    );
    t.insert_node(
        node(5, AccessibilityRole::Heading, rect(0.0, 180.0, 200.0, 30.0))
            .with_label("Title")
            .with_level(9)
            .with_position(4, 3),
        Some(WidgetId(1)),
    );
    t.insert_node(
        node(6, AccessibilityRole::Button, rect(0.0, 0.0, 0.0, 0.0))
            .with_label("Ghost")
            .with_focusable(true),
        Some(WidgetId(1)),
    );
    let report = audit(&Snapshot::capture(&t), AuditConfig::default());
    for rule in [
        Rule::FocusedDisabled,
        Rule::HiddenFocusable,
        Rule::RangeInvalid,
        Rule::HeadingLevel,
        Rule::SetPosition,
        Rule::ZeroSizeFocusable,
    ] {
        assert!(report.has(rule), "faltou {}", rule.code());
    }
}

#[test]
fn orphans_and_nodes_outside_the_parent_are_flagged() {
    let mut t = sample();
    // A node in the map with no link to the root.
    t.nodes.insert(
        WidgetId(99),
        node(99, AccessibilityRole::Button, rect(0.0, 0.0, 48.0, 48.0)).with_label("Loose"),
    );
    // A child that overflows the window.
    t.insert_node(
        node(7, AccessibilityRole::Button, rect(380.0, 10.0, 60.0, 48.0)).with_label("Overflowing"),
        Some(WidgetId(1)),
    );
    let s = Snapshot::capture(&t);
    assert_eq!(s.nodes.last().map(|n| (n.id, n.orphan)), Some((99, true)));
    let report = audit(&s, AuditConfig::default());
    assert!(report
        .findings
        .iter()
        .any(|f| f.rule == Rule::OrphanNode && f.node == 99));
    assert!(report
        .findings
        .iter()
        .any(|f| f.rule == Rule::OutsideParent && f.node == 7));
    let quiet = audit(
        &s,
        AuditConfig {
            check_outside_parent: false,
            ..AuditConfig::default()
        },
    );
    assert!(!quiet.has(Rule::OutsideParent));
}

#[test]
fn cycle_in_the_tree_does_not_hang() {
    let mut t = sample();
    t.children.entry(WidgetId(4)).or_default().push(WidgetId(1));
    let s = Snapshot::capture(&t);
    assert_eq!(s.nodes.len(), 4);
}

#[test]
fn password_never_leaves_in_the_snapshot() {
    let mut t = sample();
    t.insert_node(
        node(
            8,
            AccessibilityRole::TextField,
            rect(10.0, 100.0, 200.0, 48.0),
        )
        .with_label("Password")
        .with_value("secret123")
        .with_password(true),
        Some(WidgetId(1)),
    );
    let s = Snapshot::capture(&t);
    assert!(!s.to_json().contains("secret123"));
    assert!(!s.to_text().contains("secret123"));
}

#[test]
fn export_as_text_and_json() {
    let mut t = sample();
    if let Some(n) = t.nodes.get_mut(&WidgetId(2)) {
        n.label = Some("Says \"hi\"\n".to_string());
    }
    let s = Snapshot::capture(&t);
    let text = s.to_text();
    assert!(text.starts_with("Window #1"));
    assert!(text.contains("\n  Button #2"));
    let json = s.to_json();
    assert!(json.starts_with("{\"nodes\":[{\"id\":1,\"parent\":null"));
    assert!(json.contains("Says \\\"hi\\\"\\n"));
    assert!(json.ends_with("]}"));
    let report = audit(&s, AuditConfig::default()).to_json();
    assert!(report.contains("\"rule\":\"missing-label\""));
}

#[test]
fn difference_between_snapshots() {
    let before = Snapshot::capture(&sample());
    let mut t = sample();
    t.nodes.remove(&WidgetId(3));
    if let Some(c) = t.children.get_mut(&WidgetId(1)) {
        c.retain(|id| *id != WidgetId(3));
    }
    if let Some(n) = t.nodes.get_mut(&WidgetId(2)) {
        n.label = Some("Save all".to_string());
        n.bounds.width = 140.0;
    }
    t.insert_node(
        node(9, AccessibilityRole::Button, rect(200.0, 10.0, 48.0, 48.0)).with_label("New"),
        Some(WidgetId(1)),
    );
    let after = Snapshot::capture(&t);
    let d = diff(&before, &after);
    assert_eq!(d.added, vec![9]);
    assert_eq!(d.removed, vec![3]);
    assert_eq!(d.changed.len(), 1);
    assert_eq!(d.changed[0].id, 2);
    assert_eq!(d.changed[0].fields, vec!["label", "bounds"]);
    assert!(diff(&after, &after).is_empty());
}

#[test]
fn watchdog_of_the_frozen_screen() {
    let base = FrameCounters::default();
    let still = IdleReport::between(base, base);
    assert!(still.is_idle());
    assert_eq!(still.summary(), "idle: no work");

    let mut later = base;
    later.frames = 2;
    later.work.layout_calls = 2;
    later.work.text_bytes_emitted = 64;
    // Avoided work does not count.
    later.work.widget_ticks_skipped = 50;
    let busy = IdleReport::between(base, later);
    assert!(!busy.is_idle());
    assert_eq!(
        busy.moved,
        vec![
            ("frames", 2),
            ("layout_calls", 2),
            ("text_bytes_emitted", 64)
        ]
    );

    let mut skipped_only = base;
    skipped_only.work.widget_ticks_skipped = 50;
    assert!(IdleReport::between(base, skipped_only).is_idle());

    // A frame repainted at rest names its cause.
    let mut texture = base;
    texture.frames = 1;
    texture.work.paint.repaint.textures = 1;
    let report = IdleReport::between(base, texture);
    assert!(
        report.moved.contains(&("paint.repaint.textures", 1)),
        "{report:?}"
    );
}
