//! Context menu geometry according to the Material 3
//! tokens (item height, container padding, divider, minimum and maximum width,
//! label, shortcut and arrow insets), state layer, container radius,
//! accessibility tree and idleness of the menu button.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::{
    AccessibilityRole, AccessibleHasPopup, AccessibleToggled,
};
use iron_engine_ui::core::metrics::{TypeRole, UiMetrics};
use iron_engine_ui::prelude::*;
use iron_engine_ui::text::layout::TextLayout;
use iron_engine_ui::widgets::{Md3ContextMenu, Md3MenuButton, Md3MenuItem};

const W: f32 = 400.0;
const H: f32 = 300.0;
const INSET: f32 = 12.0;
/// Initial column of a level with an icon or mark: 12 + 24 + 12.
const LEAD_LABEL_X: f32 = 48.0;

fn metrics(density: UiDensity) -> UiMetrics {
    UiMetrics::new(1.0, density).expect("scale 1.0 is valid")
}

/// Menu opened with the given metric, placed against a wide viewport so that
/// the M3 natural width (minimum and maximum) is the effective one.
fn placed(items: Vec<Md3MenuItem>, density: UiDensity) -> Md3ContextMenu {
    let mut m = Md3ContextMenu::new(items);
    m.set_ui_metrics(metrics(density));
    m.show(20.0, 20.0);
    m.place_in(
        LayoutRect::new(20.0, 20.0, 0.0, 0.0),
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
    );
    m
}

fn standard(items: Vec<Md3MenuItem>) -> Md3ContextMenu {
    placed(items, UiDensity::Standard)
}

fn rect(m: &Md3ContextMenu) -> LayoutRect {
    m.bounds()
}

/// Text command with exactly this content.
fn text_cmd<'a>(texts: &'a [TextDrawCommand], s: &str) -> Option<&'a TextDrawCommand> {
    texts.iter().find(|t| t.text.as_str() == s)
}

/// Width of a text in the label style (as the library measures it).
fn label_width(s: &str) -> f32 {
    let style = UiMetrics::default().type_style(TypeRole::LabelLarge);
    TextLayout::shape_styled(s, &style).width.ceil()
}

fn right(r: LayoutRect) -> f32 {
    r.x + r.width
}

fn focus(w: &mut dyn Widget) {
    w.handle_event(
        &iron_engine_ui::js::events::DomEvent::new(iron_engine_ui::js::events::DomEventKind::Focus),
        LayoutRect::new(0.0, 0.0, W, H),
    );
}

fn press(w: &mut dyn Widget, code: u32) {
    w.handle_event(&key(code), LayoutRect::new(0.0, 0.0, W, H));
}

// ------------------------------------------------------------ geometry

#[test]
fn item_height_is_48_dp_at_standard_density() {
    let m = standard(vec![
        Md3MenuItem::new("a", "Open"),
        Md3MenuItem::new("b", "Save"),
    ]);
    assert_eq!(m.item_rect(0).height, 48.0);
    assert_eq!(m.item_rect(1).height, 48.0);
}

#[test]
fn item_height_is_40_dp_at_compact_density() {
    let m = placed(vec![Md3MenuItem::new("a", "Open")], UiDensity::Compact);
    assert_eq!(m.item_rect(0).height, 40.0);
}

#[test]
fn item_height_is_56_dp_at_comfortable_density() {
    let m = placed(vec![Md3MenuItem::new("a", "Open")], UiDensity::Comfortable);
    assert_eq!(m.item_rect(0).height, 56.0);
}

#[test]
fn container_vertical_padding_is_8_dp_at_standard_density() {
    let m = standard(vec![Md3MenuItem::new("a", "Open")]);
    assert_eq!(m.item_rect(0).y, rect(&m).y + 8.0);
}

#[test]
fn container_vertical_padding_is_4_dp_at_compact_density() {
    let m = placed(vec![Md3MenuItem::new("a", "Open")], UiDensity::Compact);
    assert_eq!(m.item_rect(0).y, rect(&m).y + 4.0);
}

#[test]
fn container_vertical_padding_is_12_dp_at_comfortable_density() {
    let m = placed(vec![Md3MenuItem::new("a", "Open")], UiDensity::Comfortable);
    assert_eq!(m.item_rect(0).y, rect(&m).y + 12.0);
}

#[test]
fn divider_row_is_17_dp_at_standard_density() {
    let m = standard(vec![Md3MenuItem::new("a", "A"), Md3MenuItem::separator()]);
    assert_eq!(m.item_rect(1).height, 17.0);
}

#[test]
fn divider_row_is_9_dp_at_compact_density() {
    let m = placed(
        vec![Md3MenuItem::new("a", "A"), Md3MenuItem::separator()],
        UiDensity::Compact,
    );
    assert_eq!(m.item_rect(1).height, 9.0);
}

#[test]
fn divider_row_is_25_dp_at_comfortable_density() {
    let m = placed(
        vec![Md3MenuItem::new("a", "A"), Md3MenuItem::separator()],
        UiDensity::Comfortable,
    );
    assert_eq!(m.item_rect(1).height, 25.0);
}

#[test]
fn short_label_menu_is_at_least_112_dp_wide() {
    let m = standard(vec![Md3MenuItem::new("a", "A")]);
    assert_eq!(rect(&m).width, 112.0);
}

#[test]
fn very_long_label_caps_menu_at_280_dp_and_wraps_taller() {
    let long = "An extremely long caption that does not fit on a single line inside the menu \
                and has to wrap over several lines to fit the token maximum width";
    let m = standard(vec![
        Md3MenuItem::new("a", long),
        Md3MenuItem::new("b", "Short"),
    ]);
    assert_eq!(rect(&m).width, 280.0, "M3 maximum width");
    assert!(
        m.item_rect(0).height > 48.0,
        "the wrapped label makes the row grow"
    );
    assert_eq!(m.item_rect(1).height, 48.0, "the short item stays at 48dp");
}

#[test]
fn label_starts_12_dp_inside_the_item_without_leading_icons() {
    let m = standard(vec![Md3MenuItem::new("a", "Open")]);
    let (_, texts) = paint(&m, rect(&m));
    let cmd = text_cmd(&texts, "Open").expect("label is drawn");
    assert_eq!(cmd.x, m.item_rect(0).x + INSET);
}

#[test]
fn label_starts_48_dp_inside_the_item_with_a_leading_icon() {
    let m = standard(vec![
        Md3MenuItem::new("copiar", "Copy").with_leading_icon("content_copy"),
        Md3MenuItem::new("colar", "Paste"),
    ]);
    let (_, texts) = paint(&m, rect(&m));
    let copy = text_cmd(&texts, "Copy").expect("label with icon");
    assert_eq!(copy.x, m.item_rect(0).x + LEAD_LABEL_X);
    // The leading column belongs to the whole level: the item without an icon is indented too.
    let paste = text_cmd(&texts, "Paste").expect("label without icon");
    assert_eq!(paste.x, m.item_rect(1).x + LEAD_LABEL_X);
}

#[test]
fn checkbox_in_the_menu_reserves_the_leading_slot_for_every_item() {
    let m = standard(vec![
        Md3MenuItem::checkbox("grade", "Grid", true),
        Md3MenuItem::new("outro", "Other"),
    ]);
    let (_, texts) = paint(&m, rect(&m));
    let outro = text_cmd(&texts, "Other").expect("label");
    assert_eq!(outro.x, m.item_rect(1).x + LEAD_LABEL_X);
}

#[test]
fn radio_in_the_menu_reserves_the_leading_slot() {
    let m = standard(vec![
        Md3MenuItem::radio("p", "Small", false),
        Md3MenuItem::new("x", "Other"),
    ]);
    let (_, texts) = paint(&m, rect(&m));
    let outro = text_cmd(&texts, "Other").expect("label");
    assert_eq!(outro.x, m.item_rect(1).x + LEAD_LABEL_X);
}

#[test]
fn shortcut_text_is_right_aligned_to_the_12_dp_inset() {
    let m = standard(vec![
        Md3MenuItem::new("copy", "Copy").with_shortcut("Ctrl+C")
    ]);
    let (_, texts) = paint(&m, rect(&m));
    let label = text_cmd(&texts, "Copy").expect("label");
    let sc = text_cmd(&texts, "Ctrl+C").expect("shortcut");
    assert!(sc.x > label.x, "shortcut to the right of the label");
    let end = sc.x + label_width("Ctrl+C");
    let target = right(m.item_rect(0)) - INSET;
    assert!(
        (end - target).abs() <= 1.0,
        "shortcut should end at {target}, ends at {end}"
    );
    assert!(sc.x < target, "the shortcut fits before the end inset");
}

#[test]
fn submenu_arrow_sits_at_the_trailing_inset() {
    let m = standard(vec![
        Md3MenuItem::new("plano", "Plan"),
        Md3MenuItem::new("mais", "More").with_submenu(vec![Md3MenuItem::new("x", "X")]),
    ]);
    let (_, texts) = paint(&m, rect(&m));
    let target = right(m.item_rect(1)) - INSET;
    let arrow = texts
        .iter()
        .find(|t| t.material_symbol.is_some() || t.text.as_str() == "›")
        .expect("submenu arrow");
    assert!(arrow.x < target, "the arrow stays before the end inset");
    assert!(
        arrow.x >= target - 24.0 - 1.0,
        "the arrow takes the 24dp box ended by the inset"
    );
}

#[test]
fn hovered_item_state_layer_covers_the_full_item_without_radius() {
    let mut m = standard(vec![Md3MenuItem::new("a", "A"), Md3MenuItem::new("b", "B")]);
    m.set_hovered_index(Some(1));
    let (prims, _) = paint(&m, rect(&m));
    let target = m.item_rect(1).to_array();
    let layer = prims
        .iter()
        .find(|p| p.bounds == target)
        .expect("state layer of the lit item");
    assert_eq!(
        layer.corner_radii, [0.0; 4],
        "the state layer has no corners"
    );
}

#[test]
fn container_has_a_4_dp_corner_radius() {
    let m = standard(vec![Md3MenuItem::new("a", "A")]);
    let (prims, _) = paint(&m, rect(&m));
    assert_eq!(prims.first().expect("surface").corner_radii, [4.0; 4]);
}

// ------------------------------------------------------------ accessibility

#[test]
fn context_menu_root_node_takes_the_with_label_name() {
    let mut m = Md3ContextMenu::new(vec![Md3MenuItem::new("a", "Open")]).with_label("Edit");
    m.show(20.0, 20.0);
    let q = A11yQuery::of_widget(&m, m.bounds());
    let root = q.by_role(AccessibilityRole::Menu);
    assert_eq!(root.len(), 1);
    assert_eq!(root[0].label.as_deref(), Some("Edit"));
}

#[test]
fn separators_are_inert_nodes_without_set_position() {
    let mut m = Md3ContextMenu::new(vec![
        Md3MenuItem::new("a", "A"),
        Md3MenuItem::separator(),
        Md3MenuItem::new("b", "B"),
    ]);
    m.show(20.0, 20.0);
    let q = A11yQuery::of_widget(&m, m.bounds());
    let seps = q.by_role(AccessibilityRole::Separator);
    assert_eq!(seps.len(), 1);
    assert!(!seps[0].is_focusable);
    assert_eq!(seps[0].pos_in_set, None);
    assert_eq!(seps[0].set_size, None);
}

#[test]
fn menu_item_positions_skip_separators() {
    let mut m = Md3ContextMenu::new(vec![
        Md3MenuItem::new("a", "A"),
        Md3MenuItem::separator(),
        Md3MenuItem::new("b", "B"),
        Md3MenuItem::new("c", "C"),
    ]);
    m.show(20.0, 20.0);
    let q = A11yQuery::of_widget(&m, m.bounds());
    let mut items: Vec<(Option<usize>, Option<usize>)> = q
        .by_role(AccessibilityRole::MenuItem)
        .iter()
        .map(|n| (n.pos_in_set, n.set_size))
        .collect();
    items.sort();
    assert_eq!(
        items,
        vec![(Some(1), Some(3)), (Some(2), Some(3)), (Some(3), Some(3))]
    );
}

#[test]
fn shortcut_item_exposes_description_and_key_shortcuts() {
    let mut m = Md3ContextMenu::new(vec![
        Md3MenuItem::new("copy", "Copy").with_shortcut("Ctrl+C")
    ]);
    m.show(20.0, 20.0);
    let q = A11yQuery::of_widget(&m, m.bounds());
    let node = q.by_label("Copy").expect("item node");
    assert_eq!(node.description.as_deref(), Some("Ctrl+C"));
    assert_eq!(node.key_shortcuts.as_deref(), Some("Ctrl+C"));
}

#[test]
fn disabled_item_is_reported_as_disabled() {
    let mut m = Md3ContextMenu::new(vec![Md3MenuItem::new("x", "Unavailable").disabled()]);
    m.show(20.0, 20.0);
    let q = A11yQuery::of_widget(&m, m.bounds());
    assert!(q.by_label("Unavailable").expect("node").is_disabled);
}

#[test]
fn checkbox_and_radio_items_expose_their_roles_and_toggled_state() {
    let mut m = Md3ContextMenu::new(vec![
        Md3MenuItem::checkbox("grade", "Grid", true),
        Md3MenuItem::radio("p", "Small", false),
    ]);
    m.show(20.0, 20.0);
    let q = A11yQuery::of_widget(&m, m.bounds());
    let check = q.by_role(AccessibilityRole::MenuItemCheckBox);
    assert_eq!(check.len(), 1);
    assert_eq!(check[0].toggled, Some(AccessibleToggled::True));
    let radio = q.by_role(AccessibilityRole::MenuItemRadio);
    assert_eq!(radio.len(), 1);
    assert_eq!(radio[0].toggled, Some(AccessibleToggled::False));
}

#[test]
fn submenu_item_is_a_popup_collapsed_then_expanded_with_a_labelled_menu() {
    let mut m = Md3ContextMenu::new(vec![
        Md3MenuItem::new("plano", "Plan"),
        Md3MenuItem::new("mais", "More").with_submenu(vec![Md3MenuItem::new("x", "X")]),
    ]);
    m.show(20.0, 20.0);
    std_layout(&mut m, W).expect("layout");
    focus(&mut m);
    let q = A11yQuery::of_widget(&m, m.bounds());
    let mais = q.by_label("More").expect("More item");
    assert_eq!(mais.has_popup, Some(AccessibleHasPopup::Menu));
    assert_eq!(mais.expanded, Some(false), "closed at the start");

    for _ in 0..4 {
        if m.hovered_index() == Some(1) {
            break;
        }
        press(&mut m, DOWN);
    }
    assert_eq!(m.hovered_index(), Some(1), "\"More\" lit");
    press(&mut m, RIGHT);

    let q = A11yQuery::of_widget(&m, m.bounds());
    let mais = q.by_label("More").expect("More item");
    assert_eq!(mais.expanded, Some(true), "open");
    let menus = q.by_role(AccessibilityRole::Menu);
    assert_eq!(menus.len(), 2, "root and submenu");
    assert!(
        menus.iter().any(|n| n.label.as_deref() == Some("More")),
        "submenu labeled by the parent item"
    );
}

#[test]
fn menu_button_controls_its_menu_node_labelled_with_the_button_label() {
    let mut b = Md3MenuButton::new(
        "Options",
        vec![
            Md3MenuItem::new("copiar", "Copy"),
            Md3MenuItem::new("colar", "Paste"),
        ],
    );
    std_layout(&mut b, W).expect("layout");
    focus(&mut b);
    press(&mut b, ENTER);
    assert!(b.is_open());

    let mut root: Box<dyn Widget> = Box::new(b);
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);

    let button = q
        .by_role(AccessibilityRole::Button)
        .first()
        .copied()
        .expect("button node");
    assert_eq!(button.has_popup, Some(AccessibleHasPopup::Menu));
    assert_eq!(button.expanded, Some(true));
    let menu = q
        .by_role(AccessibilityRole::Menu)
        .first()
        .copied()
        .expect("Menu node");
    assert!(
        button.controls.contains(&menu.id),
        "the button controls the Menu"
    );
    assert_eq!(menu.label.as_deref(), Some("Options"));
}

// ------------------------------------------------------------ idleness

#[test]
fn menu_button_is_idle_once_settled_after_open_and_after_close() {
    let mut b = Md3MenuButton::new("Options", vec![Md3MenuItem::new("a", "A")]);
    std_layout(&mut b, W).expect("layout");
    focus(&mut b);
    press(&mut b, ENTER);
    assert!(settle(&mut b).is_some(), "the opening reveal settles");
    assert!(!b.tick(0.016), "open and settled is idle");

    press(&mut b, ESCAPE);
    assert!(!b.is_open());
    assert!(settle(&mut b).is_some(), "the closing animation settles");
    assert!(!b.tick(0.016), "closed and settled is idle");
}

#[test]
fn menu_button_with_reduced_motion_settles_within_the_short_fade_after_open() {
    let mut b = Md3MenuButton::new("Options", vec![Md3MenuItem::new("a", "A")]);
    b.set_reduced_motion(true);
    std_layout(&mut b, W).expect("layout");
    focus(&mut b);
    press(&mut b, ENTER);
    // Reduced motion is a short fade (0.15 s), not a jump.
    b.tick(0.016);
    b.tick(0.2);
    assert!(
        !b.tick(0.016),
        "reduced motion settles within the short fade"
    );
}
