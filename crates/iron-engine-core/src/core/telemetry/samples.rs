//! Bounded numeric samples, per-page statistics, slow frames and issues.

use super::*;

/// Bounded numeric samples with exact count, sum and maximum.
#[derive(Debug, Clone, Default)]
pub(crate) struct Samples {
    values: Vec<f32>,
    capacity: usize,
    pub(crate) count: u64,
    pub(crate) sum: f64,
    pub(crate) max: f64,
}
impl Samples {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            ..Self::default()
        }
    }
    pub(crate) fn push(&mut self, value: f64) {
        self.count += 1;
        self.sum += value;
        self.max = self.max.max(value);
        if self.values.len() < self.capacity {
            self.values.push(value as f32);
        }
    }
    /// Percentiles of the stored values (the first `capacity` samples).
    pub(crate) fn percentiles(&self, ranks: &[usize]) -> Vec<Option<f64>> {
        let mut sorted = self.values.clone();
        sorted.sort_by(f32::total_cmp);
        ranks
            .iter()
            .map(|&percent| {
                let percent = u32::try_from(percent).unwrap_or(u32::MAX);
                iron_engine_runtime::common::stats::nearest_rank(&sorted, percent).map(f64::from)
            })
            .collect()
    }
    pub(crate) fn mean(&self) -> Option<f64> {
        (self.count > 0).then(|| self.sum / self.count as f64)
    }
}

/// Per-page aggregates.
#[derive(Debug, Clone)]
pub(crate) struct PageStats {
    pub(crate) id: String,
    pub(crate) visits: u64,
    pub(crate) dwell: Duration,
    pub(crate) frames: u64,
    pub(crate) slow_frames: u64,
    pub(crate) rest_frames: u64,
    /// Rest frames that changed the picture (an animation in progress). A
    /// vector drawing recorded again counts as a change, whatever it draws.
    pub(crate) rest_frames_visible: u64,
    /// Rest frames that reproduced the previous frame exactly: waste.
    pub(crate) rest_frames_idle: u64,
    /// Who asked for each rest frame: the deepest widget types whose `tick`
    /// kept animating, or `cause:<cause>` when no tick did (a wake-up, a
    /// resize settle). `(owner, idle frames, visible frames)`.
    pub(crate) rest_owners: Vec<(&'static str, u64, u64)>,
    pub(crate) rest_owners_dropped: u64,
    /// The components whose own time passed the floor in a frame of this
    /// page, while a recording of component times was on.
    pub(crate) slow_components: Vec<SlowComponent>,
    pub(crate) slow_components_dropped: u64,
    pub(crate) hover_frames_without_paint: u64,
    pub(crate) frames_by_cause: [u64; 7],
    pub(crate) cpu: Samples,
    /// Reactive cost of each frame of the page (effect flushes), ms.
    pub(crate) reactive: Samples,
    pub(crate) latency: Samples,
    pub(crate) layout_frames: u64,
    pub(crate) layout_solves: u64,
    pub(crate) max_solves: u64,
    pub(crate) nodes_laid_out: u64,
    pub(crate) nodes_painted: u64,
    pub(crate) widgets_repainted: u64,
    pub(crate) widgets_reused: u64,
    /// Widgets paint culling skipped on this page.
    pub(crate) widgets_culled: u64,
    /// Why the page's frames could not reuse the previous one.
    pub(crate) repaint: crate::core::paint_cache::RepaintReasons,
    pub(crate) text_bytes: u64,
    pub(crate) pointer_events: u64,
    pub(crate) keyboard_events: u64,
    pub(crate) clicks: u64,
    pub(crate) dead_clicks: u64,
    pub(crate) rage_clicks: u64,
    pub(crate) disabled_clicks: u64,
    pub(crate) hover_without_click: u64,
    pub(crate) wheel_events: u64,
    pub(crate) scroll_distance: f64,
    pub(crate) tab_presses: u64,
    pub(crate) focus_changes: u64,
    pub(crate) focus_targets: HashSet<u64>,
    pub(crate) assistive_actions: u64,
    /// GPU time and renderer work of the page's frames.
    pub(crate) render: gpu::PageRender,
}
impl PageStats {
    pub(super) fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            visits: 0,
            dwell: Duration::ZERO,
            frames: 0,
            slow_frames: 0,
            rest_frames: 0,
            rest_frames_visible: 0,
            rest_frames_idle: 0,
            rest_owners: Vec::new(),
            rest_owners_dropped: 0,
            slow_components: Vec::new(),
            slow_components_dropped: 0,
            hover_frames_without_paint: 0,
            frames_by_cause: [0; 7],
            cpu: Samples::new(PAGE_SAMPLE_CAPACITY),
            reactive: Samples::new(PAGE_SAMPLE_CAPACITY),
            latency: Samples::new(PAGE_SAMPLE_CAPACITY),
            layout_frames: 0,
            layout_solves: 0,
            max_solves: 0,
            nodes_laid_out: 0,
            nodes_painted: 0,
            widgets_repainted: 0,
            widgets_reused: 0,
            widgets_culled: 0,
            repaint: crate::core::paint_cache::RepaintReasons::default(),
            text_bytes: 0,
            pointer_events: 0,
            keyboard_events: 0,
            clicks: 0,
            dead_clicks: 0,
            rage_clicks: 0,
            disabled_clicks: 0,
            hover_without_click: 0,
            wheel_events: 0,
            scroll_distance: 0.0,
            tab_presses: 0,
            focus_changes: 0,
            focus_targets: HashSet::new(),
            assistive_actions: 0,
            render: gpu::PageRender::new(),
        }
    }
}

/// A frame slower than [`SLOW_FRAME_MS`].
#[derive(Debug, Clone)]
pub(crate) struct SlowFrame {
    pub(crate) at: Duration,
    pub(crate) page: Option<usize>,
    pub(crate) cpu_ms: f64,
    /// Wall time from frame start to end, waits included.
    pub(crate) interval_ms: f64,
    pub(crate) cause: FrameCause,
    pub(crate) layout_solves: u64,
    pub(crate) nodes_laid_out: u64,
    pub(crate) nodes_painted: u64,
    pub(crate) widgets_repainted: u64,
    pub(crate) widgets_reused: u64,
    /// Widgets paint culling left out in this frame.
    pub(crate) widgets_culled: u64,
    pub(crate) text_bytes: u64,
    /// Frame number (1-based), to attach the GPU time when it arrives.
    pub(crate) frame: u64,
    /// Renderer work of the frame, when the host reported it.
    pub(crate) render: Option<gpu::PendingGpu>,
    /// GPU time, filled in when the timestamp readback arrives.
    pub(crate) gpu_ms: Option<f64>,
}

/// A warning or error the host reported.
#[derive(Debug, Clone)]
pub(crate) struct Issue {
    pub(crate) at: Duration,
    pub(crate) severity: Severity,
    pub(crate) area: Area,
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) page: Option<usize>,
}

/// One kind of component (type, creation line and phase) that was slow on a
/// page: see `core::widget::timing`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SlowComponent {
    pub(crate) component: &'static str,
    /// `file:line` of the app that created it; empty when unknown.
    pub(crate) at: String,
    pub(crate) phase: &'static str,
    /// Frames in which one of them passed the floor.
    pub(crate) frames: u64,
    pub(crate) own: Duration,
    pub(crate) slowest: Duration,
}
