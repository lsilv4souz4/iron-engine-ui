//! Anchored positioning (`Anchored`), `PopupHost` and submenus.
//! Consumers: `Md3ContextMenu::place_in` (equivalence with the earlier
//! placement rule, kept below as the reference), `Md3MenuButton` over
//! `PopupHost`, `Md3TooltipBox` with `TOOLTIP` and submenus in the context menu.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::anchored::{Anchored, PhysicalSide};
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3MenuButton, Md3TooltipBox, POPUP_DISMISS_Z, POPUP_Z, PopupHost, TooltipContent,
};

fn items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("copy", "Copy"),
        Md3MenuItem::new("paste", "Paste").disabled(),
        Md3MenuItem::new("clear", "Clear"),
    ]
}

fn nested() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("new", "New"),
        Md3MenuItem::new("export", "Export").with_submenu(vec![
            Md3MenuItem::new("pdf", "PDF"),
            Md3MenuItem::new("png", "PNG").disabled(),
            Md3MenuItem::new("more", "More").with_submenu(vec![
                Md3MenuItem::new("svg", "SVG"),
                Md3MenuItem::new("webp", "WebP"),
            ]),
        ]),
        Md3MenuItem::new("quit", "Quit"),
    ]
}

fn press(menu: &mut dyn Widget, code: KeyCode) -> EventResponse {
    menu.handle_event(&key(code.vk()), LayoutRect::default())
}

/// The earlier placement rule, kept verbatim as the reference, inside the
/// window margin every anchored popup keeps since 0.2.2.
fn reference_place(menu: &Md3ContextMenu, anchor: LayoutRect, viewport: LayoutRect) -> LayoutRect {
    let viewport = Anchored::usable_viewport(viewport);
    let mut m = menu.clone();
    // Same width measurement as before (the widest item or the minimum).
    let mut probe = menu.clone();
    probe.place_in(
        LayoutRect::default(),
        LayoutRect::new(0.0, 0.0, 1.0e6, 1.0e6),
    );
    let width = probe.width().min(viewport.width.max(0.0));
    m.set_width(width);
    m.set_max_height(Some(viewport.height.max(0.0)));
    m.set_x(anchor.x.clamp(
        viewport.x,
        (viewport.x + viewport.width - width).max(viewport.x),
    ));
    let height = m.bounds().height;
    let below = anchor.y + anchor.height + 4.0;
    let y = if below + height <= viewport.y + viewport.height {
        below
    } else {
        anchor.y - height - 4.0
    };
    m.set_y(y.clamp(
        viewport.y,
        (viewport.y + viewport.height - height).max(viewport.y),
    ));
    m.bounds()
}

#[test]
fn place_in_delegates_to_anchored_menu_and_matches_the_r8_rule() {
    // revision_6_menu_progress (window corner), revision_8_states_a11y (point
    // anchor near the bottom right) and a grid of anchors and viewports.
    let mut cases = vec![
        (
            LayoutRect::new(210.0, 200.0, 30.0, 40.0),
            LayoutRect::new(0.0, 0.0, 240.0, 240.0),
        ),
        (
            LayoutRect::new(390.0, 290.0, 0.0, 0.0),
            LayoutRect::new(0.0, 0.0, 400.0, 300.0),
        ),
        (
            LayoutRect::new(0.0, 0.0, 80.0, 40.0),
            LayoutRect::new(0.0, 0.0, 240.0, 240.0),
        ),
    ];
    for x in [0.0, 50.0, 180.0, 300.0] {
        for y in [0.0, 60.0, 150.0, 260.0] {
            for view in [
                LayoutRect::new(0.0, 0.0, 320.0, 300.0),
                LayoutRect::new(20.0, 10.0, 140.0, 90.0),
            ] {
                cases.push((LayoutRect::new(x, y, 64.0, 32.0), view));
            }
        }
    }
    for list in [items(), nested()] {
        let menu = Md3ContextMenu::new(list);
        for (anchor, viewport) in &cases {
            let mut placed = menu.clone();
            placed.place_in(*anchor, *viewport);
            let expected = reference_place(&menu, *anchor, *viewport);
            assert_eq!(
                placed.bounds(),
                expected,
                "anchor {anchor:?} in {viewport:?}"
            );
            // And the rule itself is Anchored::MENU.
            let p = Anchored::MENU.resolve(
                *anchor,
                (placed.width(), placed.bounds().height),
                *viewport,
                false,
            );
            assert_eq!((p.rect.x, p.rect.y), (placed.x(), placed.y()));
        }
    }
}

#[test]
fn right_opens_a_submenu_left_closes_it_and_a_child_choice_closes_everything() -> Result<(), String>
{
    let mut menu = Md3ContextMenu::new(nested());
    menu.show(0.0, 0.0);
    menu.place_in(
        LayoutRect::new(10.0, 10.0, 0.0, 0.0),
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
    );
    press(&mut menu, KeyCode::ArrowDown);
    press(&mut menu, KeyCode::ArrowDown);
    assert_eq!(menu.hovered_index(), Some(1));
    assert_eq!(
        press(&mut menu, KeyCode::ArrowRight),
        EventResponse::Consumed
    );
    let (parent, sub) = menu.open_submenu_ref().ok_or("submenu")?;
    assert_eq!(parent, 1);
    assert_eq!(
        sub.hovered_index(),
        Some(0),
        "keyboard opening lights the first child"
    );
    // The submenu sits at the end side of its item, top aligned.
    let item = menu.item_rect(1);
    assert!((sub.bounds().x - (item.x + item.width)).abs() < 0.01);
    let mut rects = Vec::new();
    menu.popup_rects(&mut rects);
    assert_eq!(rects.len(), 2);

    // Down skips the disabled PNG; Right opens the third level.
    press(&mut menu, KeyCode::ArrowDown);
    assert_eq!(
        menu.open_submenu_ref().map(|(_, s)| s.hovered_index()),
        Some(Some(2))
    );
    press(&mut menu, KeyCode::ArrowRight);
    rects.clear();
    menu.popup_rects(&mut rects);
    assert_eq!(rects.len(), 3);
    // Left closes only the deepest level; Escape too.
    press(&mut menu, KeyCode::ArrowLeft);
    rects.clear();
    menu.popup_rects(&mut rects);
    assert_eq!(rects.len(), 2);
    press(&mut menu, KeyCode::Escape);
    assert!(menu.is_open() && menu.open_submenu_ref().is_none());

    // Enter on a child selects it and closes the whole menu.
    press(&mut menu, KeyCode::Enter);
    press(&mut menu, KeyCode::Enter);
    assert_eq!(menu.take_selected().as_deref(), Some("pdf"));
    assert!(!menu.is_open());
    Ok(())
}

#[test]
fn hover_opens_and_moving_to_a_plain_item_closes_the_submenu_in_rtl_too() {
    for rtl in [false, true] {
        let mut menu = Md3ContextMenu::new(nested());
        menu.set_rtl(rtl);
        menu.show(0.0, 0.0);
        menu.place_in(
            LayoutRect::new(400.0, 10.0, 0.0, 0.0),
            LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        );
        let (x, y) = center(menu.item_rect(1));
        menu.handle_event(&DomEvent::pointer_move(x, y), menu.bounds());
        let sub = menu.open_submenu_ref().map(|(_, s)| s.bounds());
        let sub = sub.unwrap_or_default();
        if rtl {
            assert!(
                sub.x + sub.width <= menu.x() + 0.01,
                "RTL opens to the left: {sub:?} menu {:?}",
                menu.bounds()
            );
            assert_eq!(
                press(&mut menu, KeyCode::ArrowRight),
                EventResponse::Consumed
            );
        } else {
            assert!(sub.x >= menu.x() + menu.width() - 0.01);
            assert_eq!(
                press(&mut menu, KeyCode::ArrowLeft),
                EventResponse::Consumed
            );
        }
        assert!(menu.open_submenu_ref().is_none());
        menu.handle_event(&DomEvent::pointer_move(x, y), menu.bounds());
        let (qx, qy) = center(menu.item_rect(2));
        menu.handle_event(&DomEvent::pointer_move(qx, qy), menu.bounds());
        assert!(menu.open_submenu_ref().is_none());
    }
}

fn open_menu_button() -> Result<(Box<dyn Widget>, Frame), String> {
    let mut root: Box<dyn Widget> = Box::new(Md3MenuButton::new("File", nested()));
    let frame = Frame::draw(&mut root, 400.0, 300.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("trigger box")?;
    root.handle_event(&key(KeyCode::Enter.vk()), rect);
    let frame = Frame::draw(&mut root, 400.0, 300.0);
    Ok((root, frame))
}

#[test]
fn menu_button_hosts_the_menu_with_dismiss_and_popup_hit_layers() -> Result<(), String> {
    let (mut root, frame) = open_menu_button()?;
    assert!(root.has_open_popup());
    let dismiss: Vec<_> = frame
        .hits
        .iter()
        .filter(|h| h.z_layer == POPUP_DISMISS_Z)
        .collect();
    assert_eq!(dismiss.len(), 1);
    assert_eq!(dismiss[0].rect, LayoutRect::new(0.0, 0.0, 400.0, 300.0));
    assert_eq!(
        frame.hits.iter().filter(|h| h.z_layer == POPUP_Z).count(),
        1
    );

    // Open the submenu by keyboard: the popup now has two hit rectangles.
    let rect = frame.boxes.get(&root.id()).copied().ok_or("trigger box")?;
    root.handle_event(&key(KeyCode::ArrowDown.vk()), rect);
    root.handle_event(&key(KeyCode::ArrowRight.vk()), rect);
    let frame = Frame::draw(&mut root, 400.0, 300.0);
    assert_eq!(
        frame.hits.iter().filter(|h| h.z_layer == POPUP_Z).count(),
        2
    );
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    let pdf = a11y.by_label("PDF").ok_or("submenu item node")?;
    assert_eq!(pdf.role, AccessibilityRole::MenuItem);
    let active = a11y.active_descendant_of(root.id()).ok_or("active")?;
    assert_eq!(active.label.as_deref(), Some("PDF"));

    // Escape closes the submenu first, then the menu.
    root.handle_event(&key(KeyCode::Escape.vk()), rect);
    assert!(root.has_open_popup());
    root.handle_event(&key(KeyCode::Escape.vk()), rect);
    assert!(!root.has_open_popup());
    Ok(())
}

#[test]
fn popup_host_is_transparent_and_restores_focus_and_traps_tab() -> Result<(), String> {
    let button = Md3Button::new("Open", ButtonVariant::Filled);
    let button_id = button.id();
    let mut host = PopupHost::new(button, Md3ContextMenu::new(items())).with_trap(true);
    assert_eq!(host.id(), button_id, "the wrapper reports the anchor's id");
    let anchor = LayoutRect::new(20.0, 20.0, 100.0, 40.0);
    let viewport = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    let mut hits = Vec::new();
    host.popup_hit_boxes(anchor, viewport, &mut hits);
    assert!(hits.is_empty(), "closed: no overlay hit boxes");

    host.handle_event(&DomEvent::new(DomEventKind::Focus), anchor);
    host.open();
    assert!(host.has_open_popup());
    host.popup_hit_boxes(anchor, viewport, &mut hits);
    assert_eq!(hits.len(), 2);
    assert_eq!(
        host.handle_event(&key(KeyCode::Tab.vk()), anchor),
        EventResponse::Consumed
    );
    assert!(host.is_open(), "Tab is trapped");
    host.handle_event(&key(KeyCode::Escape.vk()), anchor);
    assert!(!host.is_open());
    assert_eq!(host.take_focus_restore(), Some(button_id));

    // Light dismiss: a press outside the popup and the anchor closes it.
    host.open();
    host.handle_event(&DomEvent::pointer_down(390.0, 290.0, 0), viewport);
    assert!(!host.is_open());
    Ok(())
}

#[test]
fn tooltip_box_places_its_tip_with_the_tooltip_preset() {
    let tip = Md3TooltipBox::new(
        Md3Button::new("Save", ButtonVariant::Text),
        TooltipContent::plain("Saves the file"),
    );
    let viewport = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    for anchor in [
        LayoutRect::new(150.0, 150.0, 80.0, 40.0),
        LayoutRect::new(150.0, 2.0, 80.0, 40.0),
        LayoutRect::new(380.0, 150.0, 20.0, 40.0),
    ] {
        let rect = tip.tooltip_rect(anchor, viewport);
        let p = Anchored::TOOLTIP.resolve(anchor, (rect.width, rect.height), viewport, false);
        assert_eq!(rect, p.rect);
        assert_eq!(p.side == PhysicalSide::Bottom, anchor.y < 10.0);
    }
}

/// The host paints and hit-tests the popup it placed for the paint
/// (the real one by reference, or one kept copy). After every kind of change
/// (open, hover, a submenu, keys, items through `popup_mut`, new metrics at
/// layout, another viewport, close and fade) what it draws and hit-tests
/// equals a popup placed from scratch for the same anchor and viewport.
#[test]
fn the_placed_popup_matches_one_placed_from_scratch() -> Result<(), String> {
    use iron_engine_ui::core::metrics::{UiDensity, UiMetrics};
    use iron_engine_ui::core::theme::ThemeManager;
    use iron_engine_ui::css::values::CssContext;
    use iron_engine_ui::layout::LayoutEngine;
    type Host = PopupHost<Md3Button, Md3ContextMenu>;
    let theme = ThemeManager::default();
    let anchor = LayoutRect::new(40.0, 30.0, 80.0, 40.0);
    let check = |host: &Host, clip: LayoutRect, step: &str| {
        let (mut prims, mut text, mut hits) = (Vec::new(), Vec::new(), Vec::new());
        host.paint_popup(anchor, clip, &theme, &mut prims);
        host.paint_popup_text(anchor, clip, &theme, &mut text);
        host.popup_hit_boxes(anchor, clip, &mut hits);
        let (mut want_prims, mut want_text, mut want_rects) = (Vec::new(), Vec::new(), Vec::new());
        let placed = host.placed(anchor, clip);
        if host.visible() {
            placed.render_popup(clip, &theme, &mut want_prims);
            placed.render_popup_text(clip, &theme, &mut want_text);
        }
        if host.is_open() {
            placed.popup_rects(&mut want_rects);
        }
        let rects: Vec<LayoutRect> = hits
            .iter()
            .filter(|h| h.z_layer == POPUP_Z)
            .map(|h| h.rect)
            .collect();
        let want_rects: Vec<LayoutRect> = want_rects.iter().map(|r| r.intersect(clip)).collect();
        assert_eq!(
            format!("{prims:?}"),
            format!("{want_prims:?}"),
            "{step}: paint"
        );
        assert_eq!(
            format!("{text:?}"),
            format!("{want_text:?}"),
            "{step}: text"
        );
        assert_eq!(rects, want_rects, "{step}: hit boxes");
    };
    let mut clip = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let mut host: Host = PopupHost::new(
        Md3Button::new("Menu", ButtonVariant::Text),
        Md3ContextMenu::new(nested()),
    );
    check(&host, clip, "closed");
    host.open();
    check(&host, clip, "open");
    check(&host, clip, "open, painted again");
    let centre = |host: &Host, clip: LayoutRect, i: usize| {
        let r = host.placed(anchor, clip).item_rect(i);
        DomEvent::with_coords(
            DomEventKind::PointerMove {
                x: r.x + r.width * 0.5,
                y: r.y + r.height * 0.5,
            },
            r.x + r.width * 0.5,
            r.y + r.height * 0.5,
        )
    };
    let event = centre(&host, clip, 0);
    host.route_event(&event, anchor);
    check(&host, clip, "hover");
    let event = centre(&host, clip, 1);
    host.route_event(&event, anchor);
    check(&host, clip, "submenu");
    host.route_event(&key(KeyCode::ArrowDown.vk()), anchor);
    check(&host, clip, "key");
    host.popup_mut().set_items(items());
    check(&host, clip, "new items");
    let metrics = UiMetrics::new(1.25, UiDensity::Compact).map_err(|e| format!("{e:?}"))?;
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(800.0, 600.0).with_ui_metrics(metrics);
    let _ = host.layout(&mut engine, &ctx);
    check(&host, clip, "new metrics");
    clip = LayoutRect::new(0.0, 0.0, 300.0, 120.0);
    check(&host, clip, "smaller viewport");
    let event = centre(&host, clip, 2);
    host.route_event(&event, anchor);
    check(&host, clip, "hover in the smaller viewport");
    for _ in 0..3 {
        host.tick_reveal(0.016);
    }
    host.close();
    host.tick_reveal(0.016);
    assert!(host.visible(), "fading out");
    check(&host, clip, "fading out");
    Ok(())
}
