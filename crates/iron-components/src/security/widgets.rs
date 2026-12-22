//! Security widgets: settings page, unlock screen and the idle-lock gate.
//! All are compositions of public widgets inside a `FlexContainer`.

use crate::widgets::segmented_button::{
    Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment,
};
use crate::widgets::{
    ButtonVariant, Md3Button, Md3NumberField, Md3PasswordField, Md3Switch, Md3Text,
};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::core::widget::{EventResponse, FlexContainer, Widget, WidgetId};
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_security::IdleLock;
use iron_security::{AttemptBinding, AttemptGuard};
use iron_security::{AuditKind, AuditLog};
use iron_security::{SecurityPolicy, SecurityPreset, SecurityStore, SettingKey, SettingValue};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

type ProfileCallback = Rc<dyn Fn(&iron_security::SecurityProfile)>;

/// Shared, editable security policy (user profile + admin locks).
pub type SharedSecurityPolicy = Rc<RefCell<SecurityPolicy>>;

/// Widget methods forwarded to the inner container.
macro_rules! delegate_container {
    ($field:ident) => {
        delegate_container!(@common $field);
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.$field.laid_out(engine, ctx)
        }
    };
    ($field:ident, before_layout = $hook:ident) => {
        delegate_container!(@common $field);
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.$hook(ctx);
            self.$field.laid_out(engine, ctx)
        }
    };
    (@common $field:ident) => {
        fn id(&self) -> WidgetId {
            self.$field.id()
        }
        fn cursor_at(
            &self,
            point: ::iron_engine_core::core::coords::LogicalPoint,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
        ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
            self.$field.cursor_at(point, rect)
        }
        fn dirty_flags(&self) -> Option<&DirtyFlags> {
            self.$field.dirty_flags()
        }
        fn retained_layout(&self) -> bool {
            self.$field.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.$field.layout_clean()
        }
        fn paints_self(&self) -> bool {
            self.$field.paints_self()
        }
        fn tick_idle(&self) -> bool {
            self.$field.tick_idle()
        }
        fn is_hit_testable(&self) -> bool {
            self.$field.is_hit_testable()
        }
        fn render(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            self.$field.render(rect, clip, theme, out)
        }
        fn children(&self) -> &[Box<dyn Widget>] {
            self.$field.children()
        }
        fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
            self.$field.children_mut()
        }
    };
}

#[cfg_attr(feature = "inspector", track_caller)]
fn column(gap: f32) -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(gap);
    col.style.width = CssValue::Percent(100.0);
    col
}

/// Ready-made settings page for a [`SecurityPolicy`]: preset selector, one
/// switch or number per setting, values locked by the administrator shown
/// disabled with the locale's "set by the administrator" text. Every change is applied to
/// the shared policy, saved (with [`with_store`](Self::with_store)) and
/// reported (with [`with_on_change`](Self::with_on_change)).
pub struct Md3SecuritySettings {
    root: FlexContainer,
    policy: SharedSecurityPolicy,
    hooks: Rc<SettingsHooks>,
    /// Owns the control signals: freed with the page.
    _owner: Owner,
}

#[derive(Default)]
struct SettingsHooks {
    store: RefCell<Option<SecurityStore>>,
    on_change: RefCell<Option<ProfileCallback>>,
    audit: RefCell<Option<AuditLog>>,
    /// Signals of the controls, refreshed when a preset is applied.
    bools: RefCell<Vec<(SettingKey, Signal<bool>)>>,
    ints: RefCell<Vec<(SettingKey, Signal<f64>)>>,
    syncing: Cell<bool>,
}

impl SettingsHooks {
    fn changed(&self, policy: &SharedSecurityPolicy, what: &str) {
        let effective = policy.borrow().effective();
        if let Some(store) = self.store.borrow().as_ref() {
            let _ = store.save(&policy.borrow().user);
        }
        if let Some(audit) = self.audit.borrow().as_ref() {
            audit.record(AuditKind::ProfileChanged, what);
        }
        let callback = self.on_change.borrow().clone();
        if let Some(callback) = callback {
            callback(&effective);
        }
    }

    fn refresh(&self, policy: &SharedSecurityPolicy) {
        let effective = policy.borrow().effective();
        self.syncing.set(true);
        for (key, signal) in self.bools.borrow().iter() {
            if let SettingValue::Bool(v) = effective.get(*key) {
                signal.set_if_changed(v);
            }
        }
        for (key, signal) in self.ints.borrow().iter() {
            if let SettingValue::Int(v) = effective.get(*key) {
                signal.set_if_changed(f64::from(v));
            }
        }
        self.syncing.set(false);
    }
}

impl std::fmt::Debug for Md3SecuritySettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SecuritySettings")
            .field("preset", &self.policy.borrow().user.preset)
            .finish_non_exhaustive()
    }
}

const BOOL_KEYS: [SettingKey; 11] = [
    SettingKey::AttemptsEnabled,
    SettingKey::RateLimitEnabled,
    SettingKey::IdleLockEnabled,
    SettingKey::LockOnMinimize,
    SettingKey::BlockCopy,
    SettingKey::CaptureProtection,
    SettingKey::Audit,
    SettingKey::McpAllowed,
    SettingKey::WebBlockMixed,
    SettingKey::WebDevtools,
    SettingKey::WebEphemeral,
];

const INT_KEYS: [(SettingKey, f64, f64); 3] = [
    (SettingKey::MaxAttempts, 1.0, 20.0),
    (SettingKey::IdleMinutes, 1.0, 240.0),
    (SettingKey::ClipboardClearSecs, 0.0, 600.0),
];

/// Label of a setting. Settings without a dedicated `UiStrings` entry use a
/// short technical name (they belong to the WebView section).
fn setting_label(key: SettingKey, s: &UiStrings) -> String {
    match key {
        SettingKey::AttemptsEnabled => s.security_attempts_label.to_owned(),
        SettingKey::MaxAttempts => s.security_max_attempts.to_owned(),
        SettingKey::IdleLockEnabled => s.security_idle_lock_label.to_owned(),
        SettingKey::IdleMinutes => s.security_idle_minutes.to_owned(),
        SettingKey::ClipboardClearSecs => {
            iron_engine_core::locale::fill(s.security_clipboard_clear, &["N"])
        }
        SettingKey::CaptureProtection => s.security_capture_protection.to_owned(),
        SettingKey::Audit => s.security_audit_label.to_owned(),
        SettingKey::McpAllowed => s.security_mcp_allowed.to_owned(),
        SettingKey::BlockCopy => s.security_copy_blocked.to_owned(),
        SettingKey::RateLimitEnabled => s.security_rate_limited.replace(" {0} s", "").to_owned(),
        other => other.id().to_owned(),
    }
}

impl Md3SecuritySettings {
    /// Page for `policy` with the pt-BR texts.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(policy: SharedSecurityPolicy) -> Self {
        Self::with_locale(policy, Locale::default())
    }

    /// Page for `policy` with the texts of `locale`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_locale(policy: SharedSecurityPolicy, locale: Locale) -> Self {
        let s = UiStrings::of(locale);
        let hooks = Rc::new(SettingsHooks::default());
        let owner = Owner::new();
        let mut root = column(12.0);
        root.add_child(Md3Text::heading(s.security_settings_title));
        let current = policy.borrow().user.preset;
        let segments = SecurityPreset::ALL
            .iter()
            .map(|p| SegmentedButtonSegment::new(p.label(s)))
            .collect();
        let selected = SecurityPreset::ALL
            .iter()
            .position(|p| *p == current)
            .unwrap_or(0);
        if let Ok(presets) = Md3SegmentedButton::new(
            s.security_profile_label,
            segments,
            SegmentedButtonMode::Single,
        ) {
            let (p, h) = (policy.clone(), hooks.clone());
            root.add_child(
                presets
                    .with_selected_indices(vec![selected])
                    .with_on_change(move |indices: &[usize]| {
                        let Some(preset) =
                            indices.first().and_then(|i| SecurityPreset::ALL.get(*i))
                        else {
                            return;
                        };
                        p.borrow_mut().apply_preset(*preset);
                        h.refresh(&p);
                        h.changed(&p, preset.id());
                    }),
            );
        }
        let effective = policy.borrow().effective();
        for key in BOOL_KEYS {
            let SettingValue::Bool(value) = effective.get(key) else {
                continue;
            };
            let locked = policy.borrow().is_locked(key);
            let mut label = setting_label(key, s);
            if locked {
                label = format!("{label} ({})", s.security_locked_by_admin);
            }
            let signal = Signal::new_in(&owner, value);
            let (p, h) = (policy.clone(), hooks.clone());
            signal.subscribe(move || {
                if h.syncing.get() {
                    return;
                }
                if p.borrow_mut()
                    .set(key, SettingValue::Bool(signal.get()))
                    .is_ok()
                {
                    h.changed(&p, key.id());
                }
            });
            hooks.bools.borrow_mut().push((key, signal));
            root.add_child(
                // A settings row with the text drawn (the track alone would show no
                // name: it would be for the screen reader only).
                Md3Switch::new(signal)
                    .with_label(label)
                    .with_disabled(locked)
                    .as_row(),
            );
        }
        for (key, min, max) in INT_KEYS {
            let SettingValue::Int(value) = effective.get(key) else {
                continue;
            };
            let locked = policy.borrow().is_locked(key);
            let signal = Signal::new_in(&owner, f64::from(value));
            let (p, h) = (policy.clone(), hooks.clone());
            let field = Md3NumberField::new(setting_label(key, s), signal)
                .with_range(min, max)
                .with_step(1.0)
                .with_disabled(locked)
                .with_on_change(move |v| {
                    if h.syncing.get() || !v.is_finite() {
                        return;
                    }
                    // The field already limits the range; a number outside the
                    // key's range is refused by the policy.
                    let v = v.clamp(0.0, f64::from(u32::MAX)) as u32;
                    if p.borrow_mut().set(key, SettingValue::Int(v)).is_ok() {
                        h.changed(&p, key.id());
                    }
                });
            let field = if locked {
                field.with_supporting_text(s.security_locked_by_admin)
            } else {
                field
            };
            hooks.ints.borrow_mut().push((key, signal));
            root.add_child(field);
        }
        Self {
            root,
            policy,
            hooks,
            _owner: owner,
        }
    }

    /// Saves the user's profile at every change.
    pub fn with_store(self, store: SecurityStore) -> Self {
        *self.hooks.store.borrow_mut() = Some(store);
        self
    }

    /// Records profile changes in the audit log.
    pub fn with_audit(self, audit: AuditLog) -> Self {
        *self.hooks.audit.borrow_mut() = Some(audit);
        self
    }

    /// Called with the effective profile after every change.
    pub fn with_on_change(
        self,
        callback: impl Fn(&iron_security::SecurityProfile) + 'static,
    ) -> Self {
        *self.hooks.on_change.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// The shared policy.
    pub fn policy(&self) -> SharedSecurityPolicy {
        self.policy.clone()
    }

    /// Applies a preset as the selector would.
    pub fn apply_preset(&self, preset: SecurityPreset) {
        self.policy.borrow_mut().apply_preset(preset);
        self.hooks.refresh(&self.policy);
        self.hooks.changed(&self.policy, preset.id());
    }

    /// Changes one setting as its control would (`false` when locked).
    pub fn set(&self, key: SettingKey, value: SettingValue) -> bool {
        let ok = self.policy.borrow_mut().set(key, value).is_ok();
        if ok {
            self.hooks.refresh(&self.policy);
            self.hooks.changed(&self.policy, key.id());
        }
        ok
    }
}

impl Widget for Md3SecuritySettings {
    delegate_container!(root);
}

/// Unlock screen: title, password field guarded by an [`AttemptGuard`] and
/// an unlock button. `verify` decides; the screen never stores the input.
pub struct Md3LockScreen {
    root: FlexContainer,
    binding: AttemptBinding,
    /// Owns the status text signal: freed with the screen.
    _owner: Owner,
    /// Language of the attempt messages: the layout locale for
    /// [`new`](Self::new), fixed for [`with_locale`](Self::with_locale).
    message_locale: Rc<Cell<Locale>>,
    follows_layout: bool,
    /// Last attempt result, to rewrite its message when the locale changes.
    last_state: Rc<Cell<iron_security::AttemptState>>,
    status: Signal<String>,
}

impl std::fmt::Debug for Md3LockScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3LockScreen")
            .field("binding", &self.binding)
            .finish_non_exhaustive()
    }
}

impl Md3LockScreen {
    /// `verify` checks the secret; `on_unlock` runs after a right one.
    /// The title and labels are pt-BR; the attempt messages (attempts left,
    /// lockout) follow the layout locale.
    pub fn new(
        guard: AttemptGuard,
        verify: impl Fn(&str) -> bool + 'static,
        on_unlock: impl Fn() + 'static,
    ) -> Self {
        let mut screen = Self::with_locale(guard, verify, on_unlock, Locale::default());
        screen.follows_layout = true;
        screen
    }

    /// Like [`new`](Self::new), with the UI language `locale` for every text.
    pub fn with_locale(
        guard: AttemptGuard,
        verify: impl Fn(&str) -> bool + 'static,
        on_unlock: impl Fn() + 'static,
        locale: Locale,
    ) -> Self {
        let s = UiStrings::of(locale);
        let message_locale = Rc::new(Cell::new(locale));
        let last_state = Rc::new(Cell::new(iron_security::AttemptState::Idle));
        let binding = AttemptBinding::new(guard, "unlock", verify).with_on_success(on_unlock);
        let mut root = column(16.0);
        root.style.padding_top = CssValue::Dp(48.0);
        root.add_child(Md3Text::heading(s.security_unlock_title));
        let typed = Rc::new(RefCell::new(String::new()));
        let field = Md3PasswordField::new(s.security_unlock_action)
            .with_on_change({
                let typed = typed.clone();
                move |text: &str| {
                    let mut t = typed.borrow_mut();
                    crate::widgets::inputs::zeroize_string(&mut t);
                    t.push_str(text);
                }
            })
            .with_attempt_binding(binding.clone());
        root.add_child(field);
        let owner = Owner::new();
        let status = Signal::new_in(&owner, String::new());
        root.add_child(Md3Text::from_signal(status));
        let b = binding.clone();
        let (click_locale, click_state) = (message_locale.clone(), last_state.clone());
        root.add_child(
            Md3Button::new(s.security_unlock_action, ButtonVariant::Filled).with_on_click(
                move || {
                    let mut text = typed.borrow_mut();
                    let state = b.submit(&text);
                    crate::widgets::inputs::zeroize_string(&mut text);
                    click_state.set(state);
                    let strings = UiStrings::of(click_locale.get());
                    let message = AttemptBinding::message(state, strings).unwrap_or_default();
                    if !message.is_empty() {
                        iron_engine_core::core::accessibility::announce(
                            message.clone(),
                            iron_engine_core::core::accessibility::AccessibleLive::Assertive,
                        );
                    }
                    status.set_if_changed(message);
                },
            ),
        );
        Self {
            root,
            binding,
            _owner: owner,
            message_locale,
            follows_layout: false,
            last_state,
            status,
        }
    }

    /// The attempt binding (state, lockout).
    pub fn binding(&self) -> &AttemptBinding {
        &self.binding
    }

    /// Text of the status line under the field (empty before an attempt).
    pub fn status_text(&self) -> String {
        self.status.get()
    }

    /// A screen made with [`new`](Self::new) takes the layout
    /// locale; when it changes, the message on screen is rewritten in it.
    fn sync_locale(&mut self, ctx: &CssContext) {
        if !self.follows_layout || self.message_locale.get() == ctx.locale {
            return;
        }
        self.message_locale.set(ctx.locale);
        let strings = UiStrings::of(ctx.locale);
        let message = AttemptBinding::message(self.last_state.get(), strings).unwrap_or_default();
        self.status.set_if_changed(message);
    }
}

impl Widget for Md3LockScreen {
    delegate_container!(root, before_layout = sync_locale);
}

/// Shows `content` while the [`IdleLock`] is open and the unlock screen when
/// it is locked. User input postpones the lock. One one-shot timer wakes the
/// app at the deadline; while locked or idle-locked no timer runs.
///
/// The gate is in the retained contract. It follows
/// [`IdleLock::changes`] and its own timer through one watch that marks it,
/// so a lock made anywhere (a "lock now" button elsewhere) and the deadline
/// both show on the next frame, and at rest the gate is neither laid out nor
/// ticked. The timer is armed by `tick` when the lock state changed or the
/// timer fired (a timer that fires before the deadline, because input moved
/// it, arms the next one); input only notes the activity, so the page holding the gate is not laid
/// out on every frame.
pub struct Md3IdleLockGate {
    id: WidgetId,
    lock: IdleLock,
    /// `[content, lock screen]`.
    children: Vec<Box<dyn Widget>>,
    timer: RefCell<Option<iron_engine_core::core::conductor::TaskHandle>>,
    /// Which child the last layout showed (0 content, 1 lock screen).
    shown: usize,
    /// Advanced by the timer when it fires.
    fired: Signal<u64>,
    /// Reads the lock's changes and `fired`; marks the gate.
    watch: Watch,
    /// The lock state or the timer changed since the last `tick` armed it.
    rearm: bool,
    retained: RetainedContainer,
    /// Owns `fired`: freed with the gate.
    _owner: Owner,
}

impl std::fmt::Debug for Md3IdleLockGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3IdleLockGate")
            .field("lock", &self.lock)
            .finish_non_exhaustive()
    }
}

impl Md3IdleLockGate {
    /// Gate with the content, the lock screen and the idle lock `lock`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(lock: IdleLock, content: impl Widget + 'static, screen: Md3LockScreen) -> Self {
        let owner = Owner::new();
        let fired = Signal::new_in(&owner, 0_u64);
        let retained = RetainedContainer::new();
        let follow = lock.clone();
        let watch = Watch::new(move || {
            let _ = follow.changes();
            let _ = fired.get();
        })
        .marking(retained.handle(), Dirty::LAYOUT);
        let shown = usize::from(lock.is_locked());
        Self {
            id: WidgetId::next(),
            lock,
            children: vec![Box::new(content), Box::new(screen)],
            timer: RefCell::new(None),
            shown,
            fired,
            watch,
            rearm: true,
            retained,
            _owner: owner,
        }
    }

    /// The idle lock that drives the gate.
    pub fn lock(&self) -> &IdleLock {
        &self.lock
    }

    fn visible(&self) -> usize {
        usize::from(self.lock.is_locked())
    }

    fn shown_children(&self) -> &[Box<dyn Widget>] {
        let index = self.shown;
        self.children.get(index..=index).unwrap_or(&[])
    }

    /// Arms the one-shot timer at the lock deadline (none while locked).
    fn arm(&self) {
        self.timer.borrow_mut().take();
        let Some(remaining) = self.lock.remaining() else {
            return;
        };
        let Some(handle) = iron_engine_core::core::conductor::current_main_handle() else {
            return;
        };
        let fired = self.fired.remote(&handle);
        let delay = remaining + Duration::from_millis(5);
        if let Ok(task) = handle.run_after(delay, move |ctx| {
            let _ = fired.update(|n| *n = n.wrapping_add(1));
            ctx.request_redraw();
        }) {
            *self.timer.borrow_mut() = Some(task);
        }
    }
}

impl Drop for Md3IdleLockGate {
    fn drop(&mut self) {
        // No timer outlives the gate.
        self.timer.borrow_mut().take();
    }
}

impl Widget for Md3IdleLockGate {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.clean(self.shown_children())
    }

    /// Idle with no change of the lock or the timer waiting for `tick`.
    fn tick_idle(&self) -> bool {
        !self.rearm && !self.watch.is_pending() && self.retained.idle(self.shown_children())
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.watch.set_wake(wake.clone());
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // Reading the lock here only finds the state (a passed deadline
        // locks it); the timer is armed by `tick`.
        let index = self.visible();
        if index != self.shown {
            self.shown = index;
            self.rearm = true;
            self.retained.mark(Dirty::ALL);
        }
        let style = iron_engine_core::css::flexbox::FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0));
        let key = RetainedContainer::children_key(self.shown_children());
        if self.retained.clean(self.shown_children()) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let child = match self.children.get_mut(index) {
            Some(child) => child.laid_out(engine, ctx),
            None => engine.fallback_leaf_node(),
        };
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &[child]);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn handle_event(&mut self, _event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        self.lock.note_activity();
        EventResponse::Ignored
    }

    /// Any input handled inside the content counts as activity. The pending
    /// timer is left as it is: when it fires before the moved deadline,
    /// `tick` arms the next one.
    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        self.lock.note_activity();
    }

    fn tick(&mut self, dt: f32) -> bool {
        if std::mem::take(&mut self.rearm) | self.watch.take() {
            if self.visible() != self.shown {
                // Locked or unlocked since the last layout.
                self.retained.mark(Dirty::ALL);
            }
            self.arm();
        }
        let index = self.shown;
        match self.children.get_mut(index) {
            Some(child) => tick_child(child.as_mut(), dt),
            None => false,
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        self.shown_children()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        let index = self.shown;
        self.children.get_mut(index..=index).unwrap_or(&mut [])
    }
}
