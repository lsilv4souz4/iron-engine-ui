//! MCP `scroll` (found in manual tests): a wheel injected
//! at a point scrolls the view under it, even over a non-focusable node; the
//! old PageDown path left the page where it was.
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::Md3ScrollView;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

#[test]
fn an_injected_wheel_scrolls_the_view_under_the_point() -> Result<(), String> {
    let mut column = FlexContainer::col();
    for i in 0..60 {
        column.add_child(Md3Text::new(format!("Line {i}")));
    }
    let mut app = WinitApp::new("wheel", 400, 300).with_root(Md3ScrollView::new(column));
    let now = Instant::now();
    let frame = |app: &mut WinitApp, i: u64| {
        app.step_frame_with_now(now + Duration::from_millis(16 * i));
        assert!(app.build_main_scene(400, 300));
    };
    for i in 1..4 {
        frame(&mut app, i);
    }
    let offset = |app: &mut WinitApp| -> Result<f32, String> {
        Ok(app
            .root_widget_mut()
            .and_then(|r| r.as_any_mut().downcast_mut::<Md3ScrollView>())
            .ok_or("scroll view")?
            .scroll_offset())
    };
    assert_eq!(offset(&mut app)?, 0.0);
    assert!(app.inject_wheel(LogicalPoint::new(20.0, 100.0), 0.0, -400.0));
    for i in 4..30 {
        frame(&mut app, i);
    }
    assert!(
        offset(&mut app)? > 100.0,
        "scrolled down: {}",
        offset(&mut app)?
    );
    Ok(())
}
