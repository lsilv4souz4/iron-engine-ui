//! Value and `disabled` binds on retained widgets must mark the
//! node dirty (`Bind::marking`), so that the scheduler visits the widget and
//! `tick` applies the change. Without the mark, the widget rests and the signal is ignored.

use crate::support;
use support::*;

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3RangeSlider;

/// Layout, then rest: `needs_tick` must be false before any change.
fn assert_settles(w: &mut dyn Widget) -> Result<(), String> {
    let _ = std_layout(w, 320.0)?;
    settle(w).ok_or("the widget did not rest")?;
    // The scheduler marks rest when `tick` returns false.
    let flags = w.dirty_flags().ok_or("widget without marks")?;
    flags.settle_tick();
    assert!(
        !flags.needs_tick(),
        "a rested widget must not ask for a tick"
    );
    Ok(())
}

#[test]
fn rating_value_bind_marks_the_widget_dirty() -> Result<(), String> {
    let signal = Signal::new(1.0_f32);
    let mut rating = Md3Rating::new("Rating", signal);
    assert_settles(&mut rating)?;
    signal.set(4.0);
    let flags = rating.dirty_flags().ok_or("widget without marks")?;
    assert!(flags.needs_tick(), "a signal change must mark the widget");
    assert!(rating.tick(FRAME), "the tick must apply the change");
    assert_eq!(rating.value(), 4.0);
    Ok(())
}

#[test]
fn rating_disabled_bind_marks_the_widget_dirty() -> Result<(), String> {
    let signal = Signal::new(false);
    let mut rating = Md3Rating::new("Rating", 2.0).with_disabled(signal);
    assert_settles(&mut rating)?;
    signal.set(true);
    let flags = rating.dirty_flags().ok_or("widget without marks")?;
    assert!(flags.needs_tick(), "a disabled change must mark the widget");
    rating.tick(FRAME);
    assert!(rating.is_disabled());
    Ok(())
}

#[test]
fn range_slider_value_bind_marks_the_widget_dirty() -> Result<(), String> {
    let signal = Signal::new((10.0_f32, 20.0_f32));
    let mut slider = Md3RangeSlider::new("Faixa", 0.0, 100.0, signal);
    assert_settles(&mut slider)?;
    signal.set((30.0, 70.0));
    let flags = slider.dirty_flags().ok_or("widget without marks")?;
    assert!(flags.needs_tick(), "a signal change must mark the widget");
    assert!(slider.tick(FRAME), "the tick must apply the change");
    assert_eq!(slider.values(), (30.0, 70.0));
    Ok(())
}

#[test]
fn range_slider_disabled_bind_marks_the_widget_dirty() -> Result<(), String> {
    let signal = Signal::new(false);
    let mut slider = Md3RangeSlider::new("Faixa", 0.0, 100.0, (10.0, 20.0)).with_disabled(signal);
    assert_settles(&mut slider)?;
    signal.set(true);
    let flags = slider.dirty_flags().ok_or("widget without marks")?;
    assert!(flags.needs_tick(), "a disabled change must mark the widget");
    slider.tick(FRAME);
    assert!(slider.is_disabled());
    Ok(())
}
