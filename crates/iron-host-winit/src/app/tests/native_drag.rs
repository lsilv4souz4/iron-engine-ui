use super::*;
fn dragging_host() -> WinitApp {
    let mut app = WinitApp::new("Test", 800, 600);
    if let Some(mut gesture) = iron_components::docking::NativeDockGesture::new([0.0, 0.0], 1.5) {
        gesture.update([100.0, 0.0]);
        app.native_drag = Some(ActiveNativeDrag {
            source: WindowId::from(7),
            gesture,
            screen: [100.0, 0.0],
        });
    }
    app.docking_preview = Some(LayoutRect::new(0.0, 0.0, 100.0, 100.0));
    app
}
#[test]
fn native_drag_escape_clears_preview_without_dispatching_widget_action() {
    let mut app = dragging_host();
    assert!(!app.native_drag_key(
        &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
        ElementState::Pressed
    ));
    assert!(app.native_drag_key(
        &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape),
        ElementState::Pressed
    ));
    assert!(app.native_drag.is_none());
    assert!(app.docking_preview.is_none());
    assert!(!app.native_drag_key(
        &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape),
        ElementState::Pressed
    ));
}
#[test]
fn native_drag_cancels_on_source_lifecycle_but_not_other_window_focus() {
    for event in [
        WindowEvent::Focused(false),
        WindowEvent::CloseRequested,
        WindowEvent::Destroyed,
        WindowEvent::Occluded(true),
        WindowEvent::Resized(winit::dpi::PhysicalSize::new(0, 600)),
    ] {
        let mut app = dragging_host();
        assert!(!app.native_drag_event(WindowId::from(8), &WindowEvent::Focused(false)));
        assert!(app.native_drag.is_some());
        assert!(!app.native_drag_event(WindowId::from(7), &event));
        assert!(app.native_drag.is_none());
        assert!(app.docking_preview.is_none());
    }
    let mut app = dragging_host();
    app.suspend_native_windows();
    assert!(app.native_drag.is_none());
    assert!(app.docking_preview.is_none());
}
