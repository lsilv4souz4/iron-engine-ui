//! Audit of the sheets (request of 2026-10-30): tapping outside closes the modal; content
//! larger than the panel scrolls; dragging the panel changes its size.
use super::*;
use iron_components::widgets::{
    ButtonVariant, Md3BottomSheet, Md3Button, Md3SideSheet, SheetController, SheetState,
};
use winit::event::TouchPhase as P;

const W: u32 = 400;
const H: u32 = 800;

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
        let mut app = WinitApp::new("Sheet", W, H).with_root(root);
        app.scale_factor = 1.0;
        let mut h = Self {
            app,
            now: crate::HostInstant::now(),
        };
        h.frames(60);
        h
    }
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.now += std::time::Duration::from_millis(16);
            self.app.step_frame_with_now(self.now);
            assert!(self.app.build_main_scene(W, H));
        }
    }
    fn click(&mut self, x: f32, y: f32) {
        self.app.pointer_moved(LogicalPoint::new(x, y));
        self.app.pointer_button(true, 0);
        self.app.pointer_button(false, 0);
        self.frames(60);
    }
    fn tap(&mut self, x: f32, y: f32) {
        let w = WindowId::from(1);
        self.app
            .native_gesture_event(w, &touch(3, P::Started, x, y));
        self.app.native_gesture_event(w, &touch(3, P::Ended, x, y));
        self.frames(60);
    }
    fn touch_drag(&mut self, x: f32, from: f32, to: f32) {
        let w = WindowId::from(1);
        self.app
            .native_gesture_event(w, &touch(4, P::Started, x, from));
        let steps = 12;
        for i in 1..=steps {
            let y = from + (to - from) * i as f32 / steps as f32;
            self.app.native_gesture_event(w, &touch(4, P::Moved, x, y));
            self.frames(1);
        }
        self.app.native_gesture_event(w, &touch(4, P::Ended, x, to));
        self.frames(80);
    }
    fn mouse_drag(&mut self, x: f32, from: f32, to: f32) {
        self.app.pointer_moved(LogicalPoint::new(x, from));
        self.app.pointer_button(true, 0);
        for i in 1..=12 {
            let y = from + (to - from) * i as f32 / 12.0;
            self.app.pointer_moved(LogicalPoint::new(x, y));
            self.frames(1);
        }
        self.app.pointer_button(false, 0);
        self.frames(80);
    }
    fn touch_swipe(&mut self, y: f32, from: f32, to: f32, steps: usize) {
        let w = WindowId::from(1);
        self.app
            .native_gesture_event(w, &touch(5, P::Started, from, y));
        for i in 1..=steps {
            let x = from + (to - from) * i as f32 / steps as f32;
            self.app.native_gesture_event(w, &touch(5, P::Moved, x, y));
            self.frames(1);
        }
        self.app.native_gesture_event(w, &touch(5, P::Ended, to, y));
        self.frames(80);
    }
    fn rect(&self, id: WidgetId) -> Option<LayoutRect> {
        self.app.box_map.get(&id).copied()
    }
}

fn long_content(n: usize) -> (iron_engine_core::core::FlexContainer, Vec<WidgetId>) {
    let mut col = iron_engine_core::core::FlexContainer::col();
    let mut ids = Vec::new();
    for i in 0..n {
        let b = Md3Button::new(format!("Item {i}"), ButtonVariant::Text);
        ids.push(b.id());
        col.add_child(b);
    }
    (col, ids)
}

fn base() -> Md3Button {
    Md3Button::new("Fundo", ButtonVariant::Filled)
}

#[test]
fn audit_click_on_scrim_closes_modal_bottom_sheet() {
    let c = SheetController::with_state(SheetState::Partial);
    let mut h = Host::new(Md3BottomSheet::modal(base(), base(), c.clone()));
    h.click(200.0, 20.0);
    assert_eq!(c.state(), SheetState::Hidden, "mouse click outside");
    c.set_state(SheetState::Partial);
    h.frames(60);
    h.tap(200.0, 20.0);
    assert_eq!(c.state(), SheetState::Hidden, "touch outside");
}

#[test]
fn audit_click_outside_closes_modal_side_sheet() {
    let c = SheetController::with_state(SheetState::Expanded);
    let mut h = Host::new(Md3SideSheet::modal(base(), base(), c.clone()));
    h.click(20.0, 400.0);
    assert_eq!(c.state(), SheetState::Hidden, "mouse click outside");
    c.set_state(SheetState::Expanded);
    h.frames(60);
    h.tap(20.0, 400.0);
    assert_eq!(c.state(), SheetState::Hidden, "touch outside");
}

#[test]
fn audit_long_content_scrolls_with_wheel_and_touch() {
    let (content, ids) = long_content(60);
    let c = SheetController::with_state(SheetState::Expanded);
    let mut h = Host::new(Md3BottomSheet::modal(base(), content, c.clone()));
    let first = ids[0];
    let y0 = h.rect(first).map(|r| r.y);
    let mid = h
        .rect(ids[5])
        .map(|r| r.y + r.height / 2.0)
        .unwrap_or(500.0);
    h.app
        .inject_wheel(LogicalPoint::new(200.0, mid), 0.0, -300.0);
    h.frames(30);
    let y1 = h.rect(first).map(|r| r.y);
    assert_ne!(y0, y1, "wheel scrolls the sheet content: {y0:?} -> {y1:?}");
    // Touch: drag up on the content scrolls it further.
    let y2 = h.rect(first).map(|r| r.y);
    h.touch_drag(200.0, 600.0, 300.0);
    let y3 = h.rect(first).map(|r| r.y);
    assert_ne!(
        y2, y3,
        "touch drag scrolls the sheet content: {y2:?} -> {y3:?}"
    );
    assert_eq!(c.state(), SheetState::Expanded);
}

#[test]
fn audit_dragging_the_panel_body_resizes_the_sheet() {
    let (content, ids) = long_content(10);
    let c = SheetController::with_state(SheetState::Expanded);
    let mut h = Host::new(Md3BottomSheet::modal(base(), content, c.clone()));
    // The content fits: dragging the body down lowers the sheet.
    let y = h.rect(ids[1]).map_or(300.0, |r| r.y + r.height / 2.0);
    h.touch_drag(200.0, y, y + 350.0);
    assert_ne!(c.state(), SheetState::Expanded, "touch drag on the body");
    c.set_state(SheetState::Expanded);
    h.frames(60);
    let y = h.rect(ids[1]).map_or(300.0, |r| r.y + r.height / 2.0);
    h.mouse_drag(200.0, y, y + 350.0);
    assert_ne!(c.state(), SheetState::Expanded, "mouse drag on the body");
}

#[test]
fn audit_dragging_the_handle_resizes_the_sheet() {
    let c = SheetController::with_state(SheetState::Partial);
    let sheet = Md3BottomSheet::modal(base(), base(), c.clone());
    let id = sheet.id();
    let mut h = Host::new(sheet);
    // The panel hit box (not the full-window scrim) carries the sheet id.
    let top = h
        .app
        .hit_boxes
        .iter()
        // The panel: an overlay box of the sheet, not the full-window scrim.
        .filter(|hb| hb.id == id && hb.z_layer >= u32::MAX / 2 && hb.rect.y > 1.0)
        .map(|hb| hb.rect.y)
        .fold(f32::MAX, f32::min);
    assert!(top < H as f32, "panel found");
    h.touch_drag(200.0, top + 20.0, top - 250.0);
    assert_eq!(
        c.state(),
        SheetState::Expanded,
        "touch drag up on the handle"
    );
    c.set_state(SheetState::Partial);
    h.frames(60);
    h.mouse_drag(200.0, top + 20.0, top - 250.0);
    assert_eq!(
        c.state(),
        SheetState::Expanded,
        "mouse drag up on the handle"
    );
}

#[test]
fn nested_scroll_expands_a_partial_sheet_before_scrolling_its_content() {
    let (content, ids) = long_content(60);
    let c = SheetController::with_state(SheetState::Partial);
    let mut h = Host::new(Md3BottomSheet::modal(base(), content, c.clone()));
    let y0 = h.rect(ids[0]).map(|r| r.y);
    let x = 200.0;
    let start = h.rect(ids[2]).map_or(600.0, |r| r.y + r.height / 2.0);
    h.touch_drag(x, start, start - 150.0);
    assert_eq!(c.state(), SheetState::Expanded, "the sheet grew first");
    // The content did not scroll: its first item moved up only with the panel.
    let first_after = h.rect(ids[0]).map(|r| r.y);
    assert!(first_after < y0, "{y0:?} -> {first_after:?}");
}

#[test]
fn nested_scroll_lowers_the_sheet_when_its_content_is_at_the_top() {
    let (content, ids) = long_content(60);
    let c = SheetController::with_state(SheetState::Expanded);
    let mut h = Host::new(Md3BottomSheet::modal(base(), content, c.clone()));
    let start = h.rect(ids[1]).map_or(300.0, |r| r.y + r.height / 2.0);
    h.touch_drag(200.0, start, start + 300.0);
    assert_ne!(c.state(), SheetState::Expanded, "pulled down from the top");
}

#[test]
fn a_scrolled_content_scrolls_back_before_the_sheet_moves() {
    let (content, ids) = long_content(60);
    let c = SheetController::with_state(SheetState::Expanded);
    let mut h = Host::new(Md3BottomSheet::modal(base(), content, c.clone()));
    h.touch_drag(200.0, 650.0, 250.0);
    let scrolled = h.rect(ids[0]).map(|r| r.y);
    h.touch_drag(200.0, 300.0, 420.0);
    assert_eq!(
        c.state(),
        SheetState::Expanded,
        "the content took the first pull"
    );
    assert!(
        h.rect(ids[0]).map(|r| r.y) > scrolled,
        "content scrolled back"
    );
}

#[test]
fn a_drag_over_a_button_does_not_click_it() {
    let clicks = std::rc::Rc::new(std::cell::Cell::new(0));
    let k = clicks.clone();
    let button =
        Md3Button::new("Action", ButtonVariant::Filled).with_on_click(move || k.set(k.get() + 1));
    let id = button.id();
    let (mut content, _) = long_content(8);
    content.children_mut()[0] = Box::new(button);
    let c = SheetController::with_state(SheetState::Expanded);
    let mut h = Host::new(Md3BottomSheet::modal(base(), content, c.clone()));
    let r = h.rect(id).unwrap_or_default();
    h.touch_drag(r.x + r.width / 2.0, r.y + r.height / 2.0, r.y + 250.0);
    assert_eq!(clicks.get(), 0, "dragging the sheet is not a click");
    assert_ne!(c.state(), SheetState::Expanded);
}

#[test]
fn a_settled_sheet_does_no_work() {
    let (content, _) = long_content(60);
    let c = SheetController::with_state(SheetState::Expanded);
    let mut h = Host::new(Md3BottomSheet::modal(base(), content, c.clone()));
    h.touch_drag(200.0, 300.0, 600.0);
    h.frames(120);
    let root = h.app.root_widget.as_mut();
    let busy = root.map(|r| r.tick(1.0 / 60.0));
    assert_eq!(busy, Some(false), "no tick after settling");
}

fn panel_top(h: &Host, id: WidgetId) -> f32 {
    h.app
        .hit_boxes
        .iter()
        // The panel: an overlay box of the sheet, not the full-window scrim.
        .filter(|hb| hb.id == id && hb.z_layer >= u32::MAX / 2 && hb.rect.y > 1.0)
        .map(|hb| hb.rect.y)
        .fold(f32::MAX, f32::min)
}

#[test]
fn a_short_content_gives_a_short_sheet() {
    let c = SheetController::with_state(SheetState::Expanded);
    let sheet = Md3BottomSheet::modal(base(), base(), c.clone());
    let id = sheet.id();
    let h = Host::new(sheet);
    let height = H as f32 - panel_top(&h, id);
    // Handle area (48) plus one 40 dp button, not the whole window.
    assert!((80.0..=120.0).contains(&height), "sheet height {height}");
}

#[test]
fn system_areas_keep_the_content_clear_of_the_bars() {
    let (content, ids) = long_content(60);
    let c = SheetController::with_state(SheetState::Expanded);
    let sheet = Md3BottomSheet::modal(base(), content, c.clone());
    let id = sheet.id();
    let mut h = Host::new(sheet);
    h.app.set_safe_area([24.0, 0.0, 48.0, 0.0]);
    h.frames(60);
    // The panel stops below the status bar and its top gap.
    assert!(
        panel_top(&h, id) >= 24.0 + 72.0 - 0.5,
        "{}",
        panel_top(&h, id)
    );
    // Scrolled to the end, the last item ends above the gesture bar.
    for _ in 0..10 {
        h.app
            .inject_wheel(LogicalPoint::new(200.0, 500.0), 0.0, -2000.0);
        h.frames(10);
    }
    let last = h.rect(ids[59]).unwrap_or_default();
    assert!(last.y + last.height <= H as f32 - 48.0 + 0.5, "{last:?}");

    let side = SheetController::with_state(SheetState::Expanded);
    let sheet = Md3SideSheet::modal(base(), base(), side.clone()).with_title("Filtros");
    let mut h = Host::new(sheet);
    h.app.set_safe_area([24.0, 0.0, 48.0, 0.0]);
    h.frames(60);
    let title_y = h
        .app
        .hit_boxes
        .iter()
        .filter(|hb| hb.rect.x > 0.0 && hb.rect.y > 0.0)
        .map(|hb| hb.rect.y)
        .fold(f32::MAX, f32::min);
    assert!(
        title_y >= 24.0,
        "side header below the status bar: {title_y}"
    );
}

#[test]
fn system_back_closes_an_open_modal_sheet_only() {
    let c = SheetController::with_state(SheetState::Partial);
    let mut h = Host::new(Md3BottomSheet::modal(base(), base(), c.clone()));
    assert!(h.app.system_back(), "an open modal takes the back");
    h.frames(30);
    assert_eq!(c.state(), SheetState::Hidden);
    assert!(!h.app.system_back(), "nothing open: back is the platform's");
}

#[test]
fn a_fast_flick_moves_on_and_a_slow_drag_settles_back() {
    let (content, _) = long_content(60);
    let c = SheetController::with_state(SheetState::Partial);
    let sheet = Md3BottomSheet::modal(base(), content, c.clone());
    let id = sheet.id();
    let mut h = Host::new(sheet);
    let top = panel_top(&h, id);
    // Slow: 40 dp in 40 frames (about 60 dp/s), then lift.
    h.app.pointer_moved(LogicalPoint::new(200.0, top + 20.0));
    h.app.pointer_button(true, 0);
    for i in 1..=40 {
        h.app
            .pointer_moved(LogicalPoint::new(200.0, top + 20.0 - i as f32));
        h.frames(1);
    }
    h.app.pointer_button(false, 0);
    h.frames(80);
    assert_eq!(
        c.state(),
        SheetState::Partial,
        "a slow short drag goes back"
    );
    // Fast: the same 40 dp in 2 frames (over 1000 dp/s).
    let top = panel_top(&h, id);
    h.app.pointer_moved(LogicalPoint::new(200.0, top + 20.0));
    h.app.pointer_button(true, 0);
    for i in 1..=2 {
        h.app
            .pointer_moved(LogicalPoint::new(200.0, top + 20.0 - 20.0 * i as f32));
        h.frames(1);
    }
    h.app.pointer_button(false, 0);
    h.frames(80);
    assert_eq!(c.state(), SheetState::Expanded, "a fast flick goes on");
}

#[test]
fn a_refused_change_keeps_the_sheet_open() {
    let c = SheetController::with_state(SheetState::Partial);
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let a = asked.clone();
    let sheet =
        Md3BottomSheet::modal(base(), base(), c.clone()).with_confirm_state_change(move |s| {
            a.set(a.get() + 1);
            s != SheetState::Hidden
        });
    let mut h = Host::new(sheet);
    h.tap(200.0, 20.0);
    assert_eq!(c.state(), SheetState::Partial, "tap outside refused");
    assert!(!h.app.system_back() || c.state() == SheetState::Partial);
    h.frames(30);
    assert_eq!(c.state(), SheetState::Partial, "back refused");
    assert!(asked.get() >= 2);
    c.set_state(SheetState::Hidden);
    h.frames(30);
    assert_eq!(c.state(), SheetState::Hidden, "the app still controls it");
}

/// A modal inside a standard sheet (the standard one wraps it): the modal is
/// drawn and pressed above it, so its field takes text and its refusal holds.
#[test]
fn a_modal_inside_a_standard_sheet_takes_input_and_refuses_to_close() -> Result<(), &'static str> {
    use iron_components::widgets::Md3TextField;
    use iron_engine_core::core::graph::Signal;
    let draft = Signal::new(String::new());
    let modal = SheetController::new();
    let field = Md3TextField::new("Nota").with_value(draft);
    let field_id = field.id();
    let inner =
        Md3BottomSheet::modal(base(), field, modal.clone()).with_confirm_state_change(move |s| {
            s != SheetState::Hidden || draft.try_get().unwrap_or_default().is_empty()
        });
    let outer = Md3BottomSheet::standard(
        inner,
        Md3Button::new("Dica", ButtonVariant::Text),
        SheetController::with_state(SheetState::Expanded),
    );
    let mut h = Host::new(outer);
    modal.show();
    h.frames(60);
    let r = h.rect(field_id).ok_or("field laid out")?;
    h.click(r.x + r.width * 0.5, r.y + r.height * 0.5);
    assert!(
        h.app.inject_text_commit("ideia".to_owned()),
        "the field took focus"
    );
    h.frames(10);
    assert_eq!(draft.try_get().unwrap_or_default(), "ideia");
    h.click(200.0, 20.0);
    assert!(modal.is_open(), "refused with unsaved text");
    Ok(())
}

/// With a modal open, the page behind does not scroll: neither the wheel nor
/// a touch drag over the scrim reach it. Closed, the same wheel scrolls it.
#[test]
fn the_page_behind_an_open_modal_does_not_scroll() {
    use iron_components::widgets::Md3ScrollView;
    for open in [true, false] {
        let (page, ids) = long_content(80);
        let c = SheetController::new();
        let sheet = Md3BottomSheet::modal(Md3ScrollView::new(page), base(), c.clone());
        let mut h = Host::new(sheet);
        if open {
            c.show();
            h.frames(60);
        }
        let y0 = h.rect(ids[0]).map(|r| r.y);
        h.app
            .inject_wheel(LogicalPoint::new(200.0, 100.0), 0.0, -300.0);
        h.frames(30);
        h.touch_drag(200.0, 300.0, 60.0);
        let y1 = h.rect(ids[0]).map(|r| r.y);
        if open {
            assert_eq!(y0, y1, "the page stayed put");
            assert!(c.is_open());
        } else {
            assert_ne!(y0, y1, "control: without the modal the page scrolls");
        }
    }
}

/// Swipe to dismiss on the side sheet: a long drag toward the edge closes it,
/// a short slow one slides it back, a quick flick closes it, and a refusal
/// keeps it open. The close button still works after a drag.
#[test]
fn a_side_sheet_closes_with_a_swipe_toward_its_edge() {
    for modal in [true, false] {
        let make = |c: &SheetController| {
            let (base, content) = (base(), iron_components::widgets::Md3Text::new("Filtros"));
            if modal {
                Md3SideSheet::modal(base, content, c.clone())
            } else {
                Md3SideSheet::standard(base, content, c.clone())
            }
        };
        let c = SheetController::new();
        let mut h = Host::new(make(&c));
        c.show();
        h.frames(60);
        // Short, slow: back open. 12 steps of 16 ms for 30 dp is ~150 dp/s
        // at most, so it moves on 60 steps.
        h.touch_swipe(400.0, 200.0, 230.0, 60);
        assert!(c.is_open(), "modal {modal}: a short drag slides back");
        // Long: closed.
        h.touch_swipe(400.0, 150.0, 390.0, 12);
        assert!(!c.is_open(), "modal {modal}: a long drag closes");
        // A quick flick of 60 dp in 3 frames closes too.
        c.show();
        h.frames(60);
        h.touch_swipe(400.0, 200.0, 260.0, 3);
        assert!(!c.is_open(), "modal {modal}: a flick closes");
    }
    // A refusal keeps it open.
    let c = SheetController::new();
    let sheet = Md3SideSheet::modal(
        base(),
        iron_components::widgets::Md3Text::new("Filtros"),
        c.clone(),
    )
    .with_confirm_state_change(|s| s != SheetState::Hidden);
    let mut h = Host::new(sheet);
    c.show();
    h.frames(60);
    h.touch_swipe(400.0, 150.0, 390.0, 12);
    assert!(c.is_open(), "refused");
}

/// The host's predictive Back: progress and cancel reach the open modal
/// sheet, the commit closes it, and with nothing open the platform keeps it.
#[test]
fn predictive_back_reaches_the_open_modal_through_the_host() {
    let c = SheetController::with_state(SheetState::Expanded);
    let mut h = Host::new(Md3BottomSheet::modal(base(), base(), c.clone()));
    assert!(h.app.system_back_progress(0.4));
    h.frames(2);
    assert!(h.app.system_back_cancel());
    h.frames(2);
    assert!(c.is_open(), "cancelled: still open");
    assert!(h.app.system_back_progress(0.9));
    assert!(h.app.system_back());
    h.frames(60);
    assert!(!c.is_open(), "committed: closed");
    assert!(
        !h.app.system_back_progress(0.5),
        "nothing open: the platform's"
    );
}

/// Smallest horizontal scale among the transforms of the scene (the
/// predictive Back shrinks the modal panel only when painting).
fn scene_scale(h: &Host) -> f32 {
    fn walk(cmds: &[iron_gpu_wgpu::PaintCommand], min: &mut f32) {
        for cmd in cmds {
            if let iron_gpu_wgpu::PaintCommand::Transform {
                matrix, commands, ..
            } = cmd
            {
                *min = min.min(matrix.0[0]);
                walk(commands, min);
            }
        }
    }
    let mut min = 1.0_f32;
    walk(&h.app.scene_commands, &mut min);
    walk(&h.app.scene_overlays, &mut min);
    min
}

/// An app that only holds a `MainHandle` (Android's back callback on
/// another thread) reaches the predictive Back through `MainContext`.
#[test]
fn predictive_back_reaches_the_modal_through_main_context_jobs() {
    use std::sync::{Arc, Mutex};
    let c = SheetController::with_state(SheetState::Expanded);
    let sheet = Md3BottomSheet::modal(base(), base(), c.clone());
    let mut h = Host::new(sheet);
    let answers = Arc::new(Mutex::new(Vec::new()));
    let post =
        |h: &mut Host, job: fn(&mut dyn iron_engine_core::core::conductor::MainContext) -> bool| {
            let out = answers.clone();
            let _ = h.app.main_handle().post(move |ctx| {
                let taken = job(ctx);
                if let Ok(mut out) = out.lock() {
                    out.push(taken);
                }
            });
            h.app.drain_pending_tasks();
            h.frames(20);
        };
    assert_eq!(scene_scale(&h), 1.0, "full size before the gesture");
    post(&mut h, |ctx| ctx.system_back_progress(0.9));
    let shrunk = scene_scale(&h);
    assert!(shrunk < 1.0, "progress shrinks the sheet: {shrunk}");
    post(&mut h, |ctx| ctx.system_back_cancel());
    assert_eq!(scene_scale(&h), 1.0, "cancel restores the size");
    assert!(c.is_open());
    post(&mut h, |ctx| ctx.system_back());
    h.frames(60);
    assert!(!c.is_open(), "back closes it");
    post(&mut h, |ctx| ctx.system_back_progress(0.5));
    post(&mut h, |ctx| ctx.system_back_cancel());
    post(&mut h, |ctx| ctx.system_back());
    let got = answers.lock().map(|a| a.clone()).unwrap_or_default();
    assert_eq!(got, vec![true, true, true, false, false, false]);
}
