//! Style by interaction state on the composites of rows and on the small
//! controls inside bars: menu rows of every menu kind, bar titles,
//! autocomplete options, list rows, accordion headers and status-bar buttons.
//! With no state patch each paints what it painted before; a hover patch of
//! the theme for its slot fades in on the hovered item only and goes away
//! when the pointer leaves.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use iron_controls::accordion::{AccordionItem, Md3Accordion};
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::autocomplete::{Md3Autocomplete, SuggestionSource};
use iron_controls::list::{ListItem, ListSelection, Md3List};
use iron_controls::menus::menu::{Md3ContextMenu, Md3MenuItem};
use iron_controls::menus::menu_button::Md3MenuButton;
use iron_controls::menus::menubar::{Md3MenuBar, MenuModel};
use iron_controls::menus::tiered_menu::{
    Md3MegaMenu, Md3TieredMenu, MegaMenuCategory, MegaMenuColumn,
};
use iron_controls::popup_host::PopupHost;
use iron_controls::status_bar::{Md3StatusBar, StatusItem};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, FlexContainer, TextDrawCommand, Widget};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::render;
use md3_design::app_style::{FillRole, StateKind, StatePatch, StyleOverride, StyleSlot};
use md3_design::color::Argb;

mod support {
    pub mod state_contract;
}
use support::state_contract::{keeps_the_state_contract, linear};

/// A color no component paints by itself.
const PROBE: Argb = Argb::from_rgb(1, 200, 99);

/// A widget laid out in a frame, the item of it under test (the widget
/// itself or a descendant), the point that hovers the item and the pass the
/// item is painted in.
struct Scene {
    root: Box<dyn Widget>,
    /// Child indices from the root down to the item's widget.
    path: Vec<usize>,
    /// The box of the item's widget.
    rect: LayoutRect,
    point: (f32, f32),
    overlay: bool,
    /// The component keeps its row highlighted after the pointer leaves it
    /// (the open menu of a bar).
    keeps_highlight: bool,
}

impl Scene {
    fn of(widget: impl Widget + 'static, theme: &ThemeManager) -> Self {
        let mut root: Box<dyn Widget> = Box::new(widget);
        let id = root.id();
        let rendered = render(&mut root, theme);
        let rect = *rendered.boxes.get(&id).expect("the widget has a box");
        Self {
            root,
            path: Vec::new(),
            rect,
            point: (rect.x + 4.0, rect.y + 4.0),
            overlay: false,
            keeps_highlight: false,
        }
    }

    /// The same scene aimed at the first focusable descendant of the root.
    fn on_first_focusable(mut self, theme: &ThemeManager) -> Self {
        fn find(widget: &dyn Widget, path: &mut Vec<usize>) -> bool {
            for (i, child) in widget.children().iter().enumerate() {
                path.push(i);
                if child.is_focusable() || find(child.as_ref(), path) {
                    return true;
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        assert!(find(self.root.as_ref(), &mut path), "no focusable item");
        self.path = path;
        let id = self.target().id();
        let rendered = render(&mut self.root, theme);
        self.rect = *rendered.boxes.get(&id).expect("the item has a box");
        self.point = (self.rect.x + 4.0, self.rect.y + 4.0);
        self
    }

    fn target(&self) -> &dyn Widget {
        let mut widget: &dyn Widget = self.root.as_ref();
        for &i in &self.path {
            widget = widget.children()[i].as_ref();
        }
        widget
    }

    fn send(&mut self, event: DomEvent) {
        let rect = self.rect;
        let mut widget: &mut dyn Widget = self.root.as_mut();
        for &i in &self.path {
            widget = widget.children_mut()[i].as_mut();
        }
        widget.handle_event(&event, rect);
    }

    fn hover(&mut self) {
        self.send(DomEvent::pointer_move(self.point.0, self.point.1));
    }

    fn press(&mut self) {
        self.send(DomEvent::pointer_down(self.point.0, self.point.1, 0));
    }

    fn leave(&mut self) {
        self.send(DomEvent::pointer_move(-50.0, -50.0));
        self.send(DomEvent::new(DomEventKind::PointerLeave));
    }

    /// One frame of the scheduler: an idle widget is not visited, so a fade
    /// only runs when the component asked for the frame.
    fn tick(&mut self) -> bool {
        tick_child(self.root.as_mut(), 0.016)
    }

    fn settle(&mut self) {
        for _ in 0..240 {
            self.tick();
        }
    }

    fn view() -> LayoutRect {
        LayoutRect::new(0.0, 0.0, 800.0, 600.0)
    }

    fn paint(&self, theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
        let mut out = Vec::new();
        if self.overlay {
            self.target()
                .render_overlay(self.rect, Self::view(), theme, &mut out);
        } else {
            self.target().render(self.rect, self.rect, theme, &mut out);
        }
        out
    }

    fn text(&self, theme: &ThemeManager) -> Vec<TextDrawCommand> {
        let mut out = Vec::new();
        if self.overlay {
            self.target()
                .render_overlay_text(self.rect, Self::view(), theme, &mut out);
        } else {
            self.target()
                .render_text(self.rect, self.rect, theme, &mut out);
        }
        out
    }

    fn shows(&self, theme: &ThemeManager, color: Argb) -> bool {
        self.paint(theme)
            .iter()
            .any(|p| p.bg_color == linear(color))
    }

    /// Aims at the first of two rows of the surface painted first (a menu
    /// level): a quarter of the way down it.
    fn aim_at_first_row(mut self, theme: &ThemeManager) -> Self {
        let surface = self.paint(theme)[0].bounds;
        self.point = (surface[0] + 20.0, surface[1] + surface[3] * 0.25);
        self
    }
}

/// The contract of `keeps_the_state_contract`, for an item that is not at
/// the corner of its widget's box: `make` builds the scene under the theme
/// it is given, already aimed at the item.
fn item_keeps_the_state_contract(
    name: &str,
    slot: StyleSlot,
    make: &dyn Fn(&ThemeManager) -> Scene,
) {
    let plain = ThemeManager::default();
    let mut other = ThemeManager::default();
    other.set_slot_state(
        StyleSlot::Card,
        StateKind::Hovered,
        StatePatch::NONE.fill(FillRole::Error),
    );
    let (mut a, mut b) = (make(&plain), make(&other));
    for step in 0..3 {
        match step {
            0 => {}
            1 => (a.hover(), b.hover()).0,
            _ => (a.press(), b.press()).0,
        }
        a.tick();
        b.tick();
        assert_eq!(a.paint(&plain), b.paint(&other), "{name}: step {step}");
        assert_eq!(
            a.text(&plain).iter().map(|t| t.color).collect::<Vec<_>>(),
            b.text(&other).iter().map(|t| t.color).collect::<Vec<_>>(),
            "{name}: text at step {step}"
        );
    }

    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, StateKind::Hovered, StatePatch::NONE.fill_color(PROBE));
    let mut scene = make(&theme);
    let rest = scene.paint(&theme);
    assert!(
        !scene.shows(&theme, PROBE),
        "{name}: the probe shows at rest"
    );
    scene.hover();
    scene.tick();
    assert!(
        !scene.shows(&theme, PROBE),
        "{name}: no fade, the patch shows on the first frame"
    );
    assert_ne!(
        scene.paint(&theme),
        rest,
        "{name}: the hover changed nothing"
    );
    scene.settle();
    assert!(
        scene.shows(&theme, PROBE),
        "{name}: the hover patch does not show"
    );
    let hovered = scene
        .paint(&theme)
        .iter()
        .filter(|p| p.bg_color == linear(PROBE))
        .count();
    assert_eq!(hovered, 1, "{name}: only the hovered item takes the patch");
    assert!(
        !scene.tick(),
        "{name}: the settled fade still asks for frames"
    );
    let lit = scene.paint(&theme);
    scene.leave();
    scene.settle();
    if scene.keeps_highlight {
        assert_eq!(scene.paint(&theme), lit, "{name}: the highlight stays");
    } else {
        assert_eq!(scene.paint(&theme), rest, "{name}: back at rest");
    }
}

fn two_items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("alpha", "Alpha"),
        Md3MenuItem::new("beta", "Beta"),
    ]
}

fn context_menu(theme: &ThemeManager) -> Scene {
    let mut menu = Md3ContextMenu::new(two_items());
    menu.show(0.0, 0.0);
    Scene::of(menu, theme).aim_at_first_row(theme)
}

fn tiered_menu(theme: &ThemeManager) -> Scene {
    Scene::of(Md3TieredMenu::new(two_items()), theme).aim_at_first_row(theme)
}

fn menu_bar() -> Md3MenuBar {
    Md3MenuBar::new(vec![
        MenuModel::new("File", two_items()),
        MenuModel::new("Edit", two_items()),
    ])
}

/// The bar, aimed at its first title.
fn menu_bar_title(theme: &ThemeManager) -> Scene {
    let mut scene = Scene::of(menu_bar(), theme);
    scene.point = (scene.rect.x + 20.0, scene.rect.y + scene.rect.height * 0.5);
    scene
}

/// The bar with its first menu open, aimed at the first row of the menu.
fn menu_bar_row(theme: &ThemeManager) -> Scene {
    let mut scene = menu_bar_title(theme);
    let (x, y) = scene.point;
    scene.send(DomEvent::pointer_down(x, y, 0));
    scene.send(DomEvent::pointer_up(x, y, 0));
    scene.send(DomEvent::click(x, y));
    scene.settle();
    scene.overlay = true;
    scene.keeps_highlight = true;
    scene.aim_at_first_row(theme)
}

fn mega_menu_title(theme: &ThemeManager) -> Scene {
    let category = |label: &str| {
        MegaMenuCategory::new(label, vec![MegaMenuColumn::new("Column", two_items())])
    };
    let mut scene = Scene::of(
        Md3MegaMenu::new(vec![category("Products"), category("Services")]),
        theme,
    );
    scene.point = (scene.rect.x + 20.0, scene.rect.y + scene.rect.height * 0.5);
    scene
}

/// The menu button with its menu open, aimed at the first row.
fn menu_button_row(theme: &ThemeManager) -> Scene {
    let mut scene = Scene::of(Md3MenuButton::new("Options", two_items()), theme);
    let (x, y) = scene.point;
    scene.send(DomEvent::pointer_down(x, y, 0));
    scene.send(DomEvent::pointer_up(x, y, 0));
    scene.send(DomEvent::click(x, y));
    scene.settle();
    scene.overlay = true;
    scene.aim_at_first_row(theme)
}

/// A context menu in a popup host of its own (not the menu button's), open
/// and aimed at the first row: the host is what tells the menu the theme
/// and gives its rows their frames.
fn hosted_menu_row(theme: &ThemeManager) -> Scene {
    let mut host = PopupHost::new(
        Md3Button::new("Open", ButtonVariant::Filled),
        Md3ContextMenu::new(two_items()),
    );
    host.open();
    let mut scene = Scene::of(host, theme);
    scene.settle();
    scene.overlay = true;
    scene.aim_at_first_row(theme)
}

fn accordion(expanded: bool) -> Md3Accordion {
    Md3Accordion::new(vec![
        AccordionItem::new("First", FlexContainer::col()).with_expanded(expanded),
        AccordionItem::new("Second", FlexContainer::col()),
    ])
}

fn status_bar() -> Md3StatusBar {
    Md3StatusBar::new().with_trailing(StatusItem::button("UTF-8", || {}))
}

#[test]
fn every_item_slot_keeps_the_state_contract() {
    type Case<'a> = (&'a str, StyleSlot, &'a dyn Fn(&ThemeManager) -> Scene);
    let cases: [Case; 10] = [
        ("context menu row", StyleSlot::MenuItem, &context_menu),
        ("tiered menu row", StyleSlot::MenuItem, &tiered_menu),
        ("menu bar title", StyleSlot::MenuItem, &menu_bar_title),
        ("menu bar row", StyleSlot::MenuItem, &menu_bar_row),
        ("mega menu title", StyleSlot::MenuItem, &mega_menu_title),
        ("menu button row", StyleSlot::MenuItem, &menu_button_row),
        ("hosted menu row", StyleSlot::MenuItem, &hosted_menu_row),
        ("accordion header", StyleSlot::AccordionListItem, &|theme| {
            Scene::of(accordion(false), theme).on_first_focusable(theme)
        }),
        (
            "accordion header expanded",
            StyleSlot::AccordionListItem,
            &|theme| Scene::of(accordion(true), theme).on_first_focusable(theme),
        ),
        ("status bar button", StyleSlot::StatusBar, &|theme| {
            Scene::of(status_bar(), theme).on_first_focusable(theme)
        }),
    ];
    for (name, slot, make) in cases {
        item_keeps_the_state_contract(name, slot, make);
    }
}

fn list() -> Md3List {
    Md3List::new(
        "Files",
        vec![
            ListItem::new("One"),
            ListItem::new("Two"),
            ListItem::new("Three").with_disabled(true),
        ],
    )
    .with_selection(ListSelection::Single)
}

#[test]
fn the_list_rows_keep_the_state_contract() {
    keeps_the_state_contract("list row", StyleSlot::ListRow, &|| Box::new(list()));
    keeps_the_state_contract("list row selected", StyleSlot::ListRow, &|| {
        Box::new(list().with_selected_indices(vec![0]))
    });
    // The instance's own patch does the same as the theme's.
    let theme = ThemeManager::default();
    let local = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let mut scene = Scene::of(list().with_style(local), &theme);
    assert!(!scene.shows(&theme, PROBE));
    scene.hover();
    scene.settle();
    assert!(scene.shows(&theme, PROBE));
}

#[test]
fn selected_and_disabled_list_rows_have_their_own_patches() {
    let (selected, disabled) = (Argb::from_rgb(200, 1, 99), Argb::from_rgb(9, 9, 200));
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::ListRow,
        StateKind::Selected,
        StatePatch::NONE.fill_color(selected),
    );
    theme.set_slot_state(
        StyleSlot::ListRow,
        StateKind::Disabled,
        StatePatch::NONE.fill_color(disabled),
    );
    // Laid out already selected: the patch shows at once, on that row only.
    let scene = Scene::of(list().with_selected_indices(vec![1]), &theme);
    let rows = |color: Argb| {
        scene
            .paint(&theme)
            .iter()
            .filter(|p| p.bg_color == linear(color))
            .map(|p| p.bounds[1])
            .collect::<Vec<_>>()
    };
    let (on, off) = (rows(selected), rows(disabled));
    assert_eq!((on.len(), off.len()), (1, 1));
    assert!(on[0] > scene.rect.y && off[0] > on[0], "{on:?} {off:?}");
}

#[test]
fn checked_and_disabled_menu_rows_have_their_own_patches() {
    let (checked, disabled) = (Argb::from_rgb(200, 1, 99), Argb::from_rgb(9, 9, 200));
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::MenuItem,
        StateKind::Selected,
        StatePatch::NONE.content(checked),
    );
    theme.set_slot_state(
        StyleSlot::MenuItem,
        StateKind::Disabled,
        StatePatch::NONE.fill_color(disabled),
    );
    let mut menu = Md3ContextMenu::new(vec![
        Md3MenuItem::new("plain", "Plain"),
        Md3MenuItem::checkbox("wrap", "Wrap", true),
        Md3MenuItem::new("off", "Off").disabled(),
    ]);
    menu.show(0.0, 0.0);
    let scene = Scene::of(menu, &theme);
    let colors: Vec<_> = scene.text(&theme).iter().map(|t| t.color).collect();
    let on_surface = linear(theme.scheme().on_surface);
    assert_eq!(
        colors.first(),
        Some(&on_surface),
        "the plain row is untouched"
    );
    assert!(
        colors.contains(&linear(checked)),
        "the checked row takes the content of `selected`"
    );
    let filled = scene
        .paint(&theme)
        .iter()
        .filter(|p| p.bg_color == linear(disabled))
        .count();
    assert_eq!(filled, 1, "the disabled row takes the fill of `disabled`");
}

#[test]
fn the_keyboard_highlight_of_a_menu_is_the_hot_row() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::MenuItem,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut scene = context_menu(&theme);
    let down = DomEvent::new(DomEventKind::KeyDown {
        key_code: 40,
        shift: false,
        ctrl: false,
        alt: false,
    });
    scene.send(down);
    scene.tick();
    assert!(!scene.shows(&theme, PROBE), "the highlight fades in");
    scene.settle();
    assert!(scene.shows(&theme, PROBE));
}

#[test]
fn the_rows_of_a_submenu_take_the_patch_and_the_parent_row_keeps_it() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::MenuItem,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut menu = Md3ContextMenu::new(vec![
        Md3MenuItem::new("more", "More").with_submenu(two_items()),
        Md3MenuItem::new("beta", "Beta"),
    ]);
    menu.show(0.0, 0.0);
    // The submenu is placed inside the viewport of the menu's placement.
    menu.place_in(LayoutRect::new(0.0, 0.0, 0.0, 0.0), Scene::view());
    let mut scene = Scene::of(menu, &theme).aim_at_first_row(&theme);
    scene.hover();
    scene.settle();
    // The submenu opened beside its row: its surface is the second one.
    let surfaces: Vec<_> = scene
        .paint(&theme)
        .iter()
        .filter(|p| p.bounds[3] > 80.0)
        .map(|p| p.bounds)
        .collect();
    assert_eq!(surfaces.len(), 2, "the submenu is open");
    let sub = surfaces[1];
    scene.point = (sub[0] + 20.0, sub[1] + sub[3] * 0.25);
    scene.hover();
    scene.tick();
    let probes = |scene: &Scene| {
        scene
            .paint(&theme)
            .iter()
            .filter(|p| p.bg_color == linear(PROBE))
            .count()
    };
    assert_eq!(
        probes(&scene),
        1,
        "the parent row is settled, the new one fades"
    );
    scene.settle();
    assert_eq!(probes(&scene), 2);
}

#[test]
fn the_hovered_autocomplete_option_takes_the_patch() {
    let field = || {
        Md3Autocomplete::new("City")
            .with_delay_ms(0)
            .with_source(SuggestionSource::from_list(["Brazil", "Bolivia"]))
    };
    // The field with its two suggestions open.
    let open = |theme: &ThemeManager| {
        let mut scene = Scene::of(field(), theme);
        scene.send(DomEvent::new(DomEventKind::Focus));
        scene.send(DomEvent::new(DomEventKind::TextInput("b".to_owned())));
        scene.settle();
        scene.overlay = true;
        assert!(!scene.paint(theme).is_empty(), "the suggestions are open");
        scene.aim_at_first_row(theme)
    };
    let plain = ThemeManager::default();
    let mut other = ThemeManager::default();
    other.set_slot_state(
        StyleSlot::Card,
        StateKind::Hovered,
        StatePatch::NONE.fill(FillRole::Error),
    );
    let (mut a, mut b) = (open(&plain), open(&other));
    assert_eq!(a.paint(&plain), b.paint(&other));
    a.hover();
    b.hover();
    a.tick();
    b.tick();
    assert_eq!(a.paint(&plain), b.paint(&other));

    let mut theme = ThemeManager::default();
    let label = Argb::from_rgb(200, 1, 99);
    theme.set_slot_state(
        StyleSlot::MenuItem,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE).content(label),
    );
    let mut scene = open(&theme);
    let rest = scene.paint(&theme);
    assert!(!scene.shows(&theme, PROBE));
    scene.hover();
    scene.tick();
    assert!(!scene.shows(&theme, PROBE), "the option fades in");
    assert_ne!(scene.paint(&theme), rest);
    scene.settle();
    assert!(scene.shows(&theme, PROBE));
    // The label of the hovered option takes the content color of the state.
    let labels = scene.text(&theme);
    assert!(labels.iter().any(|t| t.color == linear(label)));
    assert!(labels.iter().any(|t| t.color != linear(label)));
}

#[test]
fn the_highlighted_row_of_a_mega_menu_panel_takes_the_patch() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::MenuItem,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut scene = mega_menu_title(&theme);
    let (x, y) = scene.point;
    scene.send(DomEvent::pointer_down(x, y, 0));
    scene.send(DomEvent::pointer_up(x, y, 0));
    scene.send(DomEvent::click(x, y));
    scene.settle();
    scene.overlay = true;
    assert!(!scene.paint(&theme).is_empty(), "the panel is open");
    assert!(!scene.shows(&theme, PROBE));
    // The keyboard moves the highlight into the panel.
    scene.send(DomEvent::new(DomEventKind::KeyDown {
        key_code: 40,
        shift: false,
        ctrl: false,
        alt: false,
    }));
    scene.tick();
    assert!(!scene.shows(&theme, PROBE), "the highlight fades in");
    scene.settle();
    assert!(scene.shows(&theme, PROBE));
}

/// The resting style of a menu is its surface's: it does not hide the state
/// patches the theme gives the rows.
#[test]
fn a_menu_with_a_resting_style_keeps_the_row_patches_of_the_theme() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::MenuItem,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut menu = Md3ContextMenu::new(two_items())
        .with_style(StyleOverride::NONE.fill(FillRole::ContainerHighest));
    menu.show(0.0, 0.0);
    let mut scene = Scene::of(menu, &theme).aim_at_first_row(&theme);
    assert!(!scene.shows(&theme, PROBE), "the probe shows at rest");
    scene.hover();
    scene.settle();
    assert!(
        scene.shows(&theme, PROBE),
        "the surface fill hid the hover patch of the row"
    );
}
