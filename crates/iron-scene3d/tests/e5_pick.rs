//! E5: clicking and hovering on objects, and the hover highlight.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_gpu_wgpu::read_texture_rgba_async;
use iron_scene3d::{
    Camera, GpuJob, GpuSource, Light, LinearRgba, Material, Md3Scene3D, Mesh, Node, NodeId,
    PickEvent, PickKind, RenderSettings, RenderTarget, Scene, SceneHandle, SceneRenderer, Vec3,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// The view sits at (100, 50) in the window, 200 x 100 dp.
const RECT: LayoutRect = LayoutRect {
    x: 100.0,
    y: 50.0,
    width: 200.0,
    height: 100.0,
};

/// Two boxes side by side: "left" at x = -1 and "right" at x = +1 (the
/// view shows x from -2 to 2, so they sit at 25% and 75% of its width).
fn scene() -> (SceneHandle, NodeId, NodeId) {
    let mut s = Scene::new();
    let cube = s.add_mesh(Mesh::cuboid(Vec3::ONE));
    let m = s.add_material(Material::color(LinearRgba::hex(0x808080)));
    let left = s.add(
        Node::new("left")
            .with_mesh(cube, m)
            .with_translation(Vec3::new(-1.0, 0.0, 0.0)),
    );
    let right = s.add(
        Node::new("right")
            .with_mesh(cube, m)
            .with_translation(Vec3::new(1.0, 0.0, 0.0)),
    );
    s.add(Node::new("sun").with_light(Light::directional(2.0)));
    (SceneHandle::new(s), left, right)
}

fn camera() -> Camera {
    Camera::orthographic(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 2.0)
}

/// Window coordinates of the view's point `(fx, fy)` (fractions of its size).
fn at(fx: f32, fy: f32) -> (f32, f32) {
    (RECT.x + RECT.width * fx, RECT.y + RECT.height * fy)
}

struct Harness {
    view: Md3Scene3D,
    events: Rc<RefCell<Vec<PickEvent>>>,
    jobs: Arc<AtomicUsize>,
    _kept: Arc<Mutex<Vec<GpuJob>>>,
}

impl Harness {
    fn new() -> (Self, NodeId, NodeId) {
        let (handle, left, right) = scene();
        let jobs = Arc::new(AtomicUsize::new(0));
        let kept: Arc<Mutex<Vec<GpuJob>>> = Arc::new(Mutex::new(Vec::new()));
        let (j, k) = (jobs.clone(), kept.clone());
        let source: GpuSource = Arc::new(move |job| {
            j.fetch_add(1, Ordering::Relaxed);
            k.lock().unwrap().push(job);
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let e = events.clone();
        let view = Md3Scene3D::new(handle, camera(), source)
            .with_size(RECT.width, RECT.height)
            .with_on_pick(move |ev| e.borrow_mut().push(*ev));
        (
            Self {
                view,
                events,
                jobs,
                _kept: kept,
            },
            left,
            right,
        )
    }

    fn send(&mut self, kind: DomEventKind) -> EventResponse {
        self.view.handle_event(&DomEvent::new(kind), RECT)
    }

    fn paint(&self) {
        let mut out = Vec::new();
        self.view.ordered_paint(
            RECT,
            RECT,
            &ThemeManager::default(),
            &[],
            &[],
            false,
            &mut out,
        );
    }

    fn take(&self) -> Vec<(PickKind, NodeId)> {
        self.events
            .borrow_mut()
            .drain(..)
            .map(|e| (e.kind, e.node))
            .collect()
    }
}

#[test]
fn a_click_reports_the_object_under_the_pointer() {
    let (mut h, left, right) = Harness::new();
    let (x, y) = at(0.25, 0.5);
    h.send(DomEventKind::PointerDown { x, y, button: 0 });
    // A tiny wobble is still a click, and does not turn the view.
    let yaw = h.view.orbit().yaw;
    h.send(DomEventKind::PointerMove { x: x + 2.0, y });
    assert_eq!(h.view.orbit().yaw, yaw);
    h.send(DomEventKind::PointerUp {
        x: x + 2.0,
        y,
        button: 0,
    });
    let got = h.take();
    assert!(got.contains(&(PickKind::Click, left)), "{got:?}");
    let (x, y) = at(0.75, 0.5);
    h.send(DomEventKind::PointerDown { x, y, button: 0 });
    h.send(DomEventKind::PointerUp { x, y, button: 0 });
    assert!(h.take().contains(&(PickKind::Click, right)));
    // Empty space: no click event.
    let (x, y) = at(0.5, 0.05);
    h.send(DomEventKind::PointerDown { x, y, button: 0 });
    h.send(DomEventKind::PointerUp { x, y, button: 0 });
    assert!(!h.take().iter().any(|e| e.0 == PickKind::Click));
}

#[test]
fn a_drag_turns_the_view_and_is_not_a_click() {
    let (mut h, _, _) = Harness::new();
    let (x, y) = at(0.25, 0.5);
    h.send(DomEventKind::PointerDown { x, y, button: 0 });
    h.send(DomEventKind::PointerMove { x: x + 40.0, y });
    h.send(DomEventKind::PointerUp {
        x: x + 40.0,
        y,
        button: 0,
    });
    assert!(!h.take().iter().any(|e| e.0 == PickKind::Click));
}

#[test]
fn hovering_enters_and_leaves_and_redraws_only_on_change() {
    let (mut h, left, right) = Harness::new();
    h.paint();
    assert_eq!(h.jobs.load(Ordering::Relaxed), 1);
    let (x, y) = at(0.25, 0.5);
    assert_eq!(
        h.send(DomEventKind::PointerMove { x, y }),
        EventResponse::Consumed
    );
    assert_eq!(h.take(), [(PickKind::HoverEnter, left)]);
    assert_eq!(h.view.hovered(), Some(left));
    h.paint();
    assert_eq!(
        h.jobs.load(Ordering::Relaxed),
        2,
        "the highlight is a new draw"
    );
    // Moving within the same object: nothing new.
    assert_eq!(
        h.send(DomEventKind::PointerMove { x: x + 3.0, y }),
        EventResponse::Ignored
    );
    h.paint();
    assert_eq!(h.jobs.load(Ordering::Relaxed), 2);
    assert!(h.take().is_empty());
    // To the other box: leave, then enter.
    let (x, y) = at(0.75, 0.5);
    h.send(DomEventKind::PointerMove { x, y });
    assert_eq!(
        h.take(),
        [(PickKind::HoverLeave, left), (PickKind::HoverEnter, right)]
    );
    // Out of the view.
    h.send(DomEventKind::PointerLeave);
    assert_eq!(h.take(), [(PickKind::HoverLeave, right)]);
    assert_eq!(h.view.hovered(), None);
}

#[test]
fn enter_picks_the_object_in_the_middle() {
    let (handle, _, _) = scene();
    let middle = handle.edit(|s| {
        let cube = s.add_mesh(Mesh::cuboid(Vec3::splat(0.5)));
        let m = s.add_material(Material::default());
        s.add(Node::new("middle").with_mesh(cube, m))
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let e = events.clone();
    let mut view = Md3Scene3D::new(handle, camera(), Arc::new(|_job: GpuJob| {}))
        .with_on_pick(move |ev| e.borrow_mut().push(*ev));
    let enter = DomEvent::new(DomEventKind::KeyDown {
        key_code: 13,
        shift: false,
        ctrl: false,
        alt: false,
    });
    assert_eq!(view.handle_event(&enter, RECT), EventResponse::Consumed);
    assert_eq!(
        events.borrow().first().map(|e| (e.kind, e.node)),
        Some((PickKind::Click, middle))
    );
}

#[test]
fn without_a_handler_hovering_costs_nothing() {
    let (handle, _, _) = scene();
    let mut view = Md3Scene3D::new(handle, camera(), Arc::new(|_job: GpuJob| {}));
    let (x, y) = at(0.25, 0.5);
    let r = view.handle_event(&DomEvent::new(DomEventKind::PointerMove { x, y }), RECT);
    assert_eq!(r, EventResponse::Ignored);
    assert_eq!(view.hovered(), None);
}

#[iron_wasm_test::gpu_test]
async fn the_highlight_tints_only_the_chosen_node() {
    let (handle, left, _) = scene();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("adapter");
    let (device, queue) = adapter
        .request_device(&Default::default())
        .await
        .expect("device");
    let target = RenderTarget::new(&device, 40, 20, 1);
    let mut renderer = SceneRenderer::new(&device, 1);
    let shot = async |settings: &RenderSettings, renderer: &mut SceneRenderer| {
        renderer
            .render(
                &device,
                &queue,
                &handle.lock(),
                &camera(),
                &target,
                settings,
            )
            .unwrap();
        read_texture_rgba_async(
            &device,
            &queue,
            target.color_texture(),
            [0, 0, 40, 20],
            true,
        )
        .await
        .unwrap()
        .data
    };
    let px = |d: &[u8], x: u32| {
        let i = ((10 * 40 + x) * 4) as usize;
        [d[i], d[i + 1], d[i + 2]]
    };
    let plain = shot(&RenderSettings::default(), &mut renderer).await;
    let lit = shot(
        &RenderSettings {
            highlight: Some(left),
            ..RenderSettings::default()
        },
        &mut renderer,
    )
    .await;
    let (l0, l1) = (px(&plain, 10), px(&lit, 10));
    let (r0, r1) = (px(&plain, 30), px(&lit, 30));
    assert!(
        l1[2] > l0[2] + 20,
        "the left box turns bluer: {l0:?} -> {l1:?}"
    );
    assert_eq!(r0, r1, "the right box is untouched");
}
