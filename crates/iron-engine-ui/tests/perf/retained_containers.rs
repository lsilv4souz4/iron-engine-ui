//! Retained containers
//! whose children were not retained never settled clean
//! (`Md3ChipsField`, `Md3TabView` -> `Md3Tabs`). Everything is counted.

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3ChipsField, Md3Switch, Md3Tabs, TabItem, TabsVariant};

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
        let app = WinitApp::new("retained", W as u32, H as u32)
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
        assert_eq!(spent.layout.nodes_created, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_changed, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_laid_out, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.measure_evals, 0, "{what}: {:?}", spent.layout);
    }
}

#[test]
fn a_settled_chips_field_is_clean_and_idle() {
    let field = Md3ChipsField::new("Recipients").with_values(vec![
        "ana@example.com".to_owned(),
        "bia@example.com".to_owned(),
        "caio@example.com".to_owned(),
    ]);
    Host::new(field).assert_settled("chips field");
}

#[test]
fn a_settled_tab_view_is_clean_and_idle() {
    let tabs = Md3Tabs::new(
        "Sections",
        vec![
            TabItem::new("One"),
            TabItem::new("Two"),
            TabItem::new("Three"),
        ],
        TabsVariant::Primary,
    );
    let view = tabs.with_panels(vec![
        Box::new(Md3Switch::new(true)) as Box<dyn Widget>,
        Box::new(Md3Switch::new(false)),
        Box::new(Md3Switch::new(true)),
    ]);
    Host::new(view).assert_settled("tab view");
}

#[test]
fn a_settled_input_group_is_clean_and_idle() {
    let group = Md3InputGroup::new(Md3TextField::new("Site").with_value("example"))
        .with_leading_text("https://")
        .with_trailing_text(".com");
    Host::new(group).assert_settled("input group");
}
