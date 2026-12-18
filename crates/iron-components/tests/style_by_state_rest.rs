//! The resting look of the components that compute their own look: a theme
//! that patches whole groups, with no state patch, changes nothing on them,
//! and what an instance sets at rest shows at rest.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::button_group::{ButtonGroupItem, ButtonGroupVariant, Md3ButtonGroup};
use iron_components::widgets::radio::{Md3RadioButton, Md3RadioGroup, RadioGroupController};
use iron_components::widgets::range_slider::Md3RangeSlider;
use iron_components::widgets::rating::Md3Rating;
use iron_components::widgets::segmented_button::{
    Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment,
};
use iron_components::widgets::slider::Md3Slider;
use iron_components::widgets::stepper::{Md3Stepper, Step};
use iron_components::widgets::toggle_button::{Md3ToggleButton, ToggleButtonVariant};
use iron_components::widgets::{
    BreadcrumbItem, FabMenuItem, Md3Breadcrumb, Md3DatePicker, Md3FabMenu, Md3FloatingToolbar,
    Md3NavigationBar, Md3NavigationDrawer, Md3NavigationRail, Md3OtpField, Md3SearchBar, Md3Tabs,
    Md3TitleBar, Md3Toolbar, NavDestination, TabItem, TabsVariant, ToolbarAction, ToolbarItem,
    ToolbarSlot,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{TextDrawCommand, Widget};
use iron_engine_core::testing::frame;
use md3_design::app_style::{
    BorderRole, FillRole, StatePatch, StyleOverride, SurfaceGroup, SurfacePatch,
};
use md3_design::color::Argb;
use md3_design::tokens::ElevationLevel;
use state_contract::{linear, Make, Stage};

const ICON: &str = "M0 0h24v24H0z";

/// A color no component paints by itself.
const PROBE: Argb = Argb::from_rgb(1, 200, 99);

fn destinations() -> Vec<NavDestination> {
    ["Home", "Search", "Library"]
        .into_iter()
        .map(|label| NavDestination::new(label, ICON))
        .collect()
}

fn segmented() -> Md3SegmentedButton {
    Md3SegmentedButton::new(
        "View",
        vec![
            SegmentedButtonSegment::new("Day"),
            SegmentedButtonSegment::new("Week"),
        ],
        SegmentedButtonMode::Single,
    )
    .expect("two segments")
}

fn group() -> Md3ButtonGroup {
    Md3ButtonGroup::new(
        "Align",
        vec![
            ButtonGroupItem::text("Left"),
            ButtonGroupItem::text("Right"),
        ],
        ButtonGroupVariant::Standard,
    )
}

fn stepper() -> Md3Stepper {
    Md3Stepper::new("Checkout", vec![Step::new("Cart"), Step::new("Address")])
}

/// Every component that computes its own look.
fn own_look_components() -> Vec<(&'static str, Make)> {
    vec![
        (
            "radio",
            Box::new(|| Box::new(Md3RadioButton::new("Option"))),
        ),
        (
            "radio selected",
            Box::new(|| Box::new(Md3RadioButton::new("Option").with_selected(true))),
        ),
        (
            "radio group",
            Box::new(|| {
                Box::new(Md3RadioGroup::new(
                    "Size",
                    ["Small", "Large"],
                    RadioGroupController::new(Some(0)),
                ))
            }),
        ),
        (
            "toggle button",
            Box::new(|| Box::new(Md3ToggleButton::new("On", ToggleButtonVariant::Outlined))),
        ),
        (
            "toolbar",
            Box::new(|| {
                Box::new(
                    Md3Toolbar::new("Tools")
                        .with_item(ToolbarSlot::Start, ToolbarItem::icon("undo", "Undo"))
                        .with_item(
                            ToolbarSlot::Start,
                            ToolbarItem::toggle("bold", "Bold", true),
                        )
                        .with_item(ToolbarSlot::Start, ToolbarItem::button("Share")),
                )
            }),
        ),
        (
            "floating toolbar",
            Box::new(|| {
                Box::new(
                    Md3FloatingToolbar::new(
                        "Actions",
                        vec![
                            ToolbarAction::new("Undo", ICON),
                            ToolbarAction::new("Bold", ICON).toggleable(true),
                        ],
                    )
                    .with_fab(ICON, "Add"),
                )
            }),
        ),
        (
            "fab menu open",
            Box::new(|| {
                Box::new(
                    Md3FabMenu::new(
                        "Create",
                        ICON,
                        vec![
                            FabMenuItem::new("Note", ICON),
                            FabMenuItem::new("Photo", ICON),
                        ],
                    )
                    .with_expanded(true),
                )
            }),
        ),
        (
            "title bar",
            Box::new(|| Box::new(Md3TitleBar::new("Document"))),
        ),
        (
            "navigation bar",
            Box::new(|| Box::new(Md3NavigationBar::new("Main", destinations()))),
        ),
        (
            "navigation rail",
            Box::new(|| Box::new(Md3NavigationRail::new("Main", destinations()))),
        ),
        (
            "tabs",
            Box::new(|| {
                Box::new(Md3Tabs::new(
                    "Sections",
                    vec![TabItem::new("One"), TabItem::new("Two")],
                    TabsVariant::Primary,
                ))
            }),
        ),
        (
            "breadcrumb",
            Box::new(|| {
                Box::new(Md3Breadcrumb::new(vec![
                    BreadcrumbItem::new("Home"),
                    BreadcrumbItem::new("Detail"),
                ]))
            }),
        ),
        ("otp field", Box::new(|| Box::new(Md3OtpField::new(4)))),
        (
            "search bar",
            Box::new(|| Box::new(Md3SearchBar::new("Search"))),
        ),
        ("segmented button", Box::new(|| Box::new(segmented()))),
        ("button group", Box::new(|| Box::new(group()))),
        ("stepper", Box::new(|| Box::new(stepper()))),
        (
            "rating",
            Box::new(|| Box::new(Md3Rating::new("Quality", 3.0))),
        ),
        (
            "slider",
            Box::new(|| Box::new(Md3Slider::new("Volume", 0.0, 1.0, 0.5))),
        ),
        (
            "range slider",
            Box::new(|| Box::new(Md3RangeSlider::new("Price", 0.0, 1.0, (0.2, 0.8)))),
        ),
        (
            "date picker",
            Box::new(|| Box::new(Md3DatePicker::new(2024, 5))),
        ),
    ]
}

fn text_of(stage: &Stage, theme: &ThemeManager) -> Vec<TextDrawCommand> {
    let mut out = Vec::new();
    stage
        .root
        .render_text(stage.rect, stage.rect, theme, &mut out);
    out
}

/// A theme that already patches whole groups at rest (a fill for every
/// control and navigation part, a border for every field) and sets no state
/// patch paints these components exactly as the default theme does: at rest
/// (the whole frame, overlay included, and the text) and hovered.
#[test]
fn a_group_patch_with_no_state_patch_changes_nothing_on_own_look_components() {
    let plain = ThemeManager::default();
    let mut patched = ThemeManager::default();
    patched.set_surface_group(
        SurfaceGroup::Control,
        SurfacePatch::default()
            .with_fill(FillRole::Error)
            .with_border(BorderRole::Primary, 3.0)
            .with_elevation(ElevationLevel::Level3),
    );
    patched.set_surface_group(
        SurfaceGroup::Field,
        SurfacePatch::default()
            .with_fill(FillRole::Error)
            .with_border(BorderRole::Primary, 3.0),
    );
    for (name, make) in own_look_components() {
        assert_eq!(
            frame(make(), &plain),
            frame(make(), &patched),
            "{name}: the frame at rest"
        );
        let mut a = Stage::boxed(make(), &plain);
        let mut b = Stage::boxed(make(), &patched);
        assert_eq!(
            text_of(&a, &plain),
            text_of(&b, &patched),
            "{name}: the text"
        );
        a.hover();
        b.hover();
        a.settle();
        b.settle();
        assert_eq!(
            a.paint_all(&plain),
            b.paint_all(&patched),
            "{name}: hovered"
        );
        assert_eq!(
            text_of(&a, &plain),
            text_of(&b, &patched),
            "{name}: hovered text"
        );
    }
}

/// The same component without and with a style.
type Pair = (Box<dyn Widget>, Box<dyn Widget>);

fn shows(stage: &Stage, theme: &ThemeManager) -> bool {
    stage
        .paint_all(theme)
        .iter()
        .any(|p| p.bg_color == linear(PROBE))
}

/// What an instance sets at rest shows at rest, with no pointer on the
/// component, on the components whose items or parts compute their own look.
#[test]
fn a_resting_fill_of_the_instance_shows_at_rest() {
    let theme = ThemeManager::default();
    let fill = StyleOverride::NONE.fill_color(PROBE);
    let cases: Vec<(&str, Pair)> = vec![
        (
            "rating",
            (
                Box::new(Md3Rating::new("Quality", 3.0)),
                Box::new(Md3Rating::new("Quality", 3.0).with_style(fill)),
            ),
        ),
        (
            "segmented button",
            (
                Box::new(segmented()),
                Box::new(segmented().with_style(fill)),
            ),
        ),
        (
            "button group",
            (Box::new(group()), Box::new(group().with_style(fill))),
        ),
        (
            "stepper",
            (Box::new(stepper()), Box::new(stepper().with_style(fill))),
        ),
        (
            "slider",
            (
                Box::new(Md3Slider::new("Volume", 0.0, 1.0, 0.5)),
                Box::new(Md3Slider::new("Volume", 0.0, 1.0, 0.5).with_style(fill)),
            ),
        ),
        (
            "date picker",
            (
                Box::new(Md3DatePicker::new(2024, 5)),
                Box::new(Md3DatePicker::new(2024, 5).with_style(fill)),
            ),
        ),
    ];
    for (name, (plain, styled)) in cases {
        let plain = Stage::boxed(plain, &theme);
        let styled = Stage::boxed(styled, &theme);
        assert!(
            !shows(&plain, &theme),
            "{name}: the probe shows with no style"
        );
        assert!(
            shows(&styled, &theme),
            "{name}: the resting fill does not show"
        );
    }
}

/// The rating paints no surface of its own: a resting fill of the instance
/// stays when a state patch comes and goes, instead of appearing with it.
#[test]
fn the_resting_fill_of_a_rating_does_not_come_and_go_with_the_hover() {
    let theme = ThemeManager::default();
    let style = StyleOverride::NONE
        .fill_color(PROBE)
        .hovered(StatePatch::NONE.layer_opacity(0.1));
    let mut stage = Stage::new(Md3Rating::new("Quality", 3.0).with_style(style), &theme);
    assert!(shows(&stage, &theme), "at rest");
    stage.hover();
    stage.settle();
    assert!(shows(&stage, &theme), "hovered");
    stage.leave();
    stage.settle();
    assert!(shows(&stage, &theme), "back at rest");
}

/// The navigation drawer is in the list of the first test through its bar
/// and rail siblings (one core); this keeps its own entry point compiled in.
#[test]
fn the_navigation_drawer_ignores_a_group_patch_too() {
    let plain = ThemeManager::default();
    let mut patched = ThemeManager::default();
    patched.set_surface_group(
        SurfaceGroup::Control,
        SurfacePatch::default().with_fill(FillRole::Error),
    );
    let make = || -> Box<dyn Widget> {
        Box::new(Md3NavigationDrawer::standard(
            "Main",
            destinations()
                .into_iter()
                .map(iron_components::widgets::DrawerEntry::Destination)
                .collect(),
        ))
    };
    assert_eq!(frame(make(), &plain), frame(make(), &patched));
}
