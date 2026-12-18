//! A context-free address of the UI thread, so a crate below the core (a
//! platform backend) can post work there without naming the host context.
use super::*;
use std::cell::RefCell;

type PostFn = dyn Fn(Box<dyn FnOnce() + Send>) -> Result<(), MailboxError> + Send + Sync;

/// `Clone + Send + Sync` handle that posts jobs which do not need the host
/// context to the UI thread. Made from a [`MainHandle`] with
/// [`MainHandle::ui_poster`].
#[derive(Clone)]
#[must_use = "a poster only posts work; dropping it unused does nothing"]
pub struct UiPoster(Arc<PostFn>);

impl std::fmt::Debug for UiPoster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UiPoster")
    }
}

impl UiPoster {
    /// Queues `job` on the [`Priority::Normal`] lane, like [`MainHandle::post`].
    pub fn post(&self, job: impl FnOnce() + Send + 'static) -> Result<(), MailboxError> {
        (self.0)(Box::new(job))
    }
}

impl<C: ?Sized + 'static> MainHandle<C> {
    /// The same mailbox as a [`UiPoster`], for jobs that ignore the context.
    pub fn ui_poster(&self) -> UiPoster {
        let handle = self.clone();
        UiPoster(Arc::new(move |job| handle.post(move |_| job())))
    }
}

iron_thread_store::thread_store! {
    static CURRENT: RefCell<Option<UiPoster>> = const { RefCell::new(None) };
}

/// Poster of the host most recently created on this thread, or `None`
/// outside a host (for example in unit tests).
pub fn current_ui_poster() -> Option<UiPoster> {
    CURRENT.try_with(|c| c.borrow().clone()).ok().flatten()
}

/// Called by the host when it creates its mailbox on this thread.
#[doc(hidden)]
pub fn install_current_ui_poster(poster: UiPoster) {
    let _ = CURRENT.try_with(|c| *c.borrow_mut() = Some(poster));
}
