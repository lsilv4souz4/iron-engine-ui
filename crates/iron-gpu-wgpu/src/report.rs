//! What a renderer is told and reports, whatever graphics API it draws with.

/// The precision of the ordered executor's intermediates (the scene,
/// blur and opacity targets that materials, blur and group opacity are
/// composed in).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum IntermediatePrecision {
    /// Half-float while the scene fits six times in the material budget (up
    /// to about 2560 x 1600 with the host's 256 MiB), 8-bit sRGB above it
    /// (4K): the same memory as before, with the dark tones of the screen.
    #[default]
    Compact,
    /// Half-float at every size: the budget grows to six half-float scenes
    /// when the viewport needs it (about 400 MB in 4K instead of 256 MiB).
    /// The smoothest blur and dark shadows on large screens.
    High,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
/// Counters describing timestamp scope activity.
pub struct GpuProfileCounters {
    /// Scopes encoded into a command buffer.
    pub encoded: u64,
    /// Scopes skipped because every slot was busy.
    pub capacity_dropped: u64,
    /// Completed samples discarded because the history was full.
    pub history_dropped: u64,
    /// Readback mappings that failed.
    pub readback_errors: u64,
    /// Samples whose timestamps could not be decoded.
    pub invalid_timestamps: u64,
}

/// CPU time spent creating one render pipeline and its shader module
/// A driver that compiles lazily may move part of the cost to
/// the first draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PipelineTiming {
    /// `sdf`, `text`, `ordered_sdf`, `ordered_text`, `material_blur`,
    /// `composite` or `damage_clear`.
    pub name: &'static str,
    /// `create_shader_module` (0 when the module is shared with another entry).
    pub shader_ms: f64,
    /// `create_render_pipeline`.
    pub pipeline_ms: f64,
}

impl PipelineTiming {
    /// The same timing under another name.
    pub fn renamed(self, name: &'static str) -> Self {
        Self { name, ..self }
    }
}
