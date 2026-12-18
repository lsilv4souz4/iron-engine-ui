//! The pending undock request of `DockWorkspaceView`.
//! Each test builds its own workspace and its own panel; nothing is shared.
use iron_engine_core::docking::{DockNode, NodeIndex, TabGroupModel, WorkspaceModel};
use iron_engine_ui::{
    core::{coords::LogicalPoint, widget::Widget},
    docking::{DockWorkspaceView, PanelMetadata, PanelRegistry},
    js::events::DomEvent,
    layout::engine::LayoutRect,
    prelude::*,
};

/// A workspace whose root group already docks `name`, with its live widget.
fn workspace_with_panel(name: &str) -> (DockWorkspaceView, PanelId) {
    let id = PanelId::new(name);
    let mut model = WorkspaceModel::new();
    model.root = Some(DockNode::Tabs(TabGroupModel::new(NodeIndex(1), id.clone())));
    model.ensure_next_id_at_least(10);
    let mut registry = PanelRegistry::new();
    registry.register(
        PanelMetadata::new(id.clone(), name),
        Box::new(Md3Button::new(name, ButtonVariant::Filled)),
    );
    (DockWorkspaceView::new(model, registry), id)
}

/// Starts a drag of `panel` from `start` and releases the pointer at `end`
/// inside `area`, the way the pointer gesture reaches the workspace.
fn drag_and_release(
    ws: &mut DockWorkspaceView,
    panel: &PanelId,
    start: (f32, f32),
    end: (f32, f32),
    area: LayoutRect,
) {
    // The workspace starts the drag session the way its tab does; it lays
    // out at `area` first, as a mounted workspace has.
    ws.handle_event(&DomEvent::pointer_move(start.0, start.1), area);
    assert!(ws.start_panel_drag(panel, LogicalPoint::new(start.0, start.1)));
    // The pointer moves, as in a real gesture.
    ws.handle_event(&DomEvent::pointer_move(end.0, end.1), area);
    ws.handle_event(&DomEvent::pointer_up(end.0, end.1, 0), area);
}

#[test]
fn pending_native_transfer_without_panel_metadata_clears_the_request() -> Result<(), String> {
    let mut ws = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    ws.pending_undock_to_native = Some((
        PanelId::new("ghost"),
        "Ghost".into(),
        LogicalPoint::new(0.0, 0.0),
    ));
    assert!(ws.take_pending_native_transfer().is_none());
    assert!(
        ws.pending_undock_to_native.is_none(),
        "a request for a panel without metadata must not stay pending"
    );
    Ok(())
}

#[test]
fn floating_window_created_in_a_small_area_keeps_the_content_minimum() -> Result<(), String> {
    let (mut ws, panel) = workspace_with_panel("notes");
    // Area of 100x300 logical points: narrower than the 120 dp group minimum,
    // and the release point stays clear of the 32 dp outer drop edges.
    let area = LayoutRect::new(0.0, 0.0, 100.0, 300.0);
    drag_and_release(&mut ws, &panel, (5.0, 5.0), (50.0, 150.0), area);
    let window = ws.model.floating.last().ok_or("no floating window")?;
    let (min_w, min_h) = window.root.min_size();
    assert!(
        window.bounds.width >= min_w,
        "width {} below content minimum {}",
        window.bounds.width,
        min_w
    );
    assert!(
        window.bounds.height >= min_h,
        "height {} below content minimum {}",
        window.bounds.height,
        min_h
    );
    Ok(())
}

// A release outside the workspace used to make a native undock request
// even where no host opens native windows (web, Android, a headless test);
// nobody took it, and the pending request blocked restore and undo. Now
// the widget asks the host first.
#[test]
fn release_outside_without_native_consumer_does_not_block_restore() -> Result<(), String> {
    let (mut ws, panel) = workspace_with_panel("notes");
    let area = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    // No window host on this thread: nothing opens native windows.
    assert!(!iron_engine_ui::core::host_window::native_windows_supported());
    // Released outside the workspace, far from the start.
    drag_and_release(&mut ws, &panel, (100.0, 100.0), (500.0, 500.0), area);
    assert!(
        ws.pending_undock_to_native.is_none(),
        "no host would take a native undock"
    );
    assert_eq!(
        ws.model.floating.len(),
        1,
        "the panel floats inside the area instead"
    );
    // Restoring the current layout (the panel stays) is not refused as an
    // interaction in progress.
    let restored = ws.restore_layout(ws.model.clone());
    assert!(restored.is_ok(), "restore blocked: {restored:?}");
    Ok(())
}

/// With a host that opens native windows (the desktop window host), the same
/// release still asks for a native window.
#[test]
fn release_outside_with_a_native_window_host_requests_the_undock() -> Result<(), String> {
    iron_engine_ui::core::host_window::set_native_windows_supported(true);
    let (mut ws, panel) = workspace_with_panel("notes");
    let area = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    drag_and_release(&mut ws, &panel, (100.0, 100.0), (500.0, 500.0), area);
    let requested = ws.pending_undock_to_native.is_some();
    iron_engine_ui::core::host_window::set_native_windows_supported(false);
    assert!(requested, "a desktop host takes the native undock");
    assert!(ws.model.floating.is_empty());
    Ok(())
}
