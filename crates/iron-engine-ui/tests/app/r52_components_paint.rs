//! The components of `iron-components` that changed their look
//! through public fields with no mark, and so painted again on every frame
//! (`retains_paint() == false`), retain their paint now. Each change, made
//! through a setter (or, for the pickers, by writing the public field) on a
//! page at rest, shows on the next frame exactly as a frame painted from
//! scratch, in the twin of `retained_twin`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::retained_twin::Twin;
use iron_engine_ui::core::dirty::{Dirty, DirtyFlags};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, FabMenuItem, Md3ButtonGroup,
    Md3ColorPicker, Md3DatePicker, Md3FabMenu, Md3Material, Md3OtpField, Md3PasswordField,
    Md3ProgressIndicator, Md3Rating, Md3SearchBar, Md3SegmentedButton, Md3SelectableTile,
    Md3Slider, Md3SplitButton, Md3SplitPane, Md3TimePicker, Md3ToastHost, Md3TopAppBar,
    Notification, NotificationController, ProgressController, SegmentedButtonMode,
    SegmentedButtonSegment, SplitButtonVariant, SplitPaneAxis,
};
use md3_design::color::{Argb, Hct};
use md3_design::motion::{CalendarDate, DialMode};
use std::cell::RefCell;
use std::rc::Rc;

type Change<T> = (&'static str, fn(&mut T));
type Pending = Rc<RefCell<Vec<Box<dyn FnOnce(&mut Box<dyn Widget>)>>>>;
type Wake = Rc<RefCell<Option<std::sync::Arc<dyn Fn() + Send + Sync>>>>;
/// Whether the widget told the tree about the last change: a paint or layout
/// mark, or (the pickers' public fields) a layout that is no longer clean.
type Noticed = Rc<std::cell::Cell<Option<bool>>>;

/// The page under test (a padded column, the widget first), behind a probe
/// that changes the widget the way an app does from a handler: on the UI
/// thread, between frames, with no mark of its own. The twin's
/// `change_first` goes through `root_widget_mut`, which binds the wake
/// notifier again on the next frame, and that pushes the motion policy and
/// ticks every widget, marking each one's paint: a setter that forgot its
/// mark would still show. The probe asks only for a tick visit (a `TICK`
/// mark on the column, which paints nothing) and wakes the host with the
/// tree's own notifier, as a signal write does: the widget is repainted only
/// if its own change marked it.
struct Probe {
    col: FlexContainer,
    pending: Pending,
    wake: Wake,
    noticed: Noticed,
}

impl std::fmt::Debug for Probe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Probe")
            .field("col", &self.col)
            .finish_non_exhaustive()
    }
}

impl Widget for Probe {
    iron_engine_ui::delegate_widget! {
        col;
        fn tick_idle(&self) -> bool {
            self.pending.borrow().is_empty() && self.col.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let changes: Vec<_> = self.pending.borrow_mut().drain(..).collect();
            for change in changes {
                if let Some(widget) = self.col.children_mut().first_mut() {
                    change(widget);
                    let marked = widget
                        .dirty_flags()
                        .is_some_and(|f| f.is_dirty(Dirty::PAINT | Dirty::TEXT | Dirty::LAYOUT));
                    self.noticed.set(Some(marked || !widget.layout_clean()));
                }
            }
            iron_engine_ui::core::widget::tick_child(&mut self.col, dt)
        }
        fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
            *self.wake.borrow_mut() = Some(wake.clone());
            self.col.set_wakeup_notifier(wake);
        }
    }
}

/// One window's way into its probe.
#[derive(Clone)]
struct Handle {
    pending: Pending,
    flags: DirtyFlags,
    wake: Wake,
    noticed: Noticed,
}

impl Handle {
    fn push<T: Widget + 'static>(&self, change: fn(&mut T)) {
        self.noticed.set(None);
        self.pending.borrow_mut().push(Box::new(move |widget| {
            let widget = widget.downcast_mut::<T>();
            assert!(
                widget.is_some(),
                "the first child is a {}",
                std::any::type_name::<T>()
            );
            if let Some(widget) = widget {
                // The type-erased access marks everything, which
                // would hide a change that marks nothing: those marks are
                // taken back, so only the change's own marks remain.
                if let Some(flags) = widget.dirty_flags() {
                    flags.clear(Dirty::ALL);
                }
                change(widget);
            }
        }));
        self.flags.mark(Dirty::TICK);
        let wake = self.wake.borrow().clone();
        assert!(wake.is_some(), "the probe was given the host's notifier");
        if let Some(wake) = wake {
            wake();
        }
    }
}

fn probe_of(widget: impl Widget + 'static) -> (Probe, WidgetId, Handle) {
    let id = widget.id();
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(24.0).with_gap(8.0);
    col.add_child(widget);
    col.add_child(Md3Text::new("R52 below"));
    let pending = Pending::default();
    let flags = col.dirty_flags().cloned().expect("a column has marks");
    let wake = Wake::default();
    let noticed = Noticed::default();
    let handle = Handle {
        pending: pending.clone(),
        flags,
        wake: wake.clone(),
        noticed: noticed.clone(),
    };
    let probe = Probe {
        col,
        pending,
        wake,
        noticed,
    };
    (probe, id, handle)
}

/// A twin of the page with `build()` under a probe, and the probes' handles
/// (live, then fresh).
fn twin_of<T: Widget + 'static>(build: fn() -> T) -> (Twin, Vec<Handle>) {
    let handles: Rc<RefCell<Vec<Handle>>> = Rc::default();
    let built = handles.clone();
    let twin = Twin::new(move || {
        let (probe, id, handle) = probe_of(build());
        built.borrow_mut().push(handle);
        (probe, id)
    });
    let handles = handles.borrow().clone();
    (twin, handles)
}

/// At rest, frames are skipped whole, unless the widget asks for ordered
/// paint (a material surface, an open search view): such frames are never
/// skipped, whatever the widget retains.
fn assert_rests_unless_ordered(twin: &mut Twin, what: &str) {
    let ordered = twin
        .live
        .root_widget()
        .and_then(|root| root.children().first())
        .is_some_and(|widget| widget.requires_ordered_paint());
    if !ordered {
        twin.assert_rests(what);
    }
}

/// The widget retains its paint, the page rests, and every change, made on
/// the page at rest, shows on the next frame as a frame painted from
/// scratch; a hover and a click on the widget too.
fn assert_changes_show<T: Widget + 'static>(
    what: &str,
    build: fn() -> T,
    changes: Vec<Change<T>>,
) -> (Twin, Vec<Handle>) {
    assert!(build().retains_paint(), "{what} retains its paint");
    assert_setters_show(what, build, changes)
}

/// [`assert_changes_show`] for a widget that repaints on purpose (the
/// slider: drawing it costs less than copying its paint).
fn assert_setters_show<T: Widget + 'static>(
    what: &str,
    build: fn() -> T,
    changes: Vec<Change<T>>,
) -> (Twin, Vec<Handle>) {
    let (mut twin, handles) = twin_of(build);
    assert_rests_unless_ordered(&mut twin, what);
    for (change, apply) in changes {
        twin.outside(&handles, |handle| handle.push::<T>(apply));
        twin.assert_same(&format!("{what}: {change}"));
        assert!(
            handles.iter().all(|h| h.pending.borrow().is_empty()),
            "{what}: {change} was applied in both windows"
        );
        assert!(
            handles.iter().all(|h| h.noticed.get() == Some(true)),
            "{what}: {change} marked the widget (or left its layout unclean)"
        );
        assert_rests_unless_ordered(&mut twin, &format!("{what} after {change}"));
    }
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same(&format!("{what}: hover"));
    twin.click(at);
    twin.assert_same(&format!("{what}: click"));
    twin.both(|app| {
        app.pointer_moved(LogicalPoint::new(590.0, 390.0));
    });
    twin.assert_same(&format!("{what}: pointer out"));
    (twin, handles)
}
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn every_slider_setter_shows() {
    assert_setters_show::<Md3Slider>(
        "slider",
        || Md3Slider::new("R52 volume", 0.0, 100.0, 50.0),
        vec![
            ("value", |s| s.set_value(20.0)),
            ("disabled", |s| s.set_disabled(true)),
            ("name", |s| s.set_name("R52 other")),
            ("enabled", |s| s.set_disabled(false)),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_rating_follows_every_setter() {
    assert_changes_show::<Md3Rating>(
        "rating",
        || Md3Rating::new("R52 note", 2.0),
        vec![
            ("disabled", |r| r.set_disabled(true)),
            ("enabled", |r| r.set_disabled(false)),
            ("readonly", |r| r.set_readonly(true)),
            ("label", |r| r.set_label("R52 other note")),
            ("interactive", |r| r.set_readonly(false)),
        ],
    );
}

fn group_items() -> Vec<ButtonGroupItem> {
    ["R52 A", "R52 B", "R52 C"]
        .into_iter()
        .map(ButtonGroupItem::text)
        .collect()
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_button_group_retains_its_paint_and_every_setter_shows() {
    assert_changes_show::<Md3ButtonGroup>(
        "button group",
        || Md3ButtonGroup::new("R52 group", group_items(), ButtonGroupVariant::Standard),
        vec![
            ("selection", |g| {
                g.set_selection(ButtonGroupSelection::Single);
                assert_eq!(g.set_selected_indices(&[1]), Ok(()));
            }),
            ("variant", |g| g.set_variant(ButtonGroupVariant::Connected)),
            ("size", |g| g.set_size(IconButtonSize::Medium)),
            ("disabled", |g| g.set_disabled(true)),
            ("name", |g| g.set_name("R52 other group")),
            ("enabled", |g| g.set_disabled(false)),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_split_button_retains_its_paint_and_every_setter_shows() {
    assert_changes_show::<Md3SplitButton>(
        "split button",
        || Md3SplitButton::new("R52 Send", "R52 options"),
        vec![
            ("label", |b| b.set_label("R52 Send to everyone")),
            ("icon", |b| b.set_icon(Some(md3_icons::Md3IconPaths::ADD))),
            ("variant", |b| b.set_variant(SplitButtonVariant::Outlined)),
            ("size", |b| b.set_size(IconButtonSize::Medium)),
            ("expanded", |b| b.set_expanded(true)),
            ("disabled", |b| b.set_disabled(true)),
            ("menu name", |b| b.set_menu_name("R52 more")),
            ("enabled", |b| b.set_disabled(false)),
        ],
    );
}

fn segments() -> Vec<SegmentedButtonSegment> {
    ["R52 Day", "R52 Week", "R52 Month"]
        .into_iter()
        .map(SegmentedButtonSegment::new)
        .collect()
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_segmented_button_retains_its_paint_and_every_setter_shows() {
    assert_changes_show::<Md3SegmentedButton>(
        "segmented button",
        || {
            Md3SegmentedButton::new("R52 period", segments(), SegmentedButtonMode::Multi)
                .expect("three segments")
                .with_selected_indices(vec![0, 2])
        },
        vec![
            ("mode", |s| s.set_mode(SegmentedButtonMode::Single)),
            ("selected", |s| {
                assert_eq!(s.set_segment_selected(1, true), Ok(()))
            }),
            ("disabled", |s| s.set_disabled(true)),
            ("name", |s| s.set_name("R52 other period")),
            ("enabled", |s| s.set_disabled(false)),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_selectable_tile_retains_its_paint_and_every_setter_shows() {
    assert_changes_show::<Md3SelectableTile>(
        "selectable tile",
        || Md3SelectableTile::new("R52 block").with_child(Md3Text::new("R52 block")),
        vec![
            ("disabled", |t| t.set_disabled(true)),
            ("enabled", |t| t.set_disabled(false)),
            ("style", |t| t.style_mut().min_height = CssValue::Dp(160.0)),
            ("set style", |t| {
                let style = t.style().clone().with_padding_all(20.0);
                t.set_layout_style(style);
            }),
        ],
    );
}

/// A tile whose `selected` reads a signal is told when it changes (its
/// watch marks it) and retains its paint; one whose `selected` reads no
/// signal (a `Cell`) is not told, so it is painted again, as before.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_tile_retains_its_paint_only_when_its_selection_is_watched() {
    let cell = std::rc::Rc::new(std::cell::Cell::new(false));
    let plain = Md3SelectableTile::new("R52 block").with_selected_when(move || cell.get());
    assert!(
        !plain.retains_paint(),
        "a plain `selected` is painted again"
    );
    let signals: std::rc::Rc<std::cell::RefCell<Vec<iron_engine_ui::core::graph::Signal<bool>>>> =
        std::rc::Rc::default();
    let built = signals.clone();
    let mut twin = Twin::new(move || {
        let signal = iron_engine_ui::core::graph::Signal::new(false);
        built.borrow_mut().push(signal);
        let tile = Md3SelectableTile::new("R52 block").with_selected_when(move || signal.get());
        assert!(
            tile.retains_paint(),
            "a watched `selected` retains the paint"
        );
        let (probe, id, _) = probe_of(tile);
        (probe, id)
    });
    twin.assert_rests("watched tile");
    let signals = signals.borrow().clone();
    twin.outside(&signals, |signal| signal.set(true));
    twin.assert_same("watched tile selected");
    twin.assert_rests("watched tile after the selection");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn an_otp_field_retains_its_paint_and_shows_typing() {
    let (mut twin, handles) =
        assert_changes_show::<Md3OtpField>("otp field", || Md3OtpField::new(4), vec![]);
    twin.both(|app| {
        app.inject_text_commit("7".into());
    });
    twin.assert_same("otp field: typed");
    twin.outside(&handles, |h| h.push::<Md3OtpField>(Md3OtpField::clear));
    twin.assert_same("otp field: cleared");
    twin.assert_rests("otp field after clear");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_password_field_retains_its_paint_and_shows_typing() {
    let (mut twin, _) = assert_changes_show::<Md3PasswordField>(
        "password field",
        || Md3PasswordField::new("R52 password"),
        vec![("visibility", |p| {
            p.toggle_visibility();
        })],
    );
    twin.both(|app| {
        app.inject_text_commit("R52-Password!".into());
    });
    twin.assert_same("password field: typed");
    twin.assert_rests("password field after typing");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_search_bar_retains_its_paint_and_every_setter_shows() {
    assert_changes_show::<Md3SearchBar>(
        "search bar",
        || Md3SearchBar::new("R52 search"),
        vec![
            ("query", |s| s.set_query("R52 query")),
            ("open", |s| s.set_expanded(true)),
            ("closed", |s| s.set_expanded(false)),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_progress_indicator_retains_its_paint_and_follows_its_controller() {
    assert!(Md3ProgressIndicator::linear(ProgressController::default()).retains_paint());
    let controllers: std::rc::Rc<std::cell::RefCell<Vec<ProgressController>>> =
        std::rc::Rc::default();
    let built = controllers.clone();
    let mut twin = Twin::new(move || {
        let controller = ProgressController::default();
        built.borrow_mut().push(controller.clone());
        let (probe, id, _) = probe_of(Md3ProgressIndicator::linear(controller));
        (probe, id)
    });
    twin.assert_rests("progress");
    let controllers = controllers.borrow().clone();
    for value in [0.25, 0.8] {
        twin.outside(&controllers, |c| c.set_value(value));
        twin.assert_same(&format!("progress at {value}"));
        twin.assert_rests(&format!("progress at {value}"));
    }
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_material_surface_retains_its_paint_and_every_setter_shows() {
    assert_changes_show::<Md3Material>(
        "material surface",
        || {
            Md3Material::new(MaterialStyle::default(), Md3Text::new("R52 glass")).with_layout_style(
                FlexDivStyle::col()
                    .with_width(CssValue::Dp(200.0))
                    .with_height(CssValue::Dp(80.0)),
            )
        },
        vec![
            ("material", |m| {
                let mut style = *m.material();
                style.corner_radius = 24.0;
                style.tint = [0.2, 0.4, 0.8, 0.9];
                m.set_material(style);
            }),
            ("material in place", |m| {
                m.material_mut().corner_radius = 4.0
            }),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_top_app_bar_retains_its_paint_and_every_setter_shows() {
    assert_changes_show::<Md3TopAppBar>(
        "top app bar",
        || Md3TopAppBar::new("R52 Projects"),
        vec![
            ("title", |b| {
                b.set_title("R52 Projects and client contracts")
            }),
            ("icon", |b| {
                b.set_leading_icon(Some(md3_icons::Md3IconPaths::HOME))
            }),
            ("no icon", |b| b.set_leading_icon(None)),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_date_picker_retains_its_paint_and_every_public_write_shows() {
    assert_changes_show::<Md3DatePicker>(
        "date picker",
        || Md3DatePicker::new(2026, 11),
        vec![
            ("selected", |p| {
                p.selected_date = Some(CalendarDate::new(2026, 11, 12))
            }),
            ("today", |p| p.today = Some(CalendarDate::new(2026, 11, 20))),
            ("month", |p| p.month = 12),
            ("year", |p| p.year = 2027),
            ("focused", |p| p.is_focused = true),
            ("next month", Md3DatePicker::next_month),
            ("set selected", |p| p.set_selected_date(None)),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_time_picker_retains_its_paint_and_every_public_write_shows() {
    assert_changes_show::<Md3TimePicker>(
        "time picker",
        || Md3TimePicker::new(10, 30, false),
        vec![
            ("hours", |p| p.hours = 4),
            ("minutes", |p| p.minutes = 45),
            ("pm", |p| p.is_pm = true),
            ("mode", |p| p.mode = DialMode::Minutes),
            ("focused", |p| p.is_focused = true),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_color_picker_retains_its_paint_and_every_public_write_shows() {
    assert_changes_show::<Md3ColorPicker>(
        "color picker",
        || Md3ColorPicker::new(Argb::from_rgb(0x67, 0x50, 0xA4)),
        vec![
            ("color", |p| {
                p.current_hct = Hct::from_argb(Argb::from_rgb(0x10, 0x80, 0x40))
            }),
            ("tone", |p| p.selected_tone_index = 2),
            ("set color", |p| {
                p.set_color(Argb::from_rgb(0xC0, 0x30, 0x30))
            }),
            ("style", |p| {
                p.set_layout_style(FlexDivStyle::col().with_width(CssValue::Dp(420.0)));
            }),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_fab_menu_retains_its_paint_and_opens_and_closes() {
    assert_changes_show::<Md3FabMenu>(
        "fab menu",
        || {
            Md3FabMenu::new(
                "R52 create",
                md3_icons::Md3IconPaths::ADD,
                vec![
                    FabMenuItem::new("R52 note", md3_icons::Md3IconPaths::ADD),
                    FabMenuItem::new("R52 list", md3_icons::Md3IconPaths::HOME),
                ],
            )
        },
        vec![
            ("open", |m| m.set_expanded(true)),
            ("closed", |m| m.set_expanded(false)),
        ],
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_split_pane_takes_its_geometry_from_the_layout_and_follows_its_setters() {
    assert_changes_show::<Md3SplitPane>(
        "split pane",
        || {
            Md3SplitPane::new(
                "R52 panels",
                SplitPaneAxis::Horizontal,
                vec![
                    Box::new(Md3Text::new("R52 left")),
                    Box::new(Md3Text::new("R52 right")),
                ],
            )
        },
        vec![
            ("ratios", |p| p.set_ratios(&[0.3, 0.7])),
            ("active handle", |p| p.set_active_handle(0)),
        ],
    );
}

/// The toast host draws nothing in its own layer; a toast shown by the
/// controller, outside any event, shows as in a frame painted from scratch,
/// and the stack is laid out in the box the layout gave the host.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_toast_host_shows_a_toast_from_its_controller() {
    let controllers: Rc<RefCell<Vec<NotificationController>>> = Rc::default();
    let built = controllers.clone();
    let mut twin = Twin::new(move || {
        let controller = NotificationController::new();
        built.borrow_mut().push(controller.clone());
        let host = Md3ToastHost::new(controller, Md3Text::new("R52 page"));
        let id = host.id();
        (host, id)
    });
    twin.assert_rests("toast host");
    let controllers = controllers.borrow().clone();
    twin.outside(&controllers, |c| {
        c.show(Notification::new("R52 notice saved"));
    });
    twin.assert_same("toast host with a toast");
    let (_, _, _, overlay) = twin.live.frame_commands();
    assert!(
        overlay.iter().any(|t| t.text.contains("R52 notice saved")),
        "the toast is drawn"
    );
}

/// A slide asked by the controller shows as in a frame painted from scratch;
/// the carousel takes the rectangle its gestures use from the layout.
#[test]
#[cfg(feature = "components-media")]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_carousel_follows_its_controller() {
    use iron_engine_ui::widgets::{CarouselController, Md3Carousel};
    let controllers: Rc<RefCell<Vec<CarouselController>>> = Rc::default();
    let built = controllers.clone();
    let mut twin = Twin::new(move || {
        let controller = CarouselController::default();
        built.borrow_mut().push(controller.clone());
        let pages: Vec<Box<dyn Widget>> = (0..4)
            .map(|i| Box::new(Md3Text::new(format!("R52 page {i}"))) as Box<dyn Widget>)
            .collect();
        page_of_box(Md3Carousel::new(pages, controller).with_page_width(200.0))
    });
    twin.assert_rests("carousel");
    let controllers = controllers.borrow().clone();
    twin.outside(&controllers, |c| c.select(2));
    twin.assert_same("carousel on page 2");
    assert!(twin.live_shows("R52 page 2"), "page 2 is drawn");
    twin.assert_rests("carousel on page 2");
}

fn page_of_box(widget: impl Widget + 'static) -> (FlexContainer, WidgetId) {
    let id = widget.id();
    // Sized, so the carousel has a width and mounts its pages.
    let mut col = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0)),
    );
    col.style = col.style.with_padding_all(24.0);
    col.add_child(widget);
    (col, id)
}
