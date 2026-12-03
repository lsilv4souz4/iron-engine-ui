//! # Mouse cursor per widget
//!
//! A widget says which pointer cursor it wants with
//! [`Widget::cursor_at`]; `None`
//! means "no opinion" and the choice falls to its ancestors, like CSS
//! `cursor` inheritance. [`resolve_cursor`] walks from the widget under the
//! pointer up to the root and takes the first answer; with no answer at all
//! the cursor is [`CursorIcon::Default`] (the arrow).
//!
//! The [`InteractionManager`](crate::core::interaction::InteractionManager)
//! resolves it on every pointer move, press, release and exit, and keeps the
//! result in [`cursor_icon`](crate::core::interaction::InteractionManager::cursor_icon).
//! The hosts map it to the system cursor (winit's `CursorIcon` on the
//! desktop, the CSS `cursor` of the canvas on the web) and only call the
//! system when it changes: a still pointer costs nothing.
//!
//! Defaults of the library widgets (the user's decision, following the
//! native systems): the hand ([`CursorIcon::Pointer`]) on links and
//! clickable chips, the arrow on buttons, the text cursor on text fields and
//! editors, the resize arrows on split pane and dock dividers and on the
//! edges of internal (MDI) windows. A disabled widget has no cursor of its
//! own (it shows what its parent shows); the "not allowed" cursor on
//! disabled widgets is opt-in, per widget ([`WidgetCursor::with_disabled`])
//! or for the whole window
//! ([`InteractionManager::set_disabled_cursor`](crate::core::interaction::InteractionManager::set_disabled_cursor)).

use std::collections::HashMap;

use crate::core::coords::LogicalPoint;
use crate::core::widget::{Widget, WidgetId};
use crate::layout::engine::LayoutRect;

/// Pointer cursor shapes, the CSS `cursor` keywords the systems share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CursorIcon {
    /// The platform arrow.
    #[default]
    Default,
    /// The hand of links and clickable things.
    Pointer,
    /// The text insertion bar (I-beam).
    Text,
    /// The text bar for vertical text.
    VerticalText,
    /// Something can be moved.
    Move,
    /// Something can be grabbed (open hand).
    Grab,
    /// Something is being grabbed (closed hand).
    Grabbing,
    /// The action is not allowed.
    NotAllowed,
    /// Busy: the app does not take input now.
    Wait,
    /// Busy in the background: input still works.
    Progress,
    /// Precise selection (crosshair).
    Crosshair,
    /// Help is available.
    Help,
    /// Zooms in.
    ZoomIn,
    /// Zooms out.
    ZoomOut,
    /// A context menu is available.
    ContextMenu,
    /// Dropping copies.
    Copy,
    /// Dropping makes a link or shortcut.
    Alias,
    /// A cell or a set of cells can be selected.
    Cell,
    /// A column can be resized (left and right).
    ColResize,
    /// A row can be resized (up and down).
    RowResize,
    /// The top edge moves.
    NResize,
    /// The right edge moves.
    EResize,
    /// The bottom edge moves.
    SResize,
    /// The left edge moves.
    WResize,
    /// The top-right corner moves.
    NeResize,
    /// The top-left corner moves.
    NwResize,
    /// The bottom-right corner moves.
    SeResize,
    /// The bottom-left corner moves.
    SwResize,
    /// Resizes left and right.
    EwResize,
    /// Resizes up and down.
    NsResize,
    /// Resizes along the top-right to bottom-left diagonal.
    NeswResize,
    /// Resizes along the top-left to bottom-right diagonal.
    NwseResize,
}

impl CursorIcon {
    /// Every cursor, in declaration order.
    pub const ALL: [Self; 32] = [
        Self::Default,
        Self::Pointer,
        Self::Text,
        Self::VerticalText,
        Self::Move,
        Self::Grab,
        Self::Grabbing,
        Self::NotAllowed,
        Self::Wait,
        Self::Progress,
        Self::Crosshair,
        Self::Help,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ContextMenu,
        Self::Copy,
        Self::Alias,
        Self::Cell,
        Self::ColResize,
        Self::RowResize,
        Self::NResize,
        Self::EResize,
        Self::SResize,
        Self::WResize,
        Self::NeResize,
        Self::NwResize,
        Self::SeResize,
        Self::SwResize,
        Self::EwResize,
        Self::NsResize,
        Self::NeswResize,
        Self::NwseResize,
    ];

    /// The CSS `cursor` keyword of this cursor (`"pointer"`, `"col-resize"`).
    pub const fn css_name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Pointer => "pointer",
            Self::Text => "text",
            Self::VerticalText => "vertical-text",
            Self::Move => "move",
            Self::Grab => "grab",
            Self::Grabbing => "grabbing",
            Self::NotAllowed => "not-allowed",
            Self::Wait => "wait",
            Self::Progress => "progress",
            Self::Crosshair => "crosshair",
            Self::Help => "help",
            Self::ZoomIn => "zoom-in",
            Self::ZoomOut => "zoom-out",
            Self::ContextMenu => "context-menu",
            Self::Copy => "copy",
            Self::Alias => "alias",
            Self::Cell => "cell",
            Self::ColResize => "col-resize",
            Self::RowResize => "row-resize",
            Self::NResize => "n-resize",
            Self::EResize => "e-resize",
            Self::SResize => "s-resize",
            Self::WResize => "w-resize",
            Self::NeResize => "ne-resize",
            Self::NwResize => "nw-resize",
            Self::SeResize => "se-resize",
            Self::SwResize => "sw-resize",
            Self::EwResize => "ew-resize",
            Self::NsResize => "ns-resize",
            Self::NeswResize => "nesw-resize",
            Self::NwseResize => "nwse-resize",
        }
    }

    /// The cursor of a CSS `cursor` keyword; `None` for unknown keywords
    /// and for `auto` (which means "no opinion").
    pub fn from_css_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|icon| icon.css_name().eq_ignore_ascii_case(name.trim()))
    }
}

/// The cursor a widget shows while enabled and while disabled: the field a
/// widget keeps behind its `with_cursor` builders.
///
/// `enabled` starts as the widget's default ([`WidgetCursor::new`]);
/// `disabled` starts as `None`, so a disabled widget shows its parent's
/// cursor unless the app opts in to [`CursorIcon::NotAllowed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WidgetCursor {
    /// Cursor while the widget is enabled; `None` inherits.
    pub enabled: Option<CursorIcon>,
    /// Cursor while the widget is disabled; `None` inherits.
    pub disabled: Option<CursorIcon>,
}

impl WidgetCursor {
    /// `enabled` while enabled, nothing of its own while disabled.
    pub const fn new(enabled: Option<CursorIcon>) -> Self {
        Self {
            enabled,
            disabled: None,
        }
    }

    /// Same, with the cursor shown while disabled (opt-in, for example
    /// [`CursorIcon::NotAllowed`]).
    pub const fn with_disabled(mut self, disabled: Option<CursorIcon>) -> Self {
        self.disabled = disabled;
        self
    }

    /// The cursor for the widget's current state.
    pub const fn resolve(&self, disabled: bool) -> Option<CursorIcon> {
        if disabled {
            self.disabled
        } else {
            self.enabled
        }
    }
}

/// The cursor for the pointer at `point` over `target` (the widget the hit
/// test found): the first [`Widget::cursor_at`] answer from `target` up to
/// `root`, each asked with its own box from `boxes`. A disabled interactive
/// widget on the way with no answer of its own shows `disabled` when it is
/// `Some` (the window-wide opt-in). [`CursorIcon::Default`] when nothing
/// answers or `target` is not in the tree.
///
/// One depth-first walk to `target`, no allocation.
pub fn resolve_cursor(
    root: &dyn Widget,
    target: WidgetId,
    point: LogicalPoint,
    boxes: &HashMap<WidgetId, LayoutRect>,
    disabled: Option<CursorIcon>,
) -> CursorIcon {
    walk(root, target, point, boxes, disabled)
        .flatten()
        .unwrap_or_default()
}

/// `None`: `target` is not under `widget`. `Some(answer)`: it is, and
/// `answer` is the first cursor on the way back up (if any).
fn walk(
    widget: &dyn Widget,
    target: WidgetId,
    point: LogicalPoint,
    boxes: &HashMap<WidgetId, LayoutRect>,
    disabled: Option<CursorIcon>,
) -> Option<Option<CursorIcon>> {
    let own = |w: &dyn Widget| {
        let rect = boxes.get(&w.id()).copied().unwrap_or_default();
        w.cursor_at(point, rect).or_else(|| {
            let icon = disabled?;
            w.accessibility_node(rect)
                .is_some_and(|node| node.is_disabled)
                .then_some(icon)
        })
    };
    if widget.id() == target {
        return Some(own(widget));
    }
    let mut found = None;
    widget.visit_semantic_children(&mut |child| {
        found = walk(child, target, point, boxes, disabled);
        if found.is_some() {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    });
    found.map(|below| below.or_else(|| own(widget)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_names_are_unique_and_round_trip() {
        let mut seen = std::collections::HashSet::new();
        for icon in CursorIcon::ALL {
            assert!(seen.insert(icon.css_name()), "{icon:?}");
            assert_eq!(CursorIcon::from_css_name(icon.css_name()), Some(icon));
        }
        assert_eq!(
            CursorIcon::from_css_name(" Col-Resize "),
            Some(CursorIcon::ColResize)
        );
        assert_eq!(CursorIcon::from_css_name("auto"), None);
    }

    #[test]
    fn widget_cursor_inherits_while_disabled_unless_opted_in() {
        let link = WidgetCursor::new(Some(CursorIcon::Pointer));
        assert_eq!(link.resolve(false), Some(CursorIcon::Pointer));
        assert_eq!(link.resolve(true), None);
        let strict = link.with_disabled(Some(CursorIcon::NotAllowed));
        assert_eq!(strict.resolve(true), Some(CursorIcon::NotAllowed));
    }
}
