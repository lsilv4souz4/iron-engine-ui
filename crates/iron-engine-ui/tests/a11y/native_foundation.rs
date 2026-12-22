//! Foundation tests for native accessibility.
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::core::native_accessibility::AccessKitExt;
#[cfg(feature = "native-accessibility")]
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::{
    core::{graph::Signal, widget::Widget},
    js::events::{DomEvent, DomEventKind},
    layout::LayoutRect,
    render::CornerGeometry,
    widgets::Md3DatePicker,
};
use std::{cell::RefCell, rc::Rc};

#[test]
fn per_viewport_clock_does_not_inflate_high_frequency_input_deltas() {
    use iron_engine_ui::window::lifecycle::NativeWindowLifecycle;
    let mut clock = NativeWindowLifecycle::new(640, 480);
    assert!(clock
        .animation_delta_at_refresh(0.1, Some(120_000))
        .is_some_and(|dt| (dt - 1.0 / 120.0).abs() < 1e-8));
    for _ in 0..100 {
        assert_eq!(clock.animation_delta(0.0001), Some(0.0001));
    }
    assert_eq!(clock.animation_delta(f32::NAN), Some(0.0));
    clock.suspend();
    assert_eq!(clock.animation_delta(300.0), None);
    clock.resume();
    assert!(clock
        .animation_delta_at_refresh(300.0, Some(144_000))
        .is_some_and(|dt| (dt - 1.0 / 144.0).abs() < 1e-8));
}

#[test]
fn wrapping_fast_path_preserves_graphemes_newlines_and_cache_identity() {
    use iron_engine_ui::text::layout::{wrap_lines, TextLayout};
    let text = "A e\u{301} 👩‍💻 日本 אבג";
    let a = TextLayout::shape(text, 16);
    let b = TextLayout::shape(text, 16);
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    assert_eq!(wrap_lines(text, 16, a.width + 1.0), vec![text.to_owned()]);
    let lines = wrap_lines(text, 16, 30.0);
    assert_eq!(lines.concat(), text);
    for line in lines {
        assert!(
            TextLayout::shape(&line, 16).width <= 30.0
                || iron_engine_ui::text::grapheme_count(&line) == 1
        );
    }
    assert_eq!(wrap_lines("\n", 16, 100.0), vec!["", ""]);
}

#[test]
fn zero_width_carousel_does_not_restart_its_initial_measurement_forever() {
    use iron_engine_ui::{core::widget::RenderOutput, layout::LayoutEngine, prelude::*};
    let carousel = Md3Carousel::new(
        vec![Box::new(Md3Text::new("Page"))],
        CarouselController::default(),
    );
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(carousel));
    let mut engine = LayoutEngine::default();
    let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        LayoutBoxes::default(),
    );
    render_widget_tree(
        &mut root,
        &mut engine,
        &CssContext::new(640.0, 320.0),
        &ThemeManager::default(),
        640.0,
        320.0,
        &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
    );
    assert!(engine.stabilization.converged);
    assert!(!boxes.is_empty());
}

#[test]
fn editor_preserves_trailing_line_and_replaces_selection_across_grapheme_lines(
) -> Result<(), String> {
    use iron_engine_ui::widgets::Md3CodeEditor;
    let mut editor = Md3CodeEditor::from_text("A\n👩‍💻e\u{301}\n");
    assert_eq!(editor.lines().len(), 3);
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 240.0);
    editor.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetSelection {
            anchor: 1,
            focus: 4,
        }),
        rect,
    );
    editor.insert_text("日本");
    assert_eq!(editor.text(), "A日本\n");
    assert_eq!((editor.cursor_line, editor.cursor_col), (0, 3));
    let node = editor.accessibility_node(rect).ok_or("editor semantics")?;
    let text = node.text.ok_or("text runs")?;
    let runs = text.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].1, "A日本\n");
    assert_eq!(runs[1].1, "");
    editor.is_readonly = true;
    editor.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetValue("lost".into())),
        rect,
    );
    assert_eq!(editor.text(), "A日本\n");
    Ok(())
}

#[test]
fn consecutive_text_commits_do_not_keep_a_stale_selection_anchor() {
    use iron_engine_ui::widgets::Md3TextField;
    let mut field = Md3TextField::new("Name");
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 80.0);
    field.handle_event(&DomEvent::click(20.0, 20.0), rect);
    field.handle_event(
        &DomEvent::new(DomEventKind::TextInput("Ferris".into())),
        rect,
    );
    field.handle_event(
        &DomEvent::new(DomEventKind::TextInput(" Rust".into())),
        rect,
    );
    assert_eq!(field.value(), "Ferris Rust");
    assert!(field.selected_range().is_empty());
}

#[test]
fn carousel_virtualizes_layout_and_restores_exact_page_identity_after_navigation() {
    use iron_engine_ui::{layout::LayoutEngine, prelude::*};
    let pages = (0..1000)
        .map(|index| Box::new(Md3Text::new(format!("Page {index}"))) as Box<dyn Widget>)
        .collect();
    let controller = CarouselController::default();
    let mut carousel = Md3Carousel::new(pages, controller.clone());
    let mut engine = LayoutEngine::default();
    let context = CssContext::new(640.0, 320.0);
    carousel.layout(&mut engine, &context);
    assert!(carousel.visible_indices().len() <= 7);
    let identity = carousel.children()[0].id();
    controller.set_reduced_motion(true);
    controller.select(500);
    carousel.tick(1.0 / 120.0);
    engine.clear();
    carousel.layout(&mut engine, &context);
    assert!(carousel.visible_indices().contains(&500));
    assert!(carousel.visible_indices().len() <= 7);
    controller.select(0);
    carousel.tick(1.0 / 120.0);
    engine.clear();
    carousel.layout(&mut engine, &context);
    assert_eq!(carousel.children()[0].id(), identity);
    carousel.tick(1.0 / 120.0);
    assert!(!carousel.tick(1.0 / 120.0));
    let id = carousel.id();
    let rect = LayoutRect::new(0.0, 0.0, 640.0, 240.0);
    carousel.dispatch_event_to_target(
        id,
        &DomEvent::new(DomEventKind::PointerDown {
            x: 200.0,
            y: 20.0,
            button: 0,
        }),
        rect,
    );
    carousel.dispatch_event_to_target(
        id,
        &DomEvent::new(DomEventKind::PointerMove { x: 20.0, y: 21.0 }),
        rect,
    );
    assert!(carousel.position() > 0.0);
    carousel.dispatch_event_to_target(
        id,
        &DomEvent::new(DomEventKind::PointerUp {
            x: 20.0,
            y: 21.0,
            button: 0,
        }),
        rect,
    );
    assert_eq!(controller.selected(), 1);
}

#[test]
fn rtl_shaping_and_carets_share_visual_order_with_grapheme_selection() {
    use iron_engine_ui::text::layout::TextLayout;
    let text = "אבג";
    let layout = TextLayout::shape(text, 20);
    let sources: Vec<_> = layout.glyphs.iter().map(|g| g.cluster).collect();
    assert_eq!(sources, vec![4, 2, 0]);
    assert!(layout.glyphs.iter().all(|g| g.rtl));
    assert!((layout.caret_x(text, 0) - layout.width).abs() < 0.001);
    assert!(layout.caret_x(text, 3).abs() < 0.001);
    assert_eq!(layout.hit_test_x(0.0), 3);
    assert_eq!(layout.visual_neighbor(0, false), 1);
    let spans = layout.selection_spans(text, 0..3);
    assert!((spans.iter().map(|(_, width)| width).sum::<f32>() - layout.width).abs() < 0.001);
    let mixed = "Rust אבג 123";
    let layout = TextLayout::shape(mixed, 20);
    assert!(layout.glyphs.iter().any(|g| g.rtl));
    assert!(layout.glyphs.iter().any(|g| !g.rtl));
    for index in 0..=iron_engine_ui::text::grapheme_count(mixed) {
        assert!((0.0..=layout.width + 0.001).contains(&layout.caret_x(mixed, index)));
    }
}

#[test]
fn field_selection_and_ime_commit_keep_zwj_and_combining_clusters_intact() -> Result<(), String> {
    use iron_engine_ui::widgets::Md3TextField;
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 80.0);
    let mut field = Md3TextField::new("Unicode").with_value("A👩‍💻e\u{301}Z");
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    field.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetSelection {
            anchor: 1,
            focus: 3,
        }),
        rect,
    );
    field.handle_event(
        &DomEvent::new(DomEventKind::ImePreedit("日本".into(), None)),
        rect,
    );
    assert_eq!(field.value(), "A👩‍💻e\u{301}Z");
    field.handle_event(&DomEvent::new(DomEventKind::TextInput("日本".into())), rect);
    assert_eq!(field.value(), "A日本Z");
    assert_eq!(field.cursor_pos(), 3);
    assert!(field.preedit_text().is_none());
    field.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: 65,
            ctrl: true,
            alt: false,
            shift: false,
        }),
        rect,
    );
    field.handle_event(&DomEvent::new(DomEventKind::TextInput("é".into())), rect);
    assert_eq!(field.value(), "é");
    let mut password = Md3TextField::new("Secret").with_value("🔑private");
    password.set_password(true);
    password.set_show_password(true);
    let node = password
        .accessibility_node(rect)
        .ok_or("password semantics")?;
    assert!(node
        .text
        .is_some_and(|text| !text.value.contains("private") && !text.value.contains('🔑')));
    Ok(())
}

#[cfg(feature = "native-accessibility")]
#[test]
fn native_text_runs_use_grapheme_indices_and_validate_action_ownership() -> Result<(), String> {
    use accesskit::{
        Action, ActionData, ActionRequest, NodeId, TextPosition, TextSelection, TreeId,
    };
    use iron_engine_ui::{
        core::{
            accessibility::AccessibilityTree,
            interaction::InteractionManager,
            native_accessibility::dispatch_action,
            theme::ThemeManager,
            widget::{render_widget_tree, RenderOutput, WidgetId},
        },
        css::values::CssContext,
        layout::LayoutEngine,
        widgets::Md3TextField,
    };
    let field = Md3TextField::new("Name").with_value("e\u{301}👩‍💻Z");
    let id = field.id();
    let mut root: Box<dyn Widget> = Box::new(field);
    let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        LayoutBoxes::default(),
    );
    render_widget_tree(
        &mut root,
        &mut LayoutEngine::default(),
        &CssContext::new(400.0, 200.0),
        &ThemeManager::default(),
        400.0,
        200.0,
        &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
    );
    let tree = AccessibilityTree::build_from_tree(root.as_ref(), &boxes);
    let run = tree.nodes[&id].text.as_ref().ok_or("text metadata")?.run;
    let native = tree.to_accesskit(1.5).ok_or("native snapshot")?;
    let text = native
        .nodes
        .iter()
        .find(|(node, _)| *node == NodeId(run.0))
        .ok_or("run")?;
    assert_eq!(text.1.character_lengths(), &[3, 11, 1]);
    let mut manager = InteractionManager::default();
    let request = |run: WidgetId| ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node: NodeId(id.0),
        data: Some(ActionData::SetTextSelection(TextSelection {
            anchor: TextPosition {
                node: NodeId(run.0),
                character_index: 1,
            },
            focus: TextPosition {
                node: NodeId(run.0),
                character_index: 2,
            },
        })),
    };
    assert!(!dispatch_action(
        &request(WidgetId::next()),
        &mut root,
        &mut manager,
        &hits,
        &boxes
    ));
    assert!(dispatch_action(
        &request(run),
        &mut root,
        &mut manager,
        &hits,
        &boxes
    ));
    let text = root
        .accessibility_node(boxes[&id])
        .and_then(|node| node.text)
        .ok_or("updated metadata")?;
    assert_eq!((text.anchor, text.focus), (1, 2));
    Ok(())
}

#[test]
fn mounted_tab_transfer_validates_both_models_before_moving_content() -> Result<(), String> {
    use iron_engine_core::docking::{DockZone, NodeIndex, PanelId, WorkspaceModel};
    use iron_engine_ui::{
        core::coords::LogicalPoint,
        docking::{DockWorkspaceView, PanelMetadata, PanelRegistry},
        widgets::Md3Text,
    };
    let mut source = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    let mut target = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    let panel = PanelId::new("document");
    let content = Md3Text::new("unsaved");
    let identity = content.id();
    source.open_or_focus_panel(
        PanelMetadata::new(panel.clone(), "Document"),
        Box::new(content),
    );
    source.registry.set_state(panel.clone(), "opaque-state");
    assert!(source.start_panel_drag(&panel, LogicalPoint::new(0.0, 0.0)));
    assert_eq!(
        iron_engine_ui::docking::host::active_tab_drag(&source),
        Some((source.id(), panel.clone()))
    );
    let original = source.model.clone();
    assert!(source
        .transfer_panel_to(
            &mut target,
            &panel,
            Some(NodeIndex(99999)),
            DockZone::CenterTab
        )
        .is_err());
    assert_eq!(source.model, original);
    assert!(target.model.root.is_none());
    source
        .transfer_panel_to(&mut target, &panel, None, DockZone::CenterTab)
        .map_err(|e| e.to_string())?;
    assert!(!source.model.contains_panel(&panel));
    assert!(source.panel_drag().is_none());
    assert!(!iron_engine_ui::core::drag_drop::drag_active());
    assert!(target.model.contains_panel(&panel));
    assert_eq!(target.registry.get_state(&panel), Some("opaque-state"));
    target.harvest_live_widgets();
    assert_eq!(
        target.registry.pop_widget(&panel).map(|w| w.id()),
        Some(identity)
    );
    Ok(())
}

#[test]
fn disposing_during_notification_prevents_stale_callback_and_equal_writes_are_silent() {
    let signal = Signal::new(1);
    let later = Rc::new(RefCell::new(None));
    let dropper = later.clone();
    let first = signal.subscribe_disposable(move || {
        dropper.borrow_mut().take();
    });
    let count = Rc::new(RefCell::new(0));
    let counter = count.clone();
    *later.borrow_mut() = Some(signal.subscribe_disposable(move || *counter.borrow_mut() += 1));
    assert!(!signal.set_if_changed(1));
    assert!(signal.set_if_changed(2));
    assert_eq!(*count.borrow(), 0);
    drop(first);
    assert_eq!(signal.listener_count(), 0);
}

#[test]
fn subscription_allows_reentrant_equal_write_without_extra_notification() {
    let signal = Signal::new(0);
    let writer = signal;
    let subscription = signal.subscribe_disposable(move || {
        assert!(!writer.set_if_changed(1));
    });
    signal.set_if_changed(1);
    drop(subscription);
    assert_eq!(signal.get(), 1);
}

#[test]
fn continuous_corner_has_zero_contour_error_and_zero_curvature_at_straight_join() {
    let shape = CornerGeometry::Continuous;
    let (half, r) = ([50.0, 30.0], 12.0);
    for step in 0..=100 {
        let x = step as f32 / 100.0;
        let y = (1.0 - x.powi(4)).max(0.0).sqrt().sqrt();
        assert!(shape
            .distance([half[0] - r + r * x, half[1] - r + r * y], half, r)
            .is_some_and(|d| d.abs() < 0.0001));
    }
    // y(x) = r*(1-(x/r)^4)^(1/4) has vanishing first/second derivatives at x=0.
    let y = |x: f64| 12.0 * (1.0 - (x / 12.0).powi(4)).powf(0.25);
    let h = 0.01;
    assert!(((y(h) - y(0.0)) / h).abs() < 1e-6);
    assert!(((y(2.0 * h) - 2.0 * y(h) + y(0.0)) / (h * h)).abs() < 1e-5);
    assert!(shape.distance([f32::NAN, 0.0], half, r).is_none());
    assert!(shape
        .distance([0.0, 0.0], [1.0, 2.0], 1000.0)
        .is_some_and(f32::is_finite));
}

#[test]
fn calendar_exposes_actionable_cells_selection_and_month_controls() {
    let mut picker = Md3DatePicker::new(2024, 2);
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 320.0);
    let nodes = picker.virtual_accessibility_nodes(rect);
    // 42 days, 7 weekday headers, previous, next and the title.
    assert_eq!(nodes.len(), 52);
    let index = picker
        .get_month_grid()
        .cells
        .iter()
        .position(|c| c.month == 2 && c.day == 29)
        .unwrap_or(99);
    assert!(index < 42);
    picker.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target: nodes[index].id,
            activate: true,
        }),
        rect,
    );
    assert!(picker
        .selected_date
        .is_some_and(|d| d.day == 29 && d.month == 2));
    assert_eq!(
        picker.virtual_accessibility_nodes(rect)[index].selected,
        Some(true)
    );
    // The weekday headers come before the month buttons; find "next"
    // by its label.
    let next = nodes
        .iter()
        .position(|n| n.label.as_deref() == Some("Next month"))
        .unwrap_or(99);
    assert!(next < nodes.len());
    picker.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target: nodes[next].id,
            activate: true,
        }),
        rect,
    );
    assert_eq!(picker.month, 3);
    assert_eq!(
        picker.virtual_accessibility_nodes(rect)[next].id,
        nodes[next].id
    );
}

/// An item scrolled out keeps its real rectangle and is marked
/// offscreen; its parent clips, so the platform reports it offscreen.
#[test]
fn an_item_scrolled_out_keeps_its_place_and_the_parent_clips() -> Result<(), String> {
    use iron_engine_ui::core::accessibility::{
        AccessibilityRole, AccessibilityTree, AccessibleNode,
    };
    use iron_engine_ui::core::WidgetId;
    let viewport = LayoutRect::new(0.0, 0.0, 300.0, 200.0);
    let shown = AccessibleNode::new(
        WidgetId(2),
        AccessibilityRole::ListItem,
        LayoutRect::new(0.0, 180.0, 300.0, 48.0),
    )
    .within(viewport);
    assert_eq!(shown.bounds, LayoutRect::new(0.0, 180.0, 300.0, 20.0));
    assert!(!shown.offscreen);
    let out = AccessibleNode::new(
        WidgetId(3),
        AccessibilityRole::ListItem,
        LayoutRect::new(0.0, 480.0, 300.0, 48.0),
    )
    .with_focusable(true)
    .within(viewport);
    assert_eq!(out.bounds, LayoutRect::new(0.0, 480.0, 300.0, 48.0));
    assert!(out.offscreen);

    let mut tree = AccessibilityTree::new();
    tree.insert_node(
        AccessibleNode::new(WidgetId(1), AccessibilityRole::List, viewport),
        None,
    );
    tree.insert_node(shown, Some(WidgetId(1)));
    tree.insert_node(out, Some(WidgetId(1)));
    let native = tree.to_accesskit(1.0).ok_or("native snapshot")?;
    let list = native
        .nodes
        .iter()
        .find(|(id, _)| id.0 == 1)
        .ok_or("list")?;
    assert!(list.1.clips_children());
    Ok(())
}
