//! Gradient over a grid of colored points that can move.
use super::{CanvasColor, MeshVertex, VectorDraw, VectorItem, VectorScene};
use md3_design::color::Argb;

/// Most points a side of a [`MeshGradient`] can have.
pub const MAX_MESH_SIDE: usize = 8;
/// Divisions of a side of the drawn surface, whatever the number of points.
const DIVISIONS: usize = 48;

/// One point of a [`MeshGradient`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshPoint {
    /// Place in fractions of the box: `[0, 0]` is the top left corner and
    /// `[1, 1]` the bottom right one. It may lie outside.
    pub position: [f32; 2],
    /// Color there.
    pub color: Argb,
}

impl MeshPoint {
    /// A point of `color` at `(x, y)`, in fractions of the box.
    pub const fn new(x: f32, y: f32, color: Argb) -> Self {
        Self {
            position: [x, y],
            color,
        }
    }
}

/// A gradient over a grid of colored points. Places and colors follow smooth
/// curves through the points, so moving one bends the colors around it.
///
/// ```
/// use iron_engine_core::scene::MeshGradient;
/// use md3_design::color::Argb;
///
/// let c = |r, g, b| Argb::from_rgb(r, g, b);
/// let sky = MeshGradient::new(2, vec![
///     c(20, 30, 90), c(60, 40, 140),
///     c(240, 120, 90), c(255, 200, 120),
/// ]);
/// assert_eq!((sky.columns(), sky.rows()), (2, 2));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct MeshGradient {
    columns: usize,
    points: Vec<MeshPoint>,
}

impl MeshGradient {
    /// An even grid of `columns` points a row, colored row by row from the
    /// top left. A side has from 2 to [`MAX_MESH_SIDE`] points: what does not
    /// fill a row or goes past the limit is left out, and what is missing
    /// repeats the last color.
    pub fn new(columns: usize, colors: Vec<Argb>) -> Self {
        let columns = columns.clamp(2, MAX_MESH_SIDE);
        let rows = (colors.len() / columns).clamp(2, MAX_MESH_SIDE);
        let last = colors.last().copied().unwrap_or(Argb::TRANSPARENT);
        let step = |i: usize, count: usize| i as f32 / (count - 1) as f32;
        let points = (0..rows * columns)
            .map(|i| {
                let color = colors.get(i).copied().unwrap_or(last);
                MeshPoint::new(step(i % columns, columns), step(i / columns, rows), color)
            })
            .collect();
        Self { columns, points }
    }

    /// Points a row.
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// Rows of points.
    pub fn rows(&self) -> usize {
        self.points.len() / self.columns
    }

    /// The points, row by row.
    pub fn points(&self) -> &[MeshPoint] {
        &self.points
    }

    /// The point in `column` and `row`, to move it or change its color.
    pub fn point_mut(&mut self, column: usize, row: usize) -> Option<&mut MeshPoint> {
        if column >= self.columns {
            return None;
        }
        self.points.get_mut(row * self.columns + column)
    }

    /// Moves the point in `column` and `row` to `(x, y)`, in fractions of the
    /// box (builder). A grid without that point stays as it is.
    #[must_use]
    pub fn with_point(mut self, column: usize, row: usize, x: f32, y: f32) -> Self {
        if let Some(point) = self.point_mut(column, row) {
            point.position = [x, y];
        }
        self
    }

    /// The way from this gradient (`t` 0) to `to` (1), point by point. Grids
    /// of different sizes have no way between them: it is `to` at once.
    pub fn lerp(&self, to: &Self, t: f32) -> Self {
        if self.columns != to.columns || self.points.len() != to.points.len() {
            return to.clone();
        }
        let points = self.points.iter().zip(&to.points).map(|(a, b)| {
            let [ax, ay] = a.position;
            let [bx, by] = b.position;
            MeshPoint::new(
                ax + (bx - ax) * t,
                ay + (by - ay) * t,
                from_channels(mix(channels(a.color), channels(b.color), t)),
            )
        });
        Self {
            columns: self.columns,
            points: points.collect(),
        }
    }

    /// The color over a place of the grid: `(0, 0)` is its first point and
    /// `(1, 1)` its last, whatever the box does with them.
    pub fn color_at(&self, u: f32, v: f32) -> Argb {
        from_channels(self.sample(u, v).1)
    }

    /// Place (in fractions) and premultiplied color over the grid.
    fn sample(&self, u: f32, v: f32) -> ([f32; 2], [f32; 4]) {
        let (columns, rows) = (self.columns, self.rows());
        let (column, x) = cell(u, columns);
        let (row, y) = cell(v, rows);
        let (wx, wy) = (weights(column, x, columns), weights(row, y, rows));
        let mut sum = [0.0f32; 6];
        for (j, wy) in wy.iter().enumerate() {
            for (i, wx) in wx.iter().enumerate() {
                // The weights of points outside the grid are zero.
                let Some(point) = (row + j)
                    .checked_sub(1)
                    .zip((column + i).checked_sub(1))
                    .filter(|(_, column)| *column < columns)
                    .and_then(|(row, column)| self.points.get(row * columns + column))
                else {
                    continue;
                };
                let [r, g, b, a] = channels(point.color);
                let [px, py] = point.position;
                for (sum, value) in sum.iter_mut().zip([px, py, r, g, b, a]) {
                    *sum += value * wx * wy;
                }
            }
        }
        let [px, py, r, g, b, a] = sum;
        // The curves may pass over the range between two points.
        let a = a.clamp(0.0, 1.0);
        (
            [px, py],
            [r.clamp(0.0, a), g.clamp(0.0, a), b.clamp(0.0, a), a],
        )
    }

    /// The gradient as a scene of `width` x `height` dp. `previous` hands its
    /// identity over, so the renderer reuses the buffers of an animation.
    pub fn scene(&self, width: f32, height: f32, previous: Option<&VectorScene>) -> VectorScene {
        let mut scene = match previous {
            Some(previous) => VectorScene::next_of(previous, width, height),
            None => VectorScene::new(width, height),
        };
        let step = |i: usize| i as f32 / DIVISIONS as f32;
        let line = |row: usize| -> Vec<MeshVertex> {
            (0..=DIVISIONS)
                .map(|column| {
                    let ([x, y], color) = self.sample(step(column), step(row));
                    let color = from_channels(color);
                    MeshVertex {
                        x: x * width,
                        y: y * height,
                        color: CanvasColor::from_argb(color.0),
                    }
                })
                .collect()
        };
        let mut vertices = Vec::with_capacity(DIVISIONS * DIVISIONS * 6);
        let mut above = line(0);
        for row in 1..=DIVISIONS {
            let below = line(row);
            for (top, bottom) in above.windows(2).zip(below.windows(2)) {
                if let (&[a, b], &[d, c]) = (top, bottom) {
                    vertices.extend([a, b, c, a, c, d]);
                }
            }
            above = below;
        }
        scene.push(VectorDraw::new(VectorItem::Mesh { vertices }));
        scene
    }
}

/// The cell of `t` (0 to 1) along a side of `count` points, and where in it.
fn cell(t: f32, count: usize) -> (usize, f32) {
    let at = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    } * (count - 1) as f32;
    let cell = (at as usize).min(count - 2);
    (cell, at - cell as f32)
}

/// Weights of the four points around cell `cell`: a cubic through them,
/// straight at the borders.
fn weights(cell: usize, t: f32, count: usize) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    let mut w = [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ];
    // A point past the border would continue the line of the last two.
    let [before, first, second, after] = &mut w;
    if cell == 0 {
        *first += 2.0 * *before;
        *second -= *before;
        *before = 0.0;
    }
    if cell + 2 >= count {
        *second += 2.0 * *after;
        *first -= *after;
        *after = 0.0;
    }
    w
}

/// Premultiplied sRGB, 0 to 1.
fn channels(color: Argb) -> [f32; 4] {
    let [r, g, b, a] = [color.r(), color.g(), color.b(), color.a()].map(|v| f32::from(v) / 255.0);
    [r * a, g * a, b * a, a]
}

fn from_channels([r, g, b, a]: [f32; 4]) -> Argb {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let [r, g, b] = [r, g, b].map(|v| byte(v / a.max(1e-6)));
    Argb::from_argb(byte(a), r, g, b)
}

fn mix(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let [ar, ag, ab, aa] = a;
    let [br, bg, bb, ba] = b;
    [(ar, br), (ag, bg), (ab, bb), (aa, ba)].map(|(a, b)| a + (b - a) * t)
}

#[cfg(test)]
#[allow(clippy::panic, clippy::indexing_slicing, clippy::expect_used)]
mod tests {
    use super::*;

    fn grid() -> MeshGradient {
        let gray = |v: u8| Argb::from_rgb(v, v, v);
        MeshGradient::new(3, (0..9).map(|i| gray(i * 30)).collect())
    }

    #[test]
    fn the_curves_pass_through_the_points() {
        let mesh = grid().with_point(1, 1, 0.7, 0.2);
        for (i, point) in mesh.points().iter().enumerate() {
            let (u, v) = ((i % 3) as f32 / 2.0, (i / 3) as f32 / 2.0);
            assert_eq!(mesh.color_at(u, v), point.color);
            let ([x, y], _) = mesh.sample(u, v);
            let [px, py] = point.position;
            assert!((x - px).abs() < 1e-5 && (y - py).abs() < 1e-5, "{i}");
        }
    }

    #[test]
    fn an_even_grid_of_one_color_is_flat_and_fills_the_box() {
        let red = Argb::from_rgb(200, 10, 10);
        let mesh = MeshGradient::new(4, vec![red; 16]);
        let scene = mesh.scene(100.0, 50.0, None);
        let VectorItem::Mesh { vertices } = &scene.draws()[0].item else {
            panic!("a mesh")
        };
        assert!(vertices
            .iter()
            .all(|v| v.color == CanvasColor::rgba(200, 10, 10, 255)));
        let most = |f: fn(&MeshVertex) -> f32| vertices.iter().map(f).fold(0.0, f32::max);
        assert!((most(|v| v.x) - 100.0).abs() < 1e-3 && (most(|v| v.y) - 50.0).abs() < 1e-3);
    }

    #[test]
    fn sizes_are_limited_and_missing_colors_repeat_the_last() {
        let blue = Argb::from_rgb(0, 0, 255);
        let mesh = MeshGradient::new(40, vec![blue]);
        assert_eq!((mesh.columns(), mesh.rows()), (MAX_MESH_SIDE, 2));
        assert!(mesh.points().iter().all(|p| p.color == blue));
        assert_eq!(MeshGradient::new(0, vec![]).points().len(), 4);
    }

    #[test]
    fn halfway_between_two_gradients() {
        let (a, b) = (grid(), grid().with_point(1, 1, 0.9, 0.9));
        let half = a.lerp(&b, 0.5);
        assert_eq!(half.points()[4].position, [0.7, 0.7]);
        assert_eq!(a.lerp(&b, 0.0), a);
        assert_eq!(a.lerp(&b, 1.0), b);
    }
}
