//! Splitting text into animated pieces without moving a single glyph,
//! and the scramble and typewriter effects built on it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_ui::window::HostInstant as Instant;
use std::time::Duration;

use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::text::layout::{wrap_line_ranges_weighted, TextLayout};

const W: f32 = 800.0;
const H: f32 = 600.0;
const SIZE: u32 = 16;

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let app = WinitApp::new("text", W as u32, H as u32).with_root(root);
        let mut host = Self {
            app,
            now: Instant::now(),
        };
        host.frame();
        host
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(W as u32, H as u32));
    }
    fn step(&mut self, ms: u64) -> bool {
        self.now += Duration::from_millis(ms);
        let active = self.app.step_frame_with_now(self.now).1;
        self.frame();
        active
    }
    fn settle(&mut self) {
        for _ in 0..50 {
            if !self.step(16) {
                break;
            }
        }
        self.frame();
    }
}

fn boxed(width: f32, view: Md3SplitText) -> FlexContainer {
    let mut root = FlexContainer::col();
    root.style = FlexDivStyle::col().with_width(CssValue::Dp(width));
    root.with_child(view)
}

fn splitter(text: &str, by: SplitBy) -> TextSplitter {
    TextSplitter::new(text, by).with_font_size(SIZE, 24.0)
}

/// Pen position of every glyph of each drawn line, keyed by its byte offset in
/// the whole text: exactly where the unsplit text puts each glyph.
fn whole_text_glyphs(text: &str, width: f32) -> Vec<(usize, u16, f32, usize)> {
    let mut out = Vec::new();
    for (index, range) in wrap_line_ranges_weighted(text, SIZE, 0, width)
        .iter()
        .enumerate()
    {
        let layout = TextLayout::shape(&text[range.clone()], SIZE);
        let mut pen = 0.0;
        for glyph in &layout.glyphs {
            out.push((
                range.start + glyph.cluster as usize,
                glyph.glyph_id,
                pen,
                index,
            ));
            pen += glyph.advance;
        }
    }
    out
}

/// Every glyph of every piece, placed on its own, lands where the unsplit text
/// has that same glyph. Returns the number of glyphs compared.
fn assert_no_reflow(text: &str, width: f32, split: &TextSplitter) -> usize {
    let whole = whole_text_glyphs(text, width);
    let pieces = split.pieces();
    assert!(!pieces.is_empty());
    let mut compared = 0;
    for piece in &pieces {
        let alone = TextLayout::shape(&piece.text, SIZE);
        let mut pen = piece.x;
        for glyph in &alone.glyphs {
            let at = piece.range.start + glyph.cluster as usize;
            let same = whole
                .iter()
                .find(|g| g.0 == at && g.1 == glyph.glyph_id && (g.2 - pen).abs() < 0.75)
                .unwrap_or_else(|| {
                    panic!(
                        "{:?}: glyph at byte {at} moved or changed shape: {pen} {} {:?}",
                        piece.text,
                        glyph.glyph_id,
                        whole
                            .iter()
                            .filter(|g| g.0.abs_diff(at) <= 1)
                            .collect::<Vec<_>>()
                    )
                });
            assert_eq!(same.3, piece.line, "{:?}", piece.text);
            compared += 1;
            pen += glyph.advance;
        }
    }
    compared
}

fn has_arabic_font() -> bool {
    TextLayout::has_font()
        && TextLayout::shape("م", SIZE)
            .glyphs
            .iter()
            .all(|g| g.glyph_id != 0)
}

#[test]
fn letters_stay_exactly_where_the_whole_text_has_them() {
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): the letter positions need one");
        return;
    }
    let text = "Type AVAST office waffle fi kerning and wrapping across several lines";
    let split = splitter(text, SplitBy::Letters);
    let mut host = Host::new(boxed(180.0, split.view()));
    host.settle();
    let pieces = split.pieces();
    let glyphs = whole_text_glyphs(text, 180.0);
    assert!(pieces.iter().map(|p| p.line).max().unwrap() >= 2, "wraps");
    let compared = assert_no_reflow(text, 180.0, &split);
    let visible = glyphs
        .iter()
        .filter(|g| !text[g.0..].starts_with(' '))
        .count();
    assert_eq!(compared, visible, "nothing lost, nothing drawn twice");
    // Layout rounds boxes to whole pixels; the paint position must not.
    let mut fractional = false;
    for (index, piece) in pieces.iter().enumerate() {
        let origin = split.painted_origin(index).unwrap();
        assert!(
            (origin[0] - piece.x).abs() < 0.01,
            "{:?}: {origin:?}",
            piece.text
        );
        fractional |= piece.x.fract().abs() > 0.05;
    }
    assert!(fractional, "this text must exercise sub-pixel positions");
}

#[test]
fn arabic_keeps_its_joined_forms_and_positions() {
    assert!(
        has_arabic_font() || !cfg!(windows),
        "Windows ships Arabic fonts"
    );
    if !has_arabic_font() {
        eprintln!("SKIPPED (no Arabic font): the joined forms need one");
        return;
    }
    let text = "مرحبا بالعالم الجميل";
    let split = splitter(text, SplitBy::Letters);
    let mut host = Host::new(boxed(400.0, split.view()));
    host.settle();
    assert_no_reflow(text, 400.0, &split);
    let pieces = split.pieces();
    assert!(
        pieces.iter().any(|p| p.text.chars().count() > 1),
        "joined letters move together"
    );
    assert!(pieces.iter().all(|p| p.rtl));
    // Reading order is logical: the first piece starts the text.
    assert_eq!(pieces[0].range.start, 0);
    assert!(pieces[0].x > pieces[1].x, "right to left");
    // Joined letters never get separated: م and ر stay in one piece.
    assert_eq!(pieces[0].text, "مر");

    // A required ligature is one piece.
    let lam_alef = splitter("لا", SplitBy::Letters);
    assert_eq!(lam_alef.pieces().len(), 1);
}

#[test]
fn words_and_lines_of_right_to_left_text_do_not_move() {
    if !has_arabic_font() {
        eprintln!("SKIPPED (no Arabic font): the right-to-left positions need one");
        return;
    }
    let text = "مرحبا بالعالم configuração الجميل";
    for by in [SplitBy::Words, SplitBy::Lines] {
        let split = splitter(text, by);
        let mut host = Host::new(boxed(160.0, split.view()));
        host.settle();
        assert_no_reflow(text, 160.0, &split);
    }
}

#[test]
fn cjk_splits_by_character_and_emoji_stay_whole() {
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): splitting the text needs one");
        return;
    }
    assert_eq!(splitter("日本語テキスト", SplitBy::Words).pieces().len(), 7);
    assert_eq!(splitter("日本語", SplitBy::Letters).pieces().len(), 3);
    let split = splitter("a👩\u{200d}💻e\u{301}", SplitBy::Letters);
    let texts: Vec<String> = split.pieces().into_iter().map(|p| p.text).collect();
    assert_eq!(texts, ["a", "👩\u{200d}💻", "e\u{301}"]);
}

#[test]
fn words_keep_their_punctuation_and_drop_the_spaces() {
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): splitting the text needs one");
        return;
    }
    let texts: Vec<String> = splitter("Hello, world!  All good?", SplitBy::Words)
        .pieces()
        .into_iter()
        .map(|p| p.text)
        .collect();
    assert_eq!(texts, ["Hello,", "world!", "All", "good?"]);
}

fn labels(widget: &dyn Widget, out: &mut Vec<String>) {
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 100.0);
    if let Some(node) = widget.accessibility_node(rect) {
        out.extend(node.label);
    }
    for node in widget.virtual_accessibility_nodes(rect) {
        out.extend(node.label);
    }
    for child in widget.children() {
        labels(child.as_ref(), out);
    }
}

#[test]
fn the_screen_reader_reads_the_whole_text_once() {
    let text = "Welcome back";
    let split = splitter(text, SplitBy::Letters);
    let mut view = split.view();
    let sizer = view.children()[0].id();
    let mut boxes = LayoutBoxes::default();
    boxes.insert(sizer, LayoutRect::new(0.0, 0.0, 400.0, 24.0));
    assert!(view.prepare_layout(&boxes), "the pieces need a layout");
    assert!(view.children().len() > 1, "pieces were created");
    let mut found = Vec::new();
    labels(&view, &mut found);
    assert_eq!(found, [text], "once, and no piece on its own");
}

#[test]
fn a_finished_split_asks_for_no_frames() {
    let split = splitter("Still", SplitBy::Letters);
    let mut host = Host::new(boxed(400.0, split.view()));
    host.settle();
    assert!(!host.step(16));
}

#[test]
fn animating_a_piece_moves_only_that_piece_and_never_lays_out_again() {
    let split = splitter("Hello world", SplitBy::Words);
    let mut host = Host::new(boxed(400.0, split.view()));
    host.settle();
    let props = split.piece_props();
    let before = split.pieces();
    let mut tween = props[0].y.to(20.0).with_duration(0.2);
    tween.tick(0.1);
    host.step(16);
    assert_eq!(split.pieces(), before);
    assert_eq!(props[1].y.get(), 0.0);
}

#[test]
fn typewriter_reveals_in_reading_order_without_moving_anything() {
    let split = splitter("abc", SplitBy::Letters);
    let mut host = Host::new(boxed(400.0, split.view()));
    host.settle();
    let before = split.pieces();
    let writer = Typewriter::new(&split).with_speed(10.0);
    let mut tween = writer.tween();
    assert_eq!(split.revealed(), 0, "hidden until it starts");
    tween.tick(0.15);
    assert_eq!(split.revealed(), 1);
    tween.tick(0.1);
    assert_eq!(split.revealed(), 2);
    host.step(16);
    assert_eq!(split.pieces(), before);
    while tween.tick(0.1) {}
    assert_eq!(split.revealed(), 3);
    tween.revert();
    assert_eq!(split.revealed(), 3, "revert shows everything again");
    assert!(!host.step(16));
}

#[test]
fn typewriter_with_reduced_motion_is_short() {
    let split = splitter("abcdef", SplitBy::Letters);
    split.set_reduced_motion(true);
    let mut tween = Typewriter::new(&split).with_speed(1.0).tween();
    for _ in 0..20 {
        tween.tick(0.01);
    }
    assert_eq!(split.revealed(), 6, "done within the fade");
}

#[test]
fn scramble_settles_on_the_text_from_the_start_and_is_reproducible() {
    let split = splitter("HELLO", SplitBy::Letters);
    let chars = "XYZ";
    let mut one = TextScramble::new(&split)
        .with_chars(chars)
        .with_seed(7)
        .tween()
        .with_duration(1.0)
        .with_ease(Ease::linear());
    one.tick(0.5);
    let shown: Vec<String> = (0..5).map(|i| split.shown(i)).collect();
    assert_eq!(shown[0], "H", "resolved in reading order");
    assert!(
        shown[4].len() == 1 && chars.contains(shown[4].as_str()),
        "{shown:?}"
    );

    let other = splitter("HELLO", SplitBy::Letters);
    let mut two = TextScramble::new(&other)
        .with_chars(chars)
        .with_seed(7)
        .tween()
        .with_duration(1.0)
        .with_ease(Ease::linear());
    two.tick(0.5);
    assert_eq!(shown, (0..5).map(|i| other.shown(i)).collect::<Vec<_>>());

    while one.tick(0.1) {}
    assert_eq!((0..5).map(|i| split.shown(i)).collect::<String>(), "HELLO");
}

#[test]
fn scramble_with_reduced_motion_shows_the_text() {
    let split = splitter("HI", SplitBy::Letters);
    split.set_reduced_motion(true);
    let mut tween = TextScramble::new(&split).tween().with_duration(1.0);
    tween.tick(0.05);
    assert_eq!(split.shown(1), "I");
}

fn drawn(widget: &dyn Widget, out: &mut Vec<String>) {
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 100.0);
    let mut commands = Vec::new();
    widget.render_text(rect, rect, &ThemeManager::default(), &mut commands);
    out.extend(commands.iter().map(|c| c.text.to_string()));
    for child in widget.children() {
        drawn(child.as_ref(), out);
    }
}

#[test]
fn only_the_pieces_are_drawn_and_only_those_revealed() {
    if !TextLayout::has_font() {
        eprintln!("SKIPPED (no font): drawing the pieces needs one");
        return;
    }
    let split = splitter("abc", SplitBy::Letters);
    let mut view = split.view();
    let sizer = view.children()[0].id();
    let mut boxes = LayoutBoxes::default();
    boxes.insert(sizer, LayoutRect::new(0.0, 0.0, 400.0, 24.0));
    view.prepare_layout(&boxes);
    let mut texts = Vec::new();
    drawn(&view, &mut texts);
    assert_eq!(texts, ["a", "b", "c"], "the text underneath is not painted");
    split.set_revealed(1);
    let mut texts = Vec::new();
    drawn(&view, &mut texts);
    assert_eq!(texts, ["a"]);
}

/// The text the host's last frame drew (base and overlay), with positions.
fn drawn_frame(host: &Host) -> String {
    let (_, text, _, overlay) = host.app.frame_commands();
    format!("{text:?} {overlay:?}")
}

/// A reveal step marks only the pieces it shows or hides. After
/// steps forward and back, the retained scene equals the scene of a split
/// built at that count from scratch.
#[test]
fn reveal_steps_repaint_only_their_pieces_and_match_a_fresh_scene() {
    let text = "typing one piece at a time";
    let split = splitter(text, SplitBy::Letters);
    let mut host = Host::new(boxed(400.0, split.view()));
    host.settle();
    split.set_revealed(0);
    host.settle();
    let mut scenes = Vec::new();
    for count in [1, 2, 3, 7, 5, 2, 9, 12] {
        split.set_revealed(count);
        host.step(16);
        let fresh = splitter(text, SplitBy::Letters);
        let mut other = Host::new(boxed(400.0, fresh.view()));
        other.settle();
        fresh.set_revealed(count);
        other.settle();
        assert_eq!(drawn_frame(&host), drawn_frame(&other), "{count} pieces");
        scenes.push(drawn_frame(&host));
    }
    assert_ne!(scenes.first(), scenes.last(), "the scene shows the count");
}
