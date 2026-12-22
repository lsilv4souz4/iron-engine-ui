//! Shared by the field-status and loading tests of every component crate
//! (included with `#[path]`): the contract every component with an error, a
//! required flag or a loading state keeps, whatever it is.

#![allow(dead_code)]

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;

use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::graph::{Owner, Signal};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    render_widget_tree, tick_child, RenderOutput, Widget, WidgetId,
};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::FRAME_SIZE;

/// One frame of a component: what it painted and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Painted {
    /// Main pass, then the overlay pass.
    pub prims: Vec<GpuPrimitiveInstance>,
    /// Every text drawn: `(text, color, x, baseline)`.
    pub texts: Vec<(String, [f32; 4], f32, f32)>,
    /// The layout box of the component.
    pub rect: LayoutRect,
}

impl Painted {
    /// Whether any shape (fill or border) or text is drawn in `color`.
    pub fn uses(&self, color: [f32; 4]) -> bool {
        self.prims
            .iter()
            .any(|p| p.bg_color == color || (p.border_color == color && p.notch_data[2] > 0.0))
            || self.prims.iter().any(|p| p.border_color == color)
            || self.texts.iter().any(|t| t.1 == color)
    }

    /// The color a text is drawn in, when it is drawn.
    pub fn text_color(&self, text: &str) -> Option<[f32; 4]> {
        self.texts.iter().find(|t| t.0 == text).map(|t| t.1)
    }

    /// Whether some text contains `part`.
    pub fn shows(&self, part: &str) -> bool {
        self.texts.iter().any(|t| t.0.contains(part))
    }
}

/// A component in a frame, driven the way the tree drives it.
pub struct Stage {
    pub root: Box<dyn Widget>,
    pub theme: ThemeManager,
    id: WidgetId,
    /// The box of the last frame.
    pub rect: LayoutRect,
}

impl Stage {
    pub fn new(root: Box<dyn Widget>) -> Self {
        Self::with_theme(root, ThemeManager::default())
    }

    pub fn with_theme(root: Box<dyn Widget>, theme: ThemeManager) -> Self {
        let id = root.id();
        let mut stage = Self {
            root,
            theme,
            id,
            rect: LayoutRect::default(),
        };
        stage.settle();
        let _ = stage.paint();
        stage
    }

    /// One frame of the scheduler; whether the component asks for another.
    pub fn step(&mut self) -> bool {
        tick_child(self.root.as_mut(), 0.016)
    }

    /// Frames until the component rests.
    pub fn settle(&mut self) {
        for _ in 0..600 {
            if !self.step() {
                break;
            }
        }
    }

    /// Lays out and paints one frame.
    pub fn paint(&mut self) -> Painted {
        let (width, height) = FRAME_SIZE;
        let mut engine = LayoutEngine::new();
        let (mut main, mut text, mut overlay, mut overlay_text) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
        render_widget_tree(
            &mut self.root,
            &mut engine,
            &CssContext::new(width, height),
            &self.theme,
            width,
            height,
            &mut RenderOutput::new(
                &mut main,
                &mut text,
                &mut overlay,
                &mut overlay_text,
                &mut hits,
                &mut boxes,
            ),
        );
        self.rect = *boxes.get(&self.id).expect("the component has a box");
        main.extend(overlay);
        text.extend(overlay_text);
        Painted {
            prims: main,
            texts: text
                .iter()
                .map(|t| (t.text.as_str().to_owned(), t.color, t.x, t.baseline_y))
                .collect(),
            rect: self.rect,
        }
    }

    /// Settles, then paints.
    pub fn frame(&mut self) -> Painted {
        self.settle();
        self.paint()
    }

    pub fn node(&self) -> AccessibleNode {
        self.root
            .accessibility_node(self.rect)
            .expect("the component has an accessibility node")
    }

    pub fn send(&mut self, event: DomEvent) {
        let id = self.id;
        self.root.dispatch_event_to_target(id, &event, self.rect);
    }

    pub fn kind(&mut self, kind: DomEventKind) {
        self.send(DomEvent::new(kind));
    }

    /// A whole key press: down, then up.
    pub fn press_key(&mut self, key_code: u32) {
        self.kind(DomEventKind::KeyDown {
            key_code,
            shift: false,
            ctrl: false,
            alt: false,
        });
        self.kind(DomEventKind::KeyUp { key_code });
    }

    /// A whole tap at a fraction of the box: press, release and the click.
    pub fn tap_at(&mut self, fx: f32, fy: f32) {
        let (x, y) = (
            self.rect.x + self.rect.width * fx,
            self.rect.y + self.rect.height * fy,
        );
        self.send(DomEvent::pointer_move(x, y));
        self.send(DomEvent::pointer_down(x, y, 0));
        self.send(DomEvent::pointer_up(x, y, 0));
        self.send(DomEvent::click(x, y));
    }
}

/// The linear color of the theme's error role.
pub fn error_color(theme: &ThemeManager) -> [f32; 4] {
    theme.scheme().error.to_linear_f32_rgba()
}

/// Builds a component with its error and required flag bound.
pub type MakeBound = Box<dyn Fn(Signal<Option<String>>, Signal<bool>) -> Box<dyn Widget>>;
/// Builds an action control with `loading` bound, counting activations.
pub type MakeLoading = Box<dyn Fn(Prop<bool>, Rc<Cell<u32>>) -> Box<dyn Widget>>;

/// What the status contract needs from one component.
pub struct StatusSubject {
    pub name: &'static str,
    /// A fresh component with no status.
    pub make: Box<dyn Fn() -> Box<dyn Widget>>,
    /// The same component with its error and required flag bound.
    pub bound: MakeBound,
    pub set_error: fn(&mut dyn Widget, Option<String>),
    pub set_required: fn(&mut dyn Widget, bool),
    pub read: fn(&dyn Widget) -> (Option<String>, bool, bool),
    /// The component paints the error role while invalid.
    pub error_color: bool,
    /// The component draws the error message on a line of its own.
    pub message: bool,
    /// The component draws the required marker after its label.
    pub marker: bool,
}

/// A [`StatusSubject`] of `$ty`: `$make` builds it with no status.
#[macro_export]
macro_rules! status_subject {
    ($name:expr, $ty:ty, $make:expr, color $color:expr, message $message:expr, marker $marker:expr) => {
        $crate::support::status_contract::StatusSubject {
            name: $name,
            make: Box::new(|| Box::new($make)),
            bound: Box::new(|error, required| {
                Box::new($make.with_error(error).with_required(required))
            }),
            set_error: |w, e| {
                w.as_any_mut()
                    .downcast_mut::<$ty>()
                    .expect("type")
                    .set_error(e)
            },
            set_required: |w, r| {
                w.as_any_mut()
                    .downcast_mut::<$ty>()
                    .expect("type")
                    .set_required(r)
            },
            read: |w| {
                let w = w.as_any().downcast_ref::<$ty>().expect("type");
                (
                    w.error().map(str::to_owned),
                    w.is_invalid(),
                    w.is_required(),
                )
            },
            error_color: $color,
            message: $message,
            marker: $marker,
        }
    };
}

const MESSAGE: &str = "Broken value 7Q";

/// What every component with a field status keeps.
pub fn keeps_the_status_contract(subject: &StatusSubject) {
    let name = subject.name;
    let mut stage = Stage::new((subject.make)());
    let rest = stage.frame();
    let idle = stage.root.tick_idle();
    let error = error_color(&stage.theme);
    assert!(!rest.prims.is_empty(), "{name}: paints something");
    let node = stage.node();
    assert!(!node.is_invalid, "{name}: valid at rest");
    assert!(!node.required, "{name}: optional at rest");
    assert_eq!(
        (subject.read)(stage.root.as_ref()),
        (None, false, false),
        "{name}: no status at rest"
    );
    if subject.error_color {
        assert!(!rest.uses(error), "{name}: no error color at rest");
    }

    // An error: the same answer from the getters, the node and the paint.
    (subject.set_error)(stage.root.as_mut(), Some(MESSAGE.to_owned()));
    let invalid = stage.frame();
    assert_eq!(
        (subject.read)(stage.root.as_ref()),
        (Some(MESSAGE.to_owned()), true, false),
        "{name}: error set"
    );
    let node = stage.node();
    assert!(node.is_invalid, "{name}: invalid node");
    assert_eq!(
        node.description.as_deref(),
        Some(MESSAGE),
        "{name}: the error is the description"
    );
    if subject.error_color {
        assert!(invalid.uses(error), "{name}: paints the error color");
    }
    if subject.message {
        assert_eq!(
            invalid.text_color(MESSAGE),
            Some(error),
            "{name}: draws the message in the error color"
        );
    } else {
        assert!(
            !invalid.shows(MESSAGE),
            "{name}: has no line for the message"
        );
    }
    assert_ne!(
        subject.error_color || subject.message,
        invalid == rest,
        "{name}: the paint follows the error"
    );

    // Cleared: the same pixels as before.
    (subject.set_error)(stage.root.as_mut(), None);
    let cleared = stage.frame();
    assert_eq!(cleared, rest, "{name}: cleared error paints as before");
    assert!(!stage.node().is_invalid, "{name}: valid again");

    // Required.
    (subject.set_required)(stage.root.as_mut(), true);
    let required = stage.frame();
    assert!(stage.node().required, "{name}: required node");
    assert_eq!(
        (subject.read)(stage.root.as_ref()),
        (None, false, true),
        "{name}: required set"
    );
    if subject.marker {
        assert!(required.shows("*"), "{name}: marker after the label");
    }
    (subject.set_required)(stage.root.as_mut(), false);
    assert_eq!(
        stage.frame(),
        rest,
        "{name}: optional again paints as before"
    );
    assert_eq!(
        stage.root.tick_idle(),
        idle,
        "{name}: rests as it did with no status"
    );

    // Reactive sources drive both.
    let owner = Owner::new();
    let source = Signal::new_in(&owner, None::<String>);
    let flag = Signal::new_in(&owner, false);
    let mut stage = Stage::new((subject.bound)(source, flag));
    let rest = stage.frame();
    assert!(!stage.node().is_invalid, "{name}: bound, valid at rest");
    source.set(Some(MESSAGE.to_owned()));
    flag.set(true);
    let live = stage.frame();
    let node = stage.node();
    assert!(node.is_invalid, "{name}: the signal sets the error");
    assert!(node.required, "{name}: the signal sets required");
    if subject.message {
        assert!(live.shows(MESSAGE), "{name}: the signal's message is drawn");
    }
    source.set(None);
    flag.set(false);
    assert_eq!(
        stage.frame(),
        rest,
        "{name}: the signals clear both, same pixels"
    );
    assert_eq!(
        (subject.read)(stage.root.as_ref()),
        (None, false, false),
        "{name}: bound, cleared"
    );
}

/// What the loading contract needs from one action control.
pub struct LoadingSubject {
    pub name: &'static str,
    /// The control with `loading` bound, counting activations in the cell.
    pub make: MakeLoading,
    pub set_loading: fn(&mut dyn Widget, bool),
    pub is_loading: fn(&dyn Widget) -> bool,
    /// Where a tap activates, as a fraction of the box.
    pub at: (f32, f32),
    /// The part that loads when it is a virtual node of the control (its
    /// index); `None` when the control's own node loads.
    pub part: Option<usize>,
}

impl LoadingSubject {
    /// The control's main part is its virtual node `index`.
    pub fn with_part(mut self, index: usize) -> Self {
        self.part = Some(index);
        self
    }

    fn node(&self, stage: &Stage) -> AccessibleNode {
        match self.part {
            Some(index) => stage
                .root
                .virtual_accessibility_nodes(stage.rect)
                .into_iter()
                .nth(index)
                .expect("the part has a node"),
            None => stage.node(),
        }
    }
}

/// A [`LoadingSubject`] of `$ty`: `$make` is a closure from the activation
/// callback to the control without `with_loading`.
#[macro_export]
macro_rules! loading_subject {
    ($name:expr, $ty:ty, $make:expr, at $at:expr) => {
        $crate::support::status_contract::LoadingSubject {
            name: $name,
            make: Box::new(|loading, count| {
                let make = $make;
                Box::new(make(count).with_loading(loading))
            }),
            set_loading: |w, on| {
                w.as_any_mut()
                    .downcast_mut::<$ty>()
                    .expect("type")
                    .set_loading(on)
            },
            is_loading: |w| w.as_any().downcast_ref::<$ty>().expect("type").is_loading(),
            at: $at,
            part: None,
        }
    };
}

/// The widest an action control may grow while loading: one icon slot.
pub const ICON_SLOT: f32 = 26.0;

fn activate_every_way(stage: &mut Stage, at: (f32, f32)) {
    stage.tap_at(at.0, at.1);
    stage.kind(DomEventKind::Focus);
    stage.press_key(vk::Enter);
    stage.press_key(vk::Space);
}

/// What every action control with a loading state keeps.
pub fn keeps_the_loading_contract(subject: &LoadingSubject) {
    let name = subject.name;
    let count = Rc::new(Cell::new(0));

    // Never loading: the control this one must equal when it is not.
    let mut plain = Stage::new((subject.make)(Prop::from(false), count.clone()));
    let rest = plain.frame();
    assert!(!plain.step(), "{name}: asks for no frame at rest");
    assert!(!subject.node(&plain).busy, "{name}: not busy at rest");
    activate_every_way(&mut plain, subject.at);
    let ways = count.get();
    assert!(ways >= 2, "{name}: pointer and keyboard activate ({ways})");
    count.set(0);

    // Loading from a signal.
    let owner = Owner::new();
    let loading = Signal::new_in(&owner, false);
    let mut stage = Stage::new((subject.make)(Prop::from(loading), count.clone()));
    assert_eq!(stage.frame(), rest, "{name}: bound and off paints the same");
    loading.set(true);
    assert!(stage.step(), "{name}: loading asks for frames");
    let busy = stage.paint();
    assert!((subject.is_loading)(stage.root.as_ref()), "{name}: loading");
    let node = subject.node(&stage);
    assert!(node.busy, "{name}: busy node");
    assert_eq!(
        node.value.as_deref(),
        Some("Loading"),
        "{name}: localized value"
    );
    assert!(!node.is_disabled, "{name}: loading is not disabled");
    assert!(node.is_focusable, "{name}: stays focusable");
    assert_ne!(busy.prims, rest.prims, "{name}: the spinner is painted");
    assert!(
        busy.prims.len() > rest.prims.len(),
        "{name}: the spinner adds primitives"
    );
    let grown = busy.rect.width - rest.rect.width;
    assert!(
        (0.0..=ICON_SLOT + 0.01).contains(&grown),
        "{name}: grows by at most the icon slot ({grown})"
    );
    assert_eq!(busy.rect.height, rest.rect.height, "{name}: same height");
    for _ in 0..90 {
        assert!(stage.step(), "{name}: keeps spinning");
    }
    assert_ne!(stage.paint().prims, busy.prims, "{name}: the spinner moves");

    // Activation is blocked, by pointer and by keyboard.
    activate_every_way(&mut stage, subject.at);
    assert_eq!(count.get(), 0, "{name}: no activation while loading");

    // Released: frames stop, the pixels come back, activation works.
    stage.kind(DomEventKind::Blur);
    stage.send(DomEvent::pointer_move(-50.0, -50.0));
    stage.kind(DomEventKind::PointerLeave);
    loading.set(false);
    let after = stage.frame();
    assert!(!stage.step(), "{name}: no frames once loaded");
    assert!(!subject.node(&stage).busy, "{name}: not busy once loaded");
    plain.kind(DomEventKind::Blur);
    plain.send(DomEvent::pointer_move(-50.0, -50.0));
    plain.kind(DomEventKind::PointerLeave);
    count.set(0);
    activate_every_way(&mut stage, subject.at);
    assert_eq!(count.get(), ways, "{name}: activates again");
    let _ = after;

    // The setter does the same as the source.
    let mut stage = Stage::new((subject.make)(Prop::from(false), count.clone()));
    (subject.set_loading)(stage.root.as_mut(), true);
    assert!(stage.step(), "{name}: set_loading asks for frames");
    let _ = stage.paint();
    assert!(subject.node(&stage).busy, "{name}: set_loading is busy");
    (subject.set_loading)(stage.root.as_mut(), false);
    assert_eq!(stage.frame(), rest, "{name}: set back, same pixels");
    assert!(!stage.step(), "{name}: set back, no frames");
}

/// With reduced motion the spinner is a static arc: loading asks for no
/// frame, and still blocks and reports busy.
pub fn loading_rests_with_reduced_motion(subject: &LoadingSubject) {
    let name = subject.name;
    let count = Rc::new(Cell::new(0));
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(true);
    let mut root = (subject.make)(Prop::from(true), count.clone());
    root.set_reduced_motion(true);
    let mut stage = Stage::with_theme(root, theme);
    let first = stage.frame();
    assert!(!stage.step(), "{name}: reduced motion, no frames");
    assert_eq!(stage.frame(), first, "{name}: reduced motion, static arc");
    assert!(subject.node(&stage).busy, "{name}: reduced motion, busy");
    activate_every_way(&mut stage, subject.at);
    assert_eq!(count.get(), 0, "{name}: reduced motion, blocked");
}
