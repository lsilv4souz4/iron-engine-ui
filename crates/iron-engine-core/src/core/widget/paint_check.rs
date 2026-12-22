//! Whether the screen the engine reuses is the one it would paint anew.
//!
//! A frame copies what did not change from the frame before. A change whose
//! mark got lost leaves an old drawing on screen, and no time nor count shows
//! it. With this check on, every frame of a window is painted a second time
//! from nothing, into buffers of its own, and the two are compared: the box of
//! each widget, the shapes, the text and the hit areas. A difference is a
//! fault of the engine or of a widget that changed without saying so, and is
//! recorded as the fault `stale_paint` with the first widget it is in.
//!
//! What it does not see: a layout that is itself old (both paintings read the
//! same layout) and frames with ordered effects, which are drawn whole
//! anyway ([`Report::whole`]).
//!
//! Off, a frame costs one atomic load more. The module exists only with the
//! `inspector` feature.

use super::{RenderOutput, Widget, WidgetId};
use crate::core::interaction::WidgetHitBox;
use crate::core::theme::ThemeManager;
use crate::layout::engine::LayoutBoxes;
use crate::layout::engine::{LayoutEngine, LayoutRect};
use crate::layout::NodeId;
use crate::scene::instance::GpuPrimitiveInstance;
use std::cell::{Cell, RefCell};
use std::panic::Location;
use std::sync::atomic::{AtomicBool, Ordering};

static CHECKING: AtomicBool = AtomicBool::new(false);
/// Findings kept; the frames after them are still counted.
const KEPT: usize = 32;
/// How far a box may be from where a painting puts it, in dp: a subtree
/// moved out of sight adds up distances in another order.
const NEAR: f32 = 0.05;

/// What differs first in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The rectangle of a widget.
    Place,
    /// A shape.
    Drawing,
    /// A text.
    Text,
    /// An area that takes the pointer.
    HitArea,
}

impl Part {
    /// Name used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Place => "place",
            Self::Drawing => "drawing",
            Self::Text => "text",
            Self::HitArea => "hit_area",
        }
    }
}

/// A frame that kept something old.
#[derive(Clone, Debug, PartialEq)]
pub struct Stale {
    /// Number of the frame among those checked, from 1.
    pub frame: u64,
    /// What differs.
    pub part: Part,
    /// The first widget it is in, in tree order (for a drawing or a text, the
    /// innermost one whose box holds it).
    pub id: Option<WidgetId>,
    /// Its type.
    pub type_name: &'static str,
    /// Where the app created it.
    pub origin: Option<&'static Location<'static>>,
    /// Widgets in another place, when `part` is [`Part::Place`].
    pub widgets: usize,
    /// What the screen has.
    pub kept: String,
    /// What it should have.
    pub fresh: String,
}

/// What [`report`] gives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The check is on.
    pub checking: bool,
    /// Frames compared.
    pub frames: u64,
    /// Frames not compared because their effects have them drawn whole.
    pub whole: u64,
    /// Frames that kept something old.
    pub stale: u64,
    /// The first of them.
    pub found: Vec<Stale>,
}

iron_thread_store::thread_store! {
    static STATE: RefCell<Report> = RefCell::new(Report::default());
}

iron_thread_store::thread_store! {
    /// The second painting is running on this thread.
    static LOOKING: Cell<bool> = const { Cell::new(false) };
}

/// The second painting is running: the marks of the widgets stay as they are.
/// Cleared by it, a mark that got lost would be put right before the frame it
/// spoils.
#[inline]
pub(crate) fn looking() -> bool {
    checking() && LOOKING.with(Cell::get)
}

/// Marks stay as they are until this is dropped, also by a panic.
struct Looking;

impl Looking {
    fn start() -> Self {
        LOOKING.with(|looking| looking.set(true));
        Self
    }
}

impl Drop for Looking {
    fn drop(&mut self) {
        LOOKING.with(|looking| looking.set(false));
    }
}

fn with<R>(f: impl FnOnce(&mut Report) -> R) -> Option<R> {
    STATE.with(|state| state.try_borrow_mut().ok().map(|mut state| f(&mut state)))
}

/// Turns the check on or off. Turning it on forgets what was found before.
/// While it is on every frame paints twice: times measured then say nothing.
pub fn set_checking(on: bool) {
    if on {
        with(|state| *state = Report::default());
    }
    CHECKING.store(on, Ordering::Relaxed);
}

/// The check is on.
pub fn checking() -> bool {
    CHECKING.load(Ordering::Relaxed)
}

/// What was found on this thread since the check was turned on.
pub fn report() -> Report {
    let mut report = with(|state| state.clone()).unwrap_or_default();
    report.checking = checking();
    report
}

fn near(a: LayoutRect, b: LayoutRect) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() <= NEAR;
    near(a.x, b.x) && near(a.y, b.y) && near(a.width, b.width) && near(a.height, b.height)
}

fn empty(rect: LayoutRect) -> bool {
    rect.width <= 0.0 || rect.height <= 0.0
}

fn place(rect: Option<LayoutRect>) -> String {
    rect.map_or_else(
        || "not painted".to_owned(),
        |r| format!("x {} y {} width {} height {}", r.x, r.y, r.width, r.height),
    )
}

/// The index of the first element that differs, if any.
fn first_other<T>(a: &[T], b: &[T], same: impl Fn(&T, &T) -> bool) -> Option<usize> {
    let shared = a.iter().zip(b).position(|(a, b)| !same(a, b));
    shared.or_else(|| (a.len() != b.len()).then(|| a.len().min(b.len())))
}

/// Whether two shapes show the same: where they are, as near as the boxes
/// they are drawn in, and all the rest to the bit.
fn same_shape(a: &GpuPrimitiveInstance, b: &GpuPrimitiveInstance) -> bool {
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= NEAR);
    a == b
        || (near(a.bounds, b.bounds)
            && near(a.clip_bounds, b.clip_bounds)
            && GpuPrimitiveInstance {
                bounds: b.bounds,
                clip_bounds: b.clip_bounds,
                ..*a
            } == *b)
}

/// [`same_shape`] for a text.
fn same_text(a: &super::TextDrawCommand, b: &super::TextDrawCommand) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() <= NEAR;
    a == b
        || (near(a.x, b.x)
            && near(a.baseline_y, b.baseline_y)
            && super::TextDrawCommand {
                x: b.x,
                baseline_y: b.baseline_y,
                ..a.clone()
            } == *b)
}

fn same_hit(a: &WidgetHitBox, b: &WidgetHitBox) -> bool {
    a.id == b.id
        && a.is_focusable == b.is_focusable
        && near(a.rect, b.rect)
        && (near(a.clip, b.clip) || (empty(a.clip) && empty(b.clip)))
}

struct Place {
    first: Option<WidgetId>,
    count: usize,
}

type Boxes = LayoutBoxes;

fn places(widget: &dyn Widget, kept: &Boxes, fresh: &Boxes, out: &mut Place) {
    let id = widget.id();
    let same = match (kept.get(&id), fresh.get(&id)) {
        (Some(a), Some(b)) => near(*a, *b),
        (a, b) => a.is_none() && b.is_none(),
    };
    if !same {
        out.first = out.first.or(Some(id));
        out.count += 1;
    }
    for child in widget.children() {
        places(child.as_ref(), kept, fresh, out);
    }
}

fn find(widget: &dyn Widget, id: WidgetId) -> Option<&dyn Widget> {
    if widget.id() == id {
        return Some(widget);
    }
    widget.children().iter().find_map(|c| find(c.as_ref(), id))
}

/// The innermost widget whose box holds the middle of `at`.
fn holder<'a>(widget: &'a dyn Widget, at: LayoutRect, boxes: &Boxes) -> Option<&'a dyn Widget> {
    let inside = widget
        .children()
        .iter()
        .rev()
        .find_map(|child| holder(child.as_ref(), at, boxes));
    inside.or_else(|| {
        let r = boxes.get(&widget.id())?;
        let (x, y) = (at.x + at.width / 2.0, at.y + at.height / 2.0);
        (x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height).then_some(widget)
    })
}

fn stale(part: Part, widget: Option<&dyn Widget>, kept: String, fresh: String) -> Stale {
    Stale {
        frame: 0,
        part,
        id: widget.map(Widget::id),
        type_name: widget.map_or("", |w| w.widget_type_name()),
        origin: widget.and_then(|w| w.id().origin()),
        widgets: 0,
        kept,
        fresh,
    }
}

fn compare(root: &dyn Widget, kept: &RenderOutput<'_>, fresh: &RenderOutput<'_>) -> Option<Stale> {
    let mut moved = Place {
        first: None,
        count: 0,
    };
    places(root, kept.box_map, fresh.box_map, &mut moved);
    if let Some(id) = moved.first {
        let (a, b) = (kept.box_map.get(&id), fresh.box_map.get(&id));
        return Some(Stale {
            widgets: moved.count,
            ..stale(
                Part::Place,
                find(root, id),
                place(a.copied()),
                place(b.copied()),
            )
        });
    }
    let bounds = |i: &GpuPrimitiveInstance| {
        let [x, y, width, height] = i.bounds;
        LayoutRect::new(x, y, width, height)
    };
    for (a, b) in [
        (&*kept.instances, &*fresh.instances),
        (&*kept.overlay_instances, &*fresh.overlay_instances),
    ] {
        if let Some(at) = first_other(a, b, same_shape) {
            let (a, b) = (a.get(at), b.get(at));
            let around = b.or(a).map(bounds).unwrap_or_default();
            let show = |i: Option<&GpuPrimitiveInstance>| {
                i.map_or_else(|| "nothing".to_owned(), |i| format!("{i:?}"))
            };
            let holder = holder(root, around, fresh.box_map);
            return Some(stale(Part::Drawing, holder, show(a), show(b)));
        }
    }
    let spot = |t: &super::TextDrawCommand| LayoutRect::new(t.x, t.baseline_y - 1.0, 0.0, 0.0);
    for (a, b) in [
        (&*kept.text_commands, &*fresh.text_commands),
        (&*kept.overlay_text, &*fresh.overlay_text),
    ] {
        if let Some(at) = first_other(a, b, same_text) {
            let (a, b) = (a.get(at), b.get(at));
            let around = b.or(a).map(spot).unwrap_or_default();
            // Never the words: they may be a secret.
            let show = |t: Option<&super::TextDrawCommand>| {
                t.map_or_else(
                    || "nothing".to_owned(),
                    |t| format!("a text at x {} y {} size {}", t.x, t.baseline_y, t.size_pt),
                )
            };
            let holder = holder(root, around, fresh.box_map);
            return Some(stale(Part::Text, holder, show(a), show(b)));
        }
    }
    let at = first_other(kept.hit_boxes, fresh.hit_boxes, same_hit)?;
    let (a, b) = (kept.hit_boxes.get(at), fresh.hit_boxes.get(at));
    let widget = b.or(a).and_then(|hit| find(root, hit.id));
    let show = |hit: Option<&WidgetHitBox>| {
        hit.map_or_else(
            || "nothing".to_owned(),
            |hit| {
                format!(
                    "{}, seen through {}, focusable {}",
                    place(Some(hit.rect)),
                    place(Some(hit.clip)),
                    hit.is_focusable
                )
            },
        )
    };
    Some(stale(Part::HitArea, widget, show(a), show(b)))
}

/// Paints the tree again from nothing and compares it with `kept`, the
/// output of the frame just done.
pub(super) fn check(
    root: &dyn Widget,
    node: NodeId,
    engine: &LayoutEngine,
    theme: &ThemeManager,
    size: (f32, f32),
    kept: &RenderOutput<'_>,
) {
    if !engine.stabilization.converged {
        return;
    }
    if !kept.ordered_effects_only || root.requires_ordered_paint() {
        with(|state| state.whole += 1);
        return;
    }
    let (mut instances, mut text, mut hits) = (Vec::new(), Vec::new(), Vec::new());
    let (mut over_instances, mut over_text) = (Vec::new(), Vec::new());
    let mut boxes = LayoutBoxes::default();
    let mut fresh = RenderOutput::new(
        &mut instances,
        &mut text,
        &mut over_instances,
        &mut over_text,
        &mut hits,
        &mut boxes,
    );
    // The second painting is not work of the app.
    let painted = engine.painted_counts();
    super::timing::paused(|| {
        let _looking = Looking::start();
        super::tree::walk_window(root, node, engine, theme, size, &mut fresh, false);
    });
    engine.set_painted_counts(painted);
    let found = compare(root, kept, &fresh);
    let fault = with(|state| {
        state.frames += 1;
        let mut found = found?;
        found.frame = state.frames;
        state.stale += 1;
        // The same widget again is the same fault, one frame later.
        let known = |old: &Stale| (old.id, old.part) == (found.id, found.part);
        if state.found.len() >= KEPT || state.found.iter().any(known) {
            return None;
        }
        state.found.push(found.clone());
        Some(found)
    })
    .flatten();
    if let Some(found) = fault {
        let at = found.origin.map_or_else(String::new, |at| {
            format!(" created at {}:{}", at.file(), at.line())
        });
        iron_engine_runtime::observe::record_fault(
            "stale_paint",
            format!(
                "the screen kept an old {} of {}{at}: has {}, should have {}",
                found.part.as_str(),
                if found.type_name.is_empty() {
                    "widget"
                } else {
                    found.type_name
                },
                found.kept,
                found.fresh
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::dirty::{Dirty, DirtyFlags};
    use crate::core::paint_cache::PaintCache;
    use crate::core::widget::{render_widget_tree, FlexContainer};
    use crate::css::values::CssContext;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::{Mutex, PoisonError};

    /// The switch is of the whole process.
    static TURN: Mutex<()> = Mutex::new(());

    /// Draws one box of the width in the cell; it says it changed or not.
    #[derive(Debug)]
    struct Bar {
        id: WidgetId,
        width: Rc<Cell<f32>>,
        flags: DirtyFlags,
    }

    impl Widget for Bar {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.flags.clear(Dirty::LAYOUT);
            let style = crate::css::flexbox::FlexDivStyle::col()
                .with_width(crate::css::values::CssValue::Dp(50.0))
                .with_height(crate::css::values::CssValue::Dp(10.0));
            let node = engine.create_flex_node(&style, ctx);
            node.unwrap_or_else(|_| engine.fallback_leaf_node())
        }
        fn render(
            &self,
            _: LayoutRect,
            clip: LayoutRect,
            _: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            let rect = LayoutRect::new(0.0, 0.0, self.width.get(), 10.0);
            out.push(GpuPrimitiveInstance {
                bounds: [rect.x, rect.y, rect.width, rect.height],
                clip_bounds: [clip.x, clip.y, clip.width, clip.height],
                ..Default::default()
            });
        }
        fn dirty_flags(&self) -> Option<&DirtyFlags> {
            Some(&self.flags)
        }
        fn retains_paint(&self) -> bool {
            true
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            !self.flags.is_dirty(Dirty::LAYOUT)
        }
    }

    #[test]
    fn a_change_that_is_not_marked_is_found_and_a_marked_one_is_not() {
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let width = Rc::new(Cell::new(20.0));
        let flags = DirtyFlags::default();
        let bar = Bar {
            id: WidgetId(0x9_7001),
            width: width.clone(),
            flags: flags.clone(),
        };
        let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(bar));
        let mut engine = LayoutEngine::new();
        let mut cache = PaintCache::new();
        let theme = ThemeManager::default();
        let (mut p, mut t, mut op, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
        let mut frame = || {
            let mut output =
                RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
            output.ordered_effects_only = true;
            output.paint_cache = Some(&mut cache);
            let ctx = CssContext::new(200.0, 100.0);
            render_widget_tree(
                &mut root,
                &mut engine,
                &ctx,
                &theme,
                200.0,
                100.0,
                &mut output,
            );
        };
        set_checking(true);
        frame();
        frame();
        width.set(30.0);
        flags.mark(Dirty::PAINT);
        frame();
        assert_eq!((report().frames, report().stale), (3, 0));
        // As far off as a box the engine moved may be: the same picture.
        width.set(30.01);
        frame();
        assert_eq!((report().frames, report().stale), (4, 0));
        width.set(40.0);
        frame();
        let found = report();
        set_checking(false);
        frame();
        assert_eq!((found.frames, found.stale), (5, 1));
        assert_eq!(report().frames, 5, "off, nothing is painted twice");
        let first = found.found.first();
        assert_eq!(
            first.map(|f| (f.part, f.id)),
            Some((Part::Drawing, Some(WidgetId(0x9_7001))))
        );
    }

    #[test]
    fn the_second_painting_leaves_the_marks_as_they_are() {
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let flags = DirtyFlags::default();
        set_checking(true);
        let looking = Looking::start();
        flags.enter_paint();
        flags.clear(Dirty::ALL);
        assert!(flags.subtree_dirty() && flags.is_dirty(Dirty::PAINT));
        drop(looking);
        flags.enter_paint();
        flags.clear(Dirty::ALL);
        assert!(!flags.subtree_dirty() && !flags.is_dirty(Dirty::PAINT));
        set_checking(false);
    }
}
