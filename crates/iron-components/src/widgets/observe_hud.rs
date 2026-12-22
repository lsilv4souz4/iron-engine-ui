//! `ObserveHud`: a translucent developer overlay that shows what an
//! [`iron_engine_runtime::observe::Observer`] knows (CPU, GPU, frames, actions, queues, issues).
//!
//! * Closed (the default) it paints nothing, takes no layout space and does not
//!   tick: `tick_idle` is `true`, so a closed HUD costs nothing while idle.
//! * Open, it is drawn in the overlay layer at the top right of the window
//!   (about 360 dp wide, `surface_container_high` at roughly 92% alpha, 12 dp
//!   corners). It reads `Observer::snapshot()` at most every `refresh_ms`,
//!   counted from its own tick `dt`. That refresh is the only periodic work
//!   and it only runs while the HUD is open.
//! * Escape closes it while it is open, when the host delivers the key to
//!   `Widget::handle_global_shortcut`. The interaction layer bubbles only
//!   F1-F12 and Ctrl/Alt chords there; a plain Escape with nothing focused
//!   reaches the app's unhandled-key handler instead, which should call
//!   [`ObserveHudHandle::set_open`] (`false`). The HUD is deliberately not
//!   focusable and owns no focus scope, so it never steals Tab or focus.
//!
//! Text choice: the section titles and labels are fixed English technical
//! labels ("CPU", "GPU", "Frames", ...), not `UiStrings` entries. The HUD is a
//! developer tool whose vocabulary matches the metric names in
//! `iron-observe`, its JSON export and Perfetto, so it is not localised.
//! The theme has no monospace face, so numbers are aligned in fixed columns.
//!
//! The frame budget is not part of `Snapshot`; pass it with
//! [`ObserveHud::with_frame_budget_ms`] (default 16.67) so the sparkline can
//! draw its budget line and color the bars.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_runtime::observe::{Health, Observer, Severity, Snapshot};
use md3_design::color::Argb;
use md3_design::tokens::Elevation;
use md3_design::HudMetrics;

/// Panel width in dp in the built-in Material 3 theme. The panel itself reads
/// the width from the theme's `hud` group.
pub const OBSERVE_HUD_WIDTH_DP: f32 = 360.0;
const DEFAULT_REFRESH_MS: f64 = 250.0;
const DEFAULT_BUDGET_MS: f64 = 16.67;
const SPARK_BAR: f32 = 2.0;
const SPARK_PITCH: f32 = 3.0;
const MAX_ISSUES: usize = 5;
/// Roughly 92% opacity.
const PANEL_ALPHA: u32 = 0xEB00_0000;
const MEGABYTE: f64 = 1024.0 * 1024.0;

/// Which scheme color a piece of the HUD uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Text,
    Muted,
    Accent,
    Warn,
    Bad,
    Good,
}

enum Item {
    Text {
        x: f32,
        baseline: f32,
        text: String,
        tone: Tone,
        role: TypeRole,
        weight: u16,
    },
    Rect {
        rect: LayoutRect,
        tone: Tone,
        radius: f32,
        alpha: u32,
    },
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Shared open/closed switch of an [`ObserveHud`]; cheap to clone.
#[derive(Clone, Default)]
pub struct ObserveHudHandle {
    open: Rc<Cell<bool>>,
    flags: DirtyFlags,
    /// Host wake-up, so that a change from outside an event (a timer, a
    /// background job) still gets the widget ticked.
    wake: Rc<RefCell<Option<Wake>>>,
}

impl std::fmt::Debug for ObserveHudHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObserveHudHandle")
            .field("open", &self.open.get())
            .finish()
    }
}

impl ObserveHudHandle {
    /// Opens or closes the HUD.
    pub fn set_open(&self, open: bool) {
        if self.open.replace(open) != open {
            // Layout, paint and tick: the scheduler must visit it once.
            self.flags.mark(Dirty::ALL);
            if let Some(wake) = self.wake.borrow().as_ref() {
                wake();
            }
        }
    }

    /// Whether the HUD is open.
    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Flips the open state.
    pub fn toggle(&self) {
        self.set_open(!self.open.get());
    }
}

/// Developer overlay over an [`Observer`].
#[derive(Debug)]
pub struct ObserveHud {
    id: WidgetId,
    observer: Observer,
    refresh_ms: f64,
    budget_ms: f64,
    handle: ObserveHudHandle,
    snapshot: Option<Snapshot>,
    since_refresh_ms: f64,
    metrics: UiMetrics,
    retained: Retained,
}

impl ObserveHud {
    /// A closed HUD that reads `observer`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(observer: Observer) -> Self {
        let retained = Retained::new();
        Self {
            id: WidgetId::next(),
            observer,
            refresh_ms: DEFAULT_REFRESH_MS,
            budget_ms: DEFAULT_BUDGET_MS,
            handle: ObserveHudHandle {
                open: Rc::new(Cell::new(false)),
                flags: retained.handle(),
                wake: Rc::default(),
            },
            snapshot: None,
            since_refresh_ms: 0.0,
            metrics: UiMetrics::default(),
            retained,
        }
    }

    /// Minimum time between snapshot reads while open, in milliseconds
    /// (default 250; non-finite or non-positive values are ignored).
    pub fn with_refresh_ms(mut self, ms: f64) -> Self {
        if ms.is_finite() && ms > 0.0 {
            self.refresh_ms = ms;
        }
        self
    }

    /// Frame budget used by the sparkline's budget line (default 16.67 ms).
    pub fn with_frame_budget_ms(mut self, ms: f64) -> Self {
        if ms.is_finite() && ms > 0.0 {
            self.budget_ms = ms;
        }
        self
    }

    /// Opens or closes the HUD.
    pub fn set_open(&self, open: bool) {
        self.handle.set_open(open);
    }

    /// Whether the HUD is open.
    pub fn is_open(&self) -> bool {
        self.handle.is_open()
    }

    /// Flips the open state.
    pub fn toggle(&self) {
        self.handle.toggle();
    }

    /// A clonable handle that opens, closes and toggles the HUD after the widget
    /// has moved into the widget tree (for example from a key handler).
    pub fn handle(&self) -> ObserveHudHandle {
        self.handle.clone()
    }

    /// The observed hub.
    pub fn observer(&self) -> &Observer {
        &self.observer
    }

    /// Theme sizes of the panel, as of the last layout.
    fn theme(&self) -> HudMetrics {
        self.metrics.components().hud
    }

    fn panel_width(&self, viewport: LayoutRect) -> f32 {
        let hud = self.theme();
        hud.width.min((viewport.width - 2.0 * hud.margin).max(1.0))
    }

    /// Lays the whole HUD out as paint items inside a panel of `width` whose
    /// top-left corner is `(x0, y0)`. Returns the items and the panel height.
    fn compose(&self, x0: f32, y0: f32, width: f32) -> (Vec<Item>, f32) {
        let body = self.metrics.type_style(TypeRole::BodySmall);
        let title = self.metrics.type_style(TypeRole::TitleSmall);
        let line = body.line_height;
        let x = x0 + self.theme().padding;
        let inner = (width - 2.0 * self.theme().padding).max(1.0);
        let max_chars = ((inner / (body.size as f32 * 0.55)) as usize).max(8);
        let mut items = Vec::new();
        let mut y = y0 + self.theme().padding;
        let text = |items: &mut Vec<Item>, x: f32, y: f32, s: String, tone: Tone| {
            items.push(Item::Text {
                x,
                baseline: y,
                text: s,
                tone,
                role: TypeRole::BodySmall,
                weight: 0,
            });
        };

        // Header: title and the health badge.
        let health = self.snapshot.as_ref().map(|s| s.health);
        items.push(Item::Text {
            x,
            baseline: y + title.line_height * 0.75,
            text: "Observe".to_owned(),
            tone: Tone::Text,
            role: TypeRole::TitleSmall,
            weight: 0,
        });
        let (label, tone) = match health {
            Some(Health::Ok) => ("OK", Tone::Good),
            Some(Health::Warn) => ("WARN", Tone::Warn),
            Some(Health::Bad) => ("BAD", Tone::Bad),
            None => ("...", Tone::Muted),
        };
        let badge_w = 52.0;
        let badge = LayoutRect::new(
            x0 + width - self.theme().padding - badge_w,
            y + 2.0,
            badge_w,
            title.line_height - 4.0,
        );
        items.push(Item::Rect {
            rect: badge,
            tone,
            radius: badge.height / 2.0,
            alpha: 0x2800_0000,
        });
        items.push(Item::Text {
            x: badge.x + 10.0,
            baseline: body.centered_baseline(badge.y, badge.height),
            text: label.to_owned(),
            tone,
            role: TypeRole::BodySmall,
            weight: 700,
        });
        y += title.line_height + 4.0;

        let Some(s) = self.snapshot.as_ref() else {
            text(
                &mut items,
                x,
                y + line * 0.75,
                "Collecting...".to_owned(),
                Tone::Muted,
            );
            y += line;
            return (items, y - y0 + self.theme().padding);
        };

        let section = |items: &mut Vec<Item>, y: &mut f32, name: &str| {
            *y += 4.0;
            items.push(Item::Text {
                x,
                baseline: *y + line * 0.75,
                text: name.to_owned(),
                tone: Tone::Accent,
                role: TypeRole::BodySmall,
                weight: 700,
            });
            *y += line;
        };
        let row = |items: &mut Vec<Item>, y: &mut f32, s: String, tone: Tone| {
            items.push(Item::Text {
                x,
                baseline: *y + line * 0.75,
                text: truncate(&s, max_chars),
                tone,
                role: TypeRole::BodySmall,
                weight: 0,
            });
            *y += line;
        };

        // 2. CPU.
        section(&mut items, &mut y, "CPU");
        row(
            &mut items,
            &mut y,
            format!(
                "{} of machine, {} of {} cores",
                pct(s.cpu_percent_process),
                opt(s.cores_in_use_estimate, 1),
                s.logical_cores
            ),
            Tone::Text,
        );
        row(
            &mut items,
            &mut y,
            format!("workers busy {} / {}", s.busy_workers, s.max_workers),
            Tone::Text,
        );

        // 3. GPU.
        section(&mut items, &mut y, "GPU");
        row(
            &mut items,
            &mut y,
            format!(
                "busy {} (estimate), frame p50 {}",
                pct(s.gpu_busy_percent),
                ms(s.gpu_frame_ms_p50)
            ),
            Tone::Text,
        );
        let over = matches!(
            (s.gpu_memory_bytes, s.gpu_budget_bytes),
            (Some(m), Some(b)) if b > 0 && (m as f64) > (b as f64) * 0.9
        );
        row(
            &mut items,
            &mut y,
            format!(
                "memory {} / {} MB",
                mb(s.gpu_memory_bytes),
                mb(s.gpu_budget_bytes)
            ),
            if over { Tone::Bad } else { Tone::Text },
        );

        // 4. Frames.
        section(&mut items, &mut y, "Frames");
        row(
            &mut items,
            &mut y,
            format!(
                "{} fps, jank {} of {}",
                opt(s.fps, 1),
                s.jank_frames,
                s.frames
            ),
            Tone::Text,
        );
        row(
            &mut items,
            &mut y,
            format!(
                "p50 {}  p95 {}  p99 {}",
                ms_bare(s.frame_ms.p50),
                ms_bare(s.frame_ms.p95),
                ms(s.frame_ms.p99)
            ),
            Tone::Text,
        );
        self.sparkline(&mut items, s, x, y + 2.0, inner);
        y += self.theme().spark_height + 4.0;

        // 5. Actions.
        section(&mut items, &mut y, "Actions");
        row(
            &mut items,
            &mut y,
            format!(
                "latency p50 {}  p95 {}",
                ms_bare(s.action_latency_ms.p50),
                ms(s.action_latency_ms.p95)
            ),
            Tone::Text,
        );
        row(
            &mut items,
            &mut y,
            format!("between p50 {}", ms(s.time_between_actions_ms.p50)),
            Tone::Text,
        );

        // 6. Queues table.
        section(&mut items, &mut y, "Queues");
        let cols = [0.0, 96.0, 150.0, 206.0, 262.0];
        for (head, col) in ["name", "depth", "/s", "wait95", "job95"].iter().zip(cols) {
            items.push(Item::Text {
                x: x + col,
                baseline: y + line * 0.75,
                text: (*head).to_owned(),
                tone: Tone::Muted,
                role: TypeRole::BodySmall,
                weight: 0,
            });
        }
        y += line;
        if s.queues.is_empty() {
            row(&mut items, &mut y, "no queues".to_owned(), Tone::Muted);
        }
        for q in &s.queues {
            let tone = if q.stalled {
                Tone::Bad
            } else {
                match q.status {
                    Health::Ok => Tone::Text,
                    Health::Warn => Tone::Warn,
                    Health::Bad => Tone::Bad,
                }
            };
            let depth = match q.capacity {
                Some(c) => format!("{}/{}", q.depth, c),
                None => q.depth.to_string(),
            };
            let cells = [
                truncate(q.name, 13),
                depth,
                opt(q.throughput_per_s, 1),
                opt(q.wait_p95_ms, 1),
                opt(q.job_ms.p95, 1),
            ];
            for (cell, col) in cells.into_iter().zip(cols) {
                items.push(Item::Text {
                    x: x + col,
                    baseline: y + line * 0.75,
                    text: cell,
                    tone,
                    role: TypeRole::BodySmall,
                    weight: 0,
                });
            }
            let dot = 8.0;
            let dot_tone = match (q.stalled, q.status) {
                (true, _) | (_, Health::Bad) => Tone::Bad,
                (_, Health::Warn) => Tone::Warn,
                _ => Tone::Good,
            };
            items.push(Item::Rect {
                rect: LayoutRect::new(x + inner - dot, y + (line - dot) / 2.0, dot, dot),
                tone: dot_tone,
                radius: dot / 2.0,
                alpha: 0xFF00_0000,
            });
            y += line;
        }

        // 7. Issues.
        section(&mut items, &mut y, "Issues");
        if s.issues.is_empty() {
            row(&mut items, &mut y, "none".to_owned(), Tone::Muted);
        }
        for issue in s.issues.iter().rev().take(MAX_ISSUES) {
            let tone = match issue.severity {
                Severity::Debug | Severity::Info => Tone::Muted,
                Severity::Warn => Tone::Warn,
                Severity::Error | Severity::Critical => Tone::Bad,
            };
            row(
                &mut items,
                &mut y,
                format!(
                    "{} {}: {}",
                    issue.severity.as_str(),
                    issue.code,
                    issue.message
                ),
                tone,
            );
        }

        (items, y - y0 + self.theme().padding)
    }

    /// Bar graph of the frame history and the budget line.
    fn sparkline(&self, items: &mut Vec<Item>, s: &Snapshot, x: f32, y: f32, width: f32) {
        let capacity = ((width / SPARK_PITCH) as usize).max(1);
        let skip = s.frame_history.len().saturating_sub(capacity);
        let samples = s.frame_history.iter().skip(skip).copied();
        let top = s
            .frame_history
            .iter()
            .skip(skip)
            .copied()
            .fold(self.budget_ms * 2.0, f64::max)
            .max(f64::EPSILON);
        let base = y + self.theme().spark_height;
        for (i, v) in samples.enumerate() {
            if !v.is_finite() {
                continue;
            }
            let h = ((v / top) as f32 * self.theme().spark_height)
                .clamp(1.0, self.theme().spark_height);
            let tone = if v > self.budget_ms * 2.0 {
                Tone::Bad
            } else if v > self.budget_ms {
                Tone::Warn
            } else {
                Tone::Accent
            };
            items.push(Item::Rect {
                rect: LayoutRect::new(x + i as f32 * SPARK_PITCH, base - h, SPARK_BAR, h),
                tone,
                radius: 0.0,
                alpha: 0xFF00_0000,
            });
        }
        let line_h = ((self.budget_ms / top) as f32 * self.theme().spark_height)
            .clamp(0.0, self.theme().spark_height);
        items.push(Item::Rect {
            rect: LayoutRect::new(x, base - line_h, width, 1.0),
            tone: Tone::Muted,
            radius: 0.0,
            alpha: 0xB000_0000,
        });
    }

    fn panel_rect(&self, viewport: LayoutRect) -> (LayoutRect, Vec<Item>) {
        let width = self.panel_width(viewport);
        let x = viewport.x + viewport.width - width - self.theme().margin;
        let y = viewport.y + self.theme().margin;
        let (items, height) = self.compose(x.max(viewport.x), y, width);
        (LayoutRect::new(x.max(viewport.x), y, width, height), items)
    }

    fn color(theme: &ThemeManager, tone: Tone) -> Argb {
        let scheme = theme.scheme();
        match tone {
            Tone::Text => scheme.on_surface,
            Tone::Muted => scheme.on_surface_variant,
            Tone::Accent | Tone::Good => scheme.primary,
            Tone::Warn => scheme.tertiary,
            Tone::Bad => scheme.error,
        }
    }
}

impl Widget for ObserveHud {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn set_wakeup_notifier(&mut self, wakeup: Arc<dyn Fn() + Send + Sync>) {
        *self.handle.wake.borrow_mut() = Some(wakeup);
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    /// Absolute 1 dp anchor: the parent's flow never changes, and an empty node
    /// would suppress the window overlay.
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        let mut style = FlexDivStyle::col()
            .with_position(iron_engine_core::css::flexbox::LayoutPosition::Absolute)
            .with_width(CssValue::Dp(1.0))
            .with_height(CssValue::Dp(1.0));
        style.inset_left = CssValue::Dp(0.0);
        style.inset_top = CssValue::Dp(0.0);
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        self.handle.is_open()
    }

    fn render_overlay(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.handle.is_open() {
            return;
        }
        let (panel, items) = self.panel_rect(clip);
        let elevation = Elevation::Level3;
        out.push(
            GpuPrimitiveInstance {
                bounds: panel.to_array(),
                clip_bounds: clip.to_array(),
                corner_radii: iron_controls::widget_kit::style::corners(
                    theme,
                    md3_design::tokens::CornerRole::Medium,
                    0.0,
                ),
                bg_color: Argb(
                    (theme.scheme().surface_container_high.0 & 0x00FF_FFFF) | PANEL_ALPHA,
                )
                .to_linear_f32_rgba(),
                ..Default::default()
            }
            .with_elevation(elevation),
        );
        for item in items {
            if let Item::Rect {
                rect,
                tone,
                radius,
                alpha,
            } = item
            {
                out.push(GpuPrimitiveInstance {
                    bounds: rect.to_array(),
                    clip_bounds: panel.to_array(),
                    corner_radii: [radius; 4],
                    bg_color: Argb((Self::color(theme, tone).0 & 0x00FF_FFFF) | alpha)
                        .to_linear_f32_rgba(),
                    ..Default::default()
                });
            }
        }
    }

    fn render_overlay_text(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.handle.is_open() {
            return;
        }
        let (panel, items) = self.panel_rect(clip);
        let bounds = clip.intersect(panel).to_array();
        for item in items {
            if let Item::Text {
                x,
                baseline,
                text,
                tone,
                role,
                weight,
            } = item
            {
                let mut style = self.metrics.type_style(role);
                if weight != 0 {
                    style.weight = weight;
                }
                out.push(TextDrawCommand::styled(
                    text,
                    x,
                    baseline,
                    &style,
                    Self::color(theme, tone).to_linear_f32_rgba(),
                    bounds,
                ));
            }
        }
    }

    fn handle_global_shortcut(&mut self, event: &DomEvent, _: &LayoutBoxes) -> EventResponse {
        if self.handle.is_open() && iron_controls::widget_kit::overlay_core::is_escape(event) {
            self.set_open(false);
            return EventResponse::Consumed;
        }
        EventResponse::Ignored
    }

    fn tick(&mut self, dt: f32) -> bool {
        if !self.handle.is_open() {
            // Drop the stale data so that reopening reads a fresh snapshot.
            self.snapshot = None;
            self.since_refresh_ms = 0.0;
            return false;
        }
        if dt.is_finite() && dt > 0.0 {
            self.since_refresh_ms += f64::from(dt) * 1000.0;
        }
        if self.snapshot.is_none() || self.since_refresh_ms >= self.refresh_ms {
            self.snapshot = Some(self.observer.snapshot());
            self.since_refresh_ms = 0.0;
            self.retained.mark(Dirty::PAINT);
        }
        true
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('~');
    out
}

fn opt(v: Option<f64>, decimals: usize) -> String {
    match v {
        Some(v) if v.is_finite() => format!("{v:.decimals$}"),
        _ => "--".to_owned(),
    }
}

fn pct(v: Option<f64>) -> String {
    match v {
        Some(v) if v.is_finite() => format!("{v:.1}%"),
        _ => "--".to_owned(),
    }
}

fn ms(v: Option<f64>) -> String {
    match v {
        Some(v) if v.is_finite() => format!("{v:.1} ms"),
        _ => "--".to_owned(),
    }
}

fn ms_bare(v: Option<f64>) -> String {
    opt(v, 1)
}

fn mb(v: Option<u64>) -> String {
    match v {
        Some(v) => format!("{:.0}", v as f64 / MEGABYTE),
        None => "--".to_owned(),
    }
}
