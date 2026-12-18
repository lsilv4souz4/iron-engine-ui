//! "Docking" page: drag tabs and resize the panels.

use crate::i18n::{is_pt, tr};
use crate::presentation::Label;

use iron_engine_core::docking::{
    DockCommand, DockZone, LayoutChangeReason, PanelId, WorkspaceModel,
};
use iron_engine_ui::core::prop::Prop;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::docking::{
    DockHistoryController, DockPersistenceController, DockWorkspaceView, PanelMetadata,
    PanelRegistry,
};
use iron_engine_ui::widgets::{
    ButtonVariant, Md3Button, Md3CodeEditor, Md3InternalWindow, Md3Text, Md3TextField,
};

use crate::catalog::GallerySection;
use crate::page::Page;
use crate::template::{column, section, GAP_SECTION};

pub fn build_docking_demo() -> Box<dyn Widget> {
    // The platform's key-value storage on every target (see `crate::platform`).
    match crate::platform::dock_persistence("IronGallery", "workspace.json") {
        Ok(persistence) => build_docking_demo_with_persistence(persistence),
        Err(error) => Box::new(Label::new(error)),
    }
}

pub(in crate::demos) fn build_docking_demo_with_persistence(
    persistence: DockPersistenceController,
) -> Box<dyn Widget> {
    let mut model = WorkspaceModel::new();
    let mut registry = PanelRegistry::new();

    let p1 = PanelId::new("editor_tab");
    let p2 = PanelId::new("output_tab");

    registry.register(
        PanelMetadata::new(p1.clone(), tr("Main Code")),
        Box::new(Md3CodeEditor::from_text("// Drag the tab to rearrange this panel.\nfn main() {\n    println!(\"Iron Gallery\");\n}")),
    );
    registry.register(
        PanelMetadata::new(p2.clone(), tr("Notes")),
        Box::new(Md3CodeEditor::from_text("// Drag the tab to rearrange this panel.\nfn main() {\n    println!(\"Iron Gallery\");\n}")),
    );

    if let Err(error) = model.apply(DockCommand::DockPanel {
        source_panel: p1.clone(),
        target_group: None,
        zone: DockZone::CenterTab,
    }) {
        return Box::new(Label::new(if is_pt() {
            format!("Falha ao criar painel: {error:?}")
        } else {
            format!("Failed to create panel: {error:?}")
        }));
    }
    if let Err(error) = model.apply(DockCommand::DockPanel {
        source_panel: p2,
        target_group: model.find_panel_group(&p1).map(|g| g.id),
        zone: DockZone::Right,
    }) {
        return Box::new(Label::new(if is_pt() {
            format!("Falha ao dividir workspace: {error:?}")
        } else {
            format!("Failed to split workspace: {error:?}")
        }));
    }

    let allow_close = std::rc::Rc::new(std::cell::Cell::new(false));
    let can_close = allow_close.clone();
    let mut protected_content = FlexContainer::col();
    protected_content.style.gap_row = CssValue::Dp(12.0);
    protected_content.add_child(Label::new(tr(
        "The veto stays in force when this panel is detached and when you switch pages.",
    )));
    protected_content.add_child(
        Md3Button::new(tr("Allow closing"), ButtonVariant::Outlined)
            .with_on_click(move || allow_close.set(true)),
    );
    let protected = PanelId::new("protected_tab");
    let status = Label::new(tr(
        "Drag tabs and dividers. Outside the workspace, the panel opens in a native window; use its 'Drag to dock' handle to return. Escape cancels.",
    ));
    let result = status.signal();
    registry.register(
        PanelMetadata::new(protected.clone(), tr("Protected"))
            .with_dirty(true)
            .with_can_close(move |_| {
                if can_close.get() {
                    return true;
                }
                result.set(tr("Closing vetoed: this panel demonstrates data protection.").into());
                false
            }),
        Box::new(protected_content),
    );
    let target_group = model.find_panel_group(&p1).map(|g| g.id);
    if let Err(error) = model.apply(DockCommand::DockPanel {
        source_panel: protected,
        target_group,
        zone: DockZone::CenterTab,
    }) {
        return Box::new(Label::new(if is_pt() {
            format!("Falha ao criar workspace: {error:?}")
        } else {
            format!("Failed to create workspace: {error:?}")
        }));
    }
    let mut inspector = FlexContainer::col();
    inspector.style.width = CssValue::Percent(100.0);
    inspector.style.gap_row = CssValue::Dp(12.0);
    inspector.add_child(Md3TextField::new(tr("Inspector filter")));
    let output = Label::new(tr("Inspector actions: 0"));
    let text = output.signal();
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    inspector.add_child(
        Md3Button::new(tr("Increment inspector"), ButtonVariant::Filled).with_on_click(move || {
            count.set(count.get() + 1);
            text.set(if is_pt() {
                format!("Ações no inspetor: {}", count.get())
            } else {
                format!("Inspector actions: {}", count.get())
            });
        }),
    );
    inspector.add_child(output);
    inspector.add_child(Md3CodeEditor::from_text(
        "// A real subtree with a field, a button, text and an editor.",
    ));
    let mut view = DockWorkspaceView::new(model, registry).with_floating_window(
        Md3InternalWindow::new(tr("Floating Inspector"), 20.0, 170.0, 360.0, 340.0)
            .with_panel_id(PanelId::new("inspector_panel"))
            .with_child(iron_engine_ui::widgets::Md3ScrollView::new(inspector)),
    );

    if let Err(error) = view.attach_persistence(persistence.clone()) {
        return Box::new(Label::new(error.to_string()));
    }
    let history = DockHistoryController::new();
    if let Err(error) = view.attach_history(history.clone()) {
        return Box::new(Label::new(error.to_string()));
    }
    let mut page = FlexContainer::col();
    page.style.gap_row = CssValue::Dp(12.0);
    let mut bounds = FlexContainer::col();
    bounds.style.height = CssValue::Dp(560.0);
    bounds.style.flex_shrink = 0.0;
    bounds.add_child(view);
    let mut workspace = column(GAP_SECTION);
    workspace.add_child(status);
    workspace.add_child(history_bar(&history));
    workspace.add_child(Label::new(tr("Use Tab and Shift+Tab on the visible controls; Enter triggers the inspector button. Restore demo rebuilds the factory layout.")));
    workspace.add_child(bounds);
    page.add_child(section(
        tr("Workspace"),
        tr("Tabbed panels, dividers and the inspector's floating window."),
        workspace,
    ));
    crate::demos::containment::docking_controls::with_controls(Box::new(page), persistence)
}

/// Layout Undo/Redo, enabled according to the history, and the last change
/// reason.
fn history_bar(history: &DockHistoryController) -> FlexContainer {
    let mut bar = column(8.0);
    let mut actions = crate::demos::common::wrap_row(8.0);
    let (can_undo, can_redo, last) = (
        history.can_undo(),
        history.can_redo(),
        history.last_change(),
    );
    let undo = history.clone();
    actions.add_child(
        Md3Button::new(tr("Undo"), ButtonVariant::Outlined)
            .with_disabled(Prop::derived(move || !can_undo.get()))
            .with_on_click(move || {
                undo.undo();
            }),
    );
    let redo = history.clone();
    actions.add_child(
        Md3Button::new(tr("Redo"), ButtonVariant::Outlined)
            .with_disabled(Prop::derived(move || !can_redo.get()))
            .with_on_click(move || {
                redo.redo();
            }),
    );
    bar.add_child(actions);
    bar.add_child(Md3Text::new(Prop::derived(move || {
        match last.try_get().flatten() {
            Some(reason) if is_pt() => format!("Última mudança: {}", reason_text(&reason)),
            Some(reason) => format!("Last change: {}", reason_text(&reason)),
            None => tr("Last change: none. Drag a divider or a tab; Ctrl+Z undoes and Ctrl+Shift+Z redoes (Cmd on macOS) outside text editors.").into(),
        }
    })));
    bar
}

/// Text of a `LayoutChangeReason` in the current language.
fn reason_text(reason: &LayoutChangeReason) -> String {
    if is_pt() {
        reason_text_pt(reason)
    } else {
        reason_text_en(reason)
    }
}

fn reason_text_pt(reason: &LayoutChangeReason) -> String {
    match reason {
        LayoutChangeReason::Command(command) => match command {
            DockCommand::SelectTab { panel } => format!("aba {} selecionada", panel.as_str()),
            DockCommand::ReorderTab { .. } => "abas reordenadas".into(),
            DockCommand::ClosePanel { panel } => format!("painel {} fechado", panel.as_str()),
            DockCommand::DockPanel { source_panel, .. } => {
                format!("painel {} encaixado", source_panel.as_str())
            }
            DockCommand::ResizeSplit { split_id, .. } => {
                format!("divisor {} redimensionado", split_id.0)
            }
            DockCommand::FloatPanel { panel, .. } => {
                format!("painel {} virou janela flutuante", panel.as_str())
            }
        },
        LayoutChangeReason::Batch(commands) => format!("{} comandos em lote", commands.len()),
        LayoutChangeReason::ResizeSplitWithin { split_id, ratio } => format!(
            "divisor {} arrastado ({:.0}% / {:.0}%)",
            split_id.0,
            ratio * 100.0,
            (1.0 - ratio) * 100.0
        ),
        LayoutChangeReason::MoveFloating { window } => format!("janela {} movida", window.0),
        LayoutChangeReason::ResizeFloating { window } => {
            format!("janela {} redimensionada", window.0)
        }
        LayoutChangeReason::CloseFloating { window, .. } => {
            format!("janela {} fechada", window.0)
        }
        LayoutChangeReason::Replace => "layout substituído".into(),
        LayoutChangeReason::Undo(inner) => format!("desfeito ({})", reason_text(inner)),
        LayoutChangeReason::Redo(inner) => format!("refeito ({})", reason_text(inner)),
    }
}

fn reason_text_en(reason: &LayoutChangeReason) -> String {
    match reason {
        LayoutChangeReason::Command(command) => match command {
            DockCommand::SelectTab { panel } => format!("tab {} selected", panel.as_str()),
            DockCommand::ReorderTab { .. } => "tabs reordered".into(),
            DockCommand::ClosePanel { panel } => format!("panel {} closed", panel.as_str()),
            DockCommand::DockPanel { source_panel, .. } => {
                format!("panel {} docked", source_panel.as_str())
            }
            DockCommand::ResizeSplit { split_id, .. } => {
                format!("divider {} resized", split_id.0)
            }
            DockCommand::FloatPanel { panel, .. } => {
                format!("panel {} became a floating window", panel.as_str())
            }
        },
        LayoutChangeReason::Batch(commands) => format!("{} commands in a batch", commands.len()),
        LayoutChangeReason::ResizeSplitWithin { split_id, ratio } => format!(
            "divider {} dragged ({:.0}% / {:.0}%)",
            split_id.0,
            ratio * 100.0,
            (1.0 - ratio) * 100.0
        ),
        LayoutChangeReason::MoveFloating { window } => format!("window {} moved", window.0),
        LayoutChangeReason::ResizeFloating { window } => {
            format!("window {} resized", window.0)
        }
        LayoutChangeReason::CloseFloating { window, .. } => {
            format!("window {} closed", window.0)
        }
        LayoutChangeReason::Replace => "layout replaced".into(),
        LayoutChangeReason::Undo(inner) => format!("undone ({})", reason_text(inner)),
        LayoutChangeReason::Redo(inner) => format!("redone ({})", reason_text(inner)),
    }
}

pub const PAGE: Page = Page::new("docking", build_docking_demo, GallerySection::Components,"Containment","Docking","Draggable, resizable tabs and panels, with the workspace saved on every platform.","let persistence = DockPersistenceController::new(\n    KeyValueWorkspaceStorage::for_app(platform::shared(), \"MyApp\", \"workspace.json\")?\n);\nlet mut workspace = DockWorkspaceView::new(model, registry);\nworkspace.attach_persistence(persistence.clone())?;");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{find_mut, Frame};
    use iron_engine_ui::docking::FileWorkspaceStorage;

    fn button<'a>(root: &'a dyn Widget, label: &str) -> Option<&'a Md3Button> {
        if let Some(b) = root.as_any().downcast_ref::<Md3Button>() {
            if b.label() == label {
                return Some(b);
            }
        }
        root.children()
            .iter()
            .find_map(|c| button(c.as_ref(), label))
    }

    /// Undo/Redo follow the workspace history and the label shows the reason
    /// for the last change.
    #[test]
    fn undo_redo_buttons_follow_the_layout_history() -> Result<(), String> {
        let storage =
            FileWorkspaceStorage::new(std::env::temp_dir().join("iron-gallery-history-test.json"));
        let mut root = build_docking_demo_with_persistence(DockPersistenceController::new(storage));
        let mut f = Frame::default();
        f.draw(&mut root);
        let disabled =
            |root: &dyn Widget, label: &str| button(root, label).map(|b| b.is_disabled());
        assert_eq!(disabled(root.as_ref(), "Undo"), Some(true));
        assert_eq!(disabled(root.as_ref(), "Redo"), Some(true));
        assert!(f.text.iter().any(|t| t.text.contains("Last change: none")));

        let view = find_mut::<DockWorkspaceView>(root.as_mut()).ok_or("workspace")?;
        let group = view
            .model
            .find_panel_group(&PanelId::new("editor_tab"))
            .map(|g| g.id);
        view.model
            .apply(DockCommand::DockPanel {
                source_panel: PanelId::new("output_tab"),
                target_group: group,
                zone: DockZone::CenterTab,
            })
            .map_err(|e| format!("{e:?}"))?;
        view.rebuild_widget_tree();
        root.tick(0.0);
        f.draw(&mut root);
        assert_eq!(disabled(root.as_ref(), "Undo"), Some(false));
        assert!(f
            .text
            .iter()
            .any(|t| t.text.contains("Last change: layout replaced")));

        let view = find_mut::<DockWorkspaceView>(root.as_mut()).ok_or("workspace")?;
        assert!(view.undo_layout());
        f.draw(&mut root);
        assert_eq!(disabled(root.as_ref(), "Undo"), Some(true));
        assert_eq!(disabled(root.as_ref(), "Redo"), Some(false));
        assert!(f.text.iter().any(|t| t.text.contains("undone")));
        Ok(())
    }
}
