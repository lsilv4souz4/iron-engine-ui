//! Probe tests for the workspace model.
use iron_engine_core::docking::{PanelId, WorkspaceModel};
use iron_engine_ui::core::coords::LogicalPoint;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::docking::{DockWorkspaceView, PanelMetadata, PanelRegistry};
use iron_engine_ui::widgets::{Md3Card, Md3Surface};

#[test]
fn redock_returns_to_owning_workspace() -> Result<(), Box<dyn std::error::Error>> {
    let id = PanelId::new("editor");
    let mut owner = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    owner.open_or_focus_panel(
        PanelMetadata::new(id.clone(), "Editor"),
        Box::new(Md3Surface::default()),
    );
    owner.pending_undock_to_native =
        Some((id.clone(), "Editor".into(), LogicalPoint::new(0.0, 0.0)));
    let (_, title, _, widget) = owner
        .take_pending_native_undock()
        .ok_or("no pending undock")?;
    let widget = widget.ok_or("missing instance")?;
    let mut root = Md3Card::default()
        .with_child(DockWorkspaceView::new(
            WorkspaceModel::new(),
            PanelRegistry::new(),
        ))
        .with_child(owner);
    assert!(
        iron_engine_ui::docking::host::try_redock_native_panel(&mut root, id, title, widget)
            .is_ok()
    );
    assert!(
        !root.children()[1].children().is_empty(),
        "panel must return to its owner, not the first unrelated workspace"
    );
    Ok(())
}

#[test]
fn redock_rejects_failed_model_insertion() {
    let mut view = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    view.model.ensure_next_id_at_least(u32::MAX - 1);
    let widget = Box::new(Md3Surface::default());
    let expected_id = widget.id();
    let res = view.try_redock_native_panel(PanelId::new("editor"), "Editor".into(), widget);
    assert!(
        res.is_err(),
        "failed model insertion must return the widget, not success"
    );
    if let Err(returned) = res {
        assert_eq!(returned.id(), expected_id);
    }
}

#[test]
fn absent_destination_returns_same_instance() {
    let mut root = Md3Card::default().with_child(Md3Surface::default());
    let widget = Box::new(Md3Surface::default());
    let expected_id = widget.id();
    let res = iron_engine_ui::docking::host::try_redock_native_panel(
        &mut root,
        PanelId::new("editor"),
        "Editor".into(),
        widget,
    );
    assert!(res.is_err(), "missing destination cannot accept a widget");
    if let Err(returned) = res {
        assert_eq!(returned.id(), expected_id);
    }
}
