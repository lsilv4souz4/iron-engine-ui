//! # Development tools (`devtools` feature)
//!
//! [`Md3Inspector`] wraps the root of any application and adds a
//! runtime inspector, opened and closed with **F12** or
//! **Ctrl+Shift+I**. While it is open:
//!
//! | Key | Action |
//! |---|---|
//! | F8 / Shift+F8 | next / previous widget in the tree |
//! | F9 / Shift+F9 | next / previous panel |
//! | F12, Ctrl+Shift+I | closes |
//!
//! Panels ([`InspectorPanel`]): widget tree (type and id), layout of the
//! selected widget (box and "padding" estimated from the union of the
//! children's boxes, drawn on top of the screen), accessibility node,
//! theme tokens (seed, variant, contrast and color roles) and
//! performance ([`UiDiagnostics`] counters and conductor queues, through an
//! optional probe).
//!
//! ## Architecture
//!
//! The wrapper is transparent, like `StateObserver`: it returns the child's id and
//! forwards every [`Widget`] method. Keys arrive through
//! [`Widget::handle_global_shortcut`] (F1–F12 and Ctrl chords bubble up to the
//! root when the focused widget does not consume them). The panel is drawn in the
//! root's overlay layer.
//!
//! **Zero work when closed:** when closed, each method only forwards to the child; there
//! is no snapshot, no box copying, no `tick` and no extra painting. When open, the tree
//! is captured on opening, on selection change and when the host publishes new
//! boxes (`update_layout_boxes`). Only the performance panel requests continuous
//! frames (to show live numbers), and only while it is visible.

use iron_engine_core::core::keyboard::vk;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::diagnostics::UiDiagnostics;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::interaction::{KeyboardFocusScope, WidgetHitBox};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, FocusRing, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect, LayoutStabilization};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::{
    animations_paused, global_time_scale, list_animations, pause_all_animations,
    resume_all_animations, seek_animation, seek_animation_label, set_animation_paused,
    set_animation_speed, AnimationInfo, AnimationState,
};

pub mod theme_export;

/// Key code for F8 (selection).
const KEY_F8: u32 = vk::F8;
/// Key code for F9 (panel).
const KEY_F9: u32 = vk::F9;
/// Key code for F3 (animations: pause everything).
const KEY_F3: u32 = vk::F3;
/// Key code for F4 (animations: step forward; Shift: back).
const KEY_F4: u32 = vk::F4;
/// Key code for F5 (animations: play or pause).
const KEY_F5: u32 = vk::F5;
/// Key code for F6 (animations: next label; Shift: previous).
const KEY_F6: u32 = vk::F6;
/// Key code for F7 (animations: faster; Shift: slower).
const KEY_F7: u32 = vk::F7;
/// Fraction of the duration moved by one step of F4.
const SEEK_STEP: f32 = 0.05;
/// Speeds that F7 walks through.
const SPEEDS: [f32; 7] = [0.1, 0.25, 0.5, 1.0, 1.5, 2.0, 4.0];
/// Animations listed under the bar.
const MAX_ANIMATION_LINES: usize = 40;
/// Row of the panel's lines that the bar is drawn over.
const BAR_LINE: usize = 3;
/// Height of the playhead bar, in dp.
const BAR_HEIGHT: f32 = 12.0;
/// Key code for F12 (open/close).
const KEY_F12: u32 = vk::F12;
/// Key code for I (Ctrl+Shift+I).
const KEY_I: u32 = vk::I;
/// Width of the side panel, in dp.
const PANEL_WIDTH: f32 = 380.0;
/// Limit of lines kept in the tree snapshot.
const MAX_ROWS: usize = 4096;

/// Inspector panels, in F9 order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorPanel {
    /// Widget tree with type and id.
    #[default]
    Tree,
    /// Layout box and estimated padding of the selected widget.
    Layout,
    /// Accessibility node of the selected widget.
    Accessibility,
    /// Seed, variant, contrast and color roles of the theme.
    Tokens,
    /// Registered animations: playhead bar, labels and speed.
    Animations,
    /// Work counters, frame time and queues.
    Performance,
}

impl InspectorPanel {
    /// All panels, in navigation order.
    pub const ALL: [InspectorPanel; 6] = [
        InspectorPanel::Tree,
        InspectorPanel::Layout,
        InspectorPanel::Accessibility,
        InspectorPanel::Tokens,
        InspectorPanel::Animations,
        InspectorPanel::Performance,
    ];

    /// Label shown in the header.
    pub fn label(self) -> &'static str {
        match self {
            InspectorPanel::Tree => "Tree",
            InspectorPanel::Layout => "Layout",
            InspectorPanel::Accessibility => "Accessibility",
            InspectorPanel::Tokens => "Tokens",
            InspectorPanel::Animations => "Animations",
            InspectorPanel::Performance => "Performance",
        }
    }

    fn step(self, delta: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let index = Self::ALL.iter().position(|p| *p == self).unwrap_or(0) as isize;
        Self::ALL
            .get((index + delta).rem_euclid(len) as usize)
            .copied()
            .unwrap_or(self)
    }
}

/// One line of the widget tree snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetRow {
    /// Depth in the tree (root = 0).
    pub depth: usize,
    /// Widget id.
    pub id: WidgetId,
    /// Type name, without the module path.
    pub type_name: &'static str,
    /// Layout box published by the host, when there is one.
    pub rect: Option<LayoutRect>,
    /// Union of the direct children's boxes (estimated content area).
    pub content: Option<LayoutRect>,
}

impl WidgetRow {
    /// Estimated padding (left, top, right, bottom): distance between the
    /// widget's box and the union of the children's boxes.
    pub fn padding(&self) -> Option<[f32; 4]> {
        let (outer, inner) = (self.rect?, self.content?);
        Some([
            inner.x - outer.x,
            inner.y - outer.y,
            (outer.x + outer.width) - (inner.x + inner.width),
            (outer.y + outer.height) - (inner.y + inner.height),
        ])
    }
}

fn short_type_name(name: &'static str) -> &'static str {
    let base = name.split('<').next().unwrap_or(name);
    match base.rfind("::") {
        Some(i) => &name[i + 2..],
        None => name,
    }
}

fn union(a: Option<LayoutRect>, b: LayoutRect) -> LayoutRect {
    match a {
        None => b,
        Some(a) => {
            let x = a.x.min(b.x);
            let y = a.y.min(b.y);
            let right = (a.x + a.width).max(b.x + b.width);
            let bottom = (a.y + a.height).max(b.y + b.height);
            LayoutRect::new(x, y, right - x, bottom - y)
        }
    }
}

/// Captures the semantic tree of `root` in pre-order, with the boxes from
/// `boxes`. Pure: changes nothing in the widgets. Stops at 4096 lines.
pub fn snapshot_tree(root: &dyn Widget, boxes: &HashMap<WidgetId, LayoutRect>) -> Vec<WidgetRow> {
    fn walk(
        widget: &dyn Widget,
        depth: usize,
        boxes: &HashMap<WidgetId, LayoutRect>,
        out: &mut Vec<WidgetRow>,
    ) {
        if out.len() >= MAX_ROWS || depth > 256 {
            return;
        }
        let index = out.len();
        out.push(WidgetRow {
            depth,
            id: widget.id(),
            type_name: short_type_name(widget.widget_type_name()),
            rect: boxes.get(&widget.id()).copied(),
            content: None,
        });
        let mut content = None;
        widget.visit_semantic_children(&mut |child| {
            if let Some(rect) = boxes.get(&child.id()) {
                content = Some(union(content, *rect));
            }
            walk(child, depth + 1, boxes, out);
            std::ops::ControlFlow::Continue(())
        });
        if let Some(row) = out.get_mut(index) {
            row.content = content;
        }
    }
    let mut out = Vec::new();
    walk(root, 0, boxes, &mut out);
    out
}

/// Optional conductor queue probe: returns `(name, pending)`.
pub type QueueProbe = Rc<dyn Fn() -> Vec<(String, usize)>>;

#[derive(Default)]
struct OpenState {
    panel: InspectorPanel,
    selected: usize,
    rows: Vec<WidgetRow>,
    boxes: HashMap<WidgetId, LayoutRect>,
    a11y: Option<AccessibleNode>,
    animations: Vec<AnimationInfo>,
    selected_animation: usize,
    /// The primary button is down on the playhead bar.
    scrubbing: bool,
}

/// Runtime inspector that wraps the application root (see the
/// module). When closed, it is just a forwarder.
pub struct Md3Inspector {
    inner: Box<dyn Widget>,
    open: Option<Box<OpenState>>,
    diagnostics: Option<UiDiagnostics>,
    queues: Option<QueueProbe>,
    metrics: UiMetrics,
    /// Last frame painted with the inspector open (so closing repaints).
    painted_open: Cell<bool>,
    /// Hit target of the playhead bar.
    bar_id: WidgetId,
}

impl std::fmt::Debug for Md3Inspector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Inspector")
            .field("inner", &self.inner)
            .field("open", &self.open.is_some())
            .finish()
    }
}

impl Md3Inspector {
    /// Wraps `root`. The inspector starts closed.
    pub fn new(root: impl Widget + 'static) -> Self {
        Self::boxed(Box::new(root))
    }

    /// Like [`Md3Inspector::new`], for a root that is already boxed.
    pub fn boxed(root: Box<dyn Widget>) -> Self {
        Self {
            inner: root,
            open: None,
            diagnostics: None,
            queues: None,
            metrics: UiMetrics::default(),
            painted_open: Cell::new(false),
            bar_id: WidgetId::next(),
        }
    }

    /// Connects the performance panel to the host's counters (the same
    /// `UiDiagnostics` passed to `WinitApp::with_diagnostics`).
    pub fn with_diagnostics(mut self, diagnostics: UiDiagnostics) -> Self {
        self.diagnostics = Some(diagnostics);
        self
    }

    /// Conductor queue probe, queried only while the
    /// performance panel is visible.
    pub fn with_queue_probe(mut self, probe: impl Fn() -> Vec<(String, usize)> + 'static) -> Self {
        self.queues = Some(Rc::new(probe));
        self
    }

    /// `true` when the inspector is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Visible panel (`None` when closed).
    pub fn panel(&self) -> Option<InspectorPanel> {
        self.open.as_ref().map(|s| s.panel)
    }

    /// Lines of the current tree snapshot (empty when closed).
    pub fn rows(&self) -> &[WidgetRow] {
        self.open.as_ref().map(|s| s.rows.as_slice()).unwrap_or(&[])
    }

    /// Selected line (`None` when closed or without lines).
    pub fn selected(&self) -> Option<&WidgetRow> {
        let state = self.open.as_ref()?;
        state.rows.get(state.selected)
    }

    /// Opens or closes the inspector with the given layout boxes.
    pub fn toggle(&mut self, boxes: &HashMap<WidgetId, LayoutRect>) {
        if self.open.take().is_none() {
            let mut state = Box::new(OpenState {
                boxes: boxes.clone(),
                ..OpenState::default()
            });
            Self::refresh_into(self.inner.as_ref(), &mut state);
            self.open = Some(state);
        }
        self.inner.mark_dirty(Dirty::PAINT);
    }

    /// Moves the selection by `delta` lines (wrapping around).
    pub fn select_step(&mut self, delta: isize) {
        if let Some(state) = self.open.as_mut() {
            let len = state.rows.len().max(1) as isize;
            state.selected = (state.selected as isize + delta).rem_euclid(len) as usize;
            Self::refresh_a11y(self.inner.as_ref(), state);
            self.inner.mark_dirty(Dirty::PAINT);
        }
    }

    /// Switches panel by `delta` positions (wrapping around).
    pub fn panel_step(&mut self, delta: isize) {
        if let Some(state) = self.open.as_mut() {
            state.panel = state.panel.step(delta);
            if state.panel == InspectorPanel::Animations {
                Self::refresh_animations(state);
            }
            self.inner.mark_dirty(Dirty::PAINT);
        }
    }

    /// Lines of the animations panel (empty until it is shown).
    pub fn animations(&self) -> &[AnimationInfo] {
        self.open
            .as_ref()
            .map_or(&[], |state| state.animations.as_slice())
    }

    /// Animation the bar controls.
    pub fn selected_animation(&self) -> Option<&AnimationInfo> {
        let state = self.open.as_ref()?;
        state.animations.get(state.selected_animation)
    }

    /// Moves the bar to the next or previous animation (wrapping around).
    pub fn animation_step(&mut self, delta: isize) {
        if let Some(state) = self.open.as_mut() {
            let len = state.animations.len().max(1) as isize;
            state.selected_animation =
                (state.selected_animation as isize + delta).rem_euclid(len) as usize;
            self.inner.mark_dirty(Dirty::PAINT);
        }
    }

    fn after_animation_change(&mut self) {
        if let Some(state) = self.open.as_mut() {
            Self::refresh_animations(state);
            self.inner.mark_dirty(Dirty::PAINT);
        }
    }

    /// Moves the selected animation's playhead to a fraction of its length.
    pub fn animation_seek_fraction(&mut self, fraction: f32) {
        if let Some(info) = self.selected_animation().cloned() {
            seek_animation(info.id, fraction.clamp(0.0, 1.0) * info.duration);
            self.after_animation_change();
        }
    }

    /// Moves the selected animation's playhead by `steps` of 5% of its length.
    pub fn animation_nudge(&mut self, steps: f32) {
        if let Some(info) = self.selected_animation().cloned() {
            let time = (info.time + steps * SEEK_STEP * info.duration).clamp(0.0, info.duration);
            seek_animation(info.id, time);
            self.after_animation_change();
        }
    }

    /// Jumps the selected animation to its next (`forward`) or previous label.
    pub fn animation_label_step(&mut self, forward: bool) {
        if let Some(info) = self.selected_animation().cloned() {
            let target = if forward {
                info.labels.iter().find(|(_, t)| *t > info.time + 1e-3)
            } else {
                info.labels
                    .iter()
                    .rev()
                    .find(|(_, t)| *t < info.time - 1e-3)
            };
            if let Some((name, _)) = target {
                seek_animation_label(info.id, name);
                self.after_animation_change();
            }
        }
    }

    /// Plays the selected animation if it is paused, pauses it otherwise.
    pub fn animation_toggle_pause(&mut self) {
        if let Some(info) = self.selected_animation().cloned() {
            set_animation_paused(info.id, info.state != AnimationState::Paused);
            self.after_animation_change();
        }
    }

    /// Walks the selected animation's speed through 0.1x to 4x.
    pub fn animation_speed_step(&mut self, faster: bool) {
        if let Some(info) = self.selected_animation().cloned() {
            let next = if faster {
                SPEEDS.iter().find(|s| **s > info.speed + 1e-3)
            } else {
                SPEEDS.iter().rev().find(|s| **s < info.speed - 1e-3)
            };
            if let Some(speed) = next {
                set_animation_speed(info.id, *speed);
                self.after_animation_change();
            }
        }
    }

    fn refresh_animations(state: &mut OpenState) {
        let selected = state
            .animations
            .get(state.selected_animation)
            .map(|info| info.id);
        state.animations = list_animations(true);
        if let Some(id) = selected {
            state.selected_animation = state
                .animations
                .iter()
                .position(|info| info.id == id)
                .unwrap_or(0);
        }
    }

    fn animation_lines(state: &OpenState, lines: &mut Vec<String>) {
        let global = if animations_paused() {
            "all paused".to_owned()
        } else {
            format!("global {:.2}x", global_time_scale())
        };
        lines.push(format!("{} animations · {global}", state.animations.len()));
        let Some(info) = state.animations.get(state.selected_animation) else {
            lines.push("no animation registered".into());
            lines.push("F3 pauses all".into());
            return;
        };
        lines.push(format!(
            "▶ {} · {} · {}",
            display_name(info),
            info.kind,
            info.state.name()
        ));
        lines.push(format!(
            "{:.2} s of {:.2} s · speed {:.2}x",
            info.time, info.duration, info.speed
        ));
        // BAR_LINE: the bar is painted over this empty line.
        lines.push(String::new());
        let labels: Vec<String> = info
            .labels
            .iter()
            .map(|(name, time)| format!("{name} {time:.2}"))
            .collect();
        lines.push(if labels.is_empty() {
            "no labels".into()
        } else {
            format!("labels: {}", labels.join(" · "))
        });
        lines.push("F8 switch · F4 step · F5 play/pause · F6 label".into());
        lines.push("F7 speed · F3 pause all · Shift goes back".into());
        for (i, info) in state
            .animations
            .iter()
            .enumerate()
            .take(MAX_ANIMATION_LINES)
        {
            let mark = if i == state.selected_animation {
                "▶"
            } else {
                " "
            };
            lines.push(format!(
                "{mark}{} · {} · {:.2}/{:.2}",
                display_name(info),
                info.state.name(),
                info.time,
                info.duration
            ));
        }
    }

    fn bar_rect(&self, panel: LayoutRect) -> LayoutRect {
        let title = self.metrics.type_style(TypeRole::TitleSmall);
        let body = self.metrics.type_style(TypeRole::BodySmall);
        let first = panel.y + 12.0 + title.line_height * 1.75 + body.line_height * 1.5;
        let baseline = first + BAR_LINE as f32 * body.line_height;
        LayoutRect::new(
            panel.x + 12.0,
            baseline - body.line_height * 0.5 - BAR_HEIGHT * 0.5,
            (panel.width - 24.0).max(1.0),
            BAR_HEIGHT,
        )
    }

    fn animation_bar_visible(&self) -> bool {
        self.panel() == Some(InspectorPanel::Animations) && self.selected_animation().is_some()
    }

    fn scrub_at(&mut self, x: f32, rect: LayoutRect) {
        let bar = self.bar_rect(Self::panel_rect(rect));
        self.animation_seek_fraction((x - bar.x) / bar.width);
    }

    fn refresh_into(root: &dyn Widget, state: &mut OpenState) {
        let selected_id = state.rows.get(state.selected).map(|r| r.id);
        state.rows = snapshot_tree(root, &state.boxes);
        if let Some(id) = selected_id {
            state.selected = state.rows.iter().position(|r| r.id == id).unwrap_or(0);
        }
        state.selected = state.selected.min(state.rows.len().saturating_sub(1));
        Self::refresh_a11y(root, state);
    }

    fn refresh_a11y(root: &dyn Widget, state: &mut OpenState) {
        state.a11y = None;
        let Some(row) = state.rows.get(state.selected) else {
            return;
        };
        let (id, rect) = (row.id, row.rect.unwrap_or_default());
        fn find<'a>(widget: &'a dyn Widget, id: WidgetId, out: &mut Option<&'a dyn Widget>) {
            if out.is_some() {
                return;
            }
            if widget.id() == id {
                *out = Some(widget);
                return;
            }
            widget.visit_semantic_children(&mut |child| {
                find(child, id, out);
                if out.is_some() {
                    std::ops::ControlFlow::Break(())
                } else {
                    std::ops::ControlFlow::Continue(())
                }
            });
        }
        let mut found = None;
        find(root, id, &mut found);
        state.a11y = found.and_then(|w| w.accessible_node(rect));
    }

    fn is_toggle(event: &DomEvent) -> bool {
        matches!(
            event.kind,
            DomEventKind::KeyDown {
                key_code: KEY_F12,
                ctrl: false,
                alt: false,
                ..
            } | DomEventKind::KeyDown {
                key_code: KEY_I,
                ctrl: true,
                shift: true,
                alt: false,
            }
        )
    }

    fn lines(&self, state: &OpenState, theme: &ThemeManager) -> Vec<String> {
        let mut lines = Vec::new();
        match state.panel {
            InspectorPanel::Tree => {
                lines.push(format!("{} widgets", state.rows.len()));
                let first = state.selected.saturating_sub(10);
                for (i, row) in state.rows.iter().enumerate().skip(first).take(60) {
                    let mark = if i == state.selected { "▶" } else { " " };
                    lines.push(format!(
                        "{mark}{}{} #{}",
                        "  ".repeat(row.depth.min(20)),
                        row.type_name,
                        row.id.0
                    ));
                }
            }
            InspectorPanel::Layout => match state.rows.get(state.selected) {
                Some(row) => {
                    lines.push(format!("{} #{}", row.type_name, row.id.0));
                    match row.rect {
                        Some(r) => lines.push(format!(
                            "box: x {:.1} y {:.1} · {:.1} × {:.1}",
                            r.x, r.y, r.width, r.height
                        )),
                        None => lines.push("box: (no box published)".into()),
                    }
                    if let Some([l, t, r, b]) = row.padding() {
                        lines.push(format!(
                            "estimated padding: {l:.1} {t:.1} {r:.1} {b:.1} (left top right bottom)"
                        ));
                    }
                    lines.push("outline: box (primary), content (tertiary)".into());
                }
                None => lines.push("(nothing selected)".into()),
            },
            InspectorPanel::Accessibility => match &state.a11y {
                Some(node) => {
                    lines.push(format!("role: {}", node.role.short()));
                    lines.push(format!("label: {}", node.label.as_deref().unwrap_or("—")));
                    lines.push(format!("value: {}", node.value.as_deref().unwrap_or("—")));
                    lines.push(format!(
                        "description: {}",
                        node.description.as_deref().unwrap_or("—")
                    ));
                    lines.push(format!(
                        "focusable {} · focused {} · disabled {}",
                        node.is_focusable, node.is_focused, node.is_disabled
                    ));
                    if let Some(selected) = node.selected {
                        lines.push(format!("selected: {selected}"));
                    }
                    if let Some(expanded) = node.expanded {
                        lines.push(format!("expanded: {expanded}"));
                    }
                }
                None => lines.push("(no accessibility node)".into()),
            },
            InspectorPanel::Tokens => {
                lines.push(format!("seed: {}", theme.seed_color().to_hex()));
                lines.push(format!("variant: {:?}", theme.variant()));
                lines.push(format!("contrast: {:?}", theme.contrast()));
                lines.push(format!("dark: {}", theme.is_dark()));
                for (name, color) in theme_export::scheme_roles(theme.scheme()) {
                    lines.push(format!("{name}: {}", color.to_hex()));
                }
            }
            InspectorPanel::Animations => Self::animation_lines(state, &mut lines),
            InspectorPanel::Performance => {
                lines.push(format!("idle (child): {}", self.inner.tick_idle()));
                match &self.diagnostics {
                    Some(diagnostics) => {
                        let counters = diagnostics.frame_counters();
                        lines.push(format!(
                            "frames {} · submits {} · redraws {}",
                            counters.frames, counters.submits, counters.redraw_requests
                        ));
                        let w = counters.work;
                        lines.push(format!(
                            "layout: calls {} · solves {} · reuses {}",
                            w.layout_calls, w.layout_solves, w.layout_reused
                        ));
                        lines.push(format!(
                            "paint: scenes {} · ticks {} · a11y {}",
                            w.scene_builds, w.host_ticks, w.accessibility_rebuilds
                        ));
                        if let Some(frame) = diagnostics.frame_snapshot().last() {
                            if let Some(built) = frame.scene_built {
                                lines.push(format!(
                                    "last frame: scene in {:.2} ms",
                                    built.saturating_duration_since(frame.started).as_secs_f64()
                                        * 1000.0
                                ));
                            }
                        }
                    }
                    None => lines.push("no UiDiagnostics (use with_diagnostics)".into()),
                }
                if let Some(probe) = &self.queues {
                    for (name, pending) in probe() {
                        lines.push(format!("queue {name}: {pending}"));
                    }
                }
            }
        }
        lines
    }

    fn panel_rect(rect: LayoutRect) -> LayoutRect {
        let width = PANEL_WIDTH.min(rect.width);
        LayoutRect::new(rect.x + rect.width - width, rect.y, width, rect.height)
    }
}

fn display_name(info: &AnimationInfo) -> String {
    if info.name.is_empty() {
        format!("#{}", info.id)
    } else {
        info.name.clone()
    }
}

fn solid(rect: LayoutRect, clip: LayoutRect, color: Argb) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: rect.to_array(),
        clip_bounds: clip.to_array(),
        bg_color: color.to_linear_f32_rgba(),
        ..Default::default()
    }
}

fn outline(rect: LayoutRect, clip: LayoutRect, color: Argb) -> GpuPrimitiveInstance {
    let fill = Argb((color.0 & 0x00FF_FFFF) | 0x2000_0000);
    GpuPrimitiveInstance {
        bounds: rect.to_array(),
        clip_bounds: clip.to_array(),
        corner_radii: [0.0; 4],
        bg_color: fill.to_linear_f32_rgba(),
        border_color: color.to_linear_f32_rgba(),
        notch_data: [0.0, 0.0, 1.0, 0.0],
        ..Default::default()
    }
}

impl Widget for Md3Inspector {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        self.inner.dirty_flags()
    }
    fn mark_dirty(&self, kinds: Dirty) {
        self.inner.mark_dirty(kinds);
    }
    fn retained_layout(&self) -> bool {
        self.inner.retained_layout()
    }
    fn layout_clean(&self) -> bool {
        self.inner.layout_clean()
    }
    fn paints_self(&self) -> bool {
        self.inner.paints_self()
    }
    fn retains_paint(&self) -> bool {
        // While open (or on the first frame after closing) the root repaints.
        self.open.is_none() && !self.painted_open.get() && self.inner.retains_paint()
    }
    fn tick_idle(&self) -> bool {
        self.panel() != Some(InspectorPanel::Performance) && self.inner.tick_idle()
    }
    fn requires_ordered_paint(&self) -> bool {
        self.inner.requires_ordered_paint()
    }
    fn child_paint_offset(&self) -> (f32, f32) {
        self.inner.child_paint_offset()
    }
    fn paint_transform(&self, rect: LayoutRect) -> iron_engine_core::scene::Affine2 {
        self.inner.paint_transform(rect)
    }
    fn paint_projection(&self, rect: LayoutRect) -> Option<iron_engine_core::scene::Projective2> {
        self.inner.paint_projection(rect)
    }
    fn paint_opacity(&self) -> f32 {
        self.inner.paint_opacity()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn ordered_paint(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        p: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        self.inner.ordered_paint(r, c, t, p, text, overlay, out);
    }
    fn visit_children<'a>(&'a self, visit: &mut dyn FnMut(&'a dyn Widget)) {
        visit(self.inner.as_ref());
    }
    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        visit(self.inner.as_mut());
    }
    fn last_paint_transform(&self) -> Option<iron_engine_core::scene::Affine2> {
        self.inner.last_paint_transform()
    }
    fn has_open_popup(&self) -> bool {
        self.inner.has_open_popup()
    }
    fn prepare_layout(&mut self, boxes: &HashMap<WidgetId, LayoutRect>) -> bool {
        self.inner.prepare_layout(boxes)
    }
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.inner.set_wakeup_notifier(wakeup);
    }
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.metrics = ctx.ui_metrics;
        self.inner.layout(engine, ctx)
    }
    // A theme scope wrapped here keeps its theme.
    fn scoped_theme(&self, inherited: &ThemeManager) -> Option<std::rc::Rc<ThemeManager>> {
        self.inner.scoped_theme(inherited)
    }
    fn render(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.inner.render(r, c, t, o);
    }
    fn render_text(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<TextDrawCommand>,
    ) {
        self.inner.render_text(r, c, t, o);
    }
    fn ime_caret_area(&self, r: LayoutRect) -> Option<LayoutRect> {
        self.inner.ime_caret_area(r)
    }
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        self.inner.text_input_traits()
    }
    fn handle_event(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
        self.inner.handle_event(e, r)
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.inner.children()
    }
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        self.inner.semantic_children()
    }
    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        self.inner.keyboard_focus_scope()
    }
    fn dismiss_active_modal(&mut self) -> bool {
        self.inner.dismiss_active_modal()
    }
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        self.inner.predictive_back(progress)
    }
    fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
        self.inner.request_keyboard_reveal(target)
    }
    fn collect_scroll_focus_candidates(
        &self,
        hits: &[WidgetHitBox],
        boxes: &HashMap<WidgetId, LayoutRect>,
        out: &mut Vec<WidgetId>,
    ) {
        self.inner.collect_scroll_focus_candidates(hits, boxes, out);
    }
    fn collect_layout_diagnostics(&self, out: &mut Vec<(WidgetId, LayoutStabilization)>) {
        self.inner.collect_layout_diagnostics(out);
    }
    fn handle_global_shortcut(
        &mut self,
        event: &DomEvent,
        boxes: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        if Self::is_toggle(event) {
            self.toggle(boxes);
            return EventResponse::Consumed;
        }
        if self.open.is_some() {
            if let DomEventKind::KeyDown {
                key_code,
                shift,
                ctrl: false,
                alt: false,
            } = event.kind
            {
                let delta = if shift { -1 } else { 1 };
                match key_code {
                    KEY_F8 if self.panel() == Some(InspectorPanel::Animations) => {
                        self.animation_step(delta);
                        return EventResponse::Consumed;
                    }
                    KEY_F8 => {
                        self.select_step(delta);
                        return EventResponse::Consumed;
                    }
                    KEY_F3 | KEY_F4 | KEY_F5 | KEY_F6 | KEY_F7
                        if self.panel() == Some(InspectorPanel::Animations) =>
                    {
                        match key_code {
                            KEY_F3 if animations_paused() => resume_all_animations(),
                            KEY_F3 => pause_all_animations(),
                            KEY_F4 => self.animation_nudge(delta as f32),
                            KEY_F5 => self.animation_toggle_pause(),
                            KEY_F6 => self.animation_label_step(!shift),
                            _ => self.animation_speed_step(!shift),
                        }
                        self.after_animation_change();
                        return EventResponse::Consumed;
                    }
                    KEY_F9 => {
                        self.panel_step(delta);
                        return EventResponse::Consumed;
                    }
                    _ => {}
                }
            }
        }
        self.inner.handle_global_shortcut(event, boxes)
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn is_hit_testable(&self) -> bool {
        self.inner.is_hit_testable()
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> FocusRing {
        self.inner.focus_ring(rect, theme)
    }
    fn is_focusable(&self) -> bool {
        self.inner.is_focusable()
    }
    fn wants_tab(&self) -> bool {
        self.inner.wants_tab()
    }
    fn visit_focus_parts(&self, visit: &mut dyn FnMut(WidgetId)) {
        self.inner.visit_focus_parts(visit);
    }
    fn z_layer(&self) -> u32 {
        self.inner.z_layer()
    }
    fn overlay_uses_window_viewport(&self) -> bool {
        self.open.is_some() || self.inner.overlay_uses_window_viewport()
    }
    fn overlay_is_modal(&self) -> bool {
        self.inner.overlay_is_modal()
    }
    fn modal_stamp(&self) -> u64 {
        self.inner.modal_stamp()
    }
    fn is_stacking_context(&self) -> bool {
        self.inner.is_stacking_context()
    }
    fn render_raised(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.inner.render_raised(r, c, t, o);
    }
    fn render_raised_text(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<TextDrawCommand>,
    ) {
        self.inner.render_raised_text(r, c, t, o);
    }
    fn render_overlay(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.inner.render_overlay(r, c, t, o);
        self.painted_open.set(self.open.is_some());
        let Some(state) = &self.open else {
            return;
        };
        let scheme: &DynamicScheme = t.scheme();
        if let Some(row) = state.rows.get(state.selected) {
            if let Some(rect) = row.rect {
                o.push(outline(rect, c, scheme.primary));
            }
            if let Some(content) = row.content {
                o.push(outline(content, c, scheme.tertiary));
            }
        }
        let panel = Self::panel_rect(r);
        o.push(GpuPrimitiveInstance {
            bounds: panel.to_array(),
            clip_bounds: c.to_array(),
            bg_color: Argb((scheme.inverse_surface.0 & 0x00FF_FFFF) | 0xF000_0000)
                .to_linear_f32_rgba(),
            ..Default::default()
        });
        if state.panel == InspectorPanel::Animations {
            if let Some(info) = state.animations.get(state.selected_animation) {
                let bar = self.bar_rect(panel);
                let color = Argb((scheme.inverse_on_surface.0 & 0x00FF_FFFF) | 0x4000_0000);
                o.push(solid(bar, c, color));
                let duration = info.duration.max(1e-6);
                let fraction = (info.time / duration).clamp(0.0, 1.0);
                let mut filled = bar;
                filled.width *= fraction;
                o.push(solid(filled, c, scheme.inverse_primary));
                for (_, time) in &info.labels {
                    let x = bar.x + bar.width * (time / duration).clamp(0.0, 1.0);
                    let tick = LayoutRect::new(x - 1.0, bar.y - 3.0, 2.0, bar.height + 6.0);
                    o.push(solid(tick, c, scheme.inverse_on_surface));
                }
            }
        }
    }
    fn render_overlay_text(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<TextDrawCommand>,
    ) {
        self.inner.render_overlay_text(r, c, t, o);
        let Some(state) = &self.open else {
            return;
        };
        let panel = Self::panel_rect(r);
        let clip = c.intersect(panel).to_array();
        let color = t.scheme().inverse_on_surface.to_linear_f32_rgba();
        let accent = t.scheme().inverse_primary.to_linear_f32_rgba();
        let title = self.metrics.type_style(TypeRole::TitleSmall);
        let body = self.metrics.type_style(TypeRole::BodySmall);
        let x = panel.x + 12.0;
        let mut y = panel.y + 12.0 + title.line_height * 0.75;
        let tabs: Vec<&str> = InspectorPanel::ALL.iter().map(|p| p.label()).collect();
        o.push(TextDrawCommand::styled(
            format!("Inspetor · {} (F9)", state.panel.label()),
            x,
            y,
            &title,
            accent,
            clip,
        ));
        y += title.line_height;
        o.push(TextDrawCommand::styled(
            tabs.join(" · "),
            x,
            y,
            &body,
            color,
            clip,
        ));
        y += body.line_height * 1.5;
        for line in self.lines(state, t) {
            if y > panel.y + panel.height {
                break;
            }
            o.push(TextDrawCommand::styled(line, x, y, &body, color, clip));
            y += body.line_height;
        }
    }
    fn on_child_event_handled(&mut self, r: LayoutRect) {
        self.inner.on_child_event_handled(r);
    }
    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        self.inner.accessibility_node(r)
    }
    fn virtual_accessibility_nodes(&self, r: LayoutRect) -> Vec<AccessibleNode> {
        self.inner.virtual_accessibility_nodes(r)
    }
    fn accessible_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        self.inner.accessible_node(r)
    }
    fn update_layout_boxes(&mut self, boxes: &HashMap<WidgetId, LayoutRect>) {
        self.inner.update_layout_boxes(boxes);
        if let Some(state) = self.open.as_mut() {
            if state.boxes != *boxes {
                state.boxes = boxes.clone();
                Self::refresh_into(self.inner.as_ref(), state);
            }
        }
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.open.as_ref().is_some_and(|state| state.scrubbing) {
            return Some(self.bar_id);
        }
        self.inner.active_capture_widget()
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.inner.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let active = iron_engine_core::core::widget::tick_child(self.inner.as_mut(), dt);
        if let Some(state) = self
            .open
            .as_mut()
            .filter(|s| s.panel == InspectorPanel::Animations)
        {
            // The panel follows what moved; it never keeps frames going itself.
            let selected = state.selected_animation;
            let before = state.animations.clone();
            Self::refresh_animations(state);
            if state.animations != before || state.selected_animation != selected {
                self.inner.mark_dirty(Dirty::PAINT);
            }
        }
        if self.panel() == Some(InspectorPanel::Performance) {
            self.inner.mark_dirty(Dirty::PAINT);
            return true;
        }
        active
    }
    fn collect_overlay_hit_boxes(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut HashMap<WidgetId, LayoutRect>,
    ) {
        self.inner.collect_overlay_hit_boxes(r, c, hits, boxes);
        if self.animation_bar_visible() {
            let bar = self.bar_rect(Self::panel_rect(r));
            boxes.insert(self.bar_id, bar);
            hits.push(WidgetHitBox {
                geometry: None,
                id: self.bar_id,
                rect: bar,
                clip: c,
                z_layer: u32::MAX,
                is_focusable: false,
            });
        }
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        e: &DomEvent,
        r: LayoutRect,
    ) -> EventResponse {
        if target == self.bar_id {
            let scrubbing = self.open.as_ref().is_some_and(|state| state.scrubbing);
            match e.kind {
                DomEventKind::PointerDown { x, button: 0, .. } => {
                    if let Some(state) = self.open.as_mut() {
                        state.scrubbing = true;
                    }
                    self.scrub_at(x, r);
                }
                DomEventKind::PointerMove { x, .. } if scrubbing => self.scrub_at(x, r),
                DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel => {
                    if let Some(state) = self.open.as_mut() {
                        state.scrubbing = false;
                    }
                }
                _ => return EventResponse::Ignored,
            }
            return EventResponse::Consumed;
        }
        self.inner.dispatch_event_to_target(target, e, r)
    }
}

#[cfg(test)]
mod tests;
