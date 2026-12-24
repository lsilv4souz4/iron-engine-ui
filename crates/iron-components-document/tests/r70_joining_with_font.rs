//! Incremental paragraph layout with a font that joins letters
//! (Arabic), as the app sees it.
//!
//! Roboto has no Arabic, so this binary registers Roboto and then a system
//! face that has Arabic with joining forms (Arial, Tahoma or Segoe UI from the
//! Windows fonts folder). Without any of them the tests print why and pass
//! (nothing to measure). Runs in its own process: the registered fonts stay
//! out of the other tests.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use iron_components_document::document::Md3DocumentEditor;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::text::layout::TextLayout;

const VK_DELETE: u32 = 46;

/// Arabic faces looked up, in order.
const JOINING_FACES: [&str; 3] = [
    "C:/Windows/Fonts/arial.ttf",
    "C:/Windows/Fonts/tahoma.ttf",
    "C:/Windows/Fonts/segoeui.ttf",
];

/// Registers Roboto (primary) and the first joining face found. `Ok(false)`
/// (and a message) when no joining face is installed.
fn register_fonts() -> Result<bool, String> {
    let roboto = md3_fonts::roboto().ok_or("md3-fonts has no Roboto")?;
    iron_engine_core::text::font_system::register_embedded_font(Arc::from(roboto), 0)
        .map_err(|e| e.to_string())?;
    let Some((path, bytes)) = JOINING_FACES
        .iter()
        .find_map(|p| std::fs::read(p).ok().map(|b| (p, b)))
    else {
        eprintln!("SKIPPED (no Arabic font): none of {JOINING_FACES:?} is installed");
        return Ok(false);
    };
    iron_engine_core::text::font_system::register_embedded_font(Arc::from(bytes), 0)
        .map_err(|e| e.to_string())?;
    // The face must really join: a word is narrower or wider than its
    // letters shaped one by one (isolated forms).
    let word = "سلام";
    let joint = TextLayout::shape_weighted(word, 16, 400).width;
    let alone: f32 = word
        .chars()
        .map(|c| TextLayout::shape_weighted(&c.to_string(), 16, 400).width)
        .sum();
    if joint <= 0.0 || (joint - alone).abs() < 0.5 {
        return Err(format!(
            "{path}: the font does not join the letters (word {joint} px, letters {alone} px)"
        ));
    }
    println!("Arabic font {path} (word {joint:.1} px, loose letters {alone:.1} px)");
    Ok(true)
}

/// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
/// battery sets it, alone and in release).
fn time_budgets() -> bool {
    std::env::var_os("IRON_TIME_BUDGETS").is_some()
}

fn median(mut samples: Vec<u128>) -> u128 {
    samples.sort_unstable();
    samples.get(samples.len() / 2).copied().unwrap_or(0)
}

fn time_us(mut f: impl FnMut()) -> u128 {
    let start = std::time::Instant::now();
    f();
    start.elapsed().as_micros()
}

fn key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: false,
        alt: false,
    })
}

fn select(anchor: usize, focus: usize) -> DomEvent {
    DomEvent::new(DomEventKind::AccessibilitySetSelection { anchor, focus })
}

fn pseudo_random(seed: &mut u64, n: usize) -> usize {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    (*seed >> 33) as usize % n.max(1)
}

/// Arabic words of 1 to 4 letters' worth of joining, spaces between.
const ARABIC_WORDS: [&str; 10] = [
    "سلام ",
    "عليكم ",
    "كتاب ",
    "مدرسة ",
    "في ",
    "من ",
    "البيت ",
    "جميل ",
    "و ",
    "الطالب ",
];

/// About `n` bytes of Arabic text with spaces (`latin`: one Latin word in
/// four, as a mixed paragraph).
fn arabic_text(n: usize, latin: bool) -> String {
    let latin_words = ["texto ", "word ", "exemplo ", "Iron "];
    let mut text = String::with_capacity(n + 32);
    let mut seed = 0x70_03;
    while text.len() < n {
        if latin && pseudo_random(&mut seed, 4) == 0 {
            let i = pseudo_random(&mut seed, latin_words.len());
            text.push_str(latin_words.get(i).copied().unwrap_or(" "));
        } else {
            let i = pseudo_random(&mut seed, ARABIC_WORDS.len());
            text.push_str(ARABIC_WORDS.get(i).copied().unwrap_or(" "));
        }
    }
    text
}

/// About `n` bytes of Arabic letters with no space (one giant word). All
/// letters: the ones that do not join the next (ا د ذ ر ز و ة) leave clean
/// cuts behind them, as in real words.
fn arabic_giant_word(n: usize) -> String {
    arabic_letters(n, "ابتثجحخدذرزسشصضطظعغفقكلمنهوية")
}

/// About `n` bytes of only the letters that join on both sides: one word
/// joined end to end, with no clean cut anywhere.
fn arabic_joined_word(n: usize) -> String {
    arabic_letters(n, "بتثجحخسشصضطظعغفقكلمنهي")
}

/// About `n` bytes of pseudo-random letters of `alphabet`.
fn arabic_letters(n: usize, alphabet: &str) -> String {
    let letters: Vec<char> = alphabet.chars().collect();
    let mut text = String::with_capacity(n + 4);
    let mut seed = 0x70_31;
    while text.len() < n {
        let i = pseudo_random(&mut seed, letters.len());
        text.push(letters.get(i).copied().unwrap_or('ب'));
    }
    text
}

/// Byte offset of the char boundary at or before `at`.
fn floor_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Char index of byte `at` (the editor selects by char).
fn char_index(text: &str, at: usize) -> usize {
    text.get(..floor_boundary(text, at))
        .map_or(0, |t| t.chars().count())
}

fn bench_paragraph(label: &str, text: &str) {
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let theme = ThemeManager::default();
    let mut e = Md3DocumentEditor::from_plain_text(text);
    e.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let mut prims = Vec::new();
    let layout = time_us(|| e.render(rect, rect, &theme, &mut prims));
    let base = char_index(text, text.len() * 2 / 5);
    let mut delete = Vec::new();
    for i in 0..5 {
        e.handle_event(&select(base + i, base + i + 1), rect);
        delete.push(time_us(|| {
            e.handle_event(&key(VK_DELETE), rect);
        }));
    }
    let base = char_index(text, text.len() * 9 / 20);
    let mut typed = Vec::new();
    for i in 0..5 {
        e.handle_event(&select(base + 2 * i, base + 2 * i), rect);
        typed.push(time_us(|| {
            e.handle_event(&DomEvent::new(DomEventKind::TextInput("ب".into())), rect);
        }));
    }
    let (delete, typed) = (median(delete), median(typed));
    println!(
        "with Arabic font {label} bytes={} delete={delete}us key={typed}us full_layout={layout}us",
        text.len(),
    );
    if time_budgets() {
        // About these (release, Windows); the limit leaves room for a slower run.
        //   arabic: delete 1.8 ms, key 1.4 ms, layout 553 ms
        //   arabic_latin: delete 1.6 ms, key 1.6 ms, layout 628 ms
        //   arabic_single_word: delete 2.8 ms, key 2.0 ms, layout 377 ms
        //   arabic_all_joined: delete 10 ms, key 7.9 ms, layout 366 ms
        let (delete_max, typed_max, layout_max) = match label {
            "arabic" => (4_500, 3_600, 1_400_000),
            "arabic_latin" => (3_900, 4_200, 1_600_000),
            "arabic_single_word" => (7_200, 5_100, 950_000),
            "arabic_all_joined" => (26_000, 20_000, 920_000),
            _ => (u128::MAX, u128::MAX, u128::MAX),
        };
        assert!(delete < delete_max, "{label}: Delete {delete} us");
        assert!(typed < typed_max, "{label}: key {typed} us");
        assert!(layout < layout_max, "{label}: layout {layout} us");
    }
}

/// What the editor paints around char `at` (caret there, view scrolled to it).
fn paint_at(e: &mut Md3DocumentEditor, at: usize) -> Vec<String> {
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    e.handle_event(&select(at, at), rect);
    let mut prims = Vec::new();
    e.render(rect, rect, &ThemeManager::default(), &mut prims);
    prims.iter().map(|p| format!("{p:?}")).collect()
}

/// Random edits near char `base` laid out incrementally paint the same as
/// the edited text laid out from scratch.
fn incremental_matches_scratch(text: &str, base: usize, typed: &[&str]) -> Result<(), String> {
    let chars = text.chars().count();
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let mut e = Md3DocumentEditor::from_plain_text(text);
    e.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let mut prims = Vec::new();
    e.render(rect, rect, &ThemeManager::default(), &mut prims);
    let mut seed: u64 = 0x70;
    for _ in 0..60 {
        let at = base + pseudo_random(&mut seed, 2_000);
        let len = pseudo_random(&mut seed, 12);
        e.handle_event(&select(at, at + len), rect);
        let _ = match typed
            .get(pseudo_random(&mut seed, typed.len()))
            .copied()
            .unwrap_or("")
        {
            "" => e.handle_event(&key(VK_DELETE), rect),
            t => e.handle_event(&DomEvent::new(DomEventKind::TextInput(t.into())), rect),
        };
    }
    let mut fresh = Md3DocumentEditor::from_plain_text(&e.plain_text());
    fresh.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    for at in [
        0,
        base - 10,
        base + 500,
        base + 1_200,
        base + 2_100,
        chars - 10,
    ] {
        let (a, b) = (paint_at(&mut e, at), paint_at(&mut fresh, at));
        if a != b {
            let i = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(0);
            return Err(format!(
                "{} bytes: paint differs from the from-scratch layout near {at}: {:?} / {:?}",
                text.len(),
                a.get(i),
                b.get(i)
            ));
        }
    }
    println!(
        "with Arabic font: 60 edits in {} bytes = from-scratch layout",
        text.len()
    );
    Ok(())
}

/// Letters, spaces and Latin typed by the random edits.
const TYPED: [&str; 8] = ["ب", "سلام", " ", "x", "في ", "ab cd", "ـ", ""];

#[test]
fn r70_03_incremental_matches_scratch_with_a_joining_font() -> Result<(), String> {
    if !register_fonts()? {
        return Ok(());
    }
    incremental_matches_scratch(&arabic_text(30_000, false), 5_000, &TYPED)?;
    incremental_matches_scratch(&arabic_text(30_000, true), 5_000, &TYPED)?;
    incremental_matches_scratch(&arabic_giant_word(30_000), 5_000, &TYPED)?;
    incremental_matches_scratch(&arabic_joined_word(30_000), 5_000, &TYPED)?;
    Ok(())
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn r70_03_benches_with_a_joining_font() -> Result<(), String> {
    if !register_fonts()? {
        return Ok(());
    }
    bench_paragraph("arabic", &arabic_text(1_000_000, false));
    bench_paragraph("arabic_latin", &arabic_text(1_000_000, true));
    bench_paragraph("arabic_single_word", &arabic_giant_word(1_000_000));
    bench_paragraph("arabic_all_joined", &arabic_joined_word(1_000_000));
    incremental_matches_scratch(&arabic_text(1_000_000, false), 200_000, &TYPED)?;
    incremental_matches_scratch(&arabic_giant_word(1_000_000), 200_000, &TYPED)?;
    incremental_matches_scratch(&arabic_joined_word(1_000_000), 200_000, &TYPED)?;
    Ok(())
}
