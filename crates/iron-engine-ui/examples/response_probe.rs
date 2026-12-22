//! Reproducible CPU probe, not input-to-photon or GPU presentation measurement.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    layout::LayoutEngine,
    prelude::*,
};
use std::time::Instant;
#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
}
impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>, atlas: &mut iron_engine_ui::text::GlyphAtlas) {
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(900.0, 1200.0),
            &ThemeManager::default(),
            900.0,
            1200.0,
            &mut RenderOutput::new(
                &mut self.p,
                &mut self.text,
                &mut self.op,
                &mut self.ot,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
        atlas.prepare_scene();
        for command in self.text.iter().chain(&self.ot) {
            if command.clip_bounds[2] <= 0.0 || command.clip_bounds[3] <= 0.0 {
                continue;
            }
            if let Some((cp, style)) = command.material_symbol {
                let _ = atlas.get_or_rasterize_symbol(cp, style, command.size_pt);
            } else if let Some(path) = command.vector_data() {
                let _ = atlas.get_or_rasterize_icon(path, command.size_pt);
            } else {
                for glyph in
                    &iron_engine_ui::text::layout::TextLayout::shape(&command.text, command.size_pt)
                        .glyphs
                {
                    let _ = atlas.get_or_rasterize_shaped(glyph, command.size_pt);
                }
            }
        }
    }
}
fn stats(name: &str, mut samples: Vec<f64>) {
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    println!(
        "{name},{n},{:.3},{:.3},{:.3}",
        samples[(n * 50).div_ceil(100) - 1],
        samples[(n * 95).div_ceil(100) - 1],
        samples[(n * 99).div_ceil(100) - 1]
    );
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cold = Instant::now();
    let output = Md3Text::new("Count 0");
    let signal = output.signal();
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let button = Md3Button::new("Increment", ButtonVariant::Filled).with_on_click(move || {
        count.set(count.get() + 1);
        signal.set(format!("Count {}", count.get()));
    });
    let id = button.id();
    let content = FlexContainer::col()
        .with_child(button)
        .with_child(output)
        .with_child(Md3TextField::new("Name"))
        .with_child(
            AdaptiveBox::new(700.0)
                .with_child(Md3DatePicker::new(2024, 2))
                .with_child(Md3TimePicker::new(10, 30, false)),
        )
        .with_child(Md3ColorPicker::default());
    let mut root: Box<dyn Widget> = Box::new(Md3ScrollView::new(content));
    let mut frame = Frame::default();
    let mut atlas = iron_engine_ui::text::GlyphAtlas::new(2048);
    frame.draw(&mut root, &mut atlas);
    println!(
        "cpu_cold_setup_layout_shape_raster_us,{:.3}",
        cold.elapsed().as_secs_f64() * 1e6
    );
    let mut manager = InteractionManager::new();
    let mut dispatch = Vec::new();
    let mut frames = Vec::new();
    for i in 0..1100 {
        let r = frame.boxes[&id];
        let p = LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5);
        let begin = Instant::now();
        manager.on_pointer_down(p, 0, &frame.hits, &mut root, &frame.boxes);
        manager.on_pointer_up(p, 0, &frame.hits, &mut root, &frame.boxes);
        let duration = begin.elapsed().as_secs_f64() * 1e6;
        let begin = Instant::now();
        frame.draw(&mut root, &mut atlas);
        let frame_us = begin.elapsed().as_secs_f64() * 1e6;
        if i >= 100 {
            dispatch.push(duration);
            frames.push(frame_us);
        }
    }
    println!("scenario,samples,p50_us,p95_us,p99_us");
    // Export after the measured loop; disk I/O must not affect the samples.
    if let Some(path) = std::env::args_os().nth(1) {
        use std::io::Write;
        let mut writer = std::io::BufWriter::new(std::fs::File::create(path)?);
        writeln!(
            writer,
            "sample,pointer_down_up_dispatch_us,layout_commands_shape_cpu_raster_us"
        )?;
        for (i, (input, frame)) in dispatch.iter().zip(&frames).enumerate() {
            writeln!(writer, "{i},{input:.3},{frame:.3}")?;
        }
        writer.flush()?;
    }
    stats("pointer_down_up_dispatch", dispatch);
    stats("layout_commands_shape_cpu_raster", frames);
    println!(
        "scope=CPU only; no queue submit, OS input or physical presentation; platform={} arch={}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    Ok(())
}
