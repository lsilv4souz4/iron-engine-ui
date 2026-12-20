# iron-platform

**Depends on:** no other workspace crate.

Platform contracts of Iron Engine UI. The crate says **what** the engine
needs from the system; each system answers **how** in its own crate. It has
no dependencies (no `wgpu`, `winit`, `accesskit`), contains no
`cfg(target_os)` and no `unsafe`, and compiles for `wasm32-unknown-unknown`. The
`tests/portable_boundary.rs` test guarantees this; CI also builds the crate for
`wasm32`.

## Traits

| Contract | What it exposes | Windows | Mock | macOS/Linux | Web |
|---|---|---|---|---|---|
| `SystemPreferencesProvider` | light/dark, accent color, reduced motion, high contrast, transparency, text scale; `subscribe` for changes | registry and `SystemParametersInfo`; subscription through a window subclass | configurable values, `fire_preferences_changed` | `Unsupported` | `matchMedia` and `getComputedStyle` (accent color `None`) |
| `OsMemoryBudget` + `GpuMemoryMonitor` | process video memory usage and budget (read-only) | DXGI `QueryVideoMemoryInfo` | configurable sample | `supports_gpu_budget() == false`, `Unsupported` | same as macOS/Linux |
| `Clipboard` | exact text (line breaks preserved) | Win32 `CF_UNICODETEXT` | in memory | `Unsupported` | `navigator.clipboard.writeText`; read from a cache of the last copy or of the last `paste` |
| `NativeDialogs` | open, save, message (modal, blocking) | `IFileOpenDialog`/`IFileSaveDialog`, `MessageBoxW` | response queue and request log | `Unsupported` | `Unsupported` |
| `UrlOpener` | open URL, only `http`, `https`, `mailto` (`validate_url`) | `ShellExecuteW` | records | validates, then `Unsupported` | validates and opens with `window.open(..., 'noopener,noreferrer')` |
| `uri` | URL in five parts (RFC 3986), `%` encoding per component, `application/x-www-form-urlencoded` query; pure code | same | same | same | same |
| `StorageProvider` + `KeyValueStorage` | bytes per key and per application, atomic write | `FileStorage` in `%LOCALAPPDATA%` | in memory | `DataDirStorage` in the user data directory (other families: `Unsupported`) | `localStorage`, keys `iron:<app>:<key>` |
| `NativeWindowQueries` | global pointer position, window under a point, mouse capture, pointer metrics, `capabilities()` | Win32 | configurable | empty `capabilities()` | empty `capabilities()` |
| `MotionSensor` | where gravity pulls, in the axes of the screen; on only while something watches. Implemented on Android and iOS | `Unsupported` | `MockPlatform::tilt` | `Unsupported` | `Unsupported` |
| `ProcessMetrics` | `sample()`: CPU time by mode and cycles, resident, private, peak and committed memory, threads, handles, page faults, context switches; `gpu_usage()`: GPU share and memory of the process; `watch_low_memory()`: a call when the system runs out of memory. What a platform does not tell is `None` | all of it (`PDH` for the GPU, loaded on the first reading) | CPU time and the notice | macOS: CPU time and resident memory; Linux and Android: `/proc` | `None` |

All methods return `Result<_, PlatformError>`; `PlatformError::Unsupported`
is the honest answer of the stubs, never a false success. The methods are
blocking by contract and `Send + Sync`: call them from an `iron-engine-runtime`
worker (`conductor::spawn_blocking`) when they may take long.

## Service bundle and detection

`PlatformServices` groups an `Arc<dyn ...>` of each contract and the `OsFamily`.
It is created by `iron_platform_detect::detect()`, the only place in the workspace (outside
`iron-platform-windows`) with `cfg(target_os)`:

```rust,ignore
let services = iron_platform_detect::detect();
let prefs = services.preferences.read();      // Err(Unsupported) on macOS/Linux/Web
services.url.open_url("https://example.com")?; // validates, then opens or refuses
```

For tests use `iron_platform::mock::MockPlatform::services()`, which returns the
bundle and the mock to configure and inspect, without touching the OS.

## GpuProfile

`GpuProfile::classify(&GpuAdapterDescriptor)` is a pure function over plain data
(device type, backend, PCI vendor id, limits, WebGPU compatibility). The host fills the descriptor with `adapter.get_info()`, `limits()` and
`get_downlevel_capabilities()`. Machine name, model or driver are never inspected.

| Class | When | Frames in flight | Logical watermarks (high / low) | OS budget |
|---|---|---|---|---|
| `Discrete` | discrete type; unknown type with NVIDIA or AMD | 2 | 512 / 384 MiB | margin 64 MiB or 10%, recovery 5% |
| `Integrated` | integrated, virtual; unknown type from another vendor | 2 | 256 / 192 MiB | margin 96 MiB or 15%, recovery 8% |
| `Software` | CPU type, Microsoft vendor (WARP) or Mesa | 1 | 128 / 96 MiB | off |
| `Web` | browser backend | 2 | 256 / 192 MiB | off |

`capability_limited` (maximum 2D texture smaller than 8192, maximum buffer smaller than
256 MiB, or no WebGPU compatibility on a non-discrete GPU) halves the watermarks,
with floors of 64 and 48 MiB.

## What is not here

No clock, no text, no window: that is `iron-engine-core`. The browser is served
by `iron-platform-web` (preferences, storage, clipboard and URL; the rest
stays `Unsupported`). There is no native macOS/Linux implementation for some
contracts yet; they use the stubs, with file storage.
