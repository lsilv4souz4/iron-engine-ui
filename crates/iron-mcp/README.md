# iron-mcp

Model Context Protocol server for Iron Engine UI apps, so AI agents can read and drive an app: its own JSON-RPC 2.0, stdio and loopback-only HTTP transports, the accessibility tree as a resource, tools and prompts, all gated by the security profile. `read_metrics`, `diagnose` and `compare_metrics` also let them find and prove performance problems. The facade enables it with the `iron-engine-ui` feature `mcp`.

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (widget and accessibility trees), `iron-components` (component catalog), `iron-host-winit` (live app host, with its `inspector` module for tree snapshots and audits), `iron-platform` (platform contracts), `iron-platform-detect` (current platform services).
