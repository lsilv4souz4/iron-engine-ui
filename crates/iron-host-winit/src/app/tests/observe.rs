//! Observer panel (Ctrl/Cmd+Shift+D): closed it costs nothing; open it turns
//! the observer on, paints its sections over the app and keeps refreshing;
//! closed again, the observer is off and the host settles.

use super::*;
use iron_components::widgets::{ButtonVariant, Md3Button};
#[cfg(target_arch = "wasm32")]
use iron_engine_core::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

fn overlay_texts(app: &WinitApp) -> Vec<String> {
    let (_, _, _, text) = app.frame_commands();
    text.iter().map(|t| t.text.as_str().to_owned()).collect()
}

#[test]
fn the_panel_opens_paints_and_closes_back_to_idle() {
    let mut app =
        WinitApp::new("Observe", 640, 480).with_root(Md3Button::new("Save", ButtonVariant::Filled));
    let mut now = Instant::now();
    assert!(app.build_main_scene(640, 480));
    assert!(!app.observe_hud_open());
    assert!(!overlay_texts(&app).iter().any(|t| t.contains("CPU")));

    app.toggle_observe_hud();
    assert!(app.observe_hud_open());
    assert!(
        iron_engine_runtime::observe::global().is_enabled(),
        "opening turns it on"
    );
    for _ in 0..3 {
        now += Duration::from_millis(16);
        let _ = app.step_frame_with_now(now);
        assert!(app.build_main_scene(640, 480));
    }
    let texts = overlay_texts(&app);
    assert!(texts.iter().any(|t| t.contains("CPU")), "{texts:?}");
    now += Duration::from_millis(16);
    assert!(app.step_frame_with_now(now).1, "open: it keeps refreshing");

    app.toggle_observe_hud();
    assert!(
        !iron_engine_runtime::observe::global().is_enabled(),
        "closing turns it off"
    );
    let mut settled = false;
    for _ in 0..10 {
        now += Duration::from_millis(16);
        assert!(app.build_main_scene(640, 480));
        if !app.step_frame_with_now(now).1 {
            settled = true;
            break;
        }
    }
    assert!(settled, "closed: the host goes idle");
    assert!(!overlay_texts(&app).iter().any(|t| t.contains("CPU")));
}

/// A built scene leaves its layout and paint time for the frame record;
/// a frame that reuses the layout records no layout time.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs time to pass; the wasm32 clock stays at zero until a host injects one"
)]
fn a_built_scene_leaves_its_layout_and_paint_time_for_the_frame() {
    let mut app =
        WinitApp::new("Phases", 640, 480).with_root(Md3Button::new("Save", ButtonVariant::Filled));
    let _ = app.observe.take_phases();
    assert!(app.build_main_scene(640, 480));
    let (layout, paint, _) = app.observe.take_phases();
    assert!(layout > 0.0, "the first frame lays out: {layout}");
    assert!(paint >= 0.0);
    assert!(app.build_main_scene(640, 480));
    let (layout, _, _) = app.observe.take_phases();
    assert_eq!(layout, 0.0, "a clean tree reuses its layout");
}

/// A scene built for a frame that never ended is replaced by the next one,
/// not added to it; a secondary window's frame leaves the main window's
/// phases to the main frame.
#[test]
fn phases_belong_to_the_main_frame_that_built_them() {
    let app =
        WinitApp::new("Phases", 640, 480).with_root(Md3Button::new("Save", ButtonVariant::Filled));
    let _ = app.observe.take_phases();
    app.observe.add_scene(5.0, 1.0);
    app.observe.add_scene(2.0, 0.5);
    app.observe.add_tick(0.25);
    app.observe_frame_end_of("redraw", false);
    assert_eq!(
        app.observe.take_phases(),
        (2.0, 0.5, 0.25),
        "only the last scene counts, and the secondary frame took nothing"
    );
}
