//! The telemetry names why a frame could not reuse the previous one
//! whole (`PaintStats::repaint`). At rest it names nothing; a frame painted at
//! rest says what caused it, so a stray repaint is diagnosed from the
//! counters, without reading the engine.
#![allow(clippy::expect_used)]
use iron_engine_ui::core::paint_cache::RepaintReasons;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{core::diagnostics::UiDiagnostics, prelude::*, render::TextureHandle};
use std::sync::Arc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: u32 = 640;
const H: u32 = 480;

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(label: Signal<String>) -> Self {
        let mut root = FlexContainer::col();
        root.add_child(Md3Text::new(Prop::derived(move || label.get())));
        root.add_child(Md3Button::new("Open", ButtonVariant::Tonal));
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("repaint reasons", W, H)
            .with_diagnostics(diagnostics.clone())
            .with_retained_paint(true)
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        // The first frames settle the new widgets (motion policy, layout).
        for _ in 0..5 {
            host.frame();
        }
        host
    }

    fn frame(&mut self) {
        self.app.drain_pending_tasks();
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now);
        assert!(self.app.build_main_scene(W, H));
    }

    /// Repaint reasons and skipped frames of one frame after `change`.
    fn frame_after(&mut self, change: impl FnOnce()) -> (RepaintReasons, u64) {
        let before = self.diagnostics.frame_counters();
        change();
        self.frame();
        let paint = self.diagnostics.frame_counters().since(before).work.paint;
        (paint.repaint, paint.frames_skipped)
    }
}

#[test]
fn a_frame_at_rest_names_no_reason() {
    let mut host = Host::new(Signal::new("Ready".into()));
    let (reasons, skipped) = host.frame_after(|| {});
    assert_eq!(reasons, RepaintReasons::default());
    assert_eq!(skipped, 1, "the previous frame is reused whole");
}

#[test]
fn a_marked_widget_is_named_as_the_reason() {
    let label = Signal::new("Ready".into());
    let mut host = Host::new(label);
    let (reasons, skipped) = host.frame_after(|| label.set("Saved".into()));
    assert_eq!(skipped, 0);
    assert_eq!(
        reasons.layout + reasons.widget_marks,
        1,
        "one repaint, caused by the widget: {reasons:?}"
    );
    assert_eq!(reasons.textures, 0, "{reasons:?}");
}

/// A texture watched on this thread, written while nothing in this window
/// uses it: the window repaints and the telemetry says it was a texture.
#[test]
fn a_watched_texture_written_is_named_as_the_reason() {
    let mut host = Host::new(Signal::new("Ready".into()));
    let texture = TextureHandle::create(2, 2, vec![255; 16]).expect("texture");
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    texture.watch(&wake);
    let (reasons, skipped) = host.frame_after(|| {
        texture.write(|px| px.fill(7)).expect("write");
    });
    assert_eq!(skipped, 0);
    assert_eq!(
        reasons,
        RepaintReasons {
            textures: 1,
            ..RepaintReasons::default()
        }
    );
    texture.release();
}

/// Two windows on one thread: a change in window A does not repaint window
/// B. Each window looks at the marks of its own tree, not at the thread's
/// count, so B, woken with nothing of its own changed, reuses its last frame.
#[test]
fn a_change_in_another_window_leaves_this_window_at_rest() {
    let label_a = Signal::new("Ready".into());
    let mut window_a = Host::new(label_a);
    let mut window_b = Host::new(Signal::new("Ready".into()));
    label_a.set("Saved".into());
    window_a.frame();
    let (reasons, skipped) = window_b.frame_after(|| {});
    assert_eq!(reasons, RepaintReasons::default(), "{reasons:?}");
    assert_eq!(skipped, 1, "window B reuses its frame whole");
    // B still repaints for a change of its own.
    let label_b = Signal::new("Ready".into());
    let mut window_c = Host::new(label_b);
    let (reasons, skipped) = window_c.frame_after(|| label_b.set("Saved".into()));
    assert_eq!(skipped, 0, "{reasons:?}");
}

/// A defect case: a texture watched and written on another thread
/// (another window, a video worker) must not repaint this window. Before the
/// fix this window repainted once per write and the telemetry now names it
/// (`textures`); after the fix the frame is skipped.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn a_texture_written_on_another_thread_leaves_this_window_at_rest() {
    let mut host = Host::new(Signal::new("Ready".into()));
    let (reasons, skipped) = host.frame_after(|| {
        std::thread::spawn(|| {
            let texture = TextureHandle::create(2, 2, vec![255; 16]).expect("texture");
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
            texture.watch(&wake);
            texture.write(|px| px.fill(7)).expect("write");
            texture.release();
        })
        .join()
        .expect("thread");
    });
    assert_eq!(reasons, RepaintReasons::default(), "{reasons:?}");
    assert_eq!(skipped, 1);
}
