//! Root README example: workspace with two docked panels side by side.
//!
//! cargo run --release -p iron-engine-ui --example readme_docking
use iron_engine_ui::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut registry = PanelRegistry::new();
    let explorer = PanelId::new("explorer");
    let editor = PanelId::new("editor");
    registry.register(
        PanelMetadata::new(explorer.clone(), "Files"),
        Box::new(Md3Card::new(CardVariant::Filled)),
    );
    registry.register(
        PanelMetadata::new(editor.clone(), "main.rs"),
        Box::new(Md3CodeEditor::from_text("fn main() {}")),
    );

    // Commands are atomic: on an error the model stays as it was.
    let mut model = WorkspaceModel::new();
    model.apply(DockCommand::DockPanel {
        source_panel: explorer.clone(),
        target_group: None,
        zone: DockZone::CenterTab,
    })?;
    let explorer_group = model
        .find_panel_group(&explorer)
        .map(|group| group.id)
        .ok_or("the files panel should be docked")?;
    model.apply(DockCommand::DockPanel {
        source_panel: editor,
        target_group: Some(explorer_group),
        zone: DockZone::Right,
    })?;

    WinitApp::new("Workspace", 1280, 720)
        .with_root(DockWorkspaceView::new(model, registry))
        .run()
}
