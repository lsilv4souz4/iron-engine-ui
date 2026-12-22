//! Multiline text area (`Md3TextArea`): word wrap, automatic
//! height between the minimum and maximum number of lines, internal scrolling without
//! page relayout, keyboard (Enter, Ctrl+Enter, Tab), undo, IME and
//! multiline accessibility.

use crate::support;
use crate::support::widgets::focus;
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::widget::{FlexContainer, RenderOutput};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::{LayoutEngine, LayoutStats};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3TextArea, Md3TextField, TextFieldVariant};

fn press(w: &mut dyn Widget, r: LayoutRect, chord: &str) -> Result<EventResponse, String> {
    Ok(w.handle_event(&KeyDsl::press(chord)?, r))
}

fn wheel(w: &mut dyn Widget, r: LayoutRect, delta_y: f32) -> EventResponse {
    let mut event = DomEvent::new(DomEventKind::Wheel {
        delta_x: 0.0,
        delta_y,
    });
    event.client_x = r.x + r.width * 0.5;
    event.client_y = r.y + r.height * 0.5;
    w.handle_event(&event, r)
}

/// Lays out, paints once (the wrap width is known from then on) and lays out
/// again, as two host frames do.
fn frame_layout(w: &mut dyn Widget, width: f32, metrics: UiMetrics) -> Result<LayoutRect, String> {
    let r = layout(w, width, metrics)?;
    let _ = paint(w, r);
    layout(w, width, metrics)
}

fn lines(n: usize) -> String {
    (1..=n)
        .map(|i| format!("Linha {i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn height_grows_with_lines_and_stops_at_the_maximum() -> Result<(), String> {
    let metrics = UiMetrics::default();
    let mut area = Md3TextArea::new("Notas").with_rows(2, Some(4));
    let r = frame_layout(&mut area, 320.0, metrics)?;
    // Outlined: 8 dp label slot + 16 + 2 × 24 + 16.
    assert_eq!(r.height, 8.0 + 16.0 + 48.0 + 16.0);
    focus(&mut area, r);
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("um"));
    let mut heights = Vec::new();
    for word in ["dois", "três", "quatro", "cinco", "seis"] {
        press(&mut area, r, "Enter")?;
        KeyDsl::send(&mut area, r, &KeyDsl::type_text(word));
        let r = frame_layout(&mut area, 320.0, metrics)?;
        heights.push(r.height);
    }
    assert_eq!(area.lines().len(), 6);
    let row = 24.0;
    assert_eq!(
        heights,
        vec![
            88.0,
            88.0 + row,
            88.0 + 2.0 * row,
            88.0 + 2.0 * row,
            88.0 + 2.0 * row
        ],
        "grows to 4 rows and stops"
    );
    // Beyond the maximum the text scrolls inside the area.
    let r = frame_layout(&mut area, 320.0, metrics)?;
    let _ = paint(&area, r);
    assert!(area.can_scroll());
    assert!(area.scroll_offset() > 0.0, "the caret row is revealed");

    // Soft wrap: one long logical line takes several visual lines.
    let mut wrapped = Md3TextArea::filled("Bio").with_rows(1, Some(5)).with_value(
        "Uma frase longa o bastante para quebrar por palavra em várias linhas visuais \
         dentro de uma área estreita",
    );
    let r = frame_layout(&mut wrapped, 200.0, metrics)?;
    assert_eq!(wrapped.lines().len(), 1);
    let visual = wrapped.visual_line_count();
    assert!(visual >= 3, "wrapped into {visual} rows");
    // Filled: 8 + 16 label line + rows × 24 + 8.
    assert_eq!(r.height, 32.0 + visual.min(5) as f32 * 24.0);

    // Without auto-resize the height stays at the minimum rows.
    let mut fixed = Md3TextArea::new("Fixa")
        .with_rows(3, Some(6))
        .with_auto_resize(false)
        .with_value(&lines(10));
    let r = frame_layout(&mut fixed, 320.0, metrics)?;
    assert_eq!(r.height, 8.0 + 32.0 + 72.0);
    Ok(())
}

/// One host window: a persistent engine plus the paint buffers.
struct Rig {
    engine: LayoutEngine,
    theme: ThemeManager,
    instances: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay_instances: Vec<GpuPrimitiveInstance>,
    overlay_text: Vec<TextDrawCommand>,
    hits: Vec<iron_engine_ui::core::interaction::WidgetHitBox>,
    boxes: LayoutBoxes,
}

impl Rig {
    fn new() -> Self {
        Self {
            engine: LayoutEngine::new(),
            theme: ThemeManager::default(),
            instances: Vec::new(),
            text: Vec::new(),
            overlay_instances: Vec::new(),
            overlay_text: Vec::new(),
            hits: Vec::new(),
            boxes: LayoutBoxes::default(),
        }
    }
    fn pass(&mut self, root: &mut Box<dyn Widget>) -> LayoutStats {
        let before = self.engine.stats();
        let mut output = RenderOutput::new(
            &mut self.instances,
            &mut self.text,
            &mut self.overlay_instances,
            &mut self.overlay_text,
            &mut self.hits,
            &mut self.boxes,
        );
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(480.0, 800.0),
            &self.theme,
            480.0,
            800.0,
            &mut output,
        );
        root.update_layout_boxes(&self.boxes);
        self.engine.stats().since(before)
    }
    fn settle(&mut self, root: &mut Box<dyn Widget>) {
        for _ in 0..6 {
            root.tick(FRAME);
            self.pass(root);
        }
    }
}

#[test]
fn a_hundred_lines_scroll_without_page_relayout() -> Result<(), String> {
    let mut form = FlexContainer::col();
    form.add_child(Md3TextField::new("Título"));
    form.add_child(Md3TextArea::new("Corpo").with_rows(3, Some(6)));
    form.add_child(Md3TextField::new("Rodapé"));
    let mut root: Box<dyn Widget> = Box::new(form);
    let mut rig = Rig::new();
    rig.settle(&mut root);
    let id = root.children()[1].id();

    let area_rect = |rig: &Rig| rig.boxes.get(&id).copied().ok_or("area box");
    let r = area_rect(&rig)?;
    {
        let area = root.children_mut()[1]
            .downcast_mut::<Md3TextArea>()
            .ok_or("area")?;
        focus(area, r);
        assert!(area.paste_text(&lines(100)));
        assert_eq!(area.lines().len(), 100);
    }
    rig.settle(&mut root);
    let r = area_rect(&rig)?;
    // Six rows at most: 8 + 16 + 6 × 24 + 16.
    assert_eq!(r.height, 8.0 + 32.0 + 144.0);
    let footer = rig
        .boxes
        .get(&root.children()[2].id())
        .copied()
        .ok_or("footer")?;

    let idle = rig.pass(&mut root);
    assert_eq!(idle.solves, 0, "{idle:?}");

    // Scroll to the top with the wheel, then page down by keyboard.
    let area = root.children_mut()[1]
        .downcast_mut::<Md3TextArea>()
        .ok_or("area")?;
    let bottom = area.scroll_offset();
    assert!(bottom > 0.0, "pasting revealed the caret at the end");
    for _ in 0..200 {
        if wheel(area, r, 120.0) == EventResponse::Ignored {
            break;
        }
    }
    assert_eq!(area.scroll_offset(), 0.0);
    // At the top edge the wheel bubbles to the page (scroll chaining).
    assert_eq!(wheel(area, r, 120.0), EventResponse::Ignored);
    assert_eq!(wheel(area, r, -120.0), EventResponse::Consumed);
    let work = rig.pass(&mut root);
    assert_eq!(work.solves, 0, "wheel scrolling: {work:?}");
    assert_eq!(work.nodes_changed, 0, "{work:?}");

    let area = root.children_mut()[1]
        .downcast_mut::<Md3TextArea>()
        .ok_or("area")?;
    press(area, r, "Ctrl+Home")?;
    press(area, r, "PageDown")?;
    let after_page = area.scroll_offset();
    press(area, r, "Ctrl+End")?;
    assert!(area.scroll_offset() > after_page);
    // Typing at the maximum keeps the height: no relayout either.
    press(area, r, "Enter")?;
    KeyDsl::send(area, r, &KeyDsl::type_text("mais uma"));
    let work = rig.pass(&mut root);
    assert_eq!(work.solves, 0, "typing at the maximum: {work:?}");
    assert_eq!(rig.boxes.get(&root.children()[2].id()), Some(&footer));
    Ok(())
}

#[test]
fn keyboard_enter_ctrl_enter_tab_undo_and_ime() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::<String>::new()));
    let submits = Rc::new(RefCell::new(Vec::<String>::new()));
    let (blurs, blur_count) = counter();
    let (c, s) = (changes.clone(), submits.clone());
    let mut area = Md3TextArea::filled("Mensagem")
        .with_on_change(move |t| c.borrow_mut().push(t.to_owned()))
        .with_on_submit(move |t| s.borrow_mut().push(t.to_owned()))
        .with_on_blur(move || blur_count.set(blur_count.get() + 1));
    let r = frame_layout(&mut area, 320.0, UiMetrics::default())?;
    focus(&mut area, r);
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("oi"));
    assert_eq!(press(&mut area, r, "Enter")?, EventResponse::Consumed);
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("tudo"));
    assert_eq!(area.text(), "oi\ntudo");
    assert_eq!(changes.borrow().len(), 7, "one change per key");
    assert!(submits.borrow().is_empty(), "Enter is a line break");

    assert_eq!(press(&mut area, r, "Ctrl+Enter")?, EventResponse::Consumed);
    assert_eq!(*submits.borrow(), vec!["oi\ntudo".to_owned()]);
    assert_eq!(area.text(), "oi\ntudo", "Ctrl+Enter inserts nothing");

    // Tab leaves the area (APG): not consumed, nothing inserted.
    assert_eq!(press(&mut area, r, "Tab")?, EventResponse::Ignored);
    assert_eq!(press(&mut area, r, "Shift+Tab")?, EventResponse::Ignored);
    assert_eq!(area.text(), "oi\ntudo");

    // Undo coalesces typing; redo brings it back.
    press(&mut area, r, "Ctrl+Z")?;
    assert_ne!(area.text(), "oi\ntudo");
    while area.can_undo() {
        press(&mut area, r, "Ctrl+Z")?;
    }
    assert_eq!(area.text(), "");
    assert_eq!(press(&mut area, r, "Ctrl+Z")?, EventResponse::Ignored);
    while area.can_redo() {
        press(&mut area, r, "Ctrl+Y")?;
    }
    assert_eq!(area.text(), "oi\ntudo");

    // Up/Down move by visual line; Home/End stay on the line.
    press(&mut area, r, "Up")?;
    press(&mut area, r, "End")?;
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("!"));
    assert_eq!(area.text(), "oi!\ntudo");

    // IME: pre-edit shows, the commit inserts once.
    let before = changes.borrow().len();
    KeyDsl::send(&mut area, r, &KeyDsl::ime(&["ka", "か"], "か"));
    assert_eq!(area.text(), "oi!か\ntudo");
    assert_eq!(changes.borrow().len(), before + 1);
    KeyDsl::send(
        &mut area,
        r,
        &[DomEvent::new(DomEventKind::ImePreedit("x".into(), None))],
    );
    let (_, text) = paint(&area, r);
    assert!(
        text.iter().any(|t| t.text.as_str() == "x"),
        "pre-edit drawn"
    );
    assert_eq!(press(&mut area, r, "Escape")?, EventResponse::Consumed);
    assert!(area.edit_state().preedit().is_none());

    // Selection by drag across lines.
    let v = area.viewport_rect(r);
    area.handle_event(&DomEvent::pointer_down(v.x + 1.0, v.y + 4.0, 0), r);
    area.handle_event(
        &DomEvent::new(DomEventKind::PointerMove {
            x: v.x + 200.0,
            y: v.y + 30.0,
        }),
        r,
    );
    area.handle_event(&DomEvent::pointer_up(v.x + 200.0, v.y + 30.0, 0), r);
    assert_eq!(area.selected_range(), 0..area.text().chars().count());
    assert_eq!(
        area.handle_event(&DomEvent::click(v.x + 200.0, v.y + 30.0), r),
        EventResponse::Consumed
    );
    assert!(
        !area.selected_range().is_empty(),
        "the drag selection stays"
    );

    area.handle_event(&DomEvent::new(DomEventKind::Blur), r);
    assert_eq!(blurs.get(), 1);
    Ok(())
}

#[test]
fn max_length_counter_and_support() -> Result<(), String> {
    let mut area = Md3TextArea::new("Resumo")
        .with_max_length(5)
        .with_supporting_text("Curto");
    let r = frame_layout(&mut area, 320.0, UiMetrics::default())?;
    focus(&mut area, r);
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("ab"));
    press(&mut area, r, "Enter")?;
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("cdef"));
    assert_eq!(area.text(), "ab\ncd");
    assert_eq!(area.counter_text().as_deref(), Some("5/5"));
    let (_, text) = paint(&area, r);
    assert!(text.iter().any(|t| t.text.as_str() == "5/5"));
    assert!(text.iter().any(|t| t.text.as_str() == "Curto"));
    Ok(())
}

#[test]
fn accessibility_multiline_with_a_run_per_visual_line() -> Result<(), String> {
    let mut area = Md3TextArea::new("Description")
        .with_rows(2, Some(8))
        .with_supporting_text("Detalhes do pedido")
        .with_value(
            "Primeira linha curta\nSegunda linha bem mais longa que quebra por palavra \
             dentro da largura",
        );
    let r = frame_layout(&mut area, 240.0, UiMetrics::default())?;
    let q = A11yQuery::of_widget(&area, r);
    let node = q.by_role(AccessibilityRole::TextField)[0];
    assert_eq!(node.label.as_deref(), Some("Description"));
    assert!(node.multiline);
    assert_eq!(node.description.as_deref(), Some("Detalhes do pedido"));
    let text = node.text.as_ref().ok_or("text")?;
    let visual = area.visual_line_count();
    assert!(visual > 2, "the second line wraps: {visual}");
    assert_eq!(text.line_runs.len(), visual);
    let mut ids = text.line_runs.clone();
    ids.dedup();
    assert_eq!(ids.len(), visual, "distinct runs");
    // Geometry: one row per visual line, top to bottom, offsets in order.
    let starts: Vec<usize> = text.geometry.iter().map(|g| g.start).collect();
    assert!(starts.windows(2).all(|p| p[0] < p[1]), "{starts:?}");
    let rebuilt: String = text.geometry.iter().map(|g| g.value.as_str()).collect();
    assert_eq!(rebuilt, area.text().replace('\n', ""));
    q.assert_tree_valid()?;

    let mut error = area.clone();
    error.set_error(Some("Required".into()));
    let q = A11yQuery::of_widget(&error, r);
    let node = q.by_role(AccessibilityRole::TextField)[0];
    assert!(node.is_invalid);
    assert_eq!(node.description.as_deref(), Some("Required"));
    Ok(())
}

fn states() -> Vec<(&'static str, Md3TextArea)> {
    let mut error = Md3TextArea::new("Erro").with_value("x");
    error.set_error(Some("Invalid field".into()));
    vec![
        (
            "empty",
            Md3TextArea::new("Notas").with_placeholder("Escreva"),
        ),
        (
            "preenchido",
            Md3TextArea::new("Notas").with_value("Ana\nMaria\nSouza"),
        ),
        ("erro", error),
        (
            "desabilitado",
            Md3TextArea::new("Off").with_value("x").with_disabled(true),
        ),
        (
            "transbordando",
            Md3TextArea::new("Longo")
                .with_rows(2, Some(3))
                .with_max_length(500)
                .with_supporting_text("Apoio")
                .with_value(&lines(30)),
        ),
    ]
}

#[test]
fn matrix_states_variants_density_and_text_scale() -> Result<(), String> {
    for case in matrix() {
        for variant in [TextFieldVariant::Outlined, TextFieldVariant::Filled] {
            for (name, area) in states() {
                for focused in [false, true] {
                    let mut a = area.clone().with_variant(variant);
                    let r = frame_layout(&mut a, 320.0, case.metrics)?;
                    if focused {
                        focus(&mut a, r);
                    }
                    let what = format!("{name} {variant:?} focado={focused} {case:?}");
                    let body = a.body_rect(r);
                    assert!(body.y + body.height <= r.y + r.height + 0.01, "{what}");
                    let v = a.viewport_rect(r);
                    let line = case.metrics.text_height(24.0);
                    assert!(v.height + 0.01 >= line * a.shown_rows() as f32, "{what}");
                    assert!(v.y + v.height <= body.y + body.height + 0.01, "{what}");
                    let (_, text) = paint(&a, r);
                    for t in text.iter().filter(|t| t.icon_path.is_none()) {
                        assert!(
                            t.baseline_y <= r.y + r.height + 0.01 && t.baseline_y > r.y,
                            "{what}: '{}' outside",
                            t.text.as_str()
                        );
                    }
                    A11yQuery::of_widget(&a, r)
                        .assert_tree_valid()
                        .map_err(|e| format!("{what}: {e}"))?;
                    assert_idle(&mut a, r).map_err(|e| format!("{what}: {e}"))?;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn focused_area_settles_to_zero_frames() -> Result<(), String> {
    for mut a in [Md3TextArea::new("A"), Md3TextArea::filled("B")] {
        let r = frame_layout(&mut a, 320.0, UiMetrics::default())?;
        focus(&mut a, r);
        KeyDsl::send(&mut a, r, &KeyDsl::type_text("abc"));
        press(&mut a, r, "Enter")?;
        assert_idle(&mut a, r)?;
        assert!(a.tick_idle(), "no timer without a host, springs at rest");
    }
    Ok(())
}

/// The resting label of the outlined area is painted in the label color, not
/// the border's: it stays visible when the theme hides the border.
#[test]
fn outlined_label_is_readable_with_a_transparent_border() -> Result<(), String> {
    use iron_engine_ui::design::color::contrast_ratio;
    use md3_design::app_style::{SlotPatch, StyleSlot, SurfacePatch};
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::TextField,
        SlotPatch::default().with_surface(SurfacePatch::default().with_border_width(0.0)),
    );
    let mut area = Md3TextArea::new("Notas").with_rows(2, Some(4));
    let r = frame_layout(&mut area, 320.0, UiMetrics::default())?;
    let (_, text) = paint_with(&area, r, &theme);
    let label = text
        .iter()
        .find(|t| &*t.text == "Notas")
        .ok_or("label not painted")?;
    let s = theme.scheme();
    assert_eq!(label.color, s.on_surface_variant.to_linear_f32_rgba());
    let ratio = contrast_ratio(s.on_surface_variant, s.surface).ok_or("contrast")?;
    assert!(ratio >= 4.5, "label contrast {ratio}");
    Ok(())
}
