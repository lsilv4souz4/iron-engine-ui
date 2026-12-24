//! Geometry: [`Mesh`] (the Three.js `BufferGeometry`) and ready-made shapes.

use crate::math::{Aabb, Vec3};
use crate::ray::Ray;

/// One vertex as the GPU reads it.
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Vertex {
    /// Position.
    pub position: [f32; 3],
    /// Unit normal.
    pub normal: [f32; 3],
    /// Texture coordinate (0,0 top left, the glTF convention).
    pub uv: [f32; 2],
}

/// Which joints move a vertex, and how much (glTF `JOINTS_0` and
/// `WEIGHTS_0`).
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct SkinVertex {
    /// Up to four joint indices, into the skin's joint list.
    pub joints: [u16; 4],
    /// Their weights, summing to 1.
    pub weights: [f32; 4],
}

/// Triangles: vertices and a triangle list of indices.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mesh {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    bounds: Option<Aabb>,
    skin: Option<Vec<SkinVertex>>,
    /// A second set of texture coordinates (glTF `TEXCOORD_1`).
    uv1: Option<Vec<[f32; 2]>>,
}

/// Why a mesh was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MeshError {
    /// Index count not a multiple of 3.
    NotTriangles,
    /// An index past the vertex count.
    IndexOutOfRange,
    /// A position or normal is NaN or infinite.
    NotFinite,
}

impl std::fmt::Display for MeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotTriangles => "index count is not a multiple of 3",
            Self::IndexOutOfRange => "index past the vertex count",
            Self::NotFinite => "non-finite vertex data",
        })
    }
}

impl std::error::Error for MeshError {}

/// `value` when finite, otherwise zero: the size of a degenerate shape.
fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

impl Mesh {
    /// A mesh from vertices and triangle indices (checked).
    pub fn new(vertices: Vec<Vertex>, indices: Vec<u32>) -> Result<Self, MeshError> {
        if !indices.len().is_multiple_of(3) {
            return Err(MeshError::NotTriangles);
        }
        let n = vertices.len();
        if indices.iter().any(|i| *i as usize >= n) {
            return Err(MeshError::IndexOutOfRange);
        }
        if vertices.iter().any(|v| {
            v.position
                .iter()
                .chain(v.normal.iter())
                .chain(v.uv.iter())
                .any(|c| !c.is_finite())
        }) {
            return Err(MeshError::NotFinite);
        }
        let bounds = Aabb::from_points(vertices.iter().map(|v| Vec3::from_array(v.position)));
        Ok(Self {
            vertices,
            indices,
            bounds,
            skin: None,
            uv1: None,
        })
    }

    /// Adds a second set of texture coordinates, one per vertex (the glTF
    /// `TEXCOORD_1`), read by textures whose
    /// [`tex_coord`](crate::TextureRef::tex_coord) is 1 (often baked
    /// occlusion or light maps).
    pub fn with_uv1(mut self, uv1: Vec<[f32; 2]>) -> Result<Self, MeshError> {
        if uv1.len() != self.vertices.len() {
            return Err(MeshError::IndexOutOfRange);
        }
        if uv1.iter().flatten().any(|c| !c.is_finite()) {
            return Err(MeshError::NotFinite);
        }
        self.uv1 = Some(uv1);
        Ok(self)
    }

    /// The second set of texture coordinates, when the mesh has one.
    pub fn uv1(&self) -> Option<&[[f32; 2]]> {
        self.uv1.as_deref()
    }

    /// Adds joint weights, one per vertex, so a [`Skin`](crate::Skin) can
    /// bend the mesh. Weights are normalized to sum to 1 (a vertex with no
    /// weight follows joint 0), and a joint with weight 0 is set to joint 0
    /// (it moves nothing, so its index must not matter).
    pub fn with_skin(mut self, skin: Vec<SkinVertex>) -> Result<Self, MeshError> {
        if skin.len() != self.vertices.len() {
            return Err(MeshError::IndexOutOfRange);
        }
        if skin
            .iter()
            .any(|s| s.weights.iter().any(|w| !w.is_finite()))
        {
            return Err(MeshError::NotFinite);
        }
        let skin = skin
            .into_iter()
            .map(|mut s| {
                let sum: f32 = s.weights.iter().map(|w| w.max(0.0)).sum();
                s.weights = if sum > 0.0 {
                    s.weights.map(|w| w.max(0.0) / sum)
                } else {
                    [1.0, 0.0, 0.0, 0.0]
                };
                for (j, w) in s.joints.iter_mut().zip(s.weights) {
                    if w == 0.0 {
                        *j = 0;
                    }
                }
                s
            })
            .collect();
        self.skin = Some(skin);
        Ok(self)
    }

    /// The highest joint index a skinned vertex uses (0 without a skin).
    /// A [`Skin`](crate::Skin) for this mesh needs more joints than that.
    pub fn max_joint(&self) -> u16 {
        self.skin
            .iter()
            .flatten()
            .flat_map(|s| s.joints)
            .max()
            .unwrap_or(0)
    }

    /// The joint weights, for a skinned mesh.
    pub fn skin(&self) -> Option<&[SkinVertex]> {
        self.skin.as_deref()
    }

    /// The vertices.
    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }

    /// The triangle indices.
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// Local box around every vertex.
    pub fn bounds(&self) -> Option<Aabb> {
        self.bounds
    }

    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Nearest triangle hit by a ray in the mesh's local space.
    pub fn raycast(&self, ray: &Ray) -> Option<f32> {
        if let Some(b) = self.bounds {
            ray.intersect_aabb(&b)?;
        }
        let p = |i: u32| {
            self.vertices
                .get(i as usize)
                .map(|v| Vec3::from_array(v.position))
        };
        self.indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|[a, b, c]| ray.intersect_triangle(p(*a)?, p(*b)?, p(*c)?).map(|h| h.t))
            .min_by(|a, b| a.total_cmp(b))
    }

    /// Nearest triangle hit by `ray` with the vertices moved to `positions`
    /// (one per vertex, in the ray's space: a skinned pose).
    pub(crate) fn raycast_positions(&self, ray: &Ray, positions: &[Vec3]) -> Option<f32> {
        let p = |i: u32| positions.get(i as usize).copied();
        self.indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|[a, b, c]| ray.intersect_triangle(p(*a)?, p(*b)?, p(*c)?).map(|h| h.t))
            .min_by(|a, b| a.total_cmp(b))
    }

    /// A box `size` wide per axis, centered at the origin, flat normals.
    /// A non-finite size component counts as zero.
    pub fn cuboid(size: Vec3) -> Self {
        let size = Vec3::new(
            finite_or_zero(size.x),
            finite_or_zero(size.y),
            finite_or_zero(size.z),
        );
        let h = size * 0.5;
        // (normal, right, up) per face, with right x up = normal, so the
        // corners below run counter-clockwise seen from outside.
        let faces = [
            (Vec3::X, -Vec3::Z, Vec3::Y),
            (-Vec3::X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, -Vec3::Z),
            (-Vec3::Y, Vec3::X, Vec3::Z),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (-Vec3::Z, -Vec3::X, Vec3::Y),
        ];
        let mut vertices = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);
        for (n, u, v) in faces {
            let base = u32::try_from(vertices.len()).unwrap_or(0);
            for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let p = (n + u * su + v * sv).mul_elem(h);
                vertices.push(Vertex {
                    position: p.to_array(),
                    normal: n.to_array(),
                    // glTF texture space: v grows downwards.
                    uv: [(su + 1.0) * 0.5, (1.0 - sv) * 0.5],
                });
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        Self::trusted(vertices, indices)
    }

    /// A UV sphere of `radius` with `segments` around and `rings` top to bottom.
    /// A non-finite radius counts as zero.
    pub fn sphere(radius: f32, segments: u32, rings: u32) -> Self {
        let radius = finite_or_zero(radius);
        let (segments, rings) = (segments.max(3), rings.max(2));
        let mut vertices = Vec::new();
        for r in 0..=rings {
            let v = r as f32 / rings as f32;
            let theta = v * std::f32::consts::PI;
            for s in 0..=segments {
                let u = s as f32 / segments as f32;
                let phi = u * std::f32::consts::TAU;
                let n = Vec3::new(
                    -phi.cos() * theta.sin(),
                    theta.cos(),
                    phi.sin() * theta.sin(),
                );
                vertices.push(Vertex {
                    position: (n * radius).to_array(),
                    normal: n.to_array(),
                    uv: [u, v],
                });
            }
        }
        let mut indices = Vec::new();
        let row = segments + 1;
        for r in 0..rings {
            for s in 0..segments {
                let a = r * row + s;
                let b = a + row;
                // The top row's first triangle and the bottom row's second
                // one have two corners on the pole: skip them.
                if r > 0 {
                    indices.extend_from_slice(&[a, b, a + 1]);
                }
                if r + 1 < rings {
                    indices.extend_from_slice(&[a + 1, b, b + 1]);
                }
            }
        }
        Self::trusted(vertices, indices)
    }

    /// A flat square `size` wide on the XZ plane, facing +Y.
    /// A non-finite size counts as zero.
    pub fn plane(size: f32) -> Self {
        let h = finite_or_zero(size) * 0.5;
        let vertices = [
            (-h, -h, 0.0, 0.0),
            (h, -h, 1.0, 0.0),
            (h, h, 1.0, 1.0),
            (-h, h, 0.0, 1.0),
        ]
        .map(|(x, z, u, v)| Vertex {
            position: [x, 0.0, z],
            normal: [0.0, 1.0, 0.0],
            uv: [u, v],
        })
        .to_vec();
        Self::trusted(vertices, vec![0, 3, 2, 0, 2, 1])
    }

    fn trusted(vertices: Vec<Vertex>, indices: Vec<u32>) -> Self {
        let bounds = Aabb::from_points(vertices.iter().map(|v| Vec3::from_array(v.position)));
        Self {
            vertices,
            indices,
            bounds,
            skin: None,
            uv1: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn positions_finite(mesh: &Mesh) -> bool {
        mesh.vertices()
            .iter()
            .all(|v| v.position.iter().all(|c| c.is_finite()))
    }

    #[test]
    fn sphere_with_nan_radius_has_finite_vertices() {
        let mesh = Mesh::sphere(f32::NAN, 8, 4);
        assert!(positions_finite(&mesh));
    }

    #[test]
    fn cuboid_with_nan_size_has_finite_vertices() {
        let mesh = Mesh::cuboid(Vec3::new(f32::NAN, 1.0, 1.0));
        assert!(positions_finite(&mesh));
    }

    #[test]
    fn plane_with_infinite_size_has_finite_vertices() {
        let mesh = Mesh::plane(f32::INFINITY);
        assert!(positions_finite(&mesh));
    }
}
