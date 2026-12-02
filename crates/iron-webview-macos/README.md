# iron-webview-macos

**Depends on:** `iron-webview-core` (web view contracts).

WKWebView backend of `iron-webview` on macOS. On other targets it compiles empty
and answers `Unsupported`.

Use it through the `iron-webview` facade, not directly.

- **Embedded**: the WKWebView sits inside a container NSView (clipped at the
  edges), a subview of the content NSView of the winit window. `place`
  converts the `Placement` (physical pixels, origin at the top) to points using
  `backingScaleFactor` and offsets the page inside the container, so scrolling
  the interface clips the page.
- **Own window**: an `NSWindow` with the WKWebView as content; closing it emits
  `Closed`.
- Everything runs on the main thread; the delegates arrive through the winit
  loop. When idle, it does no work.
- JS-to-Rust bridge with the same contract as WebView2
  (`window.chrome.webview.postMessage` / `message` event), with the
  `WKScriptMessageHandler` in an isolated `WKContentWorld`.

No new runtime dependency: WebKit ships with macOS. The `unsafe` code is
confined to `src/wk/`. Live test (window and network):
`cargo test -p iron-webview-macos -- --ignored`.
