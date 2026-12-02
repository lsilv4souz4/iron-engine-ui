//! Styled path painting of the `Canvas2D` (fill, stroke and clip).
#![allow(clippy::indexing_slicing)]

use super::*;

impl Canvas2D {
    /// Local path carried to the canvas by the transform (and aligned to the
    /// pixel if requested and `snap_width` given, in px).
    pub(in crate::scene::canvas) fn to_canvas_path(
        &self,
        path: &Path2D,
        snap_width: Option<f32>,
    ) -> Path2D {
        let mut p = if self.state.transform == Affine2::IDENTITY {
            path.clone()
        } else {
            path.transformed(self.state.transform)
        };
        if let (true, Some(wpx)) = (self.state.pixel_snap, snap_width) {
            let s = self.scale;
            let off = if (wpx.round().max(1.0) as i32) % 2 == 1 {
                0.5
            } else {
                0.0
            };
            for q in &mut p.points {
                q.0 = ((q.0 * s - off).round() + off) / s;
                q.1 = ((q.1 * s - off).round() + off) / s;
            }
        }
        p
    }

    /// Canvas: fills `path` (local space) with the state's paint, rule and
    /// effects.
    pub fn fill(&mut self, path: &Path2D) {
        let p = self.to_canvas_path(path, None);
        let paint = self.state.fill.clone();
        self.fill_canvas_path(&p, &paint);
    }

    pub(in crate::scene::canvas) fn fill_canvas_path(&mut self, p: &Path2D, paint: &CanvasPaint) {
        let even_odd = self.state.fill_rule == FillRule::EvenOdd;
        let m = self.state.transform;
        match paint {
            CanvasPaint::Paint(vp) => {
                let mut vp = paint_through(vp, m);
                if self.rec.is_some() && !self.state.layer_effects() {
                    vp = fade(&vp, self.state.global_alpha);
                }
                self.with_effects(|c| {
                    c.even_odd = even_odd;
                    c.fill_path_paint(p, &vp);
                    c.even_odd = false;
                });
            }
            CanvasPaint::Pattern(pat) => {
                let mut pat = pat.clone();
                pat.transform = pat.transform.then(m);
                self.with_effects_fold(false, |c| {
                    if c.rec.is_some() {
                        c.rec_push(VectorItem::FillPattern {
                            path: p.clone(),
                            even_odd,
                            pattern: Box::new(pat),
                        });
                    } else {
                        c.fill_pattern_raw(p, even_odd, &pat);
                    }
                });
            }
        }
    }

    /// Fills `p` (canvas space) with `pat` (texels → canvas dp), without effects.
    pub(in crate::scene::canvas) fn fill_pattern_raw(
        &mut self,
        p: &Path2D,
        even_odd: bool,
        pat: &Pattern,
    ) {
        let to_texel = pat.transform.inverse();
        self.shade_coverage(
            |c| {
                c.even_odd = even_odd;
                c.fill_path(p, CanvasColor::rgba(255, 255, 255, 255));
                c.even_odd = false;
            },
            |x, y| match to_texel {
                Some(t) => {
                    let q = t.point(x, y);
                    pat.sample(q[0], q[1])
                }
                None => [0.0; 4],
            },
        );
    }

    /// Strokes `p` (canvas space) with `pat` (texels → canvas dp), without effects.
    pub(in crate::scene::canvas) fn stroke_pattern_raw(
        &mut self,
        p: &Path2D,
        style: &StrokeStyle,
        pat: &Pattern,
    ) {
        let to_texel = pat.transform.inverse();
        self.shade_coverage(
            |c| {
                c.stroke_path(
                    p,
                    style,
                    &VectorPaint::Solid(CanvasColor::rgba(255, 255, 255, 255)),
                )
            },
            |x, y| match to_texel {
                Some(t) => {
                    let q = t.point(x, y);
                    pat.sample(q[0], q[1])
                }
                None => [0.0; 4],
            },
        );
    }

    /// Draws the coverage with `cover` (white) in a separate buffer and paints
    /// each covered pixel with `shade(x_dp, y_dp)` (premultiplied 0..=255).
    fn shade_coverage(
        &mut self,
        cover: impl FnOnce(&mut Self),
        shade: impl Fn(f32, f32) -> [f32; 4],
    ) {
        let zero = vec![0; self.pixels.len()];
        let below = std::mem::replace(&mut self.pixels, zero);
        let mask = self.mask.take();
        cover(self);
        self.mask = mask;
        let cov = std::mem::replace(&mut self.pixels, below);
        let (w, s) = (self.width as usize, self.scale);
        for (i, px) in cov.as_chunks::<4>().0.iter().enumerate() {
            let a = px[3];
            if a == 0 {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let c = shade((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
            self.blend_at(x as i32, y as i32, c, f32::from(a) / 255.0);
        }
    }

    /// Canvas: strokes `path` (local space) with the state's paint, style and effects
    /// (the width and the dash follow the transform's scale).
    pub fn stroke(&mut self, path: &Path2D) {
        let k = self.state.transform.max_scale();
        let mut style = self.state.stroke_style.clone();
        style.width *= k;
        for d in &mut style.dash {
            *d *= k;
        }
        style.dash_offset *= k;
        let p = self.to_canvas_path(path, Some(style.width * self.scale));
        let paint = self.state.stroke.clone();
        self.stroke_canvas_path(&p, &style, &paint);
    }

    pub(in crate::scene::canvas) fn stroke_canvas_path(
        &mut self,
        p: &Path2D,
        style: &StrokeStyle,
        paint: &CanvasPaint,
    ) {
        let m = self.state.transform;
        match paint {
            CanvasPaint::Paint(vp) => {
                let mut vp = paint_through(vp, m);
                if self.rec.is_some() && !self.state.layer_effects() {
                    vp = fade(&vp, self.state.global_alpha);
                }
                self.with_effects(|c| c.stroke_path(p, style, &vp));
            }
            CanvasPaint::Pattern(pat) => {
                let mut pat = pat.clone();
                pat.transform = pat.transform.then(m);
                self.with_effects_fold(false, |c| {
                    if c.rec.is_some() {
                        c.rec_push(VectorItem::StrokePattern {
                            path: p.clone(),
                            style: style.clone(),
                            pattern: Box::new(pat),
                        });
                    } else {
                        c.stroke_pattern_raw(p, style, &pat);
                    }
                });
            }
        }
    }

    /// Canvas: clips by the interior of `path` (local space, state's
    /// rule) with analytic anti-aliasing and no vertex limit; the
    /// clips intersect. When recorded, it becomes a [`VectorItem::PushClip`]
    /// (coverage mask with AA on the GPU) closed at the `restore`.
    pub fn clip(&mut self, path: &Path2D) {
        let p = self.to_canvas_path(path, None);
        let even_odd = self.state.fill_rule == FillRule::EvenOdd;
        if let Some(rec) = self.rec.as_deref_mut() {
            rec.push(VectorItem::PushClip { path: p, even_odd });
            rec.aa_clips += 1;
            return;
        }
        self.clip_canvas_path(&p, even_odd);
    }

    /// AA clip of `p` (canvas space), intersected with the current one.
    pub(super) fn clip_canvas_path(&mut self, p: &Path2D, even_odd: bool) {
        let zero = vec![0; self.pixels.len()];
        let below = std::mem::replace(&mut self.pixels, zero);
        let old_mask = self.mask.take();
        let old_clip = self.clip;
        self.clip = self.full();
        self.even_odd = even_odd;
        self.fill_path(p, CanvasColor::rgba(255, 255, 255, 255));
        self.even_odd = false;
        self.clip = old_clip;
        let cov = std::mem::replace(&mut self.pixels, below);
        let mut mask: Vec<u8> = cov.as_chunks::<4>().0.iter().map(|px| px[3]).collect();
        if let Some(old) = old_mask {
            for (m, o) in mask.iter_mut().zip(old) {
                *m = ((u16::from(*m) * u16::from(o) + 127) / 255) as u8;
            }
        }
        self.mask = Some(mask);
    }
}
