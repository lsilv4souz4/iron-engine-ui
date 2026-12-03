//! A color field inside a region the app rebuilds
//! on every model change. Each color picked calls `on_change`, the region is
//! rebuilt and the field was born again with the popover closed: a drag on
//! the spectrum stopped after the first color. With `with_id` and an outside
//! `PopoverController` the rebuilt field keeps the popover open, the drag
//! going and the hex being typed. Its texts follow the interface locale.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_ui::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_ui::core::widget::{RenderOutput, Widget, WidgetId};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::locale::{Locale, UiStrings};
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use md3_design::color::Argb;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

struct Frame {
    engine: LayoutEngine,
    locale: Locale,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

impl Frame {
    fn new(locale: Locale) -> Self {
        Self {
            engine: LayoutEngine::default(),
            locale,
            p: Vec::new(),
            text: Vec::new(),
            op: Vec::new(),
            ot: Vec::new(),
            hits: Vec::new(),
            boxes: HashMap::new(),
        }
    }

    fn draw(&mut self, root: &mut Box<dyn Widget>) {
        root.tick(1.0 / 60.0);
        self.p.clear();
        self.text.clear();
        self.op.clear();
        self.ot.clear();
        self.hits.clear();
        self.boxes.clear();
        let mut out = RenderOutput::new(
            &mut self.p,
            &mut self.text,
            &mut self.op,
            &mut self.ot,
            &mut self.hits,
            &mut self.boxes,
        );
        // The renderer copies the locale from the theme, as the hosts do.
        let mut theme = ThemeManager::default();
        theme.set_locale_tag(self.locale.tag());
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(600.0, 800.0),
            &theme,
            600.0,
            800.0,
            &mut out,
        );
    }
}

/// Labels and values the tree publishes for assistive technology.
fn spoken(w: &dyn Widget, boxes: &HashMap<WidgetId, LayoutRect>, out: &mut Vec<String>) {
    let rect = boxes
        .get(&w.id())
        .copied()
        .unwrap_or(LayoutRect::new(0.0, 0.0, 300.0, 300.0));
    let nodes = w
        .accessibility_node(rect)
        .into_iter()
        .chain(w.virtual_accessibility_nodes(rect));
    for node in nodes {
        out.extend(node.label);
        out.extend(node.value);
    }
    w.visit_semantic_children(&mut |child| {
        spoken(child, boxes, out);
        std::ops::ControlFlow::Continue(())
    });
}

fn color_picker_strings(s: &UiStrings) -> [&'static str; 12] {
    [
        s.color_picker_label,
        s.color_picker_title,
        s.color_picker_hue,
        s.color_picker_chroma,
        s.color_picker_hex,
        s.color_picker_tone,
        s.color_picker_open,
        s.color_picker_saturation,
        s.color_picker_brightness,
        s.color_picker_opacity,
        s.color_picker_presets,
        s.color_picker_recent,
    ]
}

#[test]
fn the_color_field_speaks_the_interface_language() {
    let controller = PopoverController::new();
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col().with_child(
            Md3ColorField::new("Color", Argb::from_rgb(0x33, 0x66, 0xCC))
                .with_controller(controller.clone()),
        ),
    );
    let mut f = Frame::new(Locale::EnUs);
    f.draw(&mut root);
    controller.open();
    for _ in 0..30 {
        f.draw(&mut root);
    }
    let mut said = Vec::new();
    spoken(root.as_ref(), &f.boxes, &mut said);
    let en = UiStrings::of(Locale::EnUs);
    let pt = color_picker_strings(UiStrings::of(Locale::PtBr));
    let english = color_picker_strings(en);
    let left: Vec<&String> = said
        .iter()
        .filter(|s| {
            pt.iter()
                .zip(english)
                .any(|(p, e)| p != &e && s.contains(p))
        })
        .collect();
    assert!(left.is_empty(), "pt-BR in an English app: {left:?}");
    for expected in [
        en.color_picker_open,
        en.color_picker_presets,
        en.color_picker_hex,
    ] {
        assert!(
            said.iter().any(|s| s.contains(expected)),
            "{expected:?} is spoken: {said:?}"
        );
    }
}

/// The app's region: the field is built again from the model on every
/// change, with the same id and the controller kept outside.
struct App {
    id: WidgetId,
    model: Rc<Cell<Argb>>,
    changed: Rc<Cell<bool>>,
    controller: PopoverController,
}

impl App {
    fn new(key: &str, color: Argb) -> Self {
        Self {
            id: WidgetId::from_key(key),
            model: Rc::new(Cell::new(color)),
            changed: Rc::new(Cell::new(false)),
            controller: PopoverController::new(),
        }
    }

    fn screen(&self) -> Box<dyn Widget> {
        let model = self.model.clone();
        let changed = self.changed.clone();
        Box::new(
            FlexContainer::col().with_child(
                Md3ColorField::new("Cor", self.model.get())
                    .with_id(self.id)
                    .with_controller(self.controller.clone())
                    .with_on_change(move |c| {
                        model.set(c);
                        changed.set(true);
                    }),
            ),
        )
    }

    /// Rebuilds the region when the model changed, as the app does.
    fn rebuild_if_changed(&self, root: &mut Box<dyn Widget>) -> bool {
        if self.changed.replace(false) {
            *root = self.screen();
            true
        } else {
            false
        }
    }

    fn part(&self, key: &str) -> WidgetId {
        let picker = WidgetId::from_key((self.id.0, "color-picker"));
        WidgetId::from_key((picker.0, key))
    }
}

fn hue_of(c: Argb) -> f64 {
    let (r, g, b) = (c.r() as f64, c.g() as f64, c.b() as f64);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    if d == 0.0 {
        return 0.0;
    }
    if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    }
}

#[test]
fn a_drag_on_the_spectrum_survives_the_app_rebuilding_the_field() {
    let blue = Argb::from_rgb(0x33, 0x66, 0xCC);
    let app = App::new("cor-do-titulo", blue);
    let mut root = app.screen();
    let mut f = Frame::new(Locale::PtBr);
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    app.controller.open();
    for _ in 0..30 {
        f.draw(&mut root);
    }
    let square = app.part("square");
    let r = *f.boxes.get(&square).expect("the square is laid out");
    let at = |sx: f32, sy: f32| LogicalPoint::new(r.x + r.width * sx, r.y + r.height * sy);
    m.on_pointer_down(at(0.9, 0.1), 0, &f.hits, &mut root, &f.boxes);
    let mut rebuilds = 0;
    let mut colors = Vec::new();
    // Toward the left edge (gray), then back to the right.
    for sx in [0.7, 0.5, 0.3, 0.1, 0.0, 0.4, 0.8] {
        if app.rebuild_if_changed(&mut root) {
            rebuilds += 1;
        }
        f.draw(&mut root);
        assert!(
            f.boxes.contains_key(&square),
            "the popover stays open across the rebuild"
        );
        m.on_cursor_moved(at(sx, 0.1), &f.hits, &mut root, &f.boxes);
        colors.push(app.model.get());
    }
    m.on_pointer_up(at(0.8, 0.1), 0, &f.hits, &mut root, &f.boxes);
    assert!(
        rebuilds >= 5,
        "the app rebuilt the field mid-drag: {rebuilds}"
    );
    let distinct = colors.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(
        distinct >= 5,
        "every move after a rebuild still picks a color: {colors:?}"
    );
    let last = app.model.get();
    assert!(
        (hue_of(last) - hue_of(blue)).abs() < 3.0,
        "the hue survives the gray edge: {last:?}"
    );
    assert!(app.controller.is_open(), "the picker is still open");
    // A hover after the release picks nothing.
    app.rebuild_if_changed(&mut root);
    f.draw(&mut root);
    let before = app.model.get();
    m.on_cursor_moved(at(0.2, 0.5), &f.hits, &mut root, &f.boxes);
    assert_eq!(app.model.get(), before, "hovering does not drag");
}

#[test]
fn the_hex_being_typed_survives_the_app_rebuilding_the_field() {
    let app = App::new("cor-digitada", Argb::from_rgb(0x11, 0x22, 0x33));
    let mut root = app.screen();
    let mut f = Frame::new(Locale::PtBr);
    f.draw(&mut root);
    let set = DomEvent::new(DomEventKind::AccessibilitySetValue("#36c".into()));
    let r = f.boxes[&app.id];
    root.dispatch_event_to_target(app.id, &set, r);
    assert!(
        app.rebuild_if_changed(&mut root),
        "a valid hex changes the color"
    );
    f.draw(&mut root);
    let field = find_field(root.as_ref(), app.id);
    assert_eq!(field.text(), "#36c", "the typed text stays as typed");
    assert_eq!(field.color(), Argb::from_rgb(0x33, 0x66, 0xCC));
    // Leaving the field writes the color in full.
    let r = f.boxes[&app.id];
    root.dispatch_event_to_target(app.id, &DomEvent::new(DomEventKind::Blur), r);
    assert_eq!(find_field(root.as_ref(), app.id).text(), "#3366CC");
    // Rebuilt after that, it shows the full form too.
    root = app.screen();
    f.draw(&mut root);
    assert_eq!(find_field(root.as_ref(), app.id).text(), "#3366CC");
}

fn find_field(root: &dyn Widget, id: WidgetId) -> &Md3ColorField {
    root.children()
        .iter()
        .find(|c| c.id() == id)
        .and_then(|c| c.as_any().downcast_ref::<Md3ColorField>())
        .expect("the color field")
}

/// Back with the color picker open inside a modal
/// sheet closes the picker, not the whole sheet; the next Back closes it.
#[test]
fn back_closes_the_color_popover_before_the_sheet_around_it() {
    use iron_engine_ui::widgets::{Md3BottomSheet, SheetController, SheetState};
    let sheet = SheetController::with_state(SheetState::Partial);
    let picker = PopoverController::new();
    let mut root: Box<dyn Widget> = Box::new(Md3BottomSheet::modal(
        Md3Button::new("Background", ButtonVariant::Filled),
        Md3ColorField::new("Cor", Argb::from_rgb(0x33, 0x66, 0xCC)).with_controller(picker.clone()),
        sheet.clone(),
    ));
    let mut f = Frame::new(Locale::PtBr);
    f.draw(&mut root);
    picker.open();
    for _ in 0..20 {
        f.draw(&mut root);
    }
    assert!(root.dismiss_active_modal(), "Back is taken");
    assert!(!picker.is_open(), "the picker closes");
    assert!(sheet.is_open(), "the sheet stays");
    for _ in 0..20 {
        f.draw(&mut root);
    }
    assert!(root.dismiss_active_modal());
    assert!(!sheet.is_open(), "the next Back closes the sheet");
}

/// The picker closed after its sheet went away
/// asks to give the focus back to the field. The field is no longer in the
/// tree; when the sheet opens again much later with the same ids, the old
/// request must not focus it (the keyboard rose by itself).
#[test]
fn a_focus_request_for_a_field_that_left_the_tree_expires() {
    use iron_engine_ui::core::interaction::request_focus_after_layout;
    let id = WidgetId::from_key("campo-que-saiu");
    let with_field = || -> Box<dyn Widget> {
        Box::new(FlexContainer::col().with_child(Md3TextField::new("Text").with_id(id)))
    };
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col());
    let mut f = Frame::new(Locale::PtBr);
    let mut m = InteractionManager::new();
    request_focus_after_layout(id);
    for _ in 0..3 {
        f.draw(&mut root);
        m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    }
    root = with_field();
    for _ in 0..3 {
        f.draw(&mut root);
        m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    }
    assert_eq!(m.focused_widget, None, "the stale request was dropped");
    // A request for a field already mounted still lands.
    request_focus_after_layout(id);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(m.focused_widget, Some(id));
}

/// An autosave rebuilt the region while a
/// select was open; it came back closed and a test's choice never showed.
/// With a stable id the rebuilt select stays open; with another id it
/// closes and `open_popup_rebuilt` says why. Long after a drop, a new
/// select with that id does not open by itself.
#[test]
fn an_open_select_survives_the_app_rebuilding_it() {
    use iron_engine_ui::widgets::Md3Select;
    let options = [
        "Over the clip",
        "Before the clip",
        "At the end of the movie",
    ];
    let screen = |id: Option<WidgetId>| -> Box<dyn Widget> {
        let mut select = Md3Select::new("Where to place the title", options);
        if let Some(id) = id {
            select = select.with_id(id);
        }
        Box::new(FlexContainer::col().with_child(select))
    };
    let open_of = |root: &dyn Widget| {
        root.children()[0]
            .as_any()
            .downcast_ref::<Md3Select>()
            .map(|s| (s.id, s.is_open()))
            .expect("the select")
    };
    let click = |root: &mut Box<dyn Widget>, f: &Frame| {
        let (id, _) = open_of(root.as_ref());
        let r = f.boxes[&id];
        let header = DomEvent::click(r.x + 20.0, r.y + 20.0);
        root.dispatch_event_to_target(id, &header, r);
    };
    // A stable id: still open after the rebuild.
    let id = WidgetId::from_key("onde-o-titulo");
    let mut root = screen(Some(id));
    let mut f = Frame::new(Locale::EnUs);
    f.draw(&mut root);
    click(&mut root, &f);
    assert!(open_of(root.as_ref()).1, "opened");
    root = screen(Some(id));
    f.draw(&mut root);
    assert_eq!(
        open_of(root.as_ref()),
        (id, true),
        "the rebuild keeps it open"
    );
    assert!(
        !iron_engine_runtime::observe::faults()
            .iter()
            .any(|f| f.kind == "open_popup_rebuilt"
                && f.message.contains("Where to place the title")),
        "no warning when it stays open"
    );
    // Rebuilt with another id: closed, and the observer says so.
    root = screen(None);
    f.draw(&mut root);
    assert!(!open_of(root.as_ref()).1);
    assert!(
        iron_engine_runtime::observe::faults()
            .iter()
            .any(|f| f.kind == "open_popup_rebuilt"
                && f.message.contains("Where to place the title")),
        "open_popup_rebuilt"
    );
    // Dropped open, then the same id after another page was laid out: it
    // starts closed. "Later" is counted in layout runs, not on the
    // clock (a 600 ms sleep stood for it).
    let mut root = screen(Some(id));
    f.draw(&mut root);
    click(&mut root, &f);
    drop(root);
    let mut other: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(Md3Text::new("x")));
    f.draw(&mut other);
    let mut root = screen(Some(id));
    f.draw(&mut root);
    assert!(!open_of(root.as_ref()).1, "no reopening long after");
}

/// One popup family across the app's rebuild: `build(id)` builds it (with
/// a stable id when `Some`), `open` opens it, `is_open` reads it. With the
/// same id it is open after the rebuild; with another id it is closed and
/// `open_popup_rebuilt` names it.
fn popup_survives_rebuild(
    name: &str,
    label: &str,
    build: impl Fn(Option<WidgetId>) -> Box<dyn Widget>,
    open: impl Fn(&mut Box<dyn Widget>),
    is_open: impl Fn(&dyn Widget) -> bool,
    warns: bool,
) {
    let id = WidgetId::from_key((name, "popup"));
    let mut f = Frame::new(Locale::EnUs);
    let mut root = build(Some(id));
    f.draw(&mut root);
    open(&mut root);
    f.draw(&mut root);
    assert!(is_open(root.as_ref()), "{name}: opened");
    root = build(Some(id));
    f.draw(&mut root);
    assert!(
        is_open(root.as_ref()),
        "{name}: the rebuild with the same id keeps it open"
    );
    root = build(None);
    f.draw(&mut root);
    assert!(!is_open(root.as_ref()), "{name}: another id starts closed");
    let warned = iron_engine_runtime::observe::faults()
        .iter()
        .any(|f| f.kind == "open_popup_rebuilt" && f.message.contains(label));
    assert_eq!(warned, warns, "{name}: open_popup_rebuilt");
}

fn first<T: 'static>(root: &dyn Widget) -> &T {
    root.children()[0]
        .as_any()
        .downcast_ref::<T>()
        .expect("the popup widget")
}

#[test]
fn a_menu_button_menu_survives_the_app_rebuilding_it() {
    use iron_engine_ui::widgets::{Md3MenuButton, Md3MenuItem};
    popup_survives_rebuild(
        "menu",
        "More",
        |id| {
            let mut menu = Md3MenuButton::new("More", vec![Md3MenuItem::new("a", "Duplicate")]);
            if let Some(id) = id {
                menu = menu.with_id(id);
            }
            Box::new(FlexContainer::col().with_child(menu))
        },
        |root| {
            let id = root.children()[0].id();
            let key = DomEvent::new(DomEventKind::KeyDown {
                key_code: 40,
                shift: false,
                ctrl: false,
                alt: false,
            });
            root.dispatch_event_to_target(id, &key, LayoutRect::new(0.0, 0.0, 120.0, 40.0));
        },
        |root| first::<Md3MenuButton>(root).is_open(),
        true,
    );
}

#[test]
fn a_date_picker_survives_the_app_rebuilding_it() {
    use iron_engine_ui::widgets::Md3DateField;
    popup_survives_rebuild(
        "date",
        "Date",
        |id| {
            let mut field = Md3DateField::new("Date");
            if let Some(id) = id {
                field = field.with_id(id);
            }
            Box::new(FlexContainer::col().with_child(field))
        },
        |root| {
            if let Some(field) = root.children()[0].as_any().downcast_ref::<Md3DateField>() {
                field.open_picker();
            }
        },
        |root| first::<Md3DateField>(root).is_picker_open(),
        true,
    );
}

#[test]
fn a_popover_with_its_own_controller_survives_the_app_rebuilding_it() {
    popup_survives_rebuild(
        "popover",
        "Details",
        |id| {
            let mut trigger = Md3Button::new("Details", ButtonVariant::Tonal);
            if let Some(id) = id {
                trigger = trigger.with_id(id);
            }
            Box::new(
                FlexContainer::col().with_child(Md3Popover::new(trigger, Md3Text::new("Body"))),
            )
        },
        |root| first::<Md3Popover<Md3Button>>(root.as_ref()).open(),
        |root| first::<Md3Popover<Md3Button>>(root).is_open(),
        true,
    );
}

/// A controller the app keeps decides: closed by the app just before the
/// rebuild (its edit closed), the popover must not open again by itself.
#[test]
fn a_popover_with_the_apps_controller_follows_the_app() {
    let id = WidgetId::from_key("popover-do-app");
    let controller = PopoverController::new();
    let build = || -> Box<dyn Widget> {
        Box::new(
            FlexContainer::col().with_child(
                Md3Popover::new(
                    Md3Button::new("Details", ButtonVariant::Tonal).with_id(id),
                    Md3Text::new("Body"),
                )
                .with_controller(controller.clone()),
            ),
        )
    };
    let mut f = Frame::new(Locale::EnUs);
    let mut root = build();
    controller.open();
    f.draw(&mut root);
    f.draw(&mut root);
    controller.close();
    root = build();
    f.draw(&mut root);
    assert!(!controller.is_open(), "the app closed it: it stays closed");
}

#[test]
fn a_context_menu_survives_the_app_rebuilding_it_where_it_was() {
    use iron_engine_ui::widgets::{Md3ContextMenu, Md3MenuItem};
    let id = WidgetId::from_key("menu-de-contexto");
    let build = || -> Box<dyn Widget> {
        Box::new(
            FlexContainer::col()
                .with_child(Md3ContextMenu::new(vec![Md3MenuItem::new("cut", "Cut")]).with_id(id)),
        )
    };
    let mut f = Frame::new(Locale::EnUs);
    let mut root = build();
    f.draw(&mut root);
    if let Some(menu) = root.children_mut()[0]
        .as_any_mut()
        .downcast_mut::<Md3ContextMenu>()
    {
        menu.show(120.0, 200.0);
    }
    f.draw(&mut root);
    root = build();
    f.draw(&mut root);
    let menu = first::<Md3ContextMenu>(root.as_ref());
    assert!(menu.is_open(), "open after the rebuild");
    assert_eq!((menu.x(), menu.y()), (120.0, 200.0), "where it was");
}
