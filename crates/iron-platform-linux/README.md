# iron-platform-linux

**Depends on:** `iron-platform` (the contracts it implements) and `iron-engine-runtime` (the conductor creates its threads).

Linux implementation of the [`iron-platform`](../iron-platform/README.md) contracts,
with no FFI and no `unsafe`. The XDG portal is spoken directly over the session bus
with [`zbus`](https://crates.io/crates/zbus) (blocking API, no tokio); the rest
uses command-line tools common on distributions, always with separate
arguments (never a shell command).

| Contract | Status | How |
|---|---|---|
| Preferences (`read`) | Implemented: light/dark, accent color, high contrast, reduced motion, `text_scale`. `transparency` is `None` | `org.freedesktop.portal.Settings.ReadAll` (namespaces `org.freedesktop.appearance`, `org.gnome.desktop.interface`, `org.gnome.desktop.a11y.interface`); what the portal does not return comes from GNOME `gsettings` |
| Preferences (`subscribe`) | Implemented. Without a portal: `Unsupported` | `SettingChanged` signal of the same portal, filtered by the keys above (plus `gtk-theme`). One thread per subscription, parked on the socket: no polling or timer. Dropping the subscription closes its connection and the thread ends |
| Clipboard (text) | Implemented. Without a tool: `Unsupported` | `wl-copy`/`wl-paste` (Wayland), `xclip` or `xsel` (X11/XWayland) |
| Clipboard (HTML) | Not written; `supports_html()` is `false` and `set_text_and_html` writes only the text | The tools offer one content type at a time: `xclip -t text/html` announces only `text/html` (pasting as text fails) and `wl-copy --type text/html` delivers the markup in place of `text/plain` |
| Open URL | Implemented, after `validate_url` | `xdg-open` |
| Storage | `$XDG_DATA_HOME` (or `~/.local/share`) | n/a |
| File dialogs (open, save, folders, multiple items) | Implemented. Without a portal and without a tool: `Unsupported` | `org.freedesktop.portal.FileChooser` (`OpenFile`/`SaveFile` with glob filters, `multiple`, `directory`, initial folder and name), waiting for the `Request.Response` signal. Without a portal (or a portal without `directory`, version < 3): `kdialog` on KDE, otherwise `zenity` |
| Message | Implemented. Without a tool: `Unsupported` | `kdialog` or `zenity` (the portal has no message box); texts as `--option=value`, `zenity` with `--no-markup` |
| Show in folder | Implemented | `gdbus` on `org.freedesktop.FileManager1.ShowItems` (URI with `%XX`); fallback: `xdg-open` on the folder |
| Process CPU time | Implemented | `utime + stime` from `/proc/self/stat`, with `CLK_TCK` read once from `getconf CLK_TCK` (without it: `None`) |
| GPU memory, window queries | `Unsupported` | n/a |

The portal chooser does not yet receive the owner window (`parent_window` is empty):
the dialog opens modal to the application, not attached to the window.

```rust
let services = iron_platform_linux::services();
assert_eq!(services.family, iron_platform::OsFamily::Linux);
```

Only the D-Bus part is under `cfg(target_os = "linux")` (and `zbus` is a
dependency only on Linux). Outside Linux the portal counts as absent: each call
falls back, answers `Unsupported` or fails. `iron-platform-detect` picks this
crate on Linux.

The `tests/portal_fake.rs` test takes the name `org.freedesktop.portal.Desktop`
on the session bus (when it is free) and answers like the portal, covering
read, subscription, cancellation and the chooser through the real D-Bus path.
