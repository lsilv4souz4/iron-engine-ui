//! The browser's session history, as a contract. On the web the
//! address bar, the Back and Forward buttons and reloading belong to the
//! browser; an app drawn on a canvas takes part through the History API
//! (`history.pushState`, `replaceState`, `go`, `history.state` and the
//! `popstate` event). This module says *what* the engine needs from it;
//! `iron-platform-web` binds it to the browser, [`MemoryBrowserHistory`]
//! stands in for it in tests, and every other platform answers with
//! [`UnsupportedBrowserHistory`]. `iron-platform-detect` picks one.
//!
//! The contract is single-threaded (the page has one UI thread) and
//! non-blocking. Addresses are those of the current document: path-absolute
//! (`/plates?page=2`, `/app/#/plates`) or a fragment (`#/plates`); the
//! origin never changes, as with `pushState`.

use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};

use crate::{PlatformError, PlatformResult};

/// The browser moved to another entry of the session history (Back,
/// Forward, `history.go`, a fragment link): what `popstate` carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPop {
    /// The address of the entry now shown: path, query and fragment.
    pub location: String,
    /// The state text stored with that entry, when it has one.
    pub state: Option<String>,
}

/// Called on every [`HistoryPop`], on the UI thread.
pub type PopListener = Box<dyn FnMut(&HistoryPop)>;

/// Keeps a [`BrowserHistory::subscribe`] listener alive; dropping it
/// removes the listener.
pub struct HistorySubscription {
    remove: Option<Box<dyn FnOnce()>>,
}

impl HistorySubscription {
    /// A subscription that runs `remove` when dropped (for implementations).
    pub fn new(remove: impl FnOnce() + 'static) -> Self {
        Self {
            remove: Some(Box::new(remove)),
        }
    }
}

impl fmt::Debug for HistorySubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistorySubscription")
            .finish_non_exhaustive()
    }
}

impl Drop for HistorySubscription {
    fn drop(&mut self) {
        if let Some(remove) = self.remove.take() {
            remove();
        }
    }
}

/// The session history of the page that runs the app.
pub trait BrowserHistory {
    /// Platform name written in the `Unsupported` errors of the default
    /// methods of this trait. A platform that answers with those defaults
    /// overrides only this method.
    fn history_platform(&self) -> &'static str {
        "this platform"
    }
    /// Whether this platform has a browser history. `false` everywhere but
    /// the web (and the test double); then the methods that change it
    /// answer [`PlatformError::Unsupported`].
    fn is_supported(&self) -> bool;
    /// The current address: path, query and fragment (`location.pathname
    /// + search + hash`). Empty without a browser.
    fn location(&self) -> String;
    /// The state text of the current entry (`history.state`), when it has one.
    fn state(&self) -> Option<String>;
    /// Adds an entry after the current one, dropping the forward entries
    /// (`pushState`). The address must belong to the current document.
    fn push(&self, address: &str, state: &str) -> PlatformResult<()>;
    /// Rewrites the current entry (`replaceState`).
    fn replace(&self, address: &str, state: &str) -> PlatformResult<()>;
    /// Moves `delta` entries (`history.go`). The move happens later: the
    /// [`HistoryPop`] arrives after this call returns. Out of range does
    /// nothing.
    fn go(&self, delta: i32) -> PlatformResult<()>;
    /// The page title (`document.title`).
    fn title(&self) -> String;
    /// Sets the page title. The browser shows it in the tab and keeps it
    /// with the entry in its history menu.
    fn set_title(&self, title: &str);
    /// A number that changes each time the page loads (a reload starts a
    /// new document on the same entry). Marks stored by an older document
    /// can be told apart with it.
    fn document_id(&self) -> u64;
    /// Listens to every [`HistoryPop`] while the subscription lives.
    fn subscribe(&self, listener: PopListener) -> PlatformResult<HistorySubscription>;
    /// Opens `address` in a new tab of the same browser, without access to
    /// this page (`noopener`). It accepts an address of this document, or an
    /// `http`/`https` URL ([`validate_leave_address`]).
    fn open_in_new_tab(&self, address: &str) -> PlatformResult<()>;
    /// The page leaves for `address` (`location.assign`): a page of
    /// the app's own site or an `http`/`https` URL
    /// ([`validate_leave_address`]). The app's document ends; the browser's
    /// Back loads it again on the entry it left, as a new document. Unsupported
    /// by default.
    fn assign(&self, address: &str) -> PlatformResult<()> {
        let _ = address;
        Err(PlatformError::unsupported(
            "browser history assign",
            self.history_platform(),
        ))
    }
}

/// Checks that `address` stays in the current document: path-absolute
/// (`/x`, not the network-path `//host/x`) or a fragment (`#x`).
pub fn validate_history_address(address: &str) -> PlatformResult<()> {
    let ok = (address.starts_with('/') && !address.starts_with("//")) || address.starts_with('#');
    if ok && !address.chars().any(char::is_control) {
        Ok(())
    } else {
        Err(PlatformError::InvalidInput(format!(
            "history address must be path-absolute or a fragment: {address:?}"
        )))
    }
}

/// Checks an address the page may leave for, or open in a new tab:
/// one of the current document ([`validate_history_address`]) or an
/// absolute `http`/`https` URL ([`crate::validate_url`], without `mailto`).
pub fn validate_leave_address(address: &str) -> PlatformResult<()> {
    if validate_history_address(address).is_ok() {
        return Ok(());
    }
    let scheme = address
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    match scheme.as_deref() {
        Some("http" | "https") => crate::validate_url(address),
        _ => Err(PlatformError::InvalidInput(format!(
            "the page may only leave for its own site or an http(s) URL: {address:?}"
        ))),
    }
}

/// The answer of platforms without a browser history.
#[derive(Debug, Clone, Copy)]
pub struct UnsupportedBrowserHistory {
    platform: &'static str,
}

impl UnsupportedBrowserHistory {
    /// The history of `platform` (named in the errors).
    pub fn new(platform: &'static str) -> Self {
        Self { platform }
    }

    fn error(&self) -> PlatformError {
        PlatformError::unsupported("browser history", self.platform)
    }
}

impl BrowserHistory for UnsupportedBrowserHistory {
    fn history_platform(&self) -> &'static str {
        self.platform
    }

    fn is_supported(&self) -> bool {
        false
    }
    fn location(&self) -> String {
        String::new()
    }
    fn state(&self) -> Option<String> {
        None
    }
    fn push(&self, _address: &str, _state: &str) -> PlatformResult<()> {
        Err(self.error())
    }
    fn replace(&self, _address: &str, _state: &str) -> PlatformResult<()> {
        Err(self.error())
    }
    fn go(&self, _delta: i32) -> PlatformResult<()> {
        Err(self.error())
    }
    fn title(&self) -> String {
        String::new()
    }
    fn set_title(&self, _title: &str) {}
    fn document_id(&self) -> u64 {
        0
    }
    fn subscribe(&self, _listener: PopListener) -> PlatformResult<HistorySubscription> {
        Err(self.error())
    }
    fn open_in_new_tab(&self, _address: &str) -> PlatformResult<()> {
        Err(self.error())
    }
    fn assign(&self, _address: &str) -> PlatformResult<()> {
        Err(self.error())
    }
}

#[derive(Debug, Clone)]
struct MemoryEntry {
    address: String,
    state: Option<String>,
}

struct MemoryInner {
    entries: Vec<MemoryEntry>,
    index: usize,
    title: String,
    document: u64,
    moves: Vec<i32>,
    listeners: Vec<(u64, u64, Option<PopListener>)>,
    next_listener: u64,
    tabs: Vec<String>,
    assigned: Vec<String>,
}

/// An in-memory session history that behaves like the browser's, for
/// tests: `go` waits for [`MemoryBrowserHistory::deliver`] (the browser
/// fires `popstate` after the call returns), [`MemoryBrowserHistory::back`]
/// and [`MemoryBrowserHistory::forward`] are the browser's buttons, and
/// [`MemoryBrowserHistory::reload`] starts a new document on the same
/// entry. Clones share the history.
#[derive(Clone)]
pub struct MemoryBrowserHistory {
    inner: Rc<RefCell<MemoryInner>>,
}

impl fmt::Debug for MemoryBrowserHistory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inner = self.inner.borrow();
        f.debug_struct("MemoryBrowserHistory")
            .field("entries", &inner.entries)
            .field("index", &inner.index)
            .finish_non_exhaustive()
    }
}

impl MemoryBrowserHistory {
    /// A history whose only entry is `address`, without state, as a page
    /// opened from the address bar.
    pub fn new(address: &str) -> Self {
        Self {
            inner: Rc::new(RefCell::new(MemoryInner {
                entries: vec![MemoryEntry {
                    address: address.to_owned(),
                    state: None,
                }],
                index: 0,
                title: String::new(),
                document: 1,
                moves: Vec::new(),
                listeners: Vec::new(),
                next_listener: 0,
                tabs: Vec::new(),
                assigned: Vec::new(),
            })),
        }
    }

    /// How many entries the history has.
    pub fn len(&self) -> usize {
        self.inner.borrow().entries.len()
    }

    /// Always `false`: a history has at least one entry.
    pub fn is_empty(&self) -> bool {
        self.inner.borrow().entries.is_empty()
    }

    /// The position of the current entry.
    pub fn index(&self) -> usize {
        self.inner.borrow().index
    }

    /// The addresses of every entry, oldest first.
    pub fn addresses(&self) -> Vec<String> {
        self.inner
            .borrow()
            .entries
            .iter()
            .map(|e| e.address.clone())
            .collect()
    }

    /// The addresses given to [`BrowserHistory::open_in_new_tab`].
    pub fn opened_tabs(&self) -> Vec<String> {
        self.inner.borrow().tabs.clone()
    }

    /// The addresses given to [`BrowserHistory::assign`].
    pub fn assigned(&self) -> Vec<String> {
        self.inner.borrow().assigned.clone()
    }

    /// Runs the moves asked by `go`, firing a [`HistoryPop`] for each one
    /// that lands on another entry. Returns how many were fired.
    pub fn deliver(&self) -> usize {
        let moves = std::mem::take(&mut self.inner.borrow_mut().moves);
        moves
            .into_iter()
            .filter(|delta| self.travel(*delta))
            .count()
    }

    /// The browser's Back button: one entry back, with its event.
    pub fn back(&self) {
        self.travel(-1);
    }

    /// The browser's Forward button.
    pub fn forward(&self) {
        self.travel(1);
    }

    /// Reloads the page: a new document on the same entry (address and
    /// state kept). The listeners of the old document hear nothing more,
    /// and moves not yet delivered are lost.
    pub fn reload(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.document += 1;
        inner.moves.clear();
    }

    /// The user typed `address` in the address bar: a new document on a
    /// new entry (the forward entries are dropped).
    pub fn type_address(&self, address: &str) {
        let mut inner = self.inner.borrow_mut();
        inner.document += 1;
        inner.moves.clear();
        let next = inner.index + 1;
        inner.entries.truncate(next);
        inner.entries.push(MemoryEntry {
            address: address.to_owned(),
            state: None,
        });
        inner.index = next;
    }

    fn travel(&self, delta: i32) -> bool {
        let (pop, document) = {
            let mut inner = self.inner.borrow_mut();
            let target = i64::try_from(inner.index).unwrap_or(i64::MAX) + i64::from(delta);
            let Some(target) = usize::try_from(target)
                .ok()
                .filter(|t| *t < inner.entries.len() && delta != 0)
            else {
                return false;
            };
            inner.index = target;
            let Some(entry) = inner.entries.get(target) else {
                return false;
            };
            (
                HistoryPop {
                    location: entry.address.clone(),
                    state: entry.state.clone(),
                },
                inner.document,
            )
        };
        // The listeners run without the borrow: they may push or go.
        let ids: Vec<u64> = self
            .inner
            .borrow()
            .listeners
            .iter()
            .filter(|(_, doc, _)| *doc == document)
            .map(|(id, _, _)| *id)
            .collect();
        for id in ids {
            let taken = self
                .inner
                .borrow_mut()
                .listeners
                .iter_mut()
                .find(|(i, _, _)| *i == id)
                .and_then(|(_, _, listener)| listener.take());
            if let Some(mut listener) = taken {
                listener(&pop);
                if let Some(slot) = self
                    .inner
                    .borrow_mut()
                    .listeners
                    .iter_mut()
                    .find(|(i, _, _)| *i == id)
                {
                    slot.2 = Some(listener);
                }
            }
        }
        true
    }

    fn write(&self, address: &str, state: &str, push: bool) -> PlatformResult<()> {
        validate_history_address(address)?;
        let mut inner = self.inner.borrow_mut();
        let entry = MemoryEntry {
            address: address.to_owned(),
            state: Some(state.to_owned()),
        };
        if push {
            let next = inner.index + 1;
            inner.entries.truncate(next);
            inner.entries.push(entry);
            inner.index = next;
        } else {
            let index = inner.index;
            if let Some(slot) = inner.entries.get_mut(index) {
                *slot = entry;
            }
        }
        Ok(())
    }
}

impl BrowserHistory for MemoryBrowserHistory {
    fn is_supported(&self) -> bool {
        true
    }
    fn location(&self) -> String {
        let inner = self.inner.borrow();
        inner
            .entries
            .get(inner.index)
            .map(|e| e.address.clone())
            .unwrap_or_default()
    }
    fn state(&self) -> Option<String> {
        let inner = self.inner.borrow();
        inner.entries.get(inner.index).and_then(|e| e.state.clone())
    }
    fn push(&self, address: &str, state: &str) -> PlatformResult<()> {
        self.write(address, state, true)
    }
    fn replace(&self, address: &str, state: &str) -> PlatformResult<()> {
        self.write(address, state, false)
    }
    fn go(&self, delta: i32) -> PlatformResult<()> {
        if delta != 0 {
            self.inner.borrow_mut().moves.push(delta);
        }
        Ok(())
    }
    fn title(&self) -> String {
        self.inner.borrow().title.clone()
    }
    fn set_title(&self, title: &str) {
        title.clone_into(&mut self.inner.borrow_mut().title);
    }
    fn document_id(&self) -> u64 {
        self.inner.borrow().document
    }
    fn subscribe(&self, listener: PopListener) -> PlatformResult<HistorySubscription> {
        let mut inner = self.inner.borrow_mut();
        let id = inner.next_listener;
        inner.next_listener += 1;
        let document = inner.document;
        inner.listeners.push((id, document, Some(listener)));
        let weak: Weak<RefCell<MemoryInner>> = Rc::downgrade(&self.inner);
        Ok(HistorySubscription::new(move || {
            if let Some(inner) = weak.upgrade() {
                if let Ok(mut inner) = inner.try_borrow_mut() {
                    inner.listeners.retain(|(i, _, _)| *i != id);
                }
            }
        }))
    }
    fn open_in_new_tab(&self, address: &str) -> PlatformResult<()> {
        validate_leave_address(address)?;
        self.inner.borrow_mut().tabs.push(address.to_owned());
        Ok(())
    }
    /// A new entry for `address`, after the current one, in a new document:
    /// the listeners of the app's document hear nothing more.
    fn assign(&self, address: &str) -> PlatformResult<()> {
        validate_leave_address(address)?;
        let mut inner = self.inner.borrow_mut();
        inner.assigned.push(address.to_owned());
        inner.document += 1;
        inner.moves.clear();
        let next = inner.index + 1;
        inner.entries.truncate(next);
        inner.entries.push(MemoryEntry {
            address: address.to_owned(),
            state: None,
        });
        inner.index = next;
        Ok(())
    }
}
