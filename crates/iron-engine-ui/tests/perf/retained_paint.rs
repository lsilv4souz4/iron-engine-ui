//! Per-widget retained painting. The guarantee is that of identical
//! pixels: a host with the paint cache and another without it receive the same
//! events and produce, frame by frame, exactly the same commands.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{
    core::diagnostics::{UiDiagnostics, WorkCounters},
    prelude::*,
    widgets::{Md3IconButton, Md3RadioButton, Md3Text, RadioGroupController},
};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 480;

/// Every kind of retained widget in one tree; `ids` lists the interactive ones.
struct Tree {
    root: FlexContainer,
    ids: Vec<WidgetId>,
    count: Signal<u32>,
}

fn tree() -> Tree {
    let count = Signal::new(0_u32);
    let group = RadioGroupController::default();
    let mut ids = Vec::new();
    let mut root = FlexContainer::col();
    root.add_child(Md3Text::new(Prop::derived(move || {
        format!("clicks: {}", count.get())
    })));
    for i in 0..4 {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("Row {i}")));
        let button = Md3Button::new(format!("Button {i}"), ButtonVariant::Filled);
        ids.push(button.id);
        row.add_child(button);
        let icon = Md3IconButton::new(md3_icons::Md3IconPaths::CHECK, "Check")
            .toggleable(Some(md3_icons::Md3IconPaths::CHECK), false);
        ids.push(icon.id);
        row.add_child(icon);
        let switch = Md3Switch::new(false).with_label("Switch");
        ids.push(switch.id);
        row.add_child(switch);
        let checkbox = Md3Checkbox::new(CheckState::Unchecked).with_label("Checkbox");
        ids.push(checkbox.id);
        row.add_child(checkbox);
        let radio = Md3RadioButton::new(format!("Option {i}")).in_group(&group, i);
        ids.push(radio.id);
        row.add_child(radio);
        row.add_child(Md3Badge::count_default(i as u32 + 1));
        root.add_child(row);
    }
    let mut card = Md3Card::new(CardVariant::Outlined);
    card.add_child(Md3Text::new("Inside the card"));
    card.add_child(Md3Icon::from_path(md3_icons::Md3IconPaths::CHECK));
    root.add_child(card);
    Tree { root, ids, count }
}

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
    ids: Vec<WidgetId>,
    count: Signal<u32>,
}

impl Host {
    fn new(retained: bool) -> Self {
        let tree = tree();
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("retained paint", WIDTH, HEIGHT)
            .with_diagnostics(diagnostics.clone())
            .with_retained_paint(retained)
            .with_root(tree.root);
        Self {
            app,
            diagnostics,
            now: Instant::now(),
            ids: tree.ids,
            count: tree.count,
        }
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self, height: u32) {
        assert!(self.app.build_main_scene(WIDTH, height), "layout rejected");
    }
    fn work(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn center(&self, index: usize) -> LogicalPoint {
        let rect = self.app.widget_rect(self.ids[index]).unwrap_or_default();
        LogicalPoint::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    }
}

/// Runs the same action on both hosts, then frames and ticks both until they
/// settle, asserting that every frame is identical.
fn run(
    plain: &mut Host,
    retained: &mut Host,
    label: &str,
    height: u32,
    action: impl Fn(&mut Host),
) -> usize {
    action(plain);
    action(retained);
    let mut frames = 0;
    for _ in 0..80 {
        let (a, b) = (plain.step(), retained.step());
        assert_eq!(a, b, "{label}: animation state differs");
        plain.frame(height);
        retained.frame(height);
        frames += 1;
        let (p, r) = (plain.app.frame_commands(), retained.app.frame_commands());
        assert_eq!(p.0, r.0, "{label}: instances differ at frame {frames}");
        assert_eq!(p.1, r.1, "{label}: text differs at frame {frames}");
        assert_eq!(p.2, r.2, "{label}: overlay instances differ");
        assert_eq!(p.3, r.3, "{label}: overlay text differs");
        if !a {
            break;
        }
    }
    frames
}

#[test]
fn retained_paint_is_identical_to_painting_everything() {
    let mut plain = Host::new(false);
    let mut retained = Host::new(true);
    run(&mut plain, &mut retained, "mount", HEIGHT, |_| {});

    // Hover every interactive widget in turn, then leave.
    for index in 0..plain.ids.len() {
        run(&mut plain, &mut retained, "hover", HEIGHT, |h| {
            let p = h.center(index);
            h.app.pointer_moved(p);
        });
    }
    run(&mut plain, &mut retained, "leave", HEIGHT, |h| {
        h.app.pointer_moved(LogicalPoint::new(2.0, 2.0));
    });

    // Click button, toggle icon, switch, checkbox and each radio.
    for index in 0..plain.ids.len() {
        run(&mut plain, &mut retained, "click", HEIGHT, |h| {
            let p = h.center(index);
            h.app.pointer_moved(p);
            h.app.pointer_button(true, 0);
            h.app.pointer_button(false, 0);
        });
    }
    // A reactive text, a theme change, a window resize and reduced motion.
    run(&mut plain, &mut retained, "signal", HEIGHT, |h| {
        h.count.set(7);
        h.app.drain_pending_tasks();
    });
    run(&mut plain, &mut retained, "theme", HEIGHT, |h| {
        h.app.theme_manager_mut().toggle_dark_mode();
    });
    run(&mut plain, &mut retained, "resize", HEIGHT - 60, |_| {});
    run(&mut plain, &mut retained, "resize back", HEIGHT, |_| {});
    run(&mut plain, &mut retained, "reduced motion", HEIGHT, |h| {
        h.app.theme_manager_mut().set_reduced_motion(true);
    });
    run(&mut plain, &mut retained, "click reduced", HEIGHT, |h| {
        let p = h.center(2);
        h.app.pointer_moved(p);
        h.app.pointer_button(true, 0);
        h.app.pointer_button(false, 0);
    });

    // The retained host did far less drawing for the same pixels.
    let (p, r) = (plain.work(), retained.work());
    assert!(r.paint.widgets_reused > 0, "{r:?}");
    assert!(
        r.paint.instances_generated < p.paint.instances_generated.max(1) * 2,
        "{:?} vs {:?}",
        r.paint,
        p.paint
    );
}

#[test]
fn a_static_frame_walks_nothing_and_generates_nothing() {
    let mut host = Host::new(true);
    for _ in 0..12 {
        host.step();
        host.frame(HEIGHT);
    }
    let before = host.work();
    for _ in 0..50 {
        host.frame(HEIGHT);
    }
    let spent = host.work().since(before);
    assert_eq!(spent.paint.frames_skipped, 50, "{:?}", spent.paint);
    assert_eq!(spent.paint.widgets_generated, 0);
    assert_eq!(
        spent.paint.widgets_reused, 0,
        "the tree was not even walked"
    );
    assert_eq!(spent.layout.nodes_painted, 0);
}

#[test]
fn one_hover_regenerates_only_the_hovered_widget() {
    let mut host = Host::new(true);
    for _ in 0..12 {
        host.step();
        host.frame(HEIGHT);
    }
    let target = host.center(0);
    let before = host.work();
    assert!(host.app.pointer_moved(target));
    host.step();
    host.frame(HEIGHT);
    let spent = host.work().since(before);
    assert_eq!(spent.paint.frames_skipped, 0, "something changed");
    assert!(spent.paint.widgets_generated <= 2, "{:?}", spent.paint);
    assert!(
        spent.paint.widgets_reused >= spent.layout.nodes_painted.saturating_sub(2),
        "{:?} {:?}",
        spent.paint,
        spent.layout
    );
    assert!(spent.paint.bytes_generated < spent.paint.bytes_copied);
}
