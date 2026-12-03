/// Sensitive-content options of a text field.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Sensitivity {
    pub(super) on: bool,
    /// Copy allowed; clipboard cleared after this delay.
    pub(super) copy_clear: Option<std::time::Duration>,
}

impl Sensitivity {
    pub(super) fn blocks_copy(&self) -> bool {
        self.on && self.copy_clear.is_none()
    }

    /// One timer on the UI thread: clears the clipboard if it still holds
    /// `text`. Without a host (tests) nothing is scheduled.
    pub(super) fn schedule_clear(&self, text: String) {
        let Some(delay) = self.copy_clear.filter(|_| self.on) else {
            return;
        };
        let Some(handle) = iron_engine_core::core::conductor::current_main_handle() else {
            return;
        };
        let timer = handle.run_after(delay, move |_ctx| {
            let mut text = text;
            let clipboard = crate::widget_kit::services::widget_clipboard();
            if clipboard.get_text().is_ok_and(|current| current == text) {
                let _ = clipboard.set_text("");
            }
            zeroize_string(&mut text);
        });
        if let Ok(timer) = timer {
            timer.detach();
        }
    }
}

/// Overwrites the bytes of `text` with zeros, in place (no copy), then empties it.
pub fn zeroize_string(text: &mut String) {
    let mut bytes = std::mem::take(text).into_bytes();
    for byte in bytes.iter_mut() {
        *byte = 0;
    }
    // Keep the writes: the buffer is read once more before it is freed.
    std::hint::black_box(&bytes);
}
