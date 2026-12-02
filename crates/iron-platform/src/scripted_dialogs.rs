//! Scripted answers for native dialogs: the automation mode.
//!
//! Two uses share this module. Automation in production (a process driven
//! through the MCP server, even by a local AI model) and automated tests
//! (which stand in for the developer, with debugging and telemetry) both
//! queue an answer, and the next dialog of its kind takes it without showing
//! anything. With nothing queued, every call goes to the real dialogs.
//!
//! The mode is chosen at startup. Only a bundle of services built with
//! [`ScriptedDialogs`] (see `iron-platform-detect`) reads the queue; a normal
//! bundle holds the real dialogs and never looks at it, so with the mode off
//! nothing is loaded and no code of the process can answer a dialog from
//! outside. Every answer that is used is recorded (see
//! [`take_consumed_answers`]) so the caller can audit it.

use crate::dialogs::{
    FileDialogRequest, MessageRequest, MessageResponse, NativeDialogs, PickCallback, PickRequest,
};
use crate::PlatformResult;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// One queued answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogAnswer {
    /// The open-file dialog returns this path (`None`: cancelled).
    Open(Option<PathBuf>),
    /// The save-file dialog returns this path (`None`: cancelled).
    Save(Option<PathBuf>),
    /// The file or folder picker returns these (empty: cancelled).
    Pick(Vec<PathBuf>),
    /// The message dialog returns this button.
    Message(MessageResponse),
}

impl DialogAnswer {
    /// Kind of dialog this answer is for: `open`, `save`, `pick` or `message`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Open(_) => "open",
            Self::Save(_) => "save",
            Self::Pick(_) => "pick",
            Self::Message(_) => "message",
        }
    }
}

/// Record of one answer that a dialog took from the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsumedAnswer {
    /// Title (or message) of the dialog request that took the answer.
    pub request: String,
    /// The answer that was given.
    pub answer: DialogAnswer,
}

impl ConsumedAnswer {
    /// One line for an audit log: kind, request and answer.
    pub fn describe(&self) -> String {
        format!(
            "dialog answer {} for {:?}: {:?}",
            self.answer.kind(),
            self.request,
            self.answer
        )
    }
}

/// Most consumed answers kept for [`take_consumed_answers`]; older ones go.
pub const CONSUMED_LIMIT: usize = 256;

static QUEUE: Mutex<VecDeque<DialogAnswer>> = Mutex::new(VecDeque::new());
static CONSUMED: Mutex<VecDeque<ConsumedAnswer>> = Mutex::new(VecDeque::new());

fn queue() -> std::sync::MutexGuard<'static, VecDeque<DialogAnswer>> {
    QUEUE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Queues `answer` for the next dialog of its kind.
pub fn queue_dialog_answer(answer: DialogAnswer) {
    queue().push_back(answer);
}

/// Answers still queued.
pub fn queued_dialog_answers() -> usize {
    queue().len()
}

/// Forgets every queued answer.
pub fn clear_dialog_answers() {
    queue().clear();
}

/// Returns, oldest first, and forgets the answers that dialogs took since
/// the last call (at most the last [`CONSUMED_LIMIT`]).
pub fn take_consumed_answers() -> Vec<ConsumedAnswer> {
    CONSUMED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain(..)
        .collect()
}

/// Takes the first queued answer that `pick` accepts and records the use.
fn take<T>(request: &str, pick: impl Fn(&DialogAnswer) -> Option<T>) -> Option<T> {
    let mut queue = queue();
    let index = queue.iter().position(|a| pick(a).is_some())?;
    let answer = queue.remove(index)?;
    let value = pick(&answer)?;
    let mut log = CONSUMED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if log.len() >= CONSUMED_LIMIT {
        log.pop_front();
    }
    log.push_back(ConsumedAnswer {
        request: request.to_owned(),
        answer,
    });
    Some(value)
}

fn message_subject(request: &MessageRequest) -> String {
    if request.title.is_empty() {
        request.text.clone()
    } else {
        request.title.clone()
    }
}

/// Native dialogs that answer from the queue first (automation mode).
pub struct ScriptedDialogs {
    inner: Arc<dyn NativeDialogs>,
}

impl std::fmt::Debug for ScriptedDialogs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptedDialogs").finish_non_exhaustive()
    }
}

impl ScriptedDialogs {
    /// Wraps the real dialogs.
    pub fn new(inner: Arc<dyn NativeDialogs>) -> Self {
        Self { inner }
    }
}

impl NativeDialogs for ScriptedDialogs {
    fn dialogs_platform(&self) -> &'static str {
        self.inner.dialogs_platform()
    }
    fn open_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        match take(&request.title, |a| match a {
            DialogAnswer::Open(path) => Some(path.clone()),
            _ => None,
        }) {
            Some(answer) => Ok(answer),
            None => self.inner.open_file(request),
        }
    }
    fn save_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        match take(&request.title, |a| match a {
            DialogAnswer::Save(path) => Some(path.clone()),
            _ => None,
        }) {
            Some(answer) => Ok(answer),
            None => self.inner.save_file(request),
        }
    }
    fn message(&self, request: &MessageRequest) -> PlatformResult<MessageResponse> {
        match take(&message_subject(request), |a| match a {
            DialogAnswer::Message(button) => Some(*button),
            _ => None,
        }) {
            Some(answer) => Ok(answer),
            None => self.inner.message(request),
        }
    }
    fn download_text(&self, file_name: &str, mime: &str, contents: &str) -> PlatformResult<()> {
        self.inner.download_text(file_name, mime, contents)
    }
    fn download_bytes(&self, file_name: &str, mime: &str, bytes: &[u8]) -> PlatformResult<()> {
        self.inner.download_bytes(file_name, mime, bytes)
    }
    fn pick(&self, request: &PickRequest) -> PlatformResult<Vec<PathBuf>> {
        match take_pick(&request.dialog.title) {
            Some(answer) => Ok(answer),
            None => self.inner.pick(request),
        }
    }
    fn pick_async(&self, request: PickRequest, on_done: PickCallback) {
        match take_pick(&request.dialog.title) {
            Some(answer) => on_done(Ok(answer)),
            None => self.inner.pick_async(request, on_done),
        }
    }
    fn pick_is_nonblocking(&self) -> bool {
        // Only a queued pick or open answer is taken by `pick`/`pick_async`,
        // so only those make a pick return at once. Other kinds stay queued
        // for their own dialogs and must not hide the real blocking pick.
        queue()
            .iter()
            .any(|a| matches!(a, DialogAnswer::Pick(_) | DialogAnswer::Open(_)))
            || self.inner.pick_is_nonblocking()
    }
    fn reveal_in_file_manager(&self, path: &Path) -> PlatformResult<()> {
        self.inner.reveal_in_file_manager(path)
    }
}

/// A pick takes a pick answer, or an open answer (one file).
fn take_pick(request: &str) -> Option<Vec<PathBuf>> {
    take(request, |a| match a {
        DialogAnswer::Pick(paths) => Some(paths.clone()),
        DialogAnswer::Open(path) => Some(path.iter().cloned().collect()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Real;
    impl NativeDialogs for Real {
        fn open_file(&self, _: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
            Ok(Some(PathBuf::from("real")))
        }
        fn save_file(&self, _: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
            Ok(None)
        }
        fn message(&self, _: &MessageRequest) -> PlatformResult<MessageResponse> {
            Ok(MessageResponse::Ok)
        }
    }

    /// The answer queue is one process-wide static, so tests that touch it
    /// take this lock to keep their queued answers to themselves.
    static QUEUE_TESTS: Mutex<()> = Mutex::new(());

    /// Inner dialogs that log each method that reaches them and answer with
    /// values of their own, so a wrapper that does not forward shows up.
    #[derive(Default)]
    struct Recording {
        calls: Mutex<Vec<&'static str>>,
    }

    impl Recording {
        fn called(&self, name: &'static str) {
            if let Ok(mut calls) = self.calls.lock() {
                calls.push(name);
            }
        }
    }

    impl NativeDialogs for Recording {
        fn dialogs_platform(&self) -> &'static str {
            self.called("dialogs_platform");
            "recording"
        }
        fn open_file(&self, _: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
            self.called("open_file");
            Ok(Some(PathBuf::from("inner-open")))
        }
        fn save_file(&self, _: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
            self.called("save_file");
            Ok(Some(PathBuf::from("inner-save")))
        }
        fn message(&self, _: &MessageRequest) -> PlatformResult<MessageResponse> {
            self.called("message");
            Ok(MessageResponse::Yes)
        }
        fn download_text(&self, _: &str, _: &str, _: &str) -> PlatformResult<()> {
            self.called("download_text");
            Ok(())
        }
        fn download_bytes(&self, _: &str, _: &str, _: &[u8]) -> PlatformResult<()> {
            self.called("download_bytes");
            Ok(())
        }
        fn pick(&self, _: &PickRequest) -> PlatformResult<Vec<PathBuf>> {
            self.called("pick");
            Ok(vec![PathBuf::from("inner-pick")])
        }
        fn pick_async(&self, _: PickRequest, on_done: PickCallback) {
            self.called("pick_async");
            on_done(Ok(vec![PathBuf::from("inner-async")]));
        }
        fn pick_is_nonblocking(&self) -> bool {
            self.called("pick_is_nonblocking");
            true
        }
        fn reveal_in_file_manager(&self, _: &Path) -> PlatformResult<()> {
            self.called("reveal_in_file_manager");
            Ok(())
        }
    }

    /// Every method of the wrapper, with no answer queued, reaches the inner
    /// dialogs once and returns what they return. A rest-of-the-world guard:
    /// it can pass already; it protects the forwarding from a later edit.
    #[test]
    fn every_method_of_the_wrapper_reaches_the_inner_dialogs() -> PlatformResult<()> {
        let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        clear_dialog_answers();
        let inner = Arc::new(Recording::default());
        let dialogs = ScriptedDialogs::new(inner.clone());
        let file = FileDialogRequest::default();
        let message = MessageRequest::default();
        assert_eq!(dialogs.open_file(&file)?, Some(PathBuf::from("inner-open")));
        assert_eq!(dialogs.save_file(&file)?, Some(PathBuf::from("inner-save")));
        assert_eq!(dialogs.message(&message)?, MessageResponse::Yes);
        dialogs.download_text("a.txt", "text/plain", "x")?;
        dialogs.download_bytes("a.bin", "application/octet-stream", &[1])?;
        assert_eq!(
            dialogs.pick(&PickRequest::default())?,
            vec![PathBuf::from("inner-pick")]
        );
        let (tx, rx) = std::sync::mpsc::channel();
        dialogs.pick_async(
            PickRequest::default(),
            Box::new(move |r| {
                let _ = tx.send(r);
            }),
        );
        assert_eq!(
            rx.recv().ok().and_then(Result::ok),
            Some(vec![PathBuf::from("inner-async")])
        );
        assert!(dialogs.pick_is_nonblocking());
        dialogs.reveal_in_file_manager(Path::new("a"))?;
        assert_eq!(dialogs.dialogs_platform(), "recording");
        let calls = inner.calls.lock().map(|c| c.clone()).unwrap_or_default();
        assert_eq!(
            calls,
            [
                "open_file",
                "save_file",
                "message",
                "download_text",
                "download_bytes",
                "pick",
                "pick_async",
                "pick_is_nonblocking",
                "reveal_in_file_manager",
                "dialogs_platform",
            ]
        );
        Ok(())
    }

    #[test]
    fn pick_is_nonblocking_only_when_a_pick_or_open_answer_is_queued() {
        let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        clear_dialog_answers();
        let dialogs = ScriptedDialogs::new(Arc::new(Real));
        // A message answer does not make a pick return at once: the pick
        // must still go to the real dialog, which blocks.
        queue_dialog_answer(DialogAnswer::Message(MessageResponse::Ok));
        assert!(!dialogs.pick_is_nonblocking());
        clear_dialog_answers();
        queue_dialog_answer(DialogAnswer::Pick(vec![PathBuf::from("x")]));
        assert!(dialogs.pick_is_nonblocking());
        clear_dialog_answers();
        queue_dialog_answer(DialogAnswer::Open(None));
        assert!(dialogs.pick_is_nonblocking());
        clear_dialog_answers();
    }

    #[test]
    fn a_used_answer_is_recorded_and_the_record_is_bounded() {
        let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        clear_dialog_answers();
        let _ = take_consumed_answers();
        let dialogs = ScriptedDialogs::new(Arc::new(Real));
        let request = MessageRequest {
            title: "Delete?".to_owned(),
            ..MessageRequest::default()
        };
        queue_dialog_answer(DialogAnswer::Message(MessageResponse::Yes));
        assert_eq!(dialogs.message(&request).ok(), Some(MessageResponse::Yes));
        let used = take_consumed_answers();
        assert_eq!(used.len(), 1);
        assert_eq!(used[0].request, "Delete?");
        assert_eq!(used[0].answer, DialogAnswer::Message(MessageResponse::Yes));
        assert!(used[0].describe().contains("message"));
        for _ in 0..CONSUMED_LIMIT + 5 {
            queue_dialog_answer(DialogAnswer::Message(MessageResponse::No));
            let _ = dialogs.message(&request);
        }
        assert_eq!(take_consumed_answers().len(), CONSUMED_LIMIT);
    }

    #[test]
    fn queued_answers_come_first_in_order_then_the_real_dialogs() -> PlatformResult<()> {
        let _guard = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        clear_dialog_answers();
        let dialogs = ScriptedDialogs::new(Arc::new(Real));
        let file = FileDialogRequest::default();
        queue_dialog_answer(DialogAnswer::Message(MessageResponse::No));
        queue_dialog_answer(DialogAnswer::Open(Some(PathBuf::from("a.png"))));
        queue_dialog_answer(DialogAnswer::Open(None));
        assert_eq!(dialogs.open_file(&file)?, Some(PathBuf::from("a.png")));
        assert_eq!(dialogs.open_file(&file)?, None);
        assert_eq!(dialogs.open_file(&file)?, Some(PathBuf::from("real")));
        let message = MessageRequest::default();
        assert_eq!(dialogs.message(&message)?, MessageResponse::No);
        queue_dialog_answer(DialogAnswer::Pick(vec![
            PathBuf::from("x"),
            PathBuf::from("y"),
        ]));
        let (tx, rx) = std::sync::mpsc::channel();
        dialogs.pick_async(
            PickRequest::default(),
            Box::new(move |r| {
                let _ = tx.send(r);
            }),
        );
        assert_eq!(
            rx.recv().ok().and_then(Result::ok).map(|v| v.len()),
            Some(2)
        );
        assert_eq!(queued_dialog_answers(), 0);
        Ok(())
    }
}
