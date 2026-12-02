//! The gallery's security state, shared by the Security, WebView and
//! MCP pages and by `--mcp`: the user's profile (persisted in the platform
//! storage under the application name `iron-gallery`) and one audit log.

use iron_engine_ui::security::{
    AdminPolicy, AuditLog, SecurityPolicy, SecurityProfile, SecurityStore, SharedSecurityPolicy,
};
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

#[derive(Clone)]
struct State {
    policy: SharedSecurityPolicy,
    store: Option<SecurityStore>,
    audit: AuditLog,
}

fn state() -> State {
    STATE.with(|slot| {
        slot.borrow_mut()
            .get_or_insert_with(|| {
                let store = iron_engine_ui::platform::shared()
                    .storage
                    .open("iron-gallery")
                    .ok()
                    .map(SecurityStore::new);
                // Nothing saved yet: the app default. A saved profile that
                // cannot be read: the safe default, never "off".
                let user = match store.as_ref().map(SecurityStore::load) {
                    Some(Ok(Some(saved))) => saved,
                    Some(Err(_)) => SecurityProfile::safe_default(),
                    _ => SecurityProfile::default(),
                };
                State {
                    policy: Rc::new(RefCell::new(SecurityPolicy::new(user, AdminPolicy::new()))),
                    store,
                    audit: AuditLog::default(),
                }
            })
            .clone()
    })
}

/// The shared policy (user profile + admin locks).
pub fn policy() -> SharedSecurityPolicy {
    state().policy
}

/// Where the profile is saved (`None` without platform storage, e.g. tests).
pub fn store() -> Option<SecurityStore> {
    state().store
}

/// The gallery's audit log (security events and MCP calls).
pub fn audit() -> AuditLog {
    state().audit
}

/// The profile in force (locked values applied).
pub fn effective() -> SecurityProfile {
    policy().borrow().effective()
}
