//! Shared overlay core. `Md3Modal`,
//! `Md3BottomSheet`, `Md3SideSheet`, `Md3NavigationDrawer` and `Md3Popover`
//! use the same focus trap, scrim, routing and "light dismiss":
//! Tab wraps around inside the overlay, focus returns on close and Escape or a
//! click outside closes.

use crate::support;
use crate::support::widgets::hit_at;
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use support::*;

use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    DrawerController, DrawerEntry, Md3BottomSheet, Md3NavigationDrawer, Md3Popover, Md3SideSheet,
    ModalController, NavDestination, PopoverController, SheetController,
};
use md3_icons::Md3IconPaths;

const W: f32 = 800.0;
const H: f32 = 600.0;

/// Content with two buttons; returns it and the buttons' ids.
fn form() -> (FlexContainer, WidgetId, WidgetId) {
    let ok = Md3Button::new("Apply", ButtonVariant::Filled);
    let cancel = Md3Button::new("Cancel", ButtonVariant::Text);
    let ids = (ok.id, cancel.id);
    (
        FlexContainer::new(FlexDivStyle::col().with_gap(8.0))
            .with_child(ok)
            .with_child(cancel),
        ids.0,
        ids.1,
    )
}

fn full(child: impl Widget + 'static) -> Box<dyn Widget> {
    Box::new(
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0))
                .with_padding(40.0, 0.0, 0.0, 40.0),
        )
        .with_child(child),
    )
}

/// Ticks and draws until the tree rests.
fn run(root: &mut Box<dyn Widget>) -> Result<Frame, String> {
    for _ in 0..600 {
        let active = root.tick(FRAME);
        let frame = Frame::draw(root, W, H);
        if !active {
            return Ok(frame);
        }
    }
    Err("did not settle in 600 frames".into())
}

/// Like [`run`], with an explicit theme (the library default is en-US).
fn run_with(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Result<Frame, String> {
    for _ in 0..600 {
        let active = root.tick(FRAME);
        let frame = Frame::draw_with(root, W, H, theme);
        if !active {
            return Ok(frame);
        }
    }
    Err("did not settle in 600 frames".into())
}

/// A Portuguese (pt-BR) theme, for the tests about the translation itself.
fn portuguese() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("pt-BR");
    theme
}

/// Clicks at a point through the hit test, like the host does.
fn click_at(root: &mut Box<dyn Widget>, frame: &Frame, x: f32, y: f32) -> Result<(), String> {
    let target = hit_at(frame, x, y).ok_or("nothing at the point")?;
    let rect = frame
        .boxes
        .get(&target)
        .copied()
        .unwrap_or(LayoutRect::new(0.0, 0.0, W, H));
    root.dispatch_event_to_target(target, &DomEvent::click(x, y), rect);
    Ok(())
}

struct Harness {
    root: Box<dyn Widget>,
    manager: InteractionManager,
    frame: Frame,
}

impl Harness {
    fn new(root: Box<dyn Widget>, focus: WidgetId) -> Self {
        let mut root = root;
        let frame = Frame::draw(&mut root, W, H);
        let mut manager = InteractionManager::new();
        manager.set_keyboard_focus(Some(focus), &mut root, &frame.boxes);
        Self {
            root,
            manager,
            frame,
        }
    }

    fn settle(&mut self) -> Result<(), String> {
        self.frame = run(&mut self.root)?;
        self.manager
            .reconcile_keyboard_focus(&mut self.root, &self.frame.hits, &self.frame.boxes);
        Ok(())
    }

    fn key(&mut self, code: u32) {
        self.manager.dispatch_keyboard_event(
            &key(code),
            &mut self.root,
            &self.frame.hits,
            &self.frame.boxes,
        );
    }

    fn focused(&self) -> Option<WidgetId> {
        self.manager.focused_widget
    }
}

/// Opens, checks that Tab cycles inside `cycle` and wraps, then Escape closes
/// and focus goes back to `base`.
fn trap_and_restore(
    h: &mut Harness,
    open: &dyn Fn(),
    is_open: &dyn Fn() -> bool,
    base: WidgetId,
    cycle: &[WidgetId],
) -> Result<(), String> {
    open();
    h.settle()?;
    let first = h.focused().ok_or("no focus on open")?;
    assert!(
        cycle.contains(&first),
        "focus enters the overlay: {first:?}"
    );
    let mut seen = vec![first];
    for _ in 0..cycle.len() {
        h.key(TAB);
        let now = h.focused().ok_or("Tab lost focus")?;
        assert!(
            cycle.contains(&now),
            "Tab does not leave the overlay: {now:?}"
        );
        seen.push(now);
    }
    assert_eq!(seen.last(), Some(&first), "Tab wraps around: {seen:?}");
    h.key(ESCAPE);
    assert!(!is_open(), "Escape closes");
    h.settle()?;
    assert_eq!(h.focused(), Some(base), "focus returns on close");
    Ok(())
}

#[test]
fn modal_traps_restores_and_light_dismisses() -> Result<(), String> {
    let base = Md3Button::new("Base", ButtonVariant::Outlined);
    let base_id = base.id;
    let (content, ok, cancel) = form();
    let controller = ModalController::new();
    let modal = Md3Modal::new(base, content, controller.clone())
        .with_light_dismiss(true)
        .with_close_button(false);
    let mut h = Harness::new(full(modal), base_id);
    let (c1, c2) = (controller.clone(), controller.clone());
    trap_and_restore(
        &mut h,
        &move || c1.open(),
        &move || c2.is_open(),
        base_id,
        &[ok, cancel],
    )?;
    // A click on the scrim closes; one on the dialog does not.
    controller.open();
    h.settle()?;
    let r = h.frame.boxes.get(&ok).copied().ok_or("ok")?;
    let (x, y) = center(r);
    click_at(&mut h.root, &h.frame, x, y)?;
    assert!(controller.is_open(), "a click inside does not close");
    click_at(&mut h.root, &h.frame, 5.0, H - 5.0)?;
    assert!(!controller.is_open(), "a click on the scrim closes");
    Ok(())
}

#[test]
fn modal_bottom_sheet_traps_restores_and_light_dismisses() -> Result<(), String> {
    let base = Md3Button::new("Base", ButtonVariant::Outlined);
    let base_id = base.id;
    let (content, ok, cancel) = form();
    let controller = SheetController::new();
    let sheet = Md3BottomSheet::modal(base, content, controller.clone());
    let sheet_id = sheet.id();
    let mut h = Harness::new(full(sheet), base_id);
    let (c1, c2) = (controller.clone(), controller.clone());
    trap_and_restore(
        &mut h,
        &move || c1.show(),
        &move || c2.is_open(),
        base_id,
        &[sheet_id, ok, cancel],
    )?;
    controller.show();
    h.settle()?;
    click_at(&mut h.root, &h.frame, W / 2.0, 5.0)?;
    h.frame = run(&mut h.root)?;
    assert!(!controller.is_open(), "a click on the scrim closes");
    Ok(())
}

#[test]
fn modal_side_sheet_traps_restores_and_light_dismisses() -> Result<(), String> {
    let base = Md3Button::new("Base", ButtonVariant::Outlined);
    let base_id = base.id;
    let (content, ok, cancel) = form();
    let controller = SheetController::new();
    let sheet = Md3SideSheet::modal(base, content, controller.clone()).with_close_button(false);
    let sheet_id = sheet.id();
    let mut h = Harness::new(full(sheet), base_id);
    let (c1, c2) = (controller.clone(), controller.clone());
    trap_and_restore(
        &mut h,
        &move || c1.show(),
        &move || c2.is_open(),
        base_id,
        &[sheet_id, ok, cancel],
    )?;
    controller.show();
    h.settle()?;
    click_at(&mut h.root, &h.frame, 5.0, H / 2.0)?;
    h.frame = run(&mut h.root)?;
    assert!(!controller.is_open(), "a click on the scrim closes");
    Ok(())
}

#[test]
fn modal_drawer_traps_restores_and_light_dismisses() -> Result<(), String> {
    let base = Md3Button::new("Base", ButtonVariant::Outlined);
    let base_id = base.id;
    let controller = DrawerController::new();
    let drawer = Md3NavigationDrawer::modal(
        "Drawer",
        vec![
            DrawerEntry::Destination(NavDestination::new("Inbox", Md3IconPaths::HOME)),
            DrawerEntry::Destination(NavDestination::new("Folders", Md3IconPaths::FOLDER)),
        ],
        controller.clone(),
    );
    let drawer_id = drawer.id;
    let root: Box<dyn Widget> = Box::new(
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
        )
        .with_child(base)
        .with_child(drawer),
    );
    let mut h = Harness::new(root, base_id);
    let (c1, c2) = (controller.clone(), controller.clone());
    trap_and_restore(
        &mut h,
        &move || c1.open(),
        &move || c2.is_open(),
        base_id,
        &[drawer_id],
    )?;
    controller.open();
    h.settle()?;
    click_at(&mut h.root, &h.frame, W - 5.0, H / 2.0)?;
    assert!(!controller.is_open(), "a click on the scrim closes");
    Ok(())
}

#[test]
fn popover_escape_restores_and_outside_click_dismisses() -> Result<(), String> {
    let trigger = Md3Button::new("Filter", ButtonVariant::Outlined);
    let anchor = trigger.id;
    let (content, ok, _) = form();
    let controller = PopoverController::new();
    let popover = Md3Popover::new(trigger, content).with_controller(controller.clone());
    let mut h = Harness::new(full(popover), anchor);
    h.key(ENTER);
    assert!(controller.is_open(), "Enter opens");
    h.settle()?;
    assert_eq!(h.focused(), Some(ok), "focus enters the popover");
    h.key(ESCAPE);
    assert!(!controller.is_open(), "Escape closes");
    h.settle()?;
    assert_eq!(h.focused(), Some(anchor), "focus returns to the trigger");
    // Outside click (light dismiss) closes; a click inside does not.
    controller.open();
    h.settle()?;
    let r = h.frame.boxes.get(&ok).copied().ok_or("ok")?;
    let (x, y) = center(r);
    click_at(&mut h.root, &h.frame, x, y)?;
    assert!(controller.is_open(), "a click inside does not close");
    click_at(&mut h.root, &h.frame, W - 5.0, H - 5.0)?;
    assert!(!controller.is_open(), "a click outside closes");
    Ok(())
}

/// Id of the overlay's close button (X), found by its accessible name.
fn close_button(h: &Harness) -> Option<WidgetId> {
    close_node(h).map(|(id, _)| id)
}

/// Id and bounds of the close button (X) as accessibility reports them.
fn close_node(h: &Harness) -> Option<(WidgetId, LayoutRect)> {
    use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibilityTree};
    AccessibilityTree::build_from_tree(h.root.as_ref(), &h.frame.boxes)
        .nodes
        .values()
        .find(|n| n.role == AccessibilityRole::Button && n.label.as_deref() == Some("Close"))
        .map(|n| (n.id, n.bounds))
}

/// User feedback: by default the dialog closes on an outside click and has an X;
/// focus starts on the content and the X comes after the actions in Tab order.
#[test]
fn dialog_closes_outside_and_by_its_close_button_by_default() -> Result<(), String> {
    let base = Md3Button::new("Base", ButtonVariant::Outlined);
    let base_id = base.id;
    let (content, ok, cancel) = form();
    let controller = ModalController::new();
    let mut h = Harness::new(
        full(Md3Modal::new(base, content, controller.clone())),
        base_id,
    );
    controller.open();
    h.settle()?;
    let close = close_button(&h).ok_or("no X")?;
    assert_eq!(h.focused(), Some(ok), "focus starts on the content");
    h.key(TAB);
    assert_eq!(h.focused(), Some(cancel));
    h.key(TAB);
    assert_eq!(h.focused(), Some(close), "the X comes after the actions");
    // The X closes.
    let (x, y) = center(h.frame.boxes.get(&close).copied().ok_or("X box")?);
    click_at(&mut h.root, &h.frame, x, y)?;
    assert!(!controller.is_open(), "the X closes");
    // Clicking outside closes.
    controller.open();
    h.settle()?;
    click_at(&mut h.root, &h.frame, 5.0, H - 5.0)?;
    assert!(!controller.is_open(), "clicking outside closes");
    Ok(())
}

/// Mandatory-decision mode: no X, and neither outside click nor Escape closes.
#[test]
fn required_decision_dialog_only_closes_through_its_actions() -> Result<(), String> {
    let base = Md3Button::new("Base", ButtonVariant::Outlined);
    let base_id = base.id;
    let (content, _, _) = form();
    let controller = ModalController::new();
    let mut h = Harness::new(
        full(Md3Modal::new(base, content, controller.clone()).with_required_decision(true)),
        base_id,
    );
    controller.open();
    h.settle()?;
    assert!(close_button(&h).is_none(), "no X");
    click_at(&mut h.root, &h.frame, 5.0, H - 5.0)?;
    assert!(controller.is_open(), "clicking outside does not close");
    h.key(ESCAPE);
    assert!(controller.is_open(), "Escape does not close");
    controller.close();
    assert!(
        !controller.is_open(),
        "the actions close through the controller"
    );
    Ok(())
}

/// The modal bottom sheet gains an X that closes it.
#[test]
fn modal_bottom_sheet_has_a_close_button() -> Result<(), String> {
    let base = Md3Button::new("Base", ButtonVariant::Outlined);
    let base_id = base.id;
    let (content, _, _) = form();
    let controller = SheetController::new();
    let mut h = Harness::new(
        full(Md3BottomSheet::modal(base, content, controller.clone())),
        base_id,
    );
    controller.show();
    h.settle()?;
    let (close, bounds) = close_node(&h).ok_or("no X")?;
    let (x, y) = center(bounds);
    root_click(&mut h, close, x, y);
    h.frame = run(&mut h.root)?;
    assert!(!controller.is_open(), "the X closes the sheet");
    Ok(())
}

/// Clicks a virtual node (like the X of a sheet) the way the host does.
fn root_click(h: &mut Harness, target: WidgetId, x: f32, y: f32) {
    for event in [
        DomEvent::pointer_down(x, y, 0),
        DomEvent::pointer_up(x, y, 0),
        DomEvent::click(x, y),
    ] {
        let rect = h
            .frame
            .boxes
            .get(&target)
            .copied()
            .unwrap_or(LayoutRect::new(0.0, 0.0, W, H));
        let hit = hit_at(&h.frame, x, y).unwrap_or(target);
        h.root.dispatch_event_to_target(hit, &event, rect);
    }
}

/// Sheets with a mandatory decision: no X; outside click and Escape do not close.
#[test]
fn required_decision_sheets_only_close_through_the_controller() -> Result<(), String> {
    for side in [false, true] {
        let base = Md3Button::new("Base", ButtonVariant::Outlined);
        let base_id = base.id;
        let (content, _, _) = form();
        let controller = SheetController::new();
        let mut h = if side {
            let sheet =
                Md3SideSheet::modal(base, content, controller.clone()).with_required_decision(true);
            Harness::new(full(sheet), base_id)
        } else {
            let sheet = Md3BottomSheet::modal(base, content, controller.clone())
                .with_required_decision(true);
            Harness::new(full(sheet), base_id)
        };
        controller.show();
        h.settle()?;
        assert!(close_button(&h).is_none(), "no X (side = {side})");
        let (x, y) = if side { (5.0, H / 2.0) } else { (W / 2.0, 5.0) };
        click_at(&mut h.root, &h.frame, x, y)?;
        h.key(ESCAPE);
        h.frame = run(&mut h.root)?;
        assert!(
            controller.is_open(),
            "outside and Escape do not close (side = {side})"
        );
    }
    Ok(())
}

/// Modal drawer over a base button; returns the harness, the controller and the drawer id.
fn drawer_harness(
    configure: impl FnOnce(Md3NavigationDrawer) -> Md3NavigationDrawer,
) -> (Harness, DrawerController, WidgetId) {
    let base = Md3Button::new("Base", ButtonVariant::Outlined);
    let base_id = base.id;
    let controller = DrawerController::new();
    let drawer = configure(Md3NavigationDrawer::modal(
        "Drawer",
        vec![
            DrawerEntry::Destination(NavDestination::new("Inbox", Md3IconPaths::HOME)),
            DrawerEntry::Destination(NavDestination::new("Folders", Md3IconPaths::FOLDER)),
        ],
        controller.clone(),
    ));
    let drawer_id = drawer.id;
    let root: Box<dyn Widget> = Box::new(
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
        )
        .with_child(base)
        .with_child(drawer),
    );
    (Harness::new(root, base_id), controller, drawer_id)
}

/// Drags on the drawer from `from` to `to` (x), at mid height.
fn drag_drawer(h: &mut Harness, drawer: WidgetId, from: f32, to: f32) {
    let y = H / 2.0;
    let rect = LayoutRect::new(0.0, 0.0, W, H);
    let steps = 8;
    let mut events = vec![DomEvent::pointer_down(from, y, 0)];
    for i in 1..=steps {
        let x = from + (to - from) * i as f32 / steps as f32;
        events.push(DomEvent::pointer_move(x, y));
    }
    events.push(DomEvent::pointer_up(to, y, 0));
    events.push(DomEvent::click(to, y));
    for event in events {
        h.root.dispatch_event_to_target(drawer, &event, rect);
    }
}

/// User feedback: dragging the drawer to the edge it came from closes it;
/// a short drag returns it to its place.
#[test]
fn modal_drawer_closes_when_dragged_toward_its_edge() -> Result<(), String> {
    let (mut h, controller, drawer) = drawer_harness(|d| d);
    controller.open();
    h.settle()?;
    drag_drawer(&mut h, drawer, 200.0, 180.0);
    h.settle()?;
    assert!(controller.is_open(), "a short drag does not close");
    drag_drawer(&mut h, drawer, 200.0, 20.0);
    assert!(!controller.is_open(), "dragging to the edge closes");
    h.settle()?;
    Ok(())
}

/// Mandatory decision: neither dragging, nor tapping outside, nor Escape closes.
#[test]
fn required_decision_drawer_only_closes_through_the_controller() -> Result<(), String> {
    let (mut h, controller, drawer) = drawer_harness(|d| d.with_required_decision(true));
    controller.open();
    h.settle()?;
    drag_drawer(&mut h, drawer, 200.0, 20.0);
    click_at(&mut h.root, &h.frame, W - 5.0, H / 2.0)?;
    h.key(ESCAPE);
    assert!(controller.is_open());
    Ok(())
}

/// The drawer's X is optional: off by default, closes when turned on.
#[test]
fn drawer_close_button_is_opt_in() -> Result<(), String> {
    let (mut h, controller, _) = drawer_harness(|d| d);
    controller.open();
    h.settle()?;
    assert!(close_button(&h).is_none(), "no X by default");
    let (mut h, controller, drawer) = drawer_harness(|d| d.with_close_button(true));
    controller.open();
    h.settle()?;
    let (_, bounds) = close_node(&h).ok_or("no X")?;
    let (x, y) = center(bounds);
    h.root.dispatch_event_to_target(
        drawer,
        &DomEvent::click(x, y),
        LayoutRect::new(0.0, 0.0, W, H),
    );
    assert!(!controller.is_open(), "the X closes");
    Ok(())
}

/// The screen reader hears the dialog's X in the interface language, in all six
/// languages, even when the language changes after the dialog is created.
#[test]
fn dialog_close_button_name_follows_the_language() -> Result<(), String> {
    use iron_engine_ui::widgets::Md3IconButton;
    fn close_name(w: &mut dyn Widget) -> Option<String> {
        let mut found = None;
        w.visit_children_mut(&mut |child| {
            if found.is_none() {
                found = match child.as_any().downcast_ref::<Md3IconButton>() {
                    Some(b) => Some(b.accessible_name.clone()),
                    None => close_name(child),
                };
            }
        });
        found
    }
    let controller = ModalController::new();
    let mut modal = Md3Modal::new(
        FlexContainer::col(),
        FlexContainer::col(),
        controller.clone(),
    );
    controller.open();
    for (tag, name) in [
        ("pt-BR", "Fechar"),
        ("en-US", "Close"),
        ("es-ES", "Cerrar"),
        ("fr-FR", "Fermer"),
        ("de-DE", "Schließen"),
        ("ja-JP", "閉じる"),
    ] {
        let mut theme = ThemeManager::default();
        theme.set_locale_tag(tag);
        support::widgets::layout_in(&mut modal, &theme)?;
        assert_eq!(close_name(&mut modal).as_deref(), Some(name), "{tag}");
    }
    Ok(())
}

/// Types `text` into the field `field` of `root`.
fn type_into(root: &mut Box<dyn Widget>, frame: &Frame, field: WidgetId, text: &str) {
    let rect = frame
        .boxes
        .get(&field)
        .copied()
        .unwrap_or(LayoutRect::new(0.0, 0.0, W, H));
    root.dispatch_event_to_target(
        field,
        &DomEvent::new(iron_engine_ui::js::events::DomEventKind::Focus),
        rect,
    );
    for event in KeyDsl::type_text(text) {
        root.dispatch_event_to_target(field, &event, rect);
    }
}

/// User feedback: the date field reads the text typed in the locale's
/// format, flags an error when it is not a date, reformats when the language changes and
/// opens the calendar from the icon.
#[test]
fn date_field_reads_typing_follows_language_and_opens_the_calendar() -> Result<(), String> {
    use iron_engine_ui::widgets::{CalendarDate, Md3DateField};
    let field = Md3DateField::new("Birth date");
    let field_id = field.field().id;
    let mut root: Box<dyn Widget> = Box::new(field);
    let f = Frame::draw_with(&mut root, W, H, &portuguese());
    type_into(&mut root, &f, field_id, "17/05/1990");
    let read = |root: &mut Box<dyn Widget>| {
        root.as_any_mut()
            .downcast_mut::<Md3DateField>()
            .map(|d| (d.date(), d.text(), d.is_invalid()))
    };
    assert_eq!(
        read(&mut root).ok_or("field")?.0,
        Some(CalendarDate::new(1990, 5, 17))
    );
    // In US English the same date becomes month/day/year.
    Frame::draw_with(&mut root, W, H, &support::widgets::english());
    assert_eq!(read(&mut root).ok_or("field")?.1, "05/17/1990");
    // Text that is not a date: an error, and the previous date stays.
    let f = Frame::draw_with(&mut root, W, H, &portuguese());
    type_into(&mut root, &f, field_id, "x");
    let (date, _, invalid) = read(&mut root).ok_or("field")?;
    assert!(invalid, "format error");
    assert_eq!(date, Some(CalendarDate::new(1990, 5, 17)));
    // The icon opens the calendar.
    if let Some(d) = root.as_any_mut().downcast_mut::<Md3DateField>() {
        d.open_picker();
    }
    let f = run_with(&mut root, &portuguese())?;
    assert!(
        f.overlay_text
            .iter()
            .any(|t| t.text.contains("maio") || t.text.contains("Maio")),
        "the calendar shows the month"
    );
    Ok(())
}

/// The time field shows 24 h in Portuguese and 12 h with AM/PM in English.
#[test]
fn time_field_text_follows_the_clock_of_the_language() -> Result<(), String> {
    use iron_engine_ui::widgets::{Md3TimeField, PickerStyle};
    let mut root: Box<dyn Widget> = Box::new(
        Md3TimeField::new("Reminder")
            .with_time(15, 5)
            .with_style(PickerStyle::Wheel),
    );
    let text = |root: &mut Box<dyn Widget>| {
        root.as_any_mut()
            .downcast_mut::<Md3TimeField>()
            .map(|t| t.text())
    };
    Frame::draw_with(&mut root, W, H, &portuguese());
    assert_eq!(text(&mut root).as_deref(), Some("15:05"));
    Frame::draw_with(&mut root, W, H, &support::widgets::english());
    assert_eq!(text(&mut root).as_deref(), Some("3:05 PM"));
    Ok(())
}

/// After closing a field's picker with Escape, the next click
/// reaches the clicked field (the closed balloon does not capture it).
#[test]
fn closed_field_picker_does_not_capture_the_next_click() -> Result<(), String> {
    use iron_engine_ui::widgets::{Md3TimeField, PickerStyle};
    let a = Md3TimeField::new("A")
        .with_time(9, 30)
        .with_style(PickerStyle::Wheel);
    let b = Md3TimeField::new("B").with_time(10, 0);
    let (a_id, b_field) = (a.id(), b.field().id);
    let root: Box<dyn Widget> = Box::new(
        FlexContainer::new(FlexDivStyle::col().with_gap(16.0))
            .with_child(a)
            .with_child(b),
    );
    let mut h = Harness::new(root, a_id);
    if let Some(a) = h
        .root
        .children_mut()
        .first_mut()
        .and_then(|w| w.as_any_mut().downcast_mut::<Md3TimeField>())
    {
        a.open_picker();
    }
    h.settle()?;
    h.key(ESCAPE);
    h.settle()?;
    let r = h.frame.boxes.get(&b_field).copied().ok_or("box of B")?;
    let (x, y) = center(r);
    let hit = hit_at(&h.frame, x, y).ok_or("nothing")?;
    assert_ne!(hit, a_id, "the closed balloon of A captured the click");
    Ok(())
}

/// User feedback: the range also has a field with an icon. It reads the typed
/// text, reformats it in the language and opens the range picker.
#[test]
fn date_range_field_reads_typing_follows_language_and_opens_the_picker() -> Result<(), String> {
    use iron_engine_ui::widgets::{CalendarDate, Md3DateRangeField};
    let field = Md3DateRangeField::new("Trip");
    let field_id = field.field().id;
    let mut root: Box<dyn Widget> = Box::new(field);
    let f = Frame::draw_with(&mut root, W, H, &portuguese());
    type_into(&mut root, &f, field_id, "01/10/2026 – 15/10/2026");
    let range = |root: &mut Box<dyn Widget>| {
        root.as_any_mut()
            .downcast_mut::<Md3DateRangeField>()
            .map(|d| (d.range(), d.text()))
    };
    let (a, b) = (
        CalendarDate::new(2026, 10, 1),
        CalendarDate::new(2026, 10, 15),
    );
    assert_eq!(range(&mut root).ok_or("field")?.0, Some((a, b)));
    Frame::draw_with(&mut root, W, H, &support::widgets::english());
    assert_eq!(
        range(&mut root).ok_or("field")?.1,
        "10/01/2026 – 10/15/2026"
    );
    if let Some(d) = root.as_any_mut().downcast_mut::<Md3DateRangeField>() {
        d.open_picker();
    }
    let f = run_with(&mut root, &portuguese())?;
    assert!(
        f.overlay_text
            .iter()
            .any(|t| t.text.to_lowercase().contains("outubro")),
        "the picker shows the month of the period"
    );
    Ok(())
}

/// Choosing the start in the range field's picker must not be undone
/// by the field before the end is chosen (by keyboard: Enter, 4 days, Enter).
#[test]
fn date_range_field_keeps_the_start_while_picking_the_end() -> Result<(), String> {
    use iron_engine_ui::widgets::{CalendarDate, Md3DateRangeField};
    let field = Md3DateRangeField::new("Trip").with_range(
        CalendarDate::new(2026, 10, 1),
        CalendarDate::new(2026, 10, 15),
    );
    let field_id = field.field().id;
    let mut h = Harness::new(Box::new(field), field_id);
    if let Some(f) = h.root.as_any_mut().downcast_mut::<Md3DateRangeField>() {
        f.open_picker();
    }
    h.settle()?;
    h.key(ENTER);
    h.settle()?;
    for _ in 0..4 {
        h.key(RIGHT);
    }
    h.key(ENTER);
    h.settle()?;
    let f = h
        .root
        .as_any_mut()
        .downcast_mut::<Md3DateRangeField>()
        .ok_or("field")?;
    assert_eq!(
        f.range(),
        Some((
            CalendarDate::new(2026, 10, 1),
            CalendarDate::new(2026, 10, 5)
        ))
    );
    assert!(
        !f.is_picker_open(),
        "the balloon closes with the full period"
    );
    Ok(())
}

/// Changing month in the date field's calendar is not undone by the field:
/// PageDown goes to November and Enter chooses a day in November.
#[test]
fn date_field_calendar_keeps_the_month_the_user_moved_to() -> Result<(), String> {
    use iron_engine_ui::widgets::{CalendarDate, Md3DateField};
    let field = Md3DateField::new("Date").with_date(CalendarDate::new(2026, 10, 15));
    let field_id = field.field().id;
    let mut h = Harness::new(Box::new(field), field_id);
    if let Some(f) = h.root.as_any_mut().downcast_mut::<Md3DateField>() {
        f.open_picker();
    }
    h.settle()?;
    h.key(PAGE_DOWN);
    h.settle()?;
    h.key(ENTER);
    h.settle()?;
    let f = h
        .root
        .as_any_mut()
        .downcast_mut::<Md3DateField>()
        .ok_or("field")?;
    assert_eq!(
        f.date().map(|d| d.month),
        Some(11),
        "the chosen day is in November"
    );
    Ok(())
}
