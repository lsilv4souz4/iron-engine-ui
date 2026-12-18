//! A loaded screen at run time: state signals, widget tree, events, theme and
//! navigation. Everything here lives on the UI thread (graph signals are
//! per-thread); the C ABI enforces that with a thread check.

use super::schema::{Node, NodeKind, Screen, StateValue, ThemeSpec};
use crate::core::graph::{untrack, Effect, Owner, Signal};
use crate::core::prop::Prop;
use crate::core::test_tag::set_test_tag;
use crate::core::widget::{FlexContainer, Widget, WidgetId};
use crate::css::values::CssValue;
use crate::design::{DesignConfig, ThemeManager, ThemePreset};
use crate::widgets::scroll::ScrollState;
use crate::widgets::{
    ButtonVariant, CardVariant, CheckState, DynamicView, Md3Button, Md3Card, Md3Checkbox,
    Md3Divider, Md3ScrollView, Md3Slider, Md3Switch, Md3Text, Md3TextField,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum EventKind {
    /// A button was activated (pointer, keyboard, accessibility or [`Session::activate`]).
    Click = 1,
    /// A bound value changed through the UI (not through `set_*`).
    Change = 2,
    /// Enter in a text field.
    Submit = 3,
    /// The current page changed.
    Navigate = 4,
}

/// An event delivered to the handler.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Event kind.
    pub kind: EventKind,
    /// Node id (or the state key for `Change`, the page id for `Navigate`).
    pub source: String,
    /// Action name from the screen (`on_click`…), empty when none.
    pub action: String,
    /// Current value as text (`true`/`false`, number, text), empty for clicks.
    pub value: String,
}

/// Errors of the run-time API.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionError {
    /// Undeclared state key.
    UnknownKey(String),
    /// Existing key, but of a different type.
    WrongType {
        /// Affected state key.
        key: String,
        /// Expected type, as text (e.g. `bool`).
        expected: &'static str,
    },
    /// Page does not exist.
    UnknownPage(String),
    /// No node with that `id`.
    UnknownNode(String),
    /// Theme preset does not exist.
    UnknownPreset(String),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownKey(k) => write!(f, "unknown state key `{k}`"),
            Self::WrongType { key, expected } => write!(f, "state `{key}` is not {expected}"),
            Self::UnknownPage(p) => write!(f, "unknown page `{p}`"),
            Self::UnknownNode(n) => write!(f, "unknown node id `{n}`"),
            Self::UnknownPreset(p) => write!(f, "unknown theme preset `{p}`"),
        }
    }
}

impl std::error::Error for SessionError {}

#[derive(Debug, Clone, Copy)]
enum Slot {
    Bool(Signal<bool>),
    Number(Signal<f32>),
    Text(Signal<String>),
}

type Handler = Box<dyn FnMut(&Event)>;

struct Inner {
    screen: RefCell<Screen>,
    slots: RefCell<BTreeMap<String, Slot>>,
    page: Signal<String>,
    /// Bumped by [`Session::replace_screen`] (hot reload) to rebuild the tree.
    generation: Signal<u64>,
    handler: RefCell<Option<Handler>>,
    /// Events raised while the handler runs are queued, never re-entered.
    queue: RefCell<Vec<Event>>,
    dispatching: Cell<bool>,
    /// Text of each state value as the session last knew it: written by
    /// `set_*` before it writes the signal, and by the change effect when it
    /// reports. The effect raises a `Change` only for a value it did not
    /// already know, so a `set_*` stays quiet however late the effect runs
    /// (inside a handler it is deferred until the running effect ends).
    known: RefCell<BTreeMap<String, String>>,
    theme: RefCell<ThemeSpec>,
    /// The change effect of each slot, by state key.
    effects: RefCell<BTreeMap<String, Effect>>,
    /// Slots and effects of keys that changed type on a reload. They are
    /// disposed once the page that may still read them was rebuilt (see
    /// [`Session::root_widget`]) or when the session drops.
    retired: RefCell<Vec<(Slot, Option<Effect>)>>,
    /// Owns the reactive nodes created while building the current page
    /// (checkbox mirrors and their effects); replaced on every rebuild.
    page_owner: RefCell<Option<Owner>>,
    /// Widget built for each node `id` of the current page (hot reload maps
    /// the focused widget to a node and back).
    node_widgets: RefCell<BTreeMap<String, WidgetId>>,
    /// Scroll position of each `scroll` node by id (or tree path), kept
    /// across rebuilds so a reload does not jump back to the top.
    scroll_states: RefCell<BTreeMap<String, ScrollState>>,
    /// Node id to focus once the rebuilt page is laid out.
    pending_focus: RefCell<Option<String>>,
}

/// What [`Session::replace_screen`] kept and changed (hot reload phase 2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReloadReport {
    /// The current page's tree, the state and the theme are equal: nothing
    /// was rebuilt.
    pub unchanged: bool,
    /// State keys that kept their type (and their current value).
    pub kept_bindings: Vec<String>,
    /// New state keys (created with their declared value).
    pub added_bindings: Vec<String>,
    /// State keys no longer declared (their signals stay alive, unbound, so
    /// renaming a key back restores the value).
    pub removed_bindings: Vec<String>,
    /// Keys whose type changed: the value was reset to the declared one.
    pub retyped_bindings: Vec<String>,
    /// Node ids of the current page present before and after.
    pub kept_nodes: Vec<String>,
    /// Node ids of the current page that disappeared.
    pub removed_nodes: Vec<String>,
    /// Node id that had focus and gets it back after the rebuild.
    pub refocused: Option<String>,
    /// The current page no longer exists: navigation went to `start`.
    pub page_reset: bool,
    /// The theme changed and was applied live.
    pub theme_changed: bool,
}

impl ReloadReport {
    /// Whether something the user had is gone (bindings removed or retyped,
    /// page reset); hot reload prints these.
    pub fn has_losses(&self) -> bool {
        !self.removed_bindings.is_empty() || !self.retyped_bindings.is_empty() || self.page_reset
    }
}

fn node_ids(node: &Node) -> Vec<String> {
    let mut ids = Vec::new();
    node.walk(&mut |n| {
        if let Some(id) = &n.id {
            ids.push(id.clone());
        }
    });
    ids
}

/// A loaded screen. Cheap to clone (shared handle).
#[derive(Clone)]
pub struct Session {
    inner: Rc<Inner>,
}

/// A [`Session`] handle that does not keep it alive ([`Session::downgrade`]).
/// Use it inside the event handler: the session owns the handler, so a strong
/// clone there is a reference cycle that is never freed.
#[derive(Clone)]
pub struct WeakSession {
    inner: Weak<Inner>,
}

impl WeakSession {
    /// The session, if it is still alive.
    pub fn upgrade(&self) -> Option<Session> {
        self.inner.upgrade().map(|inner| Session { inner })
    }
}

impl std::fmt::Debug for WeakSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WeakSession")
            .field("alive", &(self.inner.strong_count() > 0))
            .finish()
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("page", &self.current_page())
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Creates the state signals of `screen`. Call on the UI thread.
    pub fn new(screen: Screen) -> Self {
        let start = screen.start.clone();
        let theme = screen.theme.clone();
        let inner = Rc::new(Inner {
            screen: RefCell::new(screen),
            slots: RefCell::new(BTreeMap::new()),
            page: Signal::new_unscoped(start),
            generation: Signal::new_unscoped(0),
            handler: RefCell::new(None),
            queue: RefCell::new(Vec::new()),
            dispatching: Cell::new(false),
            known: RefCell::new(BTreeMap::new()),
            theme: RefCell::new(theme),
            effects: RefCell::new(BTreeMap::new()),
            retired: RefCell::new(Vec::new()),
            page_owner: RefCell::new(None),
            node_widgets: RefCell::new(BTreeMap::new()),
            scroll_states: RefCell::new(BTreeMap::new()),
            pending_focus: RefCell::new(None),
        });
        let session = Self { inner };
        session.sync_slots();
        session
    }

    /// Creates missing slots (keeping values of keys that kept their type) and
    /// the change effects.
    fn sync_slots(&self) {
        let declared = self.inner.screen.borrow().state.clone();
        let mut slots = self.inner.slots.borrow_mut();
        let mut created = Vec::new();
        for (key, value) in declared {
            let keep = matches!(
                (slots.get(&key), &value),
                (Some(Slot::Bool(_)), StateValue::Bool(_))
                    | (Some(Slot::Number(_)), StateValue::Number(_))
                    | (Some(Slot::Text(_)), StateValue::Text(_))
            );
            if keep {
                continue;
            }
            let slot = match value {
                StateValue::Bool(b) => Slot::Bool(Signal::new_unscoped(b)),
                StateValue::Number(n) => Slot::Number(Signal::new_unscoped(n as f32)),
                StateValue::Text(t) => Slot::Text(Signal::new_unscoped(t)),
            };
            // A key that changed type: its old slot and effect are retired,
            // not left behind (the page built from them may still read them).
            if let Some(old) = slots.insert(key.clone(), slot) {
                let old_effect = self.inner.effects.borrow_mut().remove(&key);
                self.inner.retired.borrow_mut().push((old, old_effect));
            }
            self.inner
                .known
                .borrow_mut()
                .insert(key.clone(), untrack(|| slot_text(slot)));
            created.push((key, slot));
        }
        // The effects run once as they are made and read `slots`.
        drop(slots);
        for (key, slot) in created {
            let weak = Rc::downgrade(&self.inner);
            let name = key.clone();
            let effect = Effect::new(move || {
                let value = slot_text(slot);
                let Some(inner) = weak.upgrade() else { return };
                // Not the slot of the key any more (it was retyped).
                let current = inner.slots.borrow().get(&name).map(slot_id);
                if current != Some(slot_id(&slot)) {
                    return;
                }
                let known = inner.known.borrow_mut().insert(name.clone(), value.clone());
                if known.as_deref() != Some(value.as_str()) {
                    untrack(|| change_event(&inner, &name, value));
                }
            });
            self.inner.effects.borrow_mut().insert(key, effect);
        }
    }

    /// Disposes what [`sync_slots`](Self::sync_slots) retired.
    fn dispose_retired(inner: &Inner) {
        let retired = std::mem::take(&mut *inner.retired.borrow_mut());
        for (slot, effect) in retired {
            if let Some(effect) = effect {
                effect.dispose();
            }
            dispose_slot(slot);
        }
    }

    /// Installs the event handler (replaces the previous one).
    ///
    /// The session owns the handler. A handler that captures a clone of the
    /// `Session` (to call `set_*` from inside) therefore makes a reference
    /// cycle: the session, its signals and its widgets are never freed until
    /// [`clear_handler`](Self::clear_handler) runs. Capture
    /// [`downgrade`](Self::downgrade) instead and `upgrade` it inside the
    /// handler.
    pub fn set_handler(&self, handler: impl FnMut(&Event) + 'static) {
        *self.inner.handler.borrow_mut() = Some(Box::new(handler));
    }

    /// A handle that does not keep the session alive: for a handler (or any
    /// callback the session owns) that needs the session back. See
    /// [`set_handler`](Self::set_handler).
    pub fn downgrade(&self) -> WeakSession {
        WeakSession {
            inner: Rc::downgrade(&self.inner),
        }
    }

    /// Removes the event handler.
    pub fn clear_handler(&self) {
        *self.inner.handler.borrow_mut() = None;
    }

    /// A copy of the screen description.
    pub fn screen(&self) -> Screen {
        self.inner.screen.borrow().clone()
    }

    /// Title of the screen.
    pub fn title(&self) -> String {
        self.inner.screen.borrow().title.clone()
    }

    /// Replaces the description (hot reload): state keys that kept their
    /// type keep their values; the tree is rebuilt on the next frame.
    ///
    /// Hot reload phase 2: values of state keys that kept their type stay;
    /// when the current page's tree, the state and the theme are equal
    /// nothing is rebuilt; otherwise the page is rebuilt keeping the scroll
    /// of `scroll` nodes and the focus of a node whose `id` survives. The
    /// report lists what was kept, added, removed or reset.
    pub fn replace_screen(&self, screen: Screen) -> ReloadReport {
        let mut report = ReloadReport::default();
        let current = self.current_page();
        let (old_root, old_state, old_theme) = {
            let old = self.inner.screen.borrow();
            (
                old.page(&current).map(|p| p.root.clone()),
                old.state.clone(),
                old.theme.clone(),
            )
        };
        let new_root = screen.page(&current).map(|p| p.root.clone());
        for (key, value) in &screen.state {
            match old_state.get(key) {
                Some(old) if old.kind_name() == value.kind_name() => {
                    report.kept_bindings.push(key.clone())
                }
                Some(_) => report.retyped_bindings.push(key.clone()),
                None => report.added_bindings.push(key.clone()),
            }
        }
        report.removed_bindings = old_state
            .keys()
            .filter(|k| !screen.state.contains_key(*k))
            .cloned()
            .collect();
        let old_ids = old_root.as_ref().map(node_ids).unwrap_or_default();
        let new_ids = new_root.as_ref().map(node_ids).unwrap_or_default();
        for id in old_ids {
            if new_ids.contains(&id) {
                report.kept_nodes.push(id);
            } else {
                report.removed_nodes.push(id);
            }
        }
        report.page_reset = new_root.is_none();
        let start = screen.start.clone();
        let theme = screen.theme.clone();
        let same_tree = old_root == new_root && old_state == screen.state;
        *self.inner.screen.borrow_mut() = screen;
        self.sync_slots();
        // Only a change of the screen's own `theme` table is applied: a theme
        // set at run time (`set_theme`, `watch_theme`) survives screen reloads.
        if old_theme != theme && *self.inner.theme.borrow() != theme {
            *self.inner.theme.borrow_mut() = theme;
            self.apply_theme_live();
            report.theme_changed = true;
        }
        if same_tree {
            report.unchanged = !report.theme_changed;
            return report;
        }
        if report.page_reset {
            self.inner.page.set(start);
        } else if let Some(focused) = crate::core::interaction::focused_widget_hint() {
            let node = self
                .inner
                .node_widgets
                .borrow()
                .iter()
                .find(|(_, w)| **w == focused)
                .map(|(id, _)| id.clone());
            if let Some(node) = node.filter(|n| report.kept_nodes.contains(n)) {
                report.refocused = Some(node.clone());
                *self.inner.pending_focus.borrow_mut() = Some(node);
            }
        }
        self.inner.generation.update(|g| *g += 1);
        report
    }

    /// Widget currently built for the node `id` of the current page.
    pub fn node_widget(&self, id: &str) -> Option<WidgetId> {
        self.inner.node_widgets.borrow().get(id).copied()
    }

    fn slot(&self, key: &str) -> Result<Slot, SessionError> {
        self.inner
            .slots
            .borrow()
            .get(key)
            .copied()
            .ok_or_else(|| SessionError::UnknownKey(key.to_owned()))
    }

    /// Records `text` as the value of `key` before the signal is written, so
    /// the change effect knows the write is not a user edit.
    fn know(&self, key: &str, text: String) {
        self.inner.known.borrow_mut().insert(key.to_owned(), text);
    }

    /// Sets the value of a `text` state. Does not raise a `Change` event,
    /// also when called from inside the event handler.
    pub fn set_text(&self, key: &str, value: &str) -> Result<(), SessionError> {
        match self.slot(key)? {
            Slot::Text(s) => {
                self.know(key, value.to_owned());
                s.set(value.to_owned());
                Ok(())
            }
            _ => Err(wrong(key, "text")),
        }
    }

    /// Sets the value of a `bool` state. Does not raise a `Change` event,
    /// also when called from inside the event handler.
    pub fn set_bool(&self, key: &str, value: bool) -> Result<(), SessionError> {
        match self.slot(key)? {
            Slot::Bool(s) => {
                self.know(key, value.to_string());
                s.set(value);
                Ok(())
            }
            _ => Err(wrong(key, "bool")),
        }
    }

    /// Sets the value of a numeric state. Does not raise a `Change` event; fails if the value is not finite or does not fit in an `f32` (the state is stored in 32 bits).
    pub fn set_number(&self, key: &str, value: f64) -> Result<(), SessionError> {
        match self.slot(key)? {
            Slot::Number(s) if value.is_finite() && (value as f32).is_finite() => {
                self.know(key, format_number(f64::from(value as f32)));
                s.set(value as f32);
                Ok(())
            }
            _ => Err(wrong(key, "a finite number that fits in 32 bits")),
        }
    }

    /// Any value as text (bools as `true`/`false`).
    pub fn get_text(&self, key: &str) -> Result<String, SessionError> {
        Ok(slot_text(self.slot(key)?))
    }

    /// Value of a `bool` state.
    pub fn get_bool(&self, key: &str) -> Result<bool, SessionError> {
        match self.slot(key)? {
            Slot::Bool(s) => Ok(untrack(|| s.get())),
            _ => Err(wrong(key, "bool")),
        }
    }

    /// Value of a numeric state (`f64`).
    pub fn get_number(&self, key: &str) -> Result<f64, SessionError> {
        match self.slot(key)? {
            Slot::Number(s) => Ok(f64::from(untrack(|| s.get()))),
            _ => Err(wrong(key, "a number")),
        }
    }

    /// Current page id.
    pub fn current_page(&self) -> String {
        untrack(|| self.inner.page.get())
    }

    /// Shows page `id` and raises a `Navigate` event.
    pub fn navigate(&self, id: &str) -> Result<(), SessionError> {
        if self.inner.screen.borrow().page(id).is_none() {
            return Err(SessionError::UnknownPage(id.to_owned()));
        }
        if self.current_page() != id {
            self.inner.page.set(id.to_owned());
            emit(
                &self.inner,
                Event {
                    kind: EventKind::Navigate,
                    source: id.to_owned(),
                    action: String::new(),
                    value: id.to_owned(),
                },
            );
        }
        Ok(())
    }

    /// Runs the `on_click` of button `id` as if the user pressed it (the
    /// same path pointer, keyboard and accessibility activation take).
    pub fn activate(&self, id: &str) -> Result<(), SessionError> {
        let action = {
            let screen = self.inner.screen.borrow();
            let node = screen
                .find_node(id)
                .filter(|n| n.kind == Some(NodeKind::Button))
                .ok_or_else(|| SessionError::UnknownNode(id.to_owned()))?;
            if node.disabled {
                return Ok(());
            }
            node.on_click.clone().unwrap_or_default()
        };
        click(&self.inner, id, &action);
        Ok(())
    }

    // Theme -------------------------------------------------------------

    /// The theme the screen asks for.
    pub fn theme(&self) -> ThemeSpec {
        self.inner.theme.borrow().clone()
    }

    /// Replaces the theme; applied live when a host is running.
    pub fn set_theme(&self, spec: ThemeSpec) -> Result<(), SessionError> {
        if let Some(p) = &spec.preset {
            if ThemePreset::find(p).is_none() {
                return Err(SessionError::UnknownPreset(p.clone()));
            }
        }
        *self.inner.theme.borrow_mut() = spec;
        self.apply_theme_live();
        Ok(())
    }

    /// Updates part of the theme.
    pub fn update_theme(&self, f: impl FnOnce(&mut ThemeSpec)) -> Result<(), SessionError> {
        let mut spec = self.theme();
        f(&mut spec);
        self.set_theme(spec)
    }

    /// Design config of the current theme over `base`.
    pub fn design_config(&self, base: DesignConfig) -> DesignConfig {
        theme_config(&self.inner.theme.borrow(), base)
    }

    /// Theme manager for a new host.
    pub fn theme_manager(&self) -> ThemeManager {
        let config = self.design_config(DesignConfig::default());
        ThemeManager::from_config(config).unwrap_or_default()
    }

    /// Posts the theme to the running host (no-op without one).
    fn apply_theme_live(&self) {
        let Some(handle) = crate::core::conductor::current_main_handle() else {
            return;
        };
        let config = self.design_config(DesignConfig::default());
        let _ = handle.post(move |ctx| {
            ctx.set_seed_variant(config.seed, config.variant);
            ctx.set_contrast(config.contrast);
            ctx.set_dark_mode(config.dark);
        });
    }

    // Widgets -------------------------------------------------------------

    /// The widget tree: the current page, rebuilt on navigation and reload.
    pub fn root_widget(&self) -> Box<dyn Widget> {
        let page = self.inner.page;
        let generation = self.inner.generation;
        let weak = Rc::downgrade(&self.inner);
        Box::new(
            DynamicView::new(
                move || (generation.get(), page.get()),
                move |(_, page_id): &(u64, String)| {
                    let Some(inner) = weak.upgrade() else {
                        return Vec::new();
                    };
                    let root = inner.screen.borrow().page(page_id).map(|p| p.root.clone());
                    // Nodes built for this page belong to a fresh owner; the
                    // previous page's owner is dropped once it is replaced.
                    let owner = Owner::new();
                    inner.node_widgets.borrow_mut().clear();
                    let built = match root {
                        Some(root) => vec![owner.run(|| untrack(|| build_node(&inner, &root, "")))],
                        None => Vec::new(),
                    };
                    let previous = inner.page_owner.replace(Some(owner));
                    drop(previous);
                    // The page that read the slots of retyped keys is gone.
                    Session::dispose_retired(&inner);
                    // Hot reload: give the focus back to the node that had it.
                    let focus = inner.pending_focus.borrow_mut().take();
                    if let Some(widget) =
                        focus.and_then(|n| inner.node_widgets.borrow().get(&n).copied())
                    {
                        crate::core::interaction::request_focus_after_layout(widget);
                    }
                    built
                },
            )
            .with_name("declarative page"),
        )
    }

    #[cfg(feature = "native-host")]
    /// Runs a native window with this screen until it closes (blocking).
    /// The title is kept once per distinct text (see [`app_titled`](Self::app_titled)).
    pub fn run(&self, width: u32, height: u32) -> Result<(), Box<dyn std::error::Error>> {
        self.app(width, height).run()
    }

    #[cfg(feature = "native-host")]
    /// Like [`run`](Self::run), with the typed host error.
    pub fn try_run(&self, width: u32, height: u32) -> Result<(), crate::window::HostError> {
        self.app(width, height).try_run()
    }

    #[cfg(feature = "native-host")]
    /// The host for [`run`](Self::run), not started yet (add observers, then `run`).
    pub fn app(&self, width: u32, height: u32) -> crate::window::app::WinitApp {
        self.app_titled(&self.title(), width, height)
    }

    #[cfg(feature = "native-host")]
    /// Like [`app`](Self::app) with another window title. The host takes a
    /// `&'static str`, so each distinct title is kept for the life of the
    /// process, once: calling this again with the same title leaks nothing
    /// more.
    pub fn app_titled(&self, title: &str, width: u32, height: u32) -> crate::window::app::WinitApp {
        crate::window::app::WinitApp::new(intern_title(title), width, height)
            .with_theme(self.theme_manager())
            .with_root(crate::widgets::Md3ScrollView::new(
                FlexContainer::col().with_child_box(self.root_widget()),
            ))
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

/// `title` as a `&'static str`, one allocation per distinct title.
#[cfg(feature = "native-host")]
fn intern_title(title: &str) -> &'static str {
    static TITLES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut titles = TITLES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(known) = titles.iter().find(|t| **t == title) {
        return known;
    }
    let leaked: &'static str = Box::leak(title.to_owned().into_boxed_str());
    titles.push(leaked);
    leaked
}

fn dispose_slot(slot: Slot) {
    match slot {
        Slot::Bool(s) => s.dispose(),
        Slot::Number(s) => s.dispose(),
        Slot::Text(s) => s.dispose(),
    }
}

fn slot_id(slot: &Slot) -> u64 {
    match slot {
        Slot::Bool(s) => s.id(),
        Slot::Number(s) => s.id(),
        Slot::Text(s) => s.id(),
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        for effect in std::mem::take(self.effects.get_mut()).into_values() {
            effect.dispose();
        }
        Session::dispose_retired(self);
        for slot in self.slots.get_mut().values() {
            dispose_slot(*slot);
        }
        self.page.dispose();
        self.generation.dispose();
    }
}

/// Applies a theme spec to a design config: preset first, then overrides.
pub fn theme_config(spec: &ThemeSpec, base: DesignConfig) -> DesignConfig {
    let mut config = base;
    if let Some(preset) = spec.preset.as_deref().and_then(ThemePreset::find) {
        config = preset.config(config);
    }
    if let Some(seed) = spec.seed {
        config = config.with_seed(seed);
    }
    if let Some(variant) = spec.variant {
        config = config.with_variant(variant);
    }
    if let Some(contrast) = spec.contrast {
        config = config.with_contrast(contrast);
    }
    if let Some(dark) = spec.dark {
        config = config.with_dark(dark);
    }
    config
}

fn wrong(key: &str, expected: &'static str) -> SessionError {
    SessionError::WrongType {
        key: key.to_owned(),
        expected,
    }
}

fn slot_text(slot: Slot) -> String {
    match slot {
        Slot::Bool(s) => s.get().to_string(),
        Slot::Number(s) => format_number(f64::from(s.get())),
        Slot::Text(s) => s.get(),
    }
}

fn format_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// Delivers `event`, queueing it if the handler is already running.
fn emit(inner: &Rc<Inner>, event: Event) {
    inner.queue.borrow_mut().push(event);
    if inner.dispatching.replace(true) {
        return;
    }
    let _done = DispatchDone(inner);
    loop {
        let next = {
            let mut queue = inner.queue.borrow_mut();
            if queue.is_empty() {
                None
            } else {
                Some(queue.remove(0))
            }
        };
        let Some(event) = next else { break };
        // Taken out while it runs so it may call back into the session.
        let handler = inner.handler.borrow_mut().take();
        if let Some(handler) = handler {
            let mut running = RunningHandler {
                inner,
                handler: Some(handler),
            };
            if let Some(handler) = running.handler.as_mut() {
                handler(&event);
            }
            // `running` puts the handler back when it drops, also when the
            // handler panics and the panic is caught further up.
        }
    }
}

/// Holds the handler while it runs; gives it back to the session on drop
/// unless the handler installed another one meanwhile.
struct RunningHandler<'a> {
    inner: &'a Inner,
    handler: Option<Handler>,
}

impl Drop for RunningHandler<'_> {
    fn drop(&mut self) {
        if let Some(handler) = self.handler.take() {
            let mut slot = self.inner.handler.borrow_mut();
            if slot.is_none() {
                *slot = Some(handler);
            }
        }
    }
}

/// Ends a dispatch loop: events can be delivered again afterwards. After a
/// panic the events still queued are dropped (they came from the failed run).
struct DispatchDone<'a>(&'a Inner);

impl Drop for DispatchDone<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.queue.borrow_mut().clear();
        }
        self.0.dispatching.set(false);
    }
}

fn click(inner: &Rc<Inner>, id: &str, action: &str) {
    if let Some(page) = action.strip_prefix("navigate:") {
        let session = Session {
            inner: Rc::clone(inner),
        };
        let _ = session.navigate(page);
    }
    emit(
        inner,
        Event {
            kind: EventKind::Click,
            source: id.to_owned(),
            action: action.to_owned(),
            value: String::new(),
        },
    );
}

fn change_event(inner: &Rc<Inner>, key: &str, value: String) {
    // Action of the first input bound to `key` that declares `on_change`.
    let action = {
        let screen = inner.screen.borrow();
        let mut action = None;
        for page in &screen.pages {
            page.root.walk(&mut |n| {
                if action.is_none() && n.bind.as_deref() == Some(key) {
                    action = n.on_change.clone();
                }
            });
        }
        action.unwrap_or_default()
    };
    if let Some(page) = action.strip_prefix("navigate:") {
        let session = Session {
            inner: Rc::clone(inner),
        };
        let _ = session.navigate(page);
    }
    emit(
        inner,
        Event {
            kind: EventKind::Change,
            source: key.to_owned(),
            action,
            value,
        },
    );
}

/// Expands `{key}` placeholders with state values (reactive).
fn template(inner: &Rc<Inner>, text: &str) -> Prop<String> {
    if !text.contains('{') {
        return Prop::Fixed(text.to_owned());
    }
    let slots: Vec<(String, Slot)> = inner
        .slots
        .borrow()
        .iter()
        .map(|(k, s)| (format!("{{{k}}}"), *s))
        .collect();
    let text = text.to_owned();
    Prop::derived(move || {
        let mut out = text.clone();
        for (pattern, slot) in &slots {
            if out.contains(pattern.as_str()) {
                out = out.replace(pattern.as_str(), &slot_text(*slot));
            }
        }
        out
    })
}

/// Builds `node` (at tree `path`) and records its widget id under the node id.
fn build_node(inner: &Rc<Inner>, node: &Node, path: &str) -> Box<dyn Widget> {
    let widget = build_node_kind(inner, node, path);
    if let Some(id) = &node.id {
        inner
            .node_widgets
            .borrow_mut()
            .insert(id.clone(), widget.id());
        // The JSON id is also the widget's test tag, so the selector
        // `@id` finds it like a widget tagged in code. Ids are checked when the
        // screen loads (ASCII, non-empty, unique), so the tag is never empty.
        if !id.is_empty() {
            set_test_tag(widget.id(), id.as_str());
        }
    }
    // A container carries its layout itself (`build_node_kind`);
    // any other component sits in a box that carries it. A card and a
    // scroll view give the content fields to the box of their children, so
    // only the rest goes on the outer box.
    let kind = node.kind();
    if matches!(kind, NodeKind::Column | NodeKind::Row) || node.layout.is_empty() {
        return widget;
    }
    let outer = match kind {
        NodeKind::Card | NodeKind::Scroll => node.layout.box_part(),
        _ => node.layout.clone(),
    };
    if outer.is_empty() {
        return widget;
    }
    let mut boxed = FlexContainer::col();
    if kind == NodeKind::Scroll {
        // A scroll view must be able to be smaller than its content.
        boxed.style.min_width = CssValue::Dp(0.0);
        boxed.style.min_height = CssValue::Dp(0.0);
    }
    outer.apply(&mut boxed.style);
    Box::new(boxed.with_child_box(widget))
}

fn child_path(path: &str, index: usize) -> String {
    format!("{path}/{index}")
}

fn build_node_kind(inner: &Rc<Inner>, node: &Node, path: &str) -> Box<dyn Widget> {
    let slot = node
        .bind
        .as_deref()
        .and_then(|k| inner.slots.borrow().get(k).copied());
    let id = node.id.clone().unwrap_or_default();
    let weak: Weak<Inner> = Rc::downgrade(inner);
    match node.kind() {
        NodeKind::Column | NodeKind::Row => {
            let mut flex = if node.kind() == NodeKind::Row {
                FlexContainer::row()
            } else {
                FlexContainer::col()
            };
            let gap = CssValue::Dp(node.gap.unwrap_or(8.0));
            flex.style.gap_row = gap.clone();
            flex.style.gap_col = gap;
            if let Some(p) = node.padding {
                let p = CssValue::Dp(p);
                flex.style.padding_top = p.clone();
                flex.style.padding_right = p.clone();
                flex.style.padding_bottom = p.clone();
                flex.style.padding_left = p;
            }
            node.layout.apply(&mut flex.style);
            for (i, child) in node.children.iter().enumerate() {
                flex = flex.with_child_box(build_node(inner, child, &child_path(path, i)));
            }
            Box::new(flex)
        }
        NodeKind::Scroll => {
            let child = node
                .children
                .first()
                .map(|c| build_node(inner, c, &child_path(path, 0)))
                .unwrap_or_else(|| Box::new(FlexContainer::col()));
            let key = node.id.clone().unwrap_or_else(|| path.to_owned());
            let state = inner
                .scroll_states
                .borrow_mut()
                .entry(key)
                .or_default()
                .clone();
            let mut content = FlexContainer::col().with_child_box(child);
            node.layout.content_part().apply(&mut content.style);
            Box::new(Md3ScrollView::new(content).with_state(state))
        }
        NodeKind::Card => {
            let variant = match node.variant.as_deref() {
                Some("filled") => CardVariant::Filled,
                Some("outlined") => CardVariant::Outlined,
                _ => CardVariant::Elevated,
            };
            let mut col = FlexContainer::col();
            for (i, child) in node.children.iter().enumerate() {
                col = col.with_child_box(build_node(inner, child, &child_path(path, i)));
            }
            node.layout.content_part().apply(&mut col.style);
            Box::new(Md3Card::new(variant).with_child(col))
        }
        NodeKind::Text | NodeKind::Heading => {
            let prop = match (slot, &node.text) {
                (Some(slot), _) => Prop::derived(move || slot_text(slot)),
                (None, Some(text)) => template(inner, text),
                (None, None) => Prop::Fixed(String::new()),
            };
            if node.kind() == NodeKind::Heading {
                Box::new(Md3Text::heading(prop))
            } else {
                Box::new(Md3Text::new(prop))
            }
        }
        NodeKind::Button => {
            let variant = match node.variant.as_deref() {
                Some("elevated") => ButtonVariant::Elevated,
                Some("tonal") => ButtonVariant::Tonal,
                Some("outlined") => ButtonVariant::Outlined,
                Some("text") => ButtonVariant::Text,
                _ => ButtonVariant::Filled,
            };
            let label = template(inner, node.label.as_deref().unwrap_or_default());
            let action = node.on_click.clone().unwrap_or_default();
            Box::new(
                Md3Button::new(label, variant)
                    .with_disabled(node.disabled)
                    .with_on_click(move || {
                        if let Some(inner) = weak.upgrade() {
                            click(&inner, &id, &action);
                        }
                    }),
            )
        }
        NodeKind::TextField => {
            let mut field = Md3TextField::new(node.label.clone().unwrap_or_default())
                .with_password(node.password);
            if let Some(Slot::Text(s)) = slot {
                field = field.with_value(s);
            }
            if let Some(action) = node.on_submit.clone() {
                let source = node.id.clone().or(node.bind.clone()).unwrap_or_default();
                field = field.with_on_submit(move |value| {
                    if let Some(inner) = weak.upgrade() {
                        if let Some(page) = action.strip_prefix("navigate:") {
                            let s = Session {
                                inner: Rc::clone(&inner),
                            };
                            let _ = s.navigate(page);
                        }
                        emit(
                            &inner,
                            Event {
                                kind: EventKind::Submit,
                                source: source.clone(),
                                action: action.clone(),
                                value: value.to_owned(),
                            },
                        );
                    }
                });
            }
            Box::new(field)
        }
        NodeKind::Switch => {
            let mut sw = match slot {
                Some(Slot::Bool(s)) => Md3Switch::new(s),
                _ => Md3Switch::new(false),
            };
            if let Some(label) = &node.label {
                sw = sw.with_label(label.clone());
            }
            Box::new(sw)
        }
        NodeKind::Checkbox => {
            let state = match slot {
                Some(Slot::Bool(b)) => {
                    // Two-way mirror bool <-> CheckState; the writes use
                    // `set_if_changed` so equal values stay silent and the pair
                    // settles after one hop.
                    let check = Signal::new(to_check(untrack(|| b.get())));
                    Effect::new(move || {
                        let on = b.get();
                        untrack(|| check.set_if_changed(to_check(on)));
                    });
                    Effect::new(move || {
                        let state = check.try_get().unwrap_or(CheckState::Unchecked);
                        untrack(|| b.set_if_changed(state == CheckState::Checked));
                    });
                    Prop::from(check)
                }
                _ => Prop::Fixed(CheckState::Unchecked),
            };
            let mut cb = Md3Checkbox::new(state);
            if let Some(label) = &node.label {
                cb = cb.with_label(label.clone());
            }
            Box::new(cb)
        }
        NodeKind::Slider => {
            let (min, max) = (node.min.unwrap_or(0.0), node.max.unwrap_or(100.0));
            let value: Prop<f32> = match slot {
                Some(Slot::Number(s)) => Prop::from(s),
                _ => Prop::Fixed(min),
            };
            let mut slider =
                Md3Slider::new(node.label.clone().unwrap_or_default(), min, max, value);
            if let Some(steps) = node.steps {
                slider = slider.with_steps(steps);
            }
            Box::new(slider)
        }
        NodeKind::Divider => Box::new(Md3Divider::horizontal_default()),
    }
}

fn to_check(on: bool) -> CheckState {
    if on {
        CheckState::Checked
    } else {
        CheckState::Unchecked
    }
}
