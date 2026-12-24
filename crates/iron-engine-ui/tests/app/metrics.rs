//! Metrics tests.
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::{
    core::{interaction::WidgetHitBox, widget::RenderOutput},
    layout::LayoutEngine,
    prelude::*,
};
#[derive(Default)]
struct Frame {
    text: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
}
impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>, theme: &ThemeManager, width: f32, height: f32) {
        let mut engine = LayoutEngine::new();
        let mut overlay_text = vec![];
        render_widget_tree(
            root,
            &mut engine,
            &CssContext::new(width, height),
            theme,
            width,
            height,
            &mut RenderOutput::new(
                &mut vec![],
                &mut self.text,
                &mut vec![],
                &mut overlay_text,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
        assert!(engine.stabilization.converged);
        self.text.extend(overlay_text);
    }
}
#[test]
fn metrics_are_validated_and_font_relative_css_is_not_scaled_twice(
) -> Result<(), Box<dyn std::error::Error>> {
    for invalid in [f32::NAN, f32::INFINITY, 0., 0.49, 3.01] {
        assert!(UiMetrics::new(invalid, UiDensity::Standard).is_err());
    }
    let metrics = UiMetrics::new(2., UiDensity::Compact)?;
    let context = CssContext::new(320., 480.)
        .with_ui_metrics(metrics)
        .with_ui_metrics(metrics);
    assert_eq!(context.root_font_size, 32.);
    assert_eq!(context.parent_font_size, 32.);
    assert_eq!(CssValue::Rem(2.).resolve_px(&context), Some(64.));
    assert_eq!(metrics.font_size(14), 28);
    assert_eq!(metrics.row_height(40., 20., 10.), 52.);
    assert_eq!(
        metrics
            .with_density(UiDensity::Standard)
            .row_height(40., 20., 10.),
        60.
    );
    let mut theme = ThemeManager::default();
    theme.set_ui_metrics(metrics);
    assert!(theme.set_text_scale(f32::NAN).is_err());
    assert_eq!(theme.ui_metrics(), metrics);
    Ok(())
}
#[test]
fn runtime_text_zoom_reflows_labels_and_keeps_widget_identity_icons_and_targets(
) -> Result<(), Box<dyn std::error::Error>> {
    let button = Md3Button::new("Salvar todas as alterações", ButtonVariant::Filled)
        .with_icon(md3_icons::Md3IconPaths::CHECK);
    let id = button.id();
    let mut root: Box<dyn Widget> = Box::new(button);
    let mut frame = Frame::default();
    let mut theme = ThemeManager::default();
    frame.draw(&mut root, &theme, 240., 1000.);
    let base = frame.boxes[&id];
    theme.set_text_scale(2.)?;
    frame.draw(&mut root, &theme, 240., 1000.);
    let enlarged = frame.boxes[&id];
    assert_eq!(root.id(), id);
    assert!(enlarged.height > base.height);
    assert!(frame
        .text
        .iter()
        .filter(|c| !c.text.is_empty())
        .all(|c| c.size_pt == 28));
    assert!(frame
        .text
        .iter()
        .any(|c| c.icon_path.is_some() && c.size_pt == 18));
    assert!(frame.text.iter().filter(|c| !c.text.is_empty()).count() > 1);
    for command in frame.text.iter().filter(|c| !c.text.is_empty()) {
        assert!(command.baseline_y - command.size_pt as f32 >= enlarged.y - 0.5);
        assert!(command.baseline_y <= enlarged.y + enlarged.height);
    }
    assert!(frame.hits.iter().any(|h| h.id == id && h.rect == enlarged));
    theme.set_text_scale(1.)?;
    frame.draw(&mut root, &theme, 240., 1000.);
    assert_eq!(frame.boxes[&id], base);
    Ok(())
}
#[test]
fn density_changes_row_allocation_without_shrinking_text_and_dynamic_children_inherit(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut root: Box<dyn Widget> = Box::new(DynamicView::new(
        || 0,
        |_| {
            vec![
                Box::new(Md3Button::new("Action", ButtonVariant::Tonal)),
                Box::new(Md3Text::new("Body")),
            ]
        },
    ));
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.)?;
    let mut frame = Frame::default();
    let mut heights = vec![];
    for density in [
        UiDensity::Compact,
        UiDensity::Standard,
        UiDensity::Comfortable,
    ] {
        theme.set_density(density);
        frame.draw(&mut root, &theme, 640., 800.);
        let child = &root.children()[0];
        heights.push(frame.boxes[&child.id()].height);
        assert_eq!(
            frame
                .text
                .iter()
                .find(|c| c.text == "Action")
                .map(|c| c.size_pt),
            Some(28)
        );
        assert_eq!(
            frame
                .text
                .iter()
                .find(|c| c.text == "Body")
                .map(|c| c.size_pt),
            Some(32)
        );
    }
    assert!(heights.windows(2).all(|p| p[0] < p[1]));
    Ok(())
}

#[test]
fn two_hundred_percent_fields_reserve_label_error_and_caret_geometry(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::js::events::DomEvent;
    let mut field =
        Md3TextField::new("Nome completo com rótulo suficientemente longo").with_value("Hamburg");
    field.set_error(Some(
        "Mensagem de validação extensa que precisa continuar legível".into(),
    ));
    let id = field.id();
    let mut root: Box<dyn Widget> = Box::new(field);
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.)?;
    let mut f = Frame::default();
    f.draw(&mut root, &theme, 240., 1800.);
    let rect = f.boxes[&id];
    let value = f
        .text
        .iter()
        .find(|c| c.text == "Hamburg")
        .ok_or("value")?
        .clone();
    // Input text is body-large (16), supporting text body-small (12).
    assert_eq!(value.size_pt, 32);
    let label = "Nome completo com rótulo suficientemente longo";
    let support: Vec<_> = f
        .text
        .iter()
        // The label is one line, cut with an ellipsis (IMM-V9).
        .filter(|c| c.size_pt == 24 && !label.starts_with(c.text.trim().trim_end_matches('…')))
        .collect();
    assert!(!support.is_empty());
    assert!(support
        .iter()
        .all(|c| c.baseline_y - c.size_pt as f32 > value.baseline_y));
    assert!(support
        .last()
        .is_some_and(|c| c.baseline_y <= rect.y + rect.height));
    assert!(f.text.iter().filter(|c| c.size_pt == 24).count() > 1);
    let prefix = iron_engine_ui::text::layout::TextLayout::shape("Ha", 32).width;
    root.handle_event(
        &DomEvent::click(value.x + prefix, value.baseline_y - 10.),
        rect,
    );
    let node = root.accessibility_node(rect).ok_or("semantics")?;
    let text = node.text.ok_or("accessible text")?;
    assert_eq!(text.focus, 2);
    let geometry = text.geometry.first().ok_or("metrics")?;
    assert!(
        (geometry.widths.iter().sum::<f32>()
            - iron_engine_ui::text::layout::TextLayout::shape("Hamburg", 32).width)
            .abs()
            < 0.01
    );
    Ok(())
}

#[test]
fn expanded_select_rows_and_editor_hit_testing_follow_scaled_glyphs(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::js::events::DomEvent;
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.)?;
    let select = Md3Select::new("Escolha", ["Primeiro", "Segundo"]);
    let id = select.id();
    let mut root: Box<dyn Widget> = Box::new(select);
    let mut f = Frame::default();
    f.draw(&mut root, &theme, 320., 1000.);
    let closed = f.boxes[&id];
    root.handle_event(&DomEvent::click(20., 20.), closed);
    f.draw(&mut root, &theme, 320., 1000.);
    let opened = f.boxes[&id];
    // The list floats on the overlay: the box stays the header.
    assert_eq!(opened.height, closed.height);
    let command = f
        .text
        .iter()
        .find(|c| c.text == "Segundo")
        .ok_or("option")?
        .clone();
    assert_eq!(command.size_pt, 28);
    root.handle_event(
        &DomEvent::click(command.x + 4., command.baseline_y - 10.),
        opened,
    );
    assert_eq!(
        root.accessibility_node(opened).and_then(|n| n.value),
        Some("Segundo".into())
    );
    let editor = Md3CodeEditor::from_text("abcdef\nsecond");
    let id = editor.id();
    let mut root: Box<dyn Widget> = Box::new(editor);
    f.draw(&mut root, &theme, 400., 600.);
    let code = f
        .text
        .iter()
        .find(|c| c.text == "abcdef")
        .ok_or("code")?
        .clone();
    assert_eq!(code.size_pt, 26);
    let x = code.x + iron_engine_ui::text::layout::TextLayout::shape("ab", 26).width;
    root.handle_event(&DomEvent::click(x, code.baseline_y - 13.), f.boxes[&id]);
    assert_eq!(
        root.accessibility_node(f.boxes[&id])
            .and_then(|n| n.text)
            .map(|t| t.focus),
        Some(2)
    );
    Ok(())
}

#[test]
fn modal_and_mdi_subtrees_inherit_metrics_on_first_layout() -> Result<(), Box<dyn std::error::Error>>
{
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.)?;
    theme.set_density(UiDensity::Comfortable);
    let modal = ModalController::default();
    modal.open();
    let mut root: Box<dyn Widget> = Box::new(Md3Modal::new(
        Md3Text::new("Base"),
        Md3TextField::new("Modal").with_value("modal-value"),
        modal,
    ));
    let mut f = Frame::default();
    f.draw(&mut root, &theme, 800., 600.);
    assert!(f
        .text
        .iter()
        .any(|c| c.text == "modal-value" && c.size_pt == 32));
    let mut root: Box<dyn Widget> = Box::new(
        Md3InternalWindow::new("Window", 0., 0., 500., 400.)
            .with_child(Md3TextField::new("MDI").with_value("mdi-value")),
    );
    f.draw(&mut root, &theme, 800., 600.);
    assert!(f
        .text
        .iter()
        .any(|c| c.text == "mdi-value" && c.size_pt == 32));
    Ok(())
}

#[test]
fn scaled_calendar_cells_keep_pointer_and_virtual_accessibility_in_agreement(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::js::events::DomEvent;
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.)?;
    for density in [
        UiDensity::Compact,
        UiDensity::Standard,
        UiDensity::Comfortable,
    ] {
        theme.set_density(density);
        let mut root: Box<dyn Widget> = Box::new(Md3DatePicker::new(2026, 10));
        let mut f = Frame::default();
        f.draw(&mut root, &theme, 320., 1600.);
        let r = f.boxes[&root.id()];
        assert!(r.height > 320.);
        let nodes = root.virtual_accessibility_nodes(r);
        // The title, previous, next, 7 weekday headers and 42 days.
        assert_eq!(nodes.len(), 52);
        let nodes = &nodes[nodes.len() - 42..];
        for index in [0, 12, 41] {
            let bounds = nodes[index].bounds;
            assert!(bounds.height >= 44.);
            root.handle_event(
                &DomEvent::click(
                    bounds.x + bounds.width * 0.5,
                    bounds.y + bounds.height * 0.5,
                ),
                r,
            );
            assert_eq!(
                root.accessibility_node(r).and_then(|node| node.value),
                nodes[index].label
            );
        }
        assert_eq!(
            nodes[6].bounds.y + nodes[6].bounds.height,
            nodes[7].bounds.y
        );
        assert!(f
            .text
            .iter()
            .filter(|c| c.text.parse::<u32>().is_ok())
            .all(|c| c.size_pt == 32)); // days in BodyLarge (16 sp × 2)
    }
    Ok(())
}

#[test]
fn scaled_picker_text_reflows_and_tonal_cells_remain_selectable(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::js::events::DomEvent;
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.)?;
    for width in [240., 320., 640.] {
        let picker = Md3ColorPicker::default();
        let first_hex = picker.palette()[0].0.clone();
        let mut root: Box<dyn Widget> = Box::new(picker);
        let mut f = Frame::default();
        f.draw(&mut root, &theme, width, 2200.);
        let r = f.boxes[&root.id()];
        let before = root.accessibility_node(r).and_then(|n| n.value);
        let hex = f.text.iter().find(|c| c.text == first_hex).ok_or("hex")?;
        assert_eq!(hex.size_pt, 22);
        assert!(hex.baseline_y <= r.y + r.height);
        root.handle_event(&DomEvent::click(hex.x + 4., hex.baseline_y - 8.), r);
        assert_ne!(root.accessibility_node(r).and_then(|n| n.value), before);
        let mut root: Box<dyn Widget> = Box::new(Md3TimePicker::default());
        f.draw(&mut root, &theme, width, 2200.);
        let r = f.boxes[&root.id()];
        assert!(r.height > 300.);
        // Time display in DisplayMedium (45 sp × 2).
        assert!(f.text.iter().any(|c| c.size_pt == 90));
        assert!(f
            .text
            .iter()
            .all(|c| c.baseline_y - c.size_pt as f32 >= r.y && c.baseline_y <= r.y + r.height));
    }
    Ok(())
}

#[test]
fn menus_and_tooltips_wrap_at_two_hundred_percent_without_changing_shortcut_columns(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::js::events::DomEvent;
    let metrics = UiMetrics::new(2., UiDensity::Standard)?;
    let mut menu = Md3ContextMenu::new(vec![
        Md3MenuItem::new("save", "Salvar todas as alterações").with_shortcut("Ctrl+S"),
        Md3MenuItem::new("close", "Fechar"),
    ]);
    menu.set_ui_metrics(metrics);
    menu.set_width(300.);
    menu.show(0., 0.);
    let first = menu.item_rect(0);
    let second = menu.item_rect(1);
    assert!(first.height > 60.);
    assert_eq!(first.y + first.height, second.y);
    let mut text = vec![];
    let rect = menu.bounds();
    menu.render_text(rect, rect, &ThemeManager::default(), &mut text);
    let shortcut = text.iter().find(|c| c.text == "Ctrl+S").ok_or("shortcut")?;
    assert_eq!(shortcut.size_pt, 28); // trailing text in LabelLarge
    for line in text
        .iter()
        .filter(|c| c.size_pt == 26 && c.baseline_y <= first.y + first.height)
    {
        assert!(line.clip_bounds[0] + line.clip_bounds[2] <= shortcut.x);
    }
    menu.handle_event(
        &DomEvent::click(second.x + 20., second.y + second.height * 0.5),
        rect,
    );
    assert_eq!(menu.take_selected().as_deref(), Some("close"));
    let mut tip = Md3Tooltip::new("Ajuda longa para a ação selecionada").with_max_width(180.);
    tip.set_ui_metrics(metrics);
    tip.show_at(0., 0.);
    assert!(tip.bounds().height > 40.);
    assert!(tip.bounds().width <= 180.);
    Ok(())
}

#[test]
fn scaled_navigation_and_chrome_keep_content_out_of_interactive_headers(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.)?;
    for width in [320., 700., 1000.] {
        let mut root: Box<dyn Widget> = Box::new(
            Md3AdaptiveScaffold::new(vec![
                NavigationItem::new("Documentos recentes", md3_icons::Md3IconPaths::HOME, true),
                NavigationItem::new("Configurações", md3_icons::Md3IconPaths::HOME, false),
            ])
            .with_content(Md3Text::new("Área central")),
        );
        let mut f = Frame::default();
        f.draw(&mut root, &theme, width, 800.);
        let content = f.boxes[&root.children()[0].id()];
        for c in f.text.iter().filter(|c| c.size_pt == 24) {
            assert!(c.baseline_y <= c.clip_bounds[1] + c.clip_bounds[3]);
            if width < 600. {
                assert!(content.y + content.height <= c.clip_bounds[1]);
            } else {
                assert!(content.x >= c.clip_bounds[0] + c.clip_bounds[2]);
            }
        }
    }
    let mut window = Md3InternalWindow::new("Título longo da janela", 0., 0., 320., 400.);
    window.layout(
        &mut LayoutEngine::new(),
        &CssContext::new(640., 800.).with_ui_metrics(theme.ui_metrics()),
    );
    let r = LayoutRect::new(0., 0., 320., 400.);
    let title = window.titlebar_rect(r);
    assert_eq!(title.height, 60.);
    assert!(window.close_btn_rect(title).y > 7.);
    let mut text = vec![];
    window.render_text(r, r, &theme, &mut text);
    assert_eq!(text[0].size_pt, 28);
    assert!(text[0].clip_bounds[0] + text[0].clip_bounds[2] <= window.minimize_btn_rect(title).x);
    Ok(())
}

#[test]
fn host_metrics_updates_are_idempotent_queued_and_preserve_root_state(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::window::app::host_job;
    use iron_engine_ui::window::WinitApp;
    let widget = Md3TextField::new("Nome").with_value("preservado");
    let id = widget.id();
    let mut app = WinitApp::new("metrics test", 640, 480).with_root(widget);
    let metrics = UiMetrics::new(2., UiDensity::Comfortable)?;
    assert!(!app.set_ui_metrics(UiMetrics::default()));
    assert!(!app.redraw_invalidated);
    app.main_handle()
        .post(host_job(move |app| {
            app.set_ui_metrics(metrics);
        }))
        .map_err(|_| "post")?;
    app.drain_pending_tasks();
    assert_eq!(app.theme_manager().ui_metrics(), metrics);
    assert!(app.redraw_invalidated);
    assert_eq!(app.root_widget().map(Widget::id), Some(id));
    app.redraw_invalidated = false;
    assert!(!app.set_ui_metrics(metrics));
    assert!(!app.redraw_invalidated);
    assert_eq!(
        app.root_widget()
            .and_then(|root| root.accessibility_node(LayoutRect::default()))
            .and_then(|node| node.value)
            .as_deref(),
        Some("preservado")
    );
    Ok(())
}

#[test]
fn docking_tabs_scale_chrome_and_close_the_visible_tab_with_shared_geometry(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_core::docking::{NodeIndex, PanelId};
    use iron_engine_ui::{
        docking::{DockTabGroup, TabAction},
        js::events::DomEvent,
    };
    let a = PanelId::new("a");
    let b = PanelId::new("b");
    let mut tabs = DockTabGroup::new(NodeIndex(1), vec![a.clone(), b.clone()]);
    tabs.set_title(a, "Título longo com emoji 👩‍💻 e acentos");
    tabs.layout(
        &mut LayoutEngine::new(),
        &CssContext::new(640., 480.).with_ui_metrics(UiMetrics::new(2., UiDensity::Standard)?),
    );
    let r = LayoutRect::new(0., 0., 640., 480.);
    let bar = tabs.tab_bar_rect(r);
    assert_eq!(bar.height, 56.);
    assert_eq!(tabs.content_rect(r).y, bar.height);
    let second = tabs.compute_tab_rect(1, bar);
    assert_eq!(second.width, 240.);
    let close = tabs.compute_close_rect(second);
    tabs.handle_event(&DomEvent::pointer_down(close.x + 4., close.y + 4., 0), r);
    assert_eq!(tabs.pending_action, Some(TabAction::Close(b)));
    let mut text = vec![];
    tabs.render_text(r, r, &ThemeManager::default(), &mut text);
    assert!(text.iter().any(|c| c.size_pt == 24));
    let title = &text[0];
    assert!(
        iron_engine_ui::text::layout::TextLayout::shape(&title.text, title.size_pt).width
            <= title.clip_bounds[2]
    );
    Ok(())
}

#[test]
fn modal_at_two_hundred_percent_reveals_offscreen_content_without_rebuilding_it(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut content = FlexContainer::col();
    content.style.gap_row = CssValue::Dp(12.);
    let mut last = WidgetId::next();
    for n in 0..12 {
        let b = Md3Button::new(format!("Ação {n}"), ButtonVariant::Filled);
        last = b.id();
        content.add_child(b);
    }
    let controller = ModalController::new();
    controller.open();
    let mut root: Box<dyn Widget> = Box::new(
        Md3Modal::new(Md3Text::new("Base"), content, controller).with_animated_reveal(false),
    );
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.)?;
    let mut f = Frame::default();
    f.draw(&mut root, &theme, 640., 480.);
    let before = f.boxes[&last];
    assert!(before.y > 480.);
    assert!(root.request_keyboard_reveal(last));
    f.draw(&mut root, &theme, 640., 480.);
    let after = f.boxes[&last];
    assert!(after.y < before.y);
    let hit = f.hits.iter().find(|hit| hit.id == last).ok_or("hit")?;
    assert!(hit.rect.intersect(hit.clip).height > 0.);
    Ok(())
}

#[test]
fn fractional_natural_width_does_not_wrap_a_button_or_chip_unnecessarily(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut theme = ThemeManager::default();
    for scale in [1., 1.25, 1.5, 2.] {
        theme.set_text_scale(scale)?;
        for label in ["Anterior", "Abrir diálogo", "Animações", "Salvar 👩‍💻"] {
            for mut root in [
                Box::new(Md3Button::new(label, ButtonVariant::Filled)) as Box<dyn Widget>,
                Box::new(Md3Chip::new(label)),
            ] {
                let mut f = Frame::default();
                f.draw(&mut root, &theme, 1000., 600.);
                let commands: Vec<_> = f.text.iter().filter(|c| !c.text.is_empty()).collect();
                assert_eq!(commands.len(), 1, "{label}, {scale}");
                assert_eq!(commands[0].text, label);
            }
        }
    }
    Ok(())
}

#[test]
fn minimized_mdi_chrome_in_workspace_updates_text_metrics_before_first_paint(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_core::docking::WorkspaceModel;
    use iron_engine_ui::docking::{DockWorkspaceView, PanelRegistry};
    let mut window = Md3InternalWindow::new("Janela minimizada", 10., 20., 380., 260.);
    window.is_minimized = true;
    let window_id = window.id();
    let mut root: Box<dyn Widget> = Box::new(
        DockWorkspaceView::new(WorkspaceModel::new(), PanelRegistry::new())
            .with_floating_window(window),
    );
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.)?;
    let mut f = Frame::default();
    f.draw(&mut root, &theme, 800., 600.);
    assert_eq!(f.boxes[&window_id].height, 60.);
    assert!(f
        .hits
        .iter()
        .any(|hit| hit.id == window_id && hit.rect.height == 60. && hit.clip.height == 60.));
    assert!(f
        .text
        .iter()
        .any(|c| c.text == "Janela minimizada" && c.size_pt == 28));
    theme.set_text_scale(1.)?;
    f.draw(&mut root, &theme, 800., 600.);
    assert_eq!(f.boxes[&window_id].height, 40.);
    Ok(())
}

#[test]
fn wrapped_time_period_has_its_own_hit_region_at_two_hundred_percent(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::js::events::DomEvent;
    let mut picker = Md3TimePicker::default();
    picker.layout(
        &mut LayoutEngine::new(),
        &CssContext::new(240., 1000.).with_ui_metrics(UiMetrics::new(2., UiDensity::Standard)?),
    );
    let rect = LayoutRect::new(0., 0., 240., 1000.);
    let digital = picker.digital_bounds(rect);
    let period = picker.period_bounds(rect).ok_or("period")?;
    assert!(period.y > digital.y);
    let initial = picker.is_pm;
    picker.handle_event(
        &DomEvent::click(digital.x + digital.width - 10., digital.y + 20.),
        rect,
    );
    assert_eq!(picker.is_pm, initial);
    picker.handle_event(&DomEvent::click(period.x + 4., period.y + 20.), rect);
    assert_ne!(picker.is_pm, initial);
    Ok(())
}

#[test]
fn wrapping_cache_matches_greedy_shaping_and_shares_the_payload_budget(
) -> Result<(), Box<dyn std::error::Error>> {
    use iron_engine_ui::text::layout::{wrap_lines, TextLayout};
    // Independent oracle of word wrapping properties instead of
    // the old greedy per-grapheme result (which split words mid-word).
    fn cjk(c: char) -> bool {
        matches!(c as u32, 0x3040..=0x30FF | 0x4E00..=0x9FFF | 0x1F300..=0x1FAFF)
    }
    fn check(text: &str, size: u32, width: f32) -> Vec<String> {
        let lines = wrap_lines(text, size, width);
        let w = |s: &str| TextLayout::shape(s.trim_end(), size).width;
        let mut index = 0;
        for paragraph in text.split('\n') {
            let mut joined = String::new();
            let start = index;
            while joined.len() < paragraph.len() || index == start {
                joined.push_str(&lines[index]);
                index += 1;
            }
            assert_eq!(joined, paragraph, "lines must rebuild the paragraph");
            let mine = &lines[start..index];
            for (i, line) in mine.iter().enumerate() {
                let single_word = !line.trim_end().contains(' ');
                assert!(
                    w(line) <= width.max(1.) + 0.5 || single_word,
                    "{line:?} exceeds {width}"
                );
                if let Some(next) = mine.get(i + 1) {
                    let (a, b) = (line.chars().last(), next.chars().next());
                    let at_space = a == Some(' ');
                    let ideographic = a.is_some_and(cjk) || b.is_some_and(cjk);
                    let next_word: String = next.chars().take_while(|c| *c != ' ').collect();
                    if !at_space && !ideographic && !line.contains(' ') {
                        // Mid-word break: only for a word wider than the line.
                        let word = format!("{line}{next_word}");
                        assert!(w(&word) > width.max(1.) - 0.5, "{word:?} split needlessly");
                    }
                    if at_space {
                        // Greedy: the next word did not fit on this line.
                        let candidate = format!("{line}{next_word}");
                        assert!(w(&candidate) > width.max(1.) - 0.5, "{candidate:?} fits");
                    }
                }
            }
        }
        assert_eq!(index, lines.len());
        lines
    }
    let corpus = [
        "Texto longo, café e\u{301} 👩‍💻",
        "אבג office 日本 · múltiplas linhas\n\nFim",
        "Ligatures ffi office e árabe: مرحبا",
        "configuração internacionalização acentuação",
    ];
    TextLayout::clear_cache();
    TextLayout::set_cache_budget(8 * 1024 * 1024)?;
    for text in corpus {
        for size in [14, 28] {
            for width in [1., 80., 160., 320.] {
                let expected = check(text, size, width);
                assert_eq!(wrap_lines(text, size, width), expected);
                TextLayout::reset_cache_stats();
                assert_eq!(wrap_lines(text, size, width), expected);
                assert_eq!(TextLayout::cache_stats().wrap_hits, 1);
                assert_eq!(TextLayout::cache_stats().misses, 0);
            }
        }
    }
    let revision = TextLayout::font_revision();
    TextLayout::set_cache_budget(1024)?;
    assert!(TextLayout::cache_stats().retained_bytes <= 1024);
    for width in 1..300 {
        wrap_lines("Palavra 👩‍💻 com acentos café", 28, width as f32);
    }
    let stats = TextLayout::cache_stats();
    assert!(stats.entries <= 512 && stats.wrap_entries <= 256 && stats.retained_bytes <= 1024);
    TextLayout::set_cache_budget(0)?;
    assert_eq!(TextLayout::cache_stats().entries, 0);
    assert_eq!(TextLayout::cache_stats().wrap_entries, 0);
    assert_eq!(TextLayout::cache_stats().retained_bytes, 0);
    assert_eq!(TextLayout::font_revision(), revision);
    TextLayout::set_cache_budget(8 * 1024 * 1024)?;
    TextLayout::clear_cache();
    if let Some(data) = md3_icons::MaterialSymbolStyle::Outlined.try_font_data() {
        wrap_lines("Fonte nova e wrap antigo", 28, 80.);
        assert!(TextLayout::cache_stats().wrap_entries > 0);
        TextLayout::add_fallback_font(std::sync::Arc::from(data), 0).map_err(|_| "font")?;
        assert_eq!(TextLayout::cache_stats().wrap_entries, 0);
        assert_eq!(TextLayout::cache_stats().retained_bytes, 0);
        assert_ne!(TextLayout::font_revision(), revision);
    }
    Ok(())
}
