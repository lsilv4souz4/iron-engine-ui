//! Completion tests for docking snapshots and tab groups.
use iron_engine_core::docking::{DockNode, TabGroupModel, WorkspaceSnapshot};
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
#[cfg(feature = "native-accessibility")]
use iron_engine_ui::core::native_accessibility::AccessKitExt;
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        accessibility::AccessibilityTree,
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    js::events::{DomEvent, DomEventKind},
    layout::{engine::LayoutFailure, LayoutEngine},
    prelude::*,
};
use std::{cell::Cell, rc::Rc};
fn model(ids: &[&str]) -> WorkspaceModel {
    let mut model = WorkspaceModel::new();
    if let Some(first) = ids.first() {
        let mut tabs = TabGroupModel::new(model.next_id(), PanelId::new(*first));
        tabs.tabs
            .extend(ids.iter().skip(1).map(|id| PanelId::new(*id)));
        model.root = Some(DockNode::Tabs(tabs));
    }
    model
}
#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
}
impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>, width: f32, height: f32) {
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(width, height),
            &ThemeManager::default(),
            width,
            height,
            &mut RenderOutput::new(
                &mut self.p,
                &mut self.text,
                &mut self.op,
                &mut self.ot,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
    }
    fn key(
        &self,
        root: &mut Box<dyn Widget>,
        manager: &mut InteractionManager,
        key_code: u32,
        ctrl: bool,
    ) {
        manager.dispatch_keyboard_event(
            &DomEvent::new(DomEventKind::KeyDown {
                key_code,
                ctrl,
                shift: false,
                alt: false,
            }),
            root,
            &self.hits,
            &self.boxes,
        );
    }
}
#[test]
fn factory_restore_stages_before_commit_preserves_live_identity_and_uses_state(
) -> Result<(), String> {
    let mut registry = PanelRegistry::new();
    let live = Md3Text::new("Live");
    let id = live.id();
    registry.register(
        PanelMetadata::new(PanelId::new("live"), "Live"),
        Box::new(live),
    );
    registry.register_stateful_factory("doc:", |id, state| {
        Ok((
            PanelMetadata::new(id.clone(), "Restored"),
            Box::new(Md3Text::new(state.unwrap_or("missing"))),
        ))
    });
    let mut ws = DockWorkspaceView::new(model(&["live"]), registry);
    ws.set_recreate_missing_on_restore(true);
    let mut snapshot = WorkspaceSnapshot::new(model(&["live", "doc:1"]));
    snapshot
        .panel_states
        .insert("doc:1".into(), "Recovered text".into());
    ws.restore_snapshot(snapshot).map_err(|e| e.to_string())?;
    ws.harvest_live_widgets();
    assert_eq!(
        ws.registry.get(&PanelId::new("live")).map(Widget::id),
        Some(id)
    );
    assert_eq!(
        ws.registry.get_state(&PanelId::new("doc:1")),
        Some("Recovered text")
    );
    ws.rebuild_widget_tree();
    let before = ws.model.clone();
    assert!(ws
        .restore_layout_with_factories(model(&["live", "doc:1", "doc:2", "unknown"]))
        .is_err());
    assert_eq!(ws.model, before);
    assert!(ws.registry.get_meta(&PanelId::new("doc:2")).is_none());
    Ok(())
}
#[test]
fn restore_never_recreates_a_borrowed_panel_and_prefix_resolution_is_deterministic(
) -> Result<(), String> {
    let mut registry = PanelRegistry::new();
    registry.register_factory("doc", |id| {
        (
            PanelMetadata::new(id.clone(), "Broad"),
            Box::new(Md3Text::new("Broad")),
        )
    });
    registry.register_factory("doc:project", |id| {
        (
            PanelMetadata::new(id.clone(), "Specific"),
            Box::new(Md3Text::new("Specific")),
        )
    });
    let id = PanelId::new("doc:project:1");
    assert_eq!(
        registry
            .create_missing_panel(&id)
            .map_err(|e| e.to_string())?
            .0
            .title,
        "Specific"
    );
    registry.register(
        PanelMetadata::new(id.clone(), "Borrowed"),
        Box::new(Md3Text::new("Live")),
    );
    let borrowed_id = registry.get(&id).map(Widget::id);
    let borrowed = registry.pop_widget(&id).ok_or("widget")?;
    let mut ws = DockWorkspaceView::new(WorkspaceModel::new(), registry);
    assert!(ws
        .restore_layout_with_factories(model(&[id.as_str()]))
        .is_err());
    assert!(ws.model.all_panels().is_empty());
    assert_eq!(Some(borrowed.id()), borrowed_id);
    Ok(())
}
#[test]
fn mismatched_factory_identity_and_failed_snapshot_roll_back_state() {
    let mut registry = PanelRegistry::new();
    registry.register_stateful_factory("doc", |_, _| {
        Ok((
            PanelMetadata::new(PanelId::new("wrong"), "Wrong"),
            Box::new(Md3Text::new("Wrong")),
        ))
    });
    let mut ws = DockWorkspaceView::new(WorkspaceModel::new(), registry);
    ws.set_recreate_missing_on_restore(true);
    let mut snapshot = WorkspaceSnapshot::new(model(&["doc:1"]));
    snapshot
        .panel_states
        .insert("doc:1".into(), "Must roll back".into());
    assert!(ws.restore_snapshot(snapshot).is_err());
    assert!(ws.registry.states().is_empty());
    assert!(ws.registry.get_meta(&PanelId::new("doc:1")).is_none());
}
#[derive(Debug)]
struct Oscillating {
    id: WidgetId,
    paints: Rc<Cell<usize>>,
}
impl Widget for Oscillating {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        e.create_flex_node(&FlexDivStyle::col(), c)
            .unwrap_or_else(|_| e.fallback_leaf_node())
    }
    fn prepare_layout(&mut self, _: &LayoutBoxes) -> bool {
        true
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.paints.set(self.paints.get() + 1);
    }
}
#[test]
fn mdi_failure_is_isolated_and_reported_by_outer_layout() {
    let paints = Rc::new(Cell::new(0));
    let win =
        Md3InternalWindow::new("Unstable", 20.0, 20.0, 320.0, 280.0).with_child(Oscillating {
            id: WidgetId::next(),
            paints: paints.clone(),
        });
    let id = win.id();
    let mut root: Box<dyn Widget> = Box::new(
        DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
            .with_floating_window(win),
    );
    let mut f = Frame::default();
    f.draw(&mut root, 800.0, 600.0);
    assert!(f.engine.stabilization.converged);
    assert_eq!(paints.get(), 0);
    assert!(f.engine.embedded.iter().any(|(owner, status)| *owner == id
        && status.failure == Some(LayoutFailure::PassLimit)
        && status.solves == 16));
}
#[test]
fn long_menu_reveals_end_and_scroll_selection_uses_painted_coordinates() {
    let mut menu = Md3ContextMenu::new(
        (0..80)
            .map(|i| Md3MenuItem::new(i.to_string(), format!("Item {i}")))
            .collect(),
    );
    menu.set_max_height(Some(160.0));
    menu.show(10.0, 10.0);
    menu.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: 35,
            ctrl: false,
            alt: false,
            shift: false,
        }),
        menu.bounds(),
    );
    assert_eq!(menu.hovered_index(), Some(79));
    assert!(menu.scroll_offset() > 0.0);
    let r = menu.item_rect(79);
    assert!(!r.intersect(menu.bounds()).is_empty());
    menu.handle_event(
        &DomEvent::click(r.x + 20.0, r.y + r.height * 0.5),
        menu.bounds(),
    );
    assert_eq!(menu.take_selected(), Some("79".into()));
    assert!(!menu.is_open());
}
#[test]
fn menu_wheel_matches_scroll_view_direction_and_clamps() {
    let mut menu = Md3ContextMenu::new(
        (0..20)
            .map(|i| Md3MenuItem::new(i.to_string(), "Item"))
            .collect(),
    );
    menu.set_max_height(Some(160.0));
    menu.show(0.0, 0.0);
    for (delta_y, expected) in [(-72.0, 72.0), (36.0, 36.0), (1000.0, 0.0)] {
        menu.handle_event(
            &DomEvent::new(DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y,
            }),
            menu.bounds(),
        );
        assert_eq!(menu.scroll_offset(), expected);
    }
    menu.handle_event(
        &DomEvent::new(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -10000.0,
        }),
        menu.bounds(),
    );
    assert_eq!(menu.scroll_offset(), menu.max_scroll());
}
#[test]
fn removing_borrowed_panel_is_atomic_and_owned_removal_cleans_state() -> Result<(), String> {
    let mut registry = PanelRegistry::new();
    let id = PanelId::new("document");
    registry.register(
        PanelMetadata::new(id.clone(), "Document"),
        Box::new(Md3Text::new("Live")),
    );
    registry.set_state(id.clone(), "saved");
    let widget = registry.pop_widget(&id).ok_or("borrowed widget")?;
    assert!(registry.remove(&id).is_none());
    assert!(registry.get_meta(&id).is_some());
    assert_eq!(registry.get_state(&id), Some("saved"));
    registry.register(PanelMetadata::new(id.clone(), "Document"), widget);
    assert!(registry.remove(&id).is_some());
    assert!(registry.get_meta(&id).is_none());
    assert_eq!(registry.get_state(&id), None);
    Ok(())
}
#[test]
fn pickers_fit_allocated_width_and_keyboard_crosses_leap_day_once_per_action() {
    for width in [224.0, 320.0, 480.0, 640.0] {
        for picker in [
            Box::new(Md3DatePicker::new(2024, 2)) as Box<dyn Widget>,
            Box::new(Md3TimePicker::new(10, 30, false)),
        ] {
            let id = picker.id();
            let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child_box(picker));
            let mut f = Frame::default();
            f.draw(&mut root, width, 700.0);
            let r = f.boxes[&id];
            assert!(r.width <= width);
            assert!(r.height >= 280.0);
        }
    }
    let calls = Rc::new(Cell::new(0));
    let call = calls.clone();
    let mut date =
        Md3DatePicker::new(2024, 2).with_on_date_selected(move |_| call.set(call.get() + 1));
    date.selected_date = Some(md3_design::motion::CalendarDate::new(2024, 2, 28));
    let right = DomEvent::new(DomEventKind::KeyDown {
        key_code: 39,
        ctrl: false,
        alt: false,
        shift: false,
    });
    date.handle_event(&right, LayoutRect::new(0.0, 0.0, 224.0, 320.0));
    // APG: arrows move the focused date only; Enter selects it.
    assert_eq!(
        date.focused_date(),
        md3_design::motion::CalendarDate::new(2024, 2, 29)
    );
    date.handle_event(&right, LayoutRect::default());
    assert_eq!(date.month, 3);
    assert_eq!(calls.get(), 0);
    let enter = DomEvent::new(DomEventKind::KeyDown {
        key_code: 13,
        ctrl: false,
        alt: false,
        shift: false,
    });
    date.handle_event(&enter, LayoutRect::default());
    assert_eq!(
        date.selected_date,
        Some(md3_design::motion::CalendarDate::new(2024, 3, 1))
    );
    assert_eq!(calls.get(), 1);
    // An out-of-range start is held to the year range (1900–2100 by default).
    let far = Md3DatePicker::new(i32::MAX, 0);
    assert_eq!((far.year, far.month), (2100, 12));
    assert_eq!(far.get_month_grid().month, 12);
}
#[test]
fn focus_pause_restores_only_the_same_eligible_widget_and_ring_respects_occlusion() {
    let button = Md3Button::new("Action", ButtonVariant::Filled);
    let id = button.id();
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(button));
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root, 800.0, 600.0);
    f.key(&mut root, &mut m, 9, false);
    assert_eq!(m.focused_widget, Some(id));
    m.pause_input(&mut root, &f.boxes);
    m.pause_input(&mut root, &f.boxes);
    assert_eq!(m.focused_widget, None);
    assert!(m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes));
    assert_eq!(m.focused_widget, Some(id));
    let r = f.boxes[&id];
    let cover = LayoutRect::new(r.x + r.width * 0.5, r.y, r.width * 0.5, r.height);
    f.hits.push(WidgetHitBox {
        geometry: None,
        id: WidgetId::next(),
        rect: cover,
        clip: cover,
        z_layer: 2000,
        is_focusable: false,
    });
    let mut paint = Vec::new();
    m.paint_focus_indicator(
        root.as_ref(),
        &f.hits,
        &f.boxes,
        &ThemeManager::default(),
        &mut paint,
    );
    assert!(!paint.is_empty());
    assert!(paint.iter().all(|p| LayoutRect::new(
        p.clip_bounds[0],
        p.clip_bounds[1],
        p.clip_bounds[2],
        p.clip_bounds[3]
    )
    .intersect(cover)
    .is_empty()));
}
#[test]
fn semantic_children_attach_to_existing_ancestor_and_runtime_focus_is_unique() {
    let field = Md3TextField::new("Field");
    let id = field.id();
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::col().with_child(FlexContainer::row().with_child(field)));
    let mut f = Frame::default();
    f.draw(&mut root, 800.0, 600.0);
    let mut tree = AccessibilityTree::build_from_tree(root.as_ref(), &f.boxes);
    tree.apply_runtime_focus(Some(id));
    assert!(tree
        .children
        .keys()
        .all(|parent| tree.nodes.contains_key(parent)));
    assert_eq!(tree.find_focused().map(|n| n.id), Some(id));
}
#[test]
fn nested_workspace_shortcuts_minimize_restore_and_close_with_veto() -> Result<(), String> {
    let button = Md3Button::new("Keep", ButtonVariant::Filled);
    let protected = PanelId::new("protected");
    let win = Md3InternalWindow::new("Protected", 10.0, 10.0, 320.0, 280.0)
        .with_panel_id(protected.clone())
        .with_child(button);
    let mut workspace = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
        .with_floating_window(win);
    workspace
        .registry
        .get_meta_mut(&protected)
        .ok_or("registered")?
        .closable = false;
    let mut root: Box<dyn Widget> = Box::new(StateObserver::new(workspace, |_| {}));
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root, 800.0, 600.0);
    // The workspace is inside a StateObserver; a direct downcast does not
    // cross wrappers, so the docking point is looked up in the tree.
    fn mounted_workspace(
        root: &dyn Widget,
    ) -> Result<&iron_engine_ui::docking::DockWorkspaceView, String> {
        iron_engine_ui::docking::find_docking_host(root)
            .and_then(|host| host.workspace())
            .ok_or_else(|| "workspace".to_string())
    }
    f.key(&mut root, &mut m, 120, true);
    assert!(mounted_workspace(root.as_ref())?.floating_windows[0].is_minimized);
    f.key(&mut root, &mut m, 120, true);
    assert!(!mounted_workspace(root.as_ref())?.floating_windows[0].is_minimized);
    f.key(&mut root, &mut m, 115, true);
    assert_eq!(mounted_workspace(root.as_ref())?.floating_windows.len(), 1);
    Ok(())
}
#[cfg(feature = "native-accessibility")]
#[test]
fn accesskit_bridge_preserves_hierarchy_dpi_redacts_password_and_delivers_actions_once() {
    use accesskit::{Action, ActionRequest, NodeId, TreeId};
    let count = Rc::new(Cell::new(0));
    let clicked = count.clone();
    let button = Md3Button::new("Accessible action", ButtonVariant::Filled)
        .with_on_click(move || clicked.set(clicked.get() + 1));
    let button_id = button.id();
    let mut password = Md3TextField::new("Password");
    password.set_password(true);
    password.set_show_password(true);
    password.set_value("secret-value");
    let password_id = password.id();
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::col().with_child(button).with_child(password));
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 800.0, 600.0);
    let mut tree = AccessibilityTree::build_from_tree(root.as_ref(), &f.boxes);
    tree.apply_runtime_focus(Some(button_id));
    assert_ne!(
        tree.nodes[&password_id].value.as_deref(),
        Some("secret-value")
    );
    let converted = tree.to_accesskit(1.5);
    assert!(converted.is_some());
    if let Some(update) = converted {
        assert_eq!(update.focus, NodeId(button_id.0));
        assert!(update
            .nodes
            .iter()
            .any(|(id, node)| *id == NodeId(button_id.0) && node.supports_action(Action::Click)));
        assert!(update
            .nodes
            .iter()
            .filter_map(|(_, n)| n.value())
            .all(|value| !value.contains("secret-value")));
    }
    let request = ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: NodeId(button_id.0),
        data: None,
    };
    assert!(iron_engine_ui::core::native_accessibility::dispatch_action(
        &request,
        &mut root,
        &mut manager,
        &f.hits,
        &f.boxes
    ));
    assert_eq!(count.get(), 1);
    assert!(
        !iron_engine_ui::core::native_accessibility::dispatch_action(
            &ActionRequest {
                target_node: NodeId(u64::MAX),
                ..request
            },
            &mut root,
            &mut manager,
            &f.hits,
            &f.boxes
        )
    );
}
#[test]
#[cfg(feature = "symbols-outlined")]
fn font_fallback_keeps_grapheme_runs_and_rasterizes_the_same_face_in_another_atlas(
) -> Result<(), String> {
    use iron_engine_ui::text::GlyphAtlas;
    use std::sync::Arc;
    let mut shaper = GlyphAtlas::new(1024);
    let (latin, index) = shaper.primary_font_bytes();
    let symbols: Arc<[u8]> = md3_icons::MaterialSymbolStyle::Outlined.font_data().into();
    shaper
        .set_primary_font(symbols, 0)
        .map_err(|e| e.to_string())?;
    shaper
        .add_fallback_font(latin, index)
        .map_err(|e| e.to_string())?;
    let glyphs = shaper.shape_text("café e\u{301}", 18);
    assert!(!glyphs.is_empty());
    assert!(glyphs.iter().all(|g| g.glyph_id != 0));
    assert!(shaper.fallback_font_count() > 0);
    assert!(glyphs
        .iter()
        .all(|g| g.cluster < "café e\u{301}".len() as u32));
    let mut renderer = GlyphAtlas::new(1024);
    for glyph in &glyphs {
        assert!(renderer.get_or_rasterize_shaped(glyph, 18).is_some());
    }
    assert!(renderer.pixels.iter().any(|p| *p != 0));
    assert!(shaper.set_primary_font(Arc::from([1u8, 2, 3]), 0).is_err());
    Ok(())
}
#[cfg(feature = "native-accessibility")]
#[test]
fn accessible_menu_items_in_mdi_reveal_activate_once_and_reject_stale_actions() -> Result<(), String>
{
    use accesskit::{Action, ActionRequest, NodeId, TreeId};
    use iron_engine_ui::core::native_accessibility::dispatch_action;
    let calls = Rc::new(Cell::new(0));
    let clicked = calls.clone();
    let mut items: Vec<_> = (0..80)
        .map(|i| Md3MenuItem::new(i.to_string(), format!("Action {i}")))
        .collect();
    items[1].is_disabled = true;
    let menu = Md3MenuButton::new("Actions", items).with_on_selected(move |id| {
        assert_eq!(id, "79");
        clicked.set(clicked.get() + 1);
    });
    let owner = menu.id();
    let mut root: Box<dyn Widget> = Box::new(
        DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new()).with_floating_window(
            Md3InternalWindow::new("MDI", 10.0, 10.0, 400.0, 320.0)
                .with_child(StateObserver::new(menu, |_| {})),
        ),
    );
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root, 800.0, 600.0);
    let r = frame.boxes[&owner];
    root.dispatch_event_to_target(owner, &DomEvent::click(r.x + 10.0, r.y + 10.0), r);
    frame.draw(&mut root, 800.0, 600.0);
    let tree = AccessibilityTree::build_from_tree(root.as_ref(), &frame.boxes);
    let last = tree
        .nodes
        .values()
        .find(|n| n.label.as_deref() == Some("Action 79"))
        .ok_or("semantic item")?
        .id;
    let disabled = tree
        .nodes
        .values()
        .find(|n| n.label.as_deref() == Some("Action 1"))
        .ok_or("disabled item")?
        .id;
    assert!(tree.nodes[&last].bounds.is_empty());
    let request = |id: WidgetId, action| ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: NodeId(id.0),
        data: None,
    };
    assert!(!dispatch_action(
        &request(disabled, Action::Click),
        &mut root,
        &mut manager,
        &frame.hits,
        &frame.boxes
    ));
    assert!(dispatch_action(
        &request(last, Action::Focus),
        &mut root,
        &mut manager,
        &frame.hits,
        &frame.boxes
    ));
    frame.draw(&mut root, 800.0, 600.0);
    let tree = AccessibilityTree::build_from_tree(root.as_ref(), &frame.boxes);
    assert!(!tree.nodes[&last].bounds.is_empty());
    assert_eq!(tree.nodes[&owner].active_descendant, Some(last));
    assert_eq!(tree.virtual_owners[&last], owner);
    assert!(dispatch_action(
        &request(last, Action::Click),
        &mut root,
        &mut manager,
        &frame.hits,
        &frame.boxes
    ));
    assert_eq!(calls.get(), 1);
    assert!(!dispatch_action(
        &request(last, Action::Click),
        &mut root,
        &mut manager,
        &frame.hits,
        &frame.boxes
    ));
    assert_eq!(calls.get(), 1);
    Ok(())
}
#[test]
fn modal_contains_tab_blocks_background_and_restores_valid_opener_after_escape() {
    let state = ModalController::new();
    let open = state.clone();
    let opener = Md3Button::new("Open", ButtonVariant::Filled).with_on_click(move || open.open());
    let opener_id = opener.id();
    let field = Md3TextField::new("Modal field");
    let field_id = field.id();
    let action = Md3Button::new("Accept", ButtonVariant::Filled);
    let action_id = action.id();
    let mut root: Box<dyn Widget> = Box::new(
        Md3Modal::new(
            FlexContainer::col().with_child(opener),
            FlexContainer::col().with_child(field).with_child(action),
            state.clone(),
        )
        .with_size(400.0, 240.0)
        .with_close_button(false),
    );
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 800.0, 600.0);
    f.key(&mut root, &mut manager, 9, false);
    assert_eq!(manager.focused_widget, Some(opener_id));
    f.key(&mut root, &mut manager, 13, false);
    assert!(state.is_open());
    f.draw(&mut root, 800.0, 600.0);
    manager.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(manager.focused_widget, Some(field_id));
    f.key(&mut root, &mut manager, 9, false);
    assert_eq!(manager.focused_widget, Some(action_id));
    f.key(&mut root, &mut manager, 9, false);
    assert_eq!(manager.focused_widget, Some(field_id));
    assert!(!AccessibilityTree::build_from_tree(root.as_ref(), &f.boxes)
        .nodes
        .contains_key(&opener_id));
    f.key(&mut root, &mut manager, 27, false);
    assert!(!state.is_open());
    f.draw(&mut root, 800.0, 600.0);
    manager.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(manager.focused_widget, Some(opener_id));
    assert!(f.ot.iter().all(|t| t.text != "Modal field"));
}
#[test]
fn native_transfer_to_explicit_workspace_preserves_widget_and_releases_original_reservation(
) -> Result<(), String> {
    let id = PanelId::new("transfer");
    let content = Md3Text::new("Live transfer");
    let widget_id = content.id();
    let mut registry = PanelRegistry::new();
    registry.register(PanelMetadata::new(id.clone(), "Live"), Box::new(content));
    registry.set_state(id.clone(), "opaque");
    let mut source = DockWorkspaceView::new(model(&["transfer"]), registry);
    source.pending_undock_to_native =
        Some((id.clone(), "Live".into(), LogicalPoint::new(0.0, 0.0)));
    let transfer = source.take_pending_native_transfer().ok_or("transfer")?;
    let destination = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    let destination_id = destination.id();
    let mut root = FlexContainer::col()
        .with_child(source)
        .with_child(destination);
    transfer
        .dock_at(
            &mut root,
            destination_id,
            None,
            iron_engine_core::docking::DockZone::CenterTab,
        )
        .map_err(|_| "dock rejected")?;
    assert!(root.children()[0]
        .downcast_ref::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("source")?
        .registry
        .get_meta(&id)
        .is_none());
    let target = root.children_mut()[1]
        .downcast_mut::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("target")?;
    target.harvest_live_widgets();
    assert_eq!(target.registry.get(&id).map(Widget::id), Some(widget_id));
    assert_eq!(target.registry.get_state(&id), Some("opaque"));
    Ok(())
}
#[test]
fn tab_reveals_offscreen_control_without_losing_typing_before_next_paint() {
    let mut content = FlexContainer::col();
    let mut ids = Vec::new();
    for i in 0..4 {
        let button = Md3Button::new(format!("Button {i}"), ButtonVariant::Filled);
        ids.push(button.id());
        content.add_child(button);
    }
    let field = Md3TextField::new("Below fold");
    let field_id = field.id();
    content.add_child(field);
    let mut scroll = Md3ScrollView::new(content);
    scroll.style.height = CssValue::Dp(100.0);
    let mut root: Box<dyn Widget> = Box::new(scroll);
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 800.0, 400.0);
    // Start with the last fully visible control.
    manager.set_keyboard_focus(Some(ids[1]), &mut root, &f.boxes);
    for id in [ids[2], ids[3], field_id] {
        f.key(&mut root, &mut manager, 9, false);
        assert_eq!(manager.focused_widget, Some(id));
        if id == field_id {
            manager.dispatch_keyboard_event(
                &DomEvent::new(DomEventKind::TextInput("Typed before paint".into())),
                &mut root,
                &f.hits,
                &f.boxes,
            );
        }
        f.draw(&mut root, 800.0, 400.0);
        manager.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
        assert_eq!(manager.focused_widget, Some(id));
        assert!(InteractionManager::focus_order(&f.hits).contains(&id));
    }
    assert!(f.text.iter().any(|t| t.text == "Typed before paint"));
}
#[test]
fn native_workspace_lookup_reaches_modal_and_floating_mdi_without_changing_identity(
) -> Result<(), String> {
    for open in [false, true] {
        let id = PanelId::new("embedded-transfer");
        let widget = Md3Text::new("Persistent payload");
        let widget_id = widget.id();
        let mut registry = PanelRegistry::new();
        registry.register(PanelMetadata::new(id.clone(), "Embedded"), Box::new(widget));
        registry.set_state(id.clone(), "opaque nested state");
        let mut source = DockWorkspaceView::new(model(&["embedded-transfer"]), registry);
        let source_id = source.id();
        source.pending_undock_to_native =
            Some((id.clone(), "Embedded".into(), LogicalPoint::default()));
        let transfer = source.take_pending_native_transfer().ok_or("transfer")?;
        let destination = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
        let destination_id = destination.id();
        let state = ModalController::new();
        if open {
            state.open();
        }
        let modal = Md3Modal::new(
            Md3Text::new("Base"),
            StateObserver::new(source, |_| {}),
            state,
        );
        let mut root = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
            .with_floating_window(
                Md3InternalWindow::new("Nested destination", 0.0, 0.0, 500.0, 400.0)
                    .with_child(StateObserver::new(destination, |_| {})),
            )
            .with_floating_window(
                Md3InternalWindow::new("Modal owner", 20.0, 20.0, 500.0, 400.0).with_child(modal),
            );
        assert!(iron_engine_ui::docking::find_workspace_mut(&mut root, WidgetId::next()).is_none());
        let failed = transfer
            .dock_at(
                &mut root,
                WidgetId::next(),
                None,
                iron_engine_core::docking::DockZone::CenterTab,
            )
            .err()
            .ok_or("invalid target must preserve payload")?;
        assert_eq!(failed.widget.id(), widget_id);
        failed
            .dock_at(
                &mut root,
                destination_id,
                None,
                iron_engine_core::docking::DockZone::CenterTab,
            )
            .map_err(|_| "nested transfer rejected")?;
        assert!(
            iron_engine_ui::docking::find_workspace_mut(&mut root, source_id)
                .ok_or("source")?
                .registry
                .get_meta(&id)
                .is_none()
        );
        let destination = iron_engine_ui::docking::find_workspace_mut(&mut root, destination_id)
            .ok_or("destination")?;
        destination.harvest_live_widgets();
        assert_eq!(
            destination.registry.get(&id).map(Widget::id),
            Some(widget_id)
        );
        assert_eq!(
            destination.registry.get_state(&id),
            Some("opaque nested state")
        );
    }
    Ok(())
}
#[test]
fn nested_scroll_reveal_converges_in_one_host_call_without_intermediate_paint() {
    let mut content = FlexContainer::col();
    let mut ids = Vec::new();
    for i in 0..6 {
        let button = Md3Button::new(format!("Nested {i}"), ButtonVariant::Filled);
        ids.push(button.id());
        content.add_child(button);
    }
    let mut inner = Md3ScrollView::new(content);
    inner.style.height = CssValue::Dp(120.0);
    inner.style.flex_shrink = 0.0;
    let mut outer = Md3ScrollView::new(inner);
    outer.style.height = CssValue::Dp(100.0);
    let mut root: Box<dyn Widget> = Box::new(outer);
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 800.0, 400.0);
    manager.set_keyboard_focus(Some(ids[0]), &mut root, &f.boxes);
    for id in ids.iter().skip(1) {
        f.key(&mut root, &mut manager, 9, false);
        assert_eq!(manager.focused_widget, Some(*id));
        f.draw(&mut root, 800.0, 400.0);
        manager.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
        assert!(f.engine.stabilization.converged);
        assert_eq!(manager.focused_widget, Some(*id));
        let r = f.boxes[id];
        assert!(r.y >= -0.01 && r.y + r.height <= 100.01);
    }
}

/// Keyboard event for the tab bar; `shift` is for Shift+F10.
fn bar_key(key_code: u32, shift: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        ctrl: false,
        shift,
        alt: false,
    })
}

#[test]
fn tab_bar_names_follow_the_layout_locale() {
    // The bar's name, the close button's name and the "modified" note
    // come from the locale of the layout context, not from fixed Portuguese.
    let a = PanelId::new("a");
    let b = PanelId::new("b");
    let mut group = iron_engine_ui::docking::DockTabGroup::new(
        iron_engine_core::docking::NodeIndex(1),
        vec![a.clone(), b.clone()],
    );
    group.set_title(a.clone(), "Alpha");
    group.set_title(b.clone(), "Beta");
    group.set_metadata(
        a.clone(),
        PanelMetadata {
            is_dirty: true,
            ..PanelMetadata::new(a.clone(), "Alpha")
        },
    );
    let r = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    let mut engine = LayoutEngine::default();
    let ctx = CssContext::new(400.0, 300.0).with_locale(iron_engine_core::locale::Locale::EnUs);
    let _ = Widget::layout(&mut group, &mut engine, &ctx);
    assert_eq!(
        group.accessibility_node(r).and_then(|n| n.label).as_deref(),
        Some("Tabs: Alpha")
    );
    let nodes = group.virtual_accessibility_nodes(r);
    let labels: Vec<Option<String>> = nodes.iter().map(|n| n.label.clone()).collect();
    assert!(
        labels.iter().any(|l| l.as_deref() == Some("Close Alpha")),
        "labels: {labels:?}"
    );
    assert!(
        nodes
            .iter()
            .any(|n| n.description.as_deref() == Some("Modified")),
        "the dirty tab is described in English"
    );
}

#[test]
fn tab_context_menu_follows_the_layout_locale() {
    // The tab's context menu uses the locale of the layout context.
    let mut group = iron_engine_ui::docking::DockTabGroup::new(
        iron_engine_core::docking::NodeIndex(1),
        vec![PanelId::new("a"), PanelId::new("b")],
    );
    let r = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    let mut engine = LayoutEngine::default();
    let ctx = CssContext::new(400.0, 300.0).with_locale(iron_engine_core::locale::Locale::EnUs);
    let _ = Widget::layout(&mut group, &mut engine, &ctx);
    group.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    group.handle_event(&bar_key(121, true), r); // Shift+F10 opens the menu
    let items: Vec<String> = group
        .context_menu
        .as_ref()
        .map(|(_, menu)| menu.items().iter().map(|i| i.label.clone()).collect())
        .unwrap_or_default();
    assert_eq!(
        items,
        [
            "Close Tab",
            "Close Others",
            "Close to the Right",
            "Move Panel"
        ]
    );
}

#[test]
fn enter_and_space_activate_the_focused_tab() {
    // Enter and Space on the focused tab select (activate) it, as the
    // standard tab pattern does, instead of being consumed with no effect.
    let a = PanelId::new("a");
    let mut group = iron_engine_ui::docking::DockTabGroup::new(
        iron_engine_core::docking::NodeIndex(1),
        vec![a.clone(), PanelId::new("b")],
    );
    let r = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    group.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    assert_eq!(group.pending_action, None);
    group.handle_event(&bar_key(13, false), r); // Enter
    assert_eq!(
        group.pending_action,
        Some(iron_engine_ui::docking::TabAction::Select(a.clone()))
    );
    group.pending_action = None;
    group.handle_event(&bar_key(32, false), r); // Space
    assert_eq!(
        group.pending_action,
        Some(iron_engine_ui::docking::TabAction::Select(a))
    );
}

/// The 18 dp close glyph gets a 24 dp target with a pointer, and in a
/// touch window the bar and the close button take 48 dp; the glyph keeps
/// its size.
#[test]
fn close_buttons_get_a_pointer_and_a_touch_target() -> Result<(), &'static str> {
    use iron_engine_ui::core::accessibility::AccessibilityRole;
    let close_side = |width: f32| {
        let a = PanelId::new("a");
        let mut group = iron_engine_ui::docking::DockTabGroup::new(
            iron_engine_core::docking::NodeIndex(1),
            vec![a.clone(), PanelId::new("b")],
        );
        group.set_title(a, "Alpha");
        let mut engine = LayoutEngine::default();
        let ctx = CssContext::new(width, 300.0);
        let _ = Widget::layout(&mut group, &mut engine, &ctx);
        let r = LayoutRect::new(0.0, 0.0, width, 300.0);
        let close = group
            .virtual_accessibility_nodes(r)
            .into_iter()
            .find(|n| n.role == AccessibilityRole::Button)
            .map(|n| n.bounds);
        (group.tab_bar_height(), close)
    };
    let (bar, close) = close_side(1200.0);
    let close = close.ok_or("a close button")?;
    assert!(
        close.width >= 24.0 && close.height >= 24.0,
        "pointer {close:?}"
    );
    assert!(bar < 48.0, "the pointer bar keeps its height");
    let (bar, close) = close_side(400.0);
    let close = close.ok_or("a close button")?;
    assert!(bar >= 48.0, "touch bar {bar}");
    assert!(
        close.width >= 48.0 && close.height >= 48.0,
        "touch {close:?}"
    );
    Ok(())
}

/// The tabs are the items the arrow keys of the bar move through, so they
/// are focusable to assistive technology and get a finger's area; the close
/// button inside a tab is not a stop of its own (Delete closes the tab).
#[test]
fn the_tabs_of_the_bar_are_focusable_items() {
    use iron_engine_ui::core::accessibility::AccessibilityRole;
    let group = iron_engine_ui::docking::DockTabGroup::new(
        iron_engine_core::docking::NodeIndex(1),
        vec![PanelId::new("a"), PanelId::new("b")],
    );
    let nodes = group.virtual_accessibility_nodes(LayoutRect::new(0.0, 0.0, 400.0, 300.0));
    assert_eq!(nodes.len(), 4);
    for node in nodes {
        assert_eq!(node.is_focusable, node.role == AccessibilityRole::Tab);
    }
}
