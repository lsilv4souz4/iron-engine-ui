//! Probe tests for the workspace model.
use iron_engine_core::docking::{NodeIndex, PanelId, WorkspaceModel};
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::docking::{DockTabGroup, DockWorkspaceView, PanelRegistry};
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::widgets::{Md3Card, Md3CodeEditor, Md3InternalWindow, Md3Surface};

#[test]
fn redock_reaches_workspace_after_non_workspace_sibling() {
    let mut root = Md3Card::default()
        .with_child(Md3Surface::default())
        .with_child(DockWorkspaceView::new(
            WorkspaceModel::new(),
            PanelRegistry::new(),
        ));
    assert!(
        iron_engine_ui::docking::host::redock_native_panel(
            &mut root,
            PanelId::new("editor"),
            "Editor".into(),
            Box::new(Md3Surface::default())
        ),
        "redock must reach the second child without dropping the widget in the first"
    );
}

#[test]
fn separately_inserted_combining_mark_keeps_cursor_valid() {
    let mut editor = Md3CodeEditor::new();
    editor.insert_text("e");
    editor.insert_text("\u{0301}");
    assert_eq!(editor.lines()[0], "e\u{0301}");
    assert_eq!(
        editor.cursor_col, 1,
        "cursor must index the resulting text, not sum fragment counts"
    );
}

#[test]
fn window_below_title_does_not_clip_title_horizontally() -> Result<(), Box<dyn std::error::Error>> {
    let title = "Long title that extends beyond the other window";
    let mut view = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
        .with_floating_window(Md3InternalWindow::new(title, 0.0, 0.0, 500.0, 300.0));
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let theme = ThemeManager::default();
    let mut before = Vec::new();
    view.render_overlay_text(rect, rect, &theme, &mut before);
    let expected = before
        .iter()
        .find(|c| c.text == title)
        .ok_or("missing title")?
        .clip_bounds;
    view.add_floating_window(Md3InternalWindow::new(
        "Below title",
        100.0,
        100.0,
        100.0,
        100.0,
    ));
    let mut after = Vec::new();
    view.render_overlay_text(rect, rect, &theme, &mut after);
    let actual = after
        .iter()
        .find(|c| c.text == title)
        .ok_or("missing title")?
        .clip_bounds;
    assert_eq!(
        actual, expected,
        "window below title must not cut its visible right side"
    );
    Ok(())
}

#[test]
fn partial_cover_keeps_visible_tail_of_title() {
    let title = "Long title extending far beyond a narrow foreground window";
    let view = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
        .with_floating_window(Md3InternalWindow::new(title, 0.0, 0.0, 500.0, 300.0))
        .with_floating_window(Md3InternalWindow::new("Top", 0.0, 0.0, 60.0, 60.0));
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let mut commands = Vec::new();
    view.render_overlay_text(rect, rect, &ThemeManager::default(), &mut commands);
    assert!(commands.iter().any(|c| c.text.starts_with("Long title")),
        "the uncovered tail requires a text draw command; origin occlusion cannot discard the entire title");
}

#[test]
fn direct_floating_rebuild_preserves_content() -> Result<(), Box<dyn std::error::Error>> {
    let panel = PanelId::new("editor");
    let mut group = DockTabGroup::new(NodeIndex(1), vec![panel.clone()]);
    group.add_tab_content(panel, Box::new(Md3Surface::default()));
    let mut view = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
        .with_floating_window(
            Md3InternalWindow::new("Editor", 0.0, 0.0, 300.0, 200.0)
                .with_child_box(Box::new(group)),
        );
    view.try_sync_state_to_model()?;
    view.rebuild_floating_windows();
    let group = view.floating_windows[0]
        .child
        .as_mut()
        .ok_or("missing child")?
        .downcast_mut::<iron_engine_ui::docking::DockTabGroup>()
        .ok_or("missing group")?;
    assert_eq!(group.harvest_contents().len(), 1);
    Ok(())
}
