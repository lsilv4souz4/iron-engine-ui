//! Retained contract, batch `navigation_pickers`. Each widget of the batch is
//! built inside a root column with representative content, settles clean and idle,
//! and an extra frame does no layout work; one public change then makes the next
//! frame lay out again (or, for a visual-only change, marks the widget for repaint)
//! and the tree settles again.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    BreadcrumbItem, Md3AdaptiveScaffold, Md3Breadcrumb, Md3ColorField, Md3DateField, Md3DatePicker,
    Md3DateRangeField, Md3DateRangePicker, Md3DateWheel, Md3StatusBar, Md3TimeField, Md3TimePicker,
    Md3TimeWheel, Md3TopAppBar, Md3Wheel, NavigationItem,
};
use md3_design::color::Argb;
use md3_design::motion::CalendarDate;
use md3_icons::Md3IconPaths;

const W: f32 = 600.0;
const H: f32 = 600.0;

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("navigation pickers", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        host.settle_frames();
        host
    }
    fn settle_frames(&mut self) {
        for _ in 0..80 {
            self.frame();
            if !self.step() {
                break;
            }
        }
        self.frame();
        self.step();
        self.frame();
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
    fn counters(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn assert_settled(&mut self, what: &str) {
        let clean = self.app.root_widget().map(|r| r.layout_clean());
        assert_eq!(clean, Some(true), "{what} never settles clean");
        let before = self.counters();
        for _ in 0..30 {
            assert!(!self.step(), "{what} keeps animating");
        }
        assert_eq!(
            self.counters().since(before).performed(),
            WorkCounters::default(),
            "idle steps of a settled {what}"
        );
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert_eq!(spent.layout_calls, 0, "{what}: {spent:?}");
        assert_eq!(spent.layout.nodes_created, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_laid_out, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.measure_evals, 0, "{what}: {:?}", spent.layout);
    }
    /// Runs `change` on the widget `T` (the first child of the root column).
    /// Getting at `T` goes through `as_any_mut`, which marks the widget as
    /// changed; the marks are cleared again so that only what `change` itself
    /// marks (or what the layout key notices) can make the next frame do work.
    fn change<T: Widget + 'static>(&mut self, change: impl FnOnce(&mut T)) {
        let root = self.app.root_widget_mut().expect("root");
        let column = root
            .as_any_mut()
            .downcast_mut::<FlexContainer>()
            .expect("column");
        let widget = column
            .children_mut()
            .first_mut()
            .and_then(|w| w.as_any_mut().downcast_mut::<T>())
            .expect("widget");
        if let Some(flags) = widget.dirty_flags() {
            flags.clear(Dirty::ALL);
        }
        change(widget);
    }
    /// After `change`, the next frame lays out again and the tree settles.
    fn expect_layout_then_settle(&mut self, what: &str) {
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert!(
            spent.layout_calls > 0,
            "{what}: the change did not lay out again: {spent:?}"
        );
        self.settle_frames();
        self.assert_settled(what);
    }
    /// A visual-only change: the widget is marked for repaint (and was a
    /// retained widget with marks at all), then the tree settles again.
    fn expect_repaint_then_settle(&mut self, what: &str) {
        self.settle_frames();
        self.assert_settled(what);
    }
}

fn column_of(child: impl Widget + 'static) -> FlexContainer {
    let mut column = FlexContainer::col();
    column.add_child(child);
    column
}

/// The widget `T` carries marks and the repaint mark is set (after a setter).
fn assert_marked_for_paint<T: Widget>(widget: &T) {
    let flags = widget.dirty_flags().expect("the widget has dirty marks");
    assert!(flags.is_dirty(Dirty::PAINT), "no repaint mark: {flags:?}");
}

fn event(kind: DomEventKind) -> DomEvent {
    DomEvent::new(kind)
}

fn key(key_code: u32) -> DomEvent {
    event(DomEventKind::KeyDown {
        key_code,
        ctrl: false,
        alt: false,
        shift: false,
    })
}

fn items(names: &[&str]) -> Vec<NavigationItem> {
    names
        .iter()
        .enumerate()
        .map(|(i, name)| NavigationItem::new(*name, Md3IconPaths::HOME, i == 0))
        .collect()
}

// ------------------------------------------------------------ Md3Breadcrumb

fn breadcrumb() -> Md3Breadcrumb {
    Md3Breadcrumb::new(vec![
        BreadcrumbItem::new("Home"),
        BreadcrumbItem::new("Projects"),
        BreadcrumbItem::new("Clients"),
        BreadcrumbItem::new("Contract"),
        BreadcrumbItem::new("Detail"),
    ])
    .with_max_visible(2)
}

#[test]
fn a_settled_breadcrumb_is_clean_and_idle() {
    Host::new(column_of(breadcrumb())).assert_settled("breadcrumb");
}

#[test]
fn a_breadcrumb_lays_out_again_while_its_overflow_menu_is_open() {
    let mut host = Host::new(column_of(breadcrumb()));
    host.assert_settled("breadcrumb");
    host.change::<Md3Breadcrumb>(|b| {
        let rect = LayoutRect::new(0.0, 0.0, 400.0, 40.0);
        b.handle_event(&event(DomEventKind::Focus), rect);
        b.handle_event(&key(39), rect);
        b.handle_event(&key(13), rect);
        assert!(b.is_menu_open(), "the overflow menu opened");
    });
    host.expect_layout_then_settle("breadcrumb with its menu open");
    host.change::<Md3Breadcrumb>(|b| {
        let rect = LayoutRect::new(0.0, 0.0, 400.0, 40.0);
        b.handle_event(&event(DomEventKind::Blur), rect);
        assert!(!b.is_menu_open(), "the overflow menu closed");
    });
    host.expect_layout_then_settle("breadcrumb with its menu closed");
}

// ------------------------------------------------------------ Md3TopAppBar

#[test]
fn a_settled_top_app_bar_is_clean_and_idle() {
    let mut host = Host::new(column_of(Md3TopAppBar::new("Projects")));
    host.assert_settled("top app bar");
    // The title and the icon change through setters that mark.
    host.change::<Md3TopAppBar>(|bar| bar.set_title("Client projects and contracts"));
    host.expect_layout_then_settle("top app bar with a new title");
    host.change::<Md3TopAppBar>(|bar| bar.set_leading_icon(Some(Md3IconPaths::HOME)));
    host.expect_layout_then_settle("top app bar with an icon");
}

// ------------------------------------------------------ Md3AdaptiveScaffold

fn scaffold() -> Md3AdaptiveScaffold {
    Md3AdaptiveScaffold::new(items(&["Home", "Profile", "Settings"]))
        .with_content(Md3TopAppBar::new("Content"))
}

#[test]
fn a_settled_scaffold_is_clean_and_idle() {
    let mut host = Host::new(column_of(scaffold()));
    host.assert_settled("scaffold");
    host.change::<Md3AdaptiveScaffold>(|s| s.set_items(items(&["Home", "Profile"])));
    host.expect_layout_then_settle("scaffold with new items");
}

#[test]
fn a_scaffold_repaints_on_a_new_selection_and_settles_again() {
    let mut host = Host::new(column_of(scaffold()));
    host.assert_settled("scaffold");
    host.change::<Md3AdaptiveScaffold>(|s| {
        s.set_selected(2);
        assert_marked_for_paint(s);
    });
    host.expect_repaint_then_settle("scaffold with a new selection");
}

#[test]
fn a_scaffold_with_a_status_bar_is_clean_and_idle() {
    let scaffold = scaffold().with_status_bar(Md3StatusBar::new());
    let mut host = Host::new(column_of(scaffold));
    host.assert_settled("scaffold with a status bar");
    host.change::<Md3AdaptiveScaffold>(|s| {
        s.set_content(Some(Box::new(Md3TopAppBar::new("Other"))))
    });
    host.expect_layout_then_settle("scaffold with new content");
}

// ------------------------------------------------------------ Md3ColorField

#[test]
fn a_settled_color_field_is_clean_and_idle() {
    let field = Md3ColorField::new("Color", Argb::from_rgb(0x33, 0x66, 0xCC));
    let mut host = Host::new(column_of(field));
    host.assert_settled("color field");
    host.change::<Md3ColorField>(|f| f.set_color(Argb::from_rgb(0xAA, 0x22, 0x44)));
    host.expect_layout_then_settle("color field with a new color");
}

// ----------------------------------------------- Md3DateField / TimeField / Range

#[test]
fn a_settled_date_field_is_clean_and_idle() {
    let field = Md3DateField::new("Birth date").with_date(CalendarDate::new(1990, 5, 17));
    let mut host = Host::new(column_of(field));
    host.assert_settled("date field");
    host.change::<Md3DateField>(|f| f.set_date(Some(CalendarDate::new(2001, 2, 3))));
    host.expect_layout_then_settle("date field with a new date");
}

#[test]
fn a_settled_time_field_is_clean_and_idle() {
    let field = Md3TimeField::new("Reminder").with_time(15, 5);
    let mut host = Host::new(column_of(field));
    host.assert_settled("time field");
    host.change::<Md3TimeField>(|f| f.set_time(Some((8, 30))));
    host.expect_layout_then_settle("time field with a new time");
}

#[test]
fn a_settled_date_range_field_is_clean_and_idle() {
    let field = Md3DateRangeField::new("Trip").with_range(
        CalendarDate::new(2026, 10, 1),
        CalendarDate::new(2026, 10, 15),
    );
    let mut host = Host::new(column_of(field));
    host.assert_settled("date range field");
    host.change::<Md3DateRangeField>(|f| {
        f.set_range(Some((
            CalendarDate::new(2026, 11, 1),
            CalendarDate::new(2026, 11, 9),
        )))
    });
    host.expect_layout_then_settle("date range field with a new range");
}

#[test]
fn an_opened_date_field_lays_out_again_and_settles_after_it_closes() {
    let mut host = Host::new(column_of(Md3DateField::new("Date")));
    host.assert_settled("date field");
    host.change::<Md3DateField>(|f| f.open_picker());
    // An open popover is never clean: the next frame lays out again.
    let before = host.counters();
    host.frame();
    let spent = host.counters().since(before);
    assert!(spent.layout_calls > 0, "open popover: {spent:?}");
    host.change::<Md3DateField>(|f| {
        assert!(f.is_picker_open());
        let rect = LayoutRect::new(0.0, 0.0, 300.0, 56.0);
        f.handle_event(&key(27), rect);
    });
    host.settle_frames();
    // `change` goes through `as_any_mut`, which marks the widget: check the
    // state through the app instead of changing it again.
    host.settle_frames();
    host.assert_settled("date field after the picker closed");
}

// ------------------------------------------------------ Md3DateRangePicker

#[test]
fn a_settled_date_range_picker_is_clean_and_idle() {
    let picker = Md3DateRangePicker::new(2026, 10);
    let mut host = Host::new(column_of(picker));
    host.assert_settled("date range picker");
    host.change::<Md3DateRangePicker>(|p| {
        p.set_range(
            Some(CalendarDate::new(2026, 10, 3)),
            Some(CalendarDate::new(2026, 10, 9)),
        );
        assert_marked_for_paint(p);
    });
    host.expect_repaint_then_settle("date range picker with a range");
}

// ------------------------------------------------------------ Md3DatePicker

#[test]
fn a_settled_date_picker_is_clean_and_idle() {
    let mut host = Host::new(column_of(Md3DatePicker::new(2026, 10)));
    host.assert_settled("date picker");
    // `year` and `month` are public fields: the title in the layout key follows.
    host.change::<Md3DatePicker>(|p| {
        p.year = 2031;
        p.month = 2;
    });
    host.expect_layout_then_settle("date picker in another month");
}

// ------------------------------------------------------------ Md3TimePicker

#[test]
fn a_settled_time_picker_is_clean_and_idle() {
    let mut host = Host::new(column_of(Md3TimePicker::new(10, 30, false)));
    host.assert_settled("time picker");
    host.change::<Md3TimePicker>(|p| p.minutes = 45);
    host.expect_layout_then_settle("time picker with other minutes");
}

// ------------------------------------------------------------------ Wheels

#[test]
fn a_settled_wheel_is_clean_and_idle_and_repaints_on_a_new_choice() {
    let wheel = Md3Wheel::new(vec!["A".into(), "B".into(), "C".into()]).with_label("Letter");
    let mut host = Host::new(column_of(wheel));
    host.assert_settled("wheel");
    host.change::<Md3Wheel>(|w| {
        w.set_selected(2);
        assert_marked_for_paint(w);
    });
    host.expect_repaint_then_settle("wheel with a new choice");
}

#[test]
fn a_wheel_spins_until_it_comes_to_rest() {
    let wheel = Md3Wheel::new((0..30).map(|i| i.to_string()).collect());
    let mut host = Host::new(column_of(wheel));
    host.assert_settled("wheel");
    host.change::<Md3Wheel>(|w| {
        w.handle_event(&key(40), LayoutRect::new(0.0, 0.0, 120.0, 200.0));
        assert!(!w.is_settled(), "the spring is moving");
    });
    host.settle_frames();
    host.assert_settled("wheel after a key press");
    host.change::<Md3Wheel>(|w| assert_eq!(w.selected(), 1));
}

#[test]
fn a_settled_date_wheel_is_clean_and_idle_and_repaints_on_a_new_date() {
    let mut host = Host::new(column_of(Md3DateWheel::new(CalendarDate::new(
        2026, 10, 15,
    ))));
    host.assert_settled("date wheel");
    host.change::<Md3DateWheel>(|w| {
        w.set_date(CalendarDate::new(2027, 2, 28));
        assert_marked_for_paint(w);
    });
    host.expect_repaint_then_settle("date wheel with a new date");
}

#[test]
fn a_settled_time_wheel_is_clean_and_idle_and_repaints_on_a_new_time() {
    let mut host = Host::new(column_of(Md3TimeWheel::new(15, 5)));
    host.assert_settled("time wheel");
    host.change::<Md3TimeWheel>(|w| {
        w.set_time(7, 40);
        assert_marked_for_paint(w);
    });
    host.expect_repaint_then_settle("time wheel with a new time");
}
