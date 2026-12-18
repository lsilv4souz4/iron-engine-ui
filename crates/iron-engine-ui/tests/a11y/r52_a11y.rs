//! What the controls tell assistive technology: the scroll view's
//! offsets and page actions, activatable rows of a virtual list, the
//! autocomplete's visible list, unbounded number fields, tooltips, badges
//! and the menu button's keyboard opening.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::support::*;
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::core::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibleNode, SemanticAction,
};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{match_range, Md3Autocomplete, Suggestion, SuggestionSource};
use iron_engine_ui::window::web_bridge::dispatch_semantic_action;
use std::cell::Cell;
use std::rc::Rc;

const W: f32 = 400.0;
const H: f32 = 300.0;

fn tree_of(root: &mut Box<dyn Widget>) -> AccessibilityTree {
    let frame = Frame::draw(root, W, H);
    AccessibilityTree::build_from_tree(root.as_ref(), &frame.boxes)
}

fn act(root: &mut Box<dyn Widget>, action: &SemanticAction) -> bool {
    let frame = Frame::draw(root, W, H);
    let mut manager = InteractionManager::default();
    dispatch_semantic_action(action, root, &mut manager, &frame.hits, &frame.boxes)
}

fn node(tree: &AccessibilityTree, id: WidgetId) -> &AccessibleNode {
    tree.nodes.get(&id).expect("node in the tree")
}

fn buttons(count: usize) -> FlexContainer {
    let mut col = FlexContainer::col();
    for i in 0..count {
        col.add_child(Md3Button::new(format!("Case {i}"), ButtonVariant::Text));
    }
    col
}

#[test]
fn a_scroll_view_publishes_its_offsets_and_pages_down_on_the_scroll_action() {
    let view = Md3ScrollView::new(buttons(40));
    let id = view.id();
    let mut root: Box<dyn Widget> = Box::new(view);
    for _ in 0..2 {
        let _ = Frame::draw(&mut root, W, H);
    }
    let tree = tree_of(&mut root);
    let scroll = node(&tree, id)
        .scroll
        .expect("the view publishes its scroll");
    assert_eq!(scroll.y, 0.0);
    assert!(scroll.y_max > H, "the range reaches the end: {scroll:?}");
    assert!(
        !act(&mut root, &SemanticAction::ScrollUp(id)),
        "nothing above"
    );
    assert!(act(&mut root, &SemanticAction::ScrollDown(id)));
    for _ in 0..120 {
        let _ = iron_engine_ui::core::widget::tick_child(root.as_mut(), 1.0 / 60.0);
    }
    let _ = Frame::draw(&mut root, W, H);
    let offset = root
        .downcast_ref::<Md3ScrollView>()
        .map(Md3ScrollView::scroll_offset)
        .unwrap();
    assert!(offset > 0.0, "ScrollDown scrolled the view: {offset}");
    let tree = tree_of(&mut root);
    assert_eq!(node(&tree, id).scroll.map(|s| s.y), Some(offset));
}

#[test]
fn scroll_into_view_reveals_a_row_out_of_sight() {
    let col = buttons(40);
    let last = col.children().last().map(|c| c.id()).unwrap();
    let mut root: Box<dyn Widget> = Box::new(Md3ScrollView::new(col));
    for _ in 0..2 {
        let _ = Frame::draw(&mut root, W, H);
    }
    assert!(act(&mut root, &SemanticAction::ScrollIntoView(last)));
    for _ in 0..3 {
        let _ = Frame::draw(&mut root, W, H);
        for _ in 0..60 {
            let _ = iron_engine_ui::core::widget::tick_child(root.as_mut(), 1.0 / 60.0);
        }
    }
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&last).copied().unwrap();
    assert!(
        rect.y >= 0.0 && rect.y + rect.height <= H + 0.5,
        "the last row is in sight: {rect:?}"
    );
}

struct Rows;

impl VirtualItemProvider for Rows {
    fn len(&self) -> usize {
        100
    }
    fn key(&self, index: usize) -> u64 {
        index as u64 + 1
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        Box::new(Md3Text::new(format!("Case {index}")))
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Case {index}")
    }
}

#[test]
fn the_rows_of_a_virtual_list_with_on_activate_take_the_activate_action() {
    let activated = Rc::new(Cell::new(None));
    let seen = activated.clone();
    let list = VirtualList::new(Rows, ItemExtent::Fixed(40.0))
        .with_height(H)
        .with_on_activate(move |i| seen.set(Some(i)));
    let mut root: Box<dyn Widget> = Box::new(list);
    let tree = tree_of(&mut root);
    let row = tree
        .nodes
        .values()
        .filter(|n| n.pos_in_set == Some(3))
        .map(|n| n.id)
        .next()
        .expect("row 3");
    assert!(node(&tree, row).activates(), "the row is activatable");
    assert!(act(&mut root, &SemanticAction::Click(row)));
    assert_eq!(activated.get(), Some(2));
    // Without the callback the rows are not.
    let mut plain: Box<dyn Widget> =
        Box::new(VirtualList::new(Rows, ItemExtent::Fixed(40.0)).with_height(H));
    let tree = tree_of(&mut plain);
    assert!(tree
        .nodes
        .values()
        .filter(|n| n.pos_in_set.is_some())
        .all(|n| !n.activates()));
}

#[test]
fn the_autocomplete_publishes_the_visible_rows_in_a_listbox_it_controls() {
    let source = SuggestionSource::sync(|q| {
        (0..30)
            .map(|i| format!("b Case {i}"))
            .filter(|c| match_range(c, q).is_some())
            .map(Suggestion::new)
            .collect()
    });
    let mut a = Md3Autocomplete::new("Case Country")
        .with_delay_ms(0)
        .with_source(source);
    let r = std_layout(&mut a, 320.0).unwrap();
    a.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("b"));
    assert!(a.is_open());
    let nodes = a.virtual_accessibility_nodes(r);
    let options: Vec<_> = nodes
        .iter()
        .filter(|n| n.role == AccessibilityRole::ListBoxOption)
        .collect();
    assert!(
        !options.is_empty() && options.len() < 30,
        "only the visible window: {}",
        options.len()
    );
    assert!(options.iter().all(|o| o.set_size == Some(30)));
    let listbox = nodes
        .iter()
        .find(|n| n.role == AccessibilityRole::ListBox)
        .expect("a ListBox container");
    let ids: Vec<_> = options.iter().map(|o| o.id).collect();
    let combo = a.accessibility_node(r).unwrap();
    assert_eq!(combo.controls, vec![listbox.id], "the combobox controls it");
    // The tree nests the options in the list box, the list box under the
    // combobox (the APG pattern).
    let q = A11yQuery::of_widget(&a, r);
    q.assert_tree_valid().unwrap();
    assert_eq!(
        q.tree.children[&listbox.id], ids,
        "the list holds the options"
    );
    assert!(q.tree.children[&a.id()].contains(&listbox.id));
}

#[test]
fn an_unbounded_number_field_publishes_no_bounds() {
    let field = Md3NumberField::new("Case Quantity", 3.0);
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 80.0);
    let range = field.accessibility_node(rect).unwrap().range.unwrap();
    assert_eq!((range.min_bound(), range.max_bound()), (None, None));
    let bounded = Md3NumberField::new("Case Quantity", 3.0).with_range(0.0, 10.0);
    let range = bounded.accessibility_node(rect).unwrap().range.unwrap();
    assert_eq!(
        (range.min_bound(), range.max_bound()),
        (Some(0.0), Some(10.0))
    );
    #[cfg(feature = "native-accessibility")]
    {
        use iron_engine_ui::core::native_accessibility::AccessKitExt;
        let mut root: Box<dyn Widget> = Box::new(field);
        let tree = tree_of(&mut root);
        let update = tree.to_accesskit(1.0).unwrap();
        let spin = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::SpinButton)
            .map(|(_, n)| n)
            .unwrap();
        assert_eq!(spin.numeric_value(), Some(3.0));
        assert_eq!(
            (spin.min_numeric_value(), spin.max_numeric_value()),
            (None, None)
        );
    }
}

#[test]
fn tooltips_describe_their_anchors_and_a_shown_one_is_a_node() {
    let button = Md3IconButton::new(md3_icons::Md3IconPaths::SEARCH, "Case Search")
        .with_tooltip("Case Search in project");
    let rect = LayoutRect::new(0.0, 0.0, 48.0, 48.0);
    let node = button.accessibility_node(rect).unwrap();
    assert_eq!(node.description.as_deref(), Some("Case Search in project"));
    let same = Md3IconButton::new(md3_icons::Md3IconPaths::SEARCH, "Case Search")
        .with_tooltip("Case Search");
    assert_eq!(same.accessibility_node(rect).unwrap().description, None);

    let menu = Md3MenuButton::new("Case More", vec![Md3MenuItem::new("a", "Case One")])
        .with_tooltip("Case More actions");
    let node = menu.accessibility_node(rect).unwrap();
    assert_eq!(node.description.as_deref(), Some("Case More actions"));

    let mut tip = Md3Tooltip::new("Case Hint");
    assert!(tip.accessibility_node(rect).is_none(), "hidden: no node");
    tip.show_at(10.0, 10.0);
    let node = tip.accessibility_node(rect).unwrap();
    assert_eq!(node.role, AccessibilityRole::Tooltip);
    assert_eq!(node.label.as_deref(), Some("Case Hint"));
}

#[test]
fn a_count_badge_announces_its_count() {
    let rect = LayoutRect::new(0.0, 0.0, 24.0, 16.0);
    let badge = Md3Badge::count_default(1234);
    let node = badge.accessibility_node(rect).unwrap();
    assert_eq!(node.label.as_deref(), Some("1234"));
    assert!(Md3Badge::dot_default().accessibility_node(rect).is_none());
}

fn menu_items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::separator(),
        Md3MenuItem::new("a", "Case One"),
        Md3MenuItem::new("b", "Case Two"),
        Md3MenuItem::new("c", "Case Three").disabled(),
        Md3MenuItem::separator(),
    ]
}

#[test]
fn the_menu_button_opens_on_the_first_or_last_focusable_item() {
    for (code, expected) in [
        (DOWN, Some("Case One")),
        (UP, Some("Case Two")),
        (ENTER, Some("Case One")),
    ] {
        let mut menu = Md3MenuButton::new("Case More", menu_items());
        let rect = std_layout(&mut menu, 320.0).unwrap();
        menu.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        menu.handle_event(&key(code), rect);
        assert!(menu.is_open(), "key {code} opens");
        let active = menu.accessibility_node(rect).unwrap().active_descendant;
        let lit = menu
            .virtual_accessibility_nodes(rect)
            .into_iter()
            .find(|n| Some(n.id) == active)
            .and_then(|n| n.label);
        assert_eq!(lit.as_deref(), expected, "key {code}");
    }
}
