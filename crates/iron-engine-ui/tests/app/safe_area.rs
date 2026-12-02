//! The root is laid out clear of the system areas (status bar,
//! gesture bar, cutout). Painting, rectangles and hit test move together.
#![allow(clippy::expect_used)]
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

fn frame(app: &mut WinitApp, now: &mut Instant) {
    *now += Duration::from_millis(16);
    app.step_frame_with_now(*now);
    assert!(app.build_main_scene(400, 800));
}

#[test]
fn safe_area_offsets_the_root_and_keeps_hit_test_in_step() {
    let button = Md3Button::new("Record", ButtonVariant::Filled);
    let id = button.id;
    let mut root = FlexContainer::col();
    root.style.flex_grow = 1.0;
    root.add_child(button);
    let mut app = WinitApp::new("safe area", 400, 800).with_root(root);
    let mut now = Instant::now();
    frame(&mut app, &mut now);
    let plain = app.widget_rect(id).expect("drawn");

    app.set_safe_area([24.0, 0.0, 48.0, 16.0]);
    assert_eq!(app.safe_area(), [24.0, 0.0, 48.0, 16.0]);
    frame(&mut app, &mut now);
    let inset = app.widget_rect(id).expect("drawn");
    assert_eq!(inset.x, plain.x + 16.0, "left area");
    assert_eq!(inset.y, plain.y + 24.0, "status bar");
    let centre = LogicalPoint::new(inset.x + inset.width / 2.0, inset.y + inset.height / 2.0);
    assert_eq!(
        app.hit_test_at(centre),
        Some(id),
        "hit test follows the paint"
    );
    let above = LogicalPoint::new(inset.x + 4.0, 10.0);
    assert_ne!(
        app.hit_test_at(above),
        Some(id),
        "nothing under the status bar"
    );

    // Back to none: the root returns to the corner.
    app.set_safe_area([0.0; 4]);
    frame(&mut app, &mut now);
    assert_eq!(app.widget_rect(id), Some(plain));
    // Nonsense values count as zero.
    app.set_safe_area([f32::NAN, -5.0, f32::INFINITY, 0.0]);
    assert_eq!(app.safe_area(), [0.0; 4]);
}

/// The mobile shell layout reaches the app through the facade; in
/// landscape `grow_across` splits the row width by weight, whatever the
/// content, and the arrangement follows the window size.
#[test]
fn mobile_layout_splits_landscape_by_weight() {
    use iron_engine_ui::mobile_layout::{arrange, Arrangement, Grow};
    assert_eq!(arrange(400.0, 800.0), Arrangement::Phone);
    assert_ne!(arrange(800.0, 400.0), Arrangement::Phone);
    let preview = FlexContainer::col()
        .with_child(Md3Text::new(
            "Preview with a text much wider than the weight asks for",
        ))
        .grow_across(2.0);
    let preview_id = preview.id();
    let panel = FlexContainer::col().grow_across(1.0);
    let panel_id = panel.id();
    let mut row = FlexContainer::row().with_child(preview).with_child(panel);
    row.style.width = iron_engine_ui::css::values::CssValue::Dp(900.0);
    row.style.height = iron_engine_ui::css::values::CssValue::Dp(400.0);
    let mut app = WinitApp::new("mobile layout", 900, 400).with_root(row);
    let mut now = Instant::now();
    frame_at(&mut app, &mut now, 900, 400);
    let (a, b) = (
        app.widget_rect(preview_id).expect("preview"),
        app.widget_rect(panel_id).expect("panel"),
    );
    assert!(
        (a.width - 2.0 * b.width).abs() < 1.0,
        "2:1 by weight: {a:?} {b:?}"
    );
    assert!((a.width + b.width - 900.0).abs() < 1.0);
}

fn frame_at(app: &mut WinitApp, now: &mut Instant, w: u32, h: u32) {
    *now += Duration::from_millis(16);
    app.step_frame_with_now(*now);
    assert!(app.build_main_scene(w, h));
}

/// The keyboard height reaches the layout through the host; the root
/// stays where it is (only widgets that read it move), and the bottom sheet
/// rises by it without being rebuilt.
#[test]
fn keyboard_inset_moves_the_sheet_not_the_root() {
    let button = Md3Button::new("Record", ButtonVariant::Filled);
    let id = button.id;
    let controller = SheetController::with_state(SheetState::Partial);
    let sheet = Md3BottomSheet::standard(button, Md3Text::new("Content"), controller)
        .with_partial_height(200.0);
    let mut app = WinitApp::new("R27", 400, 800).with_root(sheet);
    let mut now = Instant::now();
    for _ in 0..90 {
        frame(&mut app, &mut now);
    }
    let plain = app.widget_rect(id).expect("drawn");
    let panel = |app: &WinitApp| {
        app.root_widget()
            .and_then(|r| r.as_any().downcast_ref::<Md3BottomSheet>())
            .map(|s| s.panel_rect(LayoutRect::new(0.0, 0.0, 400.0, 800.0)))
            .expect("the sheet")
    };
    let low = panel(&app);
    app.set_keyboard_inset(300.0);
    assert_eq!(app.keyboard_inset(), 300.0);
    for _ in 0..90 {
        frame(&mut app, &mut now);
    }
    assert_eq!(app.widget_rect(id), Some(plain), "the root does not move");
    let high = panel(&app);
    assert!(
        high.y < low.y - 100.0,
        "the sheet rises: {low:?} -> {high:?}"
    );
    app.set_keyboard_inset(f32::NAN);
    assert_eq!(app.keyboard_inset(), 0.0);
}

/// An app type that sets the height of the sheet body before each layout,
/// instead of remounting the sheet.
#[derive(Debug)]
struct LiveHeight {
    inner: FlexContainer,
    height: std::rc::Rc<std::cell::Cell<f32>>,
}

impl Widget for LiveHeight {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(
        &mut self,
        e: &mut iron_engine_ui::layout::LayoutEngine,
        c: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        self.inner.style.height = CssValue::Dp(self.height.get());
        self.inner.layout(e, c)
    }
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.inner.set_wakeup_notifier(wakeup);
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
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn tick(&mut self, dt: f32) -> bool {
        self.inner.tick(dt)
    }
}

/// A wheel over the body raises the modal sheet by nested scroll, the app grows the body
/// through `LiveHeight` (no remount), and a tap on the scrim closes it. A
/// tap at y 120 fell on the panel: grown to the expanded
/// detent, the sheet reaches 72 dp below the status bar.
fn themes_flow(live: bool) -> String {
    use iron_engine_ui::js::events::GesturePhase;
    let controller = SheetController::with_state(SheetState::Partial);
    let mut body = FlexContainer::col();
    for i in 0..30 {
        body.add_child(Md3Button::new(format!("Tema {i}"), ButtonVariant::Text));
    }
    let mut scroll = Md3ScrollView::new(body);
    let height = std::rc::Rc::new(std::cell::Cell::new(420.0));
    let mut column = FlexContainer::col();
    column.add_child(Md3Text::new("Themes"));
    if live {
        let mut inner = FlexContainer::col();
        inner.style.flex_shrink = 0.0;
        inner.add_child(scroll);
        column.add_child(LiveHeight {
            inner,
            height: height.clone(),
        });
    } else {
        scroll.style.height = CssValue::Dp(420.0);
        column.add_child(scroll);
    }
    let sheet = Md3BottomSheet::modal(
        Md3Button::new("Page", ButtonVariant::Filled),
        column,
        controller.clone(),
    )
    .with_partial_height(866.0 * 0.5);
    let mut app = WinitApp::new("R27", 411, 866).with_root(sheet);
    app.set_safe_area([24.0, 0.0, 48.0, 0.0]);
    let mut now = Instant::now();
    let run = |app: &mut WinitApp, now: &mut Instant| {
        for _ in 0..90 {
            *now += Duration::from_millis(16);
            app.step_frame_with_now(*now);
            assert!(app.build_main_scene(411, 866));
        }
    };
    run(&mut app, &mut now);
    app.inject_wheel(LogicalPoint::new(205.0, 700.0), 0.0, -200.0);
    run(&mut app, &mut now);
    // The app answers the new detent by giving the body the expanded height.
    height.set(760.0);
    run(&mut app, &mut now);
    let panel = app
        .root_widget()
        .and_then(|r| r.as_any().downcast_ref::<Md3BottomSheet>())
        .map(|s| s.panel_rect(LayoutRect::new(0.0, 0.0, 411.0, 866.0)));
    if live {
        // The body grew: the expanded sheet follows its content up to 72 dp
        // below the status bar (Material), so y 120 is on the panel.
        let top = panel.map(|p| p.y).unwrap_or_default();
        assert!(
            (top - 96.0).abs() < 1.0,
            "expanded to the top gap: {panel:?}"
        );
    }
    let state = controller.state();
    // A tap on the scrim, above the panel, closes.
    let at = LogicalPoint::new(205.0, 60.0);
    let hit = app.hit_test_at(at);
    app.inject_touch(1, GesturePhase::Started, at);
    run(&mut app, &mut now);
    app.inject_touch(1, GesturePhase::Ended, at);
    run(&mut app, &mut now);
    format!(
        "after wheel {state:?}, hit on the scrim {hit:?}, open after the tap {}",
        controller.is_open()
    )
}

#[test]
fn a_live_height_body_keeps_the_tap_outside() {
    let fixed = themes_flow(false);
    let live = themes_flow(true);
    assert!(fixed.ends_with("false"), "fixed: {fixed}");
    assert!(live.ends_with("false"), "live: {live}");
}

/// The bottom sheet reads the keyboard from the general environment
/// of the layout context (CSS `env(keyboard-inset-height)`), not from a
/// private engine value: a context that carries a keyboard lifts it even
/// when the engine was never told.
#[test]
fn the_sheet_follows_the_general_keyboard_value() {
    use iron_engine_ui::core::widget::layout_widget_tree;
    use iron_engine_ui::css::values::CssEnv;
    use iron_engine_ui::layout::LayoutEngine;
    let controller = SheetController::with_state(SheetState::Partial);
    let mut root: Box<dyn Widget> = Box::new(
        Md3BottomSheet::standard(
            Md3Button::new("Record", ButtonVariant::Filled),
            Md3Text::new("Content"),
            controller,
        )
        .with_partial_height(200.0),
    );
    let mut engine = LayoutEngine::new();
    let viewport = LayoutRect::new(0.0, 0.0, 400.0, 800.0);
    let mut lay = |root: &mut Box<dyn Widget>, keyboard: f32| {
        let env = CssEnv::new([0.0, 0.0, 24.0, 0.0], keyboard);
        let ctx = CssContext::new(400.0, 800.0).with_env(env);
        for _ in 0..3 {
            layout_widget_tree(root, &mut engine, &ctx, 400.0, 800.0);
        }
        root.as_any()
            .downcast_ref::<Md3BottomSheet>()
            .map(|s| s.panel_rect(viewport))
            .expect("the sheet")
    };
    let low = lay(&mut root, 0.0);
    let high = lay(&mut root, 300.0);
    assert!(
        (high.height - low.height - (300.0 - 24.0)).abs() < 1.0,
        "the panel grows by the keyboard over the gesture bar: {low:?} -> {high:?}"
    );
    let back = lay(&mut root, 0.0);
    assert_eq!(back, low);
}
