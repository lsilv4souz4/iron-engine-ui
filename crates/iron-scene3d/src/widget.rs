//! [`Md3Scene3D`]: a 3D view as an ordinary widget of the tree.
//!
//! The widget draws its [`Scene`] on the UI's GPU into a texture and paints
//! it with `PaintCommand::ExternalTexture` (zero copies). It asks for a GPU
//! draw only when the scene's revision, the camera or the pixel size
//! changed since the last request: a still scene costs nothing.
//!
//! The GPU comes from a [`GpuSource`], a function that runs a job with the
//! UI's [`GpuContext`] on the UI thread. The `iron-engine-ui` facade gives
//! one for its window host (`iron_engine_ui::scene3d::host_gpu()`); tests
//! give their own.
//!
//! Input (the Three.js `OrbitControls`): drag turns; Shift+drag or the
//! middle or right button pans; the wheel, a pinch, `+`/`-` or Page Up/Down
//! zoom; the arrows turn; Home frames the whole scene.
//!
//! Picking (the Three.js `Raycaster` on pointer events): with
//! [`Md3Scene3D::with_on_pick`], a click (a press that did not drag), hovering
//! and Enter (the object in the middle of the view) report the node under
//! the pointer, and the hovered node is drawn highlighted.

use crate::camera::Camera;
use crate::math::Vec3;
use crate::orbit::OrbitControls;
use crate::player::ClipPlayer;
use crate::render::{CameraKey, RenderSettings, RenderTarget, SceneRenderer};
use crate::scene::{NodeId, RaycastHit, Scene};
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{frame_scale_factor, CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind, GesturePhase};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::paint::PaintCommand;
use iron_engine_core::scene::{TextureFilter, TextureHandle};
use iron_gpu_wgpu::GpuContext;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Work that needs the UI's GPU; runs on the UI thread.
pub type GpuJob = Box<dyn FnOnce(&GpuContext) + Send>;

/// Runs a [`GpuJob`] with the UI's GPU (now or on the next turn of the
/// UI thread; dropping the job when there is no GPU yet is allowed: the
/// widget asks again on its next paint).
pub type GpuSource = Arc<dyn Fn(GpuJob) + Send + Sync>;

type Wake = Arc<dyn Fn() + Send + Sync>;

/// A [`Scene`] shared between the app and the [`Md3Scene3D`] that shows it.
/// Change it with [`edit`](Self::edit): the view redraws once.
#[derive(Clone)]
pub struct SceneHandle {
    scene: Arc<Mutex<Scene>>,
    /// One wake per view showing the scene (a view registering again
    /// replaces its own).
    wakes: Arc<Mutex<Vec<(WidgetId, Wake)>>>,
}

impl std::fmt::Debug for SceneHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneHandle").finish_non_exhaustive()
    }
}

impl SceneHandle {
    /// Shares `scene`.
    pub fn new(scene: Scene) -> Self {
        Self {
            scene: Arc::new(Mutex::new(scene)),
            wakes: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Locks the scene for reading.
    pub fn lock(&self) -> MutexGuard<'_, Scene> {
        self.scene.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Changes the scene and wakes the views showing it (one frame).
    pub fn edit<R>(&self, f: impl FnOnce(&mut Scene) -> R) -> R {
        let before = self.lock().revision();
        let (out, changed) = {
            let mut scene = self.lock();
            let out = f(&mut scene);
            (out, scene.revision() != before)
        };
        if changed {
            // A poisoned list is still a list: the views must be woken.
            let wakes: Vec<Wake> = self
                .wakes
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .iter()
                .map(|(_, wake)| wake.clone())
                .collect();
            for wake in wakes {
                wake();
            }
        }
        out
    }

    fn set_wake(&self, id: WidgetId, wake: Wake) {
        let mut w = self.wakes.lock().unwrap_or_else(|p| p.into_inner());
        set_keyed_wake(&mut w, id, wake);
    }

    fn remove_wake(&self, id: WidgetId) {
        let mut w = self.wakes.lock().unwrap_or_else(|p| p.into_inner());
        w.retain(|(owner, _)| *owner != id);
    }
}

/// Replaces `id`'s wake in `list`, or adds it.
pub(crate) fn set_keyed_wake(list: &mut Vec<(WidgetId, Wake)>, id: WidgetId, wake: Wake) {
    match list.iter_mut().find(|(owner, _)| *owner == id) {
        Some(slot) => slot.1 = wake,
        None => list.push((id, wake)),
    }
}

/// What a GPU draw was asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RequestKey {
    scene: u64,
    revision: u64,
    camera: CameraKey,
    size: [u32; 2],
    highlight: Option<NodeId>,
}

/// What happened to a node under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PickKind {
    /// Clicked or tapped (pressed and released without dragging), or
    /// chosen with Enter (the node in the middle of the view).
    Click,
    /// The pointer came over the node.
    HoverEnter,
    /// The pointer left the node.
    HoverLeave,
}

/// A pick reported by [`Md3Scene3D::with_on_pick`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickEvent {
    /// What happened.
    pub kind: PickKind,
    /// The node (for a click on empty space there is no event).
    pub node: NodeId,
    /// The world point under the pointer (`None` for
    /// [`PickKind::HoverLeave`]).
    pub point: Option<Vec3>,
    /// Which copy, for a node drawn with instances
    /// ([`Node::with_instances`](crate::Node::with_instances)).
    pub instance: Option<usize>,
}

type PickHandler = Box<dyn FnMut(&PickEvent)>;

/// Movement in dp under which a press and release count as a click.
const CLICK_SLOP: f32 = 4.0;

/// GPU state of one view, kept on the UI thread (wgpu types are not `Send`
/// on the web).
struct ViewGpu {
    device: wgpu::Device,
    renderer: SceneRenderer,
    target: RenderTarget,
    handle: TextureHandle,
}

/// The views of one thread. When the thread ends, its entries are leaked
/// instead of dropped: dropping wgpu objects needs wgpu's own thread-local
/// state, which may already be gone at that point (the process or thread
/// is ending anyway). While the thread lives, entries are dropped normally.
#[derive(Default)]
struct Views(HashMap<WidgetId, ViewGpu>);

impl Drop for Views {
    fn drop(&mut self) {
        for (_, view) in self.0.drain() {
            std::mem::forget(view);
        }
    }
}

iron_thread_store::thread_store! {
    static VIEWS: RefCell<Views> = RefCell::new(Views::default());
}

/// Number of views holding GPU state on this thread (diagnostics, tests).
pub fn live_view_count() -> usize {
    VIEWS.try_with(|v| v.borrow().0.len()).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DragMode {
    Rotate,
    Pan,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    mode: DragMode,
    last: (f32, f32),
    /// Where the press started, and whether it moved past the slop.
    start: (f32, f32),
    moved: bool,
}

/// A 3D view: draws a [`SceneHandle`] through a camera driven by
/// [`OrbitControls`].
pub struct Md3Scene3D {
    id: WidgetId,
    scene: SceneHandle,
    base_camera: Camera,
    orbit: OrbitControls,
    interactive: bool,
    size: (f32, f32),
    label: String,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    hint: Option<String>,
    settings: RenderSettings,
    samples: u32,
    gpu: GpuSource,
    texture: Cell<Option<TextureHandle>>,
    requested: Cell<Option<RequestKey>>,
    jobs: Cell<u64>,
    /// Set when a job was dropped without running (no GPU at that moment):
    /// the next paint asks again. No wake, so nothing spins at rest.
    retry: Arc<AtomicBool>,
    view_height: Cell<f32>,
    drag: Option<Drag>,
    focused: bool,
    wake: Option<Wake>,
    on_pick: Option<PickHandler>,
    /// The node (and instance) under the pointer.
    hovered: Option<(NodeId, Option<usize>)>,
    highlight_hover: bool,
    player: Option<ClipPlayer>,
    /// Set by the player's wake (play, resume, seek) and by `with_player`;
    /// cleared by `tick`: the player may have a pose to write.
    player_pending: Arc<AtomicBool>,
    reduced_motion: bool,
    /// Retained layout and tick scheduling state.
    retained: Retained,
}

impl std::fmt::Debug for Md3Scene3D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Scene3D")
            .field("id", &self.id)
            .field("orbit", &self.orbit)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl Md3Scene3D {
    /// A 320 x 240 dp view of `scene` from `camera`, with orbit controls and
    /// 4x MSAA, drawing on the GPU that `gpu` provides.
    pub fn new(scene: SceneHandle, camera: Camera, gpu: GpuSource) -> Self {
        Self {
            id: WidgetId::next(),
            scene,
            base_camera: camera,
            orbit: OrbitControls::from_camera(&camera),
            interactive: true,
            size: (320.0, 240.0),
            label: String::from("3D view"),
            label_bind: None,
            hint: None,
            settings: RenderSettings::default(),
            samples: 4,
            gpu,
            texture: Cell::new(None),
            requested: Cell::new(None),
            jobs: Cell::new(0),
            retry: Arc::new(AtomicBool::new(false)),
            view_height: Cell::new(240.0),
            drag: None,
            focused: false,
            wake: None,
            on_pick: None,
            hovered: None,
            highlight_hover: true,
            player: None,
            player_pending: Arc::new(AtomicBool::new(false)),
            reduced_motion: false,
            retained: Retained::new(),
        }
    }

    /// Plays animation clips on the scene: the view advances `player` on
    /// its frames while a clip runs, and asks for none once it stops.
    pub fn with_player(mut self, player: ClipPlayer) -> Self {
        self.player = Some(player);
        // A pose may be waiting already (a seek before the view existed).
        self.player_pending.store(true, Ordering::Relaxed);
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// Reports clicks and hovering on objects (see [`PickEvent`]). The node
    /// under the pointer is drawn highlighted unless
    /// [`with_hover_highlight(false)`](Self::with_hover_highlight).
    pub fn with_on_pick(mut self, handler: impl FnMut(&PickEvent) + 'static) -> Self {
        self.on_pick = Some(Box::new(handler));
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// `false` keeps hovered objects drawn as they are.
    pub fn with_hover_highlight(mut self, highlight: bool) -> Self {
        self.highlight_hover = highlight;
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// The node under the pointer (with a pick handler).
    pub fn hovered(&self) -> Option<NodeId> {
        self.hovered.map(|h| h.0)
    }

    /// The node drawn highlighted now.
    fn highlight(&self) -> Option<NodeId> {
        if self.highlight_hover && self.on_pick.is_some() {
            self.hovered.map(|h| h.0).or(self.settings.highlight)
        } else {
            self.settings.highlight
        }
    }

    /// The node and world point under `(x, y)` in view coordinates (dp
    /// from the view's top left).
    fn pick_at(&self, x: f32, y: f32, rect: LayoutRect) -> Option<RaycastHit> {
        let ray = self
            .camera()
            .ray_from_pixel(x, y, rect.width, rect.height)?;
        let hit = self.scene.lock().raycast(&ray)?;
        Some(hit)
    }

    fn emit(&mut self, event: PickEvent) {
        if let Some(handler) = &mut self.on_pick {
            handler(&event);
        }
    }

    /// Moves the hover to `now`, reporting leave and enter; `true` when it
    /// changed.
    fn set_hover(&mut self, now: Option<RaycastHit>) -> bool {
        let next = now.map(|h| (h.node, h.instance));
        if next == self.hovered {
            return false;
        }
        self.retained.mark(Dirty::PAINT);
        if let Some((node, instance)) = self.hovered.take() {
            self.emit(PickEvent {
                kind: PickKind::HoverLeave,
                node,
                point: None,
                instance,
            });
        }
        if let Some(hit) = now {
            self.hovered = Some((hit.node, hit.instance));
            self.emit(PickEvent {
                kind: PickKind::HoverEnter,
                node: hit.node,
                point: Some(hit.point),
                instance: hit.instance,
            });
        }
        true
    }

    /// Size in logical pixels (dp).
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        self.size = (width.max(1.0), height.max(1.0));
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        self
    }

    /// What screen readers announce: a fixed text or a signal the view
    /// follows.
    pub fn with_label(
        mut self,
        label: impl Into<iron_engine_core::core::prop::Prop<String>>,
    ) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = label;
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// How to operate the view, read after the label (for example
    /// "Arrows turn, + and - zoom, Home frames the scene", in the app's
    /// language).
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// Background, exposure and tone mapping.
    pub fn with_settings(mut self, settings: RenderSettings) -> Self {
        self.settings = settings;
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// `false` draws without anti-aliasing (cheaper on weak GPUs).
    pub fn with_msaa(mut self, msaa: bool) -> Self {
        self.samples = if msaa { 4 } else { 1 };
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// `false` makes the view still: no orbit, not focusable.
    pub fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// Replaces the orbit state.
    pub fn with_orbit(mut self, orbit: OrbitControls) -> Self {
        self.orbit = orbit;
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// The orbit state.
    pub fn orbit(&self) -> &OrbitControls {
        &self.orbit
    }

    /// The camera the view draws with now.
    pub fn camera(&self) -> Camera {
        self.orbit.camera(&self.base_camera)
    }

    /// The shared scene.
    pub fn scene(&self) -> &SceneHandle {
        &self.scene
    }

    /// GPU draws requested so far (diagnostics, tests).
    pub fn requested_draws(&self) -> u64 {
        self.jobs.get()
    }

    /// The texture painted, once created.
    pub fn texture(&self) -> Option<TextureHandle> {
        self.texture.get()
    }

    /// Aims at the whole scene.
    pub fn frame_all(&mut self) {
        let bounds = self.scene.lock().bounds();
        self.retained.mark(Dirty::PAINT);
        if let Some(b) = bounds {
            let fov = match self.base_camera.projection {
                crate::camera::Projection::Perspective { fov_y, .. } => fov_y,
                _ => 45_f32.to_radians(),
            };
            self.orbit.frame(&b, fov);
        }
    }

    fn pixel_size(&self, rect: LayoutRect) -> [u32; 2] {
        let scale = frame_scale_factor();
        // 8192 bounds the request (keeping the aspect ratio); the target
        // then fits it to the device's own limit the same way.
        let px = |v: f32| (v * scale).round().clamp(1.0, 1_048_576.0) as u32;
        crate::render::fit_size([px(rect.width), px(rect.height)], 8192)
    }

    /// Asks for a GPU draw when what the view shows changed.
    fn request_if_changed(&self, rect: LayoutRect) {
        let size = self.pixel_size(rect);
        let (uid, revision) = {
            let s = self.scene.lock();
            (s.uid(), s.revision())
        };
        let camera = self.camera();
        let key = RequestKey {
            scene: uid,
            revision,
            camera: CameraKey::new(&camera),
            size,
            highlight: self.highlight(),
        };
        if self.retry.swap(false, Ordering::Relaxed) {
            self.requested.set(None);
        }
        if self.requested.get() == Some(key) {
            return;
        }
        let texture = match self.texture.get() {
            Some(t) if t.is_live() => t,
            _ => {
                let Ok(t) = TextureHandle::create_gpu_backed(size[0], size[1]) else {
                    return;
                };
                if let Some(wake) = &self.wake {
                    t.watch(wake);
                }
                self.texture.set(Some(t));
                t
            }
        };
        self.requested.set(Some(key));
        self.jobs.set(self.jobs.get() + 1);
        let id = self.id;
        let scene = self.scene.clone();
        let settings = RenderSettings {
            highlight: key.highlight,
            ..self.settings
        };
        let samples = self.samples;
        let guard = RunGuard {
            ran: false,
            retry: self.retry.clone(),
        };
        (self.gpu)(Box::new(move |gpu: &GpuContext| {
            let mut guard = guard;
            guard.ran = true;
            draw_view(gpu, id, &scene, &camera, size, samples, &settings, texture);
        }));
    }

    /// `true` while the player runs or may have a pose to write.
    fn player_busy(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|p| p.is_playing() || self.player_pending.load(Ordering::Relaxed))
    }

    fn changed(&mut self) -> EventResponse {
        self.retained.mark(Dirty::PAINT);
        if let Some(wake) = &self.wake {
            wake();
        }
        EventResponse::Consumed
    }
}

/// Marks a job dropped without running, so the view asks again.
struct RunGuard {
    ran: bool,
    retry: Arc<AtomicBool>,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        if !self.ran {
            self.retry.store(true, Ordering::Relaxed);
        }
    }
}

/// The GPU side of a draw request (UI thread).
#[allow(clippy::too_many_arguments)]
fn draw_view(
    gpu: &GpuContext,
    id: WidgetId,
    scene: &SceneHandle,
    camera: &Camera,
    size: [u32; 2],
    samples: u32,
    settings: &RenderSettings,
    texture: TextureHandle,
) {
    if !texture.is_live() {
        return;
    }
    let _ = VIEWS.try_with(|views| {
        let views = &mut views.borrow_mut().0;
        // Views whose widget is gone released their texture.
        views.retain(|_, v| v.handle.is_live());
        let stale = views
            .get(&id)
            .is_none_or(|v| v.device != gpu.device || v.renderer.sample_count() != samples);
        if stale {
            let mut target = RenderTarget::new(&gpu.device, size[0], size[1], samples);
            if target.attach_handle(texture).is_err() {
                return;
            }
            views.insert(
                id,
                ViewGpu {
                    device: gpu.device.clone(),
                    renderer: SceneRenderer::new(&gpu.device, samples),
                    target,
                    handle: texture,
                },
            );
        }
        let Some(view) = views.get_mut(&id) else {
            return;
        };
        view.target.resize(&gpu.device, size[0], size[1]);
        let scene = scene.lock();
        let drawn = view.renderer.render_if_changed(
            &gpu.device,
            &gpu.queue,
            &scene,
            camera,
            &view.target,
            settings,
        );
        // An error draws nothing and remembers nothing: the picture stays as
        // it was, and the next change of the scene asks again.
        if matches!(drawn, Ok(Some(_))) {
            let _ = texture.touch();
        }
    });
}

impl Drop for Md3Scene3D {
    fn drop(&mut self) {
        self.scene.remove_wake(self.id);
        if let Some(player) = &self.player {
            player.remove_wake(self.id);
        }
        if let Some(t) = self.texture.take() {
            t.release();
        }
        // Free this view's renderer and targets now (widgets live on the
        // UI thread, where the GPU state is), so closing the last 3D view
        // gives its GPU memory back. Not while a draw holds the views (a
        // drop from inside a GPU job): the next draw prunes it then.
        let _ = VIEWS.try_with(|views| {
            let gone = views
                .try_borrow_mut()
                .ok()
                .and_then(|mut v| v.0.remove(&self.id));
            drop(gone);
        });
    }
}

const KEY_PLUS: u32 = vk::Equal;
const KEY_MINUS: u32 = vk::Minus;
const KEY_NUMPAD_PLUS: u32 = vk::NumpadAdd;
const KEY_NUMPAD_MINUS: u32 = vk::NumpadSubtract;
/// Radians per arrow key press.
const KEY_TURN: f32 = 0.15;

impl Widget for Md3Scene3D {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    /// Idle when nothing was marked and the clip player (if any) has nothing
    /// to write: a player that is stopped, paused or finished costs nothing.
    /// Play, resume and seek wake the view, and only `tick` applies the pose,
    /// so a running player or one with a pending pose keeps it visited.
    fn tick_idle(&self) -> bool {
        !self.player_busy() && !self.retained.flags().needs_tick()
    }

    /// The picture is an external texture whose content changes without the
    /// widget being marked (the scene is shared and edited by the app; the
    /// draw request is made in `ordered_paint`), so it is painted every frame.
    fn retains_paint(&self) -> bool {
        false
    }

    fn is_focusable(&self) -> bool {
        self.interactive
    }

    fn is_hit_testable(&self) -> bool {
        self.interactive
    }

    fn requires_ordered_paint(&self) -> bool {
        true
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.drag.map(|_| self.id)
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(self.size.0))
            .with_height(CssValue::Dp(self.size.1));
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if rect.intersect(clip).is_empty() {
            return;
        }
        self.view_height.set(rect.height);
        // Until the first draw arrives, the surface color holds the place.
        let drawn = self
            .texture
            .get()
            .and_then(|t| t.generation())
            .is_some_and(|g| g > 1);
        if !drawn {
            out.push(GpuPrimitiveInstance {
                bounds: rect.to_array(),
                clip_bounds: clip.to_array(),
                bg_color: theme
                    .scheme()
                    .surface_container_highest
                    .to_linear_f32_rgba(),
                ..Default::default()
            });
        }
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        _theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        _overlay: bool,
        out: &mut Vec<PaintCommand>,
    ) {
        iron_engine_core::scene::paint::append_paint(out, primitives, text);
        if rect.intersect(clip).is_empty() {
            return;
        }
        self.request_if_changed(rect);
        let Some(texture) = self.texture.get() else {
            return;
        };
        let Some(generation) = texture.generation() else {
            return;
        };
        if generation <= 1 {
            return;
        }
        out.push(PaintCommand::ExternalTexture {
            texture,
            generation,
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            shape: rect,
            radii: [0.0; 4],
            clip,
            opacity: 1.0,
            filter: TextureFilter::Linear,
        });
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if !self.interactive {
            return EventResponse::Ignored;
        }
        let projection = self.base_camera.projection;
        match &event.kind {
            DomEventKind::PointerDown { x, y, button } => {
                let pan = *button == 1 || *button == 2 || event.modifiers.shift;
                self.retained.mark(Dirty::PAINT);
                self.drag = Some(Drag {
                    mode: if pan { DragMode::Pan } else { DragMode::Rotate },
                    last: (*x, *y),
                    start: (*x, *y),
                    moved: false,
                });
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { x, y } => {
                let Some(mut drag) = self.drag else {
                    // Hover: only with a pick handler (no raycasts otherwise).
                    if self.on_pick.is_none() {
                        return EventResponse::Ignored;
                    }
                    let hit = self.pick_at(x - rect.x, y - rect.y, rect);
                    return if self.set_hover(hit) && self.highlight_hover {
                        self.changed()
                    } else {
                        EventResponse::Ignored
                    };
                };
                // A press that stays within the slop is still a click: the
                // view does not move until the hand clearly drags.
                if !drag.moved {
                    let (sx, sy) = drag.start;
                    if (x - sx).hypot(y - sy) < CLICK_SLOP {
                        return EventResponse::Consumed;
                    }
                    drag.moved = true;
                }
                let (dx, dy) = (x - drag.last.0, y - drag.last.1);
                drag.last = (*x, *y);
                self.drag = Some(drag);
                self.retained.mark(Dirty::PAINT);
                match drag.mode {
                    DragMode::Rotate => self.orbit.rotate(dx, dy),
                    DragMode::Pan => self.orbit.pan(dx, dy, self.view_height.get(), &projection),
                }
                self.changed()
            }
            DomEventKind::PointerUp { x, y, .. } => {
                let Some(drag) = self.drag.take() else {
                    return EventResponse::Ignored;
                };
                self.retained.mark(Dirty::PAINT);
                if !drag.moved && self.on_pick.is_some() {
                    if let Some(hit) = self.pick_at(x - rect.x, y - rect.y, rect) {
                        self.emit(PickEvent {
                            kind: PickKind::Click,
                            node: hit.node,
                            point: Some(hit.point),
                            instance: hit.instance,
                        });
                    }
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                let was = self.drag.take().is_some();
                self.retained.mark(Dirty::PAINT);
                if was {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.drag.is_none() && self.set_hover(None) && self.highlight_hover {
                    self.changed()
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Wheel { .. } => {
                // Up goes nearer.
                let (_, down) = event.kind.wheel_travel().unwrap_or_default();
                if down == 0.0 {
                    return EventResponse::Consumed;
                }
                self.orbit.zoom(1.0015f32.powf(-down.clamp(-600.0, 600.0)));
                self.changed()
            }
            DomEventKind::Pinch { scale, phase, .. } => {
                if matches!(phase, GesturePhase::Started | GesturePhase::Moved) {
                    self.orbit.zoom(*scale);
                    return self.changed();
                }
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { key_code, .. } => {
                match (*key_code, KeyCode::from_vk(*key_code)) {
                    (_, Some(KeyCode::ArrowLeft)) => {
                        self.orbit.yaw = turned(self.orbit.yaw, KEY_TURN)
                    }
                    (_, Some(KeyCode::ArrowRight)) => {
                        self.orbit.yaw = turned(self.orbit.yaw, -KEY_TURN)
                    }
                    (_, Some(KeyCode::ArrowUp)) => {
                        self.orbit.rotate(0.0, -KEY_TURN / self.orbit.rotate_speed)
                    }
                    (_, Some(KeyCode::ArrowDown)) => {
                        self.orbit.rotate(0.0, KEY_TURN / self.orbit.rotate_speed)
                    }
                    (KEY_PLUS | KEY_NUMPAD_PLUS, _) | (_, Some(KeyCode::PageUp)) => {
                        self.orbit.zoom(1.25)
                    }
                    (KEY_MINUS | KEY_NUMPAD_MINUS, _) | (_, Some(KeyCode::PageDown)) => {
                        self.orbit.zoom(0.8)
                    }
                    (_, Some(KeyCode::Home)) => self.frame_all(),
                    (_, Some(KeyCode::Enter)) if self.on_pick.is_some() => {
                        // The keyboard's click: the object in the middle.
                        let center = (rect.width * 0.5, rect.height * 0.5);
                        if let Some(hit) = self.pick_at(center.0, center.1, rect) {
                            self.emit(PickEvent {
                                kind: PickKind::Click,
                                node: hit.node,
                                point: Some(hit.point),
                                instance: hit.instance,
                            });
                        }
                        return EventResponse::Consumed;
                    }
                    _ => return EventResponse::Ignored,
                }
                self.changed()
            }
            DomEventKind::Focus => {
                self.focused = true;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.drag = None;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Image, rect)
            .with_label(self.label.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused);
        if self.interactive {
            node = node.with_description(self.hint.clone());
        }
        Some(node)
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self
            .label_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take)
        {
            self.label = label;
        }
        match &self.player {
            Some(player) => {
                // Cleared first: a wake that arrives meanwhile sets it again.
                self.player_pending.store(false, Ordering::Relaxed);
                player.advance(&self.scene, dt, self.reduced_motion)
            }
            None => false,
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        self.retained.mark(Dirty::PAINT);
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        iron_engine_core::core::prop::Bind::wake(self.label_bind.as_ref(), &wake);
        // Hosts call this again after structural changes: each call
        // replaces this view's wake instead of adding one more.
        if let Some(player) = &self.player {
            // The player's wake also says "there is a pose to write", so the
            // view is not idle until `tick` has applied it.
            let pending = self.player_pending.clone();
            let inner = wake.clone();
            player.set_wake(
                self.id,
                Arc::new(move || {
                    pending.store(true, Ordering::Relaxed);
                    inner();
                }),
            );
        }
        if let Some(t) = self.texture.get() {
            t.watch(&wake);
        }
        self.scene.set_wake(self.id, wake.clone());
        self.wake = Some(wake);
    }
}

/// `yaw` turned by `by` radians, kept within one turn so that holding a key
/// never lets it grow without bound (a drag wraps the same way).
fn turned(yaw: f32, by: f32) -> f32 {
    (yaw + by).rem_euclid(std::f32::consts::TAU)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    // C20: a panic while the wake list was locked must not silence the
    // views (the scene edit still has to wake them).
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn edit_wakes_the_views_after_the_wake_list_was_poisoned() {
        let handle = SceneHandle::new(Scene::new());
        let woke = Arc::new(AtomicUsize::new(0));
        let w = woke.clone();
        handle.set_wake(
            WidgetId::next(),
            Arc::new(move || {
                w.fetch_add(1, Ordering::Relaxed);
            }),
        );
        let wakes = handle.wakes.clone();
        let _ = std::thread::spawn(move || {
            let _guard = wakes.lock().unwrap();
            panic!("poison the wake list");
        })
        .join();
        assert!(handle.wakes.is_poisoned());
        handle.edit(|s| s.set_ambient([0.5; 3]));
        assert_eq!(woke.load(Ordering::Relaxed), 1, "the view was woken");
    }
}
