//! Retained contract, media and indicators group: each migrated
//! widget settles clean, goes idle and, once settled, an extra frame does no
//! layout work.

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::sync::Arc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    AvatarContent, BadgeContent, ImageSource, Md3Avatar, Md3AvatarGroup, Md3BadgedBox,
    Md3CircularProgressIndicator, Md3Image, Md3LinearProgressIndicator, Md3LoadingIndicator,
    Md3MeterGroup, Md3Skeleton, Md3Timeline, Meter, TimelineEvent,
};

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
        let app = WinitApp::new("retained media", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        // Raw RGBA premultiplies on the compute executor, which finishes in
        // real time, not in simulated frames: under a loaded `cargo test` the
        // 80 simulated frames can end before it does. Keep stepping (with a
        // real pause) until the widget goes idle, up to a real-time deadline.
        let deadline = Instant::now() + Duration::from_secs(10);
        for i in 0.. {
            host.frame();
            if !host.step() || Instant::now() > deadline {
                break;
            }
            if i >= 80 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        // The decode thread stores the result and then wakes the host. The
        // widget can adopt the result in between, so that wake may land after
        // it is already idle (one empty host tick). Let it land and absorb it
        // before the idle measurement.
        std::thread::sleep(Duration::from_millis(50));
        host.frame();
        host.step();
        host.frame();
        host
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
        assert_eq!(spent.layout.nodes_changed, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_laid_out, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.measure_evals, 0, "{what}: {:?}", spent.layout);
    }
}

fn rgba_square() -> ImageSource {
    ImageSource::Rgba {
        width: 2,
        height: 2,
        bytes: Arc::from(vec![255u8; 16]),
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_image_is_clean_and_idle() {
    Host::new(Md3Image::new(rgba_square()).with_size(64.0, 64.0)).assert_settled("image");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_avatar_is_clean_and_idle() {
    let avatar = Md3Avatar::new(AvatarContent::Initials("Ana Souza".to_owned()))
        .with_badge(BadgeContent::Count(3));
    Host::new(avatar).assert_settled("avatar");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_avatar_group_is_clean_and_idle() {
    let group = Md3AvatarGroup::new(vec![
        Md3Avatar::new(AvatarContent::Initials("Ana".to_owned())),
        Md3Avatar::new(AvatarContent::Initials("Bia".to_owned())),
        Md3Avatar::new(AvatarContent::Initials("Caio".to_owned())),
    ])
    .with_max(2);
    Host::new(group).assert_settled("avatar group");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_meter_group_is_clean_and_idle() {
    let group = Md3MeterGroup::new(vec![Meter::new("CPU", 40.0), Meter::new("Memory", 70.0)]);
    Host::new(group).assert_settled("meter group");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_timeline_is_clean_and_idle() {
    let timeline = Md3Timeline::new(vec![
        TimelineEvent::new("Created").with_time("10:00"),
        TimelineEvent::new("Sent").with_subtitle("by email"),
    ]);
    Host::new(timeline).assert_settled("timeline");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_skeleton_is_clean_and_idle() {
    // Shimmer off: an animating skeleton keeps ticking by design.
    Host::new(Md3Skeleton::text(3).with_animation(false)).assert_settled("skeleton");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_badged_box_is_clean_and_idle() {
    let badged = Md3BadgedBox::new(
        Md3Skeleton::text(1).with_animation(false),
        BadgeContent::Count(5),
    );
    Host::new(badged).assert_settled("badged box");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_determinate_loading_indicator_is_clean_and_idle() {
    // Determinate: the indeterminate wave keeps animating by design.
    let mut indicator = Md3LoadingIndicator::new("Loading");
    indicator.set_progress(0.5);
    Host::new(indicator).assert_settled("loading indicator");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_linear_progress_indicator_is_clean_and_idle() {
    Host::new(Md3LinearProgressIndicator::determinate("Uploading", 0.5))
        .assert_settled("linear progress indicator");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_settled_circular_progress_indicator_is_clean_and_idle() {
    Host::new(Md3CircularProgressIndicator::determinate("Syncing", 0.5))
        .assert_settled("circular progress indicator");
}

#[cfg(feature = "charts")]
#[test]
fn a_settled_chart_is_clean_and_idle() {
    use iron_engine_ui::charts::{Md3Chart, Series};
    let chart = Md3Chart::area(vec![Series::from_values("A", &[1.0, 3.0, 2.0])]);
    Host::new(chart).assert_settled("chart");
}
