//! Transform tests.
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::prelude::motion::MotionController;
use iron_engine_ui::{
    core::{interaction::InteractionManager, widget::RenderOutput},
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
    render::PaintCommand,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Debug)]
struct Probe {
    id: WidgetId,
    events: Rc<RefCell<Vec<(DomEvent, LayoutRect)>>>,
}
impl Widget for Probe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        let node = e.create_flex_node(
            &FlexDivStyle::col()
                .with_width(CssValue::Px(40.0))
                .with_height(CssValue::Px(20.0)),
            c,
        );
        assert!(node.is_ok());
        node.unwrap_or(iron_engine_ui::layout::NodeId::PLACEHOLDER)
    }
    fn render(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        _: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        out.push(GpuPrimitiveInstance {
            bounds: r.to_array(),
            clip_bounds: c.to_array(),
            bg_color: [1.0; 4],
            ..Default::default()
        });
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn handle_event(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
        self.events.borrow_mut().push((e.clone(), r));
        EventResponse::Consumed
    }
}
#[test]
fn nested_affine_hit_testing_dispatch_and_singular_scopes() -> Result<(), &'static str> {
    let events = Rc::new(RefCell::new(vec![]));
    let id = WidgetId::next();
    let inner =
        Affine2::rotation(std::f32::consts::FRAC_PI_4).then(Affine2::translation(15.0, 10.0));
    let outer = Affine2::scale(1.2, 0.8).then(Affine2::translation(10.0, 8.0));
    let mut root: Box<dyn Widget> = Box::new(
        Md3Transform::new(
            outer,
            Md3Transform::new(
                inner,
                Probe {
                    id,
                    events: events.clone(),
                },
            )
            .with_layout_style(
                FlexDivStyle::col()
                    .with_width(CssValue::Px(60.0))
                    .with_height(CssValue::Px(60.0)),
            ),
        )
        .with_layout_style(
            FlexDivStyle::col()
                .with_width(CssValue::Px(100.0))
                .with_height(CssValue::Px(100.0)),
        ),
    );
    let (mut p, mut t, mut op, mut ot, mut hits, mut boxes, mut scene, mut overlays) = (
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        LayoutBoxes::default(),
        vec![],
        vec![],
    );
    let mut e = LayoutEngine::new();
    let mut output = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
    output.scene = Some(&mut scene);
    output.overlay_scene = Some(&mut overlays);
    render_widget_tree(
        &mut root,
        &mut e,
        &CssContext::new(128.0, 128.0),
        &ThemeManager::default(),
        128.0,
        128.0,
        &mut output,
    );
    assert!(e.stabilization.converged);
    assert!(matches!(scene[0], PaintCommand::Transform { .. }));
    let point = inner.then(outer).point(20.0, 10.0);
    let hit = InteractionManager::hit_test(&hits, LogicalPoint::new(point[0], point[1]))
        .ok_or("transformed hit")?;
    assert_eq!(hit.id, id);
    let mut manager = InteractionManager::new();
    manager.on_cursor_moved(
        LogicalPoint::new(point[0], point[1]),
        &hits,
        &mut root,
        &boxes,
    );
    let event = DomEvent::pointer_down(point[0], point[1], 0);
    assert_eq!(
        InteractionManager::dispatch_to_widget(&mut root, id, &event, boxes[&id]),
        EventResponse::Consumed
    );
    let values = events.borrow();
    let (event, rect) = values.last().ok_or("dispatched event")?;
    assert!((event.client_x - 20.0).abs() < 0.001 && (event.client_y - 10.0).abs() < 0.001);
    assert_eq!(*rect, LayoutRect::new(0.0, 0.0, 40.0, 20.0));
    assert!(
        matches!(event.kind,DomEventKind::PointerDown {x,y,..} if (x-20.0).abs()<0.001 && (y-10.0).abs()<0.001)
    );
    // Inside the transformed AABB, outside the rotated polygon: must not click.
    let bound = inner
        .then(outer)
        .bounds(LayoutRect::new(0.0, 0.0, 40.0, 20.0));
    assert!(
        InteractionManager::hit_test(&hits, LogicalPoint::new(bound.x + 0.1, bound.y + 0.1))
            .is_none()
    );
    assert!(Affine2::scale(0.0, 1.0).inverse().is_none());
    assert!(Affine2::translation(f32::NAN, 0.0).inverse().is_none());
    Ok(())
}

#[test]
fn affine_roundtrip_includes_reflections_nonuniform_scale_and_pivot() -> Result<(), &'static str> {
    for angle in [-3.0, -0.4, 0.0, 1.7, 3.0] {
        let m = Affine2::scale(-1.3, 0.7)
            .then(Affine2::rotation(angle))
            .then(Affine2::translation(37.0, -9.0))
            .around(20.0, 10.0);
        let p = m.point(11.3, 42.0);
        let q = m
            .inverse()
            .ok_or("invertible reflection")?
            .point(p[0], p[1]);
        assert!((q[0] - 11.3).abs() < 0.0001 && (q[1] - 42.0).abs() < 0.0001);
    }
    Ok(())
}

#[derive(Default)]
struct Frame {
    p: Vec<GpuPrimitiveInstance>,
    t: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<iron_engine_ui::core::interaction::WidgetHitBox>,
    boxes: LayoutBoxes,
    scene: Vec<PaintCommand>,
    overlays: Vec<PaintCommand>,
}
fn frame(root: &mut Box<dyn Widget>, theme: &ThemeManager, width: f32) -> Frame {
    let mut f = Frame::default();
    let mut e = LayoutEngine::new();
    let mut out = RenderOutput::new(
        &mut f.p,
        &mut f.t,
        &mut f.op,
        &mut f.ot,
        &mut f.hits,
        &mut f.boxes,
    );
    out.scene = Some(&mut f.scene);
    out.ordered_effects_only = true;
    out.overlay_scene = Some(&mut f.overlays);
    render_widget_tree(
        root,
        &mut e,
        &CssContext::new(width, 400.0),
        theme,
        width,
        400.0,
        &mut out,
    );
    assert!(e.stabilization.converged);
    f
}
#[test]
fn animated_real_button_and_field_keep_tab_focus_text_state_and_semantic_bounds() {
    let clicks = Rc::new(std::cell::Cell::new(0));
    let count = clicks.clone();
    let button = Md3Button::new("Save", ButtonVariant::Filled)
        .with_on_click(move || count.set(count.get() + 1));
    let bid = button.id();
    let field = Md3TextField::new("Name");
    let fid = field.id();
    let value = Rc::new(RefCell::new(String::new()));
    let read = value.clone();
    let controller = MotionController::default();
    let content = FlexContainer::col()
        .with_child(button)
        .with_child(StateObserver::new(field, move |field| {
            *read.borrow_mut() = field.value().to_owned()
        }));
    let mut root: Box<dyn Widget> = Box::new(
        Md3Transform::new(Affine2::IDENTITY, content)
            .with_layout_style(
                FlexDivStyle::col()
                    .with_width(CssValue::Px(320.0))
                    .with_height(CssValue::Px(200.0)),
            )
            .with_motion(
                controller.clone(),
                TransformPose::default(),
                TransformPose {
                    translation: [30.0, 24.0],
                    scale: [0.9, 0.9],
                    rotation: 0.1,
                    opacity: 0.8,
                    ..Default::default()
                },
            ),
    );
    let theme = ThemeManager::default();
    let f = frame(&mut root, &theme, 640.0);
    let mut manager = InteractionManager::new();
    let tab = DomEvent::new(DomEventKind::KeyDown {
        key_code: 9,
        shift: false,
        ctrl: false,
        alt: false,
    });
    manager.dispatch_keyboard_event(&tab, &mut root, &f.hits, &f.boxes);
    assert_eq!(manager.focused_widget, Some(bid));
    manager.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: 13,
            shift: false,
            ctrl: false,
            alt: false,
        }),
        &mut root,
        &f.hits,
        &f.boxes,
    );
    assert_eq!(clicks.get(), 1);
    manager.dispatch_keyboard_event(&tab, &mut root, &f.hits, &f.boxes);
    assert_eq!(manager.focused_widget, Some(fid));
    manager.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::TextInput("Ferris 🦀".into())),
        &mut root,
        &f.hits,
        &f.boxes,
    );
    assert_eq!(*value.borrow(), "Ferris 🦀");
    controller.set_target(1.0);
    root.tick(1.0 / 60.0);
    let moving = frame(&mut root, &theme, 640.0);
    controller.reverse();
    root.tick(0.0);
    let retargeted = frame(&mut root, &theme, 800.0);
    assert_eq!(moving.boxes[&fid], retargeted.boxes[&fid]); // Retarget preserves position at dt=0.
    manager.reconcile_keyboard_focus(&mut root, &retargeted.hits, &retargeted.boxes);
    assert_eq!(manager.focused_widget, Some(fid));
    let tree = iron_engine_ui::core::accessibility::AccessibilityTree::build_from_tree(
        root.as_ref(),
        &retargeted.boxes,
    );
    assert_eq!(tree.nodes[&fid].bounds, retargeted.boxes[&fid]);
    for _ in 0..500 {
        root.tick(1.0 / 120.0);
    }
    assert!(!root.tick(1.0 / 120.0));
    assert_eq!(*value.borrow(), "Ferris 🦀");
}

#[test]
fn material_and_transform_commands_survive_modal_mdi_and_observer_wrappers() {
    fn has_material(scene: &[PaintCommand]) -> bool {
        scene.iter().any(|c| match c {
            PaintCommand::Material { .. } => true,
            PaintCommand::Transform { commands, .. } => has_material(commands),
            _ => false,
        })
    }
    let content = || {
        StateObserver::new(
            Md3Material::new(
                MaterialStyle::default(),
                Md3Transform::new(Affine2::translation(8.0, 4.0), Md3TextField::new("Field")),
            ),
            |_| {},
        )
    };
    let modal = ModalController::new();
    modal.open();
    let mut root: Box<dyn Widget> = Box::new(Md3Modal::new(FlexContainer::col(), content(), modal));
    let f = frame(&mut root, &ThemeManager::default(), 640.0);
    assert!(has_material(&f.overlays));
    assert!(f.hits.iter().any(|h| h.geometry.is_some()));
    let mut root: Box<dyn Widget> =
        Box::new(Md3InternalWindow::new("MDI", 0.0, 0.0, 400.0, 250.0).with_child(content()));
    let f = frame(&mut root, &ThemeManager::default(), 640.0);
    assert!(has_material(&f.scene));
    assert!(f.hits.iter().any(|h| h.geometry.is_some()));
    let theme = ThemeManager::new(
        md3_design::color::Argb::BLACK,
        true,
        md3_design::color::ContrastLevel::High,
    );
    let mut root: Box<dyn Widget> = Box::new(Md3Material::new(
        MaterialStyle::default(),
        Md3Text::new("Contrast"),
    ));
    let f = frame(&mut root, &theme, 640.0);
    assert!(
        matches!(f.scene[0],PaintCommand::Material {style,..} if style.reduced_transparency && style.refraction==0.0)
    );
}

#[test]
fn calendar_virtual_cells_use_affine_bounds_instead_of_relayout_in_world_aabb() {
    use iron_engine_ui::core::accessibility::AccessibilityTree;
    let matrix = Signal::new(Affine2::IDENTITY);
    let read = matrix;
    let picker = Md3DatePicker::new(2026, 10);
    let pid = picker.id();
    let mut root: Box<dyn Widget> = Box::new(
        StateObserver::new(Md3Transform::new(Affine2::IDENTITY, picker), |_| {})
            .with_layout_input(move || read.get(), |view, matrix| view.transform = matrix),
    );
    let theme = ThemeManager::default();
    let before = frame(&mut root, &theme, 640.0);
    let original =
        AccessibilityTree::build_from_tree_with_hits(root.as_ref(), &before.boxes, &before.hits);
    let m = Affine2::rotation(0.12)
        .then(Affine2::scale(0.9, 0.8))
        .then(Affine2::translation(50.0, 20.0));
    matrix.set(m);
    let after = frame(&mut root, &theme, 640.0);
    let transformed =
        AccessibilityTree::build_from_tree_with_hits(root.as_ref(), &after.boxes, &after.hits);
    // The seven weekday headers are exposed too.
    assert_eq!(transformed.virtual_owners.len(), 52);
    for (id, owner) in &transformed.virtual_owners {
        assert_eq!(*owner, pid);
        let expected = m.bounds(original.nodes[id].bounds);
        let actual = transformed.nodes[id].bounds;
        for (a, b) in actual.to_array().iter().zip(expected.to_array()) {
            assert!((a - b).abs() < 0.01, "{actual:?} != {expected:?}");
        }
    }
}

#[test]
fn transformed_focus_uses_polygon_occlusion_and_clips_its_common_ring() {
    use iron_engine_ui::core::interaction::{HitGeometry, WidgetHitBox};
    let id = WidgetId::next();
    let rect = LayoutRect::new(0.0, 0.0, 100.0, 100.0);
    let hit = WidgetHitBox {
        id,
        rect,
        clip: rect,
        z_layer: 0,
        is_focusable: true,
        geometry: Some(HitGeometry {
            matrix: Default::default(),
            clips: vec![],
        }),
    };
    let mut cover = WidgetHitBox {
        id: WidgetId::next(),
        rect,
        clip: rect,
        z_layer: 1,
        is_focusable: false,
        geometry: Some(HitGeometry {
            matrix: Affine2::scale(0.8, 0.8)
                .then(Affine2::rotation(std::f32::consts::FRAC_PI_4))
                .around(50.0, 50.0)
                .into(),
            clips: vec![],
        }),
    };
    let hits = vec![hit.clone(), cover.clone()];
    assert_eq!(InteractionManager::focus_order(&hits), vec![id]);
    let mut manager = InteractionManager::new();
    manager.focused_widget = Some(id);
    let mut scene = vec![];
    manager.paint_transformed_focus_indicator(
        &FlexContainer::col(),
        &hits,
        &ThemeManager::default(),
        &mut scene,
    );
    assert!(!scene.is_empty());
    let exposed = |x, y| {
        scene.iter().any(|p|matches!(p,PaintCommand::ScopedPaint {clips,..} if clips.iter().all(|c|c.contains(x,y))))
    };
    assert!(exposed(2.0, 2.0));
    assert!(!exposed(2.0, 50.0));
    if let Some(g) = &mut cover.geometry {
        g.matrix = Affine2::scale(1.5, 1.5)
            .then(Affine2::rotation(std::f32::consts::FRAC_PI_4))
            .around(50.0, 50.0)
            .into();
    }
    assert!(InteractionManager::focus_order(&[hit, cover]).is_empty());
}

#[test]
fn native_fast_path_detects_new_dynamic_effects_and_pivot_follows_resize() {
    let active = Signal::new(false);
    let read = active;
    let mut root: Box<dyn Widget> = Box::new(DynamicView::new(
        move || read.get(),
        |enabled| {
            if *enabled {
                vec![Box::new(Md3Material::new(
                    MaterialStyle::default(),
                    Md3Text::new("Material"),
                )) as Box<dyn Widget>]
            } else {
                vec![Box::new(Md3Text::new("Plain")) as Box<dyn Widget>]
            }
        },
    ));
    assert!(frame(&mut root, &ThemeManager::default(), 640.0)
        .scene
        .is_empty());
    active.set(true);
    assert!(frame(&mut root, &ThemeManager::default(), 640.0)
        .scene
        .iter()
        .any(|c| matches!(c, PaintCommand::Material { .. })));
    active.set(false);
    assert!(frame(&mut root, &ThemeManager::default(), 640.0)
        .scene
        .is_empty());
    let view =
        Md3Transform::new(Affine2::rotation(1.0), Md3Text::new("Pivot")).with_pivot([0.5, 0.5]);
    for width in [80.0, 320.0] {
        let rect = LayoutRect::new(20.0, 30.0, width, 100.0);
        let p = [rect.x + width * 0.5, rect.y + 50.0];
        let mapped = view.paint_transform(rect).point(p[0], p[1]);
        assert!((mapped[0] - p[0]).abs() < 0.001 && (mapped[1] - p[1]).abs() < 0.001);
    }
}
