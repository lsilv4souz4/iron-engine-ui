//! Test probe for `tests/stdio_transport.rs`: the stdio transport on a
//! headless host that runs no posted work, so only what the transport itself
//! answers (malformed lines) and its "the app is not processing" error show.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let host = iron_engine_core::core::conductor::HeadlessHost::new();
    if let Ok(thread) = iron_mcp::start_stdio(host.handle()) {
        let _ = thread.join();
    }
}

// There is no stdio on the web host.
#[cfg(target_arch = "wasm32")]
fn main() {}
