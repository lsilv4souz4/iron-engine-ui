//! The UI thread's conductor (Swift `@MainActor` equivalent).

mod conductor;
mod drain;
mod handle;
mod lanes;
mod listen;
mod stats;
#[cfg(test)]
mod tests;
mod timers;
mod ui_poster;
pub use ui_poster::{current_ui_poster, install_current_ui_poster, UiPoster};

use crate::conductor::cancel::TaskHandle;
use crate::conductor::clock::Clock;
use crate::conductor::sync::Source;
use crate::conductor::timer::{
    install_main_driver, run_timer, timer_handle, timer_token, uninstall_main_driver, Deadline,
    MainSleepDriver, TimerEntry, TimerJob, TimerKind, TimerObserver, TimerQueue, MIN_PERIOD,
};
use crate::conductor::{lock, read, CancellationToken, Mailbox, MailboxError, Overflow, Reply};
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use lanes::*;

pub use conductor::MainConductor;
pub use handle::MainHandle;
pub use lanes::{
    set_job_origin_tracking, Priority, WakeNotifier, CLOCK_CHECK_INTERVAL,
    MAX_ITEMS_PER_LISTENER_RUN,
};
pub use listen::Coalesced;
pub use stats::{DrainBudget, DrainReport};
