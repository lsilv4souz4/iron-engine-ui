//! Components turned in space: what is seen, what answers to the pointer.
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_ui::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_ui::core::widget::{walk_semantic, RenderOutput};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Default)]
struct Frame {
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
    scene: Vec<PaintCommand>,
}

fn draw(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Frame {
    let mut frame = Frame::default();
    let (mut p, mut t, mut op, mut ot) = Default::default();
    let mut overlay = Vec::new();
    let mut out = RenderOutput::new(
        &mut p,
        &mut t,
        &mut op,
        &mut ot,
        &mut frame.hits,
        &mut frame.boxes,
    );
    out.scene = Some(&mut frame.scene);
    out.overlay_scene = Some(&mut overlay);
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(400.0, 300.0),
        theme,
        400.0,
        300.0,
        &mut out,
    );
    frame
}

fn sized(width: f32, height: f32) -> FlexDivStyle {
    let mut style = FlexDivStyle::row()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height));
    style.flex_shrink = 0.0;
    style
}

/// A surface that counts its clicks.
#[derive(Debug)]
struct Area {
    container: FlexContainer,
    clicks: Rc<Cell<u32>>,
}

impl Widget for Area {
    iron_engine_ui::delegate_widget! {
        container;
        fn is_hit_testable(&self) -> bool {
            true
        }
        fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
            if matches!(event.kind, DomEventKind::Click) {
                self.clicks.set(self.clicks.get() + 1);
            }
            EventResponse::Handled
        }
        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            Some(AccessibleNode::new(self.id(), AccessibilityRole::Button, rect))
        }
    }
}

/// A surface of 200 x 100, its id and the count of its clicks.
fn area() -> (Area, WidgetId, Rc<Cell<u32>>) {
    let clicks = Rc::new(Cell::new(0));
    let area = Area {
        container: FlexContainer::new(sized(200.0, 100.0)),
        clicks: clicks.clone(),
    };
    let id = area.id();
    (area, id, clicks)
}

fn hit(frame: &Frame, x: f32, y: f32) -> Option<WidgetId> {
    InteractionManager::hit_test(&frame.hits, LogicalPoint::new(x, y)).map(|h| h.id)
}

#[test]
fn touch_goes_to_where_a_tilted_component_is_seen() {
    let (surface, id, clicks) = area();
    let rect = LayoutRect::new(0.0, 0.0, 200.0, 100.0);
    let tilt = Tilt::new(0.0, 1.0);
    let place = tilt.projection(rect, [0.5, 0.5]).expect("turned");
    let mut root: Box<dyn Widget> = Box::new(
        Md3Transform::new(Affine2::IDENTITY, surface)
            .with_pivot([0.5, 0.5])
            .with_layout_style(sized(200.0, 100.0))
            .with_tilt(tilt),
    );
    let frame = draw(&mut root, &ThemeManager::default());
    let [left, right] = [[4.0, 50.0], [196.0, 50.0]].map(|[x, y]| place.point(x, y).expect("seen"));
    assert!(left[0] > 40.0 && right[0] < 160.0, "{left:?} {right:?}");
    assert_eq!(hit(&frame, left[0], left[1]), Some(id));
    assert_eq!(hit(&frame, right[0], right[1]), Some(id));
    assert_eq!(hit(&frame, 10.0, 50.0), None, "where it lay flat");
    // The far edge is shorter than the near one.
    let near = place.point(4.0, 4.0).expect("seen");
    let far = place.point(196.0, 4.0).expect("seen");
    assert!(far[1] > near[1] + 2.0, "{near:?} {far:?}");
    assert_eq!(hit(&frame, far[0], near[1]), None);

    let mut manager = InteractionManager::new();
    let at = LogicalPoint::new(right[0], right[1]);
    manager.on_cursor_moved(at, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_down(at, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_up(at, 0, &frame.hits, &mut root, &frame.boxes);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn edge_on_there_is_nothing_to_touch() {
    let (surface, _, _) = area();
    let mut root: Box<dyn Widget> = Box::new(
        Md3Transform::new(Affine2::IDENTITY, surface)
            .with_pivot([0.5, 0.5])
            .with_tilt(Tilt::new(0.0, std::f32::consts::FRAC_PI_2)),
    );
    let frame = draw(&mut root, &ThemeManager::default());
    assert_eq!(hit(&frame, 100.0, 50.0), None);
}

fn names(root: &dyn Widget) -> Vec<WidgetId> {
    let mut ids = Vec::new();
    walk_semantic(root, &mut |w| ids.push(w.id()));
    ids
}

#[test]
fn a_flip_card_turns_over_and_only_the_side_in_view_answers() {
    let (front, front_id, _) = area();
    let (back, back_id, _) = area();
    let flipped = Signal::new(false);
    let mut root: Box<dyn Widget> =
        Box::new(Md3FlipCard::new(front, back, flipped).with_layout_style(sized(200.0, 100.0)));
    let theme = ThemeManager::default();
    let frame = draw(&mut root, &theme);
    assert_eq!(hit(&frame, 100.0, 50.0), Some(front_id));
    let listed = names(root.as_ref());
    assert!(listed.contains(&front_id) && !listed.contains(&back_id));

    flipped.set(true);
    let frames = (0..240)
        .position(|_| !root.tick(1.0 / 60.0))
        .expect("it rests");
    assert!(frames > 5, "it turns over time: {frames}");
    let frame = draw(&mut root, &theme);
    assert_eq!(hit(&frame, 100.0, 50.0), Some(back_id));
    let listed = names(root.as_ref());
    assert!(listed.contains(&back_id) && !listed.contains(&front_id));
}

#[test]
fn reduced_motion_changes_sides_at_once() {
    let (front, _, _) = area();
    let (back, back_id, _) = area();
    let flipped = Signal::new(false);
    let mut root: Box<dyn Widget> = Box::new(Md3FlipCard::new(front, back, flipped));
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(true);
    draw(&mut root, &theme);
    root.set_reduced_motion(true);
    flipped.set(true);
    root.tick(1.0 / 60.0);
    let frame = draw(&mut root, &theme);
    assert_eq!(hit(&frame, 100.0, 20.0), Some(back_id));
}

#[test]
fn a_surface_leans_towards_the_pointer_and_comes_back() {
    let (surface, _, _) = area();
    let mut root: Box<dyn Widget> =
        Box::new(Md3HoverTilt::new(surface).with_layout_style(sized(200.0, 100.0)));
    let theme = ThemeManager::default();
    let frame = draw(&mut root, &theme);
    let tilt = |root: &dyn Widget| {
        root.as_any()
            .downcast_ref::<Md3HoverTilt>()
            .expect("the wrapper")
            .tilt()
    };
    let mut manager = InteractionManager::new();
    let mut go = |root: &mut Box<dyn Widget>, x, y| {
        let at = LogicalPoint::new(x, y);
        manager.on_cursor_moved(at, &frame.hits, root, &frame.boxes);
        for _ in 0..240 {
            if !root.tick(1.0 / 60.0) {
                break;
            }
        }
    };
    go(&mut root, 195.0, 50.0);
    let leaning = tilt(root.as_ref());
    assert!(leaning.y > 0.1 && leaning.x.abs() < 0.02, "{leaning:?}");
    go(&mut root, 390.0, 290.0);
    assert!(
        tilt(root.as_ref()).y.abs() < 1e-3,
        "{:?}",
        tilt(root.as_ref())
    );
}

/// The clip of the first box the scene draws as high as `height`.
fn clip_of(commands: &[PaintCommand], height: f32) -> Option<[f32; 4]> {
    commands.iter().find_map(|command| match command {
        PaintCommand::Paint { primitives, .. } => primitives
            .iter()
            .find(|p| p.bounds[3] == height)
            .map(|p| p.clip_bounds),
        PaintCommand::Transform { commands, .. } | PaintCommand::Effects { commands, .. } => {
            clip_of(commands, height)
        }
        _ => None,
    })
}

fn boxed(height: f32) -> FlexContainer {
    let mut style = FlexDivStyle::col()
        .with_width(CssValue::Dp(100.0))
        .with_height(CssValue::Dp(height));
    style.flex_shrink = 0.0;
    let mut content = FlexContainer::new(style);
    content.set_box_style(Some(BoxStyle::new().glow(
        20.0,
        iron_engine_ui::design::color::Argb::from_rgb(255, 0, 0),
    )));
    content
}

#[test]
fn a_shadow_keeps_its_reach_through_containers_and_transforms() {
    let theme = ThemeManager::default();
    for matrix in [Affine2::IDENTITY, Affine2::scale(0.5, 0.5)] {
        let view = Md3Transform::new(matrix, boxed(37.0));
        let mut root: Box<dyn Widget> =
            Box::new(FlexContainer::col().with_child(FlexContainer::row().with_child(view)));
        draw(&mut root, &theme);
        let frame = draw(&mut root, &theme);
        let [_, _, width, height] = clip_of(&frame.scene, 37.0).expect("the box is drawn");
        assert!(
            width > 140.0 && height > 77.0,
            "{matrix:?}: {width} {height}"
        );
    }
    // What does not fit is still cut.
    let mut small = FlexContainer::col();
    small.style = small.style.with_height(CssValue::Dp(20.0));
    small.style.flex_shrink = 0.0;
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::col().with_child(small.with_child(boxed(37.0))));
    draw(&mut root, &theme);
    let frame = draw(&mut root, &theme);
    let clip = clip_of(&frame.scene, 37.0).expect("the box is drawn");
    assert_eq!(clip[3], 20.0);
}

#[test]
fn a_transformed_child_is_not_content_to_scroll_to() {
    let theme = ThemeManager::default();
    let grown = Md3Transform::new(Affine2::scale(3.0, 3.0), boxed(37.0));
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::row().with_child(grown));
    for _ in 0..2 {
        // The hosts hand the painted boxes back to the tree.
        let frame = draw(&mut root, &theme);
        root.update_layout_boxes(&frame.boxes);
    }
    let row = root
        .as_any()
        .downcast_ref::<FlexContainer>()
        .expect("the root is a container");
    assert!(!row.is_scrolling());
}
