//! Public fields of retained widgets that affect layout or painting must
//! not change without marking the widget dirty. The new setters (and the
//! menubar's `set_item_disabled`) mark only when the value actually changes.

use crate::support;
use support::*;

use iron_engine_ui::design::tokens::CornerRadius4;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3MenuBar, MenuModel};

/// Layout, rest and clearing of the marks, as the scheduler leaves the widget.
fn settled(w: &mut dyn Widget) -> Result<(), String> {
    let _ = std_layout(w, 320.0)?;
    settle(w).ok_or("the widget did not settle")?;
    let flags = w.dirty_flags().ok_or("widget without marks")?;
    flags.clear(Dirty::ALL);
    flags.settle_tick();
    Ok(())
}

fn is_clean(w: &dyn Widget, kinds: Dirty) -> Result<bool, String> {
    let flags = w.dirty_flags().ok_or("widget without marks")?;
    Ok(!flags.is_dirty(kinds))
}

#[test]
fn button_set_label_marks_dirty_only_on_change() -> Result<(), String> {
    let mut button = Md3Button::new("Save", ButtonVariant::Filled);
    settled(&mut button)?;
    button.set_label("Save");
    assert!(is_clean(&button, Dirty::ALL)?, "same label must not mark");
    button.set_label("Send");
    assert_eq!(button.label(), "Send");
    let flags = button.dirty_flags().ok_or("widget without marks")?;
    assert!(flags.is_dirty(Dirty::LAYOUT), "new label must mark layout");
    assert!(flags.is_dirty(Dirty::PAINT), "new label must mark paint");
    Ok(())
}

#[test]
fn button_set_corner_radii_marks_dirty_only_on_change() -> Result<(), String> {
    let mut button = Md3Button::new("Save", ButtonVariant::Filled);
    settled(&mut button)?;
    let current = CornerRadius4::all(20.0);
    button.set_style(iron_engine_ui::design::app_style::StyleOverride::NONE.radii(current));
    settled(&mut button)?;
    button.set_style(iron_engine_ui::design::app_style::StyleOverride::NONE.radii(current));
    assert!(is_clean(&button, Dirty::ALL)?, "same radii must not mark");
    button.set_style(
        iron_engine_ui::design::app_style::StyleOverride::NONE.radii(CornerRadius4::all(4.0)),
    );
    let flags = button.dirty_flags().ok_or("widget without marks")?;
    assert!(flags.is_dirty(Dirty::LAYOUT), "new radii must mark layout");
    assert!(flags.is_dirty(Dirty::PAINT), "new radii must mark paint");
    Ok(())
}

#[test]
fn icon_button_set_size_marks_dirty_only_on_change() -> Result<(), String> {
    let mut button = Md3IconButton::new("star", "Favorite");
    settled(&mut button)?;
    let current = button.size;
    button.set_size(current);
    assert!(is_clean(&button, Dirty::ALL)?, "same size must not mark");
    button.set_size(IconButtonSize::Large);
    assert_eq!(button.size, IconButtonSize::Large);
    let flags = button.dirty_flags().ok_or("widget without marks")?;
    assert!(flags.is_dirty(Dirty::LAYOUT), "new size must mark layout");
    assert!(flags.is_dirty(Dirty::PAINT), "new size must mark paint");
    Ok(())
}

#[test]
fn icon_button_set_width_marks_dirty_only_on_change() -> Result<(), String> {
    let mut button = Md3IconButton::new("star", "Favorite");
    settled(&mut button)?;
    let current = button.width;
    button.set_width(current);
    assert!(is_clean(&button, Dirty::ALL)?, "same width must not mark");
    button.set_width(IconButtonWidth::Wide);
    assert_eq!(button.width, IconButtonWidth::Wide);
    let flags = button.dirty_flags().ok_or("widget without marks")?;
    assert!(flags.is_dirty(Dirty::LAYOUT), "new width must mark layout");
    assert!(flags.is_dirty(Dirty::PAINT), "new width must mark paint");
    Ok(())
}

#[test]
fn menubar_set_item_disabled_marks_dirty_only_on_change() -> Result<(), String> {
    let mut bar = Md3MenuBar::new(vec![MenuModel::new(
        "File",
        vec![Md3MenuItem::new("open", "&Open")],
    )]);
    settled(&mut bar)?;
    bar.set_item_disabled("open", false);
    assert!(is_clean(&bar, Dirty::ALL)?, "same value must not mark");
    bar.set_item_disabled("open", true);
    assert!(
        !is_clean(&bar, Dirty::PAINT)?,
        "disabling an item must mark the menubar for paint"
    );
    Ok(())
}
