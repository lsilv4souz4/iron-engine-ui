# iron-platform-detect

**Depends on:** `iron-platform` (platform contracts), `iron-platform-windows` (Windows services, on Windows), `iron-platform-macos` (macOS services, on macOS), `iron-platform-linux` (Linux services, on Linux), `iron-platform-unix` (single-instance socket, on Linux and macOS), `iron-platform-android` (Android services, on Android), `iron-platform-ios` (iOS services, on iOS), `iron-platform-web` (browser services, on wasm32).

`detect()` picks the implementation of the
[`iron-platform`](../iron-platform/README.md) contracts for the build target. It
is the only place in the workspace, besides `iron-platform-windows`, with
`cfg(target_os)`; the `tests/single_cfg_point.rs` test scans `crates/*/src`,
manifests and examples and fails if another file gains one.

```rust
let services = iron_platform_detect::detect();
println!("{:?}", services.family);
```

Windows uses `iron-platform-windows`; macOS uses `iron-platform-macos`; `wasm32` uses
`iron-platform-web`; Linux uses `iron-platform-linux`; other systems use `iron_platform::stubs`
(`Unsupported` answers, with file storage in the user data directory). `shared()` returns a single
per-process bundle for code that does not receive injection.

## Counting allocations

`alloc::CountingAllocator` is a global allocator that counts, for tests and tuning builds. It is off unless the program declares it; `alloc::stats()` then gives allocations, bytes, live and peak, and the MCP server reports them:

```rust
#[global_allocator]
static ALLOCATOR: iron_platform_detect::alloc::CountingAllocator =
    iron_platform_detect::alloc::CountingAllocator;
```
