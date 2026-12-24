//! Keeps the input that made a target panic. On Windows the fuzzer cannot: a
//! panic ends the program in a way it does not see.

use std::cell::Cell;
use std::sync::Once;

/// Before anything else in a target. A panic then writes `data` to
/// `fuzz/artifacts/<target>/panic-<process>`.
pub fn keep(target: &'static str, data: &[u8]) {
    thread_local! {
        static INPUT: Cell<(*const u8, usize)> = const { Cell::new((std::ptr::null(), 0)) };
    }
    static ONCE: Once = Once::new();
    INPUT.set((data.as_ptr(), data.len()));
    ONCE.call_once(|| {
        let next = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let (at, len) = INPUT.get();
            if !at.is_null() {
                // SAFETY: the input of the run in course on this thread, which
                // the fuzzer frees only after the target returns.
                let input = unsafe { std::slice::from_raw_parts(at, len) };
                let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("artifacts")
                    .join(target);
                let path = folder.join(format!("panic-{}", std::process::id()));
                let _ = std::fs::create_dir_all(&folder);
                if std::fs::write(&path, input).is_ok() {
                    eprintln!("Test unit written to {}", path.display());
                }
            }
            next(info);
        }));
    });
}
