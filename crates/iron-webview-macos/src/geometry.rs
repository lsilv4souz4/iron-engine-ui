//! Pure conversions for the AppKit backend: [`Placement`] (physical pixels,
//! top-left origin) to view frames in points, and the storage-profile id.

use iron_webview_core::{NavigationDecision, PhysicalRect};

/// A view frame in points, in the coordinate system of its superview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

/// `backingScaleFactor` guarded against zero or garbage.
fn usable(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Frame of the clipping container inside the parent view. `clip` is in
/// physical pixels from the parent's top-left corner; `parent_height` is the
/// parent's height in points. A non-flipped parent has its origin at the
/// bottom, so Y is inverted (winit's view is flipped, but this does not rely
/// on it).
pub(crate) fn container_frame(
    clip: PhysicalRect,
    scale: f64,
    parent_height: f64,
    parent_flipped: bool,
) -> Frame {
    let scale = usable(scale);
    let width = f64::from(clip.width.max(0)) / scale;
    let height = f64::from(clip.height.max(0)) / scale;
    let top = f64::from(clip.y) / scale;
    Frame {
        x: f64::from(clip.x) / scale,
        y: if parent_flipped {
            top
        } else {
            parent_height - top - height
        },
        width,
        height,
    }
}

/// Frame of the page inside the (flipped) container: `page` is relative to
/// the clip origin and goes negative when the widget is scrolled out.
pub(crate) fn page_frame(page: PhysicalRect, scale: f64) -> Frame {
    let scale = usable(scale);
    Frame {
        x: f64::from(page.x) / scale,
        y: f64::from(page.y) / scale,
        width: f64::from(page.width.max(0)) / scale,
        height: f64::from(page.height.max(0)) / scale,
    }
}

/// Stable, non-zero UUID bytes for a storage profile name (version 8,
/// RFC 9562 variant), so a named profile always reopens the same
/// `WKWebsiteDataStore`. Two FNV-1a 64-bit hashes with different seeds.
pub(crate) fn profile_uuid(profile: &str) -> [u8; 16] {
    let hash = |seed: u64| {
        let mut h = seed;
        for byte in b"iron-webview:".iter().chain(profile.as_bytes()) {
            h ^= u64::from(*byte);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    };
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&hash(0xcbf2_9ce4_8422_2325).to_be_bytes());
    out[8..].copy_from_slice(&hash(0x8422_2325_cbf2_9ce4).to_be_bytes());
    out[6] = (out[6] & 0x0f) | 0x80;
    out[8] = (out[8] & 0x3f) | 0x80;
    out
}

/// [`profile_uuid`] in the canonical `8-4-4-4-12` text form (for
/// `NSUUID::initWithUUIDString`).
pub(crate) fn profile_uuid_string(profile: &str) -> String {
    let mut text = String::with_capacity(36);
    for (i, byte) in profile_uuid(profile).iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.push_str(&format!("{byte:02X}"));
    }
    text
}

/// What a navigation action targets, from `WKNavigationAction.targetFrame`
/// (`nil` for a new window) and `WKFrameInfo.isMainFrame`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameTarget {
    MainFrame,
    SubFrame,
    /// `targetFrame` is `nil`: `createWebViewWithConfiguration` decides.
    NewWindow,
}

/// Classifies the `isMainFrame` of the target frame (`None` = no frame).
pub(crate) fn frame_target(main_frame: Option<bool>) -> FrameTarget {
    match main_frame {
        Some(true) => FrameTarget::MainFrame,
        Some(false) => FrameTarget::SubFrame,
        None => FrameTarget::NewWindow,
    }
}

/// Verdict for a navigation action. The main frame and every sub-frame go
/// through the same policy function (`decide`), like the Linux backend; only
/// a new window is left to the pop-up handler, and a sub-frame `about:srcdoc`
/// inherits its parent's origin (also like Linux).
pub(crate) fn frame_verdict(
    target: FrameTarget,
    url: &str,
    decide: impl FnOnce(&str) -> NavigationDecision,
) -> NavigationDecision {
    match target {
        FrameTarget::NewWindow => NavigationDecision::Allow,
        FrameTarget::SubFrame if url == "about:srcdoc" => NavigationDecision::Allow,
        FrameTarget::MainFrame | FrameTarget::SubFrame => decide(url),
    }
}

/// The suggested file name reduced to a plain name: no folders, no control
/// characters or `:`, not starting with a dot, never empty.
pub(crate) fn suggested_file_name(suggested: &str) -> String {
    let name: String = suggested
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control() && *c != ':')
        .collect();
    let name = name.trim().trim_start_matches('.').to_owned();
    if name.is_empty() {
        "download".to_owned()
    } else {
        name
    }
}

/// `dir/name`, or `dir/name (2).ext`, `name (3).ext`... if it exists. Never
/// overwrites.
fn unique_in(
    dir: &std::path::Path,
    name: &str,
    exists: impl Fn(&std::path::Path) -> bool,
) -> std::path::PathBuf {
    let first = dir.join(name);
    if !exists(&first) {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|candidate| !exists(candidate))
        .unwrap_or(first)
}

/// Destination of a download from the path the user picked in the save panel.
/// WebKit requires a file that does not exist yet, so a pick that already
/// exists (the user confirmed the panel's replace prompt) becomes
/// `name (2).ext` beside it: nothing is overwritten or deleted. A pick with no
/// file name or no folder is refused (`None`).
pub(crate) fn chosen_destination(
    chosen: &std::path::Path,
    exists: impl Fn(&std::path::Path) -> bool,
) -> Option<std::path::PathBuf> {
    let dir = chosen.parent().filter(|d| !d.as_os_str().is_empty())?;
    let name = chosen.file_name()?.to_str()?;
    Some(unique_in(dir, name, exists))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_webview_core::WebViewPolicy;

    #[test]
    fn profile_uuid_text_has_the_canonical_shape() {
        let text = profile_uuid_string("default");
        let groups: Vec<usize> = text.split('-').map(str::len).collect();
        assert_eq!(groups, [8, 4, 4, 4, 12]);
        assert!(text.chars().all(|c| c == '-' || c.is_ascii_hexdigit()));
        assert_eq!(text.chars().nth(14), Some('8'), "version nibble");
    }

    fn rect(x: i32, y: i32, width: i32, height: i32) -> PhysicalRect {
        PhysicalRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn container_in_a_flipped_parent_keeps_the_top_left_origin() {
        let at_1x = container_frame(rect(10, 20, 300, 200), 1.0, 600.0, true);
        assert_eq!(
            at_1x,
            Frame {
                x: 10.0,
                y: 20.0,
                width: 300.0,
                height: 200.0
            }
        );
        let at_2x = container_frame(rect(10, 20, 300, 200), 2.0, 600.0, true);
        assert_eq!(
            at_2x,
            Frame {
                x: 5.0,
                y: 10.0,
                width: 150.0,
                height: 100.0
            }
        );
    }

    #[test]
    fn container_in_a_bottom_left_parent_inverts_y() {
        // 600 pt tall parent, widget 20 px from the top and 200 px tall.
        let at_1x = container_frame(rect(10, 20, 300, 200), 1.0, 600.0, false);
        assert_eq!(at_1x.y, 600.0 - 20.0 - 200.0);
        // At 2x: 10 pt from the top, 100 pt tall, in a 600 pt parent.
        let at_2x = container_frame(rect(10, 20, 300, 200), 2.0, 600.0, false);
        assert_eq!(at_2x.y, 600.0 - 10.0 - 100.0);
        assert_eq!((at_2x.x, at_2x.width, at_2x.height), (5.0, 150.0, 100.0));
    }

    #[test]
    fn page_offset_goes_negative_when_scrolled_and_bad_scale_falls_back() {
        let page = page_frame(rect(0, -80, 640, 480), 2.0);
        assert_eq!((page.y, page.width, page.height), (-40.0, 320.0, 240.0));
        let page = page_frame(rect(4, 6, 10, -5), 0.0);
        assert_eq!(
            (page.x, page.y, page.width, page.height),
            (4.0, 6.0, 10.0, 0.0)
        );
        let frame = container_frame(rect(0, 0, 10, 10), f64::NAN, 10.0, true);
        assert_eq!(frame.width, 10.0);
    }

    #[test]
    fn profile_uuid_is_stable_distinct_and_non_zero() {
        let a = profile_uuid("default");
        assert_eq!(a, profile_uuid("default"));
        assert_ne!(a, profile_uuid("other"));
        assert_ne!(a, [0u8; 16]);
        assert_eq!(a[6] >> 4, 8, "version 8");
        assert_eq!(a[8] >> 6, 0b10, "RFC 9562 variant");
    }

    #[test]
    fn suggested_names_lose_folders_and_dots() {
        assert_eq!(suggested_file_name("../../etc/passwd"), "passwd");
        assert_eq!(suggested_file_name("C:\\x\\a:b.txt"), "ab.txt");
        assert_eq!(suggested_file_name(".hidden"), "hidden");
        assert_eq!(suggested_file_name("  "), "download");
        assert_eq!(suggested_file_name("a\u{7}b.pdf"), "ab.pdf");
    }

    #[test]
    fn a_chosen_destination_never_overwrites() {
        use std::path::{Path, PathBuf};
        let none = |_: &Path| false;
        assert_eq!(
            chosen_destination(Path::new("/d/a.pdf"), none),
            Some(PathBuf::from("/d/a.pdf"))
        );
        let taken = |p: &Path| p == Path::new("/d/a.pdf") || p == Path::new("/d/a (2).pdf");
        assert_eq!(
            chosen_destination(Path::new("/d/a.pdf"), taken),
            Some(PathBuf::from("/d/a (3).pdf"))
        );
        let taken = |p: &Path| p == Path::new("/d/README");
        assert_eq!(
            chosen_destination(Path::new("/d/README"), taken),
            Some(PathBuf::from("/d/README (2)"))
        );
        assert_eq!(chosen_destination(Path::new("/"), none), None);
        assert_eq!(chosen_destination(Path::new("a.pdf"), none), None);
    }

    fn policy() -> WebViewPolicy {
        WebViewPolicy::allow_only(["https://good.example"])
    }

    #[test]
    fn a_sub_frame_outside_the_list_is_blocked_like_the_main_frame() {
        let policy = policy();
        let decide = |url: &str| policy.decide_navigation(url);
        for url in [
            "https://evil.example/x",
            "http://good.example/",
            "file:///etc/passwd",
        ] {
            let main = frame_verdict(frame_target(Some(true)), url, decide);
            let sub = frame_verdict(frame_target(Some(false)), url, decide);
            assert_ne!(main, NavigationDecision::Allow, "{url}");
            assert_eq!(main, sub, "{url}");
        }
        let ok = frame_verdict(frame_target(Some(false)), "https://good.example/a", decide);
        assert_eq!(ok, NavigationDecision::Allow);
    }

    #[test]
    fn srcdoc_sub_frames_and_new_windows_are_left_to_their_own_rule() {
        let policy = policy();
        let decide = |url: &str| policy.decide_navigation(url);
        assert_eq!(
            frame_verdict(FrameTarget::SubFrame, "about:srcdoc", decide),
            NavigationDecision::Allow
        );
        assert_ne!(
            frame_verdict(FrameTarget::MainFrame, "about:srcdoc", decide),
            NavigationDecision::Allow
        );
        assert_eq!(
            frame_verdict(frame_target(None), "https://evil.example/", decide),
            NavigationDecision::Allow
        );
    }
}
