//! The contract every graphics backend keeps: what it must draw, what it may
//! refuse, and how it says what it offers.
//!
//! A backend turns the [`PaintCommand`]s of a frame into pixels. It must:
//!
//! 1. draw every kind of command ([`PaintKind::ALL`]) as the reference
//!    backend (wgpu) does, within the tolerance of the conformance battery;
//! 2. refuse nothing but what its [`BackendCapabilities`] declares
//!    ([`Refusal`]). A refused command draws nothing in its place, the rest
//!    of the frame is drawn as if it were absent, the refusal is counted and
//!    reported once, and it is never an error;
//! 3. draw a frame into a texture that is never presented, of any size the
//!    window may have (captures, windowless mode), and read its pixels back.
//!
//! Each backend crate declares its capabilities in a constant
//! (`iron_gpu_wgpu::CAPABILITIES`, `iron_gpu_d3d11::CAPABILITIES`), and its
//! conformance battery checks the declaration against what it draws. The
//! host reads the declaration of the API in use
//! (`WinitApp::graphics_capabilities`). A new backend writes its constant
//! and passes the battery before the host may open it.
//!
//! The capabilities beyond drawing say what the backend can do on a device
//! that has what it needs: a device without timestamp queries still measures
//! no GPU time, and the telemetry says so.

use super::paint::PaintCommand;

/// The kind of a [`PaintCommand`], one per variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaintKind {
    /// [`PaintCommand::Paint`]: shapes and text.
    Paint,
    /// [`PaintCommand::ScopedPaint`]: shapes and text under a matrix and clips.
    ScopedPaint,
    /// [`PaintCommand::Transform`]: commands under a matrix and an opacity.
    Transform,
    /// [`PaintCommand::Effects`]: commands drawn in a layer with filters,
    /// a mask or a blend.
    Effects,
    /// [`PaintCommand::Material`]: a surface that samples what is behind it.
    Material,
    /// [`PaintCommand::ExternalTexture`]: an image of the app.
    ExternalTexture,
    /// [`PaintCommand::Vector`]: a vector scene.
    Vector,
}

impl PaintKind {
    /// Every kind, in the order of the variants above.
    pub const ALL: [Self; 7] = [
        Self::Paint,
        Self::ScopedPaint,
        Self::Transform,
        Self::Effects,
        Self::Material,
        Self::ExternalTexture,
        Self::Vector,
    ];

    /// The kind of `command`. A new variant of [`PaintCommand`] does not
    /// build until it has a kind, and so a case in every battery.
    pub fn of(command: &PaintCommand) -> Self {
        match command {
            PaintCommand::Paint { .. } => Self::Paint,
            PaintCommand::ScopedPaint { .. } => Self::ScopedPaint,
            PaintCommand::Transform { .. } => Self::Transform,
            PaintCommand::Effects { .. } => Self::Effects,
            PaintCommand::Material { .. } => Self::Material,
            PaintCommand::ExternalTexture { .. } => Self::ExternalTexture,
            PaintCommand::Vector { .. } => Self::Vector,
        }
    }

    /// A stable name, for reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Paint => "paint",
            Self::ScopedPaint => "scoped_paint",
            Self::Transform => "transform",
            Self::Effects => "effects",
            Self::Material => "material",
            Self::ExternalTexture => "external_texture",
            Self::Vector => "vector",
        }
    }
}

/// What a backend may decline to draw, when its capabilities say so. A
/// command that is none of these must be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// A vector scene with an item that needs a layer of its own: a layer,
    /// an antialiased clip, an image or a pattern
    /// ([`VectorScene::has_effects`](super::vector::VectorScene::has_effects)).
    VectorLayers,
    /// An app texture that lives on the GPU, made by
    /// [`TextureHandle::create_gpu_backed`](super::texture::TextureHandle::create_gpu_backed):
    /// it has no pixels in memory to upload.
    GpuTexture,
}

impl Refusal {
    /// Every refusal the contract allows.
    pub const ALL: [Self; 2] = [Self::VectorLayers, Self::GpuTexture];

    /// The refusal `command` may meet, if any. Commands inside a transform
    /// or an effect group are looked at one by one, as the backend draws
    /// them.
    pub fn of(command: &PaintCommand) -> Option<Self> {
        match command {
            PaintCommand::Vector { scene, .. } if scene.scene().has_effects() => {
                Some(Self::VectorLayers)
            }
            PaintCommand::ExternalTexture { texture, .. } if texture.is_gpu_backed() => {
                Some(Self::GpuTexture)
            }
            _ => None,
        }
    }

    /// A stable name, for reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VectorLayers => "vector_layers",
            Self::GpuTexture => "gpu_texture",
        }
    }
}

/// What a backend declares about itself (see the module).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendCapabilities {
    /// A stable name: `wgpu`, `direct3d11`.
    pub name: &'static str,
    /// Draws vector scenes with layers ([`Refusal::VectorLayers`]).
    pub vector_layers: bool,
    /// Draws app textures that live on the GPU ([`Refusal::GpuTexture`]).
    pub gpu_textures: bool,
    /// Lends its device to the app, which draws on it (3D, its own passes).
    pub device_access: bool,
    /// Shows video decoder frames without copying them.
    pub zero_copy_video: bool,
    /// Repaints only what changed in a frame of shapes and text.
    pub partial_repaint: bool,
    /// Draws past the white of the display where it shows more.
    pub extended_range: bool,
    /// Measures the GPU time of its passes.
    pub gpu_timing: bool,
}

impl BackendCapabilities {
    /// Whether the backend may refuse what `refusal` names.
    pub fn may_refuse(&self, refusal: Refusal) -> bool {
        match refusal {
            Refusal::VectorLayers => !self.vector_layers,
            Refusal::GpuTexture => !self.gpu_textures,
        }
    }

    /// The refusals the backend declares.
    pub fn refusals(&self) -> impl Iterator<Item = Refusal> + '_ {
        Refusal::ALL.into_iter().filter(|r| self.may_refuse(*r))
    }

    /// Whether the backend must draw `command` itself (not what it holds,
    /// for a transform or a group).
    pub fn must_draw(&self, command: &PaintCommand) -> bool {
        Refusal::of(command).is_none_or(|refusal| !self.may_refuse(refusal))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::layout::LayoutRect;
    use crate::scene::paint::TextureFilter;
    use crate::scene::texture::TextureHandle;
    use crate::scene::transform::Affine2;
    use crate::scene::vector::{LayerEffects, VectorDraw, VectorItem, VectorScene};
    use crate::scene::BlendMode;

    const NOTHING: BackendCapabilities = BackendCapabilities {
        name: "test",
        vector_layers: false,
        gpu_textures: false,
        device_access: false,
        zero_copy_video: false,
        partial_repaint: false,
        extended_range: false,
        gpu_timing: false,
    };

    fn vector(layered: bool) -> PaintCommand {
        let mut scene = VectorScene::new(10.0, 10.0);
        if layered {
            scene.push(VectorDraw::new(VectorItem::PushLayer(Box::new(
                LayerEffects::group(0.5, BlendMode::default(), Vec::new()),
            ))));
            scene.push(VectorDraw::new(VectorItem::PopLayer));
        }
        PaintCommand::Vector {
            scene: scene.into_handle(),
            transform: Affine2::IDENTITY,
            clip: LayoutRect::new(0.0, 0.0, 10.0, 10.0),
            opacity: 1.0,
        }
    }

    fn texture(texture: TextureHandle) -> PaintCommand {
        let rect = LayoutRect::new(0.0, 0.0, 4.0, 4.0);
        PaintCommand::ExternalTexture {
            texture,
            generation: 1,
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            shape: rect,
            radii: [0.0; 4],
            clip: rect,
            opacity: 1.0,
            filter: TextureFilter::Linear,
        }
    }

    #[test]
    fn every_kind_has_one_name() {
        let names: std::collections::HashSet<_> =
            PaintKind::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(names.len(), PaintKind::ALL.len());
        assert_eq!(PaintKind::of(&vector(false)), PaintKind::Vector);
    }

    #[test]
    fn only_the_declared_refusals_may_be_refused() {
        let layered = vector(true);
        assert_eq!(Refusal::of(&layered), Some(Refusal::VectorLayers));
        assert_eq!(Refusal::of(&vector(false)), None);
        assert!(!NOTHING.must_draw(&layered));
        assert!(NOTHING.must_draw(&vector(false)));
        let full = BackendCapabilities {
            vector_layers: true,
            gpu_textures: true,
            ..NOTHING
        };
        assert!(full.must_draw(&layered));
        assert_eq!(full.refusals().count(), 0);
        assert_eq!(
            NOTHING.refusals().collect::<Vec<_>>(),
            Refusal::ALL.to_vec()
        );
    }

    #[test]
    fn a_texture_on_the_gpu_may_be_refused_and_one_in_memory_may_not() {
        let on_gpu = TextureHandle::create_gpu_backed(4, 4).unwrap();
        let in_memory = TextureHandle::create(4, 4, vec![255; 64]).unwrap();
        assert_eq!(Refusal::of(&texture(on_gpu)), Some(Refusal::GpuTexture));
        assert_eq!(Refusal::of(&texture(in_memory)), None);
        assert!(NOTHING.must_draw(&texture(in_memory)));
        on_gpu.release();
        in_memory.release();
    }
}
