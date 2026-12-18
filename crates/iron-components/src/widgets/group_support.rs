//! Code shared by groups of items with a single focus stop:
//! `Md3SegmentedButton` and `Md3ButtonGroup` share focus, hover, press,
//! keyboard and the group's accessible node; `Md3RadioGroup` and the grouped
//! `Md3RadioButton` share arrow navigation.

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::widget::{EventResponse, WidgetId};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use md3_design::app_style::InteractionState;

use super::expressive_support::{
    is_activation_key, key_code, InteractionFlags, KEY_DOWN, KEY_END, KEY_HOME, KEY_LEFT,
    KEY_RIGHT, KEY_UP,
};

/// Focus, hover and press of a horizontal group of items with a single
/// focus stop: left/right arrows (wrapping) and Home/End move focus, Enter and
/// Space activate the focused item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct GroupFocus {
    pub focus_index: usize,
    pub focused: bool,
    pub hovered: Option<usize>,
    pub pressed: Option<usize>,
    /// In RTL, Left advances and Right goes back (the component updates it in layout).
    pub rtl: bool,
}

/// Result of [`GroupFocus::handle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupEvent {
    /// Event handled (or ignored) with focus/pointer state only.
    Done(EventResponse),
    /// The user activated the item: the component applies the selection.
    Activate(usize),
}

impl GroupFocus {
    /// Hover, press and focus of item `index`.
    pub fn flags(&self, index: usize) -> InteractionFlags {
        InteractionFlags {
            hovered: self.hovered == Some(index),
            pressed: self.pressed == Some(index),
            focused: self.focused && self.focus_index == index,
        }
    }

    /// The interaction state the style of item `index` follows, over `base`
    /// (its selected state).
    pub fn item_state(
        &self,
        index: usize,
        disabled: bool,
        base: InteractionState,
    ) -> InteractionState {
        self.flags(index).interaction(disabled, base)
    }

    /// The item that is pressed, hovered or shows the focus; none in a
    /// disabled group.
    pub fn hot(&self, disabled: bool) -> Option<usize> {
        if disabled {
            return None;
        }
        let focus = InteractionFlags {
            focused: self.focused,
            ..InteractionFlags::default()
        }
        .focus_shown();
        self.pressed
            .or(self.hovered)
            .or(focus.then_some(self.focus_index))
    }

    /// `hit` is the item under the pointer, `ids` the virtual IDs of the items and
    /// `count` how many items exist.
    pub fn handle(
        &mut self,
        event: &DomEvent,
        hit: Option<usize>,
        ids: &[WidgetId],
        count: usize,
        disabled: bool,
    ) -> GroupEvent {
        use GroupEvent::{Activate, Done};
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                return Done(EventResponse::Handled);
            }
            _ if disabled => return Done(EventResponse::Ignored),
            DomEventKind::Focus => {
                self.focused = true;
                return Done(EventResponse::Handled);
            }
            _ => {}
        }
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, hit);
                Done(if previous != hit {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                })
            }
            DomEventKind::PointerLeave => Done(if self.hovered.take().is_some() {
                EventResponse::Handled
            } else {
                EventResponse::Ignored
            }),
            DomEventKind::PointerDown { .. } if hit.is_some() => {
                self.pressed = hit;
                Done(EventResponse::Consumed)
            }
            DomEventKind::PointerUp { .. } if self.pressed.is_some() => {
                self.pressed = None;
                Done(EventResponse::Consumed)
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                Done(EventResponse::Handled)
            }
            DomEventKind::Click => match hit {
                Some(i) => Activate(i),
                None => Done(EventResponse::Ignored),
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                match ids.iter().position(|id| *id == target) {
                    Some(i) if activate => Activate(i),
                    Some(i) => {
                        self.focus_index = i;
                        Done(EventResponse::Handled)
                    }
                    None => Done(EventResponse::Ignored),
                }
            }
            _ if is_activation_key(event) => Activate(self.focus_index),
            _ => {
                let n = count.max(1);
                let (next_key, prev_key) = if self.rtl {
                    (KEY_LEFT, KEY_RIGHT)
                } else {
                    (KEY_RIGHT, KEY_LEFT)
                };
                self.focus_index = match key_code(event) {
                    Some(key) if key == next_key => (self.focus_index + 1) % n,
                    Some(key) if key == prev_key => (self.focus_index + n - 1) % n,
                    Some(KEY_HOME) => 0,
                    Some(KEY_END) => n - 1,
                    _ => return Done(EventResponse::Ignored),
                };
                Done(EventResponse::Consumed)
            }
        }
    }

    /// Accessible node of the group: the focused item is the active descendant. The
    /// component still sets `focusable`.
    pub fn root_node(
        &self,
        id: WidgetId,
        role: AccessibilityRole,
        rect: LayoutRect,
        name: &str,
        disabled: bool,
        ids: &[WidgetId],
    ) -> AccessibleNode {
        let mut node = AccessibleNode::new(id, role, rect)
            .with_label(name.to_owned())
            .with_focused(self.focused && !disabled)
            .with_disabled(disabled);
        node.active_descendant = ids.get(self.focus_index).copied();
        node
    }
}

/// Target of the radio keys from `current` among `count` options:
/// Down next and Up previous (wrapping, skipping disabled ones);
/// Right/Left follow the same rule in LTR and are mirrored in RTL
/// (`rtl`). Home/End the first/last enabled one. `None` for another key
/// or with no enabled option.
pub(crate) fn radio_roving_target(
    event: &DomEvent,
    current: usize,
    count: usize,
    rtl: bool,
    enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let step = |from: usize, forward: bool| {
        let mut i = from;
        for _ in 0..count {
            i = if forward {
                (i + 1) % count
            } else {
                (i + count - 1) % count
            };
            if enabled(i) {
                return Some(i);
            }
        }
        None
    };
    match key_code(event)? {
        KEY_DOWN => step(current.min(count - 1), true),
        KEY_UP => step(current.min(count - 1), false),
        KEY_RIGHT => step(current.min(count - 1), !rtl),
        KEY_LEFT => step(current.min(count - 1), rtl),
        KEY_HOME => step(count - 1, true),
        KEY_END => step(0, false),
        _ => None,
    }
}
