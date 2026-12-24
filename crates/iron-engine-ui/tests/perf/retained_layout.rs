//! Retained layout and per-node invalidation. Everything is counted
//! (synced nodes, recomputed nodes, measure calls, solves, skipped
//! subtrees), never measured in time.
//!
//! The reference scenarios are the same as in `RESUMO.md`: changing a text in a
//! 100-field form, moving the mouse and scrolling. The engine's `set_retention(false)`
//! mode reproduces the previous behavior (tree rebuilt on every pass) so that
//! the before/after comes from the same code.
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        dirty::{Dirty, DirtyFlags},
        widget::RenderOutput,
    },
    css::flexbox::FlexDivStyle,
    js::events::DomEvent,
    layout::{LayoutEngine, LayoutRect, LayoutStats},
    prelude::*,
};
use std::time::Instant;

const ROWS: usize = 100;
const WIDTH: f32 = 800.0;
const HEIGHT: f32 = 600.0;

/// One window's worth of host state: a persistent engine plus the paint buffers.
struct Rig {
    width: f32,
    engine: LayoutEngine,
    theme: ThemeManager,
    instances: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay_instances: Vec<GpuPrimitiveInstance>,
    overlay_text: Vec<TextDrawCommand>,
    hits: Vec<iron_engine_ui::core::interaction::WidgetHitBox>,
    boxes: LayoutBoxes,
}

impl Rig {
    fn new() -> Self {
        Self::with_retention(true)
    }
    fn with_retention(retained: bool) -> Self {
        let mut engine = LayoutEngine::new();
        engine.set_retention(retained);
        Self {
            width: WIDTH,
            engine,
            theme: ThemeManager::default(),
            instances: Vec::new(),
            text: Vec::new(),
            overlay_instances: Vec::new(),
            overlay_text: Vec::new(),
            hits: Vec::new(),
            boxes: LayoutBoxes::default(),
        }
    }
    /// One host frame: layout + paint traversal. Returns the work it cost.
    fn pass(&mut self, root: &mut Box<dyn Widget>) -> LayoutStats {
        let before = self.engine.stats();
        let mut output = RenderOutput::new(
            &mut self.instances,
            &mut self.text,
            &mut self.overlay_instances,
            &mut self.overlay_text,
            &mut self.hits,
            &mut self.boxes,
        );
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(self.width, HEIGHT),
            &self.theme,
            self.width,
            HEIGHT,
            &mut output,
        );
        assert!(self.engine.stabilization.converged);
        root.update_layout_boxes(&self.boxes);
        self.engine.stats().since(before)
    }
    /// Passes until the tree stops asking for more work.
    fn settle(&mut self, root: &mut Box<dyn Widget>) {
        for _ in 0..6 {
            root.tick(0.016);
            self.pass(root);
        }
    }
}

/// `ROWS` rows of `[label, value]`, every widget retained (texts in containers).
fn text_form(values: &[Signal<String>]) -> Box<dyn Widget> {
    Box::new(text_form_container(values))
}

fn text_form_container(values: &[Signal<String>]) -> FlexContainer {
    let mut form = FlexContainer::col();
    for (index, value) in values.iter().enumerate() {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("Field {index}")));
        row.add_child(Md3Text::new(*value));
        form.add_child(row);
    }
    form
}

fn signals(rows: usize) -> Vec<Signal<String>> {
    (0..rows)
        .map(|i| Signal::new(format!("value {i}")))
        .collect()
}

/// Same rows with a button that is not a retained widget.
fn mixed_form(labels: &[Signal<String>]) -> Box<dyn Widget> {
    let mut form = FlexContainer::col();
    for label in labels {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(*label));
        row.add_child(Md3Button::new("Edit", ButtonVariant::Text));
        form.add_child(row);
    }
    Box::new(form)
}

/// Rectangles by tree path, rounded to hundredths: comparable across trees.
fn geometry(root: &dyn Widget, boxes: &LayoutBoxes) -> Vec<(String, [i32; 4])> {
    fn walk(
        widget: &dyn Widget,
        path: String,
        boxes: &LayoutBoxes,
        out: &mut Vec<(String, [i32; 4])>,
    ) {
        let r = boxes.get(&widget.id()).copied().unwrap_or_default();
        out.push((
            path.clone(),
            [
                (r.x * 100.0).round() as i32,
                (r.y * 100.0).round() as i32,
                (r.width * 100.0).round() as i32,
                (r.height * 100.0).round() as i32,
            ],
        ));
        for (i, child) in widget.children().iter().enumerate() {
            walk(child.as_ref(), format!("{path}/{i}"), boxes, out);
        }
    }
    let mut out = Vec::new();
    walk(root, "r".into(), boxes, &mut out);
    out
}

/// The retained tree must lay out exactly like a tree built from scratch.
fn assert_matches_fresh(
    retained_root: &dyn Widget,
    retained: &Rig,
    fresh_root: &mut Box<dyn Widget>,
) {
    let mut fresh = Rig::new();
    fresh.settle(fresh_root);
    assert_eq!(
        geometry(retained_root, &retained.boxes),
        geometry(fresh_root.as_ref(), &fresh.boxes),
        "retained layout differs from a from-scratch layout"
    );
}

// ---------------------------------------------------------------------------
// Layout tree kept between frames
// ---------------------------------------------------------------------------

#[test]
fn an_unchanged_frame_solves_and_lays_out_nothing() {
    let values = signals(ROWS);
    let mut root = text_form(&values);
    let mut rig = Rig::new();
    let first = rig.pass(&mut root);
    assert!(first.solves == 1 && first.nodes_created > 2 * ROWS as u64);

    let idle = rig.pass(&mut root);
    assert_eq!(idle.solves, 0, "no layout solve: {idle:?}");
    // The whole layout is reused, so the engine is not even asked to skip the solve.
    assert_eq!((idle.passes, idle.frames_reused), (0, 1), "{idle:?}");
    assert_eq!(idle.nodes_laid_out, 0);
    assert_eq!(idle.measure_calls, 0);
    assert_eq!(
        idle.nodes_created + idle.nodes_changed + idle.nodes_removed,
        0
    );

    // The same frame with the non-retained behaviour solves and measures everything.
    let mut legacy = Rig::with_retention(false);
    legacy.pass(&mut root);
    let again = legacy.pass(&mut root);
    assert_eq!(again.solves, 1);
    assert!(again.nodes_laid_out >= 3 * ROWS as u64, "{again:?}");
    assert!(again.measure_evals >= 2 * ROWS as u64, "{again:?}");
}

#[test]
fn changing_one_text_relays_out_only_its_branch() -> Result<(), Box<dyn std::error::Error>> {
    let values = signals(ROWS);
    let mut root = text_form(&values);
    let mut rig = Rig::new();
    rig.settle(&mut root);
    let total_nodes = rig.engine.retained_nodes() as u64;
    assert_eq!(total_nodes, 1 + 3 * ROWS as u64);

    values[57].set("a text much longer than the previous one".into());
    root.tick(0.016);
    let work = rig.pass(&mut root);

    // Layout: the changed leaf and its ancestors (row, form), nothing else.
    assert_eq!(work.solves, 1);
    assert!(work.nodes_laid_out <= 4, "dirty nodes: {work:?}");
    assert!(work.measure_evals <= 6, "measures evaluated: {work:?}");
    assert!(
        work.measure_calls <= 5 * ROWS as u64,
        "The engine re-asks the clean leaves, which the per-node memo answers: {work:?}"
    );
    assert_eq!(work.nodes_changed, 1, "only the leaf measure: {work:?}");
    // Widgets: the form re-asks only the dirty row, the other 99 are skipped.
    // 99 clean rows, plus the label of the dirty row.
    assert_eq!(work.subtrees_reused, ROWS as u64);
    assert_eq!(work.nodes_skipped, 3 * (ROWS as u64 - 1) + 1);
    assert!(work.nodes_synced <= 3, "nodes asked again: {work:?}");

    // The result is the same layout a from-scratch tree gives.
    let finals: Vec<_> = values.iter().map(|v| Signal::new(v.get())).collect();
    let mut twin = text_form(&finals);
    assert_matches_fresh(root.as_ref(), &rig, &mut twin);

    // The non-retained behaviour (tree rebuilt every pass) touches every node.
    let legacy_values = signals(ROWS);
    let mut legacy_root = text_form(&legacy_values);
    let mut legacy = Rig::with_retention(false);
    legacy.settle(&mut legacy_root);
    legacy_values[57].set("a text much longer than the previous one".into());
    legacy_root.tick(0.016);
    let old = legacy.pass(&mut legacy_root);
    assert!(old.nodes_laid_out >= total_nodes, "{old:?}");
    assert!(old.measure_evals >= 2 * ROWS as u64, "{old:?}");
    Ok(())
}

#[test]
fn a_legacy_signal_text_marks_its_widget_too() {
    let store = Signal::new(String::from("before"));
    let mut form = FlexContainer::col();
    form.add_child(Md3Text::new("fixo"));
    form.add_child(Md3Text::new(store));
    let mut root: Box<dyn Widget> = Box::new(form);
    let mut rig = Rig::new();
    rig.settle(&mut root);
    let idle = rig.pass(&mut root);
    assert_eq!(idle.nodes_synced, 0, "the whole form is a clean subtree");

    store.set("after, much longer to really wrap the line".into());
    let work = rig.pass(&mut root);
    assert_eq!(work.solves, 1);
    assert_eq!(work.nodes_changed, 1);
    assert!(work.nodes_laid_out <= 3, "{work:?}");
}

#[test]
fn hover_does_not_run_layout() {
    let labels = signals(ROWS);
    let mut root = mixed_form(&labels);
    let mut rig = Rig::new();
    rig.settle(&mut root);

    // Pointer over the button of row 40.
    let button = root.children()[40].children()[1].id();
    let rect = rig.boxes.get(&button).copied().unwrap_or_default();
    assert!(rect.width > 0.0);
    let (x, y) = (rect.x + 4.0, rect.y + 4.0);
    let response = root.dispatch_event_to_target(button, &DomEvent::pointer_move(x, y), rect);
    assert_ne!(response, EventResponse::Ignored, "the button reacted");
    root.tick(0.016);
    let hover = rig.pass(&mut root);

    assert_eq!(hover.solves, 0, "hover must not solve layout: {hover:?}");
    assert_eq!(hover.nodes_laid_out, 0);
    assert_eq!(hover.measure_calls, 0);
    assert_eq!(hover.nodes_changed, 0);
    assert!(hover.nodes_painted > 3 * ROWS as u64, "{hover:?}");

    // Leaving is just as free.
    let leave = DomEvent::pointer_move(WIDTH - 1.0, HEIGHT - 1.0);
    root.dispatch_event_to_target(button, &leave, rect);
    let after = rig.pass(&mut root);
    assert_eq!(after.solves, 0);
    assert_eq!(after.nodes_laid_out, 0);
}

#[test]
fn a_paint_mark_never_relays_out() {
    let values = signals(4);
    let mut root = text_form(&values);
    let mut rig = Rig::new();
    rig.settle(&mut root);
    let target = root.children()[2].children()[1].as_ref();
    target.mark_dirty(Dirty::PAINT);
    let work = rig.pass(&mut root);
    assert_eq!(work.solves, 0);
    assert_eq!(work.nodes_synced, 0);
    assert_eq!(
        work.nodes_paint_dirty, 1,
        "only the marked widget: {work:?}"
    );
    assert_eq!(
        rig.pass(&mut root).nodes_paint_dirty,
        0,
        "the mark was consumed"
    );
}

// ---------------------------------------------------------------------------
// Scroll as a paint offset
// ---------------------------------------------------------------------------

#[test]
fn scrolling_relays_out_nothing_and_moves_everything() {
    let values = signals(ROWS);
    let mut root: Box<dyn Widget> = Box::new(Md3ScrollView::new(text_form_container(&values)));
    let mut rig = Rig::new();
    rig.settle(&mut root);
    let row = |root: &dyn Widget, i: usize| root.children()[0].children()[0].children()[i].id();
    let before = rig
        .boxes
        .get(&row(root.as_ref(), 30))
        .copied()
        .unwrap_or_default();
    if let Some(scroll) = root.downcast_mut::<Md3ScrollView>() {
        scroll.scroll_to(120.0);
    }
    let work = rig.pass(&mut root);
    assert_eq!(work.solves, 0, "scrolling must not solve layout: {work:?}");
    assert_eq!(work.nodes_laid_out, 0);
    assert_eq!(work.nodes_changed, 0);
    assert_eq!(work.measure_calls, 0);

    let after = rig
        .boxes
        .get(&row(root.as_ref(), 30))
        .copied()
        .unwrap_or_default();
    assert_eq!(after.x, before.x);
    assert_eq!(after.y, before.y - 120.0, "descendants moved by the offset");
    assert_eq!(after.height, before.height);

    // Keep going: wheel-like steps back and forth, never a solve.
    for step in [10.0, 250.0, 40.0, 0.0] {
        if let Some(scroll) = root.downcast_mut::<Md3ScrollView>() {
            scroll.scroll_to(step);
        }
        let work = rig.pass(&mut root);
        assert_eq!(work.solves, 0, "offset {step}: {work:?}");
    }
    let home = rig
        .boxes
        .get(&row(root.as_ref(), 30))
        .copied()
        .unwrap_or_default();
    assert_eq!(home, before);
}

#[test]
fn scrolled_content_is_hit_where_it_is_drawn() {
    let mut page = FlexContainer::col();
    for i in 0..60 {
        page.add_child(Md3Button::new(format!("Button {i}"), ButtonVariant::Text));
    }
    let mut root: Box<dyn Widget> = Box::new(Md3ScrollView::new(page));
    let mut rig = Rig::new();
    rig.settle(&mut root);
    let target = root.children()[0].children()[0].children()[30].id();
    let unscrolled = rig.boxes.get(&target).copied().unwrap_or_default();

    if let Some(scroll) = root.downcast_mut::<Md3ScrollView>() {
        scroll.scroll_to(unscrolled.y - 100.0);
    }
    rig.settle(&mut root);
    let scrolled = rig.boxes.get(&target).copied().unwrap_or_default();
    assert!((scrolled.y - 100.0).abs() < 0.01, "{scrolled:?}");
    let hit = rig.hits.iter().find(|h| h.id == target);
    assert!(
        hit.is_some_and(|h| h.rect == scrolled),
        "hit box follows the drawn box"
    );
    assert!(
        rig.text
            .iter()
            .any(|t| t.text == "Button 30" && (t.baseline_y - scrolled.y).abs() < 40.0),
        "the label is painted at the scrolled position"
    );

    // A click at the scrolled position reaches the button, at the old one it does not.
    let (x, y) = (scrolled.x + 8.0, scrolled.y + 8.0);
    let hover = DomEvent::pointer_move(x, y);
    let reached = root.dispatch_event_to_target(target, &hover, scrolled);
    assert_ne!(reached, EventResponse::Ignored);
}

// ---------------------------------------------------------------------------
// Retained engine == fresh engine, whatever happens to the tree
// ---------------------------------------------------------------------------

#[test]
fn structural_edits_keep_the_retained_tree_exact() {
    let values = signals(12);
    let mut root = text_form(&values);
    let mut rig = Rig::new();
    rig.settle(&mut root);

    // Add a row, change a style through a typed handle, drop a row: each edit
    // is followed by a pass and compared against a tree built from scratch.
    if let Some(form) = root.downcast_mut::<FlexContainer>() {
        let mut extra = FlexContainer::row();
        extra.add_child(Md3Text::new("Extra field"));
        form.add_child(extra);
    }
    rig.settle(&mut root);
    let mut twin = text_form(&values);
    if let Some(form) = twin.downcast_mut::<FlexContainer>() {
        let mut extra = FlexContainer::row();
        extra.add_child(Md3Text::new("Extra field"));
        form.add_child(extra);
    }
    assert_matches_fresh(root.as_ref(), &rig, &mut twin);

    if let Some(form) = root.downcast_mut::<FlexContainer>() {
        form.style = FlexDivStyle::col().with_gap(9.0);
    }
    let styled = rig.pass(&mut root);
    assert_eq!(
        styled.solves, 1,
        "a style change must be laid out: {styled:?}"
    );
    let mut twin = text_form(&values);
    if let Some(form) = twin.downcast_mut::<FlexContainer>() {
        form.add_child(FlexContainer::row().with_child(Md3Text::new("Extra field")));
        form.style = FlexDivStyle::col().with_gap(9.0);
    }
    assert_matches_fresh(root.as_ref(), &rig, &mut twin);

    let nodes_with_extra = rig.engine.retained_nodes();
    if let Some(form) = root.downcast_mut::<FlexContainer>() {
        form.children.truncate(6);
    }
    let shrink = rig.pass(&mut root);
    assert!(shrink.nodes_removed > 0, "{shrink:?}");
    assert!(rig.engine.retained_nodes() < nodes_with_extra);
    let mut twin = text_form(&values[..6]);
    if let Some(form) = twin.downcast_mut::<FlexContainer>() {
        form.style = FlexDivStyle::col().with_gap(9.0);
    }
    assert_matches_fresh(root.as_ref(), &rig, &mut twin);
}

#[test]
fn keyed_height_nodes_stay_clean_until_their_inputs_change() {
    let mut form = FlexContainer::col();
    for i in 0..20 {
        form.add_child(Md3TextField::new(format!("Field {i}")));
    }
    let mut root: Box<dyn Widget> = Box::new(form);
    let mut rig = Rig::new();
    rig.settle(&mut root);

    let idle = rig.pass(&mut root);
    assert_eq!(idle.solves, 0, "{idle:?}");
    assert_eq!(
        idle.nodes_changed, 0,
        "20 fields, none re-measured: {idle:?}"
    );

    if let Some(field) = root.children_mut()[7].downcast_mut::<Md3TextField>() {
        field.set_error(Some(String::from(
            "Invalid value: check the field and try again",
        )));
    }
    let work = rig.pass(&mut root);
    assert_eq!(work.solves, 1);
    assert_eq!(
        work.nodes_changed, 1,
        "only the field with the new error: {work:?}"
    );
    assert!(work.nodes_laid_out <= 3, "field + form + root: {work:?}");
    assert!(work.measure_evals <= 4, "{work:?}");
}

#[test]
fn a_new_engine_never_reuses_another_engines_memo() {
    let values = signals(8);
    let mut root = text_form(&values);
    let mut first = Rig::new();
    first.settle(&mut root);
    let expected = geometry(root.as_ref(), &first.boxes);

    // The widgets remember nodes of `first`; a second engine must lay them out itself.
    let mut second = Rig::new();
    let work = second.pass(&mut root);
    assert_eq!(work.subtrees_reused, 0, "{work:?}");
    assert_eq!(work.nodes_created, 1 + 3 * 8);
    assert_eq!(geometry(root.as_ref(), &second.boxes), expected);
}

#[test]
fn a_font_change_makes_clean_retained_text_measure_again() -> Result<(), Box<dyn std::error::Error>>
{
    use iron_engine_ui::text::layout::TextLayout;
    let values = signals(6);
    let mut root = text_form(&values);
    let mut rig = Rig::new();
    rig.settle(&mut root);
    let quiet = rig.pass(&mut root);
    assert_eq!((quiet.solves, quiet.measure_evals), (0, 0));

    // A different primary face changes every width, though no widget was marked.
    // The tests after this one may run on this thread: they get theirs back.
    let (before, index) = iron_engine_ui::text::GlyphAtlas::new(64).primary_font_bytes();
    let symbols: std::sync::Arc<[u8]> = std::sync::Arc::from(
        include_bytes!("../../../md3-icons-outlined/assets/Outlined.ttf").as_slice(),
    );
    TextLayout::set_primary_font(symbols, 0)?;
    let work = rig.pass(&mut root);
    assert_eq!(work.solves, 1, "{work:?}");
    assert!(work.measure_evals > 0, "text was measured again: {work:?}");

    // Same thread, same font: a tree built from scratch lays out identically.
    let twin_values: Vec<_> = values.iter().map(|v| Signal::new(v.get())).collect();
    let mut twin = text_form(&twin_values);
    assert_matches_fresh(root.as_ref(), &rig, &mut twin);
    TextLayout::set_primary_font(before, index)?;
    Ok(())
}

/// A widget that builds its node from a ready-made layout style.
#[derive(Debug)]
struct RawLeaf {
    id: WidgetId,
}

impl Widget for RawLeaf {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        _: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        let style = iron_engine_ui::layout::LayoutStyle {
            size: iron_engine_ui::layout::Size {
                width: iron_engine_ui::layout::Length::Points(40.0),
                height: iron_engine_ui::layout::Length::Points(20.0),
            },
            ..Default::default()
        };
        engine.new_leaf_node(style)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}

#[test]
fn ready_made_leaf_styles_are_retained_without_leaking_nodes() {
    let mut form = FlexContainer::col();
    form.add_child(Md3Text::new("before"));
    form.add_child(RawLeaf {
        id: WidgetId::next(),
    });
    form.add_child(Md3Text::new("after"));
    let mut root: Box<dyn Widget> = Box::new(form);
    let mut rig = Rig::new();
    for _ in 0..8 {
        rig.pass(&mut root);
    }
    let leaf = root.children()[1].id();
    let rect = rig.boxes.get(&leaf).copied().unwrap_or_default();
    assert_eq!((rect.width, rect.height), (40.0, 20.0));
    // The leaf is retained like any other node; nothing leaks.
    assert_eq!(rig.engine.node_count(), rig.engine.retained_nodes());
    assert!(rig.engine.stats().nodes_reused > 0);
}

/// A small model of a form, built from scratch for the reference layout.
#[derive(Clone)]
struct Model {
    values: Vec<String>,
    gap: f32,
}

fn model_tree(model: &Model) -> Box<dyn Widget> {
    let mut form = FlexContainer::new(FlexDivStyle::col().with_gap(model.gap));
    for (index, value) in model.values.iter().enumerate() {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("Field {index}")));
        row.add_child(Md3Text::new(value.clone()));
        form.add_child(row);
    }
    Box::new(form)
}

#[test]
fn a_long_edit_sequence_matches_a_from_scratch_layout_at_every_step() {
    // Deterministic pseudo-random edits: texts of any length, rows added and
    // dropped, the gap changed, the window resized.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    let words = [
        "a",
        "bb",
        "ccc dddd",
        "eeeee ffffff ggggggg",
        "h i j k l m n o p q r s t u",
    ];
    let mut model = Model {
        values: (0..9).map(|i| format!("value {i}")).collect(),
        gap: 0.0,
    };
    let mut store: Vec<Signal<String>> = model
        .values
        .iter()
        .map(|v| Signal::new(v.clone()))
        .collect();
    let mut root = text_form(&store);
    let mut rig = Rig::new();
    rig.settle(&mut root);
    let mut stats = LayoutStats::default();

    for step in 0..250 {
        match next(5) {
            0 | 1 => {
                let row = next(model.values.len());
                let text = words[next(words.len())].repeat(1 + next(3));
                model.values[row] = text.clone();
                store[row].set(text);
            }
            2 => {
                // Drop the last row, or restore one (a new signal, same text).
                if model.values.len() > 3 && next(2) == 0 {
                    model.values.pop();
                    store.pop();
                    if let Some(form) = root.downcast_mut::<FlexContainer>() {
                        form.children.pop();
                    }
                } else {
                    let index = model.values.len();
                    let text = format!("new {index}");
                    model.values.push(text.clone());
                    let mut row = FlexContainer::row();
                    row.add_child(Md3Text::new(format!("Field {index}")));
                    let signal = Signal::new(text);
                    store.push(signal);
                    row.add_child(Md3Text::new(signal));
                    if let Some(form) = root.downcast_mut::<FlexContainer>() {
                        form.add_child(row);
                    }
                }
            }
            3 => {
                model.gap = [0.0, 4.0, 12.0][next(3)];
                if let Some(form) = root.downcast_mut::<FlexContainer>() {
                    form.style = FlexDivStyle::col().with_gap(model.gap);
                }
            }
            _ => rig.width = [360.0, 800.0, 1200.0][next(3)],
        }
        root.tick(0.016);
        stats = stats.plus(rig.pass(&mut root));
        rig.settle(&mut root);

        let mut reference = Rig::new();
        reference.width = rig.width;
        let mut twin = model_tree(&model);
        reference.settle(&mut twin);
        assert_eq!(
            geometry(root.as_ref(), &rig.boxes),
            geometry(twin.as_ref(), &reference.boxes),
            "step {step}: the retained layout drifted from a from-scratch one"
        );
    }
    assert!(
        stats.subtrees_reused > 0,
        "the sequence never reused a subtree: {stats:?}"
    );
    assert!(stats.solves_skipped > 0 || stats.solves > 0);
}

// ---------------------------------------------------------------------------
// Dirty flags
// ---------------------------------------------------------------------------

#[test]
fn a_bind_marks_only_its_own_widget() {
    let (a, b) = (
        Signal::new(String::from("a")),
        Signal::new(String::from("b")),
    );
    let mut text_a = Md3Text::new(a);
    let text_b = Md3Text::new(b);
    let fixed = Md3Text::new("fixo");
    for text in [&text_a, &text_b, &fixed] {
        if let Some(flags) = text.dirty_flags() {
            flags.clear(Dirty::ALL);
        }
    }
    let flags = |w: &Md3Text| w.dirty_flags().map(DirtyFlags::get).unwrap_or_default();
    a.set("changed".into());
    assert!(flags(&text_a).contains(Dirty::LAYOUT | Dirty::TEXT | Dirty::PAINT));
    assert!(flags(&text_b).is_empty(), "other widget untouched");
    assert!(flags(&fixed).is_empty());
    text_a.tick(0.016);
    assert_eq!(text_a.text(), "changed");
}

#[test]
fn typed_mutable_access_marks_everything() {
    let mut root = text_form(&signals(2));
    let mut rig = Rig::new();
    rig.settle(&mut root);
    assert_eq!(rig.pass(&mut root).nodes_synced, 0);
    let _ = root.downcast_mut::<FlexContainer>();
    let work = rig.pass(&mut root);
    assert_eq!(
        work.solves, 0,
        "marked, re-asked, but the result is identical"
    );
    assert!(
        work.nodes_synced >= 1,
        "the marked container was laid out again: {work:?}"
    );
}

type Mutate = Box<dyn FnMut(&mut Box<dyn Widget>, usize)>;
type TimedScenario = (&'static str, fn() -> (Box<dyn Widget>, Mutate));
type CounterScenario = (&'static str, fn(bool) -> LayoutStats);

/// CPU time (p50 of 200 host frames: layout + paint traversal) of the same
/// scenarios. Time is noisy, so the retained ("after") column is asserted
/// only when `IRON_TIME_BUDGETS` is set (the battery's serial step); run it in
/// release:
/// `cargo test --release -p iron-engine-ui --test perf timing_table -- --nocapture`.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn timing_table() {
    fn p50(retained: bool, build: fn() -> (Box<dyn Widget>, Mutate)) -> f64 {
        let (mut root, mut mutate) = build();
        let mut rig = Rig::with_retention(retained);
        rig.settle(&mut root);
        let mut samples = Vec::new();
        for i in 0..200 {
            mutate(&mut root, i);
            root.tick(0.016);
            let start = Instant::now();
            rig.pass(&mut root);
            samples.push(start.elapsed().as_secs_f64() * 1e6);
        }
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    }
    let scenarios: [TimedScenario; 4] = [
        ("frame with no change (100 fields)", || {
            (text_form(&signals(ROWS)), Box::new(|_, _| {}))
        }),
        ("text: 1 of 100 fields changes", || {
            let values = signals(ROWS);
            let root = text_form(&values);
            let mutate: Mutate = Box::new(move |_, i| {
                values[57].set(format!("text number {i} that changes every frame"));
            });
            (root, mutate)
        }),
        ("hover: button 40 of 100", || {
            let mut root = mixed_form(&signals(ROWS));
            let button = root.children()[40].children()[1].id();
            let mutate: Mutate = Box::new(move |root, i| {
                let rect = LayoutRect::new(10.0, 10.0, 80.0, 40.0);
                let x = if i % 2 == 0 { 20.0 } else { 500.0 };
                root.dispatch_event_to_target(button, &DomEvent::pointer_move(x, 20.0), rect);
            });
            let _ = &mut root;
            (root, mutate)
        }),
        ("scroll: 100 rows", || {
            let root: Box<dyn Widget> =
                Box::new(Md3ScrollView::new(text_form_container(&signals(ROWS))));
            let mutate: Mutate = Box::new(|root, i| {
                if let Some(scroll) = root.downcast_mut::<Md3ScrollView>() {
                    scroll.scroll_to((i % 50) as f32 * 7.0);
                }
            });
            (root, mutate)
        }),
    ];
    // The retained frame costs about 35 us (no change), 105 us (one of 100
    // fields changes), 29 us (hover) and 49 us (scroll) (release, Windows);
    // the limits leave room for a slower run.
    let limits = [90.0, 270.0, 75.0, 125.0];
    let mut over = Vec::new();
    for ((name, build), limit) in scenarios.into_iter().zip(limits) {
        let (before, after) = (p50(false, build), p50(true, build));
        println!("{name:<34} | before {before:>8.1} us | after {after:>8.1} us");
        if after >= limit {
            over.push(format!("{name}: {after:.1} us (limit {limit})"));
        }
    }
    if crate::support::time_budgets() {
        assert!(over.is_empty(), "over budget: {over:#?}");
    }
}

/// Prints the before/after table.
/// Run with `cargo test -p iron-engine-ui --test revision_8_r826 counter_table -- --nocapture --ignored`.
#[test]
#[ignore = "prints the table of the RESUMO; assertions live in the tests above"]
fn counter_table() {
    fn row(name: &str, legacy: LayoutStats, retained: LayoutStats) {
        let cols = |s: LayoutStats| {
            format!(
                "{:>6} {:>6} {:>6} {:>6} {:>6}",
                s.solves, s.nodes_laid_out, s.measure_evals, s.nodes_synced, s.subtrees_reused
            )
        };
        println!("{name:<34} | {} | {}", cols(legacy), cols(retained));
    }
    println!(
        "{:<34} | {:^34} | {:^34}",
        "scenario", "before (set_retention(false))", "after (retained)"
    );
    println!(
        "{:<34} | {:>6} {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6} {:>6} {:>6}",
        "",
        "solve",
        "laidout",
        "measur",
        "synced",
        "reused",
        "solve",
        "laidout",
        "measur",
        "synced",
        "reused"
    );
    let scenarios: [CounterScenario; 4] = [
        ("text: 1 of 100 fields (text only)", |retained| {
            let values = signals(ROWS);
            let mut root = text_form(&values);
            let mut rig = Rig::with_retention(retained);
            rig.settle(&mut root);
            values[57].set("a text much longer than the previous one".into());
            root.tick(0.016);
            rig.pass(&mut root)
        }),
        ("text: 1 of 100 fields (with buttons)", |retained| {
            let labels = signals(ROWS);
            let mut root = mixed_form(&labels);
            let mut rig = Rig::with_retention(retained);
            rig.settle(&mut root);
            labels[57].set("a label much longer than the previous one".into());
            root.tick(0.016);
            rig.pass(&mut root)
        }),
        ("hover: button 40 of 100", |retained| {
            let labels = signals(ROWS);
            let mut root = mixed_form(&labels);
            let mut rig = Rig::with_retention(retained);
            rig.settle(&mut root);
            let button = root.children()[40].children()[1].id();
            let rect = rig.boxes.get(&button).copied().unwrap_or_default();
            let event = DomEvent::pointer_move(rect.x + 4.0, rect.y + 4.0);
            root.dispatch_event_to_target(button, &event, rect);
            root.tick(0.016);
            rig.pass(&mut root)
        }),
        ("scroll: 120 dp over 100 rows", |retained| {
            let mut root: Box<dyn Widget> =
                Box::new(Md3ScrollView::new(text_form_container(&signals(ROWS))));
            let mut rig = Rig::with_retention(retained);
            rig.settle(&mut root);
            if let Some(scroll) = root.downcast_mut::<Md3ScrollView>() {
                scroll.scroll_to(120.0);
            }
            rig.pass(&mut root)
        }),
    ];
    for (name, run) in scenarios {
        row(name, run(false), run(true));
    }
}

/// Cost of one host frame (layout + paint traversal, with
/// the paint cache a host has) on a form of 1,000 rows, 3,001 widgets: the
/// first frame, then the p50 of 200 frames under each kind of change, with
/// the work the engine counted per frame. Time is noisy, so the p50 is
/// asserted only when `IRON_TIME_BUDGETS` is set (the battery's serial step);
/// the first frame (15% spread between runs) is not. Run it in release:
/// `cargo test --release -p iron-engine-ui --test perf frame_cost_table -- --nocapture`.
///
/// The root is as wide as its content, so the text that changes also
/// changes the width of every row: that scenario is "one change that moves
/// everything", not "one text repainted".
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn frame_cost_table() {
    const N: usize = 1000;
    const FRAMES: usize = 200;
    let scenarios: [TimedScenario; 5] = [
        // The same hover with one effect group (a half-transparent
        // text) somewhere in the tree: what a frame costs when the tree
        // asks for ordered paint.
        ("hover on 1 button, 1 effect", || {
            let mut root = mixed_form(&signals(N));
            let button = root.children()[N / 2].children()[1].id();
            if let Some(form) = root.downcast_mut::<FlexContainer>() {
                form.add_child(
                    Md3Transform::new(
                        iron_engine_ui::render::Affine2::IDENTITY,
                        Md3Text::new("half transparent"),
                    )
                    .with_opacity(0.5),
                );
            }
            let mutate: Mutate = Box::new(move |root, i| {
                let rect = LayoutRect::new(10.0, 10.0, 80.0, 40.0);
                let x = if i % 2 == 0 { 20.0 } else { 500.0 };
                root.dispatch_event_to_target(button, &DomEvent::pointer_move(x, 20.0), rect);
            });
            (root, mutate)
        }),
        ("no change", || {
            (text_form(&signals(N)), Box::new(|_, _| {}))
        }),
        ("1 text changes (width of everything)", || {
            let values = signals(N);
            let root = text_form(&values);
            let mutate: Mutate = Box::new(move |_, i| {
                values[N / 2].set(format!("text number {i} that changes every frame"));
            });
            (root, mutate)
        }),
        ("hover on 1 button", || {
            let mut root = mixed_form(&signals(N));
            let button = root.children()[N / 2].children()[1].id();
            let mutate: Mutate = Box::new(move |root, i| {
                let rect = LayoutRect::new(10.0, 10.0, 80.0, 40.0);
                let x = if i % 2 == 0 { 20.0 } else { 500.0 };
                root.dispatch_event_to_target(button, &DomEvent::pointer_move(x, 20.0), rect);
            });
            let _ = &mut root;
            (root, mutate)
        }),
        ("scroll", || {
            let root: Box<dyn Widget> =
                Box::new(Md3ScrollView::new(text_form_container(&signals(N))));
            let mutate: Mutate = Box::new(|root, i| {
                if let Some(scroll) = root.downcast_mut::<Md3ScrollView>() {
                    scroll.scroll_to((i % 50) as f32 * 7.0);
                }
            });
            (root, mutate)
        }),
    ];
    println!(
        "{:<32} {:>10} {:>10} | per frame: {:>7} {:>9} {:>8} {:>8}",
        "scenario", "1st frame", "p50", "solves", "layout us", "painted", "generated"
    );
    let mut over = Vec::new();
    for (name, build) in scenarios {
        let (mut root, mut mutate) = build();
        let mut rig = Rig::new();
        let mut cache = iron_engine_ui::core::paint_cache::PaintCache::new();
        let mut frame = |rig: &mut Rig, root: &mut Box<dyn Widget>| {
            let before = rig.engine.stats();
            let mut output = RenderOutput::new(
                &mut rig.instances,
                &mut rig.text,
                &mut rig.overlay_instances,
                &mut rig.overlay_text,
                &mut rig.hits,
                &mut rig.boxes,
            );
            output.paint_cache = Some(&mut cache);
            output.ordered_effects_only = true;
            render_widget_tree(
                root,
                &mut rig.engine,
                &CssContext::new(rig.width, HEIGHT),
                &rig.theme,
                rig.width,
                HEIGHT,
                &mut output,
            );
            (
                rig.engine.stats().since(before),
                cache.stats().widgets_generated,
                rig.engine.last_layout_ms * 1e3,
            )
        };
        let start = Instant::now();
        frame(&mut rig, &mut root);
        let first = start.elapsed().as_secs_f64() * 1e6;
        for _ in 0..6 {
            root.tick(0.016);
            frame(&mut rig, &mut root);
        }
        let mut layout_us = 0.0;
        let mut work = LayoutStats::default();
        let mut samples = Vec::new();
        let (_, generated_before, _) = frame(&mut rig, &mut root);
        let mut generated = generated_before;
        for i in 0..FRAMES {
            mutate(&mut root, i);
            root.tick(0.016);
            let start = Instant::now();
            let (stats, total, layout) = frame(&mut rig, &mut root);
            samples.push(start.elapsed().as_secs_f64() * 1e6);
            layout_us += layout;
            work = work.plus(stats);
            generated = total;
        }
        samples.sort_by(f64::total_cmp);
        let frames = FRAMES as u64;
        // The p50 is about 252 us (hover, with an effect group), 3 us (no
        // change), 877 us (one text changes the width of everything), 143 us
        // (hover) and 419 us (scroll) (release, Windows); the limits leave
        // room for a slower run.
        let limit = match name {
            "hover on 1 button, 1 effect" => 640.0,
            "no change" => 8.0,
            "1 text changes (width of everything)" => 2_200.0,
            "hover on 1 button" => 360.0,
            _ => 1_050.0,
        };
        if samples[FRAMES / 2] >= limit {
            over.push(format!(
                "{name}: p50 {:.1} us (limit {limit})",
                samples[FRAMES / 2]
            ));
        }
        println!(
            "{:<32} {:>10.0} {:>10.1} | per frame: {:>7} {:>9.1} {:>8} {:>8}",
            name,
            first,
            samples[FRAMES / 2],
            work.solves / frames,
            layout_us / FRAMES as f64,
            work.nodes_painted / frames,
            (generated - generated_before) / frames,
        );
    }
    if crate::support::time_budgets() {
        assert!(over.is_empty(), "over budget: {over:#?}");
    }
}

/// One host frame with the paint cache a host has; returns how many widgets
/// drew in it.
fn cached_frame(
    rig: &mut Rig,
    cache: &mut iron_engine_ui::core::paint_cache::PaintCache,
    root: &mut Box<dyn Widget>,
) -> u64 {
    let before = cache.stats().widgets_rendered;
    let mut output = RenderOutput::new(
        &mut rig.instances,
        &mut rig.text,
        &mut rig.overlay_instances,
        &mut rig.overlay_text,
        &mut rig.hits,
        &mut rig.boxes,
    );
    output.paint_cache = Some(cache);
    output.ordered_effects_only = true;
    render_widget_tree(
        root,
        &mut rig.engine,
        &CssContext::new(rig.width, HEIGHT),
        &rig.theme,
        rig.width,
        HEIGHT,
        &mut output,
    );
    cache.stats().widgets_rendered - before
}

fn scrolled_form(rows: usize) -> Box<dyn Widget> {
    Box::new(Md3ScrollView::new(text_form_container(&signals(rows))))
}

fn scroll_to(root: &mut Box<dyn Widget>, offset: f32) {
    if let Some(scroll) = root.downcast_mut::<Md3ScrollView>() {
        scroll.scroll_to(offset);
    }
}

/// Scrolling a long form draws the rows near the viewport, not the
/// whole form. 1,000 rows of 24 points in a window of 600: about 25 rows on
/// screen, and the margin kept around the clip for shadows and outlines.
#[test]
fn scrolling_draws_only_what_is_near_the_viewport() {
    const N: usize = 1000;
    let mut root = scrolled_form(N);
    let mut rig = Rig::new();
    let mut cache = iron_engine_ui::core::paint_cache::PaintCache::new();
    for _ in 0..4 {
        root.tick(0.016);
        cached_frame(&mut rig, &mut cache, &mut root);
    }
    scroll_to(&mut root, 3000.0);
    root.tick(0.016);
    let drawn = cached_frame(&mut rig, &mut cache, &mut root);
    assert!(
        drawn < 150,
        "{drawn} widgets drew in a scroll frame of {} widgets",
        3 * N + 2
    );
    // Every widget is still in the box map, drawn or not.
    assert!(rig.boxes.len() > 3 * N, "{} boxes", rig.boxes.len());
}

fn intersects(bounds: [f32; 4], clip: [f32; 4]) -> bool {
    clip[2] > 0.0
        && clip[3] > 0.0
        && bounds[0] < clip[0] + clip[2]
        && bounds[0] + bounds[2] > clip[0]
        && bounds[1] < clip[1] + clip[3]
        && bounds[1] + bounds[3] > clip[1]
}

/// Leaving out what is outside the clip changes nothing that shows.
/// The same scrolled form is painted with the culling off and on: everything
/// drawn with it on was drawn with it off, in the same order, and nothing
/// that reaches inside its clip was left out. Boxes and hit boxes are equal.
#[test]
fn culling_leaves_out_only_what_does_not_show() {
    const N: usize = 300;
    let paint = |culling: bool| {
        let mut root = scrolled_form(N);
        let mut rig = Rig::new();
        iron_engine_ui::core::widget::set_paint_culling(culling);
        rig.pass(&mut root);
        scroll_to(&mut root, 1234.0);
        root.tick(0.016);
        rig.pass(&mut root);
        let mut boxes: Vec<(u64, [u32; 4])> = rig
            .boxes
            .iter()
            .map(|(id, r)| {
                (
                    id.0,
                    [
                        r.x.to_bits(),
                        r.y.to_bits(),
                        r.width.to_bits(),
                        r.height.to_bits(),
                    ],
                )
            })
            .collect();
        boxes.sort_unstable();
        let hits: Vec<_> = rig
            .hits
            .iter()
            .map(|h| (h.rect.x.to_bits(), h.rect.y.to_bits(), h.clip.y.to_bits()))
            .collect();
        iron_engine_ui::core::widget::set_paint_culling(true);
        (
            rig.instances.clone(),
            rig.text.clone(),
            boxes.len(),
            hits.len(),
        )
    };
    let (all, all_text, all_boxes, all_hits) = paint(false);
    let (kept, kept_text, kept_boxes, kept_hits) = paint(true);
    assert_eq!((all_boxes, all_hits), (kept_boxes, kept_hits));
    assert!(
        kept_text.len() < all_text.len(),
        "{} of {} texts",
        kept_text.len(),
        all_text.len()
    );

    // `kept` is `all` without some instances, in the same order.
    let mut rest = kept.iter().peekable();
    for instance in &all {
        if rest
            .peek()
            .is_some_and(|k| k.bounds == instance.bounds && k.bg_color == instance.bg_color)
        {
            rest.next();
        } else {
            assert!(
                !intersects(instance.bounds, instance.clip_bounds),
                "left out although it shows: {:?} in {:?}",
                instance.bounds,
                instance.clip_bounds
            );
        }
    }
    assert!(
        rest.next().is_none(),
        "something drew only with the culling on"
    );

    // The texts: the same, minus those whose baseline is outside the clip.
    let mut rest = kept_text.iter().peekable();
    for text in &all_text {
        if rest
            .peek()
            .is_some_and(|k| k.x == text.x && k.baseline_y == text.baseline_y)
        {
            rest.next();
        } else {
            let clip = text.clip_bounds;
            assert!(
                clip[2] <= 0.0
                    || clip[3] <= 0.0
                    || text.baseline_y < clip[1] - 8.0
                    || text.baseline_y > clip[1] + clip[3] + 40.0,
                "a text left out although it shows: baseline {} in {clip:?}",
                text.baseline_y
            );
        }
    }
    assert!(rest.next().is_none());
}
