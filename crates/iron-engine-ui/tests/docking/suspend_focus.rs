//! Tests for focus while suspended.
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{
    core::{
        accessibility::AccessibilityTree,
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};

#[derive(Default)]
struct Frame {
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}
impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>) {
        render_widget_tree(
            root,
            &mut LayoutEngine::new(),
            &CssContext::new(900.0, 700.0),
            &ThemeManager::default(),
            900.0,
            700.0,
            &mut RenderOutput::new(
                &mut self.p,
                &mut self.text,
                &mut self.overlay,
                &mut self.ot,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
    }
    fn key(
        &self,
        root: &mut Box<dyn Widget>,
        manager: &mut InteractionManager,
        key_code: u32,
        shift: bool,
        ctrl: bool,
    ) {
        manager.dispatch_keyboard_event(
            &DomEvent::new(DomEventKind::KeyDown {
                key_code,
                shift,
                ctrl,
                alt: false,
            }),
            root,
            &self.hits,
            &self.boxes,
        );
    }
}

#[test]
fn lifecycle_redundant_suspend_resume_and_zero_size_never_accumulate_animation_time() {
    let mut state = NativeWindowLifecycle::new(800, 600);
    assert_eq!(state.animation_delta(0.04), Some(1.0 / 60.0));
    assert_eq!(state.animation_delta(0.04), Some(0.04));
    state.suspend();
    state.suspend();
    assert_eq!(state.animation_delta(120.0), None);
    state.resume();
    state.resume();
    assert_eq!(state.animation_delta(120.0), Some(1.0 / 60.0));
    state.resize(0, 600);
    assert_eq!(state.animation_delta(120.0), None);
    state.resize(800, 600);
    assert_eq!(state.animation_delta(120.0), Some(1.0 / 60.0));
    assert_eq!(state.animation_delta(120.0), Some(0.05));
}

#[test]
fn per_window_occlusion_remains_paused_across_application_resume() {
    let mut a = NativeWindowLifecycle::new(800, 600);
    let mut b = NativeWindowLifecycle::new(500, 400);
    a.set_occluded(true);
    assert_eq!(a.animation_delta(0.03), None);
    assert!(b.animation_delta(0.03).is_some());
    a.suspend();
    b.suspend();
    a.resume();
    b.resume();
    assert_eq!(a.animation_delta(300.0), None);
    assert_eq!(b.animation_delta(300.0), Some(1.0 / 60.0));
    a.set_occluded(false);
    assert_eq!(a.animation_delta(300.0), Some(1.0 / 60.0));
}
#[test]
fn native_visibility_queries_distinguish_minimize_hidden_and_unsupported_results() {
    let mut state = NativeWindowLifecycle::new(800, 600);
    state.animation_delta(0.03);
    state.update_visibility(Some(true), Some(true));
    assert_eq!(state.animation_delta(300.0), None);
    state.update_visibility(None, None);
    assert!(!state.is_active());
    state.update_visibility(Some(false), Some(false));
    assert!(!state.is_active());
    state.update_visibility(None, Some(true));
    assert_eq!(state.animation_delta(300.0), Some(1.0 / 60.0));
}

#[derive(Debug)]
struct TickProbe {
    id: WidgetId,
    deltas: Rc<RefCell<Vec<f32>>>,
    drops: Rc<Cell<usize>>,
}
impl Drop for TickProbe {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}
impl Widget for TickProbe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn tick(&mut self, dt: f32) -> bool {
        self.deltas.borrow_mut().push(dt);
        true
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        e.create_flex_node(&FlexDivStyle::col(), c)
            .unwrap_or_else(|_| e.fallback_leaf_node())
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}
#[test]
fn host_suspension_preserves_root_drains_tasks_and_resumes_without_catch_up() -> Result<(), String>
{
    let ticks = Rc::new(RefCell::new(Vec::new()));
    let drops = Rc::new(Cell::new(0));
    let id = WidgetId::next();
    let mut app = WinitApp::new("Lifecycle", 800, 600).with_root(TickProbe {
        id,
        deltas: ticks.clone(),
        drops: drops.clone(),
    });
    let now = Instant::now();
    assert!(app.step_frame_with_now(now).1);
    app.suspend_native_windows();
    app.suspend_native_windows();
    let completed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let signal = completed.clone();
    app.main_handle()
        .post(move |_ctx| {
            signal.store(true, std::sync::atomic::Ordering::SeqCst);
        })
        .map_err(|e| format!("{e:?}"))?;
    assert!(!app.step_frame_with_now(now + Duration::from_secs(60)).1);
    assert!(completed.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(ticks.borrow().len(), 1);
    assert_eq!(drops.get(), 0);
    assert_eq!(app.root_widget().map(Widget::id), Some(id));
    app.resume_native_windows();
    app.resume_native_windows();
    assert!(app.step_frame_with_now(now + Duration::from_secs(120)).1);
    assert_eq!(ticks.borrow().as_slice(), &[1.0 / 60.0, 1.0 / 60.0]);
    assert_eq!(app.root_widget().map(Widget::id), Some(id));
    Ok(())
}
#[test]
fn host_occlusion_pauses_tick_and_unocclusion_restarts_normal_frame() {
    let ticks = Rc::new(RefCell::new(Vec::new()));
    let mut app = WinitApp::new("Occlusion", 800, 600).with_root(TickProbe {
        id: WidgetId::next(),
        deltas: ticks.clone(),
        drops: Rc::new(Cell::new(0)),
    });
    let now = Instant::now();
    app.step_frame_with_now(now);
    app.set_main_occluded(true);
    assert!(!app.step_frame_with_now(now + Duration::from_secs(30)).1);
    app.set_main_occluded(false);
    app.step_frame_with_now(now + Duration::from_secs(90));
    assert_eq!(ticks.borrow().as_slice(), &[1.0 / 60.0, 1.0 / 60.0]);
}

fn window(title: &str, content: impl Widget + 'static) -> Md3InternalWindow {
    Md3InternalWindow::new(title, 40.0, 70.0, 360.0, 280.0).with_child(content)
}
#[test]
fn mdi_tab_and_shift_tab_skip_covered_disabled_and_chrome_and_activate_once() {
    let hidden = Md3TextField::new("Covered");
    let hidden_id = hidden.id();
    let field = Md3TextField::new("Visible");
    let field_id = field.id();
    let count = Rc::new(Cell::new(0));
    let calls = count.clone();
    let button = Md3Button::new("Apply", ButtonVariant::Filled)
        .with_on_click(move || calls.set(calls.get() + 1));
    let button_id = button.id();
    let mut disabled = Md3Button::new("Disabled", ButtonVariant::Filled);
    disabled.set_disabled(true);
    let mut root: Box<dyn Widget> = Box::new(
        DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
            .with_floating_window(window("Lower", FlexContainer::col().with_child(hidden)))
            .with_floating_window(window(
                "Upper",
                FlexContainer::col()
                    .with_child(field)
                    .with_child(disabled)
                    .with_child(button),
            )),
    );
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root);
    assert!(!InteractionManager::focus_order(&frame.hits).contains(&hidden_id));
    assert_eq!(
        InteractionManager::focus_order(&frame.hits),
        vec![field_id, button_id]
    );
    frame.key(&mut root, &mut manager, 9, false, false);
    assert_eq!(manager.focused_widget, Some(field_id));
    frame.key(&mut root, &mut manager, 9, false, false);
    assert_eq!(manager.focused_widget, Some(button_id));
    frame.draw(&mut root);
    let tree = AccessibilityTree::build_from_tree(root.as_ref(), &frame.boxes);
    assert!(tree.nodes[&button_id].is_focused);
    frame.key(&mut root, &mut manager, 13, false, false);
    assert_eq!(count.get(), 1);
    frame.key(&mut root, &mut manager, 9, true, false);
    assert_eq!(manager.focused_widget, Some(field_id));
    frame.key(&mut root, &mut manager, 9, true, false);
    assert_eq!(manager.focused_widget, Some(button_id));
    frame.key(&mut root, &mut manager, 9, false, false);
    assert_eq!(manager.focused_widget, Some(field_id));
}
#[test]
fn minimized_mdi_blurs_hidden_field_before_restore_and_blocks_typing() -> Result<(), String> {
    let field = Md3TextField::new("Filter");
    let id = field.id();
    let mut root: Box<dyn Widget> = Box::new(
        DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
            .with_floating_window(window("Inspector", FlexContainer::col().with_child(field))),
    );
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root);
    frame.key(&mut root, &mut manager, 9, false, false);
    assert_eq!(manager.focused_widget, Some(id));
    root.downcast_mut::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("workspace")?
        .floating_windows[0]
        .is_minimized = true;
    frame.draw(&mut root);
    assert!(manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes));
    assert_eq!(manager.focused_widget, None);
    manager.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::TextInput("must not enter".into())),
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    root.downcast_mut::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("workspace")?
        .floating_windows[0]
        .is_minimized = false;
    frame.draw(&mut root);
    let tree = AccessibilityTree::build_from_tree(root.as_ref(), &frame.boxes);
    assert!(!tree.nodes[&id].is_focused);
    assert!(frame.ot.iter().all(|t| t.text != "must not enter"));
    frame.key(&mut root, &mut manager, 9, true, false);
    assert_eq!(manager.focused_widget, Some(id));
    Ok(())
}
#[test]
fn focus_visibility_handles_union_occlusion_partial_exposure_and_duplicate_ids() {
    let id = WidgetId::next();
    let r = LayoutRect::new(0.0, 0.0, 100.0, 40.0);
    let hit = WidgetHitBox {
        geometry: None,
        id,
        rect: r,
        clip: r,
        z_layer: 1,
        is_focusable: true,
    };
    let cover = WidgetHitBox {
        geometry: None,
        id: WidgetId::next(),
        rect: LayoutRect::new(0.0, 0.0, 50.0, 40.0),
        clip: r,
        z_layer: 2,
        is_focusable: false,
    };
    assert_eq!(
        InteractionManager::focus_order(&[hit.clone(), hit.clone(), cover.clone()]),
        vec![id]
    );
    let right = WidgetHitBox {
        geometry: None,
        id: WidgetId::next(),
        rect: LayoutRect::new(50.0, 0.0, 50.0, 40.0),
        ..cover.clone()
    };
    assert!(InteractionManager::focus_order(&[hit.clone(), cover, right]).is_empty());
    assert!(InteractionManager::focus_order(&[
        hit.clone(),
        WidgetHitBox {
            geometry: None,
            id: WidgetId::next(),
            is_focusable: false,
            ..hit.clone()
        }
    ])
    .is_empty());
    assert!(InteractionManager::focus_order(&[WidgetHitBox {
        clip: LayoutRect::default(),
        ..hit.clone()
    }])
    .is_empty());
}
#[test]
fn new_mdi_window_blurs_previously_focused_covered_control() -> Result<(), String> {
    let field = Md3TextField::new("Old field");
    let id = field.id();
    let mut root: Box<dyn Widget> = Box::new(
        DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
            .with_floating_window(window("Lower", FlexContainer::col().with_child(field))),
    );
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root);
    frame.key(&mut root, &mut manager, 9, false, false);
    assert_eq!(manager.focused_widget, Some(id));
    let button = Md3Button::new("Front", ButtonVariant::Filled);
    let button_id = button.id();
    root.downcast_mut::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("workspace")?
        .floating_windows
        .push(window("Upper", FlexContainer::col().with_child(button)));
    frame.draw(&mut root);
    assert!(manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes));
    assert!(!AccessibilityTree::build_from_tree(root.as_ref(), &frame.boxes).nodes[&id].is_focused);
    frame.key(&mut root, &mut manager, 9, false, false);
    assert_eq!(manager.focused_widget, Some(button_id));
    Ok(())
}
#[test]
fn ctrl_tab_remains_a_docking_shortcut_instead_of_keyboard_traversal() -> Result<(), String> {
    use iron_engine_core::docking::{DockNode, TabGroupModel};
    let mut model = WorkspaceModel::new();
    let gid = model.next_id();
    let a = PanelId::new("a");
    let b = PanelId::new("b");
    let mut tabs = TabGroupModel::new(gid, a.clone());
    tabs.tabs.push(b.clone());
    model.root = Some(DockNode::Tabs(tabs));
    model.focused_panel = Some(a.clone());
    let mut registry = PanelRegistry::new();
    registry.register(
        PanelMetadata::new(a.clone(), "A"),
        Box::new(Md3TextField::new("A field")),
    );
    registry.register(
        PanelMetadata::new(b.clone(), "B"),
        Box::new(Md3TextField::new("B field")),
    );
    let mut root: Box<dyn Widget> = Box::new(DockWorkspaceView::new(model, registry));
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root);
    frame.key(&mut root, &mut manager, 9, false, true);
    let view = root
        .downcast_ref::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("workspace")?;
    assert_eq!(view.model.focused_panel, Some(b));
    assert_eq!(manager.focused_widget, None);
    Ok(())
}
#[test]
fn deactivation_cancels_press_and_focus_without_click_or_stuck_visual_state() {
    let count = Rc::new(Cell::new(0));
    let calls = count.clone();
    let button = Md3Button::new("Action", ButtonVariant::Filled)
        .with_on_click(move || calls.set(calls.get() + 1));
    let id = button.id();
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(button));
    let mut frame = Frame::default();
    frame.draw(&mut root);
    let mut manager = InteractionManager::new();
    frame.key(&mut root, &mut manager, 9, false, false);
    let r = frame.boxes[&id];
    let p = LogicalPoint::new(r.x + 5.0, r.y + 5.0);
    manager.on_pointer_down(p, 0, &frame.hits, &mut root, &frame.boxes);
    manager.deactivate(&mut root, &frame.boxes);
    manager.on_pointer_up(p, 0, &frame.hits, &mut root, &frame.boxes);
    assert_eq!(count.get(), 0);
    assert_eq!(manager.focused_widget, None);
    assert!(manager.pointer_capture.is_none());
    frame.draw(&mut root);
    assert!(!AccessibilityTree::build_from_tree(root.as_ref(), &frame.boxes).nodes[&id].is_focused);
}
#[test]
fn activation_without_focus_does_not_reach_an_unrelated_mdi_button() {
    let count = Rc::new(Cell::new(0));
    let calls = count.clone();
    let button = Md3Button::new("Direct button", ButtonVariant::Filled)
        .with_on_click(move || calls.set(calls.get() + 1));
    let mut root: Box<dyn Widget> = Box::new(
        DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
            .with_floating_window(window("Upper", button)),
    );
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root);
    frame.key(&mut root, &mut manager, 13, false, false);
    frame.key(&mut root, &mut manager, 32, false, false);
    assert_eq!(count.get(), 0);
    frame.key(&mut root, &mut manager, 9, false, false);
    frame.key(&mut root, &mut manager, 13, false, false);
    assert_eq!(count.get(), 1);
}
