//! What scrolls without an `Md3ScrollView` around it: a container whose
//! content overflows, the carousel and a sheet partly below the window tell
//! assistive technology how far they go and obey its scroll actions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::support::*;
use iron_engine_ui::core::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibilityTreeBuild, AccessibleScroll, SemanticAction,
};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::core::keyboard::vk;
use iron_engine_ui::core::theme::TextDirection;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CarouselController, Md3BottomSheet, Md3Carousel, SheetController, SheetState,
};
use iron_engine_ui::window::web_bridge::dispatch_semantic_action;

const W: f32 = 400.0;
const H: f32 = 300.0;

fn buttons(count: usize) -> FlexContainer {
    let mut col = FlexContainer::col();
    for i in 0..count {
        let mut slot = FlexContainer::col();
        slot.style.flex_shrink = 0.0;
        slot.add_child(Md3Button::new(format!("Case {i}"), ButtonVariant::Text));
        col.add_child(slot);
    }
    col
}

/// `child` in a window of `W` by `H`.
fn window(child: FlexContainer) -> (WidgetId, Box<dyn Widget>) {
    let id = child.id();
    let mut root = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(W))
            .with_height(CssValue::Dp(H)),
    );
    let mut child = child;
    child.style.height = CssValue::Dp(H);
    root.add_child(child);
    (id, Box::new(root))
}

fn tree_of(root: &mut Box<dyn Widget>) -> AccessibilityTree {
    for _ in 0..2 {
        let _ = Frame::draw(root, W, H);
        for _ in 0..120 {
            let _ = iron_engine_ui::core::widget::tick_child(root.as_mut(), 1.0 / 60.0);
        }
    }
    let frame = Frame::draw(root, W, H);
    AccessibilityTree::build_from_tree(root.as_ref(), &frame.boxes)
}

fn act(root: &mut Box<dyn Widget>, action: &SemanticAction) -> bool {
    let frame = Frame::draw(root, W, H);
    let mut manager = InteractionManager::default();
    dispatch_semantic_action(action, root, &mut manager, &frame.hits, &frame.boxes)
}

fn scroll_of(tree: &AccessibilityTree, id: WidgetId) -> Option<AccessibleScroll> {
    tree.nodes.get(&id).and_then(|n| n.scroll)
}

#[test]
fn an_overflowing_container_publishes_its_range_and_obeys_the_scroll_actions() {
    let (id, mut root) = window(buttons(40));
    let tree = tree_of(&mut root);
    assert_eq!(tree.nodes[&id].role, AccessibilityRole::Group);
    assert!(!tree.nodes[&id].is_focusable, "no new Tab stop");
    let scroll = scroll_of(&tree, id).expect("a range");
    assert_eq!((scroll.x_max, scroll.y), (0.0, 0.0));
    assert!(scroll.y_max > H, "the range reaches the end: {scroll:?}");
    assert!(!act(&mut root, &SemanticAction::ScrollUp(id)), "at the top");
    assert!(act(&mut root, &SemanticAction::ScrollDown(id)));
    let down = scroll_of(&tree_of(&mut root), id).expect("a range").y;
    assert!(down > 0.0, "{down}");
    assert!(act(&mut root, &SemanticAction::ScrollUp(id)));
    assert_eq!(scroll_of(&tree_of(&mut root), id).map(|s| s.y), Some(0.0));
}

#[test]
fn a_container_whose_content_fits_stays_out_of_the_tree() {
    let (id, mut root) = window(buttons(2));
    let tree = tree_of(&mut root);
    assert!(!tree.nodes.contains_key(&id));
    assert!(tree.nodes.values().all(|n| n.scroll.is_none()));
}

#[test]
fn a_container_brings_a_child_out_of_sight_into_view() {
    let content = buttons(40);
    let last = content.children()[39].children()[0].id();
    let (id, mut root) = window(content);
    let _ = tree_of(&mut root);
    assert!(act(&mut root, &SemanticAction::ScrollIntoView(last)));
    let tree = tree_of(&mut root);
    let bounds = tree.nodes[&last].bounds;
    assert!(
        bounds.y >= -0.5 && bounds.y + bounds.height <= H + 0.5,
        "{bounds:?}"
    );
    assert!(scroll_of(&tree, id).is_some_and(|s| s.y > 0.0));
}

fn carousel(controller: &CarouselController, pages: usize) -> Md3Carousel {
    let pages = (0..pages)
        .map(|i| {
            Box::new(Md3Button::new(format!("Page {i}"), ButtonVariant::Text)) as Box<dyn Widget>
        })
        .collect();
    Md3Carousel::new(pages, controller.clone()).with_page_width(200.0)
}

#[test]
fn the_carousel_publishes_its_pages_as_a_scroll_range() {
    let controller = CarouselController::default();
    let carousel = carousel(&controller, 5);
    let id = carousel.id();
    let mut col = FlexContainer::col();
    col.add_child(carousel);
    let (_, mut root) = window(col);
    let first = scroll_of(&tree_of(&mut root), id).expect("a range");
    assert!(first.x == 0.0 && first.x_max > 4.0 * 200.0, "{first:?}");
    assert!(
        !act(&mut root, &SemanticAction::ScrollUp(id)),
        "nothing before the first page"
    );
    assert!(act(&mut root, &SemanticAction::ScrollDown(id)));
    let second = scroll_of(&tree_of(&mut root), id).expect("a range");
    assert!((second.x - first.x_max / 4.0).abs() < 0.5, "{second:?}");
}

/// In RTL the first page is at the right end of the range, and the way back to
/// the left is the way on.
#[test]
fn the_scroll_range_of_the_carousel_is_mirrored_in_rtl() {
    let controller = CarouselController::default();
    let mut carousel = carousel(&controller, 5);
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(W, H).with_direction(TextDirection::Rtl);
    let node = carousel.layout(&mut engine, &ctx);
    engine.compute_layout(node, W, H).unwrap();
    let rect = LayoutRect::new(0.0, 0.0, W, H);
    let range = |c: &Md3Carousel| c.accessibility_node(rect).and_then(|n| n.scroll).unwrap();
    let first = range(&carousel);
    assert!(first.x_max > 0.0 && first.x == first.x_max, "{first:?}");
    let page = |c: &mut Md3Carousel, code| c.handle_event(&key(code), rect);
    assert_eq!(page(&mut carousel, vk::PageDown), EventResponse::Ignored);
    assert_eq!(page(&mut carousel, vk::PageUp), EventResponse::Consumed);
    assert_eq!(controller.selected(), 1);
}

#[test]
fn a_carousel_of_one_page_has_no_range() {
    let controller = CarouselController::default();
    let carousel = carousel(&controller, 1);
    let id = carousel.id();
    let mut col = FlexContainer::col();
    col.add_child(carousel);
    let (_, mut root) = window(col);
    assert_eq!(scroll_of(&tree_of(&mut root), id), None);
}

/// The panel of a standard sheet is a sibling of the page, and what of it is
/// below the window is a scroll range that a scroll action opens.
#[test]
fn a_standard_sheet_is_a_panel_beside_the_page_with_the_rest_as_its_range() {
    let controller = SheetController::with_state(SheetState::Partial);
    let page = Md3Button::new("Page", ButtonVariant::Text);
    let page_id = page.id();
    let mut content = buttons(20);
    content.style.flex_shrink = 0.0;
    let sheet = Md3BottomSheet::standard(page, content, controller.clone()).with_title("Details");
    let handle = sheet.handle_id();
    let mut root: Box<dyn Widget> = Box::new(sheet);
    let query = A11yQuery::from_tree(tree_of(&mut root));
    let panel = query.parent_of(handle).expect("the panel").id;
    let node = &query.tree.nodes[&panel];
    assert_eq!(node.role, AccessibilityRole::Group);
    assert_eq!(node.label.as_deref(), Some("Details"));
    assert_ne!(
        query.parent_of(page_id).map(|n| n.id),
        Some(panel),
        "the page is not inside the sheet"
    );
    let scroll = node.scroll.expect("the rest of the content");
    assert!(scroll.y_max > 0.0, "{scroll:?}");
    assert!(act(&mut root, &SemanticAction::ScrollDown(panel)));
    assert_eq!(controller.state(), SheetState::Expanded);
}

/// Bringing a control below the window into sight opens the sheet; one that
/// already shows leaves it as it is.
#[test]
fn revealing_a_control_below_the_window_raises_the_sheet() {
    let controller = SheetController::with_state(SheetState::Partial);
    let mut content = FlexContainer::col();
    content.style.flex_shrink = 0.0;
    let mut ids = Vec::new();
    for i in 0..20 {
        let button = Md3Button::new(format!("Case {i}"), ButtonVariant::Text);
        ids.push(button.id());
        content.add_child(button);
    }
    let page = Md3Button::new("Page", ButtonVariant::Text);
    let mut root: Box<dyn Widget> =
        Box::new(Md3BottomSheet::standard(page, content, controller.clone()));
    tree_of(&mut root);
    assert!(act(&mut root, &SemanticAction::ScrollIntoView(ids[0])));
    assert_eq!(controller.state(), SheetState::Partial);
    assert!(act(&mut root, &SemanticAction::ScrollIntoView(ids[19])));
    assert_eq!(controller.state(), SheetState::Expanded);
}
