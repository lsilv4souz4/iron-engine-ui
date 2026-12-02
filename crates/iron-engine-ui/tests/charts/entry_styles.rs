//! Entry styles of `Md3Chart` (`EntryStyle`). Each style
//! rasterizes at most a few times, the entry settles, reduced motion
//! skips the entry and bars ignore the style.
#![cfg(feature = "charts")]

use crate::support;
use crate::support::charts::check;
use crate::support::charts::frame;
use crate::support::charts::has_texture;
use support::*;

use iron_engine_ui::charts::{EntryStyle, Md3Chart, Series};
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::render::PaintCommand;

type R = Result<(), String>;

const STYLES: [EntryStyle; 5] = [
    EntryStyle::Draw,
    EntryStyle::Wipe,
    EntryStyle::Fade,
    EntryStyle::Grow,
    EntryStyle::Spin,
];

const KINDS: [&str; 6] = ["line", "area", "bars", "scatter", "pie", "donut"];

fn labels() -> Vec<String> {
    vec!["a".into(), "b".into(), "c".into()]
}

fn chart_of(kind: &str, style: EntryStyle) -> Result<Md3Chart, String> {
    let chart = match kind {
        "line" => Md3Chart::line(vec![
            Series::from_values("Revenue", &[3.0, 5.0, 4.0, 8.0, 6.0]),
            Series::from_values("Cost", &[2.0, 2.5, 3.0, 3.5, 4.0]),
        ]),
        "area" => Md3Chart::area(vec![Series::from_values(
            "Visits",
            &[120.0, 180.0, 150.0, 220.0],
        )]),
        "bars" => Md3Chart::bar(
            labels(),
            vec![
                Series::from_values("2025", &[10.0, 20.0, 15.0]),
                Series::from_values("2026", &[12.0, 18.0, 30.0]),
            ],
        ),
        "scatter" => Md3Chart::scatter(vec![Series::new(
            "P",
            (0..10).map(|i| (f64::from(i), f64::from(i * i))).collect(),
        )]),
        "pie" => Md3Chart::pie(labels(), &[1.0, 2.0, 3.0]),
        "donut" => Md3Chart::donut(labels(), &[1.0, 2.0, 3.0]),
        other => return Err(format!("unknown kind: {other}")),
    };
    Ok(chart.with_entry_style(style))
}

/// Runs the whole entry; returns one frame per step (including the final one)
/// and the total number of rasterizations.
fn entry_frames(mut c: Md3Chart) -> Result<(Vec<Vec<PaintCommand>>, u64), String> {
    let rect = std_layout(&mut c, 500.0)?;
    let theme = ThemeManager::default();
    let mut frames = Vec::new();
    loop {
        frames.push(frame(&c, rect, &theme));
        if !c.tick(FRAME) {
            break;
        }
        check(frames.len() < 600, "entry does not settle")?;
    }
    frames.push(frame(&c, rect, &theme));
    Ok((frames, c.rasters_built()))
}

/// Intermediate frames (without the first and the last).
fn mid(frames: &[Vec<PaintCommand>]) -> &[Vec<PaintCommand>] {
    frames.get(1..frames.len().saturating_sub(1)).unwrap_or(&[])
}

#[test]
fn default_style_is_draw_and_line_entry_rasterizes_every_frame() -> R {
    let c = Md3Chart::line(vec![Series::from_values("R", &[1.0, 2.0, 3.0])]);
    check(c.entry_style() == EntryStyle::Draw, "default style is Draw")?;
    let (frames, rasters) = entry_frames(c)?;
    check(frames.len() > 5, "the entry animates")?;
    check(
        rasters > 4,
        format!("line in Draw: {rasters} rasterizations"),
    )
}

#[test]
fn wipe_on_line_and_area_rasterizes_at_most_twice() -> R {
    for kind in ["line", "area"] {
        let (frames, rasters) = entry_frames(chart_of(kind, EntryStyle::Wipe)?)?;
        check(frames.len() > 5, format!("{kind}: the entry animates"))?;
        check(
            rasters <= 2,
            format!("{kind} in Wipe: {rasters} rasterizations"),
        )?;
    }
    Ok(())
}

#[test]
fn fade_on_line_scatter_and_pie_rasterizes_at_most_twice() -> R {
    for kind in ["line", "scatter", "pie"] {
        let (frames, rasters) = entry_frames(chart_of(kind, EntryStyle::Fade)?)?;
        check(frames.len() > 5, format!("{kind}: the entry animates"))?;
        check(
            rasters <= 2,
            format!("{kind} in Fade: {rasters} rasterizations"),
        )?;
    }
    Ok(())
}

#[test]
fn scatter_grow_draws_points_without_texture_mid_entry() -> R {
    let (frames, rasters) = entry_frames(chart_of("scatter", EntryStyle::Grow)?)?;
    check(
        mid(&frames).iter().any(|f| !has_texture(f)),
        "some intermediate frame without ExternalTexture",
    )?;
    check(
        rasters <= 1,
        format!("scatter in Grow: {rasters} rasterizations"),
    )
}

#[test]
fn pie_spin_wraps_one_texture_in_one_transform_mid_entry() -> R {
    let (frames, _) = entry_frames(chart_of("pie", EntryStyle::Spin)?)?;
    let ok = mid(&frames).iter().any(|f| {
        let transforms: Vec<&Vec<PaintCommand>> = f
            .iter()
            .filter_map(|c| match c {
                PaintCommand::Transform { commands, .. } => Some(commands),
                _ => None,
            })
            .collect();
        match transforms.as_slice() {
            [only] => {
                only.iter()
                    .filter(|c| matches!(c, PaintCommand::ExternalTexture { .. }))
                    .count()
                    == 1
            }
            _ => false,
        }
    });
    check(ok, "pie in Spin: one Transform with one ExternalTexture")
}

#[test]
fn every_style_rasterizes_at_most_four_times_for_every_kind() -> R {
    // Draw re-rasterizes every frame by design (test `default_style_*`);
    // styles that do not apply fall back to Draw, so only the applicable
    // ones are listed.
    for kind in KINDS {
        for style in STYLES.into_iter().skip(1).filter(|s| applies(kind, *s)) {
            let (_, rasters) = entry_frames(chart_of(kind, style)?)?;
            check(
                rasters <= 4,
                format!("{kind} in {style:?}: {rasters} rasterizations"),
            )?;
        }
    }
    Ok(())
}

#[test]
fn reduced_motion_skips_entry_in_every_style() -> R {
    let theme = ThemeManager::default();
    for kind in KINDS {
        for style in STYLES {
            let mut c = chart_of(kind, style)?;
            c.set_reduced_motion(true);
            let rect = std_layout(&mut c, 500.0)?;
            check(
                !c.tick(FRAME),
                format!("{kind} in {style:?}: reduced motion still animates"),
            )?;
            let cmds = frame(&c, rect, &theme);
            check(
                !cmds.is_empty(),
                format!("{kind} in {style:?}: empty paint with reduced motion"),
            )?;
        }
    }
    Ok(())
}

/// Whether `style` has its own effect on type `kind` (otherwise it falls back to Draw).
fn applies(kind: &str, style: EntryStyle) -> bool {
    matches!(
        (kind, style),
        ("line" | "area", EntryStyle::Wipe | EntryStyle::Fade)
            | ("scatter", EntryStyle::Fade | EntryStyle::Grow)
            | (
                "pie" | "donut",
                EntryStyle::Spin | EntryStyle::Grow | EntryStyle::Fade
            )
    )
}

/// Strips the texture identifiers (process counters, distinct for
/// each chart built) from the text of a frame.
fn normalize(frame: &str) -> String {
    let mut out = String::with_capacity(frame.len());
    let mut rest = frame;
    while let Some(at) = rest.find("TextureHandle(") {
        let (head, tail) = rest.split_at(at + "TextureHandle(".len());
        out.push_str(head);
        match tail.find(')') {
            Some(close) => {
                out.push('#');
                rest = &tail[close..];
            }
            None => {
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Excerpt starting at the first difference between two texts (for the message).
fn first_diff(a: &str, b: &str) -> String {
    let at = a
        .bytes()
        .zip(b.bytes())
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()));
    let end = (at + 80).min(a.len());
    format!("at {at}: {:?}", a.get(at..end).unwrap_or(""))
}

#[test]
fn bars_ignore_the_entry_style() -> R {
    let (reference, _) = entry_frames(chart_of("bars", EntryStyle::Draw)?)?;
    for style in STYLES.into_iter().skip(1) {
        let (frames, _) = entry_frames(chart_of("bars", style)?)?;
        check(
            frames.len() == reference.len(),
            format!("bars in {style:?}: different frames"),
        )?;
        for (i, (a, b)) in reference.iter().zip(&frames).enumerate() {
            let (da, db) = (normalize(&format!("{a:?}")), normalize(&format!("{b:?}")));
            check(
                da == db,
                format!(
                    "bars in {style:?} frame {i} differs: {}",
                    first_diff(&da, &db)
                ),
            )?;
        }
    }
    Ok(())
}
