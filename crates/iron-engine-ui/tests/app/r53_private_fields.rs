//! The components whose drawn state was in public fields, covered
//! only by a paint key, now keep it private behind setters that mark. Each
//! one runs in the twin windows (`retained_twin`): every setter, used on a
//! page at rest, must mark the widget and show on the next frame
//! exactly as a frame painted from scratch, and the page rests again.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::retained_twin::Twin;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    LoadingIndicatorVariant, Md3CircularProgress, Md3ContextMenu, Md3FileDropZone,
    Md3LinearProgress, Md3LoadingIndicator, Md3MenuItem, Md3Select, Md3TextField, Md3Tooltip,
    TextFieldVariant, TrailingAction,
};

/// `widget` in a padded column, above a text (the twin's `change_first`
/// reaches the first child).
fn page_of<T: Widget + 'static>(widget: T) -> (FlexContainer, WidgetId) {
    let id = widget.id();
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(40.0);
    col.add_child(widget);
    col.add_child(Md3Text::new("R53 below"));
    (col, id)
}

/// A named setter call on the widget under test.
type Change<T> = (&'static str, fn(&mut T));

/// Runs `changes` one by one on the first child of a twin page built by
/// `build`: each must mark, paint as from scratch and let the page rest.
fn every_setter_shows<T: Widget + 'static>(
    what: &str,
    build: impl Fn() -> (FlexContainer, WidgetId),
    changes: Vec<Change<T>>,
) -> Twin {
    let mut twin = Twin::new(build);
    twin.assert_rests(what);
    for (name, change) in changes {
        twin.change_first::<T>(change);
        twin.assert_same(&format!("{what}: {name}"));
        twin.assert_rests(&format!("{what} after {name}"));
    }
    twin
}

// ---- Linear and circular progress ----

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_linear_progress_changed_through_its_setter_paints_as_from_scratch() {
    assert!(Md3LinearProgress::default().retains_paint());
    let build = || page_of(Md3LinearProgress::determined(0.2));
    let changes: Vec<Change<Md3LinearProgress>> = vec![
        ("progress", |p| p.set_progress(Some(0.6))),
        ("progress again", |p| p.set_progress(Some(0.9))),
        ("full", |p| p.set_progress(Some(1.0))),
    ];
    every_setter_shows("linear progress", build, changes);
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_circular_progress_changed_through_its_setters_paints_as_from_scratch() {
    assert!(Md3CircularProgress::default().retains_paint());
    let build = || page_of(Md3CircularProgress::determined(0.2));
    let changes: Vec<Change<Md3CircularProgress>> = vec![
        ("progress", |p| p.set_progress(Some(0.6))),
        ("size", |p| p.set_size(64.0)),
        ("both", |p| {
            p.set_progress(Some(0.3));
            p.set_size(40.0);
        }),
    ];
    let twin = every_setter_shows("circular progress", build, changes);
    let size = twin
        .live
        .widget_rect(twin.ids.0)
        .map(|r| r.width.round() as i32);
    assert_eq!(size, Some(40), "the new size is laid out");
}

/// Setting the progress to indeterminate starts the animation, and setting
/// a value again stops it: the page rests once more.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_progress_set_to_indeterminate_and_back_rests_again() {
    let mut twin = Twin::with_motion(false, || page_of(Md3LinearProgress::determined(0.5)));
    twin.assert_rests("determinate bar");
    twin.change_first::<Md3LinearProgress>(|p| p.set_progress(None));
    twin.frames(1);
    let idle = twin.live.root_widget().map(|r| r.tick_idle());
    assert_eq!(idle, Some(false), "an indeterminate bar animates");
    twin.change_first::<Md3LinearProgress>(|p| p.set_progress(Some(0.5)));
    twin.assert_same("back to determinate");
    twin.assert_rests("determinate bar again");
}

// ---- File drop zone ----

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_file_drop_zone_changed_through_its_setters_paints_as_from_scratch() {
    assert!(Md3FileDropZone::default().retains_paint());
    let build = || page_of(Md3FileDropZone::default());
    let changes: Vec<Change<Md3FileDropZone>> = vec![
        ("drag over", |z| z.set_drag_over(true)),
        ("drag out", |z| z.set_drag_over(false)),
        ("dropped list", |z| {
            z.set_dropped_files(vec!["R53 photo.png".into(), "R53 note.txt".into()]);
        }),
        ("added files", |z| {
            z.add_dropped_files(["R53 report.pdf".to_string()]);
        }),
        ("cleared", |z| z.set_dropped_files(Vec::new())),
    ];
    let twin = every_setter_shows("file drop zone", build, changes);
    assert!(
        !twin.live_shows("R53 photo.png"),
        "the cleared list is gone"
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_file_drop_zone_shows_the_files_set_on_it() {
    let mut twin = Twin::new(|| page_of(Md3FileDropZone::default()));
    twin.change_first::<Md3FileDropZone>(|z| {
        z.set_dropped_files(vec!["C:/R53/photo.png".into()]);
    });
    twin.assert_same("dropped list");
    assert!(twin.live_shows("photo.png"), "the label lists the file");
}

// ---- Loading indicator ----

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_loading_indicator_changed_through_its_setters_paints_as_from_scratch() {
    assert!(Md3LoadingIndicator::new("x").retains_paint());
    let build = || page_of(Md3LoadingIndicator::determinate("R53", 0.3));
    let changes: Vec<Change<Md3LoadingIndicator>> = vec![
        ("contained", |l| {
            l.set_variant(LoadingIndicatorVariant::Contained)
        }),
        ("progress", |l| l.set_progress(0.8)),
        ("uncontained", |l| {
            l.set_variant(LoadingIndicatorVariant::Uncontained);
        }),
    ];
    every_setter_shows("loading indicator", build, changes);
}

// ---- Tooltip ----

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_tooltip_changed_through_its_setters_paints_as_from_scratch() {
    assert!(Md3Tooltip::new("x").retains_paint());
    let build = || page_of(Md3Tooltip::new("R53 Hint"));
    let changes: Vec<Change<Md3Tooltip>> = vec![
        ("shown", |t| t.show_at(60.0, 60.0)),
        ("moved", |t| t.set_position(120.0, 80.0)),
        ("text", |t| t.set_text("R53 Hint longer")),
        ("hidden", |t| t.hide()),
        ("moved while hidden", |t| t.set_position(10.0, 10.0)),
        ("shown again", |t| t.show_at(30.0, 90.0)),
    ];
    let twin = every_setter_shows("tooltip", build, changes);
    assert!(twin.live_shows("R53 Hint longer"), "the new text is shown");
}

// ---- Context menu ----

fn menu_items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("a", "R53 Open"),
        Md3MenuItem::new("b", "R53 Save"),
        Md3MenuItem::new("c", "R53 Close"),
    ]
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_context_menu_changed_through_its_setters_paints_as_from_scratch() {
    assert!(Md3ContextMenu::new(menu_items()).retains_paint());
    let build = || page_of(Md3ContextMenu::new(menu_items()));
    let changes: Vec<Change<Md3ContextMenu>> = vec![
        ("open", |m| m.show(40.0, 40.0)),
        ("highlight", |m| m.set_hovered_index(Some(1))),
        ("highlight cleared", |m| m.set_hovered_index(None)),
        ("moved", |m| {
            m.set_x(80.0);
            m.set_y(60.0);
        }),
        ("wider", |m| m.set_width(260.0)),
        ("shorter", |m| m.set_max_height(Some(90.0))),
        ("items", |m| {
            m.set_items(vec![
                Md3MenuItem::new("d", "R53 Copy"),
                Md3MenuItem::new("e", "R53 Paste").disabled(),
            ]);
        }),
        ("selected", |m| m.set_selected_id(Some("d".into()))),
        ("closed", |m| m.dismiss()),
    ];
    every_setter_shows("context menu", build, changes);
}

/// A pointer over an open menu lights the item under it, as a frame painted
/// from scratch shows it.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn an_open_context_menu_follows_the_pointer_as_from_scratch() {
    let mut twin = Twin::new(|| page_of(Md3ContextMenu::new(menu_items())));
    twin.change_first::<Md3ContextMenu>(|m| m.show(40.0, 40.0));
    twin.assert_same("open");
    let rect = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    let item = LogicalPoint::new(rect.x + 30.0, rect.y + rect.height * 0.5);
    twin.both(|app| {
        app.pointer_moved(item);
    });
    twin.assert_same("pointer over an item");
    twin.assert_rests("menu with a lit item");
}

// ---- Select ----

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_select_changed_through_its_setters_paints_as_from_scratch() {
    assert!(Md3Select::new("x", ["a"]).retains_paint());
    let build = || page_of(Md3Select::new("R53 Cor", ["Blue", "Green", "Purple"]));
    let changes: Vec<Change<Md3Select>> = vec![
        ("selection", |s| {
            assert!(s.set_selected_index(Some(1)).is_ok());
        }),
        ("open", |s| s.set_open(true)),
        ("closed", |s| s.set_open(false)),
        ("label", |s| s.set_label("R53 Tom")),
        ("options", |s| s.set_options(["R53 Cyan", "R53 Magenta"])),
        ("disabled", |s| s.set_disabled(true)),
        ("enabled", |s| s.set_disabled(false)),
        ("cleared", |s| {
            assert!(s.set_selected_index(None).is_ok());
        }),
    ];
    let twin = every_setter_shows("select", build, changes);
    assert!(twin.live_shows("R53 Tom"), "the new label is shown");
}

/// A click opens the list and a second one, on an option, chooses it: each
/// frame is the one painted from scratch, and the page rests after.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_select_opened_and_chosen_by_clicks_paints_as_from_scratch() {
    let mut twin = Twin::new(|| page_of(Md3Select::new("R53 Cor", ["Blue", "Green"])));
    let at = twin.center();
    twin.click(at);
    twin.assert_same("opened by a click");
    let rect = twin.live.widget_rect(twin.ids.0).unwrap_or_default();
    let last = LogicalPoint::new(rect.x + 40.0, rect.y + rect.height - 10.0);
    twin.click(last);
    twin.assert_same("option chosen");
    twin.assert_rests("select after the choice");
}

// ---- Text field ----

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_text_field_changed_through_its_setters_paints_as_from_scratch() {
    assert!(Md3TextField::new("x").retains_paint());
    let build = || page_of(Md3TextField::new("R53 Name"));
    let changes: Vec<Change<Md3TextField>> = vec![
        ("value", |f| f.set_value("R53 value")),
        ("label", |f| f.set_label("R53 Full name")),
        ("placeholder", |f| {
            f.set_value("");
            f.set_placeholder("R53 type");
        }),
        ("error", |f| f.set_error_text(Some("R53 error".into()))),
        ("error cleared", |f| f.set_error_text(None)),
        ("supporting", |f| {
            f.set_supporting_text(Some("R53 support".into()))
        }),
        ("max length", |f| f.set_max_length(Some(20))),
        ("filled", |f| f.set_variant(TextFieldVariant::Filled)),
        ("leading icon", |f| {
            f.set_leading_icon(Some(md3_icons::Md3IconPaths::SEARCH));
        }),
        ("trailing action", |f| {
            f.set_trailing_action(Some(TrailingAction::Clear));
        }),
        ("prefix and suffix", |f| {
            f.set_value("12");
            f.set_prefix("R$");
            f.set_suffix("kg");
        }),
        ("focused", |f| f.set_focused(true)),
        ("caret", |f| f.set_cursor_pos(1)),
        ("selection", |f| f.set_selection_anchor(Some(0))),
        ("composition", |f| f.set_preedit_text(Some("ã".into()))),
        ("composition cleared", |f| f.set_preedit_text(None)),
        ("password", |f| f.set_password(true)),
        ("password shown", |f| f.set_show_password(true)),
        ("readonly", |f| f.set_readonly(true)),
        ("disabled", |f| f.set_disabled(true)),
        ("enabled", |f| {
            f.set_disabled(false);
            f.set_readonly(false);
        }),
        ("cleared", |f| f.zeroize_value()),
    ];
    let twin = every_setter_shows("text field", build, changes);
    assert!(
        twin.live_shows("R53 support"),
        "the supporting text is shown"
    );
}

/// A click focuses the field and typing changes it: each frame is the one
/// painted from scratch.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_text_field_focused_by_a_click_paints_as_from_scratch() {
    let mut twin = Twin::new(|| page_of(Md3TextField::new("R53 Name").with_value("R53 value")));
    let at = twin.center();
    twin.click(at);
    twin.assert_same("text field focused");
    twin.change_first::<Md3TextField>(|f| f.set_value("R53 other value"));
    twin.assert_same("text field value while focused");
}

// ---- Button ----

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_button_changed_through_its_setters_paints_as_from_scratch() {
    assert!(Md3Button::new("x", ButtonVariant::Filled).retains_paint());
    let build = || page_of(Md3Button::new("R53 Save", ButtonVariant::Filled));
    let changes: Vec<Change<Md3Button>> = vec![
        ("label", |b| b.set_label("R53 Record")),
        ("variant", |b| b.set_variant(ButtonVariant::Outlined)),
        ("icon", |b| {
            b.set_icon_path(Some(md3_icons::Md3IconPaths::ADD))
        }),
        ("destructive", |b| b.set_destructive(true)),
        ("selected", |b| b.set_selected(Some(true))),
        ("corners", |b| {
            b.set_style(
                md3_design::app_style::StyleOverride::NONE
                    .radii(md3_design::tokens::CornerRadius4::all(6.0)),
            );
        }),
        ("disabled", |b| b.set_disabled(true)),
        ("enabled", |b| b.set_disabled(false)),
        ("no icon", |b| b.set_icon_path(None)),
    ];
    let mut twin = every_setter_shows("button", build, changes);
    assert!(twin.live_shows("R53 Record"), "the new label is shown");
    // Hover and a click, through events.
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same("button: hover");
    twin.click(at);
    twin.assert_same("button: click");
    twin.assert_rests("button after a click");
}
