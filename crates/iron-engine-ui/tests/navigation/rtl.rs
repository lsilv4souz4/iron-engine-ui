//! RTL direction in bars, rails and scaffold.

use crate::support;
use support::*;

use iron_engine_ui::core::theme::{TextDirection, ThemeManager};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;

/// Layout of a widget with the given direction.
fn layout_in(
    w: &mut dyn Widget,
    width: f32,
    direction: TextDirection,
) -> Result<LayoutRect, String> {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(width, 800.0).with_direction(direction);
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, width, 800.0)
        .map_err(|e| e.to_string())?;
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or_else(|| "missing layout".to_string())
}

fn dests() -> Vec<NavDestination> {
    vec![
        NavDestination::new("Home", "home"),
        NavDestination::new("Search", "search"),
        NavDestination::new("Profile", "person"),
    ]
}

/// (x, width) of each hit area, rounded for comparison.
fn spans(rects: &[LayoutRect]) -> Vec<(f32, f32)> {
    rects.iter().map(|r| (r.x, r.width)).collect()
}

/// LTR values captured at HEAD (before the RTL change): they must not change.
#[test]
fn bar_ltr_rects_are_unchanged() -> Result<(), String> {
    let cases = [
        (
            360.0,
            NavigationBarStyle::IconTop,
            vec![(0.0, 120.0), (120.0, 120.0), (240.0, 120.0)],
        ),
        (
            360.0,
            NavigationBarStyle::IconStart,
            vec![(21.0, 97.0), (126.0, 104.0), (238.0, 101.0)],
        ),
        (
            480.0,
            NavigationBarStyle::IconTop,
            vec![(0.0, 160.0), (160.0, 160.0), (320.0, 160.0)],
        ),
        (
            480.0,
            NavigationBarStyle::IconStart,
            vec![(81.0, 97.0), (186.0, 104.0), (298.0, 101.0)],
        ),
    ];
    // IconStart measures the text: the captured values hold for the default
    // embedded font (Geist); without it the system faces change the widths.
    let embedded_font = cfg!(feature = "font-geist");
    for (width, style, expected) in cases {
        if style == NavigationBarStyle::IconStart && !embedded_font {
            continue;
        }
        let mut bar = Md3NavigationBar::new("Nav", dests()).with_bar_style(style);
        let rect = layout_in(&mut bar, width, TextDirection::Ltr)?;
        assert_eq!(
            spans(&bar.item_rects(rect)),
            expected,
            "LTR {width} {style:?}"
        );
    }
    Ok(())
}

#[test]
fn bar_item_rects_are_mirrored_in_rtl() -> Result<(), String> {
    // Mirror around the bar axis: the first destination ends up on the right.
    // Each RTL area is the exact reflection of the LTR one: x' = width - x - w.
    for width in [360.0, 480.0] {
        for style in [NavigationBarStyle::IconTop, NavigationBarStyle::IconStart] {
            let mut ltr = Md3NavigationBar::new("Nav", dests()).with_bar_style(style);
            let rect = layout_in(&mut ltr, width, TextDirection::Ltr)?;
            let expected: Vec<(f32, f32)> = spans(&ltr.item_rects(rect))
                .into_iter()
                .map(|(x, w)| (rect.x + rect.width - (x - rect.x) - w, w))
                .collect();
            let mut bar = Md3NavigationBar::new("Nav", dests()).with_bar_style(style);
            let rect = layout_in(&mut bar, width, TextDirection::Rtl)?;
            assert_eq!(
                spans(&bar.item_rects(rect)),
                expected,
                "RTL {width} {style:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn bar_arrow_left_focuses_next_item_in_rtl() -> Result<(), String> {
    // LTR: Right moves forward, Left goes back (wrapping to the end).
    let mut ltr = Md3NavigationBar::new("Nav", dests());
    let rect = layout_in(&mut ltr, 480.0, TextDirection::Ltr)?;
    ltr.handle_event(&key(RIGHT), rect);
    assert_eq!(ltr.focus_index(), 1, "LTR: Right moves forward");
    ltr.handle_event(&key(LEFT), rect);
    assert_eq!(ltr.focus_index(), 0, "LTR: Left goes back");
    // RTL: Left moves to the next, Right goes back.
    let mut rtl = Md3NavigationBar::new("Nav", dests());
    let rect = layout_in(&mut rtl, 480.0, TextDirection::Rtl)?;
    rtl.handle_event(&key(LEFT), rect);
    assert_eq!(rtl.focus_index(), 1, "RTL: Left moves forward");
    rtl.handle_event(&key(RIGHT), rect);
    assert_eq!(rtl.focus_index(), 0, "RTL: Right goes back");
    Ok(())
}

#[test]
fn rail_expanded_label_is_left_of_icon_in_rtl() -> Result<(), String> {
    let theme = ThemeManager::default();
    let label_and_icon =
        |direction: TextDirection| -> Result<(f32, f32, LayoutRect, LayoutRect), String> {
            let mut rail = Md3NavigationRail::new("Nav", dests()).with_expanded(true);
            let rect = layout_in(&mut rail, 360.0, direction)?;
            let mut out = Vec::new();
            rail.render_text(rect, rect, &theme, &mut out);
            let label = out
                .iter()
                .find(|c| c.icon_path.is_none() && c.text.as_str() == "Home")
                .ok_or("label not painted")?;
            let icon = out
                .iter()
                .find(|c| c.icon_path == Some("home"))
                .ok_or("icon not painted")?;
            let item = rail.item_rects(rect)[0];
            Ok((label.x, icon.x, rect, item))
        };
    // LTR: label to the right of the icon, icon on the left edge of the pill.
    let (label_x, icon_x, rect, _) = label_and_icon(TextDirection::Ltr)?;
    assert!(label_x > icon_x, "LTR: label after the icon");
    assert!(icon_x < rect.x + rect.width * 0.5, "LTR: icon on the left");
    // RTL: label to the left of the icon, icon starting from the right edge.
    let (label_x, icon_x, rect, item) = label_and_icon(TextDirection::Rtl)?;
    assert!(
        label_x < icon_x,
        "RTL: label before the icon (x {label_x} < {icon_x})"
    );
    assert!(
        icon_x > rect.x + rect.width * 0.5,
        "RTL: icon starting from the right"
    );
    assert!(
        item.x + item.width <= rect.x + rect.width,
        "RTL: pill inside the rail"
    );
    Ok(())
}

fn scaffold() -> Md3AdaptiveScaffold {
    Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("Home", "home", true),
        NavigationItem::new("Search", "search", false),
        NavigationItem::new("Profile", "person", false),
    ])
}

#[test]
fn scaffold_arrow_keys_are_mirrored_in_rtl() -> Result<(), String> {
    // LTR: Right moves forward, Left goes back (wrapping to the end).
    let mut ltr = scaffold();
    let rect = layout_in(&mut ltr, 400.0, TextDirection::Ltr)?;
    ltr.handle_event(&key(RIGHT), rect);
    assert_eq!(ltr.selected_index(), 1, "LTR: Right moves forward");
    ltr.handle_event(&key(LEFT), rect);
    assert_eq!(ltr.selected_index(), 0, "LTR: Left goes back");
    ltr.handle_event(&key(LEFT), rect);
    assert_eq!(
        ltr.selected_index(),
        2,
        "LTR: Left on the first goes to the last"
    );
    // RTL: Left moves forward, Right goes back.
    let mut rtl = scaffold();
    let rect = layout_in(&mut rtl, 400.0, TextDirection::Rtl)?;
    rtl.handle_event(&key(LEFT), rect);
    assert_eq!(rtl.selected_index(), 1, "RTL: Left moves forward");
    rtl.handle_event(&key(RIGHT), rect);
    assert_eq!(rtl.selected_index(), 0, "RTL: Right goes back");
    rtl.handle_event(&key(RIGHT), rect);
    assert_eq!(
        rtl.selected_index(),
        2,
        "RTL: Right on the first goes to the last"
    );
    Ok(())
}

#[test]
fn rtl_layout_leaves_no_idle_work() -> Result<(), String> {
    // After layout, with no pending animation, tick has no work.
    let mut bar = Md3NavigationBar::new("Nav", dests());
    layout_in(&mut bar, 480.0, TextDirection::Rtl)?;
    assert!(!bar.tick(FRAME), "RTL bar has no idle work");
    let mut rail = Md3NavigationRail::new("Nav", dests()).with_expanded(true);
    layout_in(&mut rail, 360.0, TextDirection::Rtl)?;
    assert!(!rail.tick(FRAME), "RTL rail has no idle work");
    let mut sc = scaffold();
    layout_in(&mut sc, 400.0, TextDirection::Rtl)?;
    assert!(!sc.tick(FRAME), "RTL scaffold has no idle work");
    Ok(())
}

// Drawer

fn drawer_entries() -> Vec<DrawerEntry> {
    let mut e = vec![DrawerEntry::Header("Sections".into())];
    e.extend(Md3NavigationDrawer::destinations_only(dests()));
    e
}

#[test]
fn modal_drawer_panel_anchors_right_in_rtl() -> Result<(), String> {
    let viewport = LayoutRect::new(0.0, 0.0, 400.0, 800.0);
    let mut ltr = Md3NavigationDrawer::modal("Nav", drawer_entries(), DrawerController::new());
    layout_in(&mut ltr, 400.0, TextDirection::Ltr)?;
    let p = ltr.modal_panel_rect(viewport);
    assert_eq!(p.x, 0.0, "LTR: panel on the left edge");
    let mut rtl = Md3NavigationDrawer::modal("Nav", drawer_entries(), DrawerController::new());
    layout_in(&mut rtl, 400.0, TextDirection::Rtl)?;
    let q = rtl.modal_panel_rect(viewport);
    assert_eq!(
        q.x + q.width,
        viewport.width,
        "RTL: panel on the right edge"
    );
    assert_eq!(q.width, p.width, "same width in both directions");
    // Hit areas consistent with the panel anchored on the right.
    for r in rtl.item_rects(q) {
        assert!(
            r.x >= q.x && r.x + r.width <= viewport.width,
            "hit inside the panel"
        );
    }
    assert!(!rtl.tick(FRAME), "RTL drawer has no idle work");
    Ok(())
}

#[test]
fn drawer_entries_are_mirrored_in_rtl() -> Result<(), String> {
    let theme = ThemeManager::default();
    let paint = |direction: TextDirection| -> Result<(f32, f32, f32, LayoutRect), String> {
        let mut d = Md3NavigationDrawer::standard("Nav", drawer_entries());
        let rect = layout_in(&mut d, 360.0, direction)?;
        let mut out = Vec::new();
        d.render_text(rect, rect, &theme, &mut out);
        let label = out
            .iter()
            .find(|c| c.icon_path.is_none() && c.text.as_str() == "Home")
            .ok_or("label not painted")?;
        let header = out
            .iter()
            .find(|c| c.text.as_str() == "Sections")
            .ok_or("title not painted")?;
        let icon = out
            .iter()
            .find(|c| c.icon_path == Some("home"))
            .ok_or("icon not painted")?;
        Ok((label.x, icon.x, header.x, rect))
    };
    let (label_x, icon_x, header_x, rect) = paint(TextDirection::Ltr)?;
    assert!(label_x > icon_x, "LTR: label after the icon");
    assert!(
        header_x < rect.x + rect.width * 0.5,
        "LTR: title on the left"
    );
    let (label_x, icon_x, header_x, rect) = paint(TextDirection::Rtl)?;
    assert!(
        label_x < icon_x,
        "RTL: label before the icon ({label_x} < {icon_x})"
    );
    assert!(icon_x > rect.x + rect.width * 0.5, "RTL: icon on the right");
    assert!(
        header_x > rect.x + rect.width * 0.5,
        "RTL: title on the right"
    );
    Ok(())
}
