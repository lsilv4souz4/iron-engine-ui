# iron-ffi

Stable C ABI of Iron Engine UI: an opaque app handle, declarative screens, values, event callbacks, theme and navigation. The header is `include/iron_ffi.h`; every fallible call returns an `IronStatus`, and strings come back through caller-owned buffers.

Build it with the `release` (or `dev`) profile. It refuses to compile with `panic = "abort"` (the `release-min` profile): the entry points rely on `catch_unwind` to turn panics into `IRON_ERR_PANIC`, and with abort a panic would end the host process. Release each handle exactly once and never use it afterwards (a stale pointer is answered with `IRON_ERR_INVALID` on a best-effort basis).

**Depends on:** `iron-thread-store` (per-thread values), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-ui` (the UI facade).
