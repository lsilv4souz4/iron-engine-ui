//! Values passing through several stops: by list, by percent or per property.

use super::ease::Ease;
use super::interpolate::Interpolate;
use super::math::lerp;
use super::playhead::seconds;
use super::tween::Tween;
use std::sync::Arc;

/// One stop of [`Keyframes::list`]: where to go and how long to take.
#[derive(Debug, Clone)]
pub struct Keyframe<T> {
    value: T,
    duration: f32,
    delay: f32,
    ease: Option<Ease>,
}

impl<T> Keyframe<T> {
    /// A stop at `value`, reached instantly until given a duration.
    pub fn new(value: T) -> Self {
        Self {
            value,
            duration: 0.0,
            delay: 0.0,
            ease: None,
        }
    }

    /// Seconds to get here from the previous value.
    #[must_use]
    pub fn with_duration(mut self, duration: f32) -> Self {
        self.duration = seconds(duration) as f32;
        self
    }

    /// Seconds to hold the previous value before leaving it.
    #[must_use]
    pub fn with_delay(mut self, delay: f32) -> Self {
        self.delay = seconds(delay) as f32;
        self
    }

    /// The curve of the way here.
    #[must_use]
    pub fn with_ease(mut self, ease: Ease) -> Self {
        self.ease = Some(ease);
        self
    }
}

#[derive(Debug, Clone)]
struct Stop<T> {
    at: f32,
    value: T,
    /// The curve of the segment that ends at this stop.
    ease: Option<Ease>,
}

/// A value passing through a series of stops.
///
/// ```
/// use md3_design::motion::Keyframes;
///
/// let bounce = Keyframes::even([0.0f32, 10.0, 0.0]);
/// assert_eq!(bounce.sample(0.5), 10.0);
/// ```
#[derive(Debug, Clone)]
pub struct Keyframes<T> {
    /// Sorted by time; stops at one time keep their order.
    stops: Vec<Stop<T>>,
    natural_duration: Option<f32>,
    ease_each: Option<Ease>,
}

impl<T: Interpolate> Keyframes<T> {
    /// Starts at `start` and visits each frame in turn, with its own timing.
    pub fn list(start: T, frames: impl IntoIterator<Item = Keyframe<T>>) -> Self {
        let mut timed = vec![(0.0f32, start.clone(), None)];
        let mut clock = 0.0f32;
        let mut previous = start;
        for frame in frames {
            if frame.delay > 0.0 {
                clock += frame.delay;
                timed.push((clock, previous.clone(), None));
            }
            clock += frame.duration;
            previous = frame.value.clone();
            timed.push((clock, frame.value, frame.ease));
        }
        let span = clock;
        let stops = timed
            .into_iter()
            .map(|(at, value, ease)| Stop {
                at: if span > 0.0 { at / span } else { 1.0 },
                value,
                ease,
            })
            .collect();
        Self {
            stops,
            natural_duration: Some(span),
            ease_each: None,
        }
    }

    /// Stops at percents of the duration, in any order. Before the first
    /// percent and after the last one, the value holds.
    pub fn percent(stops: impl IntoIterator<Item = (f32, T)>) -> Self {
        let mut stops: Vec<Stop<T>> = stops
            .into_iter()
            .map(|(percent, value)| Stop {
                at: if percent.is_nan() {
                    0.0
                } else {
                    percent.clamp(0.0, 100.0) / 100.0
                },
                value,
                ease: None,
            })
            .collect();
        stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        Self {
            stops,
            natural_duration: None,
            ease_each: None,
        }
    }

    /// Stops evenly spread over the duration.
    pub fn even(values: impl IntoIterator<Item = T>) -> Self {
        let values: Vec<T> = values.into_iter().collect();
        let last = values.len().saturating_sub(1).max(1) as f32;
        Self {
            stops: values
                .into_iter()
                .enumerate()
                .map(|(i, value)| Stop {
                    at: i as f32 / last,
                    value,
                    ease: None,
                })
                .collect(),
            natural_duration: None,
            ease_each: None,
        }
    }

    /// The curve of every segment that does not name its own.
    #[must_use]
    pub fn with_ease_each(mut self, ease: Ease) -> Self {
        self.ease_each = Some(ease);
        self
    }

    /// Seconds a list of timed frames adds up to; `None` for percents.
    pub fn natural_duration(&self) -> Option<f32> {
        self.natural_duration
    }

    /// The value at `progress`, from 0 to 1. Without any stops, `T::default()`.
    pub fn sample(&self, progress: f32) -> T
    where
        T: Default,
    {
        self.try_sample(progress).unwrap_or_default()
    }

    /// The value at `progress`, or `None` when there are no stops.
    pub fn try_sample(&self, progress: f32) -> Option<T> {
        let t = if progress.is_nan() {
            0.0
        } else {
            progress.clamp(0.0, 1.0)
        };
        let after = self.stops.partition_point(|stop| stop.at <= t);
        let Some(next) = self.stops.get(after) else {
            return self.stops.last().map(|stop| stop.value.clone());
        };
        let Some(previous) = after.checked_sub(1).and_then(|i| self.stops.get(i)) else {
            return Some(next.value.clone());
        };
        let span = next.at - previous.at;
        let local = if span > 0.0 {
            (t - previous.at) / span
        } else {
            1.0
        };
        let eased = next
            .ease
            .as_ref()
            .or(self.ease_each.as_ref())
            .map_or(local, |ease| ease.sample(local));
        Some(previous.value.interpolate(&next.value, eased))
    }
}

impl<T: Interpolate + 'static> Tween<T> {
    /// Plays `keyframes`, for their natural length when they have one. The
    /// curve of the tween runs over the whole path; linear unless given one.
    pub fn keyframes(keyframes: Keyframes<T>) -> Self
    where
        T: Default,
    {
        let natural = keyframes.natural_duration();
        let tween = Self::sampled(move |progress| keyframes.sample(progress));
        match natural {
            Some(duration) => tween.with_duration(duration),
            None => tween,
        }
    }
}

/// The values of every track of [`PropertyKeyframes`] at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PropertyFrame {
    names: Arc<[String]>,
    values: Vec<f32>,
}

impl PropertyFrame {
    /// The value of a track.
    pub fn get(&self, name: &str) -> Option<f32> {
        let index = self.names.iter().position(|existing| existing == name)?;
        self.values.get(index).copied()
    }

    /// Every track with its value.
    pub fn iter(&self) -> impl Iterator<Item = (&str, f32)> {
        self.names
            .iter()
            .map(String::as_str)
            .zip(self.values.iter().copied())
    }
}

impl Interpolate for PropertyFrame {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        Self {
            names: self.names.clone(),
            values: self
                .values
                .iter()
                .zip(&to.values)
                .map(|(a, b)| lerp(*a, *b, t))
                .collect(),
        }
    }
}

/// Keyframes kept per property, each track with its own stops.
#[derive(Debug, Clone, Default)]
pub struct PropertyKeyframes {
    /// Shared with every frame sampled from it.
    names: Arc<[String]>,
    tracks: Vec<Keyframes<f32>>,
}

impl PropertyKeyframes {
    /// No tracks yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the track of one property.
    #[must_use]
    pub fn with_track(mut self, name: impl Into<String>, keyframes: Keyframes<f32>) -> Self {
        // Rebuilt per track added, so that sampling only shares it.
        let mut names = self.names.to_vec();
        names.push(name.into());
        self.names = names.into();
        self.tracks.push(keyframes);
        self
    }

    /// Every track at `progress`, from 0 to 1.
    pub fn sample(&self, progress: f32) -> PropertyFrame {
        PropertyFrame {
            names: self.names.clone(),
            values: self.tracks.iter().map(|t| t.sample(progress)).collect(),
        }
    }

    /// A tween over every track. Set its duration as usual.
    pub fn into_tween(self) -> Tween<PropertyFrame> {
        let names = self.names;
        let tracks = self.tracks;
        Tween::sampled(move |progress| PropertyFrame {
            names: names.clone(),
            values: tracks.iter().map(|t| t.sample(progress)).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sampled frame shares the track names instead of cloning each one.
    #[test]
    fn sampled_frames_share_the_track_names() {
        let tracks = PropertyKeyframes::new()
            .with_track("x", Keyframes::even([0.0, 10.0]))
            .with_track("opacity", Keyframes::even([0.0, 1.0]));
        let (a, b) = (tracks.sample(0.25), tracks.sample(0.75));
        assert!(Arc::ptr_eq(&a.names, &b.names));
        assert!(Arc::ptr_eq(&a.names, &tracks.names));
        assert_eq!(a.get("x"), Some(2.5));
        assert_eq!(b.get("opacity"), Some(0.75));
        assert_eq!(
            a.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            ["x", "opacity"]
        );
        let cloned = tracks
            .clone()
            .with_track("scale", Keyframes::even([1.0, 2.0]));
        assert_eq!(cloned.sample(0.5).get("scale"), Some(1.5));
        assert_eq!(tracks.sample(0.5).get("scale"), None);
    }
}
