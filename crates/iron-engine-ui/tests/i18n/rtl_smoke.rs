//! RTL smoke test of the mirrored groups. Each group is
//! drawn with the RTL text direction: layout does not panic, painting
//! produces primitives or text and the semantic tree is not empty. Where RTL
//! mirrors the horizontal arrows, Left advances. The full behavior tests
//! (LTR and RTL) live in `revision_10_rtl_groups`,
//! `revision_10_rtl_menus` and `revision_10_rtl_ranges`.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::theme::{TextDirection, ThemeManager};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3MenuBar, Md3Toolbar, MenuModel, ToolbarItem, ToolbarSlot};

const W: f32 = 800.0;
const H: f32 = 120.0;

fn bounds() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

/// Layout of a widget with the RTL direction in the context (as the host does).
fn layout_rtl(w: &mut dyn Widget, width: f32) -> Result<LayoutRect, String> {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(width, 800.0).with_direction(TextDirection::Rtl);
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, width, 800.0)
        .map_err(|e| e.to_string())?;
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or_else(|| "missing layout".to_string())
}

/// Draws a root with the theme in RTL and returns the frame and the root.
fn draw_rtl(mut root: Box<dyn Widget>) -> (Box<dyn Widget>, Frame) {
    let mut theme = ThemeManager::default();
    theme.set_text_direction(TextDirection::Rtl);
    let frame = Frame::draw_with(&mut root, W, H, &theme);
    (root, frame)
}

fn focus(root: &mut dyn Widget) {
    root.handle_event(&DomEvent::new(DomEventKind::Focus), bounds());
}

fn press_left(root: &mut dyn Widget) {
    root.handle_event(&key(LEFT), bounds());
}

fn non_empty_tree(root: &dyn Widget, frame: &Frame) -> Result<(), String> {
    let query = A11yQuery::of_frame(root, frame);
    query.assert_tree_valid()?;
    if query.tree.nodes.is_empty() {
        return Err("empty semantic tree in RTL".to_string());
    }
    Ok(())
}

fn painted(frame: &Frame) -> Result<(), String> {
    if frame.instances.is_empty() && frame.text.is_empty() {
        return Err("nada pintado em RTL".to_string());
    }
    Ok(())
}

fn get<T: 'static>(root: &dyn Widget) -> Result<&T, String> {
    root.as_any()
        .downcast_ref::<T>()
        .ok_or_else(|| "tipo de widget inesperado".to_string())
}

#[test]
fn rtl_tabs_smoke() -> Result<(), String> {
    let mut tabs = Md3Tabs::new(
        "Abas",
        vec![TabItem::new("A"), TabItem::new("B"), TabItem::new("C")],
        TabsVariant::Primary,
    )
    .with_selected(1);
    let rect = layout_rtl(&mut tabs, 480.0)?;
    let (prims, text) = paint(&tabs, rect);
    if prims.is_empty() && text.is_empty() {
        return Err("abas: nada pintado em RTL".to_string());
    }
    let query = A11yQuery::of_widget(&tabs, rect);
    query.assert_tree_valid()?;
    if query.tree.nodes.is_empty() {
        return Err("tabs: empty semantic tree".to_string());
    }
    tabs.handle_event(&key(LEFT), rect);
    if tabs.selected() != 2 {
        return Err(format!("RTL: Left should advance, got {}", tabs.selected()));
    }
    Ok(())
}

#[test]
fn rtl_carousel_smoke() -> Result<(), String> {
    let pages: Vec<Box<dyn Widget>> = (0..4)
        .map(|i| Box::new(Md3Text::new(format!("Page {i}"))) as Box<dyn Widget>)
        .collect();
    let controller = CarouselController::default();
    let carousel = Md3Carousel::new(pages, controller.clone());
    let area = LayoutRect::new(0.0, 0.0, 320.0, 200.0);
    let (mut root, frame) = draw_rtl(Box::new(carousel));
    painted(&frame)?;
    non_empty_tree(root.as_ref(), &frame)?;
    controller.select(1);
    root.handle_event(&key(LEFT), area);
    if controller.selected() != 2 {
        return Err(format!(
            "RTL: Left should advance, got {}",
            controller.selected()
        ));
    }
    Ok(())
}

#[test]
fn rtl_slider_smoke() -> Result<(), String> {
    let mut slider = Md3Slider::new("Volume", 0.0, 100.0, 25.0);
    let rect = layout_rtl(&mut slider, 320.0)?;
    let (prims, text) = paint(&slider, rect);
    if prims.is_empty() && text.is_empty() {
        return Err("slider: nada pintado em RTL".to_string());
    }
    let query = A11yQuery::of_widget(&slider, rect);
    query.assert_tree_valid()?;
    if query.tree.nodes.is_empty() {
        return Err("slider: empty semantic tree".to_string());
    }
    slider.handle_event(&key(LEFT), rect);
    if slider.value() != 26.0 {
        return Err(format!(
            "RTL: Esquerda deveria aumentar, veio {}",
            slider.value()
        ));
    }
    Ok(())
}

#[test]
fn rtl_rating_smoke() -> Result<(), String> {
    let mut rating = Md3Rating::new("Rating", 0.0);
    let rect = layout_rtl(&mut rating, 320.0)?;
    let (prims, text) = paint(&rating, rect);
    if prims.is_empty() && text.is_empty() {
        return Err("rating: nothing painted in RTL".to_string());
    }
    let query = A11yQuery::of_widget(&rating, rect);
    query.assert_tree_valid()?;
    if query.tree.nodes.is_empty() {
        return Err("rating: empty semantic tree".to_string());
    }
    rating.handle_event(&key(LEFT), rect);
    if rating.value() != 1.0 {
        return Err(format!(
            "RTL: Esquerda deveria aumentar, veio {}",
            rating.value()
        ));
    }
    Ok(())
}

#[test]
fn rtl_breadcrumb_smoke() -> Result<(), String> {
    let breadcrumb = Md3Breadcrumb::new(vec![
        BreadcrumbItem::new("Home"),
        BreadcrumbItem::new("Clientes"),
        BreadcrumbItem::new("Contrato"),
    ]);
    let (mut root, frame) = draw_rtl(Box::new(breadcrumb));
    painted(&frame)?;
    non_empty_tree(root.as_ref(), &frame)?;
    focus(root.as_mut());
    press_left(root.as_mut());
    let query = A11yQuery::of_frame(root.as_ref(), &frame);
    let owner = query
        .by_role(AccessibilityRole::Navigation)
        .first()
        .map(|n| n.id)
        .ok_or("breadcrumb: no navigation")?;
    let active = query
        .active_descendant_of(owner)
        .and_then(|n| n.label.clone());
    if active.as_deref() != Some("Clientes") {
        return Err(format!("RTL: Left should advance, got {active:?}"));
    }
    Ok(())
}

#[test]
fn rtl_menubar_smoke() -> Result<(), String> {
    let bar = Md3MenuBar::new(vec![
        MenuModel::new(
            "&Arquivo",
            vec![
                Md3MenuItem::new("new", "&Novo"),
                Md3MenuItem::new("open", "&Abrir"),
            ],
        ),
        MenuModel::new("&Editar", vec![Md3MenuItem::new("undo", "&Desfazer")]),
        MenuModel::new("&Exibir", vec![Md3MenuItem::new("zoom", "&Zoom")]),
    ]);
    let (mut root, frame) = draw_rtl(Box::new(bar));
    painted(&frame)?;
    non_empty_tree(root.as_ref(), &frame)?;
    focus(root.as_mut());
    press_left(root.as_mut());
    let focused = root
        .as_any()
        .downcast_ref::<Md3MenuBar>()
        .ok_or("root is not Md3MenuBar")?
        .focused_title();
    if focused != 1 {
        return Err(format!("RTL: Left should advance, got {focused}"));
    }
    Ok(())
}

#[test]
fn rtl_toolbar_smoke() -> Result<(), String> {
    let toolbar = Md3Toolbar::new("Formatting").with_items(
        ToolbarSlot::Start,
        vec![
            ToolbarItem::button("Negrito"),
            ToolbarItem::button("Italic"),
            ToolbarItem::button("Sublinhado"),
        ],
    );
    let (mut root, frame) = draw_rtl(Box::new(toolbar));
    painted(&frame)?;
    non_empty_tree(root.as_ref(), &frame)?;
    focus(root.as_mut());
    let start = get::<Md3Toolbar>(root.as_ref())?.focus_index();
    press_left(root.as_mut());
    let now = get::<Md3Toolbar>(root.as_ref())?.focus_index();
    if now != (start + 1) % 3 {
        return Err(format!(
            "RTL: Left should advance, went from {start} to {now}"
        ));
    }
    Ok(())
}

#[test]
fn rtl_segmented_and_button_group_smoke() -> Result<(), String> {
    let segments: Vec<SegmentedButtonSegment> = ["Day", "Week", "Month"]
        .into_iter()
        .map(SegmentedButtonSegment::new)
        .collect();
    let segmented = Md3SegmentedButton::new("Period", segments, SegmentedButtonMode::Single)
        .map_err(|e| e.to_string())?;
    let (mut root, frame) = draw_rtl(Box::new(segmented));
    painted(&frame)?;
    non_empty_tree(root.as_ref(), &frame)?;
    focus(root.as_mut());
    let start = get::<Md3SegmentedButton>(root.as_ref())?.focus_index();
    press_left(root.as_mut());
    let now = get::<Md3SegmentedButton>(root.as_ref())?.focus_index();
    if now != (start + 1) % 3 {
        return Err(format!(
            "RTL segments: Left advances, went from {start} to {now}"
        ));
    }

    let group = Md3ButtonGroup::new(
        "Actions",
        ["One", "Two", "Three"]
            .into_iter()
            .map(ButtonGroupItem::text)
            .collect(),
        ButtonGroupVariant::Standard,
    );
    let (mut root, frame) = draw_rtl(Box::new(group));
    painted(&frame)?;
    non_empty_tree(root.as_ref(), &frame)?;
    focus(root.as_mut());
    let start = get::<Md3ButtonGroup>(root.as_ref())?.focus_index();
    press_left(root.as_mut());
    let now = get::<Md3ButtonGroup>(root.as_ref())?.focus_index();
    if now != (start + 1) % 3 {
        return Err(format!(
            "RTL group: Left advances, went from {start} to {now}"
        ));
    }
    Ok(())
}

#[test]
fn rtl_navigation_rail_and_bar_smoke() -> Result<(), String> {
    let destinations = || {
        vec![
            NavDestination::new("Home", "home"),
            NavDestination::new("Busca", "search"),
            NavDestination::new("Perfil", "person"),
        ]
    };
    // The bar and the rail do not mirror the arrows (they navigate on a fixed axis):
    // the smoke test checks only painting and the semantic tree in RTL.
    let mut bar = Md3NavigationBar::new("Principal", destinations());
    bar.select(1);
    let (root, frame) = draw_rtl(Box::new(bar));
    painted(&frame)?;
    non_empty_tree(root.as_ref(), &frame)?;

    let mut rail = Md3NavigationRail::new("Trilho", destinations()).with_menu_button(true);
    rail.set_expanded(true);
    let (root, frame) = draw_rtl(Box::new(rail));
    painted(&frame)?;
    non_empty_tree(root.as_ref(), &frame)?;
    Ok(())
}
