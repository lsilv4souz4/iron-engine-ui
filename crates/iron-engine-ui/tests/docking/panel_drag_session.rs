//! A dock tab dragged out of its group is a drag session of the core: the
//! interaction manager routes it, each workspace answers with the zone under
//! the pointer as a `DropHint`, and the source decides what a release over
//! nothing does from `DragEnd`. These tests drive the whole gesture through
//! an `InteractionManager`, as a window does.

use crate::support::Frame;
use iron_engine_core::docking::{DockNode, NodeIndex, PanelId, TabGroupModel, WorkspaceModel};
use iron_engine_ui::core::coords::LogicalPoint;
use iron_engine_ui::core::drag_drop::{
    drag_active, drag_data, drag_hint, drag_source, drag_target,
};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::{Widget, WidgetId};
use iron_engine_ui::docking::host::{
    apply_dock_move, find_workspace, take_dock_move_notice, take_pending_dock_move,
};
use iron_engine_ui::docking::{DockPanelDrag, DockWorkspaceView, PanelMetadata, PanelRegistry};
use iron_engine_ui::layout::engine::LayoutRect;
use iron_engine_ui::prelude::*;

const W: f32 = 800.0;
const H: f32 = 600.0;

/// A workspace whose one tab group docks `panels`, each titled with its name.
fn workspace(panels: &[&str]) -> DockWorkspaceView {
    let mut model = WorkspaceModel::new();
    let (first, rest) = panels.split_first().unwrap_or((&"main", &[]));
    let mut group = TabGroupModel::new(NodeIndex(1), PanelId::new(*first));
    group
        .tabs
        .extend(rest.iter().map(|name| PanelId::new(*name)));
    model.root = Some(DockNode::Tabs(group));
    model.ensure_next_id_at_least(10);
    let mut registry = PanelRegistry::new();
    for name in panels {
        registry.register(
            PanelMetadata::new(PanelId::new(*name), *name),
            Box::new(Md3Text::new(format!("{name} content"))),
        );
    }
    DockWorkspaceView::new(model, registry)
}

/// One window: a tree, its interaction manager and its last frame.
struct Window {
    root: Box<dyn Widget>,
    manager: InteractionManager,
    frame: Frame,
}

impl Window {
    fn new(root: Box<dyn Widget>) -> Self {
        let mut window = Self {
            root,
            manager: InteractionManager::new(),
            frame: Frame::default(),
        };
        window.draw();
        window
    }
    fn draw(&mut self) {
        self.frame = Frame::draw(&mut self.root, W, H);
    }
    fn down(&mut self, at: LogicalPoint) {
        let f = &self.frame;
        self.manager
            .on_pointer_down(at, 0, &f.hits, &mut self.root, &f.boxes);
    }
    fn mv(&mut self, at: LogicalPoint) {
        let f = &self.frame;
        self.manager
            .on_cursor_moved(at, &f.hits, &mut self.root, &f.boxes);
    }
    fn up(&mut self, at: LogicalPoint) {
        let f = &self.frame;
        self.manager
            .on_pointer_up(at, 0, &f.hits, &mut self.root, &f.boxes);
        self.draw();
    }
    /// Where the tab titled `title` is drawn.
    fn tab(&self, title: &str) -> Result<LogicalPoint, String> {
        self.frame
            .text
            .iter()
            .find(|t| t.text.as_str() == title)
            .map(|t| LogicalPoint::new(t.x + 4.0, t.baseline_y - 4.0))
            .ok_or_else(|| format!("no tab titled {title}"))
    }
    /// Presses the tab `title` and moves well past the drag threshold, to
    /// `to`: the tab starts the session.
    fn drag_tab(&mut self, title: &str, to: LogicalPoint) -> Result<(), String> {
        let at = self.tab(title)?;
        self.down(at);
        self.mv(LogicalPoint::new(at.x + 2.0, at.y + 30.0));
        if !drag_active() {
            return Err("the tab did not start a drag session".into());
        }
        self.mv(to);
        Ok(())
    }
    fn workspace(&self, id: WidgetId) -> Result<&DockWorkspaceView, String> {
        find_workspace(self.root.as_ref(), id).ok_or_else(|| "workspace missing".to_string())
    }
}

fn group_of(ws: &DockWorkspaceView, panel: &str) -> Option<NodeIndex> {
    ws.model
        .find_panel_group(&PanelId::new(panel))
        .map(|group| group.id)
}

#[test]
fn a_tab_dragged_onto_an_edge_of_its_group_docks_there_and_the_session_paints_the_zone(
) -> Result<(), String> {
    let ws = workspace(&["alpha", "beta"]);
    let ws_id = ws.id();
    let mut window = Window::new(Box::new(ws));
    let right = LogicalPoint::new(W - 40.0, H / 2.0);
    window.drag_tab("alpha", right)?;

    // The workspace is the source; the payload is the panel.
    assert_eq!(drag_source(), Some(ws_id));
    let panel = drag_data()
        .and_then(|data| data.get::<DockPanelDrag>().map(|drag| drag.panel.clone()))
        .ok_or("the payload is a DockPanelDrag")?;
    assert_eq!(panel, PanelId::new("alpha"));
    assert_eq!(
        window
            .workspace(ws_id)?
            .panel_drag()
            .map(|d| d.panel.clone()),
        Some(panel)
    );
    // The tab group under the pointer answers, with the zone as its hint.
    let target = drag_target().ok_or("a target took the panel")?;
    assert_ne!(target, ws_id, "the group answers, not the workspace");
    let hint = drag_hint().ok_or("the target gave the zone")?;
    assert!(
        hint.rect().x >= W / 2.0,
        "the right half: {:?}",
        hint.rect()
    );
    // The session paints it, with no overlay of the workspace's own.
    window.draw();
    assert!(window.frame.overlay_instances.is_empty());
    let (mut instances, mut text) = (Vec::new(), Vec::new());
    InteractionManager::paint_drag_preview(
        window.root.as_ref(),
        &window.frame.boxes,
        &ThemeManager::default(),
        LayoutRect::new(0.0, 0.0, W, H),
        &mut instances,
        &mut text,
    );
    assert!(!instances.is_empty(), "the zone and the chip are painted");

    window.up(right);
    assert!(!drag_active());
    let ws = window.workspace(ws_id)?;
    assert!(ws.panel_drag().is_none());
    let (alpha, beta) = (group_of(ws, "alpha"), group_of(ws, "beta"));
    assert!(alpha.is_some() && beta.is_some());
    assert_ne!(alpha, beta, "alpha docked in a group of its own");
    Ok(())
}

#[test]
fn a_tab_released_over_its_own_group_floats_the_panel() -> Result<(), String> {
    let ws = workspace(&["alpha"]);
    let ws_id = ws.id();
    let mut window = Window::new(Box::new(ws));
    let centre = LogicalPoint::new(W / 2.0, H / 2.0);
    window.drag_tab("alpha", centre)?;
    // Its own group is no place to drop it: no target.
    assert_eq!(drag_target(), None);
    window.up(centre);
    assert!(!drag_active());
    let ws = window.workspace(ws_id)?;
    assert_eq!(ws.model.floating.len(), 1, "released over nothing: floats");
    assert!(ws.pending_undock_to_native.is_none());
    Ok(())
}

#[test]
fn a_tab_released_outside_the_window_tears_off_where_the_host_opens_windows() -> Result<(), String>
{
    // No host opens windows: the panel floats inside.
    let ws = workspace(&["alpha"]);
    let ws_id = ws.id();
    let mut window = Window::new(Box::new(ws));
    let away = LogicalPoint::new(W + 200.0, H / 2.0);
    window.drag_tab("alpha", away)?;
    assert_eq!(drag_target(), None);
    window.up(away);
    let ws = window.workspace(ws_id)?;
    assert_eq!(ws.model.floating.len(), 1);
    assert!(ws.pending_undock_to_native.is_none());

    // A desktop host: `DragEnd::outside` asks for a window of its own.
    iron_engine_ui::core::host_window::set_native_windows_supported(true);
    let ws = workspace(&["alpha"]);
    let ws_id = ws.id();
    let mut window = Window::new(Box::new(ws));
    let result = window.drag_tab("alpha", away);
    window.up(away);
    iron_engine_ui::core::host_window::set_native_windows_supported(false);
    result?;
    let ws = window.workspace(ws_id)?;
    let (panel, _, at) = ws
        .pending_undock_to_native
        .clone()
        .ok_or("a native undock was requested")?;
    assert_eq!(panel, PanelId::new("alpha"));
    assert_eq!(at, away, "at the release point");
    assert!(ws.model.floating.is_empty());
    Ok(())
}

#[test]
fn a_tab_dropped_on_another_workspace_moves_there_with_its_widget() -> Result<(), String> {
    let (left, right) = (workspace(&["alpha", "gamma"]), workspace(&["beta"]));
    let (left_id, right_id) = (left.id(), right.id());
    let mut row = FlexContainer::new(
        FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0)),
    );
    for ws in [left, right] {
        let mut cell = FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(50.0))
                .with_height(CssValue::Percent(100.0)),
        );
        cell.add_child(ws);
        row.add_child(cell);
    }
    let mut window = Window::new(Box::new(row));
    let right_box = *window
        .frame
        .boxes
        .get(&right_id)
        .ok_or("the right workspace has a box")?;
    assert!(right_box.x >= W / 2.0 - 1.0, "laid out side by side");
    let over = LogicalPoint::new(right_box.x + right_box.width - 30.0, H / 2.0);
    window.drag_tab("alpha", over)?;
    let target = drag_target().ok_or("the other workspace took the panel")?;
    assert_ne!(target, left_id);
    assert!(drag_hint().is_some());

    let _ = take_dock_move_notice();
    window.up(over);
    assert!(!drag_active());
    // The source recorded the move; the host is told and applies it.
    assert!(take_dock_move_notice(), "the host is told");
    let request = take_pending_dock_move(window.root.as_mut()).ok_or("a pending move")?;
    assert_eq!(request.source, left_id);
    assert_eq!(request.landing.workspace, right_id);
    assert!(take_pending_dock_move(window.root.as_mut()).is_none());
    apply_dock_move(window.root.as_mut(), None, &request).map_err(|e| e.to_string())?;
    assert!(group_of(window.workspace(left_id)?, "alpha").is_none());
    let right = window.workspace(right_id)?;
    assert!(group_of(right, "alpha").is_some());
    assert_ne!(group_of(right, "alpha"), group_of(right, "beta"));
    Ok(())
}

#[test]
fn a_window_that_loses_the_focus_cancels_the_tab_drag() -> Result<(), String> {
    let ws = workspace(&["alpha", "beta"]);
    let ws_id = ws.id();
    let mut window = Window::new(Box::new(ws));
    window.drag_tab("alpha", LogicalPoint::new(W - 40.0, H / 2.0))?;
    let boxes = window.frame.boxes.clone();
    assert!(window.manager.window_deactivated(&mut window.root, &boxes));
    assert!(!drag_active());
    let ws = window.workspace(ws_id)?;
    assert!(ws.panel_drag().is_none());
    assert_eq!(group_of(ws, "alpha"), group_of(ws, "beta"), "nothing moved");
    assert!(ws.model.floating.is_empty());
    Ok(())
}

// ------------------------------------------------------------ keyboard move

use crate::support::{key, KeyDsl, DOWN, ENTER, ESCAPE, RIGHT};
use iron_engine_ui::core::accessibility::take_announcements;
use iron_engine_ui::core::drag_drop::{drag_mode, DragMode};
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::locale::{fill, Locale, UiStrings};

impl Window {
    /// A key through the window's interaction manager.
    fn key(&mut self, event: &DomEvent) -> Vec<String> {
        let f = &self.frame;
        self.manager
            .dispatch_keyboard_event(event, &mut self.root, &f.hits, &f.boxes);
        self.draw();
        take_announcements().into_iter().map(|a| a.text).collect()
    }
    /// Focuses the bar of the tab `title` and starts its keyboard move
    /// with Ctrl+Shift+M.
    fn pick_up(&mut self, title: &str) -> Result<Vec<String>, String> {
        let at = self.tab(title)?;
        self.down(at);
        self.up(at);
        let _ = take_announcements();
        let said = self.key(&KeyDsl::press("Ctrl+Shift+M")?);
        if drag_mode() != Some(DragMode::Keyboard) {
            return Err("Ctrl+Shift+M did not start a keyboard move".into());
        }
        Ok(said)
    }
    /// Steps with the arrow `code` until the session announces `place`.
    fn walk_to(&mut self, code: u32, place: &str) -> Result<(), String> {
        let want = fill(strings().drag_over_target_template, &[place]);
        let mut heard = Vec::new();
        for _ in 0..40 {
            let said = self.key(&key(code));
            if said.contains(&want) {
                return Ok(());
            }
            heard.extend(said);
        }
        Err(format!("never announced {want:?}; heard {heard:?}"))
    }
}

fn strings() -> &'static UiStrings {
    UiStrings::of(Locale::default())
}

#[test]
fn a_tab_moved_with_the_keyboard_docks_on_the_place_chosen_and_each_place_is_announced(
) -> Result<(), String> {
    let ws = workspace(&["alpha", "beta"]);
    let ws_id = ws.id();
    let mut window = Window::new(Box::new(ws));
    let said = window.pick_up("alpha")?;
    let picked = fill(strings().drag_picked_up_template, &["alpha"]);
    assert!(said.contains(&picked), "pick-up announced: {said:?}");
    // The first places: the sides of the group, each named.
    let first = window.key(&key(RIGHT));
    assert_eq!(
        first,
        [fill(
            strings().drag_over_target_template,
            &[fill(strings().dock_place_left_template, &["alpha"]).as_str()]
        )]
    );
    window.walk_to(
        RIGHT,
        &fill(strings().dock_place_right_template, &["alpha"]),
    )?;
    assert!(drag_target().is_some(), "a place is the session's target");
    let said = window.key(&key(ENTER));
    assert!(!drag_active());
    assert!(
        said.contains(&fill(strings().panel_docked_template, &["alpha"])),
        "the dock is announced: {said:?}"
    );
    let ws = window.workspace(ws_id)?;
    assert_ne!(group_of(ws, "alpha"), group_of(ws, "beta"), "split apart");
    assert!(ws.panel_drag().is_none());
    Ok(())
}

#[test]
fn a_keyboard_move_floats_the_panel_or_is_cancelled_by_escape() -> Result<(), String> {
    let ws = workspace(&["alpha", "beta"]);
    let ws_id = ws.id();
    let mut window = Window::new(Box::new(ws));
    window.pick_up("alpha")?;
    window.walk_to(DOWN, strings().dock_place_float)?;
    let said = window.key(&key(ESCAPE));
    assert!(!drag_active());
    assert!(said.contains(&fill(strings().drag_cancelled_template, &["alpha"])));
    let ws = window.workspace(ws_id)?;
    assert_eq!(group_of(ws, "alpha"), group_of(ws, "beta"), "nothing moved");
    assert!(ws.model.floating.is_empty());

    window.pick_up("alpha")?;
    window.walk_to(DOWN, strings().dock_place_float)?;
    let said = window.key(&key(ENTER));
    assert!(said.contains(&fill(strings().panel_floated_template, &["alpha"])));
    let ws = window.workspace(ws_id)?;
    assert_eq!(ws.model.floating.len(), 1, "alpha floats");
    Ok(())
}

#[test]
fn the_tab_menu_moves_a_panel_into_another_workspace_by_keyboard() -> Result<(), String> {
    let (left, right) = (workspace(&["alpha", "gamma"]), workspace(&["beta"]));
    let (left_id, right_id) = (left.id(), right.id());
    let mut row = FlexContainer::new(
        FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0)),
    );
    for ws in [left, right] {
        let mut cell = FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(50.0))
                .with_height(CssValue::Percent(100.0)),
        );
        cell.add_child(ws);
        row.add_child(cell);
    }
    let mut window = Window::new(Box::new(row));
    // The context menu of the tab, by keyboard: Shift+F10, then its last
    // item ("Move Panel").
    let at = window.tab("alpha")?;
    window.down(at);
    window.up(at);
    window.key(&KeyDsl::press("Shift+F10")?);
    window.key(&key(crate::support::END));
    window.key(&key(ENTER));
    assert_eq!(
        drag_mode(),
        Some(DragMode::Keyboard),
        "the menu item starts the keyboard move"
    );

    window.walk_to(RIGHT, &fill(strings().dock_place_tab_template, &["beta"]))?;
    let _ = take_dock_move_notice();
    let said = window.key(&key(ENTER));
    assert!(!drag_active());
    assert!(take_dock_move_notice(), "the host is told");
    let request = take_pending_dock_move(window.root.as_mut()).ok_or("a pending move")?;
    assert_eq!(request.landing.workspace, right_id);
    apply_dock_move(window.root.as_mut(), None, &request).map_err(|e| e.to_string())?;
    let said: Vec<String> = said
        .into_iter()
        .chain(take_announcements().into_iter().map(|a| a.text))
        .collect();
    assert!(said.contains(&fill(strings().panel_docked_template, &["alpha"])));
    assert!(group_of(window.workspace(left_id)?, "alpha").is_none());
    let right = window.workspace(right_id)?;
    assert_eq!(
        group_of(right, "alpha"),
        group_of(right, "beta"),
        "a tab of beta"
    );
    Ok(())
}
