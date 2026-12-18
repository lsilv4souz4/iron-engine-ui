//! Tests for docking zone layout.
use iron_engine_core::docking::{DockZone, WorkspaceSnapshot};
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{core::widget::RenderOutput, layout::LayoutEngine, prelude::*};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{
    cell::Cell,
    collections::HashMap,
    rc::Rc,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    time::Duration,
};
#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    boxes: HashMap<WidgetId, LayoutRect>,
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
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut self.boxes,
            ),
        );
    }
}
#[derive(Debug)]
struct PaintProbe {
    root: FlexContainer,
    paints: Rc<Cell<usize>>,
    ticks: Rc<Cell<usize>>,
}
impl Widget for PaintProbe {
    fn id(&self) -> WidgetId {
        self.root.id()
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        self.root.layout(e, c)
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.root.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.root.children_mut()
    }
    fn tick(&mut self, _: f32) -> bool {
        self.ticks.set(self.ticks.get() + 1);
        false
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
fn nested_adaptive_layout_is_final_in_first_host_call_without_painting_or_ticking_intermediate_states(
) {
    let requested = Signal::new(640.0_f32);
    let width = requested;
    let mut inner = AdaptiveBox::new(400.0);
    inner.style.width = CssValue::Percent(100.0);
    inner.style.flex_shrink = 0.0;
    let a = Md3Button::new("A", ButtonVariant::Filled);
    let a_id = a.id();
    let b = Md3Button::new("B", ButtonVariant::Filled);
    let b_id = b.id();
    inner.add_child(a);
    inner.add_child(b);
    let mut outer = AdaptiveBox::new(500.0);
    outer.style.max_width = CssValue::Percent(100.0);
    outer.style.flex_shrink = 0.0;
    outer.add_child(inner);
    let wrapper = StateObserver::new(outer, |_| {})
        .with_layout_input(move || width.get(), |w, v| w.style.width = CssValue::Dp(v));
    let mut parent = FlexContainer::col();
    parent.style.width = CssValue::Percent(100.0);
    parent.add_child(wrapper);
    let paints = Rc::new(Cell::new(0));
    let ticks = Rc::new(Cell::new(0));
    let mut root: Box<dyn Widget> = Box::new(PaintProbe {
        root: parent,
        paints: paints.clone(),
        ticks: ticks.clone(),
    });
    let mut f = Frame::default();
    for (index, w) in [320.0, 640.0, 280.0, 960.0].into_iter().enumerate() {
        requested.set(w);
        f.draw(&mut root, 1000.0, 600.0);
        assert!(f.engine.stabilization.converged);
        assert!(f.engine.stabilization.solves <= 4);
        assert_eq!(paints.get(), index + 1);
        assert_eq!(ticks.get(), 0);
        if w < 400.0 {
            assert!(f.boxes[&b_id].y > f.boxes[&a_id].y);
        } else {
            assert!(f.boxes[&b_id].x > f.boxes[&a_id].x);
        }
    }
}
/// The status bar docks at the very bottom of the scaffold, below the
/// workspace content and the bottom navigation, across the whole width.
#[test]
fn scaffold_docks_status_bar_below_content_and_navigation() -> Result<(), &'static str> {
    let content = Md3Text::new("Workspace");
    let content_id = content.id();
    let label = Md3Text::new("Ln 1, Col 1");
    let label_id = label.id();
    let mut scaffold = Md3AdaptiveScaffold::new(vec![NavigationItem::new(
        "Home",
        md3_icons::Md3IconPaths::HOME,
        true,
    )])
    .with_status_bar(
        Md3StatusBar::new()
            .with_leading(StatusItem::widget(label))
            .with_trailing(StatusItem::text("UTF-8")),
    )
    .with_content(content);
    scaffold.style_mut().height = CssValue::Dp(320.0);
    let bar_id = scaffold
        .status_bar()
        .map(Widget::id)
        .ok_or("no status bar")?;
    let mut root: Box<dyn Widget> = Box::new(scaffold);
    let mut f = Frame::default();
    for width in [1000.0, 360.0, 700.0] {
        for _ in 0..3 {
            f.draw(&mut root, width, 320.0);
            root.update_layout_boxes(&f.boxes);
        }
        let bar = f.boxes[&bar_id];
        let content = f.boxes[&content_id];
        assert_eq!(bar.height, 24.0, "{width}");
        assert_eq!((bar.x, bar.width), (0.0, width), "{width}: full width");
        assert_eq!(bar.y + bar.height, 320.0, "{width}: at the very bottom");
        assert!(
            content.y + content.height <= bar.y,
            "{width}: {content:?} {bar:?}"
        );
        assert!(f.boxes[&label_id].width > 0.0, "{width}: text measured");
        let scaffold = root.as_any().downcast_ref::<Md3AdaptiveScaffold>();
        let trailing = scaffold
            .and_then(Md3AdaptiveScaffold::status_bar)
            .and_then(|b| b.children().get(2))
            .and_then(|region| region.children().first())
            .map(|text| f.boxes[&text.id()]);
        assert!(
            trailing.is_some_and(|t| t.width > 10.0 && t.x + t.width <= width - 7.5),
            "{width}: trailing text {trailing:?}"
        );
        let scaffold = root.as_any().downcast_ref::<Md3AdaptiveScaffold>();
        let nav = scaffold.and_then(|s| s.navigation_item_bounds(f.boxes[&root.id()], 0));
        let nav = nav.unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
        if width < 600.0 {
            // The bottom navigation sits right above the bar; the content above both.
            assert!((nav.y + nav.height - bar.y).abs() < 0.5, "{nav:?} {bar:?}");
            assert!(
                content.y + content.height <= nav.y + 0.5,
                "{content:?} {nav:?}"
            );
        } else {
            assert!(content.x >= 84.0, "{width}: content beside the rail/drawer");
        }
    }
    Ok(())
}

/// With `with_hide_when_compact` the bar leaves the compact layout and
/// the bottom navigation goes back to the bottom edge.
#[test]
fn scaffold_status_bar_hides_when_compact() {
    let mut scaffold = Md3AdaptiveScaffold::new(vec![NavigationItem::new(
        "Home",
        md3_icons::Md3IconPaths::HOME,
        true,
    )])
    .with_content(Md3Text::new("Workspace"))
    .with_status_bar(
        Md3StatusBar::new()
            .with_hide_when_compact(true)
            .with_leading(StatusItem::text("Ready")),
    );
    scaffold.style_mut().height = CssValue::Dp(320.0);
    let mut root: Box<dyn Widget> = Box::new(scaffold);
    let mut f = Frame::default();
    for _ in 0..3 {
        f.draw(&mut root, 360.0, 320.0);
        root.update_layout_boxes(&f.boxes);
    }
    let scaffold = root.as_any().downcast_ref::<Md3AdaptiveScaffold>();
    assert_eq!(
        scaffold
            .and_then(Md3AdaptiveScaffold::status_bar)
            .map(Md3StatusBar::is_hidden),
        Some(true)
    );
    let nav = scaffold.and_then(|s| s.navigation_item_bounds(f.boxes[&root.id()], 0));
    assert_eq!(nav.map(|n| n.y + n.height), Some(320.0));
}

#[test]
fn scaffold_reserves_correct_navigation_space_in_first_paint_after_every_resize() {
    let content = Md3Text::new("Content");
    let id = content.id();
    let mut scaffold = Md3AdaptiveScaffold::new(vec![NavigationItem::new(
        "Home",
        md3_icons::Md3IconPaths::HOME,
        true,
    )])
    .with_content(content);
    scaffold.style_mut().height = CssValue::Dp(320.0);
    let mut root: Box<dyn Widget> = Box::new(StateObserver::new(scaffold, |_| {}));
    let mut f = Frame::default();
    for width in [700.0, 360.0, 1000.0, 400.0] {
        f.draw(&mut root, width, 320.0);
        assert!(f.engine.stabilization.converged);
        let r = f.boxes[&id];
        if width < 600.0 {
            assert_eq!(r.x, 0.0);
            assert!(r.y + r.height <= 248.0);
        } else {
            assert_eq!(r.x, if width < 840.0 { 84.0 } else { 200.0 });
        }
        assert!(!root.tick(0.0), "no corrective frame should remain pending");
    }
}
#[derive(Debug)]
struct Oscillator {
    id: WidgetId,
    width: f32,
}
impl Widget for Oscillator {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn prepare_layout(&mut self, _: &HashMap<WidgetId, LayoutRect>) -> bool {
        self.width = if self.width == 100.0 { 200.0 } else { 100.0 };
        true
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        e.create_flex_node(
            &FlexDivStyle::col()
                .with_width(CssValue::Dp(self.width))
                .with_height(CssValue::Dp(40.0)),
            c,
        )
        .unwrap_or_else(|_| e.fallback_leaf_node())
    }
    fn render(
        &self,
        r: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        p: &mut Vec<GpuPrimitiveInstance>,
    ) {
        p.push(GpuPrimitiveInstance {
            bounds: r.to_array(),
            ..Default::default()
        });
    }
}
#[test]
fn oscillation_is_bounded_reported_and_never_painted_as_a_valid_frame() {
    let mut root: Box<dyn Widget> = Box::new(Oscillator {
        id: WidgetId::next(),
        width: 100.0,
    });
    let mut f = Frame::default();
    f.draw(&mut root, 400.0, 400.0);
    assert!(!f.engine.stabilization.converged);
    assert_eq!(f.engine.stabilization.solves, 16);
    assert!(f.p.is_empty());
    assert!(f.boxes.is_empty());
}
fn workspace() -> Result<(DockWorkspaceView, WidgetId, WidgetId), String> {
    let mut model = WorkspaceModel::new();
    let mut registry = PanelRegistry::new();
    let a = Md3Text::new("Live A");
    let a_id = a.id();
    let b = Md3Text::new("Live B");
    let b_id = b.id();
    registry.register(PanelMetadata::new(PanelId::new("a"), "A"), Box::new(a));
    registry.register(
        PanelMetadata::new(PanelId::new("b"), "B").with_can_close(|_| false),
        Box::new(b),
    );
    for name in ["a", "b"] {
        model
            .apply(DockCommand::DockPanel {
                source_panel: PanelId::new(name),
                target_group: model.find_panel_group(&PanelId::new("a")).map(|g| g.id),
                zone: DockZone::CenterTab,
            })
            .map_err(|e| e.to_string())?;
    }
    Ok((DockWorkspaceView::new(model, registry), a_id, b_id))
}
#[derive(Clone)]
struct MemoryStorage {
    snapshot: Arc<Mutex<WorkspaceSnapshot>>,
    calls: Arc<AtomicUsize>,
}
impl WorkspaceStorage for MemoryStorage {
    fn save(&self, snapshot: &WorkspaceSnapshot) -> Result<(), String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.snapshot.lock().map_err(|e| e.to_string())? = snapshot.clone();
        Ok(())
    }
    fn load(&self) -> Result<WorkspaceSnapshot, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.snapshot
            .lock()
            .map(|s| s.clone())
            .map_err(|e| e.to_string())
    }
}
fn notify(view: &mut DockWorkspaceView) -> mpsc::Receiver<()> {
    let (send, receive) = mpsc::channel();
    view.set_wakeup_notifier(Arc::new(move || {
        let _ = send.send(());
    }));
    receive
}
fn completion(view: &mut DockWorkspaceView, receive: &mpsc::Receiver<()>) -> Result<(), String> {
    receive
        .recv_timeout(Duration::from_secs(3))
        .map_err(|e| e.to_string())?;
    view.tick(0.0);
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn persistence_runs_only_on_tick_not_layout_and_roundtrip_retains_live_widgets(
) -> Result<(), String> {
    let (mut view, a_id, b_id) = workspace()?;
    let store = MemoryStorage {
        snapshot: Arc::new(Mutex::new(view.live_snapshot())),
        calls: Arc::new(AtomicUsize::new(0)),
    };
    let c = DockPersistenceController::new(store.clone());
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let receive = notify(&mut view);
    assert!(c.save());
    assert!(!c.load());
    let mut e = LayoutEngine::new();
    view.layout(&mut e, &CssContext::new(640.0, 400.0));
    assert_eq!(store.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        c.status(),
        PersistenceStatus::Queued(PersistenceAction::Save)
    );
    view.tick(0.0);
    completion(&mut view, &receive)?;
    assert_eq!(c.status(), PersistenceStatus::Saved);
    assert!(!view.tick(0.0));
    let mut changed = view.model.clone();
    let group = changed
        .find_panel_group(&PanelId::new("a"))
        .ok_or("group")?
        .id;
    changed
        .apply(DockCommand::ReorderTab {
            group_id: group,
            from: 0,
            to: 1,
        })
        .map_err(|e| e.to_string())?;
    view.restore_layout(changed).map_err(|e| e.to_string())?;
    assert!(c.load());
    view.tick(0.0);
    completion(&mut view, &receive)?;
    assert_eq!(c.status(), PersistenceStatus::Restored);
    view.harvest_live_widgets();
    let ids: Vec<_> = ["a", "b"]
        .into_iter()
        .filter_map(|id| view.registry.get(&PanelId::new(id)).map(|w| w.id()))
        .collect();
    assert!(ids.contains(&a_id) && ids.contains(&b_id));
    assert_eq!(store.calls.load(Ordering::SeqCst), 2);
    Ok(())
}
struct BlockedStorage {
    snapshot: WorkspaceSnapshot,
    entered: mpsc::SyncSender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}
impl WorkspaceStorage for BlockedStorage {
    fn save(&self, _: &WorkspaceSnapshot) -> Result<(), String> {
        Err("read-only test storage".into())
    }
    fn load(&self) -> Result<WorkspaceSnapshot, String> {
        self.entered.send(()).map_err(|e| e.to_string())?;
        self.release
            .lock()
            .map_err(|e| e.to_string())?
            .recv()
            .map_err(|e| e.to_string())?;
        Ok(self.snapshot.clone())
    }
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "blocks waiting for a worker thread; wasm32 has no threads"
)]
fn slow_restore_does_not_block_layout_or_overwrite_newer_workspace_changes() -> Result<(), String> {
    let (mut view, _, _) = workspace()?;
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, wait) = mpsc::channel();
    let store = BlockedStorage {
        snapshot: view.live_snapshot(),
        entered,
        release: Mutex::new(wait),
    };
    let c = DockPersistenceController::new(store);
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let done = notify(&mut view);
    assert!(c.load());
    view.tick(0.0);
    entry
        .recv_timeout(Duration::from_secs(3))
        .map_err(|e| e.to_string())?;
    // This returns while the worker is deliberately blocked. No sleeps/time threshold.
    assert!(!view.tick(0.0));
    let mut e = LayoutEngine::new();
    view.layout(&mut e, &CssContext::new(640.0, 400.0));
    let mut changed = view.model.clone();
    let group = changed
        .find_panel_group(&PanelId::new("a"))
        .ok_or("group")?
        .id;
    changed
        .apply(DockCommand::ReorderTab {
            group_id: group,
            from: 0,
            to: 1,
        })
        .map_err(|e| e.to_string())?;
    view.restore_layout(changed.clone())
        .map_err(|e| e.to_string())?;
    release.send(()).map_err(|e| e.to_string())?;
    completion(&mut view, &done)?;
    assert!(matches!(c.status(), PersistenceStatus::Error(_)));
    assert_eq!(view.model, changed);
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "blocks waiting for a worker thread; wasm32 has no threads"
)]
fn detached_controller_rejects_late_results_and_two_workspaces_cannot_share_it(
) -> Result<(), String> {
    let (mut first, _, _) = workspace()?;
    let (mut second, _, _) = workspace()?;
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, wait) = mpsc::channel();
    let c = DockPersistenceController::new(BlockedStorage {
        snapshot: first.live_snapshot(),
        entered,
        release: Mutex::new(wait),
    });
    first
        .attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    assert!(second.attach_persistence(c.clone()).is_err());
    let done = notify(&mut first);
    assert!(c.load());
    first.tick(0.0);
    entry
        .recv_timeout(Duration::from_secs(3))
        .map_err(|e| e.to_string())?;
    drop(first);
    assert_eq!(c.status(), PersistenceStatus::Cancelled);
    assert!(
        second.attach_persistence(c.clone()).is_err(),
        "cannot reuse a controller while its old worker is still running"
    );
    assert!(!c.save());
    release.send(()).map_err(|e| e.to_string())?;
    done.recv_timeout(Duration::from_secs(3))
        .map_err(|e| e.to_string())?;
    let before = second.model.clone();
    second.tick(0.0);
    assert_eq!(second.model, before);
    assert_eq!(c.status(), PersistenceStatus::Cancelled);
    Ok(())
}
#[test]
fn restoring_layout_cannot_silently_remove_protected_panel() -> Result<(), String> {
    let (mut view, _, _) = workspace()?;
    let before = view.model.clone();
    let mut omitted = before.clone();
    omitted
        .apply(DockCommand::ClosePanel {
            panel: PanelId::new("b"),
        })
        .map_err(|e| e.to_string())?;
    assert!(matches!(
        view.restore_layout(omitted),
        Err(iron_engine_ui::docking::RestoreLayoutError::RemovesLivePanel(_))
    ));
    assert_eq!(view.model, before);
    assert!(view.registry.get_meta(&PanelId::new("b")).is_some());
    Ok(())
}
#[test]
fn file_storage_rejects_path_components_before_filesystem_access() {
    for (app, file) in [
        ("../outside", "workspace.json"),
        ("App", "../file"),
        ("App", "C:\\file"),
        ("", "file"),
    ] {
        assert!(FileWorkspaceStorage::for_app(app, file).is_err());
    }
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn native_host_task_queue_wakes_for_background_persistence_without_polling() -> Result<(), String> {
    let (mut view, _, _) = workspace()?;
    let storage = MemoryStorage {
        snapshot: Arc::new(Mutex::new(view.live_snapshot())),
        calls: Arc::new(AtomicUsize::new(0)),
    };
    let c = DockPersistenceController::new(storage);
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let mut app = WinitApp::new("headless host", 640, 400).with_root(view);
    let (send, receive) = mpsc::channel();
    app.set_main_wake_notifier(move || {
        let _ = send.send(());
    });
    assert!(c.save());
    app.step_frame_with_now(Instant::now());
    receive
        .recv_timeout(Duration::from_secs(3))
        .map_err(|e| e.to_string())?;
    assert_eq!(app.drain_pending_tasks(), 1);
    // While the save keeps the tree ticking, a job's result is applied by the
    // next paced tick (one display refresh), not by an extra immediate tick.
    let start = Instant::now();
    app.step_frame_with_now(start + Duration::from_millis(20));
    assert_eq!(c.status(), PersistenceStatus::Saved);
    // One display refresh later nothing runs.
    assert!(!app.step_frame_with_now(start + Duration::from_millis(40)).1);
    Ok(())
}
#[test]
fn scroll_offset_is_clamped_before_first_paint_after_content_shrinks() {
    let height = Signal::new(900.0_f32);
    let h = height;
    let mut content = FlexContainer::col();
    content.style.flex_shrink = 0.0;
    content.add_child(Md3Text::new("Top"));
    let content_id = content.id();
    let content = StateObserver::new(content, |_| {})
        .with_layout_input(move || h.get(), |w, v| w.style.height = CssValue::Dp(v));
    let scroll = Md3ScrollView::new(content);
    let scroll_id = scroll.id();
    let mut root: Box<dyn Widget> = Box::new(scroll);
    let mut f = Frame::default();
    f.draw(&mut root, 400.0, 300.0);
    root.dispatch_event_to_target(
        scroll_id,
        &iron_engine_ui::js::events::DomEvent::new(
            iron_engine_ui::js::events::DomEventKind::KeyDown {
                key_code: 35,
                ctrl: false,
                shift: false,
                alt: false,
            },
        ),
        LayoutRect::new(0.0, 0.0, 400.0, 300.0),
    );
    f.draw(&mut root, 400.0, 300.0);
    assert!(f.boxes[&content_id].y < 0.0);
    height.set(100.0);
    f.draw(&mut root, 400.0, 300.0);
    assert_eq!(f.boxes[&content_id].y, 0.0);
    assert!(f.engine.stabilization.converged);
    assert!(f
        .text
        .iter()
        .any(|t| t.text == "Top" && t.baseline_y >= 0.0));
}
#[test]
fn plain_floating_widget_is_registered_before_snapshot_and_survives_repeated_restore(
) -> Result<(), String> {
    let (view, _, _) = workspace()?;
    let text = Md3Text::new("Floating live content");
    let id = text.id();
    let mut view = view.with_floating_window(
        Md3InternalWindow::new("Inspector", 20.0, 40.0, 260.0, 180.0).with_child(text),
    );
    let snapshot = view.live_snapshot();
    assert_eq!(snapshot.model.all_panels().len(), 3);
    fn contains_id(w: &dyn Widget, id: WidgetId) -> bool {
        w.id() == id
            || w.children()
                .iter()
                .any(|child| contains_id(child.as_ref(), id))
    }
    for _ in 0..3 {
        view.restore_layout(snapshot.model.clone())
            .map_err(|e| e.to_string())?;
        assert_eq!(view.floating_windows.len(), 1);
        assert!(contains_id(&view.floating_windows[0], id));
        let mut commands = Vec::new();
        view.render_overlay_text(
            LayoutRect::new(0.0, 0.0, 640.0, 500.0),
            LayoutRect::new(0.0, 0.0, 640.0, 500.0),
            &ThemeManager::default(),
            &mut commands,
        );
        assert!(
            commands.iter().any(|c| c.text == "Floating live content"),
            "restored direct content must still be painted, not just remain in a hidden subtree"
        );
        assert!(view.model.validate().is_ok());
    }
    Ok(())
}
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn invalid_storage_snapshot_reports_error_and_next_request_can_recover() -> Result<(), String> {
    let (mut view, _, _) = workspace()?;
    let mut snapshot = view.live_snapshot();
    snapshot.version = u32::MAX;
    let storage = MemoryStorage {
        snapshot: Arc::new(Mutex::new(snapshot)),
        calls: Arc::new(AtomicUsize::new(0)),
    };
    let c = DockPersistenceController::new(storage.clone());
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let done = notify(&mut view);
    let before = view.model.clone();
    assert!(c.load());
    view.tick(0.0);
    completion(&mut view, &done)?;
    assert!(matches!(c.status(), PersistenceStatus::Error(_)));
    assert!(!c.is_busy());
    assert_eq!(view.model, before);
    assert!(c.save());
    view.tick(0.0);
    completion(&mut view, &done)?;
    assert_eq!(c.status(), PersistenceStatus::Saved);
    assert_eq!(
        storage.snapshot.lock().map_err(|e| e.to_string())?.version,
        iron_engine_core::docking::CURRENT_VERSION
    );
    Ok(())
}
#[test]
fn stable_direct_panel_id_restores_layout_in_a_fresh_workspace_instance() -> Result<(), String> {
    let (first, _, _) = workspace()?;
    let mut first = first.with_floating_window(
        Md3InternalWindow::new("Inspector", 20.0, 40.0, 260.0, 180.0)
            .with_panel_id(PanelId::new("inspector"))
            .with_child(Md3Text::new("First session")),
    );
    let saved = first.live_snapshot();
    drop(first);
    let (second, _, _) = workspace()?;
    let content = Md3Text::new("New session live widget");
    let id = content.id();
    let mut second = second.with_floating_window(
        Md3InternalWindow::new("Inspector", 100.0, 100.0, 300.0, 200.0)
            .with_panel_id(PanelId::new("inspector"))
            .with_child(content),
    );
    second
        .restore_layout(saved.model)
        .map_err(|e| e.to_string())?;
    assert_eq!(second.floating_windows.len(), 1);
    assert_eq!(second.floating_windows[0].x, 20.0);
    assert_eq!(
        second.floating_windows[0].child.as_ref().map(|w| w.id()),
        Some(id)
    );
    assert!(second.model.validate().is_ok());
    Ok(())
}
/// The status text shown through `status_signal` follows the layout
/// locale of the bound workspace (before, it was always the pt-BR `Display`).
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn persistence_status_text_follows_the_layout_locale() -> Result<(), String> {
    use iron_engine_ui::locale::{Locale, UiStrings};
    let (mut view, _, _) = workspace()?;
    let (entered, _entry) = mpsc::sync_channel(1);
    let (_release, wait) = mpsc::channel();
    let store = BlockedStorage {
        snapshot: view.live_snapshot(),
        entered,
        release: Mutex::new(wait),
    };
    let c = DockPersistenceController::new(store);
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let receive = notify(&mut view);
    let mut e = LayoutEngine::new();
    let english = CssContext::new(640.0, 400.0).with_locale(Locale::EnUs);
    view.layout(&mut e, &english);
    let en = UiStrings::of(Locale::EnUs);
    assert_eq!(c.status_signal().get(), en.persistence_idle);
    assert!(c.save());
    assert_eq!(c.status_signal().get(), en.persistence_queued);
    view.tick(0.0);
    completion(&mut view, &receive)?;
    let failed = PersistenceStatus::Error("read-only test storage".into());
    assert_eq!(c.status(), failed);
    assert_eq!(c.status_signal().get(), failed.to_string_in(Locale::EnUs));
    // Switching the language rewrites the message on screen.
    let mut e = LayoutEngine::new();
    view.layout(
        &mut e,
        &CssContext::new(640.0, 400.0).with_locale(Locale::FrFr),
    );
    assert_eq!(c.status_signal().get(), failed.to_string_in(Locale::FrFr));
    assert_ne!(
        failed.to_string_in(Locale::FrFr),
        failed.to_string_in(Locale::EnUs)
    );
    Ok(())
}
