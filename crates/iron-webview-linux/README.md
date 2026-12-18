# iron-webview-linux

**Depends on:** `iron-thread-store` (per-thread values), `iron-webview-core` (web view contracts), `iron-engine-runtime` (main-thread conductor bridge, on Linux).

WebKitGTK 6.0 (GTK 4) backend of `iron-webview` on Linux. On other targets it
compiles empty and answers `Unsupported`.

Use it through the `iron-webview` facade, not directly.

- **X11**: the page is embedded in the widget's rectangle (an X child window of
  the app window, clipped and offset like the WebView2 host window).
- **Wayland**: the protocol does not allow embedding another client's surface;
  the embedded mode opens the page in its own window, which `place` only
  resizes and `set_visible` shows or hides.
- A dedicated GTK thread (`iron-webkit`) runs the GLib loop; when idle, it does
  no work.
- JS-to-Rust bridge with the same contract as WebView2
  (`window.chrome.webview.postMessage` / `message` event).

Runtime dependency: apps with the `webview` feature of `iron-engine-ui`
require `libwebkitgtk-6.0-4` (WebKitGTK 2.42+) and `libgtk-4-1`.
To build: `libwebkitgtk-6.0-dev` and `libgtk-4-dev`.
