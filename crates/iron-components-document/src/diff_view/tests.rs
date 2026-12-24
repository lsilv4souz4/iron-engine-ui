//! Unit tests of the diff view.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use iron_engine_core::core::accessibility::AccessibilityTreeBuild;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::sync::atomic::{AtomicUsize, Ordering};

use iron_engine_core::core::accessibility::AccessibilityTree;
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::widget::{render_widget_tree, RenderOutput};
use iron_engine_core::locale::Locale;

use super::*;
use iron_controls::widget_kit::services::{
    install_widget_clipboard, widget_clipboard, ClipboardService,
};

const WIDTH: f32 = 900.0;
const HEIGHT: f32 = 400.0;

struct Harness {
    root: Box<dyn Widget>,
    engine: LayoutEngine,
    boxes: LayoutBoxes,
    texts: Vec<TextDrawCommand>,
    overlay: Vec<TextDrawCommand>,
    hits: Vec<iron_engine_core::core::interaction::WidgetHitBox>,
    rtl: bool,
}

impl Harness {
    fn new(view: Md3DiffView) -> Self {
        Self {
            root: Box::new(view),
            engine: LayoutEngine::new(),
            boxes: LayoutBoxes::default(),
            texts: Vec::new(),
            overlay: Vec::new(),
            hits: Vec::new(),
            rtl: false,
        }
    }

    fn frame(&mut self, locale: Locale) {
        let ctx = CssContext::new(WIDTH, HEIGHT);
        let mut theme = ThemeManager::default();
        theme.set_locale_tag(locale.tag());
        if self.rtl {
            theme.set_text_direction(iron_engine_core::core::theme::TextDirection::Rtl);
        }
        for _ in 0..3 {
            self.boxes.clear();
            self.texts.clear();
            self.overlay.clear();
            self.hits.clear();
            render_widget_tree(
                &mut self.root,
                &mut self.engine,
                &ctx,
                &theme,
                WIDTH,
                HEIGHT,
                &mut RenderOutput::new(
                    &mut Vec::new(),
                    &mut self.texts,
                    &mut Vec::new(),
                    &mut self.overlay,
                    &mut self.hits,
                    &mut self.boxes,
                ),
            );
        }
    }

    fn view(&self) -> &Md3DiffView {
        self.root
            .downcast_ref::<Md3DiffView>()
            .expect("root is the diff view")
    }

    fn view_mut(&mut self) -> &mut Md3DiffView {
        self.root
            .downcast_mut::<Md3DiffView>()
            .expect("root is the diff view")
    }

    fn list(&self) -> &VirtualList {
        self.view().list().expect("the list is mounted")
    }

    fn key(&mut self, code: KeyCode, shift: bool) -> EventResponse {
        let target = self.view().list_id;
        let event = DomEvent::new(DomEventKind::KeyDown {
            key_code: code.vk(),
            shift,
            ctrl: false,
            alt: false,
        });
        let rect = self.boxes.get(&target).copied().unwrap_or_default();
        self.root.dispatch_event_to_target(target, &event, rect)
    }

    /// Sends `event` to the list (where the host routes pointer, wheel and keys).
    fn send(&mut self, event: DomEvent) -> EventResponse {
        let target = self.view().list_id;
        let rect = self.boxes.get(&target).copied().unwrap_or_default();
        self.root.dispatch_event_to_target(target, &event, rect)
    }

    fn list_rect(&self) -> LayoutRect {
        self.boxes
            .get(&self.view().list_id)
            .copied()
            .unwrap_or_default()
    }

    fn wheel(&mut self, delta_x: f32, delta_y: f32, shift: bool) -> EventResponse {
        let r = self.list_rect();
        let event = DomEvent::with_coords(
            DomEventKind::Wheel { delta_x, delta_y },
            r.x + r.width * 0.5,
            r.y + r.height * 0.5,
        )
        .with_modifiers(false, shift, false);
        self.send(event)
    }

    fn ctrl_key(&mut self, code: KeyCode) -> EventResponse {
        self.send(DomEvent::new(DomEventKind::KeyDown {
            key_code: code.vk(),
            shift: false,
            ctrl: true,
            alt: false,
        }))
    }

    /// Presses at (x0, y0), drags to (x1, y1) and releases there.
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.send(DomEvent::pointer_down(from.0, from.1, 0));
        let mid = ((from.0 + to.0) * 0.5, (from.1 + to.1) * 0.5);
        self.send(DomEvent::pointer_move(mid.0, mid.1));
        self.send(DomEvent::pointer_move(to.0, to.1));
        self.send(DomEvent::pointer_up(to.0, to.1, 0));
    }

    /// Commands that drew exactly `text`, from left to right.
    fn drawn_at(&self, text: &str) -> Vec<TextDrawCommand> {
        let mut found: Vec<TextDrawCommand> = self
            .texts
            .iter()
            .filter(|t| t.text.as_str() == text)
            .cloned()
            .collect();
        found.sort_by(|a, b| a.x.total_cmp(&b.x));
        found
    }

    fn xs(&self, text: &str) -> Vec<f32> {
        self.drawn_at(text).iter().map(|t| t.x).collect()
    }

    /// Clears the paint mark of every mounted row.
    fn settle_rows(&self) {
        for row in self.list().children().first().expect("content").children() {
            if let Some(flags) = row.dirty_flags() {
                flags.clear(Dirty::PAINT);
            }
        }
    }

    fn rows_marked(&self) -> bool {
        let content = self.list().children().first().expect("content");
        !content.children().is_empty()
            && content
                .children()
                .iter()
                .all(|row| row.dirty_flags().is_some_and(|f| f.is_dirty(Dirty::PAINT)))
    }

    fn drawn(&self) -> Vec<String> {
        self.texts
            .iter()
            .map(|t| t.text.as_str().to_string())
            .collect()
    }

    fn a11y(&self) -> AccessibilityTree {
        AccessibilityTree::build_from_tree(self.root.as_ref(), &self.boxes)
    }
}

/// `n` lines; every line whose index is in `changed` differs in the new text.
fn texts(n: usize, changed: &[usize]) -> (String, String) {
    let mut old = String::new();
    let mut new = String::new();
    for i in 0..n {
        old.push_str(&format!("let value_{i} = {i};\n"));
        if changed.contains(&i) {
            new.push_str(&format!("let value_{i} = {};\n", i * 7 + 1));
        } else {
            new.push_str(&format!("let value_{i} = {i};\n"));
        }
    }
    (old, new)
}

fn rows(h: &Harness) -> Vec<Row> {
    h.view().model.borrow().rows.clone()
}

/// Texts one row paints at full width.
fn row_texts(h: &Harness, row: usize) -> Vec<String> {
    let view = h.view();
    let model = view.model.borrow();
    let Some(row) = model.rows.get(row).copied() else {
        return Vec::new();
    };
    drop(model);
    let widget = DiffRowView {
        id: WidgetId::next(),
        row,
        model: view.model.clone(),
        retained: iron_engine_core::core::dirty::Retained::new(),
    };
    let rect = LayoutRect::new(0.0, 0.0, WIDTH, 22.0);
    let mut out = Vec::new();
    widget.render_text(rect, rect, &ThemeManager::default(), &mut out);
    out.iter().map(|t| t.text.as_str().to_string()).collect()
}

#[test]
fn diff_view_shows_line_numbers_in_both_modes() {
    let mut h = Harness::new(Md3DiffView::from_texts("a\nb\nc\n", "a\nB\nc\n"));
    h.frame(Locale::EnUs);
    assert_eq!(
        rows(&h),
        vec![Row::Line(0), Row::Line(1), Row::Line(2), Row::Line(3)]
    );
    // Inline: old and new numbers of an equal line, the old number of the
    // removed line and the new number of the added one.
    assert_eq!(row_texts(&h, 0), ["1", "1", "a"]);
    assert_eq!(row_texts(&h, 1), ["2", "-", "b"]);
    assert_eq!(row_texts(&h, 2), ["2", "+", "B"]);
    assert_eq!(row_texts(&h, 3), ["3", "3", "c"]);

    h.view_mut().set_mode(DiffMode::SideBySide);
    h.frame(Locale::EnUs);
    assert_eq!(
        rows(&h),
        vec![
            Row::Pair(Some(0), Some(0)),
            Row::Pair(Some(1), Some(2)),
            Row::Pair(Some(3), Some(3)),
        ]
    );
    // Side by side: the replaced line faces its replacement.
    assert_eq!(row_texts(&h, 1), ["2", "-", "b", "2", "+", "B"]);
    assert_eq!(row_texts(&h, 2), ["3", "c", "3", "c"]);
}

#[test]
fn diff_view_folds_unchanged_runs_and_expands_them() {
    let (old, new) = texts(100, &[50]);
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    // 50 equal lines before the change keep 3, 49 after keep 3.
    assert_eq!(h.view().folded_count(), 2);
    let first = rows(&h)[0];
    assert_eq!(first, Row::Fold { start: 0, len: 47 });
    assert_eq!(h.view().row_summary(0), "47 unchanged lines");
    assert!(h.drawn().contains(&"47 unchanged lines".to_string()));
    let before = h.view().row_count();

    // Enter on the folded row expands it in place.
    h.view_mut().list_mut().expect("list").focus_item(0);
    assert_eq!(h.key(KeyCode::Enter, false), EventResponse::Consumed);
    h.frame(Locale::EnUs);
    assert_eq!(h.view().folded_count(), 1);
    assert_eq!(h.view().row_count(), before + 46);
    assert_eq!(rows(&h)[0], Row::Line(0));

    h.view_mut().expand_all();
    h.frame(Locale::EnUs);
    assert_eq!(h.view().folded_count(), 0);
    assert_eq!(h.view().row_count(), 101);
}

#[test]
fn diff_view_context_zero_and_whole_equal_text() {
    let (old, _) = texts(30, &[]);
    let mut h = Harness::new(Md3DiffView::from_texts(old.clone(), old));
    h.frame(Locale::EnUs);
    assert_eq!(h.view().change_count(), 0);
    assert_eq!(rows(&h), vec![Row::Fold { start: 0, len: 30 }]);

    let (old, new) = texts(10, &[5]);
    let mut h = Harness::new(Md3DiffView::from_texts(old, new).with_context(0));
    h.frame(Locale::EnUs);
    assert_eq!(
        rows(&h),
        vec![
            Row::Fold { start: 0, len: 5 },
            Row::Line(5),
            Row::Line(6),
            Row::Fold { start: 7, len: 4 },
        ]
    );
}

#[test]
fn diff_view_f7_jumps_between_changes() {
    let (old, new) = texts(60, &[10, 11, 40]);
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    assert_eq!(h.view().change_count(), 2);
    let changes = h.view().model.borrow().changes.clone();
    assert_eq!(h.key(KeyCode::F7, false), EventResponse::Consumed);
    assert_eq!(h.view().focused_row(), changes[0]);
    h.key(KeyCode::F7, false);
    assert_eq!(h.view().focused_row(), changes[1]);
    // Wraps around.
    h.key(KeyCode::F7, false);
    assert_eq!(h.view().focused_row(), changes[0]);
    h.key(KeyCode::F7, true);
    assert_eq!(h.view().focused_row(), changes[1]);
    h.key(KeyCode::F7, true);
    assert_eq!(h.view().focused_row(), changes[0]);
    // The focused change is a removed line, spoken as such.
    assert!(h
        .view()
        .row_summary(changes[0])
        .starts_with("Removed line: let value_10"));
    // Up and Down move the focused line (the list's own keys).
    h.key(KeyCode::ArrowDown, false);
    assert_eq!(h.view().focused_row(), changes[0] + 1);
    h.key(KeyCode::ArrowUp, false);
    assert_eq!(h.view().focused_row(), changes[0]);
    // The toolbar repeats the jump.
    assert_eq!(h.view_mut().next_change(), Some(changes[1]));
    assert_eq!(h.view_mut().previous_change(), Some(changes[0]));
}

#[test]
fn diff_view_accessible_labels_in_english_and_portuguese() {
    let mut h = Harness::new(Md3DiffView::from_texts("a\nb\n", "a\nB\n"));
    h.frame(Locale::EnUs);
    assert_eq!(h.view().row_summary(1), "Removed line: b");
    assert_eq!(h.view().row_summary(2), "Added line: B");
    let tree = h.a11y();
    let list = tree
        .nodes
        .values()
        .find(|n| n.role == AccessibilityRole::List)
        .expect("list node");
    assert_eq!(list.label.as_deref(), Some("Changes"));
    assert!(tree
        .nodes
        .values()
        .any(|n| n.role == AccessibilityRole::Group && n.label.as_deref() == Some("Changes")));
    let items: Vec<String> = h
        .list()
        .virtual_accessibility_nodes(LayoutRect::default())
        .into_iter()
        .filter_map(|n| n.label)
        .collect();
    assert!(items.contains(&"Added line: B".to_string()), "{items:?}");

    h.frame(Locale::PtBr);
    assert_eq!(h.view().row_summary(1), "Linha removida: b");
    assert_eq!(h.view().row_summary(2), "Linha acrescentada: B");
    let tree = h.a11y();
    assert!(tree
        .nodes
        .values()
        .any(|n| n.role == AccessibilityRole::List && n.label.as_deref() == Some("Alterações")));
    let items: Vec<String> = h
        .list()
        .virtual_accessibility_nodes(LayoutRect::default())
        .into_iter()
        .filter_map(|n| n.label)
        .collect();
    assert!(
        items.contains(&"Linha acrescentada: B".to_string()),
        "{items:?}"
    );
    // The toolbar names follow the locale too.
    let names: Vec<String> = tree
        .nodes
        .values()
        .filter(|n| n.role == AccessibilityRole::Button)
        .filter_map(|n| n.label.clone())
        .collect();
    assert!(names.contains(&"Próxima mudança".to_string()), "{names:?}");
    assert!(names.contains(&"Lado a lado".to_string()), "{names:?}");
}

#[test]
fn diff_view_large_input_mounts_only_visible_rows() {
    let changed: Vec<usize> = (0..10_000).step_by(100).collect();
    let (old, new) = texts(10_000, &changed);
    let started = iron_engine_core::time::Instant::now();
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    let elapsed = started.elapsed();
    // Recorded measure, not a promise (debug build, 3 layout passes).
    eprintln!(
        "10,000 lines with 1% changes compared and mounted in {elapsed:?} ({} rows)",
        h.view().row_count()
    );
    assert_eq!(h.view().change_count(), 100);
    assert_eq!(h.view().line_count(), 10_100);
    let list = h.list();
    let content = list.children().first().expect("content column");
    let mounted = content.children().len();
    assert_eq!(mounted, list.mounted_count());
    assert!(mounted > 0, "rows are mounted");
    // 400 dp minus the toolbar, at 22 dp per row, plus the overscan.
    assert!(
        mounted <= 30,
        "only the visible window is mounted: {mounted}"
    );
    assert!(h.view().row_count() > 10 * mounted);
    assert!(list.build_count() <= mounted as u64 + 1);
}

#[test]
fn diff_view_tick_is_false_at_rest() {
    let (old, new) = texts(200, &[20, 120]);
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    assert!(!h.root.tick(0.016));
    if let Some(flags) = h.root.dirty_flags() {
        flags.settle_tick();
    }
    assert!(!h.root.tick(0.016));
    assert!(h.root.tick_idle(), "nothing pending at rest");
}

#[test]
fn diff_view_switches_mode_without_rebuilding_the_widget() {
    let (old, new) = texts(300, &[5, 150, 151]);
    let mode = Signal::new(DiffMode::Inline);
    let mut h = Harness::new(Md3DiffView::from_texts(old, new).with_mode(mode));
    h.frame(Locale::EnUs);
    let view_id = h.view().id();
    let list_id = h.list().id();
    let toolbar_ids = h.view().toolbar_ids;
    let builds = h.list().build_count();
    let mounted = h.list().mounted_count() as u64;

    mode.set(DiffMode::SideBySide);
    assert!(!h.root.layout_clean(), "the signal marks the view");
    h.frame(Locale::EnUs);
    assert_eq!(h.view().mode(), DiffMode::SideBySide);
    assert_eq!(h.view().id(), view_id);
    assert_eq!(h.list().id(), list_id, "the same list stays mounted");
    assert_eq!(h.view().toolbar_ids, toolbar_ids);
    assert!(rows(&h).iter().all(|r| !matches!(r, Row::Line(_))));
    // Only the visible rows were built again.
    let rebuilt = h.list().build_count() - builds;
    assert!(rebuilt <= mounted + 1, "rebuilt {rebuilt} of {mounted}");

    // The live setter writes the bound signal back.
    h.view_mut().set_mode(DiffMode::Inline);
    assert_eq!(mode.get(), DiffMode::Inline);
}

#[test]
fn diff_view_follows_text_signals() {
    let old = Signal::new("a\nb\n".to_string());
    let new = Signal::new("a\nb\n".to_string());
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    assert_eq!(h.view().change_count(), 0);
    new.set("a\nc\n".to_string());
    assert!(!h.root.layout_clean());
    h.frame(Locale::EnUs);
    assert_eq!(h.view().change_count(), 1);
    assert_eq!(h.view().row_summary(2), "Added line: c");
}

#[test]
fn diff_view_reads_a_patch_with_two_files() {
    let patch = "\
diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,2 +1,2 @@
 fn a() {}
-fn b() {}
+fn b() -> u8 { 1 }
diff --git a/b.txt b/b.txt
--- a/b.txt
+++ b/b.txt
@@ -3 +3 @@
-old
+new
";
    let mut h = Harness::new(Md3DiffView::from_patch(patch));
    h.frame(Locale::EnUs);
    assert_eq!(h.view().patch_error(), None);
    assert_eq!(h.view().row_summary(0), "src/a.rs");
    assert_eq!(h.view().row_summary(1), "@@ -1,2 +1,2 @@");
    assert_eq!(h.view().change_count(), 2);
    assert!(rows(&h).contains(&Row::Header(3)));
    // Rust syntax by extension: the keyword gets its own color run.
    assert!(row_texts(&h, 3).contains(&"fn".to_string()));
    // Line numbers come from the hunk header.
    let b = rows(&h)
        .iter()
        .position(|r| *r == Row::Header(3))
        .expect("second hunk");
    assert_eq!(row_texts(&h, b + 1), ["3", "-", "old"]);

    let mut broken = Harness::new(Md3DiffView::from_patch("@@ -x @@\n"));
    broken.frame(Locale::EnUs);
    assert!(broken.view().patch_error().is_some());
    assert_eq!(broken.view().row_count(), 0);
}

#[test]
fn diff_view_compares_large_inputs_on_the_worker() {
    let (old, new) = texts(2_000, &[100, 1_500]);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    let mut h = Harness::new(Md3DiffView::from_texts(old, new).with_worker_threshold(1));
    h.root.set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    h.frame(Locale::EnUs);
    // Either still running or already shown; never compared on this thread
    // while the job is out.
    let deadline = iron_engine_core::time::Instant::now() + std::time::Duration::from_secs(20);
    while h.view().is_computing() && iron_engine_core::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.root.tick(0.016);
    }
    h.frame(Locale::EnUs);
    assert!(!h.view().is_computing());
    assert_eq!(h.view().change_count(), 2);
    assert!(wakes.load(Ordering::SeqCst) >= 1, "the job woke the host");
    assert!(h.list().mounted_count() > 0);
    assert!(!h.root.tick(0.016));
}

#[test]
fn diff_view_survives_a_rebuild_with_the_same_id() {
    let (old, new) = texts(120, &[60]);
    let id = WidgetId::next();
    let mut h = Harness::new(Md3DiffView::from_texts(old.clone(), new.clone()).with_id(id));
    h.frame(Locale::EnUs);
    h.view_mut().set_mode(DiffMode::SideBySide);
    h.view_mut().expand_all();
    h.frame(Locale::EnUs);
    h.view_mut().list_mut().expect("list").focus_item(70);
    h.frame(Locale::EnUs);
    // The app rebuilds its tree: same id, same texts.
    h.root = Box::new(Md3DiffView::from_texts(old, new).with_id(id));
    h.frame(Locale::EnUs);
    assert_eq!(h.view().mode(), DiffMode::SideBySide);
    assert_eq!(h.view().folded_count(), 0);
    assert_eq!(h.view().focused_row(), 70);
}

/// The rebuild is told by layout runs, as `OpenCarry`. Two
/// runs after the drop the instance with the same id is another page: it
/// starts inline, however soon it came. Before, a 500 ms
/// wall-clock window decided.
#[test]
fn diff_view_two_runs_after_the_drop_starts_fresh() {
    let (old, new) = texts(120, &[60]);
    let id = WidgetId::next();
    let mut h = Harness::new(Md3DiffView::from_texts(old.clone(), new.clone()).with_id(id));
    h.frame(Locale::EnUs);
    h.view_mut().set_mode(DiffMode::SideBySide);
    h.frame(Locale::EnUs);
    drop(std::mem::replace(
        &mut h.root,
        Box::new(iron_engine_core::core::widget::FlexContainer::col()),
    ));
    iron_engine_core::core::widget::begin_layout_run();
    iron_engine_core::core::widget::begin_layout_run();
    h.root = Box::new(Md3DiffView::from_texts(old, new).with_id(id));
    h.frame(Locale::EnUs);
    assert_eq!(h.view().mode(), DiffMode::Inline);
}

#[test]
fn diff_view_colors_keep_contrast_in_both_themes() {
    for dark in [false, true] {
        let scheme = DynamicScheme::from_seed_color(
            Argb::from_rgb(0x67, 0x50, 0xa4),
            dark,
            md3_design::color::ContrastLevel::Standard,
        );
        let colors = DiffColors::of(&scheme);
        let palette = SyntaxPalette::from_scheme(&scheme);
        for (bg, strong, on) in [
            (colors.added, colors.added_strong, colors.on_added),
            (colors.removed, colors.removed_strong, colors.on_removed),
        ] {
            for background in [bg, strong] {
                let ratio = contrast_ratio(background, on).unwrap_or(0.0);
                assert!(ratio >= MIN_CONTRAST, "dark={dark} ratio {ratio}");
                for kind in [TokenKind::Keyword, TokenKind::String, TokenKind::Comment] {
                    let text = readable(background, palette.color(kind), on);
                    let ratio = contrast_ratio(background, text).unwrap_or(0.0);
                    assert!(ratio >= MIN_CONTRAST, "dark={dark} {kind:?} {ratio}");
                }
            }
        }
    }
}

#[test]
fn diff_view_mirrors_in_rtl() {
    let mut view = Md3DiffView::from_texts("a\n", "b\n").with_toolbar(false);
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(WIDTH, HEIGHT)
        .with_direction(iron_engine_core::core::theme::TextDirection::Rtl)
        .with_locale(Locale::EnUs);
    view.layout(&mut engine, &ctx);
    assert!(view.model.borrow().rtl);
    let row = DiffRowView {
        id: WidgetId::next(),
        row: Row::Line(1),
        model: view.model.clone(),
        retained: iron_engine_core::core::dirty::Retained::new(),
    };
    let rect = LayoutRect::new(0.0, 0.0, WIDTH, 22.0);
    let mut out = Vec::new();
    row.render_text(rect, rect, &ThemeManager::default(), &mut out);
    let number = out.iter().find(|t| t.text.as_str() == "1").expect("number");
    let code = out.iter().find(|t| t.text.as_str() == "b").expect("code");
    // The gutter is on the right and the code ends before it.
    assert!(number.x > WIDTH * 0.8, "number at {}", number.x);
    assert!(code.x < number.x);
}

/// Text measures need a font: unit tests have no system fonts, so this
/// thread's shaper gets Roboto (a test without it fails, it does not skip).
fn with_font() {
    let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
    assert!(TextLayout::set_primary_font(Arc::from(roboto), 0).is_ok());
    assert!(TextLayout::shape("w", 13).width > 0.0);
}

/// Three lines, the middle one long and changed.
fn long_texts() -> (String, String) {
    with_font();
    let old = format!("alpha\nbeta {}\ngamma\n", "w".repeat(300));
    let new = format!("alpha\nbeta {}\ngamma\n", "v".repeat(300));
    (old, new)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

#[test]
fn diff_view_scrolls_long_lines_sideways_with_fixed_gutters() {
    let (old, new) = long_texts();
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    let x0 = h.xs("alpha")[0];
    let numbers = h.xs("1");
    let sign = h.xs("+");
    assert_eq!(numbers.len(), 2, "old and new numbers of line 1");

    // Shift+wheel scrolls sideways: the code moves, numbers and signs stay.
    h.settle_rows();
    assert_ne!(h.wheel(0.0, -120.0, true), EventResponse::Ignored);
    assert!(h.rows_marked(), "the mounted rows repaint");
    h.frame(Locale::EnUs);
    let alpha = h.drawn_at("alpha");
    assert!(close(alpha[0].x, x0 - 120.0), "{} vs {}", alpha[0].x, x0);
    // The code is clipped to its text area: it never covers the gutter.
    assert!(
        alpha[0].clip_bounds[0] >= x0 - 0.5,
        "{:?}",
        alpha[0].clip_bounds
    );
    assert_eq!(h.xs("1"), numbers);
    assert_eq!(h.xs("+"), sign);
    assert_eq!(h.view().focused_row(), 0, "no vertical move");

    // A horizontal wheel (trackpad) delta scrolls sideways too.
    h.wheel(-40.0, 0.0, false);
    h.frame(Locale::EnUs);
    assert!(close(h.xs("alpha")[0], x0 - 160.0));

    // Left and Right on the focused list.
    h.key(KeyCode::ArrowRight, false);
    h.frame(Locale::EnUs);
    let right = h.xs("alpha")[0];
    assert!(right < x0 - 160.0, "Right scrolls on: {right}");
    h.key(KeyCode::ArrowLeft, false);
    h.frame(Locale::EnUs);
    assert!(close(h.xs("alpha")[0], x0 - 160.0));

    // Never past the widest line, never before its start.
    h.wheel(0.0, -100_000.0, true);
    h.frame(Locale::EnUs);
    let end = h.xs("alpha")[0];
    let widest = TextLayout::shape(&format!("beta {}", "w".repeat(300)), 13).width;
    assert!(end > x0 - widest, "{end} vs {x0} - {widest}");
    h.wheel(0.0, 100_000.0, true);
    h.frame(Locale::EnUs);
    assert!(close(h.xs("alpha")[0], x0));

    // At rest after scrolling.
    h.wheel(0.0, -60.0, true);
    h.frame(Locale::EnUs);
    assert!(!h.root.tick(0.016));
    if let Some(flags) = h.root.dirty_flags() {
        flags.settle_tick();
    }
    assert!(!h.root.tick(0.016));
}

#[test]
fn diff_view_measures_the_widest_line_exactly() {
    with_font();
    // Many lines with more but narrower characters, and one short line of
    // wide glyphs that is the widest drawn: a count-based guess misses it.
    let mut text = String::new();
    for _ in 0..40 {
        text.push_str(&"i".repeat(120));
        text.push('\n');
    }
    let wide = "W".repeat(90);
    text.push_str(&wide);
    text.push('\n');
    assert!(TextLayout::shape(&wide, 13).width > TextLayout::shape(&"i".repeat(120), 13).width);
    let mut h = Harness::new(Md3DiffView::from_texts(text.clone(), text).with_context(100));
    h.frame(Locale::EnUs);
    let key = h.view().model.borrow().width_key;
    assert!(key.is_some(), "measured by the first layout");
    // At the end of the scroll, the widest line ends at the view's edge
    // (plus the trailing pad).
    h.view_mut().list_mut().expect("list").scroll_to(100_000.0);
    h.frame(Locale::EnUs);
    h.wheel(0.0, -100_000.0, true);
    h.frame(Locale::EnUs);
    let w = h.drawn_at(&wide)[0].clone();
    let end = w.x
        + TextLayout::shape(&wide, 13).width
        + md3_design::ComponentMetrics::MATERIAL3.diff.padding;
    assert!(
        close(end, WIDTH),
        "{end} max {} cw {} hs {:?}",
        h.view().max_scroll_x(),
        h.view().model.borrow().code_width,
        h.view().model.borrow().hscroll
    );
    // Measured once for this input: frames and scrolls reuse it.
    assert_eq!(h.view().model.borrow().width_key, key);
}

#[test]
fn diff_view_side_by_side_panes_scroll_together() {
    let (old, new) = long_texts();
    let mut h = Harness::new(Md3DiffView::from_texts(old, new).with_mode(DiffMode::SideBySide));
    h.frame(Locale::EnUs);
    let before = h.xs("alpha");
    let numbers = h.xs("1");
    assert_eq!(before.len(), 2, "both panes draw the equal line");
    h.wheel(0.0, -90.0, true);
    h.frame(Locale::EnUs);
    let after = h.xs("alpha");
    assert!(close(after[0], before[0] - 90.0), "{after:?} vs {before:?}");
    assert!(close(after[1], before[1] - 90.0), "{after:?} vs {before:?}");
    assert_eq!(h.xs("1"), numbers, "gutters stay");
    // Each pane clips to its own text area.
    let alpha = h.drawn_at("alpha");
    assert!(alpha[1].clip_bounds[0] >= before[1] - 0.5);
    assert!(alpha[0].clip_bounds[0] + alpha[0].clip_bounds[2] <= WIDTH * 0.5 + 0.5);
}

#[test]
fn diff_view_horizontal_scroll_mirrors_in_rtl() {
    let (old, new) = long_texts();
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.rtl = true;
    h.frame(Locale::EnUs);
    let x0 = h.xs("alpha")[0];
    let numbers = h.xs("1");
    h.wheel(0.0, -120.0, true);
    h.frame(Locale::EnUs);
    // The hidden start of the lines is on the left: scrolling brings it in.
    assert!(
        close(h.xs("alpha")[0], x0 + 120.0),
        "{:?} from {x0}",
        h.xs("alpha")
    );
    assert_eq!(h.xs("1"), numbers);
    // Right moves toward the line ends again (mirrored keys).
    h.key(KeyCode::ArrowRight, false);
    h.frame(Locale::EnUs);
    assert!(h.xs("alpha")[0] < x0 + 120.0);
}

#[test]
fn diff_view_drags_on_the_gutter_and_the_scrollbar_scroll_sideways() {
    let (old, new) = long_texts();
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    let x0 = h.xs("alpha")[0];
    let number = h.drawn_at("1")[0].clone();
    let y = number.baseline_y - 2.0;
    // A finger on the line numbers pans the code under it.
    h.drag((number.x, y), (number.x - 50.0, y));
    h.frame(Locale::EnUs);
    assert!(close(h.xs("alpha")[0], x0 - 50.0), "{:?}", h.xs("alpha"));
    // Panning selects nothing.
    install_widget_clipboard(ClipboardService::new_isolated());
    assert_eq!(h.ctrl_key(KeyCode::C), EventResponse::Ignored);

    // The scrollbar at the bottom of the text area.
    let list = h.list_rect();
    let bar_y = list.y + list.height - 4.0;
    let start = (x0 + 20.0, bar_y);
    h.drag(start, (start.0 + 10.0, bar_y));
    h.frame(Locale::EnUs);
    assert!(h.xs("alpha")[0] < x0 - 50.0 - 10.0, "{:?}", h.xs("alpha"));
}

#[test]
fn diff_view_selects_across_lines_and_copies_without_gutters() {
    with_font();
    install_widget_clipboard(ClipboardService::new_isolated());
    let mut h = Harness::new(Md3DiffView::from_texts(
        "alpha one\nbeta two\ngamma three\n",
        "alpha one\nBETA two\ngamma three\n",
    ));
    h.frame(Locale::EnUs);
    let alpha = h.drawn_at("alpha one")[0].clone();
    let beta = h.drawn_at("BETA two")[0].clone();
    let end_of_beta = beta.x + TextLayout::shape("BETA", 13).width + 0.5;
    h.drag(
        (alpha.x + 0.5, alpha.baseline_y - 2.0),
        (end_of_beta, beta.baseline_y - 2.0),
    );
    assert_eq!(h.ctrl_key(KeyCode::C), EventResponse::Consumed);
    assert_eq!(
        widget_clipboard().get_text().ok().as_deref(),
        Some("alpha one\nbeta two\nBETA"),
        "no line numbers, no +/- signs"
    );
    assert_eq!(
        h.view().selected_text().as_deref(),
        Some("alpha one\nbeta two\nBETA")
    );
    // The selection is painted on the selected rows only.
    let theme = ThemeManager::default();
    let tint = theme.scheme().primary.with_alpha(60).to_linear_f32_rgba();
    let tinted = |row: usize| {
        let view = h.view();
        let widget = DiffRowView {
            id: WidgetId::next(),
            row: view.model.borrow().rows[row],
            model: view.model.clone(),
            retained: iron_engine_core::core::dirty::Retained::new(),
        };
        let rect = LayoutRect::new(0.0, 0.0, WIDTH, 22.0);
        let mut out = Vec::new();
        widget.render(rect, rect, &theme, &mut out);
        out.iter().filter(|i| i.bg_color == tint).count()
    };
    assert!(tinted(0) > 0 && tinted(2) > 0);
    assert_eq!(tinted(3), 0, "gamma is not selected");

    // Ctrl+A takes every line shown; Escape drops the selection.
    h.ctrl_key(KeyCode::A);
    h.ctrl_key(KeyCode::C);
    assert_eq!(
        widget_clipboard().get_text().ok().as_deref(),
        Some("alpha one\nbeta two\nBETA two\ngamma three")
    );
    assert_eq!(h.key(KeyCode::Escape, false), EventResponse::Consumed);
    assert_eq!(h.ctrl_key(KeyCode::C), EventResponse::Ignored);
}

#[test]
fn diff_view_extends_a_caret_selection_with_shift_keys() {
    with_font();
    let mut h = Harness::new(Md3DiffView::from_texts(
        "alpha one\nbeta two\ngamma three\n",
        "alpha one\nBETA two\ngamma three\n",
    ));
    h.frame(Locale::EnUs);
    let shift = |h: &mut Harness, code: KeyCode| {
        assert_eq!(h.key(code, true), EventResponse::Consumed, "{code:?}");
        h.view().selected_text()
    };
    assert_eq!(shift(&mut h, KeyCode::End).as_deref(), Some("alpha one"));
    assert_eq!(
        shift(&mut h, KeyCode::ArrowDown).as_deref(),
        Some("alpha one\nbeta two")
    );
    for _ in 0..3 {
        shift(&mut h, KeyCode::ArrowLeft);
    }
    assert_eq!(
        shift(&mut h, KeyCode::ArrowLeft).as_deref(),
        Some("alpha one\nbeta")
    );
    assert_eq!(shift(&mut h, KeyCode::Home).as_deref(), Some("alpha one"));
    assert_eq!(
        shift(&mut h, KeyCode::ArrowRight).as_deref(),
        Some("alpha one\nb")
    );
    assert_eq!(
        shift(&mut h, KeyCode::PageDown).as_deref(),
        Some("alpha one\nbeta two\nBETA two\ng")
    );
    assert_eq!(h.view().focused_row(), 3, "the list follows the caret");
    // Back over the start: the selection runs upward from the anchor.
    shift(&mut h, KeyCode::PageUp);
    assert_eq!(
        shift(&mut h, KeyCode::Home),
        None,
        "caret back on the anchor"
    );
    // Plain arrows still move the focused line.
    h.key(KeyCode::ArrowDown, false);
    assert_eq!(h.view().focused_row(), 1);

    // Side by side: the keys select in the new version.
    h.view_mut().set_mode(DiffMode::SideBySide);
    h.frame(Locale::EnUs);
    h.view_mut().list_mut().expect("list").focus_item(0);
    shift(&mut h, KeyCode::End);
    assert_eq!(
        shift(&mut h, KeyCode::ArrowDown).as_deref(),
        Some("alpha one\nBETA two")
    );
}

#[test]
fn diff_view_keyboard_caret_scrolls_into_view() {
    let (old, new) = long_texts();
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    h.view_mut().list_mut().expect("list").focus_item(1);
    h.key(KeyCode::End, true);
    h.frame(Locale::EnUs);
    let max = h.view().max_scroll_x();
    assert!(max > 0.0);
    assert!(
        close(h.view().scroll_x(), max),
        "{} of {max}",
        h.view().scroll_x()
    );
    h.key(KeyCode::Home, true);
    assert!(close(h.view().scroll_x(), 0.0));
}

/// Center of item `index` of the open menu, as painted in the last frame.
fn menu_item_center(h: &Harness, index: usize) -> (f32, f32) {
    let view = h.view();
    let menu = view.placed_menu(view.menu_viewport.get());
    let r = menu.item_rect(index);
    (r.x + r.width * 0.5, r.y + r.height * 0.5)
}

#[test]
fn diff_view_context_menu_copies_the_selection() {
    with_font();
    install_widget_clipboard(ClipboardService::new_isolated());
    let mut h = Harness::new(Md3DiffView::from_texts(
        "alpha one\nbeta two\n",
        "alpha one\nBETA two\n",
    ));
    h.frame(Locale::EnUs);
    let alpha = h.drawn_at("alpha one")[0].clone();
    let y = alpha.baseline_y - 2.0;
    let end = alpha.x + TextLayout::shape("alpha", 13).width + 0.5;
    h.drag((alpha.x + 0.5, y), (end, y));

    // A right click on the selection keeps it and opens the menu there.
    let inside = (alpha.x + 5.0, y);
    assert_eq!(
        h.send(DomEvent::pointer_down(inside.0, inside.1, 2)),
        EventResponse::Consumed
    );
    assert!(h.view().is_menu_open());
    assert!(h.root.has_open_popup());
    h.frame(Locale::EnUs);
    let menu = h.view().placed_menu(h.view().menu_viewport.get());
    assert_eq!(menu.items().len(), 2, "Copy and Select all");
    assert_eq!(menu.items()[0].label, "Copy");
    assert!(!menu.items()[0].is_disabled, "text is selected");
    let overlay = |h: &Harness| h.overlay.iter().any(|t| t.text.as_str() == "Copy");
    assert!(overlay(&h), "the menu is painted");
    let list_id = h.view().list_id;
    assert!(
        h.hits
            .iter()
            .any(|b| b.id == list_id && b.z_layer == 10 && b.rect == menu.bounds()),
        "the menu answers the pointer under the list's id"
    );
    // Assistive technology sees the item.
    let nodes = h.root.virtual_accessibility_nodes(LayoutRect::default());
    assert!(nodes
        .iter()
        .any(|n| n.role == AccessibilityRole::MenuItem && n.label.as_deref() == Some("Copy")));
    // Choosing Copy copies the selection and closes the menu.
    let (x, y) = menu_item_center(&h, 0);
    h.send(DomEvent::pointer_down(x, y, 0));
    h.send(DomEvent::pointer_up(x, y, 0));
    h.send(DomEvent::click(x, y));
    assert!(!h.view().is_menu_open());
    assert_eq!(widget_clipboard().get_text().ok().as_deref(), Some("alpha"));
    h.frame(Locale::EnUs);
    assert!(!overlay(&h));
    assert!(!h.root.tick(0.016));

    // A right click away from the selection moves the caret: nothing to copy.
    let beta = h.drawn_at("BETA two")[0].clone();
    h.send(DomEvent::pointer_down(
        beta.x + 20.0,
        beta.baseline_y - 2.0,
        2,
    ));
    assert!(h.view().is_menu_open());
    assert_eq!(h.view().selected_text(), None);
    assert!(h.view().menu.items()[0].is_disabled);
    // A press elsewhere closes it (light dismiss).
    let list = h.list_rect();
    h.send(DomEvent::pointer_down(
        list.x + 5.0,
        list.y + list.height - 20.0,
        0,
    ));
    assert!(!h.view().is_menu_open());
}

#[test]
fn diff_view_context_menu_opens_from_the_keyboard() {
    with_font();
    install_widget_clipboard(ClipboardService::new_isolated());
    let mut h = Harness::new(Md3DiffView::from_texts("alpha\nbeta\n", "alpha\nBETA\n"));
    h.frame(Locale::PtBr);
    h.ctrl_key(KeyCode::A);
    assert_eq!(h.key(KeyCode::F10, true), EventResponse::Consumed);
    assert!(h.view().is_menu_open());
    assert_eq!(
        h.view().menu.items()[0].label,
        "Copiar",
        "label in the locale"
    );
    assert_eq!(h.view().menu.hovered_index(), Some(0), "first item lit");
    h.frame(Locale::PtBr);
    // Escape closes the menu, not the selection.
    assert_eq!(h.key(KeyCode::Escape, false), EventResponse::Consumed);
    assert!(!h.view().is_menu_open());
    assert!(h.view().selected_text().is_some());
    // The Menu key opens it again and Enter runs the lit item.
    h.send(DomEvent::new(DomEventKind::KeyDown {
        key_code: 93,
        shift: false,
        ctrl: false,
        alt: false,
    }));
    assert!(h.view().is_menu_open());
    h.key(KeyCode::Enter, false);
    assert!(!h.view().is_menu_open());
    assert_eq!(
        widget_clipboard().get_text().ok().as_deref(),
        Some("alpha\nbeta\nBETA")
    );
}

/// The menu also offers Select all, which works with nothing selected.
#[test]
fn diff_view_context_menu_selects_all() {
    with_font();
    install_widget_clipboard(ClipboardService::new_isolated());
    let mut h = Harness::new(Md3DiffView::from_texts(
        "alpha
beta
",
        "alpha
BETA
",
    ));
    h.frame(Locale::PtBr);
    assert!(h.view().selected_text().is_none());
    assert_eq!(h.key(KeyCode::F10, true), EventResponse::Consumed);
    assert_eq!(h.view().menu.items()[1].label, "Selecionar tudo");
    h.frame(Locale::PtBr);
    h.key(KeyCode::ArrowDown, false);
    h.key(KeyCode::Enter, false);
    assert!(!h.view().is_menu_open());
    assert!(h.view().selected_text().is_some(), "everything selected");
}

/// Marks the pointer events of a test as coming from a finger.
struct Finger;

impl Finger {
    fn down() -> Self {
        iron_engine_core::js::events::set_pointer_is_touch(true);
        Self
    }
}

impl Drop for Finger {
    fn drop(&mut self) {
        iron_engine_core::js::events::set_pointer_is_touch(false);
    }
}

#[test]
fn diff_view_long_press_selects_a_word_and_opens_the_menu() {
    with_font();
    install_widget_clipboard(ClipboardService::new_isolated());
    let clock = iron_engine_core::core::conductor::VirtualClock::new();
    let _time = clock.enter();
    let _finger = Finger::down();
    let mut h = Harness::new(Md3DiffView::from_texts(
        "alpha one\nbeta two\n",
        "alpha one\nBETA two\n",
    ));
    h.frame(Locale::EnUs);
    let alpha = h.drawn_at("alpha one")[0].clone();
    let at = (
        alpha.x + TextLayout::shape("alpha o", 13).width,
        alpha.baseline_y - 2.0,
    );
    assert_eq!(
        h.send(DomEvent::pointer_down(at.0, at.1, 0)),
        EventResponse::Consumed
    );
    assert_eq!(
        h.view().selected_text(),
        None,
        "a touch does not select yet"
    );
    assert!(!h.root.tick_idle(), "the long press waits for its tick");
    assert!(
        h.root.tick(0.016),
        "no host timer: the tick reads the clock"
    );
    clock.advance(std::time::Duration::from_millis(300));
    h.root.tick(0.016);
    assert_eq!(h.view().selected_text(), None);
    clock.advance(std::time::Duration::from_millis(300));
    assert!(!h.root.tick(0.016));
    assert_eq!(h.view().selected_text().as_deref(), Some("one"), "the word");
    // The finger then drags the selection; the host's scroll cannot take it.
    let beta = h.drawn_at("beta two")[0].clone();
    let to = (
        beta.x + TextLayout::shape("beta", 13).width + 0.5,
        beta.baseline_y - 2.0,
    );
    assert_eq!(h.wheel(0.0, -30.0, false), EventResponse::Ignored);
    h.send(DomEvent::pointer_move(to.0, to.1));
    assert_eq!(h.view().selected_text().as_deref(), Some("one\nbeta"));
    // Lifting the finger opens the menu; the click of that release is no choice.
    h.send(DomEvent::pointer_up(to.0, to.1, 0));
    assert!(h.view().is_menu_open());
    h.send(DomEvent::click(to.0, to.1));
    assert!(h.view().is_menu_open());
    h.frame(Locale::EnUs);
    let (x, y) = menu_item_center(&h, 0);
    h.send(DomEvent::pointer_down(x, y, 0));
    h.send(DomEvent::pointer_up(x, y, 0));
    h.send(DomEvent::click(x, y));
    assert!(!h.view().is_menu_open());
    assert_eq!(
        widget_clipboard().get_text().ok().as_deref(),
        Some("one\nbeta")
    );
    // At rest again.
    assert!(!h.root.tick(0.016));
    // A tap drops the selection.
    h.send(DomEvent::pointer_down(at.0, at.1, 0));
    h.send(DomEvent::pointer_up(at.0, at.1, 0));
    assert_eq!(h.view().selected_text(), None);
    assert!(!h.root.tick(0.016));
    if let Some(flags) = h.root.dirty_flags() {
        flags.settle_tick();
    }
    assert!(h.root.tick_idle());
}

#[test]
fn diff_view_touch_swipe_on_the_code_scrolls_sideways() {
    let (old, new) = long_texts();
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    let long = h.drawn_at(&format!("beta {}", "w".repeat(300)))[0].clone();
    let y = long.baseline_y - 2.0;
    let x = long.x + 200.0;
    // A mouse drag there selects (unchanged).
    h.drag((x, y), (x - 60.0, y));
    assert!(h.view().selected_text().is_some());
    assert_eq!(h.view().scroll_x(), 0.0);
    h.view_mut().clear_selection();

    let _finger = Finger::down();
    h.send(DomEvent::pointer_down(x, y, 0));
    h.send(DomEvent::pointer_move(x - 4.0, y));
    assert_eq!(h.view().scroll_x(), 0.0, "within the slop");
    h.send(DomEvent::pointer_move(x - 60.0, y + 3.0));
    assert!(close(h.view().scroll_x(), 60.0), "{}", h.view().scroll_x());
    h.send(DomEvent::pointer_move(x - 100.0, y + 3.0));
    assert!(close(h.view().scroll_x(), 100.0));
    h.send(DomEvent::pointer_up(x - 100.0, y + 3.0, 0));
    assert_eq!(h.view().selected_text(), None, "a swipe is no selection");
    // Up or down belongs to the host's scroll: the view lets it go.
    h.send(DomEvent::pointer_down(x, y, 0));
    assert_eq!(
        h.send(DomEvent::pointer_move(x + 2.0, y + 40.0)),
        EventResponse::Ignored
    );
    assert!(close(h.view().scroll_x(), 100.0));
    h.send(DomEvent::pointer_cancel());
    assert!(!h.root.tick(0.016));
}

#[test]
fn diff_view_copies_the_hidden_lines_of_a_folded_run() {
    with_font();
    install_widget_clipboard(ClipboardService::new_isolated());
    let (old, new) = texts(12, &[10]);
    let mut h = Harness::new(Md3DiffView::from_texts(old, new).with_context(2));
    h.frame(Locale::EnUs);
    assert_eq!(rows(&h)[0], Row::Fold { start: 0, len: 8 });
    let line = |i: usize| format!("let value_{i} = {i};");
    // Every line, the folded ones included.
    h.ctrl_key(KeyCode::A);
    h.ctrl_key(KeyCode::C);
    let expected = [
        (0..11).map(line).collect::<Vec<_>>(),
        vec!["let value_10 = 71;".to_string(), line(11)],
    ]
    .concat()
    .join("\n");
    assert_eq!(widget_clipboard().get_text().ok(), Some(expected));
    // A drag from the end of line 9 up onto the folded row.
    let nine = h.drawn_at(&line(9))[0].clone();
    let fold = h.drawn_at("8 unchanged lines")[0].clone();
    h.drag(
        (
            nine.x + TextLayout::shape(&line(9), 13).width + 2.0,
            nine.baseline_y - 2.0,
        ),
        (fold.x, fold.baseline_y - 2.0),
    );
    h.ctrl_key(KeyCode::C);
    assert_eq!(
        widget_clipboard().get_text().ok(),
        Some((0..10).map(line).collect::<Vec<_>>().join("\n"))
    );
    // A selection inside one row does not take a fold with it.
    h.drag(
        (nine.x + 0.5, nine.baseline_y - 2.0),
        (
            nine.x + TextLayout::shape("let", 13).width + 0.5,
            nine.baseline_y - 2.0,
        ),
    );
    h.ctrl_key(KeyCode::C);
    assert_eq!(widget_clipboard().get_text().ok().as_deref(), Some("let"));
}

#[test]
fn diff_view_side_by_side_copies_only_one_pane() {
    with_font();
    install_widget_clipboard(ClipboardService::new_isolated());
    let mut h = Harness::new(
        Md3DiffView::from_texts(
            "alpha one\nbeta two\ngamma three\n",
            "alpha one\nBETA two\ngamma three\n",
        )
        .with_mode(DiffMode::SideBySide),
    );
    h.frame(Locale::EnUs);
    // The new pane is on the right.
    let alpha = h.drawn_at("alpha one")[1].clone();
    let gamma = h.drawn_at("gamma three")[1].clone();
    let end = gamma.x + TextLayout::shape("gamma three", 13).width + 5.0;
    h.drag(
        (alpha.x + 0.5, alpha.baseline_y - 2.0),
        (end, gamma.baseline_y - 2.0),
    );
    h.ctrl_key(KeyCode::C);
    assert_eq!(
        widget_clipboard().get_text().ok().as_deref(),
        Some("alpha one\nBETA two\ngamma three")
    );
    // And the old pane, on the left.
    let alpha = h.drawn_at("alpha one")[0].clone();
    let beta = h.drawn_at("beta two")[0].clone();
    h.drag(
        (alpha.x + 0.5, alpha.baseline_y - 2.0),
        (
            beta.x + TextLayout::shape("beta two", 13).width + 5.0,
            beta.baseline_y - 2.0,
        ),
    );
    h.ctrl_key(KeyCode::C);
    assert_eq!(
        widget_clipboard().get_text().ok().as_deref(),
        Some("alpha one\nbeta two")
    );
}

/// A comparison stops between its stages once its owner gives up on it.
#[test]
fn a_cancelled_comparison_stops_before_highlighting() {
    let input = super::doc::Input::Texts("a\nb\n".into(), "a\nc\n".into());
    let done = super::doc::compute_until(input.clone(), None, LineEndings::Exact, || false);
    assert!(done.is_some_and(|doc| !doc.lines.is_empty()));
    assert!(super::doc::compute_until(input, None, LineEndings::Exact, || true).is_none());
}

/// CRLF against LF shows by default and hides with the option.
#[test]
fn line_endings_show_by_default_and_hide_with_the_option() {
    let texts = || super::doc::Input::Texts("a\r\nb".into(), "a\nb\n".into());
    let shown = super::doc::compute_until(texts(), None, LineEndings::Exact, || false).unwrap();
    assert!(shown.lines.iter().any(|l| l.is_change()));
    let hidden = super::doc::compute_until(texts(), None, LineEndings::Ignore, || false).unwrap();
    assert!(hidden.lines.iter().all(|l| !l.is_change()));
    assert_eq!(hidden.lines.len(), 2);
}

/// A hunk that starts inside a comment opened by the hunk before it keeps
/// the comment's highlight.
#[test]
fn a_hunk_starting_inside_a_comment_keeps_its_highlight() {
    let patch = "\
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,2 +1,2 @@
 fn one() {}
 /* a long comment
@@ -10,2 +10,2 @@
 still inside the comment
-let a = 1;
+let a = 2;
";
    let doc = super::doc::compute_until(
        super::doc::Input::Patch(patch.into()),
        Some(Language::Rust),
        LineEndings::Exact,
        || false,
    )
    .unwrap();
    // Line 2 is the first line of the second hunk.
    assert_eq!(doc.lines[2].text, "still inside the comment");
    let tokens = &doc.tokens[2];
    assert!(!tokens.is_empty());
    assert!(
        tokens.iter().all(|t| t.kind == TokenKind::Comment),
        "tokens of a line inside a comment: {tokens:?}"
    );
}

/// 800 000 lines, all shown, are about 17.6 million dp tall, past
/// the 2^24 dp an `f32` holds exactly (2 dp apart there). The view finds the
/// row under the pointer, and keeps its scroll across a rebuild, in `f64`.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn diff_view_far_down_hits_the_right_row_and_keeps_the_scroll() {
    use iron_engine_core::core::scroll_controller::{ScrollAlign, ScrollBehavior};
    const LINES: usize = 800_000;
    let id = WidgetId::next();
    let build = || {
        let (old, new) = texts(LINES, &[]);
        Md3DiffView::from_texts(old, new)
            .with_worker_threshold(usize::MAX)
            .with_id(id)
    };
    let mut h = Harness::new(build());
    h.frame(Locale::EnUs);
    h.view_mut().expand_all();
    h.frame(Locale::EnUs);
    assert_eq!(h.view().folded_count(), 0);
    let total = h.list().total_height_precise();
    assert!(total > 16_777_216.0, "past 2^24 dp: {total}");
    let rows = h.view().row_count();
    let row = rows - 9;
    if let Some(list) = h.view_mut().list_mut() {
        list.scroll_to_index(row, ScrollAlign::Center, ScrollBehavior::Instant);
        // An odd offset, between two `f32` values at this length.
        list.scroll_by(1.0);
    }
    h.frame(Locale::EnUs);
    // A drag a quarter dp inside the top and inside the foot of the row
    // selects in that row.
    let r = h.list().item_rect(row);
    let shown = row_texts(&h, row).join("");
    for y in [r.y + 0.25, r.y + r.height - 0.25] {
        h.drag((r.x + 160.0, y), (r.x + r.width - 4.0, y));
        let selected = h.view().selected_text().unwrap_or_default();
        assert!(
            !selected.is_empty() && shown.ends_with(selected.trim_end()),
            "row {row} shows {shown:?}; the drag at y {y} selected {selected:?}"
        );
        h.view_mut().clear_selection();
    }
    // The app rebuilds its tree: same id, same texts, same scroll.
    let before = h.list().scroll_offset();
    h.root = Box::new(build());
    h.frame(Locale::EnUs);
    assert_eq!(h.list().scroll_offset(), before, "the scroll came back");
}

/// A blank line, kept, added or removed, still has a spoken name.
#[test]
fn blank_lines_have_a_spoken_name() {
    let mut h = Harness::new(Md3DiffView::from_texts("a\n\nb\n", "a\n\nb\n\n"));
    h.frame(Locale::EnUs);
    let names: Vec<String> = (0..4).map(|i| h.view().row_summary(i)).collect();
    assert!(names.iter().all(|n| !n.trim().is_empty()), "{names:?}");
    assert!(names.contains(&"Blank line".to_string()), "{names:?}");
    assert!(
        names.contains(&"Added line: Blank line".to_string()),
        "{names:?}"
    );
}

/// A token inside a changed word is drawn on the stronger tone, so its
/// color has to read on that tone too, not only on the line background.
/// The app pass found keywords and numbers at 3.8:1 on the gallery diff.
#[test]
fn tokens_in_changed_words_keep_contrast_on_the_strong_tone() {
    let old = "fn f(nome: &str) -> String {\n    format!(\"{nome}\")\n}\n";
    let new = "fn f(nome: &str, hora: u8) -> String {\n    let p = if hora < 12 { 1 } else { 2 };\n    format!(\"{p}, {nome}\")\n}\n";
    for dark in [false, true] {
        let mut theme = ThemeManager::default();
        theme.set_dark_mode(dark);
        let mut view = Md3DiffView::from_texts(old, new)
            .with_language(iron_text::syntax::Language::Rust)
            .with_toolbar(false);
        let mut engine = LayoutEngine::new();
        let ctx = CssContext::new(WIDTH, HEIGHT).with_locale(Locale::EnUs);
        view.layout(&mut engine, &ctx);
        let scheme = theme.scheme();
        let colors = DiffColors::of(scheme);
        let palette = SyntaxPalette::from_scheme(scheme);
        let kinds = [
            TokenKind::Text,
            TokenKind::Keyword,
            TokenKind::Type,
            TokenKind::Function,
            TokenKind::String,
            TokenKind::Number,
            TokenKind::Comment,
            TokenKind::Operator,
            TokenKind::Punctuation,
            TokenKind::Constant,
        ];
        let mut candidates: Vec<Argb> = kinds.iter().map(|k| palette.color(*k)).collect();
        candidates.extend([
            colors.on_added,
            colors.on_removed,
            scheme.on_surface_variant,
        ]);
        let argb_of = |c: [f32; 4]| {
            candidates
                .iter()
                .copied()
                .find(|a| a.to_linear_f32_rgba() == c)
        };
        let model = view.model.clone();
        let lines = model.borrow().doc.lines.clone();
        let mut checked = 0;
        for (i, line) in lines.iter().enumerate() {
            let Some((bg, strong, _)) = colors.of_kind(line.kind) else {
                continue;
            };
            if !line.spans.iter().any(|s| s.changed) {
                continue;
            }
            let row = DiffRowView {
                id: WidgetId::next(),
                row: Row::Line(i),
                model: model.clone(),
                retained: iron_engine_core::core::dirty::Retained::new(),
            };
            let rect = LayoutRect::new(0.0, 0.0, WIDTH, 22.0);
            let mut out = Vec::new();
            row.render_text(rect, rect, &theme, &mut out);
            // The code pieces are the last commands, in text order.
            let mut end = line.text.len();
            for cmd in out.iter().rev() {
                let piece = cmd.text.as_str();
                let Some(start) = line.text.get(..end).and_then(|t| t.rfind(piece)) else {
                    break;
                };
                let range = start..start + piece.len();
                end = start;
                let color = argb_of(cmd.color).expect("a known text color");
                let in_changed = line
                    .spans
                    .iter()
                    .any(|s| s.changed && s.range.start < range.end && range.start < s.range.end);
                let outside = line
                    .spans
                    .iter()
                    .any(|s| !s.changed && s.range.start < range.end && range.start < s.range.end);
                for (background, on_strong) in [(strong, in_changed), (bg, outside)] {
                    if !on_strong {
                        continue;
                    }
                    let ratio = contrast_ratio(background, color).unwrap_or(0.0);
                    assert!(
                        ratio >= MIN_CONTRAST,
                        "dark={dark} {piece:?} at {ratio:.2}:1 on line {i}"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 0, "no changed word was checked");
    }
}

/// The view opens its menu and keeps the focus: while the menu is open the
/// view's group declares the popup, controls the `Menu` node and points to
/// the lit item, which the `Menu` node lists too.
#[test]
fn diff_view_menu_is_controlled_and_its_lit_item_is_announced() {
    with_font();
    install_widget_clipboard(ClipboardService::new_isolated());
    let mut h = Harness::new(Md3DiffView::from_texts("alpha\nbeta\n", "alpha\nBETA\n"));
    h.frame(Locale::EnUs);
    let group = |tree: &AccessibilityTree| {
        tree.nodes
            .values()
            .find(|n| n.role == AccessibilityRole::Group && n.label.as_deref() == Some("Changes"))
            .cloned()
    };
    let closed = group(&h.a11y()).expect("group node");
    assert!(
        closed.controls.is_empty(),
        "a closed menu is not controlled"
    );

    h.ctrl_key(KeyCode::A);
    assert_eq!(h.key(KeyCode::F10, true), EventResponse::Consumed);
    assert!(h.view().is_menu_open());
    h.frame(Locale::EnUs);
    let tree = h.a11y();
    let open = group(&tree).expect("group node");
    assert!(open.has_popup.is_some());
    assert_eq!(open.controls.len(), 1, "{:?}", open.controls);
    let menu = tree
        .nodes
        .get(&open.controls[0])
        .expect("the controlled menu is in the tree");
    assert_eq!(menu.role, AccessibilityRole::Menu);
    let lit = open.active_descendant.expect("the lit item is announced");
    assert_eq!(menu.active_descendant, Some(lit), "menu and view agree");
    assert!(tree.nodes.contains_key(&lit));
}

/// Only a folded run opens: a line of code keeps the focus and offers no
/// action to assistive technology.
#[test]
fn only_folded_rows_are_announced_as_an_action() {
    let (old, new) = texts(100, &[50]);
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    let nodes = h.list().virtual_accessibility_nodes(h.list_rect());
    assert_eq!(nodes.len(), 10, "2 folds, 6 lines of context, the change");
    for node in &nodes {
        let label = node.label.as_deref().unwrap_or_default();
        assert_eq!(
            node.activates(),
            label.contains("unchanged lines"),
            "{label}"
        );
        assert!(node.is_focusable, "{label}");
    }
}

/// The rows are lower than a touch target: a finger beside a fold opens it, a
/// mouse there does not, and neither does a press past half a target.
#[test]
fn a_finger_beside_a_fold_opens_it() {
    let opened = |finger: bool, below_center: f32| {
        let _finger = finger.then(Finger::down);
        let (old, new) = texts(100, &[50]);
        let mut h = Harness::new(Md3DiffView::from_texts(old, new));
        h.frame(Locale::EnUs);
        let fold = h.list().item_rect(0);
        let (x, y) = (
            fold.x + fold.width * 0.5,
            fold.y + fold.height * 0.5 + below_center,
        );
        h.send(DomEvent::pointer_down(x, y, 0));
        h.send(DomEvent::pointer_up(x, y, 0));
        h.send(DomEvent::click(x, y));
        assert!(fold.height < 48.0 && below_center > fold.height * 0.5);
        h.view().folded_count() == 1
    };
    assert!(opened(true, 20.0), "a finger 20 dp from the center");
    assert!(!opened(false, 20.0), "a mouse on the line of code");
    assert!(!opened(true, 26.0), "past the touch area of the fold");
}

/// A fold is a pointer target tall in every profile; the lines keep the
/// row height of the theme. Every row starts where the one above ends, and is
/// painted and pressed there.
#[test]
fn folds_are_a_pointer_target_tall_and_the_rows_stay_aligned() {
    let (old, new) = texts(400, &[50, 100, 150, 200, 250, 300, 350]);
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    let rows = rows(&h);
    let folds = h.view().folded_count();
    let line = h.view().model.borrow().row_height();
    assert!(line < 24.0, "{line}");
    let mut y = h.list().item_rect(0).y;
    for (i, row) in rows.iter().enumerate() {
        let r = h.list().item_rect(i);
        let height = match row {
            Row::Fold { .. } => 24.0,
            _ => line,
        };
        assert_eq!((r.y, r.height), (y, height), "row {i} {row:?}");
        y += r.height;
        assert_eq!(h.view().row_at(r.y + 0.5), Some((i, false)));
        assert_eq!(h.view().row_at(y - 0.5), Some((i, false)));
    }
    let total = folds as f64 * 24.0 + (rows.len() - folds) as f64 * f64::from(line);
    assert_eq!(h.list().total_height_precise(), total);
    // Scrolled past several folds, the mounted rows are laid out at the
    // heights the list counts, and the numbers are drawn inside their rows.
    h.wheel(0.0, -400.0, false);
    h.frame(Locale::EnUs);
    assert_eq!(h.list().total_height_precise(), total);
    let view = h.list().viewport();
    let mut checked = 0;
    for (i, row) in rows.iter().enumerate() {
        let r = h.list().item_rect(i);
        if r.y < view.y || r.y + r.height > view.y + view.height {
            continue;
        }
        if let Row::Line(line) = row {
            let number = h.view().model.borrow().line(*line).and_then(|l| l.new_no);
            let Some(number) = number else { continue };
            let inside = h
                .drawn_at(&number.to_string())
                .iter()
                .any(|t| t.baseline_y > r.y && t.baseline_y < r.y + r.height);
            assert!(inside, "line {number} in {r:?}");
            checked += 1;
        }
    }
    assert!(checked > 5, "{checked} lines checked");
    // Opening a fold keeps every row on the grid.
    h.view_mut().expand_all();
    h.frame(Locale::EnUs);
    let n = h.view().row_count() as f64;
    assert_eq!(h.list().total_height_precise(), n * f64::from(line));
}

/// A tap on the first visible line does not open the fold scrolled out just
/// above it.
#[test]
fn a_finger_opens_no_fold_out_of_view() {
    let _finger = Finger::down();
    let (old, new) = texts(400, &[50, 100, 150, 200, 250, 300, 350]);
    let mut h = Harness::new(Md3DiffView::from_texts(old, new));
    h.frame(Locale::EnUs);
    let folds = h.view().folded_count();
    let (fold, view) = (h.list().item_rect(0), h.list().viewport());
    h.wheel(0.0, -fold.height, false);
    h.frame(Locale::EnUs);
    let gone = h.list().item_rect(0);
    assert!(gone.y + gone.height <= view.y, "{gone:?} in {view:?}");
    let (x, y) = (view.x + view.width * 0.5, view.y + 4.0);
    assert!(y - (gone.y + gone.height * 0.5) < 24.0, "a finger away");
    h.send(DomEvent::pointer_down(x, y, 0));
    h.send(DomEvent::pointer_up(x, y, 0));
    h.send(DomEvent::click(x, y));
    assert_eq!(h.view().folded_count(), folds);
}
