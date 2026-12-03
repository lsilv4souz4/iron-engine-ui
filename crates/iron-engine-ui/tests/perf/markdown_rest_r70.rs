//! A markdown page at rest. Frames requested from outside (the MCP's
//! paced frames during a wait) must be skipped whole by the paint cache and
//! must not rebuild the semantic tree. On the gallery's markdown page every
//! such frame repainted about 166 widgets and rebuilt the semantic tree.
use iron_engine_ui::core::diagnostics::UiDiagnostics;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::Md3ScrollView;
use iron_engine_ui::window::web_bridge::SemanticsSwitch;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: u32 = 1000;
const H: u32 = 800;

const SAMPLE: &str = r##"# Guide

Text with **bold**, *italic*, ~~strike~~ and `inline code`.

```rust
fn greet(name: &str) -> String {
    format!("Hello, {name}!")
}
```

> A block quote
> on two lines.

- First item
  - Nested item
- Second item

1. Write
2. Preview

- [x] Parser
- [ ] Table

See the [guide](https://m3.material.io) or <https://commonmark.org>.

| Feature | Status | Version |
|:--------|:------:|-------:|
| Tables | done | 12 |

---

![Gradient](gradient)
"##;

const CODE: &str = "```rust\nfn main() {\n    println!(\"Hi!\");\n}\n```\n\n```\ncargo run\n```\n";

const ALERTS: &str = "> [!NOTE]\n> Useful.\n\n> [!WARNING]\n> Careful.\n";

/// What `extra` frames requested with no change did, after the page settled.
struct Rest {
    /// Paint commands of the composed scene, settled and after the frames.
    scene: (usize, usize),
    skipped: u64,
    rendered: u64,
    rebuilds: u64,
    reasons: iron_engine_ui::core::paint_cache::RepaintReasons,
}

/// The images are decoded by jobs of the conductor's executors.
/// Next to other test binaries (the battery, or 8 copies at once: 3
/// failures in 64 runs) a decode finished inside the measured frames, and
/// a frame repainted. Waits, up to 10 s, for the executors to be empty, as
/// the MCP's `wait_for_idle` does, and as the gallery's rest test does.
fn wait_for_executors() {
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < end {
        let executors = iron_engine_runtime::conductor::executor_stats();
        let busy = [&executors.compute, &executors.io]
            .iter()
            .any(|e| e.queued > 0 || e.running > 0);
        if !busy {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn at_rest(root: impl Widget + 'static, extra: u64) -> Rest {
    let diagnostics = UiDiagnostics::new(64);
    let switch = SemanticsSwitch::new();
    switch.set(true);
    let mut app = WinitApp::new("markdown rest", W, H)
        .with_diagnostics(diagnostics.clone())
        .with_root(Md3ScrollView::new(root))
        .with_semantics_observer(switch, Box::new(|_, _| {}));
    let mut now = Instant::now();
    let mut frame = |app: &mut WinitApp| {
        now += Duration::from_millis(16);
        app.drain_pending_tasks();
        let animating = app.step_frame_with_now(now).1;
        assert!(app.build_main_scene(W, H));
        animating
    };
    // Settle: frames until nothing animates, then a few more.
    for _ in 0..600 {
        if !frame(&mut app) {
            break;
        }
    }
    // The decodes done, their results drained and painted.
    for _ in 0..2 {
        wait_for_executors();
        for _ in 0..4 {
            frame(&mut app);
        }
    }
    let settled = diagnostics.frame_counters().work.paint.widgets_rendered;
    assert!(settled > 0, "the probe drew nothing");
    let before = diagnostics.frame_counters();
    let scene_before = app.scene_commands().len();
    for _ in 0..extra {
        frame(&mut app);
    }
    let work = diagnostics.frame_counters().since(before).work;
    Rest {
        scene: (scene_before, app.scene_commands().len()),
        skipped: work.paint.frames_skipped,
        rendered: work.paint.widgets_rendered,
        rebuilds: work.accessibility_rebuilds,
        reasons: work.paint.repaint,
    }
}

fn assert_rest(name: &str, root: impl Widget + 'static) {
    let rest = at_rest(root, 7);
    assert_eq!(
        rest.scene.0, rest.scene.1,
        "{name}: the composed scene is the same"
    );
    assert!(
        rest.skipped == 7 && rest.rendered == 0 && rest.rebuilds == 0,
        "{name}: 7 frames with no change skipped {}, rendered {} widgets, rebuilt the \
         semantic tree {} times (repaint reasons {:?})",
        rest.skipped,
        rest.rendered,
        rest.rebuilds,
        rest.reasons
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn markdown_viewer_at_rest_skips_external_frames() {
    assert_rest("viewer", Md3Markdown::new(SAMPLE));
}

fn gradient(src: &str) -> Option<ImageSource> {
    (src == "gradient").then(|| {
        let bytes: Vec<u8> = (0..160u32 * 80)
            .flat_map(|i| [(i % 160) as u8, 0, 160, 255])
            .collect();
        ImageSource::rgba(160, 80, bytes)
    })
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn markdown_viewer_with_an_image_at_rest_skips_external_frames() {
    assert_rest(
        "viewer with image",
        Md3Markdown::new(SAMPLE).with_image_resolver(gradient),
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn markdown_editor_with_an_image_at_rest_skips_external_frames() {
    assert_rest(
        "editor with image",
        Md3MarkdownEditor::new(SAMPLE)
            .with_height(420.0)
            .with_image_resolver(gradient),
    );
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn markdown_code_blocks_with_copy_at_rest_skip_external_frames() {
    assert_rest("code copy", Md3Markdown::new(CODE).with_code_copy(true));
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn markdown_alerts_at_rest_skip_external_frames() {
    assert_rest("alerts", Md3Markdown::new(ALERTS));
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn markdown_editor_at_rest_skips_external_frames() {
    assert_rest("editor", Md3MarkdownEditor::new(SAMPLE).with_height(420.0));
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn selectable_text_at_rest_skips_external_frames() {
    assert_rest(
        "selectable text",
        Md3Text::new("<p><strong>hi</strong></p>").with_selectable(true),
    );
}

/// The reused ordered frame is the last one, not a stale one: a change after
/// rest paints again, and the scene shows it.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn an_ordered_screen_still_paints_a_change_after_rest() {
    let count = Signal::new(0u32);
    let mut col = FlexContainer::col();
    col.add_child(Md3Text::new(Prop::derived(move || {
        format!("count {}", count.get())
    })));
    col.add_child(Md3Markdown::new("![Gradient](gradient)").with_image_resolver(gradient));
    let diagnostics = UiDiagnostics::new(64);
    let mut app = WinitApp::new("markdown rest", W, H)
        .with_diagnostics(diagnostics.clone())
        .with_root(col);
    let mut now = Instant::now();
    let mut frame = |app: &mut WinitApp| {
        now += Duration::from_millis(16);
        app.drain_pending_tasks();
        app.step_frame_with_now(now);
        assert!(app.build_main_scene(W, H));
    };
    for _ in 0..30 {
        frame(&mut app);
    }
    // The image's decode done, drained and painted.
    for _ in 0..2 {
        wait_for_executors();
        for _ in 0..4 {
            frame(&mut app);
        }
    }
    let texts = |app: &WinitApp| format!("{:?}", app.scene_commands());
    let before = diagnostics.frame_counters();
    frame(&mut app);
    let rest = diagnostics.frame_counters().since(before).work.paint;
    assert_eq!(
        rest.frames_skipped, 1,
        "at rest the ordered frame is reused"
    );
    assert!(texts(&app).contains("count 0"));
    count.set(1);
    let before = diagnostics.frame_counters();
    frame(&mut app);
    frame(&mut app);
    let changed = diagnostics.frame_counters().since(before).work.paint;
    assert!(
        changed.widgets_rendered > 0,
        "the change painted: {changed:?}"
    );
    let scene = texts(&app);
    assert!(
        scene.contains("count 1") && !scene.contains("count 0"),
        "the scene shows the change"
    );
}
