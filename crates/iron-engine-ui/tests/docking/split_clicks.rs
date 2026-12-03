//! Clicks in the split docking workspace, through the same host
//! input path (web and desktop: `pointer_moved`/`pointer_button` of
//! `WinitApp`, hit-test by the boxes of the last frame).
//!
//! Cause: the
//! `DockSplitView` registered its entire own area as a hit-test box
//! on layer 5, above all the content of both sides (layer 0). Every
//! click on tabs, close buttons, editors and content of a split
//! workspace went to the divider, which ignored it: dead click.
use crate::support::widgets::center;
use iron_engine_core::docking::{DockCommand, DockZone, PanelId, WorkspaceModel};
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{
    core::telemetry::{EvidenceKind, TelemetryRecorder},
    docking::{
        split_view::SplitterState, DockSplitView, DockTabGroup, DockWorkspaceView, PanelMetadata,
        PanelRegistry,
    },
    layout::LayoutRect,
    prelude::*,
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{cell::Cell, rc::Rc, time::Duration};

const WIDTH: u32 = 1000;
const HEIGHT: u32 = 600;

struct Host {
    app: WinitApp,
    telemetry: TelemetryRecorder,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let telemetry = TelemetryRecorder::new("teste", "0");
        let app = WinitApp::new("Docking", WIDTH, HEIGHT)
            .with_root(root)
            .with_telemetry(telemetry.clone());
        let mut host = Self {
            app,
            telemetry,
            now: Instant::now(),
        };
        host.settle();
        host.telemetry.record_navigation("docking");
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
    fn click(&mut self, at: LogicalPoint) -> (EventResponse, EventResponse) {
        self.app.pointer_moved(at);
        let down = self.app.pointer_button(true, 0);
        let up = self.app.pointer_button(false, 0);
        self.settle();
        (down, up)
    }
    fn workspace(&self) -> Option<&DockWorkspaceView> {
        self.app.root_widget()?.downcast_ref::<DockWorkspaceView>()
    }
    fn dead_clicks(&self) -> usize {
        self.telemetry
            .evidence()
            .iter()
            .filter(|e| e.kind == EvidenceKind::DeadClick)
            .count()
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

/// Like the gallery: "Code" and "Protected" (active) on the left, "Notes"
/// on the right; the right panel is a button counting clicks.
fn split_workspace() -> (DockWorkspaceView, Rc<Cell<u32>>) {
    let mut model = WorkspaceModel::new();
    let mut registry = PanelRegistry::new();
    let code = PanelId::new("code");
    let notes = PanelId::new("notes");
    let protected = PanelId::new("protected");
    registry.register(
        PanelMetadata::new(code.clone(), "Code"),
        Box::new(Md3Text::new("code")),
    );
    let clicks = Rc::new(Cell::new(0));
    let counter = clicks.clone();
    registry.register(
        PanelMetadata::new(notes.clone(), "Notes"),
        Box::new(
            Md3Button::new("Notes action", ButtonVariant::Filled)
                .with_on_click(move || counter.set(counter.get() + 1)),
        ),
    );
    registry.register(
        PanelMetadata::new(protected.clone(), "Protected"),
        Box::new(Md3Text::new("protegido")),
    );
    let _ = model.apply(DockCommand::DockPanel {
        source_panel: code.clone(),
        target_group: None,
        zone: DockZone::CenterTab,
    });
    let _ = model.apply(DockCommand::DockPanel {
        source_panel: notes,
        target_group: model.find_panel_group(&code).map(|g| g.id),
        zone: DockZone::Right,
    });
    let _ = model.apply(DockCommand::DockPanel {
        source_panel: protected,
        target_group: model.find_panel_group(&code).map(|g| g.id),
        zone: DockZone::CenterTab,
    });
    (DockWorkspaceView::new(model, registry), clicks)
}

/// Rect of the tab of `panel` in the group that holds it.
fn tab_rect(host: &Host, panel: &str) -> Option<LayoutRect> {
    let root = host.app.root_widget()?;
    let mut groups: Vec<&DockTabGroup> = Vec::new();
    find(root, &mut groups);
    let group = groups
        .into_iter()
        .find(|g| g.tabs.iter().any(|p| p.as_str() == panel))?;
    let index = group.tabs.iter().position(|p| p.as_str() == panel)?;
    let rect = host.app.widget_rect(group.id())?;
    Some(group.compute_tab_rect(index, group.tab_bar_rect(rect)))
}

fn group_rect(host: &Host, panel: &str) -> Option<LayoutRect> {
    let root = host.app.root_widget()?;
    let mut groups: Vec<&DockTabGroup> = Vec::new();
    find(root, &mut groups);
    let group = groups
        .into_iter()
        .find(|g| g.tabs.iter().any(|p| p.as_str() == panel))?;
    host.app.widget_rect(group.id())
}

fn split_state(host: &Host) -> Option<SplitterState> {
    let mut splits: Vec<&DockSplitView> = Vec::new();
    find(host.app.root_widget()?, &mut splits);
    splits.first().map(|s| s.state)
}

fn split(host: &Host) -> Option<(WidgetId, f32, LayoutRect)> {
    let root = host.app.root_widget()?;
    let mut splits: Vec<&DockSplitView> = Vec::new();
    find(root, &mut splits);
    let split = splits.first()?;
    let rect = host.app.widget_rect(split.id())?;
    Some((split.id(), split.ratio, split.compute_splitter_rect(rect)))
}

fn active_tabs(host: &Host) -> Vec<String> {
    let mut groups: Vec<&DockTabGroup> = Vec::new();
    if let Some(root) = host.app.root_widget() {
        find(root, &mut groups);
    }
    groups
        .iter()
        .filter_map(|g| g.active_tab.as_ref().map(|p| p.as_str().to_owned()))
        .collect()
}

#[test]
fn a_tab_in_a_split_workspace_is_selected_by_a_click() -> Result<(), String> {
    let (view, _) = split_workspace();
    let mut host = Host::new(view);
    assert!(active_tabs(&host).contains(&"protected".to_owned()));
    let tab = tab_rect(&host, "code").ok_or("tab not laid out")?;
    let (down, _) = host.click(center(tab));
    assert_ne!(down, EventResponse::Ignored, "the tab click was dead");
    assert!(
        active_tabs(&host).contains(&"code".to_owned()),
        "{:?}",
        active_tabs(&host)
    );
    assert_eq!(host.dead_clicks(), 0);
    Ok(())
}

#[test]
fn content_on_both_sides_of_the_divider_receives_clicks() -> Result<(), String> {
    let (view, clicks) = split_workspace();
    let mut host = Host::new(view);
    let root = host.app.root_widget().ok_or("no root")?;
    let mut buttons: Vec<&Md3Button> = Vec::new();
    find(root, &mut buttons);
    let button = buttons.first().ok_or("no button")?.id;
    let rect = host.app.widget_rect(button).ok_or("button not laid out")?;
    host.click(center(rect));
    assert_eq!(
        clicks.get(),
        1,
        "the button behind the split was not clicked"
    );
    // The divider only owns its bar: the middle of a pane is not the split.
    let (split_id, _, bar) = split(&host).ok_or("no split")?;
    let pane = LogicalPoint::new(bar.x - 150.0, bar.y + bar.height / 2.0);
    let hit = host.app.hit_test_at(pane);
    assert!(hit.is_some() && hit != Some(split_id), "{hit:?}");
    assert_eq!(host.dead_clicks(), 0);
    Ok(())
}

#[test]
fn the_divider_still_drags_through_the_pointer_path() -> Result<(), String> {
    let (view, _) = split_workspace();
    let mut host = Host::new(view);
    let (split_id, ratio, bar) = split(&host).ok_or("no split")?;
    let start = center(bar);
    assert_eq!(host.app.hit_test_at(start), Some(split_id));
    // The grab area is wider than the 4 dp bar.
    let edge = LogicalPoint::new(bar.x + bar.width + 1.5, start.y);
    assert_eq!(host.app.hit_test_at(edge), Some(split_id));
    host.app.pointer_moved(start);
    assert_ne!(host.app.pointer_button(true, 0), EventResponse::Ignored);
    host.app
        .pointer_moved(LogicalPoint::new(start.x + 60.0, start.y));
    host.app
        .pointer_moved(LogicalPoint::new(start.x + 100.0, start.y));
    host.app.pointer_button(false, 0);
    host.settle();
    let (_, after, _) = split(&host).ok_or("no split")?;
    assert!(after > ratio + 0.05, "ratio {ratio} -> {after}");
    Ok(())
}

#[test]
fn a_tab_drags_out_of_a_split_group_through_the_pointer_path() -> Result<(), String> {
    let (view, _) = split_workspace();
    let mut host = Host::new(view);
    let tab = center(tab_rect(&host, "code").ok_or("tab not laid out")?);
    host.app.pointer_moved(tab);
    host.app.pointer_button(true, 0);
    host.app
        .pointer_moved(LogicalPoint::new(tab.x + 10.0, tab.y + 10.0));
    let dragging = host
        .workspace()
        .is_some_and(|w| w.active_capture_widget().is_some());
    assert!(dragging, "the tab drag did not start");
    // Drop on the right group's centre (CenterTab zone): the panel joins it.
    let target = center(group_rect(&host, "notes").ok_or("notes not laid out")?);
    host.app.pointer_moved(target);
    host.app.pointer_button(false, 0);
    host.settle();
    let root = host.app.root_widget().ok_or("no root")?;
    let mut groups: Vec<&DockTabGroup> = Vec::new();
    find(root, &mut groups);
    let together = groups.iter().any(|g| {
        g.tabs.iter().any(|p| p.as_str() == "code") && g.tabs.iter().any(|p| p.as_str() == "notes")
    });
    assert!(together, "the dragged tab did not dock next to Notes");
    Ok(())
}

/// The divider highlights (resize affordance) only while the pointer is over
/// its grab strip, never while it moves over the panes.
#[test]
fn hover_outside_the_grab_strip_does_not_highlight_the_divider() -> Result<(), String> {
    let (view, _) = split_workspace();
    let mut host = Host::new(view);
    let (_, _, bar) = split(&host).ok_or("no split")?;
    let y = bar.y + bar.height / 2.0;
    host.app.pointer_moved(LogicalPoint::new(bar.x - 150.0, y));
    host.settle();
    assert_eq!(split_state(&host), Some(SplitterState::Normal));
    host.app.pointer_moved(center(bar));
    host.settle();
    assert_eq!(split_state(&host), Some(SplitterState::Hovered));
    host.app.pointer_moved(LogicalPoint::new(bar.x + 150.0, y));
    host.settle();
    assert_eq!(split_state(&host), Some(SplitterState::Normal));
    Ok(())
}

/// A panel docked by dragging it onto another group is announced
/// once to the screen reader, with its title, in the workspace's locale.
#[test]
fn a_panel_docked_by_drag_is_announced_to_the_screen_reader() -> Result<(), String> {
    use iron_engine_core::core::accessibility::take_announcements;
    use iron_engine_core::locale::{Locale, UiStrings};

    let (view, _) = split_workspace();
    let mut host = Host::new(view);
    let tab = center(tab_rect(&host, "code").ok_or("tab not laid out")?);
    host.app.pointer_moved(tab);
    host.app.pointer_button(true, 0);
    host.app
        .pointer_moved(LogicalPoint::new(tab.x + 10.0, tab.y + 10.0));
    let target = center(group_rect(&host, "notes").ok_or("notes not laid out")?);
    host.app.pointer_moved(target);
    host.app.pointer_button(false, 0);
    // Read before the next frame: the host drains the announcer every frame.
    let texts: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    host.settle();

    let expected = UiStrings::of(Locale::EnUs)
        .panel_docked_template
        .replace("{0}", "Code");
    assert!(
        texts.contains(&expected),
        "the docked panel was not announced; expected {expected:?}, got {texts:?}"
    );
    Ok(())
}

/// The docking notice follows the app language, not pt-BR.
#[test]
fn the_dock_notice_is_in_the_app_language() -> Result<(), String> {
    use iron_engine_core::core::accessibility::take_announcements;
    use iron_engine_core::locale::{Locale, UiStrings};

    let (view, _) = split_workspace();
    let mut host = Host::new(view);
    host.app.theme_manager_mut().set_locale_tag("en-US");
    host.settle();
    let tab = center(tab_rect(&host, "code").ok_or("tab not laid out")?);
    host.app.pointer_moved(tab);
    host.app.pointer_button(true, 0);
    host.app
        .pointer_moved(LogicalPoint::new(tab.x + 10.0, tab.y + 10.0));
    let target = center(group_rect(&host, "notes").ok_or("notes not laid out")?);
    host.app.pointer_moved(target);
    host.app.pointer_button(false, 0);
    let texts: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    let expected = UiStrings::of(Locale::EnUs)
        .panel_docked_template
        .replace("{0}", "Code");
    assert!(
        texts.contains(&expected),
        "expected {expected:?}, got {texts:?}"
    );
    Ok(())
}
