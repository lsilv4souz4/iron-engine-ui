//! `Md3Deferred`, deferred mounting of a heavy block.
//!
//! Before entering the viewport the block is just a space of `placeholder_height`
//! dp, with no children in the layout. The factory runs **once**, when the rectangle of the
//! placeholder intersects the visible clip (`clip`) during a paint.
//!
//! Visibility: the same signal as the indicators and the skeleton
//! (`iron_engine_core::core::visibility::PaintVisibility`). With the host's waker
//! (`set_wakeup_notifier`), the paint that finds the block visible requests the
//! mounting frame and `tick` does not stay active; without a waker (tests),
//! the path below applies.
//!
//! No polling and no timer. Painting marks the wish; `tick` (called
//! by the host every frame) returns `true` exactly once to request the frame
//! in which mounting happens. That frame is the layout one: `prepare_layout`
//! mounts the child and returns `true` to measure again. Once mounted, the
//! widget delegates to the container and goes back to being retained and idle. A block that is
//! already in the viewport on the first frame mounts on the second.
//!
//! The block is its container's node, so it answers for the retained
//! contract with the container's marks before the mount too: a placeholder
//! nothing asked for (out of sight) is clean and idle, and the paint that
//! finds it in view marks its layout, so the next frame runs the layout pass
//! whose `prepare_layout` mounts it.
//!
//! Accessibility: the placeholder publishes no node; only the mounted child
//! appears in the semantic tree.
//!
//! First visit without a hitch: with [`Md3Deferred::with_staggered`], several
//! blocks visible in the same frame mount one per frame (the others request the
//! next frame), instead of adding their cost into a single frame.
//! [`Md3Deferred::background`] prepares the block's data on the conductor's
//! compute executor, starting at construction; the factory receives the
//! result on the UI thread (on `wasm32`, without threads, the work
//! runs at construction).
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use iron_engine_core::core::visibility::PaintVisibility;

use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use std::collections::HashMap;

/// Default height of the placeholder, in dp.
pub const DEFAULT_PLACEHOLDER_HEIGHT: f32 = 120.0;

use iron_engine_runtime::conductor::{CancellationToken, TaskScope};

type Factory = Box<dyn FnOnce() -> Box<dyn Widget>>;
/// Queries the background job (`true`: wait for it): `None` while it
/// runs; `Some(None)` if it failed (nothing to mount).
type Poll = Box<dyn FnMut(bool) -> Option<Option<Factory>>>;
/// What the block shares with the end of its background job.
#[derive(Default)]
struct JobSignal {
    /// The host's waker.
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Painting asked for the mount: the end of the job wakes the host.
    /// A block nobody asked for (out of sight) wakes nobody: its frame
    /// would repaint the page for nothing.
    owed: AtomicBool,
    /// The job's reply is resolved (its end has run).
    done: AtomicBool,
}

type WakeSlot = Arc<JobSignal>;

/// Sends the background job (`Some`: to the executor, waking the host at the end;
/// `None`: runs on the UI thread when queried).
type Start = Box<dyn FnOnce(Option<WakeSlot>, CancellationToken) -> Poll>;

/// Where the content comes from.
enum Source {
    Factory(Factory),
    /// Background job not yet sent.
    Start(Start),
    Background(Poll),
}

iron_thread_store::thread_store! {
    /// The layout run of the last staggered mount on this thread.
    static LAST_STAGGERED: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Longest wait for a background job when there is no host to wake.
const BACKGROUND_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Container that mounts the child on demand, using the deferred factory.
pub struct Md3Deferred {
    /// A single container that receives the child when it is mounted.
    content: Box<dyn Widget>,
    factory: Option<Source>,
    placeholder_height: f32,
    wanted: Cell<bool>,
    /// Single visibility signal, pessimistic: only painting
    /// inside the clip turns it on.
    visibility: PaintVisibility,
    mounted: bool,
    /// One block per frame (see [`Md3Deferred::with_staggered`]).
    staggered: bool,
    /// Mounting was deferred by another block or by the background job.
    waiting: bool,
    /// The last mount attempt found the hosted background job still
    /// running; its end wakes the host (see [`JobSignal`]).
    job_running: bool,
    wake: WakeSlot,
    /// Owner of the background job: a block dropped before its job ran
    /// (the page was left) skips it.
    scope: TaskScope,
}

impl std::fmt::Debug for Md3Deferred {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Deferred")
            .field("mounted", &self.mounted)
            .field("placeholder_height", &self.placeholder_height)
            .finish_non_exhaustive()
    }
}

impl Md3Deferred {
    /// `factory` creates the content; it is called at most once.
    pub fn new(factory: impl FnOnce() -> Box<dyn Widget> + 'static) -> Self {
        Self::from_source(Source::Factory(Box::new(factory)))
    }

    fn from_source(source: Source) -> Self {
        let placeholder_height = DEFAULT_PLACEHOLDER_HEIGHT;
        let mut body = FlexContainer::col();
        body.style.height = CssValue::Dp(placeholder_height);
        body.style.flex_shrink = 0.0;
        Self {
            content: Box::new(body),
            factory: Some(source),
            placeholder_height,
            wanted: Cell::new(false),
            visibility: PaintVisibility::pessimistic(),
            mounted: false,
            staggered: false,
            waiting: false,
            job_running: false,
            wake: Arc::default(),
            scope: TaskScope::new(),
        }
    }

    /// `job` prepares the data off the UI thread (conductor's
    /// compute executor, sent when the host installs the
    /// waker, before the first frame); `factory` builds the content with
    /// the result when the block becomes visible. Without a host (tests, headless
    /// use) or if the executor refuses the job, it runs on the UI
    /// thread, at mount time; if the job panics, the block stays
    /// empty.
    pub fn background<T: Send + 'static>(
        job: impl FnOnce() -> T + Send + 'static,
        factory: impl FnOnce(T) -> Box<dyn Widget> + 'static,
    ) -> Self {
        let start: Start = Box::new(move |hosted: Option<WakeSlot>, token| {
            let mut factory = Some(factory);
            let job = Arc::new(Mutex::new(Some(job)));
            let reply = hosted.map(|wake| {
                let worker = job.clone();
                iron_engine_runtime::conductor::spawn_with_token(
                    iron_engine_runtime::conductor::Traits::compute(),
                    token,
                    move || {
                        let job = worker.lock().ok().and_then(|mut slot| slot.take());
                        job.map(|job| job())
                    },
                    // The reply is resolved before `then` runs (in every
                    // case, a panic too): wake the host so the frame that
                    // mounts the block comes even without other activity,
                    // but only for a block painting asked for. A block that
                    // asks later finds the reply already resolved.
                    move || {
                        wake.done.store(true, Ordering::SeqCst);
                        if !wake.owed.load(Ordering::SeqCst) {
                            return;
                        }
                        let waker = wake.wake.lock().ok().and_then(|slot| slot.clone());
                        if let Some(waker) = waker {
                            waker();
                        }
                    },
                )
            });
            match reply {
                Some(Ok(reply)) => {
                    let mut reply = Some(reply);
                    Box::new(move |wait| {
                        let answer = if wait {
                            reply.take()?.recv_timeout(BACKGROUND_WAIT)
                        } else {
                            let answer = reply.as_ref()?.try_take()?;
                            reply = None;
                            answer
                        };
                        let factory = factory.take()?;
                        Some(match answer {
                            Ok(Some(value)) => Some(Box::new(move || factory(value)) as Factory),
                            _ => None,
                        })
                    }) as Poll
                }
                // No host, or refused: the job runs on this thread.
                _ => Box::new(move |_| {
                    let job = job.lock().ok().and_then(|mut slot| slot.take());
                    let factory = factory.take()?;
                    Some(job.map(|job| {
                        let value = job();
                        Box::new(move || factory(value)) as Factory
                    }))
                }),
            }
        });
        Self::from_source(Source::Start(start))
    }

    /// Sends the background job (once): to the executor when hosted.
    fn start(&mut self, hosted: bool) {
        if !matches!(self.factory, Some(Source::Start(_))) {
            return;
        }
        if let Some(Source::Start(start)) = self.factory.take() {
            let wake = hosted.then(|| self.wake.clone());
            self.factory = Some(Source::Background(start(wake, self.scope.token())));
        }
    }

    /// Staggered blocks mount at most one per frame (the first to
    /// ask); the rest wait for the next frame. Default `false`: every
    /// visible block mounts in the frame in which it appears.
    pub fn with_staggered(mut self, staggered: bool) -> Self {
        self.staggered = staggered;
        self
    }

    /// The background job (from [`Md3Deferred::background`]) has finished, or
    /// there is no background job.
    pub fn is_ready(&mut self) -> bool {
        self.poll_ready(false)
    }

    /// Like [`Md3Deferred::is_ready`]; `wait` blocks until the job ends.
    fn poll_ready(&mut self, wait: bool) -> bool {
        if wait {
            // Never hosted: the job runs here, now.
            self.start(false);
        }
        match &mut self.factory {
            Some(Source::Start(_)) => false,
            Some(Source::Background(poll)) => match poll(wait) {
                None => false,
                Some(result) => {
                    self.factory = result.map(Source::Factory);
                    if self.factory.is_none() {
                        // Failed job: nothing to mount, the block stays empty.
                        self.factory = Some(Source::Factory(Box::new(|| {
                            Box::new(FlexContainer::col()) as Box<dyn Widget>
                        })));
                    }
                    true
                }
            },
            _ => true,
        }
    }

    /// Height of the space reserved while the block has not been mounted, in dp.
    pub fn with_placeholder_height(mut self, px: f32) -> Self {
        if px.is_finite() && px >= 0.0 {
            self.placeholder_height = px;
            if !self.mounted {
                if let Some(body) = self.body_mut() {
                    body.style.height = CssValue::Dp(px);
                    body.mark_dirty(Dirty::LAYOUT);
                }
            }
        }
        self
    }

    /// `true` after the factory has run (once, forever).
    pub fn is_mounted(&self) -> bool {
        self.mounted
    }

    fn body_mut(&mut self) -> Option<&mut FlexContainer> {
        self.content.as_any_mut().downcast_mut::<FlexContainer>()
    }

    /// Mounts if it can now; `false` when mounting is left for another
    /// frame (background job running, or another staggered block already
    /// mounted in this pass).
    fn try_mount(&mut self) -> bool {
        // Without a host wakeup (headless, tests) nothing would ask for the
        // later frame: wait for the job and mount now.
        let hosted = self.visibility.has_wakeup();
        if !self.poll_ready(!hosted) {
            self.job_running = true;
            return false;
        }
        self.job_running = false;
        if self.staggered && hosted {
            // One staggered mount per layout run (per frame). A
            // 1 ms wall-clock gap stood for "another frame": a layout run
            // longer than that (a loaded machine, a long page, the passes of
            // the fixed point) mounted several blocks in one frame.
            let run = iron_engine_core::core::widget::layout_run();
            let free = LAST_STAGGERED.with(|last| last.get() != Some(run));
            if !free {
                return false;
            }
        }
        self.mount();
        if self.staggered {
            LAST_STAGGERED
                .with(|last| last.set(Some(iron_engine_core::core::widget::layout_run())));
        }
        true
    }

    /// Painting asked for the mount and it has not happened yet.
    fn mount_owed(&self) -> bool {
        !self.mounted && self.wanted.get()
    }

    /// Painting asks for the mount (once); `true` the first time.
    fn ask_mount(&self) -> bool {
        self.wake.owed.store(true, Ordering::SeqCst);
        !self.wanted.replace(true)
    }

    /// A mount is owed that a layout pass can make now. Not while the hosted
    /// background job runs: `job_running` is UI-thread state, cleared
    /// by `tick` once the job's end is seen, so the answers of
    /// `layout_clean` and `tick_idle` never change under a container's
    /// record from another thread.
    fn mount_due(&self) -> bool {
        self.mount_owed() && !self.job_running
    }

    /// On the UI thread, the job's end becomes a layout mark (the pass
    /// that mounts the block).
    fn see_job_end(&mut self) {
        if self.job_running && self.wake.done.load(Ordering::SeqCst) {
            self.job_running = false;
            // The pass this mark asks for mounts the block (or, staggered,
            // waits again for its turn): no extra frame.
            self.waiting = false;
            self.content.mark_dirty(Dirty::LAYOUT);
        }
    }

    /// A mount is owed that only a later frame can make: deferred by another
    /// staggered block, or with no host wake to ask for it. Not while the
    /// background job runs: its end wakes the host (the block asked
    /// for a frame and a layout pass every frame until then).
    fn tick_pending(&self) -> bool {
        self.mount_due() && (self.waiting || !self.visibility.has_wakeup())
    }

    fn mount(&mut self) {
        self.mounted = true;
        let Some(Source::Factory(factory)) = self.factory.take() else {
            return;
        };
        let child = factory();
        if let Some(body) = self.body_mut() {
            body.style.height = CssValue::Auto;
            body.add_child_box(child);
            body.mark_dirty(Dirty::LAYOUT);
        }
    }
}

impl Widget for Md3Deferred {
    // Its `render` records whether it is on screen.
    fn renders_out_of_sight(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.content.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.content.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.content.cursor_at(point, rect)
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.content.layout(engine, ctx)
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut slot) = self.wake.wake.lock() {
            *slot = Some(wake.clone());
        }
        self.start(true);
        self.visibility.set_wakeup(wake.clone());
        self.content.set_wakeup_notifier(wake);
    }

    // Transparent wrapper: `layout` returns the content's node and `id` is
    // the content's id, so the children are the content's own children (the
    // paint, hit and box walks index the layout node's children). Exposing
    // the content itself here paired each widget with its first child's node.
    fn children(&self) -> &[Box<dyn Widget>] {
        self.content.children()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.content.children_mut()
    }

    // A theme scope wrapped here keeps its theme.
    fn scoped_theme(&self, inherited: &ThemeManager) -> Option<std::rc::Rc<ThemeManager>> {
        self.content.scoped_theme(inherited)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.mounted && self.visibility.note(rect, clip) && self.ask_mount() {
            // An unmounted block that nothing asked for is clean, so
            // the paint that asks marks the layout: the next frame lays the
            // tree out and `prepare_layout` mounts it.
            self.content.mark_dirty(Dirty::LAYOUT);
        }
        self.content.render(rect, clip, theme, out);
    }

    fn prepare_layout(&mut self, boxes: &HashMap<WidgetId, LayoutRect>) -> bool {
        let mut again = false;
        if !self.mounted && self.wanted.get() {
            if self.try_mount() {
                self.waiting = false;
                again = true;
            } else {
                // Another frame mounts it: `tick` asks for it.
                self.waiting = true;
            }
        }
        again | self.content.prepare_layout(boxes)
    }

    fn tick(&mut self, dt: f32) -> bool {
        // A mount request not yet served asks for a frame, but only without
        // a host waker: with one, the painting itself already asked for the frame
        // of the mount and `tick` does not need to stay active (no extra frame).
        // A deferred mount (staggered block or background job) asks for the
        // next frame until it happens.
        self.see_job_end();
        self.tick_pending() | iron_engine_core::core::widget::tick_child(self.content.as_mut(), dt)
    }

    /// A transparent wrapper shares the content's marks (the same node and id);
    /// mounting marks the content with `Dirty::LAYOUT`.
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        self.content.dirty_flags()
    }

    /// The block is the content's node (same id, layout node and
    /// paint), so it answers for the retained contract with the content's
    /// marks, mounted or not.
    fn retained_layout(&self) -> bool {
        self.content.retained_layout()
    }

    /// Clean like the content, except while a mount painting asked
    /// for is due: `prepare_layout`, which mounts, runs only on a pass
    /// that lays the tree out. A placeholder nothing asked for (out of sight)
    /// is clean, and the paint that asks marks the layout. Clean too
    /// while the background job runs (a pass could not mount yet); the
    /// job's end wakes the host and the woken frame lays the block out.
    fn layout_clean(&self) -> bool {
        !self.mount_due() && self.content.layout_clean()
    }

    /// Idle when no mount is being waited for and the content is idle.
    /// While the job runs, `tick` is asked (it looks for the job's end and
    /// asks for no frame).
    fn tick_idle(&self) -> bool {
        !self.tick_pending() && !self.job_running && self.content.tick_idle()
    }

    /// Before the mount, painting is what notes the visibility that asks for it.
    fn retains_paint(&self) -> bool {
        self.mounted && self.content.retains_paint()
    }

    /// The block paints nothing of its own (the content does).
    fn paints_self(&self) -> bool {
        self.content.paints_self()
    }

    /// Once mounted, the subtree can be copied whole like the
    /// content's; before, painting must reach the placeholder.
    fn paint_subtree_cacheable(&self) -> bool {
        self.mounted && self.content.paint_subtree_cacheable()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::time::Instant;
    use std::rc::Rc;
    use std::time::Duration;

    fn counted(builds: &Rc<Cell<usize>>) -> impl FnOnce() -> Box<dyn Widget> + 'static {
        let builds = builds.clone();
        move || {
            builds.set(builds.get() + 1);
            Box::new(FlexContainer::col()) as Box<dyn Widget>
        }
    }

    #[test]
    fn staggered_blocks_mount_one_per_pass() {
        LAST_STAGGERED.with(|last| last.set(None));
        let builds = Rc::new(Cell::new(0));
        let boxes = HashMap::new();
        let mut blocks: Vec<Md3Deferred> = (0..3)
            .map(|_| Md3Deferred::new(counted(&builds)).with_staggered(true))
            .collect();
        for block in &mut blocks {
            // Staggering needs a host to ask for the later frames.
            block.set_wakeup_notifier(Arc::new(|| {}));
            block.wanted.set(true);
        }
        let mut passes = 0;
        while blocks.iter().any(|b| !b.is_mounted()) && passes < 10 {
            iron_engine_core::core::widget::begin_layout_run();
            let before = builds.get();
            for block in &mut blocks {
                block.prepare_layout(&boxes);
            }
            assert_eq!(builds.get(), before + 1, "one mount per layout pass");
            // The fixed point runs prepare_layout again in the same
            // run, however long it takes: still one mount.
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::sleep(Duration::from_millis(2));
            for block in &mut blocks {
                block.prepare_layout(&boxes);
            }
            assert_eq!(builds.get(), before + 1, "one mount per layout run");
            // Every block still waiting asks for the next frame.
            for block in &mut blocks {
                assert_eq!(block.tick(0.016), !block.is_mounted());
            }
            passes += 1;
        }
        assert_eq!((builds.get(), passes), (3, 3));
    }

    #[test]
    fn unstaggered_blocks_all_mount_in_one_pass() {
        let builds = Rc::new(Cell::new(0));
        let boxes = HashMap::new();
        let mut blocks: Vec<Md3Deferred> =
            (0..3).map(|_| Md3Deferred::new(counted(&builds))).collect();
        for block in &mut blocks {
            block.wanted.set(true);
            block.prepare_layout(&boxes);
        }
        assert_eq!(builds.get(), 3);
    }

    /// The wrapper shares the content's id and layout node, so its children
    /// are the content's children: the mounted widget itself, whose node is
    /// the first child of that layout node.
    #[test]
    fn mounted_child_is_a_direct_child() {
        let inner = FlexContainer::col();
        let id = inner.id();
        let mut block = Md3Deferred::new(move || Box::new(inner) as Box<dyn Widget>);
        assert!(block.children().is_empty(), "nothing before the mount");
        block.wanted.set(true);
        block.prepare_layout(&HashMap::new());
        let ids: Vec<WidgetId> = block.children().iter().map(|c| c.id()).collect();
        assert_eq!(ids, vec![id]);
        assert_eq!(block.id(), block.content.id());
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "the test sleeps; wasm32 cannot block"
    )]
    fn background_data_reaches_the_factory_on_mount() {
        let seen = Rc::new(Cell::new(0u64));
        let out = seen.clone();
        let mut block = Md3Deferred::background(
            || (1..=1000u64).sum::<u64>(),
            move |sum| {
                out.set(sum);
                Box::new(FlexContainer::col()) as Box<dyn Widget>
            },
        );
        assert!(!block.is_mounted(), "construction mounts nothing");
        block.wanted.set(true);
        let boxes = HashMap::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !block.is_mounted() && Instant::now() < deadline {
            block.prepare_layout(&boxes);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(block.is_mounted());
        assert_eq!(seen.get(), 500_500);
        assert_eq!(block.content.children().len(), 1);
    }

    fn hosted_counter(block: &mut Md3Deferred) -> Arc<std::sync::atomic::AtomicUsize> {
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = wakes.clone();
        block.set_wakeup_notifier(Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        wakes
    }

    fn wait_until(mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        done()
    }

    /// While the background job of a block painting asked for runs,
    /// the block asks for no frame: the end of the job wakes the host. It
    /// asked for a frame and a layout pass every frame (the gallery's
    /// `canvas` page at rest under load: 10 layouts in 10 frames).
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "the test sleeps; wasm32 cannot block"
    )]
    fn a_running_background_job_asks_for_no_frame() {
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let mut block = Md3Deferred::background(
            move || gate.recv().is_ok(),
            |_| Box::new(FlexContainer::col()) as Box<dyn Widget>,
        );
        let wakes = hosted_counter(&mut block);
        block.ask_mount();
        let boxes = HashMap::new();
        block.prepare_layout(&boxes);
        assert!(!block.is_mounted(), "the job is still running");
        assert!(!block.tick(0.016), "no frame while the job runs");
        assert!(!block.mount_due(), "a layout pass cannot mount yet");
        assert!(release.send(()).is_ok());
        let woken = || wakes.load(std::sync::atomic::Ordering::SeqCst) == 1;
        assert!(wait_until(woken), "the end of the job wakes the host");
        // Nothing changes under a container's record until the UI thread
        // sees the end, in the woken frame's tick.
        assert!(!block.mount_due());
        assert!(!block.tick(0.016));
        assert!(block.mount_due(), "the woken frame lays the block out");
        block.prepare_layout(&boxes);
        assert!(block.is_mounted());
        assert!(!block.tick(0.016));
    }

    /// A block nobody asked for (out of sight) is not mounted when its
    /// job ends, so the end wakes nobody. It woke the host, whose frame
    /// repainted the page for nothing (`widget_marks: 1`, no widget
    /// repainted: the gallery's `data_r9` page at rest under load).
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "the test sleeps; wasm32 cannot block"
    )]
    fn the_job_of_a_block_out_of_sight_wakes_nobody() {
        let mut block = Md3Deferred::background(
            || 7u32,
            |_| Box::new(FlexContainer::col()) as Box<dyn Widget>,
        );
        let wakes = hosted_counter(&mut block);
        let signal = block.wake.clone();
        let ended = || signal.done.load(std::sync::atomic::Ordering::SeqCst);
        assert!(wait_until(ended));
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 0);
        // Scrolled into view later: it mounts at once, nothing to wait for.
        block.ask_mount();
        block.prepare_layout(&HashMap::new());
        assert!(block.is_mounted());
    }
}
