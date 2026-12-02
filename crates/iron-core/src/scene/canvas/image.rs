//! Images on the `Canvas2D`: bitmap drawing and upload as a texture.
#![allow(clippy::indexing_slicing)]

use super::*;

impl Canvas2D {
    /// Draws the texture `image` into `dest` (dp), sampling the normalized
    /// rectangle `uv` (`[u, v, w, h]`), with `opacity`.
    pub fn draw_image(
        &mut self,
        image: &TextureHandle,
        dest: LayoutRect,
        uv: [f32; 4],
        opacity: f32,
        filter: TextureFilter,
    ) {
        if self.rec.is_some() {
            return;
        }
        let Some(frame) = image.frame() else {
            return;
        };
        let area = self.to_px(dest).intersect(self.clip).intersect(self.full());
        if area.is_empty() || frame.width == 0 || frame.height == 0 || dest.width <= 0.0 {
            return;
        }
        let opacity = opacity.clamp(0.0, 1.0);
        let s = self.scale;
        let (fw, fh) = (frame.width as f32, frame.height as f32);
        let src = |x: i32, y: i32| -> [f32; 4] {
            let x = x.clamp(0, frame.width as i32 - 1) as usize;
            let y = y.clamp(0, frame.height as i32 - 1) as usize;
            let i = (y * frame.width as usize + x) * 4;
            [
                frame.pixels[i] as f32,
                frame.pixels[i + 1] as f32,
                frame.pixels[i + 2] as f32,
                frame.pixels[i + 3] as f32,
            ]
        };
        for py in area.y0..area.y1 {
            let v = ((py as f32 + 0.5) / s - dest.y) / dest.height;
            let ty = (uv[1] + v * uv[3]) * fh - 0.5;
            for px in area.x0..area.x1 {
                let u = ((px as f32 + 0.5) / s - dest.x) / dest.width;
                let tx = (uv[0] + u * uv[2]) * fw - 0.5;
                let c = match filter {
                    TextureFilter::Nearest => {
                        src((tx + 0.5).floor() as i32, (ty + 0.5).floor() as i32)
                    }
                    TextureFilter::Linear => {
                        let (x0, y0) = (tx.floor(), ty.floor());
                        let (fx, fy) = (tx - x0, ty - y0);
                        let (x0, y0) = (x0 as i32, y0 as i32);
                        let (a, b, c, d) = (
                            src(x0, y0),
                            src(x0 + 1, y0),
                            src(x0, y0 + 1),
                            src(x0 + 1, y0 + 1),
                        );
                        let mut o = [0.0; 4];
                        for k in 0..4 {
                            let top = a[k] + (b[k] - a[k]) * fx;
                            let bot = c[k] + (d[k] - c[k]) * fx;
                            o[k] = top + (bot - top) * fy;
                        }
                        o
                    }
                };
                let i = (py as usize * self.width as usize + px as usize) * 4;
                blend(&mut self.pixels[i..i + 4], c, opacity);
            }
        }
        self.stats.images += 1;
    }

    /// Sends the pixels to `slot`: rewrites the same texture if the size did not
    /// change (no allocation), otherwise creates or resizes. Returns the texture.
    pub fn upload(&self, slot: &mut Option<TextureHandle>) -> Result<TextureHandle, TextureError> {
        if let Some(t) = slot {
            if t.size() == Some((self.width, self.height)) {
                t.write(|buf| buf.copy_from_slice(&self.pixels))?;
                return Ok(*t);
            }
            if t.is_live() {
                t.update(self.width, self.height, self.pixels.clone())?;
                return Ok(*t);
            }
        }
        let t = TextureHandle::create(self.width, self.height, self.pixels.clone())?;
        *slot = Some(t);
        Ok(t)
    }

    /// Like [`Canvas2D::upload`], consuming the canvas: a new texture (or one
    /// of another size) receives the pixels without a copy.
    pub fn upload_owned(
        self,
        slot: &mut Option<TextureHandle>,
    ) -> Result<TextureHandle, TextureError> {
        if let Some(t) = slot {
            if t.size() == Some((self.width, self.height)) {
                t.write(|buf| buf.copy_from_slice(&self.pixels))?;
                return Ok(*t);
            }
            if t.is_live() {
                t.update(self.width, self.height, self.pixels)?;
                return Ok(*t);
            }
        }
        let t = TextureHandle::create(self.width, self.height, self.pixels)?;
        *slot = Some(t);
        Ok(t)
    }

    /// Command that draws `texture` (the result of [`Canvas2D::upload`]) into
    /// `rect`, clipped by `clip`. `None` if there is nothing visible.
    pub fn paint_command(
        texture: TextureHandle,
        rect: LayoutRect,
        clip: LayoutRect,
    ) -> Option<PaintCommand> {
        let generation = texture.generation()?;
        if rect.intersect(clip).is_empty() {
            return None;
        }
        Some(PaintCommand::ExternalTexture {
            texture,
            generation,
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            shape: rect,
            radii: [0.0; 4],
            clip,
            opacity: 1.0,
            filter: TextureFilter::Linear,
        })
    }

    /// Like [`Canvas2D::paint_command`], but samples only `uv`
    /// (normalized `[u, v, w, h]`, clamped to `[0, 1]`) with `opacity` (clamped to
    /// `[0, 1]`). Non-finite values fall back to the default (full uv, opacity 1).
    /// `None` if there is nothing visible (empty uv, opacity 0 or outside the clip).
    pub fn paint_command_uv(
        texture: TextureHandle,
        rect: LayoutRect,
        clip: LayoutRect,
        uv: [f32; 4],
        opacity: f32,
    ) -> Option<PaintCommand> {
        let generation = texture.generation()?;
        let uv = if uv.iter().all(|v| v.is_finite()) {
            uv
        } else {
            [0.0, 0.0, 1.0, 1.0]
        };
        let u = uv[0].clamp(0.0, 1.0);
        let v = uv[1].clamp(0.0, 1.0);
        let uv = [u, v, uv[2].clamp(0.0, 1.0 - u), uv[3].clamp(0.0, 1.0 - v)];
        let opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if uv[2] <= 0.0 || uv[3] <= 0.0 || opacity <= 0.0 || rect.intersect(clip).is_empty() {
            return None;
        }
        Some(PaintCommand::ExternalTexture {
            texture,
            generation,
            rect,
            uv,
            shape: rect,
            radii: [0.0; 4],
            clip,
            opacity,
            filter: TextureFilter::Linear,
        })
    }
}
