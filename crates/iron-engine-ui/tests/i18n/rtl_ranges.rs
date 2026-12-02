//! RTL direction in the range and tab widgets.
//!
//! In RTL the horizontal arrows swap direction (Left advances, Right goes
//! back), the sliders mirror the track (minimum at the right edge) and LTR
//! keeps the old behavior.

use crate::support;
use support::*;

use iron_engine_ui::core::theme::TextDirection;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3RangeSlider;

/// Layout of a widget with the given direction (the host copies the theme's
/// direction into the `CssContext`; here it is passed in directly).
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

#[test]
fn tabs_arrow_keys_are_mirrored_in_rtl() -> Result<(), String> {
    let tabs = |selected: usize| {
        Md3Tabs::new(
            "Abas",
            vec![TabItem::new("A"), TabItem::new("B"), TabItem::new("C")],
            TabsVariant::Primary,
        )
        .with_selected(selected)
    };
    // LTR: Left goes back, Right advances (the old behavior).
    let mut ltr = tabs(1);
    let rect = layout_in(&mut ltr, 480.0, TextDirection::Ltr)?;
    ltr.handle_event(&key(LEFT), rect);
    assert_eq!(ltr.selected(), 0, "LTR: Esquerda volta");
    ltr.handle_event(&key(RIGHT), rect);
    assert_eq!(ltr.selected(), 1, "LTR: Right advances");
    // RTL: Left advances, Right goes back.
    let mut rtl = tabs(1);
    let rect = layout_in(&mut rtl, 480.0, TextDirection::Rtl)?;
    rtl.handle_event(&key(LEFT), rect);
    assert_eq!(rtl.selected(), 2, "RTL: Left advances");
    rtl.handle_event(&key(RIGHT), rect);
    assert_eq!(rtl.selected(), 1, "RTL: Direita volta");
    Ok(())
}

#[test]
fn carousel_left_arrow_goes_to_next_page_in_rtl() -> Result<(), String> {
    let pages = || -> Vec<Box<dyn Widget>> {
        (0..4)
            .map(|i| Box::new(Md3Text::new(format!("Page {i}"))) as Box<dyn Widget>)
            .collect()
    };
    let area = LayoutRect::new(0.0, 0.0, 320.0, 200.0);
    // LTR: Left goes back, Right advances.
    let controller = CarouselController::default();
    let mut ltr = Md3Carousel::new(pages(), controller.clone());
    layout_in(&mut ltr, 320.0, TextDirection::Ltr)?;
    controller.select(1);
    ltr.handle_event(&key(LEFT), area);
    assert_eq!(controller.selected(), 0, "LTR: Esquerda volta");
    ltr.handle_event(&key(RIGHT), area);
    assert_eq!(controller.selected(), 1, "LTR: Right advances");
    // RTL: Left advances, Right goes back.
    let controller = CarouselController::default();
    let mut rtl = Md3Carousel::new(pages(), controller.clone());
    layout_in(&mut rtl, 320.0, TextDirection::Rtl)?;
    controller.select(1);
    rtl.handle_event(&key(LEFT), area);
    assert_eq!(controller.selected(), 2, "RTL: Left advances");
    rtl.handle_event(&key(RIGHT), area);
    assert_eq!(controller.selected(), 1, "RTL: Direita volta");
    Ok(())
}

#[test]
fn slider_arrow_right_decreases_and_track_is_mirrored_in_rtl() -> Result<(), String> {
    // LTR: Right increases; minimum at the left edge, maximum at the right.
    let mut ltr = Md3Slider::new("Volume", 0.0, 100.0, 25.0);
    let rect = layout_in(&mut ltr, 320.0, TextDirection::Ltr)?;
    ltr.handle_event(&key(RIGHT), rect);
    assert_eq!(ltr.value(), 26.0, "LTR: Direita aumenta");
    let (left, right) = ltr.track_span(rect);
    let mut at_max = Md3Slider::new("Volume", 0.0, 100.0, 100.0);
    layout_in(&mut at_max, 320.0, TextDirection::Ltr)?;
    assert!(
        (at_max.handle_x(rect) - right).abs() < 0.01,
        "LTR: maximum at the right"
    );
    let mut at_min = Md3Slider::new("Volume", 0.0, 100.0, 0.0);
    layout_in(&mut at_min, 320.0, TextDirection::Ltr)?;
    assert!(
        (at_min.handle_x(rect) - left).abs() < 0.01,
        "LTR: minimum at the left"
    );

    // RTL: Right decreases; minimum at the right edge, maximum at the left.
    let mut rtl = Md3Slider::new("Volume", 0.0, 100.0, 25.0);
    let rect = layout_in(&mut rtl, 320.0, TextDirection::Rtl)?;
    rtl.handle_event(&key(RIGHT), rect);
    assert_eq!(rtl.value(), 24.0, "RTL: Direita diminui");
    rtl.handle_event(&key(LEFT), rect);
    assert_eq!(rtl.value(), 25.0, "RTL: Esquerda aumenta");
    let (left, right) = rtl.track_span(rect);
    let mut at_max = Md3Slider::new("Volume", 0.0, 100.0, 100.0);
    layout_in(&mut at_max, 320.0, TextDirection::Rtl)?;
    assert!(
        (at_max.handle_x(rect) - left).abs() < 0.01,
        "RTL: maximum at the left"
    );
    let mut at_min = Md3Slider::new("Volume", 0.0, 100.0, 0.0);
    layout_in(&mut at_min, 320.0, TextDirection::Rtl)?;
    assert!(
        (at_min.handle_x(rect) - right).abs() < 0.01,
        "RTL: minimum at the right"
    );
    Ok(())
}

#[test]
fn slider_pointer_maps_right_edge_to_minimum_in_rtl() -> Result<(), String> {
    let y = 20.0;
    let mut rtl = Md3Slider::new("Volume", 0.0, 100.0, 50.0);
    let rect = layout_in(&mut rtl, 320.0, TextDirection::Rtl)?;
    let (_, right) = rtl.track_span(rect);
    rtl.handle_event(&DomEvent::pointer_down(right, y, 0), rect);
    assert!(
        rtl.value() < 1.0,
        "RTL: the right edge gives the minimum, got {}",
        rtl.value()
    );
    rtl.handle_event(&DomEvent::pointer_up(right, y, 0), rect);

    let mut ltr = Md3Slider::new("Volume", 0.0, 100.0, 50.0);
    let rect = layout_in(&mut ltr, 320.0, TextDirection::Ltr)?;
    let (_, right) = ltr.track_span(rect);
    ltr.handle_event(&DomEvent::pointer_down(right, y, 0), rect);
    assert!(
        ltr.value() > 99.0,
        "LTR: the right edge gives the maximum, got {}",
        ltr.value()
    );
    Ok(())
}

#[test]
fn range_slider_arrow_right_decreases_and_thumbs_are_mirrored_in_rtl() -> Result<(), String> {
    // LTR: handle 0 (lower value) at the left; Right increases the active handle.
    let mut ltr = Md3RangeSlider::new("Faixa", 0.0, 100.0, (20.0, 80.0));
    let rect = layout_in(&mut ltr, 320.0, TextDirection::Ltr)?;
    assert!(
        ltr.thumb_center(rect, 0).0 < ltr.thumb_center(rect, 1).0,
        "LTR: handle 0 at the left"
    );
    ltr.handle_event(&key(RIGHT), rect);
    assert_eq!(ltr.values(), (21.0, 80.0), "LTR: Direita aumenta");

    // RTL: handle 0 (lower value) at the right; Right decreases the active handle.
    let mut rtl = Md3RangeSlider::new("Faixa", 0.0, 100.0, (20.0, 80.0));
    let rect = layout_in(&mut rtl, 320.0, TextDirection::Rtl)?;
    assert!(
        rtl.thumb_center(rect, 0).0 > rtl.thumb_center(rect, 1).0,
        "RTL: handle 0 at the right"
    );
    rtl.handle_event(&key(RIGHT), rect);
    assert_eq!(rtl.values(), (19.0, 80.0), "RTL: Direita diminui");
    rtl.handle_event(&key(LEFT), rect);
    assert_eq!(rtl.values(), (20.0, 80.0), "RTL: Esquerda aumenta");
    Ok(())
}

#[test]
fn rating_left_arrow_increases_and_first_star_is_on_the_right_in_rtl() -> Result<(), String> {
    // LTR: Right increases; the first star is at the left.
    let mut ltr = Md3Rating::new("Rating", 0.0);
    let rect = layout_in(&mut ltr, 320.0, TextDirection::Ltr)?;
    ltr.handle_event(&key(RIGHT), rect);
    assert_eq!(ltr.value(), 1.0, "LTR: Direita aumenta");
    let cell = rect.width / 5.0;
    let y = rect.y + rect.height * 0.5;
    click(&mut ltr, rect, rect.x + cell * 0.5, y);
    assert_eq!(ltr.value(), 1.0, "LTR: first star at the left");

    // RTL: Left increases; the first star is at the right.
    let mut rtl = Md3Rating::new("Rating", 0.0);
    let rect = layout_in(&mut rtl, 320.0, TextDirection::Rtl)?;
    rtl.handle_event(&key(LEFT), rect);
    assert_eq!(rtl.value(), 1.0, "RTL: Esquerda aumenta");
    rtl.handle_event(&key(RIGHT), rect);
    assert_eq!(rtl.value(), 0.0, "RTL: Direita diminui");
    let cell = rect.width / 5.0;
    click(&mut rtl, rect, rect.x + rect.width - cell * 0.5, y);
    assert_eq!(rtl.value(), 1.0, "RTL: first star at the right");
    click(&mut rtl, rect, rect.x + cell * 0.5, y);
    assert_eq!(rtl.value(), 5.0, "RTL: last star at the left");
    Ok(())
}

/// The tabs themselves mirror in RTL, not only the arrows.
/// The first tab sits at the right edge, in the fixed row and in the
/// scrollable one; LTR is unchanged.
#[test]
fn tabs_mirror_their_order_in_rtl() -> Result<(), String> {
    let fixed = || {
        Md3Tabs::new(
            "Abas",
            vec![TabItem::new("A"), TabItem::new("B"), TabItem::new("C")],
            TabsVariant::Primary,
        )
    };
    let mut ltr = fixed();
    let rect = layout_in(&mut ltr, 480.0, TextDirection::Ltr)?;
    let rects = ltr.tab_rects(rect);
    assert_eq!(rects[0].x, 0.0, "LTR: first tab at the left");
    assert!(rects[0].x < rects[2].x);

    let mut rtl = fixed();
    let rect = layout_in(&mut rtl, 480.0, TextDirection::Rtl)?;
    let rects = rtl.tab_rects(rect);
    assert!(
        (rects[0].x + rects[0].width - 480.0).abs() < 0.01,
        "RTL: first tab ends at the right edge: {rects:?}"
    );
    assert!(rects[0].x > rects[2].x, "RTL: order runs from the right");
    assert!(
        (rects[2].x).abs() < 0.01,
        "RTL: the last tab starts at the left edge: {rects:?}"
    );

    // Scrollable: more tabs than fit; scroll 0 shows the first ones.
    let scrollable = || {
        Md3Tabs::new(
            "Abas",
            (0..12)
                .map(|i| TabItem::new(format!("Tab number {i}")))
                .collect(),
            TabsVariant::Secondary,
        )
    };
    let mut rtl = scrollable();
    let rect = layout_in(&mut rtl, 320.0, TextDirection::Rtl)?;
    assert!(rtl.is_scrollable(rect.width));
    let rects = rtl.tab_rects(rect);
    assert!(
        (rects[0].x + rects[0].width - 320.0).abs() < 0.01,
        "RTL scrollable: first tab ends at the right edge: {:?}",
        rects[0]
    );
    assert!(rects[1].x < rects[0].x, "the second tab is to the left");
    let mut ltr = scrollable();
    let rect = layout_in(&mut ltr, 320.0, TextDirection::Ltr)?;
    assert_eq!(ltr.tab_rects(rect)[0].x, 0.0, "LTR scrollable unchanged");
    Ok(())
}
