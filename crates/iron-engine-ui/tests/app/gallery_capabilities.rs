//! Public controls required by the native gallery, verified without GPU/window access.
use crate::support::widgets::key;
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::{
    core::widget::RenderOutput,
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
};
use std::{cell::Cell, rc::Rc};
fn frame(root: &mut Box<dyn Widget>, w: f32, h: f32) -> LayoutBoxes {
    let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        LayoutBoxes::default(),
    );
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(w, h),
        &ThemeManager::default(),
        w,
        h,
        &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
    );
    root.update_layout_boxes(&boxes);
    boxes
}
#[test]
fn disabled_buttons_ignore_mouse_and_keyboard_and_fab_draws_icon() {
    let calls = Rc::new(Cell::new(0));
    let st = calls.clone();
    let mut button =
        Md3Button::new("Save", ButtonVariant::Filled).with_on_click(move || st.set(st.get() + 1));
    let r = LayoutRect::new(20.0, 20.0, 200.0, 40.0);
    button.set_disabled(true);
    button.handle_event(&DomEvent::click(30.0, 30.0), r);
    button.handle_event(&key(13), r);
    assert_eq!(calls.get(), 0);
    assert!(!button.is_focusable());
    button.set_disabled(false);
    button.handle_event(&key(32), r);
    assert_eq!(calls.get(), 1);
    let st = calls.clone();
    let mut fab = Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "New")
        .with_on_click(move || st.set(st.get() + 1));
    fab.handle_event(&key(13), r);
    assert_eq!(calls.get(), 2);
    let mut text = Vec::new();
    fab.render_text(r, r, &ThemeManager::default(), &mut text);
    assert!(text
        .iter()
        .any(|t| t.icon_path == Some(md3_icons::Md3IconPaths::ADD)));
}
#[test]
fn select_displays_options_commits_click_and_accepts_keyboard() {
    let mut s = Md3Select::new("Edition", ["2024", "2021"]);
    // The box is the header; the list opens below it on the overlay.
    let r = LayoutRect::new(10.0, 20.0, 300.0, 56.0);
    s.handle_event(&DomEvent::click(25.0, 40.0), r);
    assert!(s.is_open());
    let mut text = Vec::new();
    let window = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    s.render_overlay_text(r, window, &ThemeManager::default(), &mut text);
    assert!(text.iter().any(|t| t.text == "2021"));
    s.handle_event(&DomEvent::click(25.0, 140.0), r);
    assert_eq!(s.selected_text(), Some("2021"));
    assert!(!s.is_open());
    // An arrow only highlights; Enter confirms; Esc changes nothing.
    s.handle_event(&key(38), r);
    assert_eq!(s.selected_text(), Some("2021"));
    assert_eq!(s.highlighted_index(), Some(0));
    s.handle_event(&key(13), r);
    assert_eq!(s.selected_text(), Some("2024"));
    assert!(!s.is_open());
    s.handle_event(&key(40), r);
    s.handle_event(&key(27), r);
    assert!(!s.is_open());
    assert_eq!(s.selected_text(), Some("2024"));
    let mut empty = Md3Select::new("Empty", Vec::<String>::new());
    empty.handle_event(&key(40), r);
    assert_eq!(empty.selected_index(), None);
}
#[test]
fn selection_controls_respect_keyboard_and_disabled_state() {
    let r = LayoutRect::new(30.0, 30.0, 52.0, 32.0);
    let mut sw = Md3Switch::new(false);
    sw.handle_event(&key(32), r);
    assert!(sw.is_selected);
    sw.disabled = true;
    sw.handle_event(&key(32), r);
    assert!(sw.is_selected);
    let mut check = Md3Checkbox::new(CheckState::Indeterminate);
    check.handle_event(&key(13), r);
    assert_eq!(check.state, CheckState::Unchecked);
    check.disabled = true;
    check.handle_event(&DomEvent::click(40.0, 40.0), r);
    assert_eq!(check.state, CheckState::Unchecked);
}
#[test]
fn progress_geometry_reflects_value_and_indeterminate_advances() {
    let r = LayoutRect::new(0.0, 0.0, 48.0, 48.0);
    let theme = ThemeManager::default();
    let mut zero = Vec::new();
    let mut half = Vec::new();
    let mut full = Vec::new();
    Md3CircularProgress::determined(0.0).render(r, r, &theme, &mut zero);
    Md3CircularProgress::determined(0.5).render(r, r, &theme, &mut half);
    Md3CircularProgress::determined(1.0).render(r, r, &theme, &mut full);
    assert!(zero.is_empty());
    assert!(!half.is_empty() && half.len() < full.len());
    let mut moving = Md3CircularProgress::indeterminate();
    let mut before = Vec::new();
    moving.render(r, r, &theme, &mut before);
    assert!(moving.tick(0.2));
    let mut after = Vec::new();
    moving.render(r, r, &theme, &mut after);
    assert_ne!(before, after);
    assert!(!Md3CircularProgress::determined(0.5).tick(0.2));
    let mut linear = Md3LinearProgress::indeterminate();
    let mut before = Vec::new();
    linear.render(r, r, &theme, &mut before);
    linear.tick(0.2);
    let mut after = Vec::new();
    linear.render(r, r, &theme, &mut after);
    assert_ne!(before, after);
}
#[test]
fn absolute_leaves_flow_and_relative_preserves_its_slot() -> Result<(), String> {
    let mut root = FlexContainer::col();
    root.style = FlexDivStyle::col()
        .with_width(CssValue::Dp(400.0))
        .with_height(CssValue::Dp(300.0));
    let mut relative = FlexContainer::col();
    relative.style = FlexDivStyle::col()
        .with_height(CssValue::Dp(40.0))
        .with_inset(
            CssValue::Dp(10.0),
            CssValue::Auto,
            CssValue::Auto,
            CssValue::Dp(20.0),
        );
    let rid = relative.id();
    root.add_child(relative);
    let mut flow = FlexContainer::col();
    flow.style.height = CssValue::Dp(40.0);
    let fid = flow.id();
    root.add_child(flow);
    let mut absolute = FlexContainer::col();
    absolute.style = FlexDivStyle::col()
        .with_width(CssValue::Dp(80.0))
        .with_height(CssValue::Dp(50.0))
        .with_position(LayoutPosition::Absolute)
        .with_inset(
            CssValue::Auto,
            CssValue::Dp(12.0),
            CssValue::Dp(8.0),
            CssValue::Auto,
        );
    let aid = absolute.id();
    root.add_child(absolute);
    let mut root: Box<dyn Widget> = Box::new(root);
    let boxes = frame(&mut root, 400.0, 300.0);
    let r = boxes.get(&rid).ok_or("relative")?;
    let f = boxes.get(&fid).ok_or("flow")?;
    let a = boxes.get(&aid).ok_or("absolute")?;
    assert_eq!((r.x, r.y), (20.0, 10.0));
    assert_eq!(f.y, 40.0);
    assert_eq!((a.x, a.y), (308.0, 242.0));
    Ok(())
}
#[test]
fn adaptive_box_responds_to_allocated_width_and_preserves_child_ids() -> Result<(), String> {
    for (w, stacked) in [(320.0, true), (700.0, false)] {
        let mut root = AdaptiveBox::new(500.0);
        root.style = FlexDivStyle::row()
            .with_width(CssValue::Dp(w))
            .with_gap(8.0);
        let a = Md3Button::new("A", ButtonVariant::Filled);
        let aid = a.id();
        let b = Md3Button::new("B", ButtonVariant::Filled);
        let bid = b.id();
        root.add_child(a);
        root.add_child(b);
        let mut root: Box<dyn Widget> = Box::new(root);
        frame(&mut root, w, 400.0);
        root.tick(0.0);
        let boxes = frame(&mut root, w, 400.0);
        let a = boxes.get(&aid).ok_or("a")?;
        let b = boxes.get(&bid).ok_or("b")?;
        if stacked {
            assert_eq!(a.x, b.x);
            assert!(b.y > a.y);
        } else {
            assert_eq!(a.y, b.y);
            assert!(b.x > a.x);
        }
    }
    Ok(())
}
#[test]
fn scaffold_selects_items_and_content_reserves_navigation_space() -> Result<(), String> {
    let mut scaffold = Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("A", md3_icons::Md3IconPaths::HOME, true),
        NavigationItem::new("B", md3_icons::Md3IconPaths::SETTINGS, false),
    ]);
    let r = LayoutRect::new(0.0, 0.0, 700.0, 320.0);
    scaffold.handle_event(&DomEvent::click(20.0, 85.0), r);
    assert_eq!(scaffold.selected_index(), 1);
    scaffold.handle_event(&key(37), r);
    assert_eq!(scaffold.selected_index(), 0);
    let content = Md3Button::new("Content", ButtonVariant::Filled);
    let cid = content.id();
    scaffold = scaffold.with_content(content);
    scaffold.style_mut().width = CssValue::Dp(700.0);
    scaffold.style_mut().height = CssValue::Dp(320.0);
    let mut root: Box<dyn Widget> = Box::new(scaffold);
    frame(&mut root, 700.0, 320.0);
    root.tick(0.0);
    let boxes = frame(&mut root, 700.0, 320.0);
    assert!(boxes.get(&cid).ok_or("content")?.x >= 84.0);
    Ok(())
}
#[test]
fn file_drop_has_visible_results() {
    use iron_engine_ui::core::drag_drop::{end_host_drag, set_host_drag_data, start_host_drag};
    use iron_engine_ui::core::file_drop::{FileDropBatch, FileDropBatcher};
    let r = LayoutRect::new(0.0, 0.0, 300.0, 128.0);
    // The zone is the drop target: the app hears of the files through it.
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut drop = Md3FileDropZone::default().with_on_drop({
        let heard = heard.clone();
        move |batch: &FileDropBatch, _info| heard.borrow_mut().push(batch.files.len())
    });
    // Files of the system are a drag session with no source widget.
    let at = LogicalPoint::new(20.0, 20.0);
    assert!(start_host_drag(at, FileDropBatch::default().drag_start()));
    drop.handle_event(
        &DomEvent::with_coords(DomEventKind::DragEnter, 20.0, 20.0),
        r,
    );
    assert!(drop.is_over());
    let mut files = FileDropBatcher::default();
    files.push("C:/fixtures/exemplo.txt", at);
    assert!(set_host_drag_data(
        files.take().unwrap_or_default().drag_data()
    ));
    drop.handle_event(&DomEvent::with_coords(DomEventKind::Drop, 20.0, 20.0), r);
    assert!(end_host_drag());
    assert!(!drop.is_over());
    assert_eq!(drop.dropped_files().len(), 1);
    assert_eq!(*heard.borrow(), vec![1], "one call with the one file");
    let mut text = Vec::new();
    drop.render_text(r, r, &ThemeManager::default(), &mut text);
    assert!(text.iter().any(|t| t.text.contains("exemplo.txt")));
}
#[test]
fn menu_keyboard_skips_disabled_entries_and_commits() {
    let mut menu = Md3ContextMenu::new(vec![
        Md3MenuItem::new("a", "A"),
        Md3MenuItem::new("b", "B").disabled(),
        Md3MenuItem::new("c", "C"),
    ]);
    menu.show(0.0, 0.0);
    let r = menu.bounds();
    menu.handle_event(&key(40), r);
    menu.handle_event(&key(40), r);
    assert_eq!(menu.hovered_index(), Some(2));
    menu.handle_event(&key(13), r);
    assert_eq!(menu.take_selected(), Some("c".into()));
    assert!(!menu.is_open());
}

#[test]
fn checkbox_morph_advances_and_settles_after_keyboard_toggle() {
    let mut c = Md3Checkbox::new(CheckState::Unchecked);
    let r = LayoutRect::new(0.0, 0.0, 18.0, 18.0);
    c.handle_event(&key(32), r);
    assert_eq!(c.progress, 0.0);
    assert!(c.tick(1.0 / 60.0));
    assert!(c.progress > 0.0 && c.progress < 1.0);
    for _ in 0..300 {
        c.tick(1.0 / 60.0);
    }
    assert_eq!(c.progress, 1.0);
    assert!(!c.tick(1.0 / 60.0));
}
#[test]
fn scroll_keyboard_is_bounded_and_exposes_visual_thumb() -> Result<(), String> {
    let mut content = FlexContainer::col();
    content.style.height = CssValue::Dp(800.0);
    content.style.flex_shrink = 0.0;
    let mut scroll = Md3ScrollView::new(content);
    scroll.style.width = CssValue::Dp(200.0);
    scroll.style.height = CssValue::Dp(200.0);
    let sid = scroll.id();
    let mut root: Box<dyn Widget> = Box::new(scroll);
    let boxes = frame(&mut root, 200.0, 200.0);
    let r = *boxes.get(&sid).ok_or("scroll")?;
    assert_eq!(
        root.dispatch_event_to_target(sid, &key(35), r),
        EventResponse::Consumed
    );
    let after = frame(&mut root, 200.0, 200.0);
    assert!(after.values().any(|r| r.y < 0.0));
    assert_eq!(
        root.dispatch_event_to_target(sid, &key(36), r),
        EventResponse::Consumed
    );
    let after = frame(&mut root, 200.0, 200.0);
    assert!(after.values().all(|r| r.y >= 0.0));
    Ok(())
}

#[test]
fn restoring_layout_rejects_unavailable_panels_and_keeps_live_content() -> Result<(), String> {
    let id = PanelId::new("editor");
    let mut model = WorkspaceModel::new();
    model
        .apply(DockCommand::DockPanel {
            source_panel: id.clone(),
            target_group: None,
            zone: iron_engine_core::docking::DockZone::CenterTab,
        })
        .map_err(|e| format!("{e:?}"))?;
    let button = Md3Button::new("Live content", ButtonVariant::Filled);
    let content_id = button.id();
    let mut registry = PanelRegistry::new();
    registry.register(PanelMetadata::new(id.clone(), "Editor"), Box::new(button));
    let mut w = DockWorkspaceView::new(model.clone(), registry);
    let mut missing = model.clone();
    missing
        .apply(DockCommand::DockPanel {
            source_panel: PanelId::new("detached"),
            target_group: model.find_panel_group(&id).map(|g| g.id),
            zone: iron_engine_core::docking::DockZone::Right,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert!(w.restore_layout(missing).is_err());
    assert_eq!(w.model, model);
    fn contains(widget: &dyn Widget, id: WidgetId) -> bool {
        widget.id() == id || widget.children().iter().any(|c| contains(c.as_ref(), id))
    }
    assert!(contains(&w, content_id));
    w.restore_layout(model).map_err(|e| e.to_string())?;
    assert!(contains(&w, content_id));
    Ok(())
}

#[test]
fn numeric_badge_has_width_and_renders_its_count() {
    let badge = Md3Badge::count_default(99);
    let style = badge
        .flex_style()
        .to_layout_style(&CssContext::new(200.0, 100.0));
    assert_ne!(style.size.width, iron_engine_ui::layout::Length::Auto);
    let r = LayoutRect::new(0.0, 0.0, 24.0, 16.0);
    let mut text = Vec::new();
    badge.render_text(r, r, &ThemeManager::default(), &mut text);
    assert!(text.iter().any(|t| t.text == "99"));
}

#[test]
#[cfg(feature = "symbols-rounded")]
fn material_symbol_widget_emits_typed_commands_and_reuses_raster_cache() -> Result<(), String> {
    let symbol = find_symbol("home").ok_or("home")?;
    let icon = Md3Icon::from_symbol(symbol)
        .with_symbol_style(MaterialSymbolStyle::Rounded)
        .with_size(32.0);
    let r = LayoutRect::new(0.0, 0.0, 32.0, 32.0);
    let mut text = Vec::new();
    icon.render_text(r, r, &ThemeManager::default(), &mut text);
    assert!(text
        .iter()
        .any(|t| t.material_symbol == Some((symbol.codepoint, MaterialSymbolStyle::Rounded))));
    let mut atlas = iron_engine_ui::text::atlas::GlyphAtlas::new(512);
    let first = atlas
        .get_or_rasterize_symbol(symbol.codepoint, MaterialSymbolStyle::Rounded, 32)
        .ok_or("raster")?;
    assert!(atlas.pixels.iter().any(|p| *p > 0));
    atlas.is_dirty = false;
    let second = atlas
        .get_or_rasterize_symbol(symbol.codepoint, MaterialSymbolStyle::Rounded, 32)
        .ok_or("cached raster")?;
    assert_eq!(first.uv_bounds, second.uv_bounds);
    assert!(!atlas.is_dirty);
    assert_eq!(atlas.cached_symbol_count(), 1);
    Ok(())
}
#[test]
#[cfg(all(
    feature = "symbols-outlined",
    feature = "symbols-rounded",
    feature = "symbols-sharp"
))]
fn every_material_codepoint_exists_in_all_three_fonts() -> Result<(), String> {
    for style in [
        MaterialSymbolStyle::Outlined,
        MaterialSymbolStyle::Rounded,
        MaterialSymbolStyle::Sharp,
    ] {
        let font = swash::FontRef::from_index(style.font_data(), 0).ok_or("font")?;
        let map = font.charmap();
        for symbol in MATERIAL_SYMBOLS {
            assert_ne!(map.map(symbol.codepoint), 0, "{:?}: {}", style, symbol.name);
        }
    }
    Ok(())
}
#[test]
#[cfg(feature = "symbols-outlined")]
fn paginating_entire_icon_collection_recycles_atlas_at_scene_boundaries() -> Result<(), String> {
    let mut atlas = iron_engine_ui::text::atlas::GlyphAtlas::new(512);
    // Decision 6: the atlas grows before recycling; cap it so the whole
    // collection cannot fit and least-recently-used pages are evicted.
    atlas.set_max_size(512);
    let mut recycled = false;
    let mut previous = 0;
    for page in MATERIAL_SYMBOLS.chunks(24) {
        atlas.prepare_scene();
        if atlas.cached_symbol_count() < previous {
            recycled = true;
        }
        for symbol in page {
            atlas
                .get_or_rasterize_symbol(symbol.codepoint, MaterialSymbolStyle::Outlined, 32)
                .ok_or_else(|| format!("raster unavailable: {}", symbol.name))?;
        }
        previous = atlas.cached_symbol_count();
    }
    let stats = atlas.stats();
    // Evictions now also happen inside a scene (LRU repack), not only at
    // its start; either way the old pages are recycled, never all kept.
    assert!(recycled || stats.compactions > 0, "{stats:?}");
    assert_eq!(stats.dropped_glyphs, 0, "{stats:?}");
    assert!(atlas.cached_symbol_count() < MATERIAL_SYMBOLS.len());
    Ok(())
}
#[test]
fn plain_search_text_does_not_acquire_email_validation() {
    let mut field = Md3TextField::new("Search");
    let r = LayoutRect::new(0.0, 0.0, 400.0, 56.0);
    field.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    field.handle_event(&DomEvent::new(DomEventKind::TextInput("home".into())), r);
    assert!(field.validity().valid());
    assert!(field.error().is_none());
}
#[test]
fn unavailable_symbol_style_is_counted_instead_of_failing_silently() -> Result<(), String> {
    let symbol = find_symbol("home").ok_or("home")?;
    let mut atlas = iron_engine_ui::text::atlas::GlyphAtlas::new(512);
    let raster = atlas.get_or_rasterize_symbol(symbol.codepoint, MaterialSymbolStyle::Sharp, 24);
    if MaterialSymbolStyle::Sharp.is_available() {
        assert!(raster.is_some());
        assert_eq!(atlas.unavailable_symbol_requests(), 0);
    } else {
        assert!(raster.is_none());
        assert_eq!(atlas.unavailable_symbol_requests(), 1);
    }
    Ok(())
}
