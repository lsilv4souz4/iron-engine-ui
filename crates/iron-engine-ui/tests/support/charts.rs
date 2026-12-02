#![allow(dead_code)]

use iron_engine_ui::charts::{EntryStyle, Md3Chart, Md3Plot, PlotSpec, Series};
use iron_engine_ui::render::PaintCommand;

use super::*;

pub type R = Result<(), String>;

pub fn check(cond: bool, msg: impl Into<String>) -> R {
    if cond {
        Ok(())
    } else {
        Err(msg.into())
    }
}

pub fn frame(w: &dyn Widget, rect: LayoutRect, theme: &ThemeManager) -> Vec<PaintCommand> {
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render(rect, rect, theme, &mut prims);
    w.render_text(rect, rect, theme, &mut text);
    let mut out = Vec::new();
    w.ordered_paint(rect, rect, theme, &prims, &text, false, &mut out);
    out
}

pub fn some<T>(value: Option<T>, msg: &str) -> Result<T, String> {
    value.ok_or_else(|| msg.to_string())
}

pub fn settle_and_idle<S: PlotSpec + 'static>(
    name: &str,
    c: &mut Md3Plot<S>,
    rect: LayoutRect,
) -> R {
    let theme = ThemeManager::default();
    let mut frames = 0;
    loop {
        frame(c, rect, &theme);
        if !c.tick(FRAME) {
            break;
        }
        frames += 1;
        check(frames < 600, format!("{name}: entry does not settle"))?;
    }
    frame(c, rect, &theme);
    let base = c.rasters_built();
    for _ in 0..2 {
        frame(c, rect, &theme);
        check(!c.tick(FRAME), format!("{name}: rest still animates"))?;
    }
    frame(c, rect, &theme);
    check(
        c.rasters_built() == base,
        format!("{name}: frames at rest rasterize"),
    )
}

pub fn bars() -> Md3Chart {
    Md3Chart::bar(
        vec!["Jan".into(), "Feb".into(), "Mar".into()],
        vec![
            Series::from_values("2025", &[10.0, 20.0, 15.0]),
            Series::from_values("2026", &[12.0, 18.0, 30.0]),
        ],
    )
    .with_title("Sales")
}

pub fn has_texture(cmds: &[PaintCommand]) -> bool {
    cmds.iter()
        .any(|c| matches!(c, PaintCommand::ExternalTexture { .. }))
}

pub fn rasters_for_style<S: PlotSpec + 'static>(
    name: &str,
    style: EntryStyle,
    make: &impl Fn() -> Md3Plot<S>,
) -> Result<u64, String> {
    let mut c = make().with_entry_style(style);
    let rect = std_layout(&mut c, 500.0)?;
    let theme = ThemeManager::default();
    let mut frames = 0;
    loop {
        frame(&c, rect, &theme);
        if !c.tick(FRAME) {
            break;
        }
        frames += 1;
        check(frames < 600, format!("{name}: {style:?} does not settle"))?;
    }
    Ok(c.rasters_built())
}

pub fn check_kind<S: PlotSpec + 'static>(
    name: &str,
    prefix: &str,
    make: impl Fn() -> Md3Plot<S>,
) -> R {
    // Summary, navigation and tooltip.
    let mut c = make().without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    check(
        c.summary().starts_with(prefix),
        format!("{name}: summary {}", c.summary()),
    )?;
    c.handle_event(&key(RIGHT), rect);
    check(
        c.active().is_some(),
        format!("{name}: ArrowRight without an active item"),
    )?;
    check(
        c.active_text().is_some(),
        format!("{name}: active item without text"),
    )?;
    let first = c.active();
    c.handle_event(&key(END), rect);
    check(
        c.active().is_some(),
        format!("{name}: End without an active item"),
    )?;
    if c.spec().dims().0 > 1 {
        check(
            c.active() != first,
            format!("{name}: End did not change the active item"),
        )?;
    }

    // Tooltip after focus: more texts than without an active item.
    let mut plain = make().without_entry_animation();
    let rect_p = std_layout(&mut plain, 500.0)?;
    let (_, plain_text) = paint(&plain, rect_p);
    let mut focused = make().without_entry_animation();
    let rect_f = std_layout(&mut focused, 500.0)?;
    focused.handle_event(&DomEvent::new(DomEventKind::Focus), rect_f);
    check(
        focused.active().is_some(),
        format!("{name}: focus did not activate an item"),
    )?;
    let (_, focused_text) = paint(&focused, rect_f);
    check(
        focused_text.len() > plain_text.len(),
        format!(
            "{name}: tooltip missing ({} texts with focus, {} without)",
            focused_text.len(),
            plain_text.len()
        ),
    )?;

    // CSV: header and one line per table row.
    let csv = c.export_csv();
    let header = some(csv.lines().next(), "empty CSV")?;
    check(!header.is_empty(), format!("{name}: CSV header empty"))?;
    let rows = c.data_table().rows.len();
    check(
        csv.lines().count() == rows + 1,
        format!(
            "{name}: CSV with {} lines, expected {}",
            csv.lines().count(),
            rows + 1
        ),
    )?;

    // Accessibility: table and cells.
    let q = A11yQuery::of_widget(&c, rect);
    check(
        !q.by_role(AccessibilityRole::Table).is_empty(),
        format!("{name}: no table node"),
    )?;
    check(
        !q.by_role(AccessibilityRole::Cell).is_empty(),
        format!("{name}: no cell nodes"),
    )?;
    q.assert_tree_valid()
        .map_err(|e| format!("{name}: invalid tree: {e}"))?;

    // Entry settles and then goes idle.
    let mut animated = make();
    let rect_a = std_layout(&mut animated, 500.0)?;
    settle_and_idle(name, &mut animated, rect_a)?;

    // Fade entry: at most two rasterizations.
    let mut fade = make().with_entry_style(EntryStyle::Fade);
    let rect_fade = std_layout(&mut fade, 500.0)?;
    let theme = ThemeManager::default();
    let mut frames = 0;
    loop {
        frame(&fade, rect_fade, &theme);
        if !fade.tick(FRAME) {
            break;
        }
        frames += 1;
        check(frames < 600, format!("{name}: Fade does not settle"))?;
    }
    check(
        fade.rasters_built() <= 2,
        format!("{name}: Fade rasterized {} times", fade.rasters_built()),
    )?;

    // Grow entry: at most two rasterizations.
    let grown = rasters_for_style(name, EntryStyle::Grow, &make)?;
    check(grown <= 2, format!("{name}: Grow rasterized {grown} times"))
}
