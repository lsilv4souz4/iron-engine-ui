//! Anchored confirmation (`Md3ConfirmPopup`) and dialog service
//! (`DialogService::confirm` via the conductor over `Md3Modal`): single
//! answer, Enter confirms, Escape closes with no choice, stack that closes in
//! order, announcement, error colors on the destructive action, matrix and rest.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use iron_engine_ui::core::accessibility::{take_announcements, AccessibilityRole, AccessibleLive};
use iron_engine_ui::core::conductor::HeadlessHost;
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ConfirmRequest, ConfirmResult, ConfirmSeverity, DialogService, InitialFocus, Md3ConfirmPopup,
    Md3DialogHost, Md3Modal, ModalController,
};

const W: f32 = 900.0;
const H: f32 = 700.0;

fn page() -> FlexContainer {
    FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0))
            .with_padding_all(40.0),
    )
    .with_child(Md3Button::new("Page", ButtonVariant::Filled))
}

fn host_of(root: &dyn Widget) -> Result<&Md3DialogHost, String> {
    root.downcast_ref::<Md3DialogHost>()
        .ok_or_else(|| "root is not Md3DialogHost".to_string())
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

fn delete_request() -> ConfirmRequest {
    ConfirmRequest::new("Delete file?", "The file goes to the trash.")
        .with_accept_label("Delete")
        .with_reject_label("Keep")
        .destructive()
}

fn button_id(frame: &Frame, root: &dyn Widget, label: &str) -> Result<WidgetId, String> {
    A11yQuery::of_frame(root, frame)
        .by_label(label)
        .map(|n| n.id)
        .ok_or_else(|| format!("button {label}"))
}

/// Opens the requests delivered by the conductor and settles; focus follows.
fn open(
    host: &mut HeadlessHost,
    root: &mut Box<dyn Widget>,
    manager: &mut InteractionManager,
) -> Result<Frame, String> {
    let _ = host.drain();
    root.tick(FRAME);
    let frame = Frame::draw(root, W, H);
    manager.reconcile_keyboard_focus(root, &frame.hits, &frame.boxes);
    let frame = run(root)?;
    manager.reconcile_keyboard_focus(root, &frame.hits, &frame.boxes);
    Ok(frame)
}

/// A page modal with a stable id that takes the focus itself
/// (`InitialFocus::Dialog`), like an app's own edit dialog.
fn page_modal(id: WidgetId) -> Md3Modal {
    let controller = ModalController::new();
    controller.open();
    Md3Modal::new(page(), Md3Text::new("Edit title"), controller)
        .with_initial_focus(InitialFocus::Dialog)
        .with_id(id)
}

fn focus_lost_reported(id: WidgetId) -> bool {
    iron_engine_runtime::observe::faults()
        .iter()
        .any(|f| f.kind == "focus_lost_on_rebuild" && f.message.contains(&id.0.to_string()))
}

/// A question opened by the dialog host
/// over a focused modal makes that modal its base. The modal stays mounted
/// (only the semantic tree hides it), so it was not "recreated with another
/// id" and no `focus_lost_on_rebuild` fault is kept.
#[test]
fn a_question_over_a_focused_modal_is_not_a_lost_focus() -> Result<(), String> {
    let mut host = HeadlessHost::new();
    let service = DialogService::new(host.handle());
    let shell = WidgetId::from_key("r67-12:page-modal-covered");
    let mut root: Box<dyn Widget> = Box::new(Md3DialogHost::new(page_modal(shell), &service));
    let mut manager = InteractionManager::new();
    let frame = run(&mut root)?;
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    let frame = run(&mut root)?;
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        manager.focused_widget,
        Some(shell),
        "the page modal has focus"
    );

    let _reply = service.confirm(delete_request());
    let frame = open(&mut host, &mut root, &mut manager)?;
    let accept = button_id(&frame, root.as_ref(), "Delete")?;
    assert_eq!(
        manager.focused_widget,
        Some(accept),
        "focus goes to the question"
    );
    assert!(
        !focus_lost_reported(shell),
        "the covered modal stays mounted"
    );
    Ok(())
}

/// The true case stays reported: the focused modal recreated by the
/// app under another id.
#[test]
fn a_focused_modal_recreated_with_another_id_is_still_reported() -> Result<(), String> {
    let old = WidgetId::from_key("r67-12:page-modal-old");
    let mut root: Box<dyn Widget> = Box::new(page_modal(old));
    let mut manager = InteractionManager::new();
    let frame = run(&mut root)?;
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    let frame = run(&mut root)?;
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(manager.focused_widget, Some(old), "the modal has focus");

    root = Box::new(page_modal(WidgetId::from_key("r67-12:page-modal-new")));
    let frame = run(&mut root)?;
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert!(
        focus_lost_reported(old),
        "recreated with another id: reported"
    );
    Ok(())
}

#[test]
fn enter_confirms_and_the_reply_resolves_exactly_once() -> Result<(), String> {
    let mut host = HeadlessHost::new();
    let service = DialogService::new(host.handle());
    let mut root: Box<dyn Widget> = Box::new(Md3DialogHost::new(page(), &service));
    let mut manager = InteractionManager::new();
    Frame::draw(&mut root, W, H);
    let _ = take_announcements();

    let reply = service.confirm(delete_request());
    assert!(reply.try_take().is_none(), "nothing before the drain");
    let _ = host.drain();
    assert_eq!(host_of(root.as_ref())?.pending(), 1);
    root.tick(FRAME);
    assert_eq!(host_of(root.as_ref())?.open_count(), 1);
    let said = take_announcements();
    assert!(
        said.iter()
            .any(|a| a.text.contains("The file goes to the trash.")
                && a.live == AccessibleLive::Assertive),
        "{said:?}"
    );
    let frame = Frame::draw(&mut root, W, H);
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    let accept = button_id(&frame, root.as_ref(), "Delete")?;
    assert_eq!(manager.focused_widget, Some(accept), "focus goes to accept");
    // Destructive accept: error colors.
    let theme = ThemeManager::default();
    let error = theme.scheme().error.to_linear_f32_rgba();
    assert!(
        frame.overlay_instances.iter().any(|i| i.bg_color == error),
        "destructive accept paints in error"
    );

    manager.dispatch_keyboard_event(&key(ENTER), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(host_of(root.as_ref())?.open_count(), 0);
    assert_eq!(reply.try_take(), Some(Ok(ConfirmResult::Accepted)));
    // Nothing afterwards changes or repeats the answer. A second read says
    // the answer was already taken (`ReplyError::Taken`, distinct from a
    // dropped request since the conductor's owned-work change, ca2ec01e).
    manager.dispatch_keyboard_event(&key(ESCAPE), &mut root, &frame.hits, &frame.boxes);
    run(&mut root)?;
    assert_eq!(
        reply.try_take(),
        Some(Err(iron_engine_ui::core::conductor::ReplyError::Taken)),
        "already delivered"
    );
    assert_eq!(host_of(root.as_ref())?.stack_len(), 0, "the stack empties");
    Ok(())
}

#[test]
fn reject_button_rejects_and_escape_dismisses() -> Result<(), String> {
    let mut host = HeadlessHost::new();
    let service = DialogService::new(host.handle());
    let mut root: Box<dyn Widget> = Box::new(Md3DialogHost::new(page(), &service));
    let mut manager = InteractionManager::new();
    Frame::draw(&mut root, W, H);

    let reply = service.confirm(ConfirmRequest::new("Quit?", "There are unsaved changes."));
    let frame = open(&mut host, &mut root, &mut manager)?;
    let reject = button_id(&frame, root.as_ref(), "Cancel")?;
    let r = frame.boxes[&reject];
    let (x, y) = center(r);
    root.dispatch_event_to_target(reject, &DomEvent::pointer_down(x, y, 0), r);
    root.dispatch_event_to_target(reject, &DomEvent::pointer_up(x, y, 0), r);
    root.dispatch_event_to_target(reject, &DomEvent::click(x, y), r);
    assert_eq!(reply.try_take(), Some(Ok(ConfirmResult::Rejected)));
    run(&mut root)?;

    // Enter on the focused reject button rejects too (APG: Enter activates).
    let reply = service.confirm(ConfirmRequest::new("Quit?", "There are unsaved changes."));
    let frame = open(&mut host, &mut root, &mut manager)?;
    let reject = button_id(&frame, root.as_ref(), "Cancel")?;
    manager.set_keyboard_focus(Some(reject), &mut root, &frame.boxes);
    manager.dispatch_keyboard_event(&key(ENTER), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(reply.try_take(), Some(Ok(ConfirmResult::Rejected)));
    run(&mut root)?;

    let reply = service.confirm(ConfirmRequest::new("Quit?", "There are unsaved changes."));
    let frame = open(&mut host, &mut root, &mut manager)?;
    manager.dispatch_keyboard_event(&key(ESCAPE), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(reply.try_take(), Some(Ok(ConfirmResult::Dismissed)));
    let frame = run(&mut root)?;
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(host_of(root.as_ref())?.stack_len(), 0);
    Ok(())
}

#[test]
fn stacked_dialogs_close_in_reverse_order() -> Result<(), String> {
    let mut host = HeadlessHost::new();
    let service = DialogService::new(host.handle());
    let mut root: Box<dyn Widget> = Box::new(Md3DialogHost::new(page(), &service));
    let mut manager = InteractionManager::new();
    Frame::draw(&mut root, W, H);

    let first = service.confirm(ConfirmRequest::new("First", "Bottom dialog"));
    let second = service.confirm(
        ConfirmRequest::new("Second", "Top dialog").with_severity(ConfirmSeverity::Warning),
    );
    let frame = open(&mut host, &mut root, &mut manager)?;
    assert_eq!(host_of(root.as_ref())?.open_count(), 2);
    // Only the top dialog is in the tree and holds the focus scope.
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let dialogs = q.by_role(AccessibilityRole::Dialog);
    assert_eq!(dialogs.len(), 1, "{dialogs:?}");
    assert_eq!(dialogs[0].label.as_deref(), Some("Second"));
    assert!(
        q.by_label("Page").is_none(),
        "the background leaves the tree"
    );
    let scope = root.keyboard_focus_scope().ok_or("scope")?;
    let top_accept = button_id(&frame, root.as_ref(), "Confirm")?;
    assert!(scope.members.contains(&top_accept));
    assert_eq!(manager.focused_widget, Some(top_accept));

    let order = Rc::new(RefCell::new(Vec::new()));
    let check = |name: &'static str, reply: &Reply<ConfirmResult>| {
        if let Some(result) = reply.try_take() {
            order.borrow_mut().push((name, result));
        }
    };
    manager.dispatch_keyboard_event(&key(ESCAPE), &mut root, &frame.hits, &frame.boxes);
    check("first", &first);
    check("second", &second);
    assert_eq!(
        *order.borrow(),
        vec![("second", Ok(ConfirmResult::Dismissed))],
        "the top one closes first"
    );
    let frame = run(&mut root)?;
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(host_of(root.as_ref())?.stack_len(), 1);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let dialogs = q.by_role(AccessibilityRole::Dialog);
    assert_eq!(dialogs.len(), 1);
    assert_eq!(dialogs[0].label.as_deref(), Some("First"));
    manager.dispatch_keyboard_event(&key(ENTER), &mut root, &frame.hits, &frame.boxes);
    check("first", &first);
    assert_eq!(
        *order.borrow(),
        vec![
            ("second", Ok(ConfirmResult::Dismissed)),
            ("first", Ok(ConfirmResult::Accepted)),
        ]
    );
    let frame = run(&mut root)?;
    assert_eq!(host_of(root.as_ref())?.stack_len(), 0);
    assert!(A11yQuery::of_frame(root.as_ref(), &frame)
        .by_label("Page")
        .is_some());
    Ok(())
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn a_worker_thread_awaits_the_answer_through_the_conductor() -> Result<(), String> {
    let mut host = HeadlessHost::new();
    let service = DialogService::new(host.handle());
    let mut root: Box<dyn Widget> = Box::new(Md3DialogHost::new(page(), &service));
    let mut manager = InteractionManager::new();
    Frame::draw(&mut root, W, H);
    let worker_service = service.clone();
    let worker = std::thread::spawn(move || {
        worker_service
            .confirm(ConfirmRequest::new("Send?", "Send the report now."))
            .recv_timeout(Duration::from_secs(20))
    });
    let mut answered = false;
    for _ in 0..2000 {
        let _ = host.drain();
        root.tick(FRAME);
        if host_of(root.as_ref())?.open_count() == 1 {
            let frame = Frame::draw(&mut root, W, H);
            manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
            manager.dispatch_keyboard_event(&key(ENTER), &mut root, &frame.hits, &frame.boxes);
            answered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(answered, "the request reached the UI");
    let result = worker.join().map_err(|_| "worker")?;
    assert_eq!(result, Ok(ConfirmResult::Accepted));

    // Without a host the request resolves as dismissed (exactly once).
    let mut lonely = HeadlessHost::new();
    let reply = DialogService::new(lonely.handle()).confirm(ConfirmRequest::new("?", "No window"));
    let _ = lonely.drain();
    assert_eq!(reply.try_take(), Some(Ok(ConfirmResult::Dismissed)));
    Ok(())
}

#[test]
fn confirm_popup_resolves_once_per_opening() -> Result<(), String> {
    let results = Rc::new(RefCell::new(Vec::new()));
    let sink = results.clone();
    let trigger = Md3Button::new("Delete", ButtonVariant::Outlined);
    let anchor = trigger.id;
    let popup = Md3ConfirmPopup::new(
        trigger,
        ConfirmRequest::new("", "Delete this item?")
            .with_accept_label("Yes, delete")
            .destructive(),
    )
    .with_arrow(true)
    .with_on_result(move |r| sink.borrow_mut().push(r));
    let accept = popup.accept_id();
    let mut root: Box<dyn Widget> = Box::new(page().with_child(popup));
    let mut manager = InteractionManager::new();
    let frame = Frame::draw(&mut root, W, H);
    let _ = take_announcements();
    let r = frame.boxes[&anchor];
    let (x, y) = center(r);
    root.dispatch_event_to_target(anchor, &DomEvent::click(x, y), r);
    root.tick(FRAME);
    let frame = Frame::draw(&mut root, W, H);
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert!(
        take_announcements()
            .iter()
            .any(|a| a.text == "Delete this item?"),
        "the message is announced"
    );
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    assert!(q
        .by_role(AccessibilityRole::Dialog)
        .iter()
        .any(|n| n.label.as_deref() == Some("Delete this item?")));
    let reject = q.by_label("Cancel").map(|n| n.id).ok_or("reject")?;
    assert_eq!(
        manager.focused_widget,
        Some(reject),
        "focus enters the popup"
    );
    let error = ThemeManager::default().scheme().error.to_linear_f32_rgba();
    assert!(frame.overlay_instances.iter().any(|i| i.bg_color == error));

    let ra = frame.boxes[&accept];
    let (ax, ay) = center(ra);
    root.dispatch_event_to_target(accept, &DomEvent::pointer_down(ax, ay, 0), ra);
    root.dispatch_event_to_target(accept, &DomEvent::pointer_up(ax, ay, 0), ra);
    root.dispatch_event_to_target(accept, &DomEvent::click(ax, ay), ra);
    let frame = run(&mut root)?;
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(*results.borrow(), vec![ConfirmResult::Accepted], "once");
    assert_eq!(
        manager.focused_widget,
        Some(anchor),
        "focus returns to the trigger"
    );

    // Reopen and press Escape: dismissed, once.
    let r = frame.boxes[&anchor];
    root.dispatch_event_to_target(anchor, &DomEvent::click(x, y), r);
    root.tick(FRAME);
    let frame = Frame::draw(&mut root, W, H);
    manager.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    manager.dispatch_keyboard_event(&key(ESCAPE), &mut root, &frame.hits, &frame.boxes);
    run(&mut root)?;
    assert_eq!(
        *results.borrow(),
        vec![ConfirmResult::Accepted, ConfirmResult::Dismissed]
    );
    Ok(())
}

#[test]
fn matrix_and_idle() -> Result<(), String> {
    for case in matrix() {
        let what = format!("{case:?}");
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(case.metrics);
        let mut host = HeadlessHost::new();
        let service = DialogService::new(host.handle());
        let mut root: Box<dyn Widget> = Box::new(Md3DialogHost::new(page(), &service));
        Frame::draw_with(&mut root, W, H, &theme);
        let _reply = service.confirm(delete_request());
        let _ = host.drain();
        let mut settled = false;
        for _ in 0..600 {
            let active = root.tick(FRAME);
            Frame::draw_with(&mut root, W, H, &theme);
            if !active {
                settled = true;
                break;
            }
        }
        assert!(settled, "{what}: does not settle");
        for _ in 0..5 {
            assert!(!root.tick(FRAME), "{what}: open and still");
        }
        let frame = Frame::draw_with(&mut root, W, H, &theme);
        A11yQuery::of_frame(root.as_ref(), &frame)
            .assert_tree_valid()
            .map_err(|e| format!("{what}: {e}"))?;

        let mut popup = Md3ConfirmPopup::new(
            Md3Button::new("Delete", ButtonVariant::Text),
            delete_request(),
        );
        popup.popover().open();
        let r = layout(&mut popup, 400.0, case.metrics)?;
        assert_idle(&mut popup, r).map_err(|e| format!("{what}: {e}"))?;
    }
    Ok(())
}
