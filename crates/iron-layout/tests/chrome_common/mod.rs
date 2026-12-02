//! Support for the tests laid out by Chrome (`tools/port-chrome-tests.mjs`).

#![allow(dead_code)]

use iron_layout::{AvailableSpace, Edge, GridTemplate, LayoutTree, Length, NodeId, Size, Style};

/// Result of a test: every mismatch, not only the first.
pub type Check = Result<(), String>;

/// Chrome lays out in 1/64 px units and floors distributed space to them,
/// so results may differ by a few of those units; well under a pixel.
const TOLERANCE: f32 = 0.05;

/// Which of a fixture's four layouts a test checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variant {
    pub rtl: bool,
    pub content_box: bool,
}

impl Variant {
    pub const BORDER_BOX_LTR: Self = Self {
        rtl: false,
        content_box: false,
    };
    pub const BORDER_BOX_RTL: Self = Self {
        rtl: true,
        content_box: false,
    };
    pub const CONTENT_BOX_LTR: Self = Self {
        rtl: false,
        content_box: true,
    };
    pub const CONTENT_BOX_RTL: Self = Self {
        rtl: true,
        content_box: true,
    };
}

/// A tree built like the fixture: web defaults, as Taffy's base stylesheet
/// sets them (flex, relative, border-box unless the test says otherwise).
pub struct Fixture {
    tree: LayoutTree,
    errors: Vec<String>,
}

impl Fixture {
    pub fn new() -> Self {
        let mut tree = LayoutTree::new();
        // Compare the layout before rounding, as Chrome reports it.
        tree.set_point_scale_factor(0.0);
        Self {
            tree,
            errors: Vec::new(),
        }
    }

    pub fn node(
        &mut self,
        parent: Option<NodeId>,
        set: impl FnOnce(&mut Style),
    ) -> Result<NodeId, String> {
        let mut style = Style::default();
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

    pub fn grid(&mut self, node: NodeId, template: GridTemplate) -> Check {
        self.tree
            .set_grid_template(node, Some(template))
            .map_err(|e| e.to_string())
    }

    /// The Ahem font of the fixtures: every glyph is 10 × 10; lines break
    /// at zero-width spaces and spaces.
    pub fn text(&mut self, node: NodeId, text: &str) -> Check {
        let words: Vec<f32> = text
            .split(['\u{200B}', ' '])
            .map(|w| w.chars().count() as f32 * 10.0)
            .collect();
        let spaces = text.matches(' ').count() as f32 * 10.0;
        // Ahem's baseline sits at 0.8 em: 8 px under the first line's top,
        // after the node's own padding and border (set before the text).
        let style = self.tree.style(node).map_err(|e| e.to_string())?;
        let top = match style.padding.get(Edge::Top) {
            Length::Points(p) => p,
            _ => 0.0,
        } + style.border.get(Edge::Top).unwrap_or(0.0);
        self.tree
            .set_baseline(node, Some(Box::new(move |_, _| top + 8.0)))
            .map_err(|e| e.to_string())?;
        self.tree
            .set_measure(
                node,
                Some(Box::new(move |known, available| {
                    ahem(&words, spaces, known, available)
                })),
            )
            .map_err(|e| e.to_string())
    }

    pub fn layout(&mut self, root: NodeId, available: Size<AvailableSpace>) -> Check {
        self.tree
            .compute_layout(root, available)
            .map_err(|e| e.to_string())
    }

    pub fn expect(&mut self, node: NodeId, label: &str, expected: [f32; 4]) {
        let Ok(layout) = self.tree.layout(node) else {
            self.errors.push(format!("{label}: no layout"));
            return;
        };
        let got = [layout.x, layout.y, layout.width, layout.height];
        for (what, (g, e)) in ["x", "y", "width", "height"]
            .iter()
            .zip(got.iter().zip(expected.iter()))
        {
            // NaN: not compared (the root's x in RTL, see the port tool).
            if !e.is_nan() && (g - e).abs() > TOLERANCE {
                self.errors
                    .push(format!("{label}.{what}: expected {e}, got {g}"));
            }
        }
    }

    /// `expect` for every node, labelled `n0`, `n1`… in tree order.
    pub fn expect_all(&mut self, nodes: &[NodeId], expected: &[[f32; 4]]) {
        if nodes.len() != expected.len() {
            self.errors.push(format!(
                "{} nodes, {} expected boxes",
                nodes.len(),
                expected.len()
            ));
        }
        for (i, (node, boxed)) in nodes.iter().zip(expected).enumerate() {
            self.expect(*node, &format!("n{i}"), *boxed);
        }
    }

    pub fn done(self) -> Check {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors.join("\n"))
        }
    }
}

fn lines_at(words: &[f32], width: f32) -> f32 {
    let mut lines = 1.0_f32;
    let mut line = 0.0_f32;
    for (i, w) in words.iter().enumerate() {
        if i > 0 && line > 0.0 && line + w > width + 0.01 {
            lines += 1.0;
            line = 0.0;
        }
        line += w;
    }
    lines
}

fn ahem(
    words: &[f32],
    spaces: f32,
    known: Size<Option<f32>>,
    available: Size<AvailableSpace>,
) -> Size<f32> {
    let max_content: f32 = words.iter().sum::<f32>() + spaces;
    let min_content = words.iter().copied().fold(0.0_f32, f32::max);
    let width = known.width.unwrap_or(match available.width {
        AvailableSpace::Definite(room) => max_content.min(room.max(min_content)),
        AvailableSpace::MinContent => min_content,
        AvailableSpace::MaxContent => max_content,
    });
    let height = known.height.unwrap_or(if words.iter().all(|w| *w == 0.0) {
        0.0
    } else {
        lines_at(words, width) * 10.0
    });
    Size::new(width, height)
}
