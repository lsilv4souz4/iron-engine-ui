//! Cost of the data grid (`Md3DataGrid`): idle ticks, resize, id maps,
//! selection toggling, filters and a cost bench. Everything is counted, never measured in
//! time.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use crate::support::grid::grid_mut;
use crate::support::grid::grid_of;
use support::*;

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnFilter, ColumnWidth, FilterKind, ListSelection, Md3DataGrid,
    TextMatch, VecRowProvider,
};

const W: f32 = 900.0;
const H: f32 = 500.0;
const CITIES: [&str; 7] = [
    "Recife", "belém", "Curitiba", "Manaus", "Natal", "Aracaju", "Salvador",
];

fn provider(rows: usize) -> VecRowProvider {
    let data = (0..rows)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("Customer {i}")),
                CellValue::Text(CITIES[i % CITIES.len()].to_string()),
                CellValue::Number((i % 1000) as f64 / 4.0),
            ]
        })
        .collect();
    VecRowProvider::new(["id", "nome", "cidade", "valor"], data)
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("id", "Code")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(110.0)),
        // Flex: its width follows the viewport.
        Column::new("nome", "Name")
            .with_sortable(true)
            .with_width(ColumnWidth::Flex(1.0)),
        Column::new("cidade", "City")
            .with_sortable(true)
            .with_width(ColumnWidth::Auto),
        Column::new("valor", "Value")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(140.0)),
    ]
}

fn grid(rows: usize) -> Md3DataGrid {
    Md3DataGrid::new(columns(), provider(rows))
        .with_label("Customers")
        .with_height(H)
}

// ------------------------------------------------------------- host

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("grid", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        for _ in 0..50 {
            host.frame();
            if !host.step() {
                break;
            }
        }
        host.frame();
        host.step();
        host
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
    fn counters(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
}

// ------------------------------------------------------------ settled grid

#[test]
fn a_settled_grid_costs_no_tick_and_its_rows_are_not_laid_out_again() {
    let mut host = Host::new(grid(5_000).with_selection(ListSelection::Multi));
    // Idle host iterations: nothing is visited.
    let before = host.counters();
    for _ in 0..60 {
        assert!(!host.step(), "the settled grid keeps animating");
    }
    assert_eq!(
        host.counters().since(before).performed(),
        WorkCounters::default(),
        "idle steps of a settled grid"
    );
    // A redraw of the unchanged grid: the mounted rows (retained cells) are
    // recalled, nothing is measured or laid out again.
    let before = host.counters();
    host.frame();
    let spent = host.counters().since(before);
    assert_eq!(spent.layout.nodes_created, 0, "{:?}", spent.layout);
    assert_eq!(spent.layout.nodes_changed, 0, "{:?}", spent.layout);
    assert_eq!(spent.layout.nodes_laid_out, 0, "{:?}", spent.layout);
    assert_eq!(spent.layout.measure_evals, 0, "{:?}", spent.layout);
    // The body is clean for the retained layout.
    let root = host.app.root_widget().ok_or("root").map_err(str::to_string);
    let body = root
        .and_then(grid_of)
        .ok()
        .and_then(|g| g.body())
        .map(|b| b.layout_clean());
    assert_eq!(body, Some(true), "the body never settles clean");
}

// ------------------------------------------------------------ resize

#[test]
fn one_pixel_of_width_neither_rebuilds_the_header_nor_remounts_rows() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        grid(5_000)
            .with_selection(ListSelection::Multi)
            .with_column_menu(true)
            .with_quick_filter(true),
    );
    Frame::draw(&mut root, W, H);
    Frame::draw(&mut root, W, H);
    let g = grid_of(root.as_ref())?;
    let headers = g.header_build_count();
    let builds = g.body().ok_or("body")?.build_count();
    let name_col = g.column_width("nome").ok_or("nome")?;
    let ids = WidgetId::allocated();
    for px in 1..=20 {
        Frame::draw(&mut root, W + px as f32, H);
    }
    let g = grid_of(root.as_ref())?;
    assert_eq!(g.header_build_count(), headers, "header rebuilt on resize");
    assert_eq!(
        g.body().ok_or("body")?.build_count(),
        builds,
        "rows remounted on resize"
    );
    assert_eq!(WidgetId::allocated(), ids, "resize mounted widgets");
    // The flex column did follow the width, in the header and the rows.
    let wide = g.column_width("nome").ok_or("nome")?;
    assert!(
        (wide - (name_col + 20.0)).abs() < 0.5,
        "{name_col} -> {wide}"
    );
    let frame = Frame::draw(&mut root, W + 20.0, H);
    let g = grid_of(root.as_ref())?;
    let header = g.column_rect("nome").ok_or("rect")?;
    assert!((header.width - wide).abs() < 0.5, "{header:?} vs {wide}");
    let cell = frame
        .text
        .iter()
        .find(|t| t.text == "Customer 0")
        .ok_or("row text")?;
    // The next column starts where the widened one ends, in the rows too.
    let city = frame
        .text
        .iter()
        .find(|t| t.text == "Recife")
        .ok_or("city text")?;
    assert!(
        city.x >= cell.x + wide - 1.0,
        "{} {} {wide}",
        cell.x,
        city.x
    );
    Ok(())
}

#[test]
fn a_resized_grid_paints_like_a_fresh_one() -> Result<(), String> {
    let mut resized: Box<dyn Widget> = Box::new(
        grid(300)
            .with_selection(ListSelection::Multi)
            .with_column_menu(true)
            .with_quick_filter(true),
    );
    Frame::draw(&mut resized, W - 37.0, H);
    Frame::draw(&mut resized, W - 3.0, H);
    let a = Frame::draw(&mut resized, W, H);
    let mut fresh: Box<dyn Widget> = Box::new(
        grid(300)
            .with_selection(ListSelection::Multi)
            .with_column_menu(true)
            .with_quick_filter(true),
    );
    Frame::draw(&mut fresh, W, H);
    let b = Frame::draw(&mut fresh, W, H);
    assert_eq!(scene_text(&a), scene_text(&b));
    Ok(())
}

// ------------------------------------------------------------ screen reader id maps

#[test]
fn screen_reader_id_maps_stay_bounded_while_scrolling() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(20_000));
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    let send = |root: &mut Box<dyn Widget>, e: DomEvent| {
        root.dispatch_event_to_target(id, &e, rect);
    };
    send(&mut root, DomEvent::new(DomEventKind::Focus));
    let mut peak = 0;
    for _ in 0..200 {
        send(&mut root, key(KeyCode::PageDown.vk()));
        Frame::draw(&mut root, W, H);
        peak = peak.max(grid_of(root.as_ref())?.accessibility_id_count());
    }
    let g = grid_of(root.as_ref())?;
    let visible = (g.body().ok_or("body")?.viewport().height / 52.0).ceil() as usize + 2;
    let mounted = g.body().ok_or("body")?.mounted_count() + 1;
    let bound = mounted.max(visible) * (4 + 1);
    assert!(peak <= bound, "id maps grew to {peak} (bound {bound})");
    // The ids that remain still resolve: the focused cell has one.
    let frame = Frame::draw(&mut root, W, H);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    assert!(a11y.active_descendant_of(root.id()).is_some());
    Ok(())
}

// ------------------------------------------------------------ selection toggling

#[test]
fn toggling_rows_does_not_recount_the_page() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid(20_000).with_selection(ListSelection::Multi));
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root)?;
    let before = g.selection_recount_count();
    for v in 0..200 {
        g.toggle_row(v);
    }
    for v in 0..50 {
        g.toggle_row(v);
    }
    assert_eq!(
        g.selection_recount_count(),
        before,
        "O(n) recount per toggle"
    );
    assert_eq!(g.selected_keys().len(), 150);
    assert_eq!(
        g.select_all_state(),
        iron_engine_ui::core::accessibility::AccessibleToggled::Mixed
    );
    g.toggle_page_selection();
    assert_eq!(g.selected_keys().len(), 20_000);
    assert_eq!(
        g.select_all_state(),
        iron_engine_ui::core::accessibility::AccessibleToggled::True
    );
    g.toggle_row(3);
    assert_eq!(
        g.select_all_state(),
        iron_engine_ui::core::accessibility::AccessibleToggled::Mixed
    );
    g.toggle_page_selection();
    assert_eq!(
        g.select_all_state(),
        iron_engine_ui::core::accessibility::AccessibleToggled::True
    );
    g.toggle_page_selection();
    assert_eq!(g.selected_keys().len(), 0);
    assert_eq!(
        g.select_all_state(),
        iron_engine_ui::core::accessibility::AccessibleToggled::False
    );
    let mut single: Box<dyn Widget> = Box::new(grid(100).with_selection(ListSelection::Single));
    Frame::draw(&mut single, W, H);
    let g = grid_mut(&mut single)?;
    g.toggle_row(1);
    g.toggle_row(5);
    assert_eq!(g.selected_keys().len(), 1);
    Ok(())
}

fn contains(value: &str) -> Option<ColumnFilter> {
    Some(ColumnFilter::Text {
        mode: TextMatch::Contains,
        value: value.to_string(),
    })
}

fn visible_rows(g: &Md3DataGrid) -> Vec<usize> {
    (0..g.visible_row_count())
        .filter_map(|v| g.row_at(v))
        .collect()
}

#[test]
fn typing_into_the_quick_filter_only_rescans_the_previous_matches() -> Result<(), String> {
    const ROWS: usize = 50_000;
    let mut root: Box<dyn Widget> = Box::new(grid(ROWS).with_quick_filter(true).with_sort(vec![
        iron_engine_ui::widgets::SortKey {
            column: "valor".into(),
            direction: iron_engine_ui::widgets::SortDirection::Descending,
        },
    ]));
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root)?;
    let start = g.filter_rows_scanned();
    g.set_filter("nome", contains("1"));
    let first = g.filter_rows_scanned() - start;
    assert_eq!(first, ROWS as u64, "the first key scans every row");
    let mut scanned = g.filter_rows_scanned();
    let mut previous = g.visible_row_count();
    for query in ["12", "123", "Customer 123", "CUSTOMER 1234"] {
        g.set_filter("nome", contains(query));
        let spent = g.filter_rows_scanned() - scanned;
        assert!(
            spent <= previous as u64,
            "{query}: scanned {spent} rows, previous matches {previous}"
        );
        scanned = g.filter_rows_scanned();
        previous = g.visible_row_count();
        // Same rows, same order as a fresh grid with that filter.
        let mut fresh: Box<dyn Widget> =
            Box::new(grid(ROWS).with_sort(vec![iron_engine_ui::widgets::SortKey {
                column: "valor".into(),
                direction: iron_engine_ui::widgets::SortDirection::Descending,
            }]));
        Frame::draw(&mut fresh, W, H);
        let f = grid_mut(&mut fresh)?;
        f.set_filter("nome", contains(query));
        assert_eq!(visible_rows(g), visible_rows(f), "{query}");
    }
    // Deleting a character widens the query: a full scan again, still right.
    let before = g.filter_rows_scanned();
    g.set_filter("nome", contains("123"));
    assert_eq!(g.filter_rows_scanned() - before, ROWS as u64);
    // An edited provider never reuses stale matches.
    g.update_provider(|p| {
        let _ = p.set_cell(7, "nome", CellValue::Text("Customer 1234567".into()));
    });
    g.refresh();
    g.set_filter("nome", contains("1234567"));
    assert_eq!(visible_rows(g), vec![7]);
    Ok(())
}

// ------------------------------------------------------- cost bench

/// Rows of the cost bench (the target is 100 thousand).
const BENCH_ROWS: usize = 100_000;
/// Five-letter text typed into the "nome" filter, one letter per keystroke.
const TYPED: [&str; 5] = ["C", "Cu", "Cus", "Cust", "Custo"];

/// A grid with the filter popover on "nome" (a text column), quick filter and
/// multiple selection, as a user would have it.
fn bench_grid(rows: usize) -> Md3DataGrid {
    let columns = vec![
        Column::new("id", "Code")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(110.0)),
        Column::new("nome", "Name")
            .with_sortable(true)
            .with_filter(FilterKind::Text)
            .with_width(ColumnWidth::Flex(1.0)),
        Column::new("cidade", "City")
            .with_sortable(true)
            .with_width(ColumnWidth::Auto),
        Column::new("valor", "Value")
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(140.0)),
    ];
    Md3DataGrid::new(columns, provider(rows))
        .with_label("Customers")
        .with_height(H)
        .with_column_menu(true)
        .with_quick_filter(true)
        .with_selection(ListSelection::Multi)
}

/// The id of the first button labelled `label` in the tree (popovers included).
fn find_button(root: &dyn Widget, label: &str) -> Option<WidgetId> {
    let mut found = None;
    iron_engine_ui::core::widget::walk_semantic(root, &mut |w| {
        if found.is_none() {
            if let Some(b) = w
                .as_any()
                .downcast_ref::<iron_engine_ui::widgets::Md3Button>()
            {
                if b.label() == label {
                    found = Some(b.id());
                }
            }
        }
    });
    found
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples.get(samples.len() / 2).copied().unwrap_or(0.0)
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// One settled 100 thousand row grid, drawn twice, with `selected` rows marked.
fn settled_bench_grid(selected: usize) -> Result<Box<dyn Widget>, String> {
    let mut root: Box<dyn Widget> = Box::new(bench_grid(BENCH_ROWS));
    Frame::draw(&mut root, W, H);
    Frame::draw(&mut root, W, H);
    if selected > 0 {
        let g = grid_mut(&mut root)?;
        for v in 0..selected {
            g.toggle_row(v);
        }
        Frame::draw(&mut root, W, H);
    }
    Ok(root)
}

/// Prints the medians (one warm-up run, then five) of the bench steps.
/// It asserts what was done (the rows and the popover), never the time.
#[test]
fn the_100k_grid_bench_prints_its_medians() -> Result<(), String> {
    const RUNS: usize = 5;
    let mut idle = Vec::new();
    let mut keys = Vec::new();
    let mut keys_selected = Vec::new();
    let mut popover_open = Vec::new();
    let mut popover_close = Vec::new();
    let mut page = Vec::new();
    for run in 0..=RUNS {
        // Idle: the settled grid drawn again with nothing changed.
        let mut root = settled_bench_grid(0)?;
        let t = Instant::now();
        Frame::draw(&mut root, W, H);
        let spent = ms(t);
        if run > 0 {
            idle.push(spent);
        }

        // Typing: one `set_filter` plus a frame per letter.
        let mut per_key = Vec::new();
        for q in TYPED {
            let t = Instant::now();
            grid_mut(&mut root)?.set_filter("nome", contains(q));
            Frame::draw(&mut root, W, H);
            per_key.push(ms(t));
        }
        if run > 0 {
            keys.push(per_key);
        }
        let g = grid_of(root.as_ref())?;
        assert_eq!(
            g.visible_row_count(),
            BENCH_ROWS,
            "every row contains 'Custo'"
        );

        // The same typing with ten rows selected (the page recount path).
        let mut selected_root = settled_bench_grid(10)?;
        let mut per_key = Vec::new();
        for q in TYPED {
            let t = Instant::now();
            grid_mut(&mut selected_root)?.set_filter("nome", contains(q));
            Frame::draw(&mut selected_root, W, H);
            per_key.push(ms(t));
        }
        if run > 0 {
            keys_selected.push(per_key);
        }

        // Popover: the filter of "nome" is typed; open its popover, then
        // close it with Apply (the popover draft equals the filter, so the
        // filter itself is not rebuilt).
        let mut root = settled_bench_grid(0)?;
        grid_mut(&mut root)?.set_filter("nome", contains("Custo"));
        Frame::draw(&mut root, W, H);
        let t = Instant::now();
        grid_mut(&mut root)?.open_filter("nome");
        Frame::draw(&mut root, W, H);
        let open = ms(t);
        if grid_of(root.as_ref())?.filter_popover_column().is_none() {
            return Err("the popover did not open".to_string());
        }
        let frame = Frame::draw(&mut root, W, H);
        let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
        let apply = find_button(root.as_ref(), "Apply").ok_or("apply button")?;
        let t = Instant::now();
        root.dispatch_event_to_target(apply, &key(KeyCode::Enter.vk()), rect);
        Frame::draw(&mut root, W, H);
        let close = ms(t);
        if grid_of(root.as_ref())?.filter_popover_column().is_some() {
            return Err("Apply did not close the popover".to_string());
        }
        if run > 0 {
            popover_open.push(open);
            popover_close.push(close);
        }

        // Scroll: one page down from the top.
        let mut root = settled_bench_grid(0)?;
        let frame = Frame::draw(&mut root, W, H);
        let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
        let id = root.id();
        root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
        let t = Instant::now();
        root.dispatch_event_to_target(id, &key(KeyCode::PageDown.vk()), rect);
        Frame::draw(&mut root, W, H);
        let spent = ms(t);
        if run > 0 {
            page.push(spent);
        }
    }
    println!("bench: {BENCH_ROWS} rows, median of {RUNS} runs after 1 warm-up (ms)");
    println!("  idle frame (settled grid): {:.3}", median(idle));
    for (i, q) in TYPED.iter().enumerate() {
        let plain: Vec<f64> = keys.iter().filter_map(|k| k.get(i).copied()).collect();
        let selected: Vec<f64> = keys_selected
            .iter()
            .filter_map(|k| k.get(i).copied())
            .collect();
        println!(
            "  key {} ('{q}'): {:.3} | with 10 selected: {:.3}",
            i + 1,
            median(plain),
            median(selected)
        );
    }
    println!("  open popover: {:.3}", median(popover_open));
    println!("  close popover (Escape): {:.3}", median(popover_close));
    println!("  scroll one page (PageDown): {:.3}", median(page));
    Ok(())
}

/// Guard for the in-place ASCII text filter: the rows it keeps are
/// the ones the lowercase path keeps, for ASCII and non-ASCII texts alike.
#[test]
fn a_text_filter_keeps_the_same_rows_for_ascii_and_accented_texts() -> Result<(), String> {
    let texts = ["Cliente", "CLIENTE", "cliente 7", "Ação", "Açúcar", "", "ç"];
    let rows: Vec<Vec<CellValue>> = texts
        .iter()
        .map(|t| vec![CellValue::Text((*t).to_string())])
        .collect();
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(
            vec![Column::new("nome", "Name").with_filter(FilterKind::Text)],
            VecRowProvider::new(["nome"], rows),
        )
        .with_height(H),
    );
    Frame::draw(&mut root, W, H);
    let cases: [(TextMatch, &str, Vec<usize>); 6] = [
        (TextMatch::Contains, "clien", vec![0, 1, 2]),
        (TextMatch::Contains, "", vec![0, 1, 2, 3, 4, 5, 6]),
        (TextMatch::Contains, "AÇÃO", vec![3]),
        (TextMatch::Contains, "ação", vec![3]),
        (TextMatch::Equals, "cliente", vec![0, 1]),
        (TextMatch::Equals, "CLIENTE 7", vec![2]),
    ];
    for (mode, query, expected) in cases {
        let g = grid_mut(&mut root)?;
        g.set_filter(
            "nome",
            Some(ColumnFilter::Text {
                mode,
                value: query.to_string(),
            }),
        );
        let kept: Vec<usize> = (0..g.visible_row_count())
            .filter_map(|v| g.row_at(v))
            .collect();
        let mut kept = kept;
        kept.sort_unstable();
        assert_eq!(kept, expected, "{mode:?} {query:?}");
    }
    Ok(())
}
