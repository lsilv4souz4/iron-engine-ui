//! Tests for menus and progress indicators.
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Frame {
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay: Vec<GpuPrimitiveInstance>,
    overlay_text: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
}
impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>, width: f32, height: f32) {
        render_widget_tree(
            root,
            &mut LayoutEngine::new(),
            &CssContext::new(width, height),
            &ThemeManager::default(),
            width,
            height,
            &mut RenderOutput::new(
                &mut self.p,
                &mut self.text,
                &mut self.overlay,
                &mut self.overlay_text,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
    }
    fn click(
        &self,
        root: &mut Box<dyn Widget>,
        manager: &mut InteractionManager,
        point: LogicalPoint,
    ) {
        manager.on_pointer_down(point, 0, &self.hits, root, &self.boxes);
        manager.on_pointer_up(point, 0, &self.hits, root, &self.boxes);
    }
}
fn key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        ctrl: false,
        shift: false,
        alt: false,
    })
}
fn items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("copy", "Copy"),
        Md3MenuItem::new("paste", "Paste").disabled(),
        Md3MenuItem::new("clear", "Clear"),
    ]
}

#[test]
fn context_menu_never_commits_on_down_and_skips_disabled_on_keyboard() {
    let mut menu = Md3ContextMenu::new(items());
    menu.show(10.0, 10.0);
    let r = menu.bounds();
    menu.handle_event(&DomEvent::pointer_down(20.0, 30.0, 0), r);
    assert!(menu.is_open());
    assert!(menu.take_selected().is_none());
    menu.handle_event(&DomEvent::new(DomEventKind::PointerCancel), r);
    assert!(!menu.is_open());
    assert!(menu.take_selected().is_none());
    menu.show(10.0, 10.0);
    menu.handle_event(&key(36), r);
    menu.handle_event(&key(40), r);
    assert_eq!(menu.hovered_index(), Some(2));
    menu.handle_event(&key(13), r);
    assert_eq!(menu.take_selected().as_deref(), Some("clear"));
    menu.show(10.0, 10.0);
    menu.handle_event(&key(35), r);
    assert_eq!(menu.hovered_index(), Some(2));
}

#[test]
fn menu_overlay_escapes_compact_parent_and_completed_click_calls_once() {
    let selected = Rc::new(RefCell::new(Vec::new()));
    let result = selected.clone();
    let menu = Md3MenuButton::new("Menu", items())
        .with_on_selected(move |id| result.borrow_mut().push(id.to_owned()));
    let id = menu.id();
    let mut compact = FlexContainer::col();
    compact.style.height = CssValue::Dp(40.0);
    compact.add_child(menu);
    let mut root: Box<dyn Widget> = Box::new(compact);
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 400.0, 300.0);
    let r = f.boxes[&id];
    let trigger = LogicalPoint::new(r.x + 10.0, r.y + 10.0);
    f.click(&mut root, &mut manager, trigger);
    f.draw(&mut root, 400.0, 300.0);
    let menu_rect = f.overlay[0].bounds;
    assert!(
        menu_rect[1] >= 40.0,
        "popup must escape the compact parent's height"
    );
    assert!(f.overlay_text.iter().any(|t| t.text == "Clear"));
    let disabled = LogicalPoint::new(menu_rect[0] + 16.0, menu_rect[1] + 8.0 + 36.0 + 18.0);
    f.click(&mut root, &mut manager, disabled);
    assert!(selected.borrow().is_empty());
    f.draw(&mut root, 400.0, 300.0);
    assert!(!f.overlay.is_empty());
    let first = LogicalPoint::new(menu_rect[0] + 16.0, menu_rect[1] + 26.0);
    manager.on_pointer_down(first, 0, &f.hits, &mut root, &f.boxes);
    assert!(
        selected.borrow().is_empty(),
        "selection must wait for release"
    );
    manager.on_pointer_up(first, 0, &f.hits, &mut root, &f.boxes);
    assert_eq!(&*selected.borrow(), &["copy"]);
    f.draw(&mut root, 400.0, 300.0);
    assert!(f.overlay.is_empty());
    assert_eq!(manager.focused_widget, Some(id));
    // Keyboard and repeated opens must not replay the previous selection.
    for _ in 0..5 {
        manager.dispatch_key_event(&key(13), &mut root, &f.boxes);
        f.draw(&mut root, 400.0, 300.0);
        manager.dispatch_key_event(&key(35), &mut root, &f.boxes);
        manager.dispatch_key_event(&key(13), &mut root, &f.boxes);
        f.draw(&mut root, 400.0, 300.0);
    }
    assert_eq!(selected.borrow().len(), 6);
    assert!(selected.borrow()[1..].iter().all(|id| id == "clear"));
}

#[test]
fn menu_dismiss_does_not_click_through_and_empty_disabled_triggers_ignore_input() {
    let calls = Rc::new(std::cell::Cell::new(0));
    let called = calls.clone();
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(170.0);
    let menu = Md3MenuButton::new("Menu", items());
    let menu_id = menu.id();
    col.add_child(menu);
    let behind = Md3Button::new("Behind", ButtonVariant::Text)
        .with_on_click(move || called.set(called.get() + 1));
    let behind_id = behind.id();
    col.add_child(behind);
    let mut root: Box<dyn Widget> = Box::new(col);
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 400.0, 400.0);
    f.click(&mut root, &mut manager, LogicalPoint::new(10.0, 10.0));
    f.draw(&mut root, 400.0, 400.0);
    let r = f.boxes[&behind_id];
    let point = LogicalPoint::new(r.x + 10.0, r.y + 10.0);
    f.click(&mut root, &mut manager, point);
    assert_eq!(calls.get(), 0);
    f.draw(&mut root, 400.0, 400.0);
    assert!(f.overlay.is_empty());
    assert_eq!(manager.focused_widget, Some(menu_id));
    f.click(&mut root, &mut manager, point);
    assert_eq!(calls.get(), 1);
    for mut menu in [
        Md3MenuButton::new("Empty", vec![]),
        Md3MenuButton::new("Disabled", items()).with_disabled(true),
    ] {
        assert!(!menu.is_focusable());
        assert_eq!(
            menu.handle_event(&key(13), LayoutRect::new(0.0, 0.0, 100.0, 40.0)),
            EventResponse::Ignored
        );
        assert!(!menu.is_open());
    }
}

#[test]
fn menu_placement_fits_window_and_clipped_anchor_has_no_overlay_hit_target() {
    let menu = Md3MenuButton::new("Menu", items());
    let viewport = LayoutRect::new(0.0, 0.0, 240.0, 240.0);
    let bounds = menu.menu_bounds(LayoutRect::new(210.0, 200.0, 30.0, 40.0), viewport);
    assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= 240.0);
    assert!(bounds.y >= 0.0 && bounds.y + bounds.height <= 200.0);
    let mut root: Box<dyn Widget> = Box::new(StateObserver::new(menu, |_| {}));
    root.handle_event(&key(13), LayoutRect::new(0.0, 0.0, 80.0, 40.0));
    let mut f = Frame::default();
    f.draw(&mut root, 240.0, 240.0);
    assert!(f.hits.iter().any(|h| h.z_layer == 10));
    // Zero viewport simulates a fully clipped anchor; no interactive overlay survives.
    f.draw(&mut root, 0.0, 0.0);
    assert!(!f
        .hits
        .iter()
        .any(|h| h.z_layer == 10 && h.clip.width > 0.0 && h.clip.height > 0.0));
}

#[test]
fn progress_completes_once_pauses_and_rejects_invalid_time_and_values() {
    let state = ProgressController::default();
    state.set_running(true);
    let mut view = Md3ProgressView::new(state.clone()).with_auto_advance(0.15);
    for _ in 0..100 {
        view.tick(0.1);
    }
    assert_eq!(
        state.snapshot(),
        ProgressSnapshot {
            value: Some(1.0),
            running: false
        }
    );
    view.tick(0.1);
    assert!(!view.tick(0.1));
    state.reset();
    state.set_running(true);
    for dt in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
        assert!(!state.advance(dt, 0.15));
    }
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        state.set_value(value);
    }
    assert_eq!(state.snapshot().value, Some(0.0));
    view.tick(1.0);
    assert!(
        (state.snapshot().value.unwrap_or(-1.0) - 0.15).abs() < 0.00001,
        "two indicators must not double-advance the model"
    );
    state.set_running(false);
    let before = state.snapshot();
    view.tick(5.0);
    assert_eq!(state.snapshot(), before);
    state.set_indeterminate(true);
    state.set_running(true);
    assert!(view.tick(0.1));
    state.set_running(false);
    view.tick(0.1);
    assert!(!view.tick(0.5));
    state.reset();
    assert_eq!(state.snapshot(), ProgressController::default().snapshot());
    state.set_value(0.45);
    state.set_indeterminate(true);
    state.set_indeterminate(false);
    assert_eq!(state.snapshot().value, Some(0.45));
}

#[test]
fn bound_progress_updates_same_frame_and_freezes_indeterminate_geometry() {
    let state = ProgressController::default();
    let mut indicator = Md3ProgressIndicator::linear(state.clone());
    let rect = LayoutRect::new(0.0, 0.0, 200.0, 4.0);
    let theme = ThemeManager::default();
    state.set_value(0.6);
    let mut out = Vec::new();
    indicator.render(rect, rect, &theme, &mut out);
    assert!((out[1].bounds[2] - 120.0).abs() < 0.001);
    assert_eq!(
        indicator
            .accessibility_node(rect)
            .and_then(|node| node.value)
            .as_deref(),
        Some("60%")
    );
    state.set_indeterminate(true);
    state.set_running(true);
    indicator.tick(0.2);
    out.clear();
    indicator.render(rect, rect, &theme, &mut out);
    let moving = out[1].bounds;
    state.set_running(false);
    indicator.tick(0.1);
    assert!(!indicator.tick(0.5));
    out.clear();
    indicator.render(rect, rect, &theme, &mut out);
    assert_eq!(moving, out[1].bounds);
    state.reset();
    out.clear();
    indicator.render(rect, rect, &theme, &mut out);
    assert_eq!(out[1].bounds[2], 0.0);
}

#[test]
fn progress_view_uses_flow_layout_and_reflects_external_updates_without_tick() {
    for width in [160.0, 320.0, 640.0] {
        let state = ProgressController::default();
        let mut root: Box<dyn Widget> = Box::new(Md3ProgressView::new(state.clone()));
        let ids: Vec<_> = root.children().iter().map(|w| w.id()).collect();
        let mut f = Frame::default();
        f.draw(&mut root, width, 400.0);
        let linear = f.boxes[&ids[0]];
        let circular = f.boxes[&ids[1]];
        let label = f.boxes[&ids[2]];
        assert!(
            linear.width > 0.0 && linear.width <= width,
            "allocated {width}, linear {linear:?}"
        );
        assert_eq!(linear.height, 4.0);
        assert_eq!(circular.height, 48.0);
        assert!(circular.y >= linear.y + linear.height);
        assert!(label.y >= circular.y + circular.height);
        assert!(label.height >= 24.0);
        state.set_value(0.7);
        f.draw(&mut root, width, 400.0);
        assert!(f.text.iter().any(|t| t.text.contains("70%")));
        assert_eq!(
            root.children().iter().map(|w| w.id()).collect::<Vec<_>>(),
            ids
        );
        assert!(f.p.iter().all(|p| p.bounds.iter().all(|v| v.is_finite())));
    }
}
