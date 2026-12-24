//! Rows that move keep their work: removing, adding or moving a row of a
//! long list lays out that row and the list, not the rows after it, and a
//! scroll does not visit the rows out of sight. Whatever is skipped, the
//! result is the one of an engine that remembers nothing.
// Test code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use iron_engine_core::core::dirty::Retained;
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::paint_cache::{PaintCache, PaintStats};
use iron_engine_core::core::widget::{render_widget_tree, RenderOutput, TextDrawCommand};
use iron_engine_core::layout::{LayoutEngine, LayoutStats, NodeId};
use iron_engine_core::scene::BoxStyle;
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::css::{CssValue, FlexDivStyle};
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::motion::GestureObserver;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::instance::GpuPrimitiveInstance;
use iron_engine_ui::widgets::scroll::{ScrollItem, StickyEdge};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 300.0;

#[derive(Clone, Debug, Default, PartialEq)]
struct Row {
    id: u64,
    label: String,
    /// Texts in the row: rows do not all have as many nodes.
    parts: usize,
    selected: bool,
}

fn row(id: u64) -> Row {
    Row {
        id,
        label: format!("row {id}"),
        parts: 1 + (id % 3) as usize,
        selected: false,
    }
}

fn build(row: &Row) -> Box<dyn Widget> {
    Box::new(line(row))
}

/// The widget of a row that changed follows it: its look, its texts, and
/// other widgets inside when it has more or fewer parts.
fn update(row: &Row, widget: &mut dyn Widget) {
    let Some(old) = widget.as_any_mut().downcast_mut::<FlexContainer>() else {
        return;
    };
    old.set_box_style(
        row.selected
            .then(|| BoxStyle::new().background(Argb::from_u32(0xFF33_6699))),
    );
    if old.children.len() != row.parts + 1 {
        old.children = line(row).children;
        return;
    }
    for (part, child) in old.children.iter().take(row.parts).enumerate() {
        if let Some(text) = child.as_any().downcast_ref::<Md3Text>() {
            text.set_text(format!("{} {part}", row.label));
        }
    }
}

fn line(row: &Row) -> FlexContainer {
    let mut style = FlexDivStyle::row();
    style.flex_shrink = 0.0;
    style.min_height = CssValue::Dp(20.0 + (row.id % 4) as f32 * 7.0);
    let mut line = FlexContainer::new(style);
    for part in 0..row.parts {
        line.add_child(Md3Text::new(format!("{} {part}", row.label)));
    }
    line.add_child(
        Md3Interaction::new(Md3Text::new("x"))
            .with_focusable(true)
            .with_on_click(|| {}),
    );
    line
}

/// One list in a scroll view, with a text before and one after it.
struct Page {
    root: Box<dyn Widget>,
    rows: Signal<Vec<Row>>,
    engine: LayoutEngine,
    cache: Option<PaintCache>,
    theme: ThemeManager,
    instances: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    over: (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>),
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
}

impl Page {
    fn new(count: u64, remembers: bool) -> Self {
        let rows = Signal::new_unscoped((0..count).map(row).collect::<Vec<_>>());
        let page = FlexContainer::col()
            .with_child(Md3Text::new("before"))
            .with_child(KeyedList::new(rows, |row: &Row| row.id, build).with_update(update))
            .with_child(Md3Text::new("after"));
        Self {
            root: Box::new(Md3ScrollView::new(page)),
            rows,
            engine: LayoutEngine::new(),
            cache: remembers.then(PaintCache::new),
            theme: ThemeManager::default(),
            instances: Vec::new(),
            text: Vec::new(),
            over: Default::default(),
            hits: Vec::new(),
            boxes: LayoutBoxes::default(),
        }
    }

    fn scroll(&mut self, y: f32) {
        if let Some(view) = self.root.as_any_mut().downcast_mut::<Md3ScrollView>() {
            view.scroll_to(y);
        }
    }

    /// One frame; the work it took.
    fn frame(&mut self) -> (LayoutStats, PaintStats) {
        if self.cache.is_none() {
            self.engine = LayoutEngine::new();
        }
        let before = (
            self.engine.stats(),
            self.cache
                .as_ref()
                .map(PaintCache::stats)
                .unwrap_or_default(),
        );
        self.root.tick(1.0 / 60.0);
        let ctx = CssContext::new(WIDTH, HEIGHT).with_ui_metrics(self.theme.ui_metrics());
        let mut output = RenderOutput::new(
            &mut self.instances,
            &mut self.text,
            &mut self.over.0,
            &mut self.over.1,
            &mut self.hits,
            &mut self.boxes,
        );
        output.ordered_effects_only = true;
        output.paint_cache = self.cache.as_mut();
        render_widget_tree(
            &mut self.root,
            &mut self.engine,
            &ctx,
            &self.theme,
            WIDTH,
            HEIGHT,
            &mut output,
        );
        (
            self.engine.stats().since(before.0),
            (self
                .cache
                .as_ref()
                .map(PaintCache::stats)
                .unwrap_or_default())
            .since(before.1),
        )
    }

    /// The box of every widget in tree order (ids differ between two pages).
    fn all_boxes(&self) -> Vec<Option<LayoutRect>> {
        fn walk(widget: &dyn Widget, page: &Page, out: &mut Vec<Option<LayoutRect>>) {
            out.push(page.boxes.get(&widget.id()).copied());
            for child in widget.children() {
                walk(child.as_ref(), page, out);
            }
        }
        let mut out = Vec::new();
        walk(self.root.as_ref(), self, &mut out);
        out
    }
}

fn close(a: LayoutRect, b: LayoutRect) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < 0.02;
    near(a.x, b.x) && near(a.y, b.y) && near(a.width, b.width) && near(a.height, b.height)
}

/// What one frame left, to compare two pages run one after the other: on
/// one thread a page that starts from nothing would wake the other's ticks.
struct Frame {
    widgets: Vec<Option<LayoutRect>>,
    boxes: usize,
    hits: Vec<WidgetHitBox>,
    instances: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
}

impl Page {
    fn taken(&self) -> Frame {
        Frame {
            widgets: self.all_boxes(),
            boxes: self.boxes.len(),
            hits: self.hits.clone(),
            instances: self.instances.clone(),
            text: self.text.clone(),
        }
    }
}

fn assert_same(kept: &Frame, fresh: &Frame, step: &str) {
    assert_eq!(kept.widgets.len(), fresh.widgets.len(), "{step}: widgets");
    for (i, pair) in kept.widgets.iter().zip(&fresh.widgets).enumerate() {
        let same = matches!(pair, (Some(a), Some(b)) if close(*a, *b));
        assert!(same, "{step}: box {i}: {pair:?}");
    }
    assert_eq!(kept.boxes, fresh.boxes, "{step}: stale boxes");
    assert_eq!(kept.hits.len(), fresh.hits.len(), "{step}: hit boxes");
    for (a, b) in kept.hits.iter().zip(&fresh.hits) {
        assert!(
            close(a.rect, b.rect),
            "{step}: hit {:?} {:?}",
            a.rect,
            b.rect
        );
        let empty = a.clip.is_empty() && b.clip.is_empty();
        assert!(
            empty || close(a.clip, b.clip),
            "{step}: {:?} {:?}",
            a.clip,
            b.clip
        );
        assert_eq!(a.is_focusable, b.is_focusable, "{step}");
    }
    // What is on screen is the same to the bit.
    assert_eq!(kept.instances, fresh.instances, "{step}: instances");
    let differs = kept.text.iter().zip(&fresh.text).find(|(a, b)| a != b);
    assert!(differs.is_none(), "{step}: text {differs:?}");
    assert_eq!(kept.text.len(), fresh.text.len(), "{step}: texts");
}

#[test]
fn removing_a_row_lays_out_the_list_and_not_the_rows_after_it() {
    let mut page = Page::new(300, true);
    page.frame();
    page.frame();
    let nodes = page.engine.retained_nodes();
    for (what, edit) in [
        (
            "remove",
            (|rows: &mut Vec<Row>| drop(rows.remove(5))) as fn(&mut Vec<Row>),
        ),
        ("insert", |rows| rows.insert(5, row(1000))),
        ("to the end", |rows| {
            let first = rows.remove(0);
            rows.push(first);
        }),
        ("swap", |rows| rows.swap(1, 250)),
    ] {
        page.rows.update(edit);
        let (layout, _) = page.frame();
        assert!(layout.nodes_laid_out < 20, "{what}: {layout:?}");
        assert!(layout.nodes_synced < 20, "{what}: {layout:?}");
        assert!(layout.measure_calls < 20, "{what}: {layout:?}");
    }
    assert!(page.engine.retained_nodes() < nodes + 20, "nodes released");
    assert_eq!(page.engine.node_count(), page.engine.retained_nodes());
}

#[test]
fn a_scroll_does_not_visit_the_rows_out_of_sight() {
    let mut page = Page::new(300, true);
    page.frame();
    page.scroll(900.0);
    page.frame();
    page.scroll(930.0);
    let (layout, paint) = page.frame();
    let widgets = page.boxes.len() as u64;
    // One visit per row, plus the inside of those in sight or near it, plus
    // the few whose turn it is to be walked again.
    assert!(layout.nodes_painted < 300 + 150, "{layout:?} of {widgets}");
    assert!(paint.widgets_rendered < 150, "{paint:?}");
    assert!(paint.widgets_culled > widgets / 2, "{paint:?}");
}

/// A row wider than the page scrolls on its own and has a scrollbar: out of
/// sight it is moved like any other.
#[test]
fn a_scroll_does_not_visit_wide_rows_out_of_sight() {
    let mut page = Page::new(300, true);
    page.rows.update(|rows| {
        for row in rows {
            row.label = "a label that is a good deal wider than a page this narrow".into();
        }
    });
    // The new labels are laid out, and the bars they bring come to rest.
    for _ in 0..8 {
        page.frame();
    }
    page.scroll(900.0);
    page.frame();
    page.scroll(930.0);
    let (layout, paint) = page.frame();
    let widgets = page.boxes.len() as u64;
    assert!(layout.nodes_painted < 300 + 150, "{layout:?} of {widgets}");
    assert!(paint.widgets_culled > widgets / 2, "{paint:?}");
}

/// The list among what does care where it is: a header that sticks, a view
/// and a container that scroll on their own, a wrapper that shares its id.
fn rich_page(rows: Signal<Vec<Row>>) -> Box<dyn Widget> {
    let texts = |name: &str, count: usize| {
        let mut style = FlexDivStyle::col();
        style.flex_shrink = 0.0;
        (0..count).fold(FlexContainer::new(style), |column, i| {
            column.with_child(Md3Text::new(format!("{name} {i}")))
        })
    };
    let mut fixed = FlexDivStyle::col().with_height(CssValue::Dp(90.0));
    fixed.flex_shrink = 0.0;
    let mut scrolls = fixed.clone();
    scrolls.overflow = iron_engine_ui::css::Overflow::Auto;
    Box::new(Md3ScrollView::new(
        FlexContainer::col()
            .with_child(Md3Text::new("before"))
            .with_child(
                ScrollItem::new(Md3Interaction::new(Md3Text::new("header")).with_focusable(true))
                    .with_sticky(StickyEdge::Top),
            )
            .with_child(
                FlexContainer::new(fixed).with_child(Md3ScrollView::new(texts("nested", 12))),
            )
            .with_child(ScrollItem::new(texts("item", 3)))
            .with_child(FlexContainer::new(scrolls).with_child(texts("auto", 12)))
            .with_child(Md3Inplace::new("name"))
            .with_child(KeyedList::new(rows, |row: &Row| row.id, build).with_update(update))
            .with_child(Md3Text::new("after")),
    ))
}

/// How many boxes a [`Probe`] was given, and the last one.
type Seen = Rc<Cell<(u32, LayoutRect)>>;

/// Counts the boxes it is given and keeps the last.
#[derive(Debug)]
struct Probe {
    id: WidgetId,
    ignores: bool,
    retained: Retained,
    seen: Seen,
}

impl Widget for Probe {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }
    fn ignores_position(&self) -> bool {
        self.ignores
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(50.0))
            .with_height(CssValue::Dp(700.0));
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        let rect = boxes.get(&self.id).copied().unwrap_or_default();
        self.seen.set((self.seen.get().0 + 1, rect));
    }
}

/// A widget that says nothing gets its box on every layout; one that says its
/// place makes no difference is left alone by a scroll, until it changes.
#[test]
fn only_who_ignores_its_place_misses_a_scroll() {
    let probe = |ignores| {
        let (seen, retained) = (Rc::new(Cell::default()), Retained::new());
        let marks = retained.handle();
        let leaf = Probe {
            id: WidgetId::next(),
            ignores,
            retained,
            seen: seen.clone(),
        };
        (FlexContainer::col().with_child(leaf), seen, marks)
    };
    let ((still, still_seen, marks), (asks, asks_seen, _)) = (probe(true), probe(false));
    let mut page = Page::new(3, true);
    page.root = Box::new(Md3ScrollView::new(
        FlexContainer::col().with_child(still).with_child(asks),
    ));
    page.frame();
    page.frame();
    let start = asks_seen.get().1.y;
    let calls = still_seen.get().0;
    for step in 1..=10_u32 {
        let before = asks_seen.get().0;
        page.scroll(step as f32 * 7.0);
        page.frame();
        assert!(asks_seen.get().0 > before, "step {step}");
        let y = asks_seen.get().1.y;
        assert!(
            (start - y - step as f32 * 7.0).abs() < 0.02,
            "step {step}: {y}"
        );
    }
    assert_eq!(still_seen.get().0, calls, "it only moved");
    marks.mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
    page.frame();
    assert!(still_seen.get().0 > calls, "it was laid out again");
}

/// A change of one row visits that row; the others, which it left as they
/// were or only moved, are not handed their boxes again.
#[test]
fn a_change_of_one_row_leaves_the_others_alone() {
    let seen: Rc<RefCell<HashMap<u64, Seen>>> = Rc::default();
    let mut page = Page::new(300, true);
    let made = seen.clone();
    let probed = move |row: &Row| {
        let seen = Rc::new(Cell::default());
        made.borrow_mut().insert(row.id, Rc::clone(&seen));
        let leaf = Probe {
            id: WidgetId::next(),
            ignores: true,
            retained: Retained::new(),
            seen,
        };
        Box::new(FlexContainer::col().with_child(leaf)) as Box<dyn Widget>
    };
    let list = KeyedList::new(page.rows, |row: &Row| row.id, probed).with_update(|row, widget| {
        if let Some(own) = widget.as_any_mut().downcast_mut::<FlexContainer>() {
            own.style.min_height = CssValue::Dp(if row.selected { 900.0 } else { 0.0 });
            own.children[0].mark_dirty(iron_engine_core::core::dirty::Dirty::LAYOUT);
        }
    });
    page.root = Box::new(Md3ScrollView::new(FlexContainer::col().with_child(list)));
    page.frame();
    page.frame();
    let counts = || -> HashMap<u64, u32> {
        let seen = seen.borrow();
        seen.iter().map(|(id, seen)| (*id, seen.get().0)).collect()
    };
    for (what, edit, visited) in [
        (
            "label",
            (|rows: &mut Vec<Row>| rows[7].label = "other".into()) as fn(&mut Vec<Row>),
            vec![7],
        ),
        ("size", |rows| rows[7].selected = true, vec![7]),
        ("swap", |rows| rows.swap(1, 250), vec![]),
        ("remove", |rows| drop(rows.remove(5)), vec![]),
        ("insert", |rows| rows.insert(5, row(1000)), vec![1000]),
    ] {
        let before = counts();
        page.rows.update(edit);
        page.frame();
        let mut told: Vec<_> = counts().into_iter().collect();
        told.retain(|(id, count)| before.get(id) != Some(count));
        let told: Vec<u64> = told.into_iter().map(|(id, _)| id).collect();
        assert_eq!(told, visited, "{what}");
    }
}

/// A panel that nobody touched starts to scroll because what is above it
/// grew: from then on its place matters to it, and what it said before does
/// not count.
#[test]
fn a_panel_squeezed_into_scrolling_is_visited_again() {
    let run = |remembers: bool| {
        let mut style = FlexDivStyle::col();
        style.overflow = iron_engine_ui::css::Overflow::Auto;
        style.min_height = CssValue::Dp(0.0);
        let panel = (0..6).fold(FlexContainer::new(style), |panel, i| {
            panel.with_child(Md3Text::new(format!("line {i}")))
        });
        let mut page = Page::new(3, remembers);
        page.root = Box::new(
            FlexContainer::new(
                FlexDivStyle::col()
                    .with_width(CssValue::Dp(300.0))
                    .with_height(CssValue::Dp(200.0)),
            )
            .with_child(Md3Text::new("above"))
            .with_child(panel)
            .with_child(Md3Text::new("below")),
        );
        let set = |page: &Page, index: usize, value: String| {
            let text = page.root.children()[index].as_any();
            if let Some(text) = text.downcast_ref::<Md3Text>() {
                text.set_text(value);
            }
        };
        let mut frames = Vec::new();
        for step in 0..9 {
            match step {
                3 => set(&page, 0, "a\nb\nc\nd\ne".into()),
                2 | 4 | 6 | 8 => set(&page, 2, format!("below {step}")),
                5 | 7 => {
                    let panel = page.root.children_mut()[1].as_mut();
                    let id = panel.id();
                    let rect = page.boxes[&id];
                    let wheel = DomEvent::with_coords(
                        DomEventKind::Wheel {
                            delta_x: 0.0,
                            delta_y: -20.0,
                        },
                        rect.x + 5.0,
                        rect.y + 5.0,
                    );
                    panel.dispatch_event_to_target(id, &wheel, rect);
                }
                _ => {}
            }
            // The wheel glides to where it goes.
            for _ in 0..40 {
                page.frame();
            }
            frames.push(page.taken());
        }
        let panel = page.root.children()[1].as_any();
        let panel = panel.downcast_ref::<FlexContainer>();
        let offset = panel.map_or(0.0, |panel| panel.scroll_offset().1);
        assert!(offset > 0.0, "the panel was scrolled");
        frames
    };
    for (step, (a, b)) in run(true).iter().zip(&run(false)).enumerate() {
        assert_same(a, b, &format!("step {step}"));
    }
}

/// Asks for a second pass whenever it is told to.
#[derive(Debug)]
struct Twice {
    inner: FlexContainer,
    again: Rc<Cell<bool>>,
}

impl Widget for Twice {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.inner.layout(engine, ctx)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn prepare_layout(&mut self, _: &LayoutBoxes) -> bool {
        self.again.take()
    }
}

/// What is laid out in the first pass of a frame is handed its box, though
/// the second pass, asked by another widget, finds it done.
#[test]
fn a_second_pass_does_not_hide_what_the_first_laid_out() {
    let (seen, retained, again) = (Rc::new(Cell::default()), Retained::new(), Rc::default());
    let marks = retained.handle();
    let leaf = Probe {
        id: WidgetId::next(),
        ignores: true,
        retained,
        seen: Rc::clone(&seen),
    };
    let twice = Twice {
        inner: FlexContainer::col(),
        again: Rc::clone(&again),
    };
    let mut page = Page::new(3, true);
    page.root = Box::new(
        FlexContainer::col()
            .with_child(Md3ScrollView::new(FlexContainer::col().with_child(leaf)))
            .with_child(twice),
    );
    page.frame();
    page.frame();
    for _ in 0..3 {
        let before = seen.get().0;
        marks.mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
        again.set(true);
        page.frame();
        assert!(!again.get() && page.engine.stabilization.solves == 2);
        assert!(seen.get().0 > before);
    }
}

/// A view built again in the place of an equal one, with the same ids, is
/// not taken for it: what is new inside is measured and can scroll.
#[test]
fn a_view_that_takes_the_place_of_another_is_visited() {
    let builds = Signal::new_unscoped(0_u32);
    let row = || {
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(100.0))
            .with_height(CssValue::Dp(30.0));
        style.flex_shrink = 0.0;
        style.overflow = iron_engine_ui::css::Overflow::Auto;
        let mut wide = FlexDivStyle::row().with_width(CssValue::Dp(400.0));
        wide.flex_shrink = 0.0;
        FlexContainer::new(style).with_child(FlexContainer::new(wide))
    };
    let side = Md3ScrollView::new(FlexContainer::col().with_child(Md3Text::new("side")));
    let mut page = Page::new(3, true);
    page.root = Box::new(
        FlexContainer::row()
            .with_child(DynamicView::new(
                move || builds.get(),
                move |_| {
                    vec![Box::new(Md3ScrollView::new(
                        FlexContainer::col().with_child(row()),
                    ))]
                },
            ))
            .with_child(side),
    );
    fn scrolls(widget: &dyn Widget) -> usize {
        let own = widget.as_any().downcast_ref::<FlexContainer>();
        let below: usize = widget.children().iter().map(|c| scrolls(c.as_ref())).sum();
        usize::from(own.is_some_and(FlexContainer::is_scrolling)) + below
    }
    page.frame();
    page.frame();
    assert_eq!(scrolls(page.root.as_ref()), 1);
    for build in 1..4 {
        builds.set(build);
        // The view beside it is laid out in the same pass.
        page.root
            .mark_dirty(iron_engine_core::core::dirty::Dirty::LAYOUT);
        page.frame();
        assert_eq!(scrolls(page.root.as_ref()), 1, "build {build}");
    }
}

/// What follows a scroll from inside the content that scrolls still runs,
/// though the content is not asked again for the scroll itself.
#[test]
fn followers_inside_the_content_hear_the_scroll() {
    let state = ScrollState::new();
    let stops = Rc::new(Cell::new(0));
    let told = stops.clone();
    let observer = GestureObserver::new()
        .with_scroll_state(&state)
        .with_on_stop(move || told.set(told.get() + 1));
    let mut page = Page::new(80, true);
    page.root = Box::new(
        Md3ScrollView::new(
            FlexContainer::col()
                .with_child(observer.view(Md3Text::new("watched")))
                .with_child(KeyedList::new(page.rows, |row: &Row| row.id, build))
                .with_child(Md3ScrollToTop::new(state.clone())),
        )
        .with_state(state),
    );
    for _ in 0..3 {
        page.frame();
    }
    let shown = |page: &Page| {
        fn find(widget: &dyn Widget) -> Option<bool> {
            let own = widget.as_any().downcast_ref::<Md3ScrollToTop>();
            own.map(Md3ScrollToTop::is_shown)
                .or_else(|| widget.children().iter().find_map(|c| find(c.as_ref())))
        }
        find(page.root.as_ref())
    };
    assert_eq!(shown(&page), Some(false));
    page.scroll(600.0);
    for _ in 0..120 {
        page.frame();
    }
    assert_eq!(shown(&page), Some(true));
    assert_eq!(stops.get(), 1, "the scroll stopped once");
    page.scroll(0.0);
    for _ in 0..120 {
        page.frame();
    }
    assert_eq!(shown(&page), Some(false));
}

/// The button comes with the page already scrolled, as on the way back to a
/// screen, and the first thing it sees is the return to the top.
#[test]
fn a_button_made_past_its_threshold_sees_the_first_return() {
    let state = ScrollState::new();
    state.store(0.0, 600.0);
    let mut button = Md3ScrollToTop::new(state.clone());
    for _ in 0..120 {
        button.tick(1.0 / 60.0);
    }
    let flags = button.dirty_flags().cloned().unwrap_or_default();
    flags.settle_tick();
    assert!(button.is_shown() && !flags.needs_tick());
    state.store(0.0, 300.0);
    assert!(flags.needs_tick());
}

/// Edits and scrolls in an order drawn by `seed`; the frame after each, and
/// how many visited less than half of the widgets and how many moved boxes.
fn drawn_sequence(seed: u64, remembers: bool, rich: bool) -> (Vec<(usize, Frame)>, [usize; 2]) {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut draw = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit.max(1) as u64) as usize
    };
    let mut page = Page::new(60, remembers);
    if rich {
        page.root = rich_page(page.rows);
    }
    let (mut next, mut frames, mut light, mut moved) = (100_u64, Vec::new(), 0, 0);
    for _ in 0..120 {
        let (what, a, b) = (draw(20), draw(1000), draw(1000));
        next += 10;
        match what {
            0..=9 => page.scroll((a * 2) as f32 + b as f32 / 7.0),
            _ => page.rows.update(|rows| {
                let len = rows.len();
                match what {
                    10 if len > 0 => drop(rows.remove(a % len)),
                    11 => rows.insert(a % (len + 1), row(next)),
                    12 if len > 0 => rows.swap(a % len, b % len),
                    13 if len > 0 => {
                        let moved = rows.remove(a % len);
                        rows.insert(b % len, moved);
                    }
                    // The same key with other contents: other widgets in it.
                    14 if len > 0 => rows[a % len].parts = 1 + b % 5,
                    // Only its look, or its texts.
                    16 | 17 if len > 0 => rows[a % len].selected ^= true,
                    18 | 19 if len > 0 => rows[a % len].label = format!("other {b}"),
                    _ if b < 100 => rows.clear(),
                    _ => {
                        // Some go and others come at once.
                        rows.truncate(a % (len + 1));
                        rows.extend((0..20 + b as u64 % 40).map(|i| row(next * 100 + i)));
                        let by = b % rows.len().max(1);
                        rows.rotate_left(by);
                    }
                }
            }),
        }
        let (layout, _) = page.frame();
        light += usize::from(layout.nodes_painted < page.boxes.len() as u64 / 2);
        moved += usize::from(layout.boxes_moved > 0);
        let mut frame = page.taken();
        if rich {
            // A stuck header is put back by a sum of its own: the last bits
            // depend on where it was before.
            let near = |v: &mut f32| *v = (*v * 1024.0).round() / 1024.0;
            for text in &mut frame.text {
                near(&mut text.baseline_y);
                text.clip_bounds.iter_mut().for_each(near);
            }
        }
        frames.push((what, frame));
    }
    (frames, [light, moved])
}

/// Each frame is the one of a page whose engine and paint start from nothing.
#[test]
fn any_sequence_of_edits_and_scrolls_gives_what_a_new_engine_gives() {
    let (mut light, mut moves) = (0, [0, 0]);
    for (seed, rich) in (1..=6_u64)
        .map(|seed| (seed, false))
        .chain((7..=9).map(|seed| (seed, true)))
    {
        let (kept, skipped) = drawn_sequence(seed, true, rich);
        let (fresh, _) = drawn_sequence(seed, false, rich);
        light += skipped[0];
        moves[usize::from(rich)] += skipped[1];
        for (step, ((what, a), (_, b))) in kept.iter().zip(&fresh).enumerate() {
            assert_same(a, b, &format!("seed {seed} step {step} op {what}"));
        }
    }
    assert!(light > 200, "the frames compared did skip work: {light}");
    let enough = moves[0] > 200 && moves[1] > 60;
    assert!(enough, "and did move boxes: {moves:?}");
}

/// A subtree that only scrolls out of sight is moved many times: its boxes
/// do not drift from where a walk puts them.
#[test]
fn boxes_moved_for_long_do_not_drift() {
    let run = |remembers: bool| {
        let mut page = Page::new(200, remembers);
        let mut frames = Vec::new();
        for step in 0..300 {
            page.scroll(step as f32 * 0.37);
            page.frame();
            if step % 50 == 25 {
                frames.push(page.taken());
            }
        }
        frames
    };
    for (i, (a, b)) in run(true).iter().zip(&run(false)).enumerate() {
        assert_same(a, b, &format!("part {i}"));
    }
}

/// Rows that just came in do not hide the next change of the list from what
/// is above it: the page, of the same size as before, is not copied as it was.
#[test]
fn a_reorder_right_after_new_rows_is_painted() {
    let run = |remembers: bool| {
        let mut page = Page::new(3, remembers);
        page.frame();
        page.rows.update(|rows| rows.extend((3..9).map(row)));
        page.frame();
        page.rows.update(|rows| rows.swap(0, 7));
        page.frame();
        page.taken()
    };
    assert_same(&run(true), &run(false), "reorder");
}

#[test]
fn a_wrapper_out_of_sight_keeps_its_own_hit_area() {
    let run = |remembers: bool| {
        let mut page = Page::new(3, remembers);
        // It answers with the id of the button inside it.
        page.root = Box::new(Md3ScrollView::new(
            FlexContainer::col()
                .with_child(KeyedList::new(page.rows, |row: &Row| row.id, build))
                .with_child(Md3Inplace::new("name")),
        ));
        page.rows.set((0..40).map(row).collect());
        for _ in 0..3 {
            page.frame();
        }
        page.scroll(20.0);
        page.frame();
        page.taken()
    };
    assert_same(&run(true), &run(false), "wrapper");
}
