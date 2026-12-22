//! Celebi quantizer (Wu + WSMeans) and `Score` from material-color-utilities
//! (Google, Apache-2.0), ported from
//! <https://github.com/material-foundation/material-color-utilities/tree/main/typescript/quantize>
//! and `score/score.ts`. Used by `quantizer::extract_seed_colors_scored`.
//!
//! The only deliberate difference from the TypeScript: the initial cluster
//! assignment of WSMeans uses a deterministic generator (the
//! `java.util.Random(0x42688)` of the MCU Java version) instead of
//! `Math.random()`, for the same result on every call. A point looks only
//! at the clusters near enough for it to move to, the nearest first; the
//! answer is the one of looking at all of them.

// Fixed-size tables (the 33³ of Wu's histogram, clusters ≤ max_colors):
// every index is bounded by construction, as in the decoders of
// iron-engine-core::image.
#![allow(clippy::indexing_slicing)]

use crate::color::hct::Hct;
use crate::color::srgb::Argb;
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

// ---------------------------------------------------------------- Wu

const INDEX_BITS: u32 = 5;
const SIDE: usize = 33;
const TOTAL: usize = SIDE * SIDE * SIDE;

#[inline]
fn idx(r: usize, g: usize, b: usize) -> usize {
    (r << (INDEX_BITS * 2)) + (r << (INDEX_BITS + 1)) + r + (g << INDEX_BITS) + g + b
}

#[derive(Clone, Copy, Default)]
struct Cube {
    r0: usize,
    r1: usize,
    g0: usize,
    g1: usize,
    b0: usize,
    b1: usize,
    vol: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Dir {
    R,
    G,
    B,
}

/// Channel sums and pixel count of a histogram cell or of a box: red, green,
/// blue, weight.
type Sums = [i64; 4];
const WEIGHT: usize = 3;

/// The moment tables of Wu's method. The four integer moments of a cell sit
/// side by side: every step reads them at the same eight or four corners, and
/// one table (plus the squares) is allocated per call instead of five.
struct Wu {
    sums: Vec<Sums>,
    squares: Vec<f64>,
}

#[inline]
fn add(a: Sums, b: Sums) -> Sums {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

#[inline]
fn sub(a: Sums, b: Sums) -> Sums {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]]
}

/// The eight corners of a box, in the order of the inclusion-exclusion sum:
/// `+ - - + - + + -`.
#[inline]
fn corners(c: &Cube) -> [usize; 8] {
    [
        idx(c.r1, c.g1, c.b1),
        idx(c.r1, c.g1, c.b0),
        idx(c.r1, c.g0, c.b1),
        idx(c.r1, c.g0, c.b0),
        idx(c.r0, c.g1, c.b1),
        idx(c.r0, c.g1, c.b0),
        idx(c.r0, c.g0, c.b1),
        idx(c.r0, c.g0, c.b0),
    ]
}

fn volume(c: &Cube, m: &[Sums]) -> Sums {
    let [i0, i1, i2, i3, i4, i5, i6, i7] = corners(c);
    sub(
        add(
            add(sub(add(sub(sub(m[i0], m[i1]), m[i2]), m[i3]), m[i4]), m[i5]),
            m[i6],
        ),
        m[i7],
    )
}

/// As [`volume`], for the sum of squares; the order of the terms is part of
/// the result in floating point and is the one of the reference.
fn volume_squares(c: &Cube, m: &[f64]) -> f64 {
    let [i0, i1, i2, i3, i4, i5, i6, i7] = corners(c);
    m[i0] - m[i1] - m[i2] + m[i3] - m[i4] + m[i5] + m[i6] - m[i7]
}

fn bottom(c: &Cube, d: Dir, m: &[Sums]) -> Sums {
    // - a + b + c - d
    let [i0, i1, i2, i3] = match d {
        Dir::R => [
            idx(c.r0, c.g1, c.b1),
            idx(c.r0, c.g1, c.b0),
            idx(c.r0, c.g0, c.b1),
            idx(c.r0, c.g0, c.b0),
        ],
        Dir::G => [
            idx(c.r1, c.g0, c.b1),
            idx(c.r1, c.g0, c.b0),
            idx(c.r0, c.g0, c.b1),
            idx(c.r0, c.g0, c.b0),
        ],
        Dir::B => [
            idx(c.r1, c.g1, c.b0),
            idx(c.r1, c.g0, c.b0),
            idx(c.r0, c.g1, c.b0),
            idx(c.r0, c.g0, c.b0),
        ],
    };
    sub(sub(add(m[i1], m[i2]), m[i0]), m[i3])
}

fn top(c: &Cube, d: Dir, p: usize, m: &[Sums]) -> Sums {
    // + a - b - c + d
    let [i0, i1, i2, i3] = match d {
        Dir::R => [
            idx(p, c.g1, c.b1),
            idx(p, c.g1, c.b0),
            idx(p, c.g0, c.b1),
            idx(p, c.g0, c.b0),
        ],
        Dir::G => [
            idx(c.r1, p, c.b1),
            idx(c.r1, p, c.b0),
            idx(c.r0, p, c.b1),
            idx(c.r0, p, c.b0),
        ],
        Dir::B => [
            idx(c.r1, c.g1, p),
            idx(c.r1, c.g0, p),
            idx(c.r0, c.g1, p),
            idx(c.r0, c.g0, p),
        ],
    };
    add(sub(sub(m[i0], m[i1]), m[i2]), m[i3])
}

impl Wu {
    fn new(count_by_color: &[(u32, u32)]) -> Self {
        let mut w = Self {
            sums: vec![[0; 4]; TOTAL],
            squares: vec![0.0; TOTAL],
        };
        let shift = 8 - INDEX_BITS;
        for &(pixel, count) in count_by_color {
            let a = Argb(pixel);
            let (r, g, b) = (a.r() as usize, a.g() as usize, a.b() as usize);
            let i = idx((r >> shift) + 1, (g >> shift) + 1, (b >> shift) + 1);
            let n = i64::from(count);
            w.sums[i] = add(w.sums[i], [n * r as i64, n * g as i64, n * b as i64, n]);
            w.squares[i] += n as f64 * (r * r + g * g + b * b) as f64;
        }
        w.compute_moments();
        w
    }

    fn compute_moments(&mut self) {
        for r in 1..SIDE {
            let mut area = [[0i64; 4]; SIDE];
            let mut area2 = [0f64; SIDE];
            for g in 1..SIDE {
                let mut line = [0i64; 4];
                let mut line2 = 0f64;
                for b in 1..SIDE {
                    let i = idx(r, g, b);
                    line = add(line, self.sums[i]);
                    line2 += self.squares[i];
                    area[b] = add(area[b], line);
                    area2[b] += line2;
                    let p = idx(r - 1, g, b);
                    self.sums[i] = add(self.sums[p], area[b]);
                    self.squares[i] = self.squares[p] + area2[b];
                }
            }
        }
    }

    fn variance(&self, c: &Cube) -> f64 {
        let [dr, dg, db, weight] = volume(c, &self.sums);
        let (dr, dg, db) = (dr as f64, dg as f64, db as f64);
        let xx = volume_squares(c, &self.squares);
        let hyp = dr * dr + dg * dg + db * db;
        xx - hyp / weight as f64
    }

    fn maximize(
        &self,
        c: &Cube,
        d: Dir,
        first: usize,
        last: usize,
        whole: Sums,
    ) -> (Option<usize>, f64) {
        let base = bottom(c, d, &self.sums);
        let mut max = 0.0;
        let mut cut = None;
        for i in first..last {
            let half = add(base, top(c, d, i, &self.sums));
            if half[WEIGHT] == 0 {
                continue;
            }
            // The sums reach 255 x the pixel count: squared in `i64` they
            // overflow from about 6.8 million near-white pixels. `i128` holds
            // them and rounds to the same `f64` wherever `i64` was enough.
            let sq = |[r, g, b, _]: Sums| {
                let (r, g, b) = (i128::from(r), i128::from(g), i128::from(b));
                (r * r + g * g + b * b) as f64
            };
            let mut temp = sq(half) / half[WEIGHT] as f64;
            let rest = sub(whole, half);
            if rest[WEIGHT] == 0 {
                continue;
            }
            temp += sq(rest) / rest[WEIGHT] as f64;
            if temp > max {
                max = temp;
                cut = Some(i);
            }
        }
        (cut, max)
    }

    fn cut(&self, one: &mut Cube, two: &mut Cube) -> bool {
        let whole = volume(one, &self.sums);
        let (cut_r, max_r) = self.maximize(one, Dir::R, one.r0 + 1, one.r1, whole);
        let (cut_g, max_g) = self.maximize(one, Dir::G, one.g0 + 1, one.g1, whole);
        let (cut_b, max_b) = self.maximize(one, Dir::B, one.b0 + 1, one.b1, whole);
        let (dir, cut) = if max_r >= max_g && max_r >= max_b {
            match cut_r {
                Some(c) => (Dir::R, c),
                None => return false,
            }
        } else if max_g >= max_r && max_g >= max_b {
            (Dir::G, cut_g.unwrap_or(one.g0))
        } else {
            (Dir::B, cut_b.unwrap_or(one.b0))
        };
        two.r1 = one.r1;
        two.g1 = one.g1;
        two.b1 = one.b1;
        match dir {
            Dir::R => {
                one.r1 = cut;
                two.r0 = one.r1;
                two.g0 = one.g0;
                two.b0 = one.b0;
            }
            Dir::G => {
                one.g1 = cut;
                two.r0 = one.r0;
                two.g0 = one.g1;
                two.b0 = one.b0;
            }
            Dir::B => {
                one.b1 = cut;
                two.r0 = one.r0;
                two.g0 = one.g0;
                two.b0 = one.b1;
            }
        }
        one.vol = (one.r1 - one.r0) * (one.g1 - one.g0) * (one.b1 - one.b0);
        two.vol = (two.r1 - two.r0) * (two.g1 - two.g0) * (two.b1 - two.b0);
        true
    }

    fn quantize(&self, max_colors: usize) -> Vec<u32> {
        let mut cubes = vec![Cube::default(); max_colors];
        let mut variance = vec![0.0f64; max_colors];
        cubes[0] = Cube {
            r1: SIDE - 1,
            g1: SIDE - 1,
            b1: SIDE - 1,
            ..Cube::default()
        };
        let mut count = max_colors;
        let mut next = 0;
        let mut i = 1;
        while i < max_colors {
            let (mut one, mut two) = (cubes[next], cubes[i]);
            if self.cut(&mut one, &mut two) {
                cubes[next] = one;
                cubes[i] = two;
                variance[next] = if one.vol > 1 {
                    self.variance(&one)
                } else {
                    0.0
                };
                variance[i] = if two.vol > 1 {
                    self.variance(&two)
                } else {
                    0.0
                };
            } else {
                variance[next] = 0.0;
                i -= 1;
            }
            next = 0;
            let mut temp = variance[0];
            for (j, &v) in variance.iter().enumerate().take(i + 1).skip(1) {
                if v > temp {
                    temp = v;
                    next = j;
                }
            }
            if temp <= 0.0 {
                count = i + 1;
                break;
            }
            i += 1;
        }
        cubes
            .iter()
            .take(count)
            .filter_map(|c| {
                let [r, g, b, w] = volume(c, &self.sums);
                (w > 0).then(|| {
                    let ch = |sum: i64| (sum as f64 / w as f64).round() as u8;
                    Argb::from_rgb(ch(r), ch(g), ch(b)).0
                })
            })
            .collect()
    }
}

// ---------------------------------------------------------------- Lab

type Lab = [f64; 3];

fn lab_f(t: f64) -> f64 {
    if t > 216.0 / 24389.0 {
        t.cbrt()
    } else {
        (24389.0 / 27.0 * t + 16.0) / 116.0
    }
}

fn lab_inv_f(ft: f64) -> f64 {
    let ft3 = ft * ft * ft;
    if ft3 > 216.0 / 24389.0 {
        ft3
    } else {
        (116.0 * ft - 16.0) / (24389.0 / 27.0)
    }
}

const WHITE: [f64; 3] = [95.047, 100.0, 108.883];

fn lab_from_argb(argb: u32) -> Lab {
    let [x, y, z] = Argb(argb).to_xyz();
    let (fx, fy, fz) = (
        lab_f(x / WHITE[0]),
        lab_f(y / WHITE[1]),
        lab_f(z / WHITE[2]),
    );
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn argb_from_lab(lab: Lab) -> u32 {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = lab[1] / 500.0 + fy;
    let fz = fy - lab[2] / 200.0;
    Argb::from_xyz(
        lab_inv_f(fx) * WHITE[0],
        lab_inv_f(fy) * WHITE[1],
        lab_inv_f(fz) * WHITE[2],
    )
    .0
}

#[inline]
fn dist(a: &Lab, b: &Lab) -> f64 {
    let (dl, da, db) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    dl * dl + da * da + db * db
}

// ---------------------------------------------------------------- WSMeans

/// `java.util.Random`, for the same initial assignment as the Java/Dart versions.
struct JavaRandom(u64);

impl JavaRandom {
    const MUL: u64 = 0x5DEE_CE66D;
    const MASK: u64 = (1 << 48) - 1;

    fn new(seed: u64) -> Self {
        Self((seed ^ Self::MUL) & Self::MASK)
    }

    fn next31(&mut self) -> i32 {
        self.0 = (self.0.wrapping_mul(Self::MUL).wrapping_add(0xB)) & Self::MASK;
        (self.0 >> (48 - 31)) as i32
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.next31())) >> 31) as i32;
        }
        loop {
            let bits = self.next31();
            let val = bits % bound;
            if bits.wrapping_sub(val).wrapping_add(bound - 1) >= 0 {
                return val;
            }
        }
    }
}

const MAX_ITERATIONS: usize = 10;
const MIN_MOVEMENT_DISTANCE: f64 = 3.0;

/// How near (squared) another cluster must be to the one a point is in for
/// the point to move to it. The point is `r` away from its cluster and moves
/// only to one at less than `r - MIN_MOVEMENT_DISTANCE`; by the triangle
/// inequality that one is less than `2r - MIN_MOVEMENT_DISTANCE` from the
/// first. A little is added for rounding: looking at one more is harmless.
#[inline]
fn worth_a_look(squared: f64) -> f64 {
    let r = squared.sqrt();
    if r <= MIN_MOVEMENT_DISTANCE {
        return 0.0;
    }
    let reach = 2.0 * r - MIN_MOVEMENT_DISTANCE;
    reach * reach * (1.0 + 1e-9)
}

fn wsmeans(
    pixels: &[u32],
    counts: &[u32],
    starting: &[u32],
    max_colors: usize,
) -> Vec<(Argb, u32)> {
    let points: Vec<Lab> = pixels.iter().map(|&p| lab_from_argb(p)).collect();
    let point_count = points.len();
    let mut cluster_count = max_colors.min(point_count);
    if !starting.is_empty() {
        cluster_count = cluster_count.min(starting.len());
    }
    if cluster_count == 0 {
        return Vec::new();
    }
    let mut clusters: Vec<Lab> = starting
        .iter()
        .take(cluster_count)
        .map(|&p| lab_from_argb(p))
        .collect();
    // With no starting clusters (never the case through Celebi), start from colors of the picture.
    let mut k = 0;
    while clusters.len() < cluster_count {
        clusters.push(points[k % point_count]);
        k += 1;
    }

    let mut rng = JavaRandom::new(0x42688);
    let mut assign: Vec<usize> = (0..point_count)
        .map(|_| rng.next_int(cluster_count as i32) as usize)
        .collect();
    // The other clusters of each one, the nearest first, with the squared
    // distance: a point looks at them until one is too far to matter.
    let mut near: Vec<Vec<(f64, usize)>> = vec![Vec::new(); cluster_count];
    let mut distances = vec![0.0f64; point_count];
    let mut pop = vec![0u64; cluster_count];

    for iteration in 0..MAX_ITERATIONS {
        let mut reach = vec![0.0f64; cluster_count];
        for ((point, &own), distance) in points.iter().zip(&assign).zip(&mut distances) {
            *distance = dist(point, &clusters[own]);
            reach[own] = reach[own].max(worth_a_look(*distance));
        }
        for (i, row) in near.iter_mut().enumerate() {
            row.clear();
            row.extend(clusters.iter().enumerate().filter_map(|(j, other)| {
                let d = dist(&clusters[i], other);
                (j != i && (iteration == 0 || d < reach[i])).then_some((d, j))
            }));
            row.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        }

        let mut moved = 0;
        let mut last = 0;
        for (i, point) in points.iter().enumerate() {
            let prev_d = distances[i];
            // The first clusters are drawn at random, far from the point:
            // start from the one of the last color, which is often like it.
            let (from, from_d) = if iteration == 0 {
                (last, dist(point, &clusters[last]))
            } else {
                (assign[i], prev_d)
            };
            let from_r = from_d.sqrt();
            let mut limit = if iteration == 0 {
                f64::INFINITY
            } else {
                worth_a_look(prev_d)
            };
            let mut min_d = prev_d;
            let mut new_idx = None;
            if from_d < prev_d {
                (min_d, new_idx) = (from_d, Some(from));
            }
            for &(apart, j) in &near[from] {
                if apart >= limit {
                    break;
                }
                let d = dist(point, &clusters[j]);
                // Of two at the same distance, the first by index.
                if d < min_d || (d == min_d && new_idx.is_some_and(|n| j < n)) {
                    min_d = d;
                    new_idx = Some(j);
                    let reach = from_r + d.sqrt();
                    limit = limit.min(reach * reach * (1.0 + 1e-9));
                }
            }
            last = new_idx.unwrap_or(assign[i]);
            if let Some(n) = new_idx {
                if (min_d.sqrt() - prev_d.sqrt()).abs() > MIN_MOVEMENT_DISTANCE {
                    moved += 1;
                    assign[i] = n;
                }
            }
        }
        if moved == 0 && iteration != 0 {
            break;
        }

        let mut sums = vec![[0.0f64; 3]; cluster_count];
        pop.iter_mut().for_each(|p| *p = 0);
        for (i, point) in points.iter().enumerate() {
            let c = assign[i];
            let n = u64::from(counts[i]);
            pop[c] += n;
            let nf = n as f64;
            sums[c][0] += point[0] * nf;
            sums[c][1] += point[1] * nf;
            sums[c][2] += point[2] * nf;
        }
        for i in 0..cluster_count {
            let n = pop[i];
            clusters[i] = if n == 0 {
                [0.0; 3]
            } else {
                let nf = n as f64;
                [sums[i][0] / nf, sums[i][1] / nf, sums[i][2] / nf]
            };
        }
    }

    let mut out: Vec<(Argb, u32)> = Vec::new();
    for i in 0..cluster_count {
        if pop[i] == 0 {
            continue;
        }
        let argb = Argb(argb_from_lab(clusters[i]));
        if out.iter().any(|(c, _)| *c == argb) {
            continue;
        }
        out.push((argb, u32::try_from(pop[i]).unwrap_or(u32::MAX)));
    }
    out
}

/// Hash of one `u32` pixel for the color count: one multiplication instead
/// of the SipHash of the standard map, which was most of the cost of counting
/// a picture. The key is a color the caller already holds, not hostile input
/// to defend a server against, and a collision only costs a probe.
#[derive(Default)]
struct PixelHasher(u64);

impl Hasher for PixelHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u32(u32::from(byte));
        }
    }

    fn write_u32(&mut self, pixel: u32) {
        // Fibonacci hashing; the fold brings the well-mixed high bits down
        // to the low ones the table indexes by.
        let mixed = (self.0 ^ u64::from(pixel)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = mixed ^ (mixed >> 32);
    }
}

/// Celebi: Wu gives the initial clusters and WSMeans refines them. Only opaque pixels
/// (alpha 255), like the MCU's `QuantizerMap`. Returns (color, population).
pub(crate) fn quantize_celebi(pixels: &[u32], max_colors: usize) -> Vec<(Argb, u32)> {
    if max_colors == 0 {
        return Vec::new();
    }
    // Count per color, in order of first appearance (deterministic: the
    // order comes from `unique`, never from the map).
    let mut index: HashMap<u32, usize, BuildHasherDefault<PixelHasher>> = HashMap::default();
    let mut unique: Vec<(u32, u32)> = Vec::new();
    // A picture has runs of equal pixels: the previous one skips the map.
    let mut previous: Option<(u32, usize)> = None;
    for &p in pixels {
        if Argb(p).a() < 255 {
            continue;
        }
        let i = match previous {
            Some((pixel, i)) if pixel == p => i,
            _ => match index.entry(p) {
                Entry::Occupied(slot) => *slot.get(),
                Entry::Vacant(slot) => {
                    unique.push((p, 0));
                    *slot.insert(unique.len() - 1)
                }
            },
        };
        unique[i].1 += 1;
        previous = Some((p, i));
    }
    if unique.is_empty() {
        return Vec::new();
    }
    let wu = Wu::new(&unique).quantize(max_colors.min(256));
    let (colors, counts): (Vec<u32>, Vec<u32>) = unique.into_iter().unzip();
    wsmeans(&colors, &counts, &wu, max_colors)
}

// ---------------------------------------------------------------- Score

const TARGET_CHROMA: f64 = 48.0;
const WEIGHT_PROPORTION: f64 = 0.7;
const WEIGHT_CHROMA_ABOVE: f64 = 0.3;
const WEIGHT_CHROMA_BELOW: f64 = 0.1;
const CUTOFF_CHROMA: f64 = 5.0;
const CUTOFF_EXCITED_PROPORTION: f64 = 0.01;
/// Fallback color of the MCU's `Score` (Google blue) when nothing passes the filter.
pub(crate) const SCORE_FALLBACK: Argb = Argb(0xff42_85f4);

#[inline]
fn sanitize_int(d: i64) -> usize {
    d.rem_euclid(360) as usize
}

#[inline]
fn difference_degrees(a: f64, b: f64) -> f64 {
    180.0 - ((a - b).abs() - 180.0).abs()
}

/// The MCU's `Score.score` with `filter: true`: orders by proportion of the hue
/// and chroma neighborhood, and picks up to `desired` colors of distinct hues.
pub(crate) fn score(colors: &[(Argb, u32)], desired: usize) -> Vec<Argb> {
    let mut hcts = Vec::with_capacity(colors.len());
    let mut hue_pop = [0f64; 360];
    let mut total = 0f64;
    for &(argb, population) in colors {
        let hct = Hct::from_argb(argb);
        hue_pop[sanitize_int(hct.hue().floor() as i64)] += f64::from(population);
        total += f64::from(population);
        hcts.push(hct);
    }
    let mut excited = [0f64; 360];
    if total > 0.0 {
        for hue in 0..360i64 {
            let proportion = hue_pop[hue as usize] / total;
            for i in (hue - 14)..(hue + 16) {
                excited[sanitize_int(i)] += proportion;
            }
        }
    }
    let mut scored: Vec<(Hct, f64)> = Vec::new();
    for hct in hcts {
        let proportion = excited[sanitize_int(hct.hue().round() as i64)];
        if hct.chroma() < CUTOFF_CHROMA || proportion <= CUTOFF_EXCITED_PROPORTION {
            continue;
        }
        let proportion_score = proportion * 100.0 * WEIGHT_PROPORTION;
        let weight = if hct.chroma() < TARGET_CHROMA {
            WEIGHT_CHROMA_BELOW
        } else {
            WEIGHT_CHROMA_ABOVE
        };
        scored.push((
            hct,
            proportion_score + (hct.chroma() - TARGET_CHROMA) * weight,
        ));
    }
    // Stable and descending, like the MCU's `sort(compare)`.
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut chosen: Vec<Hct> = Vec::new();
    if desired > 0 {
        for diff in (15..=90).rev() {
            chosen.clear();
            for (hct, _) in &scored {
                if !chosen
                    .iter()
                    .any(|c| difference_degrees(hct.hue(), c.hue()) < f64::from(diff))
                {
                    chosen.push(*hct);
                }
                if chosen.len() >= desired {
                    break;
                }
            }
            if chosen.len() >= desired {
                break;
            }
        }
    }
    if chosen.is_empty() {
        return vec![SCORE_FALLBACK];
    }
    chosen.into_iter().map(|h| h.argb()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WSMeans looking at every cluster for every point, as the reference
    /// does: what [`wsmeans`] must answer.
    fn looking_at_all(pixels: &[u32], counts: &[u32], starting: &[u32]) -> Vec<(Argb, u32)> {
        let points: Vec<Lab> = pixels.iter().map(|&p| lab_from_argb(p)).collect();
        let mut clusters: Vec<Lab> = starting.iter().map(|&p| lab_from_argb(p)).collect();
        clusters.truncate(points.len());
        let mut rng = JavaRandom::new(0x42688);
        let mut assign: Vec<usize> = (points.iter())
            .map(|_| rng.next_int(clusters.len() as i32) as usize)
            .collect();
        let mut population = Vec::new();
        for iteration in 0..MAX_ITERATIONS {
            let mut moved = 0;
            for (point, own) in points.iter().zip(&mut assign) {
                let before = dist(point, &clusters[*own]);
                let (mut nearest, mut least) = (*own, before);
                for (j, cluster) in clusters.iter().enumerate() {
                    let d = dist(point, cluster);
                    if d < least {
                        (nearest, least) = (j, d);
                    }
                }
                if (least.sqrt() - before.sqrt()).abs() > MIN_MOVEMENT_DISTANCE {
                    moved += 1;
                    *own = nearest;
                }
            }
            if moved == 0 && iteration != 0 {
                break;
            }
            population = vec![0u64; clusters.len()];
            let mut sums = vec![[0.0f64; 3]; clusters.len()];
            for ((point, &own), &count) in points.iter().zip(&assign).zip(counts) {
                population[own] += u64::from(count);
                for (sum, value) in sums[own].iter_mut().zip(point) {
                    *sum += value * f64::from(count);
                }
            }
            for ((cluster, sum), &n) in clusters.iter_mut().zip(&sums).zip(&population) {
                *cluster = sum.map(|s| if n == 0 { 0.0 } else { s / n as f64 });
            }
        }
        let mut out: Vec<(Argb, u32)> = Vec::new();
        for (cluster, &n) in clusters.iter().zip(&population) {
            let color = Argb(argb_from_lab(*cluster));
            if n > 0 && !out.iter().any(|(c, _)| *c == color) {
                out.push((color, n as u32));
            }
        }
        out
    }

    #[test]
    fn the_near_clusters_give_the_answer_of_all_of_them() {
        let mut state = 0x9E37_79B9u32;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        for case in 0..24u32 {
            // Noise, few levels a channel (many equal distances), and a
            // smooth picture, over few and many clusters.
            let mask = [0x00FF_FFFF, 0x00C0_C0C0, 0x00F0_1030][case as usize % 3];
            let mut pixels: Vec<u32> = (0..600)
                .map(|i| match case % 4 {
                    3 => 0xFF00_0000 | (i / 3) << 16 | (i / 4) << 8 | (random() & 7),
                    _ => 0xFF00_0000 | (random() & mask),
                })
                .collect();
            pixels.sort_unstable();
            pixels.dedup();
            let counts: Vec<u32> = pixels.iter().map(|_| 1 + random() % 9).collect();
            let pairs: Vec<(u32, u32)> = (pixels.iter().copied())
                .zip(counts.iter().copied())
                .collect();
            let clusters = [2, 9, 40, 128][case as usize / 6];
            let starting = Wu::new(&pairs).quantize(clusters);
            assert_eq!(
                wsmeans(&pixels, &counts, &starting, clusters),
                looking_at_all(&pixels, &counts, &starting),
                "case {case}"
            );
        }
    }
}
