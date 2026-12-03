//! # Security policies and their models
//!
//! Everything here is free of drawing code. The widgets (`Md3LockScreen`,
//! `Md3IdleLockGate`, `Md3SecuritySettings`)
//! stay in `iron_components::security`, which re-exports this crate at the
//! old path.
//!
//! **Depends on:** `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (localized texts, the clock, telemetry),
//! `iron-platform` (key-value storage for [`SecurityStore`]) and `iron-webview-core`
//! (the WebView policy of a profile, optional: feature `webview`).
//!
//! Optional in `iron-components` (`security` feature) and additive: nothing here runs unless the
//! app or the user profile asks for it.
//!
//! * [`SecurityProfile`]: presets Off/Standard/Strict/Custom, persisted with
//!   [`SecurityStore`] in the platform key-value storage; the app can lock
//!   values above the user's choice ([`AdminPolicy`], [`SecurityPolicy`]).
//! * [`AttemptGuard`]: brute-force protection (attempt counter per key,
//!   exponential delay, temporary lockout), used by `Md3PasswordField` and
//!   `Md3OtpField` through `with_attempt_policy`.
//! * [`RateLimiter`]: generic limit for sensitive actions.
//! * [`IdleLock`] and `Md3IdleLockGate`: lock after inactivity, with an
//!   unlock screen (`Md3LockScreen`).
//! * [`AuditLog`]: local log of security events, without sensitive data,
//!   forwarded to the telemetry when attached, exportable as JSON lines.
//! * `Md3SecuritySettings`: ready-made settings page.
//!
//! Sensitive fields (`Md3TextField::with_sensitive`) and screen-capture
//! protection (`MainContext::set_capture_protection`) live with the widgets
//! and the platform host respectively.
//!
//! Zero idle work: every deadline is compared with the clock when it matters
//! (an attempt, an event, a frame). The only timers are one-shot: the idle
//! lock deadline and the clipboard clear.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

mod attempts;
mod audit;
mod clock;
mod idle;
mod profile;
mod rate_limit;

#[cfg(feature = "webview")]
mod webview_policy;
pub use attempts::{
    AttemptBinding, AttemptGuard, AttemptOutcome, AttemptPolicy, AttemptState, LockedOut,
};
pub use audit::{AuditEntry, AuditKind, AuditLog};
pub use clock::{ManualClock, MonotonicClock, SecurityClock};
pub use idle::IdleLock;
pub use profile::{
    AdminPolicy, ProfileError, ProfileLoadError, SecurityPolicy, SecurityPreset, SecurityProfile,
    SecurityStore, SettingError, SettingKey, SettingType, SettingValue, WebSettings,
};
pub use rate_limit::{RateLimiter, RetryAfter};
