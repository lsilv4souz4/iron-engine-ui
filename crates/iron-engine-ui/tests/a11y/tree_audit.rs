//! The audit over the trees of real components: what scrolls, which nodes are
//! parts of one component and what a viewport cuts must not read as defects.

use iron_engine_core::inspector::{
    audit, audit_scene, audit_tree, AuditConfig, AuditReport, MarkKind, Rule, SceneSamples,
    Snapshot,
};
use iron_engine_ui::{
    core::{
        accessibility::{AccessibilityTree, AccessibilityTreeBuild},
        interaction::WidgetHitBox,
        widget::RenderOutput,
    },
    layout::LayoutEngine,
    prelude::*,
    widgets::{
        rich_text::{Md3Markdown, Md3MarkdownEditor},
        IconButtonVariant, Md3IconButton, Md3RangeSlider, Md3Stepper, Md3VirtualList,
        SliderOrientation, Step, StepperMode, StepperOrientation, TabsDensity,
    },
};

const W: f32 = 800.0;
const H: f32 = 600.0;

fn frame(root: &mut Box<dyn Widget>) -> (AccessibilityTree, SceneSamples) {
    let (mut p, mut t, mut op, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut hits: Vec<WidgetHitBox> = Vec::new();
    let mut boxes = LayoutBoxes::default();
    let theme = ThemeManager::default();
    render_widget_tree(
        root,
        &mut LayoutEngine::default(),
        &CssContext::new(W, H),
        &theme,
        W,
        H,
        &mut RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes),
    );
    let base = theme.scheme().surface.to_linear_f32_rgba();
    let samples = SceneSamples::from_scene([&p, &op], [&t, &ot], [base[0], base[1], base[2]]);
    let tree = AccessibilityTree::build_from_tree_with_hits(root.as_ref(), &boxes, &hits);
    (tree, samples)
}

/// The rule fires on the bare rectangles of `root` and not on its tree.
fn cleared(name: &str, rule: Rule, mut root: Box<dyn Widget>) {
    // The second frame has the scroll extents measured in the first.
    frame(&mut root);
    let (tree, samples) = frame(&mut root);
    let config = AuditConfig::default();
    let bare: AuditReport = audit(&Snapshot::capture(&tree), config);
    assert!(
        bare.has(rule),
        "{name}: nothing to clear\n{}",
        bare.to_text()
    );
    let report = audit_tree(&tree, Some(&samples), config);
    assert!(!report.has(rule), "{name}: {}", report.to_text());
}

fn column(children: Vec<Box<dyn Widget>>) -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style.width = CssValue::Percent(100.0);
    col.style.flex_shrink = 0.0;
    for child in children {
        col.add_child_box(child);
    }
    col
}

#[test]
fn a_vertical_stepper_with_a_button_in_its_first_step_keeps_the_focus_order() {
    let button = Md3Button::new("Continue", ButtonVariant::Tonal);
    let steps = vec![
        Step::new("Account").with_content(button),
        Step::new("Address"),
        Step::new("Review"),
    ];
    let stepper = Md3Stepper::new("Export", steps)
        .with_mode(StepperMode::Free)
        .with_orientation(StepperOrientation::Vertical);
    cleared("stepper", Rule::FocusOrder, Box::new(stepper));
}

#[test]
fn a_vertical_range_keeps_the_order_of_its_values() {
    let range = Md3RangeSlider::new("Window", 0.0, 100.0, (30.0, 70.0))
        .with_orientation(SliderOrientation::Vertical);
    cleared("range", Rule::FocusOrder, Box::new(range));
}

/// The links at the end of a long preview come before the control under the
/// editor, though their boxes lie below it until focus scrolls to them.
#[test]
fn a_long_preview_keeps_the_focus_order() {
    let mut text = "Paragraph.\n\n".repeat(60);
    text.push_str("See the [guide](https://example.org) or ask.\n");
    let editor = Md3MarkdownEditor::new(&text).with_height(200.0);
    let after = Md3Markdown::new("Read [this](https://example.org) too.");
    let page = column(vec![Box::new(editor), Box::new(after)]);
    cleared("preview", Rule::FocusOrder, Box::new(page));
}

#[test]
fn scrolled_content_stays_inside_its_scroll_area() {
    let build = |offset: f32| -> Box<dyn Widget> {
        let buttons = (0..40).map(|i| {
            let button = Md3Button::new(format!("Button {i}"), ButtonVariant::Filled);
            Box::new(button) as Box<dyn Widget>
        });
        let mut view = Md3ScrollView::new(column(buttons.collect()));
        view.scroll_to(offset);
        Box::new(view)
    };
    for offset in [0.0, 300.0, 100_000.0] {
        cleared("scroll view", Rule::OutsideParent, build(offset));
    }
}

/// The last row a list shows is cut by its edge, and is no small target.
#[test]
fn a_row_cut_by_its_list_is_not_small() {
    let list = Md3VirtualList::from_labels(50, |i| format!("Item {i}")).with_height(188.0);
    cleared("list", Rule::SmallTarget, Box::new(list));
}

/// Compact tabs are 36 dp tall; a finger gets 48 dp of each tab and of its X.
#[test]
fn compact_tabs_and_their_close_buttons_have_a_finger_area() {
    let items = ["a.rs", "b.rs", "c.rs"].map(|name| TabItem::new(name).with_closable(true));
    let tabs = Md3Tabs::new("Files", items.to_vec(), TabsVariant::Primary)
        .with_density(TabsDensity::Compact);
    cleared("tabs", Rule::SmallTarget, Box::new(tabs));
}

/// Icons are measured on the button and the thumb they are drawn on, and the
/// pale outline of a button with a readable icon is no defect.
#[test]
fn icons_and_outlines_that_read_well_are_no_finding() {
    for variant in [IconButtonVariant::Filled, IconButtonVariant::Outlined] {
        let icon = md3_icons::Md3IconPaths::DELETE;
        let mut root: Box<dyn Widget> =
            Box::new(Md3IconButton::new(icon, "Delete").with_variant(variant));
        let (tree, samples) = frame(&mut root);
        assert!(!samples.marks.is_empty(), "{variant:?}: nothing drawn");
        let config = AuditConfig::default();
        let report = audit_tree(&tree, Some(&samples), config);
        let text = report.to_text();
        assert!(!report.has(Rule::LowContrastNonText), "{variant:?}: {text}");
        if variant == IconButtonVariant::Outlined {
            let bare = audit_scene(&Snapshot::capture(&tree), &samples, config);
            assert!(bare.has(Rule::LowContrastNonText), "the outline is pale");
        }
    }
}

/// The check mark of a switch that is on lies on the thumb, not on the track.
#[test]
fn the_icon_of_a_switch_is_measured_on_its_thumb() {
    let on = Md3Switch::new(true)
        .with_label("Notifications")
        .with_selected_thumb_icon(md3_icons::Md3IconPaths::DELETE);
    let (_, samples) = frame(&mut (Box::new(on) as Box<dyn Widget>));
    let icons: Vec<_> = samples
        .marks
        .iter()
        .filter(|m| m.kind == MarkKind::Icon)
        .collect();
    assert_eq!(icons.len(), 1);
    let report = audit_scene(&Snapshot::default(), &samples, AuditConfig::default());
    let text = report.to_text();
    assert!(!text.contains("icon has a contrast"), "{text}");
}
