//! `VectorAnimation`: what three files draw at three instants, and what the
//! component does with time.
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::scene::{Canvas2D, VectorItem};
use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::VectorAnimationError;
use std::collections::HashMap;

const SPINNER: &str = include_str!("vector_animations/spinner.json");
const CARD: &str = include_str!("vector_animations/card.json");
const BADGE: &str = include_str!("vector_animations/badge.json");

fn read(file: &str) -> VectorAnimation {
    VectorAnimation::parse(file).expect("a good file")
}

/// The frame at `progress`, over black, one pixel for each dp of the file.
fn pixels(animation: &VectorAnimation, progress: f32) -> impl Fn(u32, u32) -> [u8; 3] {
    let size = animation.size();
    let mut canvas = Canvas2D::new(size[0], size[1], 1.0);
    canvas.replay(&animation.scene(progress, size, None));
    move |x, y| {
        let [r, g, b, _] = canvas.pixel(x, y).expect("inside");
        [r, g, b]
    }
}

const NONE: [u8; 3] = [0, 0, 0];

/// One frame of the host.
fn tick(root: &mut Box<dyn Widget>, dt: f32) -> bool {
    tick_child(root.as_mut(), dt)
}

#[test]
fn a_trimmed_circle_grows_as_it_turns() {
    let spinner = read(SPINNER);
    assert_eq!((spinner.size(), spinner.duration()), ([100.0, 100.0], 1.0));
    assert!(spinner.unsupported().is_empty());
    let red = [255, 0, 0];
    // Middle of the ring to the right, below, to the left and above.
    let ring = |progress| {
        let at = pixels(&spinner, progress);
        // A little off the axis, where the arc does not start or end.
        [at(79, 46), at(53, 79), at(20, 53), at(46, 20)].map(|color| color == red)
    };
    // Half from the top; then 5/8 from the right; then 3/4 from below.
    assert_eq!(ring(0.0), [true, true, false, false]);
    assert_eq!(ring(0.25), [false, true, true, false]);
    assert_eq!(ring(0.5), [true, false, true, true]);
    assert_eq!(pixels(&spinner, 0.5)(50, 50), NONE, "only the stroke");
}

#[test]
fn a_card_slides_on_its_parent_holds_and_jumps() {
    let card = read(CARD);
    let middle = |progress: f32| {
        let at = pixels(&card, progress);
        // The card is red on its left and blue on its right.
        let hit = |x: u32| at(x, 50)[1] < 128;
        let (first, last) = (
            (0..100).find(|x| hit(*x)).expect("the card"),
            (0..100).rfind(|x| hit(*x)).expect("the card"),
        );
        let [left, right] = [at(first + 1, 50), at(last - 1, 50)];
        assert!(left[0] > 200 && left[2] < 60, "{left:?}");
        assert!(right[2] > 200 && right[0] < 60, "{right:?}");
        (first + last).div_ceil(2)
    };
    // Frames 10 (two thirds of the way), 20 (held) and the last one.
    assert_eq!(middle(10.0 / 30.0), 60);
    assert_eq!(middle(20.0 / 30.0), 80);
    assert_eq!(middle(1.0), 50);
    let backdrop = |progress| pixels(&card, progress)(5, 5)[0];
    assert_eq!(backdrop(0.0), 0);
    assert!(
        (126..=129).contains(&backdrop(5.0 / 30.0)),
        "half way, eased"
    );
    assert_eq!(backdrop(0.5), 255);
}

#[test]
fn a_composition_starts_late_runs_slow_and_is_masked() {
    let badge = read(BADGE);
    assert_eq!(badge.unsupported(), ["text layer"]);
    let blue = [0, 0, 255];
    // Width of the square in the row of its middle, and its right end.
    let row = |progress| {
        let at = pixels(&badge, progress);
        let on: Vec<u32> = (0..100).filter(|x| at(*x, 25) == blue).collect();
        (on.len(), on.last().copied())
    };
    assert_eq!(row(0.1).0, 0, "not yet");
    // The mask keeps the left half. Frame 20 is 5 inside: half grown, 15.
    assert_eq!(row(0.5), (15, Some(49)));
    assert_eq!(row(0.74).1, Some(49));
    assert!(row(0.74).0 > 23);
    // Its layer ends at 10 of its own frames, 30 outside.
    assert_eq!(row(0.8).0, 0);
}

#[test]
fn a_bad_file_says_what_is_wrong() {
    let error = |file: &str| VectorAnimation::parse(file).expect_err("a bad file");
    assert!(matches!(error("{"), VectorAnimationError::Json(_)));
    assert_eq!(error("{}"), VectorAnimationError::Missing("w"));
    let top = |rest: &str| format!(r#"{{"w":10,"h":10,"fr":30,"ip":0,{rest}}}"#);
    assert_eq!(error(&top(r#""op":0"#)), VectorAnimationError::Empty);
    assert_eq!(
        error(&top(r#""op":"x""#)),
        VectorAnimationError::Wrong("op")
    );
    let ellipse = r#""op":9,"layers":[{"ty":4,"shapes":[{"ty":"el","p":{"k":0}}]}]"#;
    assert_eq!(error(&top(ellipse)), VectorAnimationError::Missing("s"));
    // A composition that holds itself ends.
    let own = r#"{"ty":0,"refId":"a","w":9,"h":9,"ip":0,"op":9}"#;
    let own = format!(r#""op":9,"assets":[{{"id":"a","layers":[{own},{own}]}}],"layers":[{own}]"#);
    let scene = read(&top(&own)).scene(0.0, [10.0, 10.0], None);
    assert!(scene.draws().is_empty());
}

/// Paints once, as a window would.
fn show(root: &mut Box<dyn Widget>) {
    show_with(root, false);
}

fn show_with(root: &mut Box<dyn Widget>, reduced_motion: bool) {
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(reduced_motion);
    let (mut p, mut t, mut op, mut ot, mut h) = Default::default();
    let (mut boxes, mut scene, mut overlay) = (HashMap::new(), Vec::new(), Vec::new());
    let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut h, &mut boxes);
    out.scene = Some(&mut scene);
    out.overlay_scene = Some(&mut overlay);
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(400.0, 300.0),
        &theme,
        400.0,
        300.0,
        &mut out,
    );
    assert_eq!(scene.len(), 1);
}

fn at(root: &dyn Widget) -> f32 {
    root.as_any()
        .downcast_ref::<Md3VectorAnimation>()
        .expect("the component")
        .progress()
}

#[test]
fn it_plays_once_on_screen_rests_and_plays_again() {
    let playing = Signal::new(true);
    let mut root: Box<dyn Widget> = Box::new(
        Md3VectorAnimation::new(&read(SPINNER))
            .with_playing(playing)
            .with_repeat(false)
            .with_speed(2.0),
    );
    assert!(
        !tick(&mut root, 0.1) && at(root.as_ref()) == 0.0,
        "not shown yet"
    );
    show(&mut root);
    tick(&mut root, 0.1);
    assert!((at(root.as_ref()) - 0.2).abs() < 1e-4);
    playing.set(false);
    tick(&mut root, 0.1);
    assert!(!tick(&mut root, 0.1) && root.tick_idle(), "paused");
    assert!((at(root.as_ref()) - 0.2).abs() < 1e-4);
    playing.set(true);
    for _ in 0..6 {
        tick(&mut root, 0.1);
    }
    assert_eq!(at(root.as_ref()), 1.0);
    assert!(root.tick_idle(), "ended");
    playing.set(false);
    tick(&mut root, 0.1);
    playing.set(true);
    tick(&mut root, 0.1);
    assert!(at(root.as_ref()) < 0.5, "from the start");
}

#[test]
fn the_app_moves_it_and_reduced_motion_shows_the_end() {
    let progress = Signal::new(0.25f32);
    let mut root: Box<dyn Widget> =
        Box::new(Md3VectorAnimation::new(&read(SPINNER)).with_progress(progress));
    show(&mut root);
    tick(&mut root, 0.016);
    assert!(root.tick_idle());
    progress.set(0.75);
    tick(&mut root, 0.016);
    assert_eq!(at(root.as_ref()), 0.75);

    let mut root: Box<dyn Widget> =
        Box::new(Md3VectorAnimation::new(&read(SPINNER)).with_label("Loading"));
    show_with(&mut root, true);
    tick(&mut root, 0.016);
    assert!(root.tick_idle());
    assert_eq!(at(root.as_ref()), 1.0);
    let node = root
        .accessibility_node(LayoutRect::new(0.0, 0.0, 10.0, 10.0))
        .expect("it has a label");
    assert_eq!(node.role, AccessibilityRole::Image);
    assert_eq!(node.label.as_deref(), Some("Loading"));
}

#[test]
fn paths_keep_their_order_and_proportion_in_another_box() {
    let scene = read(CARD).scene(0.5, [400.0, 200.0], None);
    let draws = scene.draws();
    assert_eq!(draws.len(), 2, "the backdrop and the card over it");
    let VectorItem::Fill { path, .. } = &draws[0].item else {
        panic!("the backdrop")
    };
    let xs = path.points().iter().map(|p| p.0);
    let (low, high) = xs.fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
    assert_eq!((low, high), (100.0, 300.0));
}
