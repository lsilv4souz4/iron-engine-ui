//! The radio group, the bottom and side sheets, the confirmation
//! popup, the file drop target, the docking tab group and split view and the
//! idle-lock gate take part in the retained contract. Before, none of them
//! was ever clean, so every frame of a page holding one laid the whole page
//! out again and repainted.
//!
//! Each widget alone settles to frames the paint cache skips whole; and every
//! input it handles and every change made from outside (a controller set by
//! the app, a lock made elsewhere, a timer, a field changed on the mounted
//! widget) is on the next frames exactly as a twin window that paints
//! everything from scratch every frame draws it. The changes from outside
//! are made on a warmed idle tree, where only the widget's own marks reach
//! it (the dispatch marks the target of a handled event, not these).
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3BottomSheet, Md3SideSheet, SheetController, SheetState};
use iron_engine_ui::window::app::FileDragStep;

use crate::retained_twin::Twin;

/// The live window's last frame drew a text containing `needle`, in the page
/// or in the overlay layer (sheets and popups draw there).
fn shows(twin: &Twin, needle: &str) -> bool {
    let (_, text, _, overlay) = twin.live.frame_commands();
    text.iter()
        .chain(overlay.iter())
        .any(|command| command.text.contains(needle))
}

fn column(widget: impl Widget + 'static, below: &str) -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(24.0).with_gap(8.0);
    col.add_child(widget);
    col.add_child(Md3Text::new(below));
    col
}

/// At rest with an open overlay: the frame is painted in layer order (the
/// flat paint cache does not reuse an ordered frame whole, a known limit the
/// gallery guard also allows), so what must hold is that neither the layout
/// nor the tick visit anything.
fn assert_rests_ordered(twin: &mut Twin, what: &str) {
    twin.frames(60);
    twin.settle();
    let clean = twin.live.root_widget().map(|r| r.layout_clean());
    assert_eq!(clean, Some(true), "{what}: the tree never settles clean");
    let idle = twin.live.root_widget().map(|r| r.tick_idle());
    assert_eq!(idle, Some(true), "{what}: the tree never settles idle");
    let (runs, _) = iron_engine_ui::core::dirty::tick_counters();
    twin.frames(10);
    let (after, _) = iron_engine_ui::core::dirty::tick_counters();
    assert_eq!(after, runs, "{what}: ticks ran at rest");
    let clean = twin.live.root_widget().map(|r| r.layout_clean());
    assert_eq!(clean, Some(true), "{what}: not clean after ten frames");
}

// ------------------------------------------------------------ radio group

fn radio_page(controller: RadioGroupController) -> (FlexContainer, WidgetId) {
    let group = Md3RadioGroup::new(
        "R50 flavor",
        ["R50 strawberry", "R50 grape", "R50 lemon"],
        controller,
    );
    let id = group.id;
    (column(group, "R50 below the group"), id)
}

#[test]
fn a_radio_group_alone_rests() {
    let mut twin = Twin::new(|| radio_page(RadioGroupController::new(Some(0))));
    twin.assert_rests("radio group");
}

#[test]
fn a_radio_group_shows_every_input_and_a_selection_made_by_the_app() {
    let controllers = std::cell::RefCell::new(Vec::new());
    let mut twin = Twin::with_motion(false, || {
        let controller = RadioGroupController::new(Some(0));
        controllers.borrow_mut().push(controller.clone());
        radio_page(controller)
    });
    let controllers = controllers.into_inner();
    // Center of the radio of option `i` (rows of 48 dp).
    let row = |twin: &Twin, i: f32| {
        let r = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
        LogicalPoint::new(r.x + 20.0, r.y + 24.0 + i * 48.0)
    };
    let second = row(&twin, 1.0);
    twin.both(|app| {
        app.pointer_moved(second);
    });
    twin.assert_same("radio: hover");
    twin.click(second);
    twin.assert_same("radio: click selects");
    twin.both(|app| {
        app.inject_key_with(40, false, false, false);
    });
    twin.assert_same("radio: arrow down");
    // Off every option: the hover clears.
    let off = LogicalPoint::new(580.0, 390.0);
    twin.both(|app| {
        app.pointer_moved(off);
    });
    twin.assert_same("radio: hover leaves");
    twin.assert_rests("radio after input");
    // The app selects: no event reaches the group.
    twin.outside(&controllers, |c| c.select(Some(1)));
    twin.assert_same("radio: selected by the app");
    twin.assert_rests("radio after the app's selection");
    twin.change_first(|group: &mut Md3RadioGroup| {
        group.options.push("R50 new option".into());
    });
    twin.assert_same("radio: an option added to the mounted group");
    assert!(twin.live_shows("R50 new option"));
}

// ------------------------------------------------------------------ sheets

fn sheet_content(text: Signal<String>) -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(16.0).with_gap(8.0);
    col.add_child(Md3Text::new("R50 content of the sheet"));
    col.add_child(Md3Text::new(text));
    col.add_child(Md3Button::new("R50 action", ButtonVariant::Filled));
    col
}

fn sheet_base() -> FlexContainer {
    let mut base = FlexContainer::col();
    base.style = base
        .style
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Percent(100.0))
        .with_padding_all(24.0);
    base.add_child(Md3Text::new("R50 page under the sheet"));
    base
}

type SheetParts = std::cell::RefCell<Vec<(SheetController, Signal<String>)>>;

fn bottom_page(parts: &SheetParts) -> (Md3BottomSheet, WidgetId) {
    let controller = SheetController::new();
    let text = Signal::new("R50 text initial".to_string());
    parts.borrow_mut().push((controller.clone(), text));
    let sheet = Md3BottomSheet::modal(sheet_base(), sheet_content(text), controller)
        .with_title("R50 sheet");
    let id = sheet.id();
    (sheet, id)
}

fn side_page(parts: &SheetParts) -> (Md3SideSheet, WidgetId) {
    let controller = SheetController::new();
    let text = Signal::new("R50 text initial".to_string());
    parts.borrow_mut().push((controller.clone(), text));
    let sheet =
        Md3SideSheet::modal(sheet_base(), sheet_content(text), controller).with_title("R50 side");
    let id = sheet.id();
    (sheet, id)
}

/// Opened and closed by the app (the controller), a text in the content set
/// by the app, Escape: each on a warmed idle tree.
fn sheet_changes(twin: &mut Twin, parts: &[(SheetController, Signal<String>)], what: &str) {
    let controllers: Vec<SheetController> = parts.iter().map(|p| p.0.clone()).collect();
    let texts: Vec<Signal<String>> = parts.iter().map(|p| p.1).collect();
    twin.assert_rests(&format!("{what}: closed"));
    twin.outside(&controllers, |c| c.set_state(SheetState::Partial));
    twin.assert_same(&format!("{what}: opened by the app"));
    assert!(shows(twin, "R50 content of the sheet"), "{what}: open");
    assert_rests_ordered(twin, &format!("{what}: open"));
    twin.outside(&texts, |t| t.set("R50 text changed".to_string()));
    twin.assert_same(&format!("{what}: content text set by the app"));
    assert!(shows(twin, "R50 text changed"), "{what}: new text");
    assert_rests_ordered(twin, &format!("{what}: open after the text"));
    let action = LogicalPoint::new(300.0, 395.0);
    twin.both(|app| {
        app.pointer_moved(action);
    });
    twin.assert_same(&format!("{what}: hover over the panel"));
    twin.both(|app| {
        app.inject_key_with(27, false, false, false);
    });
    twin.assert_same(&format!("{what}: Escape"));
    twin.outside(&controllers, |c| c.set_state(SheetState::Partial));
    twin.assert_same(&format!("{what}: opened again"));
    twin.outside(&controllers, |c| c.hide());
    twin.assert_same(&format!("{what}: closed by the app"));
    assert!(!shows(twin, "R50 content of the sheet"), "{what}: closed");
    twin.assert_rests(&format!("{what}: closed again"));
}

#[test]
fn a_bottom_sheet_rests_closed_and_open_and_shows_every_change() {
    let parts = SheetParts::default();
    let mut twin = Twin::new(|| bottom_page(&parts));
    sheet_changes(&mut twin, &parts.into_inner(), "bottom sheet");
}

#[test]
fn a_bottom_sheet_slides_and_then_rests() {
    let parts = SheetParts::default();
    let mut twin = Twin::with_motion(false, || bottom_page(&parts));
    sheet_changes(&mut twin, &parts.into_inner(), "bottom sheet (motion)");
}

#[test]
fn a_side_sheet_rests_closed_and_open_and_shows_every_change() {
    let parts = SheetParts::default();
    let mut twin = Twin::new(|| side_page(&parts));
    sheet_changes(&mut twin, &parts.into_inner(), "side sheet");
}

#[test]
fn a_side_sheet_slides_and_then_rests() {
    let parts = SheetParts::default();
    let mut twin = Twin::with_motion(false, || side_page(&parts));
    sheet_changes(&mut twin, &parts.into_inner(), "side sheet (motion)");
}

// -------------------------------------------------------- confirm popup

fn confirm_page() -> (FlexContainer, WidgetId) {
    let popup = Md3ConfirmPopup::new(
        Md3Button::new("R50 delete", ButtonVariant::Filled),
        ConfirmRequest::new("R50 delete?", "R50 this cannot be undone"),
    );
    let id = popup.id();
    (column(popup, "R50 below the button"), id)
}

#[test]
fn a_confirm_popup_rests_and_shows_opening_and_closing() {
    let mut twin = Twin::with_motion(false, confirm_page);
    twin.assert_rests("confirm popup: closed");
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same("confirm popup: hover");
    twin.click(at);
    twin.assert_same("confirm popup: opened");
    assert!(shows(&twin, "R50 delete?"));
    twin.both(|app| {
        app.inject_key_with(27, false, false, false);
    });
    twin.assert_same("confirm popup: Escape");
    assert!(!shows(&twin, "R50 delete?"));
    twin.assert_rests("confirm popup: closed again");
}

// ------------------------------------------------------- file drop target

fn drop_page() -> (FileDropTarget, WidgetId) {
    let mut col = FlexContainer::col();
    col.style = col
        .style
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Percent(100.0))
        .with_padding_all(24.0);
    col.add_child(Md3Text::new("R50 drop here"));
    let target = FileDropTarget::new(col).with_file_extensions(["mp4"]);
    let id = target.id();
    (target, id)
}

#[test]
fn a_file_drop_target_rests_and_shows_a_drag_and_a_refused_drop() {
    let mut twin = Twin::with_motion(false, drop_page);
    twin.assert_rests("file drop: idle");
    let at = Some(LogicalPoint::new(200.0, 200.0));
    twin.both(|app| app.inject_file_drag(FileDragStep::Over(None), at));
    twin.assert_same("file drop: drag enters");
    twin.assert_rests("file drop: highlighted");
    twin.both(|app| app.inject_file_drag(FileDragStep::Left, at));
    twin.assert_same("file drop: drag leaves");
    twin.both(|app| {
        app.inject_file_drag(FileDragStep::Over(None), at);
        app.inject_file_drag(FileDragStep::Dropped("R50 note.txt".into()), at);
        app.flush_file_drop();
    });
    twin.assert_same("file drop: a refused file");
    twin.assert_rests("file drop: refused notice");
    let away = LogicalPoint::new(100.0, 100.0);
    twin.click(away);
    twin.assert_same("file drop: the notice cleared by a click");
    twin.assert_rests("file drop: after the notice");
}

// Needs the `docking` feature of the facade.
#[cfg(feature = "docking")]
mod docking {
    use super::*;
    use iron_engine_ui::docking::{DockSplitView, DockTabGroup};
    use iron_engine_ui::docking_model::{NodeIndex, PanelId, SplitAxis};

    // ---------------------------------------------------- docking tab group

    fn tabs_page() -> (FlexContainer, WidgetId) {
        let (a, b) = (PanelId::new("r50-a"), PanelId::new("r50-b"));
        let mut group = DockTabGroup::new(NodeIndex(1), vec![a.clone(), b.clone()]);
        group.set_title(a.clone(), "R50 first");
        group.set_title(b.clone(), "R50 second");
        group.add_tab_content(a, Box::new(Md3Text::new("R50 content A")));
        group.add_tab_content(b, Box::new(Md3Text::new("R50 content B")));
        let id = group.id();
        // In a box, so the group is the first child of the root.
        let mut root = FlexContainer::col();
        root.style = root
            .style
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0));
        root.add_child(group);
        (root, id)
    }

    #[test]
    fn a_dock_tab_group_rests_and_shows_hover_selection_and_titles() {
        let mut twin = Twin::new(tabs_page);
        twin.assert_rests("tab group");
        let r = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
        let first = LogicalPoint::new(r.x + 40.0, r.y + 12.0);
        let second = LogicalPoint::new(r.x + 160.0, r.y + 12.0);
        twin.both(|app| {
            app.pointer_moved(first);
        });
        twin.assert_same("tab group: hover a tab");
        // Down into the content: the bar answers `Ignored`, the hover clears.
        twin.both(|app| {
            app.pointer_moved(LogicalPoint::new(r.x + 40.0, r.y + 200.0));
        });
        twin.assert_same("tab group: hover leaves the bar");
        twin.both(|app| {
            app.pointer_moved(second);
            app.pointer_button(true, 0);
            app.pointer_button(false, 0);
        });
        twin.assert_same("tab group: the second tab selected");
        assert!(twin.live_shows("R50 content B"));
        twin.assert_rests("tab group after input");
        twin.change_first(|group: &mut DockTabGroup| {
            group.set_title(PanelId::new("r50-a"), "R50 renamed");
        });
        twin.assert_same("tab group: a title set on the mounted group");
        assert!(twin.live_shows("R50 ren"), "the new title, cut to the tab");
    }

    // ---------------------------------------------------- docking split view

    fn split_page() -> (DockSplitView, WidgetId) {
        let split = DockSplitView::new(
            SplitAxis::Horizontal,
            Box::new(Md3Text::new("R50 left")),
            Box::new(Md3Text::new("R50 right")),
        );
        let id = split.id();
        (split, id)
    }

    #[test]
    fn a_dock_split_view_rests_and_shows_hover_and_drag() {
        let mut twin = Twin::new(split_page);
        twin.assert_rests("split view");
        let bar = twin.center();
        // A move onto the divider answers `Ignored` and changes its color.
        twin.both(|app| {
            app.pointer_moved(bar);
        });
        twin.assert_same("split view: hover the divider");
        twin.both(|app| {
            app.pointer_button(true, 0);
            app.pointer_moved(LogicalPoint::new(bar.x - 120.0, bar.y));
            app.pointer_button(false, 0);
        });
        twin.assert_same("split view: divider dragged");
        twin.assert_rests("split view after the drag");
    }
}

// --------------------------------------------------------- idle-lock gate

#[cfg(feature = "security")]
mod gate {
    use super::*;
    use iron_engine_ui::security::{
        AttemptGuard, AttemptPolicy, IdleLock, Md3IdleLockGate, Md3LockScreen,
    };
    use std::time::Duration;

    fn gate_page(locks: &std::cell::RefCell<Vec<IdleLock>>) -> (FlexContainer, WidgetId) {
        let lock = IdleLock::new(Some(Duration::from_secs(60)));
        locks.borrow_mut().push(lock.clone());
        let unlock = lock.clone();
        let screen = Md3LockScreen::new(
            AttemptGuard::new(AttemptPolicy::default()),
            |s| s == "1234",
            move || unlock.unlock(),
        );
        let gate = Md3IdleLockGate::new(lock, Md3Text::new("R50 content protected"), screen);
        let id = gate.id();
        (column(gate, "R50 below the gate"), id)
    }

    #[test]
    fn an_idle_lock_gate_rests_with_its_timer_armed() {
        let locks = std::cell::RefCell::new(Vec::new());
        let mut twin = Twin::new(|| gate_page(&locks));
        twin.assert_rests("idle-lock gate");
        assert!(twin.live_shows("R50 content protected"));
    }

    #[test]
    fn an_idle_lock_gate_shows_a_lock_made_elsewhere_and_the_deadline() {
        let locks = std::cell::RefCell::new(Vec::new());
        let mut twin = Twin::new(|| gate_page(&locks));
        let locks = locks.into_inner();
        twin.assert_rests("gate: open");
        // "Lock now" elsewhere on the page: no event reaches the gate.
        twin.outside(&locks, IdleLock::lock);
        twin.assert_same("gate: locked by the app");
        assert!(!twin.live_shows("R50 content protected"));
        twin.assert_rests("gate: locked");
        twin.outside(&locks, IdleLock::unlock);
        twin.assert_same("gate: unlocked by the app");
        assert!(twin.live_shows("R50 content protected"));
        twin.assert_rests("gate: open again");
        // A short timeout: the gate arms its timer in the next tick, and the
        // timer firing at the deadline shows the lock screen.
        twin.outside(&locks, |l| l.set_timeout(Some(Duration::from_millis(40))));
        twin.frames(1);
        std::thread::sleep(Duration::from_millis(120));
        // Both gates armed their timer on the thread's current conductor
        // (the window created last, the fresh one): it drains first here, as
        // an app with one window drains its own before the frame.
        twin.both(|app| {
            app.drain_pending_tasks();
        });
        twin.assert_same("gate: the deadline passed");
        assert!(!twin.live_shows("R50 content protected"), "locked by time");
        assert!(locks.iter().all(IdleLock::is_locked));
        twin.assert_rests("gate: locked by time");
    }
}
