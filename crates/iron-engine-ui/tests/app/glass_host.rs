//! Interactive glass in a real host loop: a press on the glass lights it and
//! the light fades to rest with no user input, then no more frames
//! (stage 3 of the glass plan).
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::window::WinitApp;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

#[test]
fn a_press_on_glass_fades_back_to_rest_in_the_host() {
    let glass = Md3Material::glass(GlassVariant::Regular, Md3Text::new("Glass"))
        .with_interactive(true)
        .with_layout_style(
            FlexDivStyle::col()
                .with_width(CssValue::Dp(200.0))
                .with_height(CssValue::Dp(80.0)),
        );
    let root = FlexContainer::new(FlexDivStyle::col()).with_child(glass);
    let mut app = WinitApp::new("glass", 600, 400).with_root(root);
    let mut now = Instant::now();
    let mut frame = |app: &mut WinitApp| {
        now += Duration::from_millis(17);
        let (_, animating) = app.step_frame_with_now(now);
        assert!(app.build_main_scene(600, 400));
        animating
    };
    assert!((0..60).any(|_| !frame(&mut app)), "rests before the touch");
    app.pointer_moved(LogicalPoint::new(40.0, 40.0));
    app.pointer_button(true, 0);
    app.pointer_button(false, 0);
    assert!(frame(&mut app), "the touch lights up and animates");
    let settle = (0..120).position(|_| !frame(&mut app));
    assert!(settle.is_some_and(|f| f <= 40), "apaga sozinho: {settle:?}");
    assert!(!frame(&mut app), "then, no frame");
}
