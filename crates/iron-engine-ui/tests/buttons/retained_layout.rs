//! Buttons: segmented button and toggle button use the retained
//! layout. After settling, an extra frame redoes neither layout nor animation
//! work.

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3ColorPicker, Md3SegmentedButton, Md3ToggleButton, SegmentedButtonMode,
    SegmentedButtonSegment, ToggleButtonVariant,
};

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
        let app = WinitApp::new("retained buttons", W as u32, H as u32)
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
        assert_eq!(spent.layout_calls, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_created, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_changed, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_laid_out, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.measure_evals, 0, "{what}: {:?}", spent.layout);
    }
}

#[test]
fn a_settled_segmented_button_is_clean_and_idle() -> Result<(), String> {
    let segmented = Md3SegmentedButton::new(
        "View",
        vec![
            SegmentedButtonSegment::new("Day"),
            SegmentedButtonSegment::new("Week").with_icon("calendar_view_week"),
            SegmentedButtonSegment::new("Month"),
        ],
        SegmentedButtonMode::Single,
    )
    .map_err(|e| format!("{e:?}"))?;
    Host::new(segmented).assert_settled("segmented button");
    Ok(())
}

#[test]
fn a_settled_toggle_button_is_clean_and_idle() {
    let toggle = Md3ToggleButton::new("Bold", ToggleButtonVariant::Outlined)
        .with_icon("format_bold")
        .with_selected(true);
    Host::new(toggle).assert_settled("toggle button");
}

#[test]
fn a_settled_color_picker_is_clean_and_idle() {
    Host::new(Md3ColorPicker::default()).assert_settled("color picker");
}
