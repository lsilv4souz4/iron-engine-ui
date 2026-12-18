//! Web host transport (wasm32): the page exposes a JS function (the gallery
//! exports `iron_mcp_request(text, token)`) that returns a `Promise` with the
//! JSON-RPC answer. A browser automation driver is the client. The token is
//! not printed by the library: the app gives it to the driver with
//! [`deliver_token`](crate::deliver_token) (the app's storage, key
//! `mcp-token`), and a link (`?mcp=1`) switches the server on only where the
//! app allowed it ([`McpConfig::link_enables`](crate::McpConfig::link_enables)).

use crate::runtime::{submit, token};
use crate::server::token_matches;
use iron_engine_core::core::conductor::MainHandle;
use js_sys::{Function, Promise};
use std::cell::RefCell;
use std::collections::HashMap;
use wasm_bindgen::JsValue;

iron_thread_store::thread_store! {
    static WAITING: RefCell<(u64, HashMap<u64, Function>)> = RefCell::new((0, HashMap::new()));
}

/// One request; the promise resolves with the answer ("" for notifications)
/// or rejects for a bad token.
pub fn request(handle: &MainHandle, text: String, given_token: &str) -> Promise {
    let authorized = token().is_some_and(|t| token_matches(&t, given_token));
    let handle = handle.clone();
    Promise::new(&mut move |resolve: Function, reject: Function| {
        if !authorized {
            if let Some(audit) = crate::runtime::audit() {
                audit.record(iron_components::security::AuditKind::McpAuthFailed, "web");
            }
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("bad token"));
            return;
        }
        let id = WAITING.with(|w| {
            let mut w = w.borrow_mut();
            w.0 += 1;
            let id = w.0;
            w.1.insert(id, resolve);
            id
        });
        // The reply runs on the UI thread, which is this thread on the web.
        let sent = submit(&handle, text.clone(), move |reply| {
            if let Some(resolve) = WAITING.with(|w| w.borrow_mut().1.remove(&id)) {
                let _ = resolve.call1(&JsValue::NULL, &JsValue::from_str(&reply));
            }
        });
        if !sent {
            WAITING.with(|w| w.borrow_mut().1.remove(&id));
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("app busy"));
        }
    })
}
