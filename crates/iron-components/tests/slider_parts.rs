//! The slider and the range slider: the colors of every part through the
//! style slots (`Slider`, `SliderTrack`, `SliderTick`) and their state
//! patches, the sizes from the theme's `ComponentMetrics::slider`, the tick
//! and value-label modes, and the accessibility API of the range slider.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::range_slider::Md3RangeSlider;
use iron_components::widgets::slider::{Md3Slider, SliderTicks, SliderValueLabel};
use iron_controls::widget_kit::expressive_support::{
    disabled_container_with, disabled_content_with,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::paint_overlay;
use md3_design::app_style::{StateKind, StatePatch, StyleSlot};
use md3_design::color::Argb;
use md3_design::{ComponentMetrics, DesignConfig, SliderMetrics};
use state_contract::{keeps_the_state_contract, linear, Make, Stage};

/// Colors no slider paints by itself.
const PROBE: Argb = Argb::from_rgb(1, 200, 99);
const PROBE_TICK: Argb = Argb::from_rgb(201, 7, 140);

const M3: SliderMetrics = ComponentMetrics::MATERIAL3.slider;

fn slider() -> Md3Slider {
    Md3Slider::new("Volume", 0.0, 100.0, 40.0)
}

fn stepped() -> Md3Slider {
    slider().with_steps(4)
}

fn range() -> Md3RangeSlider {
    Md3RangeSlider::new("Price", 0.0, 100.0, (20.0, 80.0))
}

fn themed(slot: StyleSlot, kind: StateKind, patch: StatePatch) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, kind, patch);
    theme
}

/// The parts of one painted slider, by shape.
struct Parts {
    tracks: Vec<GpuPrimitiveInstance>,
    ticks: Vec<GpuPrimitiveInstance>,
    handles: Vec<GpuPrimitiveInstance>,
}

fn parts(prims: Vec<GpuPrimitiveInstance>, g: SliderMetrics) -> Parts {
    let is = |p: &GpuPrimitiveInstance, h: f32| (p.bounds[3] - h).abs() < 0.01;
    Parts {
        tracks: prims
            .iter()
            .filter(|p| is(p, g.track_height))
            .copied()
            .collect(),
        ticks: prims.iter().filter(|p| is(p, 4.0)).copied().collect(),
        handles: prims
            .iter()
            .filter(|p| is(p, g.handle_height))
            .copied()
            .collect(),
    }
}

fn center_x(p: &GpuPrimitiveInstance) -> f32 {
    p.bounds[0] + p.bounds[2] * 0.5
}

#[test]
fn the_default_sizes_are_the_material3_ones() {
    assert_eq!(
        (
            M3.track_height,
            M3.handle_width,
            M3.handle_pressed_width,
            M3.handle_height
        ),
        (16.0, 4.0, 2.0, 44.0)
    );
    assert_eq!(slider().geometry(), M3);
}

#[test]
fn the_default_colors_are_the_scheme_roles_of_material3() {
    let theme = ThemeManager::default();
    let s = theme.scheme();

    // Discrete: active track, inactive track, a tick on each side, handle.
    let stage = Stage::new(stepped(), &theme);
    let p = parts(stage.paint_all(&theme), M3);
    assert_eq!(p.tracks.len(), 2);
    assert_eq!(p.tracks[0].bg_color, linear(s.primary), "active track");
    assert_eq!(
        p.tracks[1].bg_color,
        linear(s.secondary_container),
        "inactive track"
    );
    assert_eq!(p.handles.len(), 1);
    assert_eq!(p.handles[0].bg_color, linear(s.primary), "handle");
    assert_eq!(p.handles[0].bounds[2], M3.handle_width);
    let handle_x = center_x(&p.handles[0]);
    assert_eq!(p.ticks.len(), 5, "six stops, one under the handle");
    for tick in &p.ticks {
        let expected = if center_x(tick) < handle_x {
            s.on_primary
        } else {
            s.on_secondary_container
        };
        assert_eq!(tick.bg_color, linear(expected), "{tick:?}");
    }

    // Continuous: one stop indicator at the end, in the active color.
    let stage = Stage::new(slider(), &theme);
    let p = parts(stage.paint_all(&theme), M3);
    assert_eq!(p.ticks.len(), 1);
    assert_eq!(p.ticks[0].bg_color, linear(s.primary));
    assert!(center_x(&p.ticks[0]) > center_x(&p.handles[0]));

    // Range: inactive, active, inactive; both stop indicators.
    let stage = Stage::new(range(), &theme);
    let p = parts(stage.paint_all(&theme), M3);
    let colors: Vec<_> = p.tracks.iter().map(|t| t.bg_color).collect();
    assert_eq!(
        colors,
        [
            linear(s.secondary_container),
            linear(s.primary),
            linear(s.secondary_container)
        ]
    );
    assert_eq!(p.ticks.len(), 2);
    assert!(p.ticks.iter().all(|t| t.bg_color == linear(s.primary)));
    assert_eq!(p.handles.len(), 2);
}

#[test]
fn the_disabled_colors_are_unchanged() {
    let theme = ThemeManager::default();
    let s = theme.scheme();
    let levels = theme.state_layers();
    let content = linear(disabled_content_with(s.on_surface, &levels));
    let container = linear(disabled_container_with(s.on_surface, &levels));
    let stage = Stage::new(stepped().with_disabled(true), &theme);
    let p = parts(stage.paint_all(&theme), M3);
    assert_eq!(p.tracks[0].bg_color, content);
    assert_eq!(p.tracks[1].bg_color, container);
    assert_eq!(p.handles[0].bg_color, content);
    let handle_x = center_x(&p.handles[0]);
    for tick in &p.ticks {
        let expected = if center_x(tick) < handle_x {
            linear(s.inverse_on_surface)
        } else {
            content
        };
        assert_eq!(tick.bg_color, expected);
    }
    let stage = Stage::new(range().with_disabled(true), &theme);
    let p = parts(stage.paint_all(&theme), M3);
    assert_eq!(p.tracks[0].bg_color, container);
    assert_eq!(p.tracks[1].bg_color, content);
}

#[test]
fn the_track_and_tick_slots_keep_the_state_contract() {
    let cases: Vec<(&str, StyleSlot, Make)> = vec![
        (
            "slider track",
            StyleSlot::SliderTrack,
            Box::new(|| Box::new(slider())),
        ),
        (
            "slider ticks",
            StyleSlot::SliderTick,
            Box::new(|| Box::new(stepped())),
        ),
        (
            "slider stop indicator",
            StyleSlot::SliderTick,
            Box::new(|| Box::new(slider())),
        ),
        (
            "range slider track",
            StyleSlot::SliderTrack,
            Box::new(|| Box::new(range())),
        ),
        (
            "range slider ticks",
            StyleSlot::SliderTick,
            Box::new(|| Box::new(range().with_steps(4))),
        ),
    ];
    for (name, slot, make) in &cases {
        keeps_the_state_contract(name, *slot, make.as_ref());
    }
}

#[test]
fn a_track_state_recolors_the_inactive_track_only() {
    let theme = themed(
        StyleSlot::SliderTrack,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let s = theme.scheme();
    let mut stage = Stage::new(stepped(), &theme);
    let rest = parts(stage.paint_all(&theme), M3);
    assert_eq!(rest.tracks[1].bg_color, linear(s.secondary_container));
    stage.hover();
    stage.settle();
    let p = parts(stage.paint_all(&theme), M3);
    assert_eq!(p.tracks[0].bg_color, linear(s.primary), "active track");
    assert_eq!(p.tracks[1].bg_color, linear(PROBE), "inactive track");
    assert_eq!(p.handles[0].bg_color, linear(s.primary), "handle");
    // The ticks over the inactive track read over the new fill.
    let handle_x = center_x(&p.handles[0]);
    let over_inactive: Vec<_> = p.ticks.iter().filter(|t| center_x(t) > handle_x).collect();
    assert!(!over_inactive.is_empty());
    assert!(over_inactive
        .iter()
        .all(|t| t.bg_color != linear(s.on_secondary_container)));
    stage.leave();
    stage.settle();
    assert_eq!(
        parts(stage.paint_all(&theme), M3).tracks[1].bg_color,
        linear(s.secondary_container)
    );
}

#[test]
fn a_tick_state_recolors_every_tick() {
    let theme = themed(
        StyleSlot::SliderTick,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE_TICK),
    );
    let mut stage = Stage::new(stepped(), &theme);
    stage.hover();
    stage.settle();
    let p = parts(stage.paint_all(&theme), M3);
    assert_eq!(p.ticks.len(), 5);
    assert!(p.ticks.iter().all(|t| t.bg_color == linear(PROBE_TICK)));
    assert!(p.tracks.iter().all(|t| t.bg_color != linear(PROBE_TICK)));
}

#[test]
fn the_range_track_follows_the_dragged_thumb() {
    let theme = themed(
        StyleSlot::SliderTrack,
        StateKind::Dragged,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut stage = Stage::new(range(), &theme);
    let rect = stage.rect;
    let (x, y) = (rect.x + rect.width * 0.25, rect.y + rect.height * 0.5);
    assert!(parts(stage.paint_all(&theme), M3)
        .tracks
        .iter()
        .all(|t| t.bg_color != linear(PROBE)));
    stage.send(DomEvent::pointer_down(x, y, 0));
    stage.settle();
    let p = parts(stage.paint_all(&theme), M3);
    assert_eq!(p.tracks[0].bg_color, linear(PROBE));
    assert_eq!(p.tracks[2].bg_color, linear(PROBE));
    assert_eq!(p.tracks[1].bg_color, linear(theme.scheme().primary));
    stage.send(DomEvent::pointer_up(x, y, 0));
    stage.settle();
    assert!(parts(stage.paint_all(&theme), M3)
        .tracks
        .iter()
        .all(|t| t.bg_color != linear(PROBE)));
}

#[test]
fn a_disabled_state_patch_shows_on_a_disabled_slider() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::SliderTrack,
        StateKind::Disabled,
        StatePatch::NONE.fill_color(PROBE),
    );
    theme.set_slot_state(
        StyleSlot::SliderTick,
        StateKind::Disabled,
        StatePatch::NONE.fill_color(PROBE_TICK),
    );
    let stage = Stage::new(stepped().with_disabled(true), &theme);
    let p = parts(stage.paint_all(&theme), M3);
    assert_eq!(p.tracks[1].bg_color, linear(PROBE));
    assert!(p.ticks.iter().all(|t| t.bg_color == linear(PROBE_TICK)));
    let stage = Stage::new(stepped(), &theme);
    let p = parts(stage.paint_all(&theme), M3);
    assert_ne!(p.tracks[1].bg_color, linear(PROBE));
}

#[test]
fn the_sizes_come_from_the_theme() {
    let mut components = ComponentMetrics::MATERIAL3;
    components.slider = SliderMetrics {
        track_height: 10.0,
        handle_width: 6.0,
        handle_pressed_width: 3.0,
        handle_height: 30.0,
        handle_gap: 6.0,
    };
    let g = components.slider;
    let theme = ThemeManager::from_config(DesignConfig::default().with_components(components))
        .expect("theme");

    let mut stage = Stage::new(stepped(), &theme);
    let p = parts(stage.paint_all(&theme), g);
    assert_eq!(p.tracks.len(), 2, "tracks of the themed height");
    assert_eq!(p.handles.len(), 1);
    assert_eq!(p.handles[0].bounds[2], 6.0);
    let rect = stage.rect;
    stage.send(DomEvent::pointer_down(
        rect.x + rect.width * 0.5,
        rect.y + rect.height * 0.5,
        0,
    ));
    let p = parts(stage.paint_all(&theme), g);
    assert_eq!(p.handles[0].bounds[2], 3.0, "pressed width");

    let stage = Stage::new(range(), &theme);
    let p = parts(stage.paint_all(&theme), g);
    assert_eq!(p.tracks.len(), 3);
    assert_eq!(p.handles.len(), 2);
    assert!(p.handles.iter().all(|h| h.bounds[2] == 6.0));
}

fn tick_count(widget: impl Widget + 'static) -> usize {
    let theme = ThemeManager::default();
    let stage = Stage::new(widget, &theme);
    parts(stage.paint_all(&theme), M3).ticks.len()
}

#[test]
fn the_tick_modes() {
    assert_eq!(stepped().ticks(), SliderTicks::Auto);
    assert_eq!(tick_count(stepped()), 5);
    assert_eq!(tick_count(stepped().with_ticks(SliderTicks::Always)), 5);
    assert_eq!(tick_count(stepped().with_ticks(SliderTicks::Hidden)), 0);
    // Continuous: Auto shows the stop indicator of the inactive end only,
    // Always the one under the active track too.
    assert_eq!(tick_count(slider()), 1);
    assert_eq!(tick_count(slider().with_ticks(SliderTicks::Always)), 2);
    assert_eq!(tick_count(slider().with_ticks(SliderTicks::Hidden)), 0);

    let theme = ThemeManager::default();
    let stage = Stage::new(slider().with_ticks(SliderTicks::Always), &theme);
    let p = parts(stage.paint_all(&theme), M3);
    let start = p
        .ticks
        .iter()
        .find(|t| center_x(t) < center_x(&p.handles[0]))
        .expect("the start indicator");
    assert_eq!(start.bg_color, linear(theme.scheme().on_primary));

    assert_eq!(tick_count(range()), 2);
    assert_eq!(tick_count(range().with_ticks(SliderTicks::Hidden)), 0);
    assert_eq!(tick_count(range().with_steps(4)), 4);
    assert_eq!(
        tick_count(range().with_steps(4).with_ticks(SliderTicks::Hidden)),
        0
    );
    assert_eq!(
        Md3RangeSlider::new("Price", 0.0, 100.0, (0.0, 100.0))
            .with_ticks(SliderTicks::Always)
            .ticks(),
        SliderTicks::Always
    );
}

fn labels(stage: &Stage, theme: &ThemeManager) -> usize {
    paint_overlay(&*stage.root, stage.rect, theme).len()
}

#[test]
fn the_value_label_modes_of_the_slider() {
    let theme = ThemeManager::default();
    let middle = |stage: &Stage| {
        (
            stage.rect.x + stage.rect.width * 0.5,
            stage.rect.y + stage.rect.height * 0.5,
        )
    };

    // While dragging (the default).
    let mut stage = Stage::new(slider(), &theme);
    assert_eq!(slider().value_label(), SliderValueLabel::WhileDragging);
    assert_eq!(labels(&stage, &theme), 0);
    let (x, y) = middle(&stage);
    stage.send(DomEvent::pointer_down(x, y, 0));
    assert_eq!(labels(&stage, &theme), 1);
    stage.send(DomEvent::pointer_up(x, y, 0));
    assert_eq!(labels(&stage, &theme), 0);

    // Always.
    let stage = Stage::new(slider().with_value_label(SliderValueLabel::Always), &theme);
    assert_eq!(labels(&stage, &theme), 1);

    // Never, not even while dragging.
    let mut stage = Stage::new(slider().with_value_label(SliderValueLabel::Never), &theme);
    let (x, y) = middle(&stage);
    stage.send(DomEvent::pointer_down(x, y, 0));
    assert_eq!(labels(&stage, &theme), 0);

    // On focus, and while dragging.
    let mut stage = Stage::new(slider().with_value_label(SliderValueLabel::OnFocus), &theme);
    assert_eq!(labels(&stage, &theme), 0);
    stage.send(DomEvent::new(DomEventKind::Focus));
    assert_eq!(labels(&stage, &theme), 1);
    stage.send(DomEvent::new(DomEventKind::Blur));
    assert_eq!(labels(&stage, &theme), 0);
    let (x, y) = middle(&stage);
    stage.send(DomEvent::pointer_down(x, y, 0));
    assert_eq!(labels(&stage, &theme), 1);
}

#[test]
fn the_value_label_modes_of_the_range_slider() {
    let theme = ThemeManager::default();
    let stage = Stage::new(range(), &theme);
    assert_eq!(labels(&stage, &theme), 0);
    let stage = Stage::new(range().with_value_label(SliderValueLabel::Always), &theme);
    assert_eq!(labels(&stage, &theme), 2, "one label per thumb");

    let mut stage = Stage::new(range().with_value_label(SliderValueLabel::OnFocus), &theme);
    stage.send(DomEvent::new(DomEventKind::Focus));
    assert_eq!(labels(&stage, &theme), 1, "the focused thumb");
    stage.send(DomEvent::new(DomEventKind::Blur));
    assert_eq!(labels(&stage, &theme), 0);

    let mut stage = Stage::new(range().with_value_label(SliderValueLabel::Never), &theme);
    let rect = stage.rect;
    stage.send(DomEvent::pointer_down(
        rect.x + rect.width * 0.25,
        rect.y + rect.height * 0.5,
        0,
    ));
    assert!(stage
        .root
        .as_any()
        .downcast_ref::<Md3RangeSlider>()
        .unwrap()
        .is_dragging());
    assert_eq!(labels(&stage, &theme), 0);
}

#[test]
fn the_range_slider_names_describes_and_disables_itself() {
    let theme = ThemeManager::default();
    let mut slider = range().with_accessible_description("Per night");
    assert_eq!(slider.name(), "Price");
    slider.set_name("Budget");
    assert_eq!(slider.name(), "Budget");
    let stage = Stage::new(slider, &theme);
    let group = stage
        .root
        .accessibility_node(stage.rect)
        .expect("the group node");
    assert_eq!(group.label.as_deref(), Some("Budget"));
    assert_eq!(group.description.as_deref(), Some("Per night"));
    let thumbs = stage.root.virtual_accessibility_nodes(stage.rect);
    assert_eq!(thumbs.len(), 2);
    assert!(thumbs
        .iter()
        .all(|n| n.description.as_deref() == Some("Per night")));

    let mut slider = range();
    assert!(!slider.is_disabled());
    slider.set_disabled(true);
    assert!(slider.is_disabled());
    let stage = Stage::new(slider, &theme);
    assert!(stage
        .root
        .virtual_accessibility_nodes(stage.rect)
        .iter()
        .all(|n| n.is_disabled && !n.is_focusable));
}

#[test]
fn the_range_slider_status_reaches_each_thumb() {
    let theme = ThemeManager::default();
    let stage = Stage::new(
        range()
            .with_error(Some("Too wide".to_owned()))
            .with_required(true),
        &theme,
    );
    let slider = stage
        .root
        .as_any()
        .downcast_ref::<Md3RangeSlider>()
        .unwrap();
    assert!(slider.is_invalid() && slider.is_required());
    assert_eq!(slider.error(), Some("Too wide"));
    let thumbs = stage.root.virtual_accessibility_nodes(stage.rect);
    assert_eq!(thumbs.len(), 2);
    for node in &thumbs {
        assert!(node.is_invalid && node.required, "{node:?}");
        assert_eq!(node.description.as_deref(), Some("Too wide"));
    }
}

#[test]
fn an_error_state_patch_shows_on_the_range_thumbs() {
    let theme = themed(
        StyleSlot::Slider,
        StateKind::Error,
        StatePatch::NONE.fill_color(PROBE),
    );
    let stage = Stage::new(range(), &theme);
    assert!(stage
        .paint_all(&theme)
        .iter()
        .all(|p| p.bg_color != linear(PROBE)));
    let stage = Stage::new(range().with_error(Some("Too wide".to_owned())), &theme);
    let p = parts(stage.paint_all(&theme), M3);
    assert!(p.handles.iter().all(|h| h.bg_color == linear(PROBE)));
}

/// `set_ticks` and `set_value_label` change a slider already built and
/// mark it for paint, like the builders; a set to the same value marks
/// nothing.
#[test]
fn the_display_setters_change_and_mark_a_built_slider() {
    use iron_engine_core::core::dirty::Dirty;
    let mut s = stepped();
    let flags = s.dirty_flags().expect("retained").clone();
    let dirty = |mark: Dirty| flags.is_dirty(mark);
    flags.clear(Dirty::ALL);
    s.set_ticks(SliderTicks::Auto);
    s.set_value_label(SliderValueLabel::WhileDragging);
    assert!(!dirty(Dirty::PAINT), "the same value marks nothing");
    s.set_ticks(SliderTicks::Hidden);
    assert_eq!(s.ticks(), SliderTicks::Hidden);
    assert!(dirty(Dirty::PAINT));
    flags.clear(Dirty::ALL);
    s.set_value_label(SliderValueLabel::Always);
    assert_eq!(s.value_label(), SliderValueLabel::Always);
    assert!(dirty(Dirty::PAINT) && dirty(Dirty::TEXT));

    let mut r = range();
    r.set_ticks(SliderTicks::Always);
    r.set_value_label(SliderValueLabel::Always);
    assert_eq!(
        (r.ticks(), r.value_label()),
        (SliderTicks::Always, SliderValueLabel::Always)
    );
}
