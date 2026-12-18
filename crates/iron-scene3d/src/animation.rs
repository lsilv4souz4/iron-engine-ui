//! Keyframe animation of nodes, as glTF stores it: an [`AnimationClip`] is
//! a set of [`Track`]s, each moving one node's translation, rotation or
//! scale through keyframes with [`Interpolation::Linear`], `Step` or
//! `CubicSpline`.
//!
//! Sampling is pure ([`Track::sample`]); [`AnimationClip::apply`] writes the
//! pose at a time into a [`Scene`]. Playing over time is
//! [`ClipPlayer`](crate::ClipPlayer)'s job.
// Keyframe lookups: `Track::keyframes` checks that the values hold one
// (or three) entries per time before any index is taken.
#![allow(clippy::indexing_slicing)]

use crate::math::{Quat, Vec3};
use crate::scene::{NodeId, Scene};

/// How values between two keyframes are found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Interpolation {
    /// Straight line (spherical for rotations).
    #[default]
    Linear,
    /// The earlier keyframe holds until the next one.
    Step,
    /// Hermite spline with in and out tangents per keyframe (glTF
    /// `CUBICSPLINE`).
    CubicSpline,
}

/// The keyframe values of a track. With [`Interpolation::CubicSpline`]
/// each keyframe has three values: in-tangent, value, out-tangent.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackValues {
    /// Positions.
    Translation(Vec<Vec3>),
    /// Rotations.
    Rotation(Vec<Quat>),
    /// Scales.
    Scale(Vec<Vec3>),
}

/// One property of one node over time.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// The node moved.
    pub node: NodeId,
    /// Keyframe times in seconds, increasing.
    pub times: Vec<f32>,
    /// The values (one per keyframe, three for cubic splines).
    pub values: TrackValues,
    /// How to fill between keyframes.
    pub interpolation: Interpolation,
}

/// A sampled value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrackSample {
    /// A position.
    Translation(Vec3),
    /// A rotation.
    Rotation(Quat),
    /// A scale.
    Scale(Vec3),
}

/// Why a [`Track`] is refused by [`Track::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnimationError {
    /// The track has no keyframe times.
    NoKeyframes,
    /// A keyframe time is NaN or infinite.
    NonFiniteTime,
    /// The keyframe times do not strictly increase (out of order, or equal).
    TimesNotIncreasing,
    /// The values do not hold one (or three, for cubic splines) per time.
    ValueCount,
}

impl std::fmt::Display for AnimationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoKeyframes => "no keyframe times",
            Self::NonFiniteTime => "a keyframe time is not a number or infinite",
            Self::TimesNotIncreasing => "the keyframe times do not strictly increase",
            Self::ValueCount => "the values do not match the keyframe times",
        })
    }
}

/// Hermite basis on `t` in 0..1 for `p0`, `m0`, `p1`, `m1`.
fn hermite(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        2.0 * t3 - 3.0 * t2 + 1.0,
        t3 - 2.0 * t2 + t,
        -2.0 * t3 + 3.0 * t2,
        t3 - t2,
    ]
}

impl Track {
    /// Number of keyframes the values hold (`None` when they do not match
    /// the times).
    fn keyframes(&self) -> Option<usize> {
        let n = match &self.values {
            TrackValues::Translation(v) | TrackValues::Scale(v) => v.len(),
            TrackValues::Rotation(v) => v.len(),
        };
        let per = if self.interpolation == Interpolation::CubicSpline {
            3
        } else {
            1
        };
        (n == self.times.len() * per && !self.times.is_empty()).then_some(self.times.len())
    }

    /// Time of the last keyframe.
    pub fn duration(&self) -> f32 {
        self.times.last().copied().unwrap_or(0.0)
    }

    /// Checks the track before it is used: at least one keyframe, finite
    /// times that strictly increase, and one value per keyframe (three for
    /// cubic splines).
    pub fn validate(&self) -> Result<(), AnimationError> {
        if self.times.is_empty() {
            return Err(AnimationError::NoKeyframes);
        }
        if !self.times.iter().all(|t| t.is_finite()) {
            return Err(AnimationError::NonFiniteTime);
        }
        if !self.times.windows(2).all(|w| w[0] < w[1]) {
            return Err(AnimationError::TimesNotIncreasing);
        }
        if self.keyframes().is_none() {
            return Err(AnimationError::ValueCount);
        }
        Ok(())
    }

    /// The value at `t` seconds (clamped to the first and last keyframe).
    pub fn sample(&self, t: f32) -> Option<TrackSample> {
        let n = self.keyframes()?;
        let t = if t.is_finite() { t } else { 0.0 };
        // Keyframe `i` is the last one at or before `t`.
        let next = self.times.partition_point(|k| *k <= t);
        let (i, j, s, dt) = if next == 0 {
            (0, 0, 0.0, 0.0)
        } else if next >= n {
            (n - 1, n - 1, 0.0, 0.0)
        } else {
            let (t0, t1) = (self.times[next - 1], self.times[next]);
            let dt = t1 - t0;
            let s = if dt > 0.0 { (t - t0) / dt } else { 0.0 };
            (next - 1, next, s, dt)
        };
        let cubic = self.interpolation == Interpolation::CubicSpline;
        let step = self.interpolation == Interpolation::Step;
        macro_rules! vec_sample {
            ($v:expr) => {{
                let v = $v;
                if cubic {
                    let p0 = v[i * 3 + 1];
                    let p1 = v[j * 3 + 1];
                    let m0 = v[i * 3 + 2] * dt;
                    let m1 = v[j * 3] * dt;
                    let [a, b, c, d] = hermite(s);
                    p0 * a + m0 * b + p1 * c + m1 * d
                } else if step {
                    v[i]
                } else {
                    v[i].lerp(v[j], s)
                }
            }};
        }
        Some(match &self.values {
            TrackValues::Translation(v) => TrackSample::Translation(vec_sample!(v)),
            TrackValues::Scale(v) => TrackSample::Scale(vec_sample!(v)),
            TrackValues::Rotation(v) => TrackSample::Rotation(if cubic {
                let q = |k: usize| v[k];
                let (p0, p1) = (q(i * 3 + 1), q(j * 3 + 1));
                let (m0, m1) = (q(i * 3 + 2), q(j * 3));
                let [a, b, c, d] = hermite(s);
                let mix = |f: fn(&Quat) -> f32| {
                    f(&p0) * a + f(&m0) * dt * b + f(&p1) * c + f(&m1) * dt * d
                };
                Quat::from_xyzw(mix(|q| q.x), mix(|q| q.y), mix(|q| q.z), mix(|q| q.w)).normalize()
            } else if step {
                v[i]
            } else {
                v[i].slerp(v[j], s)
            }),
        })
    }
}

/// A named set of tracks (a glTF `animation`).
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationClip {
    name: String,
    tracks: Vec<Track>,
    duration: f32,
}

impl AnimationClip {
    /// A clip. Every track must pass [`Track::validate`]; the first one that
    /// does not is returned as the error and no clip is made.
    pub fn new(name: impl Into<String>, tracks: Vec<Track>) -> Result<Self, AnimationError> {
        for track in &tracks {
            track.validate()?;
        }
        let duration = tracks.iter().map(Track::duration).fold(0.0, f32::max);
        Ok(Self {
            name: name.into(),
            tracks,
            duration,
        })
    }

    /// The name (glTF `animation.name`, may be empty).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The tracks.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Length in seconds (the last keyframe of any track).
    pub fn duration(&self) -> f32 {
        self.duration
    }

    /// Writes the pose at `t` seconds into `scene` (tracks of removed
    /// nodes are skipped). A node whose pose does not change is not
    /// written, so an unchanged frame makes no new scene revision.
    pub fn apply(&self, scene: &mut Scene, t: f32) {
        // Collect the changed poses first, then write them as one change:
        // a frame of N tracks is one scene revision, not N.
        let mut changes = Vec::with_capacity(self.tracks.len());
        for track in &self.tracks {
            let Some(sample) = track.sample(t) else {
                continue;
            };
            let Some(node) = scene.node(track.node) else {
                continue;
            };
            let current = *node.transform();
            let mut next = current;
            match sample {
                TrackSample::Translation(v) => next.translation = v,
                TrackSample::Rotation(q) => next.rotation = q,
                TrackSample::Scale(v) => next.scale = v,
            }
            if next != current {
                changes.push((track.node, next));
            }
        }
        scene.set_transforms(changes);
    }
}
