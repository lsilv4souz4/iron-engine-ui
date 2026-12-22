//! Draws a whole paint list in painter order: shapes and text, vector
//! scenes, app textures, materials and effect groups.
//!
//! A scene with no material and no group goes straight to the window. The
//! others are composed in a half-float scene texture, as the wgpu ordered
//! renderer does, and the textures they need exist only while they are used.

use std::collections::HashMap;
use std::sync::Weak;

use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::blend;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::paint::{PaintCommand, TextureFilter};
use iron_engine_core::scene::texture::TextureHandle;
use iron_engine_core::scene::transform::{Affine2, TransformClip};
use iron_engine_core::scene::vector::{VectorHandle, VectorScene};
use iron_engine_core::text::atlas::GlyphAtlas;
use iron_engine_core::text::quads::{GlyphRuns, GpuGlyphInstance};
use windows::Win32::Graphics::Direct3D11::ID3D11Buffer;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
};

use crate::device::{Gpu, Output, Page, Rare, Surface, Target};
use crate::plan::{self, Group, MaterialParams, MaterialPlan, Op, VectorDraw};
use crate::{Content, Error, Frame, Stats};

/// What every window shares between frames.
#[derive(Default)]
pub(crate) struct Kept {
    vectors: HashMap<u64, VectorBuffer>,
    textures: HashMap<TextureHandle, (u64, Page)>,
}

/// The textures one window is composed in.
#[derive(Default)]
pub(crate) struct Surfaces {
    frame: u64,
    scene: Option<Surface>,
    layers: Vec<Layer>,
    blurs: Vec<Blur>,
}

/// The backdrop and the contents of one open group.
struct Layer {
    before: Surface,
    after: Surface,
    region: [u32; 4],
    used: u64,
}

/// A material's backdrop, sharp, and its halved copies (`levels[0]` is full
/// size; empty when nothing is blurred).
struct Blur {
    snapshot: Surface,
    levels: Vec<Surface>,
    used: u64,
}

struct VectorBuffer {
    generation: u64,
    scene: Weak<VectorScene>,
    buffer: Option<ID3D11Buffer>,
    draws: Vec<VectorDraw>,
}

enum Open<'a> {
    Opacity(f32),
    Effects(Group<'a>),
}

impl Kept {
    /// Drops what its owner let go of.
    fn trim(&mut self) {
        self.vectors.retain(|_, v| v.scene.strong_count() > 0);
        self.textures.retain(|handle, _| handle.is_live());
    }
}

impl Surfaces {
    /// Drops what the last frame did not use.
    pub(crate) fn trim(&mut self) {
        let frame = self.frame;
        self.layers.retain(|l| l.used == frame);
        self.blurs.retain(|b| b.used == frame);
    }

    /// Every texture is in half float: eight bytes a pixel.
    pub(crate) fn bytes(&self) -> u64 {
        let layers = self.layers.iter().flat_map(|l| [&l.before, &l.after]);
        let blurs = self
            .blurs
            .iter()
            .flat_map(|b| std::iter::once(&b.snapshot).chain(&b.levels));
        let all = self.scene.iter().chain(layers).chain(blurs);
        all.map(|s| s.size().map(u64::from).iter().product::<u64>() * 8)
            .sum()
    }
}

/// Primitives and glyphs of the frame, with the range of each step.
#[derive(Default)]
pub(crate) struct Batches {
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub glyphs: Vec<GpuGlyphInstance>,
    /// `[first primitive, primitives, first glyph, glyphs]`.
    ranges: Vec<[u32; 4]>,
}

impl Batches {
    fn fill(&mut self, ops: &[Op<'_>], scale: f32, atlas: &mut GlyphAtlas, runs: &mut GlyphRuns) {
        // The list is queued again when the atlas moves what it holds, so
        // every quad of the frame uses the final positions.
        for _ in 0..3 {
            self.primitives.clear();
            self.glyphs.clear();
            self.ranges.clear();
            runs.begin_scene(atlas, scale);
            let before = (atlas.stats().overflow_events, atlas.cache_epoch());
            for op in ops {
                self.push(op, scale, atlas, runs);
            }
            if before == (atlas.stats().overflow_events, atlas.cache_epoch()) {
                break;
            }
        }
    }

    fn push(&mut self, op: &Op<'_>, scale: f32, atlas: &mut GlyphAtlas, runs: &mut GlyphRuns) {
        let first = self.primitives.len() as u32;
        let first_glyph = self.glyphs.len() as u32;
        match op {
            Op::Layer(layer) => {
                self.primitives.extend_from_slice(layer.primitives);
                runs.set_transform_raster_scale(scale);
                runs.queue_commands_once(atlas, &mut self.glyphs, layer.text);
            }
            Op::Draw(
                PaintCommand::Paint { primitives, text }
                | PaintCommand::ScopedPaint {
                    primitives, text, ..
                },
                matrix,
                _,
            ) => {
                self.primitives.extend_from_slice(primitives);
                runs.set_transform_raster_scale(scale * matrix.max_scale());
                runs.queue_commands_once(atlas, &mut self.glyphs, text);
            }
            // An unusable material is drawn as its opaque surface.
            Op::Draw(
                PaintCommand::Material {
                    rect, clip, style, ..
                },
                ..,
            ) if !style.valid() => {
                self.primitives.push(style.fallback_instance(*rect, *clip));
            }
            _ => {}
        }
        self.ranges.push([
            first,
            self.primitives.len() as u32 - first,
            first_glyph,
            self.glyphs.len() as u32 - first_glyph,
        ]);
    }
}

fn needs_composition(op: &Op<'_>) -> bool {
    match op {
        Op::Layer(_) => false,
        Op::Draw(command, ..) => matches!(command, PaintCommand::Material { .. }),
        _ => true,
    }
}

impl Gpu {
    /// Draws `frame` on `target`; the caller presents it.
    pub fn draw(&mut self, target: &mut Target, frame: &Frame<'_>) -> Result<Stats, Error> {
        let mut ops = Vec::new();
        match frame.content {
            Content::Commands(commands) => {
                plan::flatten(commands, Affine2::IDENTITY, &[], &mut ops);
            }
            Content::Layers(layers) => ops.extend(layers.map(Op::Layer)),
        }
        let size = target.size();
        let viewport = LayoutRect::new(0.0, 0.0, size[0] as f32, size[1] as f32);
        let bounds = plan::bounds(&ops, viewport, frame.scale);
        self.batches
            .fill(&ops, frame.scale, &mut self.atlas, &mut self.runs);
        let mut stats = Stats {
            primitives: self.batches.primitives.len(),
            glyphs: self.batches.glyphs.len(),
            ..Stats::default()
        };
        self.upload_atlas()?;
        let glyphs_at = std::mem::size_of_val(self.batches.primitives.as_slice()) as u32;
        self.upload_instances()?;

        self.begin();
        // Taken out while the passes borrow the device; an error drops them.
        let mut scratch = std::mem::take(&mut target.surfaces);
        let mut kept = std::mem::take(&mut self.kept);
        let ranges = std::mem::take(&mut self.batches.ranges);
        scratch.frame += 1;
        // The level of white is set by the last pass.
        let composed =
            frame.composed || target.white().is_some() || ops.iter().any(needs_composition);
        let held = scratch.scene.take().filter(|s| s.size() == size);
        let scene = match held {
            _ if !composed => None,
            Some(scene) => Some(scene),
            None => Some(self.surface(size)?),
        };
        let window = Output {
            view: target.view.as_ref().ok_or("the target has no view")?,
            size,
            scissor: [0, 0, size[0], size[1]],
        };
        let output = scene.as_ref().map_or(window, Surface::output);
        let clear = if scene.is_some() {
            blend::scene_clear(frame.clear)
        } else {
            blend::window_clear(frame.clear)
        };
        self.clear(output, clear);
        self.bind(output, true);

        let mut open: Vec<Open<'_>> = Vec::new();
        // Groups with nothing on the screen are skipped with their contents.
        let mut hidden = 0usize;
        for ((op, bounds), range) in ops.into_iter().zip(bounds).zip(&ranges) {
            if hidden > 0 || bounds.is_empty() {
                match op {
                    Op::BeginOpacity(_) | Op::BeginEffects(_) => hidden += 1,
                    Op::EndOpacity | Op::EndEffects => hidden = hidden.saturating_sub(1),
                    Op::Draw(..) | Op::Layer(_) => {}
                }
                continue;
            }
            match op {
                Op::Layer(_) => {
                    let state = State {
                        output,
                        scale: frame.scale,
                        matrix: Affine2::IDENTITY,
                        clips: &[],
                    };
                    self.draw_batch(&state, *range, glyphs_at)?;
                }
                Op::Draw(command, matrix, clips) => {
                    let state = State {
                        output,
                        scale: frame.scale,
                        matrix,
                        clips: &clips,
                    };
                    match command {
                        PaintCommand::Material {
                            rect,
                            clip,
                            style,
                            union,
                        } if style.valid() => {
                            let area = (*rect, *clip, *style, union.as_deref());
                            let plan = plan::material(size, frame.scale, area, matrix, &clips);
                            if let (Some(plan), Some(scene)) = (plan, &scene) {
                                self.draw_material(&mut scratch, scene, plan)?;
                                stats.materials += 1;
                            }
                        }
                        PaintCommand::Vector { .. } => {
                            let drawn = self.draw_scene(&mut kept, command, &state)?;
                            stats.vectors += usize::from(drawn);
                            stats.skipped += usize::from(!drawn);
                        }
                        PaintCommand::ExternalTexture { .. } => {
                            let drawn = self.draw_texture(&mut kept, command, &state)?;
                            stats.textures += usize::from(drawn);
                            stats.skipped += usize::from(!drawn);
                        }
                        _ => self.draw_batch(&state, *range, glyphs_at)?,
                    }
                }
                Op::BeginOpacity(opacity) => {
                    self.open_layer(&mut scratch, &scene, open.len(), bounds)?;
                    open.push(Open::Opacity(opacity));
                }
                Op::BeginEffects(group) => {
                    let region = self.open_layer(&mut scratch, &scene, open.len(), bounds)?;
                    let layer = Output {
                        scissor: region,
                        ..output
                    };
                    self.clear(layer, [0.0; 4]);
                    open.push(Open::Effects(group));
                }
                Op::EndOpacity | Op::EndEffects => {
                    let group = open.pop();
                    let layer = scratch.layers.get(open.len());
                    if let (Some(group), Some(scene), Some(layer)) = (group, &scene, layer) {
                        self.close_layer(layer, scene, &group, frame.scale)?;
                        stats.groups += 1;
                    }
                }
            }
        }
        if let Some(scene) = &scene {
            match target.white() {
                Some(white) => self.bind_scaled(window, white),
                None => self.bind(window, false),
            }
            self.set_textures(0, &[Some(scene.page.view.clone())], false);
            self.draw_generated(Rare::Present, 3)?;
        }
        scratch.scene = scene;
        scratch.trim();
        kept.trim();
        target.surfaces = scratch;
        self.kept = kept;
        self.batches.ranges = ranges;
        Ok(stats)
    }

    /// A texture of the composition, in half float.
    fn surface(&self, size: [u32; 2]) -> Result<Surface, Error> {
        Surface::new(&self.device, size, DXGI_FORMAT_R16G16B16A16_FLOAT)
    }

    fn draw_batch(
        &mut self,
        state: &State<'_>,
        [first, primitives, first_glyph, glyphs]: [u32; 4],
        glyphs_at: u32,
    ) -> Result<(), Error> {
        const PRIMITIVE: u32 = std::mem::size_of::<GpuPrimitiveInstance>() as u32;
        const GLYPH: u32 = std::mem::size_of::<GpuGlyphInstance>() as u32;
        if primitives + glyphs == 0 {
            return Ok(());
        }
        self.set_uniforms(state.uniforms())?;
        let offset = first * PRIMITIVE;
        self.draw_instances(&self.pipelines.primitive, PRIMITIVE, offset, primitives);
        if glyphs > 0 {
            let view = |page: &Option<Page>| page.as_ref().map(|p| p.view.clone());
            // t1 is the mask atlas, t3 the color page (the WGSL bindings).
            self.set_textures(1, &[view(&self.mask), None, view(&self.color)], false);
            let offset = glyphs_at + first_glyph * GLYPH;
            self.draw_instances(&self.pipelines.text, GLYPH, offset, glyphs);
        }
        Ok(())
    }

    /// `false` for a scene with canvas layers, which is not covered.
    fn draw_scene(
        &mut self,
        kept: &mut Kept,
        command: &PaintCommand,
        state: &State<'_>,
    ) -> Result<bool, Error> {
        let PaintCommand::Vector {
            scene,
            transform,
            clip,
            opacity,
        } = command
        else {
            return Ok(false);
        };
        if scene.scene().has_effects() {
            return Ok(false);
        }
        let local = transform.then(state.matrix);
        if !opacity.is_finite() || *opacity <= 0.0 || local.inverse().is_none() {
            return Ok(true);
        }
        let entry = self.vector_buffer(kept, scene)?;
        let Some(buffer) = &entry.buffer else {
            return Ok(true);
        };
        let mut clips = state.clips.to_vec();
        clips.push(TransformClip {
            rect: *clip,
            transform: state.matrix,
        });
        clips.push(TransformClip {
            rect: scene.scene().bounds(),
            transform: local,
        });
        for draw in &entry.draws {
            let size = state.output.size;
            let uniforms = plan::vector_uniforms(draw, size, state.scale, local, &clips, *opacity);
            let Some(uniforms) = uniforms else {
                continue;
            };
            self.set_uniforms(uniforms)?;
            for range in &draw.ranges {
                self.draw_vector(draw.kind, buffer, *range)?;
            }
        }
        Ok(true)
    }

    /// The geometry of `handle`, sent again only when its generation changes.
    fn vector_buffer<'a>(
        &self,
        kept: &'a mut Kept,
        handle: &VectorHandle,
    ) -> Result<&'a VectorBuffer, Error> {
        let held = kept.vectors.get(&handle.id());
        if held.is_none_or(|v| v.generation != handle.generation()) {
            let (data, draws) = plan::vector_scene(handle.scene());
            let buffer = match data.is_empty() {
                true => None,
                false => Some(self.geometry(&data)?),
            };
            let entry = VectorBuffer {
                generation: handle.generation(),
                scene: handle.downgrade(),
                buffer,
                draws,
            };
            kept.vectors.insert(handle.id(), entry);
        }
        let entry = kept.vectors.get_mut(&handle.id());
        let entry = entry.ok_or("the vector scene was not stored")?;
        entry.scene = handle.downgrade();
        Ok(entry)
    }

    /// `false` for a texture with no pixels on the CPU side.
    fn draw_texture(
        &mut self,
        kept: &mut Kept,
        command: &PaintCommand,
        state: &State<'_>,
    ) -> Result<bool, Error> {
        let PaintCommand::ExternalTexture {
            texture, filter, ..
        } = command
        else {
            return Ok(false);
        };
        let Some(own) = plan::texture_uniforms(command) else {
            return Ok(true);
        };
        let Some(pixels) = texture.frame().filter(|_| !texture.is_gpu_backed()) else {
            return Ok(false);
        };
        let size = (pixels.width, pixels.height);
        let held = kept.textures.remove(texture);
        let held = held.filter(|(_, page)| (page.width, page.height) == size);
        let page = match held {
            Some((generation, page)) if generation == pixels.generation => page,
            held => {
                let page = match held {
                    Some((_, page)) => page,
                    None => Page::new(
                        &self.device,
                        size.0,
                        size.1,
                        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
                    )?,
                };
                self.write_page(&page, &pixels.pixels);
                page
            }
        };
        let mut uniforms = state.uniforms();
        uniforms.extend(own);
        self.set_uniforms(uniforms)?;
        let nearest = *filter == TextureFilter::Nearest;
        // Group 1, binding 0: register t4.
        self.set_textures(4, &[Some(page.view.clone())], nearest);
        self.draw_generated(Rare::Texture, 6)?;
        let entry = (pixels.generation, page);
        kept.textures.insert(*texture, entry);
        Ok(true)
    }

    /// One pass that reads `sources` (t0, t1) and replaces pixels.
    fn pass(
        &mut self,
        shader: Shader,
        sources: [&Surface; 2],
        output: Output<'_>,
        uniforms: Vec<f32>,
    ) -> Result<(), Error> {
        self.set_uniforms(uniforms)?;
        // The output first: a texture still bound as output reads as nothing.
        self.bind(output, false);
        self.set_textures(0, &sources.map(|s| Some(s.page.view.clone())), false);
        let pipeline = match shader {
            Shader::Material => Rare::Material,
            Shader::Blur => Rare::MaterialBlur,
            Shader::Group => Rare::Group,
        };
        self.draw_generated(pipeline, 3)
    }

    /// Blurs the scene under the material and draws it back inside its shape.
    fn draw_material(
        &mut self,
        scratch: &mut Surfaces,
        scene: &Surface,
        plan: MaterialPlan,
    ) -> Result<(), Error> {
        let MaterialPlan {
            write,
            read,
            levels,
            mut params,
            fallback,
        } = plan;
        let size = [read[2], read[3]];
        // The full size level exists only to be blurred into.
        let count = if levels == 0 { 0 } else { levels + 1 };
        let held = scratch.blurs.iter();
        let mut held = held.map(|b| b.snapshot.size() == size && b.levels.len() == count);
        let index = held.position(|same| same).unwrap_or(scratch.blurs.len());
        if index == scratch.blurs.len() {
            let mut level = size;
            let mut chain = Vec::with_capacity(count);
            for _ in 0..count {
                chain.push(self.surface(level)?);
                level = level.map(|v| v.div_ceil(2));
            }
            scratch.blurs.push(Blur {
                snapshot: self.surface(size)?,
                levels: chain,
                used: 0,
            });
        }
        let frame = scratch.frame;
        let blur = scratch.blurs.get_mut(index).ok_or("no blur textures")?;
        blur.used = frame;
        let snapshot = &blur.snapshot;
        self.copy(scene, read, snapshot);
        // Down: each level from the one above it, the first from the snapshot.
        let above = std::iter::once(snapshot).chain(blur.levels.iter().skip(1));
        for (source, level) in above.zip(blur.levels.iter().skip(1)) {
            let sources = [source, snapshot];
            self.pass(Shader::Blur, sources, level.output(), params.floats())?;
        }
        // And back up.
        params.settings[0] = 1.0;
        for pair in blur.levels.windows(2).rev() {
            if let [level, smaller] = pair {
                let sources = [smaller, snapshot];
                self.pass(Shader::Blur, sources, level.output(), params.floats())?;
            }
        }
        params.settings[0] = 2.0;
        if let Some([r, g, b]) = fallback {
            params.tint = [r, g, b, 1.0];
            params.extra[0] = 0.0;
            params.glass[0] = [0.0; 4];
            params.glass[1] = [0.0; 4];
        }
        let sources = [blur.levels.first().unwrap_or(snapshot), snapshot];
        let output = Output {
            scissor: write,
            ..scene.output()
        };
        self.pass(Shader::Material, sources, output, params.floats())?;
        self.bind(scene.output(), true);
        Ok(())
    }

    /// Keeps the scene under `bounds` aside for the group opened at `depth`.
    fn open_layer(
        &self,
        scratch: &mut Surfaces,
        scene: &Option<Surface>,
        depth: usize,
        bounds: LayoutRect,
    ) -> Result<[u32; 4], Error> {
        let scene = scene.as_ref().ok_or("a group needs the scene texture")?;
        let region = bounds.to_array().map(|v| v as u32);
        let [_, _, width, height] = region;
        let held = scratch.layers.get(depth).map(|l| l.before.size());
        if held.is_none_or(|h| h[0] < width || h[1] < height) {
            let held = held.unwrap_or_default();
            let size = [width.max(held[0]), height.max(held[1])];
            let layer = Layer {
                before: self.surface(size)?,
                after: self.surface(size)?,
                region,
                used: 0,
            };
            match scratch.layers.get_mut(depth) {
                Some(slot) => *slot = layer,
                None => scratch.layers.push(layer),
            }
        }
        let frame = scratch.frame;
        let layer = scratch.layers.get_mut(depth).ok_or("no group layer")?;
        layer.region = region;
        layer.used = frame;
        self.copy(scene, region, &layer.before);
        Ok(region)
    }

    /// Filters the group's pixels and puts them on what was under it.
    fn close_layer(
        &mut self,
        layer: &Layer,
        scene: &Surface,
        group: &Open<'_>,
        scale: f32,
    ) -> Result<(), Error> {
        let (shader, passes) = match group {
            Open::Opacity(opacity) => {
                let params = MaterialParams::opacity(layer.region, *opacity);
                (Shader::Material, vec![params.floats()])
            }
            Open::Effects(group) => {
                if let Some(effect) = &group.effects.shader {
                    effect.shader.refuse(
                        "Direct3D 11 runs no WGSL of the app; \
                         .with_graphics_api(GraphicsApi::Wgpu) on the WinitApp does",
                    );
                }
                let passes = plan::group_passes(group, layer.region, scale);
                (Shader::Group, passes)
            }
        };
        for uniforms in passes {
            let output = Output {
                scissor: layer.region,
                ..scene.output()
            };
            // Each pass reads what the last one left in the scene.
            self.copy(scene, layer.region, &layer.after);
            self.pass(shader, [&layer.after, &layer.before], output, uniforms)?;
        }
        self.bind(scene.output(), true);
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Shader {
    Material,
    Blur,
    Group,
}

/// Where and how one command is drawn.
struct State<'a> {
    output: Output<'a>,
    scale: f32,
    matrix: Affine2,
    clips: &'a [TransformClip],
}

impl State<'_> {
    fn uniforms(&self) -> Vec<f32> {
        plan::scene_uniforms(self.output.size, self.scale, self.matrix, self.clips)
    }
}
