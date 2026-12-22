//! Shared state implementation: flattening, expansion, checking and loading.

use super::*;

impl TreeShared {
    pub(crate) fn new(provider: Box<dyn TreeProvider>, metrics: UiMetrics) -> Self {
        Self {
            provider,
            rows: RowStore::default(),
            expanded: HashSet::default(),
            loaded: HashMap::default(),
            pending: HashMap::new(),
            notify: Arc::new(ReplyNotify::default()),
            seen: HashSet::default(),
            selected: HashSet::new(),
            checks: HashMap::new(),
            chevrons: HashMap::new(),
            motion: md3_design::MotionTokens::default(),
            checkboxes: false,
            guides: false,
            selection: TreeSelection::None,
            focus: 0,
            focused: false,
            hovered: None,
            item_style: iron_controls::widget_kit::style::StyleOverride::NONE,
            rows_fade: iron_controls::widget_kit::state_fade::ItemFade::default(),
            spinner: 0.0,
            indent: metrics.components().tree_indent,
            metrics,
            sibling_sort: None,
            filter: None,
            sorted: HashMap::new(),
            sort_micros: 0,
            loading_rows: 0,
        }
    }

    /// The row the keyboard is on while the focus shows.
    fn current_row(&self) -> Option<NodeId> {
        if !self.focused || !iron_engine_core::core::interaction::focus_visible() {
            return None;
        }
        self.rows.get(self.focus).map(|row| row.id)
    }

    /// The interaction state the style of the row of `node` follows.
    pub(crate) fn row_state(&self, node: NodeId) -> md3_design::app_style::InteractionState {
        crate::virtual_widgets::item_state(
            md3_design::app_style::InteractionState::REST.selected(self.selected.contains(&node)),
            self.provider.is_disabled(node),
            self.hovered == Some(node),
            self.current_row() == Some(node),
        )
    }

    /// The row the style change follows: the hovered one, else the
    /// keyboard-current one.
    pub(crate) fn hot_row(&self) -> Option<(NodeId, md3_design::app_style::InteractionState)> {
        let node = self.hovered.or_else(|| self.current_row())?;
        Some((node, self.row_state(node)))
    }

    /// Siblings in display order (sorted and cached when a sibling sort is
    /// set; values are read once per sibling).
    pub(super) fn ordered(&mut self, parent: Option<NodeId>, ids: Vec<NodeId>) -> Vec<NodeId> {
        let Some((column, direction)) = self.sibling_sort.clone() else {
            return ids;
        };
        if let Some(cached) = self.sorted.get(&parent) {
            if cached.input == ids {
                return cached.output.clone();
            }
        }
        let start = iron_engine_core::time::Instant::now();
        let input = ids.clone();
        let mut keyed: Vec<(CellValue, NodeId)> = ids
            .into_iter()
            .map(|id| {
                let value = match &column {
                    Some(c) => self.provider.cell(id, c),
                    None => CellValue::Text(self.provider.label(id)),
                };
                (value, id)
            })
            .collect();
        keyed.sort_by(|(a, _), (b, _)| {
            let o = a.compare(b);
            let empty = matches!(a, CellValue::Empty) || matches!(b, CellValue::Empty);
            if direction == SortDirection::Descending && !empty {
                o.reverse()
            } else {
                o
            }
        });
        let out: Vec<NodeId> = keyed.into_iter().map(|(_, id)| id).collect();
        self.sort_micros += start.elapsed().as_micros() as u64;
        self.sorted.insert(
            parent,
            SortedSiblings {
                input,
                output: out.clone(),
            },
        );
        out
    }

    /// Sets the sibling order and rebuilds the visible rows.
    pub(crate) fn set_sibling_sort(&mut self, sort: Option<SiblingSort>) {
        self.sibling_sort = sort;
        self.sorted.clear();
        self.refresh();
    }

    /// Call from `layout` with `ctx.motion`: the chevron springs take the
    /// spring of the theme (and of a `ThemeScope`).
    pub(crate) fn set_motion(&mut self, motion: &md3_design::MotionTokens) {
        if self.motion != *motion {
            self.motion = *motion;
            for spring in self.chevrons.values_mut() {
                spring.set_motion(motion);
            }
        }
    }

    /// Whether `node` is shown open: expanded by the user or, under a
    /// filter, an ancestor of a match the user did not close.
    pub(crate) fn is_open(&self, node: NodeId) -> bool {
        match &self.filter {
            Some(f) if f.opened.contains(&node) => !f.closed.contains(&node),
            Some(_) => false,
            None => self.expanded.contains(&node),
        }
    }

    /// Whether `node` lists as a branch: under a filter, only the ancestors
    /// of a match have children to show.
    fn listed_branch(&self, node: NodeId) -> bool {
        match &self.filter {
            Some(f) => f.opened.contains(&node),
            None => self.is_branch(node),
        }
    }

    /// Keeps the nodes a filter lists (all of them without one).
    fn keep_shown(&self, mut ids: Vec<NodeId>) -> Vec<NodeId> {
        if let Some(f) = &self.filter {
            ids.retain(|id| f.shown.contains(id));
        }
        ids
    }

    /// Expands or collapses `node`, starting its chevron spring. Under a
    /// filter only the shown ancestors open and close, and the user's own
    /// expansion is left as it was.
    pub(crate) fn set_expanded(&mut self, node: NodeId, open: bool, reduced: bool) -> bool {
        if open && !self.listed_branch(node) {
            return false;
        }
        let changed = match self.filter.as_mut() {
            Some(f) if f.opened.contains(&node) => {
                if open {
                    f.closed.remove(&node)
                } else {
                    f.closed.insert(node)
                }
            }
            Some(_) => false,
            None if open => self.expanded.insert(node),
            None => self.expanded.remove(&node),
        };
        if changed {
            let from = if open { 0.0 } else { 1.0 };
            let motion = self.motion;
            let spring = self.chevrons.entry(node).or_insert_with(|| {
                let mut spring =
                    ExpressiveSpring::new(from, SpringPreset::FastSpatial, CHEVRON_REST);
                spring.set_motion(&motion);
                spring
            });
            spring.set_reduced_motion(reduced);
            spring.set_target(if open { 1.0 } else { 0.0 });
            if !spring.is_active() {
                self.chevrons.remove(&node);
            }
        }
        changed
    }

    /// `tick_motion` and the reply poll would do nothing: no chevron
    /// spring, no visible spinner, no reply waiting to be taken.
    pub(crate) fn motion_idle(&self, reduced: bool) -> bool {
        self.chevrons.is_empty()
            && (reduced || !self.loading_any())
            && !self.notify.ready.load(Ordering::Acquire)
    }

    /// Advances chevron springs and the spinner. `true` while animating.
    pub(crate) fn tick_motion(&mut self, dt: f32, reduced: bool) -> bool {
        let mut moving = false;
        for spring in self.chevrons.values_mut() {
            moving |= spring.tick(dt) || spring.is_active();
        }
        let had = !self.chevrons.is_empty();
        self.chevrons.retain(|_, spring| spring.is_active());
        // The settling frame still reports activity (final angle drawn).
        let mut active = moving || had;
        // The spinner is an animation while visible; with reduced motion
        // it is static and the owner sleeps until the reply wakes it.
        if self.loading_any() && !reduced {
            self.spinner =
                (self.spinner + dt * std::f32::consts::TAU * 1.2) % std::f32::consts::TAU;
            active = true;
        }
        active
    }

    pub(crate) fn effective_children(&self, node: NodeId) -> ChildState {
        match self.loaded.get(&node) {
            Some(children) => ChildState::Loaded(children.clone()),
            None => self.provider.children(node),
        }
    }

    pub(crate) fn is_branch(&self, node: NodeId) -> bool {
        match self.loaded.get(&node) {
            Some(children) => !children.is_empty(),
            None => self.provider.has_children(node),
        }
    }

    /// Rebuilds the visible rows; returns the expanded nodes to request.
    pub(super) fn flatten(&mut self) -> Vec<NodeId> {
        let mut store = std::mem::take(&mut self.rows);
        // The rows leaving the list stay seen.
        self.seen.extend(store.iter().map(|row| row.id));
        store.clear();
        self.loading_rows = 0;
        let roots: Vec<NodeId> = (0..self.provider.root_count())
            .map(|i| self.provider.root(i))
            .collect();
        let roots = self.ordered(None, roots);
        let roots = self.keep_shown(roots);
        let frame = StackFrame {
            ids: roots,
            next: 0,
            level: 1,
        };
        let requests = self.walk(frame, &mut Vec::new(), &mut |row| store.push(row));
        self.rows = store;
        requests
    }

    /// Lists `frame` depth first into `sink`. `path` holds the opened nodes
    /// above it (root first) and comes back as it went in. Returns the
    /// expanded nodes to request.
    fn walk(
        &mut self,
        frame: StackFrame,
        path: &mut Vec<NodeId>,
        sink: &mut dyn FnMut(FlatRow),
    ) -> Vec<NodeId> {
        let mut requests = Vec::new();
        let mut stack = vec![frame];
        while let Some(frame) = stack.last_mut() {
            let Some(&id) = frame.ids.get(frame.next) else {
                stack.pop();
                // Every frame above the first was opened by a node of `path`.
                if !stack.is_empty() {
                    path.pop();
                }
                continue;
            };
            frame.next += 1;
            let (pos, size, level) = (frame.next, frame.ids.len(), frame.level);
            let branch = self.listed_branch(id);
            let mut loading = false;
            let mut descend = None;
            // A node already on its own path (a cycle from the provider) or
            // past the depth cap is listed but its children are not opened.
            let may_open = level < MAX_TREE_DEPTH && !path.contains(&id);
            if branch && may_open && self.is_open(id) {
                if self.pending.contains_key(&id) {
                    loading = true;
                } else {
                    match self.effective_children(id) {
                        ChildState::Loaded(children) => {
                            let children = self.ordered(Some(id), children);
                            let children = self.keep_shown(children);
                            if !children.is_empty() {
                                descend = Some(children);
                            }
                        }
                        ChildState::Loading => loading = true,
                        ChildState::Unloaded => {
                            loading = true;
                            requests.push(id);
                        }
                    }
                }
            }
            self.loading_rows += usize::from(loading);
            sink(FlatRow {
                id,
                level,
                pos,
                size,
                branch,
                loading,
            });
            if let Some(ids) = descend {
                path.push(id);
                stack.push(StackFrame {
                    ids,
                    next: 0,
                    level: level + 1,
                });
            }
        }
        requests
    }

    /// Lists again only the row of `node` and the rows under it
    /// (it opened, closed or got its children), by the rules of
    /// [`flatten`](Self::flatten). Returns the nodes to request, or `None`
    /// when only a full rebuild is exact (a node listed twice).
    fn reflow_node(&mut self, node: NodeId) -> Option<Vec<NodeId>> {
        if self.rows.duplicates() > 0 {
            return None;
        }
        let Some(r) = self.rows.position(node) else {
            // Not visible (under a closed folder): nothing to list.
            return Some(Vec::new());
        };
        let row = self.rows.get(r)?;
        let end = self.rows.subtree_end(r);
        let mut path = Vec::new();
        let mut at = self.rows.parent_of(r);
        while let Some(p) = at {
            path.push(self.rows.get(p)?.id);
            at = self.rows.parent_of(p);
        }
        path.reverse();
        let focused = (self.focus > r && self.focus < end)
            .then(|| self.rows.get(self.focus).map(|f| f.id))
            .flatten();
        let old_loading = self
            .rows
            .iter_from(r)
            .take(end - r)
            .filter(|(_, x)| x.loading)
            .count();
        self.loading_rows = self.loading_rows.saturating_sub(old_loading);
        let mut fresh = Vec::new();
        let frame = StackFrame {
            ids: vec![node],
            next: 0,
            level: row.level,
        };
        let requests = self.walk(frame, &mut path, &mut |x| fresh.push(x));
        // Its place among its siblings is not this one-node frame's.
        if let Some(first) = fresh.first_mut() {
            first.pos = row.pos;
            first.size = row.size;
        }
        let added = fresh.len();
        let left = self.rows.splice(r, end - r, fresh);
        self.seen.extend(left.iter().map(|x| x.id));
        if self.rows.duplicates() > 0 {
            return None;
        }
        if self.focus >= end {
            self.focus = self.focus - (end - r) + added;
        } else if self.focus > r {
            self.focus = focused.and_then(|f| self.rows.position(f)).unwrap_or(r);
        }
        Some(requests)
    }

    /// [`refresh`](Self::refresh) when only `nodes` opened, closed
    /// or got their children: the cost is the rows under them, not the
    /// whole tree. Falls back to the full rebuild when that is the only
    /// exact one.
    pub(crate) fn refresh_nodes(&mut self, nodes: &[NodeId]) {
        self.sort_micros = 0;
        let mut changed: Vec<NodeId> = nodes.to_vec();
        let mut rounds = 0;
        loop {
            let mut requests = Vec::new();
            for node in changed.drain(..) {
                match self.reflow_node(node) {
                    Some(more) => requests.extend(more),
                    None => {
                        self.refresh();
                        return;
                    }
                }
            }
            if requests.is_empty() {
                break;
            }
            self.issue(requests);
            if rounds >= MAX_SYNC_ROUNDS {
                break;
            }
            rounds += 1;
            changed = self.poll_nodes();
            if changed.is_empty() {
                break;
            }
        }
    }

    /// Drops selection, expansion and marks of nodes the provider no longer
    /// lists. Walks the known tree from the roots through loaded
    /// children; a node seen before that the walk no longer reaches is gone.
    /// Returns the selected nodes dropped (ascending) and whether the
    /// expansion set changed. Costs O(loaded nodes), only on an explicit
    /// refresh, and only while some selection, expansion or mark exists.
    pub(crate) fn prune_gone(&mut self) -> (Vec<NodeId>, bool) {
        if self.selected.is_empty()
            && self.expanded.is_empty()
            && self.checks.is_empty()
            && self.chevrons.is_empty()
        {
            self.seen.clear();
            return (Vec::new(), false);
        }
        let mut present = HashSet::default();
        let mut stack: Vec<NodeId> = (0..self.provider.root_count())
            .map(|i| self.provider.root(i))
            .collect();
        while let Some(node) = stack.pop() {
            if !present.insert(node) {
                continue;
            }
            if let ChildState::Loaded(children) = self.effective_children(node) {
                stack.extend(children);
            }
        }
        // Seen = `seen` plus the rows listed now. Only a node with a
        // selection, expansion or mark can be dropped, so only those are
        // looked up (the rows are not walked).
        let previous = std::mem::replace(&mut self.seen, present);
        let rows = &self.rows;
        let present = &self.seen;
        let gone: HashSet<NodeId> = self
            .selected
            .iter()
            .chain(&self.expanded)
            .chain(self.checks.keys())
            .chain(self.chevrons.keys())
            .filter(|id| !present.contains(*id) && (previous.contains(*id) || rows.contains(**id)))
            .copied()
            .collect();
        if gone.is_empty() {
            return (Vec::new(), false);
        }
        let mut dropped: Vec<NodeId> = self
            .selected
            .iter()
            .filter(|id| gone.contains(id))
            .copied()
            .collect();
        dropped.sort_unstable();
        self.selected.retain(|id| !gone.contains(id));
        let before = self.expanded.len();
        self.expanded.retain(|id| !gone.contains(id));
        let expanded_changed = self.expanded.len() != before;
        self.checks.retain(|id, _| !gone.contains(id));
        self.chevrons.retain(|id, _| !gone.contains(id));
        (dropped, expanded_changed)
    }

    pub(super) fn issue(&mut self, requests: Vec<NodeId>) {
        for node in requests {
            let (tx, rx) = Reply::channel();
            rx.set_waker(std::task::Waker::from(self.notify.clone()));
            self.pending.insert(node, rx);
            self.provider.request_children(node, tx);
        }
    }

    /// Takes the answered requests. `true` when the visible tree changed.
    pub(crate) fn poll(&mut self) -> bool {
        !self.poll_nodes().is_empty()
    }

    /// [`poll`](Self::poll), naming the nodes whose rows changed.
    pub(crate) fn poll_nodes(&mut self) -> Vec<NodeId> {
        let mut changed = Vec::new();
        let nodes: Vec<NodeId> = self.pending.keys().copied().collect();
        for node in nodes {
            let answer = self.pending.get(&node).and_then(Reply::try_take);
            match answer {
                None => {}
                Some(Ok(children)) => {
                    self.pending.remove(&node);
                    self.provider.children_loaded(node, &children);
                    let inherited = self.check_state(node);
                    if inherited != CheckState::Indeterminate {
                        for child in &children {
                            self.set_check(*child, inherited);
                        }
                    }
                    self.loaded.insert(node, children);
                    self.sorted.remove(&Some(node));
                    changed.push(node);
                }
                Some(Err(_)) => {
                    self.pending.remove(&node);
                    self.expanded.remove(&node);
                    changed.push(node);
                }
            }
        }
        // Nodes the provider itself reported as loading.
        if self.loading_rows > 0 {
            for row in self.rows.iter() {
                if row.loading
                    && !self.pending.contains_key(&row.id)
                    && self.provider.children(row.id) != ChildState::Loading
                    && !changed.contains(&row.id)
                {
                    changed.push(row.id);
                }
            }
        }
        changed
    }

    pub(crate) fn refresh(&mut self) {
        self.sort_micros = 0;
        let focus_chain = self.focus_chain();
        let mut rounds = 0;
        loop {
            let requests = self.flatten();
            if requests.is_empty() {
                break;
            }
            // Requests shown as loading are always sent; past the cap the
            // answers are taken by a later poll.
            self.issue(requests);
            if rounds >= MAX_SYNC_ROUNDS {
                break;
            }
            rounds += 1;
            if !self.poll() {
                break;
            }
        }
        let restored = focus_chain.iter().find_map(|id| self.rows.position(*id));
        self.focus = restored.unwrap_or(self.focus.min(self.rows.len().saturating_sub(1)));
    }

    /// Focused node and its ancestors, nearest first.
    pub(super) fn focus_chain(&self) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut at = Some(self.focus);
        while let Some(i) = at {
            let Some(row) = self.rows.get(i) else {
                break;
            };
            chain.push(row.id);
            at = self.rows.parent_of(i);
        }
        chain
    }

    pub(crate) fn loading_any(&self) -> bool {
        !self.pending.is_empty() || self.loading_rows > 0
    }

    pub(crate) fn check_state(&self, node: NodeId) -> CheckState {
        self.checks.get(&node).copied().unwrap_or_default()
    }

    pub(super) fn set_check(&mut self, node: NodeId, state: CheckState) {
        if state == CheckState::Unchecked {
            self.checks.remove(&node);
        } else {
            self.checks.insert(node, state);
        }
    }

    /// Toggles the checkbox of `row`: down to every loaded descendant, then
    /// up the ancestors (tri-state).
    pub(crate) fn toggle_check(&mut self, row: usize) -> Option<(NodeId, CheckState)> {
        let flat = self.rows.get(row)?;
        if self.provider.is_disabled(flat.id) {
            return None;
        }
        let new = if self.check_state(flat.id) == CheckState::Checked {
            CheckState::Unchecked
        } else {
            CheckState::Checked
        };
        // `seen` stops a cycle in the provider's children.
        let mut seen = HashSet::new();
        let mut stack = vec![flat.id];
        while let Some(node) = stack.pop() {
            if !seen.insert(node) {
                continue;
            }
            self.set_check(node, new);
            if let ChildState::Loaded(children) = self.effective_children(node) {
                stack.extend(children);
            }
        }
        let mut parent = self.rows.parent_of(row);
        while let Some(p) = parent {
            let Some(prow) = self.rows.get(p) else {
                break;
            };
            if let ChildState::Loaded(children) = self.effective_children(prow.id) {
                let state = aggregate(children.iter().map(|c| self.check_state(*c)));
                self.set_check(prow.id, state);
            }
            parent = self.rows.parent_of(p);
        }
        Some((flat.id, new))
    }

    pub(crate) fn chevron_value(&self, node: NodeId) -> f32 {
        match self.chevrons.get(&node) {
            Some(spring) => spring.value(),
            None if self.is_open(node) => 1.0,
            None => 0.0,
        }
    }

    pub(crate) fn row_height(&self) -> f32 {
        let label = self.metrics.type_style(TypeRole::BodyLarge).line_height;
        (self.metrics.components().tree.row + self.metrics.density().vertical_adjustment())
            .max(label + 16.0)
    }

    /// Side of the chevron, checkbox and icon in a row (the theme's).
    pub(crate) fn glyph(&self) -> f32 {
        self.metrics.components().tree.glyph
    }

    pub(crate) fn content_x(&self, row: &FlatRow) -> f32 {
        self.metrics.components().tree.row_padding
            + (row.level.saturating_sub(1)) as f32 * self.indent
    }
}
