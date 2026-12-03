//! HTTP clients that name themselves.
//!
//! A request without a session (2025 without `Mcp-Session-Id`, every
//! 2026-07-28 request) shares the server's channel: what one such client
//! turns on (a frozen clock, a recording, held buttons) the others see, and
//! the shared channel's idle deadline ([`IdleLease`]) waits for all of them
//! to go silent. The protocol has nothing that tells two of them apart, so
//! a client may name itself with the `Iron-Client` header, an extension of
//! this server: requests with the same name get a channel of their own,
//! with its own idle deadline. A client that does not send it is served as
//! before.
//!
//! A named client costs one entry here and, while its deadline is set, one
//! thread asleep on its lease; when the deadline passes its work ends, the
//! entry goes and so does the thread. Nothing runs at rest.

use crate::idle_lease::{Hold, IdleLease};
use crate::runtime::next_ticket;
use iron_engine_core::core::conductor::MainHandle;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Most named clients at once.
pub(crate) const MAX_CLIENTS: usize = 64;
/// Longest client name.
const MAX_NAME: usize = 64;

/// Why a named request was refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The name is empty, too long or has other than `A-Z a-z 0-9 . _ : -`.
    BadName,
    /// [`MAX_CLIENTS`] named clients are there already.
    TooMany,
    /// The thread of its deadline could not start.
    NoThread,
}

impl Refused {
    /// The HTTP status and body of the refusal.
    pub(crate) fn answer(&self) -> (&'static str, &'static str) {
        match self {
            Self::BadName => (
                "400 Bad Request",
                "{\"error\":\"Iron-Client: 1 to 64 of A-Z a-z 0-9 . _ : -\"}",
            ),
            Self::TooMany => (
                "503 Service Unavailable",
                "{\"error\":\"too many named clients (Iron-Client)\"}",
            ),
            Self::NoThread => (
                "503 Service Unavailable",
                "{\"error\":\"the named client could not start\"}",
            ),
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

struct Client {
    channel: u64,
    lease: Arc<IdleLease>,
}

/// The named clients of one HTTP server.
pub(crate) struct ClientChannels {
    clients: Mutex<HashMap<String, Client>>,
    idle: Duration,
    handle: MainHandle,
}

impl ClientChannels {
    /// Clients whose work ends `idle` after their last request or stream
    /// closed (`Duration::ZERO`: only `end_session` ends it).
    pub(crate) fn new(handle: MainHandle, idle: Duration) -> Arc<Self> {
        Arc::new(Self {
            clients: Mutex::default(),
            idle,
            handle,
        })
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Client>> {
        self.clients.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The channel of client `name`, made on its first request, and the
    /// hold that keeps it present while this request (or its stream) is.
    pub(crate) fn enter(self: &Arc<Self>, name: &str) -> Result<(u64, Hold), Refused> {
        if !valid_name(name) {
            return Err(Refused::BadName);
        }
        let mut clients = self.lock();
        if let Some(client) = clients.get(name) {
            return Ok((client.channel, client.lease.hold()));
        }
        if clients.len() >= MAX_CLIENTS {
            return Err(Refused::TooMany);
        }
        let channel = next_ticket();
        let lease = IdleLease::new(self.idle);
        let hold = lease.hold();
        if !self.idle.is_zero() {
            let (me, key, waits) = (self.clone(), name.to_owned(), lease.clone());
            iron_engine_runtime::conductor::spawn_dedicated("iron-mcp-client", move || {
                waits.run(|| me.expire(&key, &waits));
            })
            .map_err(|_| Refused::NoThread)?;
        }
        clients.insert(name.to_owned(), Client { channel, lease });
        Ok((channel, hold))
    }

    /// The deadline of client `name` passed: unless a request came since,
    /// it goes and its work ends. `true`: it came back, keep waiting.
    fn expire(&self, name: &str, lease: &IdleLease) -> bool {
        let mut clients = self.lock();
        if !lease.untouched() {
            return true;
        }
        let Some(client) = clients.remove(name) else {
            return false;
        };
        drop(clients);
        crate::runtime::end_session_of(&self.handle, client.channel);
        false
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        assert!(valid_name("agent-1"));
        assert!(valid_name("a.b_c:d"));
        assert!(!valid_name(""));
        assert!(!valid_name("a b"));
        assert!(!valid_name("ação"));
        assert!(!valid_name(&"x".repeat(65)));
    }
}
