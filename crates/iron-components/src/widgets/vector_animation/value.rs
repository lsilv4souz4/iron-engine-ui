//! Values that change along the frames of an animation.
use iron_engine_runtime::common::json::JsonValue;
use md3_design::motion::CubicBezier;

/// A value between two keyframes. `t` has the progress of each dimension.
pub(super) trait Mix: Clone {
    fn mix(&self, to: &Self, t: [f32; 4]) -> Self;
}

pub(super) type Four = [f32; 4];

impl Mix for Four {
    fn mix(&self, to: &Self, t: [f32; 4]) -> Self {
        let mut out = *self;
        for ((out, to), t) in out.iter_mut().zip(to).zip(t) {
            *out += (to - *out) * t;
        }
        out
    }
}

/// Colors and offsets of a gradient, in the order of the file.
impl Mix for Vec<f32> {
    fn mix(&self, to: &Self, [t, ..]: [f32; 4]) -> Self {
        self.iter().zip(to).map(|(a, b)| a + (b - a) * t).collect()
    }
}

/// A path of cubic curves: each vertex with the points that pull the curve
/// before and after it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Curve {
    pub points: Vec<[[f32; 2]; 3]>,
    pub closed: bool,
}

impl Mix for Curve {
    fn mix(&self, to: &Self, [t, ..]: [f32; 4]) -> Self {
        let near =
            |[ax, ay]: [f32; 2], [bx, by]: [f32; 2]| [ax + (bx - ax) * t, ay + (by - ay) * t];
        let points = self.points.iter().zip(&to.points).map(|(a, b)| {
            let ([a0, a1, a2], [b0, b1, b2]) = (*a, *b);
            [near(a0, b0), near(a1, b1), near(a2, b2)]
        });
        Self {
            points: points.collect(),
            closed: self.closed,
        }
    }
}

#[derive(Debug, Clone)]
struct Key<T> {
    frame: f32,
    value: T,
    /// How each dimension gets to the next key; `None` holds the value.
    ease: Option<[CubicBezier; 4]>,
    /// Pulls of a path the position follows to the next key.
    bend: Option<[[f32; 2]; 2]>,
}

/// A key and how far each dimension is on the way to it.
type Next<'a, T> = (&'a Key<T>, [f32; 4]);

/// A value that is the same in every frame, or has keyframes.
#[derive(Debug, Clone)]
pub(super) struct Track<T>(Vec<Key<T>>);

impl<T: Mix> Track<T> {
    pub fn still(value: T) -> Self {
        Self(vec![Key {
            frame: 0.0,
            value,
            ease: None,
            bend: None,
        }])
    }

    /// Reads a property (`k`); `read` takes one value.
    pub fn read(json: &JsonValue, read: &impl Fn(&JsonValue) -> Option<T>) -> Option<Self> {
        let value = json.get("k")?;
        let keyed = value
            .as_array()
            .filter(|list| list.first().is_some_and(|first| first.get("t").is_some()));
        let Some(list) = keyed else {
            return read(value).map(Self::still);
        };
        let mut keys: Vec<Key<T>> = Vec::with_capacity(list.len());
        // In older files a key says where it ends, and the last one only when.
        let mut end = None;
        for key in list {
            let frame = number(key.get("t")?)?;
            let value = key.get("s").and_then(read).or(end.take())?;
            end = key.get("e").and_then(read);
            if keys.last().is_some_and(|last| last.frame > frame) {
                return None;
            }
            let hold = key.get("h").and_then(number).is_some_and(|h| h != 0.0);
            keys.push(Key {
                frame,
                value,
                ease: (!hold).then(|| ease(key)),
                bend: bend(key),
            });
        }
        (!keys.is_empty()).then_some(Self(keys))
    }

    fn around(&self, frame: f32) -> Option<(&Key<T>, Option<Next<'_, T>>)> {
        let next = self.0.partition_point(|key| key.frame <= frame);
        let Some(from) = next.checked_sub(1).and_then(|i| self.0.get(i)) else {
            return self.0.first().map(|key| (key, None));
        };
        let between = self.0.get(next).zip(from.ease.as_ref()).map(|(to, ease)| {
            let t = (frame - from.frame) / (to.frame - from.frame).max(1e-6);
            (to, ease.map(|curve| curve.evaluate(t)))
        });
        Some((from, between))
    }

    pub fn at(&self, frame: f32) -> Option<T> {
        let (from, between) = self.around(frame)?;
        Some(match between {
            Some((to, t)) => from.value.mix(&to.value, t),
            None => from.value.clone(),
        })
    }
}

impl Track<Four> {
    /// The value at `frame`; a position may follow a curve between two keys.
    pub fn place(&self, frame: f32) -> Option<Four> {
        let (from, between) = self.around(frame)?;
        let Some((to, t)) = between else {
            return Some(from.value);
        };
        let Some([[leave_x, leave_y], [arrive_x, arrive_y]]) = from.bend else {
            return Some(from.value.mix(&to.value, t));
        };
        let ([ax, ay, z, w], [bx, by, ..], [t, ..]) = (from.value, to.value, t);
        let on = |a: f32, leave: f32, b: f32, arrive: f32| {
            let s = 1.0 - t;
            s * s * s * a
                + 3.0 * s * s * t * (a + leave)
                + 3.0 * s * t * t * (b + arrive)
                + t * t * t * b
        };
        Some([
            on(ax, leave_x, bx, arrive_x),
            on(ay, leave_y, by, arrive_y),
            z,
            w,
        ])
    }
}

pub(super) fn number(json: &JsonValue) -> Option<f32> {
    let value = json.as_f64()? as f32;
    value.is_finite().then_some(value)
}

/// A number or a list of up to four; what is missing is 0.
pub(super) fn four(json: &JsonValue) -> Option<Four> {
    if let Some(value) = number(json) {
        return Some([value, 0.0, 0.0, 0.0]);
    }
    let list = json.as_array()?;
    let mut out = [0.0; 4];
    for (slot, value) in out.iter_mut().zip(list) {
        *slot = number(value)?;
    }
    (!list.is_empty()).then_some(out)
}

pub(super) fn numbers(json: &JsonValue) -> Option<Vec<f32>> {
    json.as_array()?.iter().map(number).collect()
}

fn pair(json: &JsonValue) -> Option<[f32; 2]> {
    let [x, y, ..] = four(json)?;
    Some([x, y])
}

/// A path: vertices, and the pulls relative to each. In a keyframe it is
/// the only item of a list.
pub(super) fn curve(json: &JsonValue) -> Option<Curve> {
    let json = json.as_array().and_then(<[_]>::first).unwrap_or(json);
    let [vertices, before, after] = ["v", "i", "o"].map(|key| json.get(key)?.as_array());
    let points = vertices?.iter().zip(before?).zip(after?);
    let points = points.map(|((at, before), after)| {
        let [x, y] = pair(at)?;
        let pulled = |[dx, dy]: [f32; 2]| [x + dx, y + dy];
        Some([[x, y], pulled(pair(before)?), pulled(pair(after)?)])
    });
    Some(Curve {
        points: points.collect::<Option<_>>()?,
        closed: json.get("c").and_then(JsonValue::as_bool).unwrap_or(false),
    })
}

fn ease(key: &JsonValue) -> [CubicBezier; 4] {
    let control = |side: &str, axis: &str, other: f32| {
        let value = key.get(side).and_then(|side| side.get(axis));
        let mut values = value.and_then(four).unwrap_or([other; 4]);
        // One curve for every dimension, or one for each that has it.
        let given = value.and_then(JsonValue::as_array).map_or(1, <[_]>::len);
        let last = values.get(given.clamp(1, 4) - 1).copied().unwrap_or(other);
        for slot in values.iter_mut().skip(given) {
            *slot = last;
        }
        values
    };
    let [x1, y1] = ["x", "y"].map(|axis| control("o", axis, 0.0));
    let [x2, y2] = ["x", "y"].map(|axis| control("i", axis, 1.0));
    let mut curves = [CubicBezier::new(0.0, 0.0, 1.0, 1.0); 4];
    for ((((curve, x1), y1), x2), y2) in curves.iter_mut().zip(x1).zip(y1).zip(x2).zip(y2) {
        *curve = CubicBezier::new(x1, y1, x2, y2);
    }
    curves
}

fn bend(key: &JsonValue) -> Option<[[f32; 2]; 2]> {
    let [leave, arrive] = ["to", "ti"].map(|side| key.get(side).and_then(pair));
    let bend = [leave?, arrive?];
    (bend != [[0.0; 2]; 2]).then_some(bend)
}
