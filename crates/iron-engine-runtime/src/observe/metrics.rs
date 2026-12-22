//! What the engine measures, as metrics in the model of OpenTelemetry: a name,
//! a unit (UCUM), a kind and points with attributes.
//!
//! Names of the standard are used where it has one (`process.*`); the rest is
//! under `iron.*`. Times are in seconds and sizes in bytes, whatever the API
//! that fed them used. Building the set reads counters that exist anyway: with
//! nobody asking, it costs nothing.
//!
//! ```
//! use iron_engine_runtime::observe::{MetricSet, ObserveConfig, Observer};
//!
//! let mut set = MetricSet::new([("service.name", "my-app".to_owned())]);
//! set.metrics = Observer::new(ObserveConfig::default()).metrics();
//! assert!(set.to_otlp_json().starts_with("{\"resourceMetrics\":["));
//! ```

use super::*;
use crate::common::json::JsonWriter;
use std::borrow::Cow;

/// Upper bounds of the time buckets, in milliseconds. 8.33, 16.7 and 33.3 are
/// the frames of 120, 60 and 30 Hz.
const BOUNDS_MS: [f64; 16] = [
    0.1,
    0.25,
    0.5,
    1.0,
    2.0,
    4.0,
    25.0 / 3.0,
    12.0,
    50.0 / 3.0,
    25.0,
    100.0 / 3.0,
    50.0,
    100.0,
    250.0,
    500.0,
    1000.0,
];

/// How the points of a [`Metric`] add up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetricKind {
    /// A value now; adding two makes no sense (a share, a temperature).
    Gauge,
    /// Only grows since the start.
    Counter,
    /// Grows and shrinks; parts add up to the whole (memory in use).
    UpDownCounter,
    /// How many measurements fell in each range since the start.
    Histogram,
}

impl MetricKind {
    /// The name OpenTelemetry gives it, in lowercase.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gauge => "gauge",
            Self::Counter => "counter",
            Self::UpDownCounter => "updowncounter",
            Self::Histogram => "histogram",
        }
    }
}

/// Measurements since the start, by range.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    /// Upper bound of each range but the last, in the metric's unit.
    pub bounds: Vec<f64>,
    /// Measurements per range: one more than `bounds`.
    pub buckets: Vec<u64>,
    /// Measurements.
    pub count: u64,
    /// Their sum.
    pub sum: f64,
    /// The smallest; `None` without measurements.
    pub min: Option<f64>,
    /// The largest; `None` without measurements.
    pub max: Option<f64>,
    /// Exact percentiles of the last measurements (the observer's window), in
    /// the metric's unit. Not part of the standard's payload.
    pub recent: Percentiles,
}

/// The value of one [`Point`].
#[derive(Clone, Debug, PartialEq)]
pub enum MetricValue {
    /// Of a gauge or a counter.
    Number(f64),
    /// Of a histogram.
    Histogram(Histogram),
}

/// One value of a [`Metric`] and what it is about.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    /// Attributes: name and value.
    pub attributes: Vec<(&'static str, Cow<'static, str>)>,
    /// The value.
    pub value: MetricValue,
}

/// One metric and its points.
#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    /// Name, with dots.
    pub name: &'static str,
    /// Unit in UCUM: `s`, `By`, `1`, or what is counted in braces (`{frame}`).
    pub unit: &'static str,
    /// What it measures.
    pub description: &'static str,
    /// How its points add up.
    pub kind: MetricKind,
    /// The values.
    pub points: Vec<Point>,
}

impl Metric {
    /// A metric without points.
    pub fn new(
        name: &'static str,
        unit: &'static str,
        kind: MetricKind,
        description: &'static str,
    ) -> Self {
        Self {
            name,
            unit,
            description,
            kind,
            points: Vec::new(),
        }
    }

    /// Adds a point without attributes; `None` (not known) adds nothing.
    #[must_use]
    pub fn value(self, value: Option<f64>) -> Self {
        self.point([], value)
    }

    /// Adds a point; `None` (not known) adds nothing.
    #[must_use]
    pub fn point<const N: usize>(
        mut self,
        attributes: [(&'static str, Cow<'static, str>); N],
        value: Option<f64>,
    ) -> Self {
        if let Some(value) = value.filter(|v| v.is_finite()) {
            self.points.push(Point {
                attributes: attributes.to_vec(),
                value: MetricValue::Number(value),
            });
        }
        self
    }

    /// Counts and sizes go out as integers, shares and times as decimals.
    fn is_integer(&self) -> bool {
        self.unit == "By" || self.unit.starts_with('{')
    }
}

/// A time histogram fed in milliseconds; the metric is in seconds.
#[derive(Clone, Debug, Default)]
pub(super) struct TimeHistogram {
    buckets: [u64; BOUNDS_MS.len() + 1],
    count: u64,
    sum_ms: f64,
    range_ms: Option<(f64, f64)>,
}

impl TimeHistogram {
    pub(super) const fn new() -> Self {
        Self {
            buckets: [0; BOUNDS_MS.len() + 1],
            count: 0,
            sum_ms: 0.0,
            range_ms: None,
        }
    }

    pub(super) fn add(&mut self, ms: f64) {
        if !ms.is_finite() {
            return;
        }
        let at = BOUNDS_MS.partition_point(|bound| *bound < ms);
        if let Some(bucket) = self.buckets.get_mut(at) {
            *bucket += 1;
        }
        self.count += 1;
        self.sum_ms += ms;
        let (low, high) = self.range_ms.unwrap_or((ms, ms));
        self.range_ms = Some((low.min(ms), high.max(ms)));
    }

    pub(super) fn point(
        &self,
        attributes: Vec<(&'static str, Cow<'static, str>)>,
        recent: &VecDeque<f64>,
    ) -> Option<Point> {
        let seconds = |ms: f64| ms / 1000.0;
        let p = percentiles(recent.iter());
        (self.count > 0).then(|| Point {
            attributes,
            value: MetricValue::Histogram(Histogram {
                bounds: BOUNDS_MS.iter().copied().map(seconds).collect(),
                buckets: self.buckets.to_vec(),
                count: self.count,
                sum: seconds(self.sum_ms),
                min: self.range_ms.map(|(low, _)| seconds(low)),
                max: self.range_ms.map(|(_, high)| seconds(high)),
                recent: Percentiles {
                    count: p.count,
                    p50: p.p50.map(seconds),
                    p95: p.p95.map(seconds),
                    p99: p.p99.map(seconds),
                    max: p.max.map(seconds),
                },
            }),
        })
    }
}

/// A named duration: its histogram and its last measurements.
pub(super) struct DurationState {
    pub(super) name: &'static str,
    pub(super) histogram: TimeHistogram,
    pub(super) recent: VecDeque<f64>,
}

/// The parts of a layout, in the order they run: the widgets build their
/// nodes, the solver runs (with the texts it measures), the rectangle of every
/// widget is collected, the widgets that depend on theirs adjust, and every
/// widget is handed its final one.
pub const LAYOUT_PARTS: [&str; 5] = ["build", "solve", "geometry", "prepare", "boxes"];

pub(super) fn times(
    name: &'static str,
    description: &'static str,
    points: Vec<Option<Point>>,
) -> Metric {
    Metric {
        points: points.into_iter().flatten().collect(),
        ..Metric::new(name, "s", MetricKind::Histogram, description)
    }
}

impl Observer {
    /// A duration of something rarer than a frame (a window shown, a file
    /// opened), under `iron.operation.duration` with its name. At most 32
    /// names; nothing while recording is off.
    pub fn duration(&self, name: &'static str, duration_ms: f64) {
        self.record(|o, s, _| {
            let at = match s.durations.iter().position(|d| d.name == name) {
                Some(at) => at,
                None if s.durations.len() < 32 => {
                    s.durations.push(DurationState {
                        name,
                        histogram: TimeHistogram::default(),
                        recent: VecDeque::new(),
                    });
                    s.durations.len() - 1
                }
                None => return,
            };
            if let Some(d) = s.durations.get_mut(at) {
                d.histogram.add(duration_ms);
                push_cap(&mut d.recent, o.hist(), duration_ms);
            }
        });
    }

    /// What was recorded since the start or the last [`reset`](Self::reset):
    /// frames, input, GPU time, queues, timers and issues. Metrics without a
    /// measurement are left out.
    pub fn metrics(&self) -> Vec<Metric> {
        use MetricKind::{Counter, UpDownCounter};
        let s = lock(&self.0.state);
        let phase = |name: &'static str, h: &TimeHistogram, recent| {
            h.point(vec![("iron.frame.phase", name.into())], recent)
        };
        let mut list = vec![
            times(
                "iron.frame.duration",
                "CPU time of a frame, from its start to the submission",
                vec![s.frame_hist.point(Vec::new(), &s.frame_ms)],
            ),
            times(
                "iron.frame.phase.duration",
                "CPU time of a frame by phase",
                vec![
                    phase("tick", &s.tick_hist, &s.tick_ms),
                    phase("layout", &s.layout_hist, &s.layout_ms),
                    phase("paint", &s.paint_hist, &s.paint_ms),
                ],
            ),
            times(
                "iron.layout.part.duration",
                "CPU time of a frame's layout by part, for the frames that laid something out",
                LAYOUT_PARTS
                    .into_iter()
                    .zip(&s.layout_part_hists)
                    .zip(&s.layout_parts_ms)
                    .map(|((name, h), recent)| {
                        h.point(vec![("iron.layout.part", name.into())], recent)
                    })
                    .collect(),
            ),
            Metric::new(
                "iron.frame.jank.count",
                "{frame}",
                Counter,
                "Frames over the budget",
            )
            .value((s.frames > 0).then_some(s.jank as f64)),
            times(
                "iron.input.latency",
                "From a user's action to the frame that shows it",
                vec![s.action_hist.point(Vec::new(), &s.action_ms)],
            ),
            times(
                "iron.input.stage.duration",
                "A user's action on its way to the screen, by stage",
                InputStage::ALL
                    .into_iter()
                    .zip(s.stage_hist.iter().zip(&s.stage_ms))
                    .map(|(stage, (h, recent))| {
                        h.point(vec![("iron.input.stage", stage.as_str().into())], recent)
                    })
                    .collect(),
            ),
            times(
                "iron.input.kind.latency",
                "From a user's action to the frame that shows it, by kind of action",
                s.kinds
                    .iter()
                    .map(|k| {
                        k.histogram
                            .point(vec![("iron.input.kind", k.name.into())], &k.recent)
                    })
                    .collect(),
            ),
            Metric::new(
                "iron.input.shared_frame.count",
                "{action}",
                Counter,
                "Actions that waited for a frame another action was already waiting for",
            )
            .value((s.actions > 0).then_some(s.shared_frame as f64)),
            Metric::new(
                "iron.input.mid_frame.count",
                "{action}",
                Counter,
                "Actions the system generated while the app was building a frame",
            )
            .value((s.actions > 0).then_some(s.mid_frame as f64)),
            times(
                "iron.gpu.frame.duration",
                "Time the GPU worked on a frame, by its own clock",
                vec![s.gpu_hist.point(Vec::new(), &s.gpu_ms)],
            ),
            times(
                "iron.timer.lateness",
                "How late timers fired",
                vec![s.timer_hist.point(Vec::new(), &s.timers)],
            ),
            times(
                "iron.operation.duration",
                "Operations rarer than a frame",
                s.durations
                    .iter()
                    .map(|d| {
                        d.histogram
                            .point(vec![("iron.operation.name", d.name.into())], &d.recent)
                    })
                    .collect(),
            ),
        ];
        let mut gpu = Metric::new(
            "iron.gpu.memory.usage",
            "By",
            UpDownCounter,
            "GPU memory the engine asked for, by use",
        );
        gpu = match s.gpu_parts {
            Some(p) => [
                ("images", p.app_textures),
                ("targets", p.offscreen_targets),
                ("glyphs", p.glyph_atlas),
                ("buffers", p.buffers),
            ]
            .into_iter()
            .fold(gpu, |m, (name, bytes)| {
                m.point([("iron.gpu.memory.use", name.into())], Some(bytes as f64))
            }),
            None => gpu.value(s.gpu_mem.map(|v| v as f64)),
        };
        list.push(gpu);
        list.push(
            Metric::new(
                "iron.gpu.memory.limit",
                "By",
                UpDownCounter,
                "GPU memory the system lets the process use",
            )
            .value(s.gpu_budget.map(|v| v as f64)),
        );
        let queue = |name, unit, kind, what, value: fn(&QueueState) -> u64| {
            s.queues
                .iter()
                .fold(Metric::new(name, unit, kind, what), |m, q| {
                    m.point([("iron.queue.name", q.name.into())], Some(value(q) as f64))
                })
        };
        list.push(queue(
            "iron.queue.depth",
            "{job}",
            UpDownCounter,
            "Jobs waiting",
            |q| q.depth as u64,
        ));
        list.push(queue(
            "iron.queue.jobs.completed",
            "{job}",
            Counter,
            "Jobs finished or cancelled",
            |q| q.completed,
        ));
        list.push(queue(
            "iron.queue.jobs.failed",
            "{job}",
            Counter,
            "Jobs refused or that panicked",
            |q| q.dropped + q.panicked,
        ));
        list.push(Severity::ALL.into_iter().fold(
            Metric::new(
                "iron.issue.count",
                "{issue}",
                Counter,
                "Problems found by the observer",
            ),
            |m, severity| {
                let n = s.counts.get(severity.index()).copied().unwrap_or(0);
                m.point(
                    [("iron.issue.severity", severity.as_str().into())],
                    (n > 0).then_some(n as f64),
                )
            },
        ));
        list.retain(|m| !m.points.is_empty());
        list
    }
}

/// What the guardian of the calling (UI) thread knows: every cache of the
/// inventory and what cleaning did.
pub fn guardian_metrics() -> Vec<Metric> {
    use MetricKind::{Counter, UpDownCounter};
    type Read = fn(&crate::guardian::CacheUsage) -> Option<u64>;
    let report = crate::guardian::report();
    let cache = |name, unit, kind, what, read: Read| {
        report
            .caches
            .iter()
            .fold(Metric::new(name, unit, kind, what), |m, c| {
                m.point(
                    [("iron.cache.name", c.name.into())],
                    read(&c.usage).map(|v| v as f64),
                )
            })
    };
    let requests = report.caches.iter().fold(
        Metric::new(
            "iron.cache.requests",
            "{request}",
            Counter,
            "Look-ups by result",
        ),
        |m, c| {
            let one = |m: Metric, result: &'static str, n: Option<u64>| {
                m.point(
                    [
                        ("iron.cache.name", c.name.into()),
                        ("iron.cache.result", result.into()),
                    ],
                    n.map(|v| v as f64),
                )
            };
            one(one(m, "hit", c.usage.hits), "miss", c.usage.misses)
        },
    );
    let held = report.held_by_label.iter().fold(
        Metric::new(
            "iron.guardian.leases",
            "{lease}",
            UpDownCounter,
            "Resources held and not yet given back",
        ),
        |m, (label, n)| m.point([("iron.guardian.label", (*label).into())], Some(*n as f64)),
    );
    let mut list = vec![
        cache(
            "iron.cache.size",
            "By",
            UpDownCounter,
            "Bytes a cache holds",
            |u| Some(u.bytes),
        ),
        cache(
            "iron.cache.limit",
            "By",
            UpDownCounter,
            "Bytes a cache may hold",
            |u| u.budget_bytes,
        ),
        cache(
            "iron.cache.entries",
            "{entry}",
            UpDownCounter,
            "Entries of a cache",
            |u| Some(u.entries),
        ),
        requests,
        cache(
            "iron.cache.evictions",
            "{entry}",
            Counter,
            "Entries dropped to make room",
            |u| u.evictions,
        ),
        held,
        Metric::new(
            "iron.guardian.deferred",
            "{cleanup}",
            UpDownCounter,
            "Cleanups waiting for their turn",
        )
        .value(Some(report.deferred as f64)),
        Metric::new(
            "iron.guardian.orphans",
            "{lease}",
            Counter,
            "Resources whose owner was gone, cleaned by the sweep",
        )
        .value(Some(report.orphans_swept_total as f64)),
        Metric::new(
            "iron.guardian.failures",
            "{failure}",
            Counter,
            "Component failures contained",
        )
        .value(Some(report.failures_total as f64)),
        Metric::new(
            "iron.guardian.reclaimed",
            "By",
            Counter,
            "Bytes given back when memory was asked for",
        )
        .value(Some(report.purged_bytes_total as f64)),
        Metric::new(
            "iron.guardian.pressure.count",
            "{notice}",
            Counter,
            "Times memory was asked for",
        )
        .value(Some(report.purges_total as f64)),
    ];
    list.retain(|m| !m.points.is_empty());
    list
}

/// Metrics of one program at one moment.
#[derive(Clone, Debug, Default)]
pub struct MetricSet {
    /// What was measured (`service.name`, `os.type`, `process.pid`...).
    pub resource: Vec<(&'static str, String)>,
    /// The metrics.
    pub metrics: Vec<Metric>,
    /// When counting started, in nanoseconds since 1970 (0: not known).
    pub start_unix_ns: u64,
    /// When they were read.
    pub time_unix_ns: u64,
}

impl MetricSet {
    /// An empty set about `resource`.
    pub fn new(resource: impl IntoIterator<Item = (&'static str, String)>) -> Self {
        Self {
            resource: resource.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Every value as one number with a name of its own: what a budget or a
    /// comparison looks at. A point with attributes is
    /// `name{attribute=value}`; a histogram gives the percentiles of its last
    /// measurements as `name:p50`, `name:p95` and `name:max`.
    pub fn scalars(&self) -> Vec<Scalar> {
        let mut list = Vec::new();
        for m in &self.metrics {
            for p in &m.points {
                let mut name = m.name.to_owned();
                if !p.attributes.is_empty() {
                    let parts: Vec<String> = p
                        .attributes
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect();
                    name = format!("{name}{{{}}}", parts.join(","));
                }
                let mut push = |name: String, value: f64| {
                    list.push(Scalar {
                        name,
                        unit: m.unit,
                        kind: m.kind,
                        value,
                    });
                };
                match &p.value {
                    MetricValue::Number(v) => push(name, *v),
                    MetricValue::Histogram(h) => {
                        for (suffix, value) in [
                            ("p50", h.recent.p50),
                            ("p95", h.recent.p95),
                            ("max", h.recent.max),
                        ] {
                            if let Some(value) = value {
                                push(format!("{name}:{suffix}"), value);
                            }
                        }
                    }
                }
            }
        }
        list
    }

    /// The payload of OTLP/JSON, as a collector takes it at `/v1/metrics`:
    /// cumulative since the start, 64-bit integers as text.
    pub fn to_otlp_json(&self) -> String {
        let mut w = JsonWriter::with_capacity(false, 4096);
        w.begin_object();
        w.key("resourceMetrics");
        w.begin_array();
        w.begin_object();
        w.key("resource");
        w.begin_object();
        attributes(&mut w, self.resource.iter().map(|(k, v)| (*k, v.as_str())));
        w.end_object();
        w.key("scopeMetrics");
        w.begin_array();
        w.begin_object();
        w.key("scope");
        w.begin_object();
        w.field_str("name", env!("CARGO_PKG_NAME"));
        w.field_str("version", env!("CARGO_PKG_VERSION"));
        w.end_object();
        w.key("metrics");
        w.begin_array();
        for metric in &self.metrics {
            self.otlp_metric(&mut w, metric);
        }
        w.end_array();
        w.end_object();
        w.end_array();
        w.end_object();
        w.end_array();
        w.end_object();
        w.finish()
    }

    fn otlp_metric(&self, w: &mut JsonWriter, metric: &Metric) {
        /// `AGGREGATION_TEMPORALITY_CUMULATIVE` of the protocol.
        const CUMULATIVE: u64 = 2;
        w.begin_object();
        w.field_str("name", metric.name);
        w.field_str("unit", metric.unit);
        w.field_str("description", metric.description);
        w.key(match metric.kind {
            MetricKind::Gauge => "gauge",
            MetricKind::Counter | MetricKind::UpDownCounter => "sum",
            MetricKind::Histogram => "histogram",
        });
        w.begin_object();
        if metric.kind != MetricKind::Gauge {
            w.field_int("aggregationTemporality", CUMULATIVE);
        }
        if matches!(metric.kind, MetricKind::Counter | MetricKind::UpDownCounter) {
            w.field_bool("isMonotonic", metric.kind == MetricKind::Counter);
        }
        w.key("dataPoints");
        w.begin_array();
        for point in &metric.points {
            w.begin_object();
            attributes(w, point.attributes.iter().map(|(k, v)| (*k, v.as_ref())));
            if metric.kind != MetricKind::Gauge && self.start_unix_ns > 0 {
                w.field_str("startTimeUnixNano", &self.start_unix_ns.to_string());
            }
            w.field_str("timeUnixNano", &self.time_unix_ns.to_string());
            match &point.value {
                MetricValue::Number(v) if metric.is_integer() => {
                    w.field_str("asInt", &format!("{v:.0}"));
                }
                MetricValue::Number(v) => w.field_num("asDouble", *v),
                MetricValue::Histogram(h) => {
                    w.field_str("count", &h.count.to_string());
                    w.field_num("sum", h.sum);
                    if let (Some(min), Some(max)) = (h.min, h.max) {
                        w.field_num("min", min);
                        w.field_num("max", max);
                    }
                    w.key("bucketCounts");
                    w.begin_array();
                    h.buckets.iter().for_each(|n| w.string(&n.to_string()));
                    w.end_array();
                    w.key("explicitBounds");
                    w.begin_array();
                    h.bounds.iter().for_each(|b| w.number(*b));
                    w.end_array();
                }
            }
            w.end_object();
        }
        w.end_array();
        w.end_object();
        w.end_object();
    }
}

/// One number of a [`MetricSet`] (see [`MetricSet::scalars`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Scalar {
    /// Name with attributes and percentile.
    pub name: String,
    /// Unit of the metric.
    pub unit: &'static str,
    /// Kind of the metric.
    pub kind: MetricKind,
    /// The value.
    pub value: f64,
}

fn attributes<'a>(w: &mut JsonWriter, list: impl Iterator<Item = (&'a str, &'a str)>) {
    w.key("attributes");
    w.begin_array();
    for (key, value) in list {
        w.begin_object();
        w.field_str("key", key);
        w.key("value");
        w.begin_object();
        w.field_str("stringValue", value);
        w.end_object();
        w.end_object();
    }
    w.end_array();
}
