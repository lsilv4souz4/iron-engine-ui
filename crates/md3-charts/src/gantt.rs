//! Gantt: tasks in rows (top to bottom) on a time axis
//! (UTC seconds), with optional progress, milestones (start = end, diamond) and
//! optional dependencies (arrows from the end of the predecessor to the start of the
//! successor).

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::{CanvasColor, Path2D};
use md3_design::color::Argb;

use crate::plot::{
    count_phrase, extent, palette_color, pct, DataTable, DrawCtx, Md3Plot, PlotAxes, PlotAxis,
    PlotScales, PlotSpec, TableValue,
};
use crate::scale::format_datetime_in;

const DAY: f64 = 86_400.0;

/// A task.
#[derive(Debug, Clone, PartialEq)]
pub struct GanttTask {
    /// Displayed name of the task.
    pub name: String,
    /// Start and end in UTC seconds.
    pub start: f64,
    /// End in UTC seconds; equal to the start in milestones.
    pub end: f64,
    /// Completed fraction (0 to 1).
    pub progress: Option<f64>,
    /// Indices of the predecessor tasks.
    pub depends_on: Vec<usize>,
    /// Categorical color (palette index).
    pub color: usize,
}

impl GanttTask {
    /// Task with a name and an interval; `end` never falls before `start`.
    pub fn new(name: impl Into<String>, start: f64, end: f64) -> Self {
        Self {
            name: name.into(),
            start,
            end: end.max(start),
            progress: None,
            depends_on: Vec::new(),
            color: 0,
        }
    }

    /// Completed fraction, clamped to 0..=1; non-finite values remove the progress.
    pub fn with_progress(mut self, progress: f64) -> Self {
        self.progress = progress.is_finite().then_some(progress.clamp(0.0, 1.0));
        self
    }

    /// Sets the indices of the predecessor tasks.
    pub fn with_dependencies(mut self, depends_on: Vec<usize>) -> Self {
        self.depends_on = depends_on;
        self
    }

    /// Sets the palette index used for the bar color.
    pub fn with_color(mut self, color: usize) -> Self {
        self.color = color;
        self
    }

    /// True when the task has no duration (end equal to or before the start).
    pub fn is_milestone(&self) -> bool {
        self.end <= self.start
    }

    /// The interval as drawn. The fields are public, so the
    /// constructor's clamps can be bypassed: an `end` before the `start`
    /// (or not finite) is a milestone at the start; `None` when the start is
    /// not finite (nothing is drawn).
    fn span(&self) -> Option<(f64, f64)> {
        let end = if self.end > self.start {
            self.end
        } else {
            self.start
        };
        (self.start.is_finite() && end.is_finite()).then_some((self.start, end))
    }

    /// The progress as drawn, in `0..=1` (`Some(3.0)` drew past
    /// the bar).
    fn done(&self) -> Option<f64> {
        self.progress
            .filter(|p| p.is_finite())
            .map(|p| p.clamp(0.0, 1.0))
    }
}

/// Gantt data.
#[derive(Debug, Clone, PartialEq)]
pub struct Gantt {
    tasks: Vec<GanttTask>,
}

/// Gantt (ver [`Gantt`]).
pub type Md3Gantt = Md3Plot<Gantt>;

impl Gantt {
    /// Gantt chart from the tasks.
    pub fn new(tasks: Vec<GanttTask>) -> Self {
        Self { tasks }
    }

    /// The tasks, in row order.
    pub fn tasks(&self) -> &[GanttTask] {
        &self.tasks
    }

    fn bar(&self, sc: &PlotScales, i: usize, p: f32) -> Option<LayoutRect> {
        let t = self.tasks.get(i)?;
        let (start, end) = t.span()?;
        let (y, h) = sc.y.band(i);
        let bh = (h * 0.6).min(28.0);
        let x0 = sc.x.map(start);
        let x1 = sc.x.map(end);
        // On an axis that runs from the right the bar grows from its
        // start to the left.
        let w = ((x1 - x0).abs() * p).max(0.0);
        let x = if x1 < x0 { x0 - w } else { x0 };
        Some(LayoutRect::new(x, y + (h - bh) * 0.5, w, bh))
    }

    /// The time extent of the drawn tasks.
    fn extent(&self) -> Option<(f64, f64)> {
        extent(
            self.tasks
                .iter()
                .filter_map(GanttTask::span)
                .flat_map(|(s, e)| [s, e]),
        )
    }

    fn deps_text(&self, t: &GanttTask) -> String {
        t.depends_on
            .iter()
            .filter_map(|d| self.tasks.get(*d).map(|x| x.name.clone()))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl Md3Plot<Gantt> {
    /// Gantt from the tasks, with height proportional to the number of rows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn gantt(tasks: Vec<GanttTask>) -> Self {
        let n = tasks.len();
        Self::new(Gantt::new(tasks)).with_height((n as f32 * 32.0 + 96.0).clamp(160.0, 720.0))
    }
}

impl PlotSpec for Gantt {
    fn kind_name(&self) -> &'static str {
        self.kind_name_in(UiStrings::of(Locale::default()))
    }

    fn kind_name_in(&self, strings: &UiStrings) -> &'static str {
        strings.gantt_name
    }

    fn axes(&self) -> PlotAxes {
        let (lo, hi) = self.extent().unwrap_or((0.0, DAY));
        let pad = ((hi * 0.5 - lo * 0.5) * 0.04).max(3600.0);
        PlotAxes {
            x: PlotAxis::Time {
                min: lo - pad,
                max: hi + pad,
            },
            y: PlotAxis::Bands(self.tasks.iter().map(|t| t.name.clone()).collect()),
        }
    }

    fn dims(&self) -> (usize, usize) {
        (self.tasks.len(), 1)
    }

    fn has_item(&self, r: usize, c: usize) -> bool {
        c == 0 && self.tasks.get(r).is_some_and(|t| t.span().is_some())
    }

    fn column_count(&self) -> Option<usize> {
        Some(6)
    }

    fn table(&self) -> DataTable {
        self.table_in(
            &NumberFormat::for_locale(Locale::default()),
            UiStrings::of(Locale::default()),
        )
    }

    fn table_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> DataTable {
        DataTable {
            headers: [
                strings.gantt_task,
                strings.gantt_start,
                strings.gantt_end,
                strings.gantt_days,
                strings.gantt_done,
                strings.gantt_depends,
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
            rows: self
                .tasks
                .iter()
                .map(|t| {
                    let dash = || TableValue::Text("—".into());
                    let (start, end, days) = match t.span() {
                        Some((s, e)) => (
                            TableValue::Text(format_datetime_in(s, strings)),
                            TableValue::Text(format_datetime_in(e, strings)),
                            TableValue::Num((e - s) / DAY),
                        ),
                        None => (dash(), dash(), dash()),
                    };
                    (
                        t.name.clone(),
                        vec![
                            start,
                            end,
                            days,
                            match t.done() {
                                Some(p) => TableValue::Num(p * 100.0),
                                None => TableValue::Text(String::new()),
                            },
                            TableValue::Text(self.deps_text(t)),
                        ],
                    )
                })
                .collect(),
        }
    }

    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String {
        self.item_text_in(r, c, fmt, UiStrings::of(Locale::default()))
    }

    fn item_text_in(&self, r: usize, _c: usize, fmt: &NumberFormat, strings: &UiStrings) -> String {
        let Some(t) = self.tasks.get(r) else {
            return String::new();
        };
        let mut out = match t.span() {
            None => fill(strings.gantt_no_date, &[&t.name]),
            Some((s, e)) if e <= s => fill(
                strings.gantt_milestone,
                &[&t.name, &format_datetime_in(s, strings)],
            ),
            Some((s, e)) => {
                let days = ((e - s) / DAY * 10.0).round() / 10.0;
                // "(1 day)", not "(1 days)".
                let template = if strings.is_singular(days) {
                    strings.gantt_span_one
                } else {
                    strings.gantt_span
                };
                fill(
                    template,
                    &[
                        &t.name,
                        &format_datetime_in(s, strings),
                        &format_datetime_in(e, strings),
                        &fmt.format(days),
                    ],
                )
            }
        };
        if let Some(p) = t.done() {
            out.push_str(&fill(strings.gantt_done_part, &[&pct(fmt, p * 100.0)]));
        }
        let deps = self.deps_text(t);
        if !deps.is_empty() {
            out.push_str(&fill(strings.gantt_depends_part, &[&deps]));
        }
        out
    }

    fn summary(&self, fmt: &NumberFormat) -> String {
        self.summary_in(fmt, UiStrings::of(Locale::default()))
    }

    fn summary_in(&self, _fmt: &NumberFormat, strings: &UiStrings) -> String {
        let (lo, hi) = self.extent().unwrap_or((0.0, 0.0));
        let milestones = self.tasks.iter().filter(|t| t.is_milestone()).count();
        let deps: usize = self.tasks.iter().map(|t| t.depends_on.len()).sum();
        // Each count is a phrase in the singular for one.
        fill(
            strings.gantt_summary_parts,
            &[
                &count_phrase(
                    strings,
                    self.tasks.len(),
                    strings.gantt_tasks_one,
                    strings.gantt_tasks_other,
                ),
                &count_phrase(
                    strings,
                    milestones,
                    strings.gantt_milestones_one,
                    strings.gantt_milestones_other,
                ),
                &format_datetime_in(lo, strings),
                &format_datetime_in(hi, strings),
                &count_phrase(
                    strings,
                    deps,
                    strings.gantt_dependencies_one,
                    strings.gantt_dependencies_other,
                ),
            ],
        )
    }

    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        let p = cx.progress.clamp(0.0, 1.0);
        let sc = cx.scales;
        let ink = CanvasColor::from_argb(cx.theme.scheme().on_surface_variant.0);
        // Dependencies first (under the bars).
        if p >= 1.0 {
            for (i, t) in self.tasks.iter().enumerate() {
                for d in &t.depends_on {
                    let (Some(a), Some(b)) = (self.bar(&sc, *d, 1.0), self.bar(&sc, i, 1.0)) else {
                        continue;
                    };
                    // From the end of `a` to the start of `b`; right
                    // to left the time runs leftwards (`dir` = −1).
                    let dir = if sc.mirror { -1.0 } else { 1.0 };
                    let end = |r: LayoutRect| if sc.mirror { r.x } else { r.x + r.width };
                    let start = |r: LayoutRect| if sc.mirror { r.x + r.width } else { r.x };
                    let (ax, ay) = (end(a), a.y + a.height * 0.5);
                    let (bx, by) = (start(b), b.y + b.height * 0.5);
                    let elbow = ax + 6.0 * dir;
                    let pts = if (bx - 6.0 * dir - elbow) * dir >= 0.0 {
                        vec![(ax, ay), (elbow, ay), (elbow, by), (bx - dir, by)]
                    } else {
                        let mid = (a.y + a.height + b.y) * 0.5;
                        vec![
                            (ax, ay),
                            (elbow, ay),
                            (elbow, mid),
                            (bx - 8.0 * dir, mid),
                            (bx - 8.0 * dir, by),
                            (bx - dir, by),
                        ]
                    };
                    cx.canvas.stroke_polyline(&pts, 1.0, ink);
                    let mut head = Path2D::new();
                    head.move_to(bx, by);
                    head.line_to(bx - 5.0 * dir, by - 3.5);
                    head.line_to(bx - 5.0 * dir, by + 3.5);
                    head.close();
                    cx.canvas.fill_path(&head, ink);
                }
            }
        }
        for (i, t) in self.tasks.iter().enumerate() {
            let Some(b) = self.bar(&sc, i, p) else {
                continue;
            };
            let color = CanvasColor::from_argb(palette_color(cx.theme, t.color).0);
            if t.span().is_some_and(|(s, e)| e <= s) {
                let (x, y, r) = (b.x, b.y + b.height * 0.5, b.height * 0.5 * p);
                let mut d = Path2D::new();
                d.move_to(x, y - r);
                d.line_to(x + r, y);
                d.line_to(x, y + r);
                d.line_to(x - r, y);
                d.close();
                cx.canvas.fill_path(&d, color);
                continue;
            }
            match t.done() {
                Some(done) => {
                    cx.canvas.fill_rect(b, color.with_alpha(0.4));
                    // The done part starts at the task's start (on
                    // the right, right to left).
                    let w = b.width * done as f32;
                    let x = if sc.mirror { b.x + b.width - w } else { b.x };
                    cx.canvas
                        .fill_rect(LayoutRect::new(x, b.y, w, b.height), color);
                }
                None => cx.canvas.fill_rect(b, color),
            }
        }
        self.tasks.len()
    }

    fn anchor(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(f32, f32)> {
        let b = self.bar(sc, r, 1.0)?;
        Some((b.x + b.width * 0.5, b.y + b.height * 0.5))
    }

    fn hit(&self, sc: &PlotScales, _x: f32, y: f32) -> Option<(usize, usize)> {
        let r = sc.y.invert(y) as usize;
        self.has_item(r, 0).then_some((r, 0))
    }

    fn highlight(&self, sc: &PlotScales, r: usize, _c: usize) -> Option<(LayoutRect, f32)> {
        let (y, h) = sc.y.band(r);
        (r < self.tasks.len()).then(|| (LayoutRect::new(sc.plot.x, y, sc.plot.width, h), 0.0))
    }

    fn item_color(&self, theme: &ThemeManager, r: usize, _c: usize) -> Argb {
        palette_color(theme, self.tasks.get(r).map_or(0, |t| t.color))
    }
}
