//! On Android (touch, no mouse) the
//! field of an open modal sheet did not gain focus, neither by touch nor
//! by the request made on opening; the multi-line field did not either.
use super::*;
use iron_components::widgets::{
    ButtonVariant, Md3BottomSheet, Md3Button, Md3TextArea, Md3TextField, SheetController,
};
use winit::event::TouchPhase as P;

fn touch(id: u64, phase: winit::event::TouchPhase, x: f32, y: f32) -> WindowEvent {
    WindowEvent::Touch(winit::event::Touch {
        device_id: winit::event::DeviceId::dummy(),
        phase,
        location: winit::dpi::PhysicalPosition::new(f64::from(x), f64::from(y)),
        force: None,
        id,
    })
}

struct Host {
    app: WinitApp,
    now: crate::HostInstant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let mut app = WinitApp::new("Touch", 400, 800).with_root(root);
        app.scale_factor = 1.0;
        Self {
            app,
            now: crate::HostInstant::now(),
        }
    }
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.now += std::time::Duration::from_millis(16);
            self.app.step_frame_with_now(self.now);
            assert!(self.app.build_main_scene(400, 800));
        }
    }
    fn tap(&mut self, id: WidgetId) -> Result<(), &'static str> {
        let r = self.app.box_map.get(&id).copied().ok_or("no box")?;
        let (x, y) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
        let w = WindowId::from(1);
        self.app
            .native_gesture_event(w, &touch(7, P::Started, x, y));
        self.app.native_gesture_event(w, &touch(7, P::Ended, x, y));
        self.frames(2);
        Ok(())
    }
    fn focused(&self) -> Option<WidgetId> {
        self.app.interaction_manager.focused_widget
    }
}

fn modal_with(content: impl Widget + 'static) -> (Md3BottomSheet, SheetController) {
    let controller = SheetController::new();
    let base = Md3Button::new("Fundo", ButtonVariant::Filled);
    (
        Md3BottomSheet::modal(base, content, controller.clone()),
        controller,
    )
}

#[test]
fn a_touch_focuses_a_field_in_an_open_modal_sheet() -> Result<(), &'static str> {
    let field = Md3TextField::new("Title");
    let id = field.id();
    let (sheet, controller) = modal_with(field);
    let mut h = Host::new(sheet);
    h.frames(2);
    controller.show();
    h.frames(40);
    h.tap(id)?;
    assert_eq!(h.focused(), Some(id));
    Ok(())
}

#[test]
fn focus_requested_while_a_modal_sheet_opens_reaches_its_field() -> Result<(), &'static str> {
    let field = Md3TextField::new("Title");
    let id = field.id();
    let (sheet, controller) = modal_with(field);
    let mut h = Host::new(sheet);
    h.frames(2);
    // Same frame the sheet starts to open, as the app does.
    controller.show();
    iron_engine_core::core::interaction::request_focus_after_layout(id);
    h.frames(40);
    assert_eq!(h.focused(), Some(id));
    Ok(())
}

#[test]
fn a_touch_focuses_a_text_area() -> Result<(), &'static str> {
    let area = Md3TextArea::new("Text").with_rows(3, Some(8));
    let id = area.id();
    let mut h = Host::new(area);
    h.frames(2);
    h.tap(id)?;
    assert_eq!(h.focused(), Some(id));
    Ok(())
}

#[test]
fn a_touch_focuses_a_text_area_in_a_modal_sheet() -> Result<(), &'static str> {
    let area = Md3TextArea::new("Text").with_rows(3, Some(8));
    let id = area.id();
    let (sheet, controller) = modal_with(area);
    let mut h = Host::new(sheet);
    h.frames(2);
    controller.show();
    h.frames(40);
    h.tap(id)?;
    assert_eq!(h.focused(), Some(id));
    Ok(())
}

#[test]
fn a_touch_after_the_open_request_focuses_an_outlined_text_area_in_a_modal_sheet(
) -> Result<(), &'static str> {
    let area = Md3TextArea::outlined("Text").with_rows(3, Some(8));
    let id = area.id();
    let (sheet, controller) = modal_with(area);
    let mut h = Host::new(sheet);
    h.frames(2);
    controller.show();
    iron_engine_core::core::interaction::request_focus_after_layout(id);
    h.frames(40);
    h.tap(id)?;
    assert_eq!(h.focused(), Some(id));
    Ok(())
}

#[test]
fn a_still_touch_focuses_a_text_area_inside_a_scroll_view_in_a_modal_sheet(
) -> Result<(), &'static str> {
    use iron_components::widgets::Md3ScrollView;
    let area = Md3TextArea::outlined("Text").with_rows(3, Some(8));
    let id = area.id();
    let mut column = iron_engine_core::core::FlexContainer::col();
    column.add_child(Md3TextField::new("Antes"));
    column.add_child(area);
    let (sheet, controller) = modal_with(Md3ScrollView::new(column));
    let mut h = Host::new(sheet);
    h.frames(2);
    controller.show();
    h.frames(40);
    h.tap(id)?;
    assert_eq!(h.focused(), Some(id));
    Ok(())
}
