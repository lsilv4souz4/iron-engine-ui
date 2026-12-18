//! Read-only accessibility preferences. Missing values are unknown, never false.
use windows_sys::Win32::{
    System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
        },
    },
};
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
/// Windows accessibility and visual preferences read from the OS.
pub struct WindowsUiPreferences {
    /// High contrast enabled, or None when unknown.
    pub high_contrast: Option<bool>,
    /// Animations enabled, or None when unknown.
    pub animations: Option<bool>,
    /// Transparency effects enabled, or None when unknown.
    pub transparency: Option<bool>,
}
/// Call on activation/settings/theme changes, not on every frame. No registry writes.
pub fn ui_preferences() -> WindowsUiPreferences {
    let mut high = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        dwFlags: 0,
        lpszDefaultScheme: std::ptr::null_mut(),
    };
    // SAFETY: initialized, correctly sized output; read-only synchronous queries.
    let high_contrast = (unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            high.cbSize,
            (&mut high as *mut HIGHCONTRASTW).cast(),
            0,
        )
    } != 0)
        .then_some(high.dwFlags & HCF_HIGHCONTRASTON != 0);
    let mut animations: i32 = 0;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes a BOOL into a writable i32.
    let animations = (unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut animations as *mut i32).cast(),
            0,
        )
    } != 0)
        .then_some(animations != 0);
    let transparency = read_dword(PERSONALIZE_KEY, "EnableTransparency").map(|value| value != 0);
    WindowsUiPreferences {
        high_contrast,
        animations,
        transparency,
    }
}

const PERSONALIZE_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

/// Reads a `REG_DWORD` under `HKEY_CURRENT_USER`; any failure is `None`.
fn read_dword(key: &str, name: &str) -> Option<u32> {
    let key: Vec<u16> = key.encode_utf16().chain(std::iter::once(0)).collect();
    let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: nul-terminated names; DWORD type filter and correctly sized buffer.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(value)
}

/// `Some(true)` when apps should use the dark theme (`AppsUseLightTheme == 0`).
pub fn apps_use_dark_theme() -> Option<bool> {
    read_dword(PERSONALIZE_KEY, "AppsUseLightTheme").map(|light| light == 0)
}

/// User accent color as sRGB `[r, g, b]`. The DWM value is stored as `0xAABBGGRR`.
pub fn accent_color() -> Option<[u8; 3]> {
    read_dword("Software\\Microsoft\\Windows\\DWM", "AccentColor")
        .map(|abgr| [abgr as u8, (abgr >> 8) as u8, (abgr >> 16) as u8])
}

/// Text size factor from Settings > Accessibility > Text size (`1.0` = 100%).
pub fn text_scale_factor() -> Option<f32> {
    read_dword("Software\\Microsoft\\Accessibility", "TextScaleFactor")
        .filter(|percent| (100..=400).contains(percent))
        .map(|percent| percent as f32 / 100.0)
}

type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;
/// Data behind the subclass registration. Freed only by the listener's `Drop`
/// (or by a failed `install`), never by the window procedure.
struct ListenerData {
    wake: Wake,
    /// Set by the subclass procedure on `WM_NCDESTROY`, which also removes the
    /// subclass: the window is gone, so `Drop` must not touch the `HWND` again
    /// (the handle value may already belong to a different, recycled window).
    destroyed: std::sync::atomic::AtomicBool,
}
/// UI-thread-owned subscription to settings/theme notifications of a borrowed HWND.
/// The callback must only post work; registry/SPI queries belong after dispatch.
pub struct WindowsPreferencesListener {
    hwnd: isize,
    data: usize,
    _ui_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl std::fmt::Debug for WindowsPreferencesListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowsPreferencesListener")
            .field("hwnd", &self.hwnd)
            .finish_non_exhaustive()
    }
}

/// Subclass procedure that reports system preference changes to the listener.
/// Windows calls it on the window's own thread.
///
/// # Safety
///
/// Called only by the system as the subclass installed by
/// `WindowsPreferencesListener::install`, with `data` the `ListenerData` box
/// registered with it; that box is freed only by the listener's `Drop`, so the
/// procedure reads it and never frees it.
unsafe extern "system" fn preferences_subclass(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
    id: usize,
    data: usize,
) -> isize {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass},
        WindowsAndMessaging::{WM_NCDESTROY, WM_SETTINGCHANGE, WM_THEMECHANGED},
    };
    // SAFETY: registered data is owned by a UI-thread guard and freed only by
    // its Drop, after the subclass was removed or the window destroyed; it is
    // read only before forwarding to winit, which could dispose of that guard.
    let data = unsafe { &*(data as *const ListenerData) };
    if matches!(msg, WM_SETTINGCHANGE | WM_THEMECHANGED) {
        // Own the Arc before calling user code: it may dispose this very guard.
        let callback = data.wake.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback()));
    } else if msg == WM_NCDESTROY {
        data.destroyed.store(true, Ordering::Release);
        // SAFETY: removing the subclass from inside its own procedure is the
        // documented way to detach on destruction; the window is going away.
        unsafe {
            RemoveWindowSubclass(hwnd, Some(preferences_subclass), id);
        }
    }
    // SAFETY: forward the original message unchanged through the subclass chain.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
impl WindowsPreferencesListener {
    /// Subclasses the window to listen for preference changes; None if installing fails.
    pub fn install(hwnd: isize, wake: Wake) -> Option<Self> {
        use windows_sys::Win32::{
            System::Threading::GetCurrentThreadId,
            UI::{Shell::SetWindowSubclass, WindowsAndMessaging::GetWindowThreadProcessId},
        };
        let handle = hwnd as windows_sys::Win32::Foundation::HWND;
        if hwnd == 0 {
            return None;
        }
        // SAFETY: GetWindowThreadProcessId only reads the handle (the OS validates it and
        // returns 0 for an invalid HWND); a null process-id out-pointer is allowed.
        let owner = unsafe { GetWindowThreadProcessId(handle, std::ptr::null_mut()) };
        // SAFETY: GetCurrentThreadId has no preconditions.
        let current = unsafe { GetCurrentThreadId() };
        // Subclassing must happen on the window's own thread.
        if owner != current {
            return None;
        }
        let data = Box::into_raw(Box::new(ListenerData {
            wake,
            destroyed: std::sync::atomic::AtomicBool::new(false),
        })) as usize;
        // SAFETY: stable Box allocation and unique callback/id pair until guard removal.
        if unsafe { SetWindowSubclass(handle, Some(preferences_subclass), data, data) } == 0 {
            // SAFETY: registration failed; OS has no reference to this Box.
            drop(unsafe { Box::from_raw(data as *mut ListenerData) });
            return None;
        }
        Some(Self {
            hwnd,
            data,
            _ui_thread: std::marker::PhantomData,
        })
    }
}
impl Drop for WindowsPreferencesListener {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering;
        use windows_sys::Win32::UI::Shell::RemoveWindowSubclass;
        let hwnd = self.hwnd as windows_sys::Win32::Foundation::HWND;
        // SAFETY: `data` stays valid until this Drop frees it.
        let destroyed = unsafe { &*(self.data as *const ListenerData) }
            .destroyed
            .load(Ordering::Acquire);
        // SAFETY: !Send guard enforces removal on the installing UI thread. A
        // destroyed window already detached the subclass in WM_NCDESTROY, so
        // its (possibly recycled) handle is never used again. If removal fails
        // and a callback remains registered, retain data rather than creating
        // a dangling reference.
        let removed = destroyed
            || unsafe { RemoveWindowSubclass(hwnd, Some(preferences_subclass), self.data) } != 0;
        if removed {
            // SAFETY: the subclass is gone, so nothing else references `data`.
            drop(unsafe { Box::from_raw(self.data as *mut ListenerData) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    #[test]
    fn settings_listener_is_owned_removed_and_does_not_replace_other_listeners(
    ) -> Result<(), &'static str> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SendMessageW, HWND_MESSAGE, WM_SETTINGCHANGE,
            WM_THEMECHANGED,
        };
        const CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];
        // SAFETY: predefined STATIC class and private message-only test window;
        // no visible window, foreign messages or OS setting writes.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                CLASS.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("message-only window unavailable");
        }
        struct Window(windows_sys::Win32::Foundation::HWND);
        impl Drop for Window {
            fn drop(&mut self) {
                // SAFETY: `self.0` is the message-only window created above and not
                // yet destroyed; this guard is its only owner, so it is destroyed once.
                unsafe {
                    DestroyWindow(self.0);
                }
            }
        }
        let _window = Window(hwnd);
        let count = Arc::new(AtomicUsize::new(0));
        let a = count.clone();
        let b = count.clone();
        let first = WindowsPreferencesListener::install(
            hwnd as isize,
            Arc::new(move || {
                a.fetch_add(1, Ordering::Relaxed);
            }),
        )
        .ok_or("first listener")?;
        let second = WindowsPreferencesListener::install(
            hwnd as isize,
            Arc::new(move || {
                b.fetch_add(1, Ordering::Relaxed);
            }),
        )
        .ok_or("second listener")?;
        // SAFETY: synchronous messages only to the test's own window/thread.
        unsafe {
            SendMessageW(hwnd, WM_SETTINGCHANGE, 0, 0);
        }
        assert_eq!(count.load(Ordering::Relaxed), 2);
        drop(first);
        // SAFETY: `hwnd` is the test's live message-only window (destroyed only by the
        // `_window` guard at scope end) and the message is dispatched synchronously here.
        unsafe {
            SendMessageW(hwnd, WM_THEMECHANGED, 0, 0);
        }
        assert_eq!(count.load(Ordering::Relaxed), 3);
        drop(second);
        // SAFETY: `hwnd` is still the test's live message-only window (see the previous
        // block); the message is dispatched synchronously on this same thread.
        unsafe {
            SendMessageW(hwnd, WM_SETTINGCHANGE, 0, 0);
        }
        assert_eq!(count.load(Ordering::Relaxed), 3);
        assert!(WindowsPreferencesListener::install(0, Arc::new(|| {})).is_none());
        Ok(())
    }
    #[test]
    fn listener_can_remove_itself_during_its_callback() -> Result<(), &'static str> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SendMessageW, HWND_MESSAGE, WM_SETTINGCHANGE,
        };
        iron_thread_store::thread_store! {static OWNED:std::cell::RefCell<Option<WindowsPreferencesListener>>=const{std::cell::RefCell::new(None)};}
        const CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];
        // SAFETY: private predefined message-only window; only same-thread messages.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                CLASS.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("message-only window");
        }
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let listener = WindowsPreferencesListener::install(
            hwnd as isize,
            Arc::new(move || {
                OWNED.with(|guard| drop(guard.borrow_mut().take()));
                // The guard owned the only other reference to this closure. It must
                // stay alive through this instruction and return to DefSubclassProc.
                c.fetch_add(1, Ordering::Relaxed);
            }),
        );
        OWNED.with(|guard| *guard.borrow_mut() = listener);
        // SAFETY: `hwnd` was created above and is destroyed only by the DestroyWindow
        // call at the end of this block; all messages are synchronous on this thread.
        unsafe {
            SendMessageW(hwnd, WM_SETTINGCHANGE, 0, 0);
            SendMessageW(hwnd, WM_SETTINGCHANGE, 0, 0);
            DestroyWindow(hwnd);
        }
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert_eq!(Arc::strong_count(&count), 1);
        Ok(())
    }

    #[test]
    fn read_only_windows_preferences_are_stable_and_in_range() {
        // Two reads without a settings change agree, and derived values keep
        // their documented ranges (unknown stays `None`, never a false value).
        assert_eq!(ui_preferences(), ui_preferences());
        if let Some(scale) = text_scale_factor() {
            assert!((1.0..=4.0).contains(&scale), "scale {scale}");
        }
        assert_eq!(accent_color(), accent_color());
        assert_eq!(apps_use_dark_theme(), apps_use_dark_theme());
    }

    #[test]
    fn destroying_the_window_frees_the_callback_without_touching_the_handle(
    ) -> Result<(), &'static str> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_MESSAGE,
        };
        const CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];
        // SAFETY: predefined STATIC class and private message-only test window.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                CLASS.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("message-only window unavailable");
        }
        let probe = Arc::new(AtomicUsize::new(0));
        let held = probe.clone();
        let listener = WindowsPreferencesListener::install(
            hwnd as isize,
            Arc::new(move || {
                held.fetch_add(1, Ordering::Relaxed);
            }),
        )
        .ok_or("listener")?;
        assert_eq!(Arc::strong_count(&probe), 2);
        // SAFETY: destroys the test's own window on its own thread.
        unsafe {
            DestroyWindow(hwnd);
        }
        // WM_NCDESTROY marked the registration destroyed; Drop frees the data
        // without calling RemoveWindowSubclass/IsWindow on the dead handle.
        drop(listener);
        assert_eq!(Arc::strong_count(&probe), 1, "callback must be released");
        Ok(())
    }
}
