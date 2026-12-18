//! Close notices: a component that closes tells its ancestors, up to the
//! nearest close boundary (the main dock).
//!
//! Events in this tree flow down, never up. A closing component therefore
//! calls [`announce_close`], which only queues the notice. The host (or the
//! dock, for its own panels) delivers queued notices with
//! [`deliver_close_notices`] once the event that caused them is handled. One
//! walk finds the source and, on the way back up, calls
//! [`Widget::on_descendant_closed`] on the ancestors the notice's
//! [`CloseReach`] selects, nearest first. Any of them can stop the climb.
//! Application-wide observers ([`on_close_notice`]) see every notice once,
//! including those whose source was already gone from the tree.
//!
//! Nothing runs while the queue is empty: delivery checks one thread-local
//! length and returns.

use std::cell::RefCell;
use std::rc::Rc;

use super::widget::{Widget, WidgetId};

/// Why a component closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CloseReason {
    /// The user closed it (close button, gesture, shortcut, click outside).
    User,
    /// The application closed it from code.
    Programmatic,
    /// It failed and the failure guardian removed it.
    Failure,
}

/// Which ancestors hear about a close.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CloseReach {
    /// Only the direct parent.
    Parent,
    /// Every ancestor, nearest first, up to and including the nearest close
    /// boundary (the main dock). Default.
    #[default]
    Ancestors,
    /// Only the nearest close boundary.
    Boundary,
}

/// What an ancestor does with a notice it received.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClosePropagation {
    /// Let the notice keep climbing. Default.
    #[default]
    Continue,
    /// The notice was handled here; ancestors further up do not hear it.
    Stop,
}

/// A component closed.
#[derive(Clone, Debug, PartialEq)]
pub struct CloseNotice {
    /// The component that closed.
    pub source: WidgetId,
    /// Why it closed.
    pub reason: CloseReason,
    /// Who hears about it.
    pub reach: CloseReach,
    /// Optional application key (a panel id, a document name).
    pub key: Option<String>,
}

impl CloseNotice {
    /// A notice from `source` with the default reach ([`CloseReach::Ancestors`]).
    pub fn new(source: WidgetId, reason: CloseReason) -> Self {
        Self {
            source,
            reason,
            reach: CloseReach::default(),
            key: None,
        }
    }

    /// Sets who hears about the close.
    pub fn with_reach(mut self, reach: CloseReach) -> Self {
        self.reach = reach;
        self
    }

    /// Attaches an application key.
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
}

/// Handle of an application-wide close observer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CloseObserverId(u64);

type Observer = Rc<dyn Fn(&CloseNotice)>;

#[derive(Default)]
struct State {
    queue: Vec<CloseNotice>,
    observers: Vec<(CloseObserverId, Observer)>,
    next_observer: u64,
}

iron_thread_store::thread_store! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Queues a close notice. Delivered by the next [`deliver_close_notices`].
pub fn announce_close(notice: CloseNotice) {
    STATE.with(|s| s.borrow_mut().queue.push(notice));
}

/// `true` while notices wait for delivery.
pub fn has_pending_close_notices() -> bool {
    STATE.with(|s| !s.borrow().queue.is_empty())
}

/// Registers an application-wide observer that sees every delivered notice,
/// after the ancestors and whether or not one of them stopped it.
pub fn on_close_notice(observer: impl Fn(&CloseNotice) + 'static) -> CloseObserverId {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.next_observer += 1;
        let id = CloseObserverId(s.next_observer);
        s.observers.push((id, Rc::new(observer)));
        id
    })
}

/// Removes an observer. `false` if it was already gone.
pub fn remove_close_observer(id: CloseObserverId) -> bool {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let before = s.observers.len();
        s.observers.retain(|(other, _)| *other != id);
        s.observers.len() != before
    })
}

/// Delivers every queued notice inside `root`'s tree. Returns how many were
/// delivered. Notices queued while delivering (a parent that closes itself in
/// response) are delivered in the same call.
pub fn deliver_close_notices(root: &mut dyn Widget) -> usize {
    let mut delivered = 0;
    loop {
        let batch = STATE.with(|s| std::mem::take(&mut s.borrow_mut().queue));
        if batch.is_empty() {
            return delivered;
        }
        for notice in batch {
            deliver_close(root, &notice);
            delivered += 1;
        }
    }
}

/// [`deliver_close_notices`] for several trees, the windows of one
/// thread. The queue is one per thread, so the first window to deliver took
/// every notice and a notice whose source lived in another window found no
/// source and reached none of its ancestors. Each notice now climbs in the
/// tree that holds its source; application observers hear it once.
pub fn deliver_close_notices_to(roots: &mut [&mut (dyn Widget + 'static)]) -> usize {
    let mut delivered = 0;
    loop {
        let batch = STATE.with(|s| std::mem::take(&mut s.borrow_mut().queue));
        if batch.is_empty() {
            return delivered;
        }
        for notice in batch {
            let found = roots
                .iter_mut()
                .any(|root| !matches!(climb(&mut **root, &notice, None), Climb::Absent));
            finish(found, &notice);
            delivered += 1;
        }
    }
}

/// Delivers one notice right away inside `root`'s tree, without the queue.
/// For owners that are about to remove the source (the dock closing a panel):
/// they deliver while the source is still in the tree. Returns `true` when the
/// source was found.
pub fn deliver_close(root: &mut dyn Widget, notice: &CloseNotice) -> bool {
    finish(!matches!(climb(root, notice, None), Climb::Absent), notice)
}

/// Like [`deliver_close`], for a source that is not walkable (an inactive
/// tab, already taken out): `holder` is the widget that owned it and hears the
/// notice as its parent. Returns `true` when `holder` was found.
pub fn deliver_close_at(root: &mut dyn Widget, holder: WidgetId, notice: &CloseNotice) -> bool {
    finish(
        !matches!(climb(root, notice, Some(holder)), Climb::Absent),
        notice,
    )
}

fn finish(found: bool, notice: &CloseNotice) -> bool {
    let observers: Vec<Observer> = STATE.with(|s| {
        s.borrow()
            .observers
            .iter()
            .map(|(_, o)| o.clone())
            .collect()
    });
    for observer in observers {
        observer(notice);
    }
    found
}

/// Result of looking for the source under one node.
enum Climb {
    Absent,
    /// Found; `depth` is the distance from the source to this node's child.
    Climbing {
        depth: usize,
    },
    /// Found and nobody above may hear it any more.
    Done,
}

fn climb(node: &mut dyn Widget, notice: &CloseNotice, holder: Option<WidgetId>) -> Climb {
    let depth = if holder == Some(node.id()) {
        0
    } else if holder.is_none() && node.id() == notice.source {
        return Climb::Climbing { depth: 0 };
    } else {
        let mut below = Climb::Absent;
        node.visit_children_mut(&mut |child| {
            if matches!(below, Climb::Absent) {
                below = climb(child, notice, holder);
            }
        });
        let Climb::Climbing { depth } = below else {
            return below;
        };
        depth
    };
    // This node is an ancestor at distance `depth + 1`.
    let boundary = node.is_close_boundary();
    let hears = match notice.reach {
        CloseReach::Parent => depth == 0,
        CloseReach::Ancestors => true,
        CloseReach::Boundary => boundary,
    };
    let stopped = hears && node.on_descendant_closed(notice) == ClosePropagation::Stop;
    let finished = stopped || boundary || (notice.reach == CloseReach::Parent && depth == 0);
    if finished {
        Climb::Done
    } else {
        Climb::Climbing { depth: depth + 1 }
    }
}
