//! # Static SVG
//!
//! Parses a safe, static subset of SVG 1.1/2 into the scene's vector types
//! ([`VectorScene`]) so it renders through the same vector pipeline as
//! [`Canvas2D`](crate::scene::Canvas2D) recordings: GPU (native and WebGPU)
//! and the CPU reference ([`Canvas2D::replay`](crate::scene::Canvas2D::replay)).
//!
//! ```
//! use iron_engine_core::svg::{parse_svg, SvgLimits};
//!
//! let doc = parse_svg(
//!     r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
//!         <circle cx="12" cy="12" r="10" fill="#e33"/></svg>"##,
//!     &SvgLimits::default(),
//! )?;
//! assert_eq!((doc.width(), doc.height()), (24.0, 24.0));
//! let scene = doc.to_scene(48.0, 48.0);
//! assert_eq!(scene.draws().len(), 1);
//! # Ok::<(), iron_engine_core::svg::SvgError>(())
//! ```
//!
//! ## Supported
//!
//! * Elements: `svg` (root and nested, with `x`/`y`/`width`/`height`,
//!   `viewBox` and every `preserveAspectRatio` value), `g`, `a` (drawn as a
//!   group; the link is ignored), `switch` (draws its first renderable
//!   child; conditional attributes are not evaluated), `defs`, `symbol`
//!   (with its own `viewBox`), `use` (`x`/`y`/`width`/`height`, `href` or
//!   `xlink:href` to an element of the same document), `path`, `rect`
//!   (with `rx`/`ry`), `circle`, `ellipse`, `line`, `polyline`, `polygon`,
//!   `linearGradient`, `radialGradient`, `stop` and `clipPath`.
//! * `transform` lists (`matrix`, `translate`, `scale`, `rotate(a[,cx,cy])`,
//!   `skewX`, `skewY`). Transforms are baked into the geometry; the stroke
//!   width and dashes are scaled by `sqrt(|det|)` of the transform (exact
//!   for uniform scales, the geometric mean otherwise).
//! * Lengths: numbers, `px`, `pt`, `pc`, `in`, `cm`, `mm`, `Q`, `em`/`ex`
//!   (fixed 16/8 px: there is no font context) and percentages of the
//!   nearest viewport (the box given to [`SvgDocument::to_scene`] for the
//!   root).
//! * Presentation attributes and the `style` attribute (which wins), with
//!   CSS inheritance: `fill`, `stroke` (colors, `none`, `currentColor`,
//!   `url(#id) [fallback]`), `fill-opacity`, `stroke-opacity`, `fill-rule`,
//!   `clip-rule`, `stroke-width`, `stroke-linecap`, `stroke-linejoin`,
//!   `stroke-miterlimit`, `stroke-dasharray`, `stroke-dashoffset`, `color`,
//!   `visibility`, `display="none"`, `opacity` and `clip-path`. Colors are
//!   CSS named colors, `#rgb[a]`, `#rrggbb[aa]`, `rgb[a]()` and `hsl[a]()`
//!   (comma or space syntax). `currentColor` resolves to the `color`
//!   property, whose root value is [`SvgRenderOptions::current_color`].
//! * `opacity` on a group (or on a shape with both fill and stroke) opens a
//!   [`VectorItem::PushLayer`]; on a shape with a single paint it is
//!   multiplied into that paint's alpha (same result, no layer).
//! * Gradients: `x1`..`y2`, `cx`/`cy`/`r`, `gradientUnits`,
//!   `gradientTransform`, `spreadMethod`, `href` inheritance between
//!   gradients and `stop` (`offset` as number or %, `stop-color`,
//!   `stop-opacity`). Linear gradients under any affine transform (skew and
//!   non-uniform scale included) are converted to the exact equivalent
//!   endpoints. Approximations: the focal point (`fx`/`fy`/`fr`) is
//!   ignored (concentric gradient); a radial gradient under a non-uniform
//!   scale (including `objectBoundingBox` on a non-square box) becomes a
//!   circle with the geometric-mean radius; `reflect`/`repeat` are emulated
//!   by repeating the stops over the periods that cover the shape, and fall
//!   back to `pad` when that needs more than [`MAX_STOPS`] stops; a gradient
//!   with more than [`MAX_STOPS`] stops is resampled to that many stops.
//! * `clipPath` (`clipPathUnits` `userSpaceOnUse` and `objectBoundingBox`,
//!   its own `transform`, shape and `use` children) becomes a
//!   [`VectorItem::PushClip`]/[`VectorItem::PopClip`] pair. The children are
//!   merged into one path: the even-odd rule is used only when every child
//!   has `clip-rule="evenodd"`, and overlapping children with opposite
//!   winding may cancel under the non-zero rule. `clip-path` on the
//!   `clipPath` element itself or on its children is ignored, and clip
//!   children inherit from the initial style, not from the `clipPath`'s
//!   ancestors.
//! * Nested viewports (`svg`, `symbol`) clip their content (`overflow:
//!   hidden`), as does the root box.
//!
//! ## Ignored (never executed, never fetched)
//!
//! `script`, `foreignObject`, `image`, `text` (and `tspan`, `textPath`),
//! `mask`, `filter`, `pattern`, `marker`, `style` elements (CSS style sheets
//! are not applied: only the `style` attribute is), animation elements,
//! event attributes (`onload`...), `vector-effect`, `paint-order` and any
//! unknown element (with its subtree). An `href` that does not start with
//! `#` is never followed: there is no network or file access. A paint that
//! references a non-gradient (such as a `pattern`) uses its fallback color
//! or paints nothing; an invalid `clip-path` reference leaves the element
//! unclipped. Element names may carry the `svg:` prefix; other prefixed
//! elements are unknown.
//!
//! ## Safety
//!
//! Untrusted input never panics, hangs or allocates without bound: the
//! XML tokenizer rejects DTD entity declarations (`<!ENTITY`) and only knows
//! the five predefined entities and numeric references; [`SvgLimits`]
//! bounds the input size, the element count, the nesting depth, the `use`
//! nesting and expansion (which stops "billion laughs" built from nested
//! `use`), the path segments and the flattened points per render.
//! Reference cycles (`use` and gradient `href`) are rejected with
//! [`SvgError::ReferenceCycle`]. Rendering also stops descending after 256
//! nested levels (counting `use` expansion).

mod doc;
mod render;
mod values;
mod xml;

#[cfg(test)]
mod tests;

#[cfg(doc)]
use crate::scene::{vector::MAX_STOPS, VectorItem};
use crate::scene::{Affine2, CanvasColor, VectorScene};
use std::collections::HashMap;

pub use values::SvgViewBox;

/// Resource limits of [`parse_svg`]. Exceeding any of them is an
/// [`SvgError`] (except [`SvgLimits::max_render_points`], which truncates
/// the render).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SvgLimits {
    /// Maximum input size in bytes (default 8 MiB).
    pub max_input_bytes: usize,
    /// Maximum number of XML elements in the source, ignored ones included
    /// (default 100 000).
    pub max_elements: usize,
    /// Maximum XML nesting depth (default 64).
    pub max_depth: usize,
    /// Maximum chain of nested `use` references (default 8).
    pub max_use_depth: usize,
    /// Maximum number of elements after expanding every `use` (each
    /// element of the source counts once, plus once per instantiation;
    /// default 200 000).
    pub max_expanded_elements: usize,
    /// Maximum path segments after expanding every `use` (default
    /// 1 000 000).
    pub max_path_segments: usize,
    /// Maximum flattened points emitted by one render (default 4 000 000);
    /// the shapes that would exceed it are skipped.
    pub max_render_points: usize,
}

impl SvgLimits {
    /// The default limits.
    pub const DEFAULT: Self = Self {
        max_input_bytes: 8 * 1024 * 1024,
        max_elements: 100_000,
        max_depth: 64,
        max_use_depth: 8,
        max_expanded_elements: 200_000,
        max_path_segments: 1_000_000,
        max_render_points: 4_000_000,
    };
}

impl Default for SvgLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Why an SVG document was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SvgError {
    /// The input is larger than [`SvgLimits::max_input_bytes`].
    InputTooLarge {
        /// Input size in bytes.
        len: usize,
        /// The limit.
        max: usize,
    },
    /// The bytes are not UTF-8.
    InvalidUtf8 {
        /// Length of the valid prefix.
        valid_up_to: usize,
    },
    /// Malformed XML.
    Xml {
        /// Byte offset of the problem.
        offset: usize,
        /// What is wrong.
        message: &'static str,
    },
    /// The document declares DTD entities, which are never expanded.
    EntityDeclaration,
    /// The root element is not `svg`.
    NotSvg,
    /// More elements than [`SvgLimits::max_elements`].
    TooManyElements {
        /// The limit.
        max: usize,
    },
    /// Nesting deeper than [`SvgLimits::max_depth`].
    TooDeep {
        /// The limit.
        max: usize,
    },
    /// `use` chains deeper than [`SvgLimits::max_use_depth`].
    UseTooDeep {
        /// The limit.
        max: usize,
    },
    /// The `use` expansion exceeds [`SvgLimits::max_expanded_elements`].
    TooManyExpandedElements {
        /// The limit.
        max: usize,
    },
    /// The path segments exceed [`SvgLimits::max_path_segments`].
    TooManyPathSegments {
        /// The limit.
        max: usize,
    },
    /// A `use` or gradient `href` refers (directly or not) to itself or to
    /// an ancestor.
    ReferenceCycle {
        /// `id` of an element of the cycle.
        id: String,
    },
}

impl std::fmt::Display for SvgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InputTooLarge { len, max } => {
                write!(f, "SVG input of {len} bytes exceeds the limit of {max}")
            }
            Self::InvalidUtf8 { valid_up_to } => {
                write!(f, "SVG input is not UTF-8 (valid up to byte {valid_up_to})")
            }
            Self::Xml { offset, message } => {
                write!(f, "malformed SVG/XML at byte {offset}: {message}")
            }
            Self::EntityDeclaration => f.write_str("SVG DTD entity declarations are not supported"),
            Self::NotSvg => f.write_str("the root element is not <svg>"),
            Self::TooManyElements { max } => write!(f, "SVG has more than {max} elements"),
            Self::TooDeep { max } => write!(f, "SVG nesting is deeper than {max}"),
            Self::UseTooDeep { max } => write!(f, "SVG <use> nesting is deeper than {max}"),
            Self::TooManyExpandedElements { max } => {
                write!(f, "SVG <use> expansion exceeds {max} elements")
            }
            Self::TooManyPathSegments { max } => {
                write!(f, "SVG path data exceeds {max} segments")
            }
            Self::ReferenceCycle { id } => write!(f, "SVG reference cycle through #{id}"),
        }
    }
}

impl std::error::Error for SvgError {}

/// Render options of [`SvgDocument::to_scene_with`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgRenderOptions {
    /// Value of `currentColor` when no ancestor sets `color` (default
    /// opaque black).
    pub current_color: CanvasColor,
}

impl Default for SvgRenderOptions {
    fn default() -> Self {
        Self {
            current_color: CanvasColor::rgba(0, 0, 0, 255),
        }
    }
}

/// A parsed SVG document, ready to render at any size (see the module).
#[derive(Debug, Clone)]
pub struct SvgDocument {
    nodes: Vec<doc::Node>,
    ids: HashMap<String, usize>,
    width: f32,
    height: f32,
    view_box: Option<SvgViewBox>,
    limits: SvgLimits,
}

impl SvgDocument {
    /// Intrinsic width: the root's absolute `width`, else derived from the
    /// `viewBox` (keeping its aspect ratio), else 300 (the CSS default).
    pub fn width(&self) -> f32 {
        self.width
    }

    /// Intrinsic height: the root's absolute `height`, else derived from
    /// the `viewBox`, else 150 (the CSS default).
    pub fn height(&self) -> f32 {
        self.height
    }

    /// The root's `viewBox`, if any.
    pub fn view_box(&self) -> Option<SvgViewBox> {
        self.view_box
    }

    /// Number of elements kept for rendering (ignored ones excluded).
    pub fn element_count(&self) -> usize {
        self.nodes.len()
    }

    /// Renders the document fitted into a `width` × `height` box (dp) with
    /// the default options. The root `viewBox` and `preserveAspectRatio`
    /// map the content into the box; without a `viewBox`, an absolute root
    /// `width`/`height` act as `viewBox="0 0 width height"`, otherwise the
    /// content is drawn 1:1. The box clips the content.
    pub fn to_scene(&self, width: f32, height: f32) -> VectorScene {
        self.to_scene_with(width, height, &SvgRenderOptions::default())
    }

    /// [`Self::to_scene`] with explicit options.
    pub fn to_scene_with(
        &self,
        width: f32,
        height: f32,
        options: &SvgRenderOptions,
    ) -> VectorScene {
        let mut scene = VectorScene::new(width, height);
        self.render_into(&mut scene, Affine2::IDENTITY, width, height, options);
        scene
    }

    /// Appends the document, fitted into the box `(0, 0, width, height)`
    /// of the space that `transform` maps to the scene, to `scene`.
    pub fn render_into(
        &self,
        scene: &mut VectorScene,
        transform: Affine2,
        width: f32,
        height: f32,
        options: &SvgRenderOptions,
    ) {
        render::render(self, scene, transform, width, height, options);
    }
}

/// Parses an SVG document from text (see the module for the subset).
pub fn parse_svg(text: &str, limits: &SvgLimits) -> Result<SvgDocument, SvgError> {
    if text.len() > limits.max_input_bytes {
        return Err(SvgError::InputTooLarge {
            len: text.len(),
            max: limits.max_input_bytes,
        });
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    doc::build(text, limits)
}

/// Parses an SVG document from bytes, which must be UTF-8 (a leading byte
/// order mark is skipped).
pub fn parse_svg_bytes(bytes: &[u8], limits: &SvgLimits) -> Result<SvgDocument, SvgError> {
    if bytes.len() > limits.max_input_bytes {
        return Err(SvgError::InputTooLarge {
            len: bytes.len(),
            max: limits.max_input_bytes,
        });
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|e| SvgError::InvalidUtf8 {
        valid_up_to: e.valid_up_to(),
    })?;
    doc::build(text, limits)
}
