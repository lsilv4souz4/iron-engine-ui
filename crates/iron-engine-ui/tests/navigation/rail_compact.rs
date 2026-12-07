//! `Md3NavigationRail::with_compact(true)`: icons only, about 56 dp
//! wide; the label becomes a tooltip and accessible name; mirrored in RTL; the
//! indicator and the focus ring stay inside the rail.

use crate::support;
use support::*;

use iron_engine_ui::core::theme::{TextDirection, ThemeManager};
use iron_engine_ui::core::widget::FocusRing;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;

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

fn rail() -> Md3NavigationRail {
    Md3NavigationRail::new(
        "Nav",
        vec![
            NavDestination::new("Home", "home"),
            NavDestination::new("Search", "search"),
            NavDestination::new("Profile", "person"),
        ],
    )
    .with_compact(true)
}

fn inside(inner: LayoutRect, outer: LayoutRect) -> bool {
    inner.x >= outer.x - 0.01
        && inner.y >= outer.y - 0.01
        && inner.x + inner.width <= outer.x + outer.width + 0.01
        && inner.y + inner.height <= outer.y + outer.height + 0.01
}

fn tooltip(
    rail: &Md3NavigationRail,
    rect: LayoutRect,
    viewport: LayoutRect,
) -> Vec<TextDrawCommand> {
    let mut out = Vec::new();
    rail.render_overlay_text(rect, viewport, &ThemeManager::default(), &mut out);
    out
}

#[test]
fn compact_rail_draws_icons_only_at_56_dp_with_labels_as_names() -> Result<(), String> {
    let theme = ThemeManager::default();
    let mut w = rail();
    let rect = layout_in(&mut w, 800.0, TextDirection::Ltr)?;
    assert!((rect.width - 56.0).abs() < 0.5, "width {}", rect.width);
    let mut text = Vec::new();
    w.render_text(rect, rect, &theme, &mut text);
    assert_eq!(text.iter().filter(|c| c.icon_path.is_some()).count(), 3);
    assert!(
        !text
            .iter()
            .any(|c| c.icon_path.is_none() && !c.text.is_empty()),
        "no labels painted"
    );
    let names: Vec<_> = w
        .virtual_accessibility_nodes(rect)
        .into_iter()
        .filter_map(|n| n.label)
        .collect();
    assert_eq!(names, ["Home", "Search", "Profile"]);
    for item in w.item_rects(rect) {
        assert!(item.height >= 48.0 && item.width >= 48.0, "target {item:?}");
        assert!(inside(item, rect));
    }
    // Indicator of the selected item painted inside the rail.
    let (prims, _) = paint_with(&w, rect, &theme);
    let fill = theme.scheme().secondary_container.to_linear_f32_rgba();
    let indicator = prims
        .iter()
        .find(|p| p.bg_color == fill)
        .ok_or("indicator not painted")?;
    let b = indicator.bounds;
    assert!(inside(LayoutRect::new(b[0], b[1], b[2], b[3]), rect));
    // Focus ring inside the rail, with room for the 2 dp border.
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    match w.focus_ring(rect, &theme) {
        FocusRing::Shape { rect: ring, .. } => {
            assert!(ring.x >= rect.x + 2.0 && ring.x + ring.width <= rect.x + rect.width - 2.0)
        }
        FocusRing::Own => return Err("no ring".into()),
    }
    assert!(!w.tick(FRAME), "idle at rest");
    Ok(())
}

#[test]
fn compact_rail_shows_the_label_as_tooltip_on_hover_and_focus_mirrored_in_rtl() -> Result<(), String>
{
    // LTR: the tooltip sits to the right of the rail, centered on the item.
    let mut w = rail();
    let rect = layout_in(&mut w, 800.0, TextDirection::Ltr)?;
    let viewport = LayoutRect::new(0.0, 0.0, 800.0, 800.0);
    assert!(tooltip(&w, rect, viewport).is_empty(), "no tooltip at rest");
    let item = w.item_rects(rect)[1];
    w.handle_event(
        &DomEvent::pointer_move(item.x + item.width * 0.5, item.y + item.height * 0.5),
        rect,
    );
    let tip = tooltip(&w, rect, viewport);
    let label = tip
        .iter()
        .find(|c| c.text == "Search")
        .ok_or("no tooltip")?;
    assert!(label.x >= rect.x + rect.width, "LTR: after the rail");
    w.handle_event(&DomEvent::new(DomEventKind::PointerLeave), rect);
    assert!(tooltip(&w, rect, viewport).is_empty());
    // Keyboard: the focused destination shows the tooltip.
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    w.handle_event(&key(DOWN), rect);
    let tip = tooltip(&w, rect, viewport);
    assert!(tip.iter().any(|c| c.text == "Search"), "focus tooltip");
    assert!(!w.tick(FRAME), "tooltip without idle work");

    // RTL: rail on the right edge, tooltip to its left.
    let mut w = rail();
    let laid = layout_in(&mut w, 800.0, TextDirection::Rtl)?;
    let rect = LayoutRect::new(744.0, 0.0, laid.width, laid.height);
    let item = w.item_rects(rect)[0];
    w.handle_event(
        &DomEvent::pointer_move(item.x + item.width * 0.5, item.y + item.height * 0.5),
        rect,
    );
    let tip = tooltip(&w, rect, viewport);
    let label = tip
        .iter()
        .find(|c| c.text == "Home")
        .ok_or("no RTL tooltip")?;
    assert!(
        label.x < rect.x,
        "RTL: before the rail ({} < {})",
        label.x,
        rect.x
    );
    Ok(())
}

#[test]
fn compact_rail_still_expands_with_labels_from_the_menu_button() -> Result<(), String> {
    let mut w = rail().with_menu_button(true).with_expanded(true);
    let rect = layout_in(&mut w, 800.0, TextDirection::Ltr)?;
    assert!(rect.width > 200.0, "expanded uses the full width");
    let mut text = Vec::new();
    w.render_text(rect, rect, &ThemeManager::default(), &mut text);
    assert!(
        text.iter().any(|c| c.text == "Home"),
        "label beside the icon"
    );
    assert!(tooltip(&w, rect, rect).is_empty());
    Ok(())
}
