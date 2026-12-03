//! an open popup that the app rebuilds (its region redraws when the
//! model changes: an autosave, a message from the background) comes back
//! open, as the editors take the focus back.
//!
//! Each popup that keeps "open" itself holds an [`OpenCarry`]. It notes, at
//! every layout, whether the popup is open; when the popup is dropped open,
//! its id, kind and label wait in a slot. The new instance, at its first
//! layout:
//! - with the same id (`with_id`, or built inside `keyed`), in the layout
//!   run of the drop or the next one, opens again;
//! - with another id but the same kind and label, stays closed and the
//!   observer records `open_popup_rebuilt`, asking for a stable id.
//!
//! A popup whose open state lives in a controller the app keeps
//! (`PopoverController` passed by the app) does not carry anything: the app
//! decides, and may have closed it just before the rebuild.

use std::cell::RefCell;

use iron_engine_core::core::widget::{layout_run, WidgetId};

/// What dropped widgets left for their rebuild, by id. Every carry of
/// a rebuilt widget (a questionnaire's step, a diff's mode, a chat's scroll)
/// keeps its slots here, so none decides "rebuild" on its own clock: the
/// diff view and the chat list measured a 500 ms window, the kind of
/// timing check removed from the popups. A slot lives while [`is_rebuild_of`] holds.
// Shared with iron-components and iron-components-document.
#[doc(hidden)]
#[derive(Debug)]
pub struct RebuildSlots<T> {
    slots: Vec<(WidgetId, T, u64)>,
}

impl<T> RebuildSlots<T> {
    /// No slot.
    #[doc(hidden)]
    pub const fn new() -> Self {
        Self { slots: Vec::new() }
    }

    /// `id` was dropped now with `value`; an older slot of the same id goes.
    #[doc(hidden)]
    pub fn keep(&mut self, id: WidgetId, value: T) {
        self.slots
            .retain(|(was, _, run)| *was != id && is_rebuild_of(*run));
        self.slots.push((id, value, layout_run()));
    }

    /// What `id` left, if it was dropped in this layout run or the last one.
    #[doc(hidden)]
    pub fn take(&mut self, id: WidgetId) -> Option<T> {
        self.slots.retain(|(_, _, run)| is_rebuild_of(*run));
        let at = self.slots.iter().position(|(was, _, _)| *was == id)?;
        Some(self.slots.swap_remove(at).1)
    }
}

impl<T> Default for RebuildSlots<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether an instance laid out now is the rebuild of one dropped
/// in layout run `dropped`: the same run (the app rebuilt it inside a
/// layout) or the next one (the app rebuilt it in an event; the next frame
/// lays it out). A later run is another page of the app, however soon it
/// came. Before, a 500 ms wall-clock window decided: a rebuild slower than
/// that (a loaded machine, a slow model) came back closed, and on wasm32,
/// whose clock does not advance before the host sets one, any later
/// instance with the same id opened.
// Shared with iron-components.
#[doc(hidden)]
pub fn is_rebuild_of(dropped: u64) -> bool {
    layout_run().wrapping_sub(dropped) <= 1
}

struct DroppedOpen {
    id: WidgetId,
    kind: &'static str,
    label: String,
    /// The layout run of the drop.
    run: u64,
    point: Option<[f32; 2]>,
}

thread_local! {
    static DROPPED_OPEN: RefCell<Option<DroppedOpen>> = const { RefCell::new(None) };
}

/// What a popup carries across the app's rebuild (see the module).
#[derive(Debug)]
// Shared with iron-components.
#[doc(hidden)]
pub struct OpenCarry {
    kind: &'static str,
    /// Not laid out yet.
    fresh: bool,
    /// Open at the last layout, with the id and label it had then.
    open: Option<(WidgetId, String)>,
    /// Where a popup opened at a point (a context menu) was, and where the
    /// instance that opened again must be.
    point: Option<[f32; 2]>,
    adopted_point: Option<[f32; 2]>,
}

impl OpenCarry {
    /// `kind` names the popup family in the warning ("select", "menu").
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn new(kind: &'static str) -> Self {
        Self {
            kind,
            fresh: true,
            open: None,
            point: None,
            adopted_point: None,
        }
    }

    /// At every layout. Returns `true` once, at the first layout of an
    /// instance that must open again (see the module). `label` is read only
    /// when needed: when the popup is open, or another instance was just
    /// dropped open.
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn layout(&mut self, id: WidgetId, open: bool, label: impl FnOnce() -> String) -> bool {
        let mut label = Some(label);
        let mut reopen = false;
        if std::mem::take(&mut self.fresh) {
            reopen = self.adopt(id, &mut label);
        }
        self.open = (open || reopen).then(|| (id, label.take().map_or_else(String::new, |f| f())));
        reopen
    }

    /// A popup opened at a point (a context menu) says where.
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn set_point(&mut self, point: [f32; 2]) {
        self.point = Some(point);
    }

    /// Where the dropped instance was open, once, after `layout` answered
    /// `true`.
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn take_adopted_point(&mut self) -> Option<[f32; 2]> {
        self.adopted_point.take()
    }

    /// The popup just opened or closed (an event, not a layout): a rebuild
    /// before the next layout still knows.
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn note(&mut self, id: WidgetId, open: bool, label: impl FnOnce() -> String) {
        if open {
            if self.open.as_ref().is_none_or(|(was, _)| *was != id) {
                self.open = Some((id, label()));
            }
        } else {
            self.open = None;
        }
    }

    fn adopt(&mut self, id: WidgetId, label: &mut Option<impl FnOnce() -> String>) -> bool {
        let Some(dropped) = DROPPED_OPEN.with(|d| d.borrow_mut().take()) else {
            return false;
        };
        let fresh = is_rebuild_of(dropped.run);
        if !fresh || dropped.kind != self.kind {
            if fresh {
                DROPPED_OPEN.with(|d| *d.borrow_mut() = Some(dropped));
            }
            return false;
        }
        if dropped.id == id {
            self.adopted_point = dropped.point;
            return true;
        }
        let mine = label.take().map_or_else(String::new, |f| f());
        if !mine.is_empty() && mine == dropped.label {
            iron_engine_runtime::observe::record_fault(
                "open_popup_rebuilt",
                format!(
                    "{} \"{mine}\" (widget {}) was open and the app rebuilt it as widget {}, closed: give it a stable id (with_id, or build it inside keyed) so it stays open",
                    self.kind, dropped.id.0, id.0
                ),
            );
        } else {
            DROPPED_OPEN.with(|d| *d.borrow_mut() = Some(dropped));
        }
        *label = None;
        false
    }
}

impl Clone for OpenCarry {
    /// A copy is not the open instance: dropping it leaves nothing.
    fn clone(&self) -> Self {
        Self {
            kind: self.kind,
            fresh: self.fresh,
            open: None,
            point: None,
            adopted_point: None,
        }
    }
}

impl Drop for OpenCarry {
    fn drop(&mut self) {
        if let Some((id, label)) = self.open.take() {
            let dropped = DroppedOpen {
                id,
                kind: self.kind,
                label,
                run: layout_run(),
                point: self.point,
            };
            DROPPED_OPEN.with(|d| *d.borrow_mut() = Some(dropped));
        }
    }
}

impl PartialEq for OpenCarry {
    /// Not part of a widget's value: two equal menus may differ in it.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::widget::begin_layout_run;

    fn label() -> String {
        "City".to_owned()
    }

    /// Drops an instance open at `id` in a layout run of its own.
    fn drop_open(id: WidgetId) {
        DROPPED_OPEN.with(|d| *d.borrow_mut() = None);
        begin_layout_run();
        let mut open = OpenCarry::new("select");
        assert!(!open.layout(id, true, label));
        drop(open);
    }

    /// The rebuild is told by layout runs, not by the clock. However
    /// long the app took to rebuild (an event, then the next frame), the new
    /// instance opens again; no sleep stands for "slow".
    #[test]
    fn a_rebuild_laid_out_in_the_next_run_opens_again() {
        let id = WidgetId::next();
        drop_open(id);
        begin_layout_run();
        let mut rebuilt = OpenCarry::new("select");
        assert!(rebuilt.layout(id, false, label), "the next frame's layout");
        // A rebuild inside the layout of the drop's own run.
        drop(rebuilt);
        let mut again = OpenCarry::new("select");
        assert!(again.layout(id, false, label), "the same run");
    }

    /// Two runs later the instance is another page of the app: it stays
    /// closed, also within 500 ms of the drop.
    #[test]
    fn an_instance_two_runs_after_the_drop_stays_closed() {
        let id = WidgetId::next();
        drop_open(id);
        begin_layout_run();
        begin_layout_run();
        let mut later = OpenCarry::new("select");
        assert!(!later.layout(id, false, label));
        assert!(
            DROPPED_OPEN.with(|d| d.borrow().is_none()),
            "the slot expired"
        );
    }
}
