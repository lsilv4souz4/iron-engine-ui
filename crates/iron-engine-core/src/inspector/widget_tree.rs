//! Real widget tree (includes containers without a semantic role).

use std::collections::HashMap;

use crate::core::dirty::Dirty;
use crate::core::{Widget, WidgetId};
use crate::layout::LayoutRect;

use super::snapshot::Rect;

/// One line of the widget tree.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetRow {
    /// Widget id.
    pub id: u64,
    /// Parent id, if any.
    pub parent: Option<u64>,
    /// Depth (root = 0).
    pub depth: usize,
    /// Short type name, such as `Md3Button`.
    pub type_name: &'static str,
    /// Rectangle from the last layout, if the widget was positioned.
    pub bounds: Option<Rect>,
    /// Takes part in the retained layout (has dirty marks).
    pub retained: bool,
    /// Marked for layout at the moment of capture.
    pub dirty_layout: bool,
    /// Marked for repaint at the moment of capture.
    pub dirty_paint: bool,
    /// Number of direct children.
    pub children: usize,
}

/// Widget tree in depth-first traversal order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WidgetTree {
    /// Lines in traversal order.
    pub rows: Vec<WidgetRow>,
}

/// Line limit, so a pathological tree does not hang the inspector.
pub const MAX_WIDGET_ROWS: usize = 20_000;

fn rect_of(r: &LayoutRect) -> Rect {
    Rect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

/// Type name without the module path or generics.
pub fn short_type_name(full: &'static str) -> &'static str {
    let base = full.split('<').next().unwrap_or(full);
    base.rsplit("::").next().unwrap_or(base)
}

impl WidgetTree {
    /// Walks `root` through its structural children; `boxes` provides the rectangles.
    pub fn capture(root: &dyn Widget, boxes: &HashMap<WidgetId, LayoutRect>) -> Self {
        let mut rows = Vec::new();
        let mut stack: Vec<(&dyn Widget, Option<u64>, usize)> = vec![(root, None, 0)];
        while let Some((widget, parent, depth)) = stack.pop() {
            if rows.len() >= MAX_WIDGET_ROWS {
                break;
            }
            let id = widget.id();
            let flags = widget.dirty_flags().map(|f| f.get());
            let children = widget.children();
            rows.push(WidgetRow {
                id: id.0,
                parent,
                depth,
                type_name: short_type_name(widget.widget_type_name()),
                bounds: boxes.get(&id).map(rect_of),
                retained: flags.is_some(),
                dirty_layout: flags.is_some_and(|d| d.contains(Dirty::LAYOUT)),
                dirty_paint: flags.is_some_and(|d| d.intersects(Dirty::PAINT.union(Dirty::TEXT))),
                children: children.len(),
            });
            for child in children.iter().rev() {
                stack.push((child.as_ref(), Some(id.0), depth + 1));
            }
        }
        Self { rows }
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    /// Line by id.
    pub fn find(&self, id: u64) -> Option<&WidgetRow> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// Deepest positioned widget under the point.
    pub fn pick(&self, x: f32, y: f32) -> Option<&WidgetRow> {
        let mut best: Option<&WidgetRow> = None;
        for row in &self.rows {
            let inside = row
                .bounds
                .is_some_and(|b| b.width > 0.0 && b.height > 0.0 && b.contains(x, y));
            if inside && best.is_none_or(|b| row.depth >= b.depth) {
                best = Some(row);
            }
        }
        best
    }

    /// Path from the root to the widget.
    pub fn path(&self, id: u64) -> Vec<&WidgetRow> {
        let mut out = Vec::new();
        let mut current = self.find(id);
        while let Some(row) = current {
            if out.len() > self.rows.len() {
                break;
            }
            out.push(row);
            current = row.parent.and_then(|p| self.find(p));
        }
        out.reverse();
        out
    }

    /// Parent of the widget.
    pub fn parent(&self, id: u64) -> Option<u64> {
        self.find(id).and_then(|r| r.parent)
    }

    /// First child of the widget.
    pub fn first_child(&self, id: u64) -> Option<u64> {
        let i = self.index(id)?;
        self.rows
            .get(i + 1)
            .filter(|r| r.parent == Some(id))
            .map(|r| r.id)
    }

    fn siblings(&self, id: u64) -> Vec<u64> {
        let parent = self.parent(id);
        match parent {
            Some(p) => self
                .rows
                .iter()
                .filter(|r| r.parent == Some(p))
                .map(|r| r.id)
                .collect(),
            None => vec![id],
        }
    }

    /// Next sibling (wraps around at the end).
    pub fn next_sibling(&self, id: u64) -> Option<u64> {
        let s = self.siblings(id);
        let i = s.iter().position(|x| *x == id)?;
        s.get((i + 1) % s.len()).copied()
    }

    /// Previous sibling (wraps around at the start).
    pub fn prev_sibling(&self, id: u64) -> Option<u64> {
        let s = self.siblings(id);
        let i = s.iter().position(|x| *x == id)?;
        s.get((i + s.len() - 1) % s.len()).copied()
    }

    /// Up to `lines` lines around the widget, for the panel list.
    pub fn window(&self, id: Option<u64>, lines: usize) -> &[WidgetRow] {
        let center = id.and_then(|id| self.index(id)).unwrap_or(0);
        let start = center.saturating_sub(lines / 2);
        let end = (start + lines).min(self.rows.len());
        let start = end.saturating_sub(lines);
        self.rows.get(start..end).unwrap_or(&[])
    }

    /// Indented tree, one line per widget.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for r in &self.rows {
            out.push_str(&"  ".repeat(r.depth));
            out.push_str(&format!("{} #{}", r.type_name, r.id));
            if let Some(b) = r.bounds {
                out.push_str(&format!(" ({}, {}, {}×{})", b.x, b.y, b.width, b.height));
            }
            if r.dirty_layout {
                out.push_str(" [layout]");
            }
            if r.dirty_paint {
                out.push_str(" [pintura]");
            }
            out.push('\n');
        }
        out
    }
}
