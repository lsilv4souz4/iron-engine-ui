//! glTF 2.0 loading (the Three.js `GLTFLoader`): `.glb` and `.gltf`.
//!
//! [`load_gltf`] adds a file's default scene to a [`Scene`]: the node tree
//! (TRS or matrix), meshes (triangles; positions, normals and the first
//! texture coordinates), PBR materials with their five textures and
//! samplers, PNG and JPEG images, `KHR_lights_punctual` lights, and
//! node animations as [`AnimationClip`]s ([`GltfImport::animations`]), and
//! skins (joint weights on the meshes, [`Skin`]s on the nodes).
//!
//! Buffers and images may be inside a `.glb`, embedded as `data:` base64
//! URIs, or in separate files: the app reads those through the `resolve`
//! function it passes (`.gltf` + `.bin` + textures next to it); use
//! [`FileResolver`] for that, it stays inside one folder.
//!
//! What the loader reads and ignores (a texture that is not in the file, a
//! mismatched attribute, an unsupported extension...) is returned as
//! [`GltfWarning`]s by [`load_gltf_with_warnings`].
//!
//! Every index and range from the file is checked; a malformed file returns
//! a [`GltfError`], never a panic. Memory is bounded too: everything a file
//! decodes into (accessor data, the vertices, indices, joint weights and
//! keyframes built from it, image pixels) counts against
//! [`DECODE_BUDGET`] (512 MiB) for the whole file, and going past it is
//! [`GltfError::TooLarge`]. Nodes are capped too: at most [`MAX_NODES`]
//! nodes and [`MAX_NODE_DEPTH`] levels. An accessor used by several primitives or
//! channels is decoded once. On an error, images, materials and meshes
//! read before it stay in the scene (unused by any node); load into a fresh
//! [`Scene`] when that matters. Not loaded (yet): sparse accessors,
//! cameras, morph targets, and primitives other than
//! triangles (skipped and counted in [`GltfImport::skipped_primitives`]).

mod json;

use json::GltfValue;

/// Largest JSON text accepted, in bytes.
pub const MAX_JSON_INPUT: usize = 64 << 20;

/// The JSON reader's error and value, from `iron_engine_runtime::common::json`
/// under their own names: the error has the 1-based `line` and `column`, the
/// byte `offset` and the `message`; the value keeps object members in file
/// order.
pub use iron_engine_runtime::common::json::{JsonParseError, JsonValue};

/// Parses JSON text (the reader the loader uses; also handy for the
/// `extras` of a node or material). A repeated member keeps the last value;
/// the text is limited to [`MAX_JSON_INPUT`] bytes. The error says the line
/// and column.
pub fn parse_json(text: &str) -> Result<JsonValue, JsonParseError> {
    json::parse(text)
}

use crate::animation::{AnimationClip, Interpolation, Track, TrackValues};
use crate::light::{Light, LightKind};
use crate::material::{AlphaMode, LinearRgba, Material};
use crate::math::{Mat4, Quat, Vec3};
use crate::mesh::{Mesh, MeshError, SkinVertex, Vertex};
use crate::scene::{MaterialId, MeshId, Node, NodeId, Scene, Skin, Transform};
use crate::texture::{Filter, Image, ImageId, Sampler, TextureRef, Wrap};
use iron_engine_core::image::DecodeLimits;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Why a glTF file could not be loaded.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum GltfError {
    /// The JSON part is not valid JSON: the reader's error, with line,
    /// column and byte offset (also returned by `source()`).
    Json(JsonParseError),
    /// The JSON part is not UTF-8 text.
    NotUtf8,
    /// The `.glb` container is malformed.
    Glb(&'static str),
    /// A required property is missing or has the wrong type.
    Missing(&'static str),
    /// A value is out of range (an index, an offset, a count).
    Invalid(&'static str),
    /// Valid glTF that this loader does not support.
    Unsupported(&'static str),
    /// An external file the `resolve` function did not provide.
    MissingResource(String),
    /// An image could not be decoded.
    Image(iron_engine_core::image::ImageError),
    /// A primitive's triangles are invalid.
    Mesh(MeshError),
    /// The file decodes into more than [`DECODE_BUDGET`] bytes.
    TooLarge,
    /// The file would create more than [`MAX_NODES`] nodes (counting the
    /// per-primitive children of multi-primitive meshes).
    TooManyNodes,
    /// The node tree is deeper than [`MAX_NODE_DEPTH`].
    TooDeep,
}

/// Most nodes one glTF file may add to the scene. A mesh with `P`
/// primitives used by `N` nodes makes `N * P` nodes from a few bytes of
/// JSON, so the count is capped, not only the bytes. 1,048,576.
pub const MAX_NODES: usize = 1 << 20;

/// Deepest chain of nested nodes a glTF file may have (roots are depth 1).
/// World matrices and joint matrices cost the depth of the node, so an
/// unbounded chain makes every frame quadratic. Real rigs are far shallower.
pub const MAX_NODE_DEPTH: usize = 256;

/// Bytes charged to the decode budget for each node created.
const NODE_COST: usize = 256;

/// Most bytes one glTF file may decode into: accessor data, the meshes,
/// joint weights and keyframe tracks built from it, and image pixels,
/// summed over the whole file. 512 MiB.
pub const DECODE_BUDGET: usize = 512 * 1024 * 1024;

impl std::fmt::Display for GltfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "glTF JSON: {e}"),
            Self::NotUtf8 => write!(f, "glTF JSON: not UTF-8"),
            Self::Glb(e) => write!(f, "GLB container: {e}"),
            Self::Missing(e) => write!(f, "glTF: missing or invalid {e}"),
            Self::Invalid(e) => write!(f, "glTF: invalid {e}"),
            Self::Unsupported(e) => write!(f, "glTF: unsupported {e}"),
            Self::MissingResource(uri) => write!(f, "glTF: resource not found: {uri}"),
            Self::Image(e) => write!(f, "glTF image: {e}"),
            Self::Mesh(e) => write!(f, "glTF mesh: {e}"),
            Self::TooManyNodes => write!(f, "glTF: more than {MAX_NODES} nodes"),
            Self::TooDeep => write!(f, "glTF: nodes nested deeper than {MAX_NODE_DEPTH}"),
            Self::TooLarge => write!(
                f,
                "glTF: decodes into more than {} MiB",
                DECODE_BUDGET / (1024 * 1024)
            ),
        }
    }
}

impl std::error::Error for GltfError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(e) => Some(e),
            Self::Image(e) => Some(e),
            Self::Mesh(e) => Some(e),
            _ => None,
        }
    }
}

/// What [`load_gltf`] added to the scene.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GltfImport {
    /// The file's root nodes, now roots of the scene (or children of the
    /// parent given to [`load_gltf_under`]).
    pub roots: Vec<NodeId>,
    /// Every node added, in file order (`None` for file nodes outside the
    /// loaded scene).
    pub nodes: Vec<Option<NodeId>>,
    /// Meshes added (one per primitive).
    pub meshes: Vec<MeshId>,
    /// Materials added, in file order.
    pub materials: Vec<MaterialId>,
    /// Images added, in file order.
    pub images: Vec<ImageId>,
    /// Lights added.
    pub lights: usize,
    /// Primitives that are not triangles (points, lines), not loaded.
    pub skipped_primitives: usize,
    /// Texture uses whose `texCoord` names a set past `TEXCOORD_1`: they
    /// read `TEXCOORD_0` instead. (Sets 0 and 1 are loaded.)
    pub unsupported_tex_coords: usize,
    /// The file's animations, ready for a [`ClipPlayer`](crate::ClipPlayer).
    /// Morph-target weights are not animated (those channels are skipped).
    pub animations: Vec<AnimationClip>,
}

/// Loads a `.glb` (bytes starting with `glTF`) or `.gltf` (JSON text) into
/// `scene`, at the root. `resolve(uri)` returns the bytes of an external
/// file named by the glTF (relative to it), or `None`.
pub fn load_gltf(
    scene: &mut Scene,
    bytes: &[u8],
    resolve: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<GltfImport, GltfError> {
    load_gltf_under(scene, None, bytes, resolve)
}

/// A self-contained `.glb` (no external files).
pub fn load_glb(scene: &mut Scene, bytes: &[u8]) -> Result<GltfImport, GltfError> {
    load_gltf(scene, bytes, &mut |_| None)
}

/// Like [`load_gltf`], with the file's roots under `parent`.
pub fn load_gltf_under(
    scene: &mut Scene,
    parent: Option<NodeId>,
    bytes: &[u8],
    resolve: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<GltfImport, GltfError> {
    load_gltf_under_with_warnings(scene, parent, bytes, resolve).map(|r| r.import)
}

/// Like [`load_gltf`], and also returns what the loader ignored (see
/// [`GltfWarning`]). What is an error stays an error; what is read and
/// dropped is a warning.
pub fn load_gltf_with_warnings(
    scene: &mut Scene,
    bytes: &[u8],
    resolve: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<GltfReport, GltfError> {
    load_gltf_under_with_warnings(scene, None, bytes, resolve)
}

/// Like [`load_glb`], and also returns the warnings.
pub fn load_glb_with_warnings(scene: &mut Scene, bytes: &[u8]) -> Result<GltfReport, GltfError> {
    load_gltf_with_warnings(scene, bytes, &mut |_| None)
}

/// Like [`load_gltf_under`], and also returns the warnings.
pub fn load_gltf_under_with_warnings(
    scene: &mut Scene,
    parent: Option<NodeId>,
    bytes: &[u8],
    resolve: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<GltfReport, GltfError> {
    let (json_bytes, bin) = split_glb(bytes)?;
    let text = std::str::from_utf8(json_bytes).map_err(|_| GltfError::NotUtf8)?;
    let doc = json::parse(text.trim_start_matches('\u{feff}')).map_err(GltfError::Json)?;
    Loader::new(&doc, bin, DECODE_BUDGET).run(scene, parent, resolve)
}

/// What kind of thing a [`GltfWarning`] reports. Each kind has a stable
/// [`code`](Self::code) string for logs and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GltfWarningKind {
    /// A texture use names a texture, or a `source` image, that is not in
    /// the file's lists: the material draws without that texture.
    TextureIndex,
    /// A texture use names a `texCoord` set past `TEXCOORD_1`: it reads
    /// `TEXCOORD_0` instead.
    TexCoordSet,
    /// `NORMAL`, `TEXCOORD_0` or `TEXCOORD_1` has another type or count than
    /// `POSITION`: the attribute is dropped (flat normals, no coordinates).
    AttributeCount,
    /// The file's default `scene` is not in the `scenes` list: the nodes
    /// that are nobody's child are loaded instead.
    SceneIndex,
    /// An animation track whose times are missing, not finite or not strictly
    /// increasing, or whose values do not match them: it is dropped from the
    /// clip (the rest of the file still loads).
    AnimationTrack,
    /// An animation channel that moves nothing here (a node outside the
    /// loaded scene, morph weights, a path this loader does not animate).
    AnimationChannel,
    /// An extension in `extensionsUsed` that this loader does not read: what
    /// it adds is ignored.
    UnsupportedExtension,
}

impl GltfWarningKind {
    /// A stable, lowercase code (it does not change between releases).
    pub const fn code(self) -> &'static str {
        match self {
            Self::TextureIndex => "texture-index",
            Self::TexCoordSet => "texcoord-set",
            Self::AttributeCount => "attribute-count",
            Self::SceneIndex => "scene-index",
            Self::AnimationTrack => "animation-track",
            Self::AnimationChannel => "animation-channel",
            Self::UnsupportedExtension => "extension-unsupported",
        }
    }
}

/// Something the loader read and ignored, instead of failing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GltfWarning {
    /// What kind of thing was ignored.
    pub kind: GltfWarningKind,
    /// What was affected, in the file's own words (for example
    /// `materials[2].baseColorTexture`, `meshes[0].primitives[1].NORMAL`,
    /// or an extension name).
    pub what: String,
}

impl std::fmt::Display for GltfWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind.code(), self.what)
    }
}

/// Most warnings one load keeps; the rest are only counted in
/// [`GltfReport::dropped_warnings`], so a hostile file cannot make the list
/// grow without bound.
pub const MAX_WARNINGS: usize = 256;

/// What [`load_gltf_with_warnings`] returns: the import and what was
/// ignored on the way.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GltfReport {
    /// What was added to the scene (as [`load_gltf`] returns it).
    pub import: GltfImport,
    /// What the loader ignored, in file order (at most [`MAX_WARNINGS`]).
    pub warnings: Vec<GltfWarning>,
    /// Warnings past [`MAX_WARNINGS`], counted and not kept.
    pub dropped_warnings: usize,
}

/// Why [`safe_relative_path`] refused a URI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum UriRefusal {
    /// The URI is empty (or only `.` and separators).
    Empty,
    /// A `%` escape that is cut short, not hexadecimal, or that does not
    /// decode to UTF-8.
    BadEscape,
    /// A control character (including NUL) after decoding.
    Control,
    /// A backslash after decoding (a separator on Windows only, so it would
    /// mean two things).
    Backslash,
    /// A `:` after decoding: a scheme (`file:`, `http:`) or a drive letter.
    Scheme,
    /// A `data:` URI: not a file (the loader decodes it before it asks to
    /// resolve anything).
    DataUri,
    /// The path starts with `/` (also `//host/share`).
    Absolute,
    /// A `..` segment, however it was written, or a path that leaves the
    /// base folder through a link.
    ParentDir,
    /// A name Windows treats specially: a device name (`CON`, `NUL`,
    /// `COM1`...), a trailing dot or space, or one of `<>"|?*`.
    Reserved,
}

impl std::fmt::Display for UriRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "empty path",
            Self::BadEscape => "bad percent escape",
            Self::Control => "control character",
            Self::Backslash => "backslash",
            Self::Scheme => "scheme or drive letter",
            Self::DataUri => "data URI is not a file",
            Self::Absolute => "absolute path",
            Self::ParentDir => "parent folder (..)",
            Self::Reserved => "reserved name or character",
        })
    }
}

impl std::error::Error for UriRefusal {}

/// `%XX` escapes decoded once; the result must be UTF-8.
fn percent_decode(s: &str) -> Result<String, UriRefusal> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let digit = |k: usize| {
                bytes
                    .get(k)
                    .and_then(|d| char::from(*d).to_digit(16))
                    .and_then(|d| u8::try_from(d).ok())
            };
            let (Some(hi), Some(lo)) = (digit(i + 1), digit(i + 2)) else {
                return Err(UriRefusal::BadEscape);
            };
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| UriRefusal::BadEscape)
}

/// True for a name Windows opens as a device (`CON`, `NUL.txt`, `COM1`...).
fn is_device_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| ('1'..='9').contains(&c)))
}

/// The relative path a glTF resource URI names, or why it is refused.
///
/// The URI is percent-decoded once, then checked: it must be a plain
/// relative path with `/` separators. Refused: an empty path, a bad escape,
/// control characters, `\`, any `:` (schemes such as `file:` and `http:`,
/// drive letters), a leading `/`, any `..` segment, and names Windows treats
/// specially. `.` segments and repeated `/` are dropped. The check is on
/// the text, so it is the same on every platform; [`FileResolver`] adds the
/// folder check on the real file system.
pub fn safe_relative_path(uri: &str) -> Result<std::path::PathBuf, UriRefusal> {
    if uri.is_empty() {
        return Err(UriRefusal::Empty);
    }
    if uri
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        return Err(UriRefusal::DataUri);
    }
    let decoded = percent_decode(uri)?;
    if decoded.chars().any(char::is_control) {
        return Err(UriRefusal::Control);
    }
    if decoded.contains('\\') {
        return Err(UriRefusal::Backslash);
    }
    if decoded.contains(':') {
        return Err(UriRefusal::Scheme);
    }
    if decoded.starts_with('/') {
        return Err(UriRefusal::Absolute);
    }
    let mut path = std::path::PathBuf::new();
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => return Err(UriRefusal::ParentDir),
            s => {
                if s.ends_with(['.', ' ']) || s.contains(['<', '>', '"', '|', '?', '*']) {
                    return Err(UriRefusal::Reserved);
                }
                if is_device_name(s) {
                    return Err(UriRefusal::Reserved);
                }
                path.push(s);
            }
        }
    }
    if path.as_os_str().is_empty() {
        return Err(UriRefusal::Empty);
    }
    Ok(path)
}

/// A ready `resolve` function for [`load_gltf`]: reads the files a `.gltf`
/// names (`.bin`, textures) from one base folder and from nowhere else.
///
/// Every URI goes through [`safe_relative_path`], then the file's real
/// location (symbolic links followed) must still be inside the base folder.
/// A refused or unreadable URI gives `None` (so the load fails with
/// [`GltfError::MissingResource`]); refusals are kept in
/// [`refused`](Self::refused) so the app can say why.
///
/// ```no_run
/// # use iron_scene3d::{gltf::FileResolver, load_gltf, Scene};
/// # let bytes = std::fs::read("models/ship.gltf").unwrap();
/// let mut files = FileResolver::new("models");
/// let import = load_gltf(&mut Scene::new(), &bytes, &mut |uri| files.resolve(uri));
/// ```
#[derive(Debug, Clone)]
pub struct FileResolver {
    base: std::path::PathBuf,
    refused: Vec<(String, UriRefusal)>,
}

impl FileResolver {
    /// Refusals kept at most (the rest are dropped).
    const MAX_REFUSED: usize = 64;

    /// A resolver for the files under `base`.
    pub fn new(base: impl Into<std::path::PathBuf>) -> Self {
        Self {
            base: base.into(),
            refused: Vec::new(),
        }
    }

    /// The URIs refused so far, with the reason (at most 64 are kept).
    pub fn refused(&self) -> &[(String, UriRefusal)] {
        &self.refused
    }

    fn refuse(&mut self, uri: &str, why: UriRefusal) {
        if self.refused.len() < Self::MAX_REFUSED {
            self.refused.push((uri.to_owned(), why));
        }
    }

    /// The bytes of the file `uri` names, or `None` (refused, outside the
    /// base folder, missing or unreadable).
    pub fn resolve(&mut self, uri: &str) -> Option<Vec<u8>> {
        let relative = match safe_relative_path(uri) {
            Ok(p) => p,
            Err(why) => {
                self.refuse(uri, why);
                return None;
            }
        };
        let base = self.base.canonicalize().ok()?;
        // The canonical form follows symbolic links, so a link that leaves
        // the base folder is caught here.
        let file = base.join(relative).canonicalize().ok()?;
        if !file.starts_with(&base) {
            self.refuse(uri, UriRefusal::ParentDir);
            return None;
        }
        std::fs::read(file).ok()
    }
}

const GLB_MAGIC: &[u8; 4] = b"glTF";
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

/// `N` bytes at `at`, as an array.
fn bytes_at<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u32le(b: &[u8], at: usize) -> Result<u32, GltfError> {
    bytes_at::<4>(b, at)
        .map(u32::from_le_bytes)
        .ok_or(GltfError::Glb("truncated"))
}

/// The JSON chunk and the optional BIN chunk of a `.glb`, or the whole
/// input as JSON.
fn split_glb(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>), GltfError> {
    if !bytes.starts_with(GLB_MAGIC) {
        return Ok((bytes, None));
    }
    if u32le(bytes, 4)? != 2 {
        return Err(GltfError::Unsupported("GLB version other than 2"));
    }
    let total = (u32le(bytes, 8)? as usize).min(bytes.len());
    let mut at = 12;
    let mut json = None;
    let mut bin = None;
    while at + 8 <= total {
        let len = u32le(bytes, at)? as usize;
        let kind = u32le(bytes, at + 4)?;
        let data = bytes
            .get(at + 8..at + 8 + len)
            .ok_or(GltfError::Glb("chunk past the end"))?;
        match kind {
            CHUNK_JSON if json.is_none() => json = Some(data),
            CHUNK_BIN if bin.is_none() => bin = Some(data),
            _ => {}
        }
        at += 8 + len.next_multiple_of(4);
    }
    Ok((json.ok_or(GltfError::Glb("no JSON chunk"))?, bin))
}

/// Bytes of a `data:` URI with base64 payload.
fn data_uri(uri: &str) -> Option<Result<Vec<u8>, GltfError>> {
    let rest = uri.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    if !meta.ends_with(";base64") {
        return Some(Err(GltfError::Unsupported("data URI without base64")));
    }
    Some(
        iron_engine_runtime::common::base64::decode(payload)
            .ok_or(GltfError::Invalid("base64 data URI")),
    )
}

/// A decoded accessor: rows of `n` floats.
struct Floats {
    data: Vec<f32>,
    n: usize,
}

struct Loader<'a> {
    doc: &'a JsonValue,
    buffers: Vec<Vec<u8>>,
    bin: Option<&'a [u8]>,
    /// Accessors decoded so far, by index (each is decoded once).
    accessors: RefCell<HashMap<usize, Rc<Floats>>>,
    /// Bytes the file may still decode into.
    budget: Cell<usize>,
    /// Texture uses naming a texture coordinate set past 1.
    unsupported_tex_coords: Cell<usize>,
    /// What was read and ignored, and how many warnings did not fit.
    warnings: RefCell<(Vec<GltfWarning>, usize)>,
}

/// The extensions this loader reads.
fn is_supported_extension(name: &str) -> bool {
    matches!(
        name,
        "KHR_lights_punctual" | "KHR_materials_emissive_strength"
    )
}

/// Number of components of an accessor type.
fn components(kind: &str) -> Option<usize> {
    Some(match kind {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        _ => return None,
    })
}

fn component_size(ty: usize) -> Option<usize> {
    Some(match ty {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return None,
    })
}

impl<'a> Loader<'a> {
    fn new(doc: &'a JsonValue, bin: Option<&'a [u8]>, budget: usize) -> Self {
        Self {
            doc,
            buffers: Vec::new(),
            bin,
            accessors: RefCell::new(HashMap::new()),
            budget: Cell::new(budget),
            unsupported_tex_coords: Cell::new(0),
            warnings: RefCell::new((Vec::new(), 0)),
        }
    }

    /// Records something that was read and ignored. `what` is built only
    /// when the warning is kept.
    fn warn(&self, kind: GltfWarningKind, what: impl FnOnce() -> String) {
        let mut w = self.warnings.borrow_mut();
        if w.0.len() < MAX_WARNINGS {
            w.0.push(GltfWarning { kind, what: what() });
        } else {
            w.1 += 1;
        }
    }

    /// Takes `bytes` from the decode budget, before allocating them.
    fn charge(&self, bytes: usize) -> Result<(), GltfError> {
        let left = self.budget.get();
        if bytes > left {
            self.budget.set(0);
            return Err(GltfError::TooLarge);
        }
        self.budget.set(left - bytes);
        Ok(())
    }

    /// Charges `count` items of `T`.
    fn charge_items<T>(&self, count: usize) -> Result<(), GltfError> {
        self.charge(
            count
                .checked_mul(std::mem::size_of::<T>())
                .ok_or(GltfError::TooLarge)?,
        )
    }

    fn array(&self, key: &str) -> &[JsonValue] {
        self.doc.get(key).map_or(&[], JsonValue::items)
    }

    fn load_buffers(
        &mut self,
        resolve: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) -> Result<(), GltfError> {
        let defs: Vec<JsonValue> = self.array("buffers").to_vec();
        for (i, b) in defs.iter().enumerate() {
            let len = b
                .get("byteLength")
                .and_then(JsonValue::as_usize)
                .ok_or(GltfError::Missing("buffer.byteLength"))?;
            let data = match b.get("uri").and_then(JsonValue::as_str) {
                Some(uri) => match data_uri(uri) {
                    Some(r) => r?,
                    None => resolve(uri).ok_or_else(|| GltfError::MissingResource(uri.into()))?,
                },
                None if i == 0 => self
                    .bin
                    .ok_or(GltfError::Missing("GLB BIN chunk"))?
                    .to_vec(),
                None => return Err(GltfError::Missing("buffer.uri")),
            };
            if data.len() < len {
                return Err(GltfError::Invalid("buffer shorter than byteLength"));
            }
            self.buffers.push(data);
        }
        Ok(())
    }

    /// The bytes of a buffer view and its stride (0 = tightly packed).
    fn view(&self, index: usize) -> Result<(&[u8], usize), GltfError> {
        let v = self
            .array("bufferViews")
            .get(index)
            .ok_or(GltfError::Invalid("bufferView index"))?;
        let buffer = v
            .get("buffer")
            .and_then(JsonValue::as_usize)
            .ok_or(GltfError::Missing("bufferView.buffer"))?;
        let offset = v
            .get("byteOffset")
            .and_then(JsonValue::as_usize)
            .unwrap_or(0);
        let len = v
            .get("byteLength")
            .and_then(JsonValue::as_usize)
            .ok_or(GltfError::Missing("bufferView.byteLength"))?;
        let stride = v
            .get("byteStride")
            .and_then(JsonValue::as_usize)
            .unwrap_or(0);
        // The specification allows 4 to 252, a multiple of 4; 0 is packed.
        if stride != 0 && !((4..=252).contains(&stride) && stride % 4 == 0) {
            return Err(GltfError::Invalid("bufferView.byteStride"));
        }
        let data = self
            .buffers
            .get(buffer)
            .ok_or(GltfError::Invalid("buffer index"))?;
        let end = offset
            .checked_add(len)
            .ok_or(GltfError::Invalid("bufferView range"))?;
        let bytes = data
            .get(offset..end)
            .ok_or(GltfError::Invalid("bufferView range"))?;
        Ok((bytes, stride))
    }

    /// An accessor as `count` rows of `n` floats (normalized integers are
    /// mapped to 0..1 or -1..1, plain integers converted), decoded once and
    /// charged to the budget once.
    fn floats(&self, index: usize) -> Result<Rc<Floats>, GltfError> {
        if let Some(f) = self.accessors.borrow().get(&index) {
            return Ok(f.clone());
        }
        let (data, n) = self.decode_floats(index)?;
        let f = Rc::new(Floats { data, n });
        self.accessors.borrow_mut().insert(index, f.clone());
        Ok(f)
    }

    fn decode_floats(&self, index: usize) -> Result<(Vec<f32>, usize), GltfError> {
        let a = self
            .array("accessors")
            .get(index)
            .ok_or(GltfError::Invalid("accessor index"))?;
        if a.get("sparse").is_some() {
            return Err(GltfError::Unsupported("sparse accessor"));
        }
        let ty = a
            .get("componentType")
            .and_then(JsonValue::as_usize)
            .ok_or(GltfError::Missing("accessor.componentType"))?;
        let size = component_size(ty).ok_or(GltfError::Invalid("accessor.componentType"))?;
        let n = a
            .get("type")
            .and_then(JsonValue::as_str)
            .and_then(components)
            .ok_or(GltfError::Missing("accessor.type"))?;
        let count = a
            .get("count")
            .and_then(JsonValue::as_usize)
            .ok_or(GltfError::Missing("accessor.count"))?;
        let normalized = a
            .get("normalized")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        let total = count
            .checked_mul(n)
            .ok_or(GltfError::Invalid("accessor.count"))?;
        if total > 64 * 1024 * 1024 {
            return Err(GltfError::Invalid("accessor too large"));
        }
        self.charge_items::<f32>(total)?;
        let Some(view) = a.get("bufferView").and_then(JsonValue::as_usize) else {
            // No buffer view: all zeros (glTF allows it).
            return Ok((vec![0.0; total], n));
        };
        let (bytes, stride) = self.view(view)?;
        let offset = a
            .get("byteOffset")
            .and_then(JsonValue::as_usize)
            .unwrap_or(0);
        let elem = n * size;
        let stride = if stride == 0 { elem } else { stride };
        if count > 0 {
            let last = offset
                .checked_add(
                    (count - 1)
                        .checked_mul(stride)
                        .ok_or(GltfError::Invalid("accessor range"))?,
                )
                .and_then(|v| v.checked_add(elem))
                .ok_or(GltfError::Invalid("accessor range"))?;
            if last > bytes.len() {
                return Err(GltfError::Invalid("accessor range"));
            }
        }
        let mut out = Vec::with_capacity(total);
        for i in 0..count {
            // Cannot overflow: the last row's end was checked above.
            let base = i
                .checked_mul(stride)
                .and_then(|v| v.checked_add(offset))
                .ok_or(GltfError::Invalid("accessor range"))?;
            for c in 0..n {
                let at = base + c * size;
                let range = GltfError::Invalid("accessor range");
                let v = match ty {
                    5126 => f32::from_le_bytes(bytes_at::<4>(bytes, at).ok_or(range)?),
                    5121 => {
                        let v = f32::from(bytes_at::<1>(bytes, at).ok_or(range)?[0]);
                        if normalized {
                            v / 255.0
                        } else {
                            v
                        }
                    }
                    5120 => {
                        let v =
                            f32::from(i8::from_le_bytes(bytes_at::<1>(bytes, at).ok_or(range)?));
                        if normalized {
                            (v / 127.0).max(-1.0)
                        } else {
                            v
                        }
                    }
                    5123 => {
                        let v =
                            f32::from(u16::from_le_bytes(bytes_at::<2>(bytes, at).ok_or(range)?));
                        if normalized {
                            v / 65535.0
                        } else {
                            v
                        }
                    }
                    5122 => {
                        let v =
                            f32::from(i16::from_le_bytes(bytes_at::<2>(bytes, at).ok_or(range)?));
                        if normalized {
                            (v / 32767.0).max(-1.0)
                        } else {
                            v
                        }
                    }
                    _ => u32::from_le_bytes(bytes_at::<4>(bytes, at).ok_or(range)?) as f32,
                };
                out.push(v);
            }
        }
        Ok((out, n))
    }

    /// An index accessor (exact for `u32`, unlike [`floats`](Self::floats)).
    fn indices(&self, index: usize) -> Result<Vec<u32>, GltfError> {
        let a = self
            .array("accessors")
            .get(index)
            .ok_or(GltfError::Invalid("accessor index"))?;
        let ty = a
            .get("componentType")
            .and_then(JsonValue::as_usize)
            .unwrap_or(0);
        // The specification allows only unsigned byte, short and int.
        if !matches!(ty, 5121 | 5123 | 5125) {
            return Err(GltfError::Invalid("indices componentType"));
        }
        if ty != 5125 {
            let f = self.floats(index)?;
            self.charge_items::<u32>(f.data.len())?;
            return Ok(f.data.iter().map(|v| *v as u32).collect());
        }
        let count = a
            .get("count")
            .and_then(JsonValue::as_usize)
            .ok_or(GltfError::Missing("accessor.count"))?;
        self.charge_items::<u32>(count)?;
        let view = a
            .get("bufferView")
            .and_then(JsonValue::as_usize)
            .ok_or(GltfError::Missing("accessor.bufferView"))?;
        let (bytes, stride) = self.view(view)?;
        let offset = a
            .get("byteOffset")
            .and_then(JsonValue::as_usize)
            .unwrap_or(0);
        let stride = if stride == 0 { 4 } else { stride };
        // The whole range is checked before anything is reserved, so
        // `count` is bounded by the view's size.
        if count > 0 {
            let last = (count - 1)
                .checked_mul(stride)
                .and_then(|v| v.checked_add(offset))
                .and_then(|v| v.checked_add(4))
                .ok_or(GltfError::Invalid("index range"))?;
            if last > bytes.len() {
                return Err(GltfError::Invalid("index range"));
            }
        }
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let at = i
                .checked_mul(stride)
                .and_then(|v| v.checked_add(offset))
                .ok_or(GltfError::Invalid("index range"))?;
            let s = bytes_at::<4>(bytes, at).ok_or(GltfError::Invalid("index range"))?;
            out.push(u32::from_le_bytes(s));
        }
        Ok(out)
    }

    fn images(
        &self,
        scene: &mut Scene,
        resolve: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) -> Result<Vec<ImageId>, GltfError> {
        let mut out = Vec::new();
        for img in self.array("images") {
            let bytes: Cow<'_, [u8]> = if let Some(view) =
                img.get("bufferView").and_then(JsonValue::as_usize)
            {
                Cow::Borrowed(self.view(view)?.0)
            } else {
                let uri = img
                    .get("uri")
                    .and_then(JsonValue::as_str)
                    .ok_or(GltfError::Missing("image.uri"))?;
                Cow::Owned(match data_uri(uri) {
                    Some(r) => r?,
                    None => resolve(uri).ok_or_else(|| GltfError::MissingResource(uri.into()))?,
                })
            };
            // Each image fits in what is left of the budget (RGBA8), so
            // many images cannot add up past it either.
            let left = (self.budget.get() / 4) as u64;
            if left == 0 {
                return Err(GltfError::TooLarge);
            }
            let limits = DecodeLimits {
                max_width: 8192,
                max_height: 8192,
                max_pixels: (8192 * 8192).min(left),
            };
            let decoded = iron_engine_core::image::decode(&bytes, &limits).map_err(|e| {
                if (8192 * 8192) > left
                    && matches!(e, iron_engine_core::image::ImageError::TooLarge)
                {
                    GltfError::TooLarge
                } else {
                    GltfError::Image(e)
                }
            })?;
            self.charge(decoded.pixels.len())?;
            let image = Image::new(decoded.width, decoded.height, decoded.pixels)
                .map_err(|_| GltfError::Invalid("image size"))?;
            out.push(scene.add_image(image));
        }
        Ok(out)
    }

    /// The texture a material slot uses. A slot whose texture or image is
    /// not in the file's lists draws without it, and is warned.
    fn texture(
        &self,
        info: Option<&JsonValue>,
        images: &[ImageId],
        material: usize,
        slot: &str,
    ) -> Option<TextureRef> {
        let info = info?;
        let found = info
            .get("index")
            .and_then(JsonValue::as_usize)
            .and_then(|i| self.array("textures").get(i))
            .and_then(|t| Some((t, *images.get(t.get("source")?.as_usize()?)?)));
        let Some((t, image)) = found else {
            self.warn(GltfWarningKind::TextureIndex, || {
                format!("materials[{material}].{slot}")
            });
            return None;
        };
        let mut sampler = Sampler::default();
        if let Some(s) = t
            .get("sampler")
            .and_then(JsonValue::as_usize)
            .and_then(|i| self.array("samplers").get(i))
        {
            let wrap = |key| match s.get(key).and_then(JsonValue::as_usize) {
                Some(33071) => Wrap::ClampToEdge,
                Some(33648) => Wrap::MirroredRepeat,
                _ => Wrap::Repeat,
            };
            sampler.wrap_u = wrap("wrapS");
            sampler.wrap_v = wrap("wrapT");
            sampler.mag = match s.get("magFilter").and_then(JsonValue::as_usize) {
                Some(9728) => Filter::Nearest,
                _ => Filter::Linear,
            };
            sampler.min = match s.get("minFilter").and_then(JsonValue::as_usize) {
                Some(9728 | 9984 | 9986) => Filter::Nearest,
                _ => Filter::Linear,
            };
        }
        let tex_coord = match info.get("texCoord").and_then(JsonValue::as_usize) {
            None | Some(0) => 0,
            Some(1) => 1,
            Some(_) => {
                self.unsupported_tex_coords
                    .set(self.unsupported_tex_coords.get() + 1);
                self.warn(GltfWarningKind::TexCoordSet, || {
                    format!("materials[{material}].{slot}")
                });
                0
            }
        };
        Some(TextureRef {
            image,
            sampler,
            tex_coord,
        })
    }

    fn materials(&self, scene: &mut Scene, images: &[ImageId]) -> Vec<MaterialId> {
        let mut out = Vec::new();
        for (mi, m) in self.array("materials").iter().enumerate() {
            let pbr = m.get("pbrMetallicRoughness");
            let factor = |key: &str| pbr.and_then(|p| p.get(key)).and_then(JsonValue::as_f32);
            let base = pbr
                .and_then(|p| p.get("baseColorFactor"))
                .and_then(JsonValue::f32s::<4>)
                .unwrap_or([1.0; 4]);
            let alpha_mode = match m.get("alphaMode").and_then(JsonValue::as_str) {
                Some("MASK") => AlphaMode::Mask {
                    cutoff: m
                        .get("alphaCutoff")
                        .and_then(JsonValue::as_f32)
                        .unwrap_or(0.5),
                },
                Some("BLEND") => AlphaMode::Blend,
                _ => AlphaMode::Opaque,
            };
            let emissive_strength = m
                .get("extensions")
                .and_then(|e| e.get("KHR_materials_emissive_strength"))
                .and_then(|e| e.get("emissiveStrength"))
                .and_then(JsonValue::as_f32)
                .unwrap_or(1.0);
            let emissive = m
                .get("emissiveFactor")
                .and_then(JsonValue::f32s::<3>)
                .unwrap_or([0.0; 3])
                .map(|c| c * emissive_strength);
            let normal = m.get("normalTexture");
            let occlusion = m.get("occlusionTexture");
            let material = Material {
                base_color: LinearRgba::new(base[0], base[1], base[2], base[3]),
                metallic: factor("metallicFactor").unwrap_or(1.0),
                roughness: factor("roughnessFactor").unwrap_or(1.0),
                emissive,
                alpha_mode,
                double_sided: m
                    .get("doubleSided")
                    .and_then(JsonValue::as_bool)
                    .unwrap_or(false),
                base_color_texture: self.texture(
                    pbr.and_then(|p| p.get("baseColorTexture")),
                    images,
                    mi,
                    "baseColorTexture",
                ),
                metallic_roughness_texture: self.texture(
                    pbr.and_then(|p| p.get("metallicRoughnessTexture")),
                    images,
                    mi,
                    "metallicRoughnessTexture",
                ),
                normal_texture: self.texture(normal, images, mi, "normalTexture"),
                normal_scale: normal
                    .and_then(|n| n.get("scale"))
                    .and_then(JsonValue::as_f32)
                    .unwrap_or(1.0),
                occlusion_texture: self.texture(occlusion, images, mi, "occlusionTexture"),
                occlusion_strength: occlusion
                    .and_then(|n| n.get("strength"))
                    .and_then(JsonValue::as_f32)
                    .unwrap_or(1.0),
                emissive_texture: self.texture(
                    m.get("emissiveTexture"),
                    images,
                    mi,
                    "emissiveTexture",
                ),
            };
            out.push(scene.add_material(material));
        }
        out
    }

    /// One mesh per triangle primitive: `(mesh, material)` per glTF mesh.
    fn meshes(
        &self,
        scene: &mut Scene,
        materials: &[MaterialId],
        import: &mut GltfImport,
    ) -> Result<Vec<Vec<(MeshId, MaterialId)>>, GltfError> {
        let mut default_material = None;
        let mut out = Vec::new();
        for (mi, m) in self.array("meshes").iter().enumerate() {
            let mut prims = Vec::new();
            for (pi, p) in m
                .get("primitives")
                .map_or(&[][..], JsonValue::items)
                .iter()
                .enumerate()
            {
                // An attribute whose type or count does not fit the
                // positions is dropped, with a warning.
                let fitting =
                    |name: &str, n: usize, len: usize| -> Result<Option<Rc<Floats>>, GltfError> {
                        let Some(i) = p
                            .get("attributes")
                            .and_then(|a| a.get(name))
                            .and_then(JsonValue::as_usize)
                        else {
                            return Ok(None);
                        };
                        let f = self.floats(i)?;
                        if f.n == n && f.data.len() == len {
                            return Ok(Some(f));
                        }
                        self.warn(GltfWarningKind::AttributeCount, || {
                            format!("meshes[{mi}].primitives[{pi}].{name}")
                        });
                        Ok(None)
                    };
                if p.get("mode").and_then(JsonValue::as_usize).unwrap_or(4) != 4 {
                    import.skipped_primitives += 1;
                    continue;
                }
                let attrs = p
                    .get("attributes")
                    .ok_or(GltfError::Missing("primitive.attributes"))?;
                let pos_index = attrs
                    .get("POSITION")
                    .and_then(JsonValue::as_usize)
                    .ok_or(GltfError::Missing("POSITION"))?;
                let pos = self.floats(pos_index)?;
                if pos.n != 3 {
                    return Err(GltfError::Invalid("POSITION type"));
                }
                let pos = &pos.data;
                let count = pos.len() / 3;
                let normals = fitting("NORMAL", 3, pos.len())?;
                let uvs = fitting("TEXCOORD_0", 2, count * 2)?;
                let uv1 = fitting("TEXCOORD_1", 2, count * 2)?;
                let mut uv1: Option<Vec<[f32; 2]>> = match uv1 {
                    Some(t) => {
                        self.charge_items::<[f32; 2]>(count)?;
                        Some(t.data.as_chunks::<2>().0.to_vec())
                    }
                    None => None,
                };
                let skin = match (
                    attrs.get("JOINTS_0").and_then(JsonValue::as_usize),
                    attrs.get("WEIGHTS_0").and_then(JsonValue::as_usize),
                ) {
                    (Some(j), Some(w)) => {
                        let joints = self.floats(j)?;
                        let weights = self.floats(w)?;
                        if joints.n != 4
                            || weights.n != 4
                            || joints.data.len() != count * 4
                            || weights.data.len() != count * 4
                        {
                            return Err(GltfError::Invalid("JOINTS_0 or WEIGHTS_0"));
                        }
                        self.charge_items::<SkinVertex>(count)?;
                        Some(
                            joints
                                .data
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .zip(weights.data.as_chunks::<4>().0)
                                .map(|(j, w)| SkinVertex {
                                    joints: j.map(|v| v.clamp(0.0, f32::from(u16::MAX)) as u16),
                                    weights: *w,
                                })
                                .collect::<Vec<_>>(),
                        )
                    }
                    _ => None,
                };
                let indices = match p.get("indices").and_then(JsonValue::as_usize) {
                    Some(i) => self.indices(i)?,
                    None => {
                        self.charge_items::<u32>(count)?;
                        (0..u32::try_from(count).map_err(|_| GltfError::Invalid("count"))?)
                            .collect()
                    }
                };
                let at =
                    |v: &[f32], i: usize, k: usize| v.get(i * k..i * k + k).map(<[f32]>::to_vec);
                self.charge_items::<Vertex>(count)?;
                let mut vertices: Vec<Vertex> = (0..count)
                    .map(|i| Vertex {
                        position: at(pos, i, 3)
                            .and_then(|v| v.try_into().ok())
                            .unwrap_or([0.0; 3]),
                        normal: normals
                            .as_ref()
                            .and_then(|n| at(&n.data, i, 3))
                            .and_then(|v| v.try_into().ok())
                            .unwrap_or([0.0; 3]),
                        uv: uvs
                            .as_ref()
                            .and_then(|t| at(&t.data, i, 2))
                            .and_then(|v| v.try_into().ok())
                            .unwrap_or([0.0; 2]),
                    })
                    .collect();
                let mut indices = indices;
                let mut skin = skin;
                if normals.is_none() {
                    // Flat normals: one vertex per triangle corner (the
                    // joint weights follow their vertices).
                    self.charge_items::<Vertex>(indices.len())?;
                    self.charge_items::<u32>(indices.len())?;
                    if skin.is_some() {
                        self.charge_items::<SkinVertex>(indices.len())?;
                    }
                    let mut flat = Vec::with_capacity(indices.len());
                    let mut flat_skin = Vec::new();
                    if let Some(sk) = &skin {
                        for i in &indices {
                            flat_skin.push(sk.get(*i as usize).copied().unwrap_or_default());
                        }
                    }
                    if let Some(uv) = &uv1 {
                        self.charge_items::<[f32; 2]>(indices.len())?;
                        let flat_uv1 = indices
                            .iter()
                            .map(|i| uv.get(*i as usize).copied().unwrap_or_default())
                            .collect();
                        uv1 = Some(flat_uv1);
                    }
                    for t in indices.as_chunks::<3>().0 {
                        let corners: Option<Vec<Vertex>> = t
                            .iter()
                            .map(|i| vertices.get(*i as usize).copied())
                            .collect();
                        let Some([c0, c1, c2]) =
                            corners.and_then(|c| <[Vertex; 3]>::try_from(c).ok())
                        else {
                            return Err(GltfError::Mesh(MeshError::IndexOutOfRange));
                        };
                        let p = |v: &Vertex| Vec3::from_array(v.position);
                        let n = (p(&c1) - p(&c0)).cross(p(&c2) - p(&c0)).normalize();
                        let c = [c0, c1, c2];
                        for mut v in c {
                            v.normal = n.to_array();
                            flat.push(v);
                        }
                    }
                    indices = (0..u32::try_from(flat.len()).unwrap_or(0)).collect();
                    vertices = flat;
                    if skin.is_some() {
                        skin = Some(flat_skin);
                    }
                }
                let mut mesh = Mesh::new(vertices, indices).map_err(GltfError::Mesh)?;
                if let Some(skin) = skin {
                    mesh = mesh.with_skin(skin).map_err(GltfError::Mesh)?;
                }
                if let Some(uv1) = uv1 {
                    mesh = mesh.with_uv1(uv1).map_err(GltfError::Mesh)?;
                }
                let mesh_id = scene.add_mesh(mesh);
                import.meshes.push(mesh_id);
                let material = match p.get("material").and_then(JsonValue::as_usize) {
                    Some(i) => *materials
                        .get(i)
                        .ok_or(GltfError::Invalid("material index"))?,
                    None => *default_material.get_or_insert_with(|| {
                        // The glTF default material: white, metal 1, rough 1.
                        scene.add_material(
                            Material::default().with_metallic(1.0).with_roughness(1.0),
                        )
                    }),
                };
                prims.push((mesh_id, material));
            }
            out.push(prims);
        }
        Ok(out)
    }

    fn lights(&self) -> Vec<Light> {
        let defs = self
            .doc
            .get("extensions")
            .and_then(|e| e.get("KHR_lights_punctual"))
            .and_then(|l| l.get("lights"))
            .map_or(&[][..], JsonValue::items);
        defs.iter()
            .map(|l| {
                let color = l
                    .get("color")
                    .and_then(JsonValue::f32s::<3>)
                    .unwrap_or([1.0; 3]);
                let intensity = l
                    .get("intensity")
                    .and_then(JsonValue::as_f32)
                    .unwrap_or(1.0);
                let range = l.get("range").and_then(JsonValue::as_f32).unwrap_or(0.0);
                let kind = match l.get("type").and_then(JsonValue::as_str) {
                    Some("point") => LightKind::Point { range },
                    Some("spot") => {
                        let spot = l.get("spot");
                        LightKind::Spot {
                            range,
                            inner_angle: spot
                                .and_then(|s| s.get("innerConeAngle"))
                                .and_then(JsonValue::as_f32)
                                .unwrap_or(0.0),
                            outer_angle: spot
                                .and_then(|s| s.get("outerConeAngle"))
                                .and_then(JsonValue::as_f32)
                                .unwrap_or(std::f32::consts::FRAC_PI_4),
                        }
                    }
                    _ => LightKind::Directional,
                };
                Light {
                    kind,
                    color,
                    intensity,
                    cast_shadows: false,
                }
            })
            .collect()
    }

    fn transform(n: &JsonValue) -> Transform {
        if let Some(m) = n.get("matrix").and_then(JsonValue::f32s::<16>) {
            let (t, r, s) = Mat4::from_cols_array(m).to_trs();
            return Transform {
                translation: t,
                rotation: r,
                scale: s,
            };
        }
        let t = n
            .get("translation")
            .and_then(JsonValue::f32s::<3>)
            .unwrap_or([0.0; 3]);
        let r = n
            .get("rotation")
            .and_then(JsonValue::f32s::<4>)
            .unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let s = n
            .get("scale")
            .and_then(JsonValue::f32s::<3>)
            .unwrap_or([1.0; 3]);
        Transform {
            translation: Vec3::from_array(t),
            rotation: Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize(),
            scale: Vec3::from_array(s),
        }
    }

    fn run(
        mut self,
        scene: &mut Scene,
        parent: Option<NodeId>,
        resolve: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) -> Result<GltfReport, GltfError> {
        let version = self
            .doc
            .get("asset")
            .and_then(|a| a.get("version"))
            .and_then(JsonValue::as_str)
            .ok_or(GltfError::Missing("asset.version"))?;
        if !version.starts_with("2.") {
            return Err(GltfError::Unsupported("glTF version other than 2.x"));
        }
        if let Some(required) = self.doc.get("extensionsRequired") {
            for ext in required.items() {
                if !ext.as_str().is_some_and(is_supported_extension) {
                    return Err(GltfError::Unsupported("required extension"));
                }
            }
        }
        // Used but not required: the file still loads; what the extension
        // adds is ignored.
        for ext in self
            .doc
            .get("extensionsUsed")
            .map_or(&[][..], JsonValue::items)
        {
            if let Some(name) = ext.as_str().filter(|n| !is_supported_extension(n)) {
                self.warn(GltfWarningKind::UnsupportedExtension, || name.to_owned());
            }
        }
        self.load_buffers(resolve)?;
        let mut import = GltfImport::default();
        let images = self.images(scene, resolve)?;
        let materials = self.materials(scene, &images);
        let meshes = self.meshes(scene, &materials, &mut import)?;
        let lights = self.lights();
        import.images = images;
        import.materials = materials;
        import.unsupported_tex_coords = self.unsupported_tex_coords.get();

        let nodes = self.array("nodes");
        import.nodes = vec![None; nodes.len()];
        let default_scene = self.doc.get("scene").and_then(JsonValue::as_usize);
        if let Some(s) = default_scene.filter(|s| *s >= self.array("scenes").len()) {
            self.warn(GltfWarningKind::SceneIndex, || format!("scene {s}"));
        }
        let roots: Vec<usize> = match default_scene
            .or_else(|| (!self.array("scenes").is_empty()).then_some(0))
            .and_then(|s| self.array("scenes").get(s))
        {
            Some(s) => s
                .get("nodes")
                .map_or(&[][..], JsonValue::items)
                .iter()
                .filter_map(JsonValue::as_usize)
                .collect(),
            // No scene: every node that is nobody's child.
            None => {
                let mut child = vec![false; nodes.len()];
                for n in nodes {
                    for c in n.get("children").map_or(&[][..], JsonValue::items) {
                        if let Some(slot) = c.as_usize().and_then(|i| child.get_mut(i)) {
                            *slot = true;
                        }
                    }
                }
                (0..nodes.len())
                    .filter(|i| !child.get(*i).copied().unwrap_or(true))
                    .collect()
            }
        };
        // Depth-first, guarding against cycles and shared children.
        let mut stack: Vec<(usize, Option<NodeId>, usize)> =
            roots.iter().rev().map(|r| (*r, parent, 1)).collect();
        // Nodes created so far, against `MAX_NODES` and the budget.
        let mut created = 0usize;
        while let Some((index, under, depth)) = stack.pop() {
            if depth > MAX_NODE_DEPTH {
                return Err(GltfError::TooDeep);
            }
            let n = nodes.get(index).ok_or(GltfError::Invalid("node index"))?;
            if import.nodes.get(index).is_some_and(Option::is_some) {
                return Err(GltfError::Invalid(
                    "node used twice (cycle or shared child)",
                ));
            }
            let name = n.get("name").and_then(JsonValue::as_str).unwrap_or("");
            let mut node = Node::new(name).with_transform(Self::transform(n));
            if let Some(light) = n
                .get("extensions")
                .and_then(|e| e.get("KHR_lights_punctual"))
                .and_then(|l| l.get("light"))
                .and_then(JsonValue::as_usize)
                .and_then(|i| lights.get(i))
            {
                node = node.with_light(*light);
                import.lights += 1;
            }
            let prims = match n.get("mesh").and_then(JsonValue::as_usize) {
                Some(m) => meshes
                    .get(m)
                    .ok_or(GltfError::Invalid("mesh index"))?
                    .as_slice(),
                None => &[],
            };
            if let [(mesh, material)] = prims {
                node = node.with_mesh(*mesh, *material);
            }
            // The node and, for several primitives, one child each.
            let made = 1 + if prims.len() > 1 { prims.len() } else { 0 };
            created = created.saturating_add(made);
            if created > MAX_NODES {
                return Err(GltfError::TooManyNodes);
            }
            self.charge(made * NODE_COST)?;
            let id = match under {
                Some(p) => scene
                    .add_child(p, node)
                    .ok_or(GltfError::Invalid("parent"))?,
                None => scene.add(node),
            };
            if prims.len() > 1 {
                for (k, (mesh, material)) in prims.iter().enumerate() {
                    scene.add_child(
                        id,
                        Node::new(format!("{name}#{k}")).with_mesh(*mesh, *material),
                    );
                }
            }
            if under == parent {
                import.roots.push(id);
            }
            if let Some(slot) = import.nodes.get_mut(index) {
                *slot = Some(id);
            }
            for c in n
                .get("children")
                .map_or(&[][..], JsonValue::items)
                .iter()
                .rev()
            {
                let c = c.as_usize().ok_or(GltfError::Invalid("child index"))?;
                stack.push((c, Some(id), depth + 1));
            }
        }
        self.skins(scene, &import.nodes)?;
        import.animations = self.animations(&import.nodes)?;
        let (warnings, dropped_warnings) = self.warnings.take();
        Ok(GltfReport {
            import,
            warnings,
            dropped_warnings,
        })
    }

    /// The skins, attached to the nodes (and their per-primitive children)
    /// that use them. A skin whose joints are not all in the loaded scene
    /// is skipped: those meshes draw unskinned.
    fn skins(&self, scene: &mut Scene, nodes: &[Option<NodeId>]) -> Result<(), GltfError> {
        let mut ids = Vec::new();
        for sk in self.array("skins") {
            let joints: Option<Vec<NodeId>> = sk
                .get("joints")
                .map_or(&[][..], JsonValue::items)
                .iter()
                .map(|j| j.as_usize().and_then(|i| nodes.get(i).copied().flatten()))
                .collect();
            let Some(joints) = joints.filter(|j| !j.is_empty()) else {
                ids.push(None);
                continue;
            };
            let inverse_bind = match sk.get("inverseBindMatrices").and_then(JsonValue::as_usize) {
                Some(a) => {
                    let m = self.floats(a)?;
                    if m.n != 16
                        || m.data.len() != joints.len() * 16
                        || m.data.iter().any(|v| !v.is_finite())
                    {
                        return Err(GltfError::Invalid("inverseBindMatrices"));
                    }
                    self.charge_items::<Mat4>(joints.len())?;
                    m.data
                        .as_chunks::<16>()
                        .0
                        .iter()
                        .map(|c| Mat4::from_cols_array(*c))
                        .collect()
                }
                None => vec![Mat4::IDENTITY; joints.len()],
            };
            let count = joints.len();
            ids.push(Some((
                scene.add_skin(Skin {
                    joints,
                    inverse_bind,
                }),
                count,
            )));
        }
        // The nodes that come from the file, to tell them from the children
        // made for extra primitives: one lookup per child, not a scan.
        let from_file: HashSet<NodeId> = nodes.iter().flatten().copied().collect();
        // The highest joint index of each mesh, computed once per mesh.
        let mut max_joints: HashMap<MeshId, Option<u16>> = HashMap::new();
        for (i, n) in self.array("nodes").iter().enumerate() {
            let (Some((skin, joint_count)), Some(Some(id))) = (
                n.get("skin")
                    .and_then(JsonValue::as_usize)
                    .and_then(|s| ids.get(s).copied().flatten()),
                nodes.get(i),
            ) else {
                continue;
            };
            let id = *id;
            // A mesh with several primitives hangs them as children.
            let mut skinned = vec![id];
            for c in scene.children(id) {
                if !from_file.contains(c) && scene.node(*c).is_some_and(|n| n.mesh().is_some()) {
                    skinned.push(*c);
                }
            }
            for node in skinned {
                // A vertex on a joint the skin does not have would read
                // another draw's matrices on the GPU.
                let past = scene.node(node).and_then(Node::mesh).is_some_and(|id| {
                    let highest = *max_joints.entry(id).or_insert_with(|| {
                        scene
                            .mesh(id)
                            .filter(|m| m.skin().is_some())
                            .map(|m| m.max_joint())
                    });
                    highest.is_some_and(|h| usize::from(h) >= joint_count)
                });
                if past {
                    return Err(GltfError::Invalid("JOINTS_0 index past the skin's joints"));
                }
                scene.update(node, |n| n.set_skin(Some(skin)));
            }
        }
        Ok(())
    }

    fn animations(&self, nodes: &[Option<NodeId>]) -> Result<Vec<AnimationClip>, GltfError> {
        let mut out = Vec::new();
        for (ai, a) in self.array("animations").iter().enumerate() {
            let samplers = a.get("samplers").map_or(&[][..], JsonValue::items);
            let mut tracks = Vec::new();
            for (ci, ch) in a
                .get("channels")
                .map_or(&[][..], JsonValue::items)
                .iter()
                .enumerate()
            {
                let target = ch
                    .get("target")
                    .ok_or(GltfError::Missing("channel.target"))?;
                let path = target.get("path").and_then(JsonValue::as_str).unwrap_or("");
                // A channel on a node outside the loaded scene, or on
                // morph weights, has nothing to move.
                let Some(node) = target
                    .get("node")
                    .and_then(JsonValue::as_usize)
                    .and_then(|i| nodes.get(i).copied().flatten())
                else {
                    self.warn(GltfWarningKind::AnimationChannel, || {
                        format!(
                            "animations[{ai}].channels[{ci}]: no node to move in the loaded scene"
                        )
                    });
                    continue;
                };
                let sampler = ch
                    .get("sampler")
                    .and_then(JsonValue::as_usize)
                    .and_then(|i| samplers.get(i))
                    .ok_or(GltfError::Invalid("channel.sampler"))?;
                let input = sampler
                    .get("input")
                    .and_then(JsonValue::as_usize)
                    .ok_or(GltfError::Missing("sampler.input"))?;
                let output = sampler
                    .get("output")
                    .and_then(JsonValue::as_usize)
                    .ok_or(GltfError::Missing("sampler.output"))?;
                let interpolation = match sampler.get("interpolation").and_then(JsonValue::as_str) {
                    Some("STEP") => Interpolation::Step,
                    Some("CUBICSPLINE") => Interpolation::CubicSpline,
                    _ => Interpolation::Linear,
                };
                if !matches!(path, "translation" | "rotation" | "scale") {
                    // Morph weights (and any other path): not animated.
                    self.warn(GltfWarningKind::AnimationChannel, || {
                        format!("animations[{ai}].channels[{ci}]: path {path:?} is not animated")
                    });
                    continue;
                }
                let times = self.floats(input)?;
                // A times accessor that is not scalar, or a time that is not
                // a number, is a broken file. Times that are out of order or
                // equal make only this track invalid: it is dropped with a
                // warning below (`Track::validate`).
                if times.n != 1 || times.data.iter().any(|t| !t.is_finite()) {
                    return Err(GltfError::Invalid("animation times"));
                }
                let output = self.floats(output)?;
                let (values, k) = (&output.data, output.n);
                if values.iter().any(|v| !v.is_finite()) {
                    return Err(GltfError::Invalid("animation output values"));
                }
                // The track keeps its own copy of the keyframes.
                self.charge_items::<f32>(times.data.len() + values.len())?;
                let times = times.data.clone();
                let vec3s = || -> Result<Vec<Vec3>, GltfError> {
                    if k != 3 {
                        return Err(GltfError::Invalid("animation output type"));
                    }
                    Ok(values
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|c| Vec3::from_array(*c))
                        .collect())
                };
                let values = match path {
                    "translation" => TrackValues::Translation(vec3s()?),
                    "scale" => TrackValues::Scale(vec3s()?),
                    "rotation" => {
                        if k != 4 {
                            return Err(GltfError::Invalid("animation output type"));
                        }
                        TrackValues::Rotation(
                            values
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .map(|[x, y, z, w]| Quat::from_xyzw(*x, *y, *z, *w))
                                .collect(),
                        )
                    }
                    _ => continue,
                };
                // A track that fails `Track::validate` (times out of order,
                // equal or not finite, or values that do not match the times)
                // is dropped and reported; the rest of the file still loads.
                let track = Track {
                    node,
                    times,
                    values,
                    interpolation,
                };
                match track.validate() {
                    Ok(()) => tracks.push(track),
                    Err(why) => self.warn(GltfWarningKind::AnimationTrack, || {
                        format!("animations[{ai}].channels[{ci}]: {why}; the track is dropped")
                    }),
                }
            }
            let name = a.get("name").and_then(JsonValue::as_str).unwrap_or("");
            // Every track was validated above, so this cannot fail.
            let clip = AnimationClip::new(name, tracks)
                .map_err(|_| GltfError::Invalid("animation track"))?;
            out.push(clip);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Result<JsonValue, GltfError> {
        parse_json(r#"{"accessors":[{"componentType":5126,"count":10,"type":"SCALAR"}]}"#)
            .map_err(GltfError::Json)
    }

    #[test]
    fn an_accessor_is_decoded_and_charged_once() -> Result<(), GltfError> {
        let doc = doc()?;
        let loader = Loader::new(&doc, None, 1000);
        let first = loader.floats(0)?;
        assert_eq!(loader.budget.get(), 1000 - 40);
        let again = loader.floats(0)?;
        assert!(Rc::ptr_eq(&first, &again), "the same decoded data");
        assert_eq!(loader.budget.get(), 1000 - 40, "charged once");
        Ok(())
    }

    #[test]
    fn past_the_budget_is_too_large() -> Result<(), GltfError> {
        let doc = doc()?;
        let loader = Loader::new(&doc, None, 39);
        assert!(matches!(loader.floats(0), Err(GltfError::TooLarge)));
        Ok(())
    }
}
