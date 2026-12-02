//! Without automation mode nothing consumes the public answer queue: no
//! code of the process answers a dialog from outside. Native only: on the
//! web the pick is always non blocking.
#![cfg(not(target_arch = "wasm32"))]

use iron_platform::scripted_dialogs::{
    clear_dialog_answers, queue_dialog_answer, queued_dialog_answers, DialogAnswer,
};
use iron_platform_detect::{detect, shared};
use std::path::PathBuf;

#[test]
fn queued_answers_are_not_consumed_without_the_mode() {
    let baseline = detect().dialogs.pick_is_nonblocking();
    queue_dialog_answer(DialogAnswer::Pick(vec![PathBuf::from("x")]));
    assert_eq!(detect().dialogs.pick_is_nonblocking(), baseline);
    assert_eq!(shared().dialogs.pick_is_nonblocking(), baseline);
    assert_eq!(queued_dialog_answers(), 1);
    clear_dialog_answers();
}
