//! Visual fixes: the central focus ring follows exactly the shape painted
//! by the widget (same rectangle and same per-corner radii, including during the
//! morph), instead of a 4dp rectangle around the layout box.

use iron_engine_ui::design::tokens::CornerRadius4;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        interaction::{InteractionManager, WidgetHitBox},
        widget::{FocusRing, RenderOutput},
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
    widgets::{
        ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, CheckState, ListItem,
        Md3ButtonGroup, Md3Checkbox, Md3Chip, Md3DateRangePicker, Md3IconButton, Md3List,
        Md3NavigationBar, Md3SegmentedButton, Md3SelectableTile, Md3Slider, Md3SplitButton,
        Md3Switch, Md3Tabs, Md3TextField, Md3ToggleButton, NavDestination, SegmentedButtonMode,
        SegmentedButtonSegment, TabItem, TabsVariant, ToggleButtonVariant,
    },
};
use std::collections::HashMap;

const TAB: u32 = 9;
const RIGHT: u32 = 39;

#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>) {
        self.p.clear();
        self.text.clear();
        self.op.clear();
        self.ot.clear();
        self.hits.clear();
        self.boxes.clear();
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(800.0, 600.0),
            &ThemeManager::default(),
            800.0,
            600.0,
            &mut RenderOutput::new(
                &mut self.p,
                &mut self.text,
                &mut self.op,
                &mut self.ot,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
    }

    fn key(&self, root: &mut Box<dyn Widget>, m: &mut InteractionManager, key_code: u32) {
        m.dispatch_keyboard_event(
            &DomEvent::new(DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                shift: false,
                alt: false,
            }),
            root,
            &self.hits,
            &self.boxes,
        );
    }
}

/// Mounts `widget`, focuses it with Tab, presses `keys`, repaints and checks
/// that every ring primitive matches one primitive the widget painted itself
/// (same bounds and same per-corner radii).
fn assert_ring_follows_shape(name: &str, widget: Box<dyn Widget>, keys: &[u32]) {
    let id = widget.id();
    let mut col = FlexContainer::col();
    col.children.push(widget);
    let mut root: Box<dyn Widget> = Box::new(col);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, TAB);
    assert_eq!(m.focused_widget, Some(id), "{name}: Tab focuses the widget");
    for &k in keys {
        f.key(&mut root, &mut m, k);
    }
    f.draw(&mut root);
    let mut ring = Vec::new();
    m.paint_focus_indicator(
        root.as_ref(),
        &f.hits,
        &f.boxes,
        &ThemeManager::default(),
        &mut ring,
    );
    assert!(!ring.is_empty(), "{name}: a focus ring is painted");
    for r in &ring {
        let matched =
            f.p.iter()
                .any(|p| p.bounds == r.bounds && p.corner_radii == r.corner_radii);
        assert!(
            matched,
            "{name}: ring {:?} radii {:?} matches no painted shape: {:?}",
            r.bounds,
            r.corner_radii,
            f.p.iter()
                .map(|p| (p.bounds, p.corner_radii))
                .collect::<Vec<_>>()
        );
    }
}

fn group_items() -> Vec<ButtonGroupItem> {
    ["One", "Two", "Three"]
        .into_iter()
        .map(ButtonGroupItem::text)
        .collect()
}

#[test]
fn button_ring_matches_the_pill_container() {
    assert_ring_follows_shape(
        "Md3Button",
        Box::new(Md3Button::new("Action", ButtonVariant::Filled)),
        &[],
    );
    assert_ring_follows_shape(
        "Md3Button selected",
        Box::new(Md3Button::new("Action", ButtonVariant::Tonal).with_selected(true)),
        &[],
    );
}

#[test]
fn button_ring_follows_a_morphed_shape() {
    let mut b = Md3Button::new("Morph", ButtonVariant::Outlined);
    b.set_corner_radii(CornerRadius4 {
        top_left: 6.0,
        top_right: 18.0,
        bottom_right: 6.0,
        bottom_left: 18.0,
    });
    assert_ring_follows_shape("Md3Button morph", Box::new(b), &[]);
}

#[test]
fn button_group_ring_follows_the_focused_selected_segment() {
    for variant in [ButtonGroupVariant::Standard, ButtonGroupVariant::Connected] {
        let g = Md3ButtonGroup::new("Actions", group_items(), variant)
            .with_selection(ButtonGroupSelection::Single)
            .with_selected(&[1]);
        assert_ring_follows_shape("Md3ButtonGroup", Box::new(g), &[RIGHT]);
    }
}

#[test]
fn segmented_button_ring_follows_the_focused_segment() {
    let segments = ["Day", "Week", "Month"]
        .into_iter()
        .map(SegmentedButtonSegment::new)
        .collect();
    let Ok(s) = Md3SegmentedButton::new("Period", segments, SegmentedButtonMode::Single) else {
        return;
    };
    let s = s.with_selected(&[1]);
    assert_ring_follows_shape("Md3SegmentedButton", Box::new(s), &[RIGHT]);
}

#[test]
fn toggle_and_icon_button_rings_follow_their_shape() {
    assert_ring_follows_shape(
        "Md3ToggleButton",
        Box::new(Md3ToggleButton::new("Fav", ToggleButtonVariant::Filled).with_selected(true)),
        &[],
    );
    assert_ring_follows_shape(
        "Md3IconButton",
        Box::new(Md3IconButton::new("favorite", "Favorite").toggleable(None, true)),
        &[],
    );
}

#[test]
fn switch_and_checkbox_rings_follow_the_painted_container() {
    assert_ring_follows_shape("Md3Switch", Box::new(Md3Switch::new(false)), &[]);
    assert_ring_follows_shape(
        "Md3Checkbox",
        Box::new(Md3Checkbox::new(CheckState::Checked)),
        &[],
    );
}

#[test]
fn chip_ring_follows_the_rounded_chip() {
    assert_ring_follows_shape("Md3Chip", Box::new(Md3Chip::new("Filter")), &[]);
}

#[test]
fn selectable_tile_ring_follows_the_12dp_card() {
    assert_ring_follows_shape(
        "Md3SelectableTile",
        Box::new(Md3SelectableTile::new("Card")),
        &[],
    );
}

#[test]
fn slider_ring_follows_the_handle() {
    assert_ring_follows_shape(
        "Md3Slider",
        Box::new(Md3Slider::new("Volume", 0.0, 100.0, 50.0)),
        &[],
    );
}

#[test]
fn text_field_ring_follows_the_field_container() {
    // Outlined paints its own focused outline with the label notch (see
    // `outlined_text_field_focus_keeps_the_label_notch`).
    assert!(matches!(
        Md3TextField::outlined("Name").focus_ring(LayoutRect::new(0.0, 0.0, 200.0, 56.0)),
        FocusRing::Own
    ));
    // Filled: only the top corners are rounded, the bottom ones are square.
    assert_ring_follows_shape(
        "Md3TextField filled",
        Box::new(Md3TextField::filled("Name")),
        &[],
    );
}

#[test]
fn tabs_ring_follows_the_focused_tab() {
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 48.0);
    let tabs = Md3Tabs::new(
        "Tabs",
        vec![TabItem::new("One"), TabItem::new("Two")],
        TabsVariant::Primary,
    );
    // Focus starts on the selected tab, whose square state layer is painted.
    let first = tabs.tab_rects(rect)[0];
    assert_eq!(
        tabs.focus_ring(rect),
        FocusRing::Shape {
            rect: first,
            radii: [0.0; 4],
        },
        "Md3Tabs follows the focused tab"
    );
}

#[test]
fn navigation_bar_ring_follows_the_focused_indicator() {
    let rect = LayoutRect::new(0.0, 0.0, 360.0, 80.0);
    let bar = Md3NavigationBar::new(
        "Navigation",
        vec![
            NavDestination::new("Home", "home"),
            NavDestination::new("Search", "search"),
        ],
    );
    assert!(
        bar.indicator_rect(rect, 0).is_some(),
        "Md3NavigationBar has an indicator for its first destination"
    );
    let indicator = bar.indicator_rect(rect, 0).unwrap_or_default();
    assert_eq!(
        bar.focus_ring(rect),
        FocusRing::Shape {
            rect: indicator,
            radii: [indicator.height * 0.5; 4],
        },
        "Md3NavigationBar follows the focused pill indicator"
    );
}

#[test]
fn split_button_ring_follows_the_focused_part() {
    let split = Md3SplitButton::new("Send", "Options");
    assert_ring_follows_shape("Md3SplitButton leading", Box::new(split), &[]);
    let split = Md3SplitButton::new("Send", "Options");
    assert_ring_follows_shape("Md3SplitButton trailing", Box::new(split), &[RIGHT]);
}

#[test]
fn list_ring_follows_the_focused_item() {
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 112.0);
    let list = Md3List::new("List", vec![ListItem::new("One"), ListItem::new("Two")]);
    assert!(
        !list.item_rects(rect).is_empty(),
        "Md3List has a rect for its first item"
    );
    let item = list.item_rects(rect).first().copied().unwrap_or_default();
    // The unselected focused item paints a square state layer.
    assert_eq!(
        list.focus_ring(rect),
        FocusRing::Shape {
            rect: item,
            radii: [0.0; 4],
        },
        "Md3List follows the focused item"
    );
}

#[test]
fn date_range_picker_ring_follows_the_focused_day() {
    let rect = LayoutRect::new(0.0, 0.0, 360.0, 420.0);
    let picker = Md3DateRangePicker::new(2026, 10);
    let ring_shape = picker.focus_ring(rect);
    assert_ne!(
        ring_shape,
        FocusRing::Own,
        "the focused day is outlined by the central ring"
    );
    if let FocusRing::Shape { rect: ring, radii } = ring_shape {
        // A circle: square box, radii of half its side.
        assert!((ring.width - ring.height).abs() < 1e-3, "square day cell");
        assert!(
            radii.iter().all(|r| (r - ring.width * 0.5).abs() < 1e-3),
            "circular day cell radii {radii:?}"
        );
    }
}

/// Focused by keyboard, the outlined field's label sits in the
/// notch of its outline. Every stroke drawn on that outline (the field's own
/// and any central ring) must leave the notch open, or a line crosses the
/// floating label (seen in the gallery on "Full name").
#[test]
fn outlined_text_field_focus_keeps_the_label_notch() {
    let field = Md3TextField::outlined("Full name").with_value("Ana");
    let id = field.id();
    let mut col = FlexContainer::col();
    col.children.push(Box::new(field));
    let mut root: Box<dyn Widget> = Box::new(col);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, TAB);
    assert_eq!(m.focused_widget, Some(id));
    f.draw(&mut root);
    let mut ring = Vec::new();
    m.paint_focus_indicator(
        root.as_ref(),
        &f.hits,
        &f.boxes,
        &ThemeManager::default(),
        &mut ring,
    );
    let notched: Vec<&GpuPrimitiveInstance> =
        f.p.iter()
            .filter(|p| p.notch_data[2] > 0.0 && p.notch_data[1] > p.notch_data[0])
            .collect();
    assert_eq!(notched.len(), 1, "the field paints one notched outline");
    let outline = notched[0];
    for stroke in f.p.iter().chain(&ring) {
        let on_outline = stroke.bounds == outline.bounds;
        let draws_border = stroke.notch_data[2] > 0.0 && stroke.border_color[3] > 0.0;
        if on_outline && draws_border {
            assert!(
                stroke.notch_data[0] <= outline.notch_data[0]
                    && stroke.notch_data[1] >= outline.notch_data[1],
                "a stroke on the outline crosses the label: notch {:?}, outline notch {:?}",
                stroke.notch_data,
                outline.notch_data
            );
        }
    }
}

/// The central focus ring reads its thickness from the theme's
/// focus tokens: 2 dp, and 3 dp under high contrast (it drew a literal 2).
#[test]
fn the_central_focus_ring_follows_the_focus_tokens() {
    use iron_engine_ui::design::color::ContrastLevel;
    let ring_width = |theme: &ThemeManager| -> f32 {
        let mut col = FlexContainer::col();
        col.children
            .push(Box::new(Md3Button::new("Focus", ButtonVariant::Filled)));
        let mut root: Box<dyn Widget> = Box::new(col);
        let mut f = Frame::default();
        let mut m = InteractionManager::new();
        f.draw(&mut root);
        f.key(&mut root, &mut m, TAB);
        f.draw(&mut root);
        let mut ring = Vec::new();
        m.paint_focus_indicator(root.as_ref(), &f.hits, &f.boxes, theme, &mut ring);
        ring.first().map_or(0.0, |r| r.notch_data[2])
    };
    let standard = ThemeManager::default();
    assert_eq!(ring_width(&standard), standard.focus_indicator().width);
    assert_eq!(ring_width(&standard), 2.0);
    let mut high = ThemeManager::default();
    high.set_contrast(ContrastLevel::High);
    assert_eq!(ring_width(&high), 3.0);
}
