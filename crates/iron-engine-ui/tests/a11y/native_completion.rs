//! Completion tests for native accessibility.
#[cfg(feature = "native-accessibility")]
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::core::native_accessibility::AccessKitExt;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::motion::InteractiveTransition;
use iron_engine_ui::prelude::motion::Md3MotionView;
use iron_engine_ui::prelude::motion::MotionController;
use iron_engine_ui::prelude::motion::MotionKind;
use iron_engine_ui::{prelude::*, widgets::CarouselPageProvider};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
#[test]
fn million_page_provider_is_sparse_bounded_and_keeps_visible_identity() {
    let built = Rc::new(Cell::new(0));
    let count = built.clone();
    let controller = CarouselController::default();
    controller.set_reduced_motion(true);
    let mut carousel = Md3Carousel::lazy(1_000_000, controller.clone(), move |i| {
        count.set(count.get() + 1);
        Box::new(Md3Text::new(format!("Page {i}")))
    })
    .with_lazy_cache_capacity(4);
    let mut layout = LayoutEngine::default();
    let ctx = CssContext::new(640.0, 240.0);
    carousel.layout(&mut layout, &ctx);
    let identity: Vec<_> = carousel.children().iter().map(|c| c.id()).collect();
    for _ in 0..4 {
        layout.clear();
        carousel.layout(&mut layout, &ctx);
    }
    assert_eq!(
        identity,
        carousel
            .children()
            .iter()
            .map(|c| c.id())
            .collect::<Vec<_>>()
    );
    assert!(built.get() <= 7);
    controller.select(999_990);
    carousel.tick(0.0);
    layout.clear();
    carousel.layout(&mut layout, &ctx);
    assert!(carousel.visible_indices().contains(&999_990));
    assert!(carousel.retained_page_count() <= carousel.visible_indices().len() + 4);
    assert!(built.get() <= 14);
    let prior = carousel.scroll_offset();
    let id = carousel.id();
    let rect = LayoutRect::new(0.0, 0.0, 640.0, 240.0);
    carousel.dispatch_event_to_target(
        id,
        &iron_engine_ui::js::events::DomEvent::pointer_down(200.0, 20.0, 0),
        rect,
    );
    carousel.dispatch_event_to_target(
        id,
        &iron_engine_ui::js::events::DomEvent::pointer_move(189.75, 20.0),
        rect,
    );
    let expected = 10.25 / 252.0;
    assert!((carousel.scroll_offset() - prior - expected).abs() < 0.00001);
}
struct Provider {
    released: Rc<RefCell<Vec<usize>>>,
}
impl CarouselPageProvider for Provider {
    fn len(&self) -> usize {
        100
    }
    fn build(&mut self, i: usize) -> Box<dyn Widget> {
        Box::new(Md3Text::new(format!("Page {i}")))
    }
    fn release(&mut self, i: usize, _page: Box<dyn Widget>) {
        self.released.borrow_mut().push(i);
    }
}
#[test]
fn lazy_eviction_and_disposal_release_pages_but_relayout_does_not() {
    let released = Rc::new(RefCell::new(vec![]));
    let controller = CarouselController::default();
    controller.set_reduced_motion(true);
    let mut carousel = Md3Carousel::with_provider(
        Provider {
            released: released.clone(),
        },
        controller.clone(),
    )
    .with_lazy_cache_capacity(0);
    let mut layout = LayoutEngine::default();
    let ctx = CssContext::new(640.0, 240.0);
    carousel.layout(&mut layout, &ctx);
    let first = carousel.children()[0].id();
    layout.clear();
    carousel.layout(&mut layout, &ctx);
    assert_eq!(first, carousel.children()[0].id());
    assert!(released.borrow().is_empty());
    controller.select(50);
    carousel.tick(0.0);
    layout.clear();
    carousel.layout(&mut layout, &ctx);
    assert!(!released.borrow().is_empty());
    assert_eq!(
        carousel.retained_page_count(),
        carousel.visible_indices().len()
    );
    let before = released.borrow().len();
    let visible = carousel.visible_indices().len();
    drop(carousel);
    assert_eq!(released.borrow().len(), before + visible);
}

#[test]
fn pinch_preserves_anchor_under_reduced_motion_and_cancel_restores_geometry() {
    use iron_engine_ui::js::events::{DomEvent, DomEventKind, GesturePhase};
    let controller = CarouselController::default();
    controller.set_reduced_motion(true);
    let mut carousel =
        Md3Carousel::lazy(100, controller, |i| Box::new(Md3Text::new(format!("{i}"))))
            .with_pinch_zoom(96.0, 480.0);
    let mut layout = LayoutEngine::default();
    carousel.layout(&mut layout, &CssContext::new(640.0, 240.0));
    let id = carousel.id();
    let rect = LayoutRect::new(0.0, 0.0, 640.0, 240.0);
    let send = |c: &mut Md3Carousel, phase, scale| {
        c.dispatch_event_to_target(
            id,
            &DomEvent::new(DomEventKind::Pinch {
                scale,
                x: 200.0,
                y: 20.0,
                phase,
            }),
            rect,
        )
    };
    send(&mut carousel, GesturePhase::Started, 1.0);
    send(&mut carousel, GesturePhase::Moved, 1.5);
    assert_eq!(carousel.page_width(), 360.0);
    let anchor = carousel.scroll_offset() + 200.0 / 372.0;
    assert!((anchor - 200.0 / 252.0).abs() < 0.00001);
    carousel.tick(0.01);
    assert!((carousel.scroll_offset() + 200.0 / 372.0 - anchor).abs() < 0.00001);
    send(&mut carousel, GesturePhase::Cancelled, 1.0);
    assert_eq!(carousel.page_width(), 240.0);
    assert_eq!(carousel.scroll_offset(), 0.0);
    assert!(carousel.active_capture_widget().is_none());
    let outside = WidgetId::next();
    assert_eq!(
        carousel.dispatch_event_to_target(
            outside,
            &DomEvent::new(DomEventKind::Pinch {
                scale: 1.0,
                x: 200.0,
                y: 20.0,
                phase: GesturePhase::Started
            }),
            rect
        ),
        EventResponse::Ignored
    );
    assert!(carousel.active_capture_widget().is_none());
}

#[test]
fn bidi_boundaries_retain_both_affinities_and_vertical_moves_keep_visual_x() {
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::text::layout::{CaretAffinity, TextLayout};
    let layout = TextLayout::shape("abc אבג def", 15);
    assert!(
        (layout.caret(4, CaretAffinity::Leading).x - layout.caret(4, CaretAffinity::Trailing).x)
            .abs()
            > 1.0
    );
    let mut editor = Md3CodeEditor::from_text("abcdefghij\nx\nabcdefghij");
    editor.is_focused = true;
    editor.cursor_col = 8;
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 240.0);
    let down = DomEvent::new(DomEventKind::KeyDown {
        key_code: 40,
        shift: false,
        ctrl: false,
        alt: false,
    });
    editor.handle_event(&down, rect);
    assert_eq!(editor.cursor_line, 1);
    assert_eq!(editor.cursor_col, 1);
    editor.handle_event(&down, rect);
    assert_eq!(editor.cursor_line, 2);
    assert_eq!(editor.cursor_col, 8);
}

#[test]
fn system_accessibility_preferences_preserve_application_choices_and_stop_motion() {
    use iron_engine_ui::core::theme::SystemUiPreferences;
    use md3_design::color::ContrastLevel;
    let mut theme = ThemeManager::default();
    theme.set_contrast(ContrastLevel::Medium);
    theme.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        animations: Some(false),
        transparency: Some(false),
        ..Default::default()
    });
    assert_eq!(theme.contrast(), ContrastLevel::High);
    assert!(theme.reduced_motion());
    assert!(theme.reduced_transparency());
    theme.set_system_preferences(Default::default());
    assert_eq!(theme.contrast(), ContrastLevel::High); // Unknown does not clear a known preference.
    theme.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(false),
        animations: Some(true),
        transparency: Some(true),
        ..Default::default()
    });
    assert_eq!(theme.contrast(), ContrastLevel::Medium);
    assert!(!theme.reduced_motion());
    assert!(!theme.reduced_transparency());
    let mut indicator = Md3CircularProgress::indeterminate();
    indicator.set_reduced_motion(true);
    assert!(!indicator.tick(1.0));
    let controller = CarouselController::default();
    let mut carousel = Md3Carousel::lazy(20, controller.clone(), |i| {
        Box::new(Md3Text::new(format!("{i}")))
    });
    carousel.set_reduced_motion(true);
    controller.select(10);
    carousel.tick(0.01);
    assert_eq!(carousel.scroll_offset(), 10.0);
    assert!(!carousel.tick(0.01));
    controller.set_reduced_motion(true);
    carousel.set_reduced_motion(false);
    controller.select(15);
    carousel.tick(0.01);
    assert_eq!(carousel.scroll_offset(), 15.0); // Application setting survives removal of OS override.
}

#[cfg(feature = "native-accessibility")]
#[test]
fn native_text_geometry_is_per_grapheme_directional_and_password_safe() -> Result<(), String> {
    use iron_engine_ui::core::accessibility::AccessibilityTree;
    let field = Md3TextField::new("Mixed").with_value("ab אבג e\u{301}");
    let rect = LayoutRect::new(10.0, 20.0, 360.0, 88.0);
    let node = field.accessibility_node(rect).ok_or("field")?;
    let text = node.text.as_ref().ok_or("text")?;
    assert!(text.geometry.len() >= 3);
    assert_eq!(
        text.native_runs()
            .iter()
            .map(|(_, s, _)| s.as_str())
            .collect::<String>(),
        text.value
    );
    assert!(text.geometry.iter().any(|g| g.rtl));
    for run in &text.geometry {
        assert_eq!(
            run.positions.len(),
            iron_engine_ui::text::grapheme_count(&run.value)
        );
        assert_eq!(run.positions.len(), run.widths.len());
        assert!(run.positions.windows(2).all(|p| p[0] <= p[1] + 0.001));
        assert!(run.bounds.height < rect.height);
    }
    let boxes = std::collections::HashMap::from([(field.id(), rect)]);
    let tree = AccessibilityTree::build_from_tree(&field, &boxes);
    let update = tree.to_accesskit(1.25).ok_or("native")?;
    let runs: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::TextRun)
        .collect();
    assert!(runs.len() >= 3);
    assert!(runs.iter().all(|(_, n)| n.character_positions().is_some()
        && n.character_widths().is_some()
        && n.text_direction().is_some()));
    let mut password = Md3TextField::new("Password").with_value("secret👩‍💻");
    password.set_password(true);
    let node = password.accessibility_node(rect).ok_or("password")?;
    let text = node.text.ok_or("masked")?;
    assert!(!format!("{text:?}").contains("secret"));
    assert!(text
        .native_runs()
        .iter()
        .all(|(_, v, _)| v.chars().all(|c| c == '•')));
    Ok(())
}

#[test]
fn controller_notifications_are_equal_write_silent_reentrant_and_disposed() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    });
    let controller = ProgressController::default();
    let mut indicator = Md3ProgressIndicator::linear(controller.clone());
    for _ in 0..32 {
        indicator.set_wakeup_notifier(wake.clone());
    }
    assert_eq!(controller.subscriber_count(), 1);
    controller.set_value(0.5);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    controller.set_value(0.5);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    let c = controller.clone();
    let sub = controller.subscribe_disposable(move || {
        if c.snapshot().value == Some(0.75) && !c.snapshot().running {
            c.set_running(true);
        }
    });
    controller.set_value(0.75);
    assert!(controller.snapshot().running);
    drop(sub);
    drop(indicator);
    assert_eq!(controller.subscriber_count(), 0);
    let previous = wakes.load(Ordering::Relaxed);
    controller.set_value(0.9);
    assert_eq!(wakes.load(Ordering::Relaxed), previous);
    let motion = MotionController::default();
    let mut view = Md3MotionView::new(MotionKind::Spring, motion.clone());
    view.set_wakeup_notifier(wake.clone());
    view.set_wakeup_notifier(wake.clone());
    assert_eq!(motion.subscriber_count(), 1);
    motion.set_target(1.0);
    assert_eq!(wakes.load(Ordering::Relaxed), previous + 1);
    motion.set_target(1.0);
    assert_eq!(wakes.load(Ordering::Relaxed), previous + 1);
    drop(view);
    assert_eq!(motion.subscriber_count(), 0);
    let signal = Signal::new("one".to_string());
    let mut text = Md3Text::from_signal(signal);
    text.set_wakeup_notifier(wake);
    assert_eq!(signal.listener_count(), 2);
    text.set_text("one");
    assert_eq!(wakes.load(Ordering::Relaxed), previous + 1);
    drop(text);
    assert_eq!(signal.listener_count(), 0);
}

#[test]
fn shaped_text_cache_respects_byte_budget_without_invalidating_font_revision(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::text::layout::TextLayout;
    let revision = TextLayout::font_revision();
    TextLayout::clear_cache();
    TextLayout::set_cache_budget(32 * 1024)?;
    TextLayout::reset_cache_stats();
    for i in 0..200 {
        TextLayout::shape(&format!("{i}:{}", "abcdef אבג ".repeat(2)), 16);
    }
    let stats = TextLayout::cache_stats();
    assert!(stats.retained_bytes <= 32 * 1024);
    assert!(stats.evictions > 0);
    assert!(stats.entries <= 512);
    let a = TextLayout::shape("warm", 16);
    let b = TextLayout::shape("warm", 16);
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    assert_eq!(TextLayout::font_revision(), revision);
    TextLayout::clear_cache();
    assert_eq!(TextLayout::cache_stats().retained_bytes, 0);
    assert!(a.width > 0.0);
    TextLayout::set_cache_budget(8 * 1024 * 1024)?;
    Ok(())
}

#[test]
fn interactive_springs_preserve_momentum_and_settle_at_all_refresh_rates() {
    for hz in [30., 60., 120., 144.] {
        let mut motion = InteractiveTransition::default();
        motion.set_target(1.0);
        for _ in 0..3 {
            motion.tick(1.0 / hz);
        }
        let (position, velocity) = (motion.value(), motion.velocity());
        motion.set_target(0.0);
        assert_eq!((position, velocity), (motion.value(), motion.velocity()));
        motion.tick(f32::NAN);
        assert_eq!((position, velocity), (motion.value(), motion.velocity()));
        for dt in [0.001, 0.07, 0.004, 0.033, 30.] {
            motion.tick(dt);
            assert!((0.0..=1.0).contains(&motion.value()));
        }
        assert!(!motion.is_active());
        motion.set_target(1.0);
        // Reduced motion ends a spring in flight at its target at once.
        motion.set_reduced_motion(true);
        assert_eq!(motion.value(), 1.0);
        assert!(!motion.tick(0.0));
        // A new target under reduced motion is a short fade, not a
        // jump; it settles within the fade and asks for no more frames.
        motion.set_target(0.0);
        assert!(motion.is_active());
        assert!(motion.tick(0.0));
        assert_eq!(motion.value(), 1.0, "no time, no movement");
        assert!(!motion.tick(0.2));
        assert_eq!(motion.value(), 0.0);
        assert_eq!(motion.velocity(), 0.0);
    }
}

#[test]
fn modal_exit_is_visual_only_and_reduced_motion_leaves_no_timer() -> Result<(), &'static str> {
    use iron_engine_ui::{
        core::{interaction::WidgetHitBox, widget::RenderOutput},
        render::PaintCommand,
    };
    use std::collections::HashMap;
    let controller = ModalController::default();
    let field = Md3TextField::new("Name");
    let field_id = field.id();
    let mut root: Box<dyn Widget> = Box::new(Md3Modal::new(
        Md3Button::new("Open", ButtonVariant::Filled),
        field,
        controller.clone(),
    ));
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(640., 480.);
    let mut draw = |root: &mut Box<dyn Widget>| {
        let (mut p, mut t, mut op, mut ot, mut hits, mut boxes, mut scene, mut overlays) = (
            vec![],
            vec![],
            vec![],
            vec![],
            Vec::<WidgetHitBox>::new(),
            HashMap::new(),
            vec![],
            vec![],
        );
        let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
        out.scene = Some(&mut scene);
        out.overlay_scene = Some(&mut overlays);
        render_widget_tree(
            root,
            &mut engine,
            &ctx,
            &ThemeManager::default(),
            640.,
            480.,
            &mut out,
        );
        (hits, overlays)
    };
    controller.open();
    root.tick(0.04);
    let (hits, scene) = draw(&mut root);
    assert!(hits.iter().any(|h| h.id == field_id));
    let opacity = match scene.first() {
        Some(PaintCommand::Transform { opacity, .. }) => *opacity,
        _ => return Err("group fade"),
    };
    assert!(opacity > 0.0 && opacity < 1.0);
    controller.close();
    root.tick(0.0);
    let (hits, scene) = draw(&mut root);
    assert!(!hits.iter().any(|h| h.id == field_id));
    assert!(root.keyboard_focus_scope().is_none());
    assert!(!scene.is_empty());
    controller.open();
    root.tick(0.0);
    let (_, scene) = draw(&mut root);
    assert!(matches!(scene.first(),Some(PaintCommand::Transform{opacity:p,..}) if *p==opacity));
    root.set_reduced_motion(true);
    root.tick(0.0);
    controller.close();
    root.tick(0.0);
    // Under reduced motion the exit is a short fade (not a jump):
    // still painted right after closing, gone within the fade, then idle.
    let (_, scene) = draw(&mut root);
    assert!(!scene.is_empty(), "the fade starts from where it was");
    root.tick(0.2);
    let (_, scene) = draw(&mut root);
    assert!(scene.is_empty());
    assert!(!root.tick(1.0));
    Ok(())
}

#[test]
fn menu_callbacks_are_immediate_during_spring_reveal() {
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    let selected = Rc::new(Cell::new(0));
    let count = selected.clone();
    let mut menu = Md3MenuButton::new("Actions", vec![Md3MenuItem::new("one", "One")])
        .with_on_selected(move |_| count.set(count.get() + 1));
    let rect = LayoutRect::new(0., 0., 120., 40.);
    let viewport = LayoutRect::new(0., 0., 640., 480.);
    let mut event = DomEvent::new(DomEventKind::Click);
    event.client_x = 10.;
    event.client_y = 10.;
    menu.handle_event(&event, rect);
    assert!(menu.is_open());
    menu.tick(0.02);
    menu.render_overlay(rect, viewport, &ThemeManager::default(), &mut vec![]);
    let bounds = menu.menu_bounds(rect, viewport);
    event.client_y = bounds.y + 20.;
    menu.handle_event(&event, rect);
    assert_eq!(selected.get(), 1);
    assert!(!menu.is_open());
    assert!(menu.tick(0.0));
    menu.set_reduced_motion(true);
    assert!(!menu.tick(1.0));
    assert!(!menu.requires_ordered_paint());
}

#[test]
fn selection_programmatic_updates_retarget_and_chip_uses_shaped_icon_layout(
) -> Result<(), &'static str> {
    let mut switch = Md3Switch::new(false);
    switch.is_selected = true;
    assert!(switch.tick(0.02));
    let (position, velocity) = (switch.spring_solver.position, switch.spring_solver.velocity);
    assert!(position > 0. && position < 1.);
    switch.set_selected(false);
    switch.tick(0.0);
    assert_eq!(
        (position, velocity),
        (switch.spring_solver.position, switch.spring_solver.velocity)
    );
    switch.set_reduced_motion(true);
    switch.tick(0.0);
    assert_eq!(switch.spring_solver.position, 0.);
    assert!(!switch.tick(0.0));
    let mut checkbox = Md3Checkbox::new(CheckState::Unchecked);
    checkbox.state = CheckState::Checked;
    assert!(checkbox.tick(0.02));
    checkbox.set_state(CheckState::Indeterminate);
    checkbox.set_reduced_motion(true);
    checkbox.tick(0.0);
    assert_eq!(checkbox.progress, 0.);
    let mut chip = Md3Chip::new("אבג 👩‍💻 WWW iii");
    chip.set_leading_icon(Some(md3_icons::Md3IconPaths::HOME));
    let width = chip
        .flex_style()
        .width
        .resolve_px(&CssContext::default())
        .ok_or("width")?;
    assert!(
        (width
            - // Chip label in LabelLarge (MD3).
                iron_engine_ui::text::layout::TextLayout::shape_styled(
                    chip.label(),
                    &UiMetrics::default().type_style(TypeRole::LabelLarge),
                )
                .width
                .ceil()
            - 56.)
            .abs()
            < 0.01
    );
    let rect = LayoutRect::new(0., 0., width, 32.);
    let mut commands = vec![];
    chip.render_text(rect, rect, &ThemeManager::default(), &mut commands);
    assert!(commands.iter().any(|c| c.icon_path == chip.leading_icon()));
    let label = commands
        .iter()
        .find(|c| !c.text.is_empty())
        .ok_or("chip label")?;
    assert!(label.x >= 32.);
    Ok(())
}

#[test]
fn readonly_disabled_fields_and_invalid_select_indices_do_not_mutate_or_panic(
) -> Result<(), &'static str> {
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    let rect = LayoutRect::new(0., 0., 320., 80.);
    let mut field = Md3TextField::new("Readonly")
        .with_value("👩‍💻 café")
        .with_readonly(true);
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    for event in [
        DomEventKind::TextInput("X".into()),
        DomEventKind::ImePreedit("composition".into(), None),
        DomEventKind::AccessibilitySetValue("replace".into()),
        DomEventKind::KeyDown {
            key_code: 8,
            ctrl: false,
            shift: false,
            alt: false,
        },
        DomEventKind::KeyDown {
            key_code: 90,
            ctrl: true,
            shift: false,
            alt: false,
        },
    ] {
        assert_eq!(
            field.handle_event(&DomEvent::new(event), rect),
            EventResponse::Ignored
        );
    }
    assert_eq!(field.value(), "👩‍💻 café");
    assert!(field.is_focusable());
    assert!(field.preedit_text().is_none());
    assert!(field
        .accessibility_node(rect)
        .and_then(|n| n.text)
        .is_some_and(|t| t.readonly));
    field.set_disabled(true);
    assert_eq!(
        field.handle_event(&DomEvent::new(DomEventKind::Focus), rect),
        EventResponse::Ignored
    );
    assert!(!field.is_focusable());
    assert!(!field.is_focused());
    assert!(field
        .accessibility_node(rect)
        .is_some_and(|n| n.is_disabled));
    let mut select = Md3Select::new("Choose", ["A", "B"]);
    select.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: 40,
            ctrl: false,
            shift: false,
            alt: false,
        }),
        rect,
    );
    // The arrow highlights option 0; Enter confirms it.
    assert_eq!(select.highlighted_index(), Some(0));
    select.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: 13,
            ctrl: false,
            shift: false,
            alt: false,
        }),
        rect,
    );
    assert_eq!(select.selected_index(), Some(0));
    assert!(select.set_selected_index(Some(usize::MAX)).is_err());
    assert_eq!(select.selected_index(), Some(0));
    select.set_disabled(true);
    assert_eq!(
        select.handle_event(&DomEvent::click(10., 10.), rect),
        EventResponse::Ignored
    );
    assert!(!select.is_open());
    assert!(!select.is_focusable());
    Ok(())
}
