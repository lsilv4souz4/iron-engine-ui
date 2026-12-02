//! Automation mode asked before the first `shared()`: the shared dialogs
//! take queued answers and the use is recorded. Its own binary because
//! `shared()` is one per process.
//! Native only: on the web the pick is always non blocking, so it tells
//! nothing about who answers.
#![cfg(not(target_arch = "wasm32"))]

use iron_platform::dialogs::PickRequest;
use iron_platform::scripted_dialogs::{
    queue_dialog_answer, queued_dialog_answers, take_consumed_answers, DialogAnswer,
};
use iron_platform_detect::{enable_dialog_automation, shared, DialogAutomation};
use std::path::PathBuf;

#[test]
fn the_mode_asked_before_shared_answers_and_records() {
    assert_eq!(enable_dialog_automation(), DialogAutomation::Enabled);
    // Asking again is the same answer while shared() does not exist yet.
    assert_eq!(enable_dialog_automation(), DialogAutomation::Enabled);
    let dialogs = &shared().dialogs;
    queue_dialog_answer(DialogAnswer::Pick(vec![PathBuf::from("a.png")]));
    assert!(dialogs.pick_is_nonblocking());
    let request = PickRequest {
        dialog: iron_platform::dialogs::FileDialogRequest {
            title: "Choose".to_owned(),
            ..Default::default()
        },
        ..PickRequest::default()
    };
    assert_eq!(
        dialogs.pick(&request).ok(),
        Some(vec![PathBuf::from("a.png")])
    );
    assert_eq!(queued_dialog_answers(), 0);
    let used = take_consumed_answers();
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].request, "Choose");
    assert_eq!(
        used[0].answer,
        DialogAnswer::Pick(vec![PathBuf::from("a.png")])
    );
    assert!(take_consumed_answers().is_empty());
    // Once shared() exists with the mode, asking again is still fine.
    assert_eq!(enable_dialog_automation(), DialogAutomation::Enabled);
}
