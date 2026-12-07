//! The state observer, the surface, the divider and the failure
//! barrier take part in the retained contract. Before, none of them was ever
//! clean (the barrier only because the observer, the usual root of a demo,
//! was not), so every frame of a page holding one laid the whole page out
//! again and repainted: paid on every hover and key, hidden at rest only
//! because the window draws no frame then.
//!
//! Each widget alone settles to frames the paint cache skips whole; and every
//! change it shows (a toggle and its projected text, a dependency, a theme
//! switch, a field changed on the mounted widget, a contained failure) is on
//! the next frames exactly as a twin window that paints everything from
//! scratch every frame draws it.
use iron_engine_ui::prelude::*;

use crate::retained_twin::Twin;

fn column() -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(40.0).with_gap(12.0);
    col
}

/// An observed switch projecting its state into a status text, and a count
/// signal the projection also reads (its dependency).
fn observer_page(count: Signal<u32>) -> (FlexContainer, WidgetId) {
    let switch = Md3Switch::new(false);
    let id = switch.id();
    let status = Md3Text::new("R50 state");
    let observed = StateObserver::for_text(switch, &status, move |s| {
        format!("R50 on: {}, count {}", s.is_selected, count.get_untracked())
    })
    .with_dependencies(move || {
        let _ = count.try_get();
    });
    let mut col = column();
    col.add_child(observed);
    col.add_child(status);
    col.add_child(Md3Text::new("R50 below the observer"));
    (col, id)
}

fn surface_page() -> (FlexContainer, WidgetId) {
    let surface = Md3Surface::default().with_style(
        md3_design::app_style::StyleOverride::NONE
            .fill(md3_design::app_style::FillRole::SecondaryContainer)
            .border(md3_design::app_style::BorderRole::Secondary, 2.0)
            .elevation(md3_design::tokens::Elevation::Level2),
    );
    let id = surface.id;
    let mut col = column();
    col.add_child(surface);
    col.add_child(Md3Text::new("R50 below the surface"));
    (col, id)
}

fn divider_page() -> (FlexContainer, WidgetId) {
    let divider = Md3Divider::horizontal_default();
    let id = divider.id;
    let mut col = column();
    col.add_child(divider);
    col.add_child(Md3Text::new("R50 below the divider"));
    (col, id)
}

/// A demo as the gallery mounts one: an observed column (holding the page's
/// state) inside a failure barrier, with a switch and a button that fails.
/// `buttons` collects the failing button's id.
#[allow(clippy::panic)]
fn barrier_page(buttons: &std::cell::RefCell<Vec<WidgetId>>) -> (FlexContainer, WidgetId) {
    let switch = Md3Switch::new(false);
    let id = switch.id();
    let mut demo = column();
    demo.add_child(switch);
    let fail = Md3Button::new("R50 fail", ButtonVariant::Tonal)
        .with_on_click(|| panic!("R50-13: a demo that fails on purpose"));
    buttons.borrow_mut().push(fail.id);
    demo.add_child(fail);
    demo.add_child(Md3Text::new("R50 inside of the barrier"));
    let demo = StateObserver::new(demo, |_| {});
    let mut col = column();
    col.add_child(Md3FailureBoundary::new(demo).with_label("R50 demo"));
    col.add_child(Md3Text::new("R50 below the barrier"));
    (col, id)
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn an_observed_switch_at_rest_skips_its_frames() {
    let mut twin = Twin::new(|| observer_page(Signal::new(0)));
    twin.assert_rests("observed switch");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_surface_at_rest_skips_its_frames() {
    Twin::new(surface_page).assert_rests("surface");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_divider_at_rest_skips_its_frames() {
    Twin::new(divider_page).assert_rests("divider");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_failure_barrier_at_rest_skips_its_frames() {
    let buttons = std::cell::RefCell::new(Vec::new());
    Twin::new(|| barrier_page(&buttons)).assert_rests("failure barrier");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_observer_shows_a_toggle_and_its_dependencies_on_the_next_frame() {
    let counts = std::cell::RefCell::new(Vec::new());
    let mut twin = Twin::new(|| {
        let count = Signal::new(0_u32);
        counts.borrow_mut().push(count);
        observer_page(count)
    });
    let counts = counts.into_inner();
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same("hover");
    twin.click(at);
    twin.assert_same("toggle by click");
    twin.both(|app| {
        app.inject_key_with(32, false, false, false);
    });
    twin.assert_same("toggle by Space");
    twin.assert_rests("observed switch after the toggles");
    // A dependency changes outside any event: the projection runs again
    // and the status text shows it on the next frame. The shared twin keeps
    // the fresh window's marks from reaching the live window's idle caches,
    // so a dependency that marks nothing fails here.
    let idle = twin.live.root_widget().is_some_and(|root| root.tick_idle());
    assert!(
        idle,
        "the observed page is idle before the dependency changes"
    );
    twin.outside(&counts, |count| count.set(7));
    twin.frames(1);
    assert!(
        twin.live_shows("count 7"),
        "the projection did not run on the dependency change"
    );
    twin.compare("dependency changed (next frame)");
    twin.assert_same("dependency changed");
    twin.assert_rests("observed switch after the dependency");
    // The app changes the mounted widget through the observer.
    twin.change_first::<StateObserver<Md3Switch>>(|o| o.update(|s| s.is_selected = !s.is_selected));
    twin.assert_same("update on the mounted observer");
    twin.assert_rests("observed switch after the update");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_surface_shows_a_theme_switch_and_a_changed_field_on_the_next_frame() {
    let mut twin = Twin::new(surface_page);
    twin.both(|app| {
        app.theme_manager_mut().toggle_dark_mode();
    });
    twin.assert_same("dark theme");
    twin.assert_rests("surface after the theme switch");
    twin.change_first::<Md3Surface>(|s| {
        s.style.elevation = Some(md3_design::tokens::Elevation::Level4);
        s.style.border = Some((md3_design::app_style::BorderRole::Outline, 4.0));
    });
    twin.assert_same("paint fields changed");
    twin.change_first::<Md3Surface>(|s| {
        s.flex_style = s
            .flex_style
            .clone()
            .with_height(CssValue::Dp(120.0))
            .with_width(CssValue::Dp(200.0));
    });
    twin.assert_same("size changed");
    let rect = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    assert!(
        (rect.height - 120.0).abs() < 0.5 && (rect.width - 200.0).abs() < 0.5,
        "the new size is laid out: {rect:?}"
    );
    twin.assert_rests("surface after the changes");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_divider_shows_a_theme_switch_and_a_changed_field_on_the_next_frame() {
    let mut twin = Twin::new(divider_page);
    twin.both(|app| {
        app.theme_manager_mut().toggle_dark_mode();
    });
    twin.assert_same("dark theme");
    twin.change_first::<Md3Divider>(|d| {
        d.thickness = 6.0;
        d.inset = 24.0;
    });
    twin.assert_same("thickness and inset changed");
    let rect = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    assert!(
        (rect.height - 6.0).abs() < 0.5,
        "the new thickness is laid out: {rect:?}"
    );
    twin.change_first::<Md3Divider>(|d| {
        d.color = Some(md3_design::color::Argb::from_rgb(0xC0, 0x10, 0x10));
    });
    twin.assert_same("color changed");
    twin.assert_rests("divider after the changes");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "catch_unwind: a panic aborts on wasm32"
)]
fn the_barrier_shows_its_child_and_a_contained_failure_on_the_next_frame() {
    let buttons = std::cell::RefCell::new(Vec::new());
    let mut twin = Twin::new(|| barrier_page(&buttons));
    let button = buttons.borrow().first().copied();
    let at = twin.center();
    twin.click(at);
    twin.assert_same("switch toggled inside the barrier");
    twin.assert_rests("barrier after the toggle");
    // The button under the switch fails: the barrier shows its card.
    let button = twin.center_of(button);
    twin.click(button);
    twin.assert_same("failure contained");
    let failed = twin
        .live
        .root_widget()
        .and_then(|root| root.children().first())
        .and_then(|b| b.downcast_ref::<Md3FailureBoundary>())
        .is_some_and(|b| b.failed().is_some());
    assert!(failed, "the button's panic reached the barrier");
    twin.assert_rests("failed card");
}
