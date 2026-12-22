//! Tests for picker bindings.
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::widget::RenderOutput,
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
    text::layout::TextLayout,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

#[test]
fn pagination_handles_empty_filter_changes_and_extreme_counts() {
    let mut pages = Pagination::new(24, md3_icons::MATERIAL_SYMBOLS.len());
    pages.set_page(usize::MAX);
    let total = md3_icons::MATERIAL_SYMBOLS.len();
    assert_eq!(pages.visible_range(), (total - 5)..total);
    assert!(!pages.next_page());
    pages.set_total(2);
    assert_eq!(pages.visible_range(), 0..2);
    pages.set_total(0);
    assert_eq!(pages.page_count(), 1);
    assert_eq!(pages.visible_range(), 0..0);
    assert!(!pages.next_page());
    assert!(!pages.previous_page());
    let mut pages = Pagination::new(0, usize::MAX);
    assert_eq!(pages.page_size(), 1);
    pages.set_page(usize::MAX);
    assert_eq!(pages.visible_range(), usize::MAX - 1..usize::MAX);
}

#[test]
fn long_tile_caption_ellipsizes_inside_its_allocated_content() {
    let caption = Md3Text::new("keyboard double arrow extraordinarily long name")
        .with_font_size(11, 16.0)
        .with_overflow(TextOverflow::Ellipsis);
    let id = caption.id();
    let mut root: Box<dyn Widget> =
        Box::new(Md3SelectableTile::new("Long icon").with_child(caption));
    let (mut p, mut text, mut o, mut ot, mut hits, mut boxes) = (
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
        &CssContext::new(400.0, 400.0),
        &ThemeManager::default(),
        400.0,
        400.0,
        &mut RenderOutput::new(&mut p, &mut text, &mut o, &mut ot, &mut hits, &mut boxes),
    );
    assert!(
        boxes[&id].width <= 116.0,
        "caption escaped its content box: {:?}",
        boxes[&id]
    );
    assert!(text[0].text.ends_with('…'));
}

#[test]
fn picker_measures_allocated_width_without_a_second_frame() {
    let theme = ThemeManager::default();
    let mut rows = Vec::new();
    for width in [160.0, 320.0, 480.0, 640.0] {
        let picker = Md3ColorPicker::default();
        let id = picker.id();
        let mut parent = FlexContainer::col().with_child(picker);
        parent.style.width = CssValue::Dp(width);
        let mut root: Box<dyn Widget> = Box::new(parent);
        let (mut p, mut text, mut o, mut ot, mut hits, mut boxes) = (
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
            &CssContext::new(1280.0, 1600.0),
            &theme,
            1280.0,
            1600.0,
            &mut RenderOutput::new(&mut p, &mut text, &mut o, &mut ot, &mut hits, &mut boxes),
        );
        let rect = boxes[&id];
        assert_eq!(rect.width, width);
        let swatches = &p[1..];
        assert_eq!(swatches.len(), 9);
        for swatch in swatches {
            assert!(swatch.bounds[0] >= rect.x);
            assert!(swatch.bounds[0] + swatch.bounds[2] <= rect.x + rect.width + 0.01);
            assert!(swatch.bounds[1] + 60.0 <= rect.y + rect.height);
        }
        let labels: Vec<_> = text
            .iter()
            .filter(|t| t.text.starts_with('#') && !t.text.contains('·'))
            .collect();
        assert_eq!(labels.len(), 9);
        for label in labels {
            assert!(
                label.x + TextLayout::shape(&label.text, label.size_pt).width
                    <= label.clip_bounds[0] + label.clip_bounds[2] + 0.01
            );
            assert!(label.baseline_y + 4.0 <= label.clip_bounds[1] + label.clip_bounds[3] + 0.01);
        }
        rows.push(
            swatches
                .iter()
                .filter(|s| s.bounds[1] == swatches[0].bounds[1])
                .count(),
        );
    }
    assert!(rows.windows(2).all(|p| p[0] <= p[1]));
    assert!(rows[0] < rows[3]);
}

#[test]
fn palette_is_reused_and_painted_cells_match_pointer_and_keyboard_selection() -> Result<(), String>
{
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let mut picker =
        Md3ColorPicker::default().with_on_color_changed(move |_| count.set(count.get() + 1));
    let palette = picker.palette();
    assert_eq!(picker.palette_generation_count(), 1);
    let rect = LayoutRect::new(40.0, 50.0, 320.0, 600.0);
    let theme = ThemeManager::default();
    let mut p = Vec::new();
    let mut t = Vec::new();
    for _ in 0..10 {
        picker.render(rect, rect, &theme, &mut p);
        picker.render_text(rect, rect, &theme, &mut t);
    }
    assert_eq!(picker.palette_generation_count(), 1);
    for i in 0..9 {
        let cell = picker.swatch_bounds(rect, i).ok_or("cell")?;
        picker.handle_event(
            &DomEvent::click(cell.x + cell.width * 0.5, cell.y + 18.0),
            rect,
        );
        assert_eq!(picker.current_hct.argb(), palette[i].1);
        assert_eq!(picker.selected_tone_index, i);
        assert!(
            Arc::ptr_eq(&palette, &picker.palette()),
            "changing a tone must not move the palette"
        );
    }
    assert_eq!(picker.palette_generation_count(), 1);
    assert_eq!(calls.get(), 9);
    picker.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    picker.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: 36,
            shift: false,
            ctrl: false,
            alt: false,
        }),
        rect,
    );
    assert_eq!(picker.selected_tone_index, 0);
    assert_eq!(
        picker.accessibility_node(rect).and_then(|n| n.value),
        Some(format!("{}; T10", palette[0].0))
    );
    picker.set_color(md3_design::color::Argb::from_rgb(255, 0, 0));
    assert!(!Arc::ptr_eq(&palette, &picker.palette()));
    assert_eq!(picker.palette_generation_count(), 2);
    Ok(())
}

#[test]
fn observer_updates_projection_for_programmatic_changes_and_keeps_workspace_access() {
    let label = Md3Text::new("Inicial");
    let mut observer = StateObserver::for_text(Md3TextField::new("Nome"), &label, |field| {
        field.value().to_owned()
    });
    let id = observer.id();
    observer.update(|field| field.set_value("Programa"));
    assert_eq!(label.text(), "Programa");
    assert_eq!(observer.id(), id);
    assert!(observer.tick(0.0));
    assert!(!observer.tick(0.0));
    let workspace = DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new());
    let mut observer = StateObserver::new(workspace, |_| {});
    // The observer no longer forwards docking methods; the host goes
    // through it with the child visitor.
    let id = observer.id();
    assert!(iron_engine_ui::docking::find_docking_host(&observer)
        .and_then(|host| host.workspace())
        .is_some());
    assert!(
        iron_engine_ui::docking::find_docking_host_mut(&mut observer)
            .and_then(|host| host.workspace_mut())
            .is_some()
    );
    assert!(iron_engine_ui::docking::find_workspace_mut(&mut observer, id).is_some());
}

#[derive(Debug)]
struct OverlayControl {
    id: WidgetId,
    overlay: WidgetId,
    value: usize,
}
impl Widget for OverlayControl {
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
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn render_overlay_text(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        _: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        out.push(TextDrawCommand::text(
            "Overlay",
            r.x,
            r.y + 16.0,
            14,
            [1.0; 4],
            c.to_array(),
        ));
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        Some(self.overlay)
    }
    fn z_layer(&self) -> u32 {
        12
    }
    fn collect_overlay_hit_boxes(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        hits: &mut Vec<iron_engine_ui::core::interaction::WidgetHitBox>,
        boxes: &mut LayoutBoxes,
    ) {
        hits.push(iron_engine_ui::core::interaction::WidgetHitBox {
            geometry: None,
            id: self.overlay,
            rect: r,
            clip: c,
            z_layer: 12,
            is_focusable: true,
        });
        boxes.insert(self.overlay, r);
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        _: &DomEvent,
        _: LayoutRect,
    ) -> EventResponse {
        if target == self.overlay {
            self.value += 1;
            EventResponse::Consumed
        } else {
            EventResponse::Ignored
        }
    }
}
#[test]
fn observer_preserves_custom_overlay_dispatch_capture_and_projection() {
    let control = OverlayControl {
        id: WidgetId::next(),
        overlay: WidgetId::next(),
        value: 0,
    };
    let overlay = control.overlay;
    let label = Md3Text::new("0");
    let mut observer =
        StateObserver::for_text(control, &label, |control| control.value.to_string());
    let rect = LayoutRect::new(10.0, 10.0, 200.0, 100.0);
    assert_eq!(observer.z_layer(), 12);
    assert_eq!(observer.active_capture_widget(), Some(overlay));
    let (mut hits, mut boxes, mut text) = (Vec::new(), LayoutBoxes::default(), Vec::new());
    observer.collect_overlay_hit_boxes(rect, rect, &mut hits, &mut boxes);
    observer.render_overlay_text(rect, rect, &ThemeManager::default(), &mut text);
    assert_eq!(hits[0].id, overlay);
    assert!(boxes.contains_key(&overlay));
    assert_eq!(text[0].text, "Overlay");
    assert_eq!(
        observer.dispatch_event_to_target(overlay, &DomEvent::click(20.0, 20.0), rect),
        EventResponse::Consumed
    );
    assert_eq!(label.text(), "1");
}

#[test]
fn keyed_tiles_keep_identity_and_the_press_carries_to_the_rebuilt_tile() -> Result<(), String> {
    use iron_engine_ui::core::interaction::InteractionManager;
    let key = Rc::new(Cell::new(0usize));
    let value = key.clone();
    let builds = Rc::new(Cell::new(0));
    let built = builds.clone();
    let selected = Rc::new(Cell::new(false));
    let read = selected.clone();
    let activate = selected.clone();
    let view = DynamicView::new(
        move || value.get(),
        move |page| {
            built.set(built.get() + 1);
            let read = read.clone();
            let activate = activate.clone();
            vec![Box::new(
                Md3SelectableTile::new(format!("Item {page}"))
                    .with_child(Md3Icon::from_path(md3_icons::Md3IconPaths::HOME))
                    .with_child(Md3Text::new("Item").with_overflow(TextOverflow::Ellipsis))
                    .with_selected_when(move || read.get())
                    .with_on_activate(move || activate.set(true)),
            ) as Box<dyn Widget>]
        },
    );
    let mut root: Box<dyn Widget> = Box::new(view);
    let root_id = root.id();
    let mut engine = LayoutEngine::new();
    let (mut p, mut text, mut o, mut ot, mut hits, mut boxes) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        LayoutBoxes::default(),
    );
    let mut draw = |root: &mut Box<dyn Widget>| {
        render_widget_tree(
            root,
            &mut engine,
            &CssContext::new(400.0, 400.0),
            &ThemeManager::default(),
            400.0,
            400.0,
            &mut RenderOutput::new(&mut p, &mut text, &mut o, &mut ot, &mut hits, &mut boxes),
        );
        assert!(
            text.iter().any(|command| command.text == "Item"),
            "ellipsis must retain intrinsic width in centered tiles"
        );
        (hits.clone(), boxes.clone())
    };
    let (hits, boxes) = draw(&mut root);
    let tile_id = root.children()[0].id();
    let rect = boxes[&tile_id];
    let point = LogicalPoint::new(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    let mut manager = InteractionManager::new();
    assert_eq!(
        InteractionManager::hit_test(&hits, point).map(|h| h.id),
        Some(tile_id),
        "decorative children cannot steal activation"
    );
    manager.on_pointer_down(point, 0, &hits, &mut root, &boxes);
    manager.on_pointer_up(point, 0, &hits, &mut root, &boxes);
    assert!(selected.get());
    draw(&mut root);
    assert_eq!(root.children()[0].id(), tile_id);
    assert_eq!(builds.get(), 1);
    manager.on_pointer_down(point, 0, &hits, &mut root, &boxes);
    selected.set(false);
    key.set(1);
    let (new_hits, new_boxes) = draw(&mut root);
    assert_eq!(root.id(), root_id);
    // The children of a DynamicView get their ids from
    // the view and their order: the rebuilt tile keeps the id (a new
    // instance). As with any widget rebuilt under a stable id between the
    // press and the release, the release still clicks it and
    // the observer reports `target_rebuilt`; before, the new ids dropped
    // the press.
    assert_eq!(root.children()[0].id(), tile_id);
    assert_eq!(builds.get(), 2);
    let _ = manager.reconcile_layout(&new_boxes);
    // The focus the press gave the tile survives the rebuild as well.
    assert_eq!(manager.focused_widget, Some(tile_id));
    manager.on_pointer_up(point, 0, &new_hits, &mut root, &new_boxes);
    assert!(
        selected.get(),
        "the press carries to the rebuilt tile with the same id"
    );
    assert!(
        iron_engine_runtime::observe::faults()
            .iter()
            .any(|f| f.kind == "target_rebuilt" && f.message.contains(&tile_id.0.to_string())),
        "the rebuild between press and release is reported"
    );
    Ok(())
}
