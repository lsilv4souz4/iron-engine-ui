//! The "Fling and spring" page. Drag the disc and release it with speed:
//! the `DecaySolver` of the design module (`design::motion`) says, at the
//! moment the finger lets go, where the disc will stop (the marker appears
//! before it stops). The spring shows the predicted
//! `SpringSolver::settling_duration` against the measured time.
//!
//! It only uses the public API (`iron_engine_ui` and
//! `iron_engine_ui::design::motion`). At rest nothing ticks: `tick` returns
//! `false` as soon as the motion ends.

use std::cell::Cell;

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::section;
use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_ui::core::dirty::{Dirty, Retained};
use iron_engine_ui::core::graph::Signal;
use iron_engine_ui::core::prop::Watch;
use iron_engine_ui::core::widget::{Widget, WidgetId};
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::{CssContext, CssValue};
use iron_engine_ui::design::motion::{DecaySolver, SpringPreset, SpringSolver};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::GpuPrimitiveInstance;
use iron_engine_ui::time::Instant;

/// Disc diameter, in dp.
const PUCK: f32 = 48.0;
/// Inner margin of the track, in dp.
const PAD: f32 = 16.0;
/// Speed below which the fling stops (dp/s).
const STOP_SPEED: f32 = 1.0;
/// Fling speed from the keyboard (arrow keys), in dp/s.
const KEY_SPEED: f32 = 900.0;

/// Spring presets of the page: label and value.
pub const SPRINGS: [(&str, SpringPreset); 6] = [
    ("Fast Spatial", SpringPreset::FastSpatial),
    ("Default Spatial", SpringPreset::DefaultSpatial),
    ("Slow Spatial", SpringPreset::SlowSpatial),
    ("Fast Effects", SpringPreset::FastEffects),
    ("Default Effects", SpringPreset::DefaultEffects),
    ("Slow Effects", SpringPreset::SlowEffects),
];

/// Formats seconds/dp with a decimal comma in Portuguese, a point otherwise.
fn br(value: f32, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    if is_pt() {
        text.replace('.', ",")
    } else {
        text
    }
}

/// Drag in progress: where the finger grabbed the disc and the estimated velocity.
#[derive(Debug, Clone, Copy)]
struct Drag {
    grab: f32,
    last_x: f32,
    last_time: Instant,
    velocity: f32,
}

/// Current motion of the disc.
#[derive(Debug, Clone, Copy)]
enum Motion {
    Rest,
    Fling(DecaySolver),
    Spring {
        solver: SpringSolver,
        predicted: f32,
        elapsed: f32,
    },
}

/// Request made from outside the track (by the page buttons).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SurfaceRequest {
    /// Fling with this velocity (dp/s).
    Fling(f32),
    /// Spring with this preset to the other end.
    Spring(SpringPreset),
}

/// A track with a disc that obeys the fling (drag and release) or the spring.
///
/// It follows the retained contract. Every change marks paint (events,
/// `fling`, `launch_spring`, the motion in `tick`), and the button requests
/// arrive through a signal that marks the tick. Requests used to sit in a
/// `Cell` that a `StateObserver` read on every layout, so the page never
/// rested.
#[derive(Debug)]
pub struct PhysicsSurface {
    id: WidgetId,
    style: FlexDivStyle,
    /// Position of the disc center from the start of the travel, in dp.
    x: f32,
    /// Length of the travel (track width minus margins and disc).
    travel: Cell<f32>,
    drag: Option<Drag>,
    motion: Motion,
    /// Where the fling will stop (already limited to the track), shown from the release.
    predicted_stop: Option<f32>,
    /// Velocity of the last release (dp/s).
    release_velocity: f32,
    /// Text of the last result (predicted vs actual).
    last: String,
    focused: bool,
    reduced_motion: bool,
    /// Button requests and the watch that marks the tick when one arrives.
    requests: Option<(Signal<Option<SurfaceRequest>>, Watch)>,
    retained: Retained,
}

impl Default for PhysicsSurface {
    fn default() -> Self {
        Self::new()
    }
}

impl PhysicsSurface {
    /// A track 128 dp high that takes the available width.
    pub fn new() -> Self {
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(128.0));
        style.flex_shrink = 0.0;
        Self {
            id: WidgetId::next(),
            style,
            x: 0.0,
            travel: Cell::new(0.0),
            drag: None,
            motion: Motion::Rest,
            predicted_stop: None,
            release_velocity: 0.0,
            last: String::new(),
            focused: false,
            reduced_motion: false,
            requests: None,
            retained: Retained::new(),
        }
    }

    /// Applies in `tick` the requests written to `requests` (the signal goes
    /// back to `None` after each applied request).
    pub fn with_requests(mut self, requests: Signal<Option<SurfaceRequest>>) -> Self {
        let watch = Watch::new(move || {
            let _ = requests.get();
        })
        .marking(self.retained.handle(), Dirty::TICK);
        self.requests = Some((requests, watch));
        self
    }

    /// What the paint and the shown state read.
    fn paint_key(&self) -> (u32, bool, bool, Option<u32>, bool) {
        (
            self.x.to_bits(),
            self.focused,
            self.drag.is_some(),
            self.predicted_stop.map(f32::to_bits),
            self.is_moving(),
        )
    }

    /// Applies a pending request; `true` if there was one.
    fn apply_request(&mut self) -> bool {
        let Some((signal, watch)) = &self.requests else {
            return false;
        };
        if !watch.take() {
            return false;
        }
        let signal = *signal;
        let Some(request) = signal.get_untracked() else {
            return false;
        };
        signal.set(None);
        match request {
            SurfaceRequest::Fling(velocity) => self.fling(velocity),
            SurfaceRequest::Spring(preset) => self.launch_spring(preset),
        }
        true
    }

    /// Current position of the disc (dp from the start of the travel).
    #[cfg(test)]
    pub fn position(&self) -> f32 {
        self.x
    }

    /// Where the current fling will stop, if there is one.
    #[cfg(test)]
    pub fn predicted_stop(&self) -> Option<f32> {
        self.predicted_stop
    }

    /// Whether a motion (fling or spring) is in progress.
    pub fn is_moving(&self) -> bool {
        !matches!(self.motion, Motion::Rest)
    }

    fn travel_of(r: LayoutRect) -> f32 {
        (r.width - 2.0 * PAD - PUCK).max(0.0)
    }

    /// Releases the disc at `x` with `velocity` (dp/s): computes the stop
    /// point at once and starts the fling (or jumps straight to it with
    /// reduced motion).
    pub fn fling(&mut self, velocity: f32) {
        self.retained.mark(Dirty::PAINT);
        let travel = self.travel.get();
        let decay = DecaySolver::new(self.x, velocity).with_velocity_threshold(STOP_SPEED);
        let stop = decay.target().clamp(0.0, travel);
        self.release_velocity = decay.velocity;
        self.predicted_stop = Some(stop);
        if self.reduced_motion || decay.duration() == 0.0 {
            self.x = stop;
            self.finish_fling();
        } else {
            self.motion = Motion::Fling(decay);
        }
    }

    /// Takes the disc to the other end with the `preset` spring, keeping the
    /// `settling_duration` prediction to compare with the measured time.
    pub fn launch_spring(&mut self, preset: SpringPreset) {
        self.retained.mark(Dirty::PAINT);
        let travel = self.travel.get();
        let target = if self.x > travel * 0.5 { 0.0 } else { travel };
        let mut solver = SpringSolver::new(self.x, preset).with_rest_threshold(0.1);
        if let Motion::Spring { solver: old, .. } = self.motion {
            solver.velocity = old.velocity;
        }
        solver.set_target(target);
        let predicted = solver.settling_duration();
        self.predicted_stop = None;
        if self.reduced_motion {
            self.x = target;
            self.motion = Motion::Rest;
            self.last = if is_pt() {
                format!(
                    "Mola: assentaria em {} s (movimento reduzido)",
                    br(predicted, 3)
                )
            } else {
                format!(
                    "Spring: would settle in {} s (reduced motion)",
                    br(predicted, 3)
                )
            };
        } else {
            self.motion = Motion::Spring {
                solver,
                predicted,
                elapsed: 0.0,
            };
        }
    }

    fn finish_fling(&mut self) {
        let predicted = self.predicted_stop.unwrap_or(self.x);
        self.last = if is_pt() {
            format!(
                "Fling a {} dp/s: previsto {} dp, parou em {} dp",
                br(self.release_velocity, 0),
                br(predicted, 1),
                br(self.x, 1)
            )
        } else {
            format!(
                "Fling at {} dp/s: predicted {} dp, stopped at {} dp",
                br(self.release_velocity, 0),
                br(predicted, 1),
                br(self.x, 1)
            )
        };
        self.motion = Motion::Rest;
    }

    /// Status text for the screen reader and the page label.
    pub fn status(&self) -> String {
        match self.motion {
            Motion::Fling(decay) => {
                if is_pt() {
                    format!(
                        "Em fling: {} dp/s, vai parar em {} dp em {} s",
                        br(decay.velocity, 0),
                        br(self.predicted_stop.unwrap_or(self.x), 1),
                        br(decay.duration(), 2)
                    )
                } else {
                    format!(
                        "Flinging: {} dp/s, will stop at {} dp in {} s",
                        br(decay.velocity, 0),
                        br(self.predicted_stop.unwrap_or(self.x), 1),
                        br(decay.duration(), 2)
                    )
                }
            }
            Motion::Spring {
                predicted, elapsed, ..
            } => {
                if is_pt() {
                    format!(
                        "Mola: assenta em {} s (previsto); {} s até agora",
                        br(predicted, 3),
                        br(elapsed, 2)
                    )
                } else {
                    format!(
                        "Spring: settles in {} s (predicted); {} s so far",
                        br(predicted, 3),
                        br(elapsed, 2)
                    )
                }
            }
            Motion::Rest if self.drag.is_some() => tr("Dragging…").to_owned(),
            Motion::Rest if self.last.is_empty() => {
                tr("Drag the disc and release it with speed.").to_owned()
            }
            Motion::Rest => self.last.clone(),
        }
    }
}

impl Widget for PhysicsSurface {
    iron_engine_ui::retained_leaf!(retained);
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn is_hit_testable(&self) -> bool {
        true
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        if let Some(reduced) = e.reduced_motion {
            self.reduced_motion = reduced;
        }
        if let Some(node) = self.retained.recall(e, c, &self.style, 0) {
            return node;
        }
        let start = e.slot_cursor();
        let node = e
            .create_flex_node(&self.style, c)
            .unwrap_or_else(|_| e.fallback_leaf_node());
        self.retained.record(e, start, node, c, &self.style, 0)
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        if let Some((_, watch)) = &self.requests {
            watch.set_wake(wake);
        }
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.drag.map(|_| self.id)
    }
    fn tick(&mut self, dt: f32) -> bool {
        // A request applied reports a change (the observer projects it).
        if self.apply_request() {
            return true;
        }
        if !dt.is_finite() || dt <= 0.0 {
            return self.is_moving();
        }
        let travel = self.travel.get();
        match &mut self.motion {
            Motion::Rest => false,
            Motion::Fling(decay) => {
                let alive = decay.step(dt);
                let x = decay.position;
                self.x = x.clamp(0.0, travel);
                // Hit the edge or stopped: the fling is over.
                if !alive || x != self.x {
                    self.finish_fling();
                }
                true
            }
            Motion::Spring {
                solver,
                predicted,
                elapsed,
            } => {
                *elapsed += dt;
                let alive = solver.step(dt);
                self.x = solver.position;
                if !alive {
                    self.last = if is_pt() {
                        format!(
                            "Mola: previsto {} s, assentou em {} s",
                            br(*predicted, 3),
                            br(*elapsed, 3)
                        )
                    } else {
                        format!(
                            "Spring: predicted {} s, settled in {} s",
                            br(*predicted, 3),
                            br(*elapsed, 3)
                        )
                    };
                    self.motion = Motion::Rest;
                }
                true
            }
        }
    }
    fn handle_event(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
        let before = self.paint_key();
        let response = self.handle(e, r);
        if self.paint_key() != before {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }
    fn render(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.paint(r, c, t, out);
    }
    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Slider, r)
                .with_label(tr("Fling disc"))
                .with_value(self.status())
                .with_focusable(true)
                .with_focused(self.focused),
        )
    }
}

impl PhysicsSurface {
    fn handle(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
        let travel = Self::travel_of(r);
        self.travel.set(travel);
        self.x = self.x.clamp(0.0, travel);
        let left = r.x + PAD + PUCK * 0.5;
        match e.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Handled
            }
            DomEventKind::PointerDown { x, y, button: 0 } if r.contains_point(x, y) => {
                // Grabbing the disc (or the track) stops the motion.
                let center = left + self.x;
                let grab = if (x - center).abs() <= PUCK * 0.5 {
                    x - center
                } else {
                    self.x = (x - left).clamp(0.0, travel);
                    0.0
                };
                self.motion = Motion::Rest;
                self.predicted_stop = None;
                self.drag = Some(Drag {
                    grab,
                    last_x: x,
                    last_time: Instant::now(),
                    velocity: 0.0,
                });
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { x, .. } => {
                let Some(drag) = &mut self.drag else {
                    return EventResponse::Ignored;
                };
                let now = Instant::now();
                let dt = now.saturating_duration_since(drag.last_time).as_secs_f32();
                if dt > 0.0005 {
                    let sample = (x - drag.last_x) / dt;
                    // Moving average: smooths the noise of pointer events.
                    drag.velocity = drag.velocity * 0.4 + sample * 0.6;
                    drag.last_x = x;
                    drag.last_time = now;
                }
                self.x = (x - drag.grab - left).clamp(0.0, travel);
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } => {
                let Some(drag) = self.drag.take() else {
                    return EventResponse::Ignored;
                };
                // Stopped before releasing: no fling.
                let idle = Instant::now()
                    .saturating_duration_since(drag.last_time)
                    .as_secs_f32();
                let velocity = if idle > 0.1 { 0.0 } else { drag.velocity };
                self.fling(velocity.clamp(-8000.0, 8000.0));
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.drag = None;
                EventResponse::Handled
            }
            DomEventKind::KeyDown { key_code: 39, .. } => {
                self.fling(KEY_SPEED);
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { key_code: 37, .. } => {
                self.fling(-KEY_SPEED);
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
    fn paint(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let travel = Self::travel_of(r);
        self.travel.set(travel);
        let clip = c.intersect(r).to_array();
        let s = t.scheme();
        out.push(GpuPrimitiveInstance {
            bounds: r.to_array(),
            clip_bounds: clip,
            bg_color: s.surface_container.to_linear_f32_rgba(),
            corner_radii: [16.0; 4],
            border_color: if self.focused {
                s.primary.to_linear_f32_rgba()
            } else {
                [0.0; 4]
            },
            notch_data: if self.focused {
                [0.0, 0.0, 2.0, 0.0]
            } else {
                [0.0; 4]
            },
            ..Default::default()
        });
        let cy = r.y + r.height * 0.5;
        // Rail.
        out.push(GpuPrimitiveInstance {
            bounds: [r.x + PAD, cy - 2.0, (r.width - 2.0 * PAD).max(0.0), 4.0],
            clip_bounds: clip,
            bg_color: s.outline_variant.to_linear_f32_rgba(),
            corner_radii: [2.0; 4],
            ..Default::default()
        });
        let left = r.x + PAD;
        // Marker of the predicted stop point: appears on release.
        if let Some(stop) = self.predicted_stop.filter(|_| self.is_moving()) {
            let mx = left + stop.clamp(0.0, travel);
            out.push(GpuPrimitiveInstance {
                bounds: [mx, cy - PUCK * 0.5, PUCK, PUCK],
                clip_bounds: clip,
                bg_color: [0.0; 4],
                corner_radii: [PUCK * 0.5; 4],
                border_color: s.tertiary.to_linear_f32_rgba(),
                notch_data: [0.0, 0.0, 3.0, 0.0],
                ..Default::default()
            });
            out.push(GpuPrimitiveInstance {
                bounds: [mx + PUCK * 0.5 - 1.5, r.y + 10.0, 3.0, r.height - 20.0],
                clip_bounds: clip,
                bg_color: s.tertiary.to_linear_f32_rgba(),
                corner_radii: [1.5; 4],
                ..Default::default()
            });
        }
        // Disc.
        out.push(GpuPrimitiveInstance {
            bounds: [
                left + self.x.clamp(0.0, travel),
                cy - PUCK * 0.5,
                PUCK,
                PUCK,
            ],
            clip_bounds: clip,
            bg_color: s.primary.to_linear_f32_rgba(),
            corner_radii: [PUCK * 0.5; 4],
            ..Default::default()
        });
    }
}

/// Table of the settling duration of each preset (0 → 1, from rest),
/// predicted by `settling_duration` and measured step by step at 60 Hz.
pub fn settling_table() -> Vec<(&'static str, f32, f32)> {
    SPRINGS
        .iter()
        .map(|&(name, preset)| {
            let mut spring = SpringSolver::new(0.0, preset);
            spring.set_target(1.0);
            let predicted = spring.settling_duration();
            let mut measured = 0.0;
            while spring.step(1.0 / 60.0) && measured < 60.0 {
                measured += 1.0 / 60.0;
            }
            (name, predicted, measured + 1.0 / 60.0)
        })
        .collect()
}

pub fn build_fling_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Md3Text::new("");
    let requests: Signal<Option<SurfaceRequest>> = Signal::new(None);

    let mut flings = wrap_row(8.0);
    for (label, velocity) in [
        ("Launch → 600 dp/s", 600.0),
        ("Launch → 1,500 dp/s", 1500.0),
        ("Launch ← 1,500 dp/s", -1500.0),
    ] {
        flings.add_child(
            Md3Button::new(tr(label), ButtonVariant::Tonal)
                .with_on_click(move || requests.set(Some(SurfaceRequest::Fling(velocity)))),
        );
    }
    let mut springs = wrap_row(8.0);
    for (name, preset) in SPRINGS {
        springs.add_child(
            Md3Button::new(name, ButtonVariant::Outlined)
                .with_on_click(move || requests.set(Some(SurfaceRequest::Spring(preset)))),
        );
    }
    let surface = StateObserver::for_text(
        PhysicsSurface::new().with_requests(requests),
        &status,
        |s| s.status(),
    );

    col.add_child(section(
        tr("Surface"),
        tr("Drag the disc and release it with speed, or use the arrow keys with the track focused. The ring shows where it will stop, computed at the moment of release."),
        surface,
    ));
    col.add_child(status);
    col.add_child(section("Fling (DecaySolver)", "", flings));
    col.add_child(section(
        tr("Spring (settling_duration)"),
        tr("Takes the disc to the other end with the chosen preset; the text compares the predicted time with the measured one."),
        springs,
    ));

    let mut table = FlexContainer::col();
    table.style.gap_row = CssValue::Dp(4.0);
    for (name, predicted, measured) in settling_table() {
        table.add_child(Md3Text::new(if is_pt() {
            format!(
                "{name}: previsto {} s · medido a 60 Hz {} s",
                br(predicted, 3),
                br(measured, 3)
            )
        } else {
            format!(
                "{name}: predicted {} s · measured at 60 Hz {} s",
                br(predicted, 3),
                br(measured, 3)
            )
        }));
    }
    col.add_child(section(
        tr("Settling from 0 to 1 per preset"),
        tr("settling_duration() uses the closed-form solution, without simulating."),
        table,
    ));
    Box::new(col)
}

pub const PAGE: Page = Page::new(
    "fling",
    build_fling_demo,
    GallerySection::Animations,
    "Physics and curves",
    "Fling and spring",
    "A disc with inertia, its stop predicted by DecaySolver and the spring's settling_duration.",
    "let decay = DecaySolver::new(x, velocity);\nlet stop = decay.target(); // where it will stop\nlet time = decay.duration();\nlet mut spring = SpringSolver::new(0.0, SpringPreset::DefaultSpatial);\nspring.set_target(1.0);\nlet settles = spring.settling_duration();",
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::RestHost;
    use crate::demos::common::test_frame::{button_id, find_mut, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    fn rect() -> LayoutRect {
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 432.0,
            height: 128.0,
        }
    }

    #[test]
    fn fling_stops_where_it_said_it_would() {
        let mut s = PhysicsSurface::new();
        let _ = s.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
        s.fling(600.0);
        let predicted = s.predicted_stop().unwrap_or(-1.0);
        assert!(predicted > 100.0 && predicted < 400.0, "{predicted}");
        assert!(s.status().contains("will stop at"));
        let mut frames = 0;
        while s.tick(1.0 / 60.0) && s.is_moving() {
            frames += 1;
            assert!(frames < 600);
        }
        assert!(!s.is_moving());
        assert!((s.position() - predicted).abs() < 1.0);
        // At rest: no extra frame.
        assert!(!s.tick(1.0 / 60.0));
        assert!(s.status().contains("stopped at"));
    }

    #[test]
    fn fling_past_the_edge_stops_at_the_wall() {
        let mut s = PhysicsSurface::new();
        let _ = s.handle_event(&DomEvent::new(DomEventKind::Blur), rect());
        s.fling(8000.0);
        let travel = PhysicsSurface::travel_of(rect());
        assert_eq!(s.predicted_stop(), Some(travel));
        while s.tick(1.0 / 60.0) && s.is_moving() {}
        assert_eq!(s.position(), travel);
    }

    #[test]
    fn spring_settles_near_its_prediction() {
        let mut s = PhysicsSurface::new();
        let _ = s.handle_event(&DomEvent::new(DomEventKind::Blur), rect());
        s.launch_spring(SpringPreset::DefaultSpatial);
        let mut elapsed = 0.0;
        while s.tick(1.0 / 60.0) && s.is_moving() {
            elapsed += 1.0 / 60.0;
            assert!(elapsed < 10.0);
        }
        assert!(s.status().contains("settled in"));
        for (_, predicted, measured) in settling_table() {
            assert!(predicted > 0.0);
            assert!(
                (predicted - measured).abs() <= 2.0 / 60.0,
                "{predicted} {measured}"
            );
        }
    }

    #[test]
    fn buttons_reach_the_surface_and_the_page_draws_it() -> Result<(), String> {
        let mut root = build_fling_demo();
        let mut frame = Frame::default();
        frame.draw(&mut root);
        let id = button_id(root.as_ref(), "Launch → 600 dp/s").ok_or("button")?;
        let mut manager = InteractionManager::new();
        frame.click_id(&mut root, &mut manager, id);
        // The request is applied by the surface's next tick.
        let _ = root.tick(1.0 / 60.0);
        let mut frame = Frame::default();
        frame.draw(&mut root);
        let s = find_mut::<StateObserver<PhysicsSurface>>(root.as_mut())
            .ok_or("surface")?
            .inner();
        assert!(s.is_moving());
        assert!(s.predicted_stop().is_some());
        Ok(())
    }

    fn surface_page(requests: Signal<Option<SurfaceRequest>>) -> FlexContainer {
        let mut col = FlexContainer::col();
        col.style.width = CssValue::Dp(432.0);
        col.add_child(PhysicsSurface::new().with_requests(requests));
        col
    }

    fn surface(host: &RestHost) -> Option<&PhysicsSurface> {
        host.host
            .root_widget()
            .and_then(|r| r.children().first())
            .and_then(|c| c.downcast_ref::<PhysicsSurface>())
    }

    /// Alone, the surface rests; a request from a button (no event
    /// reaches the surface) starts the fling on the next frame, and once it
    /// stops the surface rests again.
    #[test]
    fn the_surface_rests_and_follows_a_request_from_outside() {
        let requests = Signal::new(None);
        let mut host = RestHost::new(surface_page(requests));
        host.assert_rests("surface");
        requests.set(Some(SurfaceRequest::Spring(SpringPreset::FastSpatial)));
        host.frames(1);
        let moved = surface(&host).map(PhysicsSurface::position);
        assert!(moved.is_some_and(|x| x > 0.0), "the spring ran: {moved:?}");
        assert_eq!(requests.get_untracked(), None, "the request was taken");
        host.assert_rests("surface after the spring");
        let x = surface(&host).map(PhysicsSurface::position).unwrap_or(0.0);
        requests.set(Some(SurfaceRequest::Fling(-900.0)));
        host.frames(1);
        let back = surface(&host).map(PhysicsSurface::position).unwrap_or(x);
        assert!(back < x, "the fling moved the disc back: {x} -> {back}");
        host.assert_rests("surface after the fling");
    }
}
