# iron-engine-winit

**This is not the official winit.** It is [winit](https://github.com/rust-windowing/winit)
0.30.13 (Apache-2.0, by the winit contributors) with the changes
[Iron Engine UI](https://github.com/lsilv4souz4/iron-engine-ui) needs from it.
The library is still named `winit`, so the code that uses it does not change.
Use the official crate unless you need these changes:

- **Android:** the mouse wheel and hover are delivered, and
  `ActiveEventLoopExtAndroid::leave_key_to_system` hands an unhandled key
  (Back) to the activity.
- **Title bar:** `WindowAttributes::with_custom_title_bar`: the app draws
  its own title bar. macOS keeps the traffic lights over the content;
  Windows keeps the system shadow and the rounded corners.
- **Popups:** `WindowAttributes::with_os_popup`: a window with no
  decorations and, on Windows, no taskbar button.
- **Web:** modifier changes are delivered before the key event.
- **File drag position:** `WindowEvent::HoveredFileMoved(PhysicalPosition)`
  reports where files dragged from the system are while they hover the
  window (Windows `DragOver`, X11 `XdndPosition`, macOS
  `draggingUpdated`), and a hover ends exactly once.
- **iOS keyboard:** the view stores the `UITextInputTraits` (keyboard type,
  return key, capitalization, correction, spell checking, secure entry,
  content type), so the app can say which keyboard a field expects.
- **Windows frame signals:** `ActiveEventLoop::set_wake_handles`
  ends the next wait of the loop when a kernel handle is signaled (the frame
  latency object of a swapchain), `take_signaled_handle` says which one, and
  `in_modal_loop` tells when the system runs a loop of its own.
- **Windows paint:** a `WM_PAINT` with no region to repaint (every redraw the
  app asks for) is not handed to the default procedure, which would begin and
  end a paint of nothing on each frame.

The changes are in `src/window.rs`,
`src/platform/android.rs`, `src/platform_impl/android/mod.rs`,
`src/platform_impl/web/event_loop/window_target.rs`,
`src/event.rs`, `src/event_loop.rs`, `src/platform_impl/ios/view.rs`,
`src/platform_impl/linux/x11/{dnd,event_processor}.rs`,
`src/platform_impl/macos/window_delegate.rs` and
`src/platform_impl/windows/{drop_handler,event_loop,window,window_state}.rs`.

```toml
[dependencies]
winit = { package = "iron-engine-winit", version = "0.30.16" }
```

The rest of this file is the README of winit 0.30.13.

---

# winit - Cross-platform window creation and management in Rust


## [Documentation](https://docs.rs/winit)

For features _within_ the scope of winit, see [FEATURES.md](FEATURES.md).

For features _outside_ the scope of winit, see [Are we GUI Yet?](https://areweguiyet.com/) and [Are we game yet?](https://arewegameyet.rs/), depending on what kind of project you're looking to do.

## Contact Us

Join us in our [![Matrix](https://img.shields.io/badge/Matrix-%23rust--windowing%3Amatrix.org-blueviolet.svg)](https://matrix.to/#/#rust-windowing:matrix.org) room.

The maintainers have a meeting every friday at UTC 15. The meeting notes can be found [here](https://hackmd.io/@winit-meetings).

## Usage

Winit is a window creation and management library. It can create windows and lets you handle
events (for example: the window being resized, a key being pressed, a mouse movement, etc.)
produced by the window.

Winit is designed to be a low-level brick in a hierarchy of libraries. Consequently, in order to
show something on the window you need to use the platform-specific getters provided by winit, or
another library.

## CONTRIBUTING

For contributing guidelines see [CONTRIBUTING.md](./CONTRIBUTING.md).

## MSRV Policy

This crate's Minimum Supported Rust Version (MSRV) is **1.70**. Changes to
the MSRV will be accompanied by a minor version bump.

As a **tentative** policy, the upper bound of the MSRV is given by the following
formula:

```
min(sid, stable - 3)
```

Where `sid` is the current version of `rustc` provided by [Debian Sid], and
`stable` is the latest stable version of Rust. This bound may be broken in case of a major ecosystem shift or a security vulnerability.

[Debian Sid]: https://packages.debian.org/sid/rustc

The exception is for the Android platform, where a higher Rust version
must be used for certain Android features. In this case, the MSRV will be
capped at the latest stable version of Rust minus three. This inconsistency is
not reflected in Cargo metadata, as it is not powerful enough to expose this
restriction.

All crates in the [`rust-windowing`] organizations have the
same MSRV policy.

[`rust-windowing`]: https://github.com/rust-windowing

### Platform-specific usage

Check out the [`winit::platform`](https://rust-windowing.github.io/winit/winit/platform/index.html) module for platform-specific usage.
