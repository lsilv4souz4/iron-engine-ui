//! A clean subtree is copied whole from the previous frame, without
//! walking it. The guarantee is that of retained painting: a host with the cache and
//! one without it produce, frame after frame, exactly the same commands, hit
//! test and rectangles, here also across a list that grows and shrinks, a
//! reactive title inside a card and a grid scrolled sideways (which moves its
//! cells without marking them).
#![allow(clippy::indexing_slicing, clippy::expect_used)]
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{
    core::diagnostics::UiDiagnostics,
    prelude::*,
    widgets::{CellValue, Column, ColumnWidth, Md3DataGrid, RowProvider},
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: u32 = 800;
const H: u32 = 600;

struct Rows;
impl RowProvider for Rows {
    fn len(&self) -> usize {
        200
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        CellValue::Text(format!("{row}.{column}"))
    }
}

/// Data shared by both hosts; each host builds its own widgets from it.
#[derive(Clone, Copy)]
struct Data {
    clock: Signal<u32>,
    cards: Signal<Vec<u32>>,
    title: Signal<String>,
}

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
    /// Button of each card, in build order, to compare where they are.
    buttons: Rc<RefCell<Vec<(u32, WidgetId)>>>,
}

impl Host {
    fn new(data: Data, retained: bool, with_grid: bool) -> Self {
        let buttons = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&buttons);
        let title = data.title;
        let mut root = FlexContainer::col();
        root.add_child(Md3Text::new(Prop::derived(move || {
            format!("Time {}", data.clock.get())
        })));
        root.add_child(KeyedList::new(
            data.cards,
            |n: &u32| *n,
            move |n| {
                let n = *n;
                let mut card = Md3Card::new(CardVariant::Outlined);
                card.add_child(Md3Text::new(Prop::derived(move || {
                    if n == 3 {
                        title.get()
                    } else {
                        format!("Card {n}")
                    }
                })));
                let button = Md3Button::new("Open", ButtonVariant::Tonal);
                seen.borrow_mut().push((n, button.id));
                card.add_child(button);
                Box::new(card) as Box<dyn Widget>
            },
        ));
        let columns = (0..20)
            .map(|i| {
                Column::new(format!("c{i}"), format!("Column {i}"))
                    .with_width(ColumnWidth::Fixed(120.0))
            })
            .collect();
        if with_grid {
            root.add_child(
                Md3DataGrid::new(columns, Rows)
                    .with_label("Grid")
                    .with_height(200.0),
            );
        }
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("subtree paint", W, H)
            .with_diagnostics(diagnostics.clone())
            .with_retained_paint(retained)
            .with_root(root);
        Self {
            app,
            diagnostics,
            now: Instant::now(),
            buttons,
        }
    }

    fn grid(&mut self) -> &mut Md3DataGrid {
        let root = self.app.root_widget_mut().expect("root");
        root.children_mut()[2]
            .as_any_mut()
            .downcast_mut::<Md3DataGrid>()
            .expect("grid")
    }

    /// Rectangle of the button of each card still mounted, by card number.
    fn button_rects(&self) -> Vec<(u32, Option<LayoutRect>)> {
        let mut rects: Vec<_> = self
            .buttons
            .borrow()
            .iter()
            .map(|&(n, id)| (n, self.app.widget_rect(id)))
            .filter(|(_, r)| r.is_some())
            .collect();
        rects.sort_by_key(|(n, _)| *n);
        rects
    }

    fn hits(&self) -> Vec<bool> {
        (0..40)
            .flat_map(|y| (0..20).map(move |x| (x, y)))
            .map(|(x, y)| {
                let p = LogicalPoint::new(x as f32 * 40.0 + 7.0, y as f32 * 15.0 + 3.0);
                self.app.hit_test_at(p).is_some()
            })
            .collect()
    }
}

/// Applies `action` to both hosts, then frames both until they settle and
/// asserts every frame is identical.
fn run(plain: &mut Host, cached: &mut Host, label: &str, action: impl Fn(&mut Host)) {
    action(plain);
    action(cached);
    for frame in 0..60 {
        plain.now += Duration::from_millis(16);
        cached.now += Duration::from_millis(16);
        let a = plain.app.step_frame_with_now(plain.now).1;
        let b = cached.app.step_frame_with_now(cached.now).1;
        assert_eq!(a, b, "{label}: animation state differs");
        assert!(plain.app.build_main_scene(W, H));
        assert!(cached.app.build_main_scene(W, H));
        let (p, c) = (plain.app.frame_commands(), cached.app.frame_commands());
        assert_eq!(p.0, c.0, "{label}: instances differ at frame {frame}");
        assert_eq!(p.1, c.1, "{label}: text differs at frame {frame}");
        assert_eq!(p.2, c.2, "{label}: overlay instances differ");
        assert_eq!(p.3, c.3, "{label}: overlay text differs");
        assert_eq!(
            plain.button_rects(),
            cached.button_rects(),
            "{label}: rects"
        );
        assert_eq!(plain.hits(), cached.hits(), "{label}: hit test");
        if !a {
            break;
        }
    }
}

#[test]
fn copied_subtrees_paint_exactly_what_walking_them_paints() {
    let data = Data {
        clock: Signal::new(0),
        cards: Signal::new((0..40).collect()),
        title: Signal::new("Card 3".into()),
    };
    let mut plain = Host::new(data, false, true);
    let mut cached = Host::new(data, true, true);
    run(&mut plain, &mut cached, "mount", |_| {});

    let before = cached.diagnostics.frame_counters();
    run(&mut plain, &mut cached, "clock", |h| {
        data.clock.set(1);
        h.app.drain_pending_tasks();
    });
    let spent = cached.diagnostics.frame_counters().since(before).work.paint;
    assert!(
        spent.subtrees_reused > 0,
        "the clean cards were copied whole: {spent:?}"
    );

    // `data` is shared: each write happens once, both hosts drain it.
    data.title.set("New title".into());
    run(&mut plain, &mut cached, "title in a card", |h| {
        h.app.drain_pending_tasks();
    });
    data.cards.update(|v| v.push(99));
    run(&mut plain, &mut cached, "card added", |h| {
        h.app.drain_pending_tasks();
    });
    data.cards.update(|v| {
        v.remove(5);
    });
    run(&mut plain, &mut cached, "card removed", |h| {
        h.app.drain_pending_tasks();
    });
    data.cards.update(|v| v.reverse());
    run(&mut plain, &mut cached, "cards reversed", |h| {
        h.app.drain_pending_tasks();
    });
    // The grid moves its cells sideways without marking them.
    for x in [130.0, 400.0, 0.0] {
        run(&mut plain, &mut cached, "grid scrolled", |h| {
            h.grid().set_scroll_x(x);
        });
    }
    let p = plain
        .button_rects()
        .first()
        .and_then(|(_, r)| *r)
        .expect("a card");
    run(&mut plain, &mut cached, "hover a card button", |h| {
        h.app
            .pointer_moved(LogicalPoint::new(p.x + p.width / 2.0, p.y + p.height / 2.0));
    });
    run(&mut plain, &mut cached, "click it", |h| {
        h.app.pointer_button(true, 0);
        h.app.pointer_button(false, 0);
    });
    run(&mut plain, &mut cached, "theme", |h| {
        h.app.theme_manager_mut().toggle_dark_mode();
    });
}

/// Review: the host drops its hit boxes when the window suspends, hides or is
/// occluded; a later walk must not copy a clean card from that empty list (its
/// button would stop answering clicks). Headless, resume already repaints
/// every widget, so this guards the end result; `reusable_subtree` also
/// refuses a range the previous lists no longer hold.
#[test]
fn a_suspended_window_keeps_the_hit_boxes_of_copied_subtrees() {
    let data = Data {
        clock: Signal::new(0),
        cards: Signal::new((0..10).collect()),
        title: Signal::new("Card 3".into()),
    };
    let mut plain = Host::new(data, false, false);
    let mut cached = Host::new(data, true, false);
    run(&mut plain, &mut cached, "mount", |_| {});
    run(&mut plain, &mut cached, "suspend and resume", |h| {
        h.app.suspend_native_windows();
        h.app.resume_native_windows();
    });
    let before = cached.diagnostics.frame_counters();
    data.clock.set(1);
    run(&mut plain, &mut cached, "clock after resume", |h| {
        h.app.drain_pending_tasks();
    });
    let spent = cached.diagnostics.frame_counters().since(before).work.paint;
    assert!(
        spent.subtrees_reused > 0,
        "the clean cards were copied: {spent:?}"
    );
    // Widget ids differ between the hosts: each asks whether its own button
    // answers at the button's center.
    let button_hit = |h: &Host| -> Vec<bool> {
        h.buttons
            .borrow()
            .iter()
            .map(|&(_, id)| {
                h.app.widget_rect(id).is_some_and(|r| {
                    let center = LogicalPoint::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
                    h.app.hit_test_at(center) == Some(id)
                })
            })
            .collect()
    };
    let expected = button_hit(&plain);
    assert!(expected.iter().any(|b| *b), "some button is on screen");
    assert_eq!(button_hit(&cached), expected, "the buttons answer clicks");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs fresh thread-local state; wasm32 runs every test on one thread (passes alone)"
)]
fn a_change_in_one_card_walks_only_that_card() {
    let data = Data {
        clock: Signal::new(0),
        cards: Signal::new((0..200).collect()),
        title: Signal::new("Card 3".into()),
    };
    // Without the grid: it paints in layer order, which keeps no retained paint.
    let mut host = Host::new(data, true, false);
    // The first frames apply the motion policy to the new widgets (a tick each).
    for _ in 0..5 {
        host.now += Duration::from_millis(16);
        host.app.step_frame_with_now(host.now);
        assert!(host.app.build_main_scene(W, H));
    }
    let before = host.diagnostics.frame_counters();
    data.title.set("New title".into());
    host.app.drain_pending_tasks();
    host.now += Duration::from_millis(16);
    host.app.step_frame_with_now(host.now);
    assert!(host.app.build_main_scene(W, H));
    let paint = host.diagnostics.frame_counters().since(before).work.paint;
    assert!(paint.subtrees_reused >= 199, "{paint:?}");
    assert!(
        paint.widgets_rendered < 30,
        "only the changed card and the frame around it: {paint:?}"
    );
}

/// One frame after `change`, with the paint counters it spent.
fn frame_after(
    host: &mut Host,
    change: impl FnOnce(),
) -> iron_engine_core::core::paint_cache::PaintStats {
    let before = host.diagnostics.frame_counters();
    change();
    host.app.drain_pending_tasks();
    host.now += Duration::from_millis(16);
    host.app.step_frame_with_now(host.now);
    assert!(host.app.build_main_scene(W, H));
    host.diagnostics.frame_counters().since(before).work.paint
}

/// The widgets inside a copied subtree keep their own entries: after frames
/// in which the whole card was copied, a change to its title paints the title
/// again and copies the button next to it.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs fresh thread-local state; wasm32 runs every test on one thread (passes alone)"
)]
fn a_change_after_copied_frames_repaints_only_the_changed_widget() {
    let data = Data {
        clock: Signal::new(0),
        cards: Signal::new((0..200).collect()),
        title: Signal::new("Card 3".into()),
    };
    let mut host = Host::new(data, true, false);
    for _ in 0..5 {
        frame_after(&mut host, || {});
    }
    // The clock changes for a few frames: the list of cards is copied whole,
    // without walking the cards inside.
    for n in 1..4 {
        let paint = frame_after(&mut host, || data.clock.set(n));
        assert!(
            paint.subtrees_reused >= 1 && paint.widgets_rendered <= 2,
            "{paint:?}"
        );
    }
    let paint = frame_after(&mut host, || data.title.set("New title".into()));
    assert!(
        paint.widgets_generated <= 4,
        "the title and the containers around it, not the button: {paint:?}"
    );
}

/// A reactive value applied on its own is a discrete change.
/// The host draws the frame of that tick and asks for no settle frame, so the
/// change costs one drawn frame (the next visit only ticks).
#[test]
fn a_discrete_change_asks_for_no_settle_frame() {
    let data = Data {
        clock: Signal::new(0),
        cards: Signal::new((0..20).collect()),
        title: Signal::new("Card 3".into()),
    };
    let mut host = Host::new(data, true, false);
    for _ in 0..5 {
        host.now += Duration::from_millis(16);
        host.app.step_frame_with_now(host.now);
        assert!(host.app.build_main_scene(W, H));
    }
    data.clock.set(5);
    host.app.drain_pending_tasks();
    host.now += Duration::from_millis(16);
    host.app.step_frame_with_now(host.now);
    assert!(!host.app.settle_frame_requested());
    host.now += Duration::from_millis(16);
    let animating = host.app.step_frame_with_now(host.now).1;
    assert!(!animating, "nothing animates after the change");
    assert!(!host.app.settle_frame_requested(), "no second drawn frame");
}
