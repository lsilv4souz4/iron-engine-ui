//! # MD3 Components and Flexbox Layout Tests

use iron_engine_ui::core::{SpringTrack, ThemeManager};
use iron_engine_ui::css::CssContext;
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::layout::LayoutEngine;

use iron_engine_ui::widgets::{
    ButtonVariant, CardVariant, CheckState, Md3AdaptiveScaffold, Md3Button, Md3Card, Md3Checkbox,
    Md3ColorPicker, Md3DatePicker, Md3InternalWindow, Md3Surface, Md3Switch, Md3TextField,
    NavigationItem,
};
use md3_design::motion::SpringPreset;
use md3_design::tokens::WindowSizeClass;
use md3_icons::Md3IconPaths;

#[test]
fn test_md3_button_and_flex_layout() {
    let mut layout_engine = LayoutEngine::new();
    let ctx = CssContext::new(1280.0, 720.0);

    let btn = Md3Button::new("Save", ButtonVariant::Filled).with_icon(Md3IconPaths::ADD);
    let flex_style = btn.flex_style();

    let create_res = layout_engine.create_flex_node(&flex_style, &ctx);
    assert!(create_res.is_ok());
    if let Ok(node) = create_res {
        let compute_res = layout_engine.compute_layout(node, 200.0, 40.0);
        assert!(compute_res.is_ok());

        let rect_opt = layout_engine.get_layout_rect(node, iron_engine_ui::layout::Point::ZERO);
        assert!(rect_opt.is_some());
        if let Some(rect) = rect_opt {
            assert_eq!(rect.height, 40.0);
        }
    }
}

#[test]
fn test_md3_card_and_variants() {
    let mut card = Md3Card::new(CardVariant::Elevated);
    assert_eq!(
        card.resolve_elevation(&md3_design::ThemeManager::default()),
        md3_design::tokens::Elevation::Level1
    );
    card.set_hovered(true);
    assert_eq!(
        card.resolve_elevation(&md3_design::ThemeManager::default()),
        md3_design::tokens::Elevation::Level2
    );
}

#[test]
fn test_switch_spring_physics() {
    let mut sw = Md3Switch::new(false);
    assert!(!sw.is_selected);
    sw.toggle();
    assert!(sw.is_selected);

    let mut track = SpringTrack::new(0.0, SpringPreset::FastSpatial);
    track.set_target(1.0);
    assert!(track.is_active());
    let val = track.tick(0.016); // 1 frame a 60fps
    assert!(val > 0.0);
}

#[test]
fn test_checkbox_vector_morph() {
    let cb = Md3Checkbox::new(CheckState::Checked);
    let path = cb.get_check_path();
    assert!(!path.is_empty());
    assert!(path.contains("M 4 9"));
}

#[test]
fn test_outlined_text_field_html5_validation() {
    let mut field = Md3TextField::new("Email");
    field.set_required(true);
    field.set_value("user@company.com".to_string());
    assert!(field.validate_email());

    field.set_value("invalid-email".to_string());
    assert!(!field.validate_email());
    assert!(field.error().is_some());
}

#[test]
fn test_outlined_text_field_interactive_typing_and_focus() {
    use iron_engine_ui::core::{EventResponse, Widget};
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::layout::LayoutRect;

    let mut field = Md3TextField::new("Username").with_placeholder("Type your name...");
    let rect = LayoutRect::new(10.0, 10.0, 320.0, 56.0);

    assert!(!field.is_focused());
    assert_eq!(field.value(), "");

    // 1. Click outside -> ignored
    let ev_outside = DomEvent::click(5.0, 5.0);
    let res = field.handle_event(&ev_outside, rect);
    assert_eq!(res, EventResponse::Ignored);
    assert!(!field.is_focused());

    // 2. Click inside -> receives focus
    let ev_inside = DomEvent::click(20.0, 20.0);
    let res = field.handle_event(&ev_inside, rect);
    assert_eq!(res, EventResponse::Consumed);
    assert!(field.is_focused());

    // 3. Normal text typing
    let ev_text1 = DomEvent::new(DomEventKind::TextInput("Ferris".to_string()));
    assert_eq!(field.handle_event(&ev_text1, rect), EventResponse::Consumed);
    assert_eq!(field.value(), "Ferris");

    // 4. More text
    let ev_text2 = DomEvent::new(DomEventKind::TextInput(" Rust".to_string()));
    assert_eq!(field.handle_event(&ev_text2, rect), EventResponse::Consumed);
    assert_eq!(field.value(), "Ferris Rust");

    // 5. Backspace (key_code 8) removes the last character
    let ev_backspace = DomEvent::new(DomEventKind::KeyDown {
        key_code: 8,
        shift: false,
        ctrl: false,
        alt: false,
    });
    assert_eq!(
        field.handle_event(&ev_backspace, rect),
        EventResponse::Consumed
    );
    assert_eq!(field.value(), "Ferris Rus");

    // 6. Escape without IME composition goes on (it can close a modal); the
    // focus belongs to the InteractionManager, which removes it with Blur.
    let ev_escape = DomEvent::new(DomEventKind::KeyDown {
        key_code: 27,
        shift: false,
        ctrl: false,
        alt: false,
    });
    assert_eq!(field.handle_event(&ev_escape, rect), EventResponse::Ignored);
    assert!(field.is_focused());
    field.handle_event(&DomEvent::new(DomEventKind::Blur), rect);
    assert!(!field.is_focused());

    // 7. Typing without focus -> ignored and the value does not change
    let ev_ignored = DomEvent::new(DomEventKind::TextInput("ignored".to_string()));
    assert_eq!(
        field.handle_event(&ev_ignored, rect),
        EventResponse::Ignored
    );
    assert_eq!(field.value(), "Ferris Rus");

    // 8. Focus again and test cursor navigation and Undo (Ctrl+Z)
    field.set_focused(true);
    let ev_left = DomEvent::new(DomEventKind::KeyDown {
        key_code: 37,
        shift: false,
        ctrl: false,
        alt: false,
    });
    assert_eq!(field.handle_event(&ev_left, rect), EventResponse::Consumed);
    assert_eq!(field.cursor_pos(), "Ferris Rus".chars().count() - 1);

    let ev_home = DomEvent::new(DomEventKind::KeyDown {
        key_code: 36,
        shift: false,
        ctrl: false,
        alt: false,
    });
    assert_eq!(field.handle_event(&ev_home, rect), EventResponse::Consumed);
    assert_eq!(field.cursor_pos(), 0);

    let ev_insert_start = DomEvent::new(DomEventKind::TextInput("Hello ".to_string()));
    assert_eq!(
        field.handle_event(&ev_insert_start, rect),
        EventResponse::Consumed
    );
    assert_eq!(field.value(), "Hello Ferris Rus");

    let ev_undo = DomEvent::new(DomEventKind::KeyDown {
        key_code: 90,
        shift: false,
        ctrl: true,
        alt: false,
    });
    assert_eq!(field.handle_event(&ev_undo, rect), EventResponse::Consumed);
    assert_eq!(field.value(), "Ferris Rus");
}

#[test]
fn test_color_picker_hct_swatches() {
    let picker = Md3ColorPicker::default();
    let swatches = picker.generate_swatches();
    assert_eq!(swatches.len(), 9);
    assert_eq!(swatches[0].2, "T10");
    assert_eq!(swatches[8].2, "T90");
}

#[test]
fn test_date_picker_grid_42_cells() {
    let picker = Md3DatePicker::default();
    let grid = picker.get_month_grid();
    assert_eq!(grid.cells.len(), 42);
}

#[test]
fn test_internal_window_mdi() {
    use iron_engine_ui::core::{EventResponse, Widget};
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::layout::LayoutRect;
    use std::sync::atomic::{AtomicBool, Ordering};

    let closed = std::sync::Arc::new(AtomicBool::new(false));
    let closed_clone = closed.clone();

    let mut win =
        Md3InternalWindow::new("Viewer", 50.0, 50.0, 400.0, 300.0).with_on_close(move || {
            closed_clone.store(true, Ordering::SeqCst);
        });

    assert_eq!(win.width, 400.0);
    assert_eq!(win.height, 300.0);
    let titlebar_style = win.titlebar_flex_style();
    assert_eq!(
        titlebar_style.direction,
        iron_engine_ui::layout::FlexDirection::Row
    );

    let window_rect = LayoutRect {
        x: 50.0,
        y: 50.0,
        width: 400.0,
        height: 300.0,
    };
    let tb = win.titlebar_rect(window_rect);
    assert_eq!(tb.height, 40.0);

    // 1. Dragging by the title bar
    let down_ev = DomEvent::new(DomEventKind::PointerDown {
        x: 100.0,
        y: 65.0,
        button: 0,
    });
    assert_eq!(
        win.handle_event(&down_ev, window_rect),
        EventResponse::Consumed
    );
    assert!(win.is_dragging);

    let move_ev = DomEvent::new(DomEventKind::PointerMove { x: 120.0, y: 85.0 });
    assert_eq!(
        win.handle_event(&move_ev, window_rect),
        EventResponse::Consumed
    );
    assert_eq!(win.x, 70.0);
    assert_eq!(win.y, 70.0);

    let up_ev = DomEvent::new(DomEventKind::PointerUp {
        x: 120.0,
        y: 85.0,
        button: 0,
    });
    assert_eq!(
        win.handle_event(&up_ev, window_rect),
        EventResponse::Consumed
    );
    assert!(!win.is_dragging);

    // 2. Close button
    let close_rect = win.close_btn_rect(tb);
    let close_click = DomEvent::new(DomEventKind::PointerDown {
        x: close_rect.x + 5.0,
        y: close_rect.y + 5.0,
        button: 0,
    });
    assert_eq!(
        win.handle_event(&close_click, window_rect),
        EventResponse::Consumed
    );
    // Closing happens only on PointerUp inside the same button.
    assert!(!closed.load(Ordering::SeqCst));
    let close_up = DomEvent::new(DomEventKind::PointerUp {
        x: close_rect.x + 5.0,
        y: close_rect.y + 5.0,
        button: 0,
    });
    assert_eq!(
        win.handle_event(&close_up, window_rect),
        EventResponse::Consumed
    );
    assert!(closed.load(Ordering::SeqCst));

    // 3. Interactive resizing from the bottom-right corner
    let mut win2 = Md3InternalWindow::new("Resizable", 10.0, 10.0, 200.0, 150.0);
    let rect2 = LayoutRect {
        x: 10.0,
        y: 10.0,
        width: 200.0,
        height: 150.0,
    };
    let resize_down = DomEvent::new(DomEventKind::PointerDown {
        x: 208.0,
        y: 158.0,
        button: 0,
    });
    assert_eq!(
        win2.handle_event(&resize_down, rect2),
        EventResponse::Consumed
    );
    assert!(win2.is_resizing);

    let resize_move = DomEvent::new(DomEventKind::PointerMove { x: 258.0, y: 198.0 });
    assert_eq!(
        win2.handle_event(&resize_move, rect2),
        EventResponse::Consumed
    );
    assert_eq!(win2.width, 250.0);
    assert_eq!(win2.height, 190.0);

    let resize_up = DomEvent::new(DomEventKind::PointerUp {
        x: 258.0,
        y: 198.0,
        button: 0,
    });
    assert_eq!(
        win2.handle_event(&resize_up, rect2),
        EventResponse::Consumed
    );
    assert!(!win2.is_resizing);
}

#[test]
fn test_adaptive_scaffold_responsive_modes() {
    let scaffold = Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("Home", Md3IconPaths::HOME, true),
        NavigationItem::new("Settings", Md3IconPaths::SETTINGS, false),
    ]);

    // Modes as an enum; the legacy name is still available.
    use iron_engine_ui::widgets::NavigationMode;
    assert_eq!(
        scaffold.navigation_mode_for_size_class(WindowSizeClass::Compact),
        NavigationMode::BottomBar
    );
    assert_eq!(
        scaffold.navigation_mode_for_size_class(WindowSizeClass::Medium),
        NavigationMode::Rail
    );
    assert_eq!(
        scaffold
            .navigation_mode_for_size_class(WindowSizeClass::Large)
            .as_str(),
        "drawer"
    );
    assert_eq!(scaffold.navigation_mode(599.0), NavigationMode::BottomBar);
    assert_eq!(scaffold.navigation_mode(600.0), NavigationMode::Rail);
    assert_eq!(scaffold.navigation_mode(840.0), NavigationMode::Drawer);
}

#[test]
fn test_theme_manager_and_gpu_instances() {
    let theme = ThemeManager::default();
    let surface = Md3Surface::default();
    let inst = surface.to_gpu_instance(
        &theme,
        [0.0, 0.0, 200.0, 100.0],
        [-1000.0, -1000.0, 2000.0, 2000.0],
    );
    assert_eq!(inst.bounds, [0.0, 0.0, 200.0, 100.0]);
    assert!(theme.scheme().primary.to_hex().starts_with('#'));
}

#[test]
fn test_reactive_widget_tree_layout_and_render() {
    use iron_engine_ui::core::{render_widget_tree, FlexContainer, Widget};
    use iron_engine_ui::widgets::{ButtonVariant, Md3Button, Md3Card, Md3Switch};

    let theme = ThemeManager::default();
    let ctx = CssContext::new(1280.0, 720.0);
    let mut layout_engine = LayoutEngine::new();

    let mut col: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(Md3Button::new("Action 1", ButtonVariant::Filled))
            .with_child(Md3Switch::new(false))
            .with_child(Md3Card::new(CardVariant::Elevated)),
    );

    let mut instances = Vec::new();
    let mut text_commands = Vec::new();
    let mut overlay_instances = Vec::new();
    let mut overlay_text = Vec::new();
    let mut hit_boxes = Vec::new();
    let mut box_map = LayoutBoxes::default();
    let mut output = iron_engine_ui::core::widget::RenderOutput::new(
        &mut instances,
        &mut text_commands,
        &mut overlay_instances,
        &mut overlay_text,
        &mut hit_boxes,
        &mut box_map,
    );
    render_widget_tree(
        &mut col,
        &mut layout_engine,
        &ctx,
        &theme,
        1280.0,
        720.0,
        &mut output,
    );

    assert!(!instances.is_empty());
    assert!(!text_commands.is_empty());
}

#[test]
fn test_widget_event_dispatch_and_interaction() {
    use iron_engine_ui::core::{EventResponse, Widget};
    use iron_engine_ui::js::events::DomEvent;
    use iron_engine_ui::widgets::{ButtonVariant, Md3Button, Md3Switch};

    let mut btn = Md3Button::new("Save", ButtonVariant::Filled);
    let rect = iron_engine_ui::layout::engine::LayoutRect::new(10.0, 10.0, 120.0, 40.0);

    // Hover (PointerMove inside the rect)
    let ev_hover = DomEvent::pointer_move(20.0, 20.0);
    let res = btn.handle_event(&ev_hover, rect);
    assert_eq!(res, EventResponse::Handled);
    assert!(btn.is_hovered());

    // Leave (PointerMove outside the rect)
    let ev_leave = DomEvent::pointer_move(200.0, 200.0);
    let res = btn.handle_event(&ev_leave, rect);
    assert_eq!(res, EventResponse::Handled);
    assert!(!btn.is_hovered());

    // Click on the Switch
    let mut sw = Md3Switch::new(false);
    let sw_rect = iron_engine_ui::layout::engine::LayoutRect::new(0.0, 0.0, 52.0, 32.0);
    let ev_click = DomEvent::click(15.0, 15.0);
    let click_res = sw.handle_event(&ev_click, sw_rect);
    assert_eq!(click_res, EventResponse::Consumed);
    assert!(sw.is_selected);
}

#[test]
fn test_iron_gallery_exact_tree_layout() {
    use iron_engine_ui::core::{render_widget_tree, FlexContainer, Widget};
    use iron_engine_ui::widgets::{
        ButtonVariant, CardVariant, CheckState, Md3Button, Md3Card, Md3Checkbox, Md3Chip,
        Md3Divider, Md3LinearProgress, Md3Switch, Md3TextField, Md3TopAppBar,
    };

    let theme = ThemeManager::default();
    let ctx = CssContext::new(1280.0, 720.0);
    let mut layout_engine = LayoutEngine::new();

    let top_bar = Md3TopAppBar::new("iron_engine_ui Showcase");
    let btn_filled = Md3Button::new("Save Changes", ButtonVariant::Filled);
    let mut text_field = Md3TextField::new("Contact Email");
    text_field.set_required(true);
    text_field.set_value("dev@iron-engine.org".to_string());

    let mut root_col = FlexContainer::col();
    root_col.add_child(top_bar);
    root_col.add_child(Md3Divider::horizontal(theme.scheme().outline_variant));

    let mut button_row = FlexContainer::row();
    button_row.add_child(btn_filled);
    button_row.add_child(Md3Button::new("Elevated", ButtonVariant::Elevated));
    button_row.add_child(Md3Button::new("Tonal", ButtonVariant::Tonal));
    button_row.add_child(Md3Button::new("Outlined", ButtonVariant::Outlined));
    button_row.add_child(Md3Button::new("Text", ButtonVariant::Text));

    let mut selection_row = FlexContainer::row();
    selection_row.add_child(Md3Switch::new(true));
    selection_row.add_child(Md3Checkbox::new(CheckState::Checked));
    selection_row.add_child(Md3Checkbox::new(CheckState::Unchecked));
    selection_row.add_child(Md3Chip::new("Active Filter"));

    let mut card = Md3Card::new(CardVariant::Elevated);
    card.add_child(button_row);
    card.add_child(selection_row);
    card.add_child(text_field);
    card.add_child(Md3LinearProgress::determined(0.75));

    root_col.add_child(card);

    let mut root_box: Box<dyn Widget> = Box::new(root_col);
    let mut instances = Vec::new();
    let mut text_commands = Vec::new();
    let mut overlay_instances = Vec::new();
    let mut overlay_text = Vec::new();
    let mut hit_boxes = Vec::new();
    let mut box_map = LayoutBoxes::default();
    let mut output = iron_engine_ui::core::widget::RenderOutput::new(
        &mut instances,
        &mut text_commands,
        &mut overlay_instances,
        &mut overlay_text,
        &mut hit_boxes,
        &mut box_map,
    );
    render_widget_tree(
        &mut root_box,
        &mut layout_engine,
        &ctx,
        &theme,
        1280.0,
        720.0,
        &mut output,
    );

    assert!(!instances.is_empty());
    assert!(!text_commands.is_empty());
}

#[test]
fn test_fontdb_and_swash() {
    use fontdb::{Database, Family, Query};
    use swash::scale::{Render, ScaleContext, Source, StrikeWith};
    use swash::zeno::Format;
    use swash::FontRef;

    let mut db = Database::new();
    db.load_system_fonts();

    let query = Query {
        families: &[Family::Name("Segoe UI"), Family::SansSerif],
        ..Default::default()
    };

    if let Some(face_id) = db.query(&query) {
        db.with_face_data(face_id, |font_data, face_index| {
            if let Some(font_ref) = FontRef::from_index(font_data, face_index as usize) {
                let mut context = ScaleContext::new();
                let mut scaler = context.builder(font_ref).size(16.0).hint(true).build();
                let glyph_id = font_ref.charmap().map('A');
                let rendered = Render::new(&[
                    Source::ColorOutline(0),
                    Source::ColorBitmap(StrikeWith::BestFit),
                    Source::Outline,
                ])
                .format(Format::Alpha)
                .render(&mut scaler, glyph_id);

                println!("Rendered glyph 'A': is_some = {}", rendered.is_some());
                if let Some(img) = rendered {
                    println!(
                        "Placement: {:?}, data len: {}",
                        img.placement,
                        img.data.len()
                    );
                }
            }
        });
    }
}

#[test]
fn test_md3_context_menu_and_tooltip() {
    use iron_engine_ui::core::{EventResponse, Widget};
    use iron_engine_ui::js::events::DomEvent;
    use iron_engine_ui::widgets::{Md3ContextMenu, Md3MenuItem, Md3Tooltip};

    // 1. Md3ContextMenu
    let items = vec![
        Md3MenuItem::new("cut", "Cut").with_shortcut("Ctrl+X"),
        Md3MenuItem::new("copy", "Copy").with_shortcut("Ctrl+C"),
        Md3MenuItem::new("paste", "Paste")
            .with_shortcut("Ctrl+V")
            .disabled(),
        Md3MenuItem::new("delete", "Delete").destructive(),
    ];

    let mut menu = Md3ContextMenu::new(items);
    assert!(!menu.is_open());

    menu.show(100.0, 100.0);
    assert!(menu.is_open());
    let bounds = menu.bounds();
    assert_eq!(bounds.x, 100.0);
    assert_eq!(bounds.y, 100.0);

    // Hover on item 0 ("Cut"), at the center of the row measured by the menu
    let r0 = menu.item_rect(0);
    let ev_hover = DomEvent::pointer_move(120.0, r0.y + r0.height / 2.0);
    assert_eq!(
        menu.handle_event(&ev_hover, bounds),
        EventResponse::Consumed
    );
    assert_eq!(menu.hovered_index(), Some(0));

    // Click on item 1 ("Copy") -> selects and closes the menu
    let r1 = menu.item_rect(1);
    let ev_click = DomEvent::click(120.0, r1.y + r1.height / 2.0);
    assert_eq!(
        menu.handle_event(&ev_click, bounds),
        EventResponse::Consumed
    );
    assert!(!menu.is_open());
    assert_eq!(menu.take_selected(), Some("copy".to_string()));

    // Click outside (light dismiss)
    menu.show(100.0, 100.0);
    let ev_outside = DomEvent::click(20.0, 20.0);
    assert_eq!(
        menu.handle_event(&ev_outside, bounds),
        EventResponse::Consumed
    );
    assert!(!menu.is_open());

    // 2. Md3Tooltip
    let mut tooltip = Md3Tooltip::new("Quick shortcut tip");
    assert!(!tooltip.is_visible());
    tooltip.show_at(200.0, 300.0);
    assert!(tooltip.is_visible());
    let t_bounds = tooltip.bounds();
    assert_eq!(t_bounds.x, 200.0);
    assert_eq!(t_bounds.y, 300.0);
    assert!(t_bounds.width > 50.0);
    tooltip.hide();
    assert!(!tooltip.is_visible());
}
