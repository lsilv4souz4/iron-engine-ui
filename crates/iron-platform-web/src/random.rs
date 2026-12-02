//! Cryptographically secure random bytes from the browser
//! (`crypto.getRandomValues`, found on the global object so it works in a
//! page, a worker and Node). The standard library's `RandomState` has fixed
//! keys on this target, so it is never a source of secrets here.

use iron_platform::{PlatformError, PlatformResult};
use wasm_bindgen::JsCast;

/// `crypto.getRandomValues` takes at most 65536 bytes a call.
const MAX_CALL: usize = 65_536;

/// Fills `out` with random bytes from the browser. An error, never weaker
/// bytes, when there is no secure source.
pub fn secure_random(out: &mut [u8]) -> PlatformResult<()> {
    let failed = |why: &str| PlatformError::Failed(format!("crypto.getRandomValues: {why}"));
    let crypto = js_sys::Reflect::get(&js_sys::global(), &"crypto".into())
        .ok()
        .filter(wasm_bindgen::JsValue::is_object)
        .ok_or_else(|| failed("no crypto object"))?;
    let fill = js_sys::Reflect::get(&crypto, &"getRandomValues".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .ok_or_else(|| failed("no getRandomValues"))?;
    for chunk in out.chunks_mut(MAX_CALL) {
        let bytes = js_sys::Uint8Array::new_with_length(chunk.len() as u32);
        fill.call1(&crypto, &bytes)
            .map_err(|_| failed("the call failed"))?;
        bytes.copy_to(chunk);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_generator_fills_with_different_bytes_each_time() {
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        assert!(secure_random(&mut a).is_ok());
        assert!(secure_random(&mut b).is_ok());
        assert_ne!(a, b);
        // More than one call's worth.
        let mut big = vec![0u8; MAX_CALL + 10];
        assert!(secure_random(&mut big).is_ok());
        assert!(big.iter().any(|b| *b != 0));
    }
}
