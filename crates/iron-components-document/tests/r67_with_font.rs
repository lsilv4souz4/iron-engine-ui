//! The editor benches with a real font, as the app sees them.
//!
//! The unit tests of this crate run without any font (iron-engine-core has neither
//! `system-fonts` nor an embedded face there), so every shaping measures width
//! 0 and nothing wraps. This binary registers the real Roboto only for itself
//! and measures through the public API. Prints the numbers; asserts only the
//! shape of the case (the realistic paragraph wraps into many lines); with
//! `IRON_TIME_BUDGETS` it also holds the 1M-line and 1 MB figures to a budget.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use iron_components_document::document::Md3DocumentEditor;
use iron_components_document::editor::Md3CodeEditor;
use iron_components_document::rich_text::RichPos;
use iron_components_document::text_area::Md3TextArea;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;

/// Windows virtual-key codes the editors read.
const VK_RIGHT: u32 = 39;
const VK_DELETE: u32 = 46;

fn register_roboto() -> Result<(), String> {
    let bytes = md3_fonts::roboto().ok_or("md3-fonts has no Roboto")?;
    iron_engine_core::text::font_system::register_embedded_font(Arc::from(bytes), 0)
        .map_err(|e| e.to_string())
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

/// Same realistic text as the unit bench: words of 1 to 9 letters and spaces.
fn realistic_megabyte() -> String {
    let words = [
        "texto ",
        "de ",
        "exemplo ",
        "com ",
        "palavras ",
        "normais ",
        "e ",
        "frases ",
    ];
    let mut text = String::with_capacity(1_000_100);
    let mut i = 0usize;
    while text.len() < 1_000_000 {
        text.push_str(words.get(i % words.len()).copied().unwrap_or(" "));
        i = i.wrapping_mul(31).wrapping_add(7) % 1_009;
    }
    text
}

/// Content height of the document, read from the scrollbar thumb the editor
/// paints (thumb = track² / total, the last primitive of `render`).
fn content_height(e: &Md3DocumentEditor, width: f32) -> f32 {
    let r = LayoutRect::new(0.0, 0.0, width, 10_000.0);
    let mut prims = Vec::new();
    e.render(r, r, &ThemeManager::default(), &mut prims);
    let track = r.height - 12.0;
    match prims.last() {
        Some(thumb) if prims.len() > 1 && thumb.bounds[3] > 0.0 => track * track / thumb.bounds[3],
        _ => track,
    }
}

fn bench_paragraph(label: &str, text: &str) -> f32 {
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let theme = ThemeManager::default();
    let mut e = Md3DocumentEditor::from_plain_text(text);
    e.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    // Where the Delete goes: the first paint lays out the whole paragraph
    // (as `after_edit` does after each edit), and the bare model edit.
    let mut prims = Vec::new();
    let layout = time_us(|| e.render(rect, rect, &theme, &mut prims));
    let mut model = iron_components_document::document::DocumentModel::from_plain_text(text);
    let model_us = median(
        (0..5)
            .map(|i| {
                time_us(|| {
                    let _ =
                        model.delete(RichPos::new(0, 300_000 + i), RichPos::new(0, 300_001 + i));
                })
            })
            .collect(),
    );
    let height = content_height(&e, 800.0);
    let mut prims = Vec::new();
    e.render(rect, rect, &theme, &mut prims);
    e.handle_event(&select(500_000, 500_000), rect);
    let mut arrow = Vec::new();
    for _ in 0..5 {
        arrow.push(time_us(|| {
            e.handle_event(&key(VK_RIGHT), rect);
        }));
    }
    let mut delete = Vec::new();
    for i in 0..5 {
        e.handle_event(&select(400_000 + i, 400_001 + i), rect);
        delete.push(time_us(|| {
            e.handle_event(&key(VK_DELETE), rect);
        }));
    }
    // A key typed in the middle of the paragraph.
    let mut typed = Vec::new();
    for i in 0..5 {
        e.handle_event(&select(450_000 + 2 * i, 450_000 + 2 * i), rect);
        typed.push(time_us(|| {
            e.handle_event(&DomEvent::new(DomEventKind::TextInput("x".into())), rect);
        }));
    }
    let (delete, typed) = (median(delete), median(typed));
    println!(
        "with font: document {label} paragraph=1MB height={height:.0}px \
         approx_lines={:.0} arrow={}us delete={delete}us key={typed}us full_layout={layout}us model={model_us}us",
        height / 24.0,
        median(arrow),
    );
    if time_budgets() {
        // About these (release, Windows); the limit leaves room for a slower run.
        //   single_word: delete 17 ms, key 15.5 ms, layout 477 ms
        //   single_word_varied: delete 6.3 ms, key 4.0 ms, layout 936 ms
        //   realistic: delete 2.6 ms, key 2.7 ms, layout 462 ms
        let (delete_max, typed_max, layout_max) = match label {
            "single_word" => (45_000, 40_000, 1_200_000),
            "single_word_varied" => (16_000, 10_000, 2_400_000),
            "realistic" => (7_000, 7_000, 1_200_000),
            _ => (u128::MAX, u128::MAX, u128::MAX),
        };
        assert!(delete < delete_max, "{label}: Delete {delete} us");
        assert!(typed < typed_max, "{label}: key {typed} us");
        assert!(layout < layout_max, "{label}: layout {layout} us");
    }
    height
}

/// What the editor paints around `at` (caret there, view scrolled to it).
fn paint_at(e: &mut Md3DocumentEditor, at: usize) -> Vec<String> {
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    e.handle_event(&select(at, at), rect);
    let mut prims = Vec::new();
    e.render(rect, rect, &ThemeManager::default(), &mut prims);
    prims.iter().map(|p| format!("{p:?}")).collect()
}

/// One word of `n` bytes, no space nor break point: pseudo-random
/// lowercase letters (an `f` before `i` or `l` makes a ligature), so the
/// forced splits fall at varied places, as in a long hash or base64 blob.
fn giant_word(n: usize) -> String {
    let letters = b"abcdefghijklmnopqrstuvwxyzfflfi";
    let mut seed: u64 = 0x68_02;
    (0..n)
        .map(|_| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let i = (seed >> 33) as usize % letters.len();
            char::from(letters.get(i).copied().unwrap_or(b'a'))
        })
        .collect()
}

/// Giant words with normal text and soft breaks between them.
fn giant_words_and_text(n: usize) -> String {
    let mut text = String::with_capacity(n + 64);
    let mut k = 0usize;
    while text.len() < n {
        text.push_str(&giant_word(3_000 + 997 * (k % 5)));
        text.push_str(if k.is_multiple_of(3) {
            " texto normal entre palavras\n"
        } else {
            " e mais "
        });
        k += 1;
    }
    text
}

/// With the real font (lines that really wrap), random edits laid out
/// incrementally paint the same as the same text laid out from scratch.
fn incremental_matches_scratch_with_font(size: usize, base: usize) -> Result<(), String> {
    let text: String = realistic_megabyte().chars().take(size).collect();
    incremental_matches_scratch(
        &text,
        base,
        &["x", " ", "palavra ", "ab cd", "longuissimapalavra", ""],
    )
}

/// Random edits near `base` laid out incrementally paint
/// the same as the edited text laid out from scratch.
fn incremental_matches_scratch(text: &str, base: usize, typed: &[&str]) -> Result<(), String> {
    let size = text.len();
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let mut e = Md3DocumentEditor::from_plain_text(text);
    e.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let mut prims = Vec::new();
    e.render(rect, rect, &ThemeManager::default(), &mut prims);
    let mut seed: u64 = 0x13;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n.max(1)
    };
    for _ in 0..60 {
        let at = base + next(4_000);
        let len = next(12);
        e.handle_event(&select(at, at + len), rect);
        let _ = match typed.get(next(typed.len())).copied().unwrap_or("") {
            "" => e.handle_event(&key(VK_DELETE), rect),
            t => e.handle_event(&DomEvent::new(DomEventKind::TextInput(t.into())), rect),
        };
    }
    let mut fresh = Md3DocumentEditor::from_plain_text(&e.plain_text());
    fresh.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    for at in [
        0,
        base - 10,
        base + 1_000,
        base + 2_500,
        base + 4_100,
        size - 10,
    ] {
        let (a, b) = (paint_at(&mut e, at), paint_at(&mut fresh, at));
        if a != b {
            let i = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(0);
            return Err(format!(
                "{size}: paint differs from the from-scratch layout near {at}: {:?} / {:?}",
                a.get(i),
                b.get(i)
            ));
        }
    }
    if content_height(&e, 800.0) != content_height(&fresh, 800.0) {
        return Err("height differs from the from-scratch layout".into());
    }
    println!("with font: 60 edits in {size} bytes = from-scratch layout (paint and height)");
    Ok(())
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn r67_09_benches_with_a_real_font() -> Result<(), String> {
    register_roboto()?;
    let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
    let theme = ThemeManager::default();

    // Text area: keystroke and accessibility publication.
    for lines in [100_000usize, 1_000_000] {
        let rows: Vec<String> = (0..lines)
            .map(|i| format!("line {i}: example text"))
            .collect();
        let middle: usize = rows
            .iter()
            .take(lines / 2)
            .map(|r| r.chars().count() + 1)
            .sum();
        let mut area = Md3TextArea::new("A").with_value(&rows.join("\n"));
        area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        area.handle_event(&select(middle, middle), rect);
        let mut prims = Vec::new();
        area.render(rect, rect, &theme, &mut prims);
        let mut keys = Vec::new();
        for _ in 0..5 {
            keys.push(time_us(|| {
                area.handle_event(&DomEvent::new(DomEventKind::TextInput("a".into())), rect);
            }));
        }
        let mut prims = Vec::new();
        area.render(rect, rect, &theme, &mut prims);
        let mut access = Vec::new();
        for _ in 0..5 {
            access.push(time_us(|| {
                std::hint::black_box(area.accessibility_node(rect));
            }));
        }
        let (key_us, access_us) = (median(keys), median(access));
        println!(
            "with font: text area lines={lines} key_in_middle={key_us}us \
             accessibility={access_us}us visual_lines={}",
            area.visual_line_count()
        );
        if lines == 1_000_000 && time_budgets() {
            // About 1.7 ms (key) and 14.8 ms (accessibility node) (release,
            // Windows); the limit leaves room for a slower run.
            assert!(key_us < 4_500, "text area key at 1M lines: {key_us} us");
            assert!(
                access_us < 40_000,
                "text area accessibility node at 1M lines: {access_us} us"
            );
        }
    }

    // Code editor: accessibility publication.
    for lines in [100_000usize, 1_000_000] {
        let text = (0..lines)
            .map(|i| format!("linha {i} ação"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut editor = Md3CodeEditor::from_text(&text);
        editor.scroll_line_offset = lines / 2;
        editor.cursor_line = lines / 2;
        let mut access = Vec::new();
        for _ in 0..5 {
            access.push(time_us(|| {
                std::hint::black_box(editor.accessibility_node(rect));
            }));
        }
        let access_us = median(access);
        println!("with font: editor lines={lines} accessibility={access_us}us");
        if lines == 1_000_000 && time_budgets() {
            // About 11 ms (release, Windows); the limit leaves room for a slower run.
            assert!(
                access_us < 30_000,
                "editor accessibility node at 1M lines: {access_us} us"
            );
        }
    }

    // Document editor: arrow and Delete in a 1 MB paragraph.
    bench_paragraph("single_word", &"ab".repeat(500_000));
    // One 1 MB word of varied letters (forced splits only).
    bench_paragraph("single_word_varied", &giant_word(1_000_000));
    let height = bench_paragraph("realistic", &realistic_megabyte());
    incremental_matches_scratch_with_font(30_000, 10_000)?;
    incremental_matches_scratch_with_font(1_000_000, 400_000)?;
    // Edits inside giant words, alone and mixed with normal text.
    let in_word = ["x", "fi", "ab", "ç", " ", "", ""];
    incremental_matches_scratch(&giant_word(30_000), 10_000, &in_word)?;
    incremental_matches_scratch(&giant_word(1_000_000), 400_000, &in_word)?;
    incremental_matches_scratch(&giant_words_and_text(60_000), 20_000, &in_word)?;
    // A periodic giant word, whose breaks all move after an edit
    // (long windows wrapped in pieces).
    incremental_matches_scratch(&"ab".repeat(30_000), 10_000, &in_word)?;
    incremental_matches_scratch(&"ab".repeat(500_000), 400_000, &in_word)?;
    // At most 40 px per line at 16 px text: more than 1000 lines.
    if height / 40.0 <= 1_000.0 {
        return Err(format!(
            "the realistic paragraph did not wrap into lines (height {height} px)"
        ));
    }
    Ok(())
}
