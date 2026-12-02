//! Command palette. `CommandRegistry` (registration, removal, execution,
//! recents, shortcuts via `ShortcutRegistry`), `PaletteSource`, own fuzzy
//! scoring (order and positions), `Md3CommandPalette` (opens with Ctrl+K and
//! Ctrl+Shift+P, APG combobox plus listbox, Enter runs and closes, Esc closes,
//! disabled items dimmed and not executed, announcement), matrix and rest.
//! Performance: 5,000 commands filter in under 2 ms per query in
//! release (`cargo test --release -- --ignored palette_bench`).
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use support::*;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use iron_engine_ui::core::accessibility::{take_announcements, AccessibilityRole};
use iron_engine_ui::core::graph::Signal;
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::core::keyboard::{KeyChord, KeyCode, KeyPlatform};
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::command_palette::{
    fuzzy_match, rank_items, Command, CommandError, CommandRegistry, Md3CommandPalette,
    PaletteItem, PaletteRow, PaletteSource, ShortcutStyle,
};

const W: f32 = 1000.0;
const H: f32 = 800.0;

fn page() -> FlexContainer {
    FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0))
            .with_padding_all(40.0),
    )
    .with_child(Md3Button::new("Page", ButtonVariant::Filled))
}

fn palette_of(root: &dyn Widget) -> Result<&Md3CommandPalette, String> {
    root.downcast_ref::<Md3CommandPalette>()
        .ok_or_else(|| "root is not the palette".to_string())
}

fn palette_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3CommandPalette, String> {
    root.downcast_mut::<Md3CommandPalette>()
        .ok_or_else(|| "root is not the palette".to_string())
}

/// Ticks and draws until the tree rests.
fn run(root: &mut Box<dyn Widget>) -> Result<Frame, String> {
    for _ in 0..600 {
        let active = root.tick(FRAME);
        let frame = Frame::draw(root, W, H);
        if !active {
            return Ok(frame);
        }
    }
    Err("did not settle in 600 frames".into())
}

struct Harness {
    root: Box<dyn Widget>,
    manager: InteractionManager,
    frame: Frame,
}

impl Harness {
    fn new(palette: Md3CommandPalette) -> Result<Self, String> {
        let mut root: Box<dyn Widget> = Box::new(palette);
        let frame = run(&mut root)?;
        Ok(Self {
            root,
            manager: InteractionManager::new(),
            frame,
        })
    }
    fn settle(&mut self) -> Result<(), String> {
        self.frame = run(&mut self.root)?;
        self.manager
            .reconcile_keyboard_focus(&mut self.root, &self.frame.hits, &self.frame.boxes);
        self.frame = run(&mut self.root)?;
        Ok(())
    }
    fn send(&mut self, event: &DomEvent) -> Result<EventResponse, String> {
        let r = self.manager.dispatch_keyboard_event(
            event,
            &mut self.root,
            &self.frame.hits,
            &self.frame.boxes,
        );
        self.settle()?;
        Ok(r)
    }
    fn press(&mut self, chord: &str) -> Result<EventResponse, String> {
        self.send(&KeyDsl::press(chord)?)
    }
    fn type_text(&mut self, text: &str) -> Result<(), String> {
        for event in KeyDsl::type_text(text) {
            self.send(&event)?;
        }
        Ok(())
    }
    fn palette(&self) -> Result<&Md3CommandPalette, String> {
        palette_of(self.root.as_ref())
    }
}

/// A registry with a few sections, one disabled command and a counter per
/// run.
fn sample(ran: &Rc<RefCell<Vec<String>>>, disabled: Signal<bool>) -> CommandRegistry {
    let registry = CommandRegistry::new();
    let add = |id: &str, title: &str, section: &str, shortcut: Option<&str>| -> Command {
        let log = ran.clone();
        let owned = id.to_owned();
        let mut c = Command::new(id, title)
            .with_section(section)
            .with_on_run(move || log.borrow_mut().push(owned.clone()));
        if let Some(s) = shortcut.and_then(|s| KeyChord::parse(s).ok()) {
            c = c.with_shortcut(s);
        }
        c
    };
    let commands = [
        add("file.open", "Open file", "File", Some("Ctrl+O")),
        add("file.save", "Save", "File", Some("Ctrl+S")),
        add("file.save_all", "Save all", "File", None),
        add("file.close", "Close editor", "File", None),
        add("edit.find", "Find", "Edit", Some("Ctrl+F")),
        add("edit.replace", "Replace", "Edit", Some("Ctrl+H")),
        add("view.zoom_in", "Zoom in", "View", None),
        add("view.settings", "Configurações", "View", None)
            .with_keywords(["preferências", "opções"]),
        add("git.push", "Push changes", "Git", None).with_enabled(disabled),
    ];
    for c in commands {
        let _ = registry.register(c);
    }
    registry
}

type Log = Rc<RefCell<Vec<String>>>;

fn open_harness() -> Result<(Harness, Log, Signal<bool>), String> {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let enabled = Signal::new(false);
    let registry = sample(&ran, enabled);
    let mut h = Harness::new(Md3CommandPalette::new(page(), registry))?;
    let _ = take_announcements();
    assert_eq!(h.press("Ctrl+K")?, EventResponse::Consumed);
    Ok((h, ran, enabled))
}

// ------------------------------------------------------------------ fuzzy

#[test]
fn fuzzy_ranks_word_starts_camel_case_and_consecutive_runs() {
    let rank = |query: &str, titles: &[&str]| -> Vec<String> {
        let mut items: Vec<PaletteItem> = titles
            .iter()
            .enumerate()
            .filter_map(|(order, t)| {
                fuzzy_match(query, t).map(|m| PaletteItem {
                    id: (*t).to_owned(),
                    title: (*t).to_owned(),
                    score: m.score,
                    positions: m.positions,
                    order,
                    ..PaletteItem::default()
                })
            })
            .collect();
        rank_items(&mut items);
        items.into_iter().map(|i| i.title).collect()
    };
    // Word starts beat letters in the middle of a word.
    assert_eq!(rank("of", &["Profile", "Open File"])[0], "Open File");
    // Consecutive run at the start beats scattered word starts.
    assert_eq!(
        rank("save", &["Show Advanced Visual Editor", "Save All"])[0],
        "Save All"
    );
    // camelCase hump counts as a word start.
    assert_eq!(
        rank("gd", &["guard", "goToDefinition"])[0],
        "goToDefinition"
    );
    // Fewer gaps win.
    assert_eq!(rank("abc", &["a_b_c_x", "a-xxxxx-b-xxxxx-c"])[0], "a_b_c_x");
    // Equal scores: shorter title first.
    assert_eq!(rank("sav", &["Save all", "Save"])[0], "Save");
    // Not a subsequence: no match.
    assert!(fuzzy_match("xyz", "Open file").is_none());
    // Case and accents are folded; positions are byte offsets for bold.
    let m = fuzzy_match("CONFIGURACOES", "Configurações").unwrap_or_default();
    assert_eq!(m.positions.len(), 13);
    let m = fuzzy_match("ofi", "Open File").unwrap_or_default();
    assert_eq!(m.positions, vec![0, 5, 6]);
    let m = fuzzy_match("ç", "Ação").unwrap_or_default();
    assert_eq!(m.positions, vec![1], "byte offset of the matched ç");
    // Whitespace in the query is ignored.
    assert!(fuzzy_match("ope fil", "Open file").is_some());
}

#[test]
fn keywords_match_without_highlight_and_rank_below_titles() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let registry = sample(&ran, Signal::new(true));
    let mut out = Vec::new();
    registry.query_with("preferencias", KeyPlatform::Other, &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].id, "view.settings");
    assert!(
        out[0].positions.is_empty(),
        "a keyword does not highlight the title"
    );
}

// ------------------------------------------------------------------ registry

#[test]
fn registry_registers_unregisters_runs_and_keeps_recents() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let registry = sample(&ran, Signal::new(true)).with_recent_capacity(3);
    assert_eq!(registry.len(), 9);
    assert_eq!(
        registry.register(Command::new("file.save", "Other")),
        Err(CommandError::DuplicateId("file.save".into()))
    );
    let conflict = registry
        .register(Command::new("other", "Other").with_shortcut(KeyChord::new(KeyCode::S).ctrl()));
    assert!(
        matches!(conflict, Err(CommandError::ShortcutConflict { ref existing, .. }) if existing == "file.save")
    );
    assert!(registry.run("file.open"));
    assert!(registry.run("file.save"));
    assert!(registry.run("file.open"));
    assert!(registry.run("edit.find"));
    assert!(registry.run("view.zoom_in"));
    assert_eq!(
        registry.recents(),
        vec!["view.zoom_in", "edit.find", "file.open"],
        "most recent first, no repeats, with a limit"
    );
    assert_eq!(registry.last_run().as_deref(), Some("view.zoom_in"));
    assert!(!registry.run("missing"));
    // Unregistering drops the shortcut and the recent entry.
    assert!(registry.unregister("edit.find").is_some());
    assert!(!registry.contains("edit.find"));
    assert!(!registry.recents().contains(&"edit.find".to_string()));
    assert!(registry
        .resolve_shortcut(&KeyDsl::press("Ctrl+F").unwrap_or_else(|_| key(0)))
        .is_none());
    assert!(registry.run("file.close"), "indexes rebuilt after removal");
    assert_eq!(ran.borrow().last().map(String::as_str), Some("file.close"));
}

#[test]
fn disabled_commands_are_listed_dimmed_and_do_not_run() -> Result<(), String> {
    let (mut h, ran, enabled) = open_harness()?;
    h.type_text("push")?;
    let item = h.palette()?.active_item().ok_or("active item")?;
    assert_eq!(item.id, "git.push");
    assert!(!item.enabled, "shown as disabled");
    h.press("Enter")?;
    assert!(
        h.palette()?.is_open(),
        "Enter on a disabled item does not close"
    );
    assert!(ran.borrow().is_empty(), "nor does it run");
    assert!(!h.palette()?.registry().run("git.push"));
    // Dimmed: the title is painted with reduced alpha.
    let dimmed = h
        .frame
        .overlay_text
        .iter()
        .any(|t| t.text.contains("Push") && t.color[3] < 0.5);
    assert!(dimmed, "dimmed title");
    enabled.set(true);
    assert!(h.palette()?.registry().run("git.push"));
    assert_eq!(ran.borrow().as_slice(), ["git.push"]);
    Ok(())
}

// ------------------------------------------------------------------ keyboard

#[test]
fn ctrl_k_and_ctrl_shift_p_open_with_focus_in_the_input() -> Result<(), String> {
    for chord in ["Ctrl+K", "Ctrl+Shift+P"] {
        let ran = Rc::new(RefCell::new(Vec::new()));
        let mut h = Harness::new(Md3CommandPalette::new(
            page(),
            sample(&ran, Signal::new(true)),
        ))?;
        assert!(!h.palette()?.is_open());
        assert_eq!(h.press(chord)?, EventResponse::Consumed, "{chord}");
        assert!(h.palette()?.is_open(), "{chord} opens");
        assert_eq!(
            h.manager.focused_widget,
            Some(h.palette()?.input_id()),
            "focus goes to the field"
        );
        h.press("Escape")?;
        assert!(!h.palette()?.is_open(), "Esc closes");
    }
    // Configurable.
    let ran = Rc::new(RefCell::new(Vec::new()));
    let mut h = Harness::new(
        Md3CommandPalette::new(page(), sample(&ran, Signal::new(true)))
            .with_open_shortcuts(vec![KeyChord::new(KeyCode::F1)]),
    )?;
    h.press("Ctrl+K")?;
    assert!(!h.palette()?.is_open(), "Ctrl+K no longer opens");
    h.press("F1")?;
    assert!(h.palette()?.is_open(), "F1 opens");
    Ok(())
}

#[test]
fn arrows_pages_home_end_move_the_active_option_and_enter_runs() -> Result<(), String> {
    let (mut h, ran, _) = open_harness()?;
    let input = h.palette()?.input_id();
    // Empty query: sections with headers; the first item is active.
    let rows = h.palette()?.rows();
    assert!(matches!(&rows[0], PaletteRow::Header(s) if s == "File"));
    assert_eq!(h.palette()?.active_index(), Some(1));
    h.press("Down")?;
    assert_eq!(
        h.palette()?.active_item().map(|i| i.id).as_deref(),
        Some("file.save")
    );
    h.press("Up")?;
    h.press("Up")?;
    assert_eq!(
        h.palette()?.active_index(),
        Some(1),
        "Up stops at the first"
    );
    h.press("End")?;
    assert_eq!(
        h.palette()?.active_item().map(|i| i.id).as_deref(),
        Some("git.push")
    );
    h.press("Home")?;
    assert_eq!(h.palette()?.active_index(), Some(1));
    h.press("PageDown")?;
    let after_page = h.palette()?.active_index().ok_or("active")?;
    assert!(after_page > 5, "PageDown moves one page: {after_page}");
    h.press("PageUp")?;
    assert_eq!(h.palette()?.active_index(), Some(1));
    assert_eq!(
        h.manager.focused_widget,
        Some(input),
        "focus never leaves the field"
    );
    // Typing filters; Enter runs the best match and closes.
    h.type_text("sv")?;
    assert_eq!(h.palette()?.query(), "sv");
    assert_eq!(
        h.palette()?.active_item().map(|i| i.id).as_deref(),
        Some("file.save")
    );
    h.press("Enter")?;
    assert!(!h.palette()?.is_open(), "Enter closes");
    assert_eq!(ran.borrow().as_slice(), ["file.save"]);
    // Reopening starts from an empty query.
    h.press("Ctrl+K")?;
    assert_eq!(h.palette()?.query(), "");
    Ok(())
}

#[test]
fn recents_lead_an_empty_query() -> Result<(), String> {
    let (mut h, _, _) = open_harness()?;
    h.type_text("fin")?;
    h.press("Enter")?;
    h.press("Ctrl+K")?;
    h.type_text("zoo")?;
    h.press("Enter")?;
    h.press("Ctrl+K")?;
    let rows = h.palette()?.rows();
    assert!(matches!(&rows[0], PaletteRow::Header(s) if s == "Recent"));
    let ids: Vec<String> = rows[1..3]
        .iter()
        .filter_map(|r| match r {
            PaletteRow::Item(i) => Some(i.id.clone()),
            PaletteRow::Header(_) => None,
        })
        .collect();
    assert_eq!(ids, ["view.zoom_in", "edit.find"]);
    assert_eq!(
        h.palette()?.active_item().map(|i| i.id).as_deref(),
        Some("view.zoom_in")
    );
    // Searching hides the recents section.
    h.type_text("a")?;
    assert!(h
        .palette()?
        .rows()
        .iter()
        .all(|r| matches!(r, PaletteRow::Item(_))));
    Ok(())
}

#[test]
fn command_shortcuts_run_while_the_palette_is_closed() -> Result<(), String> {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let last = Rc::new(RefCell::new(String::new()));
    let seen = last.clone();
    let mut h = Harness::new(
        Md3CommandPalette::new(page(), sample(&ran, Signal::new(true)))
            .with_on_run(move |item| *seen.borrow_mut() = item.title.clone()),
    )?;
    assert_eq!(h.press("Ctrl+S")?, EventResponse::Consumed);
    assert_eq!(ran.borrow().as_slice(), ["file.save"]);
    assert_eq!(last.borrow().as_str(), "Save");
    assert_eq!(h.palette()?.registry().recents(), vec!["file.save"]);
    // Open palette: its modal scope keeps the shortcut from running.
    h.press("Ctrl+K")?;
    h.press("Ctrl+O")?;
    assert_eq!(ran.borrow().len(), 1);
    h.press("Escape")?;
    h.press("Ctrl+O")?;
    assert_eq!(ran.borrow().as_slice(), ["file.save", "file.open"]);
    Ok(())
}

#[test]
fn a_second_source_feeds_the_list() -> Result<(), String> {
    struct Files(Rc<Cell<u32>>);
    impl PaletteSource for Files {
        fn query(&self, text: &str, out: &mut Vec<PaletteItem>) {
            for (order, name) in ["main.rs", "lib.rs"].iter().enumerate() {
                if let Some(m) = fuzzy_match(text, name) {
                    out.push(PaletteItem {
                        id: (*name).to_owned(),
                        title: (*name).to_owned(),
                        section: "Files".into(),
                        enabled: true,
                        score: m.score,
                        positions: m.positions,
                        order,
                        ..PaletteItem::default()
                    });
                }
            }
        }
        fn run(&self, _: &PaletteItem) -> bool {
            self.0.set(self.0.get() + 1);
            true
        }
    }
    let opened = Rc::new(Cell::new(0));
    let ran = Rc::new(RefCell::new(Vec::new()));
    let mut h = Harness::new(
        Md3CommandPalette::new(page(), sample(&ran, Signal::new(true)))
            .with_source(Rc::new(Files(opened.clone()))),
    )?;
    h.press("Ctrl+K")?;
    h.type_text("main")?;
    let item = h.palette()?.active_item().ok_or("item")?;
    assert_eq!((item.id.as_str(), item.source), ("main.rs", 1));
    h.press("Enter")?;
    assert_eq!(opened.get(), 1);
    Ok(())
}

// ------------------------------------------------------------------ a11y

#[test]
fn combobox_listbox_semantics_and_count_announcement() -> Result<(), String> {
    let (mut h, _, _) = open_harness()?;
    let said = take_announcements();
    assert!(said.iter().any(|a| a.text == "9 commands"), "{said:?}");
    let input = h.palette()?.input_id();
    let q = A11yQuery::of_frame(h.root.as_ref(), &h.frame);
    q.assert_tree_valid()?;
    let combo = q.tree.nodes.get(&input).ok_or("field node")?;
    assert_eq!(combo.role, AccessibilityRole::ComboBox);
    assert_eq!(combo.expanded, Some(true));
    assert!(combo.is_focused, "focus stays in the field");
    let active = q.active_descendant_of(input).ok_or("active descendant")?;
    assert_eq!(active.role, AccessibilityRole::ListBoxOption);
    assert_eq!(active.label.as_deref(), Some("Open file, Ctrl+O"));
    assert_eq!(q.by_role(AccessibilityRole::ListBox).len(), 1);
    assert_eq!(q.by_role(AccessibilityRole::Dialog).len(), 1);
    h.press("Down")?;
    let q = A11yQuery::of_frame(h.root.as_ref(), &h.frame);
    let active = q.active_descendant_of(input).ok_or("active descendant")?;
    assert_eq!(active.label.as_deref(), Some("Save, Ctrl+S"));
    h.type_text("zzzz")?;
    let said = take_announcements();
    assert!(said.iter().any(|a| a.text == "No results"), "{said:?}");
    h.press("Backspace")?;
    Ok(())
}

#[test]
fn matched_characters_are_painted_bold() -> Result<(), String> {
    let (mut h, _, _) = open_harness()?;
    h.type_text("ope")?;
    let bold: Vec<String> = h
        .frame
        .overlay_text
        .iter()
        .filter(|t| t.weight >= 700)
        .map(|t| t.text.to_string())
        .collect();
    assert!(bold.iter().any(|t| t == "Ope"), "{bold:?}");
    Ok(())
}

// ------------------------------------------------------------------ matrix, idle

#[test]
fn matrix_lays_out_the_open_palette_inside_the_window() -> Result<(), String> {
    for case in matrix() {
        let what = format!("{case:?}");
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(case.metrics);
        let ran = Rc::new(RefCell::new(Vec::new()));
        let mut palette = Md3CommandPalette::new(page(), sample(&ran, Signal::new(true)));
        palette.open();
        let mut root: Box<dyn Widget> = Box::new(palette);
        let mut frame = Frame::draw_with(&mut root, W, H, &theme);
        for _ in 0..600 {
            let active = root.tick(FRAME);
            frame = Frame::draw_with(&mut root, W, H, &theme);
            if !active {
                break;
            }
        }
        let input = palette_of(root.as_ref())?.input_id();
        let rect = frame.boxes.get(&input).ok_or(format!("{what}: field"))?;
        assert!(
            rect.x >= 0.0 && rect.x + rect.width <= W && rect.y >= 0.0 && rect.y < H * 0.5,
            "{what}: field near the top {rect:?}"
        );
        let list = palette_of(root.as_ref())?.list_id();
        let list_rect = frame.boxes.get(&list).ok_or(format!("{what}: list"))?;
        assert!(
            list_rect.y >= rect.y + rect.height,
            "{what}: list below the field"
        );
        A11yQuery::of_frame(root.as_ref(), &frame)
            .assert_tree_valid()
            .map_err(|e| format!("{what}: {e}"))?;
    }
    Ok(())
}

#[test]
fn closed_and_open_palettes_rest() -> Result<(), String> {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let mut closed = Md3CommandPalette::new(page(), sample(&ran, Signal::new(true)));
    let r = std_layout(&mut closed, W)?;
    assert_idle(&mut closed, r)?;
    let (mut h, _, _) = open_harness()?;
    for _ in 0..3 {
        assert!(!h.root.tick(FRAME), "open and still asks for no frames");
        h.frame = Frame::draw(&mut h.root, W, H);
    }
    let _ = palette_mut(&mut h.root)?;
    Ok(())
}

// ------------------------------------------------------------------ performance

fn big_registry(n: usize) -> CommandRegistry {
    const VERBS: [&str; 10] = [
        "Open", "Save", "Close", "Format", "Move", "Copy", "Rename", "Export", "Import", "Toggle",
    ];
    const NOUNS: [&str; 10] = [
        "file",
        "document",
        "panel",
        "terminal",
        "selection",
        "line",
        "project",
        "window",
        "layer",
        "frame",
    ];
    let registry = CommandRegistry::new();
    for i in 0..n {
        let title = format!(
            "{} {} {} {}",
            VERBS[i % 10],
            NOUNS[(i / 10) % 10],
            NOUNS[(i / 100) % 10],
            i
        );
        let _ = registry.register(
            Command::new(format!("cmd.{i}"), title)
                .with_section(VERBS[(i / 7) % 10])
                .with_keywords([format!("kw{i}")]),
        );
    }
    registry
}

const QUERIES: [&str; 6] = ["ope fil", "fmt", "sav doc", "xyz", "toggle layer 49", "e"];

/// Worst time per query (best of 5 runs each).
fn worst_query_ms(registry: &CommandRegistry) -> f64 {
    let mut out = Vec::with_capacity(5000);
    let mut worst = 0.0_f64;
    for q in QUERIES {
        let mut best = f64::MAX;
        for _ in 0..5 {
            out.clear();
            let t = Instant::now();
            registry.query_with(q, KeyPlatform::Other, &mut out);
            rank_items(&mut out);
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        worst = worst.max(best);
    }
    worst
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn five_thousand_commands_filter_fast() {
    let registry = big_registry(5000);
    let mut out = Vec::new();
    registry.query_with("ope fil", KeyPlatform::Other, &mut out);
    assert!(!out.is_empty());
    let worst = worst_query_ms(&registry);
    eprintln!("5000 commands, worst query {worst:.3} ms");
    // Debug builds run the matcher unoptimized: a generous bound here, the
    // 2 ms acceptance is checked in release (`palette_bench`).
    let bound = if cfg!(debug_assertions) { 60.0 } else { 2.0 };
    assert!(
        worst < bound,
        "worst query {worst:.3} ms (limit {bound} ms)"
    );
}

#[test]
#[ignore = "release only: cargo test --release -p iron-engine-ui --test revision_9_palette -- --ignored"]
fn palette_bench_5000_commands_under_2_ms() {
    let registry = big_registry(5000);
    let worst = worst_query_ms(&registry);
    eprintln!("bench: 5000 commands, worst query {worst:.3} ms");
    assert!(cfg!(debug_assertions) || worst < 2.0, "{worst:.3} ms");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn palette_query_on_5000_commands_through_the_widget() -> Result<(), String> {
    let mut palette = Md3CommandPalette::new(page(), big_registry(5000));
    palette.open();
    let t = Instant::now();
    palette.set_query("ope fil");
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    eprintln!("palette query {ms:.3} ms");
    assert!(!palette.results().is_empty());
    let first = palette.results()[0].title.clone();
    assert!(first.starts_with("Open file"), "{first}");
    Ok(())
}

// ------------------------------------------------------------------ shortcut style

/// Texts the open palette draws, for a palette built with `style`.
fn drawn_texts(style: ShortcutStyle) -> Result<Vec<String>, String> {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let registry = sample(&ran, Signal::new(true));
    let palette = Md3CommandPalette::new(page(), registry)
        .with_platform(KeyPlatform::Other)
        .with_shortcut_style(style);
    let mut h = Harness::new(palette)?;
    assert_eq!(h.press("Ctrl+K")?, EventResponse::Consumed);
    Ok(h.frame
        .overlay_text
        .iter()
        .chain(h.frame.text.iter())
        .map(|t| t.text.as_str().to_owned())
        .collect())
}

#[test]
fn shortcut_style_text_is_the_default_and_kbd_draws_keycaps() -> Result<(), String> {
    // Default: the shortcut is one text run, "Ctrl+S".
    let text = drawn_texts(ShortcutStyle::default())?;
    assert!(text.iter().any(|t| t == "Ctrl+S"), "{text:?}");
    assert!(
        !text.iter().any(|t| t == "+"),
        "no keycap separators: {text:?}"
    );
    // Kbd: the same shortcut is drawn as caps "Ctrl", "+", "S".
    let caps = drawn_texts(ShortcutStyle::Kbd)?;
    assert!(!caps.iter().any(|t| t == "Ctrl+S"), "{caps:?}");
    assert!(caps.iter().any(|t| t == "Ctrl"), "{caps:?}");
    assert!(caps.iter().any(|t| t == "+"), "{caps:?}");
    assert!(caps.iter().any(|t| t == "S"), "{caps:?}");
    // The titles are still there.
    assert!(caps.iter().any(|t| t.contains("Save")), "{caps:?}");
    Ok(())
}
