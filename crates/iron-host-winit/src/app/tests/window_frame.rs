//! The frame path every window shares. A frame with no change must
//! be presented as the last one, and a frame after a change must still find
//! the last frame's instances to copy retained widgets from. The secondary
//! windows cleared their buffers before the traversal: the frame with no
//! change came out empty and every widget was painted again on each frame.
use super::window_frame::{compose_scene, traverse_window, WindowBuffers, WindowTree};
use super::*;
use iron_components::widgets::{ButtonVariant, Md3Button};
use iron_engine_core::core::paint_cache::PaintCache;
use iron_engine_core::core::widget::FlexContainer;
use iron_engine_core::layout::engine::LayoutBoxes;

const W: f32 = 400.0;
const H: f32 = 300.0;

#[derive(Default)]
struct Buffers {
    scene: Vec<iron_gpu_wgpu::PaintCommand>,
    overlays: Vec<iron_gpu_wgpu::PaintCommand>,
    split: super::window_frame::SceneSplit,
    bars: Vec<iron_gpu_wgpu::PaintCommand>,
    instances: Vec<GpuPrimitiveInstance>,
    text: Vec<iron_engine_core::core::widget::TextDrawCommand>,
    overlay_instances: Vec<GpuPrimitiveInstance>,
    overlay_text: Vec<iron_engine_core::core::widget::TextDrawCommand>,
    hit_boxes: Vec<WidgetHitBox>,
    box_map: LayoutBoxes,
    cache: PaintCache,
}

struct Window {
    root: Box<dyn Widget>,
    engine: LayoutEngine,
    theme: ThemeManager,
    buffers: Buffers,
    ordered: bool,
}

impl Window {
    fn new(ordered: bool) -> Self {
        let row = FlexContainer::row()
            .with_child(Md3Button::new("Save", ButtonVariant::Filled))
            .with_child(Md3Button::new("Cancel", ButtonVariant::Outlined));
        Self {
            root: Box::new(row),
            engine: LayoutEngine::new(),
            theme: ThemeManager::default(),
            buffers: Buffers {
                cache: PaintCache::new(),
                ..Buffers::default()
            },
            ordered,
        }
    }

    /// One frame as a window draws it: traversal, then composition.
    fn frame(&mut self) {
        let ctx = CssContext::new(W, H);
        let b = &mut self.buffers;
        traverse_window(
            WindowTree {
                root: &mut self.root,
                engine: &mut self.engine,
                ctx: &ctx,
                theme: &self.theme,
                width: W,
                height: H,
            },
            WindowBuffers {
                ordered_all_scenes: self.ordered,
                scene: &mut b.scene,
                overlays: &mut b.overlays,
                split: b.split,
                instances: &mut b.instances,
                text: &mut b.text,
                overlay_instances: &mut b.overlay_instances,
                overlay_text: &mut b.overlay_text,
                hit_boxes: &mut b.hit_boxes,
                box_map: &mut b.box_map,
                paint_cache: &mut b.cache,
            },
        );
        b.split = compose_scene(&mut b.scene, b.bars.clone(), &mut b.overlays);
    }

    /// What the window presents: flat instances and text, or the ordered scene.
    fn drawn(&self) -> (usize, usize, usize) {
        let b = &self.buffers;
        (b.instances.len(), b.text.len(), b.scene.len())
    }
}

fn settled(ordered: bool) -> Window {
    let mut window = Window::new(ordered);
    // The first frames settle the layout and the retained paint.
    for _ in 0..3 {
        window.frame();
    }
    window
}

#[test]
fn a_flat_frame_with_no_change_is_presented_as_the_last_one() {
    let mut window = settled(false);
    let before = window.drawn();
    assert!(before.0 > 0 && before.1 > 0, "the buttons drew: {before:?}");
    let skipped = window.buffers.cache.stats().frames_skipped;
    window.frame();
    assert_eq!(
        window.buffers.cache.stats().frames_skipped,
        skipped + 1,
        "no change: the frame is reused"
    );
    assert_eq!(
        window.drawn(),
        before,
        "and presents what the last one drew"
    );
}

#[test]
fn an_ordered_frame_with_no_change_is_presented_as_the_last_one() {
    let mut window = settled(true);
    let before = window.drawn();
    assert!(
        before.2 > 0,
        "the ordered scene has the buttons: {before:?}"
    );
    let skipped = window.buffers.cache.stats().frames_skipped;
    window.frame();
    assert_eq!(
        window.buffers.cache.stats().frames_skipped,
        skipped + 1,
        "no change: the ordered frame is reused"
    );
    assert_eq!(
        window.drawn(),
        before,
        "and presents what the last one drew"
    );
}

/// The bands under the system bars go between the scene and the overlays, and
/// do not stay in the scene the next frame reuses.
#[test]
fn bands_under_the_system_bars_are_added_once_to_every_frame() {
    let mut window = settled(true);
    let plain = window.drawn().2;
    window.buffers.bars = iron_engine_core::core::scroll_controller::system_bar_bands(
        [24.0, 0.0, 48.0, 0.0],
        [W, H],
        &window.theme,
    );
    let skipped = window.buffers.cache.stats().frames_skipped;
    for _ in 0..3 {
        window.frame();
        assert_eq!(window.drawn().2, plain + 2);
    }
    assert_eq!(window.buffers.cache.stats().frames_skipped, skipped + 3);
}

/// With the option the root starts at the window's edge and the host adds a
/// band per bar; without it the root is laid out clear of the bars.
#[test]
fn content_goes_under_the_system_bars_only_when_asked() {
    for under in [false, true] {
        let button = Md3Button::new("Save", ButtonVariant::Filled);
        let id = button.id();
        let mut app = WinitApp::new("bars", 400, 300)
            .with_content_under_system_bars(under)
            .with_root(FlexContainer::col().with_child(button));
        app.set_safe_area([24.0, 0.0, 48.0, 0.0]);
        assert!(app.build_main_scene(400, 300));
        let top = app.box_map.get(&id).map(|r| r.y);
        assert_eq!(top, Some(if under { 0.0 } else { 24.0 }));
        let bands = app
            .scene_commands
            .iter()
            .filter(|c| matches!(c, iron_gpu_wgpu::PaintCommand::Material { .. }))
            .count();
        assert_eq!(bands, if under { 2 } else { 0 });
    }
}

#[test]
fn a_frame_after_a_change_copies_the_retained_widgets() {
    let mut window = settled(false);
    let before = window.drawn();
    let copied = window.buffers.cache.stats().widgets_reused;
    // A change somewhere else on the thread: the root repaints, the buttons
    // are copied from the last frame instead of painted again.
    window
        .root
        .mark_dirty(iron_engine_core::core::dirty::Dirty::PAINT);
    window.frame();
    let stats = window.buffers.cache.stats();
    assert!(
        stats.widgets_reused > copied,
        "the clean buttons are copied: {stats:?}"
    );
    assert_eq!(window.drawn(), before, "the frame draws the same");
}
