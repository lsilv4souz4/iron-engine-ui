#![allow(dead_code)]

use iron_engine_ui::widgets::image_decodes_in_flight;
use std::sync::{Mutex, MutexGuard};

/// The turn of one test. The counts of decodes and textures are of the
/// process, so the turn ends only when no decode this test started still runs:
/// a widget dropped in the middle of one leaves it to finish by itself.
pub struct Turn(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Drop for Turn {
    fn drop(&mut self) {
        for _ in 0..5_000 {
            if image_decodes_in_flight() == 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

pub fn serial() -> Turn {
    static LOCK: Mutex<()> = Mutex::new(());
    Turn(LOCK.lock().unwrap_or_else(|p| p.into_inner()))
}
