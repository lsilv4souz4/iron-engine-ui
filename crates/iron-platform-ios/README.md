# iron-platform-ios

**Depends on:** `iron-platform` (the contracts it implements), `iron-engine-runtime` (the thread that reads the motion sensor) and `iron-platform-unix` (process CPU time, on iOS).

iOS and iPadOS implementation of the [`iron-platform`](../iron-platform/README.md) contracts.
Everything goes through UIKit in the Objective-C runtime (`objc2`, through `msg_send!`), with no
Swift code in the app. The `unsafe` code is confined to `src/native/`, which compiles only on iOS.

| Contract | Description |
|---|---|
| Preferences (`read`) | `UITraitCollection` of the main window (or of the screen): light/dark (`userInterfaceStyle`), high contrast (`accessibilityContrast`) and text scale (`preferredContentSizeCategory`, body size over 17 pt). `UIAccessibilityIsReduceMotionEnabled` and `UIAccessibilityIsReduceTransparencyEnabled`. `accent` is `None`: iOS has no user accent color |
| Preferences (`subscribe`) | Wake-up only, as on Android: `notify_system_changed()` calls the registered `wake` callbacks and whoever was woken re-reads preferences and insets. The host calls it on gaining focus and on a size or scale change. No polling |
| Safe areas (`safe_area`) | `UIView.safeAreaInsets` of the winit view, multiplied by `contentScaleFactor` (pixels). Covers the status bar, Dynamic Island, notch and home indicator. Off the main thread, error `Failed` |
| Clipboard | `UIPasteboard.generalPasteboard`, plain text only (`supports_html` = `false`) |
| Open URL | `UIApplication.openURL:options:completionHandler:` on the main thread, after `validate_url` |
| Storage | `$HOME/Library/Application Support/<application>/<key>` inside the app container (`DataDirStorage`) |
| Process metrics | CPU time through `getrusage` |
| Dialogs | `Unsupported`: the document picker and the photo picker are left to the app bridge |
| Motion sensor | `CMMotionManager`, about 15 readings per second, only while something watches |
| GPU memory | `Unsupported` |
| Menu bar | `Unsupported` |
| Window queries | Global pointer, window under a point and capture answer `None`; pointer metrics are `Unsupported` |

```rust
let services = iron_platform_ios::services();
assert_eq!(services.family, iron_platform::OsFamily::Ios);
```

Outside iOS the crate compiles and every contract answers `Unsupported` (CPU
time, `None`).

## Host integration

- `iron-platform-detect` picks this crate on `target_os = "ios"`.
- The host registers the winit `UIView` as the main window
  (`iron_platform::set_main_window`).
- Call `iron_platform_ios::notify_system_changed()` on gaining focus and on a
  size or scale change; then re-read `services.window.safe_area(..)` and convert
  with `SafeAreaInsets::to_logical(scale)`.
