//! Tab targets published to the page host (no keyboard trap, WCAG 2.1.2).
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::{
    core::{
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    layout::LayoutEngine,
    prelude::*,
};

fn draw(root: &mut Box<dyn Widget>) -> (Vec<WidgetHitBox>, LayoutBoxes) {
    let (mut p, mut t, mut o, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(900.0, 700.0),
        &ThemeManager::default(),
        900.0,
        700.0,
        &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
    );
    (hits, boxes)
}

#[test]
fn lone_focusable_widget_has_no_tab_target() {
    let field = Md3TextField::new("Unico");
    let id = field.id();
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(field));
    let (hits, boxes) = draw(&mut root);
    assert_eq!(
        InteractionManager::tab_targets(root.as_ref(), &hits, &boxes, Some(id)),
        (false, false),
        "Tab must be allowed to leave the page"
    );
}

#[test]
fn another_focusable_widget_gives_both_directions_a_target() {
    let field = Md3TextField::new("Um");
    let other = Md3TextField::new("Dois");
    let id = field.id();
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::col().with_child(field).with_child(other));
    let (hits, boxes) = draw(&mut root);
    assert_eq!(
        InteractionManager::tab_targets(root.as_ref(), &hits, &boxes, Some(id)),
        (true, true)
    );
}
