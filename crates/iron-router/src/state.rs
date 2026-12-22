//! Navigation state as data: one stack per tab, the active tab, a
//! modal layer, and a timeline with back and forward.

use std::collections::VecDeque;
use std::fmt;

use crate::route::Routable;

/// Identity of one entry, unique within a [`NavState`]. Two entries of the
/// same route have different ids; the UI keys its screens by this id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryId(u64);

impl EntryId {
    /// The number behind the id.
    pub fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for EntryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// One screen in a stack or in the modal layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry<R> {
    id: EntryId,
    route: R,
}

impl<R> Entry<R> {
    /// The entry's id.
    pub fn id(&self) -> EntryId {
        self.id
    }
    /// The entry's route.
    pub fn route(&self) -> &R {
        &self.route
    }
}

/// The stack of one tab (or of the app, without tabs).
#[derive(Debug, Clone, PartialEq)]
pub struct Stack<R: Routable> {
    tab: Option<R::Tab>,
    entries: Vec<Entry<R>>,
}

impl<R: Routable> Stack<R> {
    /// The tab of this stack: the shell of its root route.
    pub fn tab(&self) -> Option<R::Tab> {
        self.tab
    }
    /// The entries, root first. Never empty.
    pub fn entries(&self) -> &[Entry<R>] {
        &self.entries
    }
    /// The top entry.
    pub fn top(&self) -> Option<&Entry<R>> {
        self.entries.last()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Layout<R: Routable> {
    stacks: Vec<Stack<R>>,
    active: usize,
    modals: Vec<Entry<R>>,
}

impl<R: Routable> Layout<R> {
    /// Entries in the layout (stacks and modals).
    fn len(&self) -> usize {
        self.stacks.iter().map(|s| s.entries.len()).sum::<usize>() + self.modals.len()
    }
    fn top(&self) -> Option<&Entry<R>> {
        self.modals
            .last()
            .or_else(|| self.stacks.get(self.active).and_then(Stack::top))
    }
}

/// A change to the navigation state.
#[derive(Debug, Clone, PartialEq)]
pub enum NavAction<R: Routable> {
    /// Adds a route on top of the active stack.
    Push(R),
    /// Removes the top of the active stack.
    Pop,
    /// Removes everything above the root of the active stack.
    PopToRoot,
    /// Replaces the top of the active stack (a new entry, new id).
    Replace(R),
    /// Makes a tab active; its stack starts at [`Routable::tab_root`] the
    /// first time. Closes the modal layer. A stack outside the tabs (login,
    /// onboarding) is dropped once a tab is active.
    SwitchTab(R::Tab),
    /// Opens a route in the modal layer, above every stack.
    Present(R),
    /// Closes the top modal.
    Dismiss,
    /// Replaces every stack and modal with one stack of these routes.
    Reset(Vec<R>),
    /// Replaces the stack of the first route's tab (a deep link): the
    /// stack is created if the tab has none, becomes active, and the modal
    /// layer closes. Other tabs keep their stacks. Routes without a tab
    /// replace the stack outside the tabs (or start one).
    ResetTab(Vec<R>),
    /// Changes the route of the top entry (the top modal, else the top of
    /// the active stack) in place: the entry keeps its [`EntryId`], so its
    /// screen stays mounted. For what belongs in the URL without being
    /// another screen: a query parameter, a tab inside the screen. The same
    /// route again changes nothing.
    Update(R),
    /// Shows a route on the stack of its own tab: that tab becomes active
    /// (its stack starts with the route when the tab has none), the modal
    /// layer closes, and the route is pushed unless it is already on top.
    /// A route without a tab, or of the active tab, is pushed on the active
    /// stack, like `Push`; already on top, nothing changes.
    Navigate(R),
}

/// Why an action could not be applied. The state is left unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ActionError {
    /// `Pop` on the root of the active stack.
    AtRoot,
    /// `Dismiss` without a modal.
    NoModal,
    /// `Reset` with no route.
    EmptyReset,
    /// `SwitchTab` to a tab without a stack and without a root route.
    UnknownTab,
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AtRoot => "already at the root of the stack",
            Self::NoModal => "no modal to dismiss",
            Self::EmptyReset => "reset needs at least one route",
            Self::UnknownTab => "tab has no stack and no root route",
        })
    }
}

impl std::error::Error for ActionError {}

/// Default number of past states kept by the timeline.
pub const DEFAULT_TIMELINE_LIMIT: usize = 100;

/// Default most entries one stack keeps. Every step copies the
/// layout for the timeline and builds a diff over it, so an unbounded stack
/// made 10 000 pushes cost minutes. Past the limit the screens just above
/// the root are dropped, oldest first: the root and the newest screens stay.
pub const DEFAULT_STACK_LIMIT: usize = 256;

/// The navigation state: stacks per tab, the active tab, the modal layer
/// and the timeline.
#[derive(Debug, Clone)]
pub struct NavState<R: Routable> {
    layout: Layout<R>,
    back: VecDeque<Layout<R>>,
    forward: Vec<Layout<R>>,
    limit: usize,
    stack_limit: usize,
    next_id: u64,
}

impl<R: Routable> NavState<R> {
    /// A state with one stack holding `root`.
    pub fn new(root: R) -> Self {
        let mut state = Self {
            layout: Layout {
                stacks: Vec::new(),
                active: 0,
                modals: Vec::new(),
            },
            back: VecDeque::new(),
            forward: Vec::new(),
            limit: DEFAULT_TIMELINE_LIMIT,
            stack_limit: DEFAULT_STACK_LIMIT,
            next_id: 0,
        };
        let entry = state.entry(root);
        state.layout.stacks.push(Stack {
            tab: entry.route.shell(),
            entries: vec![entry],
        });
        state
    }

    fn entry(&mut self, route: R) -> Entry<R> {
        let id = EntryId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        Entry { id, route }
    }

    /// How many past states the timeline keeps.
    pub fn timeline_limit(&self) -> usize {
        self.limit
    }

    /// Sets how many past states the timeline keeps (0 turns it off).
    pub fn set_timeline_limit(&mut self, limit: usize) {
        self.limit = limit;
        while self.back.len() > limit {
            self.back.pop_front();
        }
        // `forward` ends with the nearest state: keep the tail, not the head.
        if self.forward.len() > limit {
            let excess = self.forward.len() - limit;
            self.forward.drain(..excess);
        }
    }

    /// Most entries one stack keeps ([`DEFAULT_STACK_LIMIT`]).
    pub fn stack_limit(&self) -> usize {
        self.stack_limit
    }

    /// Sets the most entries one stack keeps (at least 2: the root and one
    /// screen). A deeper stack loses the screens just above its root, the
    /// oldest first.
    pub fn set_stack_limit(&mut self, limit: usize) {
        self.stack_limit = limit.max(2);
        self.enforce_stack_limit();
    }

    fn enforce_stack_limit(&mut self) {
        let limit = self.stack_limit;
        for stack in &mut self.layout.stacks {
            if stack.entries.len() > limit {
                let excess = stack.entries.len() - limit;
                stack.entries.drain(1..=excess);
            }
        }
    }

    /// Applies an action. `Ok(true)` when the state changed, `Ok(false)`
    /// for a no-op (switching to the active tab, `PopToRoot` at the root);
    /// a change is recorded in the timeline and clears the forward states.
    pub fn apply(&mut self, action: NavAction<R>) -> Result<bool, ActionError> {
        let before = self.layout.clone();
        let changed = self.apply_inner(action)?;
        if changed {
            self.enforce_stack_limit();
            if self.limit > 0 {
                if self.back.len() >= self.limit {
                    self.back.pop_front();
                }
                self.back.push_back(before);
            }
            self.forward.clear();
        }
        Ok(changed)
    }

    fn active_stack_mut(&mut self) -> Option<&mut Stack<R>> {
        self.layout.stacks.get_mut(self.layout.active)
    }

    fn apply_inner(&mut self, action: NavAction<R>) -> Result<bool, ActionError> {
        match action {
            NavAction::Push(route) => {
                let entry = self.entry(route);
                if let Some(stack) = self.active_stack_mut() {
                    stack.entries.push(entry);
                }
                Ok(true)
            }
            NavAction::Pop => {
                let stack = self.active_stack_mut().ok_or(ActionError::AtRoot)?;
                if stack.entries.len() <= 1 {
                    return Err(ActionError::AtRoot);
                }
                stack.entries.pop();
                Ok(true)
            }
            NavAction::PopToRoot => {
                let stack = self.active_stack_mut().ok_or(ActionError::AtRoot)?;
                let changed = stack.entries.len() > 1;
                stack.entries.truncate(1);
                Ok(changed)
            }
            NavAction::Replace(route) => {
                let entry = self.entry(route);
                if let Some(top) = self
                    .active_stack_mut()
                    .and_then(|stack| stack.entries.last_mut())
                {
                    *top = entry;
                }
                Ok(true)
            }
            NavAction::SwitchTab(tab) => {
                let position = self
                    .layout
                    .stacks
                    .iter()
                    .position(|stack| stack.tab == Some(tab));
                let position = match position {
                    Some(position) => position,
                    None => {
                        let root = R::tab_root(tab).ok_or(ActionError::UnknownTab)?;
                        let entry = self.entry(root);
                        self.layout.stacks.push(Stack {
                            tab: Some(tab),
                            entries: vec![entry],
                        });
                        self.layout.stacks.len() - 1
                    }
                };
                let changed = position != self.layout.active || !self.layout.modals.is_empty();
                self.layout.active = position;
                self.layout.modals.clear();
                self.drop_stacks_outside_tabs();
                Ok(changed)
            }
            NavAction::Present(route) => {
                let entry = self.entry(route);
                self.layout.modals.push(entry);
                Ok(true)
            }
            NavAction::Dismiss => self
                .layout
                .modals
                .pop()
                .map(|_| true)
                .ok_or(ActionError::NoModal),
            NavAction::Reset(routes) => {
                let tab = routes.first().ok_or(ActionError::EmptyReset)?.shell();
                let entries = routes.into_iter().map(|r| self.entry(r)).collect();
                self.layout = Layout {
                    stacks: vec![Stack { tab, entries }],
                    active: 0,
                    modals: Vec::new(),
                };
                Ok(true)
            }
            NavAction::Update(route) => {
                let top = match self.layout.modals.last_mut() {
                    Some(modal) => Some(modal),
                    None => self
                        .layout
                        .stacks
                        .get_mut(self.layout.active)
                        .and_then(|stack| stack.entries.last_mut()),
                };
                match top {
                    Some(top) if top.route != route => {
                        top.route = route;
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            }
            NavAction::Navigate(route) => {
                let tab = route.shell();
                if tab.is_none() || tab == self.active_tab() {
                    // The route is shown on the stack, so a modal
                    // above it closes (as for a tab switch).
                    let had_modal = !self.layout.modals.is_empty();
                    self.layout.modals.clear();
                    let on_top =
                        self.active_stack().and_then(Stack::top).map(Entry::route) == Some(&route);
                    if on_top {
                        return Ok(had_modal);
                    }
                    let entry = self.entry(route);
                    if let Some(stack) = self.active_stack_mut() {
                        stack.entries.push(entry);
                    }
                    return Ok(true);
                }
                let position = self.layout.stacks.iter().position(|stack| stack.tab == tab);
                match position.and_then(|p| self.layout.stacks.get(p).map(|s| (p, s))) {
                    Some((position, stack)) => {
                        let on_top = stack.top().map(Entry::route) == Some(&route);
                        if !on_top {
                            let entry = self.entry(route);
                            if let Some(stack) = self.layout.stacks.get_mut(position) {
                                stack.entries.push(entry);
                            }
                        }
                        self.layout.active = position;
                    }
                    None => {
                        let entry = self.entry(route);
                        self.layout.stacks.push(Stack {
                            tab,
                            entries: vec![entry],
                        });
                        self.layout.active = self.layout.stacks.len() - 1;
                    }
                }
                self.layout.modals.clear();
                self.drop_stacks_outside_tabs();
                Ok(true)
            }
            NavAction::ResetTab(routes) => {
                let tab = routes.first().ok_or(ActionError::EmptyReset)?.shell();
                let position = self.layout.stacks.iter().position(|stack| stack.tab == tab);
                // The same stack, already shown, changes nothing:
                // no new ids, no remounted screens, no timeline entry.
                if position == Some(self.layout.active)
                    && self.layout.modals.is_empty()
                    && self.active_stack().is_some_and(|stack| {
                        stack.entries.len() == routes.len()
                            && stack
                                .entries
                                .iter()
                                .zip(&routes)
                                .all(|(entry, route)| entry.route == *route)
                    })
                {
                    return Ok(false);
                }
                let entries: Vec<Entry<R>> = routes.into_iter().map(|r| self.entry(r)).collect();
                match position.and_then(|p| self.layout.stacks.get_mut(p).map(|s| (p, s))) {
                    Some((position, stack)) => {
                        stack.entries = entries;
                        stack.tab = tab;
                        self.layout.active = position;
                    }
                    None => {
                        self.layout.stacks.push(Stack { tab, entries });
                        self.layout.active = self.layout.stacks.len() - 1;
                    }
                }
                self.layout.modals.clear();
                self.drop_stacks_outside_tabs();
                Ok(true)
            }
        }
    }

    /// A stack without a tab (login, onboarding) lives only while it is
    /// active: once a tab's stack is active, it goes away.
    fn drop_stacks_outside_tabs(&mut self) {
        let Some(active) = self.layout.stacks.get(self.layout.active) else {
            return;
        };
        if active.tab.is_none() {
            return;
        }
        let mut index = 0;
        let mut active = self.layout.active;
        self.layout.stacks.retain(|stack| {
            let keep = stack.tab.is_some();
            if !keep && index < active {
                active -= 1;
            }
            index += 1;
            keep
        });
        self.layout.active = active;
    }

    /// Goes back one state in the timeline. `false` at its start.
    pub fn history_back(&mut self) -> bool {
        let Some(previous) = self.back.pop_back() else {
            return false;
        };
        let current = std::mem::replace(&mut self.layout, previous);
        self.forward.push(current);
        true
    }

    /// Goes forward one state in the timeline. `false` at its end.
    pub fn history_forward(&mut self) -> bool {
        let Some(next) = self.forward.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.layout, next);
        self.back.push_back(current);
        true
    }

    /// The entry that would be on top after [`NavState::history_back`]
    /// (`None` at the start of the timeline).
    pub fn history_back_top(&self) -> Option<&Entry<R>> {
        self.back.back().and_then(Layout::top)
    }

    /// The entry that would be on top after [`NavState::history_forward`]
    /// (`None` at the end of the timeline).
    pub fn history_forward_top(&self) -> Option<&Entry<R>> {
        self.forward.last().and_then(Layout::top)
    }

    /// The top entry of each past state, the nearest first: the first one
    /// is what [`NavState::history_back`] shows (the browser's
    /// Back button looks an entry up here).
    pub fn timeline_back(&self) -> impl Iterator<Item = Option<&Entry<R>>> + '_ {
        self.back.iter().rev().map(Layout::top)
    }

    /// The top entry of each forward state, the nearest first.
    pub fn timeline_forward(&self) -> impl Iterator<Item = Option<&Entry<R>>> + '_ {
        self.forward.iter().rev().map(Layout::top)
    }

    /// Forgets the timeline: no state to go back or forward to. The current
    /// state stays (an app that opens on a deep link starts its history
    /// there).
    pub fn clear_history(&mut self) {
        self.back.clear();
        self.forward.clear();
    }

    /// Whether [`NavState::history_back`] would move.
    pub fn can_history_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// Whether [`NavState::history_forward`] would move.
    pub fn can_history_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Every stack, in creation order.
    pub fn stacks(&self) -> &[Stack<R>] {
        &self.layout.stacks
    }

    /// The active stack.
    pub fn active_stack(&self) -> Option<&Stack<R>> {
        self.layout.stacks.get(self.layout.active)
    }

    /// The tab of the active stack.
    pub fn active_tab(&self) -> Option<R::Tab> {
        self.active_stack().and_then(Stack::tab)
    }

    /// The modal layer, bottom first.
    pub fn modals(&self) -> &[Entry<R>] {
        &self.layout.modals
    }

    /// The entry on top of everything: the top modal, else the top of the
    /// active stack.
    pub fn top(&self) -> Option<&Entry<R>> {
        self.layout.top()
    }

    /// The visible entries, bottom first: the top of the active stack, then
    /// every modal.
    pub fn visible(&self) -> Vec<&Entry<R>> {
        self.active_stack()
            .and_then(Stack::top)
            .into_iter()
            .chain(self.layout.modals.iter())
            .collect()
    }

    /// Whether `id` is an entry of the current state or of a state the
    /// timeline keeps: one that is shown, or that Back or Forward can still
    /// show. What an app keeps per entry is worth keeping while this holds.
    pub fn remembers(&self, id: EntryId) -> bool {
        std::iter::once(&self.layout)
            .chain(self.back.iter())
            .chain(self.forward.iter())
            .any(|layout| {
                layout
                    .stacks
                    .iter()
                    .flat_map(|stack| stack.entries.iter())
                    .chain(layout.modals.iter())
                    .any(|entry| entry.id() == id)
            })
    }

    /// Every entry alive in the current state (stacks, then modals).
    pub fn entries(&self) -> impl Iterator<Item = &Entry<R>> + '_ {
        self.layout
            .stacks
            .iter()
            .flat_map(|stack| stack.entries.iter())
            .chain(self.layout.modals.iter())
    }

    /// Whether the active stack is at its root and no modal is open.
    pub fn at_root(&self) -> bool {
        self.layout.modals.is_empty()
            && self
                .active_stack()
                .is_none_or(|stack| stack.entries.len() <= 1)
    }

    /// The text form of the state, the timeline included:
    ///
    /// ```text
    /// iron-router-nav 2
    /// next 12
    /// active 0
    /// stack
    /// e 3 /cameras
    /// e 5 /cameras/12
    /// modal
    /// e 9 /plates/filter
    /// back
    /// active 0
    /// stack
    /// e 3 /cameras
    /// forward
    /// ...
    /// ```
    ///
    /// The current layout comes first; each `back` section is a past state
    /// (oldest first) and each `forward` section a state to go forward to.
    /// Routes are written as URLs. An entry whose URL has a line break is
    /// left out. When the timeline does not fit [`MAX_SAVED_ENTRIES`], its
    /// oldest states are left out.
    pub fn save(&self) -> String {
        let mut out = format!("{SAVE_HEADER} {SAVE_VERSION}\nnext {}\n", self.next_id);
        write_layout(&mut out, &self.layout);
        // Nearest states first, so the oldest are the ones left out.
        let mut budget = MAX_SAVED_ENTRIES.saturating_sub(self.layout.len());
        let mut fits = |len: usize| match budget.checked_sub(len) {
            Some(left) => {
                budget = left;
                true
            }
            None => false,
        };
        let forward = self
            .forward
            .iter()
            .rev()
            .take_while(|l| fits(l.len()))
            .count();
        let back = self.back.iter().rev().take_while(|l| fits(l.len())).count();
        let skip = self.back.len() - back;
        for layout in self.back.iter().skip(skip) {
            out.push_str("back\n");
            write_layout(&mut out, layout);
        }
        let skip = self.forward.len() - forward;
        for layout in self.forward.iter().skip(skip) {
            out.push_str("forward\n");
            write_layout(&mut out, layout);
        }
        out
    }

    /// Rebuilds a state from [`NavState::save`] (version 2, or version 1,
    /// which has no timeline). Entries whose URL no longer matches a route
    /// are dropped and counted; a stack left empty is dropped, and so is a
    /// past or forward state left without entries.
    pub fn restore(text: &str) -> Result<Restored<R>, RestoreError> {
        if text.len() > MAX_SAVE_LEN {
            return Err(RestoreError::TooLarge);
        }
        let mut lines = text.lines().enumerate();
        let header = lines.next().map(|(_, line)| line).unwrap_or_default();
        match header.strip_prefix(SAVE_HEADER).map(str::trim) {
            Some("1" | SAVE_VERSION) => {}
            Some(other) => return Err(RestoreError::UnknownVersion(other.to_owned())),
            None => return Err(RestoreError::Malformed { line: 1 }),
        }
        let mut next_id = 0u64;
        // The current layout comes first; then back and forward ones. Each
        // is finished when the next one starts.
        let mut kind = Section::Current;
        let mut raw = RawLayout::new();
        let mut current = None;
        let mut back = VecDeque::new();
        let mut forward = Vec::new();
        let mut finish = |kind: Section, raw: RawLayout<R>| {
            if let Some(layout) = raw.finish() {
                match kind {
                    Section::Current => current = Some(layout),
                    Section::Back => back.push_back(layout),
                    Section::Forward => forward.push(layout),
                }
            }
        };
        let mut dropped = 0usize;
        let mut count = 0usize;
        for (index, line) in lines {
            let malformed = RestoreError::Malformed { line: index + 1 };
            if line.is_empty() {
                continue;
            }
            if let Some(value) = line.strip_prefix("next ") {
                next_id = value.parse().map_err(|_| malformed)?;
                continue;
            }
            if line == "back" || line == "forward" {
                finish(kind, std::mem::replace(&mut raw, RawLayout::new()));
                kind = if line == "back" {
                    Section::Back
                } else {
                    Section::Forward
                };
                continue;
            }
            if let Some(value) = line.strip_prefix("active ") {
                raw.active = value.parse().map_err(|_| malformed)?;
            } else if line == "stack" {
                if raw.in_modal {
                    return Err(malformed);
                }
                raw.stacks.push(Vec::new());
            } else if line == "modal" {
                raw.in_modal = true;
            } else if let Some(rest) = line.strip_prefix("e ") {
                count += 1;
                if count > MAX_SAVED_ENTRIES {
                    return Err(RestoreError::TooLarge);
                }
                let (id, url) = rest.split_once(' ').ok_or(malformed.clone())?;
                let id: u64 = id.parse().map_err(|_| malformed.clone())?;
                match raw.seen.binary_search(&id) {
                    Ok(_) => return Err(malformed),
                    Err(position) => raw.seen.insert(position, id),
                }
                next_id = next_id.max(id.saturating_add(1));
                let Ok(route) = R::parse_url(url) else {
                    dropped += 1;
                    continue;
                };
                let entry = Entry {
                    id: EntryId(id),
                    route,
                };
                match (raw.in_modal, raw.stacks.last_mut()) {
                    (true, _) => raw.modals.push(entry),
                    (false, Some(stack)) => stack.push(entry),
                    (false, None) => return Err(malformed),
                }
            } else {
                return Err(malformed);
            }
        }
        finish(kind, raw);
        let Some(layout) = current else {
            return Err(RestoreError::Empty { dropped });
        };
        Ok(Restored {
            state: Self {
                layout,
                back,
                forward,
                limit: DEFAULT_TIMELINE_LIMIT,
                stack_limit: DEFAULT_STACK_LIMIT,
                next_id,
            },
            dropped,
        })
    }
}

/// Writes one layout: `active`, its stacks and its modals.
fn write_layout<R: Routable>(out: &mut String, layout: &Layout<R>) {
    out.push_str(&format!("active {}\n", layout.active));
    let write = |out: &mut String, entry: &Entry<R>| {
        let url = entry.route.to_url();
        if !url.contains(['\n', '\r']) {
            out.push_str(&format!("e {} {url}\n", entry.id.0));
        }
    };
    for stack in &layout.stacks {
        out.push_str("stack\n");
        for entry in &stack.entries {
            write(out, entry);
        }
    }
    if !layout.modals.is_empty() {
        out.push_str("modal\n");
        for entry in &layout.modals {
            write(out, entry);
        }
    }
}

/// Which part of a saved text a layout belongs to.
#[derive(Clone, Copy)]
enum Section {
    Current,
    Back,
    Forward,
}

/// A layout while it is read back.
struct RawLayout<R: Routable> {
    active: usize,
    stacks: Vec<Vec<Entry<R>>>,
    modals: Vec<Entry<R>>,
    in_modal: bool,
    seen: Vec<u64>,
}

impl<R: Routable> RawLayout<R> {
    fn new() -> Self {
        Self {
            active: 0,
            stacks: Vec::new(),
            modals: Vec::new(),
            in_modal: false,
            seen: Vec::new(),
        }
    }
    /// The layout without its empty stacks; `None` when nothing is left.
    fn finish(self) -> Option<Layout<R>> {
        let mut kept = Vec::new();
        let mut active = 0;
        for (index, entries) in self.stacks.into_iter().enumerate() {
            if let Some(first) = entries.first() {
                if index == self.active {
                    active = kept.len();
                }
                kept.push(Stack {
                    tab: first.route.shell(),
                    entries,
                });
            }
        }
        if kept.is_empty() {
            return None;
        }
        Some(Layout {
            stacks: kept,
            active,
            modals: self.modals,
        })
    }
}

const SAVE_HEADER: &str = "iron-router-nav";
const SAVE_VERSION: &str = "2";
/// Largest saved text [`NavState::restore`] reads, in bytes.
pub const MAX_SAVE_LEN: usize = 64 * 1024;
/// Most entries [`NavState::restore`] reads.
pub const MAX_SAVED_ENTRIES: usize = 1024;

/// A restored state and how many entries were dropped.
#[derive(Debug, Clone)]
pub struct Restored<R: Routable> {
    /// The state.
    pub state: NavState<R>,
    /// Entries whose URL no longer matches a route.
    pub dropped: usize,
}

/// Why a saved text could not be restored.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RestoreError {
    /// The header names another format version.
    UnknownVersion(String),
    /// The line (1-based) is not part of the format.
    Malformed {
        /// The line number.
        line: usize,
    },
    /// Longer than [`MAX_SAVE_LEN`] or more than [`MAX_SAVED_ENTRIES`].
    TooLarge,
    /// No entry survived.
    Empty {
        /// Entries dropped because their route is gone.
        dropped: usize,
    },
}

impl fmt::Display for RestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownVersion(version) => write!(f, "unknown saved version {version:?}"),
            Self::Malformed { line } => write!(f, "malformed saved state at line {line}"),
            Self::TooLarge => f.write_str("saved state too large"),
            Self::Empty { dropped } => {
                write!(f, "no route survived ({dropped} dropped)")
            }
        }
    }
}

impl std::error::Error for RestoreError {}
