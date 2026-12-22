//! Plain-data counters shared by the renderer and the diagnostics (no GPU types).

/// Per-encoding work counters, not GPU timestamps or physical presentation time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CompositionStats {
    /// True when the previous scene was reused without re-encoding.
    pub scene_reused: bool,
    /// True when only part of the frame was repainted.
    pub partial_repaint: bool,
    /// Physical outward-rounded [x, y, width, height]. None on scene reuse.
    pub damage_rect: Option<[u32; 4]>,
    /// Number of pixels repainted.
    pub repainted_pixels: u64,
    /// Disjoint rectangles repainted with tiled damage (decision 6); `0` or
    /// `1` when the frame repainted `damage_rect` alone.
    pub damage_regions: u32,
    /// Number of paint commands drawn.
    pub commands_drawn: usize,
    /// Number of paint commands skipped.
    pub commands_skipped: usize,
    /// Number of primitive batches submitted.
    pub primitive_batches: usize,
    /// Number of text batches submitted.
    pub text_batches: usize,
    /// Number of material passes applied.
    pub material_applications: usize,
    /// Number of opacity layers captured.
    pub opacity_snapshots: usize,
    /// Number of primitive instances drawn.
    pub primitive_instances: usize,
    /// Number of glyph instances drawn.
    pub glyph_instances: usize,
    /// Cumulative glyph atlas resets / glyphs not drawn for lack of atlas space.
    pub glyph_atlas_resets: u64,
    /// Number of glyphs dropped because the atlas was full.
    pub glyph_atlas_dropped: u64,
    /// Cumulative times the glyph atlas doubled its texture (decision 6).
    pub glyph_atlas_grows: u64,
    /// Cumulative LRU repacks of the glyph atlas at its maximum size.
    pub glyph_atlas_compactions: u64,
    /// Cumulative rasters evicted by those repacks.
    pub glyph_atlas_evicted: u64,
    /// Bytes held by the scene cache.
    pub scene_cache_bytes: usize,
    /// Retained intermediate textures; excludes the atlas, uniform buffers and frames in flight.
    pub material_target_bytes: u64,
    /// New immutable material/clear uniform payloads; excludes primitive/text uniforms.
    pub material_uniform_upload_bytes: u64,
    /// Bytes copied to build material textures.
    pub material_texture_copy_bytes: u64,
    /// Number of textures allocated for opacity layers.
    pub opacity_texture_allocations: u64,
    /// Number of material bind groups created.
    pub material_bind_groups: u64,
    /// Number of atlas uploads.
    pub atlas_uploads: u64,
    /// Encoded atlas row bytes, including copy-row alignment padding.
    pub atlas_upload_bytes: u64,
    /// Bytes uploaded for primitive instances.
    pub primitive_upload_bytes: u64,
    /// Bytes uploaded for glyph instances.
    pub glyph_upload_bytes: u64,
    /// Aggregated primitive/glyph vertex buffers, excluding opaque material fallback uploads.
    pub instance_upload_buffers: u64,
    /// Number of blur pool lookups that found a texture.
    pub blur_pool_hits: u64,
    /// Number of blur pool lookups that missed.
    pub blur_pool_misses: u64,
    /// Number of blur pool entries evicted.
    pub blur_pool_evictions: u64,
    /// Number of blur textures allocated.
    pub blur_texture_allocations: u64,
    /// Number of entries in the blur pool.
    pub blur_pool_entries: usize,
    /// Bytes held by the blur pool.
    pub blur_pool_bytes: u64,
    /// Render passes opened for Paint/ScopedPaint runs (REN-03); excludes
    /// clear, material, opacity and present passes.
    pub draw_passes: usize,
    /// Distinct primitive/text uniform slots written this encoding (REN-02).
    pub uniform_slots: usize,
    /// Primitive/text uniform payload uploaded this encoding (etapa 13): the
    /// ordered path's shared slot, or the flat path's new immutable uniform
    /// buffers (cache misses only). Excludes material/clear uniforms.
    pub uniform_upload_bytes: u64,
    /// Correlates asynchronous GPU results; a saturated ring may omit the sample.
    pub gpu_profile_tag: Option<u64>,
    /// `ExternalTexture` commands drawn this encoding.
    pub texture_draws: usize,
    /// GPU textures written this encoding (new contents) and their bytes.
    pub texture_uploads: u64,
    /// Bytes uploaded for textures.
    pub texture_upload_bytes: u64,
    /// GPU textures created this encoding (first use or size change);
    /// a same-size update rewrites the existing texture and adds nothing here.
    pub texture_allocations: u64,
    /// F7: draws that sampled an app-owned GPU texture directly (no upload).
    pub texture_app_draws: usize,
    /// Retained external textures and their bytes after this encoding.
    pub texture_live: usize,
    /// Bytes held by textures.
    pub texture_bytes: u64,
    /// `Vector` commands drawn and their sub-draws (one per recorded
    /// item) this encoding.
    pub vector_commands: usize,
    /// Number of vector draws.
    pub vector_draws: usize,
    /// Instances/vertices drawn by the vector pipelines.
    pub vector_instances: u64,
    /// Vector scenes whose geometry was (re)uploaded this encoding and
    /// the bytes; zero when only transform, clip or opacity changed.
    pub vector_uploads: u64,
    /// Bytes uploaded for vector geometry.
    pub vector_upload_bytes: u64,
    /// Retained vector scenes and their buffer bytes after this encoding.
    pub vector_live: usize,
    /// Bytes held by vector geometry.
    pub vector_bytes: u64,
    /// GPU memory usage snapshot.
    pub gpu_memory: GpuMemorySnapshot,
    /// What partial repaint of the flat path did with this frame,
    /// and why it drew a whole frame or none at all.
    pub flat_damage: FlatDamageState,
    /// Bytes copied from the persistent frame of partial repaint to
    /// the window (0 when the frame went straight to the window).
    pub window_copy_bytes: u64,
}

impl CompositionStats {
    /// Adds the work of `pass`, one more encoding of the same frame
    /// (a region of a partial flat frame), to these stats. Work counters add
    /// up; the state after the encoding (retained bytes, live resources,
    /// atlas totals, memory, profile tag, reuse and damage flags) is the one
    /// `pass` reports, since it ran last. `repainted_pixels` and
    /// `damage_rect` stay with the caller, which knows the regions.
    ///
    /// Spelled out field by field, with no `..rest`: a counter added to the
    /// struct must be placed in one of the two groups here, or this does
    /// not compile.
    pub fn accumulate(&mut self, pass: &Self) {
        let Self {
            scene_reused,
            partial_repaint,
            damage_rect: _,
            repainted_pixels: _,
            damage_regions,
            commands_drawn,
            commands_skipped,
            primitive_batches,
            text_batches,
            material_applications,
            opacity_snapshots,
            primitive_instances,
            glyph_instances,
            glyph_atlas_resets,
            glyph_atlas_dropped,
            glyph_atlas_grows,
            glyph_atlas_compactions,
            glyph_atlas_evicted,
            scene_cache_bytes,
            material_target_bytes,
            material_uniform_upload_bytes,
            material_texture_copy_bytes,
            opacity_texture_allocations,
            material_bind_groups,
            atlas_uploads,
            atlas_upload_bytes,
            primitive_upload_bytes,
            glyph_upload_bytes,
            instance_upload_buffers,
            blur_pool_hits,
            blur_pool_misses,
            blur_pool_evictions,
            blur_texture_allocations,
            blur_pool_entries,
            blur_pool_bytes,
            draw_passes,
            uniform_slots,
            uniform_upload_bytes,
            gpu_profile_tag,
            texture_draws,
            texture_uploads,
            texture_upload_bytes,
            texture_allocations,
            texture_app_draws,
            texture_live,
            texture_bytes,
            vector_commands,
            vector_draws,
            vector_instances,
            vector_uploads,
            vector_upload_bytes,
            vector_live,
            vector_bytes,
            gpu_memory,
            flat_damage,
            window_copy_bytes,
        } = *pass;
        // Work of this encoding: adds up.
        self.damage_regions += damage_regions;
        self.commands_drawn += commands_drawn;
        self.commands_skipped += commands_skipped;
        self.primitive_batches += primitive_batches;
        self.text_batches += text_batches;
        self.material_applications += material_applications;
        self.opacity_snapshots += opacity_snapshots;
        self.primitive_instances += primitive_instances;
        self.glyph_instances += glyph_instances;
        self.material_uniform_upload_bytes += material_uniform_upload_bytes;
        self.material_texture_copy_bytes += material_texture_copy_bytes;
        self.opacity_texture_allocations += opacity_texture_allocations;
        self.material_bind_groups += material_bind_groups;
        self.atlas_uploads += atlas_uploads;
        self.atlas_upload_bytes += atlas_upload_bytes;
        self.primitive_upload_bytes += primitive_upload_bytes;
        self.glyph_upload_bytes += glyph_upload_bytes;
        self.instance_upload_buffers += instance_upload_buffers;
        self.blur_pool_hits += blur_pool_hits;
        self.blur_pool_misses += blur_pool_misses;
        self.blur_pool_evictions += blur_pool_evictions;
        self.blur_texture_allocations += blur_texture_allocations;
        self.draw_passes += draw_passes;
        self.uniform_slots += uniform_slots;
        self.uniform_upload_bytes += uniform_upload_bytes;
        self.texture_draws += texture_draws;
        self.texture_uploads += texture_uploads;
        self.texture_upload_bytes += texture_upload_bytes;
        self.texture_allocations += texture_allocations;
        self.texture_app_draws += texture_app_draws;
        self.vector_commands += vector_commands;
        self.vector_draws += vector_draws;
        self.vector_instances += vector_instances;
        self.vector_uploads += vector_uploads;
        self.vector_upload_bytes += vector_upload_bytes;
        self.window_copy_bytes += window_copy_bytes;
        // State after the encoding: the last one's.
        self.scene_reused = scene_reused;
        self.partial_repaint = partial_repaint;
        self.glyph_atlas_resets = glyph_atlas_resets;
        self.glyph_atlas_dropped = glyph_atlas_dropped;
        self.glyph_atlas_grows = glyph_atlas_grows;
        self.glyph_atlas_compactions = glyph_atlas_compactions;
        self.glyph_atlas_evicted = glyph_atlas_evicted;
        self.scene_cache_bytes = scene_cache_bytes;
        self.material_target_bytes = material_target_bytes;
        self.blur_pool_entries = blur_pool_entries;
        self.blur_pool_bytes = blur_pool_bytes;
        self.gpu_profile_tag = gpu_profile_tag;
        self.texture_live = texture_live;
        self.texture_bytes = texture_bytes;
        self.vector_live = vector_live;
        self.vector_bytes = vector_bytes;
        self.gpu_memory = gpu_memory;
        self.flat_damage = flat_damage;
    }
}

/// Partial repaint of the flat path for one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlatDamageState {
    /// The frame did not go through the flat path (the ordered executor
    /// drew it), or the renderer was called without a host.
    #[default]
    NotUsed,
    /// Partial repaint is off (`with_flat_damage(false)`).
    Off,
    /// The window surface does not take copies (`COPY_DST`), so every
    /// frame is drawn whole straight into it.
    NoCopySurface,
    /// Only the changed region was drawn (none when nothing changed).
    Partial,
    /// A whole frame was drawn, for this reason.
    Whole(FlatWholeReason),
}

/// Why partial repaint drew a whole frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlatWholeReason {
    /// First frame, new size or format, or a surface lost or reconfigured.
    NewTarget,
    /// Background color, scale or fonts changed.
    SurfaceChanged,
    /// The periodic whole frame (`FlatDamage::with_full_every`).
    Periodic,
    /// The changed region covered most of the window, so the frame went
    /// straight to it.
    Large,
    /// The previous frame went straight to the window, so the
    /// persistent frame is drawn whole again.
    AfterDirect,
    /// Drawing everything straight into the window costs less than the changed
    /// region and the copy of the window (`FlatDamage::with_light_frames_direct`).
    Light,
}

impl FlatDamageState {
    /// True when partial repaint was working this frame (a partial frame or
    /// a whole one it chose to draw).
    pub fn is_active(self) -> bool {
        matches!(self, Self::Partial | Self::Whole(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// One GPU timing measurement.
pub struct GpuTimingSample {
    /// Caller-owned correlation ID; no interpretation as wall-clock time.
    pub tag: u64,
    /// GPU interval between timestamp markers, including barriers in the scope.
    /// Excludes CPU encoding, queue wait before the first marker and physical presentation.
    pub elapsed_ns: f64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
/// Snapshot of GPU memory use tracked by the renderer.
pub struct GpuMemorySnapshot {
    /// True when GPU memory tracking is enabled.
    pub tracking_enabled: bool,
    /// Bytes of live GPU resources.
    pub live_bytes: u64,
    /// Bytes of resources kept for reuse.
    pub retained_bytes: u64,
    /// Bytes of resources waiting to be released.
    pub pending_bytes: u64,
    /// Bytes of retired resources still pending release.
    pub retired_pending_bytes: u64,
    /// Peak of the live bytes.
    pub peak_live_bytes: u64,
    /// Peak of the pending bytes.
    pub peak_pending_bytes: u64,
    /// Peak of the retired pending bytes.
    pub peak_retired_pending_bytes: u64,
    /// Number of live GPU resources.
    pub live_resources: u64,
    /// Number of pending resource scopes.
    pub pending_scopes: u64,
    /// Peak number of pending resource scopes.
    pub peak_pending_scopes: u64,
    /// Indexed by GpuMemoryKind; logical payload, not physical VRAM.
    pub live_bytes_by_kind: [u64; GPU_MEMORY_KINDS],
}

/// Number of GPU memory kinds (`GpuMemoryKind` in the renderer). The
/// renderer checks at compile time that its last kind is the last slot, so a
/// kind added there cannot be left out of the snapshot.
pub const GPU_MEMORY_KINDS: usize = 8;

/// What holds each slot of `live_bytes_by_kind`, in slot order (the
/// renderer's `GpuMemoryKind`).
pub const GPU_MEMORY_KIND_NAMES: [&str; GPU_MEMORY_KINDS] = [
    "material_textures",
    "glyph_atlas",
    "vertex_buffers",
    "uniform_buffers",
    "upload_buffers",
    "profiling_buffers",
    "image_textures",
    "frame_textures",
];
