//! Drawing: rasterization, entry and tooltip.

use super::*;

/// Grid and the kind on the canvas (local coordinates). Runs on the UI
/// thread or on a worker of the compute executor.
fn draw_spec<S: PlotSpec>(
    spec: &S,
    canvas: &mut Canvas2D,
    geo: &PlotGeo,
    theme: &ThemeManager,
    scale: f32,
    progress: f32,
) -> usize {
    let p = geo.plot;
    let grid = CanvasColor::from_argb(theme.scheme().outline_variant.0);
    for y in &geo.grid_y {
        let y = (y - p.y).round() + 0.25;
        canvas.stroke_line((0.0, y), (p.width, y), 0.5, grid);
    }
    for x in &geo.grid_x {
        let x = (x - p.x).round() + 0.25;
        canvas.stroke_line((x, 0.0), (x, p.height), 0.5, grid);
    }
    let local = LayoutRect::new(0.0, 0.0, p.width, p.height);
    let mut cx = DrawCtx {
        canvas,
        scales: geo.scales_in(local),
        theme,
        progress,
        scale,
    };
    spec.draw(&mut cx)
}

impl<S: PlotSpec> Md3Plot<S> {
    pub(super) fn raster_scale(plot: LayoutRect) -> f32 {
        crate::surface::raster_scale(plot)
    }

    /// Grid and the kind on the canvas (local coordinates).
    pub(super) fn draw_into(
        &self,
        canvas: &mut Canvas2D,
        geo: &PlotGeo,
        theme: &ThemeManager,
        scale: f32,
        progress: f32,
    ) -> usize {
        draw_spec(&*self.spec, canvas, geo, theme, scale, progress)
    }

    pub(super) fn plot_texture(
        &self,
        geo: &PlotGeo,
        theme: &ThemeManager,
        progress: f32,
    ) -> Option<PlotSurface> {
        if geo.plot.width < 1.0 || geo.plot.height < 1.0 {
            return None;
        }
        let scale = Self::raster_scale(geo.plot);
        let mut h = DefaultHasher::new();
        self.revision.hash(&mut h);
        progress.to_bits().hash(&mut h);
        for v in [geo.plot.width, geo.plot.height, scale] {
            v.to_bits().hash(&mut h);
        }
        crate::surface::theme_key(theme).hash(&mut h);
        self.canvas_backend().hash(&mut h);
        let key = h.finish();
        let spec = LayerSpec {
            key,
            backend: self.canvas_backend(),
            width: geo.plot.width,
            height: geo.plot.height,
            scale,
        };
        let mut guard = self.raster.borrow_mut();
        let PlotRaster {
            key: kept,
            texture,
            info,
            count,
            ..
        } = &mut *guard;
        // The shared flow (`SurfaceSlot::produce`).
        texture.produce(
            kept,
            spec,
            &self.wake,
            &mut |done| {
                *count += 1;
                *info = Some(done);
            },
            || {
                let spec = Arc::clone(&self.spec);
                let job_theme = self.job_theme.get(theme);
                let job_geo = geo.clone();
                Arc::new(move |canvas: &mut Canvas2D| {
                    draw_spec(&*spec, canvas, &job_geo, &job_theme, scale, progress)
                })
            },
            |canvas| self.draw_into(canvas, geo, theme, scale, progress),
        )
    }

    pub(super) fn entry_settled(&self) -> bool {
        self.reduced_motion
            || ((self.entry.position - self.entry.target).abs() <= f32::EPSILON
                && self.entry.velocity.abs() <= f32::EPSILON)
    }

    /// Plot of the entry in the cheap styles; `false` = draw as `Draw`.
    pub(super) fn paint_styled_entry(
        &self,
        geo: &PlotGeo,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<PaintCommand>,
    ) -> bool {
        use iron_engine_core::scene::Affine2;
        let p = self.entry_progress();
        if !p.is_finite() {
            return false;
        }
        let style = match self.entry_style {
            EntryStyle::Draw => return false,
            EntryStyle::Spin if !self.spec.radial() => return false,
            s => s,
        };
        let Some(t) = self.plot_texture(geo, theme, 1.0) else {
            return false;
        };
        let plot = geo.plot;
        let c = p.clamp(0.0, 1.0);
        match style {
            EntryStyle::Fade => {
                if let Some(cmd) = t.paint_command_uv(plot, clip, [0.0, 0.0, 1.0, 1.0], c) {
                    out.push(cmd);
                }
            }
            EntryStyle::Wipe => {
                // Right to left the plot is revealed from the right.
                let (rect, uv) = if self.rtl {
                    (
                        LayoutRect::new(
                            plot.x + plot.width * (1.0 - c),
                            plot.y,
                            plot.width * c,
                            plot.height,
                        ),
                        [1.0 - c, 0.0, c, 1.0],
                    )
                } else {
                    (
                        LayoutRect::new(plot.x, plot.y, plot.width * c, plot.height),
                        [0.0, 0.0, c, 1.0],
                    )
                };
                let opacity = (p / 0.3).clamp(0.0, 1.0);
                if let Some(cmd) = t.paint_command_uv(rect, clip, uv, opacity) {
                    out.push(cmd);
                }
            }
            _ => {
                let (cx, cy) = (plot.x + plot.width * 0.5, plot.y + plot.height * 0.5);
                let matrix = if style == EntryStyle::Spin {
                    Affine2::rotation(-(1.0 - p) * std::f32::consts::TAU).around(cx, cy)
                } else {
                    Affine2::scale(c, c).around(cx, cy)
                };
                let outer = plot.intersect(clip);
                if c <= 0.0 || outer.is_empty() || matrix.inverse().is_none() {
                    return true;
                }
                if let Some(cmd) = t.paint_command(plot, plot) {
                    out.push(PaintCommand::Transform {
                        matrix,
                        clip: outer,
                        opacity: c,
                        commands: vec![cmd],
                    });
                }
            }
        }
        true
    }

    pub(super) fn push_rect(
        out: &mut Vec<GpuPrimitiveInstance>,
        r: LayoutRect,
        clip: LayoutRect,
        color: [f32; 4],
        radius: f32,
    ) {
        out.push(GpuPrimitiveInstance {
            bounds: r.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: [radius; 4],
            bg_color: color,
            ..Default::default()
        });
    }

    pub(super) fn tooltip_rect(
        &self,
        geo: &PlotGeo,
        rect: LayoutRect,
    ) -> Option<(LayoutRect, String)> {
        let text = self.active_text()?;
        let (r, c) = self.active?;
        let (px, py) = self.spec.anchor(&geo.scales(), r, c)?;
        let style = self.style(TypeRole::BodySmall);
        let w = TextLayout::shape_styled(&text, &style).width + 16.0;
        let h = style.line_height.max(style.size as f32) + 8.0;
        let x = (px - w * 0.5).clamp(rect.x, (rect.x + rect.width - w).max(rect.x));
        let mut y = py - h - 12.0;
        if y < rect.y {
            y = py + 12.0;
        }
        Some((LayoutRect::new(x, y, w, h), text))
    }
}
