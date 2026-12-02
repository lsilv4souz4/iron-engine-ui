//! Two independent workspaces consuming library-only docking and native chrome.
use iron_engine_ui::prelude::*;

fn workspace(id: &str, title: &str, widget: impl Widget + 'static) -> DockWorkspaceView {
    let mut workspace = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    workspace.open_or_focus_panel(
        PanelMetadata::new(PanelId::new(id), title),
        Box::new(widget),
    );
    workspace
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut document = Md3TextField::new("Unsaved document");
    document.set_value("The same widget and its text travel between the workspaces.");
    let left = workspace("document", "Document", document);
    let right = workspace("inspector", "Inspector", Md3DatePicker::new(2026, 10));
    let mut workspaces = FlexContainer::row().with_child(left).with_child(right);
    workspaces.style.width = CssValue::Percent(100.0);
    workspaces.style.height = CssValue::Percent(100.0);
    let mut page = FlexContainer::col()
        .with_child(Md3Text::new("Detach a tab into a native window; drag the 'Drag to dock' handle onto one of the workspaces. Escape cancels."))
        .with_child(workspaces);
    page.style.width = CssValue::Percent(100.0);
    page.style.height = CssValue::Percent(100.0);
    WinitApp::new("Native docking · library consumer", 1200, 800)
        .with_root(page)
        .run()
}
