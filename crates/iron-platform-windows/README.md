# iron-platform-windows

**Depends on:** `iron-thread-store` (per-thread values), `iron-platform` (the contracts it implements) and `iron-engine-runtime` (the conductor creates its threads).

Windows implementation of the [`iron-platform`](../iron-platform/README.md)
contracts. It is the only workspace crate allowed to contain `unsafe`: the
Win32/DXGI FFI lives here, with a `SAFETY:` comment per call, and the UI crate
keeps `forbid(unsafe_code)`.

`iron_platform_windows::services()` returns a complete `PlatformServices`; it is
picked by `iron_platform_detect::detect()` and the engine should not call it
directly. It covers:

- **Preferences:** light/dark theme, accent color, reduced motion, high contrast, transparency and text scale (registry and `SystemParametersInfo`, read-only); change subscription through a window subclass on the UI thread.
- **Video memory:** `VideoMemoryMonitor` (DXGI `QueryVideoMemoryInfo`, process usage and budget, no reservations).
- **Clipboard:** `CF_UNICODETEXT`, no helper process.
- **Dialogs:** Common Item Dialog (open and save) and `MessageBoxW`.
- **URLs:** `ShellExecuteW`, after `validate_url`.
- **Storage:** files in `%LOCALAPPDATA%\<application>`.
- **Window queries:** global pointer position, root window under a point, mouse capture, pointer metrics; process CPU time.

The results of the window queries are optional: a failure prevents docking,
which preserves the panel. Numeric HWND values are borrowed identities, with no
guarantee of validity after the call returns; queries must run on the UI thread.
Outside Windows the crate is empty (the modules have `cfg(target_os = "windows")`).
