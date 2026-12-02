//! Retained contract, navigation group: each migrated widget
//! settles clean, goes idle and, once settled, an extra frame does
//! no layout work at all.

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Switch, NavDestination};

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
        let app = WinitApp::new("retained navigation", W as u32, H as u32)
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

fn destinations() -> Vec<NavDestination> {
    vec![
        NavDestination::new("Home", "home"),
        NavDestination::new("Search", "search"),
        NavDestination::new("Profile", "person"),
    ]
}

#[test]
fn a_settled_navigation_bar_is_clean_and_idle() {
    let mut bar = Md3NavigationBar::new("Main", destinations());
    bar.select(1);
    Host::new(bar).assert_settled("navigation bar");
}

#[test]
fn a_settled_material_surface_is_clean_and_idle() {
    let surface = Md3Material::new(MaterialStyle::default(), Md3Switch::new(true));
    Host::new(surface).assert_settled("material surface");
}

#[test]
fn a_settled_adaptive_box_is_clean_and_idle() {
    let boxed = AdaptiveBox::new(480.0)
        .with_child(Md3Switch::new(true))
        .with_child(Md3Switch::new(false));
    Host::new(boxed).assert_settled("adaptive box");
}

#[test]
fn a_settled_navigation_rail_is_clean_and_idle() {
    let mut rail = Md3NavigationRail::new("Rail", destinations()).with_menu_button(true);
    rail.set_expanded(true);
    Host::new(rail).assert_settled("navigation rail");
}
