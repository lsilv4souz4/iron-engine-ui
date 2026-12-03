//! The `Widget` trait does not know docking; the docking layer finds its
//! points through generic introspection (`as_any` + children visitor).
use iron_engine_core::docking::{PanelId, WorkspaceModel};
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    docking::{
        find_docking_host, find_docking_host_mut, find_workspace, find_workspace_mut,
        host::{active_tab_drag, native_docking_blocked, take_pending_native_transfer},
        DockWorkspaceView, NativePanelFrame, PanelRegistry,
    },
    layout::LayoutEngine,
    prelude::*,
};

#[derive(Debug)]
struct Popup {
    id: WidgetId,
    open: bool,
}
impl Widget for Popup {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        e.create_flex_node(&FlexDivStyle::default(), c)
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
    fn has_open_popup(&self) -> bool {
        self.open
    }
}

#[test]
fn downcast_and_visitors_are_generic() {
    let surface = Md3Surface::default();
    let surface_id = surface.id();
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(surface));
    assert!(root.is::<FlexContainer>());
    assert!(root.downcast_ref::<DockWorkspaceView>().is_none());
    assert!(root.downcast_mut::<FlexContainer>().is_some());
    let mut seen = Vec::new();
    root.visit_children(&mut |child| seen.push(child.id()));
    assert_eq!(seen, vec![surface_id]);
    let mut seen_mut = Vec::new();
    root.visit_children_mut(&mut |child| seen_mut.push(child.id()));
    assert_eq!(seen_mut, vec![surface_id]);
    assert!(find_docking_host(root.as_ref()).is_none());
}

#[test]
fn observer_is_transparent_to_docking_lookup() -> Result<(), String> {
    let workspace = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    let id = workspace.id();
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(Md3Surface::default())
            .with_child(StateObserver::new(workspace, |_| {})),
    );
    // A direct downcast does not cross wrappers; searching the tree does.
    assert!(root.children()[1]
        .downcast_ref::<DockWorkspaceView>()
        .is_none());
    assert_eq!(find_workspace(root.as_ref(), id).map(Widget::id), Some(id));
    assert!(find_workspace_mut(root.as_mut(), id).is_some());
    assert!(find_workspace_mut(root.as_mut(), WidgetId::next()).is_none());
    let host = find_docking_host_mut(root.as_mut()).ok_or("host")?;
    assert_eq!(host.workspace().map(Widget::id), Some(id));
    assert!(active_tab_drag(root.as_ref()).is_none());
    assert!(take_pending_native_transfer(root.as_mut()).is_none());
    Ok(())
}

#[test]
fn observer_wrapped_native_frame_exposes_panel_content() -> Result<(), String> {
    // StateObserver did not forward take/replace_native_panel_content.
    let content = Md3Surface::default();
    let content_id = content.id();
    let frame = NativePanelFrame::new("Document", Box::new(content));
    let mut root: Box<dyn Widget> = Box::new(StateObserver::new(frame, |_| {}));
    let host = find_docking_host_mut(root.as_mut()).ok_or("frame")?;
    assert!(host.workspace().is_none());
    let widget = host.take_native_panel_content().ok_or("payload")?;
    assert_eq!(widget.id(), content_id);
    host.replace_native_panel_content(widget)
        .map_err(|_| "restore")?;
    let again = find_docking_host_mut(root.as_mut())
        .and_then(|host| host.take_native_panel_content())
        .ok_or("payload again")?;
    assert_eq!(again.id(), content_id);
    Ok(())
}

#[test]
fn open_popup_anywhere_blocks_native_docking() {
    let popup = Popup {
        id: WidgetId::next(),
        open: false,
    };
    let mut root: Box<dyn Widget> = Box::new(StateObserver::new(
        FlexContainer::col().with_child(popup),
        |_| {},
    ));
    assert!(!native_docking_blocked(root.as_ref()));
    let mut opened = false;
    root.visit_children_mut(&mut |inner| {
        inner.visit_children_mut(&mut |child| {
            if let Some(popup) = child.downcast_mut::<Popup>() {
                popup.open = true;
                opened = true;
            }
        });
    });
    assert!(opened);
    assert!(native_docking_blocked(root.as_ref()));
}

#[test]
fn redock_helpers_return_the_live_widget_without_a_workspace() {
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::col().with_child(Md3Surface::default()));
    let widget = Box::new(Md3Surface::default());
    let expected = widget.id();
    let result = iron_engine_ui::docking::host::try_redock_native_panel(
        root.as_mut(),
        PanelId::new("p"),
        "P".into(),
        widget,
    );
    assert_eq!(result.err().map(|w| w.id()), Some(expected));
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn core_does_not_depend_on_docking() -> Result<(), String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/core");
    for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let source = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        for needle in ["crate::docking", "iron_docking"] {
            assert!(
                !source.contains(needle),
                "{} references {needle}",
                path.display()
            );
        }
    }
    Ok(())
}
