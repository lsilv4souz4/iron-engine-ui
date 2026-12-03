//! Consumer integration tests. Helpers here are test-only; no production widgets.
use crate::demos::{animation::motion::*, containment::layouts::*};
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::{
    core::{
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    layout::LayoutEngine,
    prelude::*,
};
use std::collections::HashMap;
#[derive(Default)]
struct Frame {
    scene: Vec<iron_engine_ui::render::PaintCommand>,
    overlays: Vec<iron_engine_ui::render::PaintCommand>,
    text: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}
impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>, width: f32) {
        let mut settled = false;
        for _ in 0..4 {
            let previous_boxes = self.boxes.clone();
            let previous_text = self.text.clone();
            let mut overlay_text = Vec::new();
            let mut engine = LayoutEngine::new();
            let mut instances = Vec::new();
            let mut overlay_instances = Vec::new();
            let mut output = RenderOutput::new(
                &mut instances,
                &mut self.text,
                &mut overlay_instances,
                &mut overlay_text,
                &mut self.hits,
                &mut self.boxes,
            );
            output.scene = Some(&mut self.scene);
            output.overlay_scene = Some(&mut self.overlays);
            render_widget_tree(
                root,
                &mut engine,
                &CssContext::new(width, 1800.0),
                &ThemeManager::default(),
                width,
                1800.0,
                &mut output,
            );
            assert!(
                engine.stabilization.converged,
                "consumer layout must converge before drawing"
            );
            self.text.extend(overlay_text);
            root.update_layout_boxes(&self.boxes);
            root.tick(0.0);
            // Zero elapsed time cannot settle a newly introduced visual spring.
            // Geometry and commands must stabilize independently of its clock.
            if self.boxes == previous_boxes && self.text == previous_text {
                settled = true;
                break;
            }
        }
        assert!(
            settled,
            "composition must settle without continuous layout invalidation"
        );
    }
    fn click(&self, root: &mut Box<dyn Widget>, manager: &mut InteractionManager, label: &str) {
        let command = self.text.iter().find(|t| t.text == label);
        assert!(command.is_some(), "missing label {label}");
        if let Some(command) = command {
            let point = LogicalPoint::new(command.x + 4.0, command.baseline_y - 6.0);
            assert!(
                InteractionManager::hit_test(&self.hits, point).is_some(),
                "no target for {label}"
            );
            manager.on_pointer_down(point, 0, &self.hits, root, &self.boxes);
            manager.on_pointer_up(point, 0, &self.hits, root, &self.boxes);
        }
    }
    fn joined_text(&self) -> String {
        self.text
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}
#[test]
fn animation_pages_use_library_input_timing_and_wrapping_controls() -> Result<(), String> {
    for build in [build_springs_demo, build_curves_demo, build_morph_demo] {
        let mut root = build();
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root, 320.0);
        f.click(&mut root, &mut manager, "Target 100%");
        root.tick(0.2);
        f.draw(&mut root, 320.0);
        assert!(f.joined_text().contains("target 1.00"));
        f.click(&mut root, &mut manager, "Pause / resume");
        f.draw(&mut root, 320.0);
        let text = f.joined_text();
        assert!(!root.tick(1.0));
        f.draw(&mut root, 320.0);
        assert_eq!(f.joined_text(), text);
        f.click(&mut root, &mut manager, "Reduce motion");
        // Reduced motion is a short fade; past it, the value is at the end.
        root.tick(0.2);
        f.draw(&mut root, 320.0);
        assert!(f.joined_text().contains("Value 1.000"));
        let ids: Vec<_> = root.children().iter().map(|w| w.id()).collect();
        f.draw(&mut root, 1000.0);
        assert_eq!(
            ids,
            root.children().iter().map(|w| w.id()).collect::<Vec<_>>()
        );
    }
    let mut root = build_ripple_demo();
    let mut f = Frame::default();
    f.draw(&mut root, 320.0);
    let id = ids_named(root.as_ref(), "Md3MotionView")
        .first()
        .copied()
        .ok_or("ripple surface")?;
    let r = f.boxes[&id];
    let point = LogicalPoint::new(r.x + 20.0, r.y + 30.0);
    let mut manager = InteractionManager::new();
    manager.on_pointer_down(point, 0, &f.hits, &mut root, &f.boxes);
    root.tick(0.3);
    assert!(!root.tick(0.1));
    manager.on_pointer_up(point, 0, &f.hits, &mut root, &f.boxes);
    assert!(root.tick(0.2));
    root.tick(0.0);
    assert!(!root.tick(0.1));
    Ok(())
}
#[test]
fn carousel_page_uses_real_content_and_retains_page_identity_after_navigation() -> Result<(), String>
{
    let mut root = build_carousel_demo();
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root, 640.0);
    let carousel = first_named(root.as_ref(), "Md3Carousel").ok_or("carousel")?;
    let carousel_id = carousel.id();
    let page_id = carousel.children().first().ok_or("page 1")?.id();
    assert!(
        frame.joined_text().contains("Page 1"),
        "{}\n{:?}",
        frame.joined_text(),
        frame.boxes
    );
    frame.click(&mut root, &mut manager, "Next");
    for _ in 0..120 {
        root.tick(1.0 / 120.0);
    }
    frame.draw(&mut root, 640.0);
    let node = first_named(root.as_ref(), "Md3Carousel")
        .and_then(|carousel| carousel.accessibility_node(frame.boxes[&carousel_id]));
    assert!(node.is_some_and(|node| node.value.as_deref() == Some("2 / 12")));
    frame.click(&mut root, &mut manager, "Previous");
    for _ in 0..120 {
        root.tick(1.0 / 120.0);
    }
    frame.draw(&mut root, 640.0);
    let page_after = first_named(root.as_ref(), "Md3Carousel")
        .and_then(|carousel| carousel.children().first().map(|page| page.id()));
    assert_eq!(page_after, Some(page_id));
    Ok(())
}
/// First widget (in tree order) whose type name contains `needle`.
/// The carousel tests find it by type, not by child index, so the page can
/// change its section structure.
fn first_named<'a>(root: &'a dyn Widget, needle: &str) -> Option<&'a dyn Widget> {
    if root.widget_type_name().contains(needle) {
        return Some(root);
    }
    root.children()
        .iter()
        .find_map(|child| first_named(child.as_ref(), needle))
}
/// Ids of the widgets in `root`'s subtree whose type name contains `needle`.
/// Observers hide the widget they wrap from `children()`, so their type name
/// is the way to reach them.
fn ids_named(root: &dyn Widget, needle: &str) -> Vec<WidgetId> {
    let mut out = Vec::new();
    if root.widget_type_name().contains(needle) {
        out.push(root.id());
    }
    for child in root.children() {
        out.extend(ids_named(child.as_ref(), needle));
    }
    out
}

#[test]
fn layout_page_width_buttons_resize_existing_children_without_local_adapter() -> Result<(), String>
{
    use crate::demos::common::test_frame::ids_of;
    let mut root = build_layout_demo();
    let sample_id = ids_named(root.as_ref(), "StateObserver")
        .first()
        .copied()
        .ok_or("adaptive box")?;
    // The first three cards of the page are the adaptive box's panels (A, B, C).
    let cards = ids_of::<Md3Card>(root.as_ref());
    let child_ids: Vec<_> = cards.iter().take(3).copied().collect();
    if child_ids.len() < 3 {
        return Err("adaptive box panels".into());
    }
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root, 1100.0);
    let a = frame.boxes[&child_ids[0]];
    let b = frame.boxes[&child_ids[1]];
    assert!(b.x > a.x);
    frame.click(&mut root, &mut manager, "Sample 320 dp");
    frame.draw(&mut root, 1100.0);
    assert_eq!(frame.boxes[&sample_id].width, 320.0);
    assert!(frame.boxes[&child_ids[1]].y > frame.boxes[&child_ids[0]].y);
    frame.click(&mut root, &mut manager, "Sample 960 dp");
    frame.draw(&mut root, 400.0);
    assert!(frame.boxes[&sample_id].width <= 400.0);
    assert!(frame.boxes[&child_ids[1]].y > frame.boxes[&child_ids[0]].y);
    assert_eq!(
        ids_of::<Md3Card>(root.as_ref())
            .into_iter()
            .take(3)
            .collect::<Vec<_>>(),
        child_ids
    );
    Ok(())
}
#[test]
fn navigation_page_width_buttons_preserve_content_and_selection() -> Result<(), String> {
    let mut root = build_navigation_sample();
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root, 1100.0);
    let scaffold_id = ids_named(root.as_ref(), "StateObserver")
        .first()
        .copied()
        .ok_or("navigation scaffold")?;
    let r = frame.boxes[&scaffold_id];
    let point = LogicalPoint::new(r.x + 20.0, r.y + 85.0);
    manager.on_pointer_down(point, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_up(point, 0, &frame.hits, &mut root, &frame.boxes);
    frame.draw(&mut root, 1100.0);
    assert!(frame.joined_text().contains("Selected page: Projects"));
    for (label, width) in [("Compact", 360.0), ("Drawer", 1000.0), ("Rail", 700.0)] {
        frame.click(&mut root, &mut manager, label);
        frame.draw(&mut root, 1100.0);
        assert_eq!(frame.boxes[&scaffold_id].width, width);
        assert!(frame
            .joined_text()
            .contains("Content independent of the gallery navigation"));
        assert!(frame.joined_text().contains("Selected page: Projects"));
    }
    Ok(())
}

#[test]
fn docking_page_uses_public_async_persistence_commands_and_keeps_workspace_identity(
) -> Result<(), String> {
    use iron_engine_core::docking::WorkspaceSnapshot;
    use std::sync::{mpsc, Arc, Mutex};
    #[derive(Clone)]
    struct Store(Arc<Mutex<Option<WorkspaceSnapshot>>>);
    impl WorkspaceStorage for Store {
        fn save(&self, snapshot: &WorkspaceSnapshot) -> Result<(), String> {
            *self.0.lock().map_err(|e| e.to_string())? = Some(snapshot.clone());
            Ok(())
        }
        fn load(&self) -> Result<WorkspaceSnapshot, String> {
            self.0
                .lock()
                .map_err(|e| e.to_string())?
                .clone()
                .ok_or_else(|| "empty".into())
        }
    }
    fn workspace_identity(widget: &dyn Widget) -> Option<(WidgetId, usize)> {
        iron_engine_ui::docking::find_docking_host(widget)
            .and_then(|host| host.workspace())
            .map(|view| (view.id(), view.model.all_panels().len()))
    }
    let store = Store(Arc::new(Mutex::new(None)));
    let controller = DockPersistenceController::new(store.clone());
    let mut root =
        crate::demos::containment::docking::build_docking_demo_with_persistence(controller.clone());
    let before = workspace_identity(root.as_ref());
    assert!(before.is_some());
    let (send, receive) = mpsc::channel();
    root.set_wakeup_notifier(Arc::new(move || {
        let _ = send.send(());
    }));
    let mut frame = Frame::default();
    let mut manager = InteractionManager::new();
    frame.draw(&mut root, 1100.0);
    for (label, expected) in [
        ("Save layout", PersistenceStatus::Saved),
        ("Restore saved layout", PersistenceStatus::Restored),
        ("Save layout", PersistenceStatus::Saved),
        ("Restore saved layout", PersistenceStatus::Restored),
    ] {
        frame.click(&mut root, &mut manager, label);
        frame.draw(&mut root, 1100.0);
        // The worker may wake the host more than once per operation, and a
        // wake from the previous step can still be queued under load. Drain
        // wakes until the expected status arrives instead of trusting one.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            receive.recv_timeout(left).map_err(|e| e.to_string())?;
            root.tick(0.0);
            frame.draw(&mut root, 1100.0);
            if controller.status() == expected {
                break;
            }
        }
        assert_eq!(controller.status(), expected);
        assert_eq!(workspace_identity(root.as_ref()), before);
    }
    assert_eq!(before.map(|(_, count)| count), Some(4)); // Three docked panels + internal inspector.
    assert!(store.0.lock().map_err(|e| e.to_string())?.is_some());
    Ok(())
}
#[test]
fn gallery_inspector_nested_controls_work_through_library_mdi_pipeline() {
    let mut root = crate::demos::containment::docking::build_docking_demo();
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 1100.0);
    f.click(&mut root, &mut manager, "Increment inspector");
    f.draw(&mut root, 1100.0);
    assert!(f.joined_text().contains("Inspector actions: 1"));
    f.click(&mut root, &mut manager, "Inspector filter");
    manager.dispatch_key_event(
        &iron_engine_ui::js::events::DomEvent::new(
            iron_engine_ui::js::events::DomEventKind::TextInput("Inspection".into()),
        ),
        &mut root,
        &f.boxes,
    );
    f.draw(&mut root, 1100.0);
    assert!(f.joined_text().contains("Inspection"));
    for key_code in [9, 13] {
        manager.dispatch_keyboard_event(
            &iron_engine_ui::js::events::DomEvent::new(
                iron_engine_ui::js::events::DomEventKind::KeyDown {
                    key_code,
                    shift: false,
                    ctrl: false,
                    alt: false,
                },
            ),
            &mut root,
            &f.hits,
            &f.boxes,
        );
    }
    f.draw(&mut root, 1100.0);
    assert!(f.joined_text().contains("Inspector actions: 2"));
}
#[test]
fn gallery_modal_composition_uses_library_scope_and_escape() {
    let mut root = crate::demos::overlays::modal::build_modal_demo();
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 1100.0);
    f.click(&mut root, &mut manager, "Open dialog");
    f.draw(&mut root, 1100.0);
    assert!(root.keyboard_focus_scope().is_some());
    manager.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert!(manager.focused_widget.is_some());
    manager.dispatch_keyboard_event(
        &iron_engine_ui::js::events::DomEvent::new(
            iron_engine_ui::js::events::DomEventKind::KeyDown {
                key_code: 27,
                ctrl: false,
                alt: false,
                shift: false,
            },
        ),
        &mut root,
        &f.hits,
        &f.boxes,
    );
    f.draw(&mut root, 1100.0);
    assert!(root.keyboard_focus_scope().is_none());
    assert!(!f.joined_text().contains("Name in the dialog"));
}

#[test]
fn gallery_material_controls_use_library_commands_and_real_foreground_actions() {
    use iron_engine_ui::render::PaintCommand;
    let mut root = crate::demos::foundations::surfaces::build_material_demo();
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 800.0);
    assert!(f
        .scene
        .iter()
        .any(|c| matches!(c, PaintCommand::Material { .. })));
    f.click(&mut root, &mut manager, "Blur 24 dp");
    f.draw(&mut root, 800.0);
    assert!(f
        .scene
        .iter()
        .any(|c| matches!(c,PaintCommand::Material {style,..} if style.radius==24.0)));
    f.click(&mut root, &mut manager, "Reduced transparency");
    f.draw(&mut root, 800.0);
    assert!(f
        .scene
        .iter()
        .any(|c| matches!(c,PaintCommand::Material {style,..} if style.reduced_transparency)));
    f.click(&mut root, &mut manager, "Interactive component");
    f.draw(&mut root, 800.0);
    assert!(f.joined_text().contains("Actions on the material: 1"));
    f.click(&mut root, &mut manager, "Move backdrop");
    root.tick(1.0 / 60.0);
    f.draw(&mut root, 800.0);
    assert!(f
        .scene
        .iter()
        .any(|c| matches!(c, PaintCommand::Transform { .. })));
}

#[test]
fn gallery_transformed_tree_retains_live_field_and_click_coordinates_after_retarget(
) -> Result<(), &'static str> {
    use iron_engine_ui::{
        core::accessibility::AccessibilityTree,
        js::events::{DomEvent, DomEventKind},
    };
    let mut root = crate::demos::animation::transforms::build_transform_demo();
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 800.0);
    let tree = AccessibilityTree::build_from_tree_with_hits(root.as_ref(), &f.boxes, &f.hits);
    let field = tree
        .nodes
        .values()
        .find(|n| n.label.as_deref() == Some("Type here"))
        .ok_or("field")?
        .id;
    let button = tree
        .nodes
        .values()
        .find(|n| n.label.as_deref() == Some("Test action"))
        .ok_or("button")?
        .id;
    f.click(&mut root, &mut manager, "Reverse target");
    root.tick(1.0 / 60.0);
    f.draw(&mut root, 800.0);
    for target in [button, field] {
        let hit = f
            .hits
            .iter()
            .find(|h| h.id == target)
            .ok_or("live target")?;
        let matrix = hit
            .geometry
            .as_ref()
            .map_or(Affine2::IDENTITY, |g| g.matrix);
        let p = matrix.point(
            hit.rect.x + hit.rect.width * 0.5,
            hit.rect.y + hit.rect.height * 0.5,
        );
        let p = LogicalPoint::new(p[0], p[1]);
        assert_eq!(
            InteractionManager::hit_test(&f.hits, p).map(|h| h.id),
            Some(target)
        );
        manager.on_pointer_down(p, 0, &f.hits, &mut root, &f.boxes);
        manager.on_pointer_up(p, 0, &f.hits, &mut root, &f.boxes);
    }
    manager.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::TextInput("Ferris".into())),
        &mut root,
        &f.hits,
        &f.boxes,
    );
    f.draw(&mut root, 800.0);
    assert!(f.joined_text().contains("Actions: 1"));
    assert!(f.joined_text().contains("Ferris"));
    f.click(&mut root, &mut manager, "Reverse target");
    root.tick(0.0);
    f.draw(&mut root, 800.0);
    assert!(f.boxes.contains_key(&field));
    assert!(f.joined_text().contains("Ferris"));
    Ok(())
}

#[test]
fn lazy_carousel_demo_navigates_to_last_item_through_public_controller() {
    let mut root = build_carousel_demo();
    let mut frame = Frame::default();
    let mut input = InteractionManager::new();
    frame.draw(&mut root, 640.);
    frame.click(&mut root, &mut input, "Page 100,000");
    root.tick(30.);
    frame.draw(&mut root, 640.);
    assert!(frame.joined_text().contains("Item 100000"));
    frame.click(&mut root, &mut input, "First page");
    root.tick(30.);
    frame.draw(&mut root, 640.);
    assert!(frame.joined_text().contains("Item 1"));
}

/// Pages known to keep animating at rest, for example when several
/// observers alternate writes to one shared status signal, so the text widget
/// reports work on every tick. This list must shrink, never grow, and the
/// test fails if a listed page starts to settle.
const KNOWN_NON_IDLE: &[&str] = &[];

/// Pages whose layout never converges at 900 dp. An AdaptiveBox whose
/// children contain wrapped text could oscillate between row and column when
/// the text measure answered the full available width. The host drops every
/// such frame. The text measure now answers fit-content.
const KNOWN_NOT_CONVERGED: &[&str] = &[];

/// One headless frame like the host: layout, paint, box update. Returns
/// whether layout converged.
fn host_frame(root: &mut Box<dyn Widget>, width: f32) -> bool {
    let (mut scene, mut overlays) = (Vec::new(), Vec::new());
    let (mut text, mut overlay_text) = (Vec::new(), Vec::new());
    let (mut instances, mut overlay_instances) = (Vec::new(), Vec::new());
    let (mut hits, mut boxes) = (Vec::new(), HashMap::new());
    let mut engine = LayoutEngine::new();
    let mut output = RenderOutput::new(
        &mut instances,
        &mut text,
        &mut overlay_instances,
        &mut overlay_text,
        &mut hits,
        &mut boxes,
    );
    output.scene = Some(&mut scene);
    output.overlay_scene = Some(&mut overlays);
    render_widget_tree(
        root,
        &mut engine,
        &CssContext::new(width, 1800.0),
        &ThemeManager::default(),
        width,
        1800.0,
        &mut output,
    );
    root.update_layout_boxes(&boxes);
    engine.stabilization.converged
}

/// Every catalog page must stop producing work once settled.
/// Pages are rendered and ticked the way the host does it, with simulated time.
#[test]
fn every_catalog_page_settles_to_idle_except_documented_defects() {
    let mut non_idle = Vec::new();
    let mut not_converged = Vec::new();
    for item in crate::catalog::get_catalog() {
        let mut root = (item.build)();
        let mut idle = false;
        let mut converged = true;
        // Up to 20 simulated seconds for springs, ripples and curves to finish.
        for _ in 0..20 {
            converged &= host_frame(&mut root, 900.0);
            if !root.tick(1.0) {
                idle = true;
                break;
            }
        }
        if idle {
            // A settled page must stay settled after a fresh layout pass.
            converged &= host_frame(&mut root, 900.0);
            idle = !root.tick(1.0);
        }
        if !converged {
            not_converged.push(item.id);
        }
        if !idle {
            non_idle.push(item.id);
        }
    }
    let unexpected: Vec<_> = non_idle
        .iter()
        .filter(|id| !KNOWN_NON_IDLE.contains(id))
        .collect();
    let fixed: Vec<_> = KNOWN_NON_IDLE
        .iter()
        .filter(|id| !non_idle.contains(id))
        .collect();
    let unexpected_layout: Vec<_> = not_converged
        .iter()
        .filter(|id| !KNOWN_NOT_CONVERGED.contains(id))
        .collect();
    let fixed_layout: Vec<_> = KNOWN_NOT_CONVERGED
        .iter()
        .filter(|id| !not_converged.contains(id))
        .collect();
    assert!(
        fixed_layout.is_empty(),
        "layout now converges; remove from KNOWN_NOT_CONVERGED: {fixed_layout:?}"
    );
    assert!(
        unexpected_layout.is_empty(),
        "pages whose layout did not converge at 900 dp: {unexpected_layout:?}"
    );
    assert!(
        unexpected.is_empty(),
        "pages that never settle (new regression): {unexpected:?}"
    );
    assert!(
        fixed.is_empty(),
        "pages now settle; remove them from KNOWN_NON_IDLE: {fixed:?}"
    );
}

/// Gallery: every page of the registry (the one list desktop and web use)
/// builds, lays out with converged layout at a phone width (360) and a
/// desktop width (1280), and is idle once settled.
#[test]
fn every_registered_page_builds_lays_out_at_360_and_1280_and_is_idle_after_settle() {
    let mut ids = std::collections::HashSet::new();
    let mut failures = Vec::new();
    for page in crate::registry::PAGES {
        assert!(ids.insert(page.id), "duplicate page id {}", page.id);
        assert!(!page.title.is_empty() && !page.category.is_empty());
        for width in [360.0, 1280.0] {
            let mut root = (page.build)();
            let mut converged = true;
            let mut idle = false;
            for _ in 0..20 {
                converged &= host_frame(&mut root, width);
                if !root.tick(1.0) {
                    idle = true;
                    break;
                }
            }
            if idle {
                converged &= host_frame(&mut root, width);
                idle = !root.tick(1.0);
            }
            if !converged || !idle {
                failures.push((page.id, width, converged, idle));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "(page, width, converged, idle): {failures:?}"
    );
}

/// The timers page starts with no timer, updates only when one
/// fires, and leaving it takes every timer out of the queue.
#[test]
fn timers_page_is_idle_at_rest_and_drops_every_timer_when_left() {
    use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
    use std::time::Duration;
    let ms = Duration::from_millis;
    let rt = TestRuntime::new();
    let mut host = HeadlessHost::new(); // becomes the current main handle
    let mut root = crate::demos::animation::timers::build_timers_demo();
    let mut f = Frame::default();
    let mut manager = InteractionManager::new();
    f.draw(&mut root, 900.0);
    assert_eq!(host.time_until_next_timer(), None, "no timer at rest");
    assert!(!root.tick(1.0), "the page is idle at rest");

    f.click(&mut root, &mut manager, "Start 100 ms");
    assert_eq!(host.time_until_next_timer(), Some(ms(100)));
    for _ in 0..3 {
        rt.advance(ms(100));
        let _report = host.drain();
    }
    f.draw(&mut root, 900.0);
    let text = f.joined_text();
    assert!(text.contains("running"), "{text}");
    assert!(text.contains("3 fires"), "{text}");
    f.click(&mut root, &mut manager, "Stop 100 ms");
    assert_eq!(
        host.time_until_next_timer(),
        None,
        "stopping drops the timer"
    );

    f.draw(&mut root, 900.0);
    f.click(&mut root, &mut manager, "One-shot in 500 ms");
    rt.advance(ms(500));
    let _report = host.drain();
    f.draw(&mut root, 900.0);
    assert!(f.joined_text().contains("fired"));

    f.click(&mut root, &mut manager, "Simulate: fails 2 times");
    for _ in 0..40 {
        let _report = host.drain();
        rt.advance(ms(25));
    }
    let _report = host.drain();
    f.draw(&mut root, 900.0);
    let text = f.joined_text();
    assert!(text.contains("Done on attempt 3"), "{text}");
    assert!(text.contains("planned wait 200.00 ms"), "{text}");
    assert_eq!(host.time_until_next_timer(), None);

    f.click(&mut root, &mut manager, "Start 16 ms");
    f.click(&mut root, &mut manager, "Start 1000 ms");
    f.click(&mut root, &mut manager, "Simulate: always fails");
    let _report = host.drain();
    assert!(host.time_until_next_timer().is_some());
    drop(root);
    let _report = host.drain();
    assert_eq!(
        host.time_until_next_timer(),
        None,
        "leaving the page cancels every timer"
    );
}
