//! Security policy through the public API (`iron_engine_ui::security` and
//! `iron_engine_ui::widgets`): presets, administrator, text profile,
//! persistence, attempts, rate limit, inactivity lock,
//! audit and sensitive fields.

use crate::support;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::platform::mock::MemoryStorage;
use iron_engine_ui::prelude::*;
use iron_engine_ui::security::{
    AdminPolicy, AttemptBinding, AttemptGuard, AttemptPolicy, AttemptState, AuditKind, AuditLog,
    IdleLock, ManualClock, RateLimiter, SecurityPolicy, SecurityPreset, SecurityProfile,
    SecurityStore, SettingKey, SettingValue,
};
use iron_engine_ui::widgets::{Md3PasswordField, Md3TextField};
use support::*;

type TestResult = Result<(), String>;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

// ------------------------------------------------------------------ presets

#[test]
fn off_preset_switches_every_policy_off() {
    let off = SecurityProfile::preset(SecurityPreset::Off);
    assert_eq!(off.preset, SecurityPreset::Off);
    assert!(!off.attempts_enabled);
    assert!(!off.rate_limit_enabled);
    assert!(!off.idle_lock_enabled);
    assert!(!off.block_copy);
    assert!(!off.capture_protection);
    assert!(!off.audit);
    assert!(!off.mcp_allowed);
    assert_eq!(off.clipboard_clear_secs, 0);
    assert_eq!(off.attempt_policy(), None);
    assert_eq!(off.rate_limit(), None);
    assert_eq!(off.idle_timeout(), None);
    assert_eq!(off.clipboard_clear(), None);
}

#[test]
fn standard_preset_values() {
    let standard = SecurityProfile::preset(SecurityPreset::Standard);
    assert!(standard.attempts_enabled);
    assert!(standard.rate_limit_enabled);
    assert!(standard.idle_lock_enabled);
    assert!(standard.block_copy);
    assert!(standard.audit);
    assert!(!standard.capture_protection);
    assert!(!standard.lock_on_minimize);
    assert_eq!(standard.max_attempts, 5);
    assert_eq!(standard.lockout_secs, 30);
    assert_eq!(standard.rate_limit(), Some((20, secs(60))));
    assert_eq!(standard.idle_timeout(), Some(secs(15 * 60)));
    assert_eq!(standard.clipboard_clear(), Some(secs(30)));
    assert_eq!(standard.attempt_policy().map(|p| p.max_attempts), Some(5));
}

#[test]
fn strict_preset_values() {
    let strict = SecurityProfile::preset(SecurityPreset::Strict);
    assert_eq!(strict.max_attempts, 3);
    assert_eq!(strict.lockout_secs, 300);
    assert_eq!(strict.idle_minutes, 5);
    assert_eq!(strict.clipboard_clear_secs, 15);
    assert!(strict.lock_on_minimize);
    assert!(strict.capture_protection);
    assert!(strict.block_copy);
    assert!(strict.web.ephemeral);
    assert!(strict
        .web
        .csp
        .as_deref()
        .is_some_and(|csp| csp.contains("frame-ancestors 'none'")));
    assert_eq!(strict.attempt_policy().map(|p| p.max_attempts), Some(3));
    assert_eq!(strict.idle_timeout(), Some(secs(5 * 60)));
}

// ------------------------------------------------------------ text profile

#[test]
fn profile_text_round_trip_keeps_every_value() -> TestResult {
    let mut profile = SecurityProfile::preset(SecurityPreset::Strict);
    profile.max_attempts = 7;
    profile.web.allow = vec!["https://intranet.example".to_owned()];
    profile.web.permissions = vec![("https://mapas.example".to_owned(), "geolocation".to_owned())];
    profile.web.bridge_origins = vec!["https://app.example".to_owned()];
    let text = profile.to_text();
    let back = SecurityProfile::from_text(&text).map_err(|e| format!("{e:?}"))?;
    assert_eq!(back, profile);
    assert_eq!(back.to_text(), text);
    Ok(())
}

#[test]
fn profile_from_text_ignores_bad_values() -> TestResult {
    let text = "version=2\npreset=strict\nattempts.max=abc\nunknown=1\nidle.minutes=7\nend=true\n";
    let parsed = SecurityProfile::from_text(text).map_err(|e| format!("{e:?}"))?;
    assert_eq!(parsed.preset, SecurityPreset::Strict);
    assert_eq!(parsed.max_attempts, 3, "an invalid value keeps the preset");
    assert_eq!(parsed.idle_minutes, 7);
    Ok(())
}

// ------------------------------------------------------ administrador

#[test]
fn admin_lock_refuses_user_change_and_wins_in_effective() -> TestResult {
    let admin = AdminPolicy::new()
        .lock(SettingKey::MaxAttempts, SettingValue::Int(10))
        .map_err(|e| format!("{e:?}"))?;
    let mut policy = SecurityPolicy::new(SecurityProfile::preset(SecurityPreset::Standard), admin);
    assert!(policy.is_locked(SettingKey::MaxAttempts));
    assert!(policy
        .set(SettingKey::MaxAttempts, SettingValue::Int(2))
        .is_err());
    assert_eq!(policy.user.max_attempts, 5);
    assert_eq!(policy.user.preset, SecurityPreset::Standard);

    assert!(policy
        .set(SettingKey::IdleMinutes, SettingValue::Int(3))
        .is_ok());
    assert_eq!(policy.user.preset, SecurityPreset::Custom);
    assert_eq!(policy.effective().idle_minutes, 3);
    assert_eq!(policy.effective().max_attempts, 10);

    // Even a value written around `set` loses to the administrator.
    policy.user.max_attempts = 1;
    assert_eq!(policy.effective().max_attempts, 10);
    policy.apply_preset(SecurityPreset::Off);
    assert_eq!(policy.effective().max_attempts, 10);
    Ok(())
}

// ---------------------------------------------------------------- store

#[test]
fn store_round_trip_in_memory_storage() -> TestResult {
    let store = SecurityStore::new(Arc::new(MemoryStorage::default()));
    let empty = store.load().map_err(|e| format!("{e:?}"))?;
    assert!(empty.is_none());
    let profile = SecurityProfile::preset(SecurityPreset::Strict);
    store.save(&profile).map_err(|e| format!("{e:?}"))?;
    let loaded = store.load().map_err(|e| format!("{e:?}"))?;
    assert_eq!(loaded, Some(profile));
    assert_eq!(SecurityStore::KEY, "security-profile");
    Ok(())
}

// ------------------------------------------------------- attempt guard

#[test]
fn attempt_guard_exponential_delay_lockout_and_success() {
    let clock = ManualClock::new();
    let policy = AttemptPolicy {
        max_attempts: 3,
        ..AttemptPolicy::default()
    };
    let guard = AttemptGuard::with_clock(policy, Rc::new(clock.clone()));

    // First failure: 1 s wait (base delay).
    let first = guard.record_failure("login");
    assert_eq!(first.attempts_left, 2);
    let wait = first.wait;
    assert_eq!(wait.map(|w| w.remaining), Some(secs(1)));
    assert!(wait.is_some_and(|w| !w.lockout));
    assert!(guard.check("login").is_err());
    clock.advance(secs(1));
    assert!(guard.check("login").is_ok());

    // Second failure: the delay doubles to 2 s.
    let second = guard.record_failure("login");
    assert_eq!(second.wait.map(|w| w.remaining), Some(secs(2)));
    clock.advance(secs(1));
    assert!(guard.check("login").is_err());
    clock.advance(secs(1));
    assert!(guard.check("login").is_ok());

    // Third failure: lockout of 30 s.
    let third = guard.record_failure("login");
    assert_eq!(third.attempts_left, 0);
    let lock = third.wait;
    assert_eq!(lock.map(|w| w.remaining), Some(secs(30)));
    assert!(lock.is_some_and(|w| w.lockout));
    assert!(matches!(guard.check("login"), Err(wait) if wait.lockout));
    assert!(guard.needs_challenge("login"));
    clock.advance(secs(30));
    assert!(guard.check("login").is_ok());

    // Other keys are independent; success clears the history.
    assert!(guard.check("other").is_ok());
    guard.record_success("login");
    assert!(!guard.needs_challenge("login"));
    assert_eq!(guard.failures("login"), 0);
}

// ------------------------------------------------------------ rate limit

#[test]
fn rate_limiter_burst_then_refill() {
    let clock = ManualClock::new();
    let limiter = RateLimiter::with_clock(3, secs(3), Rc::new(clock.clone()));
    for _ in 0..3 {
        assert!(limiter.try_acquire("export").is_ok());
    }
    let retry = limiter.try_acquire("export").err();
    assert_eq!(retry.map(|r| r.secs()), Some(1));
    assert!(limiter.try_acquire("other").is_ok());

    clock.advance(secs(1));
    assert!(limiter.try_acquire("export").is_ok());
    assert!(limiter.try_acquire("export").is_err());

    // A long pause refills to the burst and no further.
    clock.advance(secs(10));
    for _ in 0..3 {
        assert!(limiter.try_acquire("export").is_ok());
    }
    assert!(limiter.try_acquire("export").is_err());
}

// ------------------------------------------------------------ idle lock

#[test]
fn idle_lock_locks_by_clock_and_unlocks() {
    let clock = ManualClock::new();
    let lock = IdleLock::with_clock(Some(secs(60)), Rc::new(clock.clone()));
    clock.advance(secs(59));
    assert!(!lock.is_locked());
    clock.advance(secs(1));
    assert!(lock.is_locked());
    assert_eq!(lock.remaining(), None);

    // Activity does not unlock; only unlock does, and it restarts the timeout.
    lock.note_activity();
    assert!(lock.is_locked());
    lock.unlock();
    assert!(!lock.is_locked());
    assert_eq!(lock.remaining(), Some(secs(60)));

    lock.lock();
    assert!(lock.is_locked());
}

#[test]
fn idle_lock_without_timeout_never_locks_itself() {
    let clock = ManualClock::new();
    let lock = IdleLock::with_clock(None, Rc::new(clock.clone()));
    clock.advance(secs(10 * 24 * 3600));
    assert!(!lock.is_locked());
    assert_eq!(lock.remaining(), None);
}

// ---------------------------------------------------------------- audit

#[test]
fn audit_log_is_bounded_and_never_holds_the_password() -> TestResult {
    let bounded = AuditLog::new(3);
    for i in 0..5 {
        bounded.record(AuditKind::AttemptFailed, &format!("chave{i}"));
    }
    assert_eq!(bounded.len(), 3);
    assert_eq!(bounded.entries().first().map(|e| e.seq), Some(3));

    const SECRET: &str = "Secret-Password-42";
    let clock = ManualClock::new();
    let audit = AuditLog::new(16);
    let guard = AttemptGuard::with_clock(
        AttemptPolicy {
            max_attempts: 3,
            ..AttemptPolicy::default()
        },
        Rc::new(clock.clone()),
    )
    .with_audit(audit.clone());
    let binding = AttemptBinding::new(guard, "login:alice", |input| input == "outra-coisa");
    for i in 0..3 {
        if i > 0 {
            clock.advance(secs(60));
        }
        binding.submit(SECRET);
    }
    let text = audit.to_jsonl();
    assert!(text.contains("security.attempt_failed"));
    assert!(text.contains("security.locked_out"));
    // The account name is personal data; the log carries an opaque
    // label of the key, never the name.
    assert!(!text.contains("alice"), "{text}");
    assert!(
        !text.contains(SECRET),
        "the password must not go to the audit log"
    );
    assert_eq!(text.lines().count(), audit.len());
    Ok(())
}

// ------------------------------------------------------- sensitive field

#[test]
fn sensitive_text_field_keeps_no_undo_history() -> TestResult {
    let mut plain = Md3TextField::new("Plan");
    let r = std_layout(&mut plain, 320.0)?;
    plain.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    KeyDsl::send(&mut plain, r, &KeyDsl::type_text("abcdef"));
    assert!(
        plain.undo_len() > 0,
        "control: a plain field keeps undo history"
    );
    assert!(!plain.is_sensitive());

    let mut secret = Md3TextField::new("Token").with_sensitive(true);
    let r = std_layout(&mut secret, 320.0)?;
    assert!(secret.is_sensitive());
    secret.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    KeyDsl::send(&mut secret, r, &KeyDsl::type_text("secret123"));
    assert_eq!(secret.undo_len(), 0);
    Ok(())
}

// -------------------------------------------------------- password field

#[test]
fn password_field_locks_after_three_wrong_submits() -> TestResult {
    let clock = ManualClock::new();
    let policy = AttemptPolicy {
        max_attempts: 3,
        ..AttemptPolicy::default()
    };
    let guard = AttemptGuard::with_clock(policy, Rc::new(clock.clone()));
    let mut field =
        Md3PasswordField::new("Password")
            .with_attempt_policy(guard, "unlock", |input| input == "certa");
    let r = std_layout(&mut field, 320.0)?;
    field.handle_event(&DomEvent::new(DomEventKind::Focus), r);

    for i in 0..3 {
        if i > 0 {
            // Wait out the short delay between failures (never the lockout).
            clock.advance(secs(60));
        }
        KeyDsl::send(&mut field, r, &KeyDsl::type_text("errada"));
        KeyDsl::send(&mut field, r, &[key(13)]);
    }

    let locked = field
        .attempt_binding()
        .map(|b| matches!(b.state(), AttemptState::Locked(w) if w.lockout));
    assert_eq!(locked, Some(true));

    let before = field.text().to_owned();
    let responses = KeyDsl::send(&mut field, r, &KeyDsl::type_text("x"));
    assert!(!responses.is_empty());
    assert!(responses
        .iter()
        .all(|resp| matches!(resp, EventResponse::Consumed)));
    assert_eq!(field.text(), before.as_str());
    Ok(())
}

/// The unlock screen made with `new` writes the attempt message in the
/// layout locale and rewrites it when the language changes (before, it was
/// always pt-BR).
#[test]
fn lock_screen_attempt_message_follows_the_layout_locale() -> TestResult {
    use iron_engine_ui::layout::LayoutEngine;
    use iron_engine_ui::locale::{Locale, UiStrings};
    use iron_engine_ui::security::Md3LockScreen;
    let lay_out = |screen: &mut Md3LockScreen, locale: Locale| -> TestResult {
        let mut engine = LayoutEngine::new();
        let ctx = CssContext::new(360.0, 640.0).with_locale(locale);
        let node = screen.layout(&mut engine, &ctx);
        engine
            .compute_layout(node, 360.0, 640.0)
            .map_err(|e| e.to_string())
    };
    let guard = AttemptGuard::with_clock(AttemptPolicy::default(), Rc::new(ManualClock::new()));
    let mut screen = Md3LockScreen::new(guard, |input| input == "certa", || {});
    lay_out(&mut screen, Locale::EnUs)?;
    let unlock = screen.children_mut().get_mut(3).ok_or("no unlock button")?;
    unlock.handle_event(&key(32), LayoutRect::new(0.0, 0.0, 200.0, 40.0));
    let state = screen.binding().state();
    assert!(matches!(state, AttemptState::Rejected { .. }), "{state:?}");
    let english = AttemptBinding::message(state, UiStrings::of(Locale::EnUs)).unwrap_or_default();
    assert!(!english.is_empty());
    assert_eq!(screen.status_text(), english);
    lay_out(&mut screen, Locale::JaJp)?;
    let japanese = AttemptBinding::message(state, UiStrings::of(Locale::JaJp)).unwrap_or_default();
    assert_ne!(japanese, english);
    assert_eq!(screen.status_text(), japanese);
    Ok(())
}
