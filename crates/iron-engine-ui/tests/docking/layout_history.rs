//! Decision 3: `DockHistory` wired to `DockWorkspaceView` through the real
//! host input path: a divider drag is one undo step, Ctrl+Z undoes it,
//! the controller redoes it, and closing a tab is undone with the same widget.
use crate::support::widgets::center;
use iron_engine_core::docking::{
    DockCommand, DockZone, LayoutChangeReason, PanelId, WorkspaceModel,
};
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{
    docking::{
        DockHistoryController, DockSplitView, DockWorkspaceView, PanelMetadata, PanelRegistry,
    },
    layout::LayoutRect,
    prelude::*,
};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const WIDTH: u32 = 1000;
const HEIGHT: u32 = 600;

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let app = WinitApp::new("Docking", WIDTH, HEIGHT).with_root(root);
        let mut host = Self {
            app,
            now: Instant::now(),
        };
        host.settle();
        host
    }
    fn settle(&mut self) {
        for _ in 0..200 {
            self.frame();
            if !self.step() {
                break;
            }
        }
        self.frame();
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(WIDTH, HEIGHT), "layout rejected");
    }
    fn workspace(&self) -> Option<&DockWorkspaceView> {
        self.app.root_widget()?.downcast_ref::<DockWorkspaceView>()
    }
}

fn find<'a, T: Widget + 'static>(w: &'a dyn Widget, out: &mut Vec<&'a T>) {
    if let Some(found) = w.downcast_ref::<T>() {
        out.push(found);
    }
    for child in w.children() {
        find(child.as_ref(), out);
    }
}

fn workspace(controller: &DockHistoryController) -> Result<DockWorkspaceView, String> {
    let mut model = WorkspaceModel::new();
    let mut registry = PanelRegistry::new();
    let code = PanelId::new("code");
    for (id, title) in [("code", "Código"), ("notes", "Notas"), ("logs", "Logs")] {
        registry.register(
            PanelMetadata::new(PanelId::new(id), title),
            Box::new(Md3Text::new(title)),
        );
    }
    model
        .apply(DockCommand::DockPanel {
            source_panel: code.clone(),
            target_group: None,
            zone: DockZone::CenterTab,
        })
        .map_err(|e| format!("{e:?}"))?;
    model
        .apply(DockCommand::DockPanel {
            source_panel: PanelId::new("notes"),
            target_group: model.find_panel_group(&code).map(|g| g.id),
            zone: DockZone::Right,
        })
        .map_err(|e| format!("{e:?}"))?;
    model
        .apply(DockCommand::DockPanel {
            source_panel: PanelId::new("logs"),
            target_group: model.find_panel_group(&code).map(|g| g.id),
            zone: DockZone::CenterTab,
        })
        .map_err(|e| format!("{e:?}"))?;
    DockWorkspaceView::new(model, registry)
        .with_history(controller.clone())
        .map_err(|e| e.to_string())
}

fn split(host: &Host) -> Option<(f32, LayoutRect)> {
    let mut splits: Vec<&DockSplitView> = Vec::new();
    find(host.app.root_widget()?, &mut splits);
    let split = splits.first()?;
    let rect = host.app.widget_rect(split.id())?;
    Some((split.ratio, split.compute_splitter_rect(rect)))
}

fn drag_divider(host: &mut Host, dx: f32) -> Result<(), String> {
    let (_, bar) = split(host).ok_or("no split")?;
    let start = center(bar);
    host.app.pointer_moved(start);
    host.app.pointer_button(true, 0);
    for step in 1..=4 {
        host.app
            .pointer_moved(LogicalPoint::new(start.x + dx * step as f32 / 4.0, start.y));
    }
    host.app.pointer_button(false, 0);
    host.settle();
    Ok(())
}

#[test]
fn a_divider_drag_is_one_step_undone_by_ctrl_z_and_redone_by_the_controller() -> Result<(), String>
{
    let controller = DockHistoryController::new();
    let mut host = Host::new(workspace(&controller)?);
    let (before, _) = split(&host).ok_or("no split")?;
    assert!(!controller.can_undo().get_untracked());

    drag_divider(&mut host, 100.0)?;
    let (after, _) = split(&host).ok_or("no split")?;
    assert!(after > before + 0.05, "ratio {before} -> {after}");
    let history = host
        .workspace()
        .and_then(|w| w.history())
        .ok_or("no history")?;
    assert_eq!(history.undo_len(), 1, "the four moves are one step");
    assert!(controller.can_undo().get_untracked());
    assert!(matches!(
        controller.last_change().get_untracked(),
        Some(LayoutChangeReason::ResizeSplitWithin { .. })
    ));

    // Ctrl+Z with no focused widget bubbles to the workspace.
    assert!(host.app.inject_key(90, true), "Ctrl+Z was not handled");
    host.settle();
    let (undone, _) = split(&host).ok_or("no split")?;
    assert!((undone - before).abs() < 1e-4, "{undone} != {before}");
    assert!(!controller.can_undo().get_untracked());
    assert!(controller.can_redo().get_untracked());
    assert!(matches!(
        controller.last_change().get_untracked(),
        Some(LayoutChangeReason::Undo(_))
    ));

    // The toolbar button path: queued, run on the next tick.
    assert!(controller.redo());
    host.settle();
    let (redone, _) = split(&host).ok_or("no split")?;
    assert!((redone - after).abs() < 1e-4, "{redone} != {after}");
    assert!(!controller.can_redo().get_untracked());
    Ok(())
}

#[test]
fn closing_a_tab_is_undone_with_the_same_widget() -> Result<(), String> {
    let controller = DockHistoryController::new();
    let mut host = Host::new(workspace(&controller)?);
    let text_id = |host: &Host| -> Option<WidgetId> {
        let mut texts: Vec<&Md3Text> = Vec::new();
        find(host.app.root_widget()?, &mut texts);
        texts.iter().find(|t| t.text() == "Logs").map(|t| t.id())
    };
    let logs_widget = text_id(&host).ok_or("Logs not mounted")?;
    let root = host.app.root_widget_mut().ok_or("no root")?;
    let view = root
        .downcast_mut::<DockWorkspaceView>()
        .ok_or("not a workspace")?;
    let _ = view.close_active_tab().ok_or("nothing closed")?;
    host.settle();
    assert!(text_id(&host).is_none(), "Logs is still on screen");
    assert!(host
        .workspace()
        .is_some_and(|w| !w.model.contains_panel(&PanelId::new("logs"))));
    // close_active_tab is a direct call: the next event/tick records it.
    assert!(controller.can_undo().get_untracked());
    assert!(controller.undo());
    host.settle();
    assert_eq!(
        text_id(&host),
        Some(logs_widget),
        "a different widget came back"
    );
    Ok(())
}
