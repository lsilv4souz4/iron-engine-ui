//! Data grid level 2 — resize (drag and keyboard, with
//! minimum and maximum), reorder, pinned columns in three bands synchronized
//! by pixel on horizontal scroll, per-column filters (text, numbers,
//! values, dates) combined with sorting and pagination, quick filter,
//! column menu and `ColumnState` through the own codec.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use crate::support::grid::grid_mut;
use crate::support::grid::grid_of;
use support::*;

use std::collections::BTreeSet;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleSort};
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::core::widget::find_widget;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnFilter, ColumnPin, ColumnState, ColumnWidth, FilterKind, Md3DataGrid,
    Md3MenuButton, Md3TextField, SortDirection, SortKey, TextMatch, VecRowProvider,
};
use md3_design::motion::CalendarDate;

const W: f32 = 900.0;
const H: f32 = 520.0;
const CITIES: [&str; 7] = [
    "Recife", "Belém", "Curitiba", "Manaus", "Natal", "Aracaju", "Salvador",
];
/// Extra columns (so the middle band exceeds the width).
const EXTRA: usize = 8;

fn value_of(i: usize) -> f64 {
    ((i as u64).wrapping_mul(2_654_435_761) % 100_000) as f64 / 100.0
}

fn date_of(i: usize) -> CalendarDate {
    CalendarDate::new(
        2020 + (i % 5) as i32,
        1 + (i % 12) as u8,
        1 + (i % 28) as u8,
    )
}

fn provider(rows: usize) -> VecRowProvider {
    let mut ids = vec![
        "id".to_string(),
        "nome".into(),
        "cidade".into(),
        "valor".into(),
        "data".into(),
    ];
    ids.extend((0..EXTRA).map(|k| format!("x{k}")));
    let data = (0..rows)
        .map(|i| {
            let mut row = vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("Cliente {i}")),
                CellValue::Text(CITIES[i % CITIES.len()].to_string()),
                CellValue::Number(value_of(i)),
                CellValue::Date(date_of(i)),
            ];
            row.extend((0..EXTRA).map(|k| CellValue::Integer((i * (k + 1)) as i64)));
            row
        })
        .collect();
    VecRowProvider::new(ids, data)
}

fn columns() -> Vec<Column> {
    let mut cols = vec![
        Column::new("id", "Código")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(100.0))
            .with_min_width(64.0)
            .with_max_width(300.0),
        Column::new("nome", "Nome")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(160.0))
            .with_filter(FilterKind::Text),
        Column::new("cidade", "Cidade")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(140.0))
            .with_filter(FilterKind::Values),
        Column::new("valor", "Valor")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(140.0))
            .with_filter(FilterKind::Number),
        Column::new("data", "Data")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(130.0))
            .with_filter(FilterKind::Date),
    ];
    cols.extend((0..EXTRA).map(|k| {
        Column::new(format!("x{k}"), format!("Extra {k}")).with_width(ColumnWidth::Fixed(120.0))
    }));
    cols
}

fn grid(rows: usize) -> Md3DataGrid {
    Md3DataGrid::new(columns(), provider(rows))
        .with_label("Clientes")
        .with_height(H)
}

fn key_mod(code: KeyCode, shift: bool, ctrl: bool, alt: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code.vk(),
        shift,
        ctrl,
        alt,
    })
}

fn draw(root: &mut Box<dyn Widget>) -> Frame {
    Frame::draw(root, W, H)
}

fn wheel(x: f32, y: f32, dx: f32, dy: f32, shift: bool) -> DomEvent {
    let mut e = DomEvent::new(DomEventKind::Wheel {
        delta_x: dx,
        delta_y: dy,
    })
    .with_modifiers(false, shift, false);
    e.client_x = x;
    e.client_y = y;
    e
}

/// Ids of the cell widgets of a row in bands (header or body
/// row): `[left, middle, right]`.
fn band_cells(line: &dyn Widget) -> [Vec<WidgetId>; 3] {
    let mut out: [Vec<WidgetId>; 3] = Default::default();
    // The virtual list wraps each mounted item.
    let mut line = line;
    while let [only] = line.children() {
        line = only.as_ref();
    }
    let bands = line.children();
    if let Some(left) = bands.first() {
        out[0] = left.children().iter().map(|c| c.id()).collect();
    }
    if let Some(inner) = bands.get(1).and_then(|b| b.children().first()) {
        out[1] = inner.children().iter().map(|c| c.id()).collect();
    }
    if let Some(right) = bands.get(2) {
        out[2] = right.children().iter().map(|c| c.id()).collect();
    }
    out
}

#[test]
fn resize_by_keyboard_and_drag_respects_min_and_max() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(200));
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    let send = |root: &mut Box<dyn Widget>, e: DomEvent| {
        root.dispatch_event_to_target(id, &e, rect);
    };
    send(&mut root, DomEvent::new(DomEventKind::Focus));
    send(&mut root, key(KeyCode::ArrowUp.vk()));
    assert_eq!(grid_of(root.as_ref())?.focus_cell(), (0, 0));
    send(&mut root, key_mod(KeyCode::ArrowRight, true, false, false));
    assert_eq!(grid_of(root.as_ref())?.column_width("id"), Some(116.0));
    for _ in 0..20 {
        send(&mut root, key_mod(KeyCode::ArrowLeft, true, false, false));
    }
    assert_eq!(
        grid_of(root.as_ref())?.column_width("id"),
        Some(64.0),
        "minimum width"
    );
    for _ in 0..40 {
        send(&mut root, key_mod(KeyCode::ArrowRight, true, false, false));
    }
    assert_eq!(
        grid_of(root.as_ref())?.column_width("id"),
        Some(300.0),
        "maximum width"
    );
    // Drag the right edge of "Nome" by +50 dp, then far to the left.
    draw(&mut root);
    let name_col = grid_of(root.as_ref())?.column_rect("nome").ok_or("nome")?;
    let edge = name_col.x + name_col.width;
    let y = name_col.y + name_col.height * 0.5;
    send(&mut root, DomEvent::pointer_down(edge, y, 0));
    assert_eq!(
        root.active_capture_widget(),
        Some(id),
        "the drag captures the pointer"
    );
    send(&mut root, DomEvent::pointer_move(edge + 50.0, y));
    send(&mut root, DomEvent::pointer_up(edge + 50.0, y, 0));
    send(&mut root, DomEvent::click(edge + 50.0, y));
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.column_width("nome"), Some(210.0));
    assert!(
        g.sort_keys().is_empty(),
        "the click after a drag does not sort"
    );
    draw(&mut root);
    let name_col = grid_of(root.as_ref())?.column_rect("nome").ok_or("nome")?;
    let edge = name_col.x + name_col.width;
    send(&mut root, DomEvent::pointer_down(edge, y, 0));
    send(&mut root, DomEvent::pointer_move(edge - 500.0, y));
    send(&mut root, DomEvent::pointer_up(edge - 500.0, y, 0));
    assert_eq!(
        grid_of(root.as_ref())?.column_width("nome"),
        Some(iron_engine_ui::widgets::COLUMN_MIN_DP)
    );
    // The rows follow the new widths: a body cell of "Nome" has the width.
    let frame = draw(&mut root);
    let g = grid_of(root.as_ref())?;
    let body = g.body().ok_or("body")?;
    let rows = body.children().first().ok_or("content")?.children();
    let row = rows.first().ok_or("row")?;
    let cells = band_cells(row.as_ref());
    let gc = g
        .visible_column_ids()
        .iter()
        .position(|c| c == "nome")
        .ok_or("gc")?;
    let cell = cells[1].get(gc).ok_or("cell")?;
    let r = frame.boxes.get(cell).ok_or("cell box")?;
    assert_eq!(r.width, iron_engine_ui::widgets::COLUMN_MIN_DP);
    Ok(())
}

#[test]
fn pinned_columns_stay_and_the_middle_scrolls_pixel_aligned() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(500));
    draw(&mut root);
    {
        let g = grid_mut(&mut root)?;
        g.set_column_pin("id", ColumnPin::Left);
        g.set_column_pin("valor", ColumnPin::Right);
    }
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let g = grid_of(root.as_ref())?;
    let ids = g.visible_column_ids();
    assert_eq!(ids.first().map(String::as_str), Some("id"));
    assert_eq!(ids.last().map(String::as_str), Some("valor"));
    // 100 + 140 pinned; the middle holds 160 + 140 + 130 + 8 * 120 = 1390.
    let (mid_x, mid_w) = g.middle_band();
    assert_eq!(mid_x, rect.x + 100.0);
    assert_eq!(mid_w, W - 100.0 - 140.0);
    assert_eq!(g.max_scroll_x(), 1390.0 - mid_w);
    let id_before = g.column_rect("id").ok_or("id")?;
    let amount_before = g.column_rect("valor").ok_or("valor")?;
    let name_before = g.column_rect("nome").ok_or("nome")?;
    assert_eq!(amount_before.x + amount_before.width, rect.x + W);

    // Shift+wheel scrolls the middle band only.
    let id = root.id();
    let y = rect.y + 100.0;
    root.dispatch_event_to_target(id, &wheel(rect.x + 400.0, y, 0.0, -137.0, true), rect);
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.scroll_x(), 137.0);
    let frame = draw(&mut root);
    let g = grid_of(root.as_ref())?;
    assert_eq!(
        g.column_rect("id"),
        Some(id_before),
        "left pin does not move"
    );
    assert_eq!(
        g.column_rect("valor"),
        Some(amount_before),
        "right pin does not move"
    );
    let name_col = g.column_rect("nome").ok_or("nome")?;
    assert_eq!(name_col.x, name_before.x - 137.0);

    // Header and every mounted row agree to the pixel, in every band.
    let header = root.children().first().ok_or("header")?;
    let head = band_cells(header.as_ref());
    let body = g.body().ok_or("body")?;
    assert!(body.mounted_count() > 3);
    for row in body.children().first().ok_or("content")?.children() {
        let cells = band_cells(row.as_ref());
        for band in 0..3 {
            assert_eq!(cells[band].len(), head[band].len());
            for (a, b) in head[band].iter().zip(&cells[band]) {
                let (ha, rb) = (
                    frame.boxes.get(a).ok_or("header cell")?,
                    frame.boxes.get(b).ok_or("row cell")?,
                );
                assert_eq!((ha.x, ha.width), (rb.x, rb.width), "band {band}");
            }
        }
    }
    // The header cell boxes match the grid's column rectangles.
    let name_gc = g
        .visible_column_ids()
        .iter()
        .position(|c| c == "nome")
        .ok_or("gc")?;
    let name_box = frame.boxes.get(&head[1][name_gc - 1]).ok_or("box")?;
    assert_eq!(name_box.x, name_col.x);

    // Horizontal wheel, the limits, and keyboard focus brings a column in.
    root.dispatch_event_to_target(id, &wheel(rect.x + 400.0, y, -10_000.0, 0.0, false), rect);
    let max = grid_of(root.as_ref())?.max_scroll_x();
    assert_eq!(grid_of(root.as_ref())?.scroll_x(), max);
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::Home.vk()), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowRight.vk()), rect);
    assert_eq!(
        grid_of(root.as_ref())?.scroll_x(),
        0.0,
        "Nome scrolled into view"
    );
    // Pinned text never draws over the middle band: the middle clip ends
    // where the right band starts.
    let frame = draw(&mut root);
    let g = grid_of(root.as_ref())?;
    let (mx, mw) = g.middle_band();
    for t in frame.text.iter().filter(|t| t.text.starts_with("Extra")) {
        let clip = t.clip_bounds;
        assert!(clip[0] >= mx - 0.01 && clip[0] + clip[2] <= mx + mw + 0.01);
    }
    assert_idle(root.as_mut(), rect)?;
    Ok(())
}

#[test]
fn filters_combine_with_sort_and_pagination() -> Result<(), String> {
    let rows = 50_000;
    let mut root: Box<dyn Widget> = Box::new(grid(rows).with_pagination(25, [25, 50]));
    draw(&mut root);
    let g = grid_mut(&mut root)?;
    g.set_filter(
        "cidade",
        Some(ColumnFilter::Values(BTreeSet::from(["Recife".to_string()]))),
    );
    let recife = rows.div_ceil(CITIES.len());
    assert_eq!(g.visible_row_count(), recife);
    assert_eq!(
        g.filter_count_text(),
        "7,143 of 50,000 rows",
        "announced count"
    );
    let p = g.paginator().ok_or("paginator")?;
    assert_eq!(p.range_text(), "1–25 of 7,143 rows");
    g.set_sort(vec![SortKey {
        column: "valor".into(),
        direction: SortDirection::Descending,
    }]);
    let page: Vec<usize> = (0..25).filter_map(|v| g.row_at(v)).collect();
    assert_eq!(page.len(), 25);
    assert!(page.iter().all(|r| r % CITIES.len() == 0), "only Recife");
    let values: Vec<f64> = page.iter().map(|r| value_of(*r)).collect();
    assert!(values.windows(2).all(|w| w[0] >= w[1]), "descending");
    // A second filter narrows further (number range), AND semantics.
    g.set_filter(
        "valor",
        Some(ColumnFilter::NumberRange {
            min: Some(100.0),
            max: Some(200.0),
        }),
    );
    let n = g.visible_row_count();
    assert!(n > 0 && n < recife);
    for v in 0..g.page_range().len() {
        let r = g.row_at(v).ok_or("row")?;
        assert!(r % CITIES.len() == 0 && (100.0..=200.0).contains(&value_of(r)));
    }
    // Text "equals" and date range.
    g.clear_filters();
    assert_eq!(g.visible_row_count(), rows);
    g.set_filter(
        "nome",
        Some(ColumnFilter::Text {
            mode: TextMatch::Equals,
            value: "cliente 42".into(),
        }),
    );
    assert_eq!(g.visible_row_count(), 1);
    assert_eq!(g.row_at(0), Some(42));
    g.set_filter(
        "nome",
        Some(ColumnFilter::Text {
            mode: TextMatch::Contains,
            value: "".into(),
        }),
    );
    assert!(
        g.filter("nome").is_none(),
        "an empty text filter is dropped"
    );
    g.set_filter(
        "data",
        Some(ColumnFilter::DateRange {
            from: Some(CalendarDate::new(2024, 1, 1)),
            to: None,
        }),
    );
    assert_eq!(g.visible_row_count(), rows / 5);
    // Filtering to nothing shows the empty state, and back.
    g.set_filter(
        "nome",
        Some(ColumnFilter::Text {
            mode: TextMatch::Equals,
            value: "ninguém".into(),
        }),
    );
    assert!(g.is_showing_empty());
    g.clear_filters();
    assert!(!g.is_showing_empty());
    Ok(())
}

#[test]
fn quick_filter_row_and_column_menu() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(grid(1000).with_column_menu(true).with_quick_filter(true));
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    // The quick filter field of "Nome" (the second content row).
    let quick = root.children().get(1).ok_or("quick row")?;
    let cells = band_cells(quick.as_ref());
    let g = grid_of(root.as_ref())?;
    let gc = g
        .visible_column_ids()
        .iter()
        .position(|c| c == "nome")
        .ok_or("gc")?;
    let cell_id = *cells[1].get(gc).ok_or("cell")?;
    let field_id = {
        let cell = find_widget(quick.as_ref(), cell_id).ok_or("cell widget")?;
        cell.children().first().ok_or("field")?.id()
    };
    assert!(find_widget(root.as_ref(), field_id)
        .and_then(|w| w.as_any().downcast_ref::<Md3TextField>())
        .is_some());
    root.dispatch_event_to_target(field_id, &DomEvent::new(DomEventKind::Focus), rect);
    for e in KeyDsl::type_text("ente 99") {
        root.dispatch_event_to_target(field_id, &e, rect);
    }
    let g = grid_of(root.as_ref())?;
    assert_eq!(
        g.filter("nome"),
        Some(&ColumnFilter::Text {
            mode: TextMatch::Contains,
            value: "ente 99".into()
        })
    );
    // "Cliente 99" and "Cliente 990".."Cliente 999".
    assert_eq!(g.visible_row_count(), 11);

    // Alt+Down on a header opens that column's menu.
    let id = root.id();
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    root.dispatch_event_to_target(id, &key_mod(KeyCode::Home, false, true, false), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowRight.vk()), rect);
    draw(&mut root);
    root.dispatch_event_to_target(id, &key_mod(KeyCode::ArrowDown, false, false, true), rect);
    let header = root.children().first().ok_or("header")?;
    let mut open = Vec::new();
    collect_menus(header.as_ref(), &mut open);
    assert_eq!(open.iter().filter(|(_, o)| *o).count(), 1, "one menu open");
    // The menus are in the semantic tree with a real name.
    let frame = draw(&mut root);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    assert!(a11y.by_label("Options for column Nome").is_some());

    // Menu commands: pin, hide and show all, through the public API that
    // the menu items call, and the filter popover.
    let g = grid_mut(&mut root)?;
    g.set_column_hidden("cidade", true);
    assert!(!g.visible_column_ids().contains(&"cidade".to_string()));
    g.open_filter("valor");
    assert_eq!(g.filter_popover_column().as_deref(), Some("valor"));
    Ok(())
}

fn collect_menus(w: &dyn Widget, out: &mut Vec<(WidgetId, bool)>) {
    if let Some(m) = w.as_any().downcast_ref::<Md3MenuButton>() {
        out.push((m.id(), m.is_open()));
        return;
    }
    for c in w.children() {
        collect_menus(c.as_ref(), out);
    }
}

#[test]
fn reorder_by_drag_and_keyboard_stays_in_the_band() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(100));
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    let order = |root: &dyn Widget| grid_of(root).map(|g| g.visible_column_ids()[..4].to_vec());
    assert_eq!(order(root.as_ref())?, ["id", "nome", "cidade", "valor"]);
    // Drag "Código" past the middle of "Cidade".
    let g = grid_of(root.as_ref())?;
    let code = g.column_rect("id").ok_or("id")?;
    let city = g.column_rect("cidade").ok_or("cidade")?;
    let y = code.y + code.height * 0.5;
    let x0 = code.x + 30.0;
    root.dispatch_event_to_target(id, &DomEvent::pointer_down(x0, y, 0), rect);
    root.dispatch_event_to_target(id, &DomEvent::pointer_move(x0 + 3.0, y), rect);
    assert!(grid_of(root.as_ref())?.sort_keys().is_empty());
    let x1 = city.x + city.width * 0.75;
    root.dispatch_event_to_target(id, &DomEvent::pointer_move(x1, y), rect);
    // The drop line is drawn while dragging: raised paint of the grid, in
    // the base layer (a panel painted after the grid covers it, IMM-V7).
    let frame = draw(&mut root);
    assert!(frame.overlay_instances.is_empty());
    assert!(
        frame
            .instances
            .iter()
            .any(|i| i.bounds[2] == 2.0 && i.bounds[3] >= code.height),
        "the 2 dp drop line"
    );
    root.dispatch_event_to_target(id, &DomEvent::pointer_up(x1, y, 0), rect);
    root.dispatch_event_to_target(id, &DomEvent::click(x1, y), rect);
    assert_eq!(order(root.as_ref())?, ["nome", "cidade", "id", "valor"]);
    assert!(grid_of(root.as_ref())?.sort_keys().is_empty(), "no sort");
    // Ctrl+Shift+Left on the focused "Código" header moves it back.
    draw(&mut root);
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    root.dispatch_event_to_target(id, &key_mod(KeyCode::Home, false, true, false), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowRight.vk()), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowRight.vk()), rect);
    let left = key_mod(KeyCode::ArrowLeft, true, true, false);
    root.dispatch_event_to_target(id, &left, rect);
    root.dispatch_event_to_target(id, &left, rect);
    let g = grid_of(root.as_ref())?;
    assert_eq!(order(root.as_ref())?, ["id", "nome", "cidade", "valor"]);
    assert_eq!(g.focus_cell(), (0, 0), "focus follows the column");
    root.dispatch_event_to_target(id, &left, rect);
    assert_eq!(order(root.as_ref())?[0], "id", "already first");
    // A pinned column only moves inside its band.
    let g = grid_mut(&mut root)?;
    g.set_column_pin("valor", ColumnPin::Left);
    assert_eq!(g.visible_column_ids()[0], "valor");
    assert!(!g.move_column("valor", 1), "alone in the left band");
    Ok(())
}

#[test]
fn column_state_round_trips_through_the_codec() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(2000).with_pagination(25, [25]));
    draw(&mut root);
    let g = grid_mut(&mut root)?;
    g.set_column_width("nome", 233.5);
    g.move_column("data", -3);
    g.set_column_pin("valor", ColumnPin::Right);
    g.set_column_pin("x3", ColumnPin::Left);
    g.set_column_hidden("x5", true);
    g.set_sort(vec![
        SortKey {
            column: "cidade".into(),
            direction: SortDirection::Ascending,
        },
        SortKey {
            column: "valor".into(),
            direction: SortDirection::Descending,
        },
    ]);
    g.set_filter(
        "nome",
        Some(ColumnFilter::Text {
            mode: TextMatch::Contains,
            value: "cliente 1 \\ \"x\"\ttab".into(),
        }),
    );
    g.set_filter(
        "valor",
        Some(ColumnFilter::NumberRange {
            min: Some(0.1 + 0.2),
            max: None,
        }),
    );
    g.set_filter(
        "cidade",
        Some(ColumnFilter::Values(BTreeSet::from([
            "Recife".to_string(),
            "Belém".to_string(),
            String::new(),
        ]))),
    );
    g.set_filter(
        "data",
        Some(ColumnFilter::DateRange {
            from: Some(CalendarDate::new(2021, 2, 3)),
            to: Some(CalendarDate::new(2023, 12, 31)),
        }),
    );
    let state = g.column_state();
    let text = state.encode();
    let back = ColumnState::decode(&text).map_err(|e| e.to_string())?;
    assert_eq!(back, state, "codec round trip:\n{text}");
    assert_eq!(back.encode(), text);

    // A fresh grid restored from the text shows the same thing.
    let visible = g.visible_column_ids();
    let count = g.visible_row_count();
    let rows: Vec<Option<usize>> = (0..25).map(|v| g.row_at(v)).collect();
    let fresh = grid(2000)
        .with_pagination(25, [25])
        .with_column_state(&back);
    assert_eq!(fresh.column_state(), state);
    assert_eq!(fresh.visible_column_ids(), visible);
    assert_eq!(fresh.visible_row_count(), count);
    let fresh_rows: Vec<Option<usize>> = (0..25).map(|v| fresh.row_at(v)).collect();
    assert_eq!(fresh_rows, rows);
    let mut fresh: Box<dyn Widget> = Box::new(fresh);
    draw(&mut fresh);
    assert_eq!(grid_of(fresh.as_ref())?.column_width("nome"), Some(234.0));

    // Damaged input is an error with the line, never a panic.
    assert!(ColumnState::decode("iron-grid-columns 9\n").is_err());
    let err = ColumnState::decode(&format!("{text}col x 1 q 0\n")).err();
    assert!(err.is_some_and(|e| e.line > 1));
    Ok(())
}

#[test]
fn screen_reader_indexes_follow_pins_and_hidden_columns() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(300).with_column_menu(true));
    draw(&mut root);
    {
        let g = grid_mut(&mut root)?;
        g.set_column_pin("valor", ColumnPin::Left);
        g.set_column_hidden("cidade", true);
        g.set_sort(vec![SortKey {
            column: "valor".into(),
            direction: SortDirection::Ascending,
        }]);
        g.set_filter(
            "nome",
            Some(ColumnFilter::Text {
                mode: TextMatch::Contains,
                value: "1".into(),
            }),
        );
    }
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    root.dispatch_event_to_target(id, &key_mod(KeyCode::Home, false, true, false), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowDown.vk()), rect);
    let frame = draw(&mut root);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    let g = grid_of(root.as_ref())?;
    let visible = g.visible_column_ids();
    let headers = a11y.by_role(AccessibilityRole::ColumnHeader);
    assert_eq!(
        headers.len(),
        visible.len(),
        "hidden columns have no header"
    );
    for h in &headers {
        let col = h.column_index.ok_or("column index")?;
        let title = h.label.as_deref().ok_or("label")?;
        let expected = columns()
            .into_iter()
            .find(|c| c.id == visible[col])
            .map(|c| c.title)
            .ok_or("column")?;
        assert_eq!(title, expected, "aria-colindex is the visible position");
    }
    let amount_col = headers
        .iter()
        .find(|h| h.label.as_deref() == Some("Valor"))
        .ok_or("valor")?;
    assert_eq!(amount_col.column_index, Some(0), "pinned left first");
    assert_eq!(amount_col.sort, Some(AccessibleSort::Ascending));
    let name_col = headers
        .iter()
        .find(|h| h.label.as_deref() == Some("Nome"))
        .ok_or("nome")?;
    assert_eq!(name_col.description.as_deref(), Some("Filtered"));
    let grid_node = a11y
        .by_role(AccessibilityRole::Grid)
        .into_iter()
        .find(|n| n.id == id)
        .ok_or("grid")?;
    let desc = grid_node.description.clone().ok_or("description")?;
    assert!(desc.ends_with("of 300 rows"), "{desc}");
    // The cells of a row use the same indexes as the headers.
    let active = a11y.active_descendant_of(id).ok_or("active")?;
    assert_eq!(active.column_index, Some(0));
    assert_eq!(active.row_index, Some(1));
    let row = g.row_at(0).ok_or("row")?;
    assert_eq!(
        active.label.as_deref(),
        Some(g.cell_text(row, 3).as_str()),
        "the focused cell is Valor"
    );
    Ok(())
}

#[test]
fn matrix_density_and_text_scale() -> Result<(), String> {
    for case in matrix() {
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(case.metrics);
        let mut root: Box<dyn Widget> = Box::new(
            grid(5000)
                .with_column_menu(true)
                .with_quick_filter(true)
                .with_pagination(50, [50]),
        );
        grid_mut(&mut root)?.set_column_pin("id", ColumnPin::Left);
        Frame::draw_with(&mut root, W, H, &theme);
        let frame = Frame::draw_with(&mut root, W, H, &theme);
        let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
        a11y.assert_tree_valid()?;
        assert!(frame.text.iter().any(|t| t.text == "Código"), "{case:?}");
        let g = grid_of(root.as_ref())?;
        assert!(
            g.max_scroll_x() > 0.0,
            "{case:?}: the middle band overflows"
        );
        let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
        let before = WidgetId::allocated();
        Frame::draw_with(&mut root, W, H, &theme);
        assert_eq!(
            WidgetId::allocated(),
            before,
            "{case:?}: a redraw builds nothing"
        );
        assert_idle(root.as_mut(), rect)?;
    }
    Ok(())
}

fn find_by<'a>(root: &'a dyn Widget, pred: &dyn Fn(&dyn Widget) -> bool) -> Option<&'a dyn Widget> {
    let mut found = None;
    iron_engine_ui::core::widget::walk_semantic(root, &mut |w| {
        if found.is_none() && pred(w) {
            found = Some(w);
        }
    });
    found
}

#[test]
fn menu_items_and_filter_popover_drive_the_grid() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(700).with_column_menu(true));
    let frame = draw(&mut root);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    // Alt+Down on the "Nome" header opens its menu; Down x4 (past "Group") and Enter pick
    // "Hide column".
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    root.dispatch_event_to_target(id, &key_mod(KeyCode::Home, false, true, false), rect);
    root.dispatch_event_to_target(id, &key(KeyCode::ArrowRight.vk()), rect);
    draw(&mut root);
    root.dispatch_event_to_target(id, &key_mod(KeyCode::ArrowDown, false, false, true), rect);
    let menu = find_by(root.as_ref(), &|w| {
        w.as_any()
            .downcast_ref::<Md3MenuButton>()
            .is_some_and(Md3MenuButton::is_open)
    })
    .map(|w| w.id())
    .ok_or("open menu")?;
    for _ in 0..4 {
        root.dispatch_event_to_target(menu, &key(KeyCode::ArrowDown.vk()), rect);
    }
    root.dispatch_event_to_target(menu, &key(KeyCode::Enter.vk()), rect);
    let g = grid_of(root.as_ref())?;
    assert!(g.is_column_hidden("nome"), "hidden from its menu");

    // The filter popover of "Valor": min 500, Apply.
    grid_mut(&mut root)?.open_filter("valor");
    draw(&mut root);
    let min = find_by(root.as_ref(), &|w| {
        w.as_any()
            .downcast_ref::<Md3TextField>()
            .is_some_and(|f| f.label() == "Minimum")
    })
    .map(|w| w.id())
    .ok_or("min field")?;
    root.dispatch_event_to_target(min, &DomEvent::new(DomEventKind::Focus), rect);
    for e in KeyDsl::type_text("500") {
        root.dispatch_event_to_target(min, &e, rect);
    }
    let apply = find_by(root.as_ref(), &|w| {
        w.as_any()
            .downcast_ref::<iron_engine_ui::widgets::Md3Button>()
            .is_some_and(|b| b.label() == "Apply")
    })
    .map(|w| w.id())
    .ok_or("apply")?;
    root.dispatch_event_to_target(apply, &key(KeyCode::Enter.vk()), rect);
    let g = grid_of(root.as_ref())?;
    assert_eq!(
        g.filter("valor"),
        Some(&ColumnFilter::NumberRange {
            min: Some(500.0),
            max: None
        })
    );
    assert!(
        g.filter_popover_column().is_none(),
        "Apply closes the popover"
    );
    let expected = (0..700).filter(|i| value_of(*i) >= 500.0).count();
    assert_eq!(g.visible_row_count(), expected);
    // "Clear" in the popover removes the filter.
    grid_mut(&mut root)?.open_filter("valor");
    draw(&mut root);
    let clear = find_by(root.as_ref(), &|w| {
        w.as_any()
            .downcast_ref::<iron_engine_ui::widgets::Md3Button>()
            .is_some_and(|b| b.label() == "Clear")
    })
    .map(|w| w.id())
    .ok_or("clear")?;
    root.dispatch_event_to_target(clear, &key(KeyCode::Enter.vk()), rect);
    assert!(grid_of(root.as_ref())?.filter("valor").is_none());
    assert_eq!(grid_of(root.as_ref())?.visible_row_count(), 700);
    Ok(())
}
