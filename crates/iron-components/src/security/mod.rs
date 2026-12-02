//! # Security policies
//!
//! Optional (`security` feature) and additive: nothing here runs unless the
//! app or the user profile asks for it.
//!
//! * [`SecurityProfile`]: presets Off/Standard/Strict/Custom, persisted with
//!   [`SecurityStore`] in the platform key-value storage; the app can lock
//!   values above the user's choice ([`AdminPolicy`], [`SecurityPolicy`]).
//! * [`AttemptGuard`]: brute-force protection (attempt counter per key,
//!   exponential delay, temporary lockout), used by `Md3PasswordField` and
//!   `Md3OtpField` through `with_attempt_policy`.
//! * [`RateLimiter`]: generic limit for sensitive actions.
//! * [`IdleLock`] and [`Md3IdleLockGate`]: lock after inactivity, with an
//!   unlock screen ([`Md3LockScreen`]).
//! * [`AuditLog`]: local log of security events, without sensitive data,
//!   forwarded to the telemetry when attached, exportable as JSON lines.
//! * [`Md3SecuritySettings`]: ready-made settings page.
//!
//! Sensitive fields (`Md3TextField::with_sensitive`) and screen-capture
//! protection (`MainContext::set_capture_protection`) live with the widgets
//! and the platform host respectively.
//!
//! Zero idle work: every deadline is compared with the clock when it matters
//! (an attempt, an event, a frame). The only timers are one-shot: the idle
//! lock deadline and the clipboard clear.

//! The models live in the `iron-security` crate (no widgets, so
//! other crates such as `iron-webview-core` can use them); this module
//! re-exports them at the old path, next to the widgets.

mod widgets;

pub use iron_security::*;
pub use widgets::{Md3IdleLockGate, Md3LockScreen, Md3SecuritySettings, SharedSecurityPolicy};
