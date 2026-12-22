//! The paint traversal of one window, shared by the main window and
//! the secondary windows.
//!
//! The paint cache reuses a frame by leaving the buffers of the last
//! traversal untouched, so a window must hand them back exactly as that
//! traversal (and [`compose_scene`]) left them. The secondary windows had a
//! copy of this path that cleared the buffers first: a frame with no change
//! was presented empty, and every other frame lost the previous instances
//! that retained subtrees are copied from. One function for every window
//! keeps the buffers' contract in one place.
use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

/// The buffers one window's traversal fills, borrowed from the window.
pub(super) struct WindowBuffers<'a> {
    /// Paint every scene in layer order (`--ordered-scenes`).
    pub ordered_all_scenes: bool,
    pub scene: &'a mut Vec<iron_gpu_wgpu::PaintCommand>,
    pub overlays: &'a mut Vec<iron_gpu_wgpu::PaintCommand>,
    /// Lengths [`compose_scene`] recorded for the last frame.
    pub split: SceneSplit,
    pub instances: &'a mut Vec<GpuPrimitiveInstance>,
    pub text: &'a mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    pub overlay_instances: &'a mut Vec<GpuPrimitiveInstance>,
    pub overlay_text: &'a mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    pub hit_boxes: &'a mut Vec<WidgetHitBox>,
    pub box_map: &'a mut LayoutBoxes,
    pub paint_cache: &'a mut iron_engine_core::core::paint_cache::PaintCache,
}

/// Where [`compose_scene`] put each part of a frame: their lengths, in order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SceneSplit {
    scene: usize,
    bars: usize,
    overlays: usize,
}

/// What the window's root and layout engine are painted with.
pub(super) struct WindowTree<'a> {
    pub root: &'a mut Box<dyn Widget>,
    pub engine: &'a mut LayoutEngine,
    pub ctx: &'a CssContext,
    pub theme: &'a ThemeManager,
    pub width: f32,
    pub height: f32,
}

/// Layout and paint traversal of one window into its buffers. A frame with
/// no change leaves them as the last frame left them (the paint cache skips
/// it); the host then composes them with [`compose_scene`].
pub(super) fn traverse_window(tree: WindowTree<'_>, buffers: WindowBuffers<'_>) -> NodeId {
    // An ordered frame with no change is reused from the scenes.
    restore_traversal_scene(buffers.scene, buffers.overlays, buffers.split);
    let mut output = iron_engine_core::core::widget::RenderOutput::new(
        buffers.instances,
        buffers.text,
        buffers.overlay_instances,
        buffers.overlay_text,
        buffers.hit_boxes,
        buffers.box_map,
    );
    output.ordered_effects_only = !buffers.ordered_all_scenes;
    output.scene = Some(buffers.scene);
    output.overlay_scene = Some(buffers.overlays);
    output.paint_cache = Some(buffers.paint_cache);
    render_widget_tree(
        tree.root,
        tree.engine,
        tree.ctx,
        tree.theme,
        tree.width,
        tree.height,
        &mut output,
    )
}

/// Moves what goes under the system `bars` and then the overlay scene after
/// the scene, as the frame is drawn, and
/// returns the split [`traverse_window`] needs to undo it next frame. What
/// the host appends after this call (focus ring, decorations) is dropped by
/// that undo and appended again.
pub(super) fn compose_scene(
    scene: &mut Vec<iron_gpu_wgpu::PaintCommand>,
    mut bars: Vec<iron_gpu_wgpu::PaintCommand>,
    overlays: &mut Vec<iron_gpu_wgpu::PaintCommand>,
) -> SceneSplit {
    let split = SceneSplit {
        scene: scene.len(),
        bars: bars.len(),
        overlays: overlays.len(),
    };
    scene.append(&mut bars);
    scene.append(overlays);
    split
}

/// Undoes the composition of the last frame, so the scenes hold
/// exactly what the paint traversal left: the overlays go back to their
/// own scene and what the host appended after them (focus ring,
/// decorations, inspector) is dropped, as it is appended again. The paint
/// cache then reuses an ordered frame with no change whole instead of
/// walking the tree. Moves, no allocation. Scenes cleared since (the
/// device was lost) are left as they are: the next traversal rebuilds
/// them, since the cache only reuses scenes of the lengths it recorded.
pub(super) fn restore_traversal_scene(
    scene: &mut Vec<iron_gpu_wgpu::PaintCommand>,
    overlays: &mut Vec<iron_gpu_wgpu::PaintCommand>,
    split: SceneSplit,
) {
    let start = split.scene.saturating_add(split.bars);
    let end = start.saturating_add(split.overlays);
    if !overlays.is_empty() || scene.len() < end {
        return;
    }
    overlays.extend(scene.drain(start..end));
    scene.truncate(split.scene);
}
