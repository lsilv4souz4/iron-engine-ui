//! Sankey and gantt in the `Md3Plot` frame. Uses the same common contract
//! as the other plot kinds (summary, navigation, tooltip, CSV,
//! accessibility, entry that settles and bounded Fade/Grow) and adds the
//! checks specific to each type.
#![cfg(feature = "charts")]

use crate::support;
use crate::support::charts::check;
use crate::support::charts::check_kind;
use crate::support::charts::frame;
use crate::support::charts::some;
use support::*;

use iron_engine_ui::charts::{GanttTask, Md3Gantt, Md3Plot, Md3Sankey, PlotSpec, SankeyLink};
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::layout::engine::LayoutRect;

type R = Result<(), String>;

const DAY: f64 = 86_400.0;
/// January 1, 2026, 00:00 UTC.
const START: f64 = 1_767_225_600.0;

fn budget_nodes() -> Vec<String> {
    [
        "Salary",
        "Extra income",
        "Budget",
        "Housing",
        "Groceries",
        "Leisure",
        "Savings",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect()
}

fn budget_links() -> Vec<SankeyLink> {
    vec![
        SankeyLink::new(0, 2, 5_000.0),
        SankeyLink::new(1, 2, 800.0),
        SankeyLink::new(2, 3, 2_400.0),
        SankeyLink::new(2, 4, 1_300.0),
        SankeyLink::new(2, 5, 600.0),
        SankeyLink::new(2, 6, 1_500.0),
    ]
}

/// Three columns (A → B → C) in a 600 dp area: node and link anchors
/// do not overlap.
fn three_column_sankey() -> Md3Sankey {
    Md3Sankey::sankey(
        vec!["A".into(), "B".into(), "C".into()],
        vec![
            SankeyLink::new(0, 1, 5.0),
            SankeyLink::new(1, 2, 4.0),
            SankeyLink::new(0, 1, 3.0),
        ],
    )
}

fn tasks() -> Vec<GanttTask> {
    vec![
        GanttTask::new("Planning", START, START + 3.0 * DAY)
            .with_progress(1.0)
            .with_color(0),
        GanttTask::new("Design", START + 3.0 * DAY, START + 10.0 * DAY)
            .with_progress(0.5)
            .with_dependencies(vec![0])
            .with_color(1),
        GanttTask::new("Testing", START + 10.0 * DAY, START + 14.0 * DAY)
            .with_progress(0.0)
            .with_dependencies(vec![1])
            .with_color(2),
        GanttTask::new("Delivery", START + 14.0 * DAY, START + 14.0 * DAY)
            .with_dependencies(vec![2]),
    ]
}

#[test]
fn sankey_common_contract() -> R {
    check_kind("sankey", "Sankey diagram", || {
        Md3Sankey::sankey(budget_nodes(), budget_links())
    })
}

#[test]
fn gantt_common_contract() -> R {
    check_kind("gantt", "Gantt chart", || Md3Gantt::gantt(tasks()))
}

#[test]
fn sankey_items_are_nodes_then_links() -> R {
    let s = Md3Sankey::sankey(budget_nodes(), budget_links()).without_entry_animation();
    let expected = budget_nodes().len() + budget_links().len();
    check(
        s.spec().dims().0 == expected,
        format!("items {}, expected {expected}", s.spec().dims().0),
    )
}

#[test]
fn sankey_hit_at_node_anchor_returns_that_node() -> R {
    let mut s = three_column_sankey().without_entry_animation();
    let rect = std_layout(&mut s, 600.0)?;
    let theme = ThemeManager::default();
    frame(&s, rect, &theme);
    for node in 0..3 {
        let (x, y) = some(s.anchor(rect, node, 0), "node without anchor")?;
        let hit = some(s.hit(rect, x, y), "hit without an item at the node anchor")?;
        check(hit.0 == node, format!("anchor of node {node} hit {hit:?}"))?;
    }
    Ok(())
}

#[test]
fn sankey_hit_at_link_anchor_returns_that_link() -> R {
    let mut s = three_column_sankey().without_entry_animation();
    let rect = std_layout(&mut s, 600.0)?;
    let theme = ThemeManager::default();
    frame(&s, rect, &theme);
    let nodes = 3;
    for k in 0..3 {
        let (x, y) = some(s.anchor(rect, nodes + k, 0), "link without anchor")?;
        let hit = some(s.hit(rect, x, y), "hit without an item at the link anchor")?;
        check(
            hit.0 == nodes + k,
            format!("anchor of link {k} hit {hit:?}"),
        )?;
    }
    Ok(())
}

#[test]
fn sankey_cycle_and_self_link_are_ignored() -> R {
    let nodes: Vec<String> = vec!["A".into(), "B".into()];
    let links = vec![
        SankeyLink::new(0, 1, 5.0),
        SankeyLink::new(1, 0, 3.0), // cycle
        SankeyLink::new(0, 0, 2.0), // self-link
    ];
    let s = Md3Sankey::sankey(nodes, links).without_entry_animation();
    check(s.spec().is_link_drawn(0), "valid link was ignored")?;
    check(!s.spec().is_link_drawn(1), "cycle was drawn")?;
    check(!s.spec().is_link_drawn(2), "self-link was drawn")?;
    let summary = s.summary();
    check(
        summary.contains("ignored"),
        format!("summary without 'ignored': {summary}"),
    )?;
    let table = s.data_table();
    let row = |k: usize| table.rows[2 + k].0.clone();
    check(
        !row(0).ends_with("(ignored)"),
        format!("valid link marked: {}", row(0)),
    )?;
    check(
        row(1).ends_with("(ignored)"),
        format!("cycle without mark: {}", row(1)),
    )?;
    check(
        row(2).ends_with("(ignored)"),
        format!("self-link without mark: {}", row(2)),
    )
}

/// What the large-chart tests assert by default is the work, which
/// does not depend on how busy the machine is: one rasterization for the
/// settled chart, and none for a frame that changes nothing. The 16 ms frame
/// budget failed under a loaded full test run and passed alone, so it runs
/// only when `IRON_TIME_BUDGETS` is set, in `release`, on a quiet machine.
fn settles_after_one_raster<S: PlotSpec>(
    chart: &Md3Plot<S>,
    rect: LayoutRect,
    theme: &ThemeManager,
    name: &str,
) -> R {
    check(
        chart.rasters_built() == 1,
        format!(
            "{name}: {} rasterizations in the first frame",
            chart.rasters_built()
        ),
    )?;
    frame(chart, rect, theme);
    check(
        chart.rasters_built() == 1,
        format!("{name}: a frame with no change rasterized again"),
    )
}

fn time_budget(micros: u64, name: &str) -> R {
    if cfg!(debug_assertions) || !support::time_budgets() {
        return Ok(());
    }
    check(micros < 16_000, format!("{name}: {micros} µs"))
}

#[test]
fn sankey_large_dag_renders_settled_frame_within_budget() -> R {
    // Deterministic DAG: links always go from a lower index to a higher one.
    let n = 200;
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize
    };
    let nodes: Vec<String> = (0..n).map(|i| format!("N{i}")).collect();
    let mut links = Vec::with_capacity(1_000);
    while links.len() < 1_000 {
        let a = next() % (n - 1);
        let b = a + 1 + next() % (n - 1 - a);
        let value = (next() % 900 + 10) as f64;
        links.push(SankeyLink::new(a, b, value));
    }
    let theme = ThemeManager::default();
    let mut s = Md3Sankey::sankey(nodes, links).without_entry_animation();
    let rect = std_layout(&mut s, 800.0)?;
    frame(&s, rect, &theme);
    let info = some(s.last_raster(), "sankey without rasterization")?;
    check(
        info.points == n + 1_000,
        format!("sankey: {} items, expected {}", info.points, n + 1_000),
    )?;
    let drawn = (0..1_000).filter(|k| s.spec().is_link_drawn(*k)).count();
    check(drawn == 1_000, format!("sankey: {drawn} links drawn"))?;
    settles_after_one_raster(&s, rect, &theme, "sankey")?;
    time_budget(info.micros, "sankey")
}

#[test]
fn gantt_dependency_is_named_in_tooltip() -> R {
    let mut g = Md3Gantt::gantt(tasks()).without_entry_animation();
    std_layout(&mut g, 600.0)?;
    g.set_active(Some((1, 0)));
    let text = some(g.active_text(), "task 1 without tooltip")?;
    check(
        text.contains("depends on Planning"),
        format!("tooltip without dependency: {text}"),
    )
}

#[test]
fn gantt_milestone_tooltip_says_milestone() -> R {
    let mut g = Md3Gantt::gantt(tasks()).without_entry_animation();
    std_layout(&mut g, 600.0)?;
    g.set_active(Some((3, 0)));
    let text = some(g.active_text(), "milestone without tooltip")?;
    check(
        text.contains("milestone"),
        format!("milestone tooltip: {text}"),
    )
}

#[test]
fn gantt_table_headers_and_milestone_duration() -> R {
    let g = Md3Gantt::gantt(tasks());
    let table = g.data_table();
    check(
        table.headers
            == [
                "Task",
                "Start",
                "End",
                "Duration (days)",
                "Complete (%)",
                "Depends on",
            ],
        format!("headers {:?}", table.headers),
    )?;
    let milestone = &table.rows[3].1;
    check(
        milestone[2] == iron_engine_ui::charts::TableValue::Num(0.0),
        format!("milestone duration: {:?}", milestone[2]),
    )
}

#[test]
fn gantt_hit_by_row_returns_that_row() -> R {
    let mut g = Md3Gantt::gantt(tasks()).without_entry_animation();
    let rect = std_layout(&mut g, 600.0)?;
    let theme = ThemeManager::default();
    frame(&g, rect, &theme);
    for row in 0..tasks().len() {
        let (x, y) = some(g.anchor(rect, row, 0), "row without anchor")?;
        let hit = some(g.hit(rect, x, y), "hit without a row")?;
        check(hit.0 == row, format!("row {row} hit {hit:?}"))?;
    }
    Ok(())
}

#[test]
fn large_gantt_renders_settled_frame_within_budget() -> R {
    let theme = ThemeManager::default();
    let n = 2_000;
    let tasks: Vec<GanttTask> = (0..n)
        .map(|i| {
            let start = START + ((i * 37) % 300) as f64 * DAY;
            let len = ((i * 13) % 20 + 1) as f64 * DAY;
            let mut t = GanttTask::new(format!("T{i}"), start, start + len)
                .with_progress((i % 10) as f64 / 10.0)
                .with_color(i % 6);
            if i > 0 && i % 5 == 0 {
                t = t.with_dependencies(vec![i - 1]);
            }
            t
        })
        .collect();
    let mut g = Md3Gantt::gantt(tasks).without_entry_animation();
    let rect = std_layout(&mut g, 800.0)?;
    frame(&g, rect, &theme);
    let info = some(g.last_raster(), "gantt without rasterization")?;
    check(
        info.points == n,
        format!("gantt: {} rows, expected {n}", info.points),
    )?;
    settles_after_one_raster(&g, rect, &theme, "gantt")?;
    time_budget(info.micros, "gantt")
}
