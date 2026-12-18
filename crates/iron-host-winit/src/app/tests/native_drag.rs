use super::*;
fn dragging_host() -> WinitApp {
    let mut app = WinitApp::new("Test", 800, 600);
    if let Some(mut gesture) = iron_components::docking::NativeDockGesture::new([0.0, 0.0], 1.5) {
        gesture.update([100.0, 0.0]);
        // The gesture became a drag: the host published its session.
        let drag = iron_components::docking::DockPanelDrag::new(
            iron_engine_core::docking::PanelId::new("panel"),
            "Panel",
            WidgetId(9_300_001),
            LogicalPoint::new(0.0, 0.0),
        );
        let published = iron_engine_core::core::drag_drop::start_host_drag(
            LogicalPoint::new(0.0, 0.0),
            drag.clone().drag_start(),
        );
        assert!(published);
        app.native_drag = Some(ActiveNativeDrag {
            source: WindowId::from(7),
            gesture,
            screen: [100.0, 0.0],
            drag,
            published,
        });
    }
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
    assert!(!iron_engine_core::core::drag_drop::drag_active());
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
        assert!(!iron_engine_core::core::drag_drop::drag_active());
    }
    let mut app = dragging_host();
    app.suspend_native_windows();
    assert!(app.native_drag.is_none());
    assert!(!iron_engine_core::core::drag_drop::drag_active());
}
