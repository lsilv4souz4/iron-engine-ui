//! [`ClipPlayer`]: plays [`AnimationClip`]s over time on a scene.
//!
//! A shared handle, like [`SceneHandle`]: the app keeps
//! one to press play or pause from a button, and the
//! [`Md3Scene3D`](crate::Md3Scene3D) that shows the scene advances it on its
//! frames. A paused or finished player costs nothing: the view's `tick`
//! returns `false` and no frame is asked for.
//!
//! Reduced motion: when the platform asks for less motion, a clip that does
//! not repeat jumps to its last pose, and a repeating clip stays on its
//! first pose (a 3D pose has nothing to fade).

use crate::animation::AnimationClip;
use crate::widget::{set_keyed_wake, SceneHandle};
use iron_engine_core::core::widget::WidgetId;
use std::sync::{Arc, Mutex, MutexGuard};

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Playing {
    clip: usize,
    time: f32,
    running: bool,
    repeat: bool,
}

struct State {
    clips: Vec<Arc<AnimationClip>>,
    now: Option<Playing>,
    /// Playback rate, kept across plays (set by [`ClipPlayer::set_speed`]).
    speed: f32,
    /// The pose of `now` must be written before the next frame.
    dirty: bool,
    /// One wake per view playing this player.
    wakes: Vec<(WidgetId, Wake)>,
}

/// Plays clips on a scene. Cheap to clone; clones share the state.
#[derive(Clone)]
pub struct ClipPlayer {
    state: Arc<Mutex<State>>,
}

impl std::fmt::Debug for ClipPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.lock();
        f.debug_struct("ClipPlayer")
            .field("clips", &s.clips.len())
            .field("now", &s.now)
            .finish()
    }
}

impl ClipPlayer {
    /// A stopped player for `clips`.
    pub fn new(clips: Vec<AnimationClip>) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                clips: clips.into_iter().map(Arc::new).collect(),
                now: None,
                speed: 1.0,
                dirty: false,
                wakes: Vec::new(),
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn wake(&self) {
        let wakes: Vec<Wake> = self.lock().wakes.iter().map(|(_, w)| w.clone()).collect();
        for w in wakes {
            w();
        }
    }

    /// Sets the wake of view `id` (replacing the one it set before).
    pub(crate) fn set_wake(&self, id: WidgetId, wake: Wake) {
        set_keyed_wake(&mut self.lock().wakes, id, wake);
    }

    /// Forgets the wake of view `id` (the view is gone).
    pub(crate) fn remove_wake(&self, id: WidgetId) {
        self.lock().wakes.retain(|(owner, _)| *owner != id);
    }

    /// The clip names, in order.
    pub fn clip_names(&self) -> Vec<String> {
        self.lock()
            .clips
            .iter()
            .map(|c| c.name().to_owned())
            .collect()
    }

    /// Plays clip `index` from the start; `repeat` loops it. `false` when
    /// there is no such clip.
    pub fn play_index(&self, index: usize, repeat: bool) -> bool {
        {
            let mut s = self.lock();
            if index >= s.clips.len() {
                return false;
            }
            s.now = Some(Playing {
                clip: index,
                time: 0.0,
                running: true,
                repeat,
            });
            s.dirty = true;
        }
        self.wake();
        true
    }

    /// Plays the clip named `name` from the start.
    pub fn play(&self, name: &str, repeat: bool) -> bool {
        let index = self.lock().clips.iter().position(|c| c.name() == name);
        index.is_some_and(|i| self.play_index(i, repeat))
    }

    /// Holds the current pose.
    pub fn pause(&self) {
        if let Some(p) = &mut self.lock().now {
            p.running = false;
        }
    }

    /// Continues after [`pause`](Self::pause).
    pub fn resume(&self) {
        let resumed = match &mut self.lock().now {
            Some(p) if !p.running => {
                p.running = true;
                true
            }
            _ => false,
        };
        if resumed {
            self.wake();
        }
    }

    /// Playback rate (1 = authored speed; negative values are taken as 0).
    /// The rate is kept when a clip starts, and applies to the next plays too.
    pub fn set_speed(&self, speed: f32) {
        self.lock().speed = if speed.is_finite() {
            speed.max(0.0)
        } else {
            1.0
        };
    }

    /// Jumps to `time` seconds in the current clip. The time is kept in
    /// `[0, duration]`: an infinite time goes to the end of the clip.
    pub fn seek(&self, time: f32) {
        {
            let mut s = self.lock();
            let s = &mut *s;
            let Some(p) = &mut s.now else { return };
            let duration = s.clips.get(p.clip).map_or(0.0, |c| c.duration());
            p.time = if time.is_finite() {
                time.clamp(0.0, duration)
            } else if time > 0.0 {
                duration
            } else {
                0.0
            };
            s.dirty = true;
        }
        self.wake();
    }

    /// `true` while a clip runs.
    pub fn is_playing(&self) -> bool {
        self.lock().now.is_some_and(|p| p.running)
    }

    /// Time in the current clip, seconds.
    pub fn time(&self) -> Option<f32> {
        self.lock().now.map(|p| p.time)
    }

    /// Advances by `dt` seconds and writes the pose into `scene`. Returns
    /// `true` while it should be called again (the clip still runs).
    pub fn advance(&self, scene: &SceneHandle, dt: f32, reduced_motion: bool) -> bool {
        let (clip, time, running) = {
            let mut s = self.lock();
            let Some(mut p) = s.now else { return false };
            let Some(duration) = s.clips.get(p.clip).map(|c| c.duration()) else {
                return false;
            };
            if !p.running && !s.dirty {
                return false;
            }
            if reduced_motion && p.running {
                // No motion: the end pose for one-shot clips, the first
                // pose for repeating ones.
                p.time = if p.repeat { 0.0 } else { duration };
                p.running = false;
            } else if p.running {
                // A frame time that is not finite adds no time.
                let step = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
                p.time += step * s.speed;
                if p.time >= duration {
                    if p.repeat && duration > 0.0 {
                        p.time %= duration;
                    } else {
                        p.time = duration;
                        p.running = false;
                    }
                }
            }
            s.now = Some(p);
            s.dirty = false;
            (s.clips.get(p.clip).cloned(), p.time, p.running)
        };
        if let Some(clip) = clip {
            scene.edit(|scene| clip.apply(scene, time));
        }
        running
    }
}
