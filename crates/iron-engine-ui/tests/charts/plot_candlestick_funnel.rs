//! Candlestick/OHLC, funnel and treemap in the `Md3Plot` frame. Uses the
//! same common contract as the other plot kinds (summary, navigation,
//! tooltip, CSV, accessibility, entry that settles and bounded Fade/Grow)
//! and adds the checks specific to each type.
#![cfg(feature = "charts")]

use crate::support;
use crate::support::charts::check;
use crate::support::charts::check_kind;
use crate::support::charts::frame;
use crate::support::charts::some;
use support::*;

use iron_engine_ui::charts::{
    Candle, CandleStyle, Candlestick, Md3Candlestick, Md3Funnel, Md3Plot, Md3Treemap, Treemap,
    TreemapNode,
};
use iron_engine_ui::core::theme::ThemeManager;

type R = Result<(), String>;

/// Deterministic daily candles: smooth trend with oscillation.
fn candles(n: usize) -> Vec<Candle> {
    const DAY: f64 = 86_400.0;
    const START: f64 = 1_767_225_600.0; // January 1, 2026, UTC
    (0..n)
        .map(|i| {
            let f = i as f64;
            let base = 100.0 + (f * 0.3).sin() * 5.0 + f * 0.1;
            let open = base;
            let close = base + ((i % 3) as f64 - 1.0) * 1.5;
            let high = open.max(close) + 1.0 + (i % 4) as f64 * 0.25;
            let low = open.min(close) - 1.0 - (i % 5) as f64 * 0.25;
            Candle::new(START + f * DAY, open, high, low, close)
        })
        .collect()
}

fn stages() -> Vec<(String, f64)> {
    vec![
        ("Visits".into(), 1000.0),
        ("Signups".into(), 400.0),
        ("Cart".into(), 150.0),
        ("Purchase".into(), 60.0),
    ]
}

fn tree_nodes() -> Vec<TreemapNode> {
    vec![
        TreemapNode::group(
            "Electronics",
            vec![
                TreemapNode::leaf("Phones", 420.0),
                TreemapNode::leaf("Laptops", 310.0),
            ],
        ),
        TreemapNode::group(
            "Home",
            vec![
                TreemapNode::leaf("Kitchen", 180.0),
                TreemapNode::leaf("Decor", 95.0),
                TreemapNode::leaf("Garden", 60.0),
            ],
        ),
    ]
}

#[test]
fn candlestick_common_contract() -> R {
    check_kind("candlestick", "Candlestick chart", || {
        Md3Candlestick::candlestick("PETR4", candles(60))
    })
}

#[test]
fn candlestick_ohlc_common_contract() -> R {
    check_kind("candlestick OHLC", "Candlestick chart", || {
        Md3Plot::new(
            Candlestick::new("PETR4", candles(60))
                .with_style(CandleStyle::Ohlc)
                .with_linear_x(),
        )
    })
}

#[test]
fn candlestick_ohlc_style_renders() -> R {
    let mut c = Md3Plot::new(Candlestick::new("PETR4", candles(60)).with_style(CandleStyle::Ohlc))
        .without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    let theme = ThemeManager::default();
    frame(&c, rect, &theme);
    let info = some(c.last_raster(), "OHLC without rasterization")?;
    check(info.points == 60, format!("OHLC: {} points", info.points))
}

#[test]
fn candlestick_table_and_legend() -> R {
    let c = Md3Candlestick::candlestick("PETR4", candles(5));
    let table = c.data_table();
    check(
        table.headers == ["Period", "Open", "High", "Low", "Close"],
        format!("headers {:?}", table.headers),
    )?;
    check(table.rows.len() == 5, format!("rows {}", table.rows.len()))?;
    let csv = c.export_csv();
    check(
        csv.lines().count() == 6,
        format!("CSV with {} lines", csv.lines().count()),
    )
}

#[test]
fn candlestick_hit_at_anchor_of_item_5_returns_item_5() -> R {
    let mut c = Md3Candlestick::candlestick("PETR4", candles(60)).without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    let theme = ThemeManager::default();
    frame(&c, rect, &theme);
    let (x, y) = some(c.anchor(rect, 5, 0), "candlestick without anchor at item 5")?;
    let hit = some(c.hit(rect, x, y), "hit without an item at the anchor")?;
    check(hit.0 == 5, format!("hit {hit:?}, expected item 5"))
}

#[test]
fn funnel_common_contract() -> R {
    check_kind("funnel", "Funnel", || Md3Funnel::funnel(stages()))
}

#[test]
fn funnel_csv_has_four_columns_and_percentages() -> R {
    let f = Md3Funnel::funnel(vec![("Visits".into(), 1000.0), ("Signups".into(), 400.0)]);
    let csv = f.export_csv();
    let header = some(csv.lines().next(), "empty CSV")?;
    check(header.split(',').count() == 4, format!("header {header}"))?;
    let second = some(csv.lines().nth(2), "no second stage in the CSV")?;
    let cols: Vec<&str> = second.split(',').collect();
    check(cols.len() == 4, format!("line {second}"))?;
    check(
        cols[2] == "40",
        format!("% of first of the second stage: {}", cols[2]),
    )?;
    let table = f.data_table();
    let pct_col = some(
        table.headers.iter().position(|h| h == "% of first"),
        "no % of first column",
    )?;
    let value = table.rows.get(1).and_then(|r| r.1.get(pct_col - 1));
    check(
        value == Some(&iron_engine_ui::charts::TableValue::Num(40.0)),
        format!("table: {value:?}"),
    )
}

#[test]
fn funnel_tooltip_of_later_stage_mentions_share_of_start() -> R {
    let mut f = Md3Funnel::funnel(stages()).without_entry_animation();
    std_layout(&mut f, 500.0)?;
    f.set_active(Some((1, 0)));
    let text = some(f.active_text(), "stage 2 without tooltip")?;
    check(
        text.contains("% of first"),
        format!("stage 2 tooltip: {text}"),
    )
}

#[test]
fn treemap_common_contract() -> R {
    check_kind("treemap", "Treemap", || Md3Treemap::treemap(tree_nodes()))
}

#[test]
fn treemap_hit_at_each_leaf_anchor_returns_that_leaf() -> R {
    let mut t = Md3Treemap::treemap(tree_nodes()).without_entry_animation();
    let rect = std_layout(&mut t, 500.0)?;
    let theme = ThemeManager::default();
    frame(&t, rect, &theme);
    let leaves = t.data_table().rows.len();
    check(leaves == 5, format!("leaves {leaves}, expected 5"))?;
    for r in 0..leaves {
        let (x, y) = some(t.anchor(rect, r, 0), "leaf without anchor")?;
        let hit = some(t.hit(rect, x, y), "hit without a leaf at the anchor")?;
        check(hit.0 == r, format!("anchor of leaf {r} hit {hit:?}"))?;
    }
    Ok(())
}

#[test]
fn treemap_zero_value_leaf_is_kept_in_table() -> R {
    let items = [("Empty", 0.0), ("Full", 10.0), ("Other", 5.0)]
        .map(|(name, value)| (name.to_string(), value))
        .to_vec();
    let mut t = Md3Plot::new(Treemap::from_values(items)).without_entry_animation();
    let rect = std_layout(&mut t, 400.0)?;
    let theme = ThemeManager::default();
    frame(&t, rect, &theme);
    let table = t.data_table();
    check(
        table.rows.iter().any(|r| r.0 == "Empty"),
        "zero-value leaf vanished from the table",
    )?;
    let csv = t.export_csv();
    check(
        csv.contains("Empty"),
        "zero-value leaf vanished from the CSV",
    )
}

#[test]
fn treemap_leaf_count_from_values_matches_input() -> R {
    let items: Vec<(String, f64)> = (0..12)
        .map(|i| (format!("I{i}"), f64::from(i + 1)))
        .collect();
    let t = Md3Plot::new(Treemap::from_values(items.clone())).without_entry_animation();
    check(
        t.data_table().rows.len() == items.len(),
        format!("rows {}", t.data_table().rows.len()),
    )
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
fn large_candlestick_renders_one_settled_frame_within_budget() -> R {
    let theme = ThemeManager::default();
    let mut c = Md3Candlestick::candlestick("Large", candles(10_000)).without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    frame(&c, rect, &theme);
    let info = some(c.last_raster(), "candlestick without rasterization")?;
    check(
        info.points == 10_000,
        format!("candlestick: {} points, expected 10,000", info.points),
    )?;
    if !cfg!(debug_assertions) && time_budgets() {
        check(
            info.micros < 16_000,
            format!("candlestick: {} µs", info.micros),
        )?;
    }
    Ok(())
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
fn large_treemap_renders_one_settled_frame_within_budget() -> R {
    let theme = ThemeManager::default();
    let leaves: Vec<TreemapNode> = (0..10_000)
        .map(|i| TreemapNode::leaf(format!("L{i}"), f64::from((i * 37) % 101) + 1.0))
        .collect();
    let mut t = Md3Treemap::treemap(leaves).without_entry_animation();
    let rect = std_layout(&mut t, 800.0)?;
    frame(&t, rect, &theme);
    let info = some(t.last_raster(), "treemap without rasterization")?;
    check(info.points > 0, "treemap: no rectangle rasterized")?;
    if !cfg!(debug_assertions) && time_budgets() {
        check(info.micros < 16_000, format!("treemap: {} µs", info.micros))?;
    }
    Ok(())
}
