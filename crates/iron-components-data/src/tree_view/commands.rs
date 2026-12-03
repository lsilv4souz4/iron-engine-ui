//! Commands of the `Md3TreeView`: expand, focus, activation and keyboard.

use super::*;

impl Md3TreeView {
    pub(super) fn scroll_offset(&self) -> f64 {
        self.list().map_or(0.0, VirtualList::scroll_offset)
    }

    // ---------------------------------------------------------- commands

    /// Expands or collapses visible row `index` (like the user: calls
    /// `on_expand` and writes to the `with_expanded` signal).
    pub fn expand(&mut self, index: usize, open: bool) -> bool {
        let Some(node) = self.visible_node(index) else {
            return false;
        };
        let changed = self.set_node_expanded(node, open);
        if changed {
            self.after_nodes_changed(&[node]);
            self.notify_expand(&[(node, open)]);
        }
        changed
    }

    /// Reloads the visible list after the provider changed.
    pub fn refresh(&mut self) {
        // The provider was told it changed: drop cached sibling orders so
        // content edits with unchanged ids are re-sorted.
        self.shared.borrow_mut().sorted.clear();
        // Nodes the provider no longer lists lose their selection,
        // expansion and marks. Nothing pruned: no signal, no callback.
        let (dropped, expanded_changed) = self.shared.borrow_mut().prune_gone();
        self.after_structure_change();
        if expanded_changed {
            if let Some(bind) = &self.expanded_bind {
                bind.write(self.expanded());
            }
        }
        if let Some(cb) = self.on_select.clone() {
            for node in dropped {
                cb(node, false);
            }
        }
    }

    /// Moves focus to visible row `index` and reveals it.
    pub fn focus_row(&mut self, index: usize) {
        if index >= self.visible_len() {
            return;
        }
        self.shared.borrow_mut().focus = index;
        if let Some(list) = self.list_mut() {
            list.focus_item(index);
        }
    }

    pub(super) fn set_node_expanded(&mut self, node: NodeId, open: bool) -> bool {
        let reduced = self.reduced;
        self.shared.borrow_mut().set_expanded(node, open, reduced)
    }

    pub(super) fn apply_expanded(&mut self, nodes: &[NodeId]) {
        {
            let mut s = self.shared.borrow_mut();
            s.expanded = nodes.iter().copied().collect();
            s.chevrons.clear();
        }
        self.after_structure_change();
    }

    pub(super) fn after_structure_change(&mut self) {
        self.shared.borrow_mut().refresh();
        if let Some(list) = self.list_mut() {
            list.invalidate();
        }
    }

    /// [`after_structure_change`](Self::after_structure_change)
    /// when only `nodes` opened, closed or got their children: only the
    /// rows under them are listed again.
    pub(super) fn after_nodes_changed(&mut self, nodes: &[NodeId]) {
        self.shared.borrow_mut().refresh_nodes(nodes);
        if let Some(list) = self.list_mut() {
            list.invalidate();
        }
    }

    pub(super) fn notify_expand(&self, changes: &[(NodeId, bool)]) {
        if let Some(bind) = &self.expanded_bind {
            bind.write(self.expanded());
        }
        if let Some(cb) = self.on_expand.clone() {
            for (node, open) in changes {
                cb(*node, *open);
            }
        }
    }

    pub(super) fn move_focus(&mut self, index: usize) -> EventResponse {
        self.focus_row(index);
        EventResponse::Consumed
    }

    pub(super) fn activate(&mut self, index: usize) -> EventResponse {
        let Some(node) = self.visible_node(index) else {
            return EventResponse::Ignored;
        };
        if self.shared.borrow().provider.is_disabled(node) {
            return EventResponse::Ignored;
        }
        match self.on_activate.clone() {
            Some(cb) => cb(node),
            None => {
                let open = !self.is_expanded(node);
                self.expand(index, open);
            }
        }
        EventResponse::Consumed
    }

    /// Space: checkbox, or selection by mode.
    pub(super) fn toggle(&mut self, index: usize) -> EventResponse {
        let (checkboxes, selection) = {
            let s = self.shared.borrow();
            (s.checkboxes, s.selection)
        };
        if checkboxes {
            let changed = self.shared.borrow_mut().toggle_check(index);
            if let (Some((node, state)), Some(cb)) = (changed, self.on_check.clone()) {
                cb(node, state);
            }
            return EventResponse::Consumed;
        }
        if selection == TreeSelection::None {
            return EventResponse::Ignored;
        }
        self.select(index, selection);
        EventResponse::Consumed
    }

    pub(super) fn select(&mut self, index: usize, mode: TreeSelection) {
        let mut events = Vec::new();
        {
            let mut s = self.shared.borrow_mut();
            let Some(node) = s.rows.get(index).map(|r| r.id) else {
                return;
            };
            if s.provider.is_disabled(node) {
                return;
            }
            match mode {
                TreeSelection::None => return,
                TreeSelection::Single => {
                    if s.selected.contains(&node) {
                        return;
                    }
                    for old in s.selected.drain() {
                        events.push((old, false));
                    }
                    s.selected.insert(node);
                    events.push((node, true));
                }
                TreeSelection::Multi => {
                    if s.selected.remove(&node) {
                        events.push((node, false));
                    } else {
                        s.selected.insert(node);
                        events.push((node, true));
                    }
                }
            }
        }
        if let Some(cb) = self.on_select.clone() {
            for (node, on) in events {
                cb(node, on);
            }
        }
    }

    pub(super) fn expand_siblings(&mut self) -> EventResponse {
        let siblings: Vec<NodeId> = {
            let s = self.shared.borrow();
            if s.rows.get(s.focus).is_none() {
                return EventResponse::Ignored;
            }
            let siblings: Vec<NodeId> = s
                .rows
                .siblings_of(s.focus)
                .into_iter()
                .filter_map(|i| s.rows.get(i))
                .filter(|r| r.branch && !s.expanded.contains(&r.id))
                .map(|r| r.id)
                .collect();
            siblings
        };
        let mut changes = Vec::new();
        for node in siblings {
            if self.set_node_expanded(node, true) {
                changes.push((node, true));
            }
        }
        if !changes.is_empty() {
            let nodes: Vec<NodeId> = changes.iter().map(|(n, _)| *n).collect();
            self.after_nodes_changed(&nodes);
            self.notify_expand(&changes);
        }
        EventResponse::Consumed
    }

    /// Key without modifiers (the keyboard move falls back to it).
    pub(super) fn handle_key(&mut self, key: KeyCode) -> EventResponse {
        self.handle_key_ctrl(key, false)
    }

    /// Ctrl+A in a multi selection: selects every enabled visible node,
    /// replacing the selection (as the grid does). Ignored otherwise.
    pub(super) fn select_all(&mut self) -> EventResponse {
        let (target, old) = {
            let s = self.shared.borrow();
            if s.selection != TreeSelection::Multi {
                return EventResponse::Ignored;
            }
            let target: HashSet<NodeId> = s
                .rows
                .iter()
                .map(|r| r.id)
                .filter(|n| !s.provider.is_disabled(*n))
                .collect();
            (target, s.selected.clone())
        };
        let mut events = Vec::new();
        for node in old.difference(&target) {
            events.push((*node, false));
        }
        for node in target.difference(&old) {
            events.push((*node, true));
        }
        self.shared.borrow_mut().selected = target;
        if let Some(cb) = self.on_select.clone() {
            for (node, on) in events {
                cb(node, on);
            }
        }
        EventResponse::Consumed
    }

    /// Key with the Ctrl state of the event.
    pub(super) fn handle_key_ctrl(&mut self, key: KeyCode, ctrl: bool) -> EventResponse {
        let (len, focus, row, expanded) = {
            let s = self.shared.borrow();
            let row = s.rows.get(s.focus);
            let expanded = row.is_some_and(|r| s.expanded.contains(&r.id));
            (s.rows.len(), s.focus, row, expanded)
        };
        let Some(row) = row else {
            return EventResponse::Ignored;
        };
        let page = (self.bounds.height / self.row_height.max(1.0)).max(1.0) as usize;
        match key {
            KeyCode::ArrowDown if focus + 1 < len => self.move_focus(focus + 1),
            KeyCode::ArrowUp if focus > 0 => self.move_focus(focus - 1),
            KeyCode::ArrowDown | KeyCode::ArrowUp => EventResponse::Consumed,
            KeyCode::Home => self.move_focus(0),
            KeyCode::End => self.move_focus(len.saturating_sub(1)),
            KeyCode::PageDown => self.move_focus((focus + page).min(len.saturating_sub(1))),
            KeyCode::PageUp => self.move_focus(focus.saturating_sub(page)),
            KeyCode::ArrowRight => {
                if !row.branch {
                    return EventResponse::Consumed;
                }
                if !expanded {
                    self.expand(focus, true);
                    return EventResponse::Consumed;
                }
                let first_child = self
                    .shared
                    .borrow()
                    .rows
                    .get(focus + 1)
                    .is_some_and(|r| r.level == row.level + 1);
                if first_child {
                    self.move_focus(focus + 1)
                } else {
                    EventResponse::Consumed
                }
            }
            KeyCode::ArrowLeft => {
                let parent = self.shared.borrow().rows.parent_of(focus);
                if row.branch && expanded {
                    self.expand(focus, false);
                    EventResponse::Consumed
                } else if let Some(parent) = parent {
                    self.move_focus(parent)
                } else {
                    EventResponse::Consumed
                }
            }
            KeyCode::A if ctrl => self.select_all(),
            KeyCode::Enter => self.activate(focus),
            KeyCode::Space => self.toggle(focus),
            _ => EventResponse::Ignored,
        }
    }

    /// Type-ahead over the visible rows' labels.
    pub(super) fn type_ahead(&mut self, c: char) -> EventResponse {
        self.type_ahead
            .push(c, iron_engine_core::time::Instant::now());
        let found = {
            let s = self.shared.borrow();
            self.type_ahead.find_map(s.rows.len(), s.focus, |i| {
                s.rows
                    .get(i)
                    .filter(|r| !s.provider.is_disabled(r.id))
                    .map(|r| s.provider.label(r.id))
            })
        };
        match found {
            Some(i) => self.move_focus(i),
            None => EventResponse::Handled,
        }
    }
}
