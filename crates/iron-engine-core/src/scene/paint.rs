//! Ordered paint commands shared by native roots and embedded viewports.
use super::{
    instance::GpuPrimitiveInstance,
    material::{MaterialStyle, MaterialUnion},
    texture::TextureHandle,
    transform::{Affine2, TransformClip},
};
use crate::{core::theme::ThemeManager, core::widget::TextDrawCommand, layout::LayoutRect};

#[derive(Debug, Clone, PartialEq)]
/// One command in an ordered paint list.
pub enum PaintCommand {
    /// Explicit paint state, also used for focus rings clipped to visible polygons.
    ScopedPaint {
        /// Affine transform applied to the commands.
        matrix: Affine2,
        /// Transform clips active for the commands.
        clips: Vec<TransformClip>,
        /// Primitive instances to draw.
        primitives: Vec<GpuPrimitiveInstance>,
        /// Text draw commands to draw.
        text: Vec<TextDrawCommand>,
    },
    /// Subtree drawn with its own transform, clip and opacity.
    Transform {
        /// Affine transform applied to the subtree.
        matrix: Affine2,
        /// Clip rectangle in the coordinate space before the transform.
        clip: LayoutRect,
        /// Opacity applied to the subtree, from 0.0 to 1.0.
        opacity: f32,
        /// Commands drawn inside the transform.
        commands: Vec<PaintCommand>,
    },
    /// Subtree composited as one isolated group with
    /// [`GroupEffects`](super::box_style::GroupEffects) (filters, blend
    /// mode, mask, opacity). `rect` is the box the mask is relative to, in
    /// the commands' coordinate space. The ordered executor draws the
    /// commands into a transparent layer and composites it; the direct
    /// fallback draws them plainly.
    Effects {
        /// Box of the widget that owns the effects (mask reference).
        rect: LayoutRect,
        /// The effects.
        effects: std::sync::Arc<super::box_style::GroupEffects>,
        /// Commands drawn inside the group.
        commands: Vec<PaintCommand>,
    },
    /// Primitives and text drawn in the current state.
    Paint {
        /// Primitive instances to draw.
        primitives: Vec<GpuPrimitiveInstance>,
        /// Text draw commands to draw.
        text: Vec<TextDrawCommand>,
    },
    /// Samples only commands preceding this command, never its foreground.
    Material {
        /// Rectangle covered by the material.
        rect: LayoutRect,
        /// Clip rectangle for the material.
        clip: LayoutRect,
        /// Material settings used to draw the backdrop.
        style: MaterialStyle,
        /// Shapes drawn as one piece; `None` draws `rect` itself. `rect` is
        /// then the union's bounds.
        union: Option<std::sync::Arc<MaterialUnion>>,
    },
    /// Draws an external texture ([`TextureHandle`]) into `rect`,
    /// sampling the normalized source rectangle `uv` (`[u, v, w, h]`),
    /// clipped to the rounded `shape` (`radii` top-left, top-right,
    /// bottom-right, bottom-left) and to `clip`. `generation` is the
    /// texture's content generation when the command was built: a new
    /// generation changes the scene hash, so the frame is redrawn and the
    /// renderer re-uploads the pixels into its existing GPU texture.
    ExternalTexture {
        /// External texture to draw.
        texture: TextureHandle,
        /// Content generation of the texture when the command was built.
        generation: u64,
        /// Destination rectangle.
        rect: LayoutRect,
        /// Normalized source rectangle as `[u, v, w, h]`.
        uv: [f32; 4],
        /// Rounded shape the texture is clipped to.
        shape: LayoutRect,
        /// Corner radii of the shape: top left, top right, bottom right, bottom left.
        radii: [f32; 4],
        /// Clip rectangle.
        clip: LayoutRect,
        /// Opacity, from 0.0 to 1.0.
        opacity: f32,
        /// Sampling filter for the texture.
        filter: TextureFilter,
    },
    /// The vector scene `scene` (geometry in the scene's local space)
    /// carried by `transform` into the command's space, clipped by `clip`
    /// (command space) and drawn with `opacity`. The wgpu renderer keeps the
    /// buffers by scene id and only re-sends them when the generation changes:
    /// changing `transform`, `clip` or `opacity` (zoom, pan, entrance) neither
    /// rasterizes nor uploads geometry. See [`super::vector`].
    Vector {
        /// Vector scene to draw.
        scene: super::vector::VectorHandle,
        /// Transform from the scene's local space to the command space.
        transform: Affine2,
        /// Clip rectangle in the command space.
        clip: LayoutRect,
        /// Opacity, from 0.0 to 1.0.
        opacity: f32,
    },
}

/// Sampling of [`PaintCommand::ExternalTexture`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextureFilter {
    /// Bilinear (default).
    #[default]
    Linear,
    /// Nearest texel (pixel inspection at high zoom).
    Nearest,
}

impl PaintCommand {
    /// Visible area of an [`PaintCommand::ExternalTexture`] in local
    /// coordinates (`rect ∩ shape ∩ clip`); empty for other commands.
    pub fn texture_area(&self) -> LayoutRect {
        match self {
            Self::ExternalTexture {
                rect, shape, clip, ..
            } => rect.intersect(*shape).intersect(*clip),
            _ => LayoutRect::default(),
        }
    }

    /// Area of a [`PaintCommand::Vector`] in the command space
    /// (`transform(scene) ∩ clip`); empty for the other commands.
    pub fn vector_area(&self) -> LayoutRect {
        match self {
            Self::Vector {
                scene,
                transform,
                clip,
                ..
            } => transform.bounds(scene.scene().bounds()).intersect(*clip),
            _ => LayoutRect::default(),
        }
    }
}

/// Appends `commands` to `out`, merging compatible primitive runs when possible.
pub fn append_paint(
    out: &mut Vec<PaintCommand>,
    primitives: &[GpuPrimitiveInstance],
    text: &[TextDrawCommand],
) {
    if !primitives.is_empty() || !text.is_empty() {
        out.push(PaintCommand::Paint {
            primitives: primitives.to_vec(),
            text: text.to_vec(),
        });
    }
}

/// Resolves the geometry of the commands against the theme, in place.
pub fn resolve_geometry(commands: &mut [PaintCommand], theme: &ThemeManager) {
    for command in commands {
        match command {
            PaintCommand::Transform { commands, .. } | PaintCommand::Effects { commands, .. } => {
                resolve_geometry(commands, theme)
            }
            PaintCommand::Paint { primitives, .. }
            | PaintCommand::ScopedPaint { primitives, .. } => {
                let flag = theme.corner_geometry().shader_flag();
                for p in primitives {
                    p.inherit_corner_geometry(flag);
                }
            }
            PaintCommand::Material { style, .. } => {
                if style.geometry == md3_design::shape::CornerGeometry::Inherit {
                    style.geometry = theme.corner_geometry();
                }
            }
            PaintCommand::ExternalTexture { .. } | PaintCommand::Vector { .. } => {}
        }
    }
}
