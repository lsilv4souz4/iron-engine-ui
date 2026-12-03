# iron-security

Security policy models of Iron Engine UI, without widgets. Moved out of `iron-components`; `iron_components::security` re-exports everything at the old path, next to the widgets (`Md3LockScreen`, `Md3IdleLockGate`, `Md3SecuritySettings`).

- `SecurityProfile`: presets Off, Standard, Strict and Custom, persisted with `SecurityStore`; `AdminPolicy` and `SecurityPolicy` lock values above the user's choice.
- `AttemptGuard` and `AttemptBinding`: brute-force protection with exponential delay and temporary lockout.
- `RateLimiter`: a generic limit for sensitive actions.
- `IdleLock`: lock after inactivity.
- `AuditLog`: local log of security events, without sensitive data, exportable as JSON lines.
- `WebSettings`: the web part of a profile; `iron-webview-core` turns it into a `WebViewPolicy`.

## Behaviour notes

- **Unreadable profile is an error, never "off".** `SecurityProfile::from_text` returns `Result<_, ProfileError>`: an unknown or missing preset, a missing or unsupported `version`, a cut-short text (no `end=true` line) is refused. `SecurityStore::load` returns `Result<Option<_>, ProfileLoadError>`, and refuses empty or non-UTF-8 storage. A caller that wants a fallback asks for it: `SecurityProfile::safe_default()` (Standard).
- **Format:** saved text is `version=2` and ends with `end=true`. `version=1` text is still read (as a migration) and is saved again as version 2.
- **Setting values are checked.** `SecurityProfile::set` and `SecurityPolicy::set` return `Result<(), SettingError>`: a wrong type or an out-of-range number is refused and changes nothing (no silent clamping). `AdminPolicy::lock` returns `Result` too, so a lock with the wrong type cannot exist.
- **Lockout ceiling in one place.** `AttemptPolicy::default()` and `AttemptPolicy::strict()` own the ceiling (Standard 15 min, Strict 1 h). `SecurityProfile::attempt_policy` reads it from there and never goes below the first lockout.
- **Keys are normalized.** Attempt keys are trimmed and lowercased, so `Alice`, `alice` and `alice ` share one counter (and one rate-limit bucket). Each `AttemptGuard` and `RateLimiter` tracks at most 1024 keys; when full, keys that are quiet for the longest lockout are dropped, and if none is quiet a new key is refused.
- **The audit log holds no user name and no tool argument.** A failed attempt is recorded under the label `key-<hash>` (a hash of the normalized key, not the key text). `AttemptBinding::new_secret` compares the secret in constant time; `AttemptBinding::new` takes a plain comparison function.

## Known limits

- Attempt counters live in memory: restarting the app clears them.
- Idle time is measured with `iron_engine_core::time::Instant`; whether it advances while the device is suspended depends on the platform.

**Depends on:** `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (localized texts, the clock, telemetry), `iron-platform` (key-value storage), `iron-webview-core` (the WebView policy of a profile, optional: feature `webview`).
