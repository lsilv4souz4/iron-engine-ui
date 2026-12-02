//! Automation mode asked after `shared()` already exists without it: the
//! answer says a restart is needed and the dialogs do not change. Its own
//! binary because `shared()` is one per process.
//! Native only: on the web the pick is always non blocking.
#![cfg(not(target_arch = "wasm32"))]

use iron_platform::scripted_dialogs::{
    clear_dialog_answers, queue_dialog_answer, queued_dialog_answers, take_consumed_answers,
    DialogAnswer,
};
use iron_platform_detect::{detect, enable_dialog_automation, shared, DialogAutomation};
use std::path::PathBuf;

#[test]
fn a_late_request_needs_a_restart_and_changes_nothing() {
    let dialogs = &shared().dialogs;
    assert_eq!(enable_dialog_automation(), DialogAutomation::NeedsRestart);
    assert_eq!(enable_dialog_automation(), DialogAutomation::NeedsRestart);
    let baseline = detect().dialogs.pick_is_nonblocking();
    queue_dialog_answer(DialogAnswer::Pick(vec![PathBuf::from("x")]));
    assert_eq!(dialogs.pick_is_nonblocking(), baseline);
    assert_eq!(queued_dialog_answers(), 1, "nobody consumes the answer");
    assert!(take_consumed_answers().is_empty());
    clear_dialog_answers();
}
