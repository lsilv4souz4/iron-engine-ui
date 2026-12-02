//! Cryptographically secure random bytes from the system's generator
//! (`BCryptGenRandom` with the system-preferred RNG: no algorithm handle to
//! open or close, and nothing to keep).
use iron_platform::{PlatformError, PlatformResult};
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};

/// Fills `out` with random bytes from the system. An error, never weaker
/// bytes, when the system fails.
pub fn secure_random(out: &mut [u8]) -> PlatformResult<()> {
    for chunk in out.chunks_mut(u32::MAX as usize) {
        // SAFETY: with `BCRYPT_USE_SYSTEM_PREFERRED_RNG` the algorithm handle
        // must be null; the buffer is a valid, writable slice of exactly
        // `chunk.len()` bytes (at most `u32::MAX`) for this synchronous call.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                chunk.as_mut_ptr(),
                chunk.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status != 0 {
            return Err(PlatformError::Failed(format!(
                "BCryptGenRandom: status {status:#010x}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_generator_fills_with_different_bytes_each_time() {
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        assert!(secure_random(&mut a).is_ok());
        assert!(secure_random(&mut b).is_ok());
        assert_ne!(a, b);
        assert_ne!(a, [0u8; 32]);
        // An empty buffer is fine.
        assert!(secure_random(&mut []).is_ok());
    }
}
