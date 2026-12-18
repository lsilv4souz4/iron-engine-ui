//! Hooks a page host (the browser) attaches to the
//! window host. They are plain callbacks and a few entry points; nothing here
//! knows about the DOM, so the module builds and tests on every target.
//!
//! * [`ImeState`] / [`ImeObserver`]: the host learns when a text widget takes
//!   or loses keyboard focus, where its caret is and what text it expects
//!   ([`TextInputTraits`]), to move a hidden `<input>` there (the browser has
//!   no `set_ime_allowed`) and give it the matching keyboard and autofill.
//! * [`SemanticsObserver`]: receives the accessibility tree after each frame,
//!   but only while the shared [`SemanticsSwitch`] is on, so nothing is built
//!   for a page nobody inspects.
//! * [`dispatch_semantic_action`]: delivers a [`SemanticAction`] (focus, click,
//!   increment, set value) to the widget tree, the same way the AccessKit
//!   bridge does on the desktop.
use crate::core::accessibility::{AccessibilityTree, SemanticAction};
// The render counters live in `render_diagnostics`; kept here too.
use crate::core::interaction::{InteractionManager, WidgetHitBox};
pub use crate::core::render_diagnostics::{RenderDiagnostics, RenderFrameStats};
use crate::core::text_input::TextInputTraits;
use crate::core::widget::{Widget, WidgetId};
use crate::js::events::{DomEvent, DomEventKind};
use crate::layout::engine::LayoutRect;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Keyboard focus of a text widget, as the host's text input bridge needs it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImeState {
    /// The focused text widget. When it changes, the platform keyboard must
    /// start over (Android `restartInput`, a new hidden `<input>` value):
    /// its suggestions and composition belong to the previous field.
    pub widget: WidgetId,
    /// Caret rectangle in logical pixels, window coordinates.
    pub caret: LayoutRect,
    /// What the field expects: on-screen keyboard, autofill, Enter action
    /// and whether its content is secret (read that through
    /// [`is_secret`](Self::is_secret)). Filled from
    /// [`Widget::text_input_traits`]; a widget that reports none gets the
    /// default traits, secret when its accessible node is a password.
    pub traits: TextInputTraits,
    /// Tab would move engine focus to another widget. When `false` the host
    /// must let Tab leave to the browser (no keyboard trap).
    pub tab_next: bool,
    /// Shift+Tab would move engine focus to another widget.
    pub tab_prev: bool,
}

impl ImeState {
    /// The focused field hides its content: no suggestions, no learning, no
    /// copy to the system clipboard.
    pub const fn is_secret(&self) -> bool {
        self.traits.is_secret()
    }
}

/// The text input traits of `widget` laid out at `rect`: what it reports
/// through [`Widget::text_input_traits`], else the default traits, marked
/// secret when its accessible node is a password (a text widget that knows
/// nothing of traits keeps its password protected).
pub fn text_input_traits_of(widget: &dyn Widget, rect: LayoutRect) -> TextInputTraits {
    widget.text_input_traits().unwrap_or_else(|| {
        let password = widget
            .accessible_node(rect)
            .is_some_and(|node| node.is_password);
        if password {
            TextInputTraits::password()
        } else {
            TextInputTraits::new()
        }
    })
}

/// Called when the focused text widget (its caret or its traits) changes;
/// `None` means no text widget has focus any more.
pub type ImeObserver = Box<dyn FnMut(Option<ImeState>)>;

/// Called with the semantic tree (scope-restricted, runtime focus applied) and
/// the scale factor while the switch is on: after a frame that changed the
/// tree, and once on the first frame after the switch was turned on (with
/// the tree as it is, even when nothing changed). A frame that changed
/// nothing is not reported here: an observer that counts frames uses a
/// [`FrameObserver`] (the MCP server waited forever on a still screen
/// when it counted publications).
pub type SemanticsObserver = Box<dyn FnMut(&AccessibilityTree, f64)>;

/// Shared on/off switch for the semantic tree. Cloning shares the state.
#[derive(Debug, Clone, Default)]
pub struct SemanticsSwitch(Arc<AtomicU64>);

impl SemanticsSwitch {
    /// Off, as nothing listens yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// Turns the tree on or off.
    pub fn set(&self, on: bool) {
        // Bit 0 is the switch; the bits above count the times it was turned
        // on, so the host knows an observer is new even when it was off and
        // on again between two frames.
        let mut state = self.0.load(Ordering::Acquire);
        loop {
            let next = match (state & 1 == 1, on) {
                (false, true) => (state | 1).wrapping_add(2),
                (true, false) => state & !1,
                _ => return,
            };
            match self
                .0
                .compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return,
                Err(seen) => state = seen,
            }
        }
    }
    /// Whether the tree is wanted.
    pub fn is_on(&self) -> bool {
        self.0.load(Ordering::Acquire) & 1 == 1
    }
    /// How many times the switch was turned on (each time is a new
    /// listener the host owes the current tree).
    #[doc(hidden)]
    pub fn turned_on(&self) -> u64 {
        self.0.load(Ordering::Acquire) >> 1
    }
}

/// A semantic observer with its switch, and the time it was turned on that
/// it last received a tree for.
#[doc(hidden)]
#[allow(missing_debug_implementations)]
pub struct SemanticsListener {
    switch: SemanticsSwitch,
    observer: SemanticsObserver,
    fed: Option<u64>,
}

impl SemanticsListener {
    #[doc(hidden)]
    pub fn new(switch: SemanticsSwitch, observer: SemanticsObserver) -> Self {
        Self {
            switch,
            observer,
            fed: None,
        }
    }

    /// Gives `tree` to the observer when it is on and `changed` or new.
    fn offer(&mut self, tree: &AccessibilityTree, scale: f64, changed: bool) {
        if !self.switch.is_on() {
            return;
        }
        let now = self.switch.turned_on();
        if changed || self.fed != Some(now) {
            self.fed = Some(now);
            (self.observer)(tree, scale);
        }
    }
}

/// What a frame observer learns after each frame of the main window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostFrameInfo {
    /// Native handle of the main window (HWND on Windows), when known.
    pub native_window: Option<isize>,
    /// Physical pixels per logical pixel.
    pub scale_factor: f64,
    /// A menu, dialog, popover, tooltip or other floating content is open in
    /// the main tree.
    pub overlay_open: bool,
}

/// Called after each frame of the main window (never while idle).
pub type FrameObserver = Box<dyn FnMut(&HostFrameInfo)>;

/// What the window host keeps for the page host.
#[derive(Default)]
#[doc(hidden)]
#[allow(missing_debug_implementations)]
pub struct PageBridge {
    pub ime: Option<ImeObserver>,
    pub semantics: Option<SemanticsListener>,
    pub frame_observers: Vec<FrameObserver>,
    /// Further observers (an MCP server next to the DOM mirror).
    pub extra_semantics: Vec<SemanticsListener>,
}

impl PageBridge {
    fn listeners(&mut self) -> impl Iterator<Item = &mut SemanticsListener> {
        self.semantics
            .iter_mut()
            .chain(self.extra_semantics.iter_mut())
    }
    /// True when a semantic observer is installed and switched on.
    pub fn semantics_wanted(&self) -> bool {
        self.semantics
            .iter()
            .chain(&self.extra_semantics)
            .any(|listener| listener.switch.is_on())
    }
    /// A frame changed the tree: every observer that is on receives it.
    pub fn publish_semantics(&mut self, tree: &AccessibilityTree, scale: f64) {
        for listener in self.listeners() {
            listener.offer(tree, scale, true);
        }
    }
    /// A frame left the tree as it was: only an observer turned on since
    /// its last tree receives it (it would otherwise wait for a change
    /// that may never come, while another listener kept the tree alive).
    pub fn publish_to_new_listeners(&mut self, tree: &AccessibilityTree, scale: f64) {
        for listener in self.listeners() {
            listener.offer(tree, scale, false);
        }
    }
    pub fn notify_ime(&mut self, state: Option<ImeState>) {
        if let Some(observer) = &mut self.ime {
            observer(state);
        }
    }
}

/// Text commit as the OS input method would deliver it (`Ime::Commit`).
#[doc(hidden)]
pub fn text_commit(text: String) -> DomEvent {
    DomEvent::new(DomEventKind::TextInput(text))
}

/// Composition in progress (`Ime::Preedit`); an empty string clears it.
#[doc(hidden)]
pub fn preedit(text: String, cursor: Option<(usize, usize)>) -> DomEvent {
    DomEvent::new(DomEventKind::ImePreedit(text, cursor))
}

/// Delivers `action` like the AccessKit bridge would (see
/// `native_accessibility::dispatch_action`), without AccessKit types. Returns
/// `true` when a widget handled it. Disabled nodes, non-focusable focus
/// requests and clicks on non-activatable roles are refused. Both bridges use
/// [`crate::core::semantic_dispatch::dispatch_semantic_action`].
pub fn dispatch_semantic_action(
    action: &SemanticAction,
    root: &mut Box<dyn Widget>,
    manager: &mut InteractionManager,
    hits: &[WidgetHitBox],
    boxes: &HashMap<WidgetId, LayoutRect>,
) -> bool {
    crate::core::semantic_dispatch::dispatch_semantic_action(action, root, manager, hits, boxes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_is_shared_between_clones() {
        let a = SemanticsSwitch::new();
        let b = a.clone();
        assert!(!b.is_on());
        a.set(true);
        assert!(b.is_on());
    }

    /// A frame that changed nothing gives the tree only to an observer
    /// turned on since its last tree, also when the switch went off and on
    /// again between two frames.
    #[test]
    fn a_still_frame_feeds_only_a_listener_turned_on_since_its_last_tree() {
        let switch = SemanticsSwitch::new();
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = calls.clone();
        let mut bridge = PageBridge::default();
        bridge.extra_semantics.push(SemanticsListener::new(
            switch.clone(),
            Box::new(move |_, _| seen.set(seen.get() + 1)),
        ));
        let tree = AccessibilityTree::new();
        bridge.publish_to_new_listeners(&tree, 1.0);
        assert_eq!(calls.get(), 0, "off");
        switch.set(true);
        bridge.publish_to_new_listeners(&tree, 1.0);
        assert_eq!(calls.get(), 1, "just turned on");
        bridge.publish_to_new_listeners(&tree, 1.0);
        assert_eq!(calls.get(), 1, "already has this tree");
        bridge.publish_semantics(&tree, 1.0);
        assert_eq!(calls.get(), 2, "a change always goes out");
        switch.set(false);
        switch.set(true);
        bridge.publish_to_new_listeners(&tree, 1.0);
        assert_eq!(calls.get(), 3, "off and on between two frames");
        switch.set(true);
        bridge.publish_to_new_listeners(&tree, 1.0);
        assert_eq!(calls.get(), 3, "turning on what is on changes nothing");
    }

    #[test]
    fn bridge_publishes_only_while_switched_on() {
        let switch = SemanticsSwitch::new();
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = calls.clone();
        let mut bridge = PageBridge {
            ime: None,
            semantics: Some(SemanticsListener::new(
                switch.clone(),
                Box::new(move |_tree, _scale| seen.set(seen.get() + 1)),
            )),
            ..Default::default()
        };
        let tree = AccessibilityTree::new();
        assert!(!bridge.semantics_wanted());
        bridge.publish_semantics(&tree, 1.0);
        assert_eq!(calls.get(), 0);
        switch.set(true);
        assert!(bridge.semantics_wanted());
        bridge.publish_semantics(&tree, 1.0);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn ime_observer_receives_state_changes() {
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = log.clone();
        let mut bridge = PageBridge {
            ime: Some(Box::new(move |s| sink.borrow_mut().push(s))),
            semantics: None,
            ..Default::default()
        };
        let state = ImeState {
            widget: WidgetId(7),
            caret: LayoutRect::new(1.0, 2.0, 1.0, 16.0),
            traits: TextInputTraits::password(),
            tab_next: false,
            tab_prev: true,
        };
        bridge.notify_ime(Some(state));
        bridge.notify_ime(None);
        assert_eq!(*log.borrow(), vec![Some(state), None]);
    }
}
