//! # Per-node dirty marks
//!
//! Each widget that takes part in retained layout keeps a [`DirtyFlags`]: an
//! `Rc<Cell<u8>>` that is cheap to copy and to mark. Whoever changes something that affects the
//! widget (a [`Bind`](crate::core::prop::Bind), a signal subscription, a
//! method of the widget itself) marks the kind of change:
//!
//! | Mark | Meaning | Consumed by |
//! | --- | --- | --- |
//! | [`Dirty::LAYOUT`] | style, children or intrinsic size may have changed | the widget's `layout` (clears the mark) |
//! | [`Dirty::TEXT`] | the text must be prepared again | painting (clears the mark) |
//! | [`Dirty::PAINT`] | only colors/visual state changed | painting (clears the mark) |
//! | [`Dirty::TICK`] | the widget may have started animating | animation scheduler |
//!
//! Propagation to ancestors is done **at query time**: a container is
//! clean when it and all its descendants are clean
//! ([`Widget::layout_clean`](crate::core::widget::Widget::layout_clean)); there is no
//! parent pointer to maintain. A global mark counter ([`marks`]) avoids
//! repeating the query when nothing has been marked since the last time.
//!
//! The widget author's contract is in the `iron-engine-core` README.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// Set of change kinds (bit mask).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Dirty(u8);

impl Dirty {
    /// Nothing changed.
    pub const NONE: Dirty = Dirty(0);
    /// Style, children or intrinsic size: the node needs layout.
    pub const LAYOUT: Dirty = Dirty(1);
    /// Only the appearance (color, state): repainting is enough.
    pub const PAINT: Dirty = Dirty(2);
    /// The text changed: prepare/shape it again.
    pub const TEXT: Dirty = Dirty(4);
    /// The widget may need a `tick` (it started or still has an animation,
    /// applied a reactive value...). Every mark sets this bit; only the scheduler
    /// (`tick_child`) clears it, when `tick` returns `false`.
    pub const TICK: Dirty = Dirty(8);
    /// Everything.
    pub const ALL: Dirty = Dirty(15);

    /// Every bit of `other` is in `self`.
    pub const fn contains(self, other: Dirty) -> bool {
        self.0 & other.0 == other.0
    }
    /// Any bit of `other` is in `self`.
    pub const fn intersects(self, other: Dirty) -> bool {
        self.0 & other.0 != 0
    }
    /// No bit is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
    /// Union of two sets.
    pub const fn union(self, other: Dirty) -> Dirty {
        Dirty(self.0 | other.0)
    }
}

impl std::ops::BitOr for Dirty {
    type Output = Dirty;
    fn bitor(self, rhs: Dirty) -> Dirty {
        self.union(rhs)
    }
}

impl std::ops::BitOrAssign for Dirty {
    fn bitor_assign(&mut self, rhs: Dirty) {
        *self = self.union(rhs);
    }
}

iron_thread_store::thread_store! {
    static MARKS: Cell<u64> = const { Cell::new(0) };
    static TICK_EPOCH: Cell<u64> = const { Cell::new(1) };
    static TICK_RUNS: Cell<u64> = const { Cell::new(0) };
    static TICK_SKIPS: Cell<u64> = const { Cell::new(0) };
    /// Changes made from outside the widget tree (see [`OutsideMarks`]).
    static OUTSIDE: std::sync::Arc<std::sync::atomic::AtomicU64> =
        std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
}

/// A change a widget reads from outside its tree (a controller another
/// thread or an event handler writes, a deadline) that marks no
/// [`DirtyFlags`]. The widget's `tick_idle` sees it, but a resting container
/// above keeps its idle record, keyed by [`marks`], and never asks again:
/// the change waits forever. [`OutsideMarks::mark`]
/// advances [`marks`] of the thread the handle was taken on, so every
/// record is dropped and the next tick pass asks the widgets again.
///
/// Take the handle on the UI thread (in `set_wakeup_notifier`, or when the
/// widget is built) and call `mark` from the waker, before waking the host.
/// It is `Send + Sync`: any thread may call it.
#[derive(Debug, Clone)]
pub struct OutsideMarks(std::sync::Arc<std::sync::atomic::AtomicU64>);

impl OutsideMarks {
    /// The counter of the calling thread.
    pub fn of_this_thread() -> Self {
        Self(OUTSIDE.with(std::sync::Arc::clone))
    }

    /// Something outside the tree changed: the idle and clean records of
    /// the handle's thread are dropped.
    pub fn mark(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Forces every widget with marks to be visited on the next `tick` (a
/// global policy changed: reduced motion, theme, metrics, relinking).
pub fn invalidate_ticks() {
    TICK_EPOCH.with(|e| e.set(e.get().wrapping_add(1)));
    bump();
}

fn tick_epoch() -> u64 {
    TICK_EPOCH.with(Cell::get)
}

/// (ticks run, ticks skipped for being idle) on this thread, counted
/// by [`tick_child`](crate::core::widget::tick_child).
pub fn tick_counters() -> (u64, u64) {
    (TICK_RUNS.with(Cell::get), TICK_SKIPS.with(Cell::get))
}

pub(crate) fn note_tick(skipped: bool) {
    let cell = if skipped { &TICK_SKIPS } else { &TICK_RUNS };
    cell.with(|c| c.set(c.get().wrapping_add(1)));
}

iron_thread_store::thread_store! {
    static OWNER_TRACKING: Cell<bool> = const { Cell::new(false) };
    static OWNER_NOTES: Cell<u64> = const { Cell::new(0) };
    static OWNERS: std::cell::RefCell<Vec<&'static str>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Distinct owners kept between two [`take_tick_owners`].
const OWNER_CAPACITY: usize = 16;

/// Stage 12 (telemetry): turns on or off, on this thread, the record of who
/// keeps the animation alive. When on, [`tick_child`](crate::core::widget::tick_child)
/// records the short type name of the **deepest** widget whose `tick`
/// returned `true` (a container that only forwards a child's `true` does not
/// count). When off (the default) it costs one `Cell` read per `tick`.
pub fn set_tick_owner_tracking(enabled: bool) {
    OWNER_TRACKING.with(|t| t.set(enabled));
    if !enabled {
        OWNERS.with(|o| o.borrow_mut().clear());
    }
}

pub(crate) fn tick_owner_tracking() -> bool {
    OWNER_TRACKING.with(Cell::get)
}

/// How many owner records have been made (to know whether a descendant
/// already recorded itself during a container's `tick`).
pub(crate) fn tick_owner_notes() -> u64 {
    OWNER_NOTES.with(Cell::get)
}

pub(crate) fn note_tick_owner(owner: &'static str) {
    OWNER_NOTES.with(|n| n.set(n.get().wrapping_add(1)));
    OWNERS.with(|o| {
        let mut owners = o.borrow_mut();
        if owners.len() < OWNER_CAPACITY && !owners.contains(&owner) {
            owners.push(owner);
        }
    });
}

iron_thread_store::thread_store! {
    /// Labels made by [`site_label`], kept for the process life.
    static SITE_LABELS: RefCell<Vec<(&'static str, &'static str, u32, &'static str)>> =
        const { RefCell::new(Vec::new()) };
}

/// Distinct source sites [`site_label`] names; past it, only the kind.
const SITE_LABEL_CAPACITY: usize = 128;

/// `kind:file:line` for a source site, made once per site and kept
/// (bounded) so telemetry can hold it as a `&'static str` owner. `file`
/// keeps its last two path components. Past the bound, `kind` alone.
pub fn site_label(
    kind: &'static str,
    site: &'static std::panic::Location<'static>,
) -> &'static str {
    SITE_LABELS.with(|labels| {
        let mut labels = labels.borrow_mut();
        let (file, line) = (site.file(), site.line());
        if let Some(found) = labels
            .iter()
            .find(|l| l.0 == kind && l.1 == file && l.2 == line)
        {
            return found.3;
        }
        if labels.len() >= SITE_LABEL_CAPACITY {
            return kind;
        }
        let short = file
            .rmatch_indices(['/', '\\'])
            .nth(1)
            .and_then(|(at, _)| file.get(at + 1..))
            .unwrap_or(file);
        let label: &'static str = Box::leak(format!("{kind}:{short}:{line}").into_boxed_str());
        labels.push((kind, file, line, label));
        label
    })
}

/// Records, while owner tracking is on, who woke the next frame
/// besides a tick: a posted job (`job`) or a host redraw request
/// (`redraw`), named by its source site. Off, one `Cell` read.
pub fn note_wake_site(kind: &'static str, site: &'static std::panic::Location<'static>) {
    if !tick_owner_tracking() {
        return;
    }
    note_wake_owner(site_label(kind, site));
}

/// Records a named waker of the next frame (for example
/// `redraw:system`, a redraw the system sent alone) while owner tracking
/// is on.
pub fn note_wake_owner(owner: &'static str) {
    if !tick_owner_tracking() {
        return;
    }
    OWNERS.with(|o| {
        let mut owners = o.borrow_mut();
        if owners.len() < OWNER_CAPACITY && !owners.contains(&owner) {
            owners.push(owner);
        }
    });
}

/// Owners recorded since the last call (see [`set_tick_owner_tracking`]).
pub fn take_tick_owners() -> Vec<&'static str> {
    OWNERS.with(|o| std::mem::take(&mut *o.borrow_mut()))
}

/// How many marks have been made on this thread. Grows with every [`DirtyFlags::mark`];
/// whoever stored a "clean" result together with this number knows it remains
/// valid while the number does not change. A write to a texture some widget
/// watches (from any thread) also advances it. So does
/// [`OutsideMarks::mark`].
pub fn marks() -> u64 {
    MARKS
        .with(Cell::get)
        .wrapping_add(crate::scene::texture::watched_texture_updates())
        .wrapping_add(
            OUTSIDE
                .try_with(|o| o.load(std::sync::atomic::Ordering::Relaxed))
                .unwrap_or(0),
        )
}

fn bump() {
    MARKS.with(|m| m.set(m.get().wrapping_add(1)));
}

/// Dirty marks of a widget. Cloning shares the same state, so a
/// `Bind` or a subscription can keep a clone and mark the widget without
/// referencing it. A new widget starts fully dirty (never measured nor
/// painted).
#[derive(Debug, Clone)]
pub struct DirtyFlags(Rc<FlagState>);

#[derive(Debug)]
struct FlagState {
    bits: Cell<u8>,
    /// `tick` epoch in which the widget was last declared idle.
    settled_at: Cell<u64>,
    /// This widget or a descendant was marked since painting
    /// last passed through it. Propagates up through the parents linked by [`DirtyFlags::link_parent`].
    subtree: Cell<bool>,
    /// Marks of the nearest retained ancestor, linked by painting.
    parent: RefCell<Weak<FlagState>>,
}

impl Default for DirtyFlags {
    fn default() -> Self {
        Self::new()
    }
}

impl DirtyFlags {
    /// New marks: everything dirty.
    pub fn new() -> Self {
        Self(Rc::new(FlagState {
            bits: Cell::new(Dirty::ALL.0),
            settled_at: Cell::new(0),
            subtree: Cell::new(true),
            parent: RefCell::new(Weak::new()),
        }))
    }
    /// Marks `kinds` as dirty (and the widget as "needs tick").
    pub fn mark(&self, kinds: Dirty) {
        self.0.bits.set(self.0.bits.get() | kinds.0 | Dirty::TICK.0);
        bump();
        // Tell the ancestors, up to the first one already told.
        if !self.0.subtree.replace(true) {
            let mut next = self.0.parent.borrow().upgrade();
            while let Some(state) = next {
                if state.subtree.replace(true) {
                    break;
                }
                next = state.parent.borrow().upgrade();
            }
        }
    }
    /// Links these marks to those of the nearest retained ancestor, so that
    /// [`mark`](Self::mark) notifies its subtree. Done by painting.
    pub(crate) fn link_parent(&self, parent: &DirtyFlags) {
        let current = self.0.parent.borrow().upgrade();
        if !current.is_some_and(|p| Rc::ptr_eq(&p, &parent.0)) {
            *self.0.parent.borrow_mut() = Rc::downgrade(&parent.0);
            // A new parent has not seen this subtree yet.
            if self.0.subtree.get() {
                parent.0.subtree.set(true);
            }
        }
    }
    /// This widget or a linked descendant was marked since the last
    /// time painting passed through it.
    pub(crate) fn subtree_dirty(&self) -> bool {
        self.0.subtree.get()
    }
    /// Painting entered this widget (before the children, so that a
    /// mark made during the traversal propagates up again).
    pub(crate) fn enter_paint(&self) {
        self.0.subtree.set(false);
    }
    /// Current marks.
    pub fn get(&self) -> Dirty {
        Dirty(self.0.bits.get())
    }
    /// The scheduler must visit this widget on the next `tick`: it was marked
    /// since it went idle, or a global policy changed.
    pub fn needs_tick(&self) -> bool {
        self.0.bits.get() & Dirty::TICK.0 != 0 || self.0.settled_at.get() != tick_epoch()
    }
    /// `tick` returned `false`: the widget is idle until the next mark.
    pub fn settle_tick(&self) {
        self.0.bits.set(self.0.bits.get() & !Dirty::TICK.0);
        self.0.settled_at.set(tick_epoch());
    }
    /// Some bit of `kinds` is set.
    pub fn is_dirty(&self, kinds: Dirty) -> bool {
        self.get().intersects(kinds)
    }
    /// Clears `kinds` (whoever consumed the change). Does not change [`marks`].
    pub fn clear(&self, kinds: Dirty) {
        self.0.bits.set(self.0.bits.get() & !kinds.0);
    }
}

/// Layout result of a retained widget: where its nodes ended up in the engine
/// tree and with which inputs they were created. It lets the widget be skipped when it
/// is clean and nothing it read has changed.
#[derive(Debug, Clone)]
pub struct LayoutMemo {
    engine: u64,
    start: usize,
    count: usize,
    node: crate::layout::NodeId,
    /// Claim numbers of the first and last slot (see
    /// `LayoutEngine::slot_serials`): the record is stale once another widget
    /// claimed them.
    serials: Option<(u64, u64)>,
    ctx: crate::css::values::CssContext,
    style: crate::css::flexbox::FlexDivStyle,
    key: u64,
    /// The layout read the environment (viewport units, `env()`,
    /// `CssContext::env`): only then does a change of it invalidate the record.
    env_dependent: bool,
}

impl LayoutMemo {
    /// Records the layout that was just done. `start` is the engine's `slot_cursor`
    /// before the widget's layout; `key` summarizes whatever else the layout reads (children...).
    pub fn record(
        engine: &crate::layout::LayoutEngine,
        start: usize,
        node: crate::layout::NodeId,
        ctx: &crate::css::values::CssContext,
        style: &crate::css::flexbox::FlexDivStyle,
        key: u64,
    ) -> Self {
        let end = engine.slot_cursor();
        Self {
            engine: engine.id(),
            start,
            count: end.saturating_sub(start),
            node,
            serials: engine.slot_serials(start, end),
            ctx: *ctx,
            style: style.clone(),
            key,
            env_dependent: engine.env_read_since(start),
        }
    }

    /// Whether the record still describes this layout in everything
    /// but cleanliness (same engine, CSS context, style and key). A container
    /// whose record holds can hand back the nodes of its clean children
    /// without asking them, as [`recall`](Self::recall) does for all of them.
    pub fn holds(
        memo: &Option<Self>,
        engine: &crate::layout::LayoutEngine,
        ctx: &crate::css::values::CssContext,
        style: &crate::css::flexbox::FlexDivStyle,
        key: u64,
    ) -> bool {
        memo.as_ref().is_some_and(|memo| {
            memo.engine == engine.id()
                && memo.key == key
                && memo.ctx.same_as(ctx, memo.env_dependent)
                && memo.style == *style
        })
    }

    /// Skips layout: reuses the nodes of the previous pass without asking the
    /// widgets again. `None` when the record no longer holds (another engine, another
    /// CSS context, another style, another key, nodes at another position). The caller
    /// should only call it when the widget is clean.
    pub fn recall(
        memo: &Option<Self>,
        engine: &mut crate::layout::LayoutEngine,
        ctx: &crate::css::values::CssContext,
        style: &crate::css::flexbox::FlexDivStyle,
        key: u64,
    ) -> Option<crate::layout::NodeId> {
        if !Self::holds(memo, engine, ctx, style, key) {
            return None;
        }
        let memo = memo.as_ref()?;
        engine
            .reuse_slots(memo.start, memo.count, memo.node, memo.serials)
            .then_some(memo.node)
    }
}

/// Retained layout state of a leaf widget: the marks and the record
/// of the last layout, in one piece. The widget keeps a `Retained`, calls
/// [`Retained::recall`] at the start of `layout` and [`Retained::record`] at the end, and
/// marks ([`Retained::mark`]) on every mutation. The rest of the contract
/// (`dirty_flags`, `retained_layout`, `layout_clean`, `tick_idle`) comes from the macro
/// [`retained_leaf!`](crate::retained_leaf).
///
/// Cloning a widget produces new marks (everything dirty) and no record: two
/// widgets never share the same "clean" state.
#[derive(Debug, Default)]
pub struct Retained {
    flags: DirtyFlags,
    memo: Option<LayoutMemo>,
    /// Key of the public fields the last layout saw (see
    /// [`Retained::note_fields`]).
    fields: Option<u64>,
}

impl Clone for Retained {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for Retained {
    /// Bookkeeping, not widget state: two widgets with equal fields compare
    /// equal whatever they remember about their last layout.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Retained {
    /// New marks (everything dirty), with no record.
    pub fn new() -> Self {
        Self::default()
    }
    /// The marks, for `Widget::dirty_flags`.
    pub fn flags(&self) -> &DirtyFlags {
        &self.flags
    }
    /// A clone of the marks, for `Bind::marking` or a subscription.
    pub fn handle(&self) -> DirtyFlags {
        self.flags.clone()
    }
    /// Marks a change to this widget.
    pub fn mark(&self, kinds: Dirty) {
        self.flags.mark(kinds);
    }
    /// No layout mark pending.
    pub fn is_clean(&self) -> bool {
        !self.flags.is_dirty(Dirty::LAYOUT)
    }
    /// A widget with public fields that change its look or its box
    /// (a write to them passes through no mutator and cannot mark) keeps a
    /// key of them: `layout` calls this with the current key, and on a change
    /// the paint is marked (the layout itself is redone by
    /// [`Retained::recall`] when the style the fields produce differs).
    /// `true` when the key differs from the one the last layout saw.
    pub fn note_fields(&mut self, key: u64) -> bool {
        let changed = self.fields != Some(key);
        self.fields = Some(key);
        if changed {
            self.flags.mark(Dirty::PAINT | Dirty::TEXT);
        }
        changed
    }
    /// The public fields still have the key the last layout saw
    /// ([`Retained::note_fields`]): with [`Retained::is_clean`], what
    /// `layout_clean` answers for such a widget, so a write to a field is
    /// found by the next layout pass.
    pub fn fields_match(&self, key: u64) -> bool {
        self.fields == Some(key)
    }
    /// The last layout was made with `style` (a public style field
    /// written since makes the widget unclean; see [`Retained::fields_match`]).
    pub fn laid_with(&self, style: &crate::css::flexbox::FlexDivStyle) -> bool {
        self.memo.as_ref().is_some_and(|memo| memo.style == *style)
    }
    /// Start of layout: if the widget is clean and nothing it reads has changed
    /// (`ctx`, `style`, `key`), returns the node from the previous pass without recreating it.
    pub fn recall(
        &self,
        engine: &mut crate::layout::LayoutEngine,
        ctx: &crate::css::values::CssContext,
        style: &crate::css::flexbox::FlexDivStyle,
        key: u64,
    ) -> Option<crate::layout::NodeId> {
        if !self.is_clean() {
            return None;
        }
        LayoutMemo::recall(&self.memo, engine, ctx, style, key)
    }
    /// End of layout: records what was created since `start` (the `slot_cursor` read
    /// before creating the node) and clears the layout mark. Returns `node`.
    pub fn record(
        &mut self,
        engine: &crate::layout::LayoutEngine,
        start: usize,
        node: crate::layout::NodeId,
        ctx: &crate::css::values::CssContext,
        style: &crate::css::flexbox::FlexDivStyle,
        key: u64,
    ) -> crate::layout::NodeId {
        self.memo = Some(LayoutMemo::record(engine, start, node, ctx, style, key));
        self.flags.clear(Dirty::LAYOUT);
        node
    }
}

/// A container's record that its whole subtree was clean (for layout)
/// or idle (for `tick`), keyed by ([`marks`], children signature), so the
/// question does not walk the children again while nothing was marked.
///
/// Every container keeps its records in this one piece, so all of them
/// share its check: in debug builds an answer taken from the record is
/// asked again of the children, and a difference stops the program. A
/// child whose answer changed with no mark and no wake would otherwise wait
/// behind the record forever: mark it
/// ([`DirtyFlags::mark`]) where the change happens, or advance
/// [`OutsideMarks`] when the change comes from outside the tree. Release
/// builds pay nothing for the check.
#[derive(Debug, Default)]
pub struct SubtreeRecord(Cell<Option<(u64, u64)>>);

impl SubtreeRecord {
    /// No record.
    pub const fn new() -> Self {
        Self(Cell::new(None))
    }

    /// Whether `ask` holds for every child: from the record while nothing
    /// was marked and the children are the same (`children_key`), else by
    /// asking each child, recording a `true`. `what` names the record in the
    /// debug message ("idle", "clean").
    pub fn holds(
        &self,
        children: &[Box<dyn crate::core::widget::Widget>],
        children_key: u64,
        what: &str,
        ask: impl Fn(&dyn crate::core::widget::Widget) -> bool,
    ) -> bool {
        // Only the debug check below reads `what`.
        let _ = what;
        let key = (marks(), children_key);
        if self.0.get() == Some(key) {
            #[cfg(debug_assertions)]
            {
                let fresh = children.iter().all(|child| ask(child.as_ref()));
                debug_assert!(
                    fresh,
                    "iron: the {what} record of a container outlived a change (a child \
                     answers differently with no mark and no wake): mark the widget where \
                     the change happens, or advance OutsideMarks when it comes from outside \
                     the tree"
                );
            }
            return true;
        }
        let answer = children.iter().all(|child| ask(child.as_ref()));
        if answer {
            self.0.set(Some(key));
        }
        answer
    }
}

/// Container variant of [`Retained`]: whoever has children keeps a
/// `RetainedContainer`, which besides the marks remembers, by (mark counter,
/// children signature), that the subtree was clean/idle, so the query
/// does not walk the children again while nothing has been marked.
#[derive(Debug, Default)]
pub struct RetainedContainer {
    own: Retained,
    clean_record: SubtreeRecord,
    idle_record: SubtreeRecord,
}

impl Clone for RetainedContainer {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for RetainedContainer {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::ops::Deref for RetainedContainer {
    type Target = Retained;
    fn deref(&self) -> &Retained {
        &self.own
    }
}

impl std::ops::DerefMut for RetainedContainer {
    fn deref_mut(&mut self) -> &mut Retained {
        &mut self.own
    }
}

impl RetainedContainer {
    /// New marks (everything dirty), with no record.
    pub fn new() -> Self {
        Self::default()
    }
    /// Summarizes the children's ids: changes when the list changes, even without a mark.
    pub fn children_key(children: &[Box<dyn crate::core::widget::Widget>]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        children.len().hash(&mut hasher);
        for child in children {
            child.id().hash(&mut hasher);
        }
        hasher.finish()
    }
    /// The container and all descendants can be skipped by layout.
    pub fn clean(&self, children: &[Box<dyn crate::core::widget::Widget>]) -> bool {
        if !self.own.is_clean() {
            return false;
        }
        self.clean_record
            .holds(children, Self::children_key(children), "clean", |child| {
                child.retained_layout() && child.layout_clean()
            })
    }
    /// The container and all descendants are idle for `tick`.
    pub fn idle(&self, children: &[Box<dyn crate::core::widget::Widget>]) -> bool {
        if self.own.flags().needs_tick() {
            return false;
        }
        self.idle_record
            .holds(children, Self::children_key(children), "idle", |child| {
                child.dirty_flags().is_some() && child.tick_idle()
            })
    }
}

/// Advances every widget of `children` through the scheduler
/// ([`tick_child`](crate::core::widget::tick_child)) and returns whether any
/// is still animating. A wrapper that owns children ticks them with this, never
/// with `child.tick(dt)`: only the scheduler settles a leaf (clears its
/// [`Dirty::TICK`] bit when its `tick` returns `false`) and skips one that is
/// idle. A leaf ticked directly is never idle, so neither is its wrapper nor
/// anything above it: every tick pass visits them, marks their paint and
/// advances [`marks`], which drops the idle and clean records of every
/// [`RetainedContainer`]. For a single child, call `tick_child` itself.
pub fn tick_children(children: &mut [Box<dyn crate::core::widget::Widget>], dt: f32) -> bool {
    children.iter_mut().fold(false, |active, child| {
        crate::core::widget::tick_child(child.as_mut(), dt) | active
    })
}

/// Implements, inside `impl Widget for X`, the retained contract of a widget
/// **container** whose `$field` field is a [`RetainedContainer`] and whose children
/// are in `$children` (`Vec<Box<dyn Widget>>`). The container's `layout` uses
/// `RetainedContainer::clean` + `recall`/`record` (see `Md3Card`).
#[macro_export]
macro_rules! retained_container {
    ($field:ident, $children:ident) => {
        fn dirty_flags(&self) -> Option<&$crate::core::dirty::DirtyFlags> {
            Some(self.$field.flags())
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            self.$field.clean(&self.$children)
        }
        fn tick_idle(&self) -> bool {
            self.$field.idle(&self.$children)
        }
    };
}

/// Implements, inside `impl Widget for X`, the retained contract of a widget
/// **leaf** that keeps a [`Retained`] in the given field: `dirty_flags`,
/// `retained_layout`, `layout_clean` and `tick_idle`.
///
/// ```text
/// impl Widget for MyWidget {
///     iron_engine_core::retained_leaf!(retained);
///     // layout: recall/record; every &mut method that changes state: self.retained.mark(..)
/// }
/// ```
#[macro_export]
macro_rules! retained_leaf {
    ($field:ident) => {
        fn dirty_flags(&self) -> Option<&$crate::core::dirty::DirtyFlags> {
            Some(self.$field.flags())
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            self.$field.is_clean()
        }
        fn tick_idle(&self) -> bool {
            !self.$field.flags().needs_tick()
        }
    };
    // A leaf with public fields: `layout_clean` also asks whether
    // `self.$key()` still is the key its last layout noted
    // ([`Retained::note_fields`](crate::core::dirty::Retained::note_fields)).
    ($field:ident, fields = $key:ident) => {
        fn dirty_flags(&self) -> Option<&$crate::core::dirty::DirtyFlags> {
            Some(self.$field.flags())
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            self.$field.is_clean() && self.$field.fields_match(self.$key())
        }
        fn tick_idle(&self) -> bool {
            !self.$field.flags().needs_tick()
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_start_dirty_and_clear_by_kind() {
        let flags = DirtyFlags::new();
        assert!(flags.get().contains(Dirty::ALL));
        flags.clear(Dirty::LAYOUT);
        assert!(!flags.is_dirty(Dirty::LAYOUT));
        assert!(flags.is_dirty(Dirty::PAINT | Dirty::TEXT));
        flags.clear(Dirty::ALL);
        assert!(flags.get().is_empty());
    }

    #[test]
    fn a_clone_marks_the_same_state_and_bumps_the_epoch() {
        let flags = DirtyFlags::new();
        flags.clear(Dirty::ALL);
        let handle = flags.clone();
        let before = marks();
        handle.mark(Dirty::PAINT);
        assert!(flags.is_dirty(Dirty::PAINT));
        assert!(!flags.is_dirty(Dirty::LAYOUT));
        assert_eq!(marks(), before + 1);
        flags.clear(Dirty::PAINT);
        assert_eq!(marks(), before + 1, "clearing is not a mark");
    }
}
