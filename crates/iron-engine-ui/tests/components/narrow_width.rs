//! What components do with less width than they want: a label takes the
//! padding and the icon's place before it is cut, a row of actions wraps, and
//! an icon never gives its box to the text beside it.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    BreadcrumbItem, ButtonGroupItem, ButtonGroupVariant, Md3Breadcrumb, Md3ButtonGroup,
    Md3EmptyState, Md3Icon, Md3InlineAlert, Md3NavigationBar, Md3SegmentedButton, NavDestination,
    NavigationBarStyle, SegmentedButtonMode, SegmentedButtonSegment,
};
use md3_icons::Md3IconPaths;

fn texts(w: &mut dyn Widget, width: f32) -> Result<Vec<String>, String> {
    let r = std_layout(w, width)?;
    Ok(paint(w, r)
        .1
        .into_iter()
        .map(|t| t.text.to_string())
        .collect())
}

fn boxes_of(root: &mut Box<dyn Widget>, width: f32) -> LayoutBoxes {
    let mut boxes = LayoutBoxes::default();
    let _ = render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(width, 800.0),
        &ThemeManager::default(),
        width,
        800.0,
        &mut RenderOutput::new(
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut boxes,
        ),
    );
    boxes
}

fn ids<T: 'static>(w: &dyn Widget, out: &mut Vec<WidgetId>) {
    if w.as_any().is::<T>() {
        out.push(w.id());
    }
    for child in w.children() {
        ids::<T>(child.as_ref(), out);
    }
}

fn rects<T: 'static>(root: &dyn Widget, boxes: &LayoutBoxes) -> Vec<LayoutRect> {
    let mut found = Vec::new();
    ids::<T>(root, &mut found);
    found
        .iter()
        .filter_map(|id| boxes.get(id).copied())
        .collect()
}

#[test]
fn an_icon_keeps_its_box_beside_a_long_text() {
    let mut root: Box<dyn Widget> = Box::new(Md3InlineAlert::new(
        iron_engine_ui::widgets::Severity::Info,
        "A message long enough to take three or four lines of a narrow window",
    ));
    let boxes = boxes_of(&mut root, 240.0);
    let icons = rects::<Md3Icon>(root.as_ref(), &boxes);
    let words = rects::<Md3Text>(root.as_ref(), &boxes);
    assert!(icons[0].width >= 20.0, "{:?}", icons[0]);
    assert!(
        words[0].x >= icons[0].x + icons[0].width + 8.0,
        "{:?} {:?}",
        icons[0],
        words[0]
    );
}

#[test]
fn the_actions_of_an_empty_state_wrap() {
    let mut root: Box<dyn Widget> = Box::new(
        Md3EmptyState::new("No files")
            .with_primary_action("Create a new file", || {})
            .with_secondary_action("Import from a folder", || {}),
    );
    let boxes = boxes_of(&mut root, 240.0);
    let buttons = rects::<Md3Button>(root.as_ref(), &boxes);
    assert_eq!(buttons.len(), 2);
    assert!(
        buttons[1].y >= buttons[0].y + buttons[0].height,
        "{buttons:?}"
    );
    assert!(buttons.iter().all(|b| b.x >= 0.0 && b.x + b.width <= 240.0));
}

#[test]
fn a_squeezed_segment_gives_up_the_icon_before_the_label() -> Result<(), String> {
    let group = || {
        Md3SegmentedButton::new(
            "Sample",
            ["Landscape", "Badge", "Sunset"]
                .map(SegmentedButtonSegment::new)
                .into(),
            SegmentedButtonMode::Single,
        )
        .map(|g| g.with_selected_indices(vec![0]))
        .map_err(|e| e.to_string())
    };
    let narrow = texts(&mut group()?, 240.0)?;
    assert!(narrow.iter().any(|t| t == "Landscape"), "{narrow:?}");
    let count = |width| -> Result<usize, String> {
        let mut g = group()?;
        let r = std_layout(&mut g, width)?;
        let (shapes, words) = paint(&g, r);
        Ok(shapes.len() + words.len())
    };
    assert!(
        count(240.0)? < count(480.0)?,
        "the check mark shows with room"
    );
    Ok(())
}

#[test]
fn a_button_group_a_little_too_wide_keeps_its_labels() -> Result<(), String> {
    let labels = ["Day", "Week", "Month", "Year"];
    let mut group = Md3ButtonGroup::new(
        "Period",
        labels.map(ButtonGroupItem::text).into(),
        ButtonGroupVariant::Connected,
    );
    let found = texts(&mut group, 264.0)?;
    for label in labels {
        assert!(found.iter().any(|t| t == label), "{label}: {found:?}");
    }
    Ok(())
}

#[test]
fn a_long_current_page_ends_in_an_ellipsis_and_keeps_its_name() -> Result<(), String> {
    let name = "Menu bar and command palette of the whole application";
    let mut trail =
        Md3Breadcrumb::new(vec![BreadcrumbItem::new("Home"), BreadcrumbItem::new(name)]);
    let r = std_layout(&mut trail, 260.0)?;
    let drawn = paint(&trail, r).1;
    assert!(
        drawn
            .iter()
            .any(|t| t.text.starts_with("Menu") && t.text.ends_with('…')),
        "{:?}",
        drawn.iter().map(|t| t.text.to_string()).collect::<Vec<_>>()
    );
    assert!(A11yQuery::of_widget(&trail, r)
        .by_role(AccessibilityRole::Link)
        .iter()
        .any(|n| n.label.as_deref() == Some(name)
            && n.bounds.x + n.bounds.width <= r.x + r.width + 0.5));
    Ok(())
}

#[test]
fn a_narrow_bar_puts_the_labels_under_the_icons() -> Result<(), String> {
    let mut bar = Md3NavigationBar::new(
        "Main",
        ["Home", "Favorites", "Alerts", "Profile"]
            .map(|l| NavDestination::new(l, Md3IconPaths::HOME))
            .into(),
    )
    .with_bar_style(NavigationBarStyle::IconStart);
    let found = texts(&mut bar, 264.0)?;
    assert!(found.iter().any(|t| t == "Favorites"), "{found:?}");
    Ok(())
}
