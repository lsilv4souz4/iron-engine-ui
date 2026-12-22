//! Drawing: colors, rasterization and entry styles.

use super::*;

/// Color of series (or slice) `i` in the theme.
fn series_color_in(theme: &ThemeManager, i: usize) -> Argb {
    let s = theme.scheme();
    let base = Hct::from_argb(s.primary);
    let hue = (base.hue() + 137.508 * i as f64).rem_euclid(360.0);
    let chroma = base.chroma().max(48.0);
    let tone = if s.is_dark { 80.0 } else { 40.0 };
    Hct::from_hct(hue, chroma, tone).argb()
}

impl Md3Chart {
    // -------------------------------------------------------------- cores

    /// Color of series (or slice) `i` in the theme.
    pub fn series_color(&self, theme: &ThemeManager, i: usize) -> Argb {
        series_color_in(theme, i)
    }

    // ------------------------------------------------------------ drawing

    pub(super) fn raster_key(
        &self,
        geo: &ChartGeometry,
        theme: &ThemeManager,
        scale: f32,
        layer: Layer,
    ) -> u64 {
        let mut h = DefaultHasher::new();
        self.revision.hash(&mut h);
        self.kind.hash(&mut h);
        layer.hash(&mut h);
        for v in [geo.plot.width, geo.plot.height, scale] {
            v.to_bits().hash(&mut h);
        }
        geo.view.hash_into(&mut h);
        crate::surface::theme_key(theme).hash(&mut h);
        // Bubble radii are drawn into the raster.
        self.metrics
            .components()
            .chart
            .bubble_max
            .to_bits()
            .hash(&mut h);
        self.series.len().hash(&mut h);
        self.canvas_backend().hash(&mut h);
        h.finish()
    }

    pub(super) fn raster_scale(plot: LayoutRect) -> f32 {
        crate::surface::raster_scale(plot)
    }

    /// Rasterizes the plot if the key changed; returns the texture.
    pub(super) fn plot_texture(
        &self,
        geo: &ChartGeometry,
        theme: &ThemeManager,
        layer: Layer,
    ) -> Option<PlotSurface> {
        if geo.plot.width < 1.0 || geo.plot.height < 1.0 {
            return None;
        }
        let scale = Self::raster_scale(geo.plot);
        let key = self.raster_key(geo, theme, scale, layer);
        let backend = self.canvas_backend();
        let mut guard = self.raster.borrow_mut();
        let Raster {
            key: full_key,
            texture,
            anim_key,
            anim_texture,
            info,
            count,
            ..
        } = &mut *guard;
        let (slot_key, slot) = match layer {
            Layer::Full(_) => (full_key, texture),
            Layer::Series => (anim_key, anim_texture),
        };
        let local = ChartGeometry {
            plot: LayoutRect::new(0.0, 0.0, geo.plot.width, geo.plot.height),
            y_ticks: geo
                .y_ticks
                .iter()
                .map(|(v, y, l)| (*v, y - geo.plot.y, l.clone()))
                .collect(),
            // Horizontal bars use the x ticks for the grid.
            x_ticks: if self.is_horizontal() {
                geo.x_ticks
                    .iter()
                    .map(|(x, l)| (x - geo.plot.x, l.clone()))
                    .collect()
            } else {
                Vec::new()
            },
            legend: Vec::new(),
            legend_more: None,
            title: None,
            view: geo.view,
        };
        let (progress, with_grid) = match layer {
            Layer::Full(bits) => (f32::from_bits(bits), true),
            Layer::Series => (1.0, false),
        };
        let spec = LayerSpec {
            key,
            backend,
            width: geo.plot.width,
            height: geo.plot.height,
            scale,
        };
        let bubble_max = self.metrics.components().chart.bubble_max;
        // The shared flow (`SurfaceSlot::produce`).
        slot.produce(
            slot_key,
            spec,
            &self.wake,
            &mut |done| {
                *count += 1;
                *info = Some(done);
            },
            || {
                let data = Arc::clone(&self.data);
                let job_theme = self.job_theme.get(theme);
                let job_geo = local.clone();
                Arc::new(move |canvas: &mut Canvas2D| {
                    data.draw_plot(
                        canvas, &job_geo, &job_theme, scale, progress, with_grid, bubble_max,
                    )
                })
            },
            |canvas| {
                self.draw_plot(
                    canvas, &local, theme, scale, progress, with_grid, bubble_max,
                )
            },
        )
    }

    /// The entry has finished (or there is no animation).
    pub(super) fn entry_settled(&self) -> bool {
        self.reduced_motion
            || ((self.entry.position - self.entry.target).abs() <= f32::EPSILON
                && self.entry.velocity.abs() <= f32::EPSILON)
    }

    pub(super) fn release_anim_texture(&self) {
        if let Ok(mut r) = self.raster.try_borrow_mut() {
            r.anim_texture.release();
            r.anim_key = 0;
        }
    }

    /// Frame of the bars' entry without rasterizing: the grid goes as
    /// primitives and the bars (rasterized once in the final state) grow
    /// stretched from the baseline on the GPU (bars are axis-aligned
    /// rectangles, so the stretch reproduces `grow`).
    pub(super) fn paint_entry(
        &self,
        geo: &ChartGeometry,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<PaintCommand>,
    ) {
        let s = theme.scheme();
        let plot = geo.plot;
        let clip_plot = plot.intersect(clip);
        // The bars grow up to their values, not 20 % past them.
        let progress = self.entry_progress().min(1.0);
        let rect = {
            let mut grid = Vec::new();
            let color = s.outline_variant.to_linear_f32_rgba();
            let (_, ys) = self.scales(geo);
            let base = ys.map(0.0f64.clamp(geo.view.y0, geo.view.y1));
            if self.is_horizontal() {
                // Vertical grid and bars stretched from the base to the
                // right (or left).
                for (x, _) in &geo.x_ticks {
                    let x = plot.x + (x - plot.x).round();
                    Self::push_rect(
                        &mut grid,
                        LayoutRect::new(x, plot.y, 0.5, plot.height),
                        clip_plot,
                        color,
                        0.0,
                    );
                }
                if geo.view.y0 < 0.0 && geo.view.y1 > 0.0 {
                    Self::push_rect(
                        &mut grid,
                        LayoutRect::new(base - 0.5, plot.y, 1.0, plot.height),
                        clip_plot,
                        s.outline.to_linear_f32_rgba(),
                        0.0,
                    );
                }
                iron_engine_core::scene::paint::append_paint(out, &grid, &[]);
                LayoutRect::new(
                    base + (plot.x - base) * progress,
                    plot.y,
                    plot.width * progress,
                    plot.height,
                )
            } else {
                for (_, y, _) in &geo.y_ticks {
                    let y = plot.y + (y - plot.y).round();
                    Self::push_rect(
                        &mut grid,
                        LayoutRect::new(plot.x, y, plot.width, 0.5),
                        clip_plot,
                        color,
                        0.0,
                    );
                }
                if geo.view.y0 < 0.0 && geo.view.y1 > 0.0 {
                    Self::push_rect(
                        &mut grid,
                        LayoutRect::new(plot.x, base - 0.5, plot.width, 1.0),
                        clip_plot,
                        s.outline.to_linear_f32_rgba(),
                        0.0,
                    );
                }
                iron_engine_core::scene::paint::append_paint(out, &grid, &[]);
                LayoutRect::new(
                    plot.x,
                    base + (plot.y - base) * progress,
                    plot.width,
                    plot.height * progress,
                )
            }
        };
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let Some(surface) = self.plot_texture(geo, theme, Layer::Series) else {
            return;
        };
        // Stretched from the baseline: on the GPU it is only the scene transform.
        if let Some(cmd) = surface.paint_command(rect, clip_plot) {
            out.push(cmd);
        }
    }

    /// Entry frame in the opt-in styles. Returns `false` when the
    /// style does not apply to the kind (the caller uses `Draw`).
    pub(super) fn paint_styled_entry(
        &self,
        geo: &ChartGeometry,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<PaintCommand>,
    ) -> bool {
        let p = self.entry_progress();
        if !p.is_finite() {
            return false;
        }
        match (self.entry_style, self.kind) {
            (EntryStyle::Draw, _) | (_, ChartKind::Bar) => false,
            (style, ChartKind::Line | ChartKind::Area) => {
                self.paint_line_entry(style, p, geo, clip, theme, out)
            }
            (style, ChartKind::Scatter) => {
                self.paint_scatter_entry(style, p, geo, clip, theme, out)
            }
            (style, ChartKind::Pie | ChartKind::Donut) => {
                self.paint_radial_entry(style, p, geo, clip, theme, out)
            }
        }
    }

    /// The final raster (grid and series at rest). It is the same key as
    /// the rest state, so settling does not rasterize again.
    pub(super) fn final_texture(
        &self,
        geo: &ChartGeometry,
        theme: &ThemeManager,
    ) -> Option<PlotSurface> {
        self.plot_texture(geo, theme, Layer::Full(1.0f32.to_bits()))
    }

    /// `Fade` (any non-bar kind): final raster with opacity.
    /// Returns `true` even with nothing visible (opacity 0 on the 1st frame).
    pub(super) fn paint_fade_entry(
        &self,
        p: f32,
        geo: &ChartGeometry,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<PaintCommand>,
    ) -> bool {
        let Some(t) = self.final_texture(geo, theme) else {
            return false;
        };
        if let Some(cmd) =
            t.paint_command_uv(geo.plot, clip, [0.0, 0.0, 1.0, 1.0], p.clamp(0.0, 1.0))
        {
            out.push(cmd);
        }
        true
    }

    /// Line and area entry (`Wipe`, `Fade`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_line_entry(
        &self,
        style: EntryStyle,
        p: f32,
        geo: &ChartGeometry,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<PaintCommand>,
    ) -> bool {
        match style {
            EntryStyle::Fade => self.paint_fade_entry(p, geo, clip, theme, out),
            EntryStyle::Wipe => {
                let Some(t) = self.final_texture(geo, theme) else {
                    return false;
                };
                let c = p.clamp(0.0, 1.0);
                let plot = geo.plot;
                // On an axis that runs from the right, the plot is
                // revealed from the right.
                let (rect, uv) = if self.mirrored() {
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
                true
            }
            _ => false,
        }
    }

    /// Scatter entry (`Fade`, `Grow`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_scatter_entry(
        &self,
        style: EntryStyle,
        p: f32,
        geo: &ChartGeometry,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<PaintCommand>,
    ) -> bool {
        match style {
            EntryStyle::Fade => self.paint_fade_entry(p, geo, clip, theme, out),
            EntryStyle::Grow => {
                let total: usize = self.series.iter().map(|s| s.points.len()).sum();
                if total > SCATTER_GROW_MAX_POINTS {
                    return self.paint_fade_entry(p, geo, clip, theme, out);
                }
                self.paint_scatter_grow(p, geo, clip, theme, out);
                true
            }
            _ => false,
        }
    }

    /// `Grow` on the scatter. No texture: grid and one circle
    /// (square with corners of half-side radius) per visible point, with
    /// radius `3.5 · p`. The spring overshoot is clamped to 1.
    pub(super) fn paint_scatter_grow(
        &self,
        p: f32,
        geo: &ChartGeometry,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<PaintCommand>,
    ) {
        let s = theme.scheme();
        let plot = geo.plot;
        let clip_plot = plot.intersect(clip);
        let mut prims = Vec::new();
        let grid = s.outline_variant.to_linear_f32_rgba();
        for (_, y, _) in &geo.y_ticks {
            let y = plot.y + (y - plot.y).round();
            Self::push_rect(
                &mut prims,
                LayoutRect::new(plot.x, y, plot.width, 0.5),
                clip_plot,
                grid,
                0.0,
            );
        }
        let (xs, ys) = self.scales(geo);
        let base = ys.map(0.0f64.clamp(geo.view.y0, geo.view.y1));
        if geo.view.y0 < 0.0 && geo.view.y1 > 0.0 {
            Self::push_rect(
                &mut prims,
                LayoutRect::new(plot.x, base - 0.5, plot.width, 1.0),
                clip_plot,
                s.outline.to_linear_f32_rgba(),
                0.0,
            );
        }
        let k = p.clamp(0.0, 1.0);
        if k > 0.0 {
            for (si, series) in self.series.iter().enumerate() {
                let color = self.series_color(theme, si).to_linear_f32_rgba();
                for (i, (x, y)) in series.points.iter().enumerate() {
                    let r =
                        self.point_radius(si, i, self.metrics.components().chart.bubble_max) * k;
                    if *x < geo.view.x0 || *x > geo.view.x1 || *y < geo.view.y0 || *y > geo.view.y1
                    {
                        continue;
                    }
                    let (cx, cy) = (xs.map(*x), ys.map(*y));
                    let bounds = LayoutRect::new(cx - r, cy - r, 2.0 * r, 2.0 * r);
                    if bounds.intersect(clip_plot).is_empty() {
                        continue;
                    }
                    Self::push_rect(&mut prims, bounds, clip_plot, color, r);
                }
            }
        }
        iron_engine_core::scene::paint::append_paint(out, &prims, &[]);
    }

    /// Pie and donut entry (`Spin`, `Grow`, `Fade`).
    /// `Spin` and `Grow` wrap the final raster in a single
    /// [`PaintCommand::Transform`] around the plot center. The clip of the
    /// `Transform` (parent coordinates) is `plot ∩ clip`, so the rotated
    /// rectangle never spills out of the plot; the damage uses the bounds of the four
    /// transformed corners (`Affine2::bounds`), conservative for rotation.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_radial_entry(
        &self,
        style: EntryStyle,
        p: f32,
        geo: &ChartGeometry,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<PaintCommand>,
    ) -> bool {
        use iron_engine_core::scene::Affine2;
        let plot = geo.plot;
        let (cx, cy) = (plot.x + plot.width * 0.5, plot.y + plot.height * 0.5);
        let matrix = match style {
            EntryStyle::Fade => return self.paint_fade_entry(p, geo, clip, theme, out),
            // The spring can go past 1 (up to 1.2): in rotation the excess only
            // turns a little backwards, without distortion.
            EntryStyle::Spin => {
                Affine2::rotation(-(1.0 - p) * std::f32::consts::TAU).around(cx, cy)
            }
            // In scale the excess is clamped to 1 (nothing goes past the plot).
            EntryStyle::Grow => {
                let k = p.clamp(0.0, 1.0);
                Affine2::scale(k, k).around(cx, cy)
            }
            EntryStyle::Draw | EntryStyle::Wipe => return false,
        };
        let Some(t) = self.final_texture(geo, theme) else {
            return false;
        };
        let opacity = p.clamp(0.0, 1.0);
        let outer = plot.intersect(clip);
        if opacity <= 0.0 || outer.is_empty() || matrix.inverse().is_none() {
            // First frame (p = 0): nothing visible, but the style applies.
            return true;
        }
        if let Some(cmd) = t.paint_command(plot, plot) {
            out.push(PaintCommand::Transform {
                matrix,
                clip: outer,
                opacity,
                commands: vec![cmd],
            });
        }
        true
    }
}

impl ChartData {
    /// Draws grid and series on the canvas (geometry local to the plot). Returns
    /// how many points were considered. Runs on the UI thread or on a worker
    /// of the compute executor: it reads only the data.
    // The theme's bubble size travels with the call: this runs on a worker too.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_plot(
        &self,
        canvas: &mut Canvas2D,
        geo: &ChartGeometry,
        theme: &ThemeManager,
        scale: f32,
        progress: f32,
        with_grid: bool,
        bubble_max: f32,
    ) -> usize {
        let s = theme.scheme();
        let p = geo.plot;
        if self.kind.is_radial() {
            return self.draw_pie(canvas, geo, theme, progress);
        }
        let grid = CanvasColor::from_argb(s.outline_variant.0);
        let (xs, ys) = self.scales(geo);
        let base_v = 0.0f64.clamp(geo.view.y0, geo.view.y1);
        let base = ys.map(base_v);
        if self.is_horizontal() {
            // Vertical grid at the values and a vertical zero line.
            if with_grid {
                for (x, _) in &geo.x_ticks {
                    let x = x.round() + 0.25;
                    canvas.stroke_line((x, 0.0), (x, p.height), 0.5, grid);
                }
                if geo.view.y0 < 0.0 && geo.view.y1 > 0.0 {
                    canvas.stroke_line(
                        (base, 0.0),
                        (base, p.height),
                        1.0,
                        CanvasColor::from_argb(s.outline.0),
                    );
                }
            }
        } else if with_grid {
            for (_, y, _) in &geo.y_ticks {
                let y = y.round() + 0.25;
                canvas.stroke_line((0.0, y), (p.width, y), 0.5, grid);
            }
        }
        if with_grid && !self.is_horizontal() && geo.view.y0 < 0.0 && geo.view.y1 > 0.0 {
            canvas.stroke_line(
                (0.0, base),
                (p.width, base),
                1.0,
                CanvasColor::from_argb(s.outline.0),
            );
        }
        let grow = |y: f32| base + (y - base) * progress;
        let mut total = 0usize;
        let px_width = (p.width * scale).max(1.0) as usize;
        for (si, series) in self.series.iter().enumerate() {
            let color = CanvasColor::from_argb(series_color_in(theme, si).0);
            match self.kind {
                ChartKind::Line | ChartKind::Area => {
                    let (lo, hi) = visible_range(
                        &series.points,
                        geo.view.x0,
                        geo.view.x1,
                        self.series_sorted(si),
                    );
                    let pts = series.points.get(lo..hi).unwrap_or(&[]);
                    total += pts.len();
                    if self.kind == ChartKind::Area && self.is_stacked() {
                        // Band between the base and the top of the stack.
                        let stacks = self.stacks();
                        let Some(st) = stacks.get(si).and_then(|v| v.get(lo..hi)) else {
                            continue;
                        };
                        let tops: Vec<(f64, f64)> =
                            pts.iter().zip(st).map(|(p, (_, t))| (p.0, *t)).collect();
                        let bases: Vec<(f64, f64)> =
                            pts.iter().zip(st).map(|(p, (b, _))| (p.0, *b)).collect();
                        let map_line = |v: &[(f64, f64)]| -> Vec<(f32, f32)> {
                            let m: Vec<(f32, f32)> = decimate(v, &xs, &ys, px_width)
                                .iter()
                                .map(|(x, y)| (*x, grow(*y)))
                                .collect();
                            apply_curve(m, self.curve, px_width)
                        };
                        let top = map_line(&tops);
                        let bottom = map_line(&bases);
                        if top.len() > 1 {
                            let mut path = Path2D::new();
                            if let Some(first) = top.first() {
                                path.move_to(first.0, first.1);
                            }
                            for pt in top.iter().skip(1).chain(bottom.iter().rev()) {
                                path.line_to(pt.0, pt.1);
                            }
                            path.close();
                            canvas.fill_path(&path, color.with_alpha(0.5));
                        }
                        canvas.stroke_polyline(&top, 2.0, color);
                        continue;
                    }
                    // A point that is not a number is a gap; it
                    // went to the canvas as a NaN vertex.
                    for run in pts.split(|p| !(p.0.is_finite() && p.1.is_finite())) {
                        if run.is_empty() {
                            continue;
                        }
                        let mapped = decimate(run, &xs, &ys, px_width);
                        let line: Vec<(f32, f32)> =
                            mapped.iter().map(|(x, y)| (*x, grow(*y))).collect();
                        let line = apply_curve(line, self.curve, px_width);
                        if self.kind == ChartKind::Area && line.len() > 1 {
                            let mut path = Path2D::new();
                            if let (Some(first), Some(last)) = (line.first(), line.last()) {
                                path.move_to(first.0, base);
                                for pt in &line {
                                    path.line_to(pt.0, pt.1);
                                }
                                path.line_to(last.0, base);
                            }
                            canvas.fill_path(&path, color.with_alpha(0.28));
                        }
                        canvas.stroke_polyline(&line, 2.0, color);
                    }
                }
                ChartKind::Bar if self.is_line_series(si) => {
                    // Combined-chart line (secondary axis if requested).
                    // At category `i`, with gaps where y is
                    // not a number.
                    let yl = self.y_scale_for(geo, si);
                    total += series.points.len();
                    let mut line: Vec<(f32, f32)> = Vec::new();
                    for (i, (_, y)) in series.points.iter().enumerate() {
                        if y.is_finite() {
                            let pt = (xs.map(i as f64), grow(yl.map(*y)));
                            canvas.fill_circle(pt.0, pt.1, 3.0, color);
                            line.push(pt);
                        } else {
                            canvas.stroke_polyline(&line, 2.0, color);
                            line.clear();
                        }
                    }
                    canvas.stroke_polyline(&line, 2.0, color);
                }
                ChartKind::Bar => {
                    total += series.points.len();
                    for i in 0..series.points.len() {
                        if let Some(r) = self.bar_rect(geo, si, i, progress) {
                            canvas.fill_rect(r, color);
                        }
                    }
                }
                ChartKind::Scatter => {
                    let k = progress.clamp(0.0, 1.0);
                    if k <= 0.0 {
                        continue;
                    }
                    let alpha = if self.bubble_sizes.is_empty() {
                        0.85
                    } else {
                        0.6
                    };
                    if self.bubble_sizes.is_empty() {
                        if let Some(drawn) =
                            draw_density(canvas, &series.points, geo, (&xs, &ys), k, color, alpha)
                        {
                            total += drawn;
                            continue;
                        }
                    }
                    for (i, (x, y)) in series.points.iter().enumerate() {
                        if *x < geo.view.x0
                            || *x > geo.view.x1
                            || *y < geo.view.y0
                            || *y > geo.view.y1
                        {
                            continue;
                        }
                        total += 1;
                        let r = self.point_radius(si, i, bubble_max) * k;
                        canvas.fill_circle(xs.map(*x), ys.map(*y), r, color.with_alpha(alpha));
                    }
                }
                ChartKind::Pie | ChartKind::Donut => {}
            }
        }
        total
    }

    pub(super) fn draw_pie(
        &self,
        canvas: &mut Canvas2D,
        geo: &ChartGeometry,
        theme: &ThemeManager,
        progress: f32,
    ) -> usize {
        let (cx, cy, r, inner) = self.radial(geo.plot);
        if r <= 0.0 {
            return 0;
        }
        let n = self.rows();
        for i in 0..n {
            let Some((a0, a1)) = self.slice_angles(i, progress) else {
                continue;
            };
            if a1 - a0 <= 1e-4 {
                continue;
            }
            // 1 dp of separation between neighbouring slices.
            let gap = if n > 1 {
                (1.0 / r).min((a1 - a0) * 0.25)
            } else {
                0.0
            };
            let (a0, a1) = (a0 + gap, a1 - gap);
            let mut path = Path2D::new();
            if inner > 0.0 {
                path.move_to(cx + r * a0.cos(), cy + r * a0.sin());
                path.arc(cx, cy, r, a0, a1);
                path.arc(cx, cy, inner, a1, a0);
            } else {
                path.move_to(cx, cy);
                path.arc(cx, cy, r, a0, a1);
            }
            let color = CanvasColor::from_argb(series_color_in(theme, i).0);
            canvas.fill_path(&path, color);
        }
        n
    }
}

impl Md3Chart {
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
}

/// A scatter series with more visible points than its plot has
/// square dp is drawn by cell: the points of each 1 dp cell are one circle
/// at the cell's centre, whose opacity is that of as many circles drawn on
/// top of each other (`1 - (1 - alpha)^n`). Each point was a circle (1
/// million circles per raster); the cells move a point by at most half a
/// dp. `None` (draw each point) below that density. Returns the points
/// drawn.
pub(super) fn draw_density(
    canvas: &mut Canvas2D,
    points: &[(f64, f64)],
    geo: &ChartGeometry,
    (xs, ys): (&LinearScale, &LinearScale),
    k: f32,
    color: CanvasColor,
    alpha: f32,
) -> Option<usize> {
    use iron_engine_core::scene::vector::{PointInstance, PointShape};
    let p = geo.plot;
    let (w, h) = (
        p.width.ceil().max(1.0) as usize,
        p.height.ceil().max(1.0) as usize,
    );
    let cells = w.saturating_mul(h);
    if points.len() <= cells {
        return None;
    }
    let v = geo.view;
    let visible = |x: f64, y: f64| x >= v.x0 && x <= v.x1 && y >= v.y0 && y <= v.y1;
    let shown = points.iter().filter(|(x, y)| visible(*x, *y)).count();
    if shown <= cells {
        return None;
    }
    let mut counts = vec![0u32; cells];
    for (x, y) in points {
        if !visible(*x, *y) {
            continue;
        }
        let (cx, cy) = (xs.map(*x) - p.x, ys.map(*y) - p.y);
        if !(cx.is_finite() && cy.is_finite()) {
            continue;
        }
        let (cx, cy) = (cx.max(0.0) as usize, cy.max(0.0) as usize);
        if let Some(c) = counts.get_mut(cy.min(h - 1) * w + cx.min(w - 1)) {
            *c = c.saturating_add(1);
        }
    }
    let radius = 3.5 * k;
    let left = 1.0 - alpha;
    let instances: Vec<PointInstance> = counts
        .iter()
        .enumerate()
        .filter(|(_, n)| **n > 0)
        .map(|(cell, n)| {
            let (cx, cy) = ((cell % w) as f32 + 0.5, (cell / w) as f32 + 0.5);
            let a = 1.0 - left.powi(i32::try_from(*n).unwrap_or(i32::MAX));
            PointInstance {
                x: p.x + cx,
                y: p.y + cy,
                radius,
                color: color.with_alpha(a),
            }
        })
        .collect();
    canvas.fill_points(PointShape::Circle, &instances);
    Some(shown)
}
