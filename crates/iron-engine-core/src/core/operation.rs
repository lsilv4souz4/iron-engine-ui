//! The identity of an asynchronous operation, from the call that started it
//! to the writes it made on the UI thread.
//!
//! Part of the `inspector` feature; a build without it carries none of this
//! (the calls below compile to nothing). While a causality recording is on
//! ([`set_causality`](crate::core::graph::set_causality)), each
//! [`Resource`](crate::core::resource::Resource) load and each delivery of a
//! [`RemoteSignal`](crate::core::conductor::RemoteSignal) is one operation:
//! where it was started, when its job began and ended on the worker, when
//! its answer was applied on the UI thread and how it ended. The graph tags
//! every write made while the answer is applied with the operation's number
//! ([`CausalEvent::Write`](crate::core::graph::CausalEvent)), and the host
//! marks the end of each frame
//! ([`note_frame`](crate::core::graph::note_frame)): together they answer
//! "which operation made this frame repaint, and where did its time go".
//!
//! The record itself lives in the runtime
//! ([`iron_engine_runtime::conductor::operation`]), which also follows each
//! job sent to an executor and the input the host hands to the app: one
//! chain from the user's input to the frame.

#[cfg(feature = "inspector")]
pub use iron_engine_runtime::conductor::operation::{operations, OperationRecord};

/// Where an operation was started (a source location with `inspector`).
#[cfg(feature = "inspector")]
pub(crate) type Origin = &'static std::panic::Location<'static>;
/// Where an operation was started (a source location with `inspector`).
#[cfg(not(feature = "inspector"))]
#[derive(Debug, Clone, Copy)]
pub(crate) struct Origin;

/// The caller's location, for a function that is `track_caller` with the
/// `inspector` feature.
#[cfg_attr(feature = "inspector", track_caller)]
#[inline(always)]
pub(crate) fn origin() -> Origin {
    #[cfg(feature = "inspector")]
    {
        std::panic::Location::caller()
    }
    #[cfg(not(feature = "inspector"))]
    {
        Origin
    }
}

/// One operation being followed. Costs nothing without `inspector`, and one
/// atomic load per call while no recording is on.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Op {
    #[cfg(feature = "inspector")]
    id: u64,
}

#[cfg(not(feature = "inspector"))]
impl Op {
    #[inline(always)]
    pub(crate) fn begin(_kind: &'static str, _origin: Origin) -> Self {
        Self {}
    }
    #[inline(always)]
    pub(crate) fn spawning<R>(self, f: impl FnOnce() -> R) -> R {
        f()
    }
    #[inline(always)]
    pub(crate) fn end(self, _outcome: &'static str) {}
    #[inline(always)]
    pub(crate) fn applying<R>(self, f: impl FnOnce() -> R) -> R {
        f()
    }
}

#[cfg(feature = "inspector")]
impl Op {
    /// A new operation, when a recording is on.
    pub(crate) fn begin(kind: &'static str, origin: Origin) -> Self {
        Self {
            id: ops::begin(kind, origin),
        }
    }
    /// Runs `f`, in which the job sent to an executor is this operation's
    /// work (its times are this operation's), not an operation of its own.
    pub(crate) fn spawning<R>(self, f: impl FnOnce() -> R) -> R {
        ops::adopting(self.id, f)
    }
    /// How it ended; the first answer stays.
    pub(crate) fn end(self, outcome: &'static str) {
        ops::end(self.id, outcome);
    }
    /// Runs `f` on the UI thread with the graph's writes tagged with this
    /// operation.
    pub(crate) fn applying<R>(self, f: impl FnOnce() -> R) -> R {
        if self.id == 0 {
            return f();
        }
        ops::applied(self.id);
        ops::with_current(self.id, f)
    }
}

#[cfg(feature = "inspector")]
use iron_engine_runtime::conductor::operation as ops;

/// Follows the causality recording of a thread's graph; see
/// [`set_recording`](iron_engine_runtime::conductor::operation::set_recording).
#[cfg(feature = "inspector")]
pub(crate) fn set_recording(was_on: bool, on: bool) -> u64 {
    ops::set_recording(was_on, on)
}
