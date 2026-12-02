//! The nested tree of the benchmark (`benches/vs_taffy.rs`,
//! containers of three children, seven levels deep, boxes and wrapping
//! texts at the leaves) laid out as Chrome 156 lays it out.
//!
//! The same tree was built in CSS (a text is a wrapping row of word boxes)
//! and measured in the browser: the root is 1200 x 2758 and
//! every one of the 3,280 nodes is within one pixel (the engine rounds to
//! the pixel grid, the browser keeps fractions). A layout that reused
//! cached answers to other questions made the root 2778 tall.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{
    AvailableSpace, Edge, FlexDirection, Gap, LayoutError, LayoutTree, Length, NodeId, Size, Style,
};
fn text_size(
    words: usize,
    chars: usize,
    known_w: Option<f32>,
    available_w: Option<f32>,
    min: bool,
) -> (f32, f32) {
    let word = chars as f32 * 10.0;
    let max_content = words as f32 * word + words.saturating_sub(1) as f32 * 10.0;
    let width = known_w.unwrap_or(if min {
        word
    } else {
        available_w.map_or(max_content, |a| max_content.min(a.max(word)))
    });
    let per_line = (((width + 10.0) / (word + 10.0)).floor() as usize).max(1);
    let lines = words.div_ceil(per_line).max(1);
    (width, lines as f32 * 10.0)
}
fn nested(tree: &mut LayoutTree, depth: usize, n: &mut usize) -> NodeId {
    if depth == 0 {
        *n += 1;
        let i = *n;
        if i.is_multiple_of(2) {
            let id = tree.new_node(Style {
                size: Size::new(
                    Length::Points(20.0 + (i % 7) as f32 * 5.0),
                    Length::Points(10.0 + (i % 5) as f32 * 4.0),
                ),
                flex_grow: (i % 3) as f32,
                ..Style::default()
            });
            return id;
        }
        let (words, chars) = (3 + i % 9, 2 + i % 6);
        let id = tree.new_node(Style::default());
        let _ = tree.set_measure(
            id,
            Some(Box::new(move |known, available| {
                let (w, h) = text_size(
                    words,
                    chars,
                    known.width,
                    match available.width {
                        AvailableSpace::Definite(a) => Some(a),
                        _ => None,
                    },
                    available.width == AvailableSpace::MinContent,
                );
                Size::new(w, known.height.unwrap_or(h))
            })),
        );
        return id;
    }
    let mut style = Style::default();
    if depth.is_multiple_of(2) {
        style.flex_direction = FlexDirection::Column;
    }
    style.gap = Gap {
        row: Length::Points(4.0),
        column: Length::Points(4.0),
    };
    style.padding.set(Edge::All, Length::Points(4.0));
    let id = tree.new_node(style);
    let kids: Vec<NodeId> = (0..3).map(|_| nested(tree, depth - 1, n)).collect();
    let _ = tree.set_children(id, &kids);
    id
}
#[test]
fn the_nested_tree_of_the_benchmark_is_laid_out_as_in_chrome() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let root = nested(&mut tree, 7, &mut 0);
    let mut style = tree.style(root)?;
    style.size.width = Length::Points(1200.0);
    tree.set_style(root, style)?;
    tree.compute_layout(
        root,
        Size::new(AvailableSpace::Definite(1200.0), AvailableSpace::MaxContent),
    )?;
    let layout = tree.layout(root)?;
    assert_eq!((layout.width, layout.height), (1200.0, 2758.0));
    Ok(())
}
