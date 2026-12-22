//! overscroll, nesting, snap, scroll by code, sticky children and
//! the styleable scrollbar of `Md3ScrollView`, through the real layout,
//! paint and dispatch.
use super::*;
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::widget::{render_widget_tree, RenderOutput, TextDrawCommand};
use iron_engine_core::js::events::set_scroll_gesture_active;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::time::Duration;

const FRAME: f32 = 1.0 / 60.0;

#[derive(Default)]
struct Frame {
    instances: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay: Vec<GpuPrimitiveInstance>,
    overlay_text: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
}

fn draw(root: &mut Box<dyn Widget>, engine: &mut LayoutEngine) -> Frame {
    let mut f = Frame::default();
    let theme = ThemeManager::default();
    render_widget_tree(
        root,
        engine,
        &CssContext::new(300.0, 200.0),
        &theme,
        300.0,
        200.0,
        &mut RenderOutput::new(
            &mut f.instances,
            &mut f.text,
            &mut f.overlay,
            &mut f.overlay_text,
            &mut f.hits,
            &mut f.boxes,
        ),
    );
    f
}

fn block(height: f32) -> FlexContainer {
    let mut b = FlexContainer::col();
    b.style.height = CssValue::Dp(height);
    b.style.min_height = CssValue::Dp(height);
    b.style.flex_shrink = 0.0;
    b
}

/// A 300x200 view over a column of `n` rows `h` tall.
fn rows(n: usize, h: f32) -> FlexContainer {
    let mut col = FlexContainer::col();
    for _ in 0..n {
        col = col.with_child(block(h));
    }
    col
}

/// A scroll view as wide as the 300 dp window.
fn sv(child: impl Widget + 'static) -> Md3ScrollView {
    let mut view = Md3ScrollView::new(child);
    view.style.width = CssValue::Percent(100.0);
    view
}

fn view(root: &dyn Widget) -> Option<&Md3ScrollView> {
    root.as_any().downcast_ref::<Md3ScrollView>()
}

fn view_mut(root: &mut Box<dyn Widget>) -> Option<&mut Md3ScrollView> {
    root.as_any_mut().downcast_mut::<Md3ScrollView>()
}

fn wheel(root: &mut Box<dyn Widget>, target: WidgetId, dy: f32) -> EventResponse {
    let event = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: dy,
        },
        150.0,
        50.0,
    );
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 200.0);
    root.dispatch_event_to_target(target, &event, rect)
}

fn settle(root: &mut Box<dyn Widget>) -> usize {
    let mut frames = 0;
    while tick_child(root.as_mut(), FRAME) {
        frames += 1;
        assert!(frames < 600, "settles within ten seconds");
    }
    frames
}

#[test]
fn wheeling_past_the_top_stretches_the_content_and_springs_back() -> Result<(), String> {
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(rows(20, 50.0)));
    let id = root.id();
    draw(&mut root, &mut engine);
    assert_eq!(wheel(&mut root, id, 60.0), EventResponse::Consumed);
    let shift = root.child_paint_offset().1;
    assert!(shift > 10.0, "pulled down past the top: {shift}");
    let frame = draw(&mut root, &mut engine);
    let first_row = view(root.as_ref())
        .and_then(|v| v.content.first())
        .and_then(|c| c.children().first())
        .and_then(|col| col.children().first())
        .map(|row| row.id())
        .ok_or("first row")?;
    let painted = frame.boxes.get(&first_row).ok_or("row box")?;
    assert!(
        (painted.y - shift).abs() < 0.01,
        "paint and hit boxes follow the stretch: {}",
        painted.y
    );
    let frames = settle(&mut root);
    assert!(frames > 5, "{frames}");
    assert_eq!(root.child_paint_offset(), (0.0, 0.0));
    assert!(!tick_child(root.as_mut(), FRAME), "no frames at rest");
    Ok(())
}

#[test]
fn overscroll_can_be_turned_off_and_reduced_motion_turns_it_off() {
    let mut engine = LayoutEngine::new();
    let mut off: Box<dyn Widget> =
        Box::new(sv(rows(20, 50.0)).with_overscroll(OverscrollEffect::None));
    let id = off.id();
    draw(&mut off, &mut engine);
    assert_eq!(wheel(&mut off, id, 60.0), EventResponse::Ignored);
    assert_eq!(off.child_paint_offset(), (0.0, 0.0));

    let mut engine = LayoutEngine::new();
    let mut reduced: Box<dyn Widget> = Box::new(sv(rows(20, 50.0)));
    let id = reduced.id();
    draw(&mut reduced, &mut engine);
    reduced.set_reduced_motion(true);
    assert_eq!(wheel(&mut reduced, id, 60.0), EventResponse::Ignored);
    assert_eq!(reduced.child_paint_offset(), (0.0, 0.0));
}

#[test]
fn nested_views_scroll_inner_then_outer_and_only_the_inner_one_stretches() -> Result<(), String> {
    let mut inner = sv(rows(10, 50.0));
    inner.style.height = CssValue::Dp(100.0);
    let inner_id = inner.id();
    let mut outer_col = FlexContainer::col().with_child(inner);
    for _ in 0..10 {
        outer_col = outer_col.with_child(block(50.0));
    }
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(outer_col));
    draw(&mut root, &mut engine);
    let inner_of = |root: &dyn Widget| {
        iron_engine_core::core::widget::find_widget(root, inner_id)
            .and_then(|w| w.as_any().downcast_ref::<Md3ScrollView>())
            .map(|v| (v.scroll.offset_y(), v.scroll.overscroll().1))
    };
    // Pointer over the inner view (it sits at the top, 100 dp tall).
    wheel(&mut root, inner_id, -40.0);
    assert_eq!(inner_of(root.as_ref()), Some((40.0, 0.0)), "inner first");
    assert_eq!(view(root.as_ref()).map(|v| v.scroll.offset_y()), Some(0.0));
    // The inner one can go 400; push it to the end, then keep going.
    wheel(&mut root, inner_id, -1000.0);
    wheel(&mut root, inner_id, -40.0);
    assert_eq!(inner_of(root.as_ref()), Some((400.0, 0.0)));
    assert_eq!(
        view(root.as_ref()).map(|v| v.scroll.offset_y()),
        Some(40.0),
        "then the outer one"
    );
    let outer = view_mut(&mut root).ok_or("outer")?;
    outer.scroll_to(1000.0);
    wheel(&mut root, inner_id, -40.0);
    let (offset, stretch) = inner_of(root.as_ref()).ok_or("inner")?;
    assert_eq!(offset, 400.0);
    assert!(stretch > 0.0, "nobody can move: the innermost stretches");
    assert_eq!(
        view(root.as_ref()).map(|v| v.scroll.overscroll().1),
        Some(0.0)
    );
    Ok(())
}

#[test]
fn a_touch_release_flings_and_the_stretch_is_held_under_the_finger() -> Result<(), String> {
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(rows(100, 50.0)));
    let id = root.id();
    draw(&mut root, &mut engine);
    set_scroll_gesture_active(true);
    wheel(&mut root, id, 50.0);
    let held = root.child_paint_offset().1;
    for _ in 0..20 {
        tick_child(root.as_mut(), FRAME);
    }
    assert_eq!(
        root.child_paint_offset().1,
        held,
        "held while the finger is down"
    );
    // Pull back and push up, then lift with speed.
    wheel(&mut root, id, -200.0);
    set_scroll_gesture_active(false);
    let end = DomEvent::with_coords(
        DomEventKind::ScrollEnd {
            velocity_x: 0.0,
            velocity_y: -1200.0,
        },
        150.0,
        100.0,
    );
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 200.0);
    assert_eq!(
        root.dispatch_event_to_target(id, &end, rect),
        EventResponse::Ignored,
        "a broadcast: every scroll view sees it"
    );
    let released = view(root.as_ref())
        .map(|v| v.scroll.offset_y())
        .ok_or("view")?;
    settle(&mut root);
    let rest = view(root.as_ref())
        .map(|v| v.scroll.offset_y())
        .ok_or("view")?;
    assert!(rest > released + 400.0, "momentum: {released} -> {rest}");
    Ok(())
}

fn snapping_rows() -> FlexContainer {
    let mut col = FlexContainer::col();
    for _ in 0..10 {
        col = col.with_child(ScrollItem::new(block(100.0)).with_snap_align(SnapAlign::Start));
    }
    col
}

#[test]
fn mandatory_snap_after_a_wheel_notch_and_keyboard_lines() -> Result<(), String> {
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> =
        Box::new(sv(snapping_rows()).with_snap(SnapType::Mandatory(SnapAxis::Y)));
    let id = root.id();
    draw(&mut root, &mut engine);
    assert_eq!(
        view(root.as_ref()).map(|v| v.snaps.points(ScrollAxis::Vertical).len()),
        Some(10)
    );
    wheel(&mut root, id, -40.0);
    settle(&mut root);
    assert_eq!(
        view(root.as_ref()).map(|v| v.scroll.offset_y()),
        Some(100.0),
        "a notch goes to the next item"
    );
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 200.0);
    let down = DomEvent::new(DomEventKind::KeyDown {
        key_code: KeyCode::ArrowDown.vk(),
        shift: false,
        ctrl: false,
        alt: false,
    });
    root.dispatch_event_to_target(id, &down, rect);
    assert_eq!(
        view(root.as_ref()).map(|v| v.scroll.offset_y()),
        Some(200.0)
    );
    Ok(())
}

#[test]
fn scroll_into_view_by_code_is_smooth_and_lands_on_the_target() -> Result<(), String> {
    let mut col = FlexContainer::col();
    let mut target = WidgetId::next();
    for i in 0..20 {
        let b = block(50.0);
        if i == 12 {
            target = b.id();
        }
        col = col.with_child(b);
    }
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(col));
    draw(&mut root, &mut engine);
    view_mut(&mut root).ok_or("view")?.scroll_into_view(
        target,
        ScrollAlign::Nearest,
        ScrollAlign::Start,
        ScrollBehavior::Smooth,
    );
    draw(&mut root, &mut engine);
    let after_layout = view(root.as_ref()).map(|v| v.scroll.offset_y());
    assert_eq!(after_layout, Some(0.0), "smooth: it starts where it was");
    let frames = settle(&mut root);
    assert!(frames > 5, "{frames}");
    assert_eq!(
        view(root.as_ref()).map(|v| v.scroll.offset_y()),
        Some(600.0)
    );
    // Instant by code.
    view_mut(&mut root)
        .ok_or("view")?
        .scroll_to_with(0.0, 100.0, ScrollBehavior::Instant);
    assert_eq!(
        view(root.as_ref()).map(|v| v.scroll.offset_y()),
        Some(100.0)
    );
    Ok(())
}

/// Column of two sections, each `[sticky header 30, 4 rows of 50]`, as a
/// flat list.
/// A hit-testable leaf `height` dp tall.
#[derive(Debug)]
struct Tap {
    id: WidgetId,
    height: f32,
}

impl Widget for Tap {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let style = FlexDivStyle::col()
            .with_height(CssValue::Dp(self.height))
            .with_width(CssValue::Percent(100.0));
        engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &[]
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut []
    }
    fn is_hit_testable(&self) -> bool {
        true
    }
}

fn sectioned() -> (FlexContainer, WidgetId, WidgetId) {
    let first = Tap {
        id: WidgetId::next(),
        height: 30.0,
    };
    let second = Tap {
        id: WidgetId::next(),
        height: 30.0,
    };
    let (a, b) = (first.id(), second.id());
    let mut col =
        FlexContainer::col().with_child(ScrollItem::new(first).with_sticky(StickyEdge::Top));
    for _ in 0..4 {
        col = col.with_child(block(50.0));
    }
    col = col.with_child(ScrollItem::new(second).with_sticky(StickyEdge::Top));
    for _ in 0..4 {
        col = col.with_child(block(50.0));
    }
    (col, a, b)
}

#[test]
fn a_sticky_header_pins_to_the_top_and_the_next_one_pushes_it_out() -> Result<(), String> {
    let (col, first, second) = sectioned();
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(col));
    let id = root.id();
    draw(&mut root, &mut engine);
    wheel(&mut root, id, -100.0);
    let frame = draw(&mut root, &mut engine);
    let top = |frame: &Frame, id| frame.boxes.get(&id).map(|r| r.y);
    assert_eq!(top(&frame, first), Some(0.0), "pinned at the top");
    let hit = frame.hits.iter().find(|h| h.id == first).ok_or("hit")?;
    assert_eq!(hit.rect.y, 0.0, "and hit-tested there");
    // The second header starts at 230: scrolling 215 leaves it at 15, and
    // the first one is pushed up to end at 15.
    wheel(&mut root, id, -115.0);
    let frame = draw(&mut root, &mut engine);
    assert_eq!(top(&frame, second), Some(15.0));
    assert_eq!(
        top(&frame, first),
        Some(-15.0),
        "pushed out by the next one"
    );
    // Past it, the second one is pinned.
    wheel(&mut root, id, -100.0);
    let frame = draw(&mut root, &mut engine);
    assert_eq!(top(&frame, second), Some(0.0));
    // Reading order is unchanged: the first header still comes first.
    let mut order = Vec::new();
    iron_engine_core::core::widget::walk_semantic(root.as_ref(), &mut |w| order.push(w.id()));
    let (a, b) = (
        order.iter().position(|i| *i == first),
        order.iter().position(|i| *i == second),
    );
    assert!(a < b);
    Ok(())
}

#[test]
fn a_bottom_sticky_footer_stays_at_the_viewport_bottom() -> Result<(), String> {
    let footer = block(30.0);
    let footer_id = footer.id();
    let mut col = rows(10, 50.0);
    col = col.with_child(ScrollItem::new(footer).with_sticky(StickyEdge::Bottom));
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(col));
    let id = root.id();
    draw(&mut root, &mut engine);
    let frame = draw(&mut root, &mut engine);
    assert_eq!(frame.boxes.get(&footer_id).map(|r| r.y), Some(170.0));
    wheel(&mut root, id, -330.0);
    let frame = draw(&mut root, &mut engine);
    assert_eq!(
        frame.boxes.get(&footer_id).map(|r| r.y),
        Some(170.0),
        "its own place (500 - 330) is the viewport bottom too"
    );
    Ok(())
}

#[test]
fn the_default_scrollbar_is_pixel_identical_to_before() -> Result<(), String> {
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(rows(8, 50.0)));
    let frame = draw(&mut root, &mut engine);
    // The rows paint nothing: the bar is the view's only paint, raised
    // in the base layer (nothing in the overlay).
    assert!(frame.overlay.is_empty());
    let thumb = frame.instances.first().ok_or("thumb")?;
    // 400 dp of content in 200: length 200 * 200 / 400 = 100.
    assert_eq!(thumb.bounds, [294.0, 0.0, 4.0, 100.0]);
    assert_eq!(thumb.corner_radii, [2.0; 4]);
    let theme = ThemeManager::default();
    assert_eq!(
        thumb.bg_color,
        theme.scheme().outline.with_alpha(150).to_linear_f32_rgba()
    );
    assert_eq!(frame.instances.len(), 1);
    Ok(())
}

#[test]
fn a_styled_scrollbar_drags_and_a_classic_one_reserves_its_gutter() -> Result<(), String> {
    let style = ScrollbarStyle {
        thickness: 8.0,
        thumb: Some(md3_design::color::Argb::from_rgb(10, 20, 30)),
        thumb_active: Some(md3_design::color::Argb::from_rgb(200, 0, 0)),
        ..ScrollbarStyle::default()
    };
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(rows(8, 50.0)).with_scrollbar(style));
    let id = root.id();
    let frame = draw(&mut root, &mut engine);
    let thumb = frame.instances.first().ok_or("thumb")?;
    assert_eq!(thumb.bounds, [290.0, 0.0, 8.0, 100.0]);
    // Drag the thumb down 50 dp: the content goes 100 (travel 100 for 200).
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 200.0);
    let down = DomEvent::pointer_down(294.0, 50.0, 0);
    assert_eq!(
        root.dispatch_event_to_target(id, &down, rect),
        EventResponse::Consumed
    );
    assert_eq!(
        root.active_capture_widget(),
        Some(id),
        "the view captures the drag"
    );
    root.dispatch_event_to_target(id, &DomEvent::pointer_move(294.0, 100.0), rect);
    assert_eq!(
        view(root.as_ref()).map(|v| v.scroll.offset_y()),
        Some(100.0)
    );
    let frame = draw(&mut root, &mut engine);
    let dragged = frame.instances.first().ok_or("thumb")?;
    assert_eq!(
        dragged.bg_color,
        md3_design::color::Argb::from_rgb(200, 0, 0).to_linear_f32_rgba(),
        "the drag color"
    );
    root.dispatch_event_to_target(id, &DomEvent::pointer_up(294.0, 100.0, 0), rect);
    assert_eq!(
        root.dispatch_event_to_target(id, &DomEvent::click(294.0, 100.0), rect),
        EventResponse::Consumed,
        "the click after a thumb press is swallowed"
    );

    let classic = ScrollbarStyle {
        mode: ScrollbarMode::Classic,
        ..ScrollbarStyle::default()
    };
    let content = rows(8, 50.0);
    let content_id = content.id();
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(content).with_scrollbar(classic));
    let frame = draw(&mut root, &mut engine);
    assert_eq!(
        frame.boxes.get(&content_id).map(|r| r.width),
        Some(292.0),
        "8 dp gutter (4 + 2 * 2)"
    );
    assert_eq!(frame.instances.len(), 2, "track and thumb");
    Ok(())
}

#[test]
fn an_auto_hide_scrollbar_fades_after_its_delay() -> Result<(), String> {
    let style = ScrollbarStyle {
        auto_hide: Some(Duration::from_millis(500)),
        ..ScrollbarStyle::default()
    };
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(rows(8, 50.0)).with_scrollbar(style));
    let id = root.id();
    draw(&mut root, &mut engine);
    wheel(&mut root, id, -20.0);
    assert_eq!(
        draw(&mut root, &mut engine).instances.len(),
        1,
        "shown by the scroll"
    );
    // No host timer in a unit test: the ticks count the delay.
    settle(&mut root);
    assert!(draw(&mut root, &mut engine).instances.is_empty(), "hidden");
    Ok(())
}

/// A leaf that paints a filled box and its label, like a section
/// header card.
#[derive(Debug)]
struct Painted {
    id: WidgetId,
    height: f32,
    label: &'static str,
}

impl Painted {
    const FILL: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
}

impl Widget for Painted {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let style = FlexDivStyle::col()
            .with_height(CssValue::Dp(self.height))
            .with_width(CssValue::Percent(100.0));
        engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        _: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        out.push(GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            bg_color: Self::FILL,
            ..Default::default()
        });
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        _: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        out.push(TextDrawCommand::text(
            self.label,
            rect.x + 8.0,
            rect.y + 20.0,
            14,
            [0.0, 0.0, 0.0, 1.0],
            clip.to_array(),
        ));
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &[]
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut []
    }
}

/// The gallery's shape: content column of sections, each a column of
/// `[sticky header 30, 4 rows of 50]`; the header is two levels below the
/// scroll view's content.
fn nested_sections() -> (FlexContainer, WidgetId, WidgetId) {
    let mut content = FlexContainer::col();
    let mut ids = Vec::new();
    for label in ["Frutas", "Legumes"] {
        let header = Painted {
            id: WidgetId::next(),
            height: 30.0,
            label,
        };
        ids.push(header.id());
        let mut part = FlexContainer::col();
        part = part.with_child(ScrollItem::new(header).with_sticky(StickyEdge::Top));
        for _ in 0..4 {
            part = part.with_child(block(50.0));
        }
        content = content.with_child(part);
    }
    (content, ids[0], ids[1])
}

/// Scrolling is a paint shift: a frame can scroll with no new layout and no
/// new boxes, and the repaint must still land at the current position.
#[test]
fn the_sticky_repaint_follows_a_scroll_without_new_layout() {
    let child = Painted {
        id: WidgetId::next(),
        height: 30.0,
        label: "Frutas",
    };
    let child_id = child.id();
    let mut item = ScrollItem::new(child).with_sticky(StickyEdge::Top);
    // Last layout: item at y = 100, not stuck.
    let mut boxes = LayoutBoxes::default();
    boxes.insert(item.id, LayoutRect::new(10.0, 100.0, 200.0, 30.0));
    boxes.insert(child_id, LayoutRect::new(10.0, 100.0, 200.0, 30.0));
    item.update_layout_boxes(&boxes);
    // Scrolled by 140 with no layout: the item's box is at -40, shifted to 0.
    item.shift.set((0.0, 40.0));
    let rect = LayoutRect::new(10.0, -40.0, 200.0, 30.0);
    let clip = LayoutRect::new(0.0, 0.0, 300.0, 200.0);
    let theme = ThemeManager::default();
    let mut out = Vec::new();
    item.render_raised(rect, clip, &theme, &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].bounds[1], 0.0, "at the pinned position");
    assert_eq!(out[0].bounds[0], 10.0);
}

#[test]
fn a_nested_sticky_header_pins_pushes_and_paints_above_the_rows() -> Result<(), String> {
    let (col, first, second) = nested_sections();
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(sv(col));
    let id = root.id();
    let frame = draw(&mut root, &mut engine);
    // A stuck header is painted twice: in its place among the rows and
    // again, raised, after all of them. The second paint is the repaint.
    let header_over = |frame: &Frame| {
        let fills: Vec<f32> = frame
            .instances
            .iter()
            .filter(|p| p.bg_color == Painted::FILL)
            .map(|p| p.bounds[1])
            .collect();
        let mut twice: Vec<f32> = fills
            .iter()
            .copied()
            .filter(|y| fills.iter().filter(|other| *other == y).count() > 1)
            .collect();
        twice.dedup();
        twice
    };
    let painted = |frame: &Frame, label: &str| {
        frame
            .text
            .iter()
            .filter(|t| t.text.as_str() == label)
            .count()
    };
    assert!(
        header_over(&frame).is_empty(),
        "at rest nothing is repainted"
    );
    let top = |frame: &Frame, id| frame.boxes.get(&id).map(|r| r.y);
    // Scroll 100: the first header is pinned at the top of the viewport...
    wheel(&mut root, id, -100.0);
    let frame = draw(&mut root, &mut engine);
    assert_eq!(top(&frame, first), Some(0.0), "pinned at depth 2");
    // ...and painted above the rows: its box and its text are raised in
    // the base layer (not the overlay), at the pinned position.
    assert!(frame.overlay.is_empty() && frame.overlay_text.is_empty());
    assert_eq!(
        header_over(&frame),
        vec![0.0],
        "header box repainted on top"
    );
    let text = frame
        .text
        .iter()
        .rev()
        .find(|t| t.text.as_str() == "Frutas")
        .ok_or("header text not repainted on top")?;
    assert_eq!(text.baseline_y, 20.0);
    assert_eq!(painted(&frame, "Frutas"), 2, "header text repainted");
    assert!(
        painted(&frame, "Legumes") <= 1,
        "the unstuck header is not repainted"
    );
    // The section's end pushes it: part = 230 tall; scrolling 215 leaves
    // the second header at 15 and the first one ends there too.
    wheel(&mut root, id, -115.0);
    let frame = draw(&mut root, &mut engine);
    assert_eq!(top(&frame, second), Some(15.0));
    assert_eq!(
        top(&frame, first),
        Some(-15.0),
        "pushed out by its section end"
    );
    assert_eq!(header_over(&frame), vec![-15.0]);
    // Past it (the content stops at 260), the second one is pinned and
    // repainted; the first one sits above the viewport and is not repainted.
    wheel(&mut root, id, -100.0);
    let frame = draw(&mut root, &mut engine);
    assert_eq!(top(&frame, second), Some(0.0));
    assert_eq!(header_over(&frame), vec![0.0]);
    assert_eq!(painted(&frame, "Legumes"), 2);
    Ok(())
}

/// The snap points and sticky ranges are collected again after a
/// real layout (a row added, the view resized), and only then: a pass that
/// only moved the offset keeps them, and the result after a change equals a
/// view built in that state from scratch.
#[test]
fn items_are_collected_again_only_after_a_real_layout() -> Result<(), String> {
    fn build(extra: bool, height: Option<f32>) -> Md3ScrollView {
        // Retained content only (`Tap` is not): sections of a sticky
        // header and rows, then snapping rows.
        let mut col = FlexContainer::col();
        for _ in 0..2 {
            col = col.with_child(ScrollItem::new(block(30.0)).with_sticky(StickyEdge::Top));
            for _ in 0..4 {
                col = col.with_child(block(50.0));
            }
        }
        for _ in 0..6 {
            col = col.with_child(ScrollItem::new(block(100.0)).with_snap_align(SnapAlign::Start));
        }
        if extra {
            col.children.insert(1, Box::new(block(70.0)));
        }
        let mut view = sv(col);
        if let Some(h) = height {
            view.style.height = CssValue::Dp(h);
        }
        view
    }
    type Items = (SnapList, Vec<(f32, f32, f32, f32, (f32, f32))>);
    fn items(root: &dyn Widget) -> Option<Items> {
        let v = view(root)?;
        let stickies = v
            .stickies
            .iter()
            .map(|s| (s.start, s.len, s.lo, s.hi, s.shift.get()))
            .collect();
        Some((v.snaps.clone(), stickies))
    }
    let mut engine = LayoutEngine::new();
    let mut root: Box<dyn Widget> = Box::new(build(false, None));
    let id = root.id();
    draw(&mut root, &mut engine);
    let first = view(root.as_ref()).map(|v| v.collections).ok_or("view")?;
    for _ in 0..5 {
        wheel(&mut root, id, -40.0);
        draw(&mut root, &mut engine);
    }
    assert_eq!(
        view(root.as_ref()).map(|v| v.collections),
        Some(first),
        "scrolling collects nothing again"
    );
    // A row added before the first section's rows: everything below moves.
    {
        let v = view_mut(&mut root).ok_or("view")?;
        let col = v
            .content
            .first_mut()
            .and_then(|c| c.children_mut().first_mut())
            .and_then(|c| c.as_any_mut().downcast_mut::<FlexContainer>())
            .ok_or("column")?;
        col.children.insert(1, Box::new(block(70.0)));
        col.mark_dirty(iron_engine_core::core::dirty::Dirty::LAYOUT);
    }
    draw(&mut root, &mut engine);
    draw(&mut root, &mut engine);
    let offset = view(root.as_ref())
        .map(|v| v.scroll.offset_y())
        .ok_or("view")?;
    let mut fresh: Box<dyn Widget> = Box::new(build(true, None));
    let mut other = LayoutEngine::new();
    draw(&mut fresh, &mut other);
    view_mut(&mut fresh).ok_or("fresh")?.scroll_to(offset);
    draw(&mut fresh, &mut other);
    assert!(view(root.as_ref()).map(|v| v.collections) > Some(first));
    assert_eq!(
        items(root.as_ref()),
        items(fresh.as_ref()),
        "after a new row"
    );
    // The view resized: the viewport changes, the content does not.
    if let Some(v) = view_mut(&mut root) {
        v.style.height = CssValue::Dp(150.0);
    }
    draw(&mut root, &mut engine);
    draw(&mut root, &mut engine);
    let offset = view(root.as_ref())
        .map(|v| v.scroll.offset_y())
        .ok_or("view")?;
    let mut fresh: Box<dyn Widget> = Box::new(build(true, Some(150.0)));
    let mut other = LayoutEngine::new();
    draw(&mut fresh, &mut other);
    view_mut(&mut fresh).ok_or("fresh")?.scroll_to(offset);
    draw(&mut fresh, &mut other);
    assert_eq!(
        items(root.as_ref()),
        items(fresh.as_ref()),
        "after a resize"
    );
    Ok(())
}

/// A full-size layer over the 300x200 window, or (with `left`) one that
/// starts `left` dp from the left edge, as a side sheet does.
fn layer(view: &mut Md3ScrollView, left: f32) {
    use iron_engine_core::css::flexbox::LayoutPosition;
    view.style.position = LayoutPosition::Absolute;
    view.style.width = CssValue::Auto;
    view.style.height = CssValue::Auto;
    view.style.inset_top = CssValue::Dp(0.0);
    view.style.inset_right = CssValue::Dp(0.0);
    view.style.inset_bottom = CssValue::Dp(0.0);
    view.style.inset_left = CssValue::Dp(left);
}

/// Wheel `dy` at `(x, y)` the way the host sends it: the hit test picks
/// the target, the root dispatches.
fn wheel_at(root: &mut Box<dyn Widget>, frame: &Frame, x: f32, y: f32, dy: f32) -> EventResponse {
    use iron_engine_core::core::coords::LogicalPoint;
    use iron_engine_core::core::interaction::InteractionManager;
    let target = InteractionManager::hit_test(&frame.hits, LogicalPoint::new(x, y))
        .map_or_else(|| root.id(), |hit| hit.id);
    let event = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: dy,
        },
        x,
        y,
    );
    let rect = frame.boxes.get(&target).copied().unwrap_or_default();
    root.dispatch_event_to_target(target, &event, rect)
}

fn offset_of(root: &dyn Widget, id: WidgetId) -> Option<f32> {
    iron_engine_core::core::widget::find_widget(root, id)
        .and_then(|w| w.as_any().downcast_ref::<Md3ScrollView>())
        .map(|v| v.scroll.offset_y())
}

#[test]
fn the_wheel_scrolls_the_layer_on_top_not_the_first_view_in_tree_order() -> Result<(), String> {
    // A conversation filling the window and a side sheet floating over its
    // right half; both overflow. The conversation comes first in the tree.
    let mut below = sv(rows(20, 50.0));
    layer(&mut below, 0.0);
    let below_id = below.id();
    let mut above = sv(rows(20, 50.0));
    layer(&mut above, 150.0);
    let above_id = above.id();
    let mut stack = FlexContainer::col().with_child(below).with_child(above);
    stack.style.width = CssValue::Dp(300.0);
    stack.style.height = CssValue::Dp(200.0);
    let mut root: Box<dyn Widget> = Box::new(stack);
    let mut engine = LayoutEngine::new();
    let frame = draw(&mut root, &mut engine);
    let sheet = frame.boxes.get(&above_id).copied().ok_or("sheet box")?;
    assert_eq!((sheet.x, sheet.width), (150.0, 150.0), "the sheet's layout");

    // Inside both: only the sheet scrolls.
    let res = wheel_at(&mut root, &frame, 200.0, 50.0, -40.0);
    assert_eq!(res, EventResponse::Consumed);
    assert_eq!(offset_of(root.as_ref(), above_id), Some(40.0), "the sheet");
    assert_eq!(
        offset_of(root.as_ref(), below_id),
        Some(0.0),
        "not the one below"
    );

    // At the sheet's end the wheel does not leak into the layer below.
    wheel_at(&mut root, &frame, 200.0, 50.0, -5000.0);
    wheel_at(&mut root, &frame, 200.0, 50.0, -40.0);
    assert_eq!(offset_of(root.as_ref(), below_id), Some(0.0));

    // Outside the sheet the conversation still scrolls.
    let frame = draw(&mut root, &mut engine);
    wheel_at(&mut root, &frame, 50.0, 50.0, -40.0);
    assert_eq!(offset_of(root.as_ref(), below_id), Some(40.0));
    Ok(())
}

#[test]
fn a_scrolling_container_takes_the_wheel_over_its_gaps_inside_a_scroll_view() -> Result<(), String>
{
    // A plain overflow container (no hit box of its own) inside a scroll
    // view: over its gaps the hit test lands on the outer view, and the
    // inner container still scrolls first, as nested views do.
    let mut inner = FlexContainer::col();
    for _ in 0..20 {
        let mut b = block(50.0);
        b.style.width = CssValue::Dp(40.0);
        inner = inner.with_child(b);
    }
    inner.style.overflow = iron_engine_core::layout::Overflow::Auto;
    inner.style.width = CssValue::Dp(300.0);
    inner.style.height = CssValue::Dp(150.0);
    inner.style.flex_shrink = 0.0;
    let inner_id = inner.id();
    let mut page = FlexContainer::col().with_child(inner);
    for _ in 0..10 {
        page = page.with_child(block(50.0));
    }
    let mut root: Box<dyn Widget> = Box::new(sv(page));
    let outer_id = root.id();
    let mut engine = LayoutEngine::new();
    draw(&mut root, &mut engine);
    // The second frame sees the overflow measured by the first.
    let frame = draw(&mut root, &mut engine);
    // x = 250: right of the 40 dp blocks, a gap of the inner container.
    use iron_engine_core::core::coords::LogicalPoint;
    use iron_engine_core::core::interaction::InteractionManager;
    let hit = InteractionManager::hit_test(&frame.hits, LogicalPoint::new(250.0, 50.0));
    assert_eq!(
        hit.map(|h| h.id),
        Some(outer_id),
        "the gap is the outer view's"
    );
    let res = wheel_at(&mut root, &frame, 250.0, 50.0, -40.0);
    assert_eq!(res, EventResponse::Consumed);
    let container = iron_engine_core::core::widget::find_widget(root.as_ref(), inner_id)
        .and_then(|w| w.as_any().downcast_ref::<FlexContainer>())
        .ok_or("container")?;
    assert_eq!(
        container.scroll_offset().1,
        40.0,
        "the inner container first"
    );
    assert_eq!(view(root.as_ref()).map(|v| v.scroll.offset_y()), Some(0.0));
    Ok(())
}

/// One step of a scene's paint order: a primitive (its bounds) or a text.
#[derive(Debug, PartialEq)]
enum Mark {
    Prim([f32; 4]),
    Text(String),
}

/// The paint order of an ordered scene, transforms and groups flattened.
fn marks(commands: &[iron_engine_core::scene::PaintCommand], out: &mut Vec<Mark>) {
    use iron_engine_core::scene::PaintCommand;
    for command in commands {
        match command {
            PaintCommand::Paint { primitives, text }
            | PaintCommand::ScopedPaint {
                primitives, text, ..
            } => {
                out.extend(primitives.iter().map(|p| Mark::Prim(p.bounds)));
                out.extend(text.iter().map(|t| Mark::Text(t.text.as_str().to_string())));
            }
            PaintCommand::Transform { commands, .. } | PaintCommand::Effects { commands, .. } => {
                marks(commands, out)
            }
            _ => {}
        }
    }
}

/// [`draw`] through the ordered path (the scenes the GPU executor draws
/// in order), returning the base scene's paint order. Nothing of these
/// trees floats in the overlay scene.
fn draw_ordered(root: &mut Box<dyn Widget>, engine: &mut LayoutEngine) -> (Frame, Vec<Mark>) {
    let mut f = Frame::default();
    let mut scene = Vec::new();
    let mut overlays = Vec::new();
    let theme = ThemeManager::default();
    let mut output = RenderOutput::new(
        &mut f.instances,
        &mut f.text,
        &mut f.overlay,
        &mut f.overlay_text,
        &mut f.hits,
        &mut f.boxes,
    );
    output.scene = Some(&mut scene);
    output.overlay_scene = Some(&mut overlays);
    render_widget_tree(
        root,
        engine,
        &CssContext::new(300.0, 200.0),
        &theme,
        300.0,
        200.0,
        &mut output,
    );
    assert!(overlays.is_empty(), "nothing in the overlay scene");
    let mut order = Vec::new();
    marks(&scene, &mut order);
    (f, order)
}

/// The default thumb of a 300x200 view over 400 dp of content.
const BAR: [f32; 4] = [294.0, 0.0, 4.0, 100.0];

/// An opaque panel from `left` dp to the right edge of the 300x200 window,
/// absolutely positioned (it floats over what comes before it in the tree).
fn panel(left: f32) -> FlexContainer {
    use iron_engine_core::css::flexbox::LayoutPosition;
    let mut panel = FlexContainer::col().with_child(Painted {
        id: WidgetId::next(),
        height: 200.0,
        label: "Panel",
    });
    panel.style.position = LayoutPosition::Absolute;
    panel.style.inset_top = CssValue::Dp(0.0);
    panel.style.inset_right = CssValue::Dp(0.0);
    panel.style.inset_left = CssValue::Dp(left);
    panel
}

/// IMM-V7: a library list that scrolls, with a panel floating over it as a
/// later sibling. The list's scrollbar was painted in the overlay layer, so
/// it showed in the middle of the panel; now it is raised paint of the
/// view, drawn before the panel, which covers it like the rest of the list.
#[test]
fn a_later_sibling_panel_covers_the_scrollbar() -> Result<(), String> {
    let build = || {
        let mut stack = FlexContainer::col()
            .with_child(sv(rows(8, 50.0)))
            .with_child(panel(100.0));
        stack.style.width = CssValue::Dp(300.0);
        stack.style.height = CssValue::Dp(200.0);
        let root: Box<dyn Widget> = Box::new(stack);
        root
    };
    // Flat path: the bar's primitive comes before the panel's.
    let mut root = build();
    let mut engine = LayoutEngine::new();
    let frame = draw(&mut root, &mut engine);
    assert!(
        frame.overlay.is_empty(),
        "nothing of the list floats above the page"
    );
    let bar = frame
        .instances
        .iter()
        .position(|p| p.bounds == BAR)
        .ok_or("the bar is drawn")?;
    let cover = frame
        .instances
        .iter()
        .position(|p| p.bg_color == Painted::FILL)
        .ok_or("the panel is drawn")?;
    assert_eq!(frame.instances[cover].bounds, [100.0, 0.0, 200.0, 200.0]);
    assert!(bar < cover, "the panel is painted over the bar");

    // Ordered path: the same order in the scene the GPU executor draws.
    let mut root = build();
    let mut engine = LayoutEngine::new();
    let (_, order) = draw_ordered(&mut root, &mut engine);
    let bar = order
        .iter()
        .position(|m| *m == Mark::Prim(BAR))
        .ok_or("the bar is in the scene")?;
    let cover = order
        .iter()
        .position(|m| *m == Mark::Prim([100.0, 0.0, 200.0, 200.0]))
        .ok_or("the panel is in the scene")?;
    assert!(bar < cover, "the panel is painted over the bar: {order:?}");
    Ok(())
}

/// Without anything over it, the bar still covers the view's own content
/// (what the overlay layer was for): it is drawn after every row, their
/// text included on the ordered path, and after a header stuck over them.
#[test]
fn the_scrollbar_still_covers_the_views_own_content() -> Result<(), String> {
    let mut col = FlexContainer::col();
    for label in [
        "Um", "Dois", "Tres", "Quatro", "Cinco", "Seis", "Sete", "Oito",
    ] {
        col = col.with_child(Painted {
            id: WidgetId::next(),
            height: 50.0,
            label,
        });
    }
    let mut root: Box<dyn Widget> = Box::new(sv(col));
    let mut engine = LayoutEngine::new();
    let frame = draw(&mut root, &mut engine);
    let bar = frame
        .instances
        .iter()
        .position(|p| p.bounds == BAR)
        .ok_or("the bar is drawn")?;
    assert_eq!(bar + 1, frame.instances.len(), "after every row");
    let (_, order) = draw_ordered(&mut root, &mut engine);
    assert_eq!(
        order.last(),
        Some(&Mark::Prim(BAR)),
        "after the rows and their text"
    );

    // A header stuck over the rows: raised by the same view, before its bar.
    let (sections, first, _) = nested_sections();
    let mut root: Box<dyn Widget> = Box::new(sv(sections));
    let id = root.id();
    let mut engine = LayoutEngine::new();
    draw(&mut root, &mut engine);
    assert!(
        !root.requires_ordered_paint(),
        "at rest the flat path draws the view"
    );
    wheel(&mut root, id, -100.0);
    let (frame, order) = draw_ordered(&mut root, &mut engine);
    assert_eq!(frame.boxes.get(&first).map(|r| r.y), Some(0.0), "stuck");
    let header = Mark::Prim([0.0, 0.0, 300.0, 30.0]);
    let last_header = order
        .iter()
        .rposition(|m| *m == header)
        .ok_or("the stuck header is repainted")?;
    let last_text = order
        .iter()
        .rposition(|m| matches!(m, Mark::Text(_)))
        .ok_or("text")?;
    let bar = order
        .iter()
        .rposition(|m| matches!(m, Mark::Prim(b) if b[0] == 294.0))
        .ok_or("the bar is drawn")?;
    assert!(
        last_header < bar && last_text < bar,
        "header and its text under the bar: {order:?}"
    );
    assert!(
        root.requires_ordered_paint(),
        "a stuck header overlaps the rows' text: only the ordered path draws it"
    );
    Ok(())
}
