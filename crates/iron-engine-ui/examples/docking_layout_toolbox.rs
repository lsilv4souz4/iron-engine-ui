//! Independent consumer: cargo run -p iron-engine-ui --example docking_layout_toolbox
use iron_engine_ui::prelude::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut model = WorkspaceModel::new();
    let mut registry = PanelRegistry::new();
    let id = PanelId::new("editor");
    registry.register(
        PanelMetadata::new(id.clone(), "Editor"),
        Box::new(Md3CodeEditor::from_text(
            "// The live widget is preserved when the layout is restored.",
        )),
    );
    model.apply(DockCommand::DockPanel {
        source_panel: id,
        target_group: None,
        zone: DockZone::CenterTab,
    })?;
    let persistence = DockPersistenceController::new(FileWorkspaceStorage::for_app(
        "IronEngineToolbox",
        "workspace.json",
    )?);
    let mut workspace = DockWorkspaceView::new(model, registry);
    let mut inspector = FlexContainer::col();
    inspector.style.width = CssValue::Percent(100.0);
    inspector.style.gap_row = CssValue::Dp(12.0);
    inspector.add_child(Md3TextField::new("Filtro"));
    inspector.add_child(Md3Button::new("Inspector action", ButtonVariant::Tonal));
    inspector.add_child(Md3Text::new("Nested content resolved by the library."));
    workspace.add_floating_window(
        Md3InternalWindow::new("Inspector", 20.0, 120.0, 320.0, 260.0)
            .with_panel_id(PanelId::new("inspector"))
            .with_child(inspector),
    );
    workspace.attach_persistence(persistence.clone())?;
    let mut root = FlexContainer::col();
    root.style.width = CssValue::Percent(100.0);
    root.style.height = CssValue::Percent(100.0);
    root.style.gap_row = CssValue::Dp(12.0);
    let save = persistence.clone();
    root.add_child(
        Md3Button::new("Salvar", ButtonVariant::Filled).with_on_click(move || {
            save.save();
        }),
    );
    let load = persistence.clone();
    root.add_child(
        Md3Button::new("Restaurar", ButtonVariant::Outlined).with_on_click(move || {
            load.load();
        }),
    );
    root.add_child(Md3Text::from_signal(persistence.status_signal()));
    let mut content = FlexContainer::col();
    content.style.flex_grow = 1.0;
    content.style.min_height = CssValue::Dp(0.0);
    content.add_child(workspace);
    root.add_child(content);
    WinitApp::new("Iron Engine UI · Docking toolbox", 900, 700)
        .with_root(root)
        .run()
}
