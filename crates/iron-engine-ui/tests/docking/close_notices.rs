//! Close notices in the dock: a closed panel tells its ancestors up to the
//! workspace, and a component inside a panel that announces a close reaches
//! the workspace through the host frame.
use iron_engine_core::core::close::{
    announce_close, on_close_notice, remove_close_observer, CloseNotice, CloseReach, CloseReason,
};
use iron_engine_core::docking::{DockCommand, DockZone, PanelId, WorkspaceModel};
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    docking::{DockWorkspaceView, PanelMetadata, PanelRegistry},
    prelude::*,
};
use std::cell::RefCell;
use std::rc::Rc;

const WIDTH: u32 = 1000;
const HEIGHT: u32 = 600;

type Seen = Rc<RefCell<Vec<(Option<String>, CloseReason)>>>;

fn workspace(seen: &Seen, reach: Option<CloseReach>) -> Result<DockWorkspaceView, String> {
    let mut model = WorkspaceModel::new();
    let mut registry = PanelRegistry::new();
    for (id, title) in [("code", "Code"), ("logs", "Logs")] {
        registry.register(
            PanelMetadata::new(PanelId::new(id), title),
            Box::new(Md3Text::new(title)),
        );
    }
    if let Some(reach) = reach {
        registry.set_close_reach(PanelId::new("logs"), reach);
    }
    let code = PanelId::new("code");
    model
        .apply(DockCommand::DockPanel {
            source_panel: code.clone(),
            target_group: None,
            zone: DockZone::CenterTab,
        })
        .map_err(|e| format!("{e:?}"))?;
    model
        .apply(DockCommand::DockPanel {
            source_panel: PanelId::new("logs"),
            target_group: model.find_panel_group(&code).map(|g| g.id),
            zone: DockZone::CenterTab,
        })
        .map_err(|e| format!("{e:?}"))?;
    let mut view = DockWorkspaceView::new(model, registry);
    let sink = seen.clone();
    view.on_close_notice(move |n| sink.borrow_mut().push((n.key.clone(), n.reason)));
    Ok(view)
}

fn host(view: DockWorkspaceView) -> WinitApp {
    let mut app = WinitApp::new("Docking", WIDTH, HEIGHT).with_root(view);
    assert!(app.build_main_scene(WIDTH, HEIGHT));
    app
}

fn view(app: &mut WinitApp) -> Result<&mut DockWorkspaceView, String> {
    app.root_widget_mut()
        .and_then(|r| r.downcast_mut::<DockWorkspaceView>())
        .ok_or_else(|| "not a workspace".to_owned())
}

#[test]
fn closing_a_panel_reaches_the_dock_with_its_id() -> Result<(), String> {
    let seen = Seen::default();
    let global = Rc::new(RefCell::new(0));
    let count = global.clone();
    let observer = on_close_notice(move |_| *count.borrow_mut() += 1);
    let mut app = host(workspace(&seen, None)?);
    let closed = view(&mut app)?.close_active_tab().ok_or("nothing closed")?;
    assert_eq!(
        *seen.borrow(),
        vec![(Some(closed.as_str().to_owned()), CloseReason::User)]
    );
    assert_eq!(*global.borrow(), 1, "application observers see it once");
    remove_close_observer(observer);
    Ok(())
}

#[test]
fn parent_reach_stops_before_the_dock() -> Result<(), String> {
    let seen = Seen::default();
    let mut app = host(workspace(&seen, Some(CloseReach::Parent))?);
    let closed = view(&mut app)?.close_active_tab().ok_or("nothing closed")?;
    assert_eq!(closed.as_str(), "logs");
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
    Ok(())
}

#[test]
fn a_component_inside_a_panel_reaches_the_dock() -> Result<(), String> {
    let seen = Seen::default();
    let mut app = host(workspace(&seen, None)?);
    let mut texts = Vec::new();
    fn find(w: &dyn Widget, out: &mut Vec<WidgetId>) {
        if w.downcast_ref::<Md3Text>().is_some() {
            out.push(w.id());
        }
        w.visit_children(&mut |c| find(c, out));
    }
    find(app.root_widget().ok_or("no root")?, &mut texts);
    let inner = *texts.first().ok_or("no mounted text")?;
    announce_close(CloseNotice::new(inner, CloseReason::Programmatic));
    assert!(app.build_main_scene(WIDTH, HEIGHT));
    assert_eq!(*seen.borrow(), vec![(None, CloseReason::Programmatic)]);
    Ok(())
}

/// A panel that panics in layout once armed.
#[derive(Debug)]
struct Bomb {
    inner: Md3Text,
    armed: Rc<std::cell::Cell<bool>>,
}

#[allow(clippy::panic)]
impl Widget for Bomb {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn layout(
        &mut self,
        engine: &mut iron_engine_ui::layout::LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        if self.armed.get() {
            panic!("panel exploded");
        }
        self.inner.laid_out(engine, ctx)
    }
    fn render(
        &self,
        rect: iron_engine_ui::layout::LayoutRect,
        clip: iron_engine_ui::layout::LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.inner.render(rect, clip, theme, out);
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "catch_unwind: a panic aborts on wasm32"
)]
fn a_failing_panel_becomes_a_card_and_the_dock_hears_it() -> Result<(), String> {
    let seen = Seen::default();
    let armed = Rc::new(std::cell::Cell::new(false));
    let mut model = WorkspaceModel::new();
    let mut registry = PanelRegistry::new().with_failure_boundaries(true);
    let bomb = Bomb {
        inner: Md3Text::new("Bomb"),
        armed: armed.clone(),
    };
    let cleaned = Rc::new(std::cell::Cell::new(0));
    let count = cleaned.clone();
    let lease = iron_engine_ui::guardian::hold(
        iron_engine_ui::guardian::OwnerId(bomb.id().0),
        "bomb socket",
        move || count.set(count.get() + 1),
    );
    registry.register(
        PanelMetadata::new(PanelId::new("bomb"), "Bomb"),
        Box::new(bomb),
    );
    model
        .apply(DockCommand::DockPanel {
            source_panel: PanelId::new("bomb"),
            target_group: None,
            zone: DockZone::CenterTab,
        })
        .map_err(|e| format!("{e:?}"))?;
    let mut view = DockWorkspaceView::new(model, registry);
    let sink = seen.clone();
    view.on_close_notice(move |n| sink.borrow_mut().push((n.key.clone(), n.reason)));
    let mut app = host(view);

    armed.set(true);
    for _ in 0..4 {
        assert!(app.build_main_scene(WIDTH, HEIGHT));
    }
    assert_eq!(
        cleaned.get(),
        1,
        "the guardian released what the panel held"
    );
    assert_eq!(
        *seen.borrow(),
        vec![(Some("Bomb".to_owned()), CloseReason::Failure)]
    );
    let failures: Vec<&Md3FailureBoundary> = {
        fn find<'a>(w: &'a dyn Widget, out: &mut Vec<&'a Md3FailureBoundary>) {
            if let Some(b) = w.downcast_ref::<Md3FailureBoundary>() {
                out.push(b);
            }
            w.visit_children(&mut |c| find(c, out));
        }
        let mut out = Vec::new();
        find(app.root_widget().ok_or("no root")?, &mut out);
        out
    };
    assert!(failures.first().is_some_and(|b| b.failed().is_some()));
    drop(lease);
    Ok(())
}

/// A notice from a component in another window reaches its own
/// ancestors. The queue is one per thread and the main window took it whole:
/// the source was not in its tree, and the dock that holds it heard nothing.
#[test]
fn a_notice_from_another_window_reaches_its_own_dock() -> Result<(), String> {
    use iron_engine_core::core::close::deliver_close_notices_to;
    let seen = Seen::default();
    let mut other = host(workspace(&seen, None)?);
    let dock = other.root_widget_mut().ok_or("dock")?;
    // A leaf inside the dock: the first child all the way down.
    let mut source = dock.id();
    let mut node: &dyn Widget = dock.as_ref();
    while let Some(child) = node.children().first() {
        source = child.id();
        node = child.as_ref();
    }
    let mut main =
        Box::new(FlexContainer::col().with_child(Md3Text::new("Main window"))) as Box<dyn Widget>;
    announce_close(CloseNotice::new(source, CloseReason::Programmatic).with_key("window"));
    let delivered = deliver_close_notices_to(&mut [main.as_mut(), dock.as_mut()]);
    assert_eq!(delivered, 1);
    assert_eq!(
        *seen.borrow(),
        vec![(Some("window".to_owned()), CloseReason::Programmatic)]
    );
    Ok(())
}

/// A close the model refuses announces nothing. The model drops
/// "logs" behind the view's back, so its tab is still mounted but no longer
/// in the model; the close must not reach observers as if it had happened.
#[test]
fn a_close_the_model_refuses_announces_nothing() -> Result<(), String> {
    let seen = Seen::default();
    let mut app = host(workspace(&seen, None)?);
    let logs = PanelId::new("logs");
    let dock = view(&mut app)?;
    dock.model
        .apply(DockCommand::ClosePanel {
            panel: logs.clone(),
        })
        .map_err(|e| format!("{e:?}"))?;
    dock.model.focused_panel = Some(logs);
    assert!(dock.close_active_tab().is_none());
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
    Ok(())
}
