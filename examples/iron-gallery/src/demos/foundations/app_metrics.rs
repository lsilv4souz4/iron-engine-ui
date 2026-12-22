//! "Memory and caches" page: what the system counts for the process and the
//! inventory of caches, read when asked. The same numbers leave the app
//! through the MCP tools `read_metrics`, `diagnose` and `compare_metrics`.
use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::tr;
use crate::page::Page;
use crate::template::section;
use iron_engine_ui::core::conductor::current_main_handle;
use iron_engine_ui::guardian::{self, CacheReport, Pressure};
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new(
    "app_metrics",
    build,
    GallerySection::Components,
    "Rendering",
    "Memory and caches",
    "What the app uses of the computer, what each cache holds, and how to give memory back.",
    "let sample = platform::shared().process.sample();\nprintln!(\"{:?} {:?}\", sample.private_resident_bytes, sample.cpu_total());\nfor cache in guardian::caches() {\n    println!(\"{} {} bytes\", cache.name, cache.usage.bytes);\n}\nlet freed = guardian::memory_pressure(Pressure::Moderate);\n// Through MCP: read_metrics, diagnose, compare_metrics",
);

fn size(bytes: u64) -> String {
    if bytes < 1_000_000 {
        return format!("{:.1} KB", bytes as f64 / 1_000.0);
    }
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// Only what this system tells.
/// What the system counts for the process. Asking takes long (the graphics
/// card's memory alone took 170 ms on the UI thread), so the page asks on
/// another thread.
fn read_process() -> Vec<(&'static str, String)> {
    let process = &iron_engine_ui::platform::shared().process;
    let sample = process.sample();
    let gpu = process.gpu_usage().unwrap_or_default();
    let rows = [
        (
            tr("Memory of this app only"),
            sample.private_resident_bytes.map(size),
        ),
        (
            tr("Memory with shared pages"),
            sample.resident_bytes.map(size),
        ),
        (
            tr("Most memory so far"),
            sample.peak_resident_bytes.map(size),
        ),
        (tr("Graphics card memory"), gpu.dedicated_bytes.map(size)),
        (
            tr("CPU time since it opened"),
            sample
                .cpu_total()
                .map(|time| format!("{:.2} s", time.as_secs_f64())),
        ),
        (tr("Threads"), sample.threads.map(|n| n.to_string())),
    ];
    rows.into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect()
}

/// The process numbers, read off the UI thread; the page opens at once and
/// the list fills in when the answer comes.
fn process_list() -> Box<dyn Widget> {
    Box::new(
        Md3Deferred::background(read_process, process_rows)
            .with_trigger(DeferTrigger::Immediate)
            .with_placeholder_height(PROCESS_LIST_HEIGHT),
    )
}

/// Six rows of the list: the space the block keeps while it reads.
const PROCESS_LIST_HEIGHT: f32 = 336.0;

fn process_rows(rows: Vec<(&'static str, String)>) -> Box<dyn Widget> {
    let mut list = Md3DescriptionList::new().with_dividers(true);
    for (name, value) in rows {
        list = list.with_entry(name, value);
    }
    if list.is_empty() {
        return Box::new(Md3Text::new(tr(
            "This system does not tell an app what it uses.",
        )));
    }
    Box::new(list)
}

fn cache_text(cache: &CacheReport) -> String {
    let usage = &cache.usage;
    let mut text = size(usage.bytes);
    if let Some(limit) = usage.budget_bytes {
        text.push_str(&format!(" / {}", size(limit)));
    }
    text.push_str(&format!(" · {} {}", usage.entries, tr("items")));
    if let Some(ratio) = usage.hit_ratio() {
        text.push_str(&format!(" · {:.0}% {}", ratio * 100.0, tr("reused")));
    }
    text
}

fn cache_list() -> Box<dyn Widget> {
    let caches = guardian::caches();
    if caches.is_empty() {
        return Box::new(Md3Text::new(tr("No cache in use yet.")));
    }
    Box::new(caches.iter().fold(
        Md3DescriptionList::new().with_dividers(true),
        |list, cache| list.with_entry(cache.name, cache_text(cache)),
    ))
}

fn build() -> Box<dyn Widget> {
    // Without a host (unit tests) there is nothing to measure yet.
    let reading = Signal::new(u32::from(current_main_handle().is_some()));
    let read = move |list: fn() -> Box<dyn Widget>| {
        DynamicView::new(
            move || reading.get(),
            move |times: &u32| {
                vec![if *times == 0 {
                    Box::new(Md3Text::new(tr("Nothing read yet."))) as Box<dyn Widget>
                } else {
                    list()
                }]
            },
        )
    };
    let freed = Signal::new(String::new());
    let buttons = wrap_row(8.0)
        .with_child(
            Md3Button::new(tr("Read again"), ButtonVariant::Filled)
                .with_on_click(move || reading.update(|n| *n += 1)),
        )
        .with_child(
            Md3Button::new(tr("Free what is not in use"), ButtonVariant::Outlined).with_on_click(
                move || {
                    let bytes = guardian::memory_pressure(Pressure::Moderate) as u64;
                    freed.set(format!("{} {}", tr("Given back:"), size(bytes)));
                    reading.update(|n| *n += 1);
                },
            ),
        );
    let mut col = page();
    col.add_child(Md3Text::new(tr(
        "Read when the page opens and when you ask: nothing here runs by itself. AI agents read the same numbers through MCP, with read_metrics, diagnose and compare_metrics.",
    )));
    col.add_child(buttons);
    col.add_child(Md3Text::new(freed));
    col.add_child(section(tr("The app"), "", read(process_list)));
    col.add_child(section(
        tr("Caches"),
        tr("Held now, the limit, and how often the cache saved the work."),
        read(cache_list),
    ));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn the_inventory_lists_every_cache() {
        let mut page = build();
        Frame::default().draw(&mut page);
        // Drawing the page filled the text caches.
        let mut list = cache_list();
        let mut frame = Frame::default();
        frame.draw(&mut list);
        let caches = guardian::caches();
        assert!(!caches.is_empty());
        for cache in caches {
            let listed = frame.text.iter().any(|t| t.text == cache.name);
            assert!(listed, "{}", cache.name);
        }
    }

    #[test]
    fn a_cache_line_shows_limit_and_reuse_only_when_known() {
        let mut cache = CacheReport {
            name: "a",
            usage: guardian::CacheUsage {
                bytes: 1_500_000,
                entries: 3,
                ..Default::default()
            },
            reclaimed_bytes: 0,
        };
        assert_eq!(cache_text(&cache), "1.5 MB · 3 items");
        assert_eq!(size(2_500), "2.5 KB");
        cache.usage.budget_bytes = Some(8_000_000);
        (cache.usage.hits, cache.usage.misses) = (Some(3), Some(1));
        assert_eq!(cache_text(&cache), "1.5 MB / 8.0 MB · 3 items · 75% reused");
    }
}
