//! With the `inspector` feature, a widget built by a constructor of this
//! crate remembers the line of the caller, not a line inside the crate.
#![cfg(feature = "inspector")]
#![allow(clippy::expect_used)]

use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::selection::{Md3Checkbox, Md3Switch};
use iron_controls::widget_kit::primitives::Md3Icon;
use iron_engine_core::core::widget::Widget;

fn here(widget: &dyn Widget) -> (String, u32) {
    let at = widget.id().origin().expect("an origin");
    (at.file().replace('\\', "/"), at.line())
}

#[test]
fn a_widget_points_at_the_line_that_built_it() {
    let button = Md3Button::new("Save", ButtonVariant::Filled);
    let button_line = line!() - 1;
    let switch = Md3Switch::new(false);
    let checkbox = Md3Checkbox::new(iron_controls::selection::CheckState::Unchecked);
    let icon = Md3Icon::from_path("M0 0");
    let icon_line = line!() - 1;
    for (widget, line) in [
        (&button as &dyn Widget, button_line),
        (&switch, button_line + 2),
        (&checkbox, button_line + 3),
        (&icon, icon_line),
    ] {
        let (file, at) = here(widget);
        assert!(file.ends_with("tests/widget_origin.rs"), "{file}");
        assert_eq!(at, line);
    }
}
