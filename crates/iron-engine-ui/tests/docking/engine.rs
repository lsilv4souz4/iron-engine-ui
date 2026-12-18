//! # Comprehensive Tests of the Docking UI Engine
//!
//! Validates the integration of PanelRegistry, DockSplitView, DockTabGroup, DockPanelDrag
//! and DockWorkspaceView with the layout engine, ThemeManager and mouse/keyboard interaction.

use iron_engine_core::docking::{DockCommand, DockZone, NodeIndex, PanelId, WorkspaceModel};
use iron_engine_ui::core::coords::LogicalPoint;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::{
    render_widget_tree, EventResponse, RenderOutput, Widget, WidgetId,
};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::docking::{
    DockPanelDrag, DockSplitView, DockTabGroup, DockWorkspaceView, PanelMetadata, PanelRegistry,
};
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_ui::widgets::actions::{ButtonVariant, Md3Button};
use iron_engine_ui::widgets::containers::{CardVariant, Md3Card};

#[test]
fn test_panel_registry_lifecycle() {
    let mut reg = PanelRegistry::new();
    let p_explorer = PanelId::new("explorer");
    let p_editor = PanelId::new("editor");

    let meta_exp = PanelMetadata::new(p_explorer.clone(), "Project Explorer")
        .with_icon("folder")
        .with_closable(false);

    let meta_ed = PanelMetadata::new(p_editor.clone(), "main.rs")
        .with_dirty(true)
        .with_closable(true);

    reg.register(
        meta_exp,
        Box::new(Md3Button::new("Explorer Item", ButtonVariant::Text)),
    );
    reg.register(meta_ed, Box::new(Md3Card::new(CardVariant::Filled)));

    assert_eq!(reg.registered_ids().len(), 2);
    assert!(reg.get(&p_explorer).is_some());
    assert_eq!(
        reg.get_meta(&p_explorer).map(|m| m.title.as_str()),
        Some("Project Explorer")
    );
    assert_eq!(reg.get_meta(&p_editor).map(|m| m.is_dirty), Some(true));

    let removed = reg.remove(&p_editor);
    assert!(removed.is_some());
    assert!(reg.get(&p_editor).is_none());
}

#[test]
fn test_dock_split_view_resizing() {
    let btn1 = Box::new(Md3Button::new("Left", ButtonVariant::Filled));
    let btn2 = Box::new(Md3Button::new("Right", ButtonVariant::Tonal));

    let mut split =
        DockSplitView::new(iron_engine_core::docking::SplitAxis::Horizontal, btn1, btn2)
            .with_ratio(0.3);

    let total_rect = LayoutRect::new(0.0, 0.0, 1000.0, 600.0);
    let s_rect = split.compute_splitter_rect(total_rect);

    // With ratio 0.3 in 1000dp: x is about 300dp
    assert!((s_rect.x - 298.8).abs() < 2.0);

    // Simulates PointerDown on the splitter
    let ev_down = DomEvent::pointer_down(s_rect.x + 1.0, 300.0, 0);
    assert_eq!(
        split.handle_event(&ev_down, total_rect),
        EventResponse::Consumed
    );

    // Simulates PointerMove dragging 100dp to the right
    let ev_move = DomEvent::pointer_move(s_rect.x + 101.0, 300.0);
    assert_eq!(
        split.handle_event(&ev_move, total_rect),
        EventResponse::Consumed
    );

    // The ratio should have risen from ~0.30 to ~0.40
    assert!(split.ratio > 0.35 && split.ratio < 0.45);

    // Simulates PointerUp releasing the divider
    let ev_up = DomEvent::pointer_up(s_rect.x + 101.0, 300.0, 0);
    assert_eq!(
        split.handle_event(&ev_up, total_rect),
        EventResponse::Consumed
    );
}

#[test]
fn test_dock_tab_group_interaction_and_drag() {
    let p1 = PanelId::new("tab1");
    let p2 = PanelId::new("tab2");
    let mut group = DockTabGroup::new(NodeIndex(1), vec![p1.clone(), p2.clone()]);

    let mut reg = PanelRegistry::new();
    reg.register(
        PanelMetadata::new(p1.clone(), "Tab 1"),
        Box::new(Md3Button::new("1", ButtonVariant::Filled)),
    );
    reg.register(
        PanelMetadata::new(p2.clone(), "Tab 2"),
        Box::new(Md3Button::new("2", ButtonVariant::Filled)),
    );

    let bar_rect = LayoutRect::new(0.0, 0.0, 500.0, 36.0);

    // 1. Simulates a click on the second tab to select it
    let ev_click_tab2 = DomEvent::pointer_down(150.0, 18.0, 0);
    assert_eq!(
        group.handle_event(&ev_click_tab2, bar_rect),
        EventResponse::Consumed
    );
    assert_eq!(group.active_tab, Some(p2.clone()));

    // 2. Simulates a drag past the drag threshold to start a panel drag
    let ev_down = DomEvent::pointer_down(150.0, 18.0, 0);
    let _ = group.handle_event(&ev_down, bar_rect);

    let ev_drag = DomEvent::pointer_move(160.0, 18.0); // 10dp > 4dp threshold
    assert_eq!(
        group.handle_event(&ev_drag, bar_rect),
        EventResponse::Consumed
    );

    assert!(matches!(
        group.pending_action,
        Some(iron_engine_ui::docking::TabAction::StartDrag { .. })
    ));
}

#[test]
fn test_dock_drag_session_and_cancellation() {
    let p = PanelId::new("editor");
    let session = DockPanelDrag::new(
        p.clone(),
        "Editor",
        WidgetId(9_400_001),
        LogicalPoint::new(100.0, 100.0),
    );

    let ws_rect = LayoutRect::new(0.0, 0.0, 1200.0, 800.0);
    let group_rect = LayoutRect::new(100.0, 100.0, 600.0, 400.0);

    // Cursor near the outer left edge (< 32dp)
    let candidate = session.calculate_candidate(
        LogicalPoint::new(15.0, 400.0),
        ws_rect,
        &[(NodeIndex(1), group_rect)],
    );
    assert_eq!(
        candidate.as_ref().map(|c| c.zone),
        Some(DockZone::OuterLeft)
    );

    // Cursor inside the center of the tab group
    let candidate = session.calculate_candidate(
        LogicalPoint::new(400.0, 300.0),
        ws_rect,
        &[(NodeIndex(1), group_rect)],
    );
    assert_eq!(
        candidate.as_ref().map(|c| c.zone),
        Some(DockZone::CenterTab)
    );
}

/// Dragging a tab over the group it came from, where dropping changes
/// nothing (single tab: an edge would fail; the centre only selects the tab),
/// offers no preview.
#[test]
fn dragging_a_lone_tab_over_its_own_group_offers_no_preview() {
    let origin = NodeIndex(1);
    let ws_rect = LayoutRect::new(0.0, 0.0, 1200.0, 800.0);
    let group_rect = LayoutRect::new(100.0, 100.0, 600.0, 400.0);
    let groups = [(origin, group_rect)];
    let session = DockPanelDrag::new(
        PanelId::new("editor"),
        "Editor",
        WidgetId(9_400_002),
        LogicalPoint::new(100.0, 100.0),
    )
    .with_origin(origin, 1);

    let candidate = session.calculate_candidate(LogicalPoint::new(400.0, 300.0), ws_rect, &groups);
    assert!(candidate.is_none(), "centre of own group");

    let candidate = session.calculate_candidate(LogicalPoint::new(120.0, 300.0), ws_rect, &groups);
    assert!(candidate.is_none(), "left edge of own group");
}

/// A tab with neighbours can still split its own group, and a
/// tab dropped on another group keeps its centre preview.
#[test]
fn dragging_a_tab_over_its_own_group_keeps_real_splits() {
    let origin = NodeIndex(1);
    let other = NodeIndex(2);
    let ws_rect = LayoutRect::new(0.0, 0.0, 1200.0, 800.0);
    let own_rect = LayoutRect::new(100.0, 100.0, 600.0, 400.0);
    let other_rect = LayoutRect::new(800.0, 100.0, 300.0, 400.0);
    let groups = [(origin, own_rect), (other, other_rect)];
    let session = DockPanelDrag::new(
        PanelId::new("editor"),
        "Editor",
        WidgetId(9_400_003),
        LogicalPoint::new(100.0, 100.0),
    )
    .with_origin(origin, 2);

    let candidate = session.calculate_candidate(LogicalPoint::new(120.0, 300.0), ws_rect, &groups);
    assert_eq!(candidate.as_ref().map(|c| c.zone), Some(DockZone::Left));

    let candidate = session.calculate_candidate(LogicalPoint::new(950.0, 300.0), ws_rect, &groups);
    let candidate = candidate.as_ref();
    assert_eq!(candidate.map(|c| c.zone), Some(DockZone::CenterTab));
    assert_eq!(candidate.and_then(|c| c.target_group), Some(other));
}

#[test]
fn test_dock_workspace_full_layout_and_render() {
    let mut ws = WorkspaceModel::new();
    let p_exp = PanelId::new("explorer");
    let p_ed = PanelId::new("editor");

    assert!(ws
        .apply(DockCommand::DockPanel {
            source_panel: p_ed.clone(),
            target_group: None,
            zone: DockZone::CenterTab,
        })
        .is_ok());

    let ed_group_id = match &ws.root {
        Some(root) => match root.find_panel_group(&p_ed) {
            Some(g) => g.id,
            None => NodeIndex(0),
        },
        None => NodeIndex(0),
    };

    assert!(ws
        .apply(DockCommand::DockPanel {
            source_panel: p_exp.clone(),
            target_group: Some(ed_group_id),
            zone: DockZone::Left,
        })
        .is_ok());

    let mut reg = PanelRegistry::new();
    reg.register(
        PanelMetadata::new(p_exp, "Explorer"),
        Box::new(Md3Button::new("Files", ButtonVariant::Text)),
    );
    reg.register(
        PanelMetadata::new(p_ed, "main.rs"),
        Box::new(Md3Card::new(CardVariant::Elevated)),
    );

    let ws_view = DockWorkspaceView::new(ws, reg);
    let mut root_box: Box<dyn Widget> = Box::new(ws_view);

    let mut layout_engine = LayoutEngine::new();
    let ctx = CssContext::new(1280.0, 720.0);
    let theme = ThemeManager::default();

    let mut instances = Vec::new();
    let mut text_commands = Vec::new();
    let mut overlay_instances = Vec::new();
    let mut overlay_text = Vec::new();
    let mut hit_boxes = Vec::new();
    let mut box_map = std::collections::HashMap::new();

    let mut output = RenderOutput::new(
        &mut instances,
        &mut text_commands,
        &mut overlay_instances,
        &mut overlay_text,
        &mut hit_boxes,
        &mut box_map,
    );

    render_widget_tree(
        &mut root_box,
        &mut layout_engine,
        &ctx,
        &theme,
        1280.0,
        720.0,
        &mut output,
    );

    // It must emit GPU rectangles and text commands for the tabs!
    assert!(!instances.is_empty(), "GPU instances should not be empty");
    assert!(
        !text_commands.is_empty(),
        "Text commands should render tab titles"
    );
    assert!(
        !hit_boxes.is_empty(),
        "Hit boxes should be registered for interaction"
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a process id; wasm32 has none")]
fn test_workspace_floating_window_and_persistence() {
    use iron_engine_core::docking::WorkspaceSnapshot;
    use iron_engine_ui::widgets::Md3InternalWindow;

    let mut ws = WorkspaceModel::new();
    let p_term = PanelId::new("terminal");
    let _ = ws.apply(DockCommand::DockPanel {
        source_panel: p_term.clone(),
        target_group: None,
        zone: DockZone::CenterTab,
    });

    let reg = PanelRegistry::new();
    let floating_win = Md3InternalWindow::new("MDI Monitor", 100.0, 100.0, 320.0, 220.0);
    let ws_view = DockWorkspaceView::new(ws.clone(), reg).with_floating_window(floating_win);

    assert_eq!(ws_view.floating_windows.len(), 1);
    assert_eq!(ws_view.floating_windows[0].title, "MDI Monitor");

    // Tests workspace persistence
    let temp_name = format!("test_ws_dock_persist_{}.json", std::process::id());
    let temp_file = std::env::temp_dir().join(temp_name);
    let snapshot = WorkspaceSnapshot::new(ws.clone())
        .with_panel_state("terminal", "{\"cwd\": \"/projects/iron\"}");

    assert!(snapshot.save_atomic(&temp_file).is_ok());

    let res_load = WorkspaceSnapshot::load(&temp_file);
    assert!(res_load.is_ok(), "Failed to load snapshot");
    if let Ok(loaded) = res_load {
        assert_eq!(loaded.model.all_panels(), vec![p_term]);
        assert_eq!(
            loaded.panel_states.get("terminal").map(|s| s.as_str()),
            Some("{\"cwd\": \"/projects/iron\"}")
        );
    }

    let _ = std::fs::remove_file(temp_file);
}

#[test]
fn test_dock_tab_keyboard_shortcuts_and_cycling() {
    use iron_engine_core::docking::{DockNode, NodeIndex, PanelId, TabGroupModel, WorkspaceModel};
    use iron_engine_ui::core::{EventResponse, Widget};
    use iron_engine_ui::docking::{DockTabGroup, DockWorkspaceView, PanelMetadata, PanelRegistry};
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::layout::LayoutRect;
    use iron_engine_ui::widgets::{ButtonVariant, Md3Button};

    let p1 = PanelId::new("doc1");
    let p2 = PanelId::new("doc2");
    let p3 = PanelId::new("doc3");

    // 1. Tests the cycle directly on the DockTabGroup
    let mut group = DockTabGroup::new(NodeIndex(1), vec![p1.clone(), p2.clone(), p3.clone()]);
    assert_eq!(group.active_tab, Some(p1.clone()));

    // Ctrl+Tab advances to doc2
    let ctrl_tab = DomEvent::new(DomEventKind::KeyDown {
        key_code: 9,
        shift: false,
        ctrl: true,
        alt: false,
    });
    let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
    assert_eq!(group.handle_event(&ctrl_tab, rect), EventResponse::Consumed);
    assert_eq!(group.active_tab, Some(p2.clone()));

    // Ctrl+Shift+Tab goes back to doc1
    let ctrl_shift_tab = DomEvent::new(DomEventKind::KeyDown {
        key_code: 9,
        shift: true,
        ctrl: true,
        alt: false,
    });
    assert_eq!(
        group.handle_event(&ctrl_shift_tab, rect),
        EventResponse::Consumed
    );
    assert_eq!(group.active_tab, Some(p1.clone()));

    // Ctrl+W asks to close doc1; the group does not remove the tab on its
    // own: the workspace applies the registry veto and the model.
    let ctrl_w = DomEvent::new(DomEventKind::KeyDown {
        key_code: 87,
        shift: false,
        ctrl: true,
        alt: false,
    });
    assert_eq!(group.handle_event(&ctrl_w, rect), EventResponse::Consumed);
    assert_eq!(
        group.pending_action,
        Some(iron_engine_ui::docking::TabAction::Close(p1.clone()))
    );
    assert_eq!(group.tabs, vec![p1.clone(), p2.clone(), p3.clone()]);
    group.pending_action = None;

    // 2. Tests cycling and closing in the integrated DockWorkspaceView
    let mut ws = WorkspaceModel::new();
    let gid = ws.next_id();
    let mut tab_model = TabGroupModel::new(gid, p1.clone());
    tab_model.tabs.push(p2.clone());
    ws.root = Some(DockNode::Tabs(tab_model));
    ws.focused_panel = Some(p1.clone());

    let mut reg = PanelRegistry::new();
    reg.register(
        PanelMetadata::new(p1.clone(), "Document 1"),
        Box::new(Md3Button::new("1", ButtonVariant::Filled)),
    );
    reg.register(
        PanelMetadata::new(p2.clone(), "Document 2"),
        Box::new(Md3Button::new("2", ButtonVariant::Filled)),
    );

    let mut ws_view = DockWorkspaceView::new(ws, reg);

    // Ctrl+Tab in the workspace
    assert_eq!(
        ws_view.handle_event(&ctrl_tab, rect),
        EventResponse::Consumed
    );
    assert_eq!(ws_view.model.focused_panel, Some(p2.clone()));

    // Ctrl+W in the workspace closes doc2
    assert_eq!(ws_view.handle_event(&ctrl_w, rect), EventResponse::Consumed);
    assert_eq!(ws_view.model.all_panels(), vec![p1]);
}

#[test]
fn test_tab_bar_wheel_scroll_context_menu_and_ellipsis() {
    use iron_engine_core::docking::{NodeIndex, PanelId};
    use iron_engine_ui::core::{EventResponse, Widget};
    use iron_engine_ui::docking::tab_group::{truncate_with_ellipsis, DockTabGroup};
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::layout::LayoutRect;

    // 1. Tests truncation with an ellipsis
    assert_eq!(truncate_with_ellipsis("Short", 10), "Short");
    assert_eq!(truncate_with_ellipsis("LongFileName.rs", 10), "LongFileN…");

    // 2. Tests horizontal scrolling with the mouse wheel (Wheel)
    let tabs: Vec<PanelId> = (0..8).map(|i| PanelId::new(format!("tab_{}", i))).collect();
    let mut group = DockTabGroup::new(NodeIndex(1), tabs.clone());
    let bar_rect = LayoutRect::new(0.0, 0.0, 300.0, 36.0);

    assert_eq!(group.scroll_offset_x, 0.0);
    let r0_initial = group.compute_tab_rect(0, bar_rect);
    assert_eq!(r0_initial.x, 0.0);

    // Scrolls forward (a negative delta_y pushes right in horizontal scroll)
    let ev_wheel = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -80.0,
        },
        150.0,
        18.0,
    );
    assert_eq!(
        group.handle_event(&ev_wheel, bar_rect),
        EventResponse::Consumed
    );
    assert!(group.scroll_offset_x > 0.0);

    let r0_scrolled = group.compute_tab_rect(0, bar_rect);
    assert!(r0_scrolled.x < 0.0); // Shifted to the left

    // 3. Tests a right click (button == 2) opening the context menu
    let ev_right_click = DomEvent::new(DomEventKind::PointerDown {
        x: group.compute_tab_rect(2, bar_rect).x + 10.0,
        y: 18.0,
        button: 2,
    });
    assert_eq!(
        group.handle_event(&ev_right_click, bar_rect),
        EventResponse::Consumed
    );
    assert!(group.context_menu.is_some());

    // 4. Selects "Close Tab" in the context menu
    if let Some((_, ref menu)) = group.context_menu {
        let menu_bounds = menu.bounds();
        let ev_click_close = DomEvent::click(menu_bounds.x + 15.0, menu_bounds.y + 20.0);
        assert_eq!(
            group.handle_event(&ev_click_close, bar_rect),
            EventResponse::Consumed
        );
        assert!(group.context_menu.is_none());
        assert!(matches!(
            group.pending_action,
            Some(iron_engine_ui::docking::TabAction::Close(_))
        ));
    }
}

#[test]
fn test_interaction_manager_mdi_window_z_order_precedence() {
    use iron_engine_core::docking::{DockCommand, DockZone, PanelId, WorkspaceModel};
    use iron_engine_ui::core::coords::LogicalPoint;
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::core::theme::ThemeManager;
    use iron_engine_ui::core::widget::{render_widget_tree, RenderOutput, Widget};
    use iron_engine_ui::css::values::CssContext;
    use iron_engine_ui::docking::{DockWorkspaceView, PanelMetadata, PanelRegistry};
    use iron_engine_ui::layout::engine::LayoutEngine;
    use iron_engine_ui::widgets::actions::{ButtonVariant, Md3Button};
    use iron_engine_ui::widgets::containers::Md3InternalWindow;
    use std::collections::HashMap;

    let mut ws = WorkspaceModel::new();
    let p_ed = PanelId::new("editor_tab");
    let _ = ws.apply(DockCommand::DockPanel {
        source_panel: p_ed.clone(),
        target_group: None,
        zone: DockZone::CenterTab,
    });

    let mut reg = PanelRegistry::new();
    reg.register(
        PanelMetadata::new(p_ed, "Editor Tab"),
        Box::new(Md3Button::new(
            "Background Editor Content",
            ButtonVariant::Filled,
        )),
    );

    // Floating MDI window covering the coordinates (50, 50, 300, 200)
    let mdi_win = Md3InternalWindow::new("MDI Overlay Window", 50.0, 50.0, 300.0, 200.0);
    let mdi_id = mdi_win.id();
    let mut ws_view =
        Box::new(DockWorkspaceView::new(ws, reg).with_floating_window(mdi_win)) as Box<dyn Widget>;

    let mut layout_engine = LayoutEngine::new();
    let ctx = CssContext::new(800.0, 600.0);
    let theme = ThemeManager::default();

    let mut instances = Vec::new();
    let mut text_commands = Vec::new();
    let mut overlay_instances = Vec::new();
    let mut overlay_text = Vec::new();
    let mut hit_boxes = Vec::new();
    let mut box_map = HashMap::new();

    let mut output = RenderOutput::new(
        &mut instances,
        &mut text_commands,
        &mut overlay_instances,
        &mut overlay_text,
        &mut hit_boxes,
        &mut box_map,
    );

    let _ = render_widget_tree(
        &mut ws_view,
        &mut layout_engine,
        &ctx,
        &theme,
        800.0,
        600.0,
        &mut output,
    );
    ws_view.update_layout_boxes(&box_map);

    // Verify identity and behavior rather than depending on an internal layer number.
    let mdi_hit = hit_boxes.iter().find(|hb| hb.id == mdi_id);
    assert!(
        mdi_hit.is_some(),
        "MDI window must be present in the hit boxes"
    );

    // Simulates a click on the MDI window title bar at (100.0, 65.0)
    let mut mgr = InteractionManager::new();
    let click_pos = LogicalPoint::new(100.0, 65.0);

    // The hit test must return the element with the highest Z layer (the MDI window)
    let hit_candidate = InteractionManager::hit_test(&hit_boxes, click_pos);
    assert!(hit_candidate.is_some());
    if let Some(candidate) = hit_candidate {
        assert_eq!(candidate.id, mdi_id);
    }

    // Presses the mouse button on the MDI window title bar
    let res = mgr.on_pointer_down(click_pos, 0, &hit_boxes, &mut ws_view, &box_map);
    assert_eq!(res, EventResponse::Consumed);

    // Moves the cursor while dragging the MDI window
    mgr.on_cursor_moved(
        LogicalPoint::new(140.0, 95.0),
        &hit_boxes,
        &mut ws_view,
        &box_map,
    );

    // Releases the cursor
    let res_up = mgr.on_pointer_up(
        LogicalPoint::new(140.0, 95.0),
        0,
        &hit_boxes,
        &mut ws_view,
        &box_map,
    );
    assert_eq!(res_up, EventResponse::Consumed);
}

#[test]
fn test_interaction_manager_tab_drag_and_drop_docking() {
    use iron_engine_core::docking::{DockCommand, DockZone, PanelId, WorkspaceModel};
    use iron_engine_ui::core::coords::LogicalPoint;
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::core::theme::ThemeManager;
    use iron_engine_ui::core::widget::{render_widget_tree, EventResponse, RenderOutput, Widget};
    use iron_engine_ui::css::values::CssContext;
    use iron_engine_ui::docking::{DockWorkspaceView, PanelMetadata, PanelRegistry};
    use iron_engine_ui::layout::engine::LayoutEngine;
    use iron_engine_ui::widgets::actions::{ButtonVariant, Md3Button};
    use std::collections::HashMap;

    let mut ws = WorkspaceModel::new();
    let p1 = PanelId::new("tab_1");
    let p2 = PanelId::new("tab_2");

    let _ = ws.apply(DockCommand::DockPanel {
        source_panel: p1.clone(),
        target_group: None,
        zone: DockZone::CenterTab,
    });
    let group_id = ws
        .root
        .as_ref()
        .and_then(|r| r.find_panel_group(&p1))
        .map(|g| g.id);
    let _ = ws.apply(DockCommand::DockPanel {
        source_panel: p2.clone(),
        target_group: group_id,
        zone: DockZone::CenterTab,
    });

    let mut reg = PanelRegistry::new();
    reg.register(
        PanelMetadata::new(p1.clone(), "Tab 1"),
        Box::new(Md3Button::new("Panel 1 Content", ButtonVariant::Filled)),
    );
    reg.register(
        PanelMetadata::new(p2.clone(), "Tab 2"),
        Box::new(Md3Button::new("Panel 2 Content", ButtonVariant::Tonal)),
    );

    let mut ws_view = Box::new(DockWorkspaceView::new(ws, reg)) as Box<dyn Widget>;
    let mut layout_engine = LayoutEngine::new();
    let ctx = CssContext::new(800.0, 600.0);
    let theme = ThemeManager::default();

    let mut instances = Vec::new();
    let mut text_commands = Vec::new();
    let mut overlay_instances = Vec::new();
    let mut overlay_text = Vec::new();
    let mut hit_boxes = Vec::new();
    let mut box_map = HashMap::new();

    let mut output = RenderOutput::new(
        &mut instances,
        &mut text_commands,
        &mut overlay_instances,
        &mut overlay_text,
        &mut hit_boxes,
        &mut box_map,
    );

    let _ = render_widget_tree(
        &mut ws_view,
        &mut layout_engine,
        &ctx,
        &theme,
        800.0,
        600.0,
        &mut output,
    );
    ws_view.update_layout_boxes(&box_map);

    let mut mgr = InteractionManager::new();

    // 1. Clicks the second tab at (150.0, 18.0)
    let p_start = LogicalPoint::new(150.0, 18.0);
    let hit = InteractionManager::hit_test(&hit_boxes, p_start);
    assert!(hit.is_some());

    let res_down = mgr.on_pointer_down(p_start, 0, &hit_boxes, &mut ws_view, &box_map);
    assert_eq!(res_down, EventResponse::Consumed);

    // 2. Moves more than 4dp to start a drag session
    let p_move = LogicalPoint::new(180.0, 50.0);
    mgr.on_cursor_moved(p_move, &hit_boxes, &mut ws_view, &box_map);

    // Checks that the widget requested and received capture for the drag
    assert!(ws_view.active_capture_widget().is_some());

    // 3. Moves to the right edge of the workspace to dock at DockZone::Right
    let p_drop = LogicalPoint::new(760.0, 300.0);
    mgr.on_cursor_moved(p_drop, &hit_boxes, &mut ws_view, &box_map);

    // 4. Releases the cursor, performing the drop
    let res_up = mgr.on_pointer_up(p_drop, 0, &hit_boxes, &mut ws_view, &box_map);
    assert_eq!(res_up, EventResponse::Consumed);

    // After the drop, the capture is released
    assert!(ws_view.active_capture_widget().is_none());
}
