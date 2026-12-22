//! Bounded CPU workload probe. Does not create windows, submit GPU work or measure display latency.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::prelude::motion::Md3MotionView;
use iron_engine_ui::prelude::motion::MotionController;
use iron_engine_ui::prelude::motion::MotionKind;
use iron_engine_ui::{
    core::{accessibility::AccessibilityTree, widget::RenderOutput},
    layout::LayoutEngine,
    prelude::*,
    text::{layout::TextLayout, GlyphAtlas},
};
use std::{hint::black_box, time::Instant};
fn percentile(samples: &mut [f64], percent: usize) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[(samples.len() * percent).div_ceil(100).saturating_sub(1)]
}
fn report(
    name: &str,
    budget: usize,
    samples: &mut [f64],
    stats: iron_engine_ui::text::layout::TextCacheStats,
) {
    let p50 = percentile(samples, 50);
    let p95 = percentile(samples, 95);
    let p99 = percentile(samples, 99);
    println!(
        "{name},{budget},{},{p50:.3},{p95:.3},{p99:.3},{},{},{},{}",
        samples.len(),
        stats.hits,
        stats.misses,
        stats.evictions,
        stats.peak_retained_bytes
    );
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    eprintln!(
        "CPU only; {} {}; processor={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default()
    );
    println!("scenario,cache_budget_bytes,samples,p50_us,p95_us,p99_us,cache_hits,cache_misses,cache_evictions,cache_peak_payload_bytes");
    let mut metrics = UiMetrics::default();
    for arg in std::env::args().skip(1) {
        if let Some(scale) = arg.strip_prefix("--text-scale=") {
            metrics = metrics.with_text_scale(scale.parse()?)?;
        }
        if let Some(density) = arg.strip_prefix("--density=") {
            metrics = metrics.with_density(match density {
                "compact" => UiDensity::Compact,
                "standard" => UiDensity::Standard,
                "comfortable" => UiDensity::Comfortable,
                _ => return Err("Unknown density".into()),
            });
        }
    }
    eprintln!("Global metrics: {metrics:?}");
    let corpus: Vec<_> = (0..128)
        .map(|i| format!("{i}: Acentos café e\u{301} · Rust 👩‍💻 · 日本 · אבג · office ligatures"))
        .collect();
    for budget in [0, 32 * 1024, 8 * 1024 * 1024] {
        TextLayout::clear_cache();
        TextLayout::set_cache_budget(budget)?;
        for text in &corpus {
            black_box(TextLayout::shape(text, 16));
        }
        TextLayout::reset_cache_stats();
        let mut samples = vec![];
        for _ in 0..64 {
            let start = Instant::now();
            for text in &corpus {
                black_box(TextLayout::shape(text, 16));
            }
            samples.push(start.elapsed().as_secs_f64() * 1e6);
        }
        report(
            "128_mixed_text_runs",
            budget,
            &mut samples,
            TextLayout::cache_stats(),
        );
    }
    TextLayout::set_cache_budget(8 * 1024 * 1024)?;
    for scenario in ["form_100", "mdi_subtrees", "motion_vector_paths"] {
        let motion = MotionController::default();
        motion.set_target(1.0);
        let mut form = FlexContainer::col();
        form.style.gap_row = CssValue::Dp(8.);
        for (index, text) in corpus.iter().enumerate().take(20) {
            form.add_child(Md3TextField::new(format!("Field {index}")).with_value(text.clone()));
            form.add_child(Md3Button::new(
                format!("Action {index}"),
                ButtonVariant::Tonal,
            ));
            form.add_child(Md3Text::new(text.clone()));
            form.add_child(Md3Chip::new(format!("Chip {index}")));
            form.add_child(Md3Checkbox::new(CheckState::Checked));
        }
        let mut root: Box<dyn Widget> = match scenario {
            "mdi_subtrees" => Box::new(
                FlexContainer::col()
                    .with_child(
                        Md3InternalWindow::new("Editor", 8., 8., 480., 500.)
                            .with_child(Md3ScrollView::new(form)),
                    )
                    .with_child(
                        Md3InternalWindow::new("Inspector", 500., 30., 320., 340.)
                            .with_child(Md3CodeEditor::from_text(&corpus.join("\n"))),
                    ),
            ),
            "motion_vector_paths" => Box::new(
                FlexContainer::col()
                    .with_child(Md3MotionView::new(MotionKind::Morph, motion.clone()))
                    .with_child(Md3MotionView::new(MotionKind::Ripple, motion.clone()))
                    .with_child(Md3MotionView::new(MotionKind::Spring, motion.clone())),
            ),
            _ => Box::new(Md3ScrollView::new(form)),
        };
        let mut atlas = GlyphAtlas::new(2048);
        let mut engine = LayoutEngine::new();
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(metrics);
        let (mut p, mut t, mut op, mut ot, mut hits, mut boxes) = (
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            LayoutBoxes::default(),
        );
        let mut samples = vec![];
        TextLayout::clear_cache();
        TextLayout::reset_cache_stats();
        for iteration in 0..104 {
            let start = Instant::now();
            if iteration % 20 == 0 {
                motion.reverse();
            }
            root.tick(1. / 120.);
            let width = if iteration % 2 == 0 { 640. } else { 1080. };
            render_widget_tree(
                &mut root,
                &mut engine,
                &CssContext::new(width, 720.),
                &theme,
                width,
                720.,
                &mut RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes),
            );
            assert!(engine.stabilization.converged);
            black_box(AccessibilityTree::build_from_tree(root.as_ref(), &boxes));
            atlas.prepare_scene();
            for command in t.iter().chain(&ot) {
                if command.clip_bounds[2] <= 0. || command.clip_bounds[3] <= 0. {
                    continue;
                }
                if let Some(path) = command.vector_data() {
                    black_box(atlas.get_or_rasterize_icon(path, command.size_pt));
                } else {
                    for glyph in &TextLayout::shape(&command.text, command.size_pt).glyphs {
                        black_box(atlas.get_or_rasterize_shaped(glyph, command.size_pt));
                    }
                }
            }
            let elapsed = start.elapsed().as_secs_f64() * 1e6;
            if iteration == 0 {
                eprintln!("Cold first {scenario}: {elapsed:.3} us (font DB already initialized by corpus)");
            }
            if iteration >= 8 {
                samples.push(elapsed);
            }
        }
        report(
            scenario,
            8 * 1024 * 1024,
            &mut samples,
            TextLayout::cache_stats(),
        );
        eprintln!("Wrap cache {scenario}: {:?}", TextLayout::cache_stats());
    }
    Ok(())
}
