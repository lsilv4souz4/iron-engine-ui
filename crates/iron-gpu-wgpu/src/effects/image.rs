//! GPU bitmaps (level atlas), image sampling and pattern sampling.
use super::*;

/// GPU bitmap: all levels in one atlas (level 0 on the left, the others
/// stacked on the right), because the CPU mipmaps round up.
#[derive(Debug)]
pub(super) struct GpuBitmap {
    pub(super) bitmap: Weak<Bitmap>,
    pub(super) view: wgpu::TextureView,
    pub(super) levels: Vec<[f32; 4]>,
    pub(super) _allocation: Allocation,
}

/// Atlas view and rectangles of each level.
pub(super) type BitmapView = (wgpu::TextureView, Vec<[f32; 4]>);

pub(super) fn premul_unit(c: iron_engine_core::scene::CanvasColor) -> [f32; 4] {
    let a = f32::from(c.a) / 255.0;
    // Premultiplied bytes rounded like the CPU `premul`.
    let p = |v: u8| ((f32::from(v) * a).round()) / 255.0;
    [p(c.r), p(c.g), p(c.b), a]
}

pub(super) fn wrap_code(w: Wrap) -> f32 {
    match w {
        Wrap::Clamp => 0.0,
        Wrap::Repeat => 1.0,
        Wrap::Mirror => 2.0,
        Wrap::Decal => 3.0,
    }
}

pub(super) fn filter_code(f: ImageFilter) -> f32 {
    match f {
        ImageFilter::Nearest => 0.0,
        ImageFilter::Bilinear => 1.0,
        ImageFilter::Bicubic => 2.0,
    }
}

pub(super) fn affine_rows(m: Affine2) -> [[f32; 4]; 2] {
    let [a, b, c, d, x, y] = m.0;
    [[a, c, x, 0.0], [b, d, y, 0.0]]
}

impl Effects {
    /// Texture (level atlas) of `bitmap`, uploaded once per `Arc`.
    pub(super) fn bitmap(&mut self, g: &Gfx<'_>, bitmap: &Arc<Bitmap>) -> Option<BitmapView> {
        let key = Arc::as_ptr(bitmap) as usize;
        if let Some(b) = self.bitmaps.get(&key) {
            if b.bitmap
                .upgrade()
                .is_some_and(|live| Arc::ptr_eq(&live, bitmap))
            {
                return Some((b.view.clone(), b.levels.clone()));
            }
        }
        let count = bitmap.level_count().min(16);
        let (w0, h0, _) = bitmap.level(0)?;
        let mut levels = vec![[0.0, 0.0, w0 as f32, h0 as f32]];
        let (mut y, mut w1) = (0u32, 0u32);
        for i in 1..count {
            let (w, h, _) = bitmap.level(i)?;
            levels.push([w0 as f32, y as f32, w as f32, h as f32]);
            y += h;
            w1 = w1.max(w);
        }
        let (aw, ah) = (w0 + w1, h0.max(y));
        let max = g.device.limits().max_texture_dimension_2d;
        if aw == 0 || ah == 0 || aw > max || ah > max {
            return None;
        }
        let texture = g.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Canvas bitmap"),
            size: wgpu::Extent3d {
                width: aw,
                height: ah,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LAYER,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (i, lv) in levels.iter().enumerate() {
            let (w, h, px) = bitmap.level(i)?;
            g.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: lv[0] as u32,
                        y: lv[1] as u32,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                px,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.stats.bitmap_uploads += 1;
        let view = texture.create_view(&Default::default());
        self.bitmaps.insert(
            key,
            GpuBitmap {
                bitmap: Arc::downgrade(bitmap),
                view: view.clone(),
                levels: levels.clone(),
                _allocation: self.memory.allocate(
                    u64::from(aw) * u64::from(ah) * 4,
                    GpuMemoryKind::ImageTexture,
                ),
            },
        );
        Some((view, levels))
    }
}

pub(super) fn draw_image(
    fx: &mut Effects,
    g: &mut Gfx<'_>,
    target: &PoolTex,
    img: &ImageDraw,
    space: Space,
    clip_px: [f32; 4],
) {
    let (src, dest) = (img.src, img.dest);
    if !(src.width > 0.0 && src.height > 0.0 && dest.width > 0.0 && dest.height > 0.0) {
        return;
    }
    let dev = img.transform.then(Affine2::scale(space.sx, space.sy));
    let Some(inv) = dev.inverse() else {
        return;
    };
    let corners = [
        dev.point(dest.x, dest.y),
        dev.point(dest.x + dest.width, dest.y),
        dev.point(dest.x + dest.width, dest.y + dest.height),
        dev.point(dest.x, dest.y + dest.height),
    ];
    let mut bb = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in &corners {
        bb = [
            bb[0].min(p[0]),
            bb[1].min(p[1]),
            bb[2].max(p[0]),
            bb[3].max(p[1]),
        ];
    }
    let grown = [bb[0] - 1.0, bb[1] - 1.0, bb[2] + 1.0, bb[3] + 1.0];
    let Some(rect) = quad(intersect(grown, clip_px), space.size) else {
        return;
    };
    let Some((view, levels)) = fx.bitmap(g, &img.bitmap) else {
        return;
    };
    let footprint = (src.width / dest.width).max(src.height / dest.height) / dev.max_scale();
    let axis = img.transform.0[1] == 0.0 && img.transform.0[2] == 0.0;
    let mut u = FxUniforms::new(space.size);
    u.rect = rect;
    let rows = affine_rows(inv);
    u.m[0] = rows[0];
    u.m[1] = rows[1];
    u.m[2] = [corners[0][0], corners[0][1], corners[1][0], corners[1][1]];
    u.m[3] = [corners[2][0], corners[2][1], corners[3][0], corners[3][1]];
    u.m[4] = bb;
    u.p[0] = src.to_array();
    u.p[1] = dest.to_array();
    u.p[2] = [
        filter_code(img.filter),
        footprint,
        if img.snap { 1.0 } else { 0.0 },
        if axis { 1.0 } else { 0.0 },
    ];
    u.p[3] = [levels.len() as f32, 0.0, 0.0, 0.0];
    for (i, lv) in levels.iter().take(16).enumerate() {
        if let Some(w) = u.w.get_mut(i) {
            *w = *lv;
        }
    }
    fx.run(
        g,
        Pass::Image,
        &target.view,
        false,
        &u,
        [Some(&view), None, None],
        None,
    );
}

pub(super) fn draw_pattern(
    fx: &mut Effects,
    g: &mut Gfx<'_>,
    target: &PoolTex,
    cov: &PoolTex,
    pattern: &Pattern,
    space: Space,
    clip_px: [f32; 4],
) {
    let Some(to_texel) = pattern.transform.inverse() else {
        return;
    };
    let Some(rect) = quad(clip_px, space.size) else {
        return;
    };
    let Some((view, levels)) = fx.bitmap(g, &pattern.bitmap) else {
        return;
    };
    let mut u = FxUniforms::new(space.size);
    u.rect = rect;
    let rows = affine_rows(space.to_dp().then(to_texel));
    u.m[0] = rows[0];
    u.m[1] = rows[1];
    u.p[0] = [
        wrap_code(pattern.wrap_x),
        wrap_code(pattern.wrap_y),
        filter_code(pattern.filter),
        0.0,
    ];
    if let Some(l0) = levels.first() {
        u.w[0] = *l0;
    }
    fx.run(
        g,
        Pass::Pattern,
        &target.view,
        false,
        &u,
        [Some(&view), Some(&cov.view), None],
        None,
    );
}
