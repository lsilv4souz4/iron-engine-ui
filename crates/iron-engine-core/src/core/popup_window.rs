//! # Popups as OS windows
//!
//! A menu, tooltip or popover that does not fit the window may leave it: the
//! widget asks for an undecorated, always-on-top, non-activating window at a
//! screen position, and paints its popup there. Nothing here depends on a
//! windowing library, in the spirit of [`window_control`](crate::core::window_control):
//!
//! * the host says whether it can do it ([`set_os_popup_windows_available`];
//!   Windows first, the others fall back to painting inside the window);
//! * a widget posts [`PopupWindowRequest`]s to a per-thread queue
//!   ([`open_popup_window`], [`update_popup_window`], [`close_popup_window`])
//!   and the host drains them every frame ([`take_popup_window_requests`]);
//! * pointer and key events the host delivers to the popup window's root
//!   come back to the owning widget through [`push_popup_window_event`] /
//!   [`take_popup_window_events`] (the root in the window is a mirror; the
//!   real popup stays in the widget tree of the main window);
//! * the host tells the widget when the popup window must go (the main
//!   window lost focus, the window was destroyed) with
//!   [`dismiss_popup_window`] / [`take_popup_window_dismissal`].
//!
//! Positions and sizes are in dp relative to the main window's client area;
//! the host converts to screen pixels. Everything is per thread and costs
//! nothing while no popup is out.

use std::cell::{Cell, RefCell};

use crate::core::widget::Widget;
use crate::js::events::DomEvent;

/// Identity of a popup window, given by [`open_popup_window`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PopupWindowId(pub u64);

/// What a widget asks of the host.
pub enum PopupWindowRequest {
    /// Open a window at `position` (dp, main-window client origin) with
    /// `size` (dp) and `root` as its whole content.
    Open {
        /// The new window.
        id: PopupWindowId,
        /// The window's root widget (a mirror of the popup).
        root: Box<dyn Widget>,
        /// Top-left corner, dp, relative to the main window's client area.
        position: (f32, f32),
        /// Width and height in dp.
        size: (f32, f32),
    },
    /// Replace the window's root (the popup changed: hover, submenu...).
    Update {
        /// The window.
        id: PopupWindowId,
        /// The new root.
        root: Box<dyn Widget>,
        /// New top-left corner, dp.
        position: (f32, f32),
        /// New size, dp.
        size: (f32, f32),
    },
    /// Close and destroy the window.
    Close {
        /// The window.
        id: PopupWindowId,
    },
}

impl std::fmt::Debug for PopupWindowRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open {
                id, position, size, ..
            } => f
                .debug_struct("Open")
                .field("id", id)
                .field("position", position)
                .field("size", size)
                .finish_non_exhaustive(),
            Self::Update {
                id, position, size, ..
            } => f
                .debug_struct("Update")
                .field("id", id)
                .field("position", position)
                .field("size", size)
                .finish_non_exhaustive(),
            Self::Close { id } => f.debug_struct("Close").field("id", id).finish(),
        }
    }
}

impl PopupWindowRequest {
    /// The window the request is about.
    pub fn id(&self) -> PopupWindowId {
        match self {
            Self::Open { id, .. } | Self::Update { id, .. } | Self::Close { id } => *id,
        }
    }
}

iron_thread_store::thread_store! {
    static AVAILABLE: Cell<bool> = const { Cell::new(false) };
    static NEXT: Cell<u64> = const { Cell::new(1) };
    static REQUESTS: RefCell<Vec<PopupWindowRequest>> = const { RefCell::new(Vec::new()) };
    static EVENTS: RefCell<Vec<(PopupWindowId, DomEvent)>> = const { RefCell::new(Vec::new()) };
    static DISMISSED: RefCell<Vec<PopupWindowId>> = const { RefCell::new(Vec::new()) };
}

/// The host declares whether it can open popup windows on this thread.
/// Widgets that asked for OS popups paint inside the window when it is `false`.
pub fn set_os_popup_windows_available(available: bool) {
    AVAILABLE.with(|a| a.set(available));
}

/// Whether the host of this thread opens popup windows.
pub fn os_popup_windows_available() -> bool {
    AVAILABLE.with(Cell::get)
}

/// A fresh id for a popup window (the mirror root carries it before the
/// window is asked for).
pub fn allocate_popup_window_id() -> PopupWindowId {
    PopupWindowId(NEXT.with(|n| {
        let id = n.get();
        n.set(id.wrapping_add(1).max(1));
        id
    }))
}

/// Asks for popup window `id`; the host opens it on its next frame.
pub fn open_popup_window(
    id: PopupWindowId,
    root: Box<dyn Widget>,
    position: (f32, f32),
    size: (f32, f32),
) {
    REQUESTS.with(|q| {
        q.borrow_mut().push(PopupWindowRequest::Open {
            id,
            root,
            position,
            size,
        })
    });
}

/// Replaces the content (and geometry) of an open popup window.
pub fn update_popup_window(
    id: PopupWindowId,
    root: Box<dyn Widget>,
    position: (f32, f32),
    size: (f32, f32),
) {
    REQUESTS.with(|q| {
        let mut q = q.borrow_mut();
        // Two updates in one frame: the last one wins.
        q.retain(|r| !matches!(r, PopupWindowRequest::Update { id: other, .. } if *other == id));
        q.push(PopupWindowRequest::Update {
            id,
            root,
            position,
            size,
        });
    });
}

/// Closes a popup window. Pending events and dismissals of it are dropped.
pub fn close_popup_window(id: PopupWindowId) {
    REQUESTS.with(|q| {
        let mut q = q.borrow_mut();
        // Never opened on the host yet: nothing to close there.
        let unopened = q
            .iter()
            .position(|r| matches!(r, PopupWindowRequest::Open { id: other, .. } if *other == id));
        match unopened {
            Some(index) => {
                q.remove(index);
                q.retain(|r| r.id() != id);
            }
            None => {
                q.retain(|r| r.id() != id);
                q.push(PopupWindowRequest::Close { id });
            }
        }
    });
    EVENTS.with(|e| e.borrow_mut().retain(|(other, _)| *other != id));
    DISMISSED.with(|d| d.borrow_mut().retain(|other| *other != id));
}

/// Takes the pending requests, oldest first (the host, once per frame).
pub fn take_popup_window_requests() -> Vec<PopupWindowRequest> {
    REQUESTS.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// Requests waiting for the host.
pub fn pending_popup_window_requests() -> usize {
    REQUESTS.with(|q| q.borrow().len())
}

/// The popup window's root (a mirror) hands an event, already in the main
/// window's coordinates, back to the owning widget.
pub fn push_popup_window_event(id: PopupWindowId, event: DomEvent) {
    EVENTS.with(|e| e.borrow_mut().push((id, event)));
}

/// Events the owning widget has not handled yet, oldest first.
pub fn take_popup_window_events(id: PopupWindowId) -> Vec<DomEvent> {
    EVENTS.with(|e| {
        let mut e = e.borrow_mut();
        if !e.iter().any(|(other, _)| *other == id) {
            return Vec::new();
        }
        let (mine, rest): (Vec<_>, Vec<_>) = e.drain(..).partition(|(other, _)| *other == id);
        *e = rest;
        mine.into_iter().map(|(_, event)| event).collect()
    })
}

/// The host asks the owner to close this popup (the window was destroyed
/// or the main window lost focus).
pub fn dismiss_popup_window(id: PopupWindowId) {
    DISMISSED.with(|d| {
        let mut d = d.borrow_mut();
        if !d.contains(&id) {
            d.push(id);
        }
    });
}

/// Every popup window out there must close (the main window lost focus).
pub fn dismiss_all_popup_windows(open: &[PopupWindowId]) {
    for id in open {
        dismiss_popup_window(*id);
    }
}

/// Whether the host asked this popup to close; the answer is consumed.
pub fn take_popup_window_dismissal(id: PopupWindowId) -> bool {
    DISMISSED.with(|d| {
        let mut d = d.borrow_mut();
        match d.iter().position(|other| *other == id) {
            Some(index) => {
                d.remove(index);
                true
            }
            None => false,
        }
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::core::widget::FlexContainer;
    use crate::js::events::DomEventKind;

    #[cfg_attr(feature = "inspector", track_caller)]
    fn root() -> Box<dyn Widget> {
        Box::new(FlexContainer::col())
    }

    #[test]
    fn requests_queue_in_order_and_close_cancels_an_unopened_window() {
        let _ = take_popup_window_requests();
        let (a, b) = (allocate_popup_window_id(), allocate_popup_window_id());
        open_popup_window(a, root(), (10.0, 20.0), (100.0, 200.0));
        open_popup_window(b, root(), (0.0, 0.0), (10.0, 10.0));
        assert_ne!(a, b);
        update_popup_window(a, root(), (10.0, 20.0), (100.0, 220.0));
        update_popup_window(a, root(), (10.0, 20.0), (100.0, 240.0));
        close_popup_window(b);
        let requests = take_popup_window_requests();
        let kinds: Vec<String> = requests.iter().map(|r| format!("{r:?}")).collect();
        assert_eq!(requests.len(), 2, "{kinds:?}");
        assert!(matches!(requests[0], PopupWindowRequest::Open { id, .. } if id == a));
        assert!(
            matches!(requests[1], PopupWindowRequest::Update { id, size, .. } if id == a && size == (100.0, 240.0)),
            "the last update wins: {kinds:?}"
        );
        close_popup_window(a);
        let requests = take_popup_window_requests();
        assert!(matches!(requests.as_slice(), [PopupWindowRequest::Close { id }] if *id == a));
        assert_eq!(pending_popup_window_requests(), 0);
    }

    #[test]
    fn events_and_dismissals_reach_their_owner_only() {
        let (a, b) = (allocate_popup_window_id(), allocate_popup_window_id());
        open_popup_window(a, root(), (0.0, 0.0), (1.0, 1.0));
        open_popup_window(b, root(), (0.0, 0.0), (1.0, 1.0));
        let _ = take_popup_window_requests();
        push_popup_window_event(a, DomEvent::new(DomEventKind::Click));
        push_popup_window_event(b, DomEvent::new(DomEventKind::PointerLeave));
        push_popup_window_event(a, DomEvent::new(DomEventKind::Focus));
        let mine = take_popup_window_events(a);
        assert_eq!(mine.len(), 2);
        assert!(matches!(mine[0].kind, DomEventKind::Click));
        assert!(take_popup_window_events(a).is_empty());
        assert_eq!(take_popup_window_events(b).len(), 1);
        dismiss_all_popup_windows(&[a, b]);
        assert!(take_popup_window_dismissal(a));
        assert!(!take_popup_window_dismissal(a), "consumed");
        close_popup_window(b);
        assert!(
            !take_popup_window_dismissal(b),
            "closing drops its dismissal"
        );
        let _ = take_popup_window_requests();
    }

    #[test]
    fn availability_is_off_until_a_host_says_otherwise() {
        set_os_popup_windows_available(false);
        assert!(!os_popup_windows_available());
        set_os_popup_windows_available(true);
        assert!(os_popup_windows_available());
        set_os_popup_windows_available(false);
    }
}
