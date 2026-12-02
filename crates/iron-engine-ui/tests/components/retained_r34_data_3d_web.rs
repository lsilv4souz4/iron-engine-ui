//! Retained contract, batch `data_3d_web`. Each widget of the batch is
//! built inside a root column, settles clean and idle, and an extra frame does
//! no layout work; a public setter then makes the next frame lay out again
//! (or only repaint, for a visual-only change), and it settles again.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3InternalWindow, Md3Switch, WindowControl};

const W: f32 = 600.0;
const H: f32 = 400.0;

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("data 3d web", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        host.settle_frames();
        host
    }
    fn settle_frames(&mut self) {
        for _ in 0..80 {
            self.frame();
            if !self.step() {
                break;
            }
        }
        self.frame();
        self.step();
        self.frame();
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
    fn counters(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn assert_settled(&mut self, what: &str) {
        let clean = self.app.root_widget().map(|r| r.layout_clean());
        assert_eq!(clean, Some(true), "{what} never settles clean");
        let before = self.counters();
        for _ in 0..30 {
            assert!(!self.step(), "{what} keeps animating");
        }
        assert_eq!(
            self.counters().since(before).performed(),
            WorkCounters::default(),
            "idle steps of a settled {what}"
        );
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert_eq!(spent.layout_calls, 0, "{what}: {spent:?}");
        assert_eq!(spent.layout.nodes_created, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_laid_out, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.measure_evals, 0, "{what}: {:?}", spent.layout);
    }
    /// Runs `change` on the widget `T` (the first child of the root column).
    fn change<T: Widget + 'static>(&mut self, change: impl FnOnce(&mut T)) {
        let root = self.app.root_widget_mut().expect("root");
        let column = root
            .as_any_mut()
            .downcast_mut::<FlexContainer>()
            .expect("column");
        let widget = column
            .children_mut()
            .first_mut()
            .and_then(|w| w.as_any_mut().downcast_mut::<T>())
            .expect("widget");
        change(widget);
    }
    /// After `change`, the next frame lays out again and the tree settles.
    fn expect_layout_then_settle(&mut self, what: &str) {
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert!(
            spent.layout_calls > 0,
            "{what}: the change did not lay out again: {spent:?}"
        );
        self.settle_frames();
        self.assert_settled(what);
    }
}

fn column_of(child: impl Widget + 'static) -> FlexContainer {
    let mut column = FlexContainer::col();
    column.add_child(child);
    column
}

fn window() -> Md3InternalWindow {
    Md3InternalWindow::new("Window", 20.0, 20.0, 300.0, 200.0).with_child(Md3Switch::new(true))
}

#[test]
fn a_settled_internal_window_is_clean_idle_and_lays_out_again_when_minimized() {
    let mut host = Host::new(column_of(window()));
    host.assert_settled("internal window");
    host.change::<Md3InternalWindow>(|w| w.activate_control(WindowControl::Minimize));
    host.expect_layout_then_settle("minimized internal window");
}

#[test]
fn an_internal_window_lays_out_again_when_dragged_and_resized() {
    let mut host = Host::new(column_of(window()));
    host.assert_settled("internal window");
    host.change::<Md3InternalWindow>(|w| {
        let rect = LayoutRect::new(20.0, 20.0, 300.0, 200.0);
        // Press the title bar, drag, release: the geometry changes.
        let down = DomEvent::new(DomEventKind::PointerDown {
            x: 60.0,
            y: 30.0,
            button: 0,
        });
        w.handle_event(&down, rect);
        let drag = DomEvent::new(DomEventKind::PointerMove { x: 90.0, y: 50.0 });
        w.handle_event(&drag, rect);
        let up = DomEvent::new(DomEventKind::PointerUp {
            x: 90.0,
            y: 50.0,
            button: 0,
        });
        w.handle_event(&up, rect);
    });
    host.expect_layout_then_settle("dragged internal window");
}

#[cfg(feature = "scene3d")]
mod scene3d {
    use super::*;
    use iron_engine_ui::scene3d::{
        Camera, GpuJob, Light, Md3Scene3D, Node, Scene, SceneHandle, Vec3,
    };
    use std::sync::Arc;

    fn view() -> Md3Scene3D {
        let mut scene = Scene::new();
        scene.add(Node::new("sun").with_light(Light::directional(2.0)));
        let camera = Camera::orthographic(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 2.0);
        // No GPU: the job is dropped and the view keeps its surface color.
        Md3Scene3D::new(SceneHandle::new(scene), camera, Arc::new(|_job: GpuJob| {}))
            .with_size(200.0, 120.0)
    }

    #[test]
    fn a_settled_scene3d_is_clean_idle_and_a_visual_change_does_not_lay_out() {
        let mut host = Host::new(column_of(view()));
        host.assert_settled("3d view");
        host.change::<Md3Scene3D>(|v| {
            v.frame_all();
            assert!(
                v.dirty_flags().is_some_and(|f| f.needs_tick()),
                "frame_all must mark the view"
            );
        });
        host.settle_frames();
        host.assert_settled("3d view after frame_all");
    }

    #[test]
    fn a_scene3d_is_painted_every_frame_because_it_draws_an_external_texture() {
        assert!(!view().retains_paint());
    }
}

#[cfg(feature = "webview")]
mod webview {
    use super::*;
    use iron_engine_ui::webview::{Md3WebView, WebView, WebViewPolicy};

    #[test]
    fn a_settled_webview_is_clean_and_idle() {
        let view = Md3WebView::new(WebView::new(WebViewPolicy::default()))
            .with_height(CssValue::Dp(120.0));
        let mut host = Host::new(column_of(view));
        host.assert_settled("web view");
    }
}
