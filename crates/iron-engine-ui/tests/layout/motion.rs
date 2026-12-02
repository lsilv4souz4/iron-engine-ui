//! Tests for motion and layout.
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::prelude::motion::Md3MotionView;
use iron_engine_ui::prelude::motion::MotionController;
use iron_engine_ui::prelude::motion::MotionCurve;
use iron_engine_ui::prelude::motion::MotionKind;
use iron_engine_ui::prelude::motion::MotionPlayer;
use iron_engine_ui::prelude::motion::SpringPreset;
use iron_engine_ui::{
    core::{
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
};
use std::collections::HashMap;
#[derive(Default)]
struct Frame {
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    o: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}
impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>, width: f32, height: f32) {
        render_widget_tree(
            root,
            &mut LayoutEngine::new(),
            &CssContext::new(width, height),
            &ThemeManager::default(),
            width,
            height,
            &mut RenderOutput::new(
                &mut self.p,
                &mut self.text,
                &mut self.o,
                &mut self.ot,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
        root.update_layout_boxes(&self.boxes);
    }
    fn settle(&mut self, root: &mut Box<dyn Widget>, width: f32, height: f32) {
        let mut settled = false;
        for _ in 0..4 {
            let previous = self.boxes.clone();
            self.draw(root, width, height);
            // A visual spring can remain active with dt=0 after geometry has
            // converged. Compare layout, rather than interpreting motion as
            // another required layout pass.
            root.tick(0.0);
            if self.boxes == previous {
                settled = true;
                break;
            }
        }
        assert!(settled, "layout did not settle within four host passes");
    }
    fn click(
        &self,
        root: &mut Box<dyn Widget>,
        manager: &mut InteractionManager,
        point: LogicalPoint,
    ) {
        manager.on_pointer_down(point, 0, &self.hits, root, &self.boxes);
        manager.on_pointer_up(point, 0, &self.hits, root, &self.boxes);
    }
}
fn key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        ctrl: false,
        shift: false,
        alt: false,
    })
}

#[test]
fn spring_presets_retarget_without_position_or_velocity_jump_and_settle() {
    for preset in [
        SpringPreset::FastSpatial,
        SpringPreset::DefaultSpatial,
        SpringPreset::SlowSpatial,
        SpringPreset::FastEffects,
        SpringPreset::DefaultEffects,
        SpringPreset::SlowEffects,
    ] {
        let c = MotionController::default();
        c.set_spring(preset);
        c.set_target(1.0);
        let mut p = MotionPlayer::new(MotionKind::Spring, c.clone());
        assert!(p.tick(1.0 / 60.0));
        assert!(p.value() > 0.0);
        let (before, velocity) = (p.value(), p.velocity());
        c.set_target(0.0);
        p.tick(0.0);
        assert_eq!(p.value(), before);
        assert_eq!(p.velocity(), velocity);
        c.set_playing(false);
        p.tick(0.0);
        assert!(!p.tick(1.0));
        assert_eq!(p.value(), before);
        c.set_playing(true);
        for _ in 0..600 {
            p.tick(1.0 / 60.0);
        }
        assert_eq!(p.value(), 0.0);
        assert!(!p.tick(0.1));
    }
}
#[test]
fn curve_interrupt_speed_pause_reduced_motion_and_shared_targets_are_defined() {
    for curve in [
        MotionCurve::Emphasized,
        MotionCurve::EmphasizedDecelerate,
        MotionCurve::EmphasizedAccelerate,
        MotionCurve::Standard,
        MotionCurve::StandardDecelerate,
        MotionCurve::StandardAccelerate,
    ] {
        let c = MotionController::default();
        c.set_curve(curve);
        c.set_target(1.0);
        let mut a = MotionPlayer::new(MotionKind::Curve, c.clone());
        let mut b = MotionPlayer::new(MotionKind::Morph, c.clone());
        a.tick(0.3);
        b.tick(0.3);
        assert_eq!(
            a.value(),
            b.value(),
            "players must not consume a shared target command"
        );
        let before = a.value();
        c.set_target(0.0);
        a.tick(0.0);
        assert_eq!(a.value(), before);
        for _ in 0..200 {
            a.tick(0.01);
        }
        assert_eq!(a.value(), 0.0);
        assert!(!a.tick(0.1));
    }
    let c = MotionController::default();
    c.set_duration(0.5);
    c.set_speed(2.0);
    c.set_target(0.5);
    let mut p = MotionPlayer::new(MotionKind::Morph, c.clone());
    p.tick(0.25);
    assert_eq!(p.value(), 0.5);
    c.set_playing(false);
    c.set_target(1.0);
    p.tick(1.0);
    assert_eq!(p.value(), 0.5);
    // Reduced motion is a short fade by default: the first look
    // starts it, it ends within 0.15 s, then no more frames are asked.
    c.set_reduced_motion(true);
    assert!(p.tick(0.0));
    assert!(p.value() < 1.0);
    p.tick(0.2);
    assert_eq!(p.value(), 1.0);
    assert!(!p.tick(0.1));
}
#[test]
fn motion_rejects_invalid_inputs_and_large_dt_remains_finite() {
    let c = MotionController::default();
    let before = c.settings();
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        c.set_target(invalid);
        c.set_duration(invalid);
        c.set_speed(invalid);
    }
    c.set_duration(0.0);
    c.set_speed(-1.0);
    assert_eq!(c.settings(), before);
    c.set_target(1.0);
    let mut p = MotionPlayer::new(MotionKind::Spring, c.clone());
    p.tick(0.0);
    for dt in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
        assert!(!p.tick(dt));
        assert_eq!(p.value(), 0.0);
    }
    c.set_speed(f32::MAX);
    p.tick(f32::MAX);
    assert!(p.value().is_finite());
    assert!(p.velocity().is_finite());
}
#[test]
fn ripple_coordinates_pause_cancel_reduced_and_final_fade_have_redraw() {
    let c = MotionController::default();
    let mut view = Md3MotionView::new(MotionKind::Ripple, c.clone());
    let r = LayoutRect::new(100.0, 200.0, 400.0, 180.0);
    view.handle_event(&DomEvent::pointer_down(130.0, 240.0, 0), r);
    assert_eq!(
        (view.ripple_state().origin_x, view.ripple_state().origin_y),
        (30.0, 40.0)
    );
    // The shader compares the origin with absolute pixel positions, like Md3Button.
    view.tick(0.05);
    let mut prims = Vec::new();
    view.render(r, r, &ThemeManager::default(), &mut prims);
    let ripple = prims
        .iter()
        .find(|p| p.ripple_data[3] > 0.0)
        .map(|p| p.ripple_data)
        .unwrap_or_default();
    assert_eq!((ripple[0], ripple[1]), (130.0, 240.0));
    view.tick(0.3);
    assert!(
        !view.tick(0.1),
        "holding a stationary ripple must not schedule infinite redraws"
    );
    c.set_playing(false);
    view.tick(0.0);
    let before = view.ripple_state();
    assert!(!view.tick(1.0));
    assert_eq!(view.ripple_state(), before);
    view.handle_event(&DomEvent::new(DomEventKind::PointerCancel), r);
    assert_eq!(view.ripple_state().opacity, 0.0);
    c.set_playing(true);
    view.handle_event(&key(13), r);
    view.tick(0.0);
    assert!(
        view.tick(1.0),
        "last visible ripple frame must invalidate when opacity reaches zero"
    );
    assert_eq!(view.ripple_state().opacity, 0.0);
    assert!(!view.tick(0.1));
    c.set_reduced_motion(true);
    view.tick(0.0);
    assert_eq!(
        view.handle_event(&DomEvent::pointer_down(130.0, 240.0, 0), r),
        EventResponse::Ignored
    );
    assert!(!view.tick(0.1));
}
#[test]
fn all_motion_surfaces_stay_in_allocated_geometry_and_morph_is_filled_vector() {
    for kind in [
        MotionKind::Spring,
        MotionKind::Curve,
        MotionKind::Ripple,
        MotionKind::Morph,
        MotionKind::Carousel,
    ] {
        let c = MotionController::default();
        c.set_target(1.0);
        c.set_reduced_motion(true);
        let mut view = Md3MotionView::new(kind, c);
        // Reduced motion is a short fade; tick past it to the end.
        view.tick(0.0);
        view.tick(0.2);
        for width in [24.0, 160.0, 320.0, 640.0] {
            let r = LayoutRect::new(30.0, 50.0, width, 180.0);
            let mut p = Vec::new();
            let mut text = Vec::new();
            view.render(r, r, &ThemeManager::default(), &mut p);
            view.render_text(r, r, &ThemeManager::default(), &mut text);
            assert!(p.iter().all(|p| p.bounds.iter().all(|v| v.is_finite())
                && p.bounds[2] >= 0.0
                && p.bounds[3] >= 0.0));
            assert!(p.iter().all(|p| p.clip_bounds == r.to_array()));
            if kind == MotionKind::Morph && width > 24.0 {
                assert_eq!(text.len(), 1);
                let path = text[0].vector_data().unwrap_or("");
                assert!(path.contains('Z'));
                assert!(swash::zeno::validate_svg(path).is_ok());
            }
            if matches!(kind, MotionKind::Spring | MotionKind::Curve) {
                let b = p[1].bounds;
                assert!(b[0] >= r.x && b[0] + b[2] <= r.x + r.width + 0.001);
            }
        }
    }
}
#[test]
fn owned_vector_path_rasterization_reuses_cache_without_static_lifetime() {
    let mut atlas = iron_engine_ui::text::atlas::GlyphAtlas::new(512);
    let path = md3_design::motion::MorphPathEngine::checkbox_check_outline_path(1.0, 1.5);
    let glyph = atlas.get_or_rasterize_icon(&path, 96);
    assert!(glyph.is_some());
    let pixels = atlas.pixels.clone();
    let command =
        TextDrawCommand::vector_path(path, 0.0, 0.0, 96, [1.0; 4], [0.0, 0.0, 96.0, 96.0]);
    let same = atlas.get_or_rasterize_icon(command.vector_data().unwrap_or(""), 96);
    assert_eq!(glyph.map(|g| g.uv_bounds), same.map(|g| g.uv_bounds));
    assert_eq!(pixels, atlas.pixels);
    assert!(pixels.iter().any(|p| *p > 0));
    assert!(md3_design::motion::MorphPathEngine::checkbox_check_outline_path(0.0, 1.5).is_empty());
}
#[test]
fn layout_binding_resizes_adaptive_box_preserving_ids_focus_and_settles() {
    let width = Signal::new(640.0_f32);
    let read = width;
    let mut box_ = AdaptiveBox::new(500.0);
    box_.style.max_width = CssValue::Percent(100.0);
    box_.style.flex_shrink = 0.0;
    for name in ["A", "B", "C"] {
        box_.add_child(Md3Button::new(name, ButtonVariant::Filled));
    }
    let ids: Vec<_> = box_.children().iter().map(|w| w.id()).collect();
    let sample = StateObserver::new(box_, |_| {})
        .with_layout_input(move || read.get(), |b, w| b.style.width = CssValue::Dp(w));
    let sample_id = sample.id();
    let mut root: Box<dyn Widget> = Box::new(sample);
    let mut frame = Frame::default();
    frame.settle(&mut root, 1000.0, 400.0);
    let a = frame.boxes[&ids[0]];
    let b = frame.boxes[&ids[1]];
    assert!(b.x > a.x);
    let mut manager = InteractionManager::new();
    frame.click(
        &mut root,
        &mut manager,
        LogicalPoint::new(a.x + 5.0, a.y + 5.0),
    );
    width.set(320.0);
    frame.settle(&mut root, 1000.0, 400.0);
    manager.reconcile_layout(&frame.boxes);
    assert_eq!(frame.boxes[&sample_id].width, 320.0);
    assert!(frame.boxes[&ids[1]].y > frame.boxes[&ids[0]].y);
    assert_eq!(manager.focused_widget, Some(ids[0]));
    width.set(960.0);
    frame.settle(&mut root, 280.0, 400.0);
    assert_eq!(frame.boxes[&sample_id].width, 280.0);
    assert!(frame.boxes[&ids[1]].y > frame.boxes[&ids[0]].y);
    frame.settle(&mut root, 1000.0, 400.0);
    assert!(frame.boxes[&ids[1]].x > frame.boxes[&ids[0]].x);
    assert_eq!(
        root.children().iter().map(|w| w.id()).collect::<Vec<_>>(),
        ids
    );
}
#[test]
fn scaffold_binding_preserves_selection_semantics_and_content_through_resize() {
    let width = Signal::new(700.0_f32);
    let read = width;
    let label = Md3Text::new("Navigation");
    let mut scaffold = Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("Home", md3_icons::Md3IconPaths::HOME, true),
        NavigationItem::new("Settings", md3_icons::Md3IconPaths::SETTINGS, false),
    ])
    .with_content(Md3Text::new("Content"));
    scaffold.style_mut().height = CssValue::Dp(320.0);
    scaffold.style_mut().max_width = CssValue::Percent(100.0);
    scaffold.style_mut().flex_shrink = 0.0;
    let child_id = scaffold.children()[0].id();
    let wrapper = StateObserver::for_text(scaffold, &label, |s| {
        format!("Selected {}", s.selected_index())
    })
    .with_layout_input(
        move || read.get(),
        |s, w| s.style_mut().width = CssValue::Dp(w),
    );
    let id = wrapper.id();
    let mut parent = FlexContainer::col();
    parent.style.width = CssValue::Percent(100.0);
    let mut root: Box<dyn Widget> = Box::new(parent.with_child(wrapper).with_child(label));
    let mut f = Frame::default();
    f.settle(&mut root, 1000.0, 500.0);
    let mut manager = InteractionManager::new();
    f.click(&mut root, &mut manager, LogicalPoint::new(20.0, 85.0));
    for (requested, available, expected) in [
        (360.0, 1000.0, 360.0),
        (1000.0, 1000.0, 1000.0),
        (1000.0, 400.0, 400.0),
    ] {
        width.set(requested);
        f.settle(&mut root, available, 500.0);
        assert_eq!(f.boxes[&id].width, expected);
        assert!(f.text.iter().any(|t| t.text == "Selected 1"));
        assert!(f.boxes.contains_key(&child_id));
        let semantic = root.children()[0].accessibility_node(f.boxes[&id]);
        assert!(
            semantic.is_some(),
            "binding must forward accessibility, unlike the removed local adapter"
        );
    }
}
