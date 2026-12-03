//! Layers and effects of the `Canvas2D`: `save_layer`, filters, mask and shadow.
#![allow(clippy::indexing_slicing)]

use super::*;

impl Canvas2D {
    /// Opens a layer: the drawings until the matching [`Canvas2D::restore`]
    /// go to a transparent buffer, which is then composited with
    /// `opacity`, `blend` and `filters` (blur in dp). When recorded, it becomes a
    /// plain `save` (group opacity only on the CPU).
    pub fn save_layer(&mut self, opacity: f32, blend: BlendMode, filters: Vec<CanvasFilter>) {
        if self.rec.is_some() {
            self.rec_push(VectorItem::PushLayer(Box::new(LayerEffects::group(
                opacity, blend, filters,
            ))));
            self.states.push(Saved {
                state: (*self.state).clone(),
                layer: None,
                rec_layer: true,
            });
            self.save_clip();
            return;
        }
        let layer = {
            let zero = vec![0; self.pixels.len()];
            Some(Layer {
                below: std::mem::replace(&mut self.pixels, zero),
                opacity: if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    1.0
                },
                blend,
                filters,
                mask: None,
                shadow: None,
                clip: None,
            })
        };
        self.states.push(Saved {
            state: (*self.state).clone(),
            layer,
            rec_layer: false,
        });
        self.save_clip();
    }

    pub(in crate::scene::canvas) fn finish_saved(&mut self, saved: Saved) {
        *self.state = saved.state;
        if saved.rec_layer {
            self.rec_push(VectorItem::PopLayer);
        }
        if let Some(layer) = saved.layer {
            let mut top = std::mem::replace(&mut self.pixels, layer.below);
            self.filter_buffer(&mut top, &layer.filters);
            if let Some((bitmap, rect)) = &layer.mask {
                self.apply_alpha_mask(&mut top, bitmap, *rect);
            }
            let outer = layer.clip.map(|c| {
                (
                    std::mem::replace(&mut self.clip, c.0),
                    std::mem::replace(&mut self.mask, c.1),
                )
            });
            if let Some(shadow) = layer.shadow.filter(Shadow::visible) {
                let sh = self.shadow_of(&top, shadow);
                self.composite_layer(&sh, layer.blend, layer.opacity);
            }
            self.composite_layer(&top, layer.blend, layer.opacity);
            if let Some((clip, mask)) = outer {
                self.clip = clip;
                self.mask = mask;
            }
        }
    }

    /// CanvasGPU: records `item` (no effect outside recording mode).
    pub(in crate::scene::canvas) fn rec_push(&mut self, item: VectorItem) {
        if let Some(rec) = self.rec.as_deref_mut() {
            rec.push(item);
        }
    }

    /// CanvasGPU (replay): opens the layer of `fx`, composited in the clip `clip`.
    pub(in crate::scene::canvas) fn replay_push_layer(
        &mut self,
        fx: &LayerEffects,
        clip: (PxRect, Option<Vec<u8>>),
    ) {
        let zero = vec![0; self.pixels.len()];
        let layer = Layer {
            below: std::mem::replace(&mut self.pixels, zero),
            opacity: if fx.opacity.is_finite() {
                fx.opacity.clamp(0.0, 1.0)
            } else {
                1.0
            },
            blend: fx.blend,
            filters: fx.filters.clone(),
            mask: fx.mask.clone(),
            shadow: fx.shadow,
            clip: Some(clip),
        };
        self.states.push(Saved {
            state: (*self.state).clone(),
            layer: Some(layer),
            rec_layer: false,
        });
    }

    /// CanvasGPU (replay): AA clip of `path` (canvas space).
    pub(in crate::scene::canvas) fn replay_clip(&mut self, path: &Path2D, even_odd: bool) {
        self.clip_canvas_path(path, even_odd);
    }

    fn filter_buffer(&self, buf: &mut [u8], filters: &[CanvasFilter]) {
        if filters.is_empty() {
            return;
        }
        let s = self.scale;
        let scaled: Vec<CanvasFilter> = filters
            .iter()
            .map(|f| match f {
                CanvasFilter::Blur(sigma) => CanvasFilter::Blur(sigma * s),
                other => *other,
            })
            .collect();
        let grow: i32 = scaled
            .iter()
            .map(|f| match f {
                CanvasFilter::Blur(sigma) => crate::scene::filter::blur_extent(*sigma),
                CanvasFilter::Color(_) => 0,
            })
            .sum();
        let alpha = buf.as_chunks::<4>().0.iter().map(|p| p[3]);
        let Some(region) = ink_region(alpha, self.width, self.height, grow) else {
            return;
        };
        apply_filters(buf, self.width, self.height, region, &scaled);
    }

    /// Composites `src` (buffer the size of the canvas) over the pixels with `mode`
    /// and `opacity`, inside the clip (the path-clip mask
    /// interpolates between the destination and the result).
    fn composite_layer(&mut self, src: &[u8], mode: BlendMode, opacity: f32) {
        let clip = self.clip.intersect(self.full());
        if clip.is_empty() || opacity <= 0.0 {
            return;
        }
        let w = self.width as usize;
        let uncovered = mode.affects_uncovered();
        let fast = mode == BlendMode::SrcOver;
        for y in clip.y0..clip.y1 {
            for x in clip.x0..clip.x1 {
                let i = y as usize * w + x as usize;
                let o = i * 4;
                let Some(s) = src.get(o..o + 4) else {
                    continue;
                };
                let s = [s[0], s[1], s[2], s[3]];
                if s[3] == 0 && !uncovered {
                    continue;
                }
                let m = self.mask.as_ref().map_or(255, |m| m[i]);
                if m == 0 {
                    continue;
                }
                let dst = &mut self.pixels[o..o + 4];
                let d = [dst[0], dst[1], dst[2], dst[3]];
                let r = if fast {
                    let k = opacity;
                    let inv = 1.0 - f32::from(s[3]) * k / 255.0;
                    super::super::round4(
                        [0, 1, 2, 3].map(|c| f32::from(s[c]) * k + f32::from(d[c]) * inv),
                    )
                } else {
                    bm::blend_u8(s, d, mode, opacity)
                };
                let r = if m < 255 {
                    let t = f32::from(m) / 255.0;
                    super::super::round4(
                        [0, 1, 2, 3]
                            .map(|c| f32::from(d[c]) + (f32::from(r[c]) - f32::from(d[c])) * t),
                    )
                } else {
                    r
                };
                dst.copy_from_slice(&r);
            }
        }
    }

    /// Draws with the state's effects (temporary layer) or directly.
    pub(in crate::scene::canvas) fn with_effects(&mut self, draw: impl FnOnce(&mut Self)) {
        self.with_effects_fold(true, draw);
    }

    /// Like [`Self::with_effects`]; when recorded, `fold_alpha` says whether the global
    /// opacity was already folded into the paint (otherwise it goes to the layer).
    pub(in crate::scene::canvas) fn with_effects_fold(
        &mut self,
        fold_alpha: bool,
        draw: impl FnOnce(&mut Self),
    ) {
        if self.rec.is_some() {
            let alpha_layer = !fold_alpha && self.state.global_alpha < 1.0;
            if !(self.state.layer_effects() || alpha_layer) {
                draw(self);
                return;
            }
            let fx = LayerEffects {
                opacity: self.state.global_alpha.clamp(0.0, 1.0),
                blend: self.state.blend,
                filters: self.state.filters.clone(),
                mask: self.state.mask.clone(),
                shadow: self.state.shadow.filter(Shadow::visible),
            };
            self.rec_push(VectorItem::PushLayer(Box::new(fx)));
            let saved_state = (*self.state).clone();
            self.state.blend = BlendMode::SrcOver;
            self.state.global_alpha = 1.0;
            self.state.shadow = None;
            self.state.filters.clear();
            self.state.mask = None;
            draw(self);
            *self.state = saved_state;
            self.rec_push(VectorItem::PopLayer);
            return;
        }
        if !self.state.has_effects() {
            draw(self);
            return;
        }
        let zero = vec![0; self.pixels.len()];
        let below = std::mem::replace(&mut self.pixels, zero);
        // Drawing into the layer ignores opacity/blend (applied at composition).
        let saved_state = (*self.state).clone();
        self.state.blend = BlendMode::SrcOver;
        self.state.global_alpha = 1.0;
        self.state.shadow = None;
        self.state.filters.clear();
        self.state.mask = None;
        draw(self);
        *self.state = saved_state;
        let mut layer = std::mem::replace(&mut self.pixels, below);
        let filters = self.state.filters.clone();
        self.filter_buffer(&mut layer, &filters);
        if let Some((bitmap, rect)) = self.state.mask.clone() {
            self.apply_alpha_mask(&mut layer, &bitmap, rect);
        }
        let (mode, alpha) = (self.state.blend, self.state.global_alpha);
        if let Some(shadow) = self.state.shadow.filter(Shadow::visible) {
            let sh = self.shadow_of(&layer, shadow);
            self.composite_layer(&sh, mode, alpha);
        }
        self.composite_layer(&layer, mode, alpha);
    }

    fn apply_alpha_mask(&self, buf: &mut [u8], mask: &Bitmap, rect: LayoutRect) {
        let s = self.scale;
        let (w, h) = (self.width as usize, self.height as usize);
        let (mw, mh) = (mask.width() as f32, mask.height() as f32);
        for y in 0..h {
            let v = ((y as f32 + 0.5) / s - rect.y) / rect.height * mh;
            for x in 0..w {
                let o = (y * w + x) * 4;
                if buf[o + 3] == 0 {
                    continue;
                }
                let u = ((x as f32 + 0.5) / s - rect.x) / rect.width * mw;
                let inside = u >= 0.0 && v >= 0.0 && u < mw && v < mh;
                let a = if inside && rect.width > 0.0 && rect.height > 0.0 {
                    mask.sample(u, v, ImageFilter::Bilinear, Wrap::Clamp)[3] / 255.0
                } else {
                    0.0
                };
                for c in &mut buf[o..o + 4] {
                    *c = super::super::round_u8(f32::from(*c) * a);
                }
            }
        }
    }

    /// Shadow of `layer`: alpha offset (whole px), blurred and tinted.
    fn shadow_of(&self, layer: &[u8], shadow: Shadow) -> Vec<u8> {
        let s = self.scale;
        let (w, h) = (self.width as i32, self.height as i32);
        let (dx, dy) = (
            (shadow.offset.0 * s).round() as i32,
            (shadow.offset.1 * s).round() as i32,
        );
        let mut a8 = vec![0u8; (w * h) as usize];
        for y in 0..h {
            let sy = y - dy;
            if sy < 0 || sy >= h {
                continue;
            }
            for x in 0..w {
                let sx = x - dx;
                if sx < 0 || sx >= w {
                    continue;
                }
                a8[(y * w + x) as usize] = layer[((sy * w + sx) * 4 + 3) as usize];
            }
        }
        if shadow.blur > 0.0 {
            let grow = crate::scene::filter::blur_extent(shadow.blur * s);
            if let Some(region) = ink_region(a8.iter().copied(), self.width, self.height, grow) {
                gaussian_blur_a8(&mut a8, self.width, self.height, region, shadow.blur * s);
            }
        }
        let c = premul(shadow.color, 1.0).map(f32::from);
        let mut out = vec![0u8; (w * h * 4) as usize];
        for (px, a) in out.as_chunks_mut::<4>().0.iter_mut().zip(&a8) {
            if *a == 0 {
                continue;
            }
            let k = f32::from(*a) / 255.0;
            for (o, ch) in px.iter_mut().zip(c) {
                *o = super::super::round_u8(ch * k);
            }
        }
        out
    }
}
