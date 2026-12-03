//! `--motion-trace[=page,...]`: records every animation step while a script
//! drives the motion pages, then checks that each animation really moves
//! through intermediate frames.
//!
//! The probe reports the system reduced-motion preference, then forces
//! motion to Normal (the host override, not the gallery toggle), turns the
//! [`motion trace`](iron_engine_ui::core::telemetry::motion) on and runs the
//! script: pages, page tabs, the drawer and clicks/increments on controls
//! found by role and label in the semantic tree (as an assistive technology
//! would). Each step waits [`STEP`]. At the end the steps are grouped into
//! runs (one animation from a start to its target) and measured: frames,
//! distinct values, largest step as a share of the travel, the first step,
//! duration against the ideal at 60 Hz, overshoot, direction changes, dt
//! irregularities and ticks the animation missed. `target/motion-trace.json`
//! holds the summary and runs, `target/motion-trace.csv` every raw step.
//! With `=page,...` only the steps of those pages run.
use iron_engine_ui::core::accessibility::{AccessibilityRole, SemanticAction};
use iron_engine_ui::core::conductor::{MainContext, MainHandle};
use iron_engine_ui::core::telemetry::motion::{self, trace};
use iron_engine_ui::core::widget::WidgetId;
use iron_engine_ui::window::app::host_job;
use iron_engine_ui::window::web_bridge::SemanticsSwitch;
use iron_engine_ui::window::WinitApp;
use iron_gallery_lib::ProbeDriver;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WARM_UP: Duration = Duration::from_secs(4);
/// Time per step: longer than the slowest spring of the gallery to settle.
const STEP: Duration = Duration::from_millis(1300);
/// Ideal frame interval (60 Hz) for the expected frame counts.
const IDEAL_DT: f32 = 1.0 / 60.0;
/// A step larger than this share of the travel is a visible jump.
const JUMP_PCT: f32 = 15.0;
/// Runs moving less than this are noise (state layers settling at 0.001).
const MIN_TRAVEL: f32 = 0.02;

thread_local! {
    static DRIVER: Cell<Option<ProbeDriver>> = const { Cell::new(None) };
    static TREE: RefCell<Vec<Node>> = const { RefCell::new(Vec::new()) };
}

#[derive(Debug, Clone)]
struct Node {
    id: WidgetId,
    role: AccessibilityRole,
    label: String,
    y: f32,
    x: f32,
}

/// Installs the driver and the semantic-tree observer (main thread, before `run`).
pub fn install(app: WinitApp, driver: ProbeDriver) -> (WinitApp, SemanticsSwitch) {
    DRIVER.with(|d| d.set(Some(driver)));
    let switch = SemanticsSwitch::new();
    let app = app.add_semantics_observer(
        switch.clone(),
        Box::new(|tree, _scale| {
            let mut nodes: Vec<Node> = tree
                .nodes
                .values()
                .map(|n| Node {
                    id: n.id,
                    role: n.role,
                    label: n.label.clone().unwrap_or_default(),
                    y: n.bounds.y,
                    x: n.bounds.x,
                })
                .collect();
            nodes.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
            TREE.with(|t| *t.borrow_mut() = nodes);
        }),
    );
    (app, switch)
}

#[derive(Debug, Clone, Copy)]
enum Action {
    Page(&'static str),
    Tab(usize),
    Drawer(bool),
    /// Click the `n`th node (top to bottom) of `role` whose label contains the text.
    Click(AccessibilityRole, &'static str, usize),
    /// One step up on the `n`th node of `role`.
    Increment(AccessibilityRole, usize),
    /// Escape key: closes a dialog, sheet or menu.
    Escape,
}
impl Action {
    fn label(self) -> String {
        match self {
            Action::Page(id) => format!("page:{id}"),
            Action::Tab(i) => format!("tab:{i}"),
            Action::Drawer(open) => format!("drawer:{open}"),
            Action::Click(role, text, n) => format!("click:{role:?}:{text}#{n}"),
            Action::Increment(role, n) => format!("inc:{role:?}#{n}"),
            Action::Escape => "key:escape".into(),
        }
    }
    fn find(role: AccessibilityRole, text: &str, n: usize) -> Option<WidgetId> {
        TREE.with(|t| {
            t.borrow()
                .iter()
                .filter(|x| x.role == role && x.label.contains(text))
                .nth(n)
                .map(|x| x.id)
        })
    }
    /// Runs on the main thread; `false` when the target was not found or ignored.
    fn run(self, app: &mut WinitApp) -> bool {
        match self {
            Action::Page(id) => DRIVER.with(|d| d.get().is_some_and(|d| d.navigate(id))),
            Action::Tab(i) => DRIVER.with(|d| d.get().map(|d| d.tab(i)).is_some()),
            Action::Drawer(open) => DRIVER.with(|d| d.get().map(|d| d.drawer(open)).is_some()),
            Action::Click(role, text, n) => Self::find(role, text, n)
                .is_some_and(|id| app.dispatch_semantic_action(&SemanticAction::Click(id))),
            Action::Increment(role, n) => Self::find(role, "", n)
                .is_some_and(|id| app.dispatch_semantic_action(&SemanticAction::Increment(id))),
            Action::Escape => app.inject_key(27, false),
        }
    }
}

use AccessibilityRole as R;
/// (page, steps on it). Each step waits [`STEP`].
const SCRIPT: &[(&str, &[Action])] = &[
    (
        "springs",
        &[
            Action::Click(R::Button, "Move / reverse target", 0),
            Action::Click(R::Button, "Move / reverse target", 0),
            Action::Click(R::Button, "Slow Spatial", 0),
            Action::Click(R::Button, "Move / reverse target", 0),
            Action::Click(R::Button, "Fast Effects", 0),
            Action::Click(R::Button, "Move / reverse target", 0),
        ],
    ),
    (
        "curves",
        &[
            Action::Click(R::Button, "Move / reverse target", 0),
            Action::Click(R::Button, "Standard", 0),
            Action::Click(R::Button, "Move / reverse target", 0),
            Action::Click(R::Button, "Target 25%", 0),
        ],
    ),
    (
        "morph",
        &[
            Action::Click(R::Button, "Move / reverse target", 0),
            Action::Click(R::Button, "Move / reverse target", 0),
        ],
    ),
    ("ripple", &[Action::Click(R::Button, "", 0)]),
    (
        "carousel",
        &[
            Action::Click(R::Button, "Next", 0),
            Action::Click(R::Button, "Next", 0),
            Action::Click(R::Button, "Previous", 0),
        ],
    ),
    (
        "transitions",
        &[
            Action::Click(R::Switch, "", 0),
            Action::Click(R::Switch, "", 0),
            Action::Click(R::CheckBox, "", 0),
            Action::Click(R::CheckBox, "", 0),
            Action::Click(R::Button, "Press", 0),
        ],
    ),
    (
        "selection",
        &[
            Action::Click(R::Switch, "", 0),
            Action::Click(R::CheckBox, "", 0),
            Action::Click(R::Switch, "", 1),
        ],
    ),
    (
        "inputs",
        &[
            Action::Increment(R::Slider, 0),
            Action::Click(R::Button, "Increase", 0),
        ],
    ),
    (
        "tabs",
        &[
            Action::Click(R::Tab, "", 1),
            Action::Click(R::Tab, "", 2),
            Action::Click(R::Tab, "", 0),
        ],
    ),
    (
        "navigation",
        &[Action::Click(R::Tab, "", 1), Action::Click(R::Tab, "", 0)],
    ),
    ("progress_expressive", &[]),
    (
        "fab_toolbar",
        &[Action::Click(R::Button, "Create", 0), Action::Escape],
    ),
    (
        "modal",
        &[Action::Click(R::Button, "Open dialog", 0), Action::Escape],
    ),
    (
        "bottom_sheet",
        &[
            Action::Click(R::Button, "Open modal", 0),
            Action::Escape,
            Action::Click(R::Button, "Expand standard", 0),
        ],
    ),
    (
        "side_sheet",
        &[
            Action::Click(R::Button, "Filters (modal)", 0),
            Action::Escape,
        ],
    ),
    (
        "navigation_modal",
        &[Action::Click(R::Button, "Open drawer", 0), Action::Escape],
    ),
    ("buttons", &[Action::Drawer(false), Action::Drawer(true)]),
    (
        "home",
        &[Action::Tab(1), Action::Tab(0), Action::Page("springs")],
    ),
];

/// One executed step: what ran, when (trace clock) and whether it took effect.
#[derive(Debug, Clone)]
struct Done {
    label: String,
    t_ms: f64,
    ok: bool,
    /// Labels of the buttons, tabs and toggles on screen (page steps only):
    /// what the script can target.
    controls: Vec<String>,
}

#[derive(Debug, Default)]
struct Shared {
    os_reduced: Option<bool>,
    host_reduced_before: bool,
    done: Vec<Done>,
    trace: Option<trace::MotionTrace>,
}

#[derive(Debug)]
pub struct MotionTraceReport {
    shared: Arc<Mutex<Shared>>,
}

fn controls_on_screen() -> Vec<String> {
    TREE.with(|t| {
        t.borrow()
            .iter()
            .filter(|n| {
                matches!(
                    n.role,
                    R::Button | R::Tab | R::Switch | R::CheckBox | R::RadioButton | R::Slider
                ) && n.y >= 0.0
            })
            .map(|n| format!("{:?}:{}", n.role, n.label))
            .collect()
    })
}

/// Starts the probe. `pages` limits the script to those pages (empty: all).
pub fn start(main: MainHandle, switch: SemanticsSwitch, pages: Vec<String>) -> MotionTraceReport {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let slot = shared.clone();
    let mut script: Vec<(&'static str, Vec<Action>)> = SCRIPT
        .iter()
        .filter(|(page, _)| pages.is_empty() || pages.iter().any(|p| p == page))
        .map(|(page, steps)| (*page, steps.to_vec()))
        .collect();
    if script.is_empty() {
        script.push(("springs", vec![]));
    }
    iron_engine_ui::core::conductor::spawn_dedicated("iron-gallery-motion-trace", move || {
        std::thread::sleep(WARM_UP);
        let s = slot.clone();
        let _ = main.post(host_job(move |app| {
            let os = iron_engine_ui::platform::shared()
                .preferences
                .read()
                .ok()
                .and_then(|p| p.reduced_motion);
            if let Ok(mut s) = s.lock() {
                s.os_reduced = os;
                s.host_reduced_before = app.theme().reduced_motion();
            }
            // Forced Normal: the probe measures motion, whatever the system says.
            app.set_reduced_motion(false);
            trace::set_enabled(true);
            app.request_redraw();
        }));
        std::thread::sleep(Duration::from_millis(500));
        for (page, steps) in script {
            let mut all = vec![Action::Page(page)];
            all.extend(steps);
            for action in all {
                if matches!(action, Action::Click(..) | Action::Increment(..)) {
                    // Fresh semantic tree for the lookup, built for one
                    // frame only: kept on, it costs every measured frame.
                    let sw = switch.clone();
                    let _ = main.post(move |ctx| {
                        sw.set(true);
                        ctx.request_redraw();
                    });
                    std::thread::sleep(Duration::from_millis(150));
                    switch.set(false);
                    std::thread::sleep(Duration::from_millis(50));
                }
                let s = slot.clone();
                let _ = main.post(host_job(move |app| {
                    let t_ms = motion::now_ms();
                    let ok = action.run(app);
                    app.request_redraw();
                    if let Ok(mut s) = s.lock() {
                        s.done.push(Done {
                            label: action.label(),
                            t_ms,
                            ok,
                            controls: Vec::new(),
                        });
                    }
                }));
                std::thread::sleep(STEP);
                if matches!(action, Action::Page(_)) {
                    let sw = switch.clone();
                    let _ = main.post(move |ctx| {
                        sw.set(true);
                        ctx.request_redraw();
                    });
                    std::thread::sleep(Duration::from_millis(150));
                    switch.set(false);
                    let s = slot.clone();
                    let _ = main.post(host_job(move |_| {
                        let controls = controls_on_screen();
                        if let Ok(mut s) = s.lock() {
                            if let Some(last) = s
                                .done
                                .iter_mut()
                                .rev()
                                .find(|d| d.label.starts_with("page:"))
                            {
                                last.controls = controls;
                            }
                        }
                    }));
                }
            }
        }
        let s = slot.clone();
        let _ = main.post(host_job(move |app| {
            trace::set_enabled(false);
            if let Ok(mut s) = s.lock() {
                s.trace = Some(trace::take());
            }
            app.request_exit();
        }));
    })
    .ok();
    MotionTraceReport { shared }
}

fn short(name: &str) -> &str {
    let base = name.split('<').next().unwrap_or(name);
    base.rsplit("::").next().unwrap_or(base)
}

/// Frames a spring with these parameters needs at 60 Hz from rest at
/// `start` to `target` (and the overshoot it makes, in % of the travel).
fn ideal_spring(start: f32, target: f32, stiffness: f32, damping: f32) -> (usize, f32) {
    let mut s = iron_engine_ui::design::motion::SpringSolver::new(
        start,
        iron_engine_ui::design::motion::SpringPreset::DefaultSpatial,
    );
    s.stiffness = stiffness;
    s.damping_ratio = damping;
    s.set_target(target);
    let travel = (target - start).abs().max(f32::EPSILON);
    let dir = (target - start).signum();
    let mut frames = 0;
    let mut over = 0.0f32;
    while frames < 2000 && s.step(IDEAL_DT) {
        frames += 1;
        over = over.max((s.position - target) * dir / travel * 100.0);
    }
    (frames + 1, over)
}

#[derive(Debug, Clone)]
struct Run {
    key: usize,
    kind: &'static str,
    owner: String,
    step: String,
    first_tick: u64,
    start_ms: f64,
    frames: usize,
    distinct: usize,
    start: f32,
    target: f32,
    end: f32,
    travel: f32,
    first_step_pct: f32,
    max_step_pct: f32,
    first_dt_ms: f32,
    max_dt_ms: f32,
    min_dt_ms: f32,
    clamped_dt: usize,
    duration_ms: f64,
    ideal_frames: usize,
    overshoot_pct: f32,
    ideal_overshoot_pct: f32,
    replay_deviation_pct: f32,
    replay_max_step_pct: f32,
    median_dt_ms: f32,
    short_ticks: usize,
    direction_changes: usize,
    missed_ticks: u64,
    settled: bool,
    reduced: bool,
    from_rest: bool,
    flags: Vec<&'static str>,
}

fn build_runs(t: &trace::MotionTrace, done: &[Done]) -> Vec<Run> {
    let tick_ms: HashMap<u64, (f64, bool)> = t
        .ticks
        .iter()
        .map(|m| (m.tick, (m.t_ms, m.reduced_motion)))
        .collect();
    let mut by_key: HashMap<usize, Vec<&trace::MotionStep>> = HashMap::new();
    let mut order: Vec<usize> = Vec::new();
    for s in &t.steps {
        let e = by_key.entry(s.key).or_insert_with(|| {
            order.push(s.key);
            Vec::new()
        });
        e.push(s);
    }
    let mut runs = Vec::new();
    for key in order {
        let Some(steps) = by_key.get(&key) else {
            continue;
        };
        let mut chunks: Vec<Vec<&trace::MotionStep>> = Vec::new();
        let mut prev: Option<&trace::MotionStep> = None;
        for s in steps.iter().copied() {
            let split = prev.is_none_or(|p| {
                !p.active
                    || (p.target - s.target).abs() > 1e-5
                    || p.kind != s.kind
                    || s.tick > p.tick + 30
            });
            if split {
                chunks.push(Vec::new());
            }
            if let Some(c) = chunks.last_mut() {
                c.push(s);
            }
            prev = Some(s);
        }
        let mut prev_end_active = false;
        for c in chunks {
            let (Some(first), Some(last)) = (c.first(), c.last()) else {
                continue;
            };
            let from_rest = !prev_end_active;
            prev_end_active = last.active;
            let start = first.from;
            let target = first.target;
            let travel = (target - start).abs();
            if travel < MIN_TRAVEL {
                continue;
            }
            let dir = (target - start).signum();
            let pct = |d: f32| d.abs() / travel * 100.0;
            let max_step_pct = c.iter().map(|s| pct(s.value - s.from)).fold(0.0, f32::max);
            let mut vals: Vec<i64> = c.iter().map(|s| (s.value * 1e4).round() as i64).collect();
            vals.dedup();
            let mut dirs = 0;
            let mut last_sign = 0.0f32;
            for s in &c {
                let d = s.value - s.from;
                if d.abs() > travel * 1e-3 {
                    let sg = d.signum();
                    if last_sign != 0.0 && sg != last_sign {
                        dirs += 1;
                    }
                    last_sign = sg;
                }
            }
            let overshoot = c
                .iter()
                .map(|s| (s.value - target) * dir / travel * 100.0)
                .fold(0.0, f32::max);
            let dts: Vec<f32> = c.iter().map(|s| s.dt * 1000.0).collect();
            let mut missed = 0;
            for w in c.windows(2) {
                if let [a, b] = w {
                    missed += b.tick.saturating_sub(a.tick + 1);
                }
            }
            let t0 = tick_ms.get(&first.tick).map_or(0.0, |x| x.0);
            let t1 = tick_ms.get(&last.tick).map_or(t0, |x| x.0);
            let reduced = c.iter().any(|s| tick_ms.get(&s.tick).is_some_and(|x| x.1));
            let (ideal_frames, ideal_over) = match first.kind {
                trace::StepKind::Spring => ideal_spring(start, target, first.a, first.b),
                trace::StepKind::Tween => ((first.a / IDEAL_DT).ceil().max(1.0) as usize, 0.0),
                trace::StepKind::Ripple => {
                    let secs = if first.b > 2.0 { 0.150 } else { 0.225 };
                    ((secs / IDEAL_DT).ceil() as usize, 0.0)
                }
            };
            // Replay: the same spring from rest at `start`, stepped with the
            // recorded dts. A correct run follows it exactly; a deviation
            // means state was lost or reset mid-flight. Its largest step is
            // what this refresh rate allows, the yardstick for a jump.
            let (replay_dev, replay_max_step) =
                if first.kind == trace::StepKind::Spring && from_rest {
                    let mut s = iron_engine_ui::design::motion::SpringSolver::new(
                        start,
                        iron_engine_ui::design::motion::SpringPreset::DefaultSpatial,
                    );
                    s.stiffness = first.a;
                    s.damping_ratio = first.b;
                    s.set_target(target);
                    let mut dev = 0.0f32;
                    let mut big = 0.0f32;
                    for x in &c {
                        let before = s.position;
                        s.step(x.dt);
                        big = big.max(pct(s.position - before));
                        dev = dev.max(pct(s.position - x.value));
                    }
                    (dev, big)
                } else {
                    (0.0, max_step_pct)
                };
            let mut sorted = dts.clone();
            sorted.sort_by(f32::total_cmp);
            let median_dt = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
            // A tick far shorter than the refresh, before the last step: two
            // frames almost alike, the motion stalls for one refresh.
            let short_ticks = dts
                .iter()
                .take(dts.len().saturating_sub(1))
                .filter(|d| **d < median_dt * 0.25)
                .count();
            let step = done
                .iter()
                .rev()
                .find(|d| d.t_ms <= t0)
                .map_or_else(|| "(start)".to_owned(), |d| d.label.clone());
            let mut flags = Vec::new();
            let settled = !last.active;
            if !reduced && settled && c.len() <= 2 && ideal_frames > 3 {
                flags.push("SALTO_AO_ALVO");
            }
            // Jumps are judged against what the same motion does at this
            // refresh rate (a 32 Hz display halves the frames of a 60 Hz one).
            if from_rest && first.dt * 1000.0 > median_dt * 1.5 + 1.0 && ideal_frames > 3 {
                flags.push("PRIMEIRO_DT_LONGO");
            }
            if max_step_pct > JUMP_PCT
                && max_step_pct > replay_max_step * 1.25 + 2.0
                && ideal_frames > 6
            {
                flags.push("PASSO_GRANDE");
            }
            if short_ticks > 0 {
                flags.push("TICK_CURTO");
            }
            if replay_dev > 2.0 {
                flags.push("DESVIO_DA_MOLA");
            }
            if missed > 0 {
                flags.push("TICKS_PERDIDOS");
            }
            if dts.iter().any(|d| *d >= 49.0) {
                flags.push("DT_LIMITADO");
            }
            let at_refresh =
                (ideal_frames as f32 * IDEAL_DT * 1000.0 / median_dt.max(1.0)) as usize;
            if settled && c.len() * 2 < at_refresh && at_refresh > 6 {
                flags.push("CURTO_DEMAIS");
            }
            if overshoot > ideal_over + 5.0 {
                flags.push("OVERSHOOT_EXTRA");
            }
            runs.push(Run {
                key,
                kind: first.kind.name(),
                owner: short(first.owner).to_owned(),
                step,
                first_tick: first.tick,
                start_ms: t0,
                frames: c.len(),
                distinct: vals.len(),
                start,
                target,
                end: last.value,
                travel,
                first_step_pct: pct(first.value - first.from),
                max_step_pct,
                first_dt_ms: dts.first().copied().unwrap_or(0.0),
                max_dt_ms: dts.iter().copied().fold(0.0, f32::max),
                min_dt_ms: dts.iter().copied().fold(f32::INFINITY, f32::min),
                clamped_dt: dts.iter().filter(|d| **d >= 49.0).count(),
                duration_ms: t1 - t0 + f64::from(dts.first().copied().unwrap_or(0.0)),
                ideal_frames,
                overshoot_pct: overshoot,
                ideal_overshoot_pct: ideal_over,
                replay_deviation_pct: replay_dev,
                replay_max_step_pct: replay_max_step,
                median_dt_ms: median_dt,
                short_ticks,
                direction_changes: dirs,
                missed_ticks: missed,
                settled,
                reduced,
                from_rest,
                flags,
            });
        }
    }
    runs.sort_by(|a, b| a.start_ms.total_cmp(&b.start_ms));
    runs
}

fn stats(values: &mut [f64]) -> String {
    values.sort_by(f64::total_cmp);
    let p = |q: f64| -> f64 {
        if values.is_empty() {
            return 0.0;
        }
        let i = ((q / 100.0) * (values.len() - 1) as f64).round() as usize;
        values.get(i).copied().unwrap_or(0.0)
    };
    format!(
        "{{\"n\": {}, \"min\": {:.2}, \"p50\": {:.2}, \"p95\": {:.2}, \"max\": {:.2}}}",
        values.len(),
        values.first().copied().unwrap_or(0.0),
        p(50.0),
        p(95.0),
        values.last().copied().unwrap_or(0.0)
    )
}

impl MotionTraceReport {
    pub fn finish(self) -> Result<(), Box<dyn std::error::Error>> {
        let shared = std::mem::take(
            &mut *self
                .shared
                .lock()
                .map_err(|_| "motion probe state poisoned")?,
        );
        let t = shared
            .trace
            .ok_or("the window was closed before the motion probe ended")?;
        let runs = build_runs(&t, &shared.done);
        let mut tick_dt: Vec<f64> = t.ticks.iter().map(|m| f64::from(m.dt) * 1000.0).collect();
        let clamped_ticks = t.ticks.iter().filter(|m| m.dt >= 0.049).count();
        let reduced_ticks = t.ticks.iter().filter(|m| m.reduced_motion).count();
        let mut present_gaps: Vec<f64> = t
            .presents_ms
            .windows(2)
            .filter_map(|w| match w {
                [a, b] => Some(b - a),
                _ => None,
            })
            .filter(|g| *g < 200.0)
            .collect();
        // Keys stepped at most twice in all: state recreated each frame.
        let mut per_key: HashMap<usize, (usize, &'static str)> = HashMap::new();
        for s in &t.steps {
            let e = per_key.entry(s.key).or_insert((0, s.owner));
            e.0 += 1;
        }
        let mut churn: HashMap<String, (usize, usize)> = HashMap::new();
        for (n, owner) in per_key.values() {
            let e = churn.entry(short(owner).to_owned()).or_default();
            e.1 += 1;
            if *n <= 2 {
                e.0 += 1;
            }
        }
        let mut churn: Vec<(String, (usize, usize))> = churn.into_iter().collect();
        churn.sort_by_key(|c| std::cmp::Reverse(c.1 .0));
        let flagged = runs.iter().filter(|r| !r.flags.is_empty()).count();
        let mut flag_counts: HashMap<&str, usize> = HashMap::new();
        for r in &runs {
            for f in &r.flags {
                *flag_counts.entry(f).or_default() += 1;
            }
        }
        let mut flag_counts: Vec<_> = flag_counts.into_iter().collect();
        flag_counts.sort();

        let mut j = String::new();
        let _ = writeln!(j, "{{\n  \"schema\": \"iron-motion-trace/1\",");
        let _ = writeln!(
            j,
            "  \"os_reduced_motion\": {},\n  \"host_reduced_motion_before\": {},\n  \"forced_motion\": \"normal\",",
            shared.os_reduced.map_or("null".to_owned(), |b| b.to_string()),
            shared.host_reduced_before
        );
        let _ = writeln!(
            j,
            "  \"ticks\": {},\n  \"ticks_reduced_motion\": {},\n  \"ticks_dt_clamped_50ms\": {},\n  \"tick_dt_ms\": {},\n  \"present_interval_ms\": {},\n  \"steps\": {},\n  \"dropped\": {},\n  \"runs\": {},\n  \"runs_flagged\": {},",
            t.ticks.len(),
            reduced_ticks,
            clamped_ticks,
            stats(&mut tick_dt),
            stats(&mut present_gaps),
            t.steps.len(),
            t.dropped,
            runs.len(),
            flagged
        );
        let _ = writeln!(
            j,
            "  \"flags\": {{{}}},",
            flag_counts
                .iter()
                .map(|(k, v)| format!("{}: {v}", iron_engine_runtime::common::json::quote(k)))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let _ = writeln!(
            j,
            "  \"short_lived_keys_by_owner\": {{{}}},",
            churn
                .iter()
                .map(|(k, (short, all))| format!(
                    "{}: [{short}, {all}]",
                    iron_engine_runtime::common::json::quote(k)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let _ = writeln!(j, "  \"script\": [");
        let rows: Vec<String> = shared
            .done
            .iter()
            .map(|d| {
                format!(
                    "    {{\"step\": {}, \"t_ms\": {:.1}, \"ok\": {}, \"controls\": [{}]}}",
                    iron_engine_runtime::common::json::quote(&d.label),
                    d.t_ms,
                    d.ok,
                    d.controls
                        .iter()
                        .map(|c| iron_engine_runtime::common::json::quote(c))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
            .collect();
        let _ = writeln!(j, "{}\n  ],\n  \"animations\": [", rows.join(",\n"));
        let rows: Vec<String> = runs
            .iter()
            .map(|r| {
                format!(
                    "    {{\"step\": {}, \"owner\": {}, \"kind\": \"{}\", \"key\": {}, \"tick\": {}, \"start_ms\": {:.1}, \"from_rest\": {}, \"start\": {:.4}, \"target\": {:.4}, \"end\": {:.4}, \"travel\": {:.4}, \"frames\": {}, \"ideal_frames_60hz\": {}, \"distinct_values\": {}, \"duration_ms\": {:.1}, \"first_step_pct\": {:.1}, \"max_step_pct\": {:.1}, \"first_dt_ms\": {:.2}, \"min_dt_ms\": {:.2}, \"max_dt_ms\": {:.2}, \"dt_clamped\": {}, \"overshoot_pct\": {:.1}, \"ideal_overshoot_pct\": {:.1}, \"replay_deviation_pct\": {:.2}, \"replay_max_step_pct\": {:.1}, \"median_dt_ms\": {:.2}, \"short_ticks\": {}, \"direction_changes\": {}, \"missed_ticks\": {}, \"settled\": {}, \"reduced_motion\": {}, \"flags\": [{}]}}",
                    iron_engine_runtime::common::json::quote(&r.step),
                    iron_engine_runtime::common::json::quote(&r.owner),
                    r.kind,
                    r.key,
                    r.first_tick,
                    r.start_ms,
                    r.from_rest,
                    r.start,
                    r.target,
                    r.end,
                    r.travel,
                    r.frames,
                    r.ideal_frames,
                    r.distinct,
                    r.duration_ms,
                    r.first_step_pct,
                    r.max_step_pct,
                    r.first_dt_ms,
                    if r.min_dt_ms.is_finite() { r.min_dt_ms } else { 0.0 },
                    r.max_dt_ms,
                    r.clamped_dt,
                    r.overshoot_pct,
                    r.ideal_overshoot_pct,
                    r.replay_deviation_pct,
                    r.replay_max_step_pct,
                    r.median_dt_ms,
                    r.short_ticks,
                    r.direction_changes,
                    r.missed_ticks,
                    r.settled,
                    r.reduced,
                    r.flags
                        .iter()
                        .map(|f| iron_engine_runtime::common::json::quote(f))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
            .collect();
        let _ = writeln!(j, "{}\n  ]\n}}", rows.join(",\n"));

        let mut csv = String::from(
            "tick,t_ms,tick_dt_ms,reduced,key,kind,owner,dt_ms,from,value,target,velocity,active,a,b\n",
        );
        let tick_ms: HashMap<u64, &trace::TickMark> = t.ticks.iter().map(|m| (m.tick, m)).collect();
        for s in &t.steps {
            let m = tick_ms.get(&s.tick);
            let _ = writeln!(
                csv,
                "{},{:.3},{:.3},{},{},{},{},{:.3},{},{},{},{},{},{},{}",
                s.tick,
                m.map_or(0.0, |m| m.t_ms),
                m.map_or(0.0, |m| m.dt * 1000.0),
                m.is_some_and(|m| m.reduced_motion),
                s.key,
                s.kind.name(),
                short(s.owner),
                s.dt * 1000.0,
                s.from,
                s.value,
                s.target,
                s.velocity,
                s.active,
                s.a,
                s.b
            );
        }

        println!(
            "Motion: OS reduced={:?}, host before={}, forced Normal; ticks {}, steps {}, runs {}, flagged {}",
            shared.os_reduced,
            shared.host_reduced_before,
            t.ticks.len(),
            t.steps.len(),
            runs.len(),
            flagged
        );
        for r in &runs {
            println!(
                "{:<34} {:<22} {:<6} frames {:>3}/{:>3} distinct {:>3} 1st {:>5.1}% max {:>5.1}% dt1 {:>5.1} ms dur {:>6.0} ms over {:>4.1}% {}",
                r.step,
                r.owner,
                r.kind,
                r.frames,
                r.ideal_frames,
                r.distinct,
                r.first_step_pct,
                r.max_step_pct,
                r.first_dt_ms,
                r.duration_ms,
                r.overshoot_pct,
                r.flags.join(",")
            );
        }
        let dir = std::env::current_dir()?.join("target");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("motion-trace.json"), j)?;
        std::fs::write(dir.join("motion-trace.csv"), csv)?;
        println!("Report written to target/motion-trace.json and target/motion-trace.csv");
        if t.steps.is_empty() {
            return Err("no animation step recorded".into());
        }
        Ok(())
    }
}
