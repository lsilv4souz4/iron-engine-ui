//! The one place where a semantic action from an assistive
//! technology reaches the widget tree. The AccessKit bridge
//! (`iron_host_winit::native_accessibility::dispatch_action`), the page bridge
//! of the browser and the MCP server
//! (`iron_host_winit::web_bridge::dispatch_semantic_action`) all end here, so
//! a screen reader, a DOM mirror and an automation client see the same rules:
//!
//! * the node must exist in the tree (restricted to the open focus scope) and
//!   must not be disabled;
//! * focus needs a focusable node; click needs a node that activates;
//! * [`SemanticAction::Expand`] on a collapsed node and
//!   [`SemanticAction::Collapse`] on an expanded one toggle it like a click;
//!   the other way round they do nothing;
//! * a virtual item (a node drawn by an owner widget) is delivered to its
//!   owner as `AccessibilityItem`;
//! * numeric ranges take steps and absolute values (also as text);
//! * editable text takes a new value and, through
//!   [`dispatch_text_selection`], a new selection;
//! * A scrolling node pages up and down
//!   ([`SemanticAction::ScrollUp`], [`SemanticAction::ScrollDown`]), and any
//!   node can be scrolled into view ([`SemanticAction::ScrollIntoView`]).
use crate::core::accessibility::{
    AccessibilityTree, AccessibilityTreeBuild, AccessibleText, SemanticAction,
};
use crate::core::interaction::{InteractionManager, WidgetHitBox};
use crate::core::keyboard::vk;
use crate::core::widget::{EventResponse, Widget, WidgetId};
use crate::js::events::{DomEvent, DomEventKind};
use crate::layout::engine::LayoutBoxes;

/// What the shared dispatcher delivers: a [`SemanticAction`], or a text
/// selection whose offsets depend on the node's text (resolved once the node
/// is known).
enum Request<'a> {
    Action(&'a SemanticAction),
    Selection(
        WidgetId,
        &'a mut dyn FnMut(&AccessibleText) -> Option<(usize, usize)>,
    ),
}

impl Request<'_> {
    fn target(&self) -> WidgetId {
        match self {
            Self::Action(action) => action.target(),
            Self::Selection(id, _) => *id,
        }
    }
}

/// Delivers `action` to the widget it targets. Returns `true` when a widget
/// handled it. Disabled nodes, focus on non-focusable nodes, clicks on roles
/// that do not activate and Expand/Collapse on a node already in that state
/// are refused. The tree is built from `root` and `boxes` (the layout of the
/// last frame) and restricted to the open focus scope (a modal dialog).
pub fn dispatch_semantic_action(
    action: &SemanticAction,
    root: &mut Box<dyn Widget>,
    manager: &mut InteractionManager,
    hits: &[WidgetHitBox],
    boxes: &LayoutBoxes,
) -> bool {
    // The widget an assistive technology (or an agent) acted on, for the
    // operation of that input (nothing while no recording is on).
    if iron_engine_runtime::conductor::operation::current() != 0 {
        iron_engine_runtime::conductor::operation::note_widget(action.target().0);
    }
    dispatch(Request::Action(action), root, manager, hits, boxes)
}

/// Moves the selection of editable text node `target`, with the same checks
/// as [`dispatch_semantic_action`]. `resolve` turns the node's text into
/// `(anchor, focus)` grapheme offsets (an adapter maps its own text positions
/// here); `None` refuses the request. The node takes keyboard focus first.
pub fn dispatch_text_selection(
    target: WidgetId,
    mut resolve: impl FnMut(&AccessibleText) -> Option<(usize, usize)>,
    root: &mut Box<dyn Widget>,
    manager: &mut InteractionManager,
    hits: &[WidgetHitBox],
    boxes: &LayoutBoxes,
) -> bool {
    dispatch(
        Request::Selection(target, &mut resolve),
        root,
        manager,
        hits,
        boxes,
    )
}

fn dispatch(
    request: Request<'_>,
    root: &mut Box<dyn Widget>,
    manager: &mut InteractionManager,
    hits: &[WidgetHitBox],
    boxes: &LayoutBoxes,
) -> bool {
    let id = request.target();
    let mut tree = AccessibilityTree::build_from_tree(root.as_ref(), boxes);
    if let Some(scope) = root.keyboard_focus_scope() {
        tree.restrict_to_scope(&scope);
    }
    let Some(node) = tree.nodes.get(&id) else {
        return false;
    };
    let action = match &request {
        Request::Action(action) => Some(*action),
        Request::Selection(..) => None,
    };
    // Any node in the tree (a disabled one, a text) may be brought
    // into sight; the views around it reveal it as they reveal the keyboard
    // focus (a virtual item, through its owner).
    if let Some(SemanticAction::ScrollIntoView(_)) = action {
        let owner = tree.virtual_owners.get(&id).copied().unwrap_or(id);
        return root.request_keyboard_reveal(owner);
    }
    if node.is_disabled {
        return false;
    }
    let focus = matches!(action, Some(SemanticAction::Focus(_)));
    if focus && !node.is_focusable {
        return false;
    }
    // Expand on a collapsed node and Collapse on an expanded one toggle it,
    // like a click; the other way round they do nothing.
    let toggles = matches!(
        (action, node.expanded),
        (Some(SemanticAction::Expand(_)), Some(false))
            | (Some(SemanticAction::Collapse(_)), Some(true))
    );
    let activates = matches!(action, Some(SemanticAction::Click(_))) || toggles;
    if activates && !node.activates() {
        return false;
    }
    let owner = tree.virtual_owners.get(&id).copied().unwrap_or(id);
    let owner_focusable = InteractionManager::focus_order(hits).contains(&owner);
    // Virtual items of an owner that cannot take focus (the
    // MDI title bar buttons) only need the owner to be visible.
    // A virtual item with a hit box of its own (the preset tiles and handles
    // of the Bézier editor) is reachable even when its owner has none.
    let own_target = owner != id && InteractionManager::visible_targets(hits).contains(&id);
    // A container that scrolls what overflows it takes no focus; its pages
    // only need the node, which a modal over it already took from the tree.
    let pages = owner == id
        && node.scroll.is_some()
        && matches!(
            action,
            Some(SemanticAction::ScrollUp(_) | SemanticAction::ScrollDown(_))
        );
    if !owner_focusable
        && !own_target
        && !pages
        && (owner == id
            || !activates
            || !InteractionManager::visible_targets(hits).contains(&owner))
    {
        return false;
    }
    let Some(r) = boxes.get(&owner).copied() else {
        return false;
    };
    if owner != id {
        if !focus && !activates {
            return false;
        }
        if owner_focusable {
            manager.set_keyboard_focus(Some(owner), root, boxes);
        }
        return root.dispatch_event_to_target(
            owner,
            &DomEvent::new(DomEventKind::AccessibilityItem {
                target: id,
                activate: activates,
            }),
            r,
        ) != EventResponse::Ignored;
    }
    let set_value = |root: &mut Box<dyn Widget>, value: String| {
        root.dispatch_event_to_target(
            id,
            &DomEvent::new(DomEventKind::AccessibilitySetValue(value)),
            r,
        ) != EventResponse::Ignored
    };
    // Numeric ranges: the new value reaches the widget as text, through the
    // same `AccessibilitySetValue` event as fields.
    if let Some(range) = node.range {
        let value = match action {
            Some(SemanticAction::Increment(_)) => Some(range.stepped(1.0)),
            Some(SemanticAction::Decrement(_)) => Some(range.stepped(-1.0)),
            Some(SemanticAction::SetNumeric(_, v)) if v.is_finite() => Some(*v),
            Some(SemanticAction::SetValue(_, v)) => {
                v.trim().parse::<f64>().ok().filter(|v| v.is_finite())
            }
            _ => None,
        };
        if let Some(value) = value {
            return set_value(root, value.to_string());
        }
    }
    let action = match request {
        Request::Action(action) => action,
        Request::Selection(_, resolve) => {
            let Some(text) = &node.text else {
                return false;
            };
            let Some((anchor, focus)) = resolve(text) else {
                return false;
            };
            manager.set_keyboard_focus(Some(id), root, boxes);
            return root.dispatch_event_to_target(
                id,
                &DomEvent::new(DomEventKind::AccessibilitySetSelection { anchor, focus }),
                r,
            ) != EventResponse::Ignored;
        }
    };
    match action {
        SemanticAction::SetValue(_, value) => {
            if node.text.as_ref().is_none_or(|text| text.readonly) {
                return false;
            }
            set_value(root, value.clone())
        }
        SemanticAction::Focus(_) => {
            // Already focused: `set_keyboard_focus` does no work.
            manager.set_keyboard_focus(Some(id), root, boxes);
            true
        }
        // A page of a scrolling node, as the keyboard pages it
        // (Page Up / Page Down reach the node itself).
        SemanticAction::ScrollUp(_) | SemanticAction::ScrollDown(_) => {
            let Some(scroll) = node.scroll else {
                return false;
            };
            let down = matches!(action, SemanticAction::ScrollDown(_));
            if (down && !scroll.can_scroll_forward()) || (!down && !scroll.can_scroll_back()) {
                return false;
            }
            let page = DomEvent::new(DomEventKind::KeyDown {
                key_code: if down { vk::PageDown } else { vk::PageUp },
                shift: false,
                ctrl: false,
                alt: false,
            });
            root.dispatch_event_to_target(id, &page, r) != EventResponse::Ignored
        }
        _ if activates => {
            // The node's own middle (see `activation_point`).
            let (x, y) = node.activation_point(r);
            root.dispatch_event_to_target(id, &DomEvent::click(x, y), r) != EventResponse::Ignored
        }
        _ => false,
    }
}
