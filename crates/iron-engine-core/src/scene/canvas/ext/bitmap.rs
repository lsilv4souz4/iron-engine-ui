//! Reading and writing pixels and bitmaps on the `Canvas2D`, including nine-slice.
#![allow(clippy::indexing_slicing)]

use super::*;

impl Canvas2D {
    /// Canvas: pixels of the rectangle `(x, y, w, h)` (px) as [`ImageData`]
    /// (non-premultiplied RGBA; transparent outside the canvas).
    pub fn get_image_data(&self, x: i32, y: i32, w: u32, h: u32) -> ImageData {
        let mut out = ImageData::new(w, h);
        for j in 0..h {
            for i in 0..w {
                let (sx, sy) = (x + i as i32, y + j as i32);
                if sx < 0 || sy < 0 {
                    continue;
                }
                if let Some(p) = self.pixel(sx as u32, sy as u32) {
                    let a = p[3];
                    let un = |c: u8| {
                        if a == 0 {
                            0
                        } else {
                            ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                        }
                    };
                    out.set(i, j, [un(p[0]), un(p[1]), un(p[2]), a]);
                }
            }
        }
        out
    }

    /// Canvas: writes `data` at `(x, y)` (px), replacing the pixels (no
    /// transform, clip or blending, as in HTML).
    pub fn put_image_data(&mut self, data: &ImageData, x: i32, y: i32) {
        if self.rec.is_some() {
            return;
        }
        let pre = data.to_premultiplied();
        let w = self.width as i32;
        for j in 0..data.height as i32 {
            for i in 0..data.width as i32 {
                let (dx, dy) = (x + i, y + j);
                if dx < 0 || dy < 0 || dx >= w || dy >= self.height as i32 {
                    continue;
                }
                let s = ((j * data.width as i32 + i) * 4) as usize;
                let d = ((dy * w + dx) * 4) as usize;
                if let (Some(src), Some(dst)) = (pre.get(s..s + 4), self.pixels.get_mut(d..d + 4)) {
                    dst.copy_from_slice(src);
                }
            }
        }
    }

    /// Canvas: copy of the pixels as a [`Bitmap`] (for patterns and masks).
    pub fn to_bitmap(&self) -> Option<Bitmap> {
        Bitmap::from_premultiplied(self.width, self.height, self.pixels.clone())
    }

    /// Canvas: draws the rectangle `src` (texels) of `bitmap` into `dest`
    /// (local space), with the state's filter (mipmaps when shrinking if the
    /// bitmap has them), transform, effects and anti-aliased edges.
    ///
    /// When recorded, it becomes a [`VectorItem::Image`] with a copy of the bitmap; use
    /// [`Canvas2D::draw_bitmap_shared`] so the GPU reuses the texture
    /// across recordings.
    pub fn draw_bitmap(&mut self, bitmap: &Bitmap, src: LayoutRect, dest: LayoutRect) {
        self.draw_bitmap_with(bitmap, || Arc::new(bitmap.clone()), src, dest);
    }

    /// CanvasGPU: like [`Canvas2D::draw_bitmap`], with the bitmap shared
    /// (recorded without a copy; the GPU keeps the texture by the identity of the `Arc`).
    pub fn draw_bitmap_shared(&mut self, bitmap: &Arc<Bitmap>, src: LayoutRect, dest: LayoutRect) {
        self.draw_bitmap_with(bitmap, || Arc::clone(bitmap), src, dest);
    }

    fn draw_bitmap_with(
        &mut self,
        bitmap: &Bitmap,
        shared: impl FnOnce() -> Arc<Bitmap>,
        src: LayoutRect,
        dest: LayoutRect,
    ) {
        if !(src.width > 0.0 && src.height > 0.0 && dest.width > 0.0 && dest.height > 0.0) {
            return;
        }
        let m = self.state.transform;
        let filter = self.state.image_filter;
        if self.rec.is_some() {
            let item = VectorItem::Image(Box::new(ImageDraw {
                bitmap: shared(),
                src,
                dest,
                transform: m,
                filter,
                snap: false,
            }));
            self.with_effects_fold(false, |c| c.rec_push(item));
        } else {
            self.with_effects(|c| c.draw_bitmap_raw(bitmap, src, dest, m, filter, false));
        }
        self.stats.images += 1;
    }

    /// CanvasGPU (replay): draws a [`VectorItem::Image`] without effects.
    pub(in crate::scene::canvas) fn replay_image(&mut self, d: &ImageDraw) {
        self.draw_bitmap_raw(&d.bitmap, d.src, d.dest, d.transform, d.filter, d.snap);
    }

    /// Without effects; `snap` aligns the edges to the pixel (9-slice pieces).
    fn draw_bitmap_raw(
        &mut self,
        bitmap: &Bitmap,
        src: LayoutRect,
        dest: LayoutRect,
        m: Affine2,
        filter: ImageFilter,
        snap: bool,
    ) {
        let s = self.scale;
        let dev = m.then(Affine2::scale(s, s));
        let Some(inv) = dev.inverse() else {
            return;
        };
        let corners = [
            dev.point(dest.x, dest.y),
            dev.point(dest.x + dest.width, dest.y),
            dev.point(dest.x + dest.width, dest.y + dest.height),
            dev.point(dest.x, dest.y + dest.height),
        ];
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in &corners {
            x0 = x0.min(c[0]);
            y0 = y0.min(c[1]);
            x1 = x1.max(c[0]);
            y1 = y1.max(c[1]);
        }
        let area = PxRect {
            x0: (x0 - 1.0).floor().max(-1.0e6) as i32,
            y0: (y0 - 1.0).floor().max(-1.0e6) as i32,
            x1: (x1 + 1.0).ceil().min(1.0e6) as i32,
            y1: (y1 + 1.0).ceil().min(1.0e6) as i32,
        }
        .intersect(self.clip)
        .intersect(self.full());
        if area.is_empty() {
            return;
        }
        // Source texels per destination pixel (downscale > 1).
        let footprint = (src.width / dest.width).max(src.height / dest.height) / dev.max_scale();
        let axis = m.0[1] == 0.0 && m.0[2] == 0.0;
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let cov = if snap {
                    let inside =
                        px >= x0.round() && px < x1.round() && py >= y0.round() && py < y1.round();
                    if inside {
                        1.0
                    } else {
                        0.0
                    }
                } else if axis {
                    // Exact pixel area inside the aligned rectangle.
                    let ox = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
                    let oy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
                    ox * oy
                } else {
                    sdf::coverage(sdf::convex([px, py], &corners))
                };
                if cov <= 1.0 / 512.0 {
                    continue;
                }
                let l = inv.point(px, py);
                let u = src.x + (l[0] - dest.x) / dest.width * src.width;
                let v = src.y + (l[1] - dest.y) / dest.height * src.height;
                // Inside the source clip (does not leak neighboring texels).
                let u = u.clamp(src.x, src.x + src.width - 1e-3);
                let v = v.clamp(src.y, src.y + src.height - 1e-3);
                let c = if footprint > 1.0 {
                    bitmap.sample_lod(u, v, footprint, filter, Wrap::Clamp)
                } else {
                    bitmap.sample(u, v, filter, Wrap::Clamp)
                };
                self.blend_at(x, y, c, cov);
            }
        }
    }

    /// Canvas: 9-slice — the corners of `bitmap` (borders `slice`, texels) at
    /// natural size (1 texel = 1 dp), borders stretched along one axis and the
    /// center along both, filling `dest` without seams (pieces aligned to the
    /// pixel).
    pub fn draw_nine_slice(&mut self, bitmap: &Bitmap, slice: NineSlice, dest: LayoutRect) {
        let shared = self.rec.is_some().then(|| Arc::new(bitmap.clone()));
        self.nine_slice_with(bitmap, shared, slice, dest);
    }

    /// CanvasGPU: like [`Canvas2D::draw_nine_slice`], with the bitmap shared.
    pub fn draw_nine_slice_shared(
        &mut self,
        bitmap: &Arc<Bitmap>,
        slice: NineSlice,
        dest: LayoutRect,
    ) {
        let shared = self.rec.is_some().then(|| Arc::clone(bitmap));
        self.nine_slice_with(bitmap, shared, slice, dest);
    }

    fn nine_slice_with(
        &mut self,
        bitmap: &Bitmap,
        shared: Option<Arc<Bitmap>>,
        slice: NineSlice,
        dest: LayoutRect,
    ) {
        let (bw, bh) = (bitmap.width() as f32, bitmap.height() as f32);
        let l = slice.left.clamp(0.0, bw);
        let r = slice.right.clamp(0.0, bw - l);
        let t = slice.top.clamp(0.0, bh);
        let b = slice.bottom.clamp(0.0, bh - t);
        let dl = l.min(dest.width / 2.0);
        let dr = r.min(dest.width / 2.0);
        let dt = t.min(dest.height / 2.0);
        let db = b.min(dest.height / 2.0);
        let sx = [0.0, l, bw - r, bw];
        let sy = [0.0, t, bh - b, bh];
        let dx = [
            dest.x,
            dest.x + dl,
            dest.x + dest.width - dr,
            dest.x + dest.width,
        ];
        let dy = [
            dest.y,
            dest.y + dt,
            dest.y + dest.height - db,
            dest.y + dest.height,
        ];
        let m = self.state.transform;
        let filter = self.state.image_filter;
        self.with_effects_fold(shared.is_none(), |c| {
            for j in 0..3 {
                for i in 0..3 {
                    let src = LayoutRect::new(sx[i], sy[j], sx[i + 1] - sx[i], sy[j + 1] - sy[j]);
                    let dst = LayoutRect::new(dx[i], dy[j], dx[i + 1] - dx[i], dy[j + 1] - dy[j]);
                    if src.width > 0.0 && src.height > 0.0 && dst.width > 0.0 && dst.height > 0.0 {
                        if let Some(b) = &shared {
                            c.rec_push(VectorItem::Image(Box::new(ImageDraw {
                                bitmap: Arc::clone(b),
                                src,
                                dest: dst,
                                transform: m,
                                filter,
                                snap: true,
                            })));
                        } else {
                            c.draw_bitmap_raw(bitmap, src, dst, m, filter, true);
                        }
                    }
                }
            }
        });
        self.stats.images += 1;
    }
}
