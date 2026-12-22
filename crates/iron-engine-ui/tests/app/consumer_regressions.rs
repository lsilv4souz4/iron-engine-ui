//! Consumer-side regressions: no gallery modules or compensating widget geometry.
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::{
    core::{
        coords::LogicalPoint,
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
};
use std::{cell::Cell, rc::Rc};

fn target(id: WidgetId) -> (Vec<WidgetHitBox>, LayoutBoxes) {
    let r = LayoutRect::new(0.0, 0.0, 320.0, 56.0);
    (
        vec![WidgetHitBox {
            geometry: None,
            id,
            rect: r,
            clip: r,
            z_layer: 0,
            is_focusable: true,
        }],
        LayoutBoxes::from_iter([(id, r)]),
    )
}

#[test]
fn select_click_returns_redraw_response_without_extra_motion() {
    let mut root: Box<dyn Widget> = Box::new(Md3Select::new("Edição", ["2024", "2021"]));
    let (hits, boxes) = target(root.id());
    let mut manager = InteractionManager::new();
    manager.on_pointer_down(LogicalPoint::new(20.0, 20.0), 0, &hits, &mut root, &boxes);
    let response =
        manager.on_pointer_up(LogicalPoint::new(20.0, 20.0), 0, &hits, &mut root, &boxes);
    let mut text = Vec::new();
    // The open list is on the overlay layer.
    root.render_overlay_text(
        hits[0].rect,
        LayoutRect::new(0.0, 0.0, 800.0, 600.0),
        &ThemeManager::default(),
        &mut text,
    );
    assert!(
        text.iter().any(|t| t.text == "2021"),
        "real select must open"
    );
    assert_ne!(
        response,
        EventResponse::Ignored,
        "host in Wait must receive redraw on the releasing event"
    );
}

#[derive(Debug)]
struct EventProbe {
    id: WidgetId,
    kind: DomEventKind,
    count: Rc<Cell<u32>>,
}
impl Widget for EventProbe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        e.create_flex_node(&FlexDivStyle::default(), c)
            .unwrap_or_else(|_| e.fallback_leaf_node())
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<iron_engine_ui::render::instance::GpuPrimitiveInstance>,
    ) {
    }
    fn handle_event(&mut self, ev: &DomEvent, _: LayoutRect) -> EventResponse {
        if ev.kind == self.kind {
            self.count.set(self.count.get() + 1);
            EventResponse::Handled
        } else {
            EventResponse::Ignored
        }
    }
}

#[test]
fn focus_and_background_blur_are_not_lost() {
    for kind in [DomEventKind::Focus, DomEventKind::Blur] {
        let count = Rc::new(Cell::new(0));
        let mut root: Box<dyn Widget> = Box::new(EventProbe {
            id: WidgetId::next(),
            kind: kind.clone(),
            count: count.clone(),
        });
        let (hits, boxes) = target(root.id());
        let mut manager = InteractionManager::new();
        let first =
            manager.on_pointer_down(LogicalPoint::new(20.0, 20.0), 0, &hits, &mut root, &boxes);
        let response = if kind == DomEventKind::Blur {
            manager.on_pointer_down(LogicalPoint::new(400.0, 100.0), 0, &hits, &mut root, &boxes)
        } else {
            first
        };
        assert_eq!(count.get(), 1);
        assert_ne!(
            response,
            EventResponse::Ignored,
            "{kind:?} must request redraw"
        );
    }
}

#[test]
fn double_click_response_survives_ignored_pointer_up() {
    let count = Rc::new(Cell::new(0));
    let mut root: Box<dyn Widget> = Box::new(EventProbe {
        id: WidgetId::next(),
        kind: DomEventKind::DoubleClick,
        count: count.clone(),
    });
    let (hits, boxes) = target(root.id());
    let mut manager = InteractionManager::new();
    let p = LogicalPoint::new(20.0, 20.0);
    let mut response = EventResponse::Ignored;
    for _ in 0..2 {
        manager.on_pointer_down(p, 0, &hits, &mut root, &boxes);
        response = manager.on_pointer_up(p, 0, &hits, &mut root, &boxes);
    }
    assert_eq!(count.get(), 1);
    assert_eq!(response, EventResponse::Handled);
}

#[test]
fn empty_clip_is_not_a_hit_target_even_on_its_origin() {
    let (mut hits, _) = target(WidgetId::next());
    hits[0].clip = LayoutRect::new(20.0, 20.0, 0.0, 0.0);
    assert!(InteractionManager::hit_test(&hits, LogicalPoint::new(20.0, 20.0)).is_none());
}

#[test]
fn fields_and_editors_keep_useful_height_in_scroll_content() {
    for (w, h) in [(800.0, 600.0), (1280.0, 800.0), (1920.0, 1080.0)] {
        let mut column = FlexContainer::col();
        column.style = FlexDivStyle::col()
            .with_gap(16.0)
            .with_height(CssValue::Percent(100.0));
        let first = Md3TextField::new("Nome completo");
        let first_id = first.id();
        let mut error = Md3TextField::new("E-mail");
        error.set_error(Some("Informe um endereço válido para continuar".into()));
        let error_id = error.id();
        let editor = Md3CodeEditor::from_text("fn main() {}\n");
        let editor_id = editor.id();
        column.add_child(first);
        column.add_child(error);
        column.add_child(editor);
        column.add_child(Md3CodeEditor::new());
        let mut root: Box<dyn Widget> = Box::new(Md3ScrollView::new(column));
        let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            LayoutBoxes::default(),
        );
        render_widget_tree(
            &mut root,
            &mut LayoutEngine::new(),
            &CssContext::new(w, h),
            &ThemeManager::default(),
            w,
            h,
            &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
        );
        assert!(
            boxes[&first_id].height >= 56.0,
            "{w}x{h}: {:?}",
            boxes[&first_id]
        );
        assert!(
            boxes[&error_id].height >= 76.0,
            "error support must have its own space"
        );
        assert!(
            boxes[&editor_id].height >= 120.0,
            "default editor must have a useful intrinsic height"
        );
        assert!(boxes[&editor_id].y >= boxes[&error_id].y + boxes[&error_id].height);
        root.update_layout_boxes(&boxes);
        if h == 600.0 {
            let end = DomEvent::new(DomEventKind::KeyDown {
                key_code: 35,
                shift: false,
                ctrl: false,
                alt: false,
            });
            assert_eq!(
                root.handle_event(&end, boxes[&root.id()]),
                EventResponse::Consumed,
                "content taller than viewport must remain scrollable"
            );
        }
    }
}

#[test]
fn cancel_reaches_pressed_widget_without_capture_and_suppresses_click() {
    let count = Rc::new(Cell::new(0));
    let mut root: Box<dyn Widget> = Box::new(EventProbe {
        id: WidgetId::next(),
        kind: DomEventKind::PointerCancel,
        count: count.clone(),
    });
    let (hits, boxes) = target(root.id());
    let mut manager = InteractionManager::new();
    let p = LogicalPoint::new(20.0, 20.0);
    manager.on_pointer_down(p, 0, &hits, &mut root, &boxes);
    assert!(manager.pointer_capture.is_none());
    assert_eq!(
        manager.cancel_interaction(&mut root, &boxes),
        EventResponse::Handled
    );
    assert_eq!(count.get(), 1);
    assert_eq!(
        manager.on_pointer_up(p, 0, &hits, &mut root, &boxes),
        EventResponse::Ignored
    );
}

#[test]
fn drag_does_not_dispatch_click() {
    let count = Rc::new(Cell::new(0));
    let mut root: Box<dyn Widget> = Box::new(EventProbe {
        id: WidgetId::next(),
        kind: DomEventKind::Click,
        count: count.clone(),
    });
    let (hits, boxes) = target(root.id());
    let mut manager = InteractionManager::new();
    manager.on_pointer_down(LogicalPoint::new(20.0, 20.0), 0, &hits, &mut root, &boxes);
    manager.on_cursor_moved(LogicalPoint::new(80.0, 20.0), &hits, &mut root, &boxes);
    manager.on_pointer_up(LogicalPoint::new(80.0, 20.0), 0, &hits, &mut root, &boxes);
    assert_eq!(count.get(), 0);
}

#[test]
fn narrow_field_reserves_multiline_error_and_uses_shaped_cursor() -> Result<(), String> {
    use iron_engine_ui::text::layout::TextLayout;
    let mut field = Md3TextField::new("Ação").with_value("WWWiiié");
    field.set_focused(true);
    field.set_cursor_pos(7);
    field.set_error(Some(
        "Mensagem longa com acentos: endereço inválido; corrija para continuar.".into(),
    ));
    let id = field.id();
    let mut column = FlexContainer::col();
    column.style.width = CssValue::Dp(160.0);
    column.add_child(field);
    let next = Md3TextField::new("Próximo");
    let next_id = next.id();
    column.add_child(next);
    let mut root: Box<dyn Widget> = Box::new(column);
    let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        LayoutBoxes::default(),
    );
    render_widget_tree(
        &mut root,
        &mut LayoutEngine::new(),
        &CssContext::new(160.0, 900.0),
        &ThemeManager::default(),
        160.0,
        900.0,
        &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
    );
    let r = boxes[&id];
    assert_eq!(r.width, 160.0);
    assert!(r.height > 84.0);
    assert!(boxes[&next_id].y >= r.y + r.height);
    // Error text is body-small (12), like the labels: skip those.
    let errors: Vec<_> = t
        .iter()
        .filter(|t| t.size_pt == 12 && t.text != "Ação" && t.text != "Próximo")
        .collect();
    assert!(errors.len() > 1);
    for line in errors {
        assert!(
            line.baseline_y + 4.0 <= r.y + r.height,
            "rect={r:?} baseline={} text={}",
            line.baseline_y,
            line.text
        );
        assert!(TextLayout::shape(&line.text, 12).width <= 128.0);
    }
    let body = &p[0];
    assert_eq!(body.bounds[3], 56.0);
    assert!((body.notch_data[1] - (12.0 + TextLayout::shape("Ação", 12).width + 8.0)).abs() < 0.01);
    let value = t
        .iter()
        .find(|t| t.text == "WWWiiié")
        .ok_or("value command")?;
    let cursor = &p[1];
    assert!((cursor.bounds[0] - (value.x + TextLayout::shape(&value.text, 16).width)).abs() < 0.01);
    Ok(())
}
