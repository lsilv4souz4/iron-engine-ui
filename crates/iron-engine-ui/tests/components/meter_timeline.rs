//! Meter group (`Md3MeterGroup`) and timeline (`Md3Timeline`).
//! Proportional segments, values clamped to the range, `Meter` role with
//! value and bounds in the accessibility tree, default colors with contrast
//! ≥ 3:1 (neighbors and track), alternation of timeline sides (header
//! and content), list semantics and rest (zero idle frames) in the density
//! and text scale matrix.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::{TextDrawCommand, Widget};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3MeterGroup, Md3Timeline, Meter, MeterColor, MeterLabelPosition, MeterOrientation,
    TimelineAlign, TimelineEvent, TimelineOrientation,
};
use md3_design::color::{Argb, ContrastLevel};

const GAP: f32 = 2.0;

type R = Result<(), String>;

fn check(cond: bool, msg: impl Into<String>) -> R {
    if cond {
        Ok(())
    } else {
        Err(msg.into())
    }
}

fn rendered(w: &dyn Widget, r: LayoutRect) -> Vec<TextDrawCommand> {
    let theme = ThemeManager::default();
    let mut cmds = Vec::new();
    w.render_text(r, r, &theme, &mut cmds);
    cmds
}

fn group(values: &[f64]) -> Md3MeterGroup {
    Md3MeterGroup::new(
        values
            .iter()
            .enumerate()
            .map(|(i, v)| Meter::new(format!("Meter {i}"), *v))
            .collect(),
    )
}

#[test]
fn segment_widths_are_proportional_to_values() -> R {
    let g = group(&[10.0, 20.0, 30.0]);
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 8.0);
    let geo = g.geometry(rect);
    check(geo.segments.len() == 3, "three segments")?;
    // Each fraction takes `value / 100` of the track (40, 80 and 120 dp); the
    // 2 dp gap comes out only at the inner edges.
    let expected = [40.0 - GAP / 2.0, 80.0 - GAP, 120.0 - GAP / 2.0];
    for (seg, want) in geo.segments.iter().zip(expected) {
        check(
            (seg.width - want).abs() < 0.01,
            format!("width {} expected {want}", seg.width),
        )?;
    }
    // Segments in sequence, no overlap.
    check(
        geo.segments[1].x >= geo.segments[0].x + geo.segments[0].width,
        "1 after 0",
    )?;
    check(
        geo.segments[2].x >= geo.segments[1].x + geo.segments[1].width,
        "2 after 1",
    )?;
    let total: f32 = geo.segments.iter().map(|s| s.width).sum();
    check(total <= rect.width - 2.0 * GAP + 0.01, "fits the track")
}

#[test]
fn values_clamp_to_the_range() -> R {
    let g = Md3MeterGroup::new(vec![Meter::new("High", 250.0), Meter::new("Low", -40.0)])
        .with_range(0.0, 100.0);
    check(g.clamped(250.0) == 100.0, "maximum")?;
    check(g.clamped(-40.0) == 0.0, "minimum")?;
    check(g.value_text(250.0) == g.value_text(100.0), "clamped text")?;
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 8.0);
    let geo = g.geometry(rect);
    // A value above the maximum takes the whole track; a negative one stays empty.
    check(
        (geo.segments[0].width - 300.0 + GAP / 2.0).abs() < 0.01,
        "whole track",
    )?;
    check(geo.segments[1].width == 0.0, "vazio")?;

    let custom = group(&[15.0]).with_range(10.0, 20.0);
    check(custom.clamped(5.0) == 10.0, "own minimum")?;
    check(custom.clamped(15.0) == 15.0, "dentro")
}

#[test]
fn meters_expose_value_min_and_max_in_the_tree() -> R {
    let mut g = Md3MeterGroup::new(vec![
        Meter::new("Memory", 64.0).with_color(MeterColor::Secondary),
        Meter::new("Disk", 30.0),
    ])
    .with_label("Resources")
    .with_range(0.0, 200.0);
    let rect = std_layout(&mut g, 320.0)?;
    let q = A11yQuery::of_widget(&g, rect);
    let groups = q.by_role(AccessibilityRole::Group);
    check(groups.len() == 1, "one group")?;
    check(
        groups[0].label.as_deref() == Some("Resources"),
        "group label",
    )?;

    let meters = q.by_role(AccessibilityRole::Meter);
    check(meters.len() == 2, "two meters")?;
    let first = meters[0];
    check(first.label.as_deref() == Some("Memory"), "label")?;
    check(first.value.as_deref() == Some("64"), "value")?;
    let range = first.range.ok_or("meter range")?;
    check(
        (range.value, range.min, range.max) == (64.0, 0.0, 200.0),
        "faixa",
    )?;
    check(meters[1].value.as_deref() == Some("30"), "second value")
}

#[test]
fn vertical_group_stacks_along_y() -> R {
    let g = group(&[25.0, 25.0]).with_orientation(MeterOrientation::Vertical);
    let rect = LayoutRect::new(0.0, 0.0, 200.0, 160.0);
    let geo = g.geometry(rect);
    check(
        geo.segments[1].y >= geo.segments[0].y + geo.segments[0].height,
        "stacks in y",
    )?;
    check(
        (geo.segments[0].height - (40.0 - GAP / 2.0)).abs() < 0.01,
        "proportional height",
    )
}

#[test]
fn legend_text_shows_label_and_formatted_value() -> R {
    let g = group(&[42.0, 7.0]).with_label_position(MeterLabelPosition::End);
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 40.0);
    let texts: Vec<String> = rendered(&g, rect)
        .iter()
        .map(|c| c.text.as_str().to_owned())
        .collect();
    check(texts.iter().any(|t| t == "Meter 0"), "label")?;
    check(texts.iter().any(|t| t == "42"), "42")?;
    check(texts.iter().any(|t| t == "7"), "7")?;
    let none = group(&[1.0]).with_label_position(MeterLabelPosition::None);
    check(rendered(&none, rect).is_empty(), "no legend")
}

fn contrast(a: Argb, b: Argb) -> f64 {
    let (ya, yb) = (a.to_xyz()[1] / 100.0, b.to_xyz()[1] / 100.0);
    (ya.max(yb) + 0.05) / (ya.min(yb) + 0.05)
}

#[test]
fn default_colors_contrast_3_to_1_with_neighbours_and_track() -> R {
    let g = group(&[10.0, 10.0, 10.0, 10.0, 10.0, 10.0]);
    for dark in [false, true] {
        for seed in [
            Argb::from_rgb(103, 80, 164),
            Argb::from_rgb(0, 120, 60),
            Argb::from_rgb(200, 90, 20),
        ] {
            let theme = ThemeManager::new(seed, dark, ContrastLevel::Standard);
            let track = theme.scheme().surface_container_highest;
            let colors: Vec<Argb> = (0..6).map(|i| g.segment_color(&theme, i)).collect();
            for (i, c) in colors.iter().enumerate() {
                let t = contrast(*c, track);
                check(
                    t >= 3.0,
                    format!("segment {i} x track = {t:.2} (dark={dark})"),
                )?;
            }
            for (i, pair) in colors.windows(2).enumerate() {
                let n = contrast(pair[0], pair[1]);
                check(
                    n >= 3.0,
                    format!("segments {i}/{} = {n:.2} (dark={dark})", i + 1),
                )?;
            }
        }
    }
    Ok(())
}

fn event(i: usize) -> TimelineEvent {
    TimelineEvent::new(format!("Event {i}")).with_time(format!("0{i}:00"))
}

fn title_x(cmds: &[TextDrawCommand], title: &str) -> Result<f32, String> {
    cmds.iter()
        .find(|c| c.text.as_str() == title)
        .map(|c| c.x)
        .ok_or_else(|| format!("text {title} not painted"))
}

#[test]
fn alternate_alignment_places_items_on_both_sides() -> R {
    let mut t = Md3Timeline::new((0..4).map(event).collect()).with_align(TimelineAlign::Alternate);
    let rect = std_layout(&mut t, 320.0)?;
    let spine = rect.x + rect.width / 2.0;
    let cmds = rendered(&t, rect);
    for i in 0..4 {
        let x = title_x(&cmds, &format!("Event {i}"))?;
        if i % 2 == 0 {
            check(
                x < spine,
                format!("event {i} should be to the left of the axis"),
            )?;
        } else {
            check(
                x > spine,
                format!("event {i} should be to the right of the axis"),
            )?;
        }
    }
    Ok(())
}

#[test]
fn left_and_right_alignment_keep_items_on_one_side() -> R {
    for (align, left) in [(TimelineAlign::Left, true), (TimelineAlign::Right, false)] {
        let mut t = Md3Timeline::new((0..3).map(event).collect()).with_align(align);
        let rect = std_layout(&mut t, 320.0)?;
        let spine = if left {
            rect.x + rect.width - 16.0
        } else {
            rect.x + 16.0
        };
        let cmds = rendered(&t, rect);
        for i in 0..3 {
            let x = title_x(&cmds, &format!("Event {i}"))?;
            check((x < spine) == left, format!("event {i} with {align:?}"))?;
        }
    }
    Ok(())
}

/// Content block of each event, placed by a full frame.
fn content_rects(align: TimelineAlign, width: f32) -> Result<Vec<LayoutRect>, String> {
    let blocks: Vec<Md3Timeline> = (0..3).map(|_| Md3Timeline::new(vec![])).collect();
    let ids: Vec<_> = blocks.iter().map(|b| b.id).collect();
    let events = blocks
        .into_iter()
        .enumerate()
        .map(|(i, b)| event(i).with_content(b))
        .collect();
    let mut root: Box<dyn Widget> = Box::new(Md3Timeline::new(events).with_align(align));
    let frame = Frame::draw(&mut root, width, 800.0);
    ids.iter()
        .map(|id| {
            frame
                .boxes
                .get(id)
                .copied()
                .ok_or("content without box".into())
        })
        .collect()
}

#[test]
fn content_blocks_follow_their_side_of_the_spine() -> R {
    let width = 400.0;
    let spine = width / 2.0;
    let alt = content_rects(TimelineAlign::Alternate, width)?;
    for (i, r) in alt.iter().enumerate() {
        if i % 2 == 0 {
            check(
                r.x + r.width <= spine - 20.0 && r.width > 100.0,
                format!("content {i} on the left: {r:?}"),
            )?;
        } else {
            check(
                r.x >= spine + 20.0 && r.width > 100.0,
                format!("content {i} on the right: {r:?}"),
            )?;
        }
    }
    for r in content_rects(TimelineAlign::Left, width)? {
        check(r.x + r.width <= width - 16.0 - 20.0, format!("Left: {r:?}"))?;
    }
    for r in content_rects(TimelineAlign::Right, width)? {
        check(r.x >= 16.0 + 20.0, format!("Right: {r:?}"))?;
    }
    Ok(())
}

#[test]
fn timeline_is_a_list_of_list_items_with_position() -> R {
    let mut t = Md3Timeline::new((0..3).map(event).collect()).with_label("Schedule");
    let rect = std_layout(&mut t, 320.0)?;
    let q = A11yQuery::of_widget(&t, rect);
    let lists = q.by_role(AccessibilityRole::List);
    check(lists.len() == 1, "one list")?;
    check(lists[0].label.as_deref() == Some("Schedule"), "label")?;
    let items = q.by_role(AccessibilityRole::ListItem);
    check(items.len() == 3, "three items")?;
    for (i, item) in items.iter().enumerate() {
        check(item.pos_in_set == Some(i + 1), "position")?;
        check(item.set_size == Some(3), "tamanho")?;
        check(
            item.label.as_deref() == Some(format!("Event {i}, 0{i}:00").as_str()),
            "item label",
        )?;
    }
    Ok(())
}

#[test]
fn horizontal_timeline_lays_items_left_to_right() -> R {
    let mut t = Md3Timeline::new((0..3).map(event).collect())
        .with_orientation(TimelineOrientation::Horizontal);
    let rect = std_layout(&mut t, 600.0)?;
    let items = q_items(&t, rect);
    check(items[1].x > items[0].x, "1 after 0")?;
    check(items[2].x > items[1].x, "2 after 1")
}

fn q_items(t: &Md3Timeline, rect: LayoutRect) -> Vec<LayoutRect> {
    A11yQuery::of_widget(t, rect)
        .by_role(AccessibilityRole::ListItem)
        .iter()
        .map(|n| n.bounds)
        .collect()
}

#[test]
fn meter_group_and_timeline_are_idle_across_the_matrix() -> R {
    for case in matrix() {
        let mut g = group(&[10.0, 20.0, 5.0]).with_label_position(MeterLabelPosition::Start);
        let r = layout(&mut g, 360.0, case.metrics)?;
        assert_idle(&mut g, r).map_err(|e| format!("group {case:?}: {e}"))?;

        let mut t =
            Md3Timeline::new((0..3).map(event).collect()).with_align(TimelineAlign::Alternate);
        let r = layout(&mut t, 360.0, case.metrics)?;
        assert_idle(&mut t, r).map_err(|e| format!("row {case:?}: {e}"))?;
    }
    Ok(())
}

#[test]
fn timeline_content_block_is_a_child_widget() -> R {
    let t = Md3Timeline::new(vec![
        TimelineEvent::new("With content").with_content(Md3Timeline::new(vec![])),
        event(1),
    ]);
    check(t.children().len() == 1, "one child")
}
