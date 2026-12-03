//! Local audit log of security events. Entries carry a kind and a subject
//! (a key, an origin, a tool name), never typed values or page content.
//! Thread-safe (`Arc<Mutex>`), so the MCP server can share it.

use iron_engine_core::core::telemetry::{Area, Severity, TelemetryRecorder};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditKind {
    /// A wrong attempt was recorded.
    AttemptFailed,
    /// The key was locked out after too many failed attempts.
    LockedOut,
    /// An action was refused by the rate limiter.
    RateLimited,
    /// The session was locked.
    SessionLocked,
    /// The session was unlocked.
    SessionUnlocked,
    /// A page permission was granted.
    PermissionGranted,
    /// A page permission was denied.
    PermissionDenied,
    /// A navigation was blocked by the policy.
    NavigationBlocked,
    /// A message to the native bridge was refused.
    BridgeMessageBlocked,
    /// The security profile was changed.
    ProfileChanged,
    /// Screen capture protection was changed.
    CaptureProtection,
    /// Recording was turned off (written just before it stops).
    AuditDisabled,
    /// An MCP session was opened.
    McpSessionOpened,
    /// MCP authentication failed.
    McpAuthFailed,
    /// An MCP tool was called.
    McpCall,
    /// An MCP tool call was refused.
    McpCallDenied,
}

impl AuditKind {
    /// Stable code (`security.locked_out`...), also used in the telemetry.
    pub fn code(self) -> &'static str {
        match self {
            Self::AttemptFailed => "security.attempt_failed",
            Self::LockedOut => "security.locked_out",
            Self::RateLimited => "security.rate_limited",
            Self::SessionLocked => "security.session_locked",
            Self::SessionUnlocked => "security.session_unlocked",
            Self::PermissionGranted => "security.permission_granted",
            Self::PermissionDenied => "security.permission_denied",
            Self::NavigationBlocked => "security.navigation_blocked",
            Self::BridgeMessageBlocked => "security.bridge_message_blocked",
            Self::ProfileChanged => "security.profile_changed",
            Self::CaptureProtection => "security.capture_protection",
            Self::AuditDisabled => "security.audit_disabled",
            Self::McpSessionOpened => "mcp.session_opened",
            Self::McpAuthFailed => "mcp.auth_failed",
            Self::McpCall => "mcp.call",
            Self::McpCallDenied => "mcp.call_denied",
        }
    }

    fn severity(self) -> Severity {
        match self {
            Self::LockedOut | Self::McpAuthFailed | Self::NavigationBlocked => Severity::Warn,
            _ => Severity::Info,
        }
    }
}

/// One audit entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// Sequence number since the log was created.
    pub seq: u64,
    /// Monotonic time since the process started.
    pub at: Duration,
    /// Wall-clock time since the Unix epoch (`iron_engine_core::time::unix_time`).
    pub wall: Duration,
    /// What happened.
    pub kind: AuditKind,
    /// Key, origin or tool; never a secret. Control characters are removed
    /// and the text is cut at 200 characters.
    pub subject: String,
}

struct Inner {
    entries: VecDeque<AuditEntry>,
    capacity: usize,
    seq: u64,
    dropped: u64,
    telemetry: Option<TelemetryRecorder>,
    enabled: bool,
}

/// Longest subject kept, in characters.
const SUBJECT_MAX: usize = 200;

/// `true` for characters that must never reach the log: controls, bidi
/// formatting, zero-width marks and Unicode line/paragraph separators.
fn is_unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// Bounded audit log; clones share it.
#[derive(Clone)]
pub struct AuditLog(Arc<Mutex<Inner>>);

impl std::fmt::Debug for AuditLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuditLog")
            .field("len", &self.len())
            .finish()
    }
}

impl Default for AuditLog {
    fn default() -> Self {
        Self::new(512)
    }
}

impl AuditLog {
    /// Keeps the last `capacity` entries (at least 1).
    pub fn new(capacity: usize) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            entries: VecDeque::new(),
            capacity: capacity.max(1),
            seq: 0,
            dropped: 0,
            telemetry: None,
            enabled: true,
        })))
    }

    /// Locks the state; a poisoned mutex is recovered, so no event is lost
    /// because another thread panicked while holding it.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Also sends every entry to the telemetry (as an issue with the code of
    /// the kind and the subject as message).
    pub fn with_telemetry(self, telemetry: TelemetryRecorder) -> Self {
        self.lock().telemetry = Some(telemetry);
        self
    }

    /// Turns recording on or off (the profile's `audit` setting). Turning it
    /// off first writes an [`AuditKind::AuditDisabled`] entry.
    pub fn set_enabled(&self, enabled: bool) {
        let was_enabled = self.lock().enabled;
        if was_enabled && !enabled {
            self.record(AuditKind::AuditDisabled, "off");
        }
        self.lock().enabled = enabled;
    }

    /// Appends an entry (when enabled); the subject loses control, direction
    /// and separator characters and is cut at 200 characters.
    pub fn record(&self, kind: AuditKind, subject: &str) {
        let subject: String = subject
            .chars()
            .filter(|c| !is_unsafe_char(*c))
            .take(SUBJECT_MAX)
            .collect();
        let at = super::clock::SecurityClock::now(&super::clock::MonotonicClock);
        let wall = iron_engine_core::time::unix_time();
        let telemetry = {
            let mut inner = self.lock();
            if !inner.enabled {
                return;
            }
            inner.seq += 1;
            let seq = inner.seq;
            if inner.entries.len() == inner.capacity {
                inner.entries.pop_front();
                inner.dropped += 1;
            }
            inner.entries.push_back(AuditEntry {
                seq,
                at,
                wall,
                kind,
                subject: subject.clone(),
            });
            inner.telemetry.clone()
        };
        if let Some(t) = telemetry {
            t.record_issue(kind.severity(), Area::Stability, kind.code(), &subject);
        }
    }

    /// All entries, oldest first.
    pub fn entries(&self) -> Vec<AuditEntry> {
        self.lock().entries.iter().cloned().collect()
    }

    /// Entries after `seq` (for incremental views).
    pub fn since(&self, seq: u64) -> Vec<AuditEntry> {
        self.lock()
            .entries
            .iter()
            .filter(|e| e.seq > seq)
            .cloned()
            .collect()
    }

    /// Entries pushed out by the capacity.
    pub fn dropped(&self) -> u64 {
        self.lock().dropped
    }

    /// Number of entries kept.
    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }

    /// `true` when there are no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// One JSON object per line:
    /// `{"seq":1,"at_ms":12,"kind":"...","subject":"...","wall_ms":..,"dropped":0}`.
    /// `wall_ms` is the Unix time in milliseconds; `dropped` is how many older
    /// entries the capacity has pushed out so far.
    pub fn to_jsonl(&self) -> String {
        let dropped = self.dropped();
        let mut out = String::new();
        for e in self.entries() {
            out.push_str(&format!(
                "{{\"seq\":{},\"at_ms\":{},\"kind\":\"{}\",\"subject\":{},\"wall_ms\":{},\"dropped\":{}}}\n",
                e.seq,
                e.at.as_millis(),
                e.kind.code(),
                iron_engine_runtime::common::json::quote(&e.subject),
                e.wall.as_millis(),
                dropped
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_sanitized_and_exportable() {
        let log = AuditLog::new(2);
        log.record(AuditKind::AttemptFailed, "a");
        log.record(AuditKind::LockedOut, "b\u{7}\"q\"");
        log.record(AuditKind::McpCall, "c");
        let entries = log.entries();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].subject, "b\"q\"");
        assert_eq!(log.since(2).len(), 1);
        let jsonl = log.to_jsonl();
        assert!(jsonl.contains("\"kind\":\"security.locked_out\""));
        assert!(jsonl.contains("b\\\"q\\\""));
        log.set_enabled(false);
        log.record(AuditKind::McpCall, "d");
        assert_eq!(log.len(), 2);
    }

    #[test]
    fn forwards_to_telemetry() {
        let t = TelemetryRecorder::new("test", "0");
        let log = AuditLog::new(4).with_telemetry(t.clone());
        log.record(AuditKind::LockedOut, "login");
        assert_eq!(log.len(), 1);
    }

    #[test]
    fn s12_direction_and_line_separators_are_removed() {
        let log = AuditLog::new(4);
        log.record(
            AuditKind::McpCall,
            "a\u{202E}b\u{2028}c\u{2066}d\u{200F}e\u{85}f",
        );
        assert_eq!(log.entries()[0].subject, "abcdef");
        log.record(AuditKind::McpCall, &"x".repeat(5000));
        assert_eq!(log.entries()[1].subject.chars().count(), 200);
    }

    #[test]
    fn s11_dropped_counter_disable_event_and_wall_time() {
        let log = AuditLog::new(2);
        for _ in 0..5 {
            log.record(AuditKind::McpCall, "t");
        }
        assert_eq!(log.dropped(), 3);
        let jsonl = log.to_jsonl();
        assert!(jsonl.contains("\"dropped\":3"), "{jsonl}");
        assert!(jsonl.contains("\"wall_ms\":"), "{jsonl}");
        // wasm32 has no wall clock until the host installs one (`set_wall_clock`).
        #[cfg(not(target_arch = "wasm32"))]
        assert!(log.entries().iter().all(|e| e.wall > Duration::ZERO));
        let log = AuditLog::new(8);
        log.set_enabled(false);
        let entries = log.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, AuditKind::AuditDisabled);
        log.record(AuditKind::McpCall, "after");
        assert_eq!(log.len(), 1);
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn s18_poisoned_mutex_keeps_recording() {
        let log = AuditLog::new(4);
        let clone = log.clone();
        let _ = std::thread::spawn(move || {
            let _guard = clone.0.lock();
            std::panic::resume_unwind(Box::new("poison"));
        })
        .join();
        log.record(AuditKind::McpCall, "kept");
        assert_eq!(log.len(), 1);
        assert_eq!(log.entries()[0].subject, "kept");
    }
}
