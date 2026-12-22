//! Premium inspector checks (widget tree, contrast, timeline) on hand-built trees.
#![cfg(feature = "inspector")]
//! Integration tests of the premium inspector: widget tree, contrast
//! and frame-time summary. No `unwrap`/`expect`/`panic`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::layout::engine::LayoutBoxes;

use iron_engine_core::core::{FlexContainer, Widget};
use iron_host_winit::inspector::{
    background_at, blend, check_contrast, contrast_ratio, estimate_text_rect, minimum_ratio,
    percentile, short_type_name, FrameSummary, PaintedRect, Rect, TextSample, WidgetRow,
    WidgetTree,
};

fn bounds(x: f32, y: f32, width: f32, height: f32) -> Option<Rect> {
    Some(Rect {
        x,
        y,
        width,
        height,
    })
}

fn row(id: u64, parent: Option<u64>, depth: usize, b: Option<Rect>, children: usize) -> WidgetRow {
    WidgetRow {
        id,
        parent,
        depth,
        type_name: "Md3Button",
        bounds: b,
        retained: false,
        dirty_layout: false,
        dirty_paint: false,
        children,
    }
}

/// Root 1 (400×300) with children 2 (left) and 3 (right); 4 is a child of 2.
fn sample_tree() -> WidgetTree {
    WidgetTree {
        rows: vec![
            row(1, None, 0, bounds(0.0, 0.0, 400.0, 300.0), 2),
            row(2, Some(1), 1, bounds(0.0, 0.0, 200.0, 100.0), 1),
            row(4, Some(2), 2, bounds(10.0, 10.0, 50.0, 50.0), 0),
            row(3, Some(1), 1, bounds(200.0, 0.0, 200.0, 100.0), 0),
        ],
    }
}

// ---------- árvore de widgets ----------

#[test]
fn short_type_name_strips_modules_and_generics() {
    assert_eq!(
        short_type_name("iron_components::widgets::Md3Button"),
        "Md3Button"
    );
    assert_eq!(short_type_name("a::b::Foo<c::Bar>"), "Foo");
}

#[test]
fn selection_by_point_takes_the_deepest() {
    let t = sample_tree();
    assert_eq!(t.pick(20.0, 20.0).map(|r| r.id), Some(4));
    assert_eq!(t.pick(250.0, 50.0).map(|r| r.id), Some(3));
    assert_eq!(t.pick(999.0, 999.0).map(|r| r.id), None);
}

#[test]
fn navigation_by_path_parents_and_siblings() {
    let t = sample_tree();
    let ids: Vec<u64> = t.path(4).iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![1, 2, 4]);
    assert_eq!(t.parent(4), Some(2));
    assert_eq!(t.first_child(2), Some(4));
    assert_eq!(t.first_child(4), None);
    assert_eq!(t.next_sibling(2), Some(3));
    assert_eq!(t.next_sibling(3), Some(2));
    assert_eq!(t.prev_sibling(2), Some(3));
}

#[test]
fn window_contains_the_requested_id() {
    let t = sample_tree();
    let w = t.window(Some(4), 2);
    assert_eq!(w.len(), 2);
    assert!(w.iter().any(|r| r.id == 4));
}

#[test]
fn text_indents_by_depth() {
    let text = sample_tree().to_text();
    assert!(text.contains("\n  "), "text without indentation: {text:?}");
    assert!(text.contains("Md3Button #4"));
}

#[test]
fn capture_of_a_real_container_lists_root_and_children() {
    let root = FlexContainer::row().with_child(FlexContainer::col());
    let root_id = root.id().0;
    let tree = WidgetTree::capture(&root, &LayoutBoxes::default());
    assert_eq!(tree.rows.len(), 2);
    let first = tree.rows.first();
    assert_eq!(first.map(|r| r.id), Some(root_id));
    assert_eq!(first.map(|r| r.depth), Some(0));
    assert_eq!(first.map(|r| r.parent), Some(None));
    assert_eq!(first.map(|r| r.type_name), Some("FlexContainer"));
    let child = tree.rows.get(1);
    assert_eq!(child.map(|r| r.depth), Some(1));
    assert_eq!(child.map(|r| r.parent), Some(Some(root_id)));
    assert_eq!(child.map(|r| r.type_name), Some("FlexContainer"));
}

// ---------- contraste ----------

#[test]
fn ratio_of_white_on_black_is_21() {
    let r = contrast_ratio([1.0, 1.0, 1.0, 1.0], [0.0, 0.0, 0.0]);
    assert!((r - 21.0).abs() < 0.01, "ratio {r}");
    let same = contrast_ratio([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0]);
    assert!((same - 1.0).abs() < 0.01, "ratio {same}");
}

#[test]
fn aa_minimum_by_size_and_weight() {
    assert_eq!(minimum_ratio(12, 0), 4.5);
    assert_eq!(minimum_ratio(18, 0), 3.0);
    assert_eq!(minimum_ratio(14, 700), 3.0);
    assert_eq!(minimum_ratio(14, 400), 4.5);
}

#[test]
fn half_transparent_blend() {
    let c = blend([1.0, 1.0, 1.0, 0.5], [0.0, 0.0, 0.0]);
    for v in c {
        assert!((v - 0.5).abs() < 1e-6, "canal {v}");
    }
}

#[test]
fn background_respects_rectangle_and_clip() {
    let base = [1.0, 1.0, 1.0];
    let painted = [PaintedRect {
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        },
        clip: Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
        color: [0.0, 0.0, 0.0, 1.0],
    }];
    assert_eq!(background_at(5.0, 5.0, base, &painted), [0.0, 0.0, 0.0]);
    assert_eq!(background_at(50.0, 50.0, base, &painted), base);

    let clipped = [PaintedRect {
        clip: Rect {
            x: 100.0,
            y: 100.0,
            width: 10.0,
            height: 10.0,
        },
        ..painted[0]
    }];
    assert_eq!(background_at(5.0, 5.0, base, &clipped), base);
}

#[test]
fn light_gray_text_on_white_is_reported() {
    let texts = [TextSample {
        text: "Olá".to_owned(),
        rect: Rect {
            x: 10.0,
            y: 10.0,
            width: 50.0,
            height: 20.0,
        },
        size_pt: 12,
        weight: 400,
        color: [0.8, 0.8, 0.8, 1.0],
    }];
    let issues = check_contrast(&texts, &[], [1.0, 1.0, 1.0]);
    assert_eq!(issues.len(), 1);
    let issue = issues.first();
    assert!(issue.is_some_and(|i| i.ratio < 4.5));
    assert_eq!(issue.map(|i| i.required), Some(4.5));
}

#[test]
fn black_text_on_white_is_not_reported_and_empty_is_ignored() {
    let black = TextSample {
        text: "Olá".to_owned(),
        rect: Rect {
            x: 10.0,
            y: 10.0,
            width: 50.0,
            height: 20.0,
        },
        size_pt: 12,
        weight: 400,
        color: [0.0, 0.0, 0.0, 1.0],
    };
    assert!(check_contrast(std::slice::from_ref(&black), &[], [1.0, 1.0, 1.0]).is_empty());

    let empty = TextSample {
        text: String::new(),
        color: [0.8, 0.8, 0.8, 1.0],
        ..black
    };
    assert!(check_contrast(&[empty], &[], [1.0, 1.0, 1.0]).is_empty());
}

#[test]
fn estimated_rectangle_of_the_text() {
    let r = estimate_text_rect("abcd", 10.0, 50.0, 20);
    assert_eq!(r.y, 30.0);
    assert!(r.width > 0.0);
}

// ---------- frame times ----------

#[test]
fn empty_summary() {
    let s = FrameSummary::from_ms(&[]);
    assert_eq!(s.count, 0);
    assert_eq!(s.line(), "no frames measured");
}

#[test]
fn summary_ignores_invalid_values() {
    let s = FrameSummary::from_ms(&[10.0, 20.0, 30.0, f32::NAN, -1.0]);
    assert_eq!(s.count, 3);
    assert_eq!(s.max, 30.0);
    assert_eq!(s.p50, 20.0);
    assert_eq!(s.over_budget, 2);
}

#[test]
fn percentile_by_nearest_neighbor() {
    let v = [1.0, 2.0, 3.0, 4.0, 5.0];
    assert_eq!(percentile(&v, 0.95), 5.0);
    assert_eq!(percentile(&v, 0.0), 1.0);
    assert_eq!(percentile(&[], 0.5), 0.0);
}
