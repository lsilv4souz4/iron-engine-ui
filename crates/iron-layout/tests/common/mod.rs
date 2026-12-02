//! Support for the tests ported from Yoga (`tools/port-yoga-tests.mjs`).

#![allow(dead_code)]

use iron_layout::{
    AlignContent, AvailableSpace, Direction, FlexDirection, LayoutTree, NodeId, PositionType, Size,
    Style,
};

/// Result of a ported test: every mismatch, not only the first.
pub type Check = Result<(), String>;

/// Which value of a node's layout a test checks.
#[derive(Debug, Clone, Copy)]
pub enum Edge4 {
    /// `x` relative to the parent.
    Left,
    /// `y` relative to the parent.
    Top,
    /// Border-box width.
    Width,
    /// Border-box height.
    Height,
}

/// A tree built like Yoga's tests: every node starts with Yoga's defaults
/// (column, `flex-shrink: 0`, `align-content: flex-start`, relative), which
/// gentest also sets in the Chrome fixtures.
pub struct Fixture {
    tree: LayoutTree,
    errors: Vec<String>,
}

impl Fixture {
    pub fn new() -> Self {
        Self {
            tree: LayoutTree::new(),
            errors: Vec::new(),
        }
    }

    pub fn node(
        &mut self,
        parent: Option<NodeId>,
        set: impl FnOnce(&mut Style),
    ) -> Result<NodeId, String> {
        let mut style = Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            align_content: AlignContent::FlexStart,
            position_type: PositionType::Relative,
            ..Style::default()
        };
        set(&mut style);
        let id = self.tree.new_node(style);
        if let Some(parent) = parent {
            let mut children = self
                .tree
                .children(parent)
                .map_err(|e| e.to_string())?
                .to_vec();
            children.push(id);
            self.tree
                .set_children(parent, &children)
                .map_err(|e| e.to_string())?;
        }
        Ok(id)
    }

    /// Gives a node Yoga's test text measure (`IntrinsicSizeMeasure`): every
    /// character is 10 × 10, lines break between words.
    pub fn text(&mut self, node: NodeId, text: &str) -> Check {
        let column = !self
            .tree
            .style(node)
            .map_err(|e| e.to_string())?
            .flex_direction
            .is_row();
        let text = text.to_owned();
        self.tree
            .set_measure(
                node,
                Some(Box::new(move |known, available| {
                    measure_text(&text, column, known, available)
                })),
            )
            .map_err(|e| e.to_string())
    }

    /// Lays out like `YGNodeCalculateLayout(root, YGUndefined, YGUndefined, dir)`.
    pub fn layout(&mut self, root: NodeId, direction: Direction) -> Check {
        let mut style = self.tree.style(root).map_err(|e| e.to_string())?;
        style.direction = direction;
        self.tree
            .set_style(root, style)
            .map_err(|e| e.to_string())?;
        self.tree
            .compute_layout(
                root,
                Size::new(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
            )
            .map_err(|e| e.to_string())
    }

    pub fn expect(&mut self, node: NodeId, label: &str, what: Edge4, expected: f32) -> Check {
        let layout = self.tree.layout(node).map_err(|e| e.to_string())?;
        let got = match what {
            Edge4::Left => layout.x,
            Edge4::Top => layout.y,
            Edge4::Width => layout.width,
            Edge4::Height => layout.height,
        };
        if (got - expected).abs() > 0.001 {
            self.errors
                .push(format!("{label}: expected {expected}, got {got}"));
        }
        Ok(())
    }

    pub fn done(self) -> Check {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors.join("\n"))
        }
    }
}

const CHAR: f32 = 10.0;

fn longest_word(text: &str) -> f32 {
    text.split(' ').map(|w| w.len()).max().unwrap_or(0) as f32 * CHAR
}

/// Yoga's `calculateHeight`: lines of words broken at `width`.
fn text_height(text: &str, width: f32) -> f32 {
    if text.len() as f32 * CHAR <= width {
        return CHAR;
    }
    let mut lines = 1.0_f32;
    let mut current = 0.0_f32;
    for word in text.split(' ') {
        let word_width = word.len() as f32 * CHAR;
        if word_width > width {
            if current > 0.0 {
                lines += 1.0;
            }
            lines += 1.0;
            current = 0.0;
        } else if current + word_width <= width {
            current += word_width + CHAR;
        } else {
            lines += 1.0;
            current = word_width + CHAR;
        }
    }
    (if current == 0.0 { lines - 1.0 } else { lines }) * CHAR
}

/// Yoga's `IntrinsicSizeMeasure`, with min-content as the longest word.
fn measure_text(
    text: &str,
    column: bool,
    known: Size<Option<f32>>,
    available: Size<AvailableSpace>,
) -> Size<f32> {
    let full = text.len() as f32 * CHAR;
    let width = match (known.width, available.width) {
        (Some(w), _) => w,
        (None, AvailableSpace::Definite(a)) => full.min(a),
        (None, AvailableSpace::MinContent) => longest_word(text),
        (None, AvailableSpace::MaxContent) => full,
    };
    let height_width = if column {
        width
    } else {
        longest_word(text).max(width)
    };
    let height = match (known.height, available.height) {
        (Some(h), _) => h,
        (None, AvailableSpace::Definite(a)) => text_height(text, height_width).min(a),
        (None, _) => text_height(text, height_width),
    };
    Size::new(width, height)
}
