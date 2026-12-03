//! Docking integrity reproductions.
use iron_engine_core::docking::DockZone;
use iron_engine_ui::docking::{DockTabGroup, TabAction};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;

fn ctrl_w() -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: 87,
        shift: false,
        ctrl: true,
        alt: false,
    })
}

/// Calls `f` on every tab group in the tree; returns how many were visited.
fn each_group(widget: &mut dyn Widget, f: &mut dyn FnMut(&mut DockTabGroup)) -> usize {
    let mut visited = 0;
    if let Some(group) = widget.downcast_mut::<iron_engine_ui::docking::DockTabGroup>() {
        f(group);
        visited += 1;
    }
    for child in widget.children_mut() {
        visited += each_group(child.as_mut(), f);
    }
    visited
}

/// Workspace with two panels in one group; "protected" vetoes closing.
fn workspace() -> Result<DockWorkspaceView, Box<dyn std::error::Error>> {
    let mut registry = PanelRegistry::new();
    registry.register(
        PanelMetadata::new(PanelId::new("protected"), "Protected").with_can_close(|_| false),
        Box::new(Md3Text::new("protected content")),
    );
    registry.register(
        PanelMetadata::new(PanelId::new("free"), "Free"),
        Box::new(Md3Text::new("free content")),
    );
    let mut model = WorkspaceModel::new();
    for id in ["protected", "free"] {
        let target_group = model
            .find_panel_group(&PanelId::new("protected"))
            .map(|g| g.id);
        model.apply(DockCommand::DockPanel {
            source_panel: PanelId::new(id),
            target_group,
            zone: DockZone::CenterTab,
        })?;
    }
    Ok(DockWorkspaceView::new(model, registry))
}

/// Gestures inside a group only post requests; the group never drops
/// a tab or its content on its own.
#[test]
fn ctrl_w_only_requests_closing_and_keeps_the_tab() {
    let a = PanelId::new("a");
    let b = PanelId::new("b");
    let mut group = DockTabGroup::new(NodeIndex(1), vec![a.clone(), b.clone()]);
    let rect = LayoutRect::new(0.0, 0.0, 500.0, 300.0);
    group.select_tab(a.clone());
    group.handle_event(&ctrl_w(), rect);
    assert_eq!(group.pending_action, Some(TabAction::Close(a.clone())));
    assert_eq!(group.tabs, vec![a, b], "Ctrl+W removed a tab locally");
}

/// The workspace applies every queued close through the registry
/// veto, including multi-tab requests that used to keep only the last one.
#[test]
fn vetoed_panel_survives_close_requests_and_allowed_ones_all_apply(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut view = workspace()?;
    let protected = PanelId::new("protected");
    let free = PanelId::new("free");
    let mut visited = 0;
    for root in &mut view.tree_widget {
        visited += each_group(root.as_mut(), &mut |group| {
            group.pending_action = Some(TabAction::Close(protected.clone()));
            group.pending_closes.push(free.clone());
        });
    }
    assert_eq!(visited, 1, "fixture should have exactly one tab group");
    view.poll_and_apply_tab_actions();
    assert!(view.model.contains_panel(&protected), "veto ignored");
    assert!(
        !view.model.contains_panel(&free),
        "allowed close was dropped"
    );
    // The vetoed panel keeps its live content in the rebuilt tree.
    let mut tabs = Vec::new();
    for root in &mut view.tree_widget {
        each_group(root.as_mut(), &mut |group| tabs.extend(group.tabs.clone()));
    }
    assert_eq!(tabs, vec![protected]);
    Ok(())
}

/// Application and file names must be plain, portable components.
#[test]
fn storage_rejects_device_names_and_unsafe_components() {
    for (app, file) in [
        ("CON", "workspace.json"),
        ("App", "nul.json"),
        ("App", "COM1"),
        ("App", "lpt9.txt"),
        ("App.", "workspace.json"),
        ("App", "workspace.json "),
        ("A/B", "workspace.json"),
        ("App", "a?b.json"),
        ("App", ""),
    ] {
        assert!(
            FileWorkspaceStorage::for_app(app, file).is_err(),
            "{app:?}/{file:?} should be rejected"
        );
    }
    // Ordinary names keep working when a user data directory exists.
    if std::env::var_os("LOCALAPPDATA").is_some() || std::env::var_os("HOME").is_some() {
        assert!(FileWorkspaceStorage::for_app("IronGallery", "workspace.json").is_ok());
        assert!(FileWorkspaceStorage::for_app("COM", "console.json").is_ok());
    }
}

/// Removing the floating window that holds the focused panel moves
/// focus to a surviving panel instead of failing validation.
#[test]
fn closing_floating_window_with_focused_panel_moves_focus() -> Result<(), Box<dyn std::error::Error>>
{
    let mut view = workspace()?;
    let free = PanelId::new("free");
    view.model.apply(DockCommand::FloatPanel {
        panel: free.clone(),
        bounds: iron_engine_core::docking::DockRect::new(20.0, 20.0, 300.0, 200.0),
    })?;
    view.rebuild_widget_tree();
    view.model.focused_panel = Some(free.clone());
    assert_eq!(view.floating_windows.len(), 1);
    view.floating_windows.clear();
    view.try_sync_state_to_model()?;
    assert!(view.model.floating.is_empty());
    assert!(!view.model.contains_panel(&free));
    assert_eq!(view.model.focused_panel, Some(PanelId::new("protected")));
    Ok(())
}

/// Workspace storage goes through the platform key-value contract; an
/// invalid key or a corrupted value is reported, never half-applied.
#[test]
fn key_value_workspace_storage_round_trips_through_the_platform_contract(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_core::docking::WorkspaceSnapshot;
    let (platform, _mock) = iron_engine_ui::platform::mock::MockPlatform::services();
    assert!(KeyValueWorkspaceStorage::for_app(&platform, "App", "../x.json").is_err());
    let storage = KeyValueWorkspaceStorage::for_app(&platform, "App", "workspace.json")?;
    assert!(storage.load().is_err(), "nothing saved yet");
    let snapshot = WorkspaceSnapshot::new(WorkspaceModel::new());
    storage.save(&snapshot)?;
    assert_eq!(storage.load()?, snapshot);
    platform
        .storage
        .open("App")?
        .write("workspace.json", b"{ not json")?;
    assert!(storage.load().is_err());
    Ok(())
}
