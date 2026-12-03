//! # HTML5 Popover & Top-Layer API
//!
//! Top-Layer stack management for `<dialog>`, popovers, menus and floating windows,
//! rendered on a higher z plane without being clipped by parent container overflow.

use std::collections::VecDeque;

/// Element identifier in the Top-Layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TopLayerId(pub u64);

/// Kind of element in the Top-Layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopLayerKind {
    ModalDialog,
    PopoverAuto,
    PopoverManual,
    DropdownSelect,
    Tooltip,
    InternalWindow,
}

/// Item in the Top-Layer stack.
#[derive(Debug, Clone, PartialEq)]
pub struct TopLayerEntry {
    pub id: TopLayerId,
    pub kind: TopLayerKind,
    pub has_backdrop: bool,
}

/// Top-Layer stack manager.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TopLayerManager {
    stack: VecDeque<TopLayerEntry>,
    next_id: u64,
}

impl TopLayerManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Promotes an element to the Top-Layer (showModal / showPopover).
    pub fn push(&mut self, kind: TopLayerKind, has_backdrop: bool) -> TopLayerId {
        self.next_id += 1;
        let id = TopLayerId(self.next_id);
        self.stack.push_back(TopLayerEntry {
            id,
            kind,
            has_backdrop,
        });
        id
    }

    /// Closes the specified element in the Top-Layer.
    pub fn remove(&mut self, id: TopLayerId) {
        self.stack.retain(|item| item.id != id);
    }

    /// Performs light dismiss (closing auto popovers when clicking outside).
    pub fn light_dismiss_all_auto(&mut self) {
        self.stack
            .retain(|item| item.kind != TopLayerKind::PopoverAuto);
    }

    /// Returns the active element at the top of the stack.
    pub fn top(&self) -> Option<&TopLayerEntry> {
        self.stack.back()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    pub fn len(&self) -> usize {
        self.stack.len()
    }
}
