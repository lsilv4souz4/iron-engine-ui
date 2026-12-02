//! Costs of `iron-components` paths that were optimized,
//! measured before and after each change. Time is noisy, so it is asserted
//! only when `IRON_TIME_BUDGETS` is set (the battery's serial step); run them
//! in release:
//! `cargo test --release -p iron-engine-ui --test perf components_r52 -- --nocapture`.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    BreadcrumbItem, Md3AdaptiveScaffold, Md3Breadcrumb, Md3DatePicker, NavigationItem,
};
use std::time::{Duration, Instant};

const W: u32 = 1280;
const H: u32 = 800;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or_default()
}

/// Median time of `run`, in microseconds, over `count` runs.
fn time_us(count: usize, mut run: impl FnMut()) -> f64 {
    let mut samples = Vec::with_capacity(count);
    for _ in 0..count {
        let started = Instant::now();
        run();
        samples.push(started.elapsed().as_secs_f64() * 1e6);
    }
    median(samples)
}

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let mut host = Self {
            app: WinitApp::new("perf", W, H).with_root(root),
            now: Instant::now(),
        };
        for _ in 0..30 {
            host.frame();
        }
        host
    }
    /// One frame as the window makes it; returns its time in microseconds.
    fn frame(&mut self) -> f64 {
        self.now += Duration::from_millis(16);
        let started = Instant::now();
        self.app.drain_pending_tasks();
        self.app.step_frame_with_now(self.now);
        assert!(self.app.build_main_scene(W, H));
        started.elapsed().as_secs_f64() * 1e6
    }
    fn theme(&self) -> &ThemeManager {
        self.app.theme_manager()
    }
}

/// One text pass and one accessibility pass of a date picker (the
/// header title and its wrap were rebuilt for every day cell).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_date_picker_text_and_a11y() {
    let host = Host::new(FlexContainer::col());
    let picker = Md3DatePicker::new(2026, 11);
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 420.0);
    let text = time_us(400, || {
        let mut out = Vec::new();
        picker.render_text(rect, rect, host.theme(), &mut out);
        std::hint::black_box(out);
    });
    let a11y = time_us(400, || {
        std::hint::black_box(picker.virtual_accessibility_nodes(rect));
    });
    println!("Md3DatePicker: render_text {text:.1} us, a11y nodes {a11y:.1} us");
    if crate::support::time_budgets() {
        // About 15.2 us (text) and 8.6 us (a11y) (release, Windows); the
        // limit leaves room for a slower run.
        assert!(text < 40.0, "render_text {text:.1} us");
        assert!(a11y < 22.0, "a11y nodes {a11y:.1} us");
    }
}

fn scaffold(count: usize) -> Md3AdaptiveScaffold {
    let items = (0..count)
        .map(|i| {
            NavigationItem::new(
                format!("Destination number {i} with a long label"),
                md3_icons::Md3IconPaths::HOME,
                i == 0,
            )
        })
        .collect();
    Md3AdaptiveScaffold::new(items)
}

/// Paint, accessibility, and the clean/idle queries of an adaptive
/// scaffold with 30 destinations, as a drawer (each item's box wrapped
/// every label).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_adaptive_scaffold() {
    let host = Host::new(FlexContainer::col());
    let s = scaffold(30);
    let rect = LayoutRect::new(0.0, 0.0, 1200.0, 800.0);
    let paint = time_us(200, || {
        let (mut shapes, mut text) = (Vec::new(), Vec::new());
        s.render(rect, rect, host.theme(), &mut shapes);
        s.render_text(rect, rect, host.theme(), &mut text);
        std::hint::black_box((shapes, text));
    });
    let a11y = time_us(200, || {
        std::hint::black_box(s.virtual_accessibility_nodes(rect));
    });
    let queries = time_us(2000, || {
        std::hint::black_box((s.layout_clean(), s.tick_idle()));
    });
    println!(
        "Md3AdaptiveScaffold (30): paint {paint:.1} us, a11y {a11y:.1} us, clean+idle {queries:.2} us"
    );
    if crate::support::time_budgets() {
        // About 8.7 us (paint) and 1.6 us (a11y) (release, Windows); the
        // limit leaves room for a slower run. The clean+idle queries (under 10 ns)
        // are too small to hold to a number.
        assert!(paint < 22.0, "paint {paint:.1} us");
        assert!(a11y < 5.0, "a11y {a11y:.1} us");
    }
}

/// Pointer moves over a breadcrumb of 12 items (each one planned the
/// trail again, shaping every label).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_breadcrumb_moves() {
    let items = (0..12)
        .map(|i| BreadcrumbItem::new(format!("Folder {i}")))
        .collect();
    let mut crumb = Md3Breadcrumb::new(items);
    let rect = LayoutRect::new(0.0, 0.0, 600.0, 48.0);
    let mut x = 0.0;
    let moves = time_us(2000, || {
        x = (x + 7.0) % 600.0;
        let point = LogicalPoint::new(x, 24.0);
        std::hint::black_box(crumb.cursor_at(point, rect));
        let event = iron_engine_ui::js::events::DomEvent::with_coords(
            iron_engine_ui::js::events::DomEventKind::PointerMove { x, y: 24.0 },
            x,
            24.0,
        );
        std::hint::black_box(crumb.handle_event(&event, rect));
    });
    println!("Md3Breadcrumb (12): pointer move {moves:.2} us");
    if crate::support::time_budgets() {
        // About 2.5 us (release, Windows); the limit leaves room for a
        // slower run.
        assert!(moves < 7.0, "pointer move {moves:.2} us");
    }
}

/// Frames while a snackbar message rests on screen (the snackbar was
/// never idle while a message showed, so no frame was skipped).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_snackbar_at_rest() {
    use iron_engine_ui::widgets::{
        Md3Snackbar, SnackbarController, SnackbarDuration, SnackbarMessage,
    };
    let controller = SnackbarController::new();
    let mut page = FlexContainer::col();
    for i in 0..50 {
        page.add_child(Md3Text::new(format!("Row {i}")));
    }
    page.add_child(Md3Snackbar::new(controller.clone()));
    let mut host = Host::new(page);
    controller.show(
        SnackbarMessage::new("File saved to the documents folder")
            .with_action("Undo")
            .with_duration(SnackbarDuration::Indefinite),
    );
    for _ in 0..60 {
        host.frame();
    }
    let before = host.app.paint_stats();
    let frames: Vec<f64> = (0..60).map(|_| host.frame()).collect();
    let stats = host.app.paint_stats().since(before);
    let frame = median(frames);
    println!(
        "Md3Snackbar shown: frame {frame:.1} us, frames skipped {}/60, widgets rendered {}",
        stats.frames_skipped, stats.widgets_rendered
    );
    if crate::support::time_budgets() {
        // About 0.9 us (release, Windows); the limit leaves room for a
        // slower run (a skipped frame costs about a microsecond).
        assert!(frame < 5.0, "frame at rest {frame:.1} us");
    }
}

/// Frames while three toasts rest on screen.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_toasts_at_rest() {
    use iron_engine_ui::widgets::{
        Md3ToastHost, Notification, NotificationController, NotificationDuration,
    };
    let controller = NotificationController::new();
    let mut page = FlexContainer::col();
    for i in 0..50 {
        page.add_child(Md3Text::new(format!("Row {i}")));
    }
    let mut host = Host::new(Md3ToastHost::new(controller.clone(), page));
    for i in 0..3 {
        controller.show(
            Notification::new(format!("Notice {i}: sync finished successfully"))
                .with_duration(NotificationDuration::Indefinite),
        );
    }
    for _ in 0..60 {
        host.frame();
    }
    let before = host.app.paint_stats();
    let frames: Vec<f64> = (0..60).map(|_| host.frame()).collect();
    let stats = host.app.paint_stats().since(before);
    let frame = median(frames);
    println!(
        "Md3ToastHost (3 toasts): frame {frame:.1} us, frames skipped {}/60",
        stats.frames_skipped
    );
    if crate::support::time_budgets() {
        // About 0.8 us (release, Windows); the limit leaves room for a
        // slower run (a skipped frame costs about a microsecond).
        assert!(frame < 5.0, "frame at rest {frame:.1} us");
    }
}

/// Layouts during a carousel slide asked by its controller.
#[test]
#[cfg(feature = "components-media")]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_carousel_slide() {
    use iron_engine_ui::widgets::{CarouselController, Md3Carousel};
    let controller = CarouselController::default();
    let pages: Vec<Box<dyn Widget>> = (0..20)
        .map(|i| {
            let mut card = FlexContainer::col();
            for j in 0..10 {
                card.add_child(Md3Text::new(format!("Page {i}, row {j}")));
            }
            Box::new(card) as Box<dyn Widget>
        })
        .collect();
    let mut host = Host::new(Md3Carousel::new(pages, controller.clone()).with_page_width(300.0));
    let before = host.app.paint_stats();
    controller.select(6);
    let frames: Vec<f64> = (0..60).map(|_| host.frame()).collect();
    let stats = host.app.paint_stats().since(before);
    let total = frames.iter().sum::<f64>();
    println!(
        "Md3Carousel slide: 60 frames {total:.0} us in all, frames laid out {}/60, widgets rendered {}",
        stats.repaint.layout, stats.widgets_rendered
    );
    if crate::support::time_budgets() {
        // About 2.7 ms for the 60 frames (release, Windows); the limit
        // leaves room for a slower run.
        assert!(total < 7_000.0, "60 frames {total:.0} us");
    }
}

/// The overlay passes of a toast host with three toasts (each pass
/// wrapped every message several times), and pointer moves over a toast
/// (each event cloned the notification).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_toast_passes() {
    use iron_engine_ui::widgets::{Md3ToastHost, Notification, NotificationController};
    let host_app = Host::new(FlexContainer::col());
    let controller = NotificationController::new();
    let mut toasts = Md3ToastHost::new(controller.clone(), Md3Text::new("components"));
    let ids: Vec<_> = (0..3)
        .map(|i| {
            controller.show(
                Notification::new(format!(
                    "Notice {i}: syncing the folder files finished successfully"
                ))
                .with_action_label("Open"),
            )
        })
        .collect();
    let _ = toasts.tick(0.016);
    let rect = LayoutRect::new(0.0, 0.0, 1280.0, 800.0);
    let theme = host_app.theme();
    let passes = time_us(400, || {
        let (mut shapes, mut text) = (Vec::new(), Vec::new());
        let (mut hits, mut boxes) = (Vec::new(), std::collections::HashMap::new());
        toasts.render_overlay(rect, rect, theme, &mut shapes);
        toasts.render_overlay_text(rect, rect, theme, &mut text);
        toasts.collect_overlay_hit_boxes(rect, rect, &mut hits, &mut boxes);
        std::hint::black_box((shapes, text, hits, boxes));
    });
    let mut x = 300.0;
    let first = ids.first().copied();
    let moves = time_us(2000, || {
        x = 300.0 + (x + 5.0) % 400.0;
        let event = iron_engine_ui::js::events::DomEvent::with_coords(
            iron_engine_ui::js::events::DomEventKind::PointerMove { x, y: 760.0 },
            x,
            760.0,
        );
        if let Some(id) = first {
            std::hint::black_box(toasts.dispatch_to_toast(id, &event, rect));
        }
    });
    println!("Md3ToastHost (3): overlay passes {passes:.1} us, pointer move {moves:.2} us");
    if crate::support::time_budgets() {
        // About 4.6 us (passes) and 0.4 us (pointer move) (release,
        // Windows); the limit leaves room for a slower run.
        assert!(passes < 12.0, "overlay passes {passes:.1} us");
        assert!(moves < 2.0, "pointer move {moves:.2} us");
    }
}

/// Hovering a button in and out on a page while a snackbar message
/// rests on screen (the snackbar was never idle: every tick pass visited
/// it, repainted it and cloned its message).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_snackbar_while_hovering() {
    use iron_engine_ui::widgets::{
        Md3Snackbar, SnackbarController, SnackbarDuration, SnackbarMessage,
    };
    let controller = SnackbarController::new();
    let mut page = FlexContainer::col();
    let button = Md3Button::new("components", ButtonVariant::Filled);
    let button_id = button.id();
    page.add_child(button);
    for i in 0..60 {
        page.add_child(Md3Text::new(format!("Row {i}")));
    }
    page.add_child(Md3Snackbar::new(controller.clone()));
    let mut host = Host::new(page);
    controller.show(
        SnackbarMessage::new("File saved to the documents folder")
            .with_action("Undo")
            .with_duration(SnackbarDuration::Indefinite),
    );
    for _ in 0..60 {
        host.frame();
    }
    let rect = host.app.widget_rect(button_id).unwrap_or_default();
    let inside = LogicalPoint::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    let outside = LogicalPoint::new(1200.0, 20.0);
    let before = host.app.paint_stats();
    let mut total = 0.0;
    for i in 0..60 {
        let started = Instant::now();
        host.app
            .pointer_moved(if i % 2 == 0 { inside } else { outside });
        total += started.elapsed().as_secs_f64() * 1e6;
        for _ in 0..8 {
            total += host.frame();
        }
    }
    let stats = host.app.paint_stats().since(before);
    println!(
        "Md3Snackbar shown, 60 hovers: {total:.0} us in all, widgets rendered {}",
        stats.widgets_rendered
    );
    if crate::support::time_budgets() {
        // About 2.6 ms for the 60 hovers (540 frames) (release, Windows);
        // the limit leaves room for a slower run.
        assert!(total < 6_500.0, "60 hovers {total:.0} us");
    }
}

/// Pointer moves over a button group (5 labelled buttons) and over a
/// split pane (4 panes): each move rebuilt the geometry with allocations
/// (and, in the group, shaped every label again).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_geometry_moves() {
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::widgets::{
        ButtonGroupItem, ButtonGroupVariant, Md3ButtonGroup, Md3SplitPane, SplitPaneAxis,
    };
    let items = ["Day", "Week", "Month", "Quarter", "Year"]
        .into_iter()
        .map(ButtonGroupItem::text)
        .collect();
    let mut group = Md3ButtonGroup::new("components", items, ButtonGroupVariant::Standard);
    let rect = LayoutRect::new(0.0, 0.0, 600.0, 48.0);
    let mut x = 0.0;
    let group_moves = time_us(4000, || {
        x = (x + 7.0) % 600.0;
        let event = DomEvent::with_coords(DomEventKind::PointerMove { x, y: 24.0 }, x, 24.0);
        std::hint::black_box(group.handle_event(&event, rect));
    });
    let panes: Vec<Box<dyn Widget>> = (0..4)
        .map(|i| Box::new(Md3Text::new(format!("Panel {i}"))) as Box<dyn Widget>)
        .collect();
    let mut split = Md3SplitPane::new("components", SplitPaneAxis::Horizontal, panes);
    let rect = LayoutRect::new(0.0, 0.0, 1200.0, 600.0);
    let mut x = 0.0;
    let split_moves = time_us(4000, || {
        x = (x + 11.0) % 1200.0;
        let point = LogicalPoint::new(x, 300.0);
        std::hint::black_box(split.cursor_at(point, rect));
        let event = DomEvent::with_coords(DomEventKind::PointerMove { x, y: 300.0 }, x, 300.0);
        std::hint::black_box(split.handle_event(&event, rect));
    });
    println!(
        "pointer move: Md3ButtonGroup (5) {group_moves:.2} us, Md3SplitPane (4) {split_moves:.2} us"
    );
    if crate::support::time_budgets() {
        // About 0.10 us (group) and 0.30 us (split pane) (release,
        // Windows); the limit leaves room for a slower run.
        assert!(group_moves < 0.3, "button group move {group_moves:.2} us");
        assert!(split_moves < 1.0, "split pane move {split_moves:.2} us");
    }
}

/// The clean query of an open modal with 300 lines of content (it
/// walked the whole content tree, uncached, on every query).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn components_r52_open_modal_queries() {
    use iron_engine_ui::widgets::ModalController;
    let controller = ModalController::new();
    let mut content = FlexContainer::col();
    for i in 0..300 {
        content.add_child(Md3Text::new(format!("Row {i}")));
    }
    let modal = Md3Modal::new(Md3Text::new("Page"), content, controller.clone());
    let mut host = Host::new(modal);
    controller.open();
    for _ in 0..60 {
        host.frame();
    }
    let clean = time_us(2000, || {
        if let Some(root) = host.app.root_widget() {
            std::hint::black_box(root.layout_clean());
        }
    });
    println!("Md3Modal open (300 lines): layout_clean {clean:.2} us");
    if crate::support::time_budgets() {
        // Under 0.01 us (release, Windows; the answer is cached). Walking
        // the 300 lines on every query would cost tens of microseconds.
        assert!(clean < 2.0, "layout_clean {clean:.2} us");
    }
}
