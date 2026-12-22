//! Dump of the computed geometry of every gallery page.
//!
//! Test-only harness used to prove that a dependency upgrade (the layout engine, accesskit)
//! does not move anything. Each catalog page is built, settled headless the way
//! the host does it, and then its layout boxes, text positions, hit boxes and
//! paint commands are written in a stable textual form. Widget ids are global
//! counters, so boxes are keyed by their path in the widget tree instead.
//!
//! Run with `IRON_GEOMETRY_DUMP=<dir>` to write `layout.txt` and `scene.txt`
//! into `<dir>`; without the variable the test only checks determinism.
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::{core::widget::RenderOutput, layout::LayoutEngine, prelude::*};
use std::{collections::HashMap, fmt::Write as _};

const WIDTHS: [f32; 3] = [360.0, 900.0, 1400.0];
const HEIGHT: f32 = 1800.0;

#[derive(Default)]
struct Captured {
    scene: Vec<iron_engine_ui::render::PaintCommand>,
    overlays: Vec<iron_engine_ui::render::PaintCommand>,
    text: Vec<TextDrawCommand>,
    overlay_text: Vec<TextDrawCommand>,
    hits: Vec<iron_engine_ui::core::interaction::WidgetHitBox>,
    boxes: LayoutBoxes,
    converged: bool,
}

fn frame(root: &mut Box<dyn Widget>, width: f32, retained: &mut Option<LayoutEngine>) -> Captured {
    let mut c = Captured::default();
    let (mut instances, mut overlay_instances) = (Vec::new(), Vec::new());
    let mut fresh = LayoutEngine::new();
    // With `retained` the same engine (and its layout tree) serves every frame.
    let engine = retained.as_mut().unwrap_or(&mut fresh);
    let mut output = RenderOutput::new(
        &mut instances,
        &mut c.text,
        &mut overlay_instances,
        &mut c.overlay_text,
        &mut c.hits,
        &mut c.boxes,
    );
    output.scene = Some(&mut c.scene);
    output.overlay_scene = Some(&mut c.overlays);
    render_widget_tree(
        root,
        engine,
        &CssContext::new(width, HEIGHT),
        &ThemeManager::default(),
        width,
        HEIGHT,
        &mut output,
    );
    root.update_layout_boxes(&c.boxes);
    c.converged = engine.stabilization.converged;
    c
}

fn collect_paths(widget: &dyn Widget, path: &str, out: &mut HashMap<WidgetId, String>) {
    out.insert(widget.id(), path.to_owned());
    for (index, child) in widget.children().iter().enumerate() {
        collect_paths(child.as_ref(), &format!("{path}/{index}"), out);
    }
}

fn rect(r: &LayoutRect) -> String {
    format!("{:.3},{:.3},{:.3},{:.3}", r.x, r.y, r.width, r.height)
}

fn path_of(paths: &HashMap<WidgetId, String>, id: WidgetId) -> String {
    paths
        .get(&id)
        .cloned()
        .unwrap_or_else(|| "<fora-da-arvore>".to_owned())
}

/// Builds the page, settles it with simulated time and dumps the final frame.
/// Texture handles are process-wide counters (a page mounted twice gets new
/// ones): the dump keeps the command, not the number.
fn without_texture_ids(debug: &str) -> String {
    // Texture and vector-scene handles are process-wide counters: a page
    // built twice draws the same thing under different numbers.
    let mut text = debug.to_owned();
    for tag in ["TextureHandle(", "VectorHandle { id: "] {
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(at) = rest.find(tag) {
            out.push_str(&rest[..at + tag.len()]);
            rest = rest[at + tag.len()..].trim_start_matches(|c: char| c.is_ascii_digit());
            out.push('_');
        }
        out.push_str(rest);
        text = out;
    }
    text
}

fn dump_page(
    factory: fn() -> Box<dyn Widget>,
    width: f32,
    retained: bool,
    layout: &mut String,
    scene: &mut String,
) {
    let mut root = factory();
    let mut engine = retained.then(LayoutEngine::new);
    // Settle: until the page stops asking for frames and no image decode is
    // still running. A decode asks for no frame (it wakes the host when it
    // lands, and this test has no host), so it is waited for here, for at
    // most ~10 s. Without that, in release the frames ran out before a
    // decode landed and the dump showed the placeholder.
    let decoding = iron_engine_ui::widgets::image_decodes_in_flight;
    for pass in 0..2000 {
        frame(&mut root, width, &mut engine);
        let busy = root.tick(1.0);
        if !busy && decoding() == 0 {
            break;
        }
        if !busy || pass >= 20 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    // Two more passes so boxes fed back by update_layout_boxes are applied.
    frame(&mut root, width, &mut engine);
    let c = frame(&mut root, width, &mut engine);
    let mut paths = HashMap::new();
    collect_paths(root.as_ref(), "r", &mut paths);

    let _ = writeln!(layout, "  converged={}", c.converged);
    let mut boxes: Vec<_> = c
        .boxes
        .iter()
        .map(|(id, r)| (path_of(&paths, *id), rect(r)))
        .collect();
    boxes.sort();
    let _ = writeln!(layout, "  boxes={}", boxes.len());
    for (path, r) in &boxes {
        let _ = writeln!(layout, "    box {path} {r}");
    }
    for (kind, list) in [("text", &c.text), ("overlay_text", &c.overlay_text)] {
        let _ = writeln!(layout, "  {kind}={}", list.len());
        for t in list.iter() {
            let label = t.text.escape_debug();
            let _ = writeln!(
                layout,
                "    {kind} {:.3},{:.3} size={} clip={:.3},{:.3},{:.3},{:.3} '{label}'",
                t.x,
                t.baseline_y,
                t.size_pt,
                t.clip_bounds[0],
                t.clip_bounds[1],
                t.clip_bounds[2],
                t.clip_bounds[3]
            );
        }
    }
    let _ = writeln!(layout, "  hits={}", c.hits.len());
    for h in &c.hits {
        let _ = writeln!(
            layout,
            "    hit {} rect={} clip={} z={} focusable={}",
            path_of(&paths, h.id),
            rect(&h.rect),
            rect(&h.clip),
            h.z_layer,
            h.is_focusable
        );
    }
    let _ = writeln!(
        scene,
        "  scene={}",
        without_texture_ids(&format!("{:?}", c.scene))
    );
    let _ = writeln!(scene, "  overlays={:?}", c.overlays);
}

fn dump_catalog(retained: bool) -> (String, String) {
    let (mut layout, mut scene) = (String::new(), String::new());
    for item in crate::catalog::get_catalog() {
        for width in WIDTHS {
            let header = format!("page {} width={width}", item.id);
            let _ = writeln!(layout, "{header}");
            let _ = writeln!(scene, "{header}");
            dump_page(item.build, width, retained, &mut layout, &mut scene);
        }
    }
    (layout, scene)
}

#[test]
fn gallery_geometry_dump_is_deterministic() {
    let (layout, scene) = dump_catalog(false);
    let (layout_again, scene_again) = dump_catalog(false);
    assert!(layout == layout_again, "layout dump must be deterministic");
    assert!(scene == scene_again, "scene dump must be deterministic");
    if let Some(dir) = std::env::var_os("IRON_GEOMETRY_DUMP") {
        let dir = std::path::PathBuf::from(dir);
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join("layout.txt"), &layout))
            .and_then(|()| std::fs::write(dir.join("scene.txt"), &scene));
        assert!(written.is_ok(), "could not write dump: {written:?}");
    }
}

/// A layout tree retained across the whole settle sequence (and the
/// widgets state changes between frames) lays out exactly like a tree rebuilt
/// from scratch every frame: boxes, text, hit boxes and paint commands.
#[test]
fn retained_engine_dump_matches_the_fresh_engine_dump() {
    let (layout, scene) = dump_catalog(false);
    let (retained_layout, retained_scene) = dump_catalog(true);
    assert!(
        layout == retained_layout,
        "retained layout dump differs from the fresh one: {}",
        first_difference(&layout, &retained_layout)
    );
    assert!(
        scene == retained_scene,
        "retained scene dump differs from the fresh one: {}",
        first_difference(&scene, &retained_scene)
    );
}

/// The first line where two dumps part, with its neighbours, for a failure
/// message that says what moved.
fn first_difference(fresh: &str, retained: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (fresh.lines().collect(), retained.lines().collect());
    let at = a
        .iter()
        .zip(&b)
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()));
    // Inside a long line, the part around the first byte that differs.
    let (x, y) = (
        a.get(at).copied().unwrap_or_default(),
        b.get(at).copied().unwrap_or_default(),
    );
    let byte = x
        .bytes()
        .zip(y.bytes())
        .position(|(p, q)| p != q)
        .unwrap_or(x.len().min(y.len()));
    let around = |line: &str| {
        let start = (byte.saturating_sub(160)..=byte)
            .find(|&i| line.is_char_boundary(i))
            .unwrap_or(0);
        let end = (byte + 160..line.len())
            .find(|&i| line.is_char_boundary(i))
            .unwrap_or(line.len());
        line.get(start..end).unwrap_or_default().to_owned()
    };
    let from = at.saturating_sub(3);
    let show = |lines: &[&str]| {
        lines
            .iter()
            .skip(from)
            .take(6)
            .copied()
            .collect::<Vec<_>>()
            .join(
                "
",
            )
    };
    format!(
        "line {} of {}/{}, byte {byte}
--- fresh
{}
--- retained
{}
--- fresh, at the byte
{}
--- retained, at the byte
{}",
        at + 1,
        a.len(),
        b.len(),
        show(&a),
        show(&b),
        around(x),
        around(y)
    )
}
