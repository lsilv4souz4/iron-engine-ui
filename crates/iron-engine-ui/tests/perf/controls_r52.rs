//! Costs of iron-controls hot paths, measured before and after
//! each change. Time is noisy, so it is asserted only when
//! `IRON_TIME_BUDGETS` is set (the battery's serial step); run it in release:
//! `cargo test --release -p iron-engine-ui --test perf controls_r52 -- --nocapture`.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Autocomplete, SuggestionSource};
use std::time::{Duration, Instant};

const W: u32 = 1280;
const H: u32 = 800;
const FRAMES: u32 = 120;

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let mut host = Self {
            app: WinitApp::new("controls", W, H).with_root(root),
            now: Instant::now(),
        };
        for _ in 0..10 {
            host.frame();
        }
        host
    }
    /// One frame as the window makes it; returns its time in microseconds.
    fn frame(&mut self) -> f64 {
        self.now += Duration::from_millis(16);
        let started = Instant::now();
        self.app.drain_pending_tasks();
        self.app.step_frame_with_now(self.now);
        assert!(self.app.build_main_scene(W, H));
        started.elapsed().as_secs_f64() * 1e6
    }
    fn settle(&mut self, frames: u32) {
        for _ in 0..frames {
            self.frame();
        }
    }
    fn widget<T: 'static>(&self, id: WidgetId) -> Option<&T> {
        let root = self.app.root_widget()?;
        iron_engine_ui::core::widget::find_widget(root, id)?
            .as_any()
            .downcast_ref::<T>()
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or_default()
}

/// An open autocomplete with 5,000 suggestions (`from_list`): a
/// frame at rest and a frame after the pointer moves between two rows.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn controls_r52_autocomplete_5k() {
    let names: Vec<String> = (0..5_000).map(|i| format!("Item {i:04}")).collect();
    let field = Md3Autocomplete::new("Search")
        .with_delay_ms(0)
        .with_source(SuggestionSource::from_list(names));
    let id = field.id();
    let mut col = FlexContainer::col();
    col.add_child(field);
    let mut host = Host::new(col);
    let rect = host.app.widget_rect(id).unwrap_or_default();
    host.app
        .pointer_moved(LogicalPoint::new(rect.x + 20.0, rect.y + rect.height / 2.0));
    host.app.pointer_button(true, 0);
    host.app.pointer_button(false, 0);
    host.settle(5);
    host.app.inject_text_commit("Item".to_owned());
    host.settle(30);
    let open = host
        .widget::<Md3Autocomplete>(id)
        .is_some_and(|a| a.is_open());
    let count = host
        .widget::<Md3Autocomplete>(id)
        .map_or(0, |a| a.suggestions().len());
    assert!(
        open && count == 5_000,
        "open with every suggestion: {open} {count}"
    );
    let mut rest = Vec::new();
    for _ in 0..FRAMES {
        rest.push(host.frame());
    }
    let row =
        |i: f32| LogicalPoint::new(rect.x + 40.0, rect.y + rect.height + 8.0 + 48.0 * i + 24.0);
    let mut hover = Vec::new();
    for i in 0..FRAMES {
        let started = Instant::now();
        host.app
            .pointer_moved(row(if i % 2 == 0 { 1.0 } else { 2.0 }));
        let event = started.elapsed().as_secs_f64() * 1e6;
        hover.push(event + host.frame());
    }
    let (rest, hover) = (median(rest), median(hover));
    println!("autocomplete 5k (us, median): rest {rest:>8.1}  hover {hover:>8.1}");
    if crate::support::time_budgets() {
        // About 3.8 us (rest) and 10.7 us (hover) (release, Windows); the
        // limit leaves room for a slower run.
        assert!(rest < 10.0, "frame at rest {rest:.1} us");
        assert!(hover < 27.0, "hover {hover:.1} us");
    }
}

/// Text-cache lookups of one paint (`render` + `render_text`) of a
/// focused field with a prefix, a suffix and a value.
#[test]
#[ignore = "informational count, not an assertion"]
fn controls_r52_text_field_paint_lookups() {
    use iron_engine_ui::core::theme::ThemeManager;
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::text::layout::TextLayout;
    use iron_engine_ui::widgets::Md3TextField;
    let mut field = Md3TextField::new("Price")
        .with_prefix("R$")
        .with_suffix("BRL")
        .with_value("1234,56");
    let rect = LayoutRect::new(0.0, 0.0, 280.0, 72.0);
    let _ = field.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    field.render(rect, rect, &theme, &mut prims);
    field.render_text(rect, rect, &theme, &mut text);
    let lookups = || {
        let s = TextLayout::cache_stats();
        s.hits + s.misses + s.wrap_hits + s.wrap_misses
    };
    let before = lookups();
    for _ in 0..100 {
        prims.clear();
        text.clear();
        field.render(rect, rect, &theme, &mut prims);
        field.render_text(rect, rect, &theme, &mut text);
    }
    println!(
        "text field focused with prefix: {:.1} text-cache lookups per paint",
        (lookups() - before) as f64 / 100.0
    );
}

/// A 30-item context menu: text-cache lookups (wraps and shapes)
/// and time per `PointerMove` that changes the lit item, and per paint.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn controls_r52_context_menu_30() {
    use iron_engine_ui::core::theme::ThemeManager;
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::text::layout::TextLayout;
    use iron_engine_ui::widgets::{Md3ContextMenu, Md3MenuItem};
    let items = (0..30)
        .map(|i| {
            Md3MenuItem::new(format!("i{i}"), format!("Action number {i} of the menu"))
                .with_shortcut(format!("Ctrl+{i}"))
        })
        .collect();
    let mut menu = Md3ContextMenu::new(items);
    menu.show(10.0, 10.0);
    let viewport = LayoutRect::new(0.0, 0.0, 1280.0, 2000.0);
    menu.place_in(LayoutRect::new(10.0, 10.0, 0.0, 0.0), viewport);
    let lookups = || {
        let s = TextLayout::cache_stats();
        (s.hits + s.misses, s.wrap_hits + s.wrap_misses)
    };
    let centre = |menu: &Md3ContextMenu, i: usize| {
        let r = menu.item_rect(i);
        (r.x + r.width * 0.5, r.y + r.height * 0.5)
    };
    let (shapes0, wraps0) = lookups();
    let mut times = Vec::new();
    for n in 0..300 {
        let (x, y) = centre(&menu, n % 30);
        let event = DomEvent::with_coords(DomEventKind::PointerMove { x, y }, x, y);
        let bounds = menu.bounds();
        let started = Instant::now();
        let _ = menu.handle_event(&event, bounds);
        times.push(started.elapsed().as_secs_f64() * 1e6);
    }
    let (shapes1, wraps1) = lookups();
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    let mut paints = Vec::new();
    for _ in 0..100 {
        prims.clear();
        text.clear();
        let started = Instant::now();
        menu.render(menu.bounds(), viewport, &theme, &mut prims);
        menu.render_text(menu.bounds(), viewport, &theme, &mut text);
        paints.push(started.elapsed().as_secs_f64() * 1e6);
    }
    let (shapes2, wraps2) = lookups();
    let (pointer_move, paint) = (median(times), median(paints));
    println!(
        "menu 30 items: PointerMove {pointer_move:>7.2} us, {:.1} wraps + {:.1} shapes; paint {paint:>7.2} us, {:.1} wraps + {:.1} shapes",
        (wraps1 - wraps0) as f64 / 300.0,
        (shapes1 - shapes0) as f64 / 300.0,
        (wraps2 - wraps1) as f64 / 100.0,
        (shapes2 - shapes1) as f64 / 100.0,
    );
    if crate::support::time_budgets() {
        // About 3.1 us (PointerMove) and 18.7 us (paint) (release,
        // Windows); the limit leaves room for a slower run.
        assert!(pointer_move < 8.0, "PointerMove {pointer_move:.2} us");
        assert!(paint < 47.0, "paint {paint:.2} us");
    }
}

/// `TextSplitter` on a long text by letters (the split time of one
/// line of 2,000 letters), and one `Typewriter`-style reveal step on a view
/// of 300 pieces: dirty marks and frame time per step.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn controls_r52_text_splitter() {
    let long: String = (0..400).map(|i| format!("pal{} ", i % 10)).collect();
    let mut splits = Vec::new();
    for _ in 0..5 {
        let splitter = TextSplitter::new(long.clone(), SplitBy::Letters);
        let started = Instant::now();
        let n = splitter.len();
        splits.push(started.elapsed().as_secs_f64() * 1e6);
        assert!(n > 1_000, "{n}");
    }
    let text: String = (0..60).map(|i| format!("w{} ", i % 10)).collect();
    let splitter = TextSplitter::new(text, SplitBy::Letters);
    let mut host = Host::new(splitter.view());
    host.settle(10);
    let pieces = splitter.len();
    splitter.set_revealed(0);
    host.settle(5);
    let (mut marks, mut frames) = (Vec::new(), Vec::new());
    for k in 1..=pieces.min(150) {
        let before = iron_engine_ui::core::dirty::marks();
        splitter.set_revealed(k);
        let frame = host.frame();
        marks.push((iron_engine_ui::core::dirty::marks() - before) as f64);
        frames.push(frame);
    }
    let (split, frame) = (median(splits), median(frames));
    println!(
        "text splitter: split of 2,000 letters {split:>9.1} us; typewriter step ({pieces} pieces) {:>7.1} marks, frame {frame:>7.1} us",
        median(marks),
    );
    if crate::support::time_budgets() {
        // About 4.0 ms (split of 2,000 letters; 17% spread between runs) and
        // 32.5 us (a typewriter frame) (release, Windows); the limit leaves
        // room for a slower run.
        assert!(split < 10_000.0, "split of 2,000 letters {split:.1} us");
        assert!(frame < 82.0, "typewriter frame {frame:.1} us");
    }
}
