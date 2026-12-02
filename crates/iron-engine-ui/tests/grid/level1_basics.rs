//! `Md3DataGrid` level 1 (typed columns, `RowProvider`, multi-column
//! sorting, `Md3Paginator`, selection, empty and loading states, APG
//! grid).
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use crate::support::grid::grid_mut;
use crate::support::grid::grid_of;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleSort, AccessibleToggled};
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnWidth, ListSelection, Md3DataGrid, Md3Paginator, Pagination,
    PaginatorPart, SortDirection, SortKey, VecRowProvider,
};

const ROWS: usize = 50_000;
const W: f32 = 900.0;
const H: f32 = 500.0;
const CITIES: [&str; 7] = [
    "Recife", "belém", "Curitiba", "Manaus", "Natal", "Aracaju", "Salvador",
];

fn value_of(i: usize) -> f64 {
    // Deterministic, unordered.
    ((i as u64).wrapping_mul(2_654_435_761) % 100_000) as f64 / 100.0
}

fn provider(rows: usize) -> VecRowProvider {
    let data = (0..rows)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("Cliente {i}")),
                CellValue::Text(CITIES[i % CITIES.len()].to_string()),
                CellValue::Number(value_of(i)),
            ]
        })
        .collect();
    VecRowProvider::new(["id", "nome", "cidade", "valor"], data)
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("id", "Código")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(110.0)),
        Column::new("nome", "Nome").with_sortable(true),
        Column::new("cidade", "Cidade")
            .with_sortable(true)
            .with_width(ColumnWidth::Auto),
        Column::new("valor", "Valor")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(140.0)),
    ]
}

fn grid(rows: usize) -> Md3DataGrid {
    Md3DataGrid::new(columns(), provider(rows))
        .with_label("Clientes")
        .with_height(H)
}

fn key_mod(code: KeyCode, shift: bool, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code.vk(),
        shift,
        ctrl,
        alt: false,
    })
}

fn draw(root: &mut Box<dyn Widget>) -> Frame {
    Frame::draw(root, W, H)
}

/// Rows of the body that fit the viewport, plus one partially visible.
fn visible_bound(root: &dyn Widget) -> Result<usize, String> {
    let body = grid_of(root)?.body().ok_or("body")?;
    Ok((body.viewport().height / 52.0).ceil() as usize + 1)
}

fn node_bound(root: &dyn Widget, total_cols: usize) -> Result<usize, String> {
    // Grid + headers + (row + cells) per visible row, plus the focused row
    // and the paginator (node, five parts, range text).
    Ok(1 + total_cols + (visible_bound(root)? + 1) * (1 + total_cols) + 7)
}

#[test]
fn fifty_thousand_rows_sort_without_nodes_beyond_the_visible() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(ROWS));
    let frame = draw(&mut root);
    let before = A11yQuery::of_frame(root.as_ref(), &frame);
    before.assert_tree_valid()?;
    let boxes_before = frame.boxes.len();
    let built = grid_of(root.as_ref())?.body().ok_or("body")?.build_count();
    let mounted = grid_of(root.as_ref())?
        .body()
        .ok_or("body")?
        .mounted_count();

    // Click the "Valor" header: ascending.
    let rect = frame.boxes.get(&root.id()).copied().ok_or("grid box")?;
    let header_y = rect.y + 20.0;
    let amount_x = rect.x + rect.width - 40.0;
    let id = root.id();
    root.dispatch_event_to_target(id, &DomEvent::click(amount_x, header_y), rect);
    let g = grid_of(root.as_ref())?;
    assert_eq!(
        g.sort_keys(),
        vec![SortKey {
            column: "valor".into(),
            direction: SortDirection::Ascending
        }]
    );
    let micros = g.last_sort_micros();
    let first: Vec<f64> = (0..50).filter_map(|v| g.row_at(v)).map(value_of).collect();
    assert!(first.windows(2).all(|w| w[0] <= w[1]), "ascending");
    let frame = draw(&mut root);
    let g = grid_of(root.as_ref())?;
    let body = g.body().ok_or("body")?;
    // The window was rebuilt once at most: no rows beyond the visible ones.
    assert!(body.build_count() - built <= mounted as u64);
    assert_eq!(body.mounted_count(), mounted);
    assert_eq!(frame.boxes.len(), boxes_before, "same layout boxes");
    let after = A11yQuery::of_frame(root.as_ref(), &frame);
    after.assert_tree_valid()?;
    let bound = node_bound(root.as_ref(), 4)?;
    eprintln!(
        "{ROWS} rows sorted in {:.1} ms; {} rows mounted, {} accessibility nodes (before {}), {} boxes",
        micros as f64 / 1000.0,
        mounted,
        after.tree.node_count(),
        before.tree.node_count(),
        frame.boxes.len()
    );
    assert!(
        after.tree.node_count() <= bound,
        "{} > {bound}",
        after.tree.node_count()
    );
    assert_eq!(after.tree.node_count(), before.tree.node_count());
    let header = after
        .by_role(AccessibilityRole::ColumnHeader)
        .into_iter()
        .find(|n| n.label.as_deref() == Some("Valor"))
        .ok_or("Valor header")?;
    assert_eq!(header.sort, Some(AccessibleSort::Ascending));

    // Click again: descending; the arrow spring settles and the grid idles.
    root.dispatch_event_to_target(id, &DomEvent::click(amount_x, header_y), rect);
    let g = grid_of(root.as_ref())?;
    let first: Vec<f64> = (0..50).filter_map(|v| g.row_at(v)).map(value_of).collect();
    assert!(first.windows(2).all(|w| w[0] >= w[1]), "descending");
    assert!(root.tick(FRAME), "the sort arrow rotates");
    assert_idle(root.as_mut(), rect)?;

    // Shift+click "Cidade" adds a second key; ties in value keep city order.
    grid_mut(&mut root)?.set_sort(vec![SortKey {
        column: "cidade".into(),
        direction: SortDirection::Ascending,
    }]);
    let shift_click = DomEvent::click(rect.x + 20.0, header_y).with_modifiers(false, true, false);
    root.dispatch_event_to_target(id, &shift_click, rect);
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.sort_keys().len(), 2);
    assert_eq!(g.sort_keys()[1].column, "id");
    // Cities are compared without case ("belém" between Aracaju and Curitiba);
    // inside a city, ids ascend.
    let rows: Vec<usize> = (0..200).filter_map(|v| g.row_at(v)).collect();
    assert!(rows.iter().all(|r| r % CITIES.len() == 5), "Aracaju first");
    assert!(rows.windows(2).all(|w| w[0] < w[1]));
    Ok(())
}

#[test]
fn apg_cell_navigation_and_enter_sorts() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(ROWS));
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    let send = |root: &mut Box<dyn Widget>, e: DomEvent| {
        root.dispatch_event_to_target(id, &e, rect);
    };
    let at = |root: &dyn Widget| grid_of(root).map(|g| g.focus_cell());
    send(&mut root, DomEvent::new(DomEventKind::Focus));
    assert_eq!(at(root.as_ref())?, (1, 0));
    send(&mut root, key(KeyCode::ArrowRight.vk()));
    send(&mut root, key(KeyCode::ArrowDown.vk()));
    assert_eq!(at(root.as_ref())?, (2, 1));
    send(&mut root, key(KeyCode::End.vk()));
    assert_eq!(at(root.as_ref())?, (2, 3), "End stays in the row");
    send(&mut root, key(KeyCode::Home.vk()));
    assert_eq!(at(root.as_ref())?, (2, 0));
    let page = (grid_of(root.as_ref())?
        .body()
        .ok_or("body")?
        .viewport()
        .height
        / 52.0)
        .floor() as usize;
    send(&mut root, key(KeyCode::PageDown.vk()));
    assert_eq!(at(root.as_ref())?, (2 + page, 0));
    send(&mut root, key_mod(KeyCode::End, false, true));
    assert_eq!(at(root.as_ref())?, (ROWS, 3));
    let body = grid_of(root.as_ref())?.body().ok_or("body")?;
    assert!(body.mounted_range().contains(&(ROWS - 1)));
    send(&mut root, key_mod(KeyCode::Home, false, true));
    assert_eq!(at(root.as_ref())?, (0, 0));
    // Enter on the "Nome" header sorts; again reverses.
    send(&mut root, key(KeyCode::ArrowRight.vk()));
    send(&mut root, key(KeyCode::Enter.vk()));
    assert_eq!(
        grid_of(root.as_ref())?.sort_keys()[0].direction,
        SortDirection::Ascending
    );
    send(&mut root, key(KeyCode::Enter.vk()));
    assert_eq!(
        grid_of(root.as_ref())?.sort_keys()[0].direction,
        SortDirection::Descending
    );
    // Down leaves the header row into the data.
    send(&mut root, key(KeyCode::ArrowDown.vk()));
    assert_eq!(at(root.as_ref())?, (1, 1));
    Ok(())
}

#[test]
fn screen_reader_sees_indexes_sort_and_row_count() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(ROWS).with_selection(ListSelection::Multi));
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowRight.vk()), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowRight.vk()), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowDown.vk()), rect);
    let frame = draw(&mut root);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    let grid_node = a11y.by_role(AccessibilityRole::Grid);
    let grid_node = grid_node.iter().find(|n| n.id == id).ok_or("grid node")?;
    assert_eq!(grid_node.description.as_deref(), Some("50,000 rows"));
    assert!(grid_node.multiselectable);
    let headers = a11y.by_role(AccessibilityRole::ColumnHeader);
    assert_eq!(headers.len(), 5, "checkbox + four columns");
    assert!(headers
        .iter()
        .any(|h| h.column_index == Some(0) && h.toggled == Some(AccessibleToggled::False)));
    let active = a11y.active_descendant_of(id).ok_or("active cell")?;
    assert_eq!(active.role, AccessibilityRole::GridCell);
    assert_eq!((active.row_index, active.column_index), (Some(2), Some(2)));
    assert_eq!(active.label.as_deref(), Some("Cliente 1"));
    let rows = a11y.by_role(AccessibilityRole::Row);
    assert!(rows.iter().any(|r| r.row_index == Some(1)));
    let cell = a11y
        .by_role(AccessibilityRole::GridCell)
        .into_iter()
        .find(|c| c.row_index == Some(1) && c.column_index == Some(4))
        .ok_or("value cell")?;
    assert_eq!(cell.label.as_deref(), Some("0"));
    // Integers use the locale grouping.
    let id_cell = a11y
        .by_role(AccessibilityRole::GridCell)
        .into_iter()
        .any(|c| c.label.as_deref() == Some("1"));
    assert!(id_cell);
    Ok(())
}

#[test]
fn paginator_drives_the_page_and_reads_the_range() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(ROWS).with_pagination(25, [10, 25, 50]));
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.page_range(), 0..25);
    let p = g.paginator().ok_or("paginator")?;
    assert_eq!(p.range_text(), "1–25 of 50,000 rows");
    assert!(frame.text.iter().any(|t| t.text == "1–25 of 50,000 rows"));
    let pid = p.id();
    let send = |root: &mut Box<dyn Widget>, e: DomEvent| {
        root.dispatch_event_to_target(pid, &e, rect);
    };
    send(&mut root, DomEvent::new(DomEventKind::Focus));
    assert_eq!(
        grid_of(root.as_ref())?
            .paginator()
            .ok_or("p")?
            .focused_part(),
        PaginatorPart::Next
    );
    send(&mut root, key(KeyCode::Enter.vk()));
    assert_eq!(grid_of(root.as_ref())?.page_range(), 25..50);
    send(&mut root, key(KeyCode::ArrowRight.vk()));
    send(&mut root, key(KeyCode::Enter.vk()));
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.page_range(), 49_975..50_000);
    assert_eq!(
        g.paginator().ok_or("p")?.range_text(),
        "49,976–50,000 of 50,000 rows"
    );
    // Last page: next/last disabled, focus falls back to an enabled part.
    let frame = draw(&mut root);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    let next = a11y.by_label("Next page").ok_or("next")?;
    assert!(next.is_disabled);
    // Home goes to the size selector; Enter cycles 25 -> 50 keeping the first row.
    send(&mut root, key(KeyCode::Home.vk()));
    send(&mut root, key(KeyCode::Enter.vk()));
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.paginator().ok_or("p")?.pagination().page_size(), 50);
    assert_eq!(g.page_range(), 49_950..50_000);
    let body = g.body().ok_or("body")?;
    assert_eq!(body.len(), 50);
    // Plural: one row.
    let single = Md3Paginator::new(Pagination::new(10, 1));
    assert_eq!(single.range_text(), "1–1 of 1 row");
    Ok(())
}

#[test]
fn checkbox_selection_with_tri_state_select_all() -> Result<(), String> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    let mut root: Box<dyn Widget> = Box::new(
        grid(100)
            .with_selection(ListSelection::Multi)
            .with_pagination(10, [10])
            .with_on_selection_change(move |k| sink.borrow_mut().push(k.len())),
    );
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::Space.vk()), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowDown.vk()), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::Space.vk()), rect);
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.selected_keys(), vec![0, 1]);
    assert_eq!(g.select_all_state(), AccessibleToggled::Mixed);
    // Ctrl+Home and Enter on the select-all header: whole page.
    root.dispatch_event_to_target(id, &key_mod(KeyCode::Home, false, true), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::Enter.vk()), rect);
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.selected_keys().len(), 10);
    assert_eq!(g.select_all_state(), AccessibleToggled::True);
    // Selection follows keys through a sort.
    grid_mut(&mut root)?.set_sort(vec![SortKey {
        column: "id".into(),
        direction: SortDirection::Descending,
    }]);
    let g = grid_of(root.as_ref())?;
    assert_eq!(
        g.select_all_state(),
        AccessibleToggled::False,
        "page now shows 99..90"
    );
    assert_eq!(g.selected_keys().len(), 10);
    // Clicking a checkbox toggles that row.
    let frame = draw(&mut root);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    let check = a11y
        .by_role(AccessibilityRole::GridCell)
        .into_iter()
        .find(|c| c.row_index == Some(1) && c.column_index == Some(0))
        .ok_or("checkbox cell")?;
    let (x, y) = center(check.bounds);
    root.dispatch_event_to_target(id, &DomEvent::click(x, y), rect);
    let g = grid_of(root.as_ref())?;
    assert!(g.selected_keys().contains(&99));
    assert_eq!(seen.borrow().last().copied(), Some(11));
    Ok(())
}

#[test]
fn empty_loading_and_custom_cells() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(0));
    let frame = draw(&mut root);
    assert!(grid_of(root.as_ref())?.is_showing_empty());
    assert!(frame.text.iter().any(|t| t.text == "No records"));

    let mut root: Box<dyn Widget> = Box::new(grid(20).with_loading(true));
    let frame = draw(&mut root);
    assert!(grid_of(root.as_ref())?.is_loading());
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    assert!(a11y.by_role(AccessibilityRole::Grid).iter().any(|g| g.busy));
    assert!(a11y.by_role(AccessibilityRole::GridCell).is_empty());
    grid_mut(&mut root)?.set_loading(false);
    let frame = draw(&mut root);
    assert!(!grid_of(root.as_ref())?.is_loading());
    assert!(frame.text.iter().any(|t| t.text == "Cliente 0"));

    // Lazy provider: rows arrive later.
    let mut root: Box<dyn Widget> = Box::new(Md3DataGrid::new(
        columns(),
        VecRowProvider::new(["id", "nome", "cidade", "valor"], vec![]).with_loading(true),
    ));
    draw(&mut root);
    assert!(grid_of(root.as_ref())?.is_loading());
    grid_mut(&mut root)?.update_provider(|_| ());
    assert!(grid_of(root.as_ref())?.is_loading(), "still loading");

    // A column with its own widget.
    let mut cols = columns();
    cols.push(
        Column::new("acao", "Ação").with_cell(|row| Box::new(Md3Text::new(format!("Abrir {row}")))),
    );
    let mut root: Box<dyn Widget> = Box::new(Md3DataGrid::new(cols, provider(30)).with_height(H));
    let frame = draw(&mut root);
    assert!(frame.text.iter().any(|t| t.text == "Abrir 0"));
    Ok(())
}

#[test]
fn metrics_matrix_and_idle() -> Result<(), String> {
    for case in matrix() {
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(case.metrics);
        let mut root: Box<dyn Widget> = Box::new(
            grid(ROWS)
                .with_selection(ListSelection::Multi)
                .with_pagination(100, [50, 100]),
        );
        Frame::draw_with(&mut root, W, H, &theme);
        let frame = Frame::draw_with(&mut root, W, H, &theme);
        let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
        a11y.assert_tree_valid()?;
        assert!(
            frame.text.iter().any(|t| t.text == "Código"),
            "{case:?}: header"
        );
        let bound = node_bound(root.as_ref(), 5)?;
        assert!(
            a11y.tree.node_count() <= bound,
            "{case:?}: {} > {bound}",
            a11y.tree.node_count()
        );
        let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
        let ids = WidgetId::allocated();
        Frame::draw_with(&mut root, W, H, &theme);
        assert_eq!(
            WidgetId::allocated(),
            ids,
            "{case:?}: static frame mounts nothing"
        );
        assert_idle(root.as_mut(), rect)?;
    }
    Ok(())
}

/// `with_empty_state` shows an `Md3EmptyState` (title, text and
/// action) instead of the plain text; without it the text stays.
#[test]
fn empty_state_replaces_the_plain_text_only_when_asked() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(0).with_empty_state(|| {
        Md3EmptyState::new("Sem clientes")
            .with_variant(EmptyStateVariant::Inline)
            .with_text("Cadastre o primeiro.")
            .with_primary_action("Novo cliente", || {})
    }));
    let frame = draw(&mut root);
    assert!(grid_of(root.as_ref())?.is_showing_empty());
    let texts: Vec<&str> = frame.text.iter().map(|t| t.text.as_str()).collect();
    assert!(texts.contains(&"Sem clientes"), "{texts:?}");
    assert!(texts.contains(&"Novo cliente"), "{texts:?}");
    assert!(!texts.contains(&"No records"), "{texts:?}");
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    assert!(a11y
        .by_role(AccessibilityRole::Status)
        .iter()
        .any(|n| n.label.as_deref() == Some("Sem clientes. Cadastre o primeiro.")));
    Ok(())
}

/// An empty cell (no value, or blank text) announces the localized
/// empty marker instead of nothing.
#[test]
fn empty_cells_have_a_spoken_name() -> Result<(), String> {
    let data = vec![
        vec![CellValue::Text("Ana".into()), CellValue::Empty],
        vec![CellValue::Text("Bia".into()), CellValue::Text("  ".into())],
    ];
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(
            vec![Column::new("nome", "Nome"), Column::new("nota", "Nota")],
            VecRowProvider::new(["nome", "nota"], data),
        )
        .with_label("Notas")
        .with_height(H),
    );
    let frame = draw(&mut root);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    let cells = a11y.by_role(AccessibilityRole::GridCell);
    assert!(!cells.is_empty());
    for cell in &cells {
        let label = cell.label.as_deref().unwrap_or("");
        assert!(!label.trim().is_empty(), "cell without a name: {cell:?}");
    }
    assert_eq!(
        cells
            .iter()
            .filter(|c| c.label.as_deref() == Some("(empty)"))
            .count(),
        2
    );
    Ok(())
}
