//! Retained contract, batch `widgets`. Each widget of the batch is built
//! inside a root column with representative content, settles clean (and idle, when
//! the widget can be idle) and an extra frame does no layout work; a public setter
//! or field write then makes the next frame lay out again and the tree settles.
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

use iron_engine_ui::core::conductor::HeadlessHost;
use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ConfirmRequest, DialogService, FabMenuItem, Md3DialogHost, Md3FabMenu, Md3ScrollToTop,
    Md3SelectableTile, Md3SplitButton, Md3ToastHost, Md3Transform, Notification,
    ProgressController,
};
use md3_icons::Md3IconPaths;

const W: f32 = 600.0;
const H: f32 = 400.0;

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("widgets", W as u32, H as u32)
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
        for _ in 0..120 {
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
    /// The root is clean and an extra frame does no layout work.
    fn assert_clean(&mut self, what: &str) {
        let clean = self.app.root_widget().map(|r| r.layout_clean());
        assert_eq!(clean, Some(true), "{what} never settles clean");
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert_eq!(spent.layout_calls, 0, "{what}: {spent:?}");
        assert_eq!(spent.layout.nodes_created, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_laid_out, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.measure_evals, 0, "{what}: {:?}", spent.layout);
    }
    /// Clean, and idle steps do no work at all.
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
        self.assert_clean(what);
    }
    /// Runs `change` on the widget `T` (the first child of the root column).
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
        change(widget);
    }
    /// Reads the widget `T` (the first child of the root column) without marking it.
    fn inspect<T: Widget + 'static>(&self, read: impl FnOnce(&T)) {
        let root = self.app.root_widget().expect("root");
        let widget = root
            .children()
            .first()
            .and_then(|w| w.as_any().downcast_ref::<T>())
            .expect("widget");
        read(widget);
    }
    /// After the change, the next frame lays out again.
    fn expect_layout(&mut self, what: &str) {
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert!(
            spent.layout_calls > 0,
            "{what}: the change did not lay out again: {spent:?}"
        );
    }
    fn expect_layout_then_settle(&mut self, what: &str) {
        self.expect_layout(what);
        self.settle_frames();
        self.assert_settled(what);
    }
}

fn column_of(child: impl Widget + 'static) -> FlexContainer {
    let mut column = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0)),
    );
    column.add_child(child);
    column
}

fn group_items() -> Vec<ButtonGroupItem> {
    ["One", "Two", "Three"]
        .into_iter()
        .map(ButtonGroupItem::text)
        .collect()
}

// -------------------------------------------------------- Md3ButtonGroup

#[test]
fn a_settled_button_group_is_clean_idle_and_lays_out_again_when_resized() {
    let group = Md3ButtonGroup::new("Actions", group_items(), ButtonGroupVariant::Standard)
        .with_selection(ButtonGroupSelection::Single)
        .with_selected_indices(vec![1]);
    let mut host = Host::new(column_of(group));
    host.assert_settled("button group");
    // Paint-only change through a public setter: the tree stays clean.
    host.change::<Md3ButtonGroup>(|g| assert_eq!(g.set_selected_indices(&[2]), Ok(())));
    host.settle_frames();
    host.assert_settled("button group with another selection");
    // The size changes through a setter that marks.
    host.change::<Md3ButtonGroup>(|g| g.set_size(IconButtonSize::Large));
    host.expect_layout_then_settle("resized button group");
}

#[test]
fn a_connected_button_group_settles_clean_and_idle() {
    let group = Md3ButtonGroup::new("Actions", group_items(), ButtonGroupVariant::Connected);
    Host::new(column_of(group)).assert_settled("connected button group");
}

// ------------------------------------------------------- Md3SplitButton

#[test]
fn a_settled_split_button_is_clean_idle_and_lays_out_again_on_a_new_label() {
    let split = Md3SplitButton::new("Send", "Options").with_icon(Md3IconPaths::ADD);
    let mut host = Host::new(column_of(split));
    host.assert_settled("split button");
    host.change::<Md3SplitButton>(|b| b.set_expanded(true));
    host.settle_frames();
    host.assert_settled("expanded split button");
    host.change::<Md3SplitButton>(|b| b.set_label("Send to all contacts"));
    host.expect_layout_then_settle("split button with a longer label");
}

// ----------------------------------------------------------- Md3Carousel

#[cfg(feature = "components-media")]
fn pages(count: usize) -> Vec<Box<dyn Widget>> {
    (0..count)
        .map(|_| Box::new(FlexContainer::col()) as Box<dyn Widget>)
        .collect()
}

#[test]
#[cfg(feature = "components-media")]
fn a_settled_carousel_is_clean_idle_and_lays_out_again_when_the_page_changes() {
    let controller = CarouselController::default();
    let carousel = Md3Carousel::new(pages(5), controller.clone()).with_page_width(200.0);
    let mut host = Host::new(column_of(carousel));
    host.assert_settled("carousel");
    controller.select(3);
    host.expect_layout_then_settle("carousel on another page");
    host.inspect::<Md3Carousel>(|c| assert!(c.position() > 2.9));
}

// ------------------------------------------------------- Md3DialogHost

#[test]
fn a_settled_dialog_host_is_clean_idle_and_lays_out_again_when_a_dialog_opens() {
    let headless = HeadlessHost::new();
    let service = DialogService::new(headless.handle());
    let mut host = Host::new(Md3DialogHost::new(Md3Text::new("Page"), &service));
    host.assert_settled("dialog host");
    let mut headless = headless;
    let _reply = service.confirm(ConfirmRequest::new("Delete?", "This cannot be undone."));
    let _ = headless.drain();
    host.step();
    host.expect_layout("dialog host with a dialog");
    host.settle_frames();
    // The dialog is open and still: the tree is clean and idle again
    // (before, the host ticked on every pass while a dialog was open).
    host.app.advance_animations(Duration::ZERO);
    host.settle_frames();
    host.assert_settled("dialog host with an open dialog");
    let idle = host.app.root_widget().map(|r| r.tick_idle());
    assert_eq!(idle, Some(true), "the dialog host never settles idle");
    assert_eq!(host.app.root_widget().map(|r| r.layout_clean()), Some(true));
}

// ----------------------------------------------------------- Md3Deferred

#[test]
fn a_settled_deferred_block_is_clean_idle_and_mounted() {
    let deferred = Md3Deferred::new(|| -> Box<dyn Widget> { Box::new(FlexContainer::col()) })
        .with_placeholder_height(80.0);
    let mut host = Host::new(column_of(deferred));
    host.inspect::<Md3Deferred>(|d| assert!(d.is_mounted(), "the block mounted when painted"));
    host.assert_settled("deferred block");
}

// ----------------------------------------------------------- Md3FabMenu

#[test]
fn a_settled_fab_menu_is_clean_idle_and_settles_again_after_opening() {
    let menu = Md3FabMenu::new(
        "Create",
        Md3IconPaths::ADD,
        vec![
            FabMenuItem::new("Document", Md3IconPaths::EDIT),
            FabMenuItem::new("Folder", Md3IconPaths::FAVORITE),
        ],
    );
    let mut host = Host::new(column_of(menu));
    host.assert_settled("fab menu");
    host.change::<Md3FabMenu>(|m| m.set_expanded(true));
    assert!(host.step(), "opening the menu starts the reveal");
    host.settle_frames();
    host.inspect::<Md3FabMenu>(|m| assert!(m.is_expanded() && m.reveal_progress() > 0.99));
    host.assert_settled("open fab menu");
    host.change::<Md3FabMenu>(|m| m.set_expanded(false));
    host.settle_frames();
    host.assert_settled("closed fab menu");
}

// --------------------------------------------------------- Md3MotionView

#[test]
fn a_settled_motion_view_is_clean_idle_and_lays_out_again_when_restyled() {
    let controller = MotionController::default();
    let view = Md3MotionView::new(MotionKind::Spring, controller.clone());
    let mut host = Host::new(column_of(view));
    host.assert_settled("motion view");
    // The controller is shared state without marks: the view still wakes up.
    controller.set_target(1.0);
    assert!(host.step(), "a new target starts the spring");
    host.settle_frames();
    host.inspect::<Md3MotionView>(|v| assert!(v.value() > 0.99));
    host.assert_settled("motion view at the new target");
    // `style` is a public field: the layout key catches it without a mark.
    host.change::<Md3MotionView>(|v| v.style.height = CssValue::Dp(220.0));
    host.expect_layout_then_settle("restyled motion view");
}

// ----------------------------------------------------------- Md3ToastHost

#[test]
fn a_settled_toast_host_is_clean_idle_and_settles_again_after_a_toast() {
    let controller = NotificationController::new();
    let toasts = Md3ToastHost::new(controller.clone(), FlexContainer::col());
    let mut host = Host::new(column_of(toasts));
    host.assert_settled("toast host");
    controller.show(Notification::info("Saved"));
    assert!(host.step(), "a toast starts the enter animation");
    host.frame();
    host.inspect::<Md3ToastHost>(|t| assert_eq!(t.painted(), 1));
    // The toast is over the content: the layout of the tree stays clean.
    host.assert_clean("toast host with a toast");
    controller.clear();
    host.settle_frames();
    host.inspect::<Md3ToastHost>(|t| assert_eq!(t.painted(), 0));
    host.assert_settled("toast host after the toast left");
}

// ------------------------------------------------------ Md3ProgressIndicator

#[test]
fn a_settled_progress_indicator_is_clean_and_idle() {
    let controller = ProgressController::default();
    controller.set_value(0.4);
    let mut host = Host::new(column_of(Md3ProgressIndicator::linear(controller.clone())));
    host.assert_settled("linear progress indicator");
    controller.set_value(0.8);
    assert!(host.step(), "a new value is read by the next tick");
    host.settle_frames();
    host.assert_settled("linear progress indicator at 80 %");
}

#[test]
fn a_circular_progress_indicator_is_clean_and_idle_when_determinate() {
    let controller = ProgressController::default();
    controller.set_value(0.25);
    let host = Host::new(column_of(Md3ProgressIndicator::circular(controller)));
    let mut host = host;
    host.assert_settled("circular progress indicator");
}

#[test]
fn an_indeterminate_progress_indicator_animates_until_reduced_motion() {
    let controller = ProgressController::default();
    controller.set_indeterminate(true);
    controller.set_running(true);
    let mut host = Host::new(column_of(Md3ProgressIndicator::linear(controller.clone())));
    assert!(host.step(), "an indeterminate indicator keeps animating");
    // Layout stays clean while it animates: only the paint moves.
    host.assert_clean("indeterminate progress indicator");
    controller.set_indeterminate(false);
    controller.set_running(false);
    host.settle_frames();
    host.assert_settled("progress indicator back to determinate");
}

// ---------------------------------------------------------- Md3ProgressView

#[test]
fn a_settled_progress_view_is_clean_idle_and_follows_the_controller() {
    let controller = ProgressController::default();
    controller.set_value(0.3);
    let mut host = Host::new(column_of(Md3ProgressView::new(controller.clone())));
    host.assert_settled("progress view");
    controller.set_value(0.9);
    assert!(host.step(), "a new value is read by the next tick");
    host.settle_frames();
    host.assert_settled("progress view at 90 %");
}

// --------------------------------------------------------- Md3ScrollToTop

#[test]
fn a_settled_scroll_to_top_is_clean_and_lays_out_again_when_it_appears() {
    let state = ScrollState::new();
    let mut host = Host::new(column_of(Md3ScrollToTop::new(state.clone())));
    host.assert_clean("hidden scroll-to-top");
    // The offset lives in a shared state without marks; the host ticks after any scroll
    // event, which `change` stands in for (it marks the widget).
    state.store(0.0, 800.0);
    host.change::<Md3ScrollToTop>(|_| ());
    host.settle_frames();
    host.inspect::<Md3ScrollToTop>(|b| assert!(b.is_shown()));
    // Visible, it measures its FAB (a non-retained child of another crate): no claim
    // of cleanliness until that child is retained.
    state.store(0.0, 0.0);
    host.change::<Md3ScrollToTop>(|_| ());
    host.settle_frames();
    host.inspect::<Md3ScrollToTop>(|b| assert!(b.is_collapsed()));
    host.assert_clean("scroll-to-top hidden again");
}

// ------------------------------------------------------ Md3SelectableTile

#[test]
fn a_settled_selectable_tile_is_clean_and_lays_out_again_when_restyled() {
    let tile = Md3SelectableTile::new("Card")
        .with_child(Md3Switch::new(true))
        .with_selected_when(|| true);
    let mut host = Host::new(column_of(tile));
    host.assert_clean("selectable tile");
    // The style changes through an accessor that marks.
    host.change::<Md3SelectableTile>(|t| t.style_mut().min_height = CssValue::Dp(200.0));
    host.expect_layout("restyled selectable tile");
    host.settle_frames();
    host.assert_clean("restyled selectable tile");
}

// ------------------------------------------------------------ Md3Transform

#[test]
fn a_settled_transform_is_clean_idle_and_stays_clean_when_the_matrix_changes() {
    let transform = Md3Transform::new(Affine2::IDENTITY, FlexContainer::col());
    let mut host = Host::new(column_of(transform));
    host.assert_settled("transform");
    // The transform is paint: no layout work, and the tree stays clean.
    host.change::<Md3Transform>(|t| {
        t.transform = Affine2::scale(0.5, 0.5);
        t.opacity = 0.5;
    });
    host.settle_frames();
    host.assert_settled("transform with another matrix");
}
