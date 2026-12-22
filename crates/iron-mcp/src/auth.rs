//! Internal authorization lock: every tool belongs to a [`Scope`], a session
//! only reaches the scopes its [`McpConfig`](crate::McpConfig) grants, and a
//! session lock refuses calls once the session expired or the client goes
//! over its call rate. The lock sits in the server, so stdio, HTTP and the
//! web transport all pass through it.

use iron_engine_core::time::Instant;
use std::time::Duration;

/// What a tool may reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Scope {
    /// Read the tree, values and app state; wait and assert.
    Read,
    /// Act like the user: focus, click, type, keys, scroll, pointer, navigate.
    Interact,
    /// Change the run's environment: theme, locale, direction, motion, window size.
    Environment,
    /// Inspector, observer, logs and the guardian report.
    Debug,
    /// Screenshots of the window or of one node, and visual comparison.
    Capture,
}

impl Scope {
    /// Every scope.
    pub const ALL: [Scope; 5] = [
        Scope::Read,
        Scope::Interact,
        Scope::Environment,
        Scope::Debug,
        Scope::Capture,
    ];

    /// Stable name (`"read"`, `"interact"`...).
    pub fn name(self) -> &'static str {
        match self {
            Scope::Read => "read",
            Scope::Interact => "interact",
            Scope::Environment => "environment",
            Scope::Debug => "debug",
            Scope::Capture => "capture",
        }
    }

    fn bit(self) -> u8 {
        match self {
            Scope::Read => 1,
            Scope::Interact => 2,
            Scope::Environment => 4,
            Scope::Debug => 8,
            Scope::Capture => 16,
        }
    }
}

/// A set of scopes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ScopeSet(u8);

impl ScopeSet {
    /// No scope.
    pub const NONE: ScopeSet = ScopeSet(0);

    /// Every scope.
    pub fn all() -> Self {
        Self::of(Scope::ALL)
    }

    /// The given scopes.
    pub fn of(scopes: impl IntoIterator<Item = Scope>) -> Self {
        scopes.into_iter().fold(Self::NONE, Self::with)
    }

    /// This set plus `scope`.
    pub fn with(self, scope: Scope) -> Self {
        Self(self.0 | scope.bit())
    }

    /// This set without `scope`.
    pub fn without(self, scope: Scope) -> Self {
        Self(self.0 & !scope.bit())
    }

    /// Whether `scope` is in the set.
    pub fn contains(self, scope: Scope) -> bool {
        self.0 & scope.bit() != 0
    }

    /// Names of the scopes in the set.
    pub fn names(self) -> Vec<&'static str> {
        Scope::ALL
            .iter()
            .filter(|s| self.contains(**s))
            .map(|s| s.name())
            .collect()
    }
}

/// The scope of a known tool.
pub fn tool_scope(tool: &str) -> Option<Scope> {
    Some(match tool {
        "read_value" | "wait_for_frame" | "wait_for" | "assert" | "wait_for_idle" => Scope::Read,
        "clock" | "set_system" | "lifecycle" | "dialog_answer" => Scope::Environment,
        "read_metrics" | "diagnose" | "compare_metrics" => Scope::Debug,
        "assert_perf" | "read_platform_accessibility" | "animation_list" => Scope::Debug,
        "animation_control" => Scope::Environment,
        "inspect_reactive" | "inspect_conductors" | "observe_causality" | "inspect_cleanup" => {
            Scope::Debug
        }
        "windows" | "type_keys" => Scope::Interact,
        "read_notices" | "read_text_input" | "read_feedback" => Scope::Read,
        "focus" | "click" | "type" | "press_keys" | "scroll" | "select" | "navigate"
        | "run_command" | "hover" | "drag" | "run_script" | "pointer" | "wheel" | "touch"
        | "ime" | "paste" | "drop_files" | "system_back" => Scope::Interact,
        "set_environment" | "resize_window" => Scope::Environment,
        "inspect_tree" | "inspect_audit" | "inspect_pick" | "inspect_idle" | "observe_snapshot"
        | "observe_trace" | "observe_control" | "read_logs" | "read_faults" => Scope::Debug,
        // Recording sees what the user types: it follows capture protection.
        "capture_screenshot" | "capture_compare" | "read_pixel" | "record" => Scope::Capture,
        _ => return None,
    })
}

/// Why the lock refused a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockRefusal {
    /// The session lived past its time to live.
    Expired,
    /// Too many calls in a short time.
    RateLimited,
}

impl LockRefusal {
    /// Message for the client.
    pub fn message(self) -> &'static str {
        match self {
            LockRefusal::Expired => "session expired: restart the app's MCP server",
            LockRefusal::RateLimited => "rate limit: too many calls, slow down",
        }
    }
}

/// Session expiry and a token bucket of calls (burst of one second).
#[derive(Debug)]
pub(crate) struct SessionLock {
    opened: Instant,
    ttl: Option<Duration>,
    rate: Option<u32>,
    tokens: f64,
    refilled: Instant,
}

impl SessionLock {
    pub(crate) fn new(ttl: Option<Duration>, rate: Option<u32>) -> Self {
        let now = Instant::now();
        Self {
            opened: now,
            ttl,
            rate,
            tokens: f64::from(rate.unwrap_or(0)),
            refilled: now,
        }
    }

    /// Takes one call from the bucket, or says why not.
    pub(crate) fn admit(&mut self) -> Result<(), LockRefusal> {
        let now = Instant::now();
        if let Some(ttl) = self.ttl {
            if now.duration_since(self.opened) >= ttl {
                return Err(LockRefusal::Expired);
            }
        }
        if let Some(rate) = self.rate {
            let per_second = f64::from(rate.max(1));
            let elapsed = now.duration_since(self.refilled).as_secs_f64();
            self.refilled = now;
            self.tokens = (self.tokens + elapsed * per_second).min(per_second);
            if self.tokens < 1.0 {
                return Err(LockRefusal::RateLimited);
            }
            self.tokens -= 1.0;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_scope() {
        for (name, _, _) in crate::server::TOOLS
            .iter()
            .chain(crate::server::DEV_TOOLS.iter())
            .chain(crate::server::STRUCTURE_TOOLS.iter())
            .chain(crate::server::ANIMATION_TOOLS.iter())
        {
            assert!(tool_scope(name).is_some(), "{name} has no scope");
        }
    }

    #[test]
    fn scope_sets_add_and_remove() {
        let set = ScopeSet::of([Scope::Read, Scope::Debug]);
        assert!(set.contains(Scope::Read) && !set.contains(Scope::Interact));
        assert!(!set.without(Scope::Read).contains(Scope::Read));
        assert_eq!(ScopeSet::all().names().len(), Scope::ALL.len());
    }

    #[test]
    fn zero_ttl_expires_at_once_and_a_bucket_of_one_refuses_the_second_call() {
        assert_eq!(
            SessionLock::new(Some(Duration::ZERO), None).admit(),
            Err(LockRefusal::Expired)
        );
        let mut lock = SessionLock::new(None, Some(1));
        assert_eq!(lock.admit(), Ok(()));
        assert_eq!(lock.admit(), Err(LockRefusal::RateLimited));
    }
}
