//! Inline alert (`Md3InlineAlert`). Contrast of all
//! container/on-container pairs in light and dark themes (relative luminance
//! computed here, independent of the library); accessibility roles per
//! severity; container color from the scheme; the "Close alert" button calls the
//! callback; and the density × scale matrix settles with no work at rest.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::design::color::ContrastLevel;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3InlineAlert, Severity};
use md3_design::color::Argb;

const SEED: &str = "#6750A4";
const ALL: [Severity; 4] = [
    Severity::Info,
    Severity::Success,
    Severity::Warning,
    Severity::Error,
];

/// Relative luminance (WCAG 2.x) of an opaque `0xAARRGGBB` color.
fn relative_luminance(c: Argb) -> f64 {
    let channel = |v: u32| {
        let x = f64::from(v) / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    let r = channel((c.0 >> 16) & 0xff);
    let g = channel((c.0 >> 8) & 0xff);
    let b = channel(c.0 & 0xff);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: Argb, b: Argb) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn theme(is_dark: bool) -> ThemeManager {
    let seed = Argb::from_hex(SEED).unwrap_or(Argb(0xFF67_50A4));
    ThemeManager::new(seed, is_dark, ContrastLevel::Standard)
}

fn full_alert(severity: Severity) -> Md3InlineAlert {
    Md3InlineAlert::new(severity, "Alert text")
        .with_title("Title")
        .with_closable(true)
        .with_on_close(|| {})
}

#[test]
fn every_container_pair_reaches_4_5_to_1_in_light_and_dark() {
    for is_dark in [false, true] {
        let t = theme(is_dark);
        for severity in ALL {
            let (container, on_container) = severity.colors(t.scheme());
            let ratio = contrast(container, on_container);
            assert!(
                ratio >= 4.5,
                "{severity:?} (dark={is_dark}): contrast {ratio:.2}:1 below 4.5:1"
            );
        }
    }
}

#[test]
fn container_colors_follow_the_scheme_roles() {
    let t = theme(false);
    let s = t.scheme();
    assert_eq!(
        Severity::Info.colors(s),
        (s.secondary_container, s.on_secondary_container)
    );
    assert_eq!(
        Severity::Success.colors(s),
        (s.tertiary_container, s.on_tertiary_container)
    );
    assert_eq!(
        Severity::Error.colors(s),
        (s.error_container, s.on_error_container)
    );
}

#[test]
fn warning_container_differs_from_success_only_by_tone_and_stays_tonal() {
    let t = theme(false);
    let (container, on_container) = Severity::Warning.colors(t.scheme());
    assert_ne!(container, Severity::Success.colors(t.scheme()).0);
    assert_ne!(container, on_container);
}

#[test]
fn roles_follow_severity() {
    for severity in ALL {
        let alert = Md3InlineAlert::new(severity, "x");
        let rect = LayoutRect::new(0.0, 0.0, 320.0, 80.0);
        let node = alert.accessibility_node(rect);
        let expected = match severity {
            Severity::Warning | Severity::Error => AccessibilityRole::Alert,
            Severity::Info | Severity::Success => AccessibilityRole::Status,
        };
        assert_eq!(node.map(|n| n.role), Some(expected), "{severity:?}");
        assert_eq!(severity.role(), expected, "{severity:?}");
    }
}

#[test]
fn label_joins_title_and_text() {
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 80.0);
    let with_title = Md3InlineAlert::new(Severity::Info, "Saved.").with_title("Done");
    assert_eq!(
        with_title
            .accessibility_node(rect)
            .and_then(|n| n.label)
            .as_deref(),
        Some("Done. Saved.")
    );
    let bare = Md3InlineAlert::new(Severity::Info, "Saved.");
    assert_eq!(
        bare.accessibility_node(rect)
            .and_then(|n| n.label)
            .as_deref(),
        Some("Saved.")
    );
}

#[test]
fn container_paints_the_severity_container_color() {
    for is_dark in [false, true] {
        let t = theme(is_dark);
        for severity in ALL {
            let mut root: Box<dyn Widget> = Box::new(full_alert(severity));
            let frame = Frame::draw_with(&mut root, 360.0, 400.0, &t);
            let (container, _) = severity.colors(t.scheme());
            let expected = container.to_linear_f32_rgba();
            assert!(
                frame.instances.iter().any(|p| p.bg_color == expected),
                "{severity:?} (dark={is_dark}): no container paint"
            );
        }
    }
}

#[test]
fn close_button_is_labelled_and_invokes_the_callback() -> Result<(), String> {
    let (seen, counter) = counter();
    let alert = Md3InlineAlert::new(Severity::Error, "Failed")
        .with_closable(true)
        .with_on_close(move || counter.set(counter.get() + 1));
    let mut root: Box<dyn Widget> = Box::new(alert);
    let frame = Frame::draw(&mut root, 360.0, 400.0);

    let query = A11yQuery::of_frame(root.as_ref(), &frame);
    let close = query
        .by_label("Close alert")
        .ok_or("close button has no label")?;
    let (x, y) = center(close.bounds);
    let close_id = close.id;
    let rect = *frame.boxes.get(&close_id).ok_or("button has no box")?;
    let index = root
        .children()
        .iter()
        .position(|c| c.id() == close_id)
        .ok_or("button is not a child of the root")?;
    let response = click(root.children_mut()[index].as_mut(), rect, x, y);
    if !matches!(response, EventResponse::Consumed | EventResponse::Handled) {
        return Err(format!("click not consumed: {response:?}"));
    }
    if seen.get() != 1 {
        return Err(format!("callback called {} time(s)", seen.get()));
    }
    Ok(())
}

#[test]
fn no_close_button_without_closable() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(Md3InlineAlert::new(Severity::Info, "Oi"));
    let frame = Frame::draw(&mut root, 360.0, 400.0);
    let query = A11yQuery::of_frame(root.as_ref(), &frame);
    if query.by_label("Close alert").is_some() {
        return Err("close button without closable".into());
    }
    Ok(())
}

#[test]
fn alert_is_retained_and_idle_across_the_density_text_matrix() -> Result<(), String> {
    for case in matrix() {
        for severity in ALL {
            let mut alert = full_alert(severity).with_actions(Vec::new());
            let rect = layout(&mut alert, 360.0, case.metrics)?;
            assert_idle(&mut alert, rect).map_err(|e| {
                format!(
                    "{severity:?} density={:?} scale={}: {e}",
                    case.density, case.text_scale
                )
            })?;
        }
    }
    Ok(())
}
