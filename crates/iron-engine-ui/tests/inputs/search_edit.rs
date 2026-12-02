//! `Md3SearchBar` edits
//! through the shared core (`TextEditState`), like the text field: IME,
//! selection (Shift+arrows, Ctrl+A, pointer), the widget's clipboard,
//! undo/redo, consumed letters and a blinking caret at no cost at rest.

use crate::support;
use support::*;

use std::collections::HashMap;
use std::sync::Arc;

use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
use iron_engine_ui::core::dirty::{tick_counters, Dirty};
use iron_engine_ui::core::widget::tick_child;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::services::{install_widget_clipboard, ClipboardService};

const WINDOW: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 800.0,
    height: 800.0,
};

fn press(chord: &str) -> Result<DomEvent, String> {
    KeyDsl::press(chord)
}

fn overlay(w: &dyn Widget, rect: LayoutRect) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    let mut hits = Vec::new();
    w.collect_overlay_hit_boxes(rect, WINDOW, &mut hits, &mut HashMap::new());
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render_overlay(rect, WINDOW, &theme, &mut prims);
    w.render_overlay_text(rect, WINDOW, &theme, &mut text);
    (prims, text)
}

/// An expanded, focused bar with `value`.
fn open_bar(value: &str) -> Result<(Md3SearchBar, LayoutRect), String> {
    let mut bar = Md3SearchBar::new("Buscar").with_value(value);
    let rect = std_layout(&mut bar, 600.0)?;
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    bar.set_expanded(true);
    overlay(&bar, rect);
    Ok((bar, rect))
}

#[test]
fn ime_composition_is_painted_and_commit_inserts() -> Result<(), String> {
    let (mut bar, rect) = open_bar("a")?;
    let preedit = DomEvent::new(DomEventKind::ImePreedit("ka".into(), Some((2, 2))));
    assert_eq!(bar.handle_event(&preedit, rect), EventResponse::Consumed);
    assert_eq!(bar.query(), "a", "a composition is not text yet");
    let (_, text) = overlay(&bar, rect);
    assert!(
        text.iter().any(|t| t.text == "ka"),
        "the composition is painted"
    );
    KeyDsl::send(&mut bar, rect, &KeyDsl::ime(&["k", "か"], "か"));
    assert_eq!(bar.query(), "aか");
    let (_, text) = overlay(&bar, rect);
    assert!(!text.iter().any(|t| t.text == "か"), "composition gone");
    assert!(bar.ime_caret_area(rect).is_some());
    Ok(())
}

#[test]
fn selection_copy_cut_paste_and_select_all() -> Result<(), String> {
    let clipboard = ClipboardService::new_isolated();
    install_widget_clipboard(clipboard.clone());
    let (mut bar, rect) = open_bar("banana")?;
    let (plain, _) = overlay(&bar, rect);
    bar.handle_event(&key(HOME), rect);
    for _ in 0..3 {
        bar.handle_event(&press("Shift+Right")?, rect);
    }
    let (selected, _) = overlay(&bar, rect);
    assert_eq!(
        selected.len(),
        plain.len() + 1,
        "the selection is highlighted"
    );
    assert_eq!(
        bar.handle_event(&press("Ctrl+C")?, rect),
        EventResponse::Consumed
    );
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("ban"));
    assert_eq!(bar.query(), "banana");
    bar.handle_event(&press("Ctrl+X")?, rect);
    assert_eq!(bar.query(), "ana");
    bar.handle_event(&key(END), rect);
    assert_eq!(
        bar.handle_event(&press("Ctrl+V")?, rect),
        EventResponse::Consumed
    );
    assert_eq!(bar.query(), "anaban");
    bar.handle_event(&press("Ctrl+A")?, rect);
    bar.handle_event(&DomEvent::new(DomEventKind::TextInput("x".into())), rect);
    assert_eq!(bar.query(), "x");
    Ok(())
}

#[test]
fn pointer_drag_selects() -> Result<(), String> {
    let clipboard = ClipboardService::new_isolated();
    install_widget_clipboard(clipboard.clone());
    let (mut bar, rect) = open_bar("kiwi")?;
    let header = bar.view_rect(rect, WINDOW);
    let text = bar.text_rect(
        LayoutRect::new(header.x, header.y, header.width, rect.height),
        true,
    );
    let y = rect.y + rect.height * 0.5;
    bar.handle_event(&DomEvent::pointer_down(text.x + 1.0, y, 0), rect);
    bar.handle_event(
        &DomEvent::new(DomEventKind::PointerMove {
            x: text.x + 300.0,
            y,
        }),
        rect,
    );
    bar.handle_event(&DomEvent::pointer_up(text.x + 300.0, y, 0), rect);
    bar.handle_event(&DomEvent::click(text.x + 300.0, y), rect);
    bar.handle_event(&press("Ctrl+C")?, rect);
    assert_eq!(clipboard.get_text().ok().as_deref(), Some("kiwi"));
    assert!(bar.is_expanded());
    Ok(())
}

#[test]
fn undo_and_redo() -> Result<(), String> {
    let (mut bar, rect) = open_bar("")?;
    KeyDsl::send(&mut bar, rect, &KeyDsl::type_text("uva"));
    assert_eq!(bar.query(), "uva");
    assert_eq!(
        bar.handle_event(&press("Ctrl+Z")?, rect),
        EventResponse::Consumed
    );
    assert_ne!(bar.query(), "uva", "undo reverts typing");
    while bar.query() != "" {
        if bar.handle_event(&press("Ctrl+Z")?, rect) != EventResponse::Consumed {
            return Err("undo history ended early".into());
        }
    }
    bar.handle_event(&press("Ctrl+Y")?, rect);
    assert_ne!(bar.query(), "");
    while bar.query() != "uva" {
        if bar.handle_event(&press("Ctrl+Shift+Z")?, rect) != EventResponse::Consumed {
            return Err("redo history ended early".into());
        }
    }
    Ok(())
}

#[test]
fn letter_keys_are_consumed_while_editing() -> Result<(), String> {
    let (mut bar, rect) = open_bar("")?;
    for chord in ["a", "Z", "5", "Space"] {
        assert_eq!(
            bar.handle_event(&press(chord)?, rect),
            EventResponse::Consumed,
            "{chord} does not bubble to app shortcuts"
        );
    }
    // Shortcuts with Ctrl and unrelated keys still bubble.
    assert_eq!(
        bar.handle_event(&press("Ctrl+K")?, rect),
        EventResponse::Ignored
    );
    Ok(())
}

#[test]
fn search_bar_is_idle_and_caret_blink_marks_tick() -> Result<(), String> {
    let mut bar = Md3SearchBar::new("Buscar").with_value("abc");
    let rect = std_layout(&mut bar, 600.0)?;
    assert!(bar.dirty_flags().is_some(), "real dirty flags");
    // Every change of the bar marks it, so its paint is retained.
    assert!(bar.retains_paint());
    for _ in 0..600 {
        if !tick_child(&mut bar, FRAME) {
            break;
        }
    }
    assert!(bar.tick_idle(), "collapsed and settled is idle");
    let before = tick_counters();
    for _ in 0..10 {
        assert!(!tick_child(&mut bar, FRAME));
    }
    assert_eq!(tick_counters().0, before.0, "no tick runs while idle");

    // Under a host, focus in the open view arms the caret timer and marks.
    let _rt = TestRuntime::new();
    let _host = HeadlessHost::new();
    bar.set_wakeup_notifier(Arc::new(|| {}));
    bar.set_expanded(true);
    for _ in 0..600 {
        if !tick_child(&mut bar, FRAME) {
            break;
        }
    }
    assert!(bar.tick_idle(), "open, unfocused and settled is idle");
    let flags = bar.dirty_flags().ok_or("flags")?.clone();
    flags.settle_tick();
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    assert!(!bar.tick_idle(), "the caret timer is armed");
    assert!(
        flags.is_dirty(Dirty::TICK),
        "leaving idle marks Dirty::TICK"
    );
    bar.handle_event(&DomEvent::new(DomEventKind::Blur), rect);
    for _ in 0..600 {
        if !tick_child(&mut bar, FRAME) {
            break;
        }
    }
    assert!(bar.tick_idle(), "idle again after blur");
    Ok(())
}
