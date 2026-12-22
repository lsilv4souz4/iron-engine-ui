#![cfg_attr(not(feature = "ui"), allow(missing_docs))]
#![cfg(feature = "ui")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The transitions between screens: both are drawn, the one on top decides,
//! the back gesture holds them, and nothing is left behind.

#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use iron_engine_ui::layout::engine::LayoutBoxes;

use common::{Route, Tab};
use iron_engine_ui::core::theme::{TextDirection, ThemeManager};
use iron_engine_ui::core::widget::{
    render_widget_tree, tick_child, FlexContainer, RenderOutput, Widget,
};
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::{CssContext, CssValue};
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::motion::{Md3Animated, MotionProps, SharedElement};
use iron_engine_ui::prelude::Affine2;
use iron_router::ui::{Router, RouterView, ScreenTransition};
use iron_router::Navigator;

const W: f32 = 800.0;
const H: f32 = 600.0;

/// A screen as tall as the window.
fn page() -> Box<dyn Widget> {
    let mut page = FlexContainer::col();
    page.style = page.style.with_height(CssValue::Dp(H));
    Box::new(page)
}

struct App {
    router: Router<Route>,
    view: Box<dyn Widget>,
    ctx: CssContext,
    theme: ThemeManager,
}

impl App {
    fn new(transition: ScreenTransition) -> Self {
        Self::with_screens(transition, |_| page())
    }

    fn with_screens(
        transition: ScreenTransition,
        screen: impl Fn(&Route) -> Box<dyn Widget> + 'static,
    ) -> Self {
        let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
        let view = RouterView::new(router.clone(), screen).with_transition(transition);
        let mut app = Self {
            router,
            view: Box::new(view),
            ctx: CssContext::new(W, H),
            theme: ThemeManager::default(),
        };
        app.draw();
        app
    }

    fn view(&mut self) -> &mut RouterView<Route> {
        self.view.as_any_mut().downcast_mut().unwrap()
    }

    fn draw(&mut self) {
        let (mut p, mut t, mut op, mut ot, mut h) = Default::default();
        let (mut scene, mut overlay, mut boxes) = (Vec::new(), Vec::new(), LayoutBoxes::default());
        let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut h, &mut boxes);
        out.scene = Some(&mut scene);
        out.overlay_scene = Some(&mut overlay);
        let mut engine = LayoutEngine::new();
        render_widget_tree(
            &mut self.view,
            &mut engine,
            &self.ctx,
            &self.theme,
            W,
            H,
            &mut out,
        );
    }

    /// The frames in the stage, bottom first: their matrix and opacity.
    fn frames(&self) -> Vec<([f32; 6], f32)> {
        let rect = LayoutRect::new(0.0, 0.0, W, H);
        self.view
            .children()
            .iter()
            .map(|c| (c.paint_transform(rect).0, c.paint_opacity()))
            .collect()
    }

    fn play(&mut self, seconds: f32) {
        for _ in 0..(seconds * 100.0).round() as u32 {
            tick_child(self.view.as_mut(), 0.01);
        }
    }

    fn rest(&mut self) {
        let frames = (0..400).position(|_| !tick_child(self.view.as_mut(), 0.01));
        assert!(frames.is_some(), "the transition ends");
        assert!(!self.view().is_in_transition());
        tick_child(self.view.as_mut(), 0.01);
        assert!(self.view.tick_idle(), "and costs nothing after it");
        for (matrix, opacity) in self.frames() {
            assert_eq!((matrix, opacity), (Affine2::IDENTITY.0, 1.0));
        }
    }
}

#[test]
fn a_push_draws_both_screens_and_leaves_one() {
    let mut app = App::new(ScreenTransition::Slide);
    let first = app.view().visible_entries()[0];
    let first_id = app.view().screen_id(first).unwrap();
    app.router.push(Route::Camera { id: 1 });
    app.draw();
    let start = app.frames();
    assert_eq!(start.len(), 2, "both screens are in the tree");
    assert_eq!((start[0].0[4], start[1].0[4]), (0.0, W));
    app.play(0.08);
    let half = app.frames();
    assert!(half[1].0[4] > 0.0 && half[1].0[4] < W, "{half:?}");
    assert!(half[0].0[4] < 0.0, "the one below gives way: {half:?}");
    app.rest();
    assert_eq!(app.view.children().len(), 1);
    assert_eq!(app.view().screen_id(first), Some(first_id), "hidden, alive");
    assert_eq!(app.view().mounted_count(), 2);
}

#[test]
fn a_pop_shows_the_old_screen_leaving_and_then_drops_it() {
    let mut app = App::new(ScreenTransition::Slide);
    app.router.push(Route::Camera { id: 1 });
    app.draw();
    app.rest();
    app.router.pop();
    app.draw();
    assert_eq!(app.view().mounted_count(), 1, "the state has one entry");
    app.play(0.08);
    let half = app.frames();
    assert_eq!(half.len(), 2);
    assert!(half[0].0[4] < 0.0 && half[1].0[4] > 0.0, "{half:?}");
    app.rest();
    assert_eq!(app.view.children().len(), 1);
}

#[test]
fn a_back_before_the_end_turns_around_where_it_is() {
    let mut app = App::new(ScreenTransition::Slide);
    app.router.push(Route::Camera { id: 1 });
    app.draw();
    app.play(0.1);
    let there = app.frames()[1].0[4];
    app.router.pop();
    app.draw();
    let turned = app.frames()[1].0[4];
    assert!((turned - there).abs() < 1.0, "{there} then {turned}");
    app.rest();
}

#[test]
fn the_back_gesture_holds_the_screens_and_lets_go_both_ways() {
    let mut app = App::new(ScreenTransition::Slide);
    app.router.push(Route::Camera { id: 1 });
    app.draw();
    app.rest();

    assert!(app.view.predictive_back(Some(0.0)));
    for progress in [0.25, 0.5] {
        app.view.predictive_back(Some(progress));
        app.draw();
        let frames = app.frames();
        assert_eq!(frames.len(), 2);
        assert!((frames[1].0[4] - W * progress).abs() < 1.0, "{frames:?}");
        assert!(
            !tick_child(app.view.as_mut(), 0.01),
            "a held gesture asks for no frames"
        );
    }
    // Cancelled: the same screen comes back and nothing changed.
    let before = app.router.version();
    app.view.predictive_back(None);
    app.rest();
    assert_eq!(app.view.children().len(), 1);
    assert_eq!(app.router.version(), before);

    // Committed: it goes on from the finger.
    app.view.predictive_back(Some(0.5));
    assert!(app.view.dismiss_active_modal());
    app.draw();
    let x = app.frames()[1].0[4];
    assert!((x - W * 0.5).abs() < 1.0, "goes on from the finger: {x}");
    app.rest();
    assert_eq!(app.router.current(), Some(Route::Cameras));
    assert_eq!(app.view().mounted_count(), 1);
}

#[test]
fn right_to_left_the_edges_swap() {
    let mut app = App::new(ScreenTransition::Slide);
    app.theme.set_text_direction(TextDirection::Rtl);
    app.draw();
    app.router.push(Route::Camera { id: 1 });
    app.draw();
    assert_eq!(app.frames()[1].0[4], -W);
    app.rest();
}

#[test]
fn tabs_fade_and_reduced_motion_only_fades() {
    let mut app = App::new(ScreenTransition::Slide);
    app.router.switch_tab(Tab::Plates);
    app.draw();
    app.play(0.05);
    let frames = app.frames();
    assert!(frames[1].1 > 0.0 && frames[1].1 < 1.0, "{frames:?}");
    assert!(frames[1].0[0] < 1.0 && frames[0].1 == 1.0);
    app.rest();

    app.theme.set_reduced_motion(true);
    app.draw();
    app.router.push(Route::Camera { id: 1 });
    app.draw();
    app.play(0.05);
    let frames = app.frames();
    assert_eq!(frames[1].0, Affine2::IDENTITY.0);
    assert!(frames[1].1 > 0.0 && frames[1].1 < 1.0, "{frames:?}");
    app.rest();
}

#[test]
fn a_modal_rises_over_the_screen_that_stays() {
    let mut app = App::new(ScreenTransition::Slide);
    app.router.present(Route::Camera { id: 1 });
    app.draw();
    let frames = app.frames();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[1].0[5], H, "from the bottom edge: {frames:?}");
    app.play(0.15);
    assert_eq!(app.frames()[0].0, Affine2::IDENTITY.0, "still in sight");
    app.rest();
    app.router.dismiss();
    app.draw();
    app.play(0.1);
    assert!(app.frames()[1].0[5] > 0.0);
    app.rest();
    assert_eq!(app.view.children().len(), 1);
}

#[test]
fn a_zoom_starts_at_the_element_and_returns_to_it() {
    let element = SharedElement::new();
    let source = element.clone();
    let mut app =
        App::with_screens(
            ScreenTransition::Zoom(element.clone()),
            move |route| match route {
                Route::Cameras => {
                    let mut page = FlexContainer::col();
                    page.style = page
                        .style
                        .with_height(CssValue::Dp(H))
                        .with_padding_all(40.0);
                    let thumb = FlexDivStyle::col()
                        .with_width(CssValue::Dp(160.0))
                        .with_height(CssValue::Dp(90.0));
                    page.add_child(
                        Md3Animated::new(MotionProps::new(), FlexContainer::col())
                            .with_layout_style(thumb)
                            .with_shared_element(&source),
                    );
                    Box::new(page)
                }
                _ => page(),
            },
        );
    let place = element.place().expect("laid out");
    assert_eq!((place.width, place.height), (160.0, 90.0));
    app.router.push(Route::Camera { id: 1 });
    app.draw();
    let corner = |app: &App| {
        let (m, _) = app.frames()[1];
        let at = Affine2(m).point(0.0, 0.0);
        let end = Affine2(m).point(W, 0.0);
        [at[0], at[1], end[0] - at[0]]
    };
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.5);
    let start = corner(&app);
    assert!(near(start, [place.x, place.y, place.width]), "{start:?}");
    app.rest();
    // Held back all the way, it is on the element again.
    app.view.predictive_back(Some(1.0));
    app.draw();
    let end = corner(&app);
    assert!(near(end, [place.x, place.y, place.width]), "{end:?}");
    app.view.predictive_back(None);
    app.rest();
}
