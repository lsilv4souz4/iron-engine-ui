# iron-platform-unix

**Depends on:** `iron-platform` (the contracts it implements) and, on Linux and macOS only, `iron-engine-runtime` (the conductor creates the socket's thread).

What Linux and macOS (and iOS, for `getrusage`) have in common in the contracts of
[`iron-platform`](../iron-platform/README.md), so that no system crate
depends on another system crate.

| Part | Description |
|---|---|
| `UnixSocketInstanceChannel` (single instance) | Unix socket in `$XDG_RUNTIME_DIR` (or `$TMPDIR`), `std` only, no FFI. The primary instance is decided by a `flock` on a `.lock` file next to the socket, held open while the instance lives. Exists only on Linux and macOS |
| `process_cpu_time` | CPU time (user + kernel) through `getrusage`, Darwin ABI. Only on macOS and iOS; it is the only `unsafe` in the crate |

`iron-platform-detect` picks this crate (instance channel), as do
`iron-platform-macos` and `iron-platform-ios` (CPU time).
