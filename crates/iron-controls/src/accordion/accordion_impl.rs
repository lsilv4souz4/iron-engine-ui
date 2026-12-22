//! Implementation of `Md3Accordion`: construction, queries and commands.

use super::*;

impl Md3Accordion {
    /// Creates the accordion with the given items.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(items: Vec<AccordionItem>) -> Self {
        let count = items.len();
        let mut children: Vec<Box<dyn Widget>> = Vec::with_capacity(count);
        let (mut header_ids, mut body_ids) = (Vec::new(), Vec::new());
        for (index, item) in items.into_iter().enumerate() {
            let section = ExpansionSection::new(ExpansionLook::ListItem, item.title, item.child)
                .with_supporting(item.supporting)
                .with_leading_icon(item.icon.as_deref())
                .with_disabled(item.disabled)
                .grouped(index + 1 < count)
                .with_expanded_prop(Prop::from(item.expanded));
            header_ids.push(section.header_id());
            body_ids.push(section.body_id());
            children.push(Box::new(section));
        }
        Self {
            id: WidgetId::next(),
            exclusive: false,
            children,
            child_nodes: Vec::new(),
            header_ids,
            body_ids,
            expanded_bind: None,
            on_toggle: None,
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    /// At most one section open: opening one closes the others. Applied to
    /// the current state too (the first open section stays).
    pub fn with_exclusive(mut self, exclusive: bool) -> Self {
        self.exclusive = exclusive;
        if exclusive {
            let states = self.expanded();
            self.snap_states(&states);
        }
        self
    }

    /// Open state per section: a vector or a signal (a writable signal
    /// receives the user's toggles). Missing entries are closed.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_expanded(mut self, expanded: impl Into<Prop<Vec<bool>>>) -> Self {
        let (value, bind) = expanded.into().into_parts();
        self.expanded_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::LAYOUT));
        self.snap_states(&value);
        self
    }

    /// Called with `(index, open)` for every section the user's toggle
    /// changed (in exclusive mode, also for the one it closed).
    pub fn with_on_toggle(mut self, callback: impl Fn(usize, bool) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(callback));
        self
    }

    pub(super) fn section(&self, index: usize) -> Option<&ExpansionSection> {
        self.children
            .get(index)
            .and_then(|c| c.as_ref().downcast_ref::<ExpansionSection>())
    }

    pub(super) fn section_mut(&mut self, index: usize) -> Option<&mut ExpansionSection> {
        self.children
            .get_mut(index)
            .and_then(|c| c.as_mut().downcast_mut::<ExpansionSection>())
    }

    /// Number of items.
    pub fn len(&self) -> usize {
        self.children.len()
    }

    /// Whether there are no items.
    pub fn is_empty(&self) -> bool {
        self.children.is_empty()
    }

    /// Whether only one item can be expanded at a time.
    pub fn is_exclusive(&self) -> bool {
        self.exclusive
    }

    /// Whether the item at index `index` is expanded.
    pub fn is_expanded(&self, index: usize) -> bool {
        self.section(index)
            .is_some_and(ExpansionSection::is_expanded)
    }

    /// Open state of every section.
    pub fn expanded(&self) -> Vec<bool> {
        (0..self.len()).map(|i| self.is_expanded(i)).collect()
    }

    /// Ids of the headers (the buttons), in order.
    pub fn header_ids(&self) -> &[WidgetId] {
        &self.header_ids
    }

    /// Ids of the bodies (the `controls` targets), in order.
    pub fn body_ids(&self) -> &[WidgetId] {
        &self.body_ids
    }

    /// Natural body height of a section, as last measured.
    pub fn content_height(&self, index: usize) -> f32 {
        self.section(index)
            .map_or(0.0, ExpansionSection::content_height)
    }

    /// Some section is still moving.
    pub fn is_animating(&self) -> bool {
        (0..self.len()).any(|i| self.section(i).is_some_and(ExpansionSection::is_animating))
    }

    /// Programmatic change (animated, exclusivity applied); no callback.
    pub fn set_expanded(&mut self, index: usize, expanded: bool) {
        let mut states = self.expanded();
        if let Some(state) = states.get_mut(index) {
            *state = expanded;
        }
        if expanded && self.exclusive {
            for (i, state) in states.iter_mut().enumerate() {
                *state = i == index;
            }
        }
        self.apply_states(&states);
        self.write_bind();
    }

    pub(super) fn exclusive_states(&self, states: &[bool]) -> Vec<bool> {
        let mut seen = false;
        (0..self.len())
            .map(|i| {
                let open = states.get(i).copied().unwrap_or(false);
                let keep = open && !(self.exclusive && seen);
                seen |= keep;
                keep
            })
            .collect()
    }

    pub(super) fn snap_states(&mut self, states: &[bool]) {
        let states = self.exclusive_states(states);
        for (i, open) in states.into_iter().enumerate() {
            if let Some(section) = self.section_mut(i) {
                section.snap_expanded(open);
            }
        }
    }

    pub(super) fn apply_states(&mut self, states: &[bool]) {
        let states = self.exclusive_states(states);
        for (i, open) in states.into_iter().enumerate() {
            if let Some(section) = self.section_mut(i) {
                section.apply_expanded(open);
            }
        }
    }

    pub(super) fn write_bind(&self) {
        if let Some(bind) = &self.expanded_bind {
            bind.write(self.expanded());
        }
    }

    /// User toggle of section `index`.
    pub(super) fn toggle(&mut self, index: usize) {
        let Some(section) = self.section(index) else {
            return;
        };
        if section.is_disabled() {
            return;
        }
        let next = !section.is_expanded();
        let mut changed = vec![(index, next)];
        if let Some(section) = self.section_mut(index) {
            section.apply_expanded(next);
        }
        if next && self.exclusive {
            for i in 0..self.len() {
                if i != index && self.is_expanded(i) {
                    if let Some(other) = self.section_mut(i) {
                        other.apply_expanded(false);
                    }
                    changed.push((i, false));
                }
            }
        }
        self.write_bind();
        if let Some(cb) = &self.on_toggle {
            for (i, open) in changed {
                cb(i, open);
            }
        }
    }

    /// APG: Up/Down move to the previous/next header (wrapping), Home/End to
    /// the first/last; disabled headers are skipped.
    pub(super) fn move_focus(&self, from: usize, key: KeyCode) {
        let disabled = |i: usize| self.section(i).is_none_or(ExpansionSection::is_disabled);
        let mut roving = RovingFocus::vertical(self.len()).with_index(from);
        if let Some(target) = roving.handle_key(key, disabled) {
            if let Some(id) = self.header_ids.get(target) {
                request_focus(*id);
            }
        }
    }
}
