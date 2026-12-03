//! Probe tests for the engine UI and docking APIs.
use iron_engine_core::docking::{NodeIndex, PanelId, SplitAxis, WorkspaceModel};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::css::CssContext;
use iron_engine_ui::docking::{DockSplitView, DockTabGroup, DockWorkspaceView, PanelRegistry};
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::widgets::{Md3InternalWindow, Md3Surface};
use iron_engine_ui::window::WinitApp;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[test]
fn same_titles_keep_distinct_floating_ids() {
    let a = DockTabGroup::new(NodeIndex(1), vec![PanelId::new("a")]);
    let b = DockTabGroup::new(NodeIndex(2), vec![PanelId::new("b")]);
    let mut view = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
        .with_floating_window(
            Md3InternalWindow::new("Editor", 0.0, 0.0, 300.0, 200.0).with_child_box(Box::new(a)),
        )
        .with_floating_window(
            Md3InternalWindow::new("Editor", 320.0, 0.0, 300.0, 200.0).with_child_box(Box::new(b)),
        );
    view.sync_state_to_model();
    assert!(
        view.model.validate().is_ok(),
        "first sync must be valid: {:?}",
        view.model.validate()
    );
    view.sync_state_to_model();
    assert!(
        view.model.validate().is_ok(),
        "second sync must retain distinct ids: {:?}",
        view.model.validate()
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn exported_sender_wakes_consumer() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = WinitApp::new("wake", 320, 240);
    let wakes = Arc::new(AtomicUsize::new(0));
    let observed = wakes.clone();
    app.set_main_wake_notifier(move || {
        observed.fetch_add(1, Ordering::SeqCst);
    });
    let received = Arc::new(AtomicUsize::new(0));
    let job_received = received.clone();
    // The handle is Send: post from a worker thread.
    let handle = app.main_handle();
    std::thread::spawn(move || {
        handle.post(move |_ctx| {
            job_received.store(42, Ordering::SeqCst);
        })
    })
    .join()
    .map_err(|_| "worker panicked")?
    .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "public handle must wake consumer"
    );
    assert_eq!(app.drain_pending_tasks(), 1);
    assert_eq!(received.load(Ordering::SeqCst), 42);
    Ok(())
}

#[test]
fn splitter_matches_constrained_child_geometry() -> Result<(), Box<dyn std::error::Error>> {
    let mut split = DockSplitView::new(
        SplitAxis::Horizontal,
        Box::new(Md3Surface::default()),
        Box::new(Md3Surface::default()),
    )
    .with_ratio(0.5)
    .with_min_sizes(800.0, 80.0);
    let mut engine = LayoutEngine::new();
    let node = split.layout(&mut engine, &CssContext::new(1000.0, 600.0));
    engine.compute_layout(node, 1000.0, 600.0)?;
    let children = engine.layout_children(node).to_vec();
    let left = engine
        .get_layout_rect(children[0], iron_engine_ui::layout::Point::ZERO)
        .ok_or("missing child")?;
    let divider = split.compute_splitter_rect(LayoutRect::new(0.0, 0.0, 1000.0, 600.0));
    assert!(
        (left.x + left.width - divider.x).abs() < 0.1,
        "left edge ends at {}, divider is at {}",
        left.x + left.width,
        divider.x
    );
    Ok(())
}
