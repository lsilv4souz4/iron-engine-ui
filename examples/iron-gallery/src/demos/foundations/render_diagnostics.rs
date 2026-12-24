//! "Atlas and tiled damage" page. It shows the glyph atlas counters (grows,
//! repacks, evicted glyphs) and the last frame's counters (repainted regions),
//! generates thousands of distinct CJK ideographs to force growth, and turns
//! tiled damage on (`set_tiled_damage`).
//!
//! The counters arrive through `RenderDiagnostics`
//! (`WinitApp::with_render_diagnostics`), installed by the gallery in
//! `launch::shell`. Without a host (tests) they stay at zero.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::section;
use iron_engine_ui::core::conductor::{current_main_handle, TaskHandle};
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::{FlatDamageState, FlatWholeReason};
use iron_engine_ui::window::web_bridge::{RenderDiagnostics, RenderFrameStats};
use std::cell::{Cell, RefCell};
use std::time::Duration;

pub const PAGE: Page = Page::new(
    "render_diagnostics",
    render_diagnostics_demo,
    GallerySection::Components,
    "Rendering",
    "Atlas and tiled damage",
    "Glyph atlas that grows and evicts by LRU, with counters and 64 px tiled damage.",
    "let diag = RenderDiagnostics::new();\nlet app = WinitApp::new(\"App\", 1280, 800).with_render_diagnostics(diag);\n// diag.frame: Signal<RenderFrameStats> (atlas.grows, atlas.compactions, ...)\ndiag.tiled_damage.set(true);",
);

/// Ideographs per set, and sets walked by one click.
pub const SET_SIZE: u32 = 1200;
pub const SETS_PER_RUN: u32 = 40;
/// Unified CJK block (U+4E00..U+9FFF).
const CJK_FIRST: u32 = 0x4E00;
const CJK_COUNT: u32 = 0x9FFF - 0x4E00 + 1;

thread_local! {
    static DIAGNOSTICS: Cell<Option<RenderDiagnostics>> = const { Cell::new(None) };
    /// Next set of the run; the live timer is kept here.
    static RUN: RefCell<Option<TaskHandle>> = const { RefCell::new(None) };
    static NEXT_SET: Cell<u32> = const { Cell::new(0) };
}

/// The gallery's render diagnostics (one per UI thread).
pub fn diagnostics() -> RenderDiagnostics {
    DIAGNOSTICS.with(|slot| match slot.get() {
        Some(d) => d,
        None => {
            let d = RenderDiagnostics::new();
            slot.set(Some(d));
            d
        }
    })
}

/// `count` distinct ideographs from set `set`, in lines of 40.
pub fn cjk_set(set: u32, count: u32) -> String {
    let mut out = String::with_capacity(count as usize * 4);
    for i in 0..count {
        if i > 0 && i % 40 == 0 {
            out.push('\n');
        }
        let code = CJK_FIRST + (set.wrapping_mul(count) + i) % CJK_COUNT;
        if let Some(c) = char::from_u32(code) {
            out.push(c);
        }
    }
    out
}

/// Text of the atlas counters.
pub fn atlas_text(s: &RenderFrameStats) -> String {
    if is_pt() {
        format!(
            "Atlas: {} crescimentos · {} reempacotamentos · {} glifos despejados · {} resets · {} perdidos",
            s.atlas.grows, s.atlas.compactions, s.atlas.evicted_glyphs, s.atlas.resets, s.atlas.dropped_glyphs
        )
    } else {
        format!(
            "Atlas: {} grows · {} repacks · {} evicted glyphs · {} resets · {} dropped",
            s.atlas.grows,
            s.atlas.compactions,
            s.atlas.evicted_glyphs,
            s.atlas.resets,
            s.atlas.dropped_glyphs
        )
    }
}

/// Text of the last frame.
pub fn frame_text(s: &RenderFrameStats) -> String {
    if is_pt() {
        let path = if s.ordered { "ordenado" } else { "plano" };
        let rect = match s.damage_rect {
            Some([x, y, w, h]) => format!("{w}×{h} em ({x}, {y})"),
            None => "nenhum".to_owned(),
        };
        format!(
            "Último quadro: caminho {path} · {} região(ões) · {} px repintados · envoltório {rect}",
            s.damage_regions, s.repainted_pixels
        )
    } else {
        let path = if s.ordered { "ordered" } else { "flat" };
        let rect = match s.damage_rect {
            Some([x, y, w, h]) => format!("{w}×{h} at ({x}, {y})"),
            None => "none".to_owned(),
        };
        format!(
            "Last frame: {path} path · {} region(s) · {} px repainted · bounding box {rect}",
            s.damage_regions, s.repainted_pixels
        )
    }
}

/// Text of the partial damage state in the last frame.
pub fn flat_damage_text(state: FlatDamageState) -> String {
    let what = match state {
        FlatDamageState::Partial => tr("active, only the changed region"),
        FlatDamageState::Whole(FlatWholeReason::NewTarget) => {
            tr("active, whole frame (first frame, new size or surface rebuilt)")
        }
        FlatDamageState::Whole(FlatWholeReason::SurfaceChanged) => {
            tr("active, whole frame (background, scale or fonts changed)")
        }
        FlatDamageState::Whole(FlatWholeReason::Periodic) => tr("active, periodic whole frame"),
        FlatDamageState::Whole(FlatWholeReason::Large) => {
            tr("active, whole frame drawn directly to the window (the change covered most of it)")
        }
        FlatDamageState::Whole(FlatWholeReason::AfterDirect) => {
            tr("active, whole frame (the previous one went directly to the window)")
        }
        FlatDamageState::Whole(FlatWholeReason::Light) => {
            tr("active, light frame drawn whole directly to the window")
        }
        FlatDamageState::Off => tr("turned off by the app"),
        FlatDamageState::NoCopySurface => tr("inactive: the window surface does not accept copies"),
        FlatDamageState::NotUsed => tr("not used (the frame went through the ordered executor)"),
        _ => tr("unknown state"),
    };
    if is_pt() {
        format!("Dano parcial: {what}")
    } else {
        format!("Partial damage: {what}")
    }
}

/// Schedules the next set of the run (one every 60 ms).
fn schedule(cjk: Signal<String>, remaining: u32) {
    if remaining == 0 {
        RUN.with(|r| r.borrow_mut().take());
        return;
    }
    let Some(main) = current_main_handle() else {
        return;
    };
    let job = main.run_after(Duration::from_millis(60), move |_| {
        let set = NEXT_SET.with(|n| {
            let set = n.get();
            n.set(set.wrapping_add(1));
            set
        });
        cjk.set(cjk_set(set, SET_SIZE));
        schedule(cjk, remaining - 1);
    });
    RUN.with(|r| *r.borrow_mut() = job.ok());
}

fn fixed_line(content: impl Into<Prop<String>>) -> FlexContainer {
    // Fixed width and height: the text changes without changing the repainted area.
    let mut line = FlexContainer::row();
    line.style = line
        .style
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(24.0));
    line.add_child(Md3Text::new(content).with_overflow(TextOverflow::Ellipsis));
    line
}

/// "Atlas and tiled damage" page.
pub fn render_diagnostics_demo() -> Box<dyn Widget> {
    let diag = diagnostics();
    let mut col = page();
    col.add_child(Md3Text::new(tr(
        "The glyph atlas doubles in size when it fills up (up to 4096 px) and, at most, \
         evicts the glyphs used longest ago, without rasterizing the ones that stay again. \
         The counters below come from the renderer and only change when a frame is drawn.",
    )));

    let frame = diag.frame;
    let mut stats = FlexContainer::col();
    stats.add_child(fixed_line(Computed::new(move || atlas_text(&frame.get()))));
    stats.add_child(fixed_line(Computed::new(move || frame_text(&frame.get()))));
    col.add_child(section(tr("Counters"), "", stats));

    let cjk = Signal::new(String::from(tr("(no ideographs yet)")));
    let mut controls = crate::demos::common::wrap_row(8.0);
    let one = cjk;
    controls.add_child(
        Md3Button::new(tr("Generate 1200 ideographs"), ButtonVariant::Filled).with_on_click(
            move || {
                let set = NEXT_SET.with(|n| {
                    let set = n.get();
                    n.set(set.wrapping_add(1));
                    set
                });
                one.set(cjk_set(set, SET_SIZE));
            },
        ),
    );
    let run = cjk;
    controls.add_child(
        Md3Button::new(tr("Run 40 sets"), ButtonVariant::Outlined)
            .with_on_click(move || schedule(run, SETS_PER_RUN)),
    );
    col.add_child(section(
        tr("Atlas pressure"),
        tr(
            "Each set has 1200 CJK ideographs distinct from the previous ones. Running 40 sets \
            goes through more than 48 thousand glyphs: the atlas grows and then repacks, \
            without a reset.",
        ),
        controls,
    ));
    let mut cjk_box = FlexContainer::col();
    cjk_box.add_child(Md3Text::new(cjk).with_font_size(20, 24.0));
    col.add_child(cjk_box);

    let tiled = diag.tiled_damage;
    let mut tiles = FlexContainer::col();
    tiles.add_child(Md3Switch::new(tiled).with_label(tr("Tiled damage (set_tiled_damage)")));
    let corners = Signal::new(false);
    let mut row = FlexContainer::row();
    row.style.justify_content = Some(iron_engine_ui::layout::JustifyContent::SpaceBetween);
    row.style = row.style.with_width(CssValue::Percent(100.0));
    let mark = move || {
        if corners.get() {
            tr("■ on")
        } else {
            tr("□ off")
        }
        .to_owned()
    };
    row.add_child(Md3Text::new(Computed::new(mark)));
    row.add_child(Md3Text::new(Computed::new(mark)));
    tiles.add_child(row);
    tiles.add_child(
        Md3Button::new(tr("Flip both corners"), ButtonVariant::Tonal)
            .with_on_click(move || corners.update(|c| *c = !*c)),
    );
    col.add_child(section(
        tr("Tiled damage"),
        tr(
            "With the switch on, every scene goes through the ordered executor and only the 64 px \
            tiles that changed are repainted (up to 8 rectangles). Click \"Flip both corners\": \
            with tiles, the last frame shows 2 or more regions; without tiles, 1 bounding \
            rectangle. The pixels are identical in both modes.",
        ),
        tiles,
    ));

    // Partial repaint of the flat path: its state and the controls.
    let mut flat = FlexContainer::col();
    flat.add_child(fixed_line(Computed::new(move || {
        flat_damage_text(frame.get().flat_damage)
    })));
    let mut buttons = crate::demos::common::wrap_row(8.0);
    let force = diag.flat_damage;
    buttons.add_child(
        Md3Button::new(tr("On"), ButtonVariant::Tonal).with_on_click(move || force.set(Some(true))),
    );
    buttons.add_child(
        Md3Button::new(tr("Off"), ButtonVariant::Tonal)
            .with_on_click(move || force.set(Some(false))),
    );
    buttons.add_child(
        Md3Button::new(tr("App default"), ButtonVariant::Text)
            .with_on_click(move || force.set(None)),
    );
    flat.add_child(buttons);
    col.add_child(section(
        tr("Partial damage on the flat path"),
        tr(
            "On screens without effects, the frame goes to a texture that stays between one frame \
            and the next, and only the region that changed is drawn again. The line above says \
            what happened in the last frame and, when partial damage is not active, why.",
        ),
        flat,
    ));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};

    /// A filled button and an outlined one do not share an edge, on one line
    /// or on two.
    #[test]
    fn neighbouring_buttons_stand_apart() {
        let mut root = render_diagnostics_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        for (a, b) in [
            ("Generate 1200 ideographs", "Run 40 sets"),
            ("On", "Off"),
            ("Off", "App default"),
        ] {
            let rect = |label| {
                button_id(root.as_ref(), tr(label))
                    .and_then(|id| f.boxes.get(&id).copied())
                    .unwrap_or_default()
            };
            let (a, b) = (rect(a), rect(b));
            assert!(a.width > 0.0 && b.width > 0.0);
            let gap = (b.x - (a.x + a.width)).max(b.y - (a.y + a.height));
            assert!(gap >= 8.0, "{a:?} {b:?}");
        }
    }

    #[test]
    fn cjk_sets_are_distinct_ideographs() {
        let a: Vec<char> = cjk_set(0, SET_SIZE)
            .chars()
            .filter(|c| *c != '\n')
            .collect();
        let b: Vec<char> = cjk_set(1, SET_SIZE)
            .chars()
            .filter(|c| *c != '\n')
            .collect();
        assert_eq!(a.len(), SET_SIZE as usize);
        let mut all = a.clone();
        all.extend(&b);
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 2 * SET_SIZE as usize);
        assert!(a.iter().all(|c| ('\u{4E00}'..='\u{9FFF}').contains(c)));
    }

    #[test]
    fn counters_read_the_host_signal() {
        let d = diagnostics();
        let mut s = RenderFrameStats::default();
        s.atlas.grows = 2;
        s.damage_regions = 3;
        d.frame.set(s);
        assert!(atlas_text(&d.frame.get()).contains("2 grows"));
        assert!(frame_text(&d.frame.get()).contains("3 region"));
    }

    /// The page says why partial repaint is not active.
    #[test]
    fn flat_damage_text_names_the_reason() {
        assert!(flat_damage_text(FlatDamageState::NoCopySurface).contains("does not accept copies"));
        assert!(flat_damage_text(FlatDamageState::Off).contains("turned off"));
        assert!(flat_damage_text(FlatDamageState::Partial).contains("only the changed region"));
    }
}
