//! Retained contract, leftovers group: each migrated widget
//! settles clean, goes idle and, once settled, an extra frame does no
//! layout work.

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3FloatingToolbar, Md3Slider, Md3Snackbar, Md3SplitPane, Md3Switch, Md3Toolbar, Md3TooltipBox,
    SliderOrientation, SnackbarController, SplitPaneAxis, ToolbarAction, ToolbarItem, ToolbarSlot,
    TooltipContent,
};
use md3_icons::Md3IconPaths;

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
        let app = WinitApp::new("retained leftovers", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        for _ in 0..80 {
            host.frame();
            if !host.step() {
                break;
            }
        }
        host.frame();
        host.step();
        host.frame();
        // The tick visit the motion policy pushed by the first frame asks
        // for (see `Twin::settle`), then frames until it rests again.
        host.app.advance_animations(Duration::ZERO);
        for _ in 0..10 {
            host.step();
            host.frame();
        }
        host
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
    fn counters(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn assert_settled(&mut self, what: &str) {
        let clean = self.app.root_widget().map(|r| r.layout_clean());
        assert_eq!(clean, Some(true), "{what} never settles clean");
        // `step` returning `false` is not enough. A wrapper that
        // ticked its leaf child directly returned `false` too, while the
        // child, and so the whole tree, never went idle: every tick pass
        // visited it and marked its paint.
        let idle = self.app.root_widget().map(|r| r.tick_idle());
        assert_eq!(idle, Some(true), "{what} never settles idle");
        let before = self.counters();
        for _ in 0..30 {
            assert!(!self.step(), "{what} keeps animating");
        }
        assert_eq!(
            self.counters().since(before).performed(),
            WorkCounters::default(),
            "idle steps of a settled {what}"
        );
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert_eq!(spent.layout_calls, 0, "{what}: {spent:?}");
        assert_eq!(spent.layout.nodes_created, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_changed, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_laid_out, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.measure_evals, 0, "{what}: {:?}", spent.layout);
    }
}

#[test]
fn a_settled_slider_is_clean_and_idle() {
    let slider = Md3Slider::new("Volume", 0.0, 100.0, 40.0).with_steps(4);
    Host::new(slider).assert_settled("slider");
}

#[test]
fn a_settled_vertical_slider_is_clean_and_idle() {
    let slider =
        Md3Slider::new("Brightness", 0.0, 10.0, 3.0).with_orientation(SliderOrientation::Vertical);
    Host::new(slider).assert_settled("vertical slider");
}

#[test]
fn a_settled_floating_toolbar_is_clean_and_idle() {
    let bar = Md3FloatingToolbar::new(
        "Actions",
        vec![
            ToolbarAction::new("Edit", Md3IconPaths::EDIT),
            ToolbarAction::new("Favorite", Md3IconPaths::FAVORITE).toggleable(false),
        ],
    )
    .with_fab(Md3IconPaths::ADD, "New");
    Host::new(bar).assert_settled("floating toolbar");
}

#[test]
fn a_settled_navigation_drawer_is_clean_and_idle() {
    let drawer = Md3NavigationDrawer::standard(
        "Menu",
        Md3NavigationDrawer::destinations_only(vec![
            NavDestination::new("Home", Md3IconPaths::HOME),
            NavDestination::new("Profile", Md3IconPaths::FAVORITE),
        ]),
    )
    .with_selected(1);
    Host::new(drawer).assert_settled("navigation drawer");
}

#[test]
fn a_settled_toolbar_is_clean_and_idle() {
    let bar = Md3Toolbar::new("Formatting")
        .with_item(
            ToolbarSlot::Start,
            ToolbarItem::icon(Md3IconPaths::EDIT, "Edit"),
        )
        .with_item(
            ToolbarSlot::End,
            ToolbarItem::toggle(Md3IconPaths::FAVORITE, "Favorite", true),
        );
    Host::new(bar).assert_settled("toolbar");
}

#[test]
fn a_settled_collapsed_floating_toolbar_is_clean_and_idle() {
    let bar = Md3FloatingToolbar::new(
        "Actions",
        vec![ToolbarAction::new("Edit", Md3IconPaths::EDIT)],
    )
    .with_fab(Md3IconPaths::ADD, "New")
    .with_expanded(false);
    Host::new(bar).assert_settled("collapsed floating toolbar");
}

#[test]
fn a_settled_split_pane_is_clean_and_idle() {
    let split = Md3SplitPane::new(
        "Panels",
        SplitPaneAxis::Horizontal,
        vec![
            Box::new(Md3Switch::new(true)) as Box<dyn Widget>,
            Box::new(Md3Switch::new(false)),
        ],
    )
    .with_ratios(&[1.0, 3.0]);
    Host::new(split).assert_settled("split pane");
}

#[test]
fn a_settled_empty_snackbar_is_clean_and_idle() {
    let snackbar = Md3Snackbar::new(SnackbarController::new());
    Host::new(snackbar).assert_settled("empty snackbar");
}

#[test]
fn a_settled_tooltip_is_clean_and_idle() {
    let tip = Md3TooltipBox::new(Md3Switch::new(true), TooltipContent::plain("Active"));
    Host::new(tip).assert_settled("tooltip");
}
