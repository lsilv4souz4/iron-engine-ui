//! Idle-screen watchdog: what moved between two snapshots of counters.

use crate::core::diagnostics::FrameCounters;

/// What the engine did during an interval in which the screen should have been idle.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdleReport {
    /// Counters that moved, with how much they moved, in field order.
    pub moved: Vec<(&'static str, u64)>,
}

impl IdleReport {
    /// Compares two snapshots of the same `UiDiagnostics`. Only counts work
    /// done: avoided work (reuse, skipped ticks) does not count.
    pub fn between(earlier: FrameCounters, later: FrameCounters) -> Self {
        let delta = later.since(earlier);
        let work = delta.work.performed();
        let l = work.layout;
        let p = work.paint;
        let candidates = [
            ("redraw_requests", delta.redraw_requests),
            ("frames", delta.frames),
            ("submits", delta.submits),
            ("layout_calls", work.layout_calls),
            ("layout_solves", work.layout_solves),
            ("active_ticks", work.active_ticks),
            ("accessibility_rebuilds", work.accessibility_rebuilds),
            ("text_bytes_emitted", work.text_bytes_emitted),
            ("wake_binds", work.wake_binds),
            ("scene_builds", work.scene_builds),
            ("host_ticks", work.host_ticks),
            ("widget_ticks", work.widget_ticks),
            ("pointer_moves", work.pointer_moves),
            ("pointer_dispatches", work.pointer_dispatches),
            ("capture_queries", work.capture_queries),
            ("layout.passes", l.passes),
            ("layout.nodes_synced", l.nodes_synced),
            ("layout.nodes_created", l.nodes_created),
            ("layout.nodes_reused", l.nodes_reused),
            ("layout.nodes_changed", l.nodes_changed),
            ("layout.nodes_removed", l.nodes_removed),
            ("layout.nodes_laid_out", l.nodes_laid_out),
            ("layout.measure_calls", l.measure_calls),
            ("layout.measure_evals", l.measure_evals),
            ("layout.solves", l.solves),
            ("layout.nodes_painted", l.nodes_painted),
            ("layout.nodes_paint_dirty", l.nodes_paint_dirty),
            ("paint.widgets_generated", p.widgets_generated),
            ("paint.widgets_rendered", p.widgets_rendered),
            ("paint.instances_generated", p.instances_generated),
            ("paint.text_generated", p.text_generated),
            ("paint.bytes_generated", p.bytes_generated),
            // Why the frames above could not reuse the previous one.
            ("paint.repaint.layout", p.repaint.layout),
            ("paint.repaint.theme", p.repaint.theme),
            ("paint.repaint.resize", p.repaint.resize),
            ("paint.repaint.widget_marks", p.repaint.widget_marks),
            ("paint.repaint.textures", p.repaint.textures),
            ("paint.repaint.structure", p.repaint.structure),
        ];
        let mut moved: Vec<(&'static str, u64)> =
            candidates.into_iter().filter(|(_, v)| *v > 0).collect();
        // Fields this list does not name yet: the full snapshot does not match.
        if moved.is_empty() && (work != Default::default() || delta.frames > 0) {
            moved.push(("others", 1));
        }
        Self { moved }
    }

    /// Whether the screen was in fact idle (0% work).
    pub fn is_idle(&self) -> bool {
        self.moved.is_empty()
    }

    /// Short phrase for the idle badge or for a test.
    pub fn summary(&self) -> String {
        if self.is_idle() {
            return "idle: no work".to_string();
        }
        let parts: Vec<String> = self
            .moved
            .iter()
            .map(|(name, v)| format!("{name} +{v}"))
            .collect();
        format!("worked: {}", parts.join(", "))
    }
}
