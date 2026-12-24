//! Correctness of the geometry measured once per pass and of
//! the caches of `iron-components`. Each change of an input shows on the
//! next frame exactly as a frame painted from scratch (the twin of
//! `retained_twin`), and the geometry the passes share equals the public
//! one.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{DatePickerView, Md3DatePicker};

/// The accessibility pass measures the header once; every node it gives
/// is still on the cell the public geometry gives, in each grid and on a
/// narrow width (the short title, which may wrap).
#[test]
fn the_date_picker_passes_share_the_public_geometry() {
    for width in [320.0, 260.0, 180.0] {
        let rect = LayoutRect::new(10.0, 20.0, width, 420.0);
        let mut picker = Md3DatePicker::new(2026, 11);
        let nodes = picker.virtual_accessibility_nodes(rect);
        let cells = picker.get_month_grid().cells.len();
        for (index, node) in nodes.iter().skip(nodes.len() - cells).enumerate() {
            let expected = picker.day_bounds(rect, index).unwrap().intersect(rect);
            assert_eq!(node.bounds, expected, "day {index} at {width}");
        }
        picker.set_view(DatePickerView::Years);
        let nodes = picker.virtual_accessibility_nodes(rect);
        // Only the visible years have nodes; each one is matched by
        // its label.
        for node in nodes.iter().skip(1) {
            let year: i32 = node.label.as_deref().unwrap().parse().unwrap();
            let index = (year - picker.year_range().0) as usize;
            // Clipped to the body under the header: same column and width.
            let expected = picker.year_bounds(rect, index).unwrap();
            // (The clip may round the right edge by one ulp.)
            assert!(
                (node.bounds.x - expected.x).abs() < 1e-3
                    && (node.bounds.width - expected.width).abs() < 1e-3,
                "year {index} at {width}: {:?} vs {expected:?}",
                node.bounds
            );
            assert!(node.bounds.y >= expected.y, "year {index} at {width}");
        }
        picker.set_view(DatePickerView::Months);
        let nodes = picker.virtual_accessibility_nodes(rect);
        for (index, node) in nodes.iter().skip(1).enumerate() {
            let expected = picker.month_bounds(rect, index).unwrap().intersect(rect);
            assert_eq!(node.bounds, expected, "month {index} at {width}");
        }
    }
}

fn scaffold_of(labels: &[&str]) -> iron_engine_ui::widgets::Md3AdaptiveScaffold {
    use iron_engine_ui::widgets::{Md3AdaptiveScaffold, NavigationItem};
    Md3AdaptiveScaffold::new(
        labels
            .iter()
            .enumerate()
            .map(|(i, l)| NavigationItem::new(*l, md3_icons::Md3IconPaths::HOME, i == 0))
            .collect(),
    )
}

/// The item height is kept per width; it follows a new width and new
/// items exactly as a scaffold measured from scratch.
#[test]
fn the_scaffold_item_geometry_follows_width_and_items() {
    let short = ["R52 Home", "R52 Profile", "R52 Settings"];
    let long = [
        "R52 Home with a label much longer than the drawer width",
        "R52 Profile",
        "R52 Settings",
    ];
    let mut kept = scaffold_of(&short);
    for (labels, widths) in [
        (&short, [1200.0, 700.0, 400.0]),
        (&long, [400.0, 1200.0, 700.0]),
    ] {
        if labels == &long {
            kept.set_items(scaffold_of(&long).items().to_vec());
        }
        for width in widths {
            let rect = LayoutRect::new(0.0, 0.0, width, 800.0);
            let fresh = scaffold_of(labels);
            for index in 0..labels.len() {
                assert_eq!(
                    kept.navigation_item_bounds(rect, index),
                    fresh.navigation_item_bounds(rect, index),
                    "item {index} at {width}"
                );
            }
        }
    }
}

fn crumbs() -> iron_engine_ui::widgets::Md3Breadcrumb {
    use iron_engine_ui::widgets::{BreadcrumbItem, Md3Breadcrumb};
    Md3Breadcrumb::new(
        (0..8)
            .map(|i| BreadcrumbItem::new(format!("R52 folder number {i}")))
            .collect(),
    )
}

/// The trail kept for the last width follows a new width (collapsing
/// and expanding) exactly as a trail planned from scratch.
#[test]
fn the_breadcrumb_plan_follows_the_width() {
    let theme = WinitApp::new("R52", 300, 200);
    let theme = theme.theme_manager();
    let kept = crumbs();
    for width in [900.0, 300.0, 140.0, 900.0, 520.0] {
        let rect = LayoutRect::new(0.0, 0.0, width, 48.0);
        let fresh = crumbs();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        kept.render_text(rect, rect, theme, &mut a);
        fresh.render_text(rect, rect, theme, &mut b);
        assert_eq!(a, b, "text at {width}");
        let (mut a, mut b) = (Vec::new(), Vec::new());
        kept.render(rect, rect, theme, &mut a);
        fresh.render(rect, rect, theme, &mut b);
        assert_eq!(a, b, "shapes at {width}");
    }
}

/// A slide is painted with the pages moved by a paint offset, laid out
/// only when the window of pages changes; every frame of the slide (with
/// motion on) equals a frame painted from scratch, and so does the end.
#[test]
#[cfg(feature = "components-media")]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn every_frame_of_a_carousel_slide_shows_as_painted_from_scratch() {
    use crate::retained_twin::Twin;
    use iron_engine_ui::widgets::{CarouselController, Md3Carousel};
    use std::cell::RefCell;
    use std::rc::Rc;
    let controllers: Rc<RefCell<Vec<CarouselController>>> = Rc::default();
    let built = controllers.clone();
    let mut twin = Twin::with_motion(false, move || {
        let controller = CarouselController::default();
        built.borrow_mut().push(controller.clone());
        let pages: Vec<Box<dyn Widget>> = (0..12)
            .map(|i| Box::new(Md3Text::new(format!("R52 page {i}"))) as Box<dyn Widget>)
            .collect();
        let carousel = Md3Carousel::new(pages, controller).with_page_width(180.0);
        let id = carousel.id();
        let mut col = FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
        );
        col.add_child(carousel);
        (col, id)
    });
    let controllers = controllers.borrow().clone();
    for target in [3, 7, 1] {
        twin.outside(&controllers, |c| c.select(target));
        for frame in 0..40 {
            twin.frames(1);
            twin.compare(&format!("slide to {target}, frame {frame}"));
        }
        assert!(
            twin.live_shows(&format!("R52 page {target}")),
            "page {target} is shown"
        );
    }
}

/// The toasts keep their wrapped message per width; showing toasts of
/// different lengths, and removing one (the stack moves), shows on every
/// frame as painted from scratch (under reduced motion: the two windows
/// start their springs on different frames).
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn toasts_with_kept_wraps_show_as_painted_from_scratch() {
    use crate::retained_twin::Twin;
    use iron_engine_ui::widgets::{Md3ToastHost, Notification, NotificationController};
    use std::cell::RefCell;
    use std::rc::Rc;
    let controllers: Rc<RefCell<Vec<NotificationController>>> = Rc::default();
    let built = controllers.clone();
    let mut twin = Twin::new(move || {
        let controller = NotificationController::new().with_max_visible(3);
        built.borrow_mut().push(controller.clone());
        let host = Md3ToastHost::new(controller, Md3Text::new("R52 page"));
        let id = host.id();
        (host, id)
    });
    let controllers = controllers.borrow().clone();
    let messages = [
        "R52 short",
        "R52 a message much longer, which needs to wrap into several lines to fit the notice width",
        "R52 medium, with an action",
    ];
    let mut ids = Vec::new();
    for message in messages {
        let shown = RefCell::new(Vec::new());
        twin.outside(&controllers, |c| {
            shown
                .borrow_mut()
                .push(c.show(Notification::new(message).with_action_label("Open")));
        });
        ids.push(shown.into_inner());
        for frame in 0..30 {
            twin.frames(1);
            twin.compare(&format!("{message}, frame {frame}"));
        }
    }
    let middle: Vec<_> = ids.get(1).cloned().unwrap_or_default();
    // `outside` changes the fresh window first, then the live one.
    let pairs: Vec<_> = controllers.iter().zip(middle.iter().rev()).collect();
    twin.outside(&pairs, |(c, id)| {
        c.dismiss(**id);
    });
    for frame in 0..30 {
        twin.frames(1);
        twin.compare(&format!("after a dismiss, frame {frame}"));
    }
}

/// A snackbar rests while its message stays on screen (the conductor
/// owns the deadline), and every change of the controller (a message, its
/// end, a new message of another length) shows as painted from scratch.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_snackbar_rests_with_a_message_and_follows_its_controller() {
    use crate::retained_twin::Twin;
    use iron_engine_ui::widgets::{
        Md3Snackbar, SnackbarController, SnackbarDuration, SnackbarMessage,
    };
    use std::cell::RefCell;
    use std::rc::Rc;
    let controllers: Rc<RefCell<Vec<SnackbarController>>> = Rc::default();
    let built = controllers.clone();
    let mut twin = Twin::new(move || {
        let controller = SnackbarController::new();
        built.borrow_mut().push(controller.clone());
        let snackbar = Md3Snackbar::new(controller);
        let id = snackbar.id();
        let mut col = FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
        );
        col.add_child(Md3Text::new("R52 page"));
        col.add_child(snackbar);
        (col, id)
    });
    twin.assert_rests("no message");
    let controllers = controllers.borrow().clone();
    for text in [
        "R52 saved",
        "R52 a message much longer, which wraps into more than one line at the snackbar width",
    ] {
        twin.outside(&controllers, |c| {
            c.show(
                SnackbarMessage::new(text)
                    .with_action("Undo")
                    .with_duration(SnackbarDuration::Indefinite),
            );
        });
        twin.assert_same(&format!("shown: {text}"));
        assert!(twin.live_shows("R52"), "the message is drawn");
        twin.assert_rests(&format!("resting with: {text}"));
        twin.outside(&controllers, SnackbarController::dismiss);
        twin.assert_same(&format!("dismissed: {text}"));
        twin.assert_rests(&format!("after: {text}"));
    }
}

/// The natural widths a button group keeps follow a new size exactly
/// as a group measured from scratch, and so do its button boxes.
#[test]
fn the_button_group_widths_follow_its_size() {
    use iron_engine_ui::widgets::{ButtonGroupItem, ButtonGroupVariant, Md3ButtonGroup};
    let group = || {
        let items = ["R52 Day", "R52 Week", "R52 Month"]
            .into_iter()
            .map(ButtonGroupItem::text)
            .collect();
        Md3ButtonGroup::new("R52", items, ButtonGroupVariant::Standard)
    };
    let mut kept = group();
    let rect = LayoutRect::new(0.0, 0.0, 600.0, 56.0);
    let _ = kept.button_rects(rect);
    for size in [
        IconButtonSize::Large,
        IconButtonSize::ExtraSmall,
        IconButtonSize::Small,
    ] {
        kept.set_size(size);
        let mut fresh = group();
        fresh.set_size(size);
        assert_eq!(kept.natural_widths(), fresh.natural_widths(), "{size:?}");
        assert_eq!(
            kept.button_rects(rect),
            fresh.button_rects(rect),
            "{size:?}"
        );
    }
}

/// An open modal remembers that its content is clean until something is
/// marked; a content change of layout (a bound text that grows and wraps)
/// still shows as painted from scratch, and the page rests after it.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn an_open_modal_follows_a_content_change_of_layout() {
    use crate::retained_twin::Twin;
    use iron_engine_ui::core::graph::Signal;
    use iron_engine_ui::widgets::ModalController;
    use std::cell::RefCell;
    use std::rc::Rc;
    type Handles = Rc<RefCell<Vec<(ModalController, Signal<String>)>>>;
    let handles: Handles = Rc::default();
    let built = handles.clone();
    let mut twin = Twin::new(move || {
        let controller = ModalController::new();
        let text = Signal::new("R52 short".to_owned());
        built.borrow_mut().push((controller.clone(), text));
        let mut content = FlexContainer::col();
        content.add_child(Md3Text::new(text));
        for i in 0..20 {
            content.add_child(Md3Text::new(format!("R52 line {i}")));
        }
        let modal = Md3Modal::new(Md3Text::new("R52 page"), content, controller);
        let id = modal.id();
        (modal, id)
    });
    let handles = handles.borrow().clone();
    twin.outside(&handles, |(c, _)| c.open());
    twin.assert_same("opened");
    for value in [
        "R52 a text much longer, which wraps into several lines inside the dialog and changes the content height",
        "R52 again short",
    ] {
        twin.outside(&handles, |(_, s)| s.set(value.to_owned()));
        twin.assert_same(&format!("content: {value}"));
        let shown = {
            let (_, _, _, overlay) = twin.live.frame_commands();
            overlay.iter().any(|t| t.text.contains("R52 again") || t.text.contains("R52 a text"))
        };
        assert!(shown, "the new content is drawn");
    }
}
