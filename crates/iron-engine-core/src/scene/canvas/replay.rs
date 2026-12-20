//! Replay of a recorded scene (`VectorScene`) onto the `Canvas2D`.
#![allow(clippy::indexing_slicing)]

use super::*;

impl Canvas2D {
    /// Draws the recorded scene `scene` to pixels (identity, at the
    /// canvas scale): the CPU reference for the GPU, the PNG export and the fallback.
    ///
    /// CanvasGPU: recorded layers, AA clips, images and patterns are
    /// redone with the same code as the direct canvas; stacks left open at the
    /// end of the scene are closed (as on the GPU).
    pub fn replay(&mut self, scene: &VectorScene) {
        if self.rec.is_some() {
            return;
        }
        // true = layer, false = clip with AA.
        let mut open: Vec<bool> = Vec::new();
        for d in scene.draws() {
            match &d.item {
                VectorItem::PushLayer(fx) => {
                    self.save_clip();
                    if let Some(r) = d.clip {
                        self.clip_rect(r);
                    }
                    if let Some(p) = &d.clip_path {
                        self.clip_path(p);
                    }
                    let clip = (self.clip, self.mask.clone());
                    self.restore_clip();
                    self.replay_push_layer(fx, clip);
                    open.push(true);
                    continue;
                }
                VectorItem::PushClip { path, even_odd } => {
                    self.save_clip();
                    self.replay_clip(path, *even_odd);
                    open.push(false);
                    continue;
                }
                VectorItem::PopLayer | VectorItem::PopClip => {
                    self.replay_close(open.pop());
                    continue;
                }
                _ => {}
            }
            self.save_clip();
            if let Some(r) = d.clip {
                self.clip_rect(r);
            }
            if let Some(p) = &d.clip_path {
                self.clip_path(p);
            }
            match &d.item {
                VectorItem::Fill { path, paint } => self.fill_path_paint(path, paint),
                VectorItem::Stroke { path, style, paint } => self.stroke_path(path, style, paint),
                VectorItem::Points { shape, points } => self.fill_points(*shape, points),
                VectorItem::Rects { rects } => self.fill_rects(rects),
                VectorItem::Mesh { vertices } => self.fill_mesh(vertices),
                VectorItem::Segments {
                    width,
                    cap,
                    segments,
                } => self.stroke_segments(*width, *cap, segments),
                VectorItem::FillEvenOdd { path, paint } => {
                    self.even_odd = true;
                    self.fill_path_paint(path, paint);
                    self.even_odd = false;
                }
                VectorItem::Image(img) => self.replay_image(img),
                VectorItem::FillPattern {
                    path,
                    even_odd,
                    pattern,
                } => self.fill_pattern_raw(path, *even_odd, pattern),
                VectorItem::StrokePattern {
                    path,
                    style,
                    pattern,
                } => self.stroke_pattern_raw(path, style, pattern),
                VectorItem::PushLayer(_)
                | VectorItem::PopLayer
                | VectorItem::PushClip { .. }
                | VectorItem::PopClip => {}
            }
            self.restore_clip();
        }
        while let Some(kind) = open.pop() {
            self.replay_close(Some(kind));
        }
    }

    /// Closes a layer (`Some(true)`) or an AA clip (`Some(false)`).
    fn replay_close(&mut self, kind: Option<bool>) {
        match kind {
            Some(true) => {
                if let Some(saved) = self.states.pop() {
                    self.finish_saved(saved);
                }
            }
            Some(false) => self.restore_clip(),
            None => {}
        }
    }
}
