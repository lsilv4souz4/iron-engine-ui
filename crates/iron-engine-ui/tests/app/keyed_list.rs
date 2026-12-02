//! `KeyedList` mounts or drops only the items that entered or left,
//! keeps the others (and their state), applies in one frame and lets a
//! static screen skip the frame. Everything is counted, never timed.
#![allow(clippy::expect_used, clippy::panic)]
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{core::diagnostics::UiDiagnostics, prelude::*};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

fn card(title: &str) -> Box<dyn Widget> {
    let mut card = Md3Card::new(CardVariant::Outlined);
    card.add_child(Md3Text::new(title.to_string()));
    card.add_child(Md3Button::new("Open", ButtonVariant::Tonal));
    Box::new(card)
}

fn list(app: &WinitApp) -> &KeyedList<String, String> {
    let root = app.root_widget().expect("root");
    root.as_any()
        .downcast_ref::<KeyedList<String, String>>()
        .expect("KeyedList at the root")
}

fn ids(app: &WinitApp) -> Vec<WidgetId> {
    list(app).children().iter().map(|c| c.id()).collect()
}

struct Fixture {
    app: WinitApp,
    items: Signal<Vec<String>>,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Fixture {
    fn new(n: usize) -> Self {
        let items = Signal::new((0..n).map(|i| format!("Card {i}")).collect::<Vec<_>>());
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("keyed list", 1280, 800)
            .with_diagnostics(diagnostics.clone())
            .with_root(KeyedList::new(items, |t: &String| t.clone(), |t| card(t)));
        let mut fixture = Self {
            app,
            items,
            diagnostics,
            now: Instant::now(),
        };
        fixture.settle();
        fixture
    }

    /// Frames until nothing animates; returns how many.
    fn settle(&mut self) -> usize {
        let mut frames = 0;
        for _ in 0..600 {
            self.now += Duration::from_millis(16);
            frames += 1;
            let animating = self.app.step_frame_with_now(self.now).1;
            assert!(self.app.build_main_scene(1280, 800));
            if !animating {
                break;
            }
        }
        frames
    }

    fn frame(&mut self) {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now);
        assert!(self.app.build_main_scene(1280, 800));
    }
}

#[test]
fn adding_one_item_builds_only_that_item_in_one_frame() {
    let mut f = Fixture::new(200);
    assert_eq!(list(&f.app).builds(), 200);
    let before_ids = ids(&f.app);

    f.items.update(|v| v.push("New card".into()));
    f.app.drain_pending_tasks();
    f.frame();
    assert_eq!(list(&f.app).len(), 201, "applied in the first frame");
    assert_eq!(list(&f.app).builds(), 201, "only the new item was built");
    assert_eq!(
        &ids(&f.app)[..200],
        &before_ids[..],
        "the other widgets are the same"
    );
    f.settle();

    // Static screen: the mounted list keeps skipping the frame.
    let idle = f.diagnostics.frame_counters();
    for _ in 0..60 {
        f.frame();
    }
    let idle = f.diagnostics.frame_counters().since(idle).work;
    assert_eq!(idle.layout_calls, 0, "{idle:?}");
    assert_eq!(
        idle.layout.frames_reused, 60,
        "every frame reused the layout"
    );
    assert_eq!(
        idle.paint.frames_skipped, 60,
        "every frame skipped the paint traversal"
    );
    assert_eq!(idle.widget_ticks, 0);
}

#[test]
fn removing_and_reordering_keep_the_other_widgets() {
    let mut f = Fixture::new(5);
    let before = ids(&f.app);

    // Remove "Card 2".
    f.items.update(|v| {
        v.remove(2);
    });
    f.app.drain_pending_tasks();
    f.frame();
    let after = ids(&f.app);
    assert_eq!(after, vec![before[0], before[1], before[3], before[4]]);
    assert_eq!(list(&f.app).builds(), 5, "nothing rebuilt on removal");

    // Reverse: the same widgets, moved.
    f.items.update(|v| v.reverse());
    f.app.drain_pending_tasks();
    f.frame();
    assert_eq!(
        ids(&f.app),
        vec![before[4], before[3], before[1], before[0]]
    );
    assert_eq!(list(&f.app).builds(), 5, "nothing rebuilt on reorder");
    assert_eq!(
        list(&f.app).keys(),
        ["Card 4", "Card 3", "Card 1", "Card 0"].map(String::from)
    );
}

#[test]
fn a_kept_widget_keeps_its_state() {
    let items = Signal::new(vec![1_u32, 2, 3]);
    let mut list = KeyedList::new(
        items,
        |n: &u32| *n,
        |_| Box::new(Md3TextField::new("Name")) as Box<dyn Widget>,
    );
    if let Some(field) = list.children_mut()[1]
        .as_any_mut()
        .downcast_mut::<Md3TextField>()
    {
        field.paste_text("digitado");
    }
    list.set_items(vec![0, 2, 3]);
    let field = list.children()[1]
        .as_any()
        .downcast_ref::<Md3TextField>()
        .expect("text field");
    assert_eq!(
        field.edit_state().text(),
        "digitado",
        "item 2 kept its typed text"
    );
    assert_eq!(list.builds(), 4);
}

#[test]
fn a_changed_item_with_the_same_key_rebuilds_or_updates_only_itself() {
    #[derive(Clone, PartialEq, Default)]
    struct Clip {
        id: u32,
        name: String,
    }
    let clip = |id, name: &str| Clip {
        id,
        name: name.into(),
    };
    let build = |c: &Clip| Box::new(Md3Text::new(c.name.clone())) as Box<dyn Widget>;

    let mut rebuilt = KeyedList::new(vec![clip(1, "a"), clip(2, "b")], |c: &Clip| c.id, build);
    let id0 = rebuilt.children()[0].id();
    rebuilt.set_items(vec![clip(1, "a"), clip(2, "B")]);
    assert_eq!(rebuilt.builds(), 3, "only the changed item rebuilt");
    assert_eq!(rebuilt.children()[0].id(), id0);

    let updates = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = updates.clone();
    let mut updated = KeyedList::new(vec![clip(1, "a"), clip(2, "b")], |c: &Clip| c.id, build)
        .with_update(move |_, _| seen.set(seen.get() + 1));
    let id1 = updated.children()[1].id();
    updated.set_items(vec![clip(1, "a"), clip(2, "B")]);
    assert_eq!(updated.builds(), 2, "nothing rebuilt");
    assert_eq!(updates.get(), 1);
    assert_eq!(updated.children()[1].id(), id1);
}
