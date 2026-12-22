//! Evidence of dead clicks and rage bursts.
use super::tests::validator;
use super::*;
use crate::core::accessibility::AccessibleNode;
use crate::core::coords::LogicalPoint;
use crate::core::interaction::{InteractionManager, WidgetHitBox};
use crate::core::widget::FlexContainer;
use crate::layout::engine::LayoutBoxes;
use crate::layout::engine::LayoutRect;

/// Inert text inside a panel: no accessibility node, not focusable.
#[derive(Debug)]
struct PanelText {
    id: WidgetId,
}
impl Widget for PanelText {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        _: &mut crate::layout::engine::LayoutEngine,
        _: &crate::css::values::CssContext,
    ) -> crate::layout::NodeId {
        crate::layout::NodeId::PLACEHOLDER
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &crate::core::theme::ThemeManager,
        _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
    ) {
    }
}

/// A field whose value must never leave it.
#[derive(Debug)]
struct ValueField {
    id: WidgetId,
}
impl Widget for ValueField {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        _: &mut crate::layout::engine::LayoutEngine,
        _: &crate::css::values::CssContext,
    ) -> crate::layout::NodeId {
        crate::layout::NodeId::PLACEHOLDER
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &crate::core::theme::ThemeManager,
        _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
    ) {
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::TextField, rect);
        node.label = Some("Name".to_owned());
        node.value = Some("segredo-456".to_owned());
        node.is_focusable = true;
        Some(node)
    }
}

fn hit_box(id: WidgetId, rect: LayoutRect, focusable: bool) -> WidgetHitBox {
    WidgetHitBox {
        geometry: None,
        id,
        rect,
        clip: rect,
        z_layer: 0,
        is_focusable: focusable,
    }
}

/// A panel (root) with an inert text at (0..100, 0..50) and a field at
/// (0..100, 100..150), and their hit boxes in drawing order.
fn panel() -> (FlexContainer, Vec<WidgetHitBox>, WidgetId, WidgetId) {
    let text = WidgetId::next();
    let field = WidgetId::next();
    let mut root = FlexContainer::col();
    root.add_child(PanelText { id: text });
    root.add_child(ValueField { id: field });
    let boxes = vec![
        hit_box(root.id(), LayoutRect::new(0.0, 0.0, 400.0, 400.0), false),
        hit_box(text, LayoutRect::new(0.0, 0.0, 100.0, 50.0), false),
        hit_box(field, LayoutRect::new(0.0, 100.0, 100.0, 50.0), true),
    ];
    (root, boxes, text, field)
}

fn click(
    t: &TelemetryRecorder,
    root: &FlexContainer,
    boxes: &[WidgetHitBox],
    at: [f32; 2],
    handled: bool,
) {
    let map = LayoutBoxes::default();
    let point = LogicalPoint::new(at[0], at[1]);
    let hit = InteractionManager::hit_test(boxes, point).map(|h| h.id);
    for pressed in [true, false] {
        let target = hit.and_then(|id| TelemetryTarget::resolve(root, id, &map));
        let chain = TelemetryHit::chain(root, boxes, &map, point);
        t.pointer_button_with_chain(pressed, 0, at, target, handled, chain);
    }
}

#[test]
fn dead_clicks_and_rage_bursts_keep_full_records_with_the_hit_chain() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("docking");
    let (root, boxes, text, _) = panel();
    // Context before the burst.
    for _ in 0..30 {
        t.key_down(65, false, false, None, true);
    }
    for dx in [0.0, 3.0, 6.0] {
        click(&t, &root, &boxes, [10.0 + dx, 10.0], false);
    }
    let entries = t.evidence();
    let dead: Vec<_> = entries
        .iter()
        .filter(|e| e.kind == EvidenceKind::DeadClick)
        .collect();
    let rage: Vec<_> = entries
        .iter()
        .filter(|e| e.kind == EvidenceKind::RageBurst)
        .collect();
    assert_eq!(dead.len(), 3);
    assert_eq!(rage.len(), 1);
    assert_eq!(rage[0].clicks.len(), 3);
    let first = &dead[0].clicks[0];
    assert!(first.dead);
    assert_eq!(first.down_position, [10.0, 10.0]);
    assert_eq!(first.down.kind, InputKind::PointerDown { button: 0 });
    assert_eq!(first.up.kind, InputKind::PointerUp { button: 0 });
    // Topmost first: the inert text, then the panel under it.
    let types: Vec<_> = first.down_chain.iter().map(|h| h.type_name).collect();
    assert_eq!(types, ["PanelText", "FlexContainer"]);
    assert_eq!(first.down_chain[0].id, text.0);
    assert!(!first.down_chain[0].is_interactive());
    assert_eq!(dead[0].chain_key(), "PanelText > FlexContainer");
    // The context window: the newest 20 events before the first press.
    assert_eq!(dead[0].context.len(), EVIDENCE_CONTEXT_EVENTS);
    assert!(dead[0].context.iter().all(|e| e.seq < first.down.seq));
    assert_eq!(rage[0].clicks[2].down.seq, dead[2].clicks[0].down.seq);
    assert!(rage[0].clicks[2].down.rage_click);
    // The plan names the most common chain.
    let findings = t.findings();
    let finding = findings
        .iter()
        .find(|f| f.id == "ux.dead_clicks:docking")
        .map(|f| f.suggestion.clone())
        .unwrap_or_default();
    assert!(
        finding.contains("`PanelText > FlexContainer` (3 of 3)"),
        "{finding}"
    );
    let rage_finding = findings
        .iter()
        .find(|f| f.id == "ux.rage_clicks:docking")
        .map(|f| f.suggestion.clone())
        .unwrap_or_default();
    assert!(
        rage_finding.contains("PanelText > FlexContainer"),
        "{rage_finding}"
    );
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"evidence\": {"));
    assert!(json.contains("\"kind\": \"rage_burst\""));
    assert!(json.contains("\"down_chain\": ["));
}

#[test]
fn handled_clicks_leave_no_evidence_and_values_stay_out() {
    let t = TelemetryRecorder::new("test", "0");
    let (root, boxes, _, field) = panel();
    click(&t, &root, &boxes, [10.0, 120.0], true);
    assert!(t.evidence().is_empty());
    // A dead click on the field keeps its name, never its value.
    click(&t, &root, &boxes, [50.0, 120.0], false);
    let entries = t.evidence();
    assert_eq!(entries.len(), 1);
    let chain = &entries[0].clicks[0].down_chain;
    assert_eq!(chain[0].id, field.0);
    assert!(chain[0].focusable && chain[0].is_interactive());
    assert_eq!(chain[0].label.as_deref(), Some("Name"));
    let json = t.to_json();
    assert!(!json.contains("segredo-456"));
    assert!(json.contains("\"label\": \"Name\""));
}

#[test]
fn compact_exports_keep_every_evidence_record_when_raw_events_are_trimmed() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("docking");
    let (root, boxes, _, _) = panel();
    click(&t, &root, &boxes, [10.0, 10.0], false);
    for _ in 0..2_000 {
        t.key_down(65, false, false, None, true);
    }
    click(&t, &root, &boxes, [300.0, 300.0], false);
    // The old click's raw events are gone from a 100-event export...
    let compact = t.to_json_within(Some(100), 60 * 1024);
    assert!(validator::validate(&compact).is_ok(), "{compact}");
    assert!(compact.contains("\"events_exported\":100"));
    // ...but both evidence entries are complete, with their context.
    assert_eq!(compact.matches("\"kind\":\"dead_click\"").count(), 2);
    assert!(compact.contains("\"chain\":\"PanelText > FlexContainer\""));
    assert!(compact.contains("\"chain\":\"FlexContainer\""));
    assert!(compact.contains("\"context_trimmed\":0"));
    // A tight budget drops raw events first, then the context windows;
    // the click records stay.
    let tight = t.to_json_within(Some(100), 4 * 1024);
    assert!(validator::validate(&tight).is_ok(), "{tight}");
    assert!(tight.contains("\"events_exported\":0"));
    assert!(tight.contains("\"context_events_max\":0"));
    assert_eq!(tight.matches("\"kind\":\"dead_click\"").count(), 2);
    assert_eq!(tight.matches("\"down_chain\":[").count(), 2);
}

#[test]
fn evidence_is_bounded_and_counts_what_it_dropped() {
    let t = TelemetryRecorder::new("test", "0");
    for i in 0..(EVIDENCE_CAPACITY + 50) {
        // Far apart: dead clicks, never a rage burst.
        let x = (i % 2) as f32 * 300.0;
        let y = (i / 2) as f32 * 30.0;
        t.pointer_button(true, 0, [x, y], None, false);
        t.pointer_button(false, 0, [x, y], None, false);
    }
    let entries = t.evidence();
    assert_eq!(entries.len(), EVIDENCE_CAPACITY);
    assert!(entries.iter().all(|e| e.kind == EvidenceKind::DeadClick));
    let json = t.to_json_compact(Some(0));
    assert!(json.contains("\"recorded\":250"));
    assert!(json.contains("\"dropped\":50"));
    assert!(entries
        .iter()
        .all(|e| e.context.len() <= EVIDENCE_CONTEXT_EVENTS));
}
