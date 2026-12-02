//! Item groups in RTL. Horizontal arrows mirror (Left advances,
//! Right goes back) in radio, segments, button group, split button, toolbars
//! and breadcrumb; vertical arrows and Home/End do not change. LTR keeps the
//! old behavior.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::core::theme::{TextDirection, ThemeManager};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Toolbar, ToolbarItem, ToolbarSlot};

const W: f32 = 800.0;
const H: f32 = 120.0;

/// Draws `root` with the theme's text direction (the layout receives the context).
fn draw(mut root: Box<dyn Widget>, direction: TextDirection, height: f32) -> Box<dyn Widget> {
    let mut theme = ThemeManager::default();
    theme.set_text_direction(direction);
    let _ = Frame::draw_with(&mut root, W, height, &theme);
    root
}

fn rect(height: f32) -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, height)
}

fn press(root: &mut Box<dyn Widget>, code: KeyCode) {
    root.handle_event(&key(code.vk()), rect(H));
}

fn focus(root: &mut Box<dyn Widget>) {
    root.handle_event(&DomEvent::new(DomEventKind::Focus), rect(H));
}

fn get<T: 'static>(root: &dyn Widget) -> Result<&T, String> {
    root.as_any()
        .downcast_ref::<T>()
        .ok_or_else(|| "tipo de widget inesperado".to_string())
}

fn segments() -> Vec<SegmentedButtonSegment> {
    ["Day", "Week", "Month"]
        .into_iter()
        .map(SegmentedButtonSegment::new)
        .collect()
}

fn group_items() -> Vec<ButtonGroupItem> {
    ["One", "Two", "Three"]
        .into_iter()
        .map(ButtonGroupItem::text)
        .collect()
}

#[test]
fn rtl_radio_group_horizontal_arrows_mirror_and_vertical_do_not() -> Result<(), String> {
    let group = || {
        Md3RadioGroup::new(
            "Escolha",
            ["A", "B", "C"],
            RadioGroupController::new(Some(0)),
        )
    };
    let mut rtl = draw(Box::new(group()), TextDirection::Rtl, H);
    focus(&mut rtl);
    press(&mut rtl, KeyCode::ArrowLeft);
    assert_eq!(
        get::<Md3RadioGroup>(rtl.as_ref())?.focus_index(),
        1,
        "RTL: Left advances"
    );
    press(&mut rtl, KeyCode::ArrowRight);
    assert_eq!(
        get::<Md3RadioGroup>(rtl.as_ref())?.focus_index(),
        0,
        "RTL: Direita volta"
    );
    press(&mut rtl, KeyCode::ArrowDown);
    assert_eq!(
        get::<Md3RadioGroup>(rtl.as_ref())?.focus_index(),
        1,
        "RTL: Baixo inalterado"
    );

    let mut ltr = draw(Box::new(group()), TextDirection::Ltr, H);
    focus(&mut ltr);
    press(&mut ltr, KeyCode::ArrowRight);
    assert_eq!(
        get::<Md3RadioGroup>(ltr.as_ref())?.focus_index(),
        1,
        "LTR: Right advances"
    );
    press(&mut ltr, KeyCode::ArrowLeft);
    assert_eq!(
        get::<Md3RadioGroup>(ltr.as_ref())?.focus_index(),
        0,
        "LTR: Esquerda volta"
    );
    Ok(())
}

#[test]
fn rtl_segmented_button_arrows_mirror() -> Result<(), String> {
    let make = || -> Result<Md3SegmentedButton, String> {
        Md3SegmentedButton::new("Period", segments(), SegmentedButtonMode::Single)
            .map_err(|e| e.to_string())
    };
    let mut rtl = draw(Box::new(make()?), TextDirection::Rtl, H);
    focus(&mut rtl);
    let start = get::<Md3SegmentedButton>(rtl.as_ref())?.focus_index();
    press(&mut rtl, KeyCode::ArrowLeft);
    assert_eq!(
        get::<Md3SegmentedButton>(rtl.as_ref())?.focus_index(),
        (start + 1) % 3,
        "RTL: Left advances"
    );

    let mut ltr = draw(Box::new(make()?), TextDirection::Ltr, H);
    focus(&mut ltr);
    let start = get::<Md3SegmentedButton>(ltr.as_ref())?.focus_index();
    press(&mut ltr, KeyCode::ArrowRight);
    assert_eq!(
        get::<Md3SegmentedButton>(ltr.as_ref())?.focus_index(),
        (start + 1) % 3,
        "LTR: Right advances"
    );
    Ok(())
}

#[test]
fn rtl_button_group_arrows_mirror() -> Result<(), String> {
    let make = || Md3ButtonGroup::new("Actions", group_items(), ButtonGroupVariant::Standard);
    let mut rtl = draw(Box::new(make()), TextDirection::Rtl, H);
    focus(&mut rtl);
    let start = get::<Md3ButtonGroup>(rtl.as_ref())?.focus_index();
    press(&mut rtl, KeyCode::ArrowRight);
    assert_eq!(
        get::<Md3ButtonGroup>(rtl.as_ref())?.focus_index(),
        (start + 2) % 3,
        "RTL: Direita volta"
    );

    let mut ltr = draw(Box::new(make()), TextDirection::Ltr, H);
    focus(&mut ltr);
    let start = get::<Md3ButtonGroup>(ltr.as_ref())?.focus_index();
    press(&mut ltr, KeyCode::ArrowRight);
    assert_eq!(
        get::<Md3ButtonGroup>(ltr.as_ref())?.focus_index(),
        (start + 1) % 3,
        "LTR: Right advances"
    );
    Ok(())
}

#[test]
fn rtl_split_button_arrows_mirror_halves() -> Result<(), String> {
    // Enter activates the focused half: the trailing one opens the menu, the leading one clicks.
    let run = |direction: TextDirection| -> Result<(u32, u32), String> {
        let clicks = Rc::new(Cell::new(0_u32));
        let toggles = Rc::new(Cell::new(0_u32));
        let (c, t) = (clicks.clone(), toggles.clone());
        let split = Md3SplitButton::new("Save", "More options")
            .with_on_click(move || c.set(c.get() + 1))
            .with_on_menu_toggle(move |_| t.set(t.get() + 1));
        let mut root = draw(Box::new(split), direction, H);
        focus(&mut root);
        press(&mut root, KeyCode::ArrowLeft);
        press(&mut root, KeyCode::Enter);
        Ok((clicks.get(), toggles.get()))
    };
    assert_eq!(
        run(TextDirection::Rtl)?,
        (0, 1),
        "RTL: Esquerda vai à metade traseira"
    );
    assert_eq!(
        run(TextDirection::Ltr)?,
        (1, 0),
        "LTR: Left stays on the leading half"
    );
    Ok(())
}

#[test]
fn rtl_toolbar_arrows_mirror() -> Result<(), String> {
    let make = || {
        Md3Toolbar::new("Formatting").with_items(
            ToolbarSlot::Start,
            vec![
                ToolbarItem::button("Negrito"),
                ToolbarItem::button("Italic"),
                ToolbarItem::button("Sublinhado"),
            ],
        )
    };
    let mut rtl = draw(Box::new(make()), TextDirection::Rtl, H);
    focus(&mut rtl);
    let start = get::<Md3Toolbar>(rtl.as_ref())?.focus_index();
    press(&mut rtl, KeyCode::ArrowLeft);
    assert_eq!(
        get::<Md3Toolbar>(rtl.as_ref())?.focus_index(),
        (start + 1) % 3,
        "RTL: Left advances"
    );

    let mut ltr = draw(Box::new(make()), TextDirection::Ltr, H);
    focus(&mut ltr);
    let start = get::<Md3Toolbar>(ltr.as_ref())?.focus_index();
    press(&mut ltr, KeyCode::ArrowRight);
    assert_eq!(
        get::<Md3Toolbar>(ltr.as_ref())?.focus_index(),
        (start + 1) % 3,
        "LTR: Right advances"
    );
    Ok(())
}

#[test]
fn rtl_floating_toolbar_arrows_mirror_and_vertical_does_not() -> Result<(), String> {
    let make = |orientation: ToolbarOrientation| {
        Md3FloatingToolbar::new(
            "Edit",
            vec![
                ToolbarAction::new("Copiar", "content_copy"),
                ToolbarAction::new("Colar", "content_paste"),
                ToolbarAction::new("Recortar", "content_cut"),
            ],
        )
        .with_orientation(orientation)
    };
    let mut rtl = draw(
        Box::new(make(ToolbarOrientation::Horizontal)),
        TextDirection::Rtl,
        H,
    );
    focus(&mut rtl);
    let start = get::<Md3FloatingToolbar>(rtl.as_ref())?.focus_index();
    press(&mut rtl, KeyCode::ArrowLeft);
    assert_eq!(
        get::<Md3FloatingToolbar>(rtl.as_ref())?.focus_index(),
        (start + 1) % 3,
        "RTL: Left advances"
    );

    let mut ltr = draw(
        Box::new(make(ToolbarOrientation::Horizontal)),
        TextDirection::Ltr,
        H,
    );
    focus(&mut ltr);
    let start = get::<Md3FloatingToolbar>(ltr.as_ref())?.focus_index();
    press(&mut ltr, KeyCode::ArrowRight);
    assert_eq!(
        get::<Md3FloatingToolbar>(ltr.as_ref())?.focus_index(),
        (start + 1) % 3,
        "LTR: Right advances"
    );

    let mut vertical = draw(
        Box::new(make(ToolbarOrientation::Vertical)),
        TextDirection::Rtl,
        400.0,
    );
    focus(&mut vertical);
    let start = get::<Md3FloatingToolbar>(vertical.as_ref())?.focus_index();
    press(&mut vertical, KeyCode::ArrowDown);
    assert_eq!(
        get::<Md3FloatingToolbar>(vertical.as_ref())?.focus_index(),
        (start + 1) % 3,
        "vertical RTL: Down advances"
    );
    Ok(())
}

#[test]
fn rtl_breadcrumb_arrows_mirror() -> Result<(), String> {
    let make = || {
        Md3Breadcrumb::new(vec![
            BreadcrumbItem::new("Home"),
            BreadcrumbItem::new("Clientes"),
            BreadcrumbItem::new("Contrato"),
        ])
    };
    // Label of the focused link (active_descendant of the navigation).
    let active = |root: &dyn Widget| -> Result<Option<String>, String> {
        let q = A11yQuery::of_widget(root, rect(H));
        let owner = q
            .by_role(AccessibilityRole::Navigation)
            .first()
            .map(|n| n.id)
            .ok_or_else(|| "no navigation".to_string())?;
        Ok(q.active_descendant_of(owner).and_then(|n| n.label.clone()))
    };

    let mut rtl = draw(Box::new(make()), TextDirection::Rtl, H);
    focus(&mut rtl);
    assert_eq!(active(rtl.as_ref())?.as_deref(), Some("Home"));
    press(&mut rtl, KeyCode::ArrowLeft);
    assert_eq!(
        active(rtl.as_ref())?.as_deref(),
        Some("Clientes"),
        "RTL: Left advances"
    );
    press(&mut rtl, KeyCode::ArrowRight);
    assert_eq!(
        active(rtl.as_ref())?.as_deref(),
        Some("Home"),
        "RTL: Direita volta"
    );

    let mut ltr = draw(Box::new(make()), TextDirection::Ltr, H);
    focus(&mut ltr);
    press(&mut ltr, KeyCode::ArrowRight);
    assert_eq!(
        active(ltr.as_ref())?.as_deref(),
        Some("Clientes"),
        "LTR: Right advances"
    );
    press(&mut ltr, KeyCode::ArrowLeft);
    assert_eq!(
        active(ltr.as_ref())?.as_deref(),
        Some("Home"),
        "LTR: Esquerda volta"
    );
    Ok(())
}

/// The breadcrumb trail runs from the right in RTL (first
/// item at the right edge, current page at the left); LTR is unchanged.
#[test]
fn rtl_breadcrumb_mirrors_its_order() -> Result<(), String> {
    let make = || {
        Md3Breadcrumb::new(vec![
            BreadcrumbItem::new("Home"),
            BreadcrumbItem::new("Clientes"),
            BreadcrumbItem::new("Contrato"),
        ])
    };
    let bounds = |root: &dyn Widget, label: &str| -> Result<LayoutRect, String> {
        A11yQuery::of_widget(root, rect(H))
            .by_label(label)
            .map(|n| n.bounds)
            .ok_or_else(|| format!("no item {label}"))
    };
    let ltr = draw(Box::new(make()), TextDirection::Ltr, H);
    let first = bounds(ltr.as_ref(), "Home")?;
    let last = bounds(ltr.as_ref(), "Contrato")?;
    assert!(first.x < 1.0 && first.x < last.x, "LTR: {first:?} {last:?}");

    let rtl = draw(Box::new(make()), TextDirection::Rtl, H);
    let first = bounds(rtl.as_ref(), "Home")?;
    let last = bounds(rtl.as_ref(), "Contrato")?;
    assert!(
        (first.x + first.width - W).abs() < 1.0,
        "RTL: the first item ends at the right edge: {first:?}"
    );
    assert!(
        last.x < first.x,
        "RTL: the current page is at the left: {last:?}"
    );
    Ok(())
}
