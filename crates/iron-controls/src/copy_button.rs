//! # Copy button
//!
//! `Md3CopyButton` copies a text to the clipboard and confirms it: the icon
//! turns from `content_copy` into `check`, the accessible name becomes
//! "Copied" and a polite announcement says so. Two seconds later it goes back
//! by itself.
//!
//! The text comes from a [`Prop<String>`] ([`Md3CopyButton::new`]) or from a
//! function called only on click ([`Md3CopyButton::with_source`]), so large
//! content is read only when someone copies it.
//!
//! Clipboard: the widgets' clipboard ([`widget_clipboard`]), the same one the
//! Markdown "copy code" button and the text fields use (the platform one under
//! a host, an isolated buffer in tests).
//!
//! Zero work at rest: the return to the copy icon is **one** conductor timer
//! (`MainHandle::run_after`) that only wakes the host; no frame ticks while the
//! confirmation shows. Without a host (standalone widget tests) the deadline is
//! also reached by the `dt` passed to `tick`, and only then does `tick` report
//! work. After the return, `tick()` is `false`.
//!
//! Variants: icon only (default, a standard [`Md3IconButton`] with a tooltip)
//! or, with [`with_label_visible(true)`](Md3CopyButton::with_label_visible),
//! a tonal [`Md3Button`] with the icon and the text "Copy"/"Copied". The
//! default texts come from `UiStrings::copy_action` and
//! `UiStrings::copied_notice`, resolved in layout;
//! [`with_label`](Md3CopyButton::with_label) (a text or a signal) and
//! [`with_copied_label`](Md3CopyButton::with_copied_label) replace them (the
//! Markdown viewer uses "Copy code"/"Code copied").
//!
//! [`widget_clipboard`]: crate::widget_kit::services::widget_clipboard

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{announce, AccessibleLive};
use iron_engine_core::core::conductor::{current_main_handle, Clock, TaskHandle};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::actions::{ButtonVariant, Md3Button};
use super::icon_button::Md3IconButton;

/// How long the confirmation ("check" icon, "Copied" name) stays.
pub const COPY_CONFIRMATION: Duration = Duration::from_secs(2);

/// Icon of the copy action.
const COPY_ICON: &str = "content_copy";
/// Icon of the confirmation.
const COPIED_ICON: &str = "check";

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Where the text to copy comes from.
enum CopySource {
    /// A fixed text or a signal, read at click time.
    Text(Prop<String>),
    /// A function called only on click.
    Lazy(Box<dyn Fn() -> String>),
}

impl CopySource {
    fn read(&self) -> String {
        match self {
            Self::Text(text) => text.get_untracked().unwrap_or_default(),
            Self::Lazy(f) => f(),
        }
    }
}

/// The confirmation showing, waiting for its return.
struct PendingRevert {
    /// Conductor clock reading at the copy.
    since: Duration,
    /// Sum of the `dt`s ticked since the copy (seconds).
    ticked: f32,
    /// A timer will wake the host at the deadline (no polling needed).
    armed: bool,
    _timer: Option<TaskHandle>,
}

/// Icon button that copies a text to the clipboard and confirms it for 2 s.
///
/// ```ignore
/// let key = Md3CopyButton::new("sk-123");
/// let log = Md3CopyButton::with_source(move || log_text())
///     .with_label_visible(true)
///     .with_on_copied(|| println!("copied"));
/// ```
pub struct Md3CopyButton {
    id: WidgetId,
    /// Id of the inner button (fixed at the first assembly).
    inner_id: Option<WidgetId>,
    source: Rc<CopySource>,
    label_visible: bool,
    /// Custom name of the copy action; `None` uses `UiStrings`.
    copy_text: Option<String>,
    /// The copy name's source when it is a signal or a computed value.
    copy_text_bind: Option<Bind<String>>,
    /// Custom name after a copy; `None` uses `UiStrings`.
    copied_text: Option<String>,
    strings: &'static UiStrings,
    on_copied: Option<Rc<dyn Fn()>>,
    /// Set by the inner button's click after a successful copy.
    clicked: Rc<Cell<bool>>,
    /// The confirmation shows now.
    copied: bool,
    pending: Option<PendingRevert>,
    wake: Option<Wake>,
    assembled: bool,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3CopyButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3CopyButton")
            .field("id", &self.id)
            .field("label_visible", &self.label_visible)
            .field("copy_text", &self.copy_text)
            .field("copied_text", &self.copied_text)
            .field("copied", &self.copied)
            .finish_non_exhaustive()
    }
}

impl Md3CopyButton {
    /// Copies `text` (fixed text or a signal, read at click time).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(text: impl Into<Prop<String>>) -> Self {
        Self::from_source(CopySource::Text(text.into()))
    }

    /// Copies what `f` returns; `f` runs only on click, so large content is
    /// produced only when someone copies it.
    pub fn with_source(f: impl Fn() -> String + 'static) -> Self {
        Self::from_source(CopySource::Lazy(Box::new(f)))
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn from_source(source: CopySource) -> Self {
        Self {
            id: WidgetId::next(),
            inner_id: None,
            source: Rc::new(source),
            label_visible: false,
            copy_text: None,
            copy_text_bind: None,
            copied_text: None,
            strings: UiStrings::of(Locale::default()),
            on_copied: None,
            clicked: Rc::default(),
            copied: false,
            pending: None,
            wake: None,
            assembled: false,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    /// `true`: a tonal button with the icon and the text "Copy"/"Copied";
    /// `false` (default): icon only, with a tooltip.
    pub fn with_label_visible(mut self, visible: bool) -> Self {
        self.label_visible = visible;
        self
    }

    /// Replaces the default "Copy" text, which names the button (and its
    /// tooltip): a fixed text or a signal the button follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.copy_text = Some(label);
        self.copy_text_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::TICK));
        self.assembled = false;
        self
    }

    /// Replaces the default "Copied" text: the name and the announcement
    /// after a copy.
    pub fn with_copied_label(mut self, label: impl Into<String>) -> Self {
        self.copied_text = Some(label.into());
        self.assembled = false;
        self
    }

    /// Old form of [`with_label`](Self::with_label) plus
    /// [`with_copied_label`](Self::with_copied_label).
    #[deprecated(since = "0.2.1", note = "use `with_label(a).with_copied_label(b)`")]
    pub fn with_labels(self, copy: impl Into<String>, copied: impl Into<String>) -> Self {
        self.with_label(copy.into()).with_copied_label(copied)
    }

    /// Called after each successful copy.
    pub fn with_on_copied(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_copied = Some(Rc::new(callback));
        self
    }

    /// The name of the copy action shown now (custom or from `UiStrings`).
    pub fn label(&self) -> &str {
        self.copy_label()
    }

    /// The confirmation ("check" icon, "Copied" name) shows now.
    pub fn is_copied(&self) -> bool {
        self.copied
    }

    /// Ends the confirmation now (back to the copy icon), cancelling its timer.
    pub fn reset(&mut self) {
        self.clicked.set(false);
        self.pending = None;
        if self.copied {
            self.copied = false;
            self.show_state();
        }
    }

    fn copy_label(&self) -> &str {
        self.copy_text
            .as_deref()
            .unwrap_or(self.strings.copy_action)
    }

    fn copied_label(&self) -> &str {
        self.copied_text
            .as_deref()
            .unwrap_or(self.strings.copied_notice)
    }

    /// The inner button's id: derived from a keyed id so a rebuilt tree keeps
    /// focus on it, else a fresh one.
    fn inner_id(&mut self) -> WidgetId {
        let id = self.id;
        *self.inner_id.get_or_insert_with(|| {
            if id.is_keyed() {
                WidgetId::from_key((id, "md3-copy-button"))
            } else {
                WidgetId::next()
            }
        })
    }

    /// Mounts the inner button (again after a language change).
    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        let id = self.inner_id();
        let source = self.source.clone();
        let clicked = self.clicked.clone();
        let flags = self.retained.handle();
        let on_click = move || {
            let text = source.read();
            if crate::widget_kit::services::widget_clipboard()
                .set_text(&text)
                .is_ok()
            {
                clicked.set(true);
                // The confirmation is applied by this widget (event or tick).
                flags.mark(Dirty::TICK);
            }
        };
        let (icon, label) = if self.copied {
            (COPIED_ICON, self.copied_label().to_owned())
        } else {
            (COPY_ICON, self.copy_label().to_owned())
        };
        let child: Box<dyn Widget> = if self.label_visible {
            Box::new(
                Md3Button::new(label, ButtonVariant::Tonal)
                    .with_id(id)
                    .with_icon(icon)
                    .with_on_click(on_click),
            )
        } else {
            let tooltip = self.copy_label().to_owned();
            Box::new(
                Md3IconButton::new(icon, label)
                    .with_id(id)
                    .with_symbol(icon)
                    .with_tooltip(tooltip)
                    .with_on_click(on_click),
            )
        };
        self.children = vec![child];
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Shows the icon and the name of the current state on the inner button.
    fn show_state(&mut self) {
        let (icon, label) = if self.copied {
            (COPIED_ICON, self.copied_label().to_owned())
        } else {
            (COPY_ICON, self.copy_label().to_owned())
        };
        let Some(child) = self.children.first_mut() else {
            return;
        };
        if let Some(button) = child.as_any_mut().downcast_mut::<Md3IconButton>() {
            button.icon = icon;
            button.symbol = md3_icons::find_symbol(icon).map(|s| s.codepoint);
            button.accessible_name = label;
            button.mark_dirty(Dirty::PAINT);
        } else if let Some(button) = child.as_any_mut().downcast_mut::<Md3Button>() {
            button.set_icon_path(Some(icon));
            button.set_label(label);
        }
        self.retained.mark(Dirty::PAINT);
    }

    /// After a successful copy: confirmation, announcement and the single
    /// timer that ends it.
    fn apply_click(&mut self) {
        if !self.clicked.replace(false) {
            return;
        }
        announce(self.copied_label(), AccessibleLive::Polite);
        self.copied = true;
        self.show_state();
        // `since` is read first, so the timer never fires before the deadline.
        let since = Clock::current().now();
        let timer = match (current_main_handle(), self.wake.clone()) {
            (Some(handle), Some(wake)) => handle.run_after(COPY_CONFIRMATION, move |_| wake()).ok(),
            _ => None,
        };
        self.pending = Some(PendingRevert {
            since,
            ticked: 0.0,
            armed: timer.is_some(),
            _timer: timer,
        });
        if let Some(callback) = &self.on_copied {
            callback();
        }
    }

    fn flex_style() -> FlexDivStyle {
        let mut style = FlexDivStyle::row();
        style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
        style.flex_shrink = 0.0;
        style
    }
}

impl Widget for Md3CopyButton {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.children)
    }

    fn tick_idle(&self) -> bool {
        self.pending.is_none() && !self.clicked.get() && self.retained.idle(&self.children)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn set_wakeup_notifier(&mut self, wakeup: Wake) {
        Bind::wake(self.copy_text_bind.as_ref(), &wakeup);
        self.wake = Some(wakeup.clone());
        for child in &mut self.children {
            child.set_wakeup_notifier(wakeup.clone());
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let strings = ctx.strings();
        if !std::ptr::eq(strings, self.strings) {
            self.strings = strings;
            if self.copy_text.is_none() || self.copied_text.is_none() {
                // Name and tooltip in the new language (same inner id).
                self.assembled = false;
            }
        }
        self.assemble();
        let style = Self::flex_style();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let child_node = child.laid_out(engine, ctx);
            self.child_node_ids.push(child_node);
        }
        let parent_node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent_node, &self.child_node_ids);
        self.retained
            .record(engine, start, parent_node, ctx, &style, key)
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        self.apply_click();
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.copy_text_bind.as_ref().and_then(Bind::take) {
            if self.copy_text.as_deref() != Some(label.as_str()) {
                self.copy_text = Some(label);
                // Name and tooltip again on the next layout (same inner id).
                self.assembled = false;
                self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
            }
        }
        let mut active = false;
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        // A click that reached the button outside the event path.
        self.apply_click();
        let Some(pending) = &mut self.pending else {
            return active;
        };
        if dt.is_finite() && dt > 0.0 {
            pending.ticked += dt;
        }
        let elapsed = Clock::current().now().saturating_sub(pending.since);
        if elapsed >= COPY_CONFIRMATION || pending.ticked >= COPY_CONFIRMATION.as_secs_f32() {
            self.pending = None;
            self.copied = false;
            self.show_state();
            return active;
        }
        // Only without a timer does the deadline need ticking.
        active || !pending.armed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget_kit::services::{
        install_widget_clipboard, widget_clipboard, ClipboardService,
    };
    use iron_engine_core::core::accessibility::take_announcements;
    use iron_engine_core::core::graph::Signal;
    use iron_engine_core::js::events::DomEvent;

    const RECT: LayoutRect = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: 48.0,
        height: 48.0,
    };

    #[cfg_attr(feature = "inspector", track_caller)]
    fn mounted(mut button: Md3CopyButton) -> Md3CopyButton {
        let mut engine = LayoutEngine::new();
        button.layout(&mut engine, &CssContext::new(400.0, 300.0));
        button
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn mounted_in(mut button: Md3CopyButton, locale: Locale) -> Md3CopyButton {
        let mut engine = LayoutEngine::new();
        button.layout(
            &mut engine,
            &CssContext::new(400.0, 300.0).with_locale(locale),
        );
        button
    }

    fn inner_id(button: &Md3CopyButton) -> WidgetId {
        button.children.first().map(|c| c.id()).unwrap_or(button.id)
    }

    fn click(button: &mut Md3CopyButton) {
        let target = inner_id(button);
        button.dispatch_event_to_target(target, &DomEvent::click(24.0, 24.0), RECT);
    }

    fn icon_button(button: &Md3CopyButton) -> Option<&Md3IconButton> {
        button
            .children
            .first()
            .and_then(|c| c.as_any().downcast_ref::<Md3IconButton>())
    }

    fn label_button(button: &Md3CopyButton) -> Option<&Md3Button> {
        button
            .children
            .first()
            .and_then(|c| c.as_any().downcast_ref::<Md3Button>())
    }

    fn accessible_name(button: &Md3CopyButton) -> Option<String> {
        button
            .children
            .first()
            .and_then(|c| c.accessibility_node(RECT))
            .and_then(|n| n.label)
    }

    #[test]
    fn copy_button_click_writes_the_text_to_the_clipboard() {
        install_widget_clipboard(ClipboardService::new_isolated());
        let text = Signal::new("sk-123".to_string());
        let mut button = mounted(Md3CopyButton::new(text));
        text.set("sk-456".to_string());
        click(&mut button);
        assert_eq!(
            widget_clipboard().get_text().ok().as_deref(),
            Some("sk-456")
        );
    }

    #[test]
    fn copy_button_switches_to_copied_and_back_after_the_deadline() {
        install_widget_clipboard(ClipboardService::new_isolated());
        let _ = take_announcements();
        let mut button = mounted_in(Md3CopyButton::new("abc"), Locale::EnUs);
        assert_eq!(icon_button(&button).map(|b| b.icon), Some("content_copy"));
        assert_eq!(accessible_name(&button).as_deref(), Some("Copy"));
        assert!(
            !tick_child(&mut button, 1.0 / 60.0),
            "nothing to do before the copy"
        );
        assert!(button.tick_idle(), "idle before the copy");

        click(&mut button);
        assert!(button.is_copied());
        assert_eq!(icon_button(&button).map(|b| b.icon), Some("check"));
        assert_eq!(accessible_name(&button).as_deref(), Some("Copied"));
        let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
        assert_eq!(said, ["Copied"]);
        assert!(!button.tick_idle(), "a confirmation is pending");

        // Without a host there is no timer: the dt reaches the deadline.
        assert!(button.tick(1.0), "still waiting after 1 s");
        assert!(button.is_copied());
        assert!(!button.tick(1.0), "the return ends the work");
        assert!(!button.is_copied());
        assert_eq!(icon_button(&button).map(|b| b.icon), Some("content_copy"));
        assert_eq!(accessible_name(&button).as_deref(), Some("Copy"));
        assert!(
            !tick_child(&mut button, 1.0 / 60.0),
            "tick is false at rest"
        );
        assert!(button.tick_idle(), "idle after the return");
    }

    #[test]
    fn copy_button_with_source_runs_the_closure_only_on_click() {
        install_widget_clipboard(ClipboardService::new_isolated());
        let calls = Rc::new(Cell::new(0));
        let counter = calls.clone();
        let mut button = mounted(Md3CopyButton::with_source(move || {
            counter.set(counter.get() + 1);
            "big content".to_string()
        }));
        for _ in 0..3 {
            let _ = button.tick(1.0 / 60.0);
        }
        let _ = button.accessibility_node(RECT);
        assert_eq!(calls.get(), 0, "not read by layout or tick");
        click(&mut button);
        assert_eq!(calls.get(), 1);
        assert_eq!(
            widget_clipboard().get_text().ok().as_deref(),
            Some("big content")
        );
    }

    #[test]
    fn copy_button_labeled_variant_shows_copy_then_copied() {
        install_widget_clipboard(ClipboardService::new_isolated());
        let copies = Rc::new(Cell::new(0));
        let counter = copies.clone();
        let mut button = mounted_in(
            Md3CopyButton::new("x")
                .with_label_visible(true)
                .with_on_copied(move || counter.set(counter.get() + 1)),
            Locale::EnUs,
        );
        let b = label_button(&button);
        assert_eq!(b.map(|b| b.label()), Some("Copy"));
        assert_eq!(b.and_then(|b| b.icon_path()), Some("content_copy"));
        assert_eq!(b.map(|b| b.variant()), Some(ButtonVariant::Tonal));
        click(&mut button);
        assert_eq!(copies.get(), 1, "on_copied called");
        let b = label_button(&button);
        assert_eq!(b.map(|b| b.label()), Some("Copied"));
        assert_eq!(b.and_then(|b| b.icon_path()), Some("check"));
        assert!((0..300).any(|_| !button.tick(1.0 / 60.0)));
        assert_eq!(label_button(&button).map(|b| b.label()), Some("Copy"));
        assert!(!button.tick(1.0 / 60.0));
    }

    #[test]
    fn copy_button_custom_labels_and_reset() {
        install_widget_clipboard(ClipboardService::new_isolated());
        let _ = take_announcements();
        let mut button = mounted(
            Md3CopyButton::new("x")
                .with_label("Copy code")
                .with_copied_label("Code copied"),
        );
        assert_eq!(
            icon_button(&button).and_then(|b| b.tooltip_text()),
            Some("Copy code")
        );
        click(&mut button);
        let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
        assert_eq!(said, ["Code copied"]);
        button.reset();
        assert!(!button.is_copied());
        assert_eq!(icon_button(&button).map(|b| b.icon), Some("content_copy"));
        assert!(
            !tick_child(&mut button, 1.0 / 60.0),
            "reset cancels the pending return"
        );
        assert!(button.tick_idle());
    }

    #[test]
    fn copy_button_under_a_host_returns_with_one_timer_and_no_polling() {
        use iron_engine_core::core::conductor::{HeadlessHost, TestRuntime};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let rt = TestRuntime::new();
        let mut host = HeadlessHost::new();
        install_widget_clipboard(ClipboardService::new_isolated());
        let mut button = mounted(Md3CopyButton::new("abc"));
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        button.set_wakeup_notifier(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        click(&mut button);
        assert!(button.is_copied());
        assert_eq!(host.time_until_next_timer(), Some(COPY_CONFIRMATION));
        // Armed: frames in between need no tick from this widget.
        assert!(!button.tick(0.0), "no polling while the timer waits");
        assert!(!button.tick_idle(), "visited when the timer wakes the host");
        rt.advance(COPY_CONFIRMATION);
        let _ = host.drain();
        assert_eq!(wakes.load(Ordering::SeqCst), 1, "one wake-up");
        assert!(!button.tick(0.0));
        assert!(!button.is_copied());
        assert_eq!(icon_button(&button).map(|b| b.icon), Some("content_copy"));
        assert_eq!(host.time_until_next_timer(), None, "nothing scheduled");
        assert!(!tick_child(&mut button, 1.0 / 60.0));
        assert!(button.tick_idle());
    }

    #[test]
    fn copy_button_keyed_id_gives_a_stable_inner_id() {
        let key = WidgetId::from_key("copy-key");
        let a = mounted(Md3CopyButton::new("x").with_id(key));
        let b = mounted(Md3CopyButton::new("x").with_id(key));
        assert_eq!(a.id(), key);
        assert_eq!(inner_id(&a), inner_id(&b));
        assert_ne!(inner_id(&a), key);
    }
}

#[cfg(test)]
mod deprecated_names {
    use super::*;

    #[test]
    #[allow(deprecated)]
    fn with_labels_is_with_label_and_with_copied_label() {
        let old = Md3CopyButton::new("x").with_labels("Copiar", "Copiado");
        let new = Md3CopyButton::new("x")
            .with_label("Copiar")
            .with_copied_label("Copiado");
        assert_eq!(old.label(), "Copiar");
        assert_eq!(old.label(), new.label());
        assert_eq!(old.copied_label(), "Copiado");
        assert_eq!(old.copied_label(), new.copied_label());
    }
}
