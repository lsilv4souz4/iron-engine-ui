//! Card view of the `Md3DataGrid`: view switching (API and bar), responsive
//! card grid, "label: value" content, column keyboard navigation,
//! selection shared with the table, sorting and pagination, responsive
//! mode (< 600 dp) and idle state.
#![cfg(feature = "components-data")]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::RefCell;
use std::rc::Rc;

use iron_components::widgets::data_grid::DataGridView;
use iron_components::widgets::{
    CellValue, Column, ListSelection, Md3DataGrid, SortDirection, SortKey, VecRowProvider,
};
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    layout_widget_tree_in, render_widget_tree, tick_child, RenderOutput, Widget,
};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};

fn grid(rows: usize) -> Md3DataGrid {
    let data = (0..rows)
        .map(|i| {
            vec![
                CellValue::Text(format!("Customer {i:03}")),
                CellValue::Text(if i % 2 == 0 { "Recife" } else { "Belém" }.into()),
                CellValue::Integer(i as i64),
            ]
        })
        .collect();
    let provider = VecRowProvider::new(["nome", "cidade", "id"], data);
    let columns = vec![
        Column::new("nome", "Name").with_sortable(true),
        Column::new("cidade", "City"),
        Column::new("id", "Code").with_sortable(true),
    ];
    Md3DataGrid::new(columns, provider).with_label("Customers")
}

type R = Result<(), String>;

struct Harness {
    root: Box<dyn Widget>,
    engine: LayoutEngine,
    w: f32,
    h: f32,
    theme: ThemeManager,
}

impl Harness {
    fn new(grid: Md3DataGrid, w: f32, h: f32) -> Self {
        let mut harness = Self {
            root: Box::new(grid),
            engine: LayoutEngine::new(),
            w,
            h,
            theme: ThemeManager::default(),
        };
        harness.layout();
        harness
    }
    fn layout(&mut self) {
        let ctx = CssContext::new(self.w, self.h);
        layout_widget_tree_in(&mut self.root, &mut self.engine, &ctx, self.w, self.h, true);
    }
    /// A whole frame (layout and paint), as the host does; returns the text
    /// drawn.
    fn frame(&mut self) -> Vec<String> {
        self.frame_full()
            .1
            .iter()
            .map(|t| t.text.to_string())
            .collect()
    }
    fn frame_full(
        &mut self,
    ) -> (
        Vec<iron_engine_core::scene::instance::GpuPrimitiveInstance>,
        Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let mut out = (Vec::new(), Vec::new());
        for _ in 0..2 {
            out = self.frame_once();
        }
        out
    }
    fn frame_once(
        &mut self,
    ) -> (
        Vec<iron_engine_core::scene::instance::GpuPrimitiveInstance>,
        Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let (mut prims, mut text) = (Vec::new(), Vec::new());
        render_widget_tree(
            &mut self.root,
            &mut self.engine,
            &CssContext::new(self.w, self.h),
            &self.theme,
            self.w,
            self.h,
            &mut RenderOutput::new(
                &mut prims,
                &mut text,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut LayoutBoxes::default(),
            ),
        );
        (prims, text)
    }
    fn grid(&mut self) -> Result<&mut Md3DataGrid, String> {
        self.root
            .as_any_mut()
            .downcast_mut::<Md3DataGrid>()
            .ok_or_else(|| "root is the grid".to_string())
    }
    fn rect(&self) -> LayoutRect {
        LayoutRect::new(0.0, 0.0, self.w, self.h)
    }
    fn key(&mut self, key: KeyCode, ctrl: bool) -> R {
        let event = DomEvent::new(DomEventKind::KeyDown {
            key_code: key.vk(),
            shift: false,
            ctrl,
            alt: false,
        });
        let rect = self.rect();
        self.grid()?.handle_event(&event, rect);
        self.layout();
        Ok(())
    }
    fn press(&mut self, target: iron_engine_core::core::widget::WidgetId) -> R {
        let rect = self.rect();
        let enter = DomEvent::new(DomEventKind::KeyDown {
            key_code: KeyCode::Enter.vk(),
            shift: false,
            ctrl: false,
            alt: false,
        });
        self.grid()?.dispatch_event_to_target(target, &enter, rect);
        self.layout();
        Ok(())
    }
}

#[test]
fn view_switches_through_the_api() -> R {
    let mut h = Harness::new(grid(10), 900.0, 600.0);
    assert_eq!(h.grid()?.view(), DataGridView::Table);
    h.grid()?.set_view(DataGridView::Cards);
    h.layout();
    assert_eq!(h.grid()?.view(), DataGridView::Cards);
    assert!(h.grid()?.mounted_card_count() > 0);
    h.grid()?.set_view(DataGridView::Table);
    h.layout();
    assert_eq!(h.grid()?.view(), DataGridView::Table);
    assert_eq!(h.grid()?.mounted_card_count(), 0);
    let builder = grid(3).with_view(DataGridView::Cards);
    assert_eq!(builder.view(), DataGridView::Cards);
    Ok(())
}

#[test]
fn toolbar_toggle_switches_the_view() -> R {
    let mut h = Harness::new(grid(10).with_view_toggle(true), 900.0, 600.0);
    let Some((_, cards)) = h.grid()?.view_toggle_ids() else {
        return Err("toggle buttons".into());
    };
    h.press(cards)?;
    assert_eq!(h.grid()?.view(), DataGridView::Cards);
    let Some((table, _)) = h.grid()?.view_toggle_ids() else {
        return Err("toggle buttons".into());
    };
    h.press(table)?;
    assert_eq!(h.grid()?.view(), DataGridView::Table);
    Ok(())
}

#[test]
fn card_columns_follow_the_width() -> R {
    for (w, cols) in [(900.0, 3), (600.0, 2), (420.0, 1)] {
        let mut h = Harness::new(grid(40).with_view(DataGridView::Cards), w, 600.0);
        assert_eq!(h.grid()?.card_columns(), cols, "width {w}");
        let mounted = h.grid()?.mounted_card_count();
        assert!(mounted > 0 && mounted < 40, "only visible cards: {mounted}");
        assert_eq!(mounted % cols, 0, "full lines at width {w}");
        // Cards sit side by side inside the grid width.
        let (Some(a), Some(b)) = (h.grid()?.card_rect(0), h.grid()?.card_rect(cols - 1)) else {
            return Err("card rects".into());
        };
        assert!((a.y - b.y).abs() < 0.5);
        assert!(b.x + b.width <= w + 0.5);
    }
    Ok(())
}

#[test]
fn card_shows_title_and_label_value_lines() -> R {
    let h = Harness::new(grid(5).with_view(DataGridView::Cards), 900.0, 600.0);
    let mut h = h;
    let Some((title, lines)) = h.grid()?.card_content(1) else {
        return Err("card 1".into());
    };
    assert_eq!(title, "Customer 001");
    assert_eq!(
        lines,
        vec![
            ("City".to_string(), "Belém".to_string()),
            ("Code".to_string(), h.grid()?.cell_text(1, 2)),
        ]
    );
    let custom = grid(5)
        .with_view(DataGridView::Cards)
        .with_card_title_column("cidade");
    let Some((title, lines)) = custom.card_content(0) else {
        return Err("card 0".into());
    };
    assert_eq!(title, "Recife");
    assert_eq!(lines.first().map(|l| l.0.as_str()), Some("Name"));
    // Drawn: the title and the "label: " prefix reach the text output.
    let drawn = h.frame();
    assert!(drawn.iter().any(|t| t == "Customer 001"), "{drawn:?}");
    assert!(drawn.iter().any(|t| t == "City: "), "{drawn:?}");
    Ok(())
}

#[test]
fn arrows_move_focus_by_column_count() -> R {
    let mut h = Harness::new(grid(20).with_view(DataGridView::Cards), 900.0, 600.0);
    assert_eq!(h.grid()?.card_columns(), 3);
    assert_eq!(h.grid()?.focused_card(), 0);
    h.key(KeyCode::ArrowDown, false)?;
    assert_eq!(h.grid()?.focused_card(), 3);
    h.key(KeyCode::ArrowRight, false)?;
    assert_eq!(h.grid()?.focused_card(), 4);
    h.key(KeyCode::ArrowUp, false)?;
    assert_eq!(h.grid()?.focused_card(), 1);
    h.key(KeyCode::ArrowLeft, false)?;
    assert_eq!(h.grid()?.focused_card(), 0);
    h.key(KeyCode::End, false)?;
    assert_eq!(h.grid()?.focused_card(), 19);
    h.key(KeyCode::ArrowDown, false)?;
    assert_eq!(h.grid()?.focused_card(), 19, "no line below");
    h.key(KeyCode::Home, false)?;
    assert_eq!(h.grid()?.focused_card(), 0);
    h.key(KeyCode::PageDown, false)?;
    assert!(h.grid()?.focused_card() >= 3);
    Ok(())
}

#[test]
fn enter_activates_the_focused_card() -> R {
    let hits = Rc::new(RefCell::new(Vec::new()));
    let sink = hits.clone();
    let g = grid(10)
        .with_view(DataGridView::Cards)
        .with_on_row_activate(move |row| sink.borrow_mut().push(row));
    let mut h = Harness::new(g, 900.0, 600.0);
    h.key(KeyCode::ArrowRight, false)?;
    h.key(KeyCode::Enter, false)?;
    assert_eq!(*hits.borrow(), vec![1]);
    Ok(())
}

#[test]
fn selection_toggles_in_cards_and_is_shared_with_the_table() -> R {
    let g = grid(10)
        .with_selection(ListSelection::Multi)
        .with_view(DataGridView::Cards);
    let mut h = Harness::new(g, 900.0, 600.0);
    h.key(KeyCode::ArrowRight, false)?;
    h.key(KeyCode::Space, false)?;
    h.key(KeyCode::ArrowRight, false)?;
    h.key(KeyCode::Space, false)?;
    let keys = h.grid()?.selected_keys();
    assert_eq!(keys.len(), 2);
    h.key(KeyCode::Space, false)?;
    assert_eq!(h.grid()?.selected_keys().len(), 1);
    let kept = h.grid()?.selected_keys();
    h.grid()?.set_view(DataGridView::Table);
    h.layout();
    assert_eq!(
        h.grid()?.selected_keys(),
        kept,
        "same selection in the table"
    );
    // Toggled in the table, seen by the cards.
    h.grid()?.toggle_row(5);
    h.grid()?.set_view(DataGridView::Cards);
    h.layout();
    assert_eq!(h.grid()?.selected_keys().len(), 2);
    // Focus follows the view switch.
    assert_eq!(h.grid()?.focused_card(), 2);
    Ok(())
}

#[test]
fn sort_and_pagination_apply_in_card_view() -> R {
    let g = grid(30)
        .with_pagination(10, [10, 20])
        .with_view(DataGridView::Cards);
    let mut h = Harness::new(g, 900.0, 600.0);
    assert_eq!(h.grid()?.page_range(), 0..10);
    h.grid()?.set_sort(vec![SortKey {
        column: "id".into(),
        direction: SortDirection::Descending,
    }]);
    h.layout();
    let first = h.grid()?.card_content(0).map(|c| c.0);
    assert_eq!(first.as_deref(), Some("Customer 029"));
    if let Some(p) = h.grid()?.paginator_mut() {
        p.set_page(1);
    }
    let Some(next) = h
        .grid()?
        .paginator()
        .map(|p| p.pagination().visible_range())
    else {
        return Err("paginator".into());
    };
    assert_eq!(next, 10..20);
    // The paginator is the second child in card view.
    assert!(h.grid()?.paginator().is_some());
    Ok(())
}

#[test]
fn responsive_mode_picks_cards_under_600_dp() -> R {
    let mut h = Harness::new(grid(10).with_responsive_cards(true), 420.0, 700.0);
    assert_eq!(h.grid()?.view(), DataGridView::Cards);
    assert_eq!(h.grid()?.requested_view(), DataGridView::Table);
    h.w = 1000.0;
    h.layout();
    assert_eq!(h.grid()?.view(), DataGridView::Table);
    // Off by default: a compact window keeps the table.
    let mut plain = Harness::new(grid(10), 420.0, 700.0);
    assert_eq!(plain.grid()?.view(), DataGridView::Table);
    Ok(())
}

#[test]
fn card_view_settles_idle() -> R {
    let g = grid(500)
        .with_selection(ListSelection::Multi)
        .with_view(DataGridView::Cards);
    let mut h = Harness::new(g, 900.0, 600.0);
    h.key(KeyCode::ArrowDown, false)?;
    h.key(KeyCode::Space, false)?;
    for _ in 0..240 {
        let active = tick_child(h.root.as_mut(), 0.016);
        h.frame();
        if !active && h.root.tick_idle() && h.root.layout_clean() {
            break;
        }
    }
    for _ in 0..30 {
        assert!(!tick_child(h.root.as_mut(), 0.016), "no animation at rest");
        h.frame();
        assert!(h.root.tick_idle(), "nothing scheduled at rest");
        assert!(h.root.layout_clean(), "layout retained at rest");
    }
    let mounted = h.grid()?.mounted_card_count();
    assert!(mounted < 60, "virtualized: {mounted} cards mounted");
    Ok(())
}

/// With the toolbar (the sort menu has no retained contract of its own, as
/// the column menus), nothing animates once settled.
#[test]
fn card_view_with_toolbar_stops_animating() -> R {
    let g = grid(100)
        .with_view_toggle(true)
        .with_view(DataGridView::Cards);
    let mut h = Harness::new(g, 900.0, 600.0);
    for _ in 0..60 {
        tick_child(h.root.as_mut(), 0.016);
        h.frame();
    }
    assert!(!tick_child(h.root.as_mut(), 0.016));
    assert!(h
        .root
        .children()
        .get(1)
        .is_some_and(|b| b.tick_idle() && b.layout_clean()));
    Ok(())
}

#[test]
fn cards_are_list_items_with_position_and_content_label() -> R {
    use iron_engine_core::core::accessibility::AccessibilityRole;
    let mut h = Harness::new(grid(12).with_view(DataGridView::Cards), 900.0, 600.0);
    let rect = h.rect();
    let Some(node) = h.grid()?.accessibility_node(rect) else {
        return Err("grid node".into());
    };
    assert_eq!(node.role, AccessibilityRole::List);
    let nodes = h.grid()?.virtual_accessibility_nodes(rect);
    let Some(second) = nodes.iter().find(|n| n.pos_in_set == Some(2)) else {
        return Err(format!("card 2 node: {nodes:?}"));
    };
    assert_eq!(second.role, AccessibilityRole::ListItem);
    assert_eq!(second.set_size, Some(12));
    assert_eq!(
        second.label.as_deref(),
        Some("Customer 001, City: Belém, Code: 1")
    );
    Ok(())
}

/// With the switch bar, the grid truly settles (no frames
/// with a still screen), in the table and in the cards.
#[test]
fn view_toggle_toolbar_settles_fully_idle() -> R {
    for view in [DataGridView::Table, DataGridView::Cards] {
        let g = grid(100).with_view_toggle(true).with_view(view);
        let mut h = Harness::new(g, 900.0, 600.0);
        for _ in 0..120 {
            tick_child(h.root.as_mut(), 0.016);
            h.frame();
        }
        for _ in 0..10 {
            assert!(!tick_child(h.root.as_mut(), 0.016), "{view:?}: tick");
            h.frame();
            // The "Sort" menu (cards only) also has retained layout and an
            // idle `tick`: the whole grid is skipped while the screen is still.
            assert!(h.root.tick_idle(), "{view:?}: tick_idle");
            assert!(h.root.layout_clean(), "{view:?}: layout_clean");
        }
    }
    Ok(())
}

/// Opening and closing the "Sort" menu wakes the `tick` (fade) and, once settled,
/// the grid returns to full rest, with the menu open and then closed.
#[test]
fn sort_menu_wakes_on_open_and_close_then_settles() -> R {
    let g = grid(100)
        .with_view_toggle(true)
        .with_view(DataGridView::Cards);
    let mut h = Harness::new(g, 900.0, 600.0);
    let settle = |h: &mut Harness| {
        for _ in 0..240 {
            let active = tick_child(h.root.as_mut(), 0.016);
            h.frame();
            if !active && h.root.tick_idle() && h.root.layout_clean() {
                return true;
            }
        }
        false
    };
    assert!(settle(&mut h), "settles before opening");
    let menu = h
        .root
        .children()
        .first()
        .and_then(|bar| bar.children().first().map(|m| m.id()))
        .ok_or("sort menu button")?;
    h.press(menu)?;
    assert!(!h.root.tick_idle(), "opening wakes the tick");
    assert!(settle(&mut h), "settles with the menu open");
    let open = |h: &Harness| {
        h.root
            .children()
            .first()
            .and_then(|bar| bar.children().first())
            .is_some_and(|m| m.has_open_popup())
    };
    assert!(open(&h), "menu open");
    let escape = DomEvent::new(DomEventKind::KeyDown {
        key_code: KeyCode::Escape.vk(),
        shift: false,
        ctrl: false,
        alt: false,
    });
    let rect = h.rect();
    h.grid()?.dispatch_event_to_target(menu, &escape, rect);
    h.layout();
    assert!(!h.root.tick_idle(), "closing wakes the tick");
    assert!(!open(&h), "menu closed");
    assert!(settle(&mut h), "settles after closing");
    Ok(())
}

/// Gallery configuration ("Customers"): the toolbar sits on top with both
/// buttons drawn, and the page rows are drawn below it, at 400 and 900 dp.
#[test]
fn toolbar_and_rows_render_with_the_gallery_configuration() -> R {
    for w in [400.0, 900.0] {
        let g = grid(60)
            .with_selection(ListSelection::Multi)
            .with_pagination(25, [10, 25, 50, 100])
            .with_view_toggle(true)
            .with_responsive_cards(true)
            .with_height(520.0);
        let mut h = Harness::new(g, w, 800.0);
        let (prims, text) = h.frame_full();
        let icons: Vec<f32> = text
            .iter()
            .filter(|t| {
                t.icon_path.is_some_and(|p| {
                    p.starts_with("M21 8H3V4h18v4") || p.starts_with("M3 3v8h8V3H3z")
                })
            })
            .map(|t| t.baseline_y)
            .collect();
        if icons.len() != 2 {
            return Err(format!("width {w}: toggle icons drawn {icons:?}"));
        }
        // The bar is on top: its icons above every row text.
        let rows: Vec<&iron_engine_core::core::widget::TextDrawCommand> = text
            .iter()
            .filter(|t| t.text.as_str().starts_with("Customer "))
            .collect();
        if rows.len() < 3 {
            return Err(format!("width {w}: rows drawn {}", rows.len()));
        }
        let top_icon = icons.iter().copied().fold(f32::MIN, f32::max);
        if !rows.iter().all(|t| t.baseline_y > top_icon) {
            return Err(format!("width {w}: bar is not above the rows"));
        }
        if prims.is_empty() {
            return Err("nothing painted".into());
        }
        let shown = h.grid()?.view();
        let expected = if w < 600.0 {
            DataGridView::Cards
        } else {
            DataGridView::Table
        };
        if shown != expected {
            return Err(format!("width {w}: view {shown:?}"));
        }
    }
    Ok(())
}
