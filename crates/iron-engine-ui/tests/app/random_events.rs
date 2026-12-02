//! Property test: a headless app with a text field, a button and a checkbox
//! survives arbitrary event sequences (keys, accented text, clicks, wheel,
//! resize) without panicking, with finite rects, and keeps its three controls
//! in the accessibility tree.
use crate::support::A11yQuery;
use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibilityTree};
use iron_engine_ui::prelude::*;
use iron_engine_ui::window::web_bridge::SemanticsSwitch;
use proptest::prelude::*;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
enum Event {
    Key { code: u32, ctrl: bool },
    Text(&'static str),
    Click { x: f32, y: f32 },
    Wheel { x: f32, y: f32, dy: f32 },
    Resize { width: u32, height: u32 },
}

fn event_strategy() -> impl Strategy<Value = Event> {
    prop_oneof![
        (
            prop::sample::select(vec![9u32, 13, 8, 46, 65, 66, 69, 72, 75, 79, 83, 84, 90]),
            any::<bool>()
        )
            .prop_map(|(code, ctrl)| Event::Key { code, ctrl }),
        prop::sample::select(vec!["é", "ç", "ã", "ñ", "ü", "a", "Z", "日"]).prop_map(Event::Text),
        (0.0f32..400.0, 0.0f32..600.0).prop_map(|(x, y)| Event::Click { x, y }),
        (0.0f32..400.0, 0.0f32..600.0, -500.0f32..500.0).prop_map(|(x, y, dy)| Event::Wheel {
            x,
            y,
            dy
        }),
        (100u32..800, 100u32..800).prop_map(|(width, height)| Event::Resize { width, height }),
    ]
}

struct Harness {
    app: WinitApp,
    now: Instant,
    size: (u32, u32),
    ids: [WidgetId; 3],
}

impl Harness {
    fn new() -> Self {
        let field = Md3TextField::new("Name");
        let button = Md3Button::new("Save", ButtonVariant::Filled);
        let checkbox = Md3Checkbox::new(CheckState::Unchecked);
        let ids = [field.id(), button.id(), checkbox.id()];
        // The tree is built only while a listener is on (as a screen reader would be).
        let switch = SemanticsSwitch::new();
        switch.set(true);
        let mut column = FlexContainer::col();
        column.add_child(field);
        column.add_child(button);
        column.add_child(checkbox);
        let mut harness = Self {
            app: WinitApp::new("eventos", 400, 600)
                .with_root(column)
                .with_semantics_observer(switch, Box::new(|_: &AccessibilityTree, _: f64| {})),
            now: Instant::now(),
            size: (400, 600),
            ids,
        };
        harness.frame();
        harness
    }

    /// One host frame at the current size, as the event loop would run it.
    fn frame(&mut self) {
        self.now += Duration::from_millis(16);
        let _ = self.app.step_frame_with_now(self.now);
        let (w, h) = self.size;
        let _ = self.app.build_main_scene(w, h);
    }

    fn apply(&mut self, event: &Event) {
        match *event {
            Event::Key { code, ctrl } => {
                let _ = self.app.inject_key(code, ctrl);
            }
            Event::Text(text) => {
                let _ = self.app.inject_text_commit(text.to_string());
            }
            Event::Click { x, y } => {
                let point = LogicalPoint::new(x, y);
                let _ = self.app.pointer_moved(point);
                let _ = self.app.pointer_button(true, 0);
                let _ = self.app.pointer_button(false, 0);
            }
            Event::Wheel { x, y, dy } => {
                let _ = self.app.inject_wheel(LogicalPoint::new(x, y), 0.0, dy);
            }
            Event::Resize { width, height } => {
                self.size = (width, height);
            }
        }
        self.frame();
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn random_event_sequences_keep_the_form_usable(
        events in prop::collection::vec(event_strategy(), 0..60),
    ) {
        let mut harness = Harness::new();
        for event in &events {
            harness.apply(event);
        }

        for id in harness.ids {
            let rect = harness.app.widget_rect(id);
            prop_assert!(rect.is_some(), "control without layout after {events:?}");
            if let Some(r) = rect {
                prop_assert!(
                    r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()
                        && r.width >= 0.0 && r.height >= 0.0,
                    "bad rect {r:?} after {events:?}"
                );
            }
        }

        let tree = harness.app.accessibility_tree.clone();
        prop_assert!(tree.is_some(), "no accessibility tree after {events:?}");
        if let Some(tree) = tree {
            let query = A11yQuery::from_tree(tree);
            prop_assert!(!query.by_role(AccessibilityRole::TextField).is_empty(), "text field lost");
            prop_assert!(!query.by_role(AccessibilityRole::Button).is_empty(), "button lost");
            prop_assert!(!query.by_role(AccessibilityRole::CheckBox).is_empty(), "checkbox lost");
        }
    }
}
