//! An icon at the start and at the end of the label in the button-like
//! widgets (one shared geometry, `LabelIcons`), and a leading icon in the
//! fields that had none. Without the new options every widget is as before.

use crate::support::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ButtonVariant, Md3Button, Md3MenuButton, Md3MenuItem, Md3NumberField, Md3PasswordField,
    Md3TextArea, Md3ToggleButton, ToggleButtonVariant,
};
use md3_icons::Md3IconPaths;

const LABEL: &str = "A label long enough";
const START: &str = Md3IconPaths::SEARCH;
const END: &str = Md3IconPaths::ADD;

fn x_of(text: &[TextDrawCommand], icon: &str) -> Option<f32> {
    text.iter().find(|c| c.icon_path == Some(icon)).map(|c| c.x)
}

fn label_x(text: &[TextDrawCommand]) -> Option<f32> {
    text.iter()
        .find(|c| c.icon_path.is_none() && !c.text.as_str().is_empty())
        .map(|c| c.x)
}

/// Widths of the four combinations and the order of what is drawn.
macro_rules! icons_around_the_label {
    ($name:literal, $plain:expr, $leading:expr, $trailing:expr, $both:expr) => {{
        let mut plain = $plain;
        let mut leading = $leading;
        let mut trailing = $trailing;
        let mut both = $both;
        let w_plain = std_layout(&mut plain, 900.0)?.width;
        let w_leading = std_layout(&mut leading, 900.0)?.width;
        let r_trailing = std_layout(&mut trailing, 900.0)?;
        let r_both = std_layout(&mut both, 900.0)?;
        // One icon: 26 dp of room, and the side padding goes from 24 to 16.
        assert_eq!(w_leading, w_plain + 26.0 - 16.0, $name);
        assert_eq!(
            r_trailing.width, w_leading,
            "{}: same room on either side",
            $name
        );
        assert_eq!(r_both.width, w_leading + 26.0, $name);

        let text = paint(&trailing, r_trailing).1;
        let (label, end) = (
            label_x(&text).ok_or("label")?,
            x_of(&text, END).ok_or(concat!($name, ": trailing icon drawn"))?,
        );
        assert!(x_of(&text, START).is_none(), $name);
        assert!(label < end, "{}: the icon comes after the label", $name);
        assert!(end + 18.0 <= r_trailing.x + r_trailing.width - 15.9, $name);

        let text = paint(&both, r_both).1;
        let (start, label, end) = (
            x_of(&text, START).ok_or("leading icon")?,
            label_x(&text).ok_or("label")?,
            x_of(&text, END).ok_or("trailing icon")?,
        );
        assert!(start < label && label < end, $name);
        assert!((label - start - 26.0).abs() < 0.01, $name);
        assert!(start >= r_both.x + 15.9, $name);
        assert!(end + 18.0 <= r_both.x + r_both.width - 15.9, $name);
    }};
}

#[test]
fn r82_button_takes_an_icon_on_either_side() -> Result<(), String> {
    let button = || Md3Button::new(LABEL, ButtonVariant::Filled);
    assert_eq!(button().trailing_icon(), None);
    assert_eq!(button().with_trailing_icon(END).trailing_icon(), Some(END));
    icons_around_the_label!(
        "button",
        button(),
        button().with_icon(START),
        button().with_trailing_icon(END),
        button().with_icon(START).with_trailing_icon(END)
    );
    // The setter lays the button out again.
    let mut b = button();
    let before = std_layout(&mut b, 900.0)?.width;
    b.set_trailing_icon(Some(END));
    assert_eq!(std_layout(&mut b, 900.0)?.width, before + 26.0 - 16.0);
    b.set_trailing_icon(None);
    assert_eq!(std_layout(&mut b, 900.0)?.width, before);
    Ok(())
}

#[test]
fn r82_toggle_button_takes_an_icon_on_either_side() -> Result<(), String> {
    let button = || Md3ToggleButton::new(LABEL, ToggleButtonVariant::Filled);
    assert_eq!(button().with_trailing_icon(END).trailing_icon(), Some(END));
    icons_around_the_label!(
        "toggle button",
        button(),
        button().with_icon(START),
        button().with_trailing_icon(END),
        button().with_icon(START).with_trailing_icon(END)
    );
    Ok(())
}

#[test]
fn r82_menu_button_takes_an_icon_on_either_side() -> Result<(), String> {
    let button = || Md3MenuButton::new(LABEL, vec![Md3MenuItem::new("a", "Open")]);
    icons_around_the_label!(
        "menu button",
        button(),
        button().with_icon(START),
        button().with_trailing_icon(END),
        button().with_icon(START).with_trailing_icon(END)
    );
    Ok(())
}

#[test]
fn r82_text_area_takes_a_leading_icon() -> Result<(), String> {
    let text = "word ".repeat(40);
    let area = || {
        Md3TextArea::filled("Message")
            .with_rows(1, None)
            .with_value(text.trim_end())
    };
    let frame = |w: &mut Md3TextArea| -> Result<LayoutRect, String> {
        let r = std_layout(w, 320.0)?;
        let _ = paint(w, r);
        std_layout(w, 320.0)
    };
    let mut plain = area();
    let mut with_icon = area().with_leading_icon(START);
    assert_eq!(plain.leading_icon(), None);
    assert_eq!(with_icon.leading_icon(), Some(START));
    let r_plain = frame(&mut plain)?;
    let r = frame(&mut with_icon)?;
    // 36 dp less room for the text, which starts after the icon.
    assert_eq!(plain.viewport_rect(r_plain).x, r_plain.x + 16.0);
    assert_eq!(with_icon.viewport_rect(r).x, r.x + 52.0);
    assert_eq!(with_icon.viewport_rect(r).width, 320.0 - 52.0 - 16.0);
    let drawn = paint(&with_icon, r).1;
    let icon = x_of(&drawn, START).ok_or("leading icon drawn")?;
    assert_eq!(icon, r.x + 12.0);
    // Nothing the area writes starts under the icon: the label neither.
    for command in drawn.iter().filter(|c| c.icon_path.is_none()) {
        assert!(
            command.x >= icon + 24.0,
            "{:?} at {}",
            command.text,
            command.x
        );
    }
    // With a trailing button too, both sides are reserved.
    let mut both = area()
        .with_leading_icon(START)
        .with_trailing_icon(END, "Attach", || {});
    let r = frame(&mut both)?;
    assert_eq!(both.viewport_rect(r).width, 320.0 - 52.0 - 52.0);
    Ok(())
}

#[test]
fn r82_number_and_password_fields_take_a_leading_icon() -> Result<(), String> {
    // With the buttons off the icon takes the start of the field, in either
    // order of the two options.
    for mut number in [
        Md3NumberField::new("Quantity", 1.0)
            .with_buttons(false)
            .with_leading_icon(START),
        Md3NumberField::new("Quantity", 1.0)
            .with_leading_icon(START)
            .with_buttons(false),
    ] {
        // Two layouts, as two frames: the second one must not lose the icon.
        let _ = std_layout(&mut number, 320.0)?;
        let r = std_layout(&mut number, 320.0)?;
        assert!(x_of(&paint(&number, r).1, START).is_some(), "number field");
    }
    // With the buttons on, the − button keeps that place.
    let mut stepped = Md3NumberField::new("Quantity", 1.0).with_leading_icon(START);
    let r = std_layout(&mut stepped, 320.0)?;
    let drawn = paint(&stepped, r).1;
    assert!(x_of(&drawn, START).is_none(), "the − button stays");
    assert_eq!(drawn.iter().filter(|c| c.icon_path.is_some()).count(), 2);
    let mut plain = Md3NumberField::new("Quantity", 1.0).with_buttons(false);
    let r = std_layout(&mut plain, 320.0)?;
    assert!(x_of(&paint(&plain, r).1, START).is_none());

    let mut password = Md3PasswordField::new("Password").with_leading_icon(START);
    let r = std_layout(&mut password, 320.0)?;
    assert!(
        x_of(&paint(&password, r).1, START).is_some(),
        "password field"
    );
    Ok(())
}
