//! Focus requests: focus requested for the next layout or frame, and the pending queue.

use super::*;

/// When a focus request is applied (see the module).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FocusTiming {
    /// After the keyboard event being handled ([`request_focus`]).
    AfterEvent,
    /// After the next layout ([`request_focus_after_layout`]).
    AfterLayout,
}

/// A pending focus request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pending {
    target: WidgetId,
    timing: FocusTiming,
    /// The root of the window the request belongs to: the one laid out when
    /// it was made, or the first whose layout holds the target. Only that
    /// window's layouts count the target absent or drop the request; `None`
    /// until a window is known.
    owner: Option<WidgetId>,
}

iron_thread_store::thread_store! {
    /// The only pending focus request of this thread.
    static FOCUS_REQUEST: std::cell::Cell<Option<Pending>> =
        const { std::cell::Cell::new(None) };
    /// The owner of the deferred request taken by the reconcile running now,
    /// put back with it by [`keep_deferred_focus_request`].
    static TAKEN_OWNER: std::cell::Cell<Option<WidgetId>> = const { std::cell::Cell::new(None) };
}

fn take_request(timing: FocusTiming) -> Option<WidgetId> {
    FOCUS_REQUEST.with(|r| match r.get() {
        Some(pending) if pending.timing == timing => {
            r.set(None);
            Some(pending.target)
        }
        _ => None,
    })
}

/// Asks the host to move keyboard focus to `target` after the next
/// layout ([`InteractionManager::reconcile_keyboard_focus`]), for a target
/// that is not in the hit boxes yet (the content of a popover that has just
/// opened) or that takes focus back once a popup closed. Works from any
/// event or `tick`; the last request wins. A target not in the focus order
/// (or outside the active focus scope) yet, such as the field of a sheet that
/// is still opening, keeps the request for up to 60 layouts; then it is dropped.
/// A pointer press on a focusable widget drops it too (the user's focus wins).
///
/// The request belongs to one window: the one being laid out when it is
/// made (a control's `with_autofocus` at its first layout), or else the
/// first whose layout holds the target. Only that window's layouts and
/// presses count it absent or drop it, so a control in a secondary window
/// gets its focus while the main window lays out every frame.
pub fn request_focus_after_layout(target: WidgetId) {
    FOCUS_CLEAR.with(|c| c.set(false));
    DEFERRED_LAYOUTS_LEFT.with(|l| l.set(DEFERRED_LAYOUTS));
    DEFERRED_ABSENT_LEFT.with(|l| l.set(DEFERRED_ABSENT_LAYOUTS));
    FOCUS_REQUEST.with(|r| {
        r.set(Some(Pending {
            target,
            timing: FocusTiming::AfterLayout,
            owner: crate::core::widget::layout_root(),
        }));
    });
}

/// Takes the deferred request for the layout of the window whose root is
/// `root`, where `mounted` tells whether a widget is in that layout. A
/// request of another window whose target is not here stays pending,
/// untouched: this layout neither counts it absent nor spends its layouts.
/// A target found here makes this window the request's owner.
pub(super) fn take_deferred_focus_request_for(
    root: WidgetId,
    mounted: impl Fn(WidgetId) -> bool,
) -> Option<WidgetId> {
    FOCUS_REQUEST.with(|r| {
        let pending = r.get().filter(|p| p.timing == FocusTiming::AfterLayout)?;
        let here = mounted(pending.target);
        if pending.owner.is_some_and(|owner| owner != root) && !here {
            return None;
        }
        r.set(None);
        TAKEN_OWNER.with(|o| o.set(if here { Some(root) } else { pending.owner }));
        Some(pending.target)
    })
}

/// Layouts a deferred request waits for its target to become focusable: the
/// content of a sheet or popover that is still opening (about one second at
/// 60 Hz). Checked only when a layout runs, so it costs nothing at idle.
const DEFERRED_LAYOUTS: u16 = 60;

/// Layouts a deferred request survives while its target is not in the
/// tree at all (a field whose sheet closed): it is dropped, so the same id
/// mounted much later (the sheet opened again) does not take the focus.
const DEFERRED_ABSENT_LAYOUTS: u16 = 3;

iron_thread_store::thread_store! {
    static DEFERRED_LAYOUTS_LEFT: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
    static DEFERRED_ABSENT_LEFT: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
}

/// Puts back a deferred request whose target is not focusable yet, while it
/// has layouts left; returns whether it was kept. A newer request wins.
/// `mounted`: the target is in the tree (laid out), only not focusable yet.
pub(super) fn keep_deferred_focus_request(target: WidgetId, mounted: bool) -> bool {
    let absent_left = DEFERRED_ABSENT_LEFT.with(|l| {
        let left = if mounted {
            DEFERRED_ABSENT_LAYOUTS
        } else {
            l.get().saturating_sub(1)
        };
        l.set(left);
        left
    });
    if absent_left == 0 {
        return false;
    }
    let left = DEFERRED_LAYOUTS_LEFT.with(|l| {
        let left = l.get().saturating_sub(1);
        l.set(left);
        left
    });
    if left == 0 {
        return false;
    }
    let owner = TAKEN_OWNER.with(std::cell::Cell::get);
    FOCUS_REQUEST.with(|r| {
        if r.get().is_none() {
            r.set(Some(Pending {
                target,
                timing: FocusTiming::AfterLayout,
                owner,
            }));
        }
    });
    true
}

/// Drops a pending [`FocusTiming::AfterLayout`] request of the window whose
/// root is `root` (or of no window yet): a press on a focusable widget is
/// the user's choice and wins over a deferred restore. A press in another
/// window leaves the request alone. A request the pressed widget makes
/// while handling the press comes after this and stays.
pub(super) fn drop_deferred_focus_request(root: WidgetId) {
    let mine = FOCUS_REQUEST.with(|r| {
        r.get().is_some_and(|p| {
            p.timing == FocusTiming::AfterLayout && p.owner.is_none_or(|owner| owner == root)
        })
    });
    if mine {
        let _ = take_request(FocusTiming::AfterLayout);
        DEFERRED_LAYOUTS_LEFT.with(|l| l.set(0));
    }
}

/// Takes the pending [`FocusTiming::AfterLayout`] request, if that is the
/// pending one.
pub fn take_deferred_focus_request() -> Option<WidgetId> {
    take_request(FocusTiming::AfterLayout)
}

/// Asks the host to move keyboard focus to `target` after the keyboard
/// event being handled. For composites whose focusable parts are sibling
/// widgets (accordion headers: APG Up/Down/Home/End). Applied only when
/// `target` is in the focus order and the active scope; the last request wins.
pub fn request_focus(target: WidgetId) {
    FOCUS_CLEAR.with(|c| c.set(false));
    FOCUS_REQUEST.with(|r| {
        r.set(Some(Pending {
            target,
            timing: FocusTiming::AfterEvent,
            owner: None,
        }));
    });
}

/// Asks the host to leave keyboard focus on no widget after the
/// keyboard event being handled (a menu bar entered by Alt when nothing had
/// focus gives it back). Replaces any pending request; the last one wins.
pub fn request_focus_clear() {
    FOCUS_REQUEST.with(|r| r.set(None));
    FOCUS_CLEAR.with(|c| c.set(true));
}

/// Takes the pending [`FocusTiming::AfterEvent`] request, if that is the
/// pending one.
pub fn take_focus_request() -> Option<WidgetId> {
    take_request(FocusTiming::AfterEvent)
}

iron_thread_store::thread_store! {
    /// Widget that had focus when the keyboard event being handled began.
    /// Request to leave focus on no widget.
    pub(super) static FOCUS_CLEAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static KEY_EVENT_FOCUS: std::cell::Cell<Option<WidgetId>> = const { std::cell::Cell::new(None) };
}

/// The widget that had keyboard focus when the keyboard event being
/// dispatched started (set by [`InteractionManager::dispatch_keyboard_event`]).
/// A menu bar entered by Alt or a mnemonic uses it to give the focus back.
pub fn key_event_focus() -> Option<WidgetId> {
    KEY_EVENT_FOCUS.with(|f| f.get())
}

iron_thread_store::thread_store! {
    /// Hot reload: focus to restore by position in the focus order.
    pub(super) static FOCUS_PATH_REQUEST: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// Focused widget at the last [`InteractionManager::reconcile_keyboard_focus`].
    pub(super) static FOCUS_HINT: std::cell::Cell<Option<WidgetId>> = const { std::cell::Cell::new(None) };
}

/// Hot reload: asks the host to focus the `index`-th target of the focus
/// order ([`InteractionManager::focus_path`]) after the first layout that has
/// focus targets.
pub fn request_focus_path(index: usize) {
    FOCUS_PATH_REQUEST.with(|r| r.set(Some(index)));
}

iron_thread_store::thread_store! {
    /// The focused widget now: updated at the moment focus moves, not at the
    /// next layout like [`FOCUS_HINT`].
    pub(super) static FOCUS_NOW: std::cell::Cell<Option<WidgetId>> = const { std::cell::Cell::new(None) };
}

/// The widget that has keyboard focus right now, as of the last time focus
/// moved (a click, Tab, a request applied). Unlike [`focused_widget_hint`],
/// which follows the layout, this one already says where focus was when an
/// action started in the same frame: the router view saves it before a
/// navigation hides the screen, to give focus back on the way back.
pub fn focused_widget_now() -> Option<WidgetId> {
    FOCUS_NOW.with(|f| f.get())
}

/// The focused widget as of the last layout (hot reload of declarative
/// screens maps it to a node id before rebuilding the page).
pub fn focused_widget_hint() -> Option<WidgetId> {
    FOCUS_HINT.with(|f| f.get())
}

/// The pending focus request and when it applies, without taking it.
pub fn pending_focus_request() -> Option<(WidgetId, FocusTiming)> {
    FOCUS_REQUEST.with(|r| r.get().map(|p| (p.target, p.timing)))
}

iron_thread_store::thread_store! {
    /// Why containers rebuilt their children since the last layout.
    pub(super) static REBUILD_CAUSES: std::cell::RefCell<Vec<(WidgetId, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A container (such as `DynamicView`) rebuilt its children for `cause`.
/// When the focused widget was among them, the observer's
/// `focused_subtree_rebuilt` report quotes the cause. Kept until the next
/// layout reconcile.
pub fn note_rebuild_cause(container: WidgetId, cause: String) {
    REBUILD_CAUSES.with(|c| c.borrow_mut().push((container, cause)));
}

iron_thread_store::thread_store! {
    /// A widget created by a rebuild took the focus back since the last
    /// layout reconcile (moved widgets keep theirs and do not note it).
    pub(super) static FOCUS_ADOPTED: std::cell::Cell<Option<WidgetId>> = const { std::cell::Cell::new(None) };
}

/// A widget created by a rebuild with the id of the focused widget took the
/// focus back (editors do it at their first layout). The observer then
/// reports `focused_subtree_rebuilt`, telling a real rebuild from a widget
/// that was only moved in the tree.
pub fn note_focus_adopted(id: WidgetId) {
    FOCUS_ADOPTED.with(|a| a.set(Some(id)));
}

/// Text waiting to be typed into a widget after the next layout.
#[derive(Debug, Clone)]
pub(super) struct TextCommit {
    pub(super) target: WidgetId,
    pub(super) text: String,
    /// Separate the text from a word right before the caret with a space.
    pub(super) separate: bool,
    /// Undo group the typed text joins (a dictation session).
    pub(super) group: Option<u64>,
}

iron_thread_store::thread_store! {
    static TEXT_COMMIT: std::cell::RefCell<Option<TextCommit>> =
        const { std::cell::RefCell::new(None) };
}

fn queue_text_commit(target: WidgetId, text: String, separate: bool, group: Option<u64>) {
    if text.is_empty() {
        return;
    }
    TEXT_COMMIT.with(|slot| {
        let mut slot = slot.borrow_mut();
        match slot.as_mut() {
            Some(pending) if pending.target == target => {
                if separate && !pending.text.ends_with(char::is_whitespace) {
                    pending.text.push(' ');
                }
                pending.text.push_str(&text);
                pending.group = group;
            }
            _ => {
                *slot = Some(TextCommit {
                    target,
                    text,
                    separate,
                    group,
                });
            }
        }
    });
}

/// Asks the host to type `text` into `target` after the next layout,
/// exactly as an input method commit ([`DomEventKind::TextInput`]) typed by
/// the user would be: the target (or its first focusable descendant) gets
/// keyboard focus, then the text, so the field's own editing, validation,
/// change notification and undo history apply. A second request for the same
/// target before the layout is appended; one for another target replaces it.
/// A target that is not in the focus order (or outside the active focus
/// scope) drops the request.
///
/// [`DomEventKind::TextInput`]: crate::js::events::DomEventKind::TextInput
pub fn request_text_commit(target: WidgetId, text: impl Into<String>) {
    queue_text_commit(target, text.into(), false, None);
}

/// Like [`request_text_commit`], for dictated phrases: when the
/// caret follows a non-space character (and nothing is selected), a space
/// goes first, so a phrase does not stick to the word before it. The
/// editor's accessible text tells what is before the caret when the commit
/// is applied.
pub fn request_dictated_text(target: WidgetId, text: impl Into<String>) {
    queue_text_commit(target, text.into(), true, None);
}

/// Like [`request_dictated_text`], and the text joins undo group
/// `group` of the editor that receives it
/// ([`TextEditState::begin_undo_group`]): every phrase of one dictation
/// session (same `group`) becomes a single undo step in the field, unless
/// the user edits the field in between. Use a new id per session.
///
/// [`TextEditState::begin_undo_group`]: crate::text::edit::TextEditState::begin_undo_group
pub fn request_dictated_text_in_group(target: WidgetId, text: impl Into<String>, group: u64) {
    queue_text_commit(target, text.into(), true, Some(group));
}

/// A fresh undo group id for [`request_dictated_text_in_group`]
/// (unique in the process).
pub fn next_undo_group() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The pending text commit (target and queued text), without taking it.
pub fn pending_text_commit() -> Option<(WidgetId, String)> {
    TEXT_COMMIT.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|commit| (commit.target, commit.text.clone()))
    })
}

/// Takes the pending text commit (target and queued text).
pub fn take_text_commit_request() -> Option<(WidgetId, String)> {
    take_text_commit().map(|commit| (commit.target, commit.text))
}

pub(super) fn take_text_commit() -> Option<TextCommit> {
    TEXT_COMMIT.with(|slot| slot.borrow_mut().take())
}
