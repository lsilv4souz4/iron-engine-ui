//! Heap allocations and bytes per frame, counted with a global
//! allocator that wraps the system one. Only the thread that opened a
//! measurement counts, so parallel tests never disturb each other.
//!
//! The only `unsafe` of this crate's tests lives here: a `GlobalAlloc` impl has
//! to be `unsafe`, and it forwards every call unchanged to `System`.
#![allow(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{
    core::diagnostics::UiDiagnostics,
    css::{flexbox::FlexDivStyle, values::CssContext},
    layout::{LayoutEngine, LayoutRect},
    prelude::*,
    widgets::Md3Text,
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    time::Duration,
};

// Per thread: the test harness runs tests in parallel, and a global
// counter also counted the other tests' allocations made while this one was
// measuring. That made exact `== 0` checks fail at random.
thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
    static BYTES: Cell<u64> = const { Cell::new(0) };
}

struct Counting;

fn note(size: usize) {
    // `try_with`: the slot may be gone while a thread is shutting down.
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + 1));
        let _ = BYTES.try_with(|c| c.set(c.get() + size as u64));
    }
}

// SAFETY: every method forwards its arguments unchanged to `System`, which upholds
// the `GlobalAlloc` contract; the counters are atomics and the flag is a
// const-initialised thread local, so counting itself never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        System.alloc_zeroed(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size);
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Allocations and bytes requested on this thread while `f` runs.
fn measure<R>(f: impl FnOnce() -> R) -> (R, u64, u64) {
    let (a0, b0) = (ALLOCATIONS.with(Cell::get), BYTES.with(Cell::get));
    COUNTING.with(|c| c.set(true));
    let result = f();
    COUNTING.with(|c| c.set(false));
    (
        result,
        ALLOCATIONS.with(Cell::get) - a0,
        BYTES.with(Cell::get) - b0,
    )
}

const ROWS: usize = 100;
const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

struct Rig {
    app: WinitApp,
    now: Instant,
}

impl Rig {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("alloc per frame", WIDTH, HEIGHT)
            .with_diagnostics(diagnostics)
            .with_root(root);
        let mut rig = Self {
            app,
            now: Instant::now(),
        };
        for _ in 0..12 {
            rig.frame();
            rig.step();
        }
        rig
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(WIDTH, HEIGHT));
    }
}

fn form() -> (FlexContainer, Vec<WidgetId>) {
    let mut form = FlexContainer::col();
    let mut buttons = Vec::new();
    for i in 0..ROWS {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("Field {i}")));
        let button = Md3Button::new(format!("Edit {i}"), ButtonVariant::Text);
        buttons.push(button.id);
        row.add_child(button);
        form.add_child(row);
    }
    (form, buttons)
}

#[test]
fn per_widget_costs() {
    let theme = ThemeManager::default();
    let rect = LayoutRect::new(10.0, 10.0, 200.0, 40.0);
    let mut instances = Vec::with_capacity(16);
    let mut text = Vec::with_capacity(16);
    let button = Md3Button::new("Edit", ButtonVariant::Text);
    let label = Md3Text::new("Field 3");
    // Warm every cache (glyph shaping, line breaking) before counting.
    for _ in 0..3 {
        instances.clear();
        text.clear();
        button.render(rect, rect, &theme, &mut instances);
        button.render_text(rect, rect, &theme, &mut text);
        label.render_text(rect, rect, &theme, &mut text);
    }
    instances.clear();
    text.clear();
    let (_, a, b) = measure(|| button.render(rect, rect, &theme, &mut instances));
    println!("ALLOC Md3Button::render: allocs={a} bytes={b}");
    let (_, a, b) = measure(|| button.render_text(rect, rect, &theme, &mut text));
    println!("ALLOC Md3Button::render_text: allocs={a} bytes={b}");
    text.clear();
    let (_, a, b) = measure(|| label.render_text(rect, rect, &theme, &mut text));
    println!("ALLOC Md3Text::render_text: allocs={a} bytes={b}");
}

#[test]
fn alloc_table() {
    let (form, buttons) = form();
    let mut rig = Rig::new(form);

    // 1. Host iterations on a static screen: 600 pointer moves + loop steps.
    let (_, allocs, bytes) = measure(|| {
        for i in 0..600u32 {
            let p = LogicalPoint::new(3.0, 2.0 + (i % 400) as f32);
            rig.app.pointer_moved(p);
            rig.step();
        }
    });
    println!("ALLOC host static 600 iterations: allocs={allocs} bytes={bytes}");

    // 2. A repaint of an unchanged screen (a window expose).
    rig.frame();
    let (_, allocs, bytes) = measure(|| {
        for _ in 0..10 {
            rig.frame();
        }
    });
    println!(
        "ALLOC repaint unchanged x10: allocs={allocs} bytes={bytes} per frame: {} / {}",
        allocs / 10,
        bytes / 10
    );

    // 3. Hover on one button: enter, animate to rest, leave, animate to rest.
    let paint_before = rig.app.paint_stats();
    let rect = rig.app.widget_rect(buttons[3]).unwrap_or_default();
    let inside = LogicalPoint::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    let mut frames = 0u64;
    let (_, allocs, bytes) = measure(|| {
        for p in [inside, LogicalPoint::new(3.0, rect.y + 2.0)] {
            if rig.app.pointer_moved(p) {
                for _ in 0..30 {
                    rig.step();
                    rig.frame();
                    frames += 1;
                    if !rig.step() {
                        break;
                    }
                }
            }
        }
    });
    println!(
        "ALLOC hover (2 transitions, {frames} frames): allocs={allocs} bytes={bytes} per frame: {} / {}",
        allocs / frames.max(1),
        bytes / frames.max(1)
    );
    let paint = rig.app.paint_stats().since(paint_before);
    println!(
        "ALLOC hover paint: widgets generated={} reused={} instances generated={} copied={} bytes generated={} copied={} frames skipped={}",
        paint.widgets_generated,
        paint.widgets_reused,
        paint.instances_generated,
        paint.instances_copied,
        paint.bytes_generated,
        paint.bytes_copied,
        paint.frames_skipped
    );
    // Silence unused imports of the helper types used by other measurements.
    let _ = (LayoutEngine::new(), CssContext::new(1.0, 1.0));
    let _ = (FlexDivStyle::row(), LayoutRect::default());
}

// ------------------------------------------------------------------ Settled costs

/// Mounts `root` on the host, waits for settling (and `ready`, for loads in the
/// background) and measures: allocations per repaint frame of an unchanged screen
/// and allocations of idle steps.
fn settled_costs(
    name: &str,
    root: impl Widget + 'static,
    ready: impl Fn(&WinitApp) -> bool,
) -> (u64, u64) {
    let mut rig = Rig::new(root);
    for _ in 0..10_000 {
        rig.frame();
        let animating = rig.step();
        if !animating && ready(&rig.app) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    rig.frame();
    // Idle steps: the tick of a settled widget does not allocate.
    let (_, idle_allocs, _) = measure(|| {
        for _ in 0..60 {
            assert!(!rig.step(), "{name}: settled widget kept animating");
        }
    });
    rig.frame();
    let (_, allocs, bytes) = measure(|| {
        for _ in 0..10 {
            rig.frame();
        }
    });
    println!(
        "ALLOC {name} idle steps x60: allocs={idle_allocs}; repaint unchanged per frame: {} / {}",
        allocs / 10,
        bytes / 10
    );
    (allocs / 10, idle_allocs)
}

#[test]
fn data_widgets_repaint_without_allocation_growth() {
    use iron_engine_ui::widgets::{CellValue, Column, ColumnWidth, Md3DataGrid, VecRowProvider};
    let data = (0..2_000)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("Customer {i}")),
            ]
        })
        .collect();
    let grid = Md3DataGrid::new(
        vec![
            Column::new("id", "Code").with_width(ColumnWidth::Fixed(110.0)),
            Column::new("nome", "Name").with_width(ColumnWidth::Flex(1.0)),
        ],
        VecRowProvider::new(["id", "nome"], data),
    )
    .with_label("Customers")
    .with_height(400.0);
    let (per_frame, idle) = settled_costs("data grid", grid, |_| true);
    assert_eq!(idle, 0, "idle steps of a settled grid allocate");
    assert!(
        per_frame <= 64,
        "grid repaint allocates {per_frame} per frame"
    );
}

#[test]
fn tree_widgets_repaint_without_allocation_growth() {
    use iron_engine_ui::widgets::tree_view::{Md3TreeView, NodeId, TreeNode, VecTreeProvider};
    let nodes: Vec<TreeNode> = (0..20)
        .map(|r| {
            TreeNode::new(format!("Folder {r}")).with_children(
                (0..100)
                    .map(|f| TreeNode::new(format!("file-{r}-{f}")))
                    .collect(),
            )
        })
        .collect();
    let expanded: Vec<NodeId> = (0..20 as NodeId).collect();
    let tree = Md3TreeView::new(VecTreeProvider::new(nodes))
        .with_expanded(expanded)
        .with_height(400.0);
    let (per_frame, idle) = settled_costs("tree view", tree, |_| true);
    assert_eq!(idle, 0, "idle steps of a settled tree allocate");
    assert!(
        per_frame <= 64,
        "tree repaint allocates {per_frame} per frame"
    );
}

#[test]
fn virtual_list_repaint_without_allocation_growth() {
    use iron_engine_ui::widgets::Md3VirtualList;
    let list = Md3VirtualList::from_labels(10_000, |i| format!("Item {i}")).with_height(400.0);
    let (per_frame, idle) = settled_costs("virtual list", list, |_| true);
    assert_eq!(idle, 0, "idle steps of a settled list allocate");
    assert!(
        per_frame <= 64,
        "list repaint allocates {per_frame} per frame"
    );
}

#[cfg(feature = "charts")]
#[test]
fn chart_repaint_without_allocation_growth() {
    use iron_engine_ui::charts::{Md3Chart, Series};
    let chart = Md3Chart::line(vec![
        Series::from_values("Receita", &[3.0, 5.0, 4.0, 8.0, 6.0]),
        Series::from_values("Custo", &[2.0, 2.5, 3.0, 3.5, 4.0]),
    ]);
    let (per_frame, idle) = settled_costs("chart", chart, |_| true);
    assert_eq!(idle, 0, "idle steps of a settled chart allocate");
    assert!(
        per_frame <= 64,
        "chart repaint allocates {per_frame} per frame"
    );
}

#[cfg(feature = "image-png")]
#[test]
fn image_repaint_without_allocation_growth() {
    use iron_engine_ui::widgets::Md3Image;
    let seed = 9u8;
    let pixels: Vec<u8> = (0..300 * 300)
        .flat_map(|i: u32| [(i as u8).wrapping_add(seed), seed, (i / 300) as u8, 128])
        .collect();
    let image = Md3Image::new(ImageSource::rgba(300, 300, pixels)).with_size(64.0, 64.0);
    let loaded = |app: &WinitApp| {
        app.root_widget()
            .and_then(|r| r.as_any().downcast_ref::<Md3Image>())
            .is_some_and(|img| !img.is_decoding() && img.texture().is_some())
    };
    let (per_frame, idle) = settled_costs("image", image, loaded);
    assert_eq!(idle, 0, "idle steps of a settled image allocate");
    assert!(
        per_frame <= 64,
        "image repaint allocates {per_frame} per frame"
    );
}

/// Allocations per frame of the CPU side of a timeline needle
/// (record + paint commands) for the strategies of the needle tests.
/// The "moved" path (cached background, needle strip recorded once and only
/// repositioned) must not allocate per frame.
#[test]
fn imm08_needle_allocations_per_frame() {
    use iron_engine_ui::render::{Canvas2D, CanvasColor, PaintCommand, VectorScene};
    let (w, h) = (1920.0_f32, 300.0_f32);
    let full = LayoutRect::new(0.0, 0.0, w, h);
    let red = CanvasColor::rgba(240, 70, 60, 255);
    let record = |prev: Option<&VectorScene>, width: f32, x: f32, bg: bool| {
        let mut c = match prev {
            Some(p) => Canvas2D::recording_next(p, width, h, 1.0),
            None => Canvas2D::recording(width, h, 1.0),
        };
        if bg {
            for i in 0..200u32 {
                let r = LayoutRect::new(
                    (i % 25) as f32 * 76.8,
                    (i / 25) as f32 * 33.0 + 32.0,
                    72.0,
                    30.0,
                );
                c.fill_rect(r, CanvasColor::rgba(80, 90, 200, 255));
            }
        }
        c.stroke_line((x, 0.0), (x, h), 2.0, red);
        c.finish_recording()
    };
    let bg = record(None, w, -10.0, true).map(VectorScene::into_handle);
    let strip = record(None, 12.0, 6.0, false).map(VectorScene::into_handle);
    assert!(bg.is_some() && strip.is_some(), "recording failed");
    let (Some(bg), Some(strip)) = (bg, strip) else {
        return;
    };
    let mut commands: Vec<PaintCommand> = Vec::with_capacity(2);
    let mut prev: Option<VectorScene> = None;
    const N: u64 = 100;
    let ((), naive, _) = measure(|| {
        for f in 0..N {
            let scene = record(prev.as_ref(), w, f as f32, true);
            commands.clear();
            if let Some(s) = &scene {
                commands.extend(s.clone().into_handle().paint_command(full, full));
            }
            prev = scene;
        }
    });
    prev = None;
    let ((), layered, _) = measure(|| {
        for f in 0..N {
            let scene = record(prev.as_ref(), w, f as f32, false);
            commands.clear();
            commands.extend(bg.paint_command(full, full));
            if let Some(s) = &scene {
                commands.extend(s.clone().into_handle().paint_command(full, full));
            }
            prev = scene;
        }
    });
    let ((), moved, _) = measure(|| {
        for f in 0..N {
            commands.clear();
            commands.extend(bg.paint_command(full, full));
            let at = LayoutRect::new(f as f32 * 0.5, 0.0, 12.0, h);
            commands.extend(strip.paint_command(at, full));
        }
    });
    eprintln!(
        "imm08 allocations/frame: naive {} layered {} moved {}",
        naive / N,
        layered / N,
        moved / N
    );
    assert_eq!(moved, 0, "moving a cached needle strip must not allocate");
    assert!(
        naive > layered,
        "re-recording the background allocates more"
    );
}

/// A text with every CSS Text option (justify, clamp, hyphens,
/// balance, italic, decoration, shadows) repaints from its memoized lines:
/// an unchanged frame allocates no more than the same plain texts.
#[test]
fn css_text_options_repaint_without_allocation_growth() {
    use iron_engine_ui::widgets::{
        DecorationLines, DecorationStyle, HyphenationLanguage, Hyphens, TextAlign, TextDecoration,
        TextShadow,
    };
    let body = "Configurações de hifenização automática com texto justificado e sombra";
    let column = |styled: bool| {
        let mut col = FlexContainer::col();
        for i in 0..ROWS {
            let text = Md3Text::new(format!("{i} {body}"));
            col.add_child(if styled {
                text.with_align(TextAlign::Justify)
                    .with_max_lines(2)
                    .with_hyphens(Hyphens::Auto(HyphenationLanguage::Portuguese))
                    .with_balanced_lines(true)
                    .with_italic(true)
                    .with_decoration(
                        TextDecoration::new(DecorationLines::UNDERLINE)
                            .with_style(DecorationStyle::Wavy),
                    )
                    .with_shadow(TextShadow::new(1.0, 1.0, 2.0, [0.0, 0.0, 0.0, 0.5]))
            } else {
                text
            });
        }
        col
    };
    let (plain, plain_idle) = settled_costs("plain text", column(false), |_| true);
    let (styled, styled_idle) = settled_costs("css text", column(true), |_| true);
    assert_eq!((plain_idle, styled_idle), (0, 0), "idle steps allocate");
    assert!(
        styled <= plain,
        "styled texts allocate {styled} per frame, plain {plain}"
    );
}

/// A theme scope costs nothing at rest. The derived theme is built
/// once and handed out again without allocating; a settled screen inside a
/// scope repaints and idles like the same screen without it, and the paint
/// frames of a hover inside the scope allocate no more than outside one.
#[test]
fn theme_scope_adds_no_allocation_per_frame() {
    let theme = ThemeManager::default();
    let scope = ThemeScope::new(ThemeOverride::dark(), FlexContainer::col());
    assert!(scope.scoped_theme(&theme).is_some());
    let (_, allocs, _) = measure(|| {
        for _ in 0..100 {
            let _ = scope.scoped_theme(&theme);
        }
    });
    assert_eq!(allocs, 0, "the cached derived theme allocates");

    let (plain, plain_idle) = settled_costs("form", form().0, |_| true);
    let (scoped, scoped_idle) = settled_costs(
        "form in a theme scope",
        ThemeScope::new(ThemeOverride::dark(), form().0),
        |_| true,
    );
    assert_eq!((plain_idle, scoped_idle), (0, 0), "idle steps allocate");
    assert!(
        scoped <= plain,
        "a scoped screen allocates {scoped} per repaint, plain {plain}"
    );

    let (form_plain, buttons_plain) = form();
    let (form_scoped, buttons_scoped) = form();
    let (plain, plain_frames) = hover_allocations(form_plain, buttons_plain[3]);
    let (scoped, scoped_frames) = hover_allocations(
        ThemeScope::new(ThemeOverride::dark(), form_scoped),
        buttons_scoped[3],
    );
    println!(
        "ALLOC hover plain: {plain} in {plain_frames} frames; in a theme scope: {scoped} in {scoped_frames} frames"
    );
    assert!(scoped_frames > 0 && scoped_frames == plain_frames);
    assert!(
        scoped <= plain,
        "hover frames in a scope allocate {scoped}, plain {plain}"
    );
}

/// Allocations of the frames of a hover on `button` (enter, settle, leave,
/// settle), after one warm-up pass; and how many frames were painted.
fn hover_allocations(root: impl Widget + 'static, button: WidgetId) -> (u64, u64) {
    let mut rig = Rig::new(root);
    let rect = rig.app.widget_rect(button).unwrap_or_default();
    let inside = LogicalPoint::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    let outside = LogicalPoint::new(3.0, rect.y + 2.0);
    let run = |rig: &mut Rig| {
        let mut frames = 0u64;
        for p in [inside, outside] {
            if rig.app.pointer_moved(p) {
                for _ in 0..30 {
                    rig.step();
                    rig.frame();
                    frames += 1;
                    if !rig.step() {
                        break;
                    }
                }
            }
        }
        frames
    };
    run(&mut rig);
    let (frames, allocs, _) = measure(|| run(&mut rig));
    (allocs, frames)
}

// ------------------------------------------------------------------ Styled boxes

/// A screen of 40 styled boxes: gradient backgrounds, dashed borders,
/// colored and inset shadows, and a grayscale filter plus an ellipse mask on
/// the first `groups` boxes (which takes the ordered path).
fn styled_screen(styled: bool, groups: usize) -> FlexContainer {
    use md3_design::color::Argb;
    let mut screen = FlexContainer::col();
    for i in 0..40 {
        let mut style = BoxStyle::new();
        if styled {
            style = style
                .background(Gradient::linear(
                    90.0 + i as f32,
                    [
                        (0.0, Argb::from_rgb(200, 30, 60)),
                        (0.5, Argb::from_rgb(30, 200, 90)),
                        (1.0, Argb::from_rgb(40, 60, 220)),
                    ],
                ))
                .border(Border::new(2.0, Argb::BLACK).with_style(BorderStyle::Dashed))
                .corner_radius(8.0)
                .shadow(BoxShadow::new(2.0, 4.0, 8.0, Argb::from_argb(90, 0, 0, 0)))
                .shadow(BoxShadow::new(0.0, 1.0, 3.0, Argb::from_argb(60, 0, 0, 0)).inset());
        }
        if i < groups {
            style = style
                .filter(BoxFilter::Grayscale(1.0))
                .mask(BoxMask::Ellipse);
        }
        let row = FlexContainer::new(FlexDivStyle::row().with_height(CssValue::Px(12.0)))
            .with_box_style(style)
            .with_child(Md3Text::new(format!("Box {i}")));
        screen.add_child(row);
    }
    screen
}

#[test]
fn styled_boxes_repaint_without_allocation_growth() {
    let (plain, plain_idle) = settled_costs("unstyled boxes", styled_screen(false, 0), |_| true);
    let (styled, idle) = settled_costs("styled boxes", styled_screen(true, 0), |_| true);
    assert_eq!(plain_idle + idle, 0, "idle steps of settled boxes allocate");
    // The fast path: gradients, dashes and shadows cost no allocation over
    // the same screen unstyled.
    assert!(
        styled <= plain,
        "styled boxes allocate {styled} per frame, unstyled {plain}"
    );
    // Subtree effects go through the ordered executor, whose paint list is
    // rebuilt on every painted frame (any ordered scene does that). What an
    // effect group adds on top of it stays small and constant.
    let (one, idle_one) = settled_costs("1 effect group", styled_screen(true, 1), |_| true);
    let (many, idle_many) = settled_costs("21 effect groups", styled_screen(true, 21), |_| true);
    assert_eq!(
        idle_one + idle_many,
        0,
        "idle steps of settled effect groups allocate"
    );
    let per_group = many.saturating_sub(one) as f64 / 20.0;
    println!("ALLOC per effect group per frame: {per_group}");
    assert!(
        per_group <= 2.0,
        "each effect group allocates {per_group} per frame"
    );
}

/// Allocations of one pointer move over the open menu of a menu
/// bar (30 items), between two items. Informational, printed.
#[test]
fn r52_menubar_pointer_move_allocations() {
    use iron_engine_ui::widgets::{Md3MenuBar, Md3MenuItem, MenuModel};
    let items = (0..30)
        .map(|i| Md3MenuItem::new(format!("i{i}"), format!("Action {i}")).with_shortcut("Ctrl+K"))
        .collect();
    let bar = Md3MenuBar::new(vec![MenuModel::new("&File", items)]);
    let id = bar.id();
    let mut rig = Rig::new(bar);
    let rect = rig.app.widget_rect(id).unwrap_or_default();
    rig.app
        .pointer_moved(LogicalPoint::new(rect.x + 24.0, rect.y + rect.height / 2.0));
    rig.app.pointer_button(true, 0);
    rig.app.pointer_button(false, 0);
    for _ in 0..10 {
        rig.step();
        rig.frame();
    }
    let item =
        |i: f32| LogicalPoint::new(rect.x + 60.0, rect.y + rect.height + 8.0 + 48.0 * i + 24.0);
    rig.app.pointer_moved(item(2.0));
    rig.step();
    rig.frame();
    let (_, allocs, bytes) = measure(|| {
        for i in 0..20 {
            rig.app
                .pointer_moved(item(if i % 2 == 0 { 3.0 } else { 2.0 }));
        }
    });
    println!(
        "ALLOC menubar pointer move (open menu, 30 items): {} allocs / {} bytes per move",
        allocs / 20,
        bytes / 20
    );
}

/// Allocations of one wheel step that mounts a new row of a
/// 100,000-row virtual list (the event and the frame). Informational.
#[test]
fn r52_virtual_list_wheel_allocations() {
    use iron_engine_ui::widgets::Md3VirtualList;
    let list = Md3VirtualList::from_labels(100_000, |i| format!("Item {i}")).with_height(400.0);
    let id = list.id();
    let mut rig = Rig::new(list);
    let rect = rig.app.widget_rect(id).unwrap_or_default();
    let at = LogicalPoint::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    for _ in 0..5 {
        rig.app.inject_wheel(at, 0.0, -56.0);
        rig.step();
        rig.frame();
    }
    let (_, allocs, bytes) = measure(|| {
        for _ in 0..40 {
            rig.app.inject_wheel(at, 0.0, -56.0);
            rig.step();
            rig.frame();
        }
    });
    println!(
        "ALLOC virtual list wheel step (100k rows): {} allocs / {} bytes per step",
        allocs / 40,
        bytes / 40
    );
}

/// A list whose rows are far smaller than their estimate hits the
/// per-frame cap of height corrections (two per frame). A real host draws
/// again only while its tick says something is active: the corrections
/// left for the next frames must ask for them, or the counted heights stay
/// stale until some other event.
#[test]
fn virtual_list_corrections_past_the_cap_ask_for_frames() -> Result<(), String> {
    use iron_engine_ui::widgets::{ItemExtent, VirtualItemProvider, VirtualList};
    struct Tiny;
    impl VirtualItemProvider for Tiny {
        fn len(&self) -> usize {
            10_000
        }
        fn key(&self, index: usize) -> u64 {
            index as u64
        }
        fn estimate_height(&self, _: usize) -> f32 {
            40.0
        }
        fn build(&mut self, index: usize) -> Box<dyn Widget> {
            let mut row = FlexContainer::col().with_child(Md3Text::new(format!("{index}")));
            row.style.height = iron_engine_ui::css::values::CssValue::Dp(4.0);
            row.style.min_height = iron_engine_ui::css::values::CssValue::Dp(4.0);
            row.style.max_height = iron_engine_ui::css::values::CssValue::Dp(4.0);
            Box::new(row)
        }
        fn accessibility_summary(&self, index: usize) -> String {
            format!("{index}")
        }
    }
    let list = VirtualList::new(Tiny, ItemExtent::Variable).with_height(300.0);
    let diagnostics = UiDiagnostics::new(64);
    let mut app = WinitApp::new("virtual list", WIDTH, HEIGHT)
        .with_diagnostics(diagnostics)
        .with_root(list);
    let mut now = Instant::now();
    // The host loop: a frame, then frames only while the tick is active.
    assert!(app.build_main_scene(WIDTH, HEIGHT));
    for _ in 0..120 {
        now += Duration::from_millis(16);
        if !app.step_frame_with_now(now).1 {
            break;
        }
        assert!(app.build_main_scene(WIDTH, HEIGHT));
    }
    let root = app
        .root_widget()
        .and_then(|r| r.as_any().downcast_ref::<VirtualList>());
    let list = root.ok_or("the root is the list")?;
    let range = list.mounted_range();
    let stale: Vec<usize> = range
        .clone()
        .filter(|i| ((list.offset_of(i + 1) - list.offset_of(*i)) - 4.0).abs() > 0.01)
        .collect();
    assert!(
        stale.is_empty(),
        "rows still counted at their estimate: {stale:?}"
    );
    assert!(
        list.offset_of(range.end) >= 300.0,
        "the window fills the view"
    );
    Ok(())
}
/// Allocations of one `render_text` of a plain `Md3Text` (one
/// line, no highlight). Informational, printed.
#[test]
fn r52_plain_text_render_allocations() {
    use iron_engine_ui::core::theme::ThemeManager;
    let text = Md3Text::new("One line of plain text, no highlight");
    let theme = ThemeManager::default();
    let rect = LayoutRect::new(0.0, 0.0, 600.0, 24.0);
    let mut out = Vec::new();
    text.render_text(rect, rect, &theme, &mut out);
    let (_, allocs, bytes) = measure(|| {
        for _ in 0..100 {
            out.clear();
            text.render_text(rect, rect, &theme, &mut out);
        }
    });
    println!(
        "ALLOC plain Md3Text render_text: {} allocs / {} bytes per call",
        allocs / 100,
        bytes / 100
    );
}
