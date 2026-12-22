use super::*;
use iron_components::widgets::{ButtonVariant, Md3Button};
use std::{cell::Cell, rc::Rc};
fn touch(id: u64, phase: winit::event::TouchPhase, x: f64, y: f64) -> WindowEvent {
    WindowEvent::Touch(winit::event::Touch {
        device_id: winit::event::DeviceId::dummy(),
        phase,
        location: winit::dpi::PhysicalPosition::new(x, y),
        force: None,
        id,
    })
}
#[test]
fn native_touch_dispatch_click_pinch_cancel_and_occlusion_leave_no_ghost_input(
) -> Result<(), &'static str> {
    use winit::event::TouchPhase as P;
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    let button =
        Md3Button::new("Action", ButtonVariant::Filled).with_on_click(move || c.set(c.get() + 1));
    let id = button.id();
    let mut app = WinitApp::new("Touch", 640, 480).with_root(button);
    app.box_map.insert(id, LayoutRect::new(0., 0., 120., 40.));
    app.hit_boxes.push(WidgetHitBox {
        geometry: None,
        id,
        rect: app.box_map[&id],
        clip: app.box_map[&id],
        z_layer: 0,
        is_focusable: true,
    });
    app.scale_factor = 2.;
    let window = WindowId::from(1);
    assert!(app.native_gesture_event(window, &touch(1, P::Started, 40., 40.)));
    app.native_gesture_event(window, &touch(1, P::Ended, 40., 40.));
    assert_eq!(count.get(), 1);
    app.native_gesture_event(window, &touch(1, P::Started, 40., 40.));
    app.native_gesture_event(window, &touch(2, P::Started, 80., 40.));
    app.native_gesture_event(window, &touch(2, P::Moved, 100., 40.));
    app.native_gesture_event(window, &touch(2, P::Ended, 100., 40.));
    app.native_gesture_event(window, &touch(1, P::Ended, 40., 40.));
    assert_eq!(count.get(), 1);
    assert!(!app.touch_router.is_active());
    app.native_gesture_event(window, &touch(1, P::Started, 40., 40.));
    app.set_main_occluded(true);
    assert!(!app.touch_router.is_active());
    app.native_gesture_event(window, &touch(1, P::Ended, 40., 40.));
    assert_eq!(count.get(), 1);
    assert!(app
        .root_widget
        .as_ref()
        .ok_or("root")?
        .active_capture_widget()
        .is_none());
    Ok(())
}

// On the iPhone, the press and release on Back reached the app
// with no click. These pin down which taps click, which cancel, and that each
// cancel that looks like a tap is reported (`click_dropped`).
mod imm048 {
    use super::*;
    use iron_engine_core::core::widget::{keyed, WidgetId};
    use winit::event::TouchPhase as P;

    const WINDOW: u64 = 1;

    fn back(count: &Rc<Cell<u32>>, key: &str) -> Md3Button {
        let c = count.clone();
        keyed(key, || {
            Md3Button::new("Back", ButtonVariant::Filled).with_on_click(move || c.set(c.get() + 1))
        })
    }

    /// The button at (0, 0, 120, 40) dp on a 2x screen.
    fn host(count: &Rc<Cell<u32>>, key: &str) -> (WinitApp, WidgetId) {
        let button = back(count, key);
        let id = button.id();
        let mut app = WinitApp::new("Touch", 390, 844).with_root(button);
        app.box_map.insert(id, LayoutRect::new(0., 0., 120., 40.));
        app.hit_boxes.push(WidgetHitBox {
            geometry: None,
            id,
            rect: app.box_map[&id],
            clip: app.box_map[&id],
            z_layer: 0,
            is_focusable: true,
        });
        app.scale_factor = 2.;
        (app, id)
    }

    fn send(app: &mut WinitApp, phase: P, x: f64, y: f64) {
        app.native_gesture_event(WindowId::from(WINDOW), &touch(7, phase, x, y));
    }

    fn reported(id: WidgetId, reason: &str) -> bool {
        let pressed = format!("pressed {},", id.0);
        iron_engine_runtime::observe::faults().iter().any(|f| {
            f.kind == "click_dropped"
                && f.message.starts_with(reason)
                && f.message.contains(&pressed)
        })
    }

    #[test]
    fn a_still_tap_clicks_once() {
        let count = Rc::new(Cell::new(0));
        let (mut app, _) = host(&count, "imm048-still");
        send(&mut app, P::Started, 40., 40.);
        send(&mut app, P::Ended, 40., 40.);
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn jitter_that_returns_clicks_and_a_drag_that_returns_is_cancelled_and_reported() {
        let count = Rc::new(Cell::new(0));
        let (mut app, id) = host(&count, "imm048-jitter");
        // 2 dp and back: under the 4 dp threshold.
        send(&mut app, P::Started, 40., 40.);
        send(&mut app, P::Moved, 44., 42.);
        send(&mut app, P::Moved, 40., 40.);
        send(&mut app, P::Ended, 40., 40.);
        assert_eq!(count.get(), 1, "a finger's jitter is still a tap");
        // 6 dp sideways and back: a drag, cancelled (threshold unchanged).
        send(&mut app, P::Started, 40., 40.);
        send(&mut app, P::Moved, 52., 40.);
        send(&mut app, P::Moved, 40., 40.);
        send(&mut app, P::Ended, 40., 40.);
        assert_eq!(count.get(), 1, "no click after a drag");
        assert!(reported(id, "dragged"), "the cancelled tap says why");
    }

    #[test]
    fn a_release_outside_the_target_through_capture_does_not_click() -> Result<(), &'static str> {
        let count = Rc::new(Cell::new(0));
        let (mut app, id) = host(&count, "imm048-outside");
        send(&mut app, P::Started, 40., 40.);
        // No move reached the host: the release lands far away.
        send(&mut app, P::Ended, 600., 1200.);
        assert_eq!(count.get(), 0);
        assert!(reported(id, "released_elsewhere"));
        assert!(app
            .root_widget
            .as_ref()
            .ok_or("root")?
            .active_capture_widget()
            .is_none());
        Ok(())
    }

    #[test]
    fn a_box_missing_from_one_layout_and_back_still_clicks_once() {
        let count = Rc::new(Cell::new(0));
        let (mut app, _) = host(&count, "imm048-gap");
        send(&mut app, P::Started, 40., 40.);
        // One layout without the button's box (clipped, skipped), then back.
        app.interaction_manager
            .reconcile_layout(&LayoutBoxes::default());
        app.interaction_manager
            .reconcile_layout(&app.box_map.clone());
        send(&mut app, P::Ended, 40., 40.);
        assert_eq!(
            count.get(),
            1,
            "same instance under the finger: the tap counts"
        );
        send(&mut app, P::Started, 40., 40.);
        send(&mut app, P::Ended, 40., 40.);
        assert_eq!(count.get(), 2, "and no extra click later");
    }

    #[test]
    fn a_box_missing_while_the_widget_is_replaced_does_not_click_the_new_one() {
        let count = Rc::new(Cell::new(0));
        let (mut app, id) = host(&count, "imm048-replaced");
        send(&mut app, P::Started, 40., 40.);
        app.interaction_manager
            .reconcile_layout(&LayoutBoxes::default());
        let rebuilt = back(&count, "imm048-replaced");
        assert_eq!(rebuilt.id(), id, "same key, same id, another instance");
        app.root_widget = Some(Box::new(rebuilt));
        app.interaction_manager
            .reconcile_layout(&app.box_map.clone());
        send(&mut app, P::Ended, 40., 40.);
        assert_eq!(count.get(), 0, "a removed press never clicks a new node");
        assert!(reported(id, "target_replaced"));
    }

    #[test]
    fn a_rebuild_between_press_and_release_without_a_layout_gap_clicks_once() {
        let count = Rc::new(Cell::new(0));
        let (mut app, id) = host(&count, "imm048-rebuild");
        send(&mut app, P::Started, 40., 40.);
        let rebuilt = back(&count, "imm048-rebuild");
        assert_eq!(rebuilt.id(), id);
        app.root_widget = Some(Box::new(rebuilt));
        send(&mut app, P::Ended, 40., 40.);
        assert_eq!(count.get(), 1, "the keyed button still clicks, once");
    }
}

/// A move of the system cursor between an automated press and its
/// release (the real mouse, or a repeat Windows sends) entered the press as
/// travel, so the scripted click was taken for a drag and dropped (a gallery
/// script, once in a battery). The automation holds the pointer from its
/// press to its release; without the hold, as before, the click is lost.
mod r76_automation_hold {
    use super::*;
    use iron_engine_core::core::coords::{LogicalPoint, PhysicalPoint};
    use iron_engine_core::core::widget::keyed;

    fn host(count: &Rc<Cell<u32>>, key: &str) -> WinitApp {
        let c = count.clone();
        let button = keyed(key, || {
            Md3Button::new("Ok", ButtonVariant::Filled).with_on_click(move || c.set(c.get() + 1))
        });
        let id = button.id();
        let mut app = WinitApp::new("Hold", 390, 844).with_root(button);
        app.box_map.insert(id, LayoutRect::new(0., 0., 120., 40.));
        app.hit_boxes.push(WidgetHitBox {
            geometry: None,
            id,
            rect: app.box_map[&id],
            clip: app.box_map[&id],
            z_layer: 0,
            is_focusable: true,
        });
        app.scale_factor = 2.;
        app
    }

    /// A scripted click at (40, 20) dp with a system cursor move 250 dp away
    /// in the middle.
    fn click(app: &mut WinitApp, hold: bool) {
        let at = LogicalPoint::new(40., 20.);
        app.hold_pointer_for_automation(hold);
        app.pointer_moved(at);
        app.pointer_button(true, 0);
        app.os_cursor_moved(PhysicalPoint::new(580., 380.));
        app.pointer_moved(at);
        app.pointer_button(false, 0);
        app.hold_pointer_for_automation(false);
    }

    #[test]
    fn a_system_cursor_move_does_not_enter_an_automated_click() {
        let count = Rc::new(Cell::new(0));
        let mut app = host(&count, "r76-hold");
        click(&mut app, true);
        assert_eq!(count.get(), 1, "the scripted click went through");
        let count = Rc::new(Cell::new(0));
        let mut app = host(&count, "r76-no-hold");
        click(&mut app, false);
        assert_eq!(count.get(), 0, "without the hold the move made it a drag");
    }
}
