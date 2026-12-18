//! The animations of this thread that tools can see: the inspector panel and
//! the MCP server read and drive them through here.
//!
//! The owner of a group of animations registers itself once, when it gets its
//! first one. The list keeps only weak references, nothing in it runs per
//! frame, and dead entries go away when another group registers or when the
//! list is read. An idle application pays nothing.

use super::timeline::{global_time_scale, set_global_time_scale};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// What an animation is doing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationState {
    /// Advancing on the frame clock.
    Playing,
    /// Stopped by a pause; it continues when played.
    Paused,
    /// Nothing left to do.
    Finished,
}

impl AnimationState {
    /// Stable name: `"playing"`, `"paused"` or `"finished"`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Finished => "finished",
        }
    }
}

/// One line of the list of animations.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationInfo {
    /// Identifier for this run, unique on the thread.
    pub id: u64,
    /// Name given by the owner; empty when it gave none.
    pub name: String,
    /// `"tween"`, `"timeline"` or `"animation"` for any other kind.
    pub kind: &'static str,
    /// What it is doing.
    pub state: AnimationState,
    /// Playhead over all iterations, in seconds.
    pub time: f32,
    /// Seconds over all iterations; one iteration when it repeats forever.
    pub duration: f32,
    /// Its own speed multiplier.
    pub speed: f32,
    /// Labels and their times, for a timeline.
    pub labels: Vec<(String, f32)>,
    /// Whether tools can move its playhead.
    pub seekable: bool,
}

/// What a tool asks of one animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnimationCommand {
    /// Moves the playhead to this time, without firing skipped callbacks.
    Seek(f32),
    /// Pauses or plays.
    SetPaused(bool),
    /// Sets its own speed multiplier.
    SetSpeed(f32),
}

/// A group of animations that shows up to tools.
pub trait AnimationSource {
    /// Appends a line for each animation of the group.
    fn list_animations(&self, out: &mut Vec<AnimationInfo>);
    /// Applies `command` if `id` is in the group; `false` otherwise.
    fn control_animation(&self, id: u64, command: AnimationCommand) -> bool;
    /// Asks the host for a frame, because something may have to move again.
    fn wake_animations(&self);
}

#[derive(Default)]
struct Sources {
    list: Vec<Weak<dyn AnimationSource>>,
    /// Length that triggers the next sweep of dead entries.
    sweep_at: usize,
}

iron_thread_store::thread_store! {
    static SOURCES: RefCell<Sources> = RefCell::default();
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
    static SPEED_BEFORE_PAUSE: Cell<Option<f32>> = const { Cell::new(None) };
}

const MIN_SWEEP: usize = 16;

/// A new identifier for an animation on this thread.
pub fn next_animation_id() -> u64 {
    NEXT_ID.with(|next| next.replace(next.get().wrapping_add(1)))
}

/// Makes a group visible to tools, holding only a weak reference. Call it once.
pub fn register_animation_source(source: Weak<dyn AnimationSource>) {
    SOURCES.with(|sources| {
        let mut sources = sources.borrow_mut();
        // Amortized: the sweep runs after the list has doubled.
        if sources.list.len() >= sources.sweep_at.max(MIN_SWEEP) {
            sources.list.retain(|s| s.strong_count() > 0);
            sources.sweep_at = sources.list.len().saturating_mul(2);
        }
        sources.list.push(source);
    });
}

/// The live groups. Taken out first, so a group may register while being read.
fn live_sources() -> Vec<Rc<dyn AnimationSource>> {
    SOURCES.with(|sources| {
        let mut sources = sources.borrow_mut();
        sources.list.retain(|s| s.strong_count() > 0);
        sources.list.iter().filter_map(Weak::upgrade).collect()
    })
}

/// How many groups are alive.
pub fn animation_source_count() -> usize {
    live_sources().len()
}

/// Entries of the list, alive or waiting for a sweep.
pub fn registered_source_slots() -> usize {
    SOURCES.with(|sources| sources.borrow().list.len())
}

/// The animations of this thread; finished ones only if `include_finished`.
pub fn list_animations(include_finished: bool) -> Vec<AnimationInfo> {
    let mut out = Vec::new();
    for source in live_sources() {
        source.list_animations(&mut out);
    }
    if !include_finished {
        out.retain(|a| a.state != AnimationState::Finished);
    }
    out
}

fn control(id: u64, command: AnimationCommand) -> bool {
    live_sources()
        .iter()
        .any(|source| source.control_animation(id, command))
}

/// Moves an animation's playhead, without firing skipped callbacks.
pub fn seek_animation(id: u64, time: f32) -> bool {
    time.is_finite() && control(id, AnimationCommand::Seek(time.max(0.0)))
}

/// Moves a timeline's playhead to one of its labels; `false` if it has none by that name.
pub fn seek_animation_label(id: u64, label: &str) -> bool {
    let time = list_animations(true)
        .into_iter()
        .find(|a| a.id == id)
        .and_then(|a| a.labels.into_iter().find(|(name, _)| name == label))
        .map(|(_, time)| time);
    time.is_some_and(|time| seek_animation(id, time))
}

/// Pauses or plays one animation.
pub fn set_animation_paused(id: u64, paused: bool) -> bool {
    control(id, AnimationCommand::SetPaused(paused))
}

/// Sets one animation's speed multiplier. Negative or non-finite values are refused.
pub fn set_animation_speed(id: u64, speed: f32) -> bool {
    speed.is_finite() && speed >= 0.0 && control(id, AnimationCommand::SetSpeed(speed))
}

/// Asks every group for a frame.
pub(super) fn wake_all_sources() {
    for source in live_sources() {
        source.wake_animations();
    }
}

/// Stops every animation of the thread, without touching their own pause
/// state. No frames are requested until [`resume_all_animations`].
pub fn pause_all_animations() {
    let speed = global_time_scale();
    if speed > 0.0 {
        SPEED_BEFORE_PAUSE.with(|before| before.set(Some(speed)));
        set_global_time_scale(0.0);
    }
}

/// Undoes [`pause_all_animations`], going back to the previous global speed.
pub fn resume_all_animations() {
    if global_time_scale() <= 0.0 {
        let speed = SPEED_BEFORE_PAUSE.with(Cell::take).unwrap_or(1.0);
        set_global_time_scale(speed);
    }
}

/// Whether the global speed is 0.
pub fn animations_paused() -> bool {
    global_time_scale() <= 0.0
}
