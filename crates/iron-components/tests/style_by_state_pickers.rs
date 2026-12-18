//! Style by interaction state on the fields and pickers of this crate: the
//! password, one-time-code and chips fields, the date, time, range and color
//! fields, and the day cells of the date picker and the range picker.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::{
    Md3ChipsField, Md3ColorField, Md3DateField, Md3DatePicker, Md3DateRangeField,
    Md3DateRangePicker, Md3OtpField, Md3PasswordField, Md3TimeField,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::app_style::{StateKind, StatePatch, StyleOverride, StyleSlot};
use md3_design::color::Argb;
use md3_design::motion::CalendarDate;
use state_contract::{keeps_the_state_contract, linear, Make, Stage};

const PROBE: Argb = Argb::from_rgb(1, 200, 99);

fn shows(primitives: &[GpuPrimitiveInstance]) -> bool {
    count(primitives) > 0
}

fn count(primitives: &[GpuPrimitiveInstance]) -> usize {
    primitives
        .iter()
        .filter(|p| p.bg_color == linear(PROBE))
        .count()
}

fn themed(slot: StyleSlot, kind: StateKind) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, kind, StatePatch::NONE.fill_color(PROBE));
    theme
}

fn center(rect: LayoutRect) -> (f32, f32) {
    (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5)
}

#[test]
fn every_field_keeps_the_state_contract() {
    let cases: Vec<(&str, StyleSlot, Make)> = vec![
        (
            "password field",
            StyleSlot::TextField,
            Box::new(|| Box::new(Md3PasswordField::new("Password"))),
        ),
        (
            "one-time-code field",
            StyleSlot::TextField,
            Box::new(|| Box::new(Md3OtpField::new(6))),
        ),
        (
            "date field",
            StyleSlot::TextField,
            Box::new(|| Box::new(Md3DateField::new("Date"))),
        ),
        (
            "time field",
            StyleSlot::TextField,
            Box::new(|| Box::new(Md3TimeField::new("Time"))),
        ),
        (
            "date range field",
            StyleSlot::TextField,
            Box::new(|| Box::new(Md3DateRangeField::new("Stay"))),
        ),
        (
            "color field",
            StyleSlot::TextField,
            Box::new(|| Box::new(Md3ColorField::new("Color", Argb::from_rgb(10, 20, 30)))),
        ),
    ];
    for (name, slot, make) in &cases {
        keeps_the_state_contract(name, *slot, make.as_ref());
    }
}

#[test]
fn an_instance_patch_reaches_the_inner_text_field() {
    let theme = ThemeManager::default();
    let style = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let cases: Vec<(&str, Box<dyn Widget>)> = vec![
        (
            "password",
            Box::new(Md3PasswordField::new("Password").with_style(style)),
        ),
        ("otp", Box::new(Md3OtpField::new(4).with_style(style))),
        (
            "date",
            Box::new(Md3DateField::new("Date").with_field_style(style)),
        ),
        (
            "time",
            Box::new(Md3TimeField::new("Time").with_field_style(style)),
        ),
        (
            "range",
            Box::new(Md3DateRangeField::new("Stay").with_field_style(style)),
        ),
        (
            "color",
            Box::new(
                Md3ColorField::new("Color", Argb::from_rgb(10, 20, 30)).with_field_style(style),
            ),
        ),
    ];
    for (name, widget) in cases {
        let mut stage = Stage::boxed(widget, &theme);
        assert!(!shows(&stage.paint_all(&theme)), "{name}: at rest");
        stage.hover();
        stage.settle();
        assert!(shows(&stage.paint_all(&theme)), "{name}: hovered");
    }
}

#[test]
fn only_the_hovered_and_the_focused_box_of_a_code_field_take_their_patch() {
    let theme = themed(StyleSlot::TextField, StateKind::Hovered);
    let mut stage = Stage::new(Md3OtpField::new(6), &theme);
    stage.hover();
    stage.settle();
    assert_eq!(
        count(&stage.paint_all(&theme)),
        1,
        "the box under the pointer"
    );

    let theme = themed(StyleSlot::TextField, StateKind::Focused);
    let mut stage = Stage::new(Md3OtpField::new(6), &theme);
    assert_eq!(count(&stage.paint_all(&theme)), 0);
    stage.send(DomEvent::new(DomEventKind::Focus));
    stage.settle();
    assert_eq!(count(&stage.paint_all(&theme)), 1, "the box being typed");
}

/// The chips field is not hit-testable: the pointer reaches its inline text
/// field, which paints the shape of the whole field.
#[test]
fn a_chips_field_shows_the_hover_patch_of_its_input() {
    fn input(stage: &Stage) -> WidgetId {
        stage.root.children().last().expect("the inline input").id()
    }
    fn hover(stage: &mut Stage, inside: bool) {
        let target = input(stage);
        let rect = stage.rect;
        let (x, y) = if inside {
            (rect.x + 4.0, rect.y + 4.0)
        } else {
            (rect.x - 50.0, rect.y - 50.0)
        };
        stage
            .root
            .dispatch_event_to_target(target, &DomEvent::pointer_move(x, y), rect);
    }

    let plain = ThemeManager::default();
    let other = themed(StyleSlot::Card, StateKind::Hovered);
    let mut a = Stage::new(Md3ChipsField::new("To"), &plain);
    let mut b = Stage::new(Md3ChipsField::new("To"), &other);
    assert_eq!(a.paint_all(&plain), b.paint_all(&other));
    hover(&mut a, true);
    hover(&mut b, true);
    a.root.tick(0.016);
    b.root.tick(0.016);
    assert_eq!(a.paint_all(&plain), b.paint_all(&other));

    for (theme, make) in [
        (
            themed(StyleSlot::TextField, StateKind::Hovered),
            Box::new(|| Md3ChipsField::new("To")) as Box<dyn Fn() -> Md3ChipsField>,
        ),
        (
            ThemeManager::default(),
            Box::new(|| {
                Md3ChipsField::new("To")
                    .with_style(StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE)))
            }),
        ),
    ] {
        let mut stage = Stage::new(make(), &theme);
        let rest = stage.paint_all(&theme);
        assert!(!rest.is_empty(), "the field paints its shape");
        assert!(!shows(&rest));
        hover(&mut stage, true);
        stage.settle();
        assert!(shows(&stage.paint_all(&theme)), "the hover patch shows");
        hover(&mut stage, false);
        stage.settle();
        assert_eq!(stage.paint_all(&theme), rest);
    }
}

/// The box of the day cell `index` of the picker on the stage.
fn day_cell<P: Widget + 'static>(
    stage: &Stage,
    index: usize,
    bounds: impl Fn(&P, LayoutRect, usize) -> Option<LayoutRect>,
) -> LayoutRect {
    let picker = stage.root.downcast_ref::<P>().expect("the picker");
    bounds(picker, stage.rect, index).expect("a day cell")
}

/// Runs the day-cell checks on a picker: no patch, hover patch, selected
/// patch. `select` picks the date of the cell `SELECTED`.
fn day_cells_follow_the_date_cell_slot(
    name: &str,
    make: &dyn Fn() -> Box<dyn Widget>,
    cell: &dyn Fn(&Stage, usize) -> LayoutRect,
) {
    const HOVERED: usize = 17;
    let hover = |stage: &mut Stage| {
        let (x, y) = center(cell(stage, HOVERED));
        stage.send(DomEvent::pointer_move(x, y));
    };

    // No patch for the slot: the same paint as under a theme that styles
    // another slot, at rest and hovered.
    let plain = ThemeManager::default();
    let other = themed(StyleSlot::Card, StateKind::Hovered);
    let mut a = Stage::boxed(make(), &plain);
    let mut b = Stage::boxed(make(), &other);
    assert_eq!(a.paint_all(&plain), b.paint_all(&other), "{name}: rest");
    hover(&mut a);
    hover(&mut b);
    a.root.tick(0.016);
    b.root.tick(0.016);
    assert_eq!(a.paint_all(&plain), b.paint_all(&other), "{name}: hover");

    // The hover patch fades in on the hovered cell only, and goes away.
    let theme = themed(StyleSlot::DateCell, StateKind::Hovered);
    let mut stage = Stage::boxed(make(), &theme);
    let rest = stage.paint_all(&theme);
    assert!(!shows(&rest), "{name}: the probe shows at rest");
    hover(&mut stage);
    stage.root.tick(0.016);
    let first = stage.paint_all(&theme);
    assert!(!shows(&first), "{name}: no fade");
    assert_ne!(first, rest, "{name}: the hover changed nothing");
    stage.settle();
    assert_eq!(count(&stage.paint_all(&theme)), 1, "{name}: one cell");
    stage.send(DomEvent::pointer_move(
        stage.rect.x - 50.0,
        stage.rect.y - 50.0,
    ));
    stage.settle();
    assert_eq!(stage.paint_all(&theme), rest, "{name}: back at rest");

    // The selected patch shows on the chosen date with no pointer.
    let theme = themed(StyleSlot::DateCell, StateKind::Selected);
    let stage = Stage::boxed(make(), &theme);
    assert_eq!(count(&stage.paint_all(&theme)), 1, "{name}: selected");
}

#[test]
fn the_day_cells_of_the_date_picker_follow_the_date_cell_slot() {
    day_cells_follow_the_date_cell_slot(
        "date picker",
        &|| {
            let mut picker = Md3DatePicker::new(2024, 5);
            picker.selected_date = Some(CalendarDate::new(2024, 5, 9));
            Box::new(picker)
        },
        &|stage, index| day_cell::<Md3DatePicker>(stage, index, Md3DatePicker::day_bounds),
    );
}

#[test]
fn the_day_cells_of_the_range_picker_follow_the_date_cell_slot() {
    day_cells_follow_the_date_cell_slot(
        "range picker",
        &|| {
            Box::new(
                Md3DateRangePicker::new(2024, 5).with_range(CalendarDate::new(2024, 5, 9), None),
            )
        },
        &|stage, index| {
            day_cell::<Md3DateRangePicker>(stage, index, Md3DateRangePicker::day_bounds)
        },
    );
}

#[test]
fn an_instance_patch_styles_the_day_cells_of_one_picker() {
    let theme = ThemeManager::default();
    let style = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let mut stage = Stage::new(Md3DatePicker::new(2024, 5).with_style(style), &theme);
    let (x, y) = center(day_cell::<Md3DatePicker>(
        &stage,
        17,
        Md3DatePicker::day_bounds,
    ));
    stage.send(DomEvent::pointer_move(x, y));
    stage.settle();
    assert_eq!(count(&stage.paint_all(&theme)), 1);
}
