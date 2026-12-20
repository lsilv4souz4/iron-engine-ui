//! Short-lived points and ribbons for celebrations and backdrops.
//!
//! A [`ParticleField`] moves them on the CPU, at most [`MAX_PARTICLES`], and
//! records them in a [`VectorScene`] that takes one draw call for the points
//! and one for the ribbons.
use super::{
    CanvasColor, LineCap, PointInstance, PointShape, SegmentInstance, VectorDraw, VectorItem,
    VectorScene,
};
use std::f32::consts::TAU;

/// Most particles alive in a field; the oldest leave for new ones.
pub const MAX_PARTICLES: usize = 1000;
/// Longest step, seconds: a window that was away does not jump ahead.
const LONGEST_STEP: f32 = 0.05;

/// What a particle looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticleShape {
    /// A strip of paper that turns as it falls.
    #[default]
    Ribbon,
    /// A round point.
    Dot,
}

/// How particles are born, move and end. A pair is a range each particle
/// draws its own value from.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleStyle {
    /// What each one looks like.
    pub shape: ParticleShape,
    /// Particles of one burst.
    pub burst: usize,
    /// Particles a second while the source is on.
    pub rate: f32,
    /// Where they are born, as fractions of the box: x, y, width, height.
    pub source: [f32; 4],
    /// Seconds each one lives.
    pub life: [f32; 2],
    /// Speed at birth, dp a second.
    pub speed: [f32; 2],
    /// Direction at birth, degrees: 0 is to the right and 90 down.
    pub direction: f32,
    /// Width of the fan around [`direction`](Self::direction), degrees.
    pub spread: f32,
    /// Constant pull, dp a second squared: to the right and down.
    pub gravity: [f32; 2],
    /// Part of the speed the air takes each second, 0 to 10.
    pub drag: f32,
    /// Radius of a point, or half the length of a ribbon, dp.
    pub size: [f32; 2],
    /// Turns a second of a ribbon.
    pub spin: [f32; 2],
    /// Last part of the life in which it fades, 0 to 1.
    pub fade: f32,
}

impl Default for ParticleStyle {
    fn default() -> Self {
        Self {
            shape: ParticleShape::Ribbon,
            burst: 80,
            rate: 0.0,
            source: [0.5, 0.5, 0.0, 0.0],
            life: [1.6, 2.6],
            speed: [120.0, 420.0],
            direction: -90.0,
            spread: 360.0,
            gravity: [0.0, 520.0],
            drag: 1.4,
            size: [3.0, 6.0],
            spin: [0.4, 1.6],
            fade: 0.3,
        }
    }
}

impl ParticleStyle {
    /// Paper thrown up from the bottom of the box.
    pub fn confetti() -> Self {
        Self {
            burst: 120,
            source: [0.35, 1.0, 0.3, 0.0],
            life: [2.2, 3.4],
            speed: [380.0, 900.0],
            spread: 70.0,
            ..Self::default()
        }
    }

    /// Points that leave the center in every direction and fade.
    pub fn sparks() -> Self {
        Self {
            shape: ParticleShape::Dot,
            burst: 48,
            life: [0.5, 1.1],
            speed: [80.0, 340.0],
            gravity: [0.0, 120.0],
            drag: 2.6,
            size: [1.2, 2.8],
            fade: 0.7,
            ..Self::default()
        }
    }

    /// Slow points that fall from the top edge while the source is on.
    pub fn snow() -> Self {
        Self {
            shape: ParticleShape::Dot,
            burst: 0,
            rate: 24.0,
            source: [0.0, 0.0, 1.0, 0.0],
            life: [5.0, 9.0],
            speed: [24.0, 60.0],
            direction: 90.0,
            spread: 40.0,
            gravity: [0.0, 6.0],
            drag: 0.1,
            size: [1.0, 2.6],
            fade: 0.2,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Particle {
    at: [f32; 2],
    speed: [f32; 2],
    age: f32,
    life: f32,
    size: f32,
    /// Turns, and turns a second.
    turn: f32,
    spin: f32,
    color: u32,
}

/// The particles of one component (see the [module](self)).
#[derive(Debug, Clone)]
pub struct ParticleField {
    alive: Vec<Particle>,
    /// Particles the rate owes, less than one.
    owed: f32,
    random: u64,
}

impl ParticleField {
    /// An empty field; the same `seed` gives the same particles.
    pub fn new(seed: u64) -> Self {
        Self {
            alive: Vec::new(),
            owed: 0.0,
            random: seed ^ 0x9e37_79b9_7f4a_7c15,
        }
    }

    /// Particles alive.
    pub fn len(&self) -> usize {
        self.alive.len()
    }

    /// Nothing is alive.
    pub fn is_empty(&self) -> bool {
        self.alive.is_empty()
    }

    /// Ends every particle.
    pub fn clear(&mut self) {
        self.alive.clear();
        self.owed = 0.0;
    }

    /// The next number, 0 to 1 (xorshift).
    fn next(&mut self) -> f32 {
        let mut x = self.random.max(1);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.random = x;
        (x >> 40) as f32 / (1u64 << 24) as f32
    }

    fn within(&mut self, [from, to]: [f32; 2]) -> f32 {
        from + (to - from) * self.next()
    }

    /// Gives birth to `count` particles in a box of `size` dp.
    pub fn emit(&mut self, style: &ParticleStyle, count: usize, size: [f32; 2]) {
        let count = count.min(MAX_PARTICLES);
        let excess = (self.alive.len() + count).saturating_sub(MAX_PARTICLES);
        self.alive.drain(..excess.min(self.alive.len()));
        let [x, y, width, height] = style.source;
        for _ in 0..count {
            let at = [
                (x + width * self.next()) * size[0],
                (y + height * self.next()) * size[1],
            ];
            let angle = (style.direction + style.spread * (self.next() - 0.5)).to_radians();
            let speed = self.within(style.speed);
            let backwards = self.next() < 0.5;
            let spin = self.within(style.spin);
            let born = Particle {
                at,
                speed: [angle.cos() * speed, angle.sin() * speed],
                age: 0.0,
                life: self.within(style.life).max(0.01),
                size: self.within(style.size).max(0.0),
                turn: self.next(),
                spin: if backwards { -spin } else { spin },
                color: (self.next() * 1024.0) as u32,
            };
            self.alive.push(born);
        }
    }

    /// Moves everything `dt` seconds ahead; `source` is whether the rate of
    /// `style` is on. `true` while there is something to draw.
    pub fn step(&mut self, style: &ParticleStyle, dt: f32, source: bool, size: [f32; 2]) -> bool {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, LONGEST_STEP)
        } else {
            0.0
        };
        let keep = (-style.drag.clamp(0.0, 10.0) * dt).exp();
        let before = self.alive.len();
        self.alive.retain_mut(|p| {
            p.age += dt;
            p.speed = [
                p.speed[0] * keep + style.gravity[0] * dt,
                p.speed[1] * keep + style.gravity[1] * dt,
            ];
            p.at = [p.at[0] + p.speed[0] * dt, p.at[1] + p.speed[1] * dt];
            p.turn += p.spin * dt;
            // Below the box nothing comes back, unless the pull is upwards.
            let gone = style.gravity[1] >= 0.0 && p.speed[1] > 0.0 && p.at[1] > size[1] + 40.0;
            p.age < p.life && !gone
        });
        if source && style.rate > 0.0 {
            self.owed += style.rate.min(MAX_PARTICLES as f32) * dt;
            let born = self.owed as usize;
            self.owed -= born as f32;
            self.emit(style, born, size);
        }
        before > 0 || !self.alive.is_empty()
    }

    /// The particles over a box of `size` dp, colored in turn from `colors`.
    /// `previous` hands its identity over, so the renderer reuses the buffers.
    pub fn scene(
        &self,
        style: &ParticleStyle,
        size: [f32; 2],
        colors: &[CanvasColor],
        previous: Option<&VectorScene>,
    ) -> VectorScene {
        let mut scene = match previous {
            Some(previous) => VectorScene::next_of(previous, size[0], size[1]),
            None => VectorScene::new(size[0], size[1]),
        };
        let fade = style.fade.clamp(0.01, 1.0);
        let color = |p: &Particle| {
            let base = colors.get(p.color as usize % colors.len().max(1))?;
            let left = (1.0 - p.age / p.life) / fade;
            let a = (f32::from(base.a) * left.clamp(0.0, 1.0)).round() as u8;
            Some(CanvasColor { a, ..*base })
        };
        let item = match style.shape {
            ParticleShape::Dot => VectorItem::Points {
                shape: PointShape::Circle,
                points: self
                    .alive
                    .iter()
                    .filter_map(|p| {
                        Some(PointInstance {
                            x: p.at[0],
                            y: p.at[1],
                            radius: p.size,
                            color: color(p)?,
                        })
                    })
                    .collect(),
            },
            ParticleShape::Ribbon => VectorItem::Segments {
                width: style.size[0].max(1.0) * 1.2,
                cap: LineCap::Butt,
                segments: self
                    .alive
                    .iter()
                    .filter_map(|p| {
                        // Seen from the side it looks shorter.
                        let long = p.size * (0.25 + 0.75 * (p.turn * TAU * 1.7).cos().abs());
                        let angle = p.turn * TAU;
                        let (x, y) = (angle.cos() * long, angle.sin() * long);
                        Some(SegmentInstance {
                            a: (p.at[0] - x, p.at[1] - y),
                            b: (p.at[0] + x, p.at[1] + y),
                            color: color(p)?,
                        })
                    })
                    .collect(),
            },
        };
        scene.push(VectorDraw::new(item));
        scene
    }
}

#[cfg(test)]
#[allow(clippy::panic, clippy::indexing_slicing, clippy::expect_used)]
mod tests {
    use super::*;

    const SIZE: [f32; 2] = [300.0, 200.0];

    #[test]
    fn a_burst_rises_falls_and_ends() {
        let style = ParticleStyle::confetti();
        let mut field = ParticleField::new(7);
        field.emit(&style, style.burst, SIZE);
        assert_eq!(field.len(), 120);
        let height = |f: &ParticleField| f.alive.iter().map(|p| p.at[1]).sum::<f32>();
        let start = height(&field);
        assert!(field.step(&style, 1.0 / 60.0, false, SIZE));
        assert!(height(&field) < start, "up first");
        let frames = (0..600)
            .position(|_| !field.step(&style, 1.0 / 60.0, false, SIZE))
            .expect("it ends");
        assert!(frames > 60 && field.is_empty(), "{frames}");
    }

    #[test]
    fn the_rate_is_kept_and_the_limit_holds() {
        let style = ParticleStyle::snow();
        let mut field = ParticleField::new(1);
        for _ in 0..120 {
            field.step(&style, 1.0 / 60.0, true, SIZE);
        }
        assert!((46..=49).contains(&field.len()), "{}", field.len());
        field.emit(&style, 5000, SIZE);
        assert_eq!(field.len(), MAX_PARTICLES);
        field.emit(&style, 10, SIZE);
        assert_eq!(field.len(), MAX_PARTICLES);
    }

    #[test]
    fn one_item_colored_from_the_palette_and_the_same_for_the_same_seed() {
        let style = ParticleStyle::sparks();
        let colors = [
            CanvasColor::rgba(255, 0, 0, 255),
            CanvasColor::rgba(0, 0, 255, 255),
        ];
        let draw = || {
            let mut field = ParticleField::new(3);
            field.emit(&style, 40, SIZE);
            field.step(&style, 0.02, false, SIZE);
            field.scene(&style, SIZE, &colors, None).draws().to_vec()
        };
        let draws = draw();
        assert_eq!(draws, draw());
        let [VectorDraw {
            item: VectorItem::Points { points, .. },
            ..
        }] = draws.as_slice()
        else {
            panic!("one item")
        };
        assert_eq!(points.len(), 40);
        assert!(points
            .iter()
            .all(|p| p.color.g == 0 && p.color.r != p.color.b));
        assert!(field_without_colors().is_empty());
    }

    /// With `IRON_TIME_BUDGETS` set (the battery, in release): 500 particles
    /// take at most 0.1 ms of a frame.
    #[test]
    fn five_hundred_fit_the_frame_budget() {
        let style = ParticleStyle::confetti();
        let colors = [CanvasColor::rgba(255, 0, 0, 255); 3];
        let mut field = ParticleField::new(1);
        field.emit(&style, 500, SIZE);
        let mut frames = Vec::new();
        for _ in 0..60 {
            let start = crate::time::Instant::now();
            field.step(&style, 0.008, false, SIZE);
            let scene = field.scene(&style, SIZE, &colors, None);
            frames.push(start.elapsed());
            assert_eq!(scene.draws().len(), 1);
        }
        frames.sort_unstable();
        let middle = frames[frames.len() / 2];
        println!("500 particles: {middle:?} per frame");
        if std::env::var_os("IRON_TIME_BUDGETS").is_some() {
            assert!(middle.as_micros() <= 100, "{middle:?}");
        }
    }

    fn field_without_colors() -> Vec<PointInstance> {
        let style = ParticleStyle::sparks();
        let mut field = ParticleField::new(3);
        field.emit(&style, 4, SIZE);
        match field.scene(&style, SIZE, &[], None).draws().first() {
            Some(VectorDraw {
                item: VectorItem::Points { points, .. },
                ..
            }) => points.clone(),
            _ => panic!("points"),
        }
    }
}
