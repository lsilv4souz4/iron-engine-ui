//! `Md3ContextMenu` separators are inert and checkbox
//! and radio items toggle and are drawn.

use crate::support;
use support::*;

use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::MenuItemKind;

fn menu() -> Md3ContextMenu {
    let mut m = Md3ContextMenu::new(vec![
        Md3MenuItem::new("a", "Open"),
        Md3MenuItem::separator(),
        Md3MenuItem::checkbox("grade", "Grid", false),
        Md3MenuItem::separator(),
        Md3MenuItem::radio("p", "Small", true),
        Md3MenuItem::radio("g", "Large", false),
    ]);
    m.show(10.0, 10.0);
    m
}

fn rect(m: &Md3ContextMenu) -> LayoutRect {
    m.bounds()
}

#[test]
fn arrows_and_home_end_skip_separators() {
    let mut m = menu();
    let r = rect(&m);
    m.handle_event(&key(DOWN), r);
    assert_eq!(m.hovered_index(), Some(0));
    m.handle_event(&key(DOWN), r);
    assert_eq!(m.hovered_index(), Some(2), "the arrow skips the separator");
    m.handle_event(&key(UP), r);
    m.handle_event(&key(UP), r);
    assert_eq!(
        m.hovered_index(),
        Some(5),
        "wraps to the end without stopping on a separator"
    );
    for _ in 0..6 {
        m.handle_event(&key(DOWN), r);
        let i = m.hovered_index().unwrap_or(0);
        assert!(
            !m.items()[i].is_separator(),
            "separator {i} was highlighted"
        );
    }
}

#[test]
fn clicking_a_separator_selects_nothing() {
    let mut m = menu();
    let r = rect(&m);
    let (x, y) = center(m.item_rect(1));
    click(&mut m, r, x, y);
    assert_eq!(
        m.take_selected(),
        None,
        "a separator does not select an empty id"
    );
    // Pointer over a separator does not highlight it either.
    m.show(10.0, 10.0);
    m.handle_event(&DomEvent::pointer_move(x, y), r);
    assert_eq!(m.hovered_index(), None);
}

#[test]
fn check_and_radio_items_toggle_on_activation() {
    let mut m = menu();
    let r = rect(&m);
    let (x, y) = center(m.item_rect(2));
    click(&mut m, r, x, y);
    assert_eq!(m.take_selected().as_deref(), Some("grade"));
    assert!(m.items()[2].checked, "the checkbox toggles");
    m.show(10.0, 10.0);
    m.set_hovered_index(Some(5));
    m.handle_event(&key(ENTER), r);
    assert!(
        m.items()[5].checked && !m.items()[4].checked,
        "radio is exclusive"
    );
    assert_eq!(m.items()[5].kind, MenuItemKind::Radio);
}

#[test]
fn checked_items_draw_a_mark() {
    let theme = ThemeManager::default();
    // The mark can be a primitive (no symbol font) or a text command with the
    // symbol "check" (with a font): both are counted.
    let draw_count = |checked: bool| {
        let mut m = Md3ContextMenu::new(vec![Md3MenuItem::checkbox("x", "X", checked)]);
        m.show(10.0, 10.0);
        let mut prims = Vec::new();
        m.render(m.bounds(), m.bounds(), &theme, &mut prims);
        let mut texts = Vec::new();
        m.render_text(m.bounds(), m.bounds(), &theme, &mut texts);
        (prims.len(), texts.len())
    };
    let (up, ut) = draw_count(false);
    let (cp, ct) = draw_count(true);
    assert!(
        cp > up || ct > ut,
        "the selection mark is drawn (primitives {up}->{cp}, texts {ut}->{ct})"
    );
}
