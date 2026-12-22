//! Tests for native panel drag.
use iron_engine_core::docking::DockZone;
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    docking::{
        find_docking_host_mut,
        host::native_docking_blocked,
        native_drag::{native_drop_candidate, visible_native_dock_target},
        DockingHost, NativeClientGeometry, NativeDockGesture, NativePanelFrame,
    },
    js::events::DomEvent,
    layout::LayoutEngine,
    prelude::*,
};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    primitives: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay: Vec<GpuPrimitiveInstance>,
    overlay_text: Vec<TextDrawCommand>,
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
                &mut self.primitives,
                &mut self.text,
                &mut self.overlay,
                &mut self.overlay_text,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
        root.update_layout_boxes(&self.boxes);
        assert!(self.engine.stabilization.converged);
    }
}
fn workspace() -> DockWorkspaceView {
    DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
}
fn detach(
    source: &mut DockWorkspaceView,
    id: &PanelId,
) -> Result<iron_engine_ui::docking::NativePanelTransfer, String> {
    source.pending_undock_to_native =
        Some((id.clone(), "Document".into(), LogicalPoint::new(0.0, 0.0)));
    source
        .take_pending_native_transfer()
        .ok_or("missing transfer".into())
}

#[test]
fn screen_coordinates_use_client_origin_and_destination_dpi_with_negative_monitors(
) -> Result<(), String> {
    let source = NativeClientGeometry {
        origin: [-1800.0, -600.0],
        size: [800, 600],
        scale: 1.25,
    };
    let screen = source
        .logical_to_screen(LogicalPoint::new(100.0, 80.0))
        .ok_or("source conversion")?;
    assert_eq!(screen, [-1675.0, -500.0]);
    let destination = NativeClientGeometry {
        origin: [-2000.0, -700.0],
        size: [1200, 900],
        scale: 2.0,
    };
    assert_eq!(
        destination.screen_to_logical(screen),
        Some(LogicalPoint::new(162.5, 100.0))
    );
    assert!(destination.screen_to_logical([-800.0, -500.0]).is_none());
    assert!(destination.screen_to_logical([-2001.0, -500.0]).is_none());
    for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(NativeClientGeometry { scale, ..source }
            .logical_to_screen(LogicalPoint::new(1.0, 1.0))
            .is_none());
    }
    assert!(NativeClientGeometry {
        scale: f64::MIN_POSITIVE,
        ..source
    }
    .screen_to_logical([-1700.0, -500.0])
    .is_none());
    Ok(())
}
#[test]
fn gesture_threshold_is_source_dpi_scaled_and_does_not_require_extra_moves() -> Result<(), String> {
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let mut gesture = NativeDockGesture::new([0.0, 0.0], scale).ok_or("gesture")?;
        assert!(!gesture.update([5.9 * scale, 0.0]));
        assert!(gesture.update([-6.0 * scale, 0.0]));
        assert!(gesture.update([0.0, 0.0]));
    }
    assert!(NativeDockGesture::new([f64::NAN, 0.0], 1.0).is_none());
    Ok(())
}
#[test]
fn native_targets_use_real_layout_and_empty_workspace_center() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(workspace());
    let id = root.id();
    let mut frame = Frame::default();
    frame.draw(&mut root, 800.0, 600.0);
    let panel = PanelId::new("incoming");
    let center = visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(400.0, 300.0),
        &panel,
        WidgetId::next(),
        &frame.hits,
    )
    .ok_or("empty center")?;
    assert_eq!(center.workspace, id);
    assert_eq!(center.candidate.zone, DockZone::CenterTab);
    let edge = visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(10.0, 300.0),
        &panel,
        WidgetId::next(),
        &frame.hits,
    )
    .ok_or("edge")?;
    assert_eq!(edge.candidate.zone, DockZone::CenterTab);
    assert_eq!(edge.candidate.preview_rect, center.candidate.preview_rect);
    assert!(visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(-1.0, 300.0),
        &panel,
        id,
        &frame.hits
    )
    .is_none());
    Ok(())
}
#[test]
fn native_frame_reserves_handle_without_covering_content_or_transferring_chrome(
) -> Result<(), String> {
    let field = Md3TextField::new("Document");
    let id = field.id();
    let chrome = NativePanelFrame::new("Document", Box::new(field));
    let grip = chrome.handle_id();
    let mut root: Box<dyn Widget> = Box::new(chrome);
    let mut frame = Frame::default();
    frame.draw(&mut root, 480.0, 360.0);
    let header = frame.boxes[&grip];
    let content = frame.boxes[&id];
    assert_eq!(header.height, 40.0);
    assert!(content.y >= header.y + header.height);
    assert_eq!(
        InteractionManager::hit_test(
            &frame.hits,
            LogicalPoint::new(header.x + 10.0, header.y + 10.0)
        )
        .map(|hit| hit.id),
        Some(grip)
    );
    frame.draw(&mut root, 480.0, 70.0);
    assert!(
        frame.boxes[&id].height >= 56.0,
        "native chrome must preserve the control's minimum height"
    );
    let host = find_docking_host_mut(root.as_mut()).ok_or("frame")?;
    let widget = host.take_native_panel_content().ok_or("payload")?;
    assert_eq!(widget.id(), id);
    host.replace_native_panel_content(widget)
        .map_err(|_| "restore")?;
    assert_eq!(
        host.take_native_panel_content()
            .ok_or("payload again")?
            .id(),
        id
    );
    Ok(())
}
#[test]
fn visible_mdi_and_modal_block_background_docking() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        workspace().with_floating_window(
            Md3InternalWindow::new("Covers workspace", 100.0, 80.0, 400.0, 320.0)
                .with_child(Md3Text::new("Covered")),
        ),
    );
    let mut frame = Frame::default();
    frame.draw(&mut root, 800.0, 600.0);
    let panel = PanelId::new("incoming");
    assert!(visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(250.0, 250.0),
        &panel,
        WidgetId::next(),
        &frame.hits
    )
    .is_none());
    assert!(visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(700.0, 500.0),
        &panel,
        WidgetId::next(),
        &frame.hits
    )
    .is_some());
    let state = ModalController::new();
    state.open();
    let mut root: Box<dyn Widget> =
        Box::new(Md3Modal::new(workspace(), Md3Text::new("Modal"), state));
    frame.draw(&mut root, 800.0, 600.0);
    assert!(visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(700.0, 500.0),
        &panel,
        WidgetId::next(),
        &frame.hits
    )
    .is_none());
    Ok(())
}
#[test]
fn nested_mdi_workspace_accepts_drop_in_its_own_logical_rect() -> Result<(), String> {
    let nested = workspace();
    let nested_id = nested.id();
    let mut root: Box<dyn Widget> = Box::new(workspace().with_floating_window(
        Md3InternalWindow::new("Nested", 100.0, 80.0, 400.0, 320.0).with_child(nested),
    ));
    let mut frame = Frame::default();
    frame.draw(&mut root, 800.0, 600.0);
    let target = visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(250.0, 250.0),
        &PanelId::new("incoming"),
        WidgetId::next(),
        &frame.hits,
    )
    .ok_or("nested destination")?;
    assert_eq!(target.workspace, nested_id);
    Ok(())
}
#[test]
fn an_open_menu_blocks_native_drop_even_inside_the_same_workspace() -> Result<(), String> {
    let menu = Md3MenuButton::new("Actions", vec![Md3MenuItem::new("save", "Save")]);
    let id = menu.id();
    let panel = PanelId::new("menu");
    let mut ws = workspace();
    ws.open_or_focus_panel(
        PanelMetadata::new(panel, "Menu"),
        Box::new(StateObserver::new(menu, |_| {})),
    );
    let mut root: Box<dyn Widget> = Box::new(ws);
    let mut frame = Frame::default();
    frame.draw(&mut root, 800.0, 600.0);
    let rect = frame.boxes[&id];
    root.dispatch_event_to_target(id, &DomEvent::click(rect.x + 10.0, rect.y + 10.0), rect);
    frame.draw(&mut root, 800.0, 600.0);
    assert!(native_docking_blocked(root.as_ref()));
    assert!(visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(400.0, 300.0),
        &PanelId::new("incoming"),
        WidgetId::next(),
        &frame.hits
    )
    .is_none());
    Ok(())
}
#[test]
fn repeated_cross_window_style_drops_preserve_state_widget_and_callback_without_chrome(
) -> Result<(), String> {
    let calls = Rc::new(Cell::new(0));
    let clicked = calls.clone();
    let button = Md3Button::new("Live", ButtonVariant::Filled)
        .with_on_click(move || clicked.set(clicked.get() + 1));
    let widget_id = button.id();
    let panel = PanelId::new("document");
    let mut source = workspace();
    source.open_or_focus_panel(
        PanelMetadata::new(panel.clone(), "Document"),
        Box::new(button),
    );
    source.registry.set_state(panel.clone(), "unsaved-state");
    let mut root = FlexContainer::col()
        .with_child(source)
        .with_child(workspace());
    for i in 0..20 {
        let from = i % 2;
        let to = 1 - from;
        let transfer = detach(
            root.children_mut()[from]
                .downcast_mut::<iron_engine_ui::docking::DockWorkspaceView>()
                .ok_or("source")?,
            &panel,
        )?;
        let origin = transfer.origin.clone();
        let mut chrome = NativePanelFrame::new("Document", transfer.widget);
        let payload = chrome
            .take_native_panel_content()
            .ok_or("original widget")?;
        assert_eq!(payload.id(), widget_id);
        let transfer = iron_engine_ui::docking::NativePanelTransfer {
            origin,
            widget: payload,
            title: transfer.title,
            position: transfer.position,
        };
        let target_id = root.children()[to].id();
        transfer
            .dock_at(&mut root, target_id, None, DockZone::CenterTab)
            .map_err(|_| "drop rejected")?;
        let target = root.children_mut()[to]
            .downcast_mut::<iron_engine_ui::docking::DockWorkspaceView>()
            .ok_or("target")?;
        target.harvest_live_widgets();
        assert_eq!(target.registry.get(&panel).map(Widget::id), Some(widget_id));
        assert_eq!(target.registry.get_state(&panel), Some("unsaved-state"));
        target.rebuild_widget_tree();
    }
    let mut root: Box<dyn Widget> = Box::new(root);
    let mut frame = Frame::default();
    frame.draw(&mut root, 800.0, 600.0);
    let r = frame.boxes[&widget_id];
    root.dispatch_event_to_target(widget_id, &DomEvent::click(r.x + 10.0, r.y + 10.0), r);
    assert_eq!(calls.get(), 1);
    Ok(())
}
#[test]
fn stale_group_rejects_drop_and_returns_the_same_live_payload() -> Result<(), String> {
    let widget = Md3Text::new("Unsaved");
    let widget_id = widget.id();
    let panel = PanelId::new("document");
    let mut source = workspace();
    source.open_or_focus_panel(
        PanelMetadata::new(panel.clone(), "Document"),
        Box::new(widget),
    );
    let transfer = detach(&mut source, &panel)?;
    let mut target = workspace();
    let target_id = target.id();
    let bad_group = target.model.next_id();
    let returned = transfer
        .dock_at(&mut target, target_id, Some(bad_group), DockZone::CenterTab)
        .err()
        .ok_or("stale target should reject")?;
    assert_eq!(returned.widget.id(), widget_id);
    assert!(!target.model.contains_panel(&panel));
    Ok(())
}
#[test]
fn cancellation_keeps_payload_and_preview_geometry_is_bounded() -> Result<(), String> {
    let widget = Md3Text::new("Untouched");
    let id = widget.id();
    let mut frame = NativePanelFrame::new("Untouched", Box::new(widget));
    let mut gesture = NativeDockGesture::new([100.0, 100.0], 1.5).ok_or("gesture")?;
    gesture.update([500.0, 500.0]);
    assert!(gesture.is_dragging());
    // No model mutation or extraction happens while tracking/cancelling a gesture.
    assert_eq!(
        frame
            .take_native_panel_content()
            .ok_or("payload after cancel")?
            .id(),
        id
    );
    let mut instances = Vec::new();
    let viewport = LayoutRect::new(0.0, 0.0, 100.0, 100.0);
    iron_engine_ui::docking::native_drag::paint_native_drop_preview(
        LayoutRect::new(50.0, 50.0, 100.0, 100.0),
        viewport,
        &ThemeManager::default(),
        &mut instances,
    );
    assert_eq!(instances[0].clip_bounds, [50.0, 50.0, 50.0, 50.0]);
    assert!(native_drop_candidate(
        &PanelId::new("p"),
        LogicalPoint::new(0.0, 0.0),
        LayoutRect::new(0.0, 0.0, f32::NAN, 100.0),
        &[]
    )
    .is_none());
    Ok(())
}
#[test]
fn real_tab_group_produces_all_five_inner_zones_and_a_committable_target() -> Result<(), String> {
    let mut destination = workspace();
    destination.open_or_focus_panel(
        PanelMetadata::new(PanelId::new("existing"), "Existing"),
        Box::new(Md3Text::new("Existing")),
    );
    let mut root: Box<dyn Widget> = Box::new(destination);
    let mut frame = Frame::default();
    frame.draw(&mut root, 800.0, 600.0);
    let incoming = PanelId::new("incoming");
    let origin = WidgetId::next();
    let edge = visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(10.0, 300.0),
        &incoming,
        origin,
        &frame.hits,
    )
    .ok_or("outer edge")?;
    assert_eq!(edge.candidate.zone, DockZone::OuterLeft);
    for (point, zone) in [
        (LogicalPoint::new(80.0, 300.0), DockZone::Left),
        (LogicalPoint::new(720.0, 300.0), DockZone::Right),
        (LogicalPoint::new(400.0, 60.0), DockZone::Top),
        (LogicalPoint::new(400.0, 540.0), DockZone::Bottom),
        (LogicalPoint::new(400.0, 300.0), DockZone::CenterTab),
    ] {
        let target =
            visible_native_dock_target(root.as_ref(), point, &incoming, origin, &frame.hits)
                .ok_or("inner zone")?;
        assert_eq!(target.candidate.zone, zone);
        assert!(target.candidate.target_group.is_some());
    }
    let target = visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(720.0, 300.0),
        &incoming,
        origin,
        &frame.hits,
    )
    .ok_or("right target")?;
    let widget = Md3Text::new("Unsaved input");
    let widget_id = widget.id();
    let transfer = iron_engine_ui::docking::NativePanelTransfer {
        origin: iron_engine_ui::docking::NativePanelOrigin {
            workspace: origin,
            metadata: PanelMetadata::new(incoming.clone(), "Incoming"),
            state: Some("unsaved".into()),
        },
        title: "Incoming".into(),
        position: LogicalPoint::new(720.0, 300.0),
        widget: Box::new(widget),
    };
    transfer
        .dock_at(
            root.as_mut(),
            target.workspace,
            target.candidate.target_group,
            target.candidate.zone,
        )
        .map_err(|_| "commit")?;
    let workspace = root
        .downcast_mut::<iron_engine_ui::docking::DockWorkspaceView>()
        .ok_or("workspace")?;
    workspace.harvest_live_widgets();
    assert_eq!(
        workspace.registry.get(&incoming).map(Widget::id),
        Some(widget_id)
    );
    assert_eq!(workspace.registry.get_state(&incoming), Some("unsaved"));
    Ok(())
}
#[test]
fn native_drag_handle_draws_and_names_itself_in_the_layout_locale() {
    // With the app in English, the handle's drawn text and its accessible
    // name come from the locale of the layout context, not from fixed Portuguese.
    let mut handle = iron_engine_ui::docking::NativeDockingHandle::new("Notes");
    let ctx = CssContext::new(400.0, 120.0).with_locale(iron_engine_core::locale::Locale::EnUs);
    let mut engine = LayoutEngine::default();
    let _ = Widget::layout(&mut handle, &mut engine, &ctx);
    let r = LayoutRect::new(0.0, 0.0, 400.0, 48.0);
    let mut text = Vec::new();
    handle.render_text(r, r, &ThemeManager::default(), &mut text);
    let drawn: Vec<String> = text.iter().map(|t| t.text.as_str().to_string()).collect();
    assert!(
        drawn.iter().any(|t| t == "Notes · Drag to dock"),
        "drawn texts: {drawn:?}"
    );
    let label = handle.accessibility_node(r).and_then(|n| n.label);
    assert_eq!(label.as_deref(), Some("Drag panel Notes to dock"));
}
#[test]
fn scroll_clipping_and_unrelated_top_hit_reject_invisible_destinations() -> Result<(), String> {
    let mut content = FlexContainer::col().with_child(workspace());
    content.style.height = CssValue::Dp(900.0);
    content.style.flex_shrink = 0.0;
    let mut scroll = Md3ScrollView::new(content);
    scroll.style.height = CssValue::Dp(100.0);
    scroll.style.width = CssValue::Dp(800.0);
    let mut root: Box<dyn Widget> = Box::new(scroll);
    let mut frame = Frame::default();
    frame.draw(&mut root, 800.0, 600.0);
    let panel = PanelId::new("incoming");
    let origin = WidgetId::next();
    assert!(visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(400.0, 300.0),
        &panel,
        origin,
        &frame.hits
    )
    .is_none());
    let visible = visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(400.0, 60.0),
        &panel,
        origin,
        &frame.hits,
    )
    .ok_or("visible scroll target")?;
    assert!(visible.candidate.preview_rect.height <= 100.0);
    let blocker = LayoutRect::new(0.0, 0.0, 800.0, 100.0);
    frame.hits.push(WidgetHitBox {
        geometry: None,
        id: WidgetId::next(),
        rect: blocker,
        clip: blocker,
        z_layer: 1000,
        is_focusable: false,
    });
    assert!(visible_native_dock_target(
        root.as_ref(),
        LogicalPoint::new(400.0, 60.0),
        &panel,
        origin,
        &frame.hits
    )
    .is_none());
    Ok(())
}

#[test]
fn native_drop_preview_fades_the_tint_and_keeps_the_outline_opaque() {
    let theme = ThemeManager::default();
    let mut out = Vec::new();
    let rect = LayoutRect::new(10.0, 10.0, 80.0, 60.0);
    iron_engine_ui::docking::native_drag::paint_native_drop_preview(
        rect,
        LayoutRect::new(0.0, 0.0, 200.0, 200.0),
        &theme,
        &mut out,
    );
    let p = out[0];
    let primary = theme.scheme().primary.to_linear_f32_rgba();
    assert!(p.bg_color[3] < 0.3, "tint is faded: {}", p.bg_color[3]);
    assert_eq!(p.border_color, primary, "outline is opaque primary");
    assert_eq!(p.border_color[3], 1.0);
    assert_eq!(p.border_width(), 2.0);
}
