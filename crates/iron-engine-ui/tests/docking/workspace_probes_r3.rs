//! Probe tests for workspace snapshots.
use iron_engine_core::docking::{NodeIndex, PanelId, WorkspaceModel, WorkspaceSnapshot};
use iron_engine_ui::docking::{DockTabGroup, DockWorkspaceView, PanelRegistry};
use iron_engine_ui::widgets::{Md3InternalWindow, Md3Surface};

/// A scratch directory removed when the test ends, pass or fail.
struct AuditDir(std::path::PathBuf);

impl std::ops::Deref for AuditDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for AuditDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn audit_dir(label: &str) -> Result<AuditDir, Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!(
        "revision3_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir_all(&path)?;
    Ok(AuditDir(path))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn recovers_backup_named_by_writer() -> Result<(), Box<dyn std::error::Error>> {
    let dir = audit_dir("own_backup")?;
    let path = dir.join("workspace.json");
    WorkspaceSnapshot::new(WorkspaceModel::new()).save_atomic(&path)?;
    std::fs::rename(&path, dir.join(".workspace.json.bak.123"))?;
    assert!(
        WorkspaceSnapshot::load(&path).is_ok(),
        "writer's backup must be recovered"
    );
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn does_not_consume_unrelated_backup() -> Result<(), Box<dyn std::error::Error>> {
    let dir = audit_dir("foreign_backup")?;
    let unrelated = dir.join("other.bak");
    WorkspaceSnapshot::new(WorkspaceModel::new()).save_atomic(&unrelated)?;
    let result = WorkspaceSnapshot::load(dir.join("workspace.json"));
    assert!(
        result.is_err() && unrelated.exists(),
        "unrelated backup must not be loaded or moved"
    );
    Ok(())
}

#[test]
fn rebuild_preserves_floating_content() -> Result<(), Box<dyn std::error::Error>> {
    let panel = PanelId::new("editor");
    let mut group = DockTabGroup::new(NodeIndex(1), vec![panel.clone()]);
    group.add_tab_content(panel, Box::new(Md3Surface::default()));
    let mut view = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
        .with_floating_window(
            Md3InternalWindow::new("Editor", 0.0, 0.0, 300.0, 200.0)
                .with_child_box(Box::new(group)),
        );
    view.sync_state_to_model();
    view.rebuild_widget_tree();
    let child = view.floating_windows[0]
        .child
        .as_mut()
        .ok_or("missing child")?;
    let group = child
        .downcast_mut::<iron_engine_ui::docking::DockTabGroup>()
        .ok_or("missing tab group")?;
    assert_eq!(
        group.harvest_contents().len(),
        1,
        "floating content must remain attached"
    );
    Ok(())
}

#[test]
fn flag_is_one_grapheme() {
    assert_eq!(iron_engine_ui::text::grapheme_count("🇧🇷"), 1);
}

#[test]
fn higher_floating_window_occludes_lower_window_text() {
    use iron_engine_ui::core::theme::ThemeManager;
    use iron_engine_ui::core::widget::Widget;
    use iron_engine_ui::layout::engine::LayoutRect;

    let theme = ThemeManager::default();

    // 1. Window 1 fully covered by Window 2
    let win1 = Md3InternalWindow::new("Lower Window", 10.0, 10.0, 150.0, 100.0);
    let win2 = Md3InternalWindow::new("Higher Window", 0.0, 0.0, 300.0, 300.0);

    let view = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
        .with_floating_window(win1)
        .with_floating_window(win2);

    let mut text_commands = Vec::new();
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    view.render_overlay_text(rect, rect, &theme, &mut text_commands);

    let texts: Vec<&str> = text_commands.iter().map(|c| c.text.as_str()).collect();
    assert!(
        !texts.iter().any(|title| title.starts_with("Lower")),
        "lower window text must be occluded by higher window"
    );
    assert!(
        texts.contains(&"Higher Window"),
        "higher window text must be rendered"
    );

    // 2. Windows without overlap: both must emit text
    let win_a = Md3InternalWindow::new("Window A", 10.0, 10.0, 240.0, 100.0);
    let win_b = Md3InternalWindow::new("Window B", 300.0, 10.0, 240.0, 100.0);

    let view_non_overlapping = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
        .with_floating_window(win_a)
        .with_floating_window(win_b);

    let mut text_commands2 = Vec::new();
    view_non_overlapping.render_overlay_text(rect, rect, &theme, &mut text_commands2);

    let texts2: Vec<&str> = text_commands2.iter().map(|c| c.text.as_str()).collect();
    assert!(
        texts2.contains(&"Window A"),
        "non-overlapping Window A must be visible"
    );
    assert!(
        texts2.contains(&"Window B"),
        "non-overlapping Window B must be visible"
    );
}

#[test]
fn editor_edits_by_grapheme_cluster() {
    use iron_engine_ui::widgets::Md3CodeEditor;

    let mut editor = Md3CodeEditor::new();
    editor.insert_text("🇧🇷");
    assert_eq!(editor.cursor_col, 1);
    editor.insert_text("e\u{0301}");
    assert_eq!(editor.cursor_col, 2);
    editor.insert_text("👨‍👩‍👧‍👦");
    assert_eq!(editor.cursor_col, 3);

    editor.backspace();
    assert_eq!(editor.cursor_col, 2);
    assert_eq!(editor.lines()[0], "🇧🇷e\u{0301}");

    editor.backspace();
    assert_eq!(editor.cursor_col, 1);
    assert_eq!(editor.lines()[0], "🇧🇷");

    editor.backspace();
    assert_eq!(editor.cursor_col, 0);
    assert_eq!(editor.lines()[0], "");
}

#[test]
fn native_undock_preserves_siblings_and_rolls_back_or_redocks_same_instance(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::core::coords::LogicalPoint;
    use iron_engine_ui::core::widget::Widget;
    use iron_engine_ui::docking::PanelMetadata;

    let panel_a = PanelId::new("panel_a");
    let panel_b = PanelId::new("panel_b");

    let widget_a = Box::new(Md3Surface::default());
    let widget_b = Box::new(Md3Surface::default());
    let id_a = widget_a.id();
    let id_b = widget_b.id();

    let mut view = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    view.open_or_focus_panel(
        PanelMetadata::new(panel_a.clone(), "Panel A")
            .with_min_size(320.0, 240.0)
            .with_can_close(|_| false),
        widget_a,
    );
    view.open_or_focus_panel(PanelMetadata::new(panel_b.clone(), "Panel B"), widget_b);

    // Requests a native undock of panel_a only
    view.pending_undock_to_native = Some((
        panel_a.clone(),
        "Panel A".to_string(),
        LogicalPoint::new(100.0, 100.0),
    ));

    let (undocked_id, undocked_title, _pos, live_widget) = view
        .take_pending_native_undock()
        .ok_or("expected pending native undock")?;
    let live_widget = live_widget.ok_or("expected live widget instance")?;
    assert_eq!(undocked_id, panel_a);
    assert_eq!(
        live_widget.id(),
        id_a,
        "must extract exact widget_a instance"
    );

    // Checks that panel_b stays mounted in the visual tree with the same instance
    let root_tg = view.tree_widget[0]
        .downcast_ref::<iron_engine_ui::docking::DockTabGroup>()
        .ok_or("expected root tab group")?;
    assert_eq!(root_tg.tabs, vec![panel_b.clone()]);
    assert_eq!(root_tg.children().len(), 1);
    assert_eq!(
        root_tg.children()[0].id(),
        id_b,
        "sibling widget_b must remain mounted"
    );

    // The close/veto policy must reject closing panel_a and return the instance
    let veto_res =
        view.try_close_native_panel(panel_a.clone(), undocked_title.clone(), live_widget);
    let returned_widget = veto_res.err().ok_or("close must be vetoed")?;
    assert_eq!(returned_widget.id(), id_a);

    // Redocking restores the same instance and keeps the metadata
    assert!(view.redock_native_panel(panel_a.clone(), undocked_title, returned_widget));
    let meta_a = view
        .registry
        .get_meta(&panel_a)
        .ok_or("missing panel_a metadata")?;
    assert_eq!(meta_a.min_width, 320.0);
    assert_eq!(meta_a.min_height, 240.0);

    view.harvest_live_widgets();
    let popped_a = view
        .registry
        .pop_widget(&panel_a)
        .ok_or("missing redocked widget_a")?;
    assert_eq!(
        popped_a.id(),
        id_a,
        "redocked widget must retain original WidgetId"
    );
    Ok(())
}

#[test]
fn empty_floating_windows_with_same_title_and_allocator_exhaustion() {
    use iron_engine_core::docking::InvariantError;

    let mut view = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
        .with_floating_window(Md3InternalWindow::new("Editor", 0.0, 0.0, 300.0, 200.0))
        .with_floating_window(Md3InternalWindow::new("Editor", 320.0, 0.0, 300.0, 200.0));

    assert!(view.try_sync_state_to_model().is_ok());
    assert!(view.model.validate().is_ok());
    assert!(view.try_sync_state_to_model().is_ok());
    assert!(view.model.validate().is_ok());

    // Tests protection against allocator exhaustion
    view.model.ensure_next_id_at_least(u32::MAX - 1);
    view.add_floating_window(Md3InternalWindow::new("Overflow", 0.0, 0.0, 200.0, 150.0));
    assert_eq!(
        view.try_sync_state_to_model(),
        Err(InvariantError::NodeIdExhausted)
    );
}

#[test]
fn host_drains_task_queue_and_resets_clock_after_idle() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_arch = "wasm32")]
    use iron_engine_ui::time::Instant;
    use iron_engine_ui::window::app::host_job;
    use iron_engine_ui::window::WinitApp;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;

    let mut app = WinitApp::new("Test Host", 800, 600);
    app.max_tasks_per_cycle = 2;

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_clone = wakes.clone();
    app.set_main_wake_notifier(move || {
        wakes_clone.fetch_add(1, Ordering::SeqCst);
    });

    let handle = app.main_handle();
    for _ in 0..3 {
        handle
            .post(host_job(|host| {
                host.theme_manager_mut().toggle_dark_mode();
            }))
            .map_err(|e| format!("{e:?}"))?;
    }

    // Wake-ups are coalesced by the MainConductor: three tasks queued
    // before a drain cost one event-loop wake-up (it was one per task).
    assert_eq!(wakes.load(Ordering::SeqCst), 1);

    // Simulates resuming after 5 seconds of inactivity
    let after_idle = Instant::now() + Duration::from_secs(5);
    let (dt, _animating) = app.step_frame_with_now(after_idle);
    assert!(
        (dt - (1.0 / 60.0)).abs() < 1e-4,
        "resuming from idle must reset clock to 1/60s instead of jumping, got {dt}"
    );
    assert!(app.redraw_invalidated);

    // With max_tasks_per_cycle = 2, at most 2 tasks run per cycle; the 2 ms
    // budget can cut earlier under load, so what matters is that no cycle
    // passes the limit and the queue ends empty.

    for _ in 0..4 {
        let ran = app.drain_pending_tasks();
        assert!(ran <= 2, "a cycle ran {ran} tasks, limit is 2");
    }
    assert_eq!(app.drain_pending_tasks(), 0);
    Ok(())
}
