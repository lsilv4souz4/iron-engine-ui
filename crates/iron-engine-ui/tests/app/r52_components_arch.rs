//! Architecture errors that repeated across `iron-components`,
//! each pinned by a contract test that failed before its fix.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::dirty::{marks, tick_counters};
use iron_engine_ui::core::graph::Signal;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::Command;
use iron_engine_ui::widgets::{
    Md3BlockUi, Md3Deferred, Md3Inplace, Md3Material, Md3ScrollToTop, Md3SegmentedButton,
    Md3Slider, Md3SplitPane, Md3ToastHost, Md3TooltipBox, Md3Transform, NotificationController,
    ScrollState, SegmentedButtonMode, SegmentedButtonSegment, SplitPaneAxis, TooltipContent,
};

const W: u32 = 600;
const H: u32 = 400;

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let app = WinitApp::new("R52 components", W, H).with_root(root);
        let mut host = Self {
            app,
            now: Instant::now(),
        };
        host.settle();
        host
    }
    fn frame(&mut self) {
        self.now += Duration::from_millis(16);
        self.app.drain_pending_tasks();
        self.app.step_frame_with_now(self.now);
        assert!(self.app.build_main_scene(W, H), "layout rejected");
    }
    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.frame();
        }
    }
    /// Frames until everything settled, then the tick visit the motion
    /// policy pushed by the first frame asks for (see `Twin::settle`).
    fn settle(&mut self) {
        self.frames(80);
        self.app.advance_animations(Duration::ZERO);
        self.frames(10);
    }
    fn root(&self) -> &dyn Widget {
        self.app.root_widget().expect("root")
    }
    /// The widget under test (the root's first child) and the root are
    /// idle, and ten more frames visit no tick and mark nothing.
    fn assert_rests(&mut self, what: &str) {
        let idle = self
            .root()
            .children()
            .first()
            .is_some_and(|w| w.tick_idle());
        assert!(idle, "{what}: the widget never settles idle");
        assert!(
            self.root().tick_idle(),
            "{what}: the root never settles idle"
        );
        let (runs, _) = tick_counters();
        let before = marks();
        self.frames(10);
        assert_eq!(tick_counters().0 - runs, 0, "{what}: ticks run at rest");
        assert_eq!(marks() - before, 0, "{what}: marks made at rest");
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

/// Every wrapper of `iron-components` that holds a widget, around `leaf`:
/// a real leaf, which only the scheduler (`tick_child`) settles, not a
/// container that settles itself (what the older tests wrapped).
fn wrappers<L: Widget + 'static>(leaf: fn() -> L) -> Vec<(&'static str, Box<dyn Widget>)> {
    let key = Signal::new(0_u8);
    vec![
        (
            "Md3TooltipBox",
            Box::new(Md3TooltipBox::new(leaf(), TooltipContent::plain("Hint"))),
        ),
        ("Md3BlockUi", Box::new(Md3BlockUi::new(leaf()))),
        (
            "Md3Deferred",
            Box::new(Md3Deferred::new(move || {
                Box::new(leaf()) as Box<dyn Widget>
            })),
        ),
        (
            "Md3Material",
            Box::new(Md3Material::new(MaterialStyle::default(), leaf())),
        ),
        (
            "Md3Transform",
            Box::new(Md3Transform::new(Affine2::IDENTITY, leaf())),
        ),
        // `FullscreenView` keeps no marks (no `dirty_flags`): it never claims
        // to be idle, so it is not part of this contract.
        (
            "AdaptiveBox",
            Box::new(AdaptiveBox::new(500.0).with_child(leaf())),
        ),
        (
            "DynamicView",
            Box::new(DynamicView::new(
                move || key.get(),
                move |_| vec![Box::new(leaf()) as Box<dyn Widget>],
            )),
        ),
        (
            "Md3Modal (closed)",
            Box::new(Md3Modal::new(leaf(), leaf(), ModalController::new())),
        ),
        ("Md3Modal (open)", {
            let controller = ModalController::new();
            controller.open();
            Box::new(Md3Modal::new(leaf(), leaf(), controller))
        }),
        #[cfg(feature = "components-media")]
        (
            "Md3Carousel",
            Box::new(Md3Carousel::new(
                vec![Box::new(leaf()), Box::new(leaf())],
                CarouselController::default(),
            )),
        ),
    ]
}

fn assert_every_wrapper_rests<L: Widget + 'static>(leaf_name: &str, leaf: fn() -> L) {
    let count = wrappers(leaf).len();
    let mut failures = Vec::new();
    for index in 0..count {
        let Some((name, wrapper)) = wrappers(leaf).into_iter().nth(index) else {
            continue;
        };
        if let Some(failure) = rests(&format!("{name} around a {leaf_name}"), wrapper) {
            failures.push(failure);
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// `Some(why)` when `widget`, alone in a root column, does not rest.
fn rests(what: &str, widget: Box<dyn Widget>) -> Option<String> {
    let mut column = column_of(FlexContainer::col());
    column.children = vec![widget];
    let mut host = Host::new(column);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.assert_rests(what)))
        .err()
        .map(|panic| {
            panic
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_else(|| what.to_string())
        })
}

// ---- Wrappers tick their children through the scheduler ----

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn every_wrapper_around_a_button_rests_idle() {
    assert_every_wrapper_rests("button", || Md3Button::new("Save", ButtonVariant::Filled));
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn every_wrapper_around_a_switch_rests_idle() {
    assert_every_wrapper_rests("switch", || Md3Switch::new(true));
}

/// Wrappers that build their own leaf: the scroll-to-top FAB, the in-place
/// editor's display button.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn wrappers_of_their_own_leaf_rest_idle() {
    let cases: Vec<(&str, Box<dyn Widget>)> = vec![
        (
            "Md3ScrollToTop",
            Box::new(Md3ScrollToTop::new(ScrollState::new())),
        ),
        ("Md3Inplace", Box::new(Md3Inplace::new("Name"))),
    ];
    let failures: Vec<String> = cases
        .into_iter()
        .filter_map(|(name, widget)| rests(name, widget))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

// ---- The modal and the command palette idle ----

/// A page of buttons under a command palette: the palette is the root, as
/// in an app, so the root rests only when the palette does.
fn palette_page() -> Md3CommandPalette {
    let registry = CommandRegistry::new();
    let _ = registry.register(Command::new("abrir", "Open").with_on_run(|| {}));
    let mut page = FlexContainer::col();
    for i in 0..20 {
        page.add_child(Md3Button::new(format!("Button {i}"), ButtonVariant::Text));
    }
    Md3CommandPalette::new(page, registry)
}

fn palette(host: &mut Host) -> &mut Md3CommandPalette {
    host.app
        .root_widget_mut()
        .and_then(|r| r.as_any_mut().downcast_mut::<Md3CommandPalette>())
        .expect("palette")
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_settled_command_palette_root_is_idle_and_a_hover_elsewhere_ticks_nothing() {
    let mut host = Host::new(palette_page());
    assert!(
        host.root().tick_idle(),
        "the palette root never settles idle"
    );
    let (runs, _) = tick_counters();
    // To the right of the buttons: no widget there takes the hover.
    for x in [560.0, 570.0, 580.0] {
        host.app.pointer_moved(LogicalPoint::new(x, 300.0));
        host.frames(1);
    }
    host.frames(5);
    assert_eq!(
        tick_counters().0 - runs,
        0,
        "ticks run for a hover elsewhere"
    );
    assert!(host.root().tick_idle());
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_palette_closed_after_use_rests_again() {
    let mut host = Host::new(palette_page());
    palette(&mut host).open();
    host.settle();
    // Open, the focused field's caret blinks: the palette ticks for it.
    assert!(palette(&mut host).is_open());
    palette(&mut host).close();
    host.settle();
    host.assert_rests("closed palette");
    assert!(!palette(&mut host).is_open());
}

/// The controller opens a modal deep in a page that rests: the containers
/// above remember an idle and clean subtree until something is marked, so
/// the open is seen only because the controller marks the modal.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_modal_opened_by_its_controller_under_resting_containers_shows() {
    let controller = ModalController::new();
    let modal = Md3Modal::new(
        Md3Button::new("Page", ButtonVariant::Filled),
        Md3Button::new("R52 content of the modal", ButtonVariant::Text),
        controller.clone(),
    );
    let mut host = Host::new(column_of(column_of(modal)));
    host.assert_rests("closed modal");
    controller.open();
    host.frames(30);
    let (_, text, _, overlay_text) = host.app.frame_commands();
    let shown = text
        .iter()
        .chain(overlay_text.iter())
        .any(|t| t.text.contains("R52 content"));
    assert!(shown, "the opened modal shows its content");
    host.settle();
    host.assert_rests("open modal");
}

// ---- A layout pass does not push the motion policy again ----

/// 100 buttons in a toast host (an app wrapped in `Md3ToastHost`). One
/// button asks for a layout: the host lays out (and recalls its clean
/// children), and only that button is marked. Before, every layout of the
/// host pushed the reduced-motion policy to its subtree, and
/// `Md3Button::set_reduced_motion` marks the paint: all 100 were marked
/// (the buttons out of sight are culled, so the marks are what count).
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn one_layout_of_a_toast_host_repaints_only_what_changed() {
    let page = || {
        let mut page = FlexContainer::col();
        for i in 0..100 {
            page.add_child(Md3Button::new(format!("B{i}"), ButtonVariant::Text));
        }
        page
    };
    // The same page without the host is the reference: what the relayout of
    // the page itself marks is not the host's (it was 201 here, and 304
    // with the host before this fix).
    let bare = marks_for_one_layout(column_of(page()));
    let wrapped = marks_for_one_layout(Md3ToastHost::new(NotificationController::new(), page()));
    assert!(
        wrapped.saturating_sub(bare) < 10,
        "marks the toast host adds to one button's layout: {wrapped} against {bare}"
    );
}

/// The layouts no longer push the motion policy, so a widget mounted into
/// a running tree must get it from the tree's own push (a new widget id
/// makes `render_widget_tree` push again), before its first layout.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_widget_mounted_into_a_running_tree_gets_the_motion_policy() {
    let mut host = Host::new(column_of(FlexContainer::col()));
    host.app.theme_manager_mut().set_reduced_motion(true);
    host.settle();
    let seen = Rc::new(Cell::new(None));
    let probe = MotionProbe {
        inner: vec![Box::new(Md3Switch::new(false))],
        seen: seen.clone(),
        laid_out_with: seen.clone(),
        at_layout: Rc::new(Cell::new(None)),
    };
    let at_layout = probe.at_layout.clone();
    if let Some(root) = host
        .app
        .root_widget_mut()
        .and_then(|r| r.as_any_mut().downcast_mut::<FlexContainer>())
    {
        root.children[0].mark_dirty(Dirty::LAYOUT);
        root.add_child(probe);
    }
    host.frames(1);
    assert_eq!(seen.get(), Some(true), "the new widget got the policy");
    assert_eq!(
        at_layout.get(),
        Some(Some(true)),
        "and had it at its first layout"
    );
}

/// A transparent wrapper that records the motion policy it was given.
#[derive(Debug)]
struct MotionProbe {
    inner: Vec<Box<dyn Widget>>,
    seen: Rc<Cell<Option<bool>>>,
    laid_out_with: Rc<Cell<Option<bool>>>,
    at_layout: Rc<Cell<Option<Option<bool>>>>,
}

impl Widget for MotionProbe {
    fn id(&self) -> WidgetId {
        self.inner.first().map_or(WidgetId(0), |c| c.id())
    }
    fn layout(
        &mut self,
        engine: &mut iron_engine_ui::layout::LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        if self.at_layout.get().is_none() {
            self.at_layout.set(Some(self.laid_out_with.get()));
        }
        match self.inner.first_mut() {
            Some(child) => child.layout(engine, ctx),
            None => engine.fallback_leaf_node(),
        }
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.inner
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.inner
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.seen.set(Some(reduced));
        for child in &mut self.inner {
            child.set_reduced_motion(reduced);
        }
    }
}

/// Marks made by the frame after the first button of the page (the root's
/// first child) asks for a layout, with everything else at rest.
fn marks_for_one_layout(root: impl Widget + 'static) -> u64 {
    let mut host = Host::new(root);
    host.assert_rests("page");
    let root = host.app.root_widget_mut().expect("root");
    let mut asked = false;
    root.visit_children_mut(&mut |page| {
        if let Some(button) = page.children().first().filter(|_| !asked) {
            button.mark_dirty(Dirty::LAYOUT);
            asked = true;
        }
    });
    assert!(asked, "the page has buttons");
    let before = marks();
    host.frames(1);
    marks() - before
}

// ---- An event marks only what it changed ----

/// Layout runs, marks and repainted widgets over `moves` pointer moves
/// (one frame each) at `points`, after the root settled.
fn hover_cost(root: impl Widget + 'static, points: &[LogicalPoint], moves: usize) -> (u64, u64) {
    let diagnostics = iron_engine_ui::core::diagnostics::UiDiagnostics::new(256);
    let app = WinitApp::new("R52 hover", W, H)
        .with_diagnostics(diagnostics.clone())
        .with_root(root);
    let mut host = Host {
        app,
        now: Instant::now(),
    };
    host.settle();
    // The first move enters (a hover change is allowed to repaint once).
    if let Some(first) = points.first() {
        host.app.pointer_moved(*first);
        host.frames(2);
    }
    let work = diagnostics.frame_counters().work;
    let before = marks();
    for i in 0..moves {
        if let Some(p) = points.get(i % points.len().max(1)) {
            host.app.pointer_moved(*p);
        }
        host.frames(1);
    }
    (
        diagnostics.frame_counters().work.since(work).layout_calls,
        marks() - before,
    )
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn pointer_moves_over_an_idle_split_pane_divider_lay_out_nothing() {
    let split = || {
        Md3SplitPane::new(
            "Panels",
            SplitPaneAxis::Horizontal,
            vec![
                Box::new(Md3Switch::new(true)) as Box<dyn Widget>,
                Box::new(Md3Switch::new(false)),
            ],
        )
    };
    // Equal panes: the divider is in the middle of the pane's box.
    let probe_split = split();
    let id = probe_split.id();
    let probe = Host::new(column_of(probe_split));
    let r = probe
        .app
        .widget_rect(id)
        .expect("the split pane is laid out");
    drop(probe);
    let (cx, cy) = (r.x + r.width * 0.5, r.y + r.height * 0.5);
    let points: Vec<LogicalPoint> = (0..4)
        .map(|i| LogicalPoint::new(cx, cy - 6.0 + 4.0 * i as f32))
        .collect();
    let build = || column_of(split());
    let (layouts, marks_made) = hover_cost(build(), &points, 100);
    assert_eq!(layouts, 0, "layout runs for 100 moves over the divider");
    assert_eq!(marks_made, 0, "marks made by 100 moves over the divider");
}

/// The same class elsewhere: moves that change no hover mark nothing.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn pointer_moves_inside_one_part_mark_nothing() {
    let center = LogicalPoint::new(24.0, 16.0);
    let near = [center, LogicalPoint::new(26.0, 17.0)];
    let cases: Vec<(&str, FlexContainer)> = vec![
        (
            "Md3TooltipBox",
            column_of(Md3TooltipBox::new(
                Md3Switch::new(true),
                TooltipContent::plain("Hint"),
            )),
        ),
        (
            "Md3SegmentedButton",
            column_of(
                Md3SegmentedButton::new(
                    "View",
                    vec![
                        SegmentedButtonSegment::new("Day"),
                        SegmentedButtonSegment::new("Month"),
                    ],
                    SegmentedButtonMode::Single,
                )
                .expect("two segments"),
            ),
        ),
        (
            "Md3Slider",
            column_of(Md3Slider::new("Volume", 0.0, 100.0, 40.0)),
        ),
    ];
    let mut failures = Vec::new();
    for (name, root) in cases {
        let (layouts, made) = hover_cost(root, &near, 50);
        if layouts != 0 || made != 0 {
            failures.push(format!("{name}: {layouts} layouts, {made} marks"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

// ---- Widgets that were never idle ----

/// Settles a page holding `widget` deep in two columns, checks it rests,
/// applies `change` (a signal or a controller set by the app, outside any
/// event), and returns the host after the next frame (the change must be
/// seen under the containers' idle records) and a new rest.
fn rests_and_follows(what: &str, widget: impl Widget + 'static, change: impl FnOnce()) -> Host {
    let mut host = Host::new(column_of(column_of(widget)));
    host.assert_rests(&format!("{what} at rest"));
    let (runs, _) = tick_counters();
    change();
    host.frames(1);
    assert!(
        tick_counters().0 > runs,
        "{what}: the change was not seen (no tick ran)"
    );
    host.settle();
    host.assert_rests(&format!("{what} after the change"));
    host
}

fn first_deep<T: 'static>(host: &Host) -> Option<&T> {
    host.root()
        .children()
        .first()?
        .children()
        .first()?
        .as_any()
        .downcast_ref::<T>()
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_selectable_tile_watching_a_signal_rests_and_follows_it() {
    let selected = Signal::new(false);
    let tile = Md3SelectableTile::new("Card")
        .with_child(Md3Switch::new(false))
        .with_selected_when(move || selected.get());
    let host = rests_and_follows("selectable tile", tile, || selected.set(true));
    let toggled = first_deep::<Md3SelectableTile>(&host)
        .and_then(|t| t.accessibility_node(LayoutRect::default()))
        .and_then(|n| n.selected);
    assert_eq!(toggled, Some(true));
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_chips_field_bound_to_a_signal_rests_and_follows_it() {
    let values = Signal::new(vec!["ana".to_owned()]);
    let field = Md3ChipsField::new("People").with_values(values);
    let host = rests_and_follows("chips field", field, || {
        values.set(vec!["ana".to_owned(), "bia".to_owned()]);
    });
    let shown = first_deep::<Md3ChipsField>(&host).map(|f| f.values().len());
    assert_eq!(shown, Some(2));
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_progress_indicator_bound_to_a_controller_rests_and_follows_it() {
    let controller = ProgressController::default();
    controller.set_value(0.25);
    let bar = Md3LinearProgressIndicator::bound("Copy", controller.clone());
    let host = rests_and_follows("bound progress", bar, || controller.set_value(0.75));
    let shown = first_deep::<Md3LinearProgressIndicator>(&host)
        .and_then(Md3LinearProgressIndicator::displayed_progress);
    assert!(
        shown.is_some_and(|v| (v - 0.75).abs() < 1e-3),
        "the bar shows the new value: {shown:?}"
    );
}

// ---- Stage-1 rules applied in iron-components ----

/// The search field keeps every key that types text from the app's
/// shortcuts, as the text field does (`vk_types_text`): punctuation and the
/// numeric keypad were let through.
#[test]
fn the_search_field_keeps_punctuation_and_keypad_keys_from_shortcuts() -> Result<(), String> {
    let mut bar = iron_engine_ui::widgets::Md3SearchBar::new("Search");
    let rect = crate::support::std_layout(&mut bar, 600.0)?;
    crate::support::click(&mut bar, rect, rect.x + 120.0, rect.y + 28.0);
    crate::support::widgets::focus(&mut bar, rect);
    // Letters as before; period, comma, minus, keypad plus and keypad 5.
    for code in [65, 190, 188, 189, 107, 101] {
        assert_eq!(
            bar.handle_event(&crate::support::key(code), rect),
            EventResponse::Consumed,
            "key {code} types text"
        );
    }
    Ok(())
}

/// The text area (iron-components-document) keeps the same keys from
/// the app's shortcuts; it let punctuation and the keypad through.
#[test]
fn the_text_area_keeps_punctuation_and_keypad_keys_from_shortcuts() -> Result<(), String> {
    let mut area = iron_engine_ui::widgets::Md3TextArea::new("Notes");
    let rect = crate::support::std_layout(&mut area, 400.0)?;
    crate::support::widgets::focus(&mut area, rect);
    for code in [65, 190, 188, 189, 107, 101] {
        assert_eq!(
            area.handle_event(&crate::support::key(code), rect),
            EventResponse::Consumed,
            "key {code} types text"
        );
    }
    Ok(())
}

/// The toast host rests while its toasts rest on screen. It answered
/// "not idle" whenever a toast was shown, so the page above it was walked
/// every frame for as long as a toast stayed (an indefinite one: forever).
/// A toast whose deadline is polled (no host to arm a timer) keeps it awake.
#[test]
fn the_toast_host_rests_while_its_toasts_rest() -> Result<(), String> {
    use iron_engine_ui::widgets::{
        Md3ToastHost, Notification, NotificationController, NotificationDuration,
    };
    let controller = NotificationController::new();
    let mut host = Md3ToastHost::new(controller.clone(), Md3Text::new("Page"));
    let rect = crate::support::std_layout(&mut host, 600.0)?;
    controller.show(Notification::new("Saved").with_duration(NotificationDuration::Indefinite));
    // Through the scheduler, as a page ticks it (it settles the host).
    use iron_engine_ui::core::widget::tick_child;
    let mut settled = false;
    for _ in 0..600 {
        if !tick_child(&mut host, 0.016) {
            settled = true;
            break;
        }
    }
    assert!(settled, "the toast settles");
    let _ = crate::support::paint(&host, rect);
    assert!(!tick_child(&mut host, 0.016));
    assert!(host.tick_idle(), "a resting toast leaves the host idle");

    controller.show(Notification::new("Deadline"));
    assert!(!host.tick_idle(), "a new toast wakes it");
    for _ in 0..600 {
        tick_child(&mut host, 0.016);
    }
    assert!(
        !host.tick_idle(),
        "a deadline polled on the clock (no host) keeps it awake"
    );
    Ok(())
}

/// A toast shown from outside (an event handler, a worker) reaches a
/// host that rests inside a page: the page ticks again and the toast enters.
/// The controller changes no mark, so a resting page above the host kept
/// its idle record.
#[test]
fn a_toast_shown_from_outside_reaches_a_host_resting_in_a_page() -> Result<(), String> {
    use iron_engine_ui::core::widget::{tick_child, FlexContainer};
    use iron_engine_ui::widgets::{
        Md3ToastHost, Notification, NotificationController, NotificationDuration,
    };
    let controller = NotificationController::new();
    let host = Md3ToastHost::new(controller.clone(), Md3Text::new("Page"));
    let mut page: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(host));
    let rect = crate::support::std_layout(page.as_mut(), 600.0)?;
    for _ in 0..60 {
        tick_child(page.as_mut(), 0.016);
    }
    let _ = crate::support::paint(page.as_mut(), rect);
    assert!(page.tick_idle(), "the page rests");
    controller.show(Notification::new("Saved").with_duration(NotificationDuration::Indefinite));
    assert!(!page.tick_idle(), "the toast wakes the page");
    assert!(tick_child(page.as_mut(), 0.016), "and enters");
    Ok(())
}

/// A held Enter or Space activates a selectable tile once.
#[test]
fn a_held_enter_activates_a_selectable_tile_once() -> Result<(), String> {
    let activations = Rc::new(Cell::new(0));
    let count = activations.clone();
    let mut tile =
        Md3SelectableTile::new("Card").with_on_activate(move || count.set(count.get() + 1));
    let rect = crate::support::std_layout(&mut tile, 200.0)?;
    crate::support::widgets::focus(&mut tile, rect);
    for code in [13, 32] {
        let before = activations.get();
        assert_eq!(
            tile.handle_event(&crate::support::key(code), rect),
            EventResponse::Consumed
        );
        iron_engine_ui::js::events::set_key_repeat(true);
        for _ in 0..5 {
            assert_eq!(
                tile.handle_event(&crate::support::key(code), rect),
                EventResponse::Consumed,
                "taken, so no parent acts on it"
            );
        }
        iron_engine_ui::js::events::set_key_repeat(false);
        assert_eq!(activations.get(), before + 1, "key {code}: one activation");
    }
    Ok(())
}

// ---- Paint retention through setters that mark ----

/// A toggle button in a column (the twin's `change_first` reaches it).
fn toggle_page() -> (FlexContainer, WidgetId) {
    let button = Md3ToggleButton::new("R52 Bold", ToggleButtonVariant::Filled);
    let id = button.id();
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(24.0);
    col.add_child(button);
    col.add_child(Md3Text::new("R52 below"));
    (col, id)
}

/// The toggle button retains its paint, and every setter, used on a page
/// at rest, shows on the next frame exactly as a frame painted from
/// scratch. Before, its public fields changed without a mark, so it was
/// painted again on every frame (`retains_paint() == false`).
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_toggle_button_retains_its_paint_and_every_setter_shows() {
    use crate::retained_twin::Twin;
    let probe = Md3ToggleButton::new("x", ToggleButtonVariant::Filled);
    assert!(probe.retains_paint(), "the toggle button retains its paint");
    let mut twin = Twin::new(toggle_page);
    twin.assert_rests("toggle button");
    type Change = fn(&mut Md3ToggleButton);
    let changes: Vec<(&str, Change)> = vec![
        ("selected", |b| b.set_selected(true)),
        ("variant", |b| b.set_variant(ToggleButtonVariant::Outlined)),
        ("disabled", |b| b.set_disabled(true)),
        ("label", |b| b.set_label("R52 Bold and italic")),
        ("icon", |b| b.set_icon(Some(md3_icons::Md3IconPaths::ADD))),
        ("enabled", |b| b.set_disabled(false)),
    ];
    for (what, change) in changes {
        twin.change_first::<Md3ToggleButton>(change);
        twin.assert_same(&format!("toggle button: {what}"));
        twin.assert_rests(&format!("toggle button after {what}"));
    }
    // Hover, press and the toggle of a click, through events.
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same("toggle button: hover");
    twin.click(at);
    twin.assert_same("toggle button: click");
    twin.assert_rests("toggle button after a click");
}
