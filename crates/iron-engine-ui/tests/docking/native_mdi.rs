// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
//! Tests for native MDI windows.
#![allow(clippy::indexing_slicing)]
use iron_engine_core::docking::DockZone;
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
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
use std::{cell::Cell, rc::Rc};
#[derive(Default)]
struct Frame {
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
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
        root.update_layout_boxes(&self.boxes);
    }
    fn click(&self, root: &mut Box<dyn Widget>, manager: &mut InteractionManager, id: WidgetId) {
        let r = self.boxes[&id];
        self.point(
            root,
            manager,
            LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5),
        );
    }
    fn point(&self, root: &mut Box<dyn Widget>, manager: &mut InteractionManager, p: LogicalPoint) {
        manager.on_pointer_down(p, 0, &self.hits, root, &self.boxes);
        manager.on_pointer_up(p, 0, &self.hits, root, &self.boxes);
    }
}
fn mdi(content: impl Widget + 'static) -> (Box<dyn Widget>, WidgetId) {
    let win = Md3InternalWindow::new("Inspector", 40.0, 70.0, 360.0, 300.0)
        .with_panel_id(PanelId::new("inspector"))
        .with_child(content);
    let id = win.id();
    (
        Box::new(
            DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
                .with_floating_window(win),
        ),
        id,
    )
}
#[test]
fn mdi_lays_out_nested_fields_buttons_and_text_once_and_dispatches_real_click_and_typing() {
    let count = Rc::new(Cell::new(0));
    let counted = count.clone();
    let result = Md3Text::new("Action 0");
    let status = result.signal();
    let button = Md3Button::new("Action", ButtonVariant::Filled).with_on_click(move || {
        counted.set(counted.get() + 1);
        status.set(format!("Action {}", counted.get()));
    });
    let button_id = button.id();
    let field = Md3TextField::new("Nested field");
    let field_id = field.id();
    let mut form = FlexContainer::col();
    form.style.width = CssValue::Percent(100.0);
    form.style.gap_row = CssValue::Dp(12.0);
    form.add_child(field);
    form.add_child(FlexContainer::row().with_child(button));
    form.add_child(result);
    let (mut root, win_id) = mdi(form);
    let mut f = Frame::default();
    f.draw(&mut root);
    let win = f.boxes[&win_id];
    let field = f.boxes[&field_id];
    let button = f.boxes[&button_id];
    assert!(field.y >= win.y + 40.0);
    assert!(button.y >= field.y + field.height);
    assert!(button.width < win.width);
    assert_eq!(f.ot.iter().filter(|t| t.text == "Action").count(), 1);
    assert_eq!(f.ot.iter().filter(|t| t.text == "Action 0").count(), 1);
    let mut manager = InteractionManager::new();
    f.click(&mut root, &mut manager, button_id);
    assert_eq!(count.get(), 1);
    f.draw(&mut root);
    assert!(f.ot.iter().any(|t| t.text == "Action 1"));
    f.click(&mut root, &mut manager, field_id);
    assert_eq!(manager.focused_widget, Some(field_id));
    manager.dispatch_key_event(
        &DomEvent::new(DomEventKind::TextInput("typed mdi".into())),
        &mut root,
        &f.boxes,
    );
    f.draw(&mut root);
    assert!(f.ot.iter().any(|t| t.text == "typed mdi"));
    let tree = iron_engine_ui::core::accessibility::AccessibilityTree::build_from_tree(
        root.as_ref(),
        &f.boxes,
    );
    assert!(tree.nodes.contains_key(&field_id));
    assert_eq!(tree.nodes[&field_id].bounds, f.boxes[&field_id]);
}
#[test]
fn mdi_resize_adapts_nested_layout_and_cancel_releases_capture() -> Result<(), String> {
    let a = Md3Button::new("A", ButtonVariant::Filled);
    let a_id = a.id();
    let b = Md3Button::new("B", ButtonVariant::Filled);
    let b_id = b.id();
    let mut row = AdaptiveBox::new(300.0).with_child(a).with_child(b);
    row.style.width = CssValue::Percent(100.0);
    let (mut root, id) = mdi(row);
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root);
    assert!(f.boxes[&b_id].x > f.boxes[&a_id].x);
    let r = f.boxes[&id];
    let down = LogicalPoint::new(r.x + r.width - 2.0, r.y + r.height - 2.0);
    manager.on_pointer_down(down, 0, &f.hits, &mut root, &f.boxes);
    assert_eq!(root.active_capture_widget(), Some(id));
    manager.on_cursor_moved(
        LogicalPoint::new(down.x - 120.0, down.y),
        &f.hits,
        &mut root,
        &f.boxes,
    );
    f.draw(&mut root);
    assert!(f.boxes[&b_id].y > f.boxes[&a_id].y);
    root.dispatch_event_to_target(
        id,
        &DomEvent::new(DomEventKind::PointerCancel),
        f.boxes[&id],
    );
    assert_eq!(root.active_capture_widget(), None);
    let width = root
        .downcast_ref::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("workspace")?
        .floating_windows[0]
        .width;
    root.dispatch_event_to_target(
        id,
        &DomEvent::pointer_move(down.x + 100.0, down.y),
        f.boxes[&id],
    );
    assert_eq!(
        root.downcast_ref::<iron_engine_ui::docking::DockWorkspaceView>()
            .ok_or("workspace")?
            .floating_windows[0]
            .width,
        width
    );
    Ok(())
}
#[test]
fn mdi_minimize_removes_descendant_targets_and_restores_same_ids() -> Result<(), String> {
    let field = Md3TextField::new("Field");
    let field_id = field.id();
    let (mut root, id) = mdi(FlexContainer::col().with_child(field));
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root);
    f.click(&mut root, &mut manager, field_id);
    let r = f.boxes[&id];
    let min = root
        .downcast_ref::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("workspace")?
        .floating_windows[0]
        .minimize_btn_rect(LayoutRect::new(r.x, r.y, r.width, 40.0));
    f.point(
        &mut root,
        &mut manager,
        LogicalPoint::new(min.x + 13.0, min.y + 13.0),
    );
    f.draw(&mut root);
    manager.reconcile_layout(&f.boxes);
    assert!(!f.boxes.contains_key(&field_id));
    assert!(f.ot.iter().all(|t| t.text != "Field"));
    assert_eq!(f.boxes[&id].height, 40.0);
    let tree = iron_engine_ui::core::accessibility::AccessibilityTree::build_from_tree(
        root.as_ref(),
        &f.boxes,
    );
    assert!(!tree.nodes.contains_key(&field_id));
    f.point(
        &mut root,
        &mut manager,
        LogicalPoint::new(min.x + 13.0, min.y + 13.0),
    );
    f.draw(&mut root);
    assert!(f.boxes.contains_key(&field_id));
    assert_eq!(f.boxes[&id].height, 300.0);
    Ok(())
}
#[test]
fn mdi_close_respects_veto_and_maximize_restores_original_bounds() -> Result<(), String> {
    let allow = Rc::new(Cell::new(false));
    let allowed = allow.clone();
    let (mut root, id) = mdi(Md3Text::new("Protected"));
    root.downcast_mut::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("workspace")?
        .registry
        .get_meta_mut(&PanelId::new("inspector"))
        .ok_or("metadata")?
        .can_close = Some(Rc::new(move |_| allowed.get()));
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root);
    let initial = f.boxes[&id];
    for maximized in [true, false] {
        let r = f.boxes[&id];
        let point = LogicalPoint::new(r.x + r.width - 49.0, r.y + 20.0);
        f.point(&mut root, &mut manager, point);
        f.draw(&mut root);
        if maximized {
            assert_eq!(f.boxes[&id].width, 900.0);
            assert_eq!(f.boxes[&id].height, 700.0);
        } else {
            assert_eq!(f.boxes[&id], initial);
        }
    }
    let r = f.boxes[&id];
    let close = LogicalPoint::new(r.x + r.width - 19.0, r.y + 20.0);
    f.point(&mut root, &mut manager, close);
    f.draw(&mut root);
    assert!(f.boxes.contains_key(&id));
    allow.set(true);
    f.point(&mut root, &mut manager, close);
    f.draw(&mut root);
    assert!(!f.boxes.contains_key(&id));
    assert!(root
        .downcast_ref::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("workspace")?
        .floating_windows
        .is_empty());
    Ok(())
}
#[test]
fn higher_mdi_window_occludes_all_descendant_hits_and_text() {
    let field = Md3TextField::new("Hidden field");
    let id = field.id();
    let lower = Md3InternalWindow::new("Lower", 40.0, 70.0, 360.0, 300.0)
        .with_child(FlexContainer::col().with_child(field));
    let upper = Md3InternalWindow::new("Upper", 40.0, 70.0, 360.0, 300.0);
    let upper_id = upper.id();
    let mut root: Box<dyn Widget> = Box::new(
        DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
            .with_floating_window(lower)
            .with_floating_window(upper),
    );
    let mut f = Frame::default();
    f.draw(&mut root);
    let r = f.boxes[&id];
    let hit = InteractionManager::hit_test(&f.hits, LogicalPoint::new(r.x + 20.0, r.y + 30.0));
    assert_eq!(hit.map(|h| h.id), Some(upper_id));
    assert!(f.ot.iter().all(|t| t.text != "Hidden field"));
}
#[derive(Debug)]
struct DropPanel {
    id: WidgetId,
    drops: Rc<Cell<usize>>,
}
impl Drop for DropPanel {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}
impl Widget for DropPanel {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        e.create_flex_node(&FlexDivStyle::col().with_height(CssValue::Dp(100.0)), c)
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
fn detached(
    allow: Rc<Cell<bool>>,
    drops: Rc<Cell<usize>>,
) -> Result<(DockWorkspaceView, NativePanelTransfer, WidgetId), String> {
    let mut model = WorkspaceModel::new();
    let mut registry = PanelRegistry::new();
    let widget = DropPanel {
        id: WidgetId::next(),
        drops,
    };
    let id = widget.id;
    registry.register(
        PanelMetadata::new(PanelId::new("shared"), "Live").with_can_close(move |_| allow.get()),
        Box::new(widget),
    );
    model
        .apply(DockCommand::DockPanel {
            source_panel: PanelId::new("shared"),
            target_group: None,
            zone: DockZone::CenterTab,
        })
        .map_err(|e| e.to_string())?;
    let mut source = DockWorkspaceView::new(model, registry);
    source.pending_undock_to_native = Some((
        PanelId::new("shared"),
        "Live".into(),
        LogicalPoint::new(50.0, 50.0),
    ));
    let transfer = source.take_pending_native_transfer().ok_or("transfer")?;
    Ok((source, transfer, id))
}
#[test]
fn native_return_targets_exact_workspace_even_with_matching_panel_id_in_sibling(
) -> Result<(), String> {
    let drops = Rc::new(Cell::new(0));
    let (source, transfer, id) = detached(Rc::new(Cell::new(false)), drops.clone())?;
    let source_id = source.id();
    let (other, other_transfer, _) = detached(Rc::new(Cell::new(true)), Rc::new(Cell::new(0)))?;
    // Restore a competing workspace first; the old affinity fallback would pick it.
    let mut other = other;
    other_transfer
        .origin
        .try_redock(
            Some(&mut other),
            other_transfer.title,
            other_transfer.widget,
        )
        .map_err(|_| "other redock")?;
    let mut root = FlexContainer::col()
        .with_child(other)
        .with_child(StateObserver::new(source, |_| {}));
    assert_eq!(root.children()[1].id(), source_id);
    assert_eq!(
        transfer
            .origin
            .request_close(Some(&mut root), transfer.title, transfer.widget)
            .map_err(|_| "redock")?,
        NativeCloseOutcome::Redocked
    );
    assert_eq!(drops.get(), 0);
    // The owner is inside a StateObserver; look it up by its exact id.
    let owner = iron_engine_ui::docking::find_workspace_mut(&mut root, source_id).ok_or("owner")?;
    owner.harvest_live_widgets();
    assert_eq!(
        owner.registry.get(&PanelId::new("shared")).map(|w| w.id()),
        Some(id)
    );
    Ok(())
}
#[test]
fn native_close_after_page_replacement_preserves_widget_on_veto_and_never_inserts_into_new_workspace(
) -> Result<(), String> {
    let allowed = Rc::new(Cell::new(false));
    let drops = Rc::new(Cell::new(0));
    let (source, transfer, id) = detached(allowed.clone(), drops.clone())?;
    drop(source);
    let (mut replacement, other, _) = detached(Rc::new(Cell::new(true)), Rc::new(Cell::new(0)))?;
    drop(other);
    let before = replacement.model.clone();
    let widget = transfer
        .origin
        .request_close(
            Some(&mut replacement),
            transfer.title.clone(),
            transfer.widget,
        )
        .err()
        .ok_or("veto must return widget")?;
    assert_eq!(widget.id(), id);
    assert_eq!(drops.get(), 0);
    assert_eq!(replacement.model, before);
    allowed.set(true);
    assert_eq!(
        transfer
            .origin
            .request_close(Some(&mut replacement), transfer.title, widget)
            .map_err(|_| "close")?,
        NativeCloseOutcome::ClosedDetached
    );
    assert_eq!(drops.get(), 1);
    assert_eq!(replacement.model, before);
    Ok(())
}
#[test]
fn native_collision_or_failed_redock_returns_original_widget_without_destroying_it(
) -> Result<(), String> {
    let drops = Rc::new(Cell::new(0));
    let (mut source, transfer, id) = detached(Rc::new(Cell::new(true)), drops.clone())?;
    source.model.ensure_next_id_at_least(u32::MAX);
    let widget = transfer
        .origin
        .try_redock(Some(&mut source), transfer.title.clone(), transfer.widget)
        .err()
        .ok_or("allocator must reject")?;
    assert_eq!(widget.id(), id);
    assert_eq!(drops.get(), 0);
    source.model = WorkspaceModel::new();
    source
        .try_open_or_focus_panel(
            PanelMetadata::new(PanelId::new("shared"), "Replacement"),
            Box::new(Md3Text::new("New live content")),
        )
        .map_err(|_| "insert")?;
    let widget = transfer
        .origin
        .request_close(Some(&mut source), transfer.title, widget)
        .err()
        .ok_or("collision must reject")?;
    assert_eq!(widget.id(), id);
    assert_eq!(drops.get(), 0);
    drop(widget);
    assert_eq!(drops.get(), 1);
    Ok(())
}
#[test]
fn host_recovery_retains_failed_transfer_and_obeys_shutdown_veto() -> Result<(), String> {
    let allow = Rc::new(Cell::new(false));
    let drops = Rc::new(Cell::new(0));
    let (source, transfer, id) = detached(allow.clone(), drops.clone())?;
    let mut app = WinitApp::new("Headless recovery", 640, 400);
    app.retain_native_panel_for_recovery(transfer);
    assert_eq!(app.recoverable_native_panels()[0].widget.id(), id);
    assert!(!app.approve_native_shutdown());
    assert_eq!(app.retry_native_panel_recovery(), 0);
    assert_eq!(drops.get(), 0);
    app.set_root(source);
    assert_eq!(app.retry_native_panel_recovery(), 1);
    assert!(app.recoverable_native_panels().is_empty());
    assert_eq!(drops.get(), 0);
    assert!(app.approve_native_shutdown());
    Ok(())
}
#[derive(Debug)]
struct PaintCount {
    id: WidgetId,
    count: Rc<Cell<usize>>,
}
#[test]
fn unmanaged_destroyed_window_content_requires_explicit_recovery_before_shutdown(
) -> Result<(), String> {
    let drops = Rc::new(Cell::new(0));
    let id = WidgetId::next();
    let mut app = WinitApp::new("Recovery", 640, 400);
    app.retain_native_window_for_recovery(NativeWindowRecovery {
        title: "Detached legacy panel".into(),
        panel_id: Some(PanelId::new("legacy")),
        widget: Box::new(DropPanel {
            id,
            drops: drops.clone(),
        }),
    });
    assert!(!app.approve_native_shutdown());
    assert_eq!(app.recoverable_native_windows()[0].widget.id(), id);
    assert!(app.take_recoverable_native_window(1).is_none());
    assert_eq!(drops.get(), 0);
    let recovered = app
        .take_recoverable_native_window(0)
        .ok_or("retained content")?;
    assert_eq!(recovered.widget.id(), id);
    assert!(app.approve_native_shutdown());
    assert_eq!(drops.get(), 0);
    drop(recovered);
    assert_eq!(drops.get(), 1);
    Ok(())
}
impl Widget for PaintCount {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        e.create_flex_node(&FlexDivStyle::col().with_height(CssValue::Dp(40.0)), c)
            .unwrap_or_else(|_| e.fallback_leaf_node())
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.count.set(self.count.get() + 1);
    }
}
#[test]
fn mdi_records_one_bounded_scene_for_primitive_and_text_passes_per_frame() {
    let count = Rc::new(Cell::new(0));
    let (mut root, _) = mdi(FlexContainer::col()
        .with_child(PaintCount {
            id: WidgetId::next(),
            count: count.clone(),
        })
        .with_child(Md3Text::new("Caption")));
    let mut f = Frame::default();
    for frame in 1..=3 {
        f.draw(&mut root);
        assert_eq!(count.get(), frame);
        assert_eq!(f.ot.iter().filter(|t| t.text == "Caption").count(), 1);
    }
}
#[test]
fn mdi_menu_overlay_uses_same_subtree_coordinates_for_paint_and_input() {
    let calls = Rc::new(Cell::new(0));
    let called = calls.clone();
    let menu = Md3MenuButton::new(
        "Choose",
        vec![Md3MenuItem::new("pick", "Pick nested action")],
    )
    .with_on_selected(move |_| called.set(called.get() + 1));
    let menu_id = menu.id();
    let (mut root, _) = mdi(FlexContainer::col()
        .with_child(menu)
        .with_child(Md3Text::new("Below menu")));
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root);
    f.click(&mut root, &mut manager, menu_id);
    f.draw(&mut root);
    let item = f.ot.iter().find(|t| t.text == "Pick nested action");
    assert!(item.is_some());
    if let Some(item) = item {
        let p = LogicalPoint::new(item.x + 8.0, item.baseline_y - 6.0);
        f.point(&mut root, &mut manager, p);
    }
    assert_eq!(calls.get(), 1);
    f.draw(&mut root);
    assert!(f.ot.iter().all(|t| t.text != "Pick nested action"));
}
