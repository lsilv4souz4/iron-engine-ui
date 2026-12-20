//! `Md3NumberMotion`: which digits roll, which way, and the end.
#![allow(clippy::expect_used, clippy::indexing_slicing)]
use iron_engine_ui::core::widget::{tick_child, TextDrawCommand};
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

const BOX: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 200.0,
    height: 24.0,
};

struct Counter {
    value: Signal<i32>,
    view: Md3NumberMotion<Md3Text>,
    theme: ThemeManager,
}

impl Counter {
    fn new(value: i32) -> Self {
        Self::themed(value, ThemeManager::default())
    }

    fn themed(value: i32, theme: ThemeManager) -> Self {
        let value = Signal::new(value);
        let text = Md3Text::new(Prop::derived(move || format!("{} pts", value.get())));
        let mut counter = Self {
            value,
            view: Md3NumberMotion::new(text, move || value.get()),
            theme,
        };
        counter.frame();
        counter
    }

    /// A frame of the host: tick, layout, paint.
    fn frame(&mut self) -> Vec<TextDrawCommand> {
        tick_child(&mut self.view, 0.016);
        let mut ctx = CssContext::new(400.0, 300.0);
        ctx.motion = self.theme.motion();
        self.view.layout(&mut LayoutEngine::new(), &ctx);
        let mut out = Vec::new();
        self.view.render_text(BOX, BOX, &self.theme, &mut out);
        out
    }

    /// The height of a digit that is leaving or arriving, in view.
    fn shift(&mut self, digit: &str, baseline: f32) -> Option<f32> {
        (0..4).find_map(|_| {
            self.frame()
                .iter()
                .find(|c| c.text.as_str() == digit && c.baseline_y != baseline)
                .map(|c| c.baseline_y - baseline)
        })
    }
}

#[test]
fn only_the_digits_that_changed_roll() {
    let mut counter = Counter::new(199);
    let still = counter.frame();
    assert_eq!(still.len(), 1);
    counter.value.set(200);
    counter.frame();
    assert_eq!(counter.view.rolling(), 3, "199 to 200");
    for _ in 0..200 {
        counter.frame();
    }
    assert_eq!(counter.view.rolling(), 0);
    counter.value.set(201);
    let moving = counter.frame();
    assert_eq!(counter.view.rolling(), 1, "200 to 201");
    assert!(
        moving.iter().any(|c| c.text.as_str() == "20"),
        "the others stay: {:?}",
        moving.iter().map(|c| c.text.as_str()).collect::<Vec<_>>()
    );
    for _ in 0..200 {
        counter.frame();
    }
    let rest = counter.frame();
    assert_eq!((rest.len(), rest[0].text.as_str()), (1, "201 pts"));
    assert!(counter.view.tick_idle(), "and costs nothing at rest");
}

#[test]
fn it_rolls_up_when_it_grows_and_down_when_it_shrinks() {
    let mut counter = Counter::new(4);
    let baseline = counter.frame()[0].baseline_y;
    counter.value.set(5);
    let arriving = counter.shift("5", baseline).expect("five comes in");
    assert!(arriving > 0.0, "from below: {arriving}");
    for _ in 0..200 {
        counter.frame();
    }
    counter.value.set(4);
    let arriving = counter.shift("4", baseline).expect("four comes back");
    assert!(arriving < 0.0, "from above: {arriving}");
}

#[test]
fn a_change_on_the_way_goes_on_from_there() {
    let mut counter = Counter::new(1);
    counter.value.set(2);
    let digits = |frame: &[TextDrawCommand]| -> Vec<(String, f32)> {
        frame
            .iter()
            .filter(|c| c.text.len() == 1)
            .map(|c| (c.text.to_string(), c.baseline_y))
            .collect()
    };
    for _ in 0..5 {
        counter.frame();
    }
    let before = digits(&counter.frame());
    counter.value.set(3);
    let after = digits(&counter.frame());
    let height = |list: &[(String, f32)], digit: &str| {
        list.iter().find(|(d, _)| d == digit).map(|(_, y)| *y)
    };
    let (a, b) = (height(&before, "2"), height(&after, "2"));
    let step = a
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .expect("two is in view");
    assert!(step < 8.0, "no jump: {step}");
    for _ in 0..200 {
        counter.frame();
    }
    assert_eq!(counter.frame()[0].text.as_str(), "3 pts");
}

#[test]
fn the_reader_gets_the_final_value_and_reduced_motion_the_number() {
    let mut counter = Counter::new(199);
    counter.value.set(200);
    counter.frame();
    let node = counter.view.accessibility_node(BOX).expect("a text");
    assert_eq!(node.label.as_deref(), Some("200 pts"));

    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(true);
    let mut counter = Counter::themed(199, theme);
    counter.value.set(200);
    let frame = counter.frame();
    assert_eq!((frame.len(), counter.view.rolling()), (1, 0));
}
