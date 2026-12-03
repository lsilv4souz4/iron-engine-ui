//! Reactive renderer counters of the main window
//! ([`RenderDiagnostics`], `WinitApp::with_render_diagnostics`) for an
//! interface that shows them, such as a performance page. Also re-exported at
//! `web_bridge`, where they used to live.

/// renderer counters of the last frame of the main window, for an
/// interface that shows them (a performance page). Only plain counters that
/// stay the same while nothing changes, so publishing them settles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderFrameStats {
    /// The frame went through the retained ordered executor (the only path
    /// with tiled damage); `false` for the flat path.
    pub ordered: bool,
    /// Glyph atlas counters of the renderer that drew the frame (cumulative).
    pub atlas: crate::text::AtlasStats,
    /// Disjoint rectangles repainted (`0` or `1` without tiled damage).
    pub damage_regions: u32,
    /// Physical rectangle around the repainted area, `[x, y, w, h]`.
    pub damage_rect: Option<[u32; 4]>,
    /// Pixels repainted.
    pub repainted_pixels: u64,
    /// What partial repaint of the flat path did with the frame.
    pub flat_damage: crate::scene::FlatDamageState,
}

/// reactive render diagnostics of the main window
/// (`WinitApp::with_render_diagnostics`). The host reads `tiled_damage` on
/// every frame and writes `frame` after each rendered frame, only when the
/// counters changed. Nothing runs while the app is idle.
#[derive(Debug, Clone, Copy)]
pub struct RenderDiagnostics {
    /// Tiled damage on (`OrderedRenderer::set_tiled_damage`). While on, every
    /// scene goes through the ordered executor, where tiles exist.
    pub tiled_damage: crate::core::graph::Signal<bool>,
    /// Counters of the last frame.
    pub frame: crate::core::graph::Signal<RenderFrameStats>,
    /// Partial repaint of the flat path forced on (`Some(true)`) or
    /// off (`Some(false)`) from the next frame; `None` keeps what the app
    /// chose (`WinitApp::with_flat_damage`).
    pub flat_damage: crate::core::graph::Signal<Option<bool>>,
}

impl RenderDiagnostics {
    /// Tiled damage off and empty counters. Create it on the UI thread.
    pub fn new() -> Self {
        Self {
            tiled_damage: crate::core::graph::Signal::new(false),
            frame: crate::core::graph::Signal::new(RenderFrameStats::default()),
            flat_damage: crate::core::graph::Signal::new(None),
        }
    }
    /// Whether the host publishes a frame to [`Self::frame`]: a frame
    /// that drew nothing (scene reused, no region) keeps the last drawn frame
    /// shown. Otherwise a page that shows these counters would draw a frame to
    /// show "0 px", then another to show the region of that, and never rest.
    pub fn publishes(stats: &crate::scene::CompositionStats) -> bool {
        !stats.scene_reused
    }
    /// Counters of `stats`, as published to [`Self::frame`].
    pub fn frame_stats(ordered: bool, stats: &crate::scene::CompositionStats) -> RenderFrameStats {
        RenderFrameStats {
            ordered,
            atlas: crate::text::AtlasStats {
                dropped_glyphs: stats.glyph_atlas_dropped,
                resets: stats.glyph_atlas_resets,
                grows: stats.glyph_atlas_grows,
                compactions: stats.glyph_atlas_compactions,
                evicted_glyphs: stats.glyph_atlas_evicted,
                overflow_events: 0,
            },
            damage_regions: stats.damage_regions,
            damage_rect: stats.damage_rect,
            repainted_pixels: stats.repainted_pixels,
            flat_damage: stats.flat_damage,
        }
    }
}

impl Default for RenderDiagnostics {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame that drew nothing does not replace the counters shown,
    /// so a page showing them comes to rest with partial repaint on.
    #[test]
    fn a_frame_that_drew_nothing_is_not_published() {
        let drew = crate::scene::CompositionStats {
            repainted_pixels: 75_608,
            partial_repaint: true,
            ..Default::default()
        };
        let nothing = crate::scene::CompositionStats {
            scene_reused: true,
            partial_repaint: true,
            ..Default::default()
        };
        assert!(RenderDiagnostics::publishes(&drew));
        assert!(!RenderDiagnostics::publishes(&nothing));
    }
}
