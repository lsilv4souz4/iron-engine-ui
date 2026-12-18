# iron-platform-macos

**Depends on:** `iron-thread-store` (per-thread values), `iron-platform` (the contracts it implements) and `iron-platform-unix` (process CPU time, on macOS).

macOS implementation of the [`iron-platform`](../iron-platform/README.md) contracts.
AppKit and Foundation through `objc2` (the same crates used by
`iron-webview-macos`); the `unsafe` code is confined to `src/native/`, with a
`// SAFETY:` comment per block.

| Contract | Description |
|---|---|
| Preferences (`read`) | `NSUserDefaults` (light/dark), `NSColor.controlAccentColor` (accent, sRGB), `NSWorkspace` (reduced motion, contrast, transparency). `text_scale` is `None`: macOS has no global text size |
| Preferences (`subscribe`) | System notifications: theme, accent color and accessibility options, on the main queue. No polling |
| Dialogs | `NSOpenPanel` (files or folders, one or many), `NSSavePanel`, `NSAlert` with labels in the user's language, "reveal in Finder" through `NSWorkspace`. They run on the main thread; from a worker, the request goes to the main thread and waits |
| Clipboard | `NSPasteboard`: plain text and, with `set_text_and_html`, also `public.html` (`supports_html` = `true`). No RTF |
| Open URL | `NSWorkspace.openURL`, after `validate_url` |
| Storage | The user's `Library/Application Support` |
| Window queries | Global pointer (`NSEvent.mouseLocation`, in physical pixels with origin at the top), window under a point (`windowNumberAtPoint`; windows of other apps come back with a negated number), "capture" = key window with a pressed button, double-click interval. They enable native panel dragging |
| Capture protection and attention | `NSWindow.sharingType = .none` (or `.readOnly` when removed); informational `requestUserAttention` (the icon bounces once in the Dock) |
| Process metrics | CPU time through `getrusage` (user + kernel) |
| GPU memory | Metal: `currentAllocatedSize` over `recommendedMaxWorkingSetSize` of the default device (unified memory: no non-local pool) |

```rust
let services = iron_platform_macos::services();
assert_eq!(services.family, iron_platform::OsFamily::MacOs);
```

Outside macOS the crate compiles and every contract answers `Unsupported`.
Live test (notices and dispatch to the main thread):
`cargo test -p iron-platform-macos -- --ignored`.
