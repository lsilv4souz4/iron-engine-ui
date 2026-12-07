//! Animating real widgets. Signals drive paint or layout, a scope undoes
//! everything when its page goes away, and a finished animation stops asking for frames.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::css::queries::MediaQuery;
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

const W: f32 = 600.0;
const H: f32 = 400.0;

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("animate", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        host.frame();
        host
    }
    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
    /// One frame of `ms` milliseconds; returns whether more are needed.
    fn step(&mut self, ms: u64) -> bool {
        self.now += Duration::from_millis(ms);
        let active = self.app.step_frame_with_now(self.now).1;
        self.frame();
        active
    }
    fn settle(&mut self) {
        for _ in 0..200 {
            if !self.step(16) {
                break;
            }
        }
        self.frame();
    }
    fn counters(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn root(&self) -> &dyn Widget {
        self.app.root_widget().expect("root")
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn tagged(props: &MotionProps) -> Md3Animated {
    Md3Animated::new(props.clone(), Md3Button::new("a", ButtonVariant::Filled))
}

/// First widget of type `T`, depth first.
fn find<T: 'static>(widget: &dyn Widget) -> Option<&T> {
    if let Some(found) = widget.as_any().downcast_ref::<T>() {
        return Some(found);
    }
    widget
        .children()
        .iter()
        .find_map(|child| find::<T>(child.as_ref()))
}

fn sized(props: &MotionProps, w: f32, h: f32) -> Md3Animated {
    Md3Animated::new(props.clone(), FlexContainer::col()).with_layout_style(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(w))
            .with_height(CssValue::Dp(h)),
    )
}

#[test]
fn a_color_tween_on_a_button_changes_only_the_background_and_repaints_part_of_the_screen() {
    let red = Argb::from_rgb(255, 0, 0);
    let blue = Argb::from_rgb(0, 0, 255);
    let color = MotionValue::new(red);
    let scope = MotionScope::new();
    let button = Md3Button::new("Save", ButtonVariant::Filled).with_container_color(&color);
    let mut column = FlexContainer::col().with_child(scope.view(button));
    for _ in 0..30 {
        column = column.with_child(Md3Button::new("vizinho", ButtonVariant::Outlined));
    }
    let mut host = Host::new(column);
    host.settle();

    let scheme = *ThemeManager::default().scheme();
    let before = find::<Md3Button>(host.root())
        .unwrap()
        .resolve_colors(&scheme);
    assert_eq!(before.0, red);

    scope.add(color.to(blue).with_duration(0.2).with_ease(Ease::linear()));
    let base = host.counters();
    host.step(100);
    let spent = host.counters().since(base);
    assert_eq!(
        spent.layout_calls, 0,
        "a color tween must not lay out: {spent:?}"
    );
    assert!(
        spent.paint.widgets_rendered <= 3,
        "only the button redraws, not its 30 neighbors: {:?}",
        spent.paint
    );

    let mid = find::<Md3Button>(host.root())
        .unwrap()
        .resolve_colors(&scheme);
    assert_ne!(mid.0, before.0, "the background moved");
    assert_ne!(mid.0, blue, "half way, not at the end");
    assert_eq!(mid.1, before.1, "the label color did not");
    assert_eq!(mid.2, before.2, "the border did not");
    assert_eq!(mid.4, before.4, "the elevation did not");

    host.settle();
    let end = find::<Md3Button>(host.root())
        .unwrap()
        .resolve_colors(&scheme);
    assert_eq!(end.0, blue);
    assert!(!host.step(16), "a finished tween stops asking for frames");
}

#[test]
fn leaving_the_page_undoes_the_scope() {
    let props = MotionProps::new();
    let external = Signal::new(0.0f32);
    let scope = MotionScope::new();
    let page = scope.view(tagged(&props));
    scope.add(props.x.to(50.0).with_duration(0.1));
    scope.add(
        Tween::to(0.0f32, 9.0)
            .with_duration(0.1)
            .with_target(move |v| external.set(*v)),
    );

    let mut slot = FlexContainer::col().with_child(page);
    for _ in 0..20 {
        slot.tick(0.016);
    }
    assert_eq!(props.x.get(), 50.0);
    assert_eq!(external.get_untracked(), 9.0);

    drop(slot);
    assert_eq!(props.x.get(), 0.0, "the animated property came back");
    assert_eq!(external.get_untracked(), 0.0, "and so did any other target");
    assert!(!scope.is_busy(), "and nothing is left running");
}

#[test]
fn a_newer_tween_on_a_value_takes_over_and_revert_restores_the_first_value() {
    let value = MotionValue::new(1.0f32);
    let mut first = value.to(10.0).with_duration(1.0).with_ease(Ease::linear());
    first.tick(0.5);
    assert_eq!(value.get(), 5.5);
    let mut second = value.to(0.0).with_duration(1.0).with_ease(Ease::linear());
    first.tick(0.1);
    second.tick(0.5);
    assert_eq!(value.get(), 2.75, "the old tween no longer writes");
    second.revert();
    first.revert();
    assert_eq!(value.get(), 1.0, "back to before any tween");
}

#[test]
fn paint_properties_compose_a_matrix_without_laying_out() {
    let props = MotionProps::new();
    let scope = MotionScope::new();
    let mut host = Host::new(FlexContainer::col().with_child(scope.view(tagged(&props))));
    host.settle();
    scope.add(
        props
            .x
            .to(40.0)
            .with_duration(0.1)
            .with_ease(Ease::linear()),
    );
    scope.add(
        props
            .opacity
            .to(0.5)
            .with_duration(0.1)
            .with_ease(Ease::linear()),
    );
    let base = host.counters();
    host.step(50);
    assert_eq!(host.counters().since(base).layout_calls, 0);
    let view = find::<Md3Animated>(host.root()).unwrap();
    let opacity = view.paint_opacity();
    assert!(opacity > 0.5 && opacity < 1.0, "half way: {opacity}");
    let matrix = view.paint_transform(LayoutRect::new(0.0, 0.0, 10.0, 10.0));
    // Both tweens share the clock: opacity 1 -> 0.5 and x 0 -> 40.
    assert!(close(matrix.point(0.0, 0.0)[0], (1.0 - opacity) * 80.0));
    host.settle();
    assert!(!host.step(16), "idle after the end");
}

#[test]
fn size_animates_through_layout_and_starts_from_the_measured_size() {
    let props = MotionProps::new();
    let scope = MotionScope::new();
    let mut host =
        Host::new(FlexContainer::col().with_child(scope.view(sized(&props, 100.0, 40.0))));
    host.settle();
    assert!(
        close(props.measured().width, 100.0),
        "{:?}",
        props.measured()
    );

    scope.add(
        props
            .width
            .to(200.0)
            .with_duration(0.1)
            .with_ease(Ease::linear()),
    );
    let base = host.counters();
    host.step(50);
    assert!(
        host.counters().since(base).layout_calls > 0,
        "size is layout"
    );
    let width = props.measured().width;
    assert!(width > 100.0 && width < 200.0, "from 100, moving: {width}");

    scope.revert();
    host.settle();
    assert!(
        close(props.measured().width, 100.0),
        "back to its own size: {:?}",
        props.measured()
    );
}

#[test]
fn reveal_and_filter_become_group_effects_and_leave_none_behind() {
    let props = MotionProps::new();
    let scope = MotionScope::new();
    let mut host =
        Host::new(FlexContainer::col().with_child(scope.view(sized(&props, 100.0, 100.0))));
    host.settle();
    assert!(find::<Md3Animated>(host.root())
        .unwrap()
        .paint_effects()
        .is_none());

    scope.add(
        props
            .reveal
            .to([0.0, 0.0, 0.5, 0.0])
            .with_duration(0.1)
            .with_ease(Ease::linear()),
    );
    scope.add(
        props
            .filter
            .to(MotionFilter::default().with_blur(4.0))
            .with_duration(0.1)
            .with_ease(Ease::linear()),
    );
    host.settle();
    let view = find::<Md3Animated>(host.root()).unwrap();
    let effects = view.paint_effects().expect("effects").clone();
    assert!(view.requires_ordered_paint());
    assert_eq!(effects.filters, vec![BoxFilter::Blur(4.0)]);
    let Some(BoxMask::Path(points)) = &effects.mask else {
        panic!("a clip polygon")
    };
    assert!(
        points.iter().all(|p| p[0] <= 50.01),
        "right half hidden: {points:?}"
    );

    scope.revert();
    host.settle();
    assert!(find::<Md3Animated>(host.root())
        .unwrap()
        .paint_effects()
        .is_none());
}

#[test]
fn reduced_motion_fades_in_place_instead_of_moving() {
    let props = MotionProps::new();
    let mut view = tagged(&props);
    view.set_reduced_motion(true);
    let mut tween = props.x.to(100.0).with_duration(1.0);
    tween.tick(0.016);
    assert_eq!(props.x.get(), 100.0, "no travel: straight to the end");
    view.tick(0.0);
    assert!(
        view.paint_opacity() < 0.05,
        "and it fades in: {}",
        view.paint_opacity()
    );
    let mut opacity = view.paint_opacity();
    while view.tick(0.016) {
        assert!(view.paint_opacity() >= opacity);
        opacity = view.paint_opacity();
    }
    assert_eq!(view.paint_opacity(), 1.0);
}

#[test]
fn reduced_motion_can_jump_without_a_fade() {
    let props = MotionProps::new();
    props.set_reduced_motion_policy(ReducedMotion::JumpToEnd);
    let mut view = tagged(&props);
    view.set_reduced_motion(true);
    let mut tween = props.x.to(100.0).with_duration(1.0);
    tween.tick(0.016);
    assert_eq!(props.x.get(), 100.0);
    assert!(!view.tick(0.0));
    assert_eq!(view.paint_opacity(), 1.0);
}

#[test]
fn a_follower_retargets_from_where_it_is_and_then_stops() {
    let value = MotionValue::new(0.0f32);
    let scope = MotionScope::new();
    let mut view = scope.view(FlexContainer::col());
    let follower = scope.follower(&value, 0.1, Ease::linear());
    view.tick(0.0);
    follower.set_target(100.0);
    assert!(scope.is_busy(), "a new target wakes the scope");
    view.tick(0.05);
    assert!(close(value.get(), 50.0));
    follower.set_target(0.0);
    view.tick(0.05);
    assert!(close(value.get(), 25.0), "{}", value.get());
    assert!(!view.tick(0.05));
    assert!(!scope.is_busy());
    assert_eq!(value.get(), 0.0);
}

#[test]
fn a_scope_for_a_screen_size_runs_only_while_the_query_matches() {
    let wide = MotionValue::new(0.0f32);
    let w2 = wide.clone();
    let scope = MotionScope::when(MediaQuery::MinWidth(500.0), move |scope| {
        scope.add(w2.to(1.0).with_duration(0.0));
    });
    let mut host = Host::new(FlexContainer::col().with_child(scope.view(FlexContainer::col())));
    host.settle();
    assert_eq!(wide.get(), 1.0, "600 dp matches");

    // The window shrinks: the scope is undone with nothing else changing.
    assert!(host.app.build_main_scene(400, H as u32));
    assert_eq!(wide.get(), 0.0, "400 dp no longer matches");

    let narrow = MotionValue::new(0.0f32);
    let n2 = narrow.clone();
    let scope = MotionScope::when(MediaQuery::MaxWidth(500.0), move |scope| {
        scope.add(n2.to(1.0).with_duration(0.0));
    });
    let mut host = Host::new(FlexContainer::col().with_child(scope.view(FlexContainer::col())));
    host.settle();
    assert_eq!(narrow.get(), 0.0, "600 dp does not");
}

#[test]
fn a_scope_can_follow_reduced_motion() {
    let calm = MotionValue::new(0.0f32);
    let c2 = calm.clone();
    let scope = MotionScope::when_reduced_motion(true, move |scope| {
        scope.add(c2.to(1.0).with_duration(0.0));
    });
    let mut view = scope.view(FlexContainer::col());
    view.tick(0.016);
    assert_eq!(calm.get(), 0.0);
    view.set_reduced_motion(true);
    view.tick(0.016);
    assert_eq!(calm.get(), 1.0);
    view.set_reduced_motion(false);
    view.tick(0.016);
    assert_eq!(calm.get(), 0.0, "reverted once the condition ends");
}

#[test]
fn stagger_infers_the_grid_from_measured_positions() {
    // Three columns, two rows, as a layout placed them.
    let at: Vec<[f32; 2]> = (0..6)
        .map(|i| [(i % 3) as f32 * 100.0, (i / 3) as f32 * 50.0])
        .collect();
    let measured = Stagger::amount(1.0)
        .with_from(StaggerFrom::Center)
        .delays_for_layout(&at);
    let manual = Stagger::amount(1.0)
        .with_from(StaggerFrom::Center)
        .with_grid(3)
        .delays(6);
    assert_eq!(measured, manual);
}
