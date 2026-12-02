//! The scene graph (the Three.js `Scene` / `Object3D` tree).
//!
//! A [`Scene`] owns [`Node`]s in an arena and hands out [`NodeId`]s. Each
//! node has a local [`Transform`] relative to its parent; its world matrix
//! is the product of the transforms up to the root. Every change bumps
//! [`Scene::revision`], so a renderer draws again only when something
//! changed (zero work at rest).

use crate::light::Light;
use crate::material::Material;
use crate::math::{Aabb, Mat4, Quat, Vec3};
use crate::mesh::Mesh;
use crate::ray::Ray;
use crate::texture::{Image, ImageId};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Names a [`Mesh`] added with [`Scene::add_mesh`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeshId(u32);

impl MeshId {
    /// Index in the scene's mesh list.
    pub fn index(self) -> u32 {
        self.0
    }
}

/// Names a [`Material`] added with [`Scene::add_material`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaterialId(u32);

impl MaterialId {
    /// Index in the scene's material list.
    pub fn index(self) -> u32 {
        self.0
    }
}

/// Names a [`Skin`] added with [`Scene::add_skin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SkinId(u32);

/// A skeleton (a glTF `skin`): the joint nodes and, for each, the inverse
/// of its world matrix in the pose the mesh was modeled in.
#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    /// The joints; a skinned vertex's joint indices point here.
    pub joints: Vec<NodeId>,
    /// One per joint (identity when the file gives none).
    pub inverse_bind: Vec<Mat4>,
}

/// Light from a sky around the scene (image-based lighting with a
/// three-color gradient: no texture). Surfaces get soft light from every
/// direction, and smooth ones mirror the sky (metals are no longer black).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Environment {
    /// Linear color straight up.
    pub top: [f32; 3],
    /// Linear color at the horizon.
    pub horizon: [f32; 3],
    /// Linear color straight down (the ground).
    pub bottom: [f32; 3],
    /// Multiplies the three colors.
    pub intensity: f32,
}

impl Environment {
    /// A sky from three linear colors, intensity 1.
    pub fn sky(top: [f32; 3], horizon: [f32; 3], bottom: [f32; 3]) -> Self {
        Self {
            top,
            horizon,
            bottom,
            intensity: 1.0,
        }
    }

    /// A soft neutral studio: light gray above, darker below.
    pub fn studio() -> Self {
        Self::sky([0.75, 0.78, 0.82], [0.45, 0.45, 0.45], [0.12, 0.11, 0.1])
    }

    /// Replaces the intensity.
    pub fn with_intensity(mut self, intensity: f32) -> Self {
        self.intensity = intensity;
        self
    }
}

static NEXT_SCENE: AtomicU64 = AtomicU64::new(1);

/// Names a node of one [`Scene`]. A removed node's id never comes back:
/// reusing its slot bumps the generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

impl NodeId {
    /// Slot index (stable while the node lives; diagnostics).
    pub fn index(self) -> u32 {
        self.index
    }
}

/// Position, rotation and scale relative to the parent (the glTF order:
/// scale first, then rotation, then translation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// Offset from the parent's origin.
    pub translation: Vec3,
    /// Rotation around the node's origin.
    pub rotation: Quat,
    /// Scale per axis.
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    /// No offset, no rotation, scale 1.
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    /// Only a translation.
    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            ..Self::IDENTITY
        }
    }

    /// Replaces the rotation.
    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        self.rotation = rotation;
        self
    }

    /// Replaces the scale.
    pub fn with_scale(mut self, scale: Vec3) -> Self {
        self.scale = scale;
        self
    }

    /// The local matrix.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_trs(self.translation, self.rotation, self.scale)
    }
}

/// One object of the scene: a name, a transform and what it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    name: String,
    transform: Transform,
    visible: bool,
    bounds: Option<Aabb>,
    mesh: Option<MeshId>,
    material: Option<MaterialId>,
    light: Option<Light>,
    skin: Option<SkinId>,
    instances: Option<Arc<Vec<Transform>>>,
}

impl Default for Node {
    fn default() -> Self {
        Self::new("")
    }
}

impl Node {
    /// An empty, visible node at the parent's origin (a group).
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            transform: Transform::IDENTITY,
            visible: true,
            bounds: None,
            mesh: None,
            material: None,
            light: None,
            skin: None,
            instances: None,
        }
    }

    /// Draws the node's mesh once per transform (relative to the node), in
    /// one draw call (the Three.js `InstancedMesh`): forests, crowds,
    /// particles, charts made of bars.
    pub fn with_instances(mut self, instances: Vec<Transform>) -> Self {
        self.instances = Some(Arc::new(instances));
        self
    }

    /// The instance transforms, if any.
    pub fn instances(&self) -> Option<&[Transform]> {
        self.instances.as_deref().map(Vec::as_slice)
    }

    /// Replaces the instances (through [`Scene::update`]).
    pub fn set_instances(&mut self, instances: Option<Vec<Transform>>) {
        self.instances = instances.map(Arc::new);
    }

    /// Bends the node's mesh with `skin` (its vertices need joint weights,
    /// [`Mesh::with_skin`]). The node's own transform is then ignored, as
    /// in glTF: the joints place the mesh.
    pub fn with_skin(mut self, skin: SkinId) -> Self {
        self.skin = Some(skin);
        self
    }

    /// The skin, if any.
    pub fn skin(&self) -> Option<SkinId> {
        self.skin
    }

    /// Replaces the skin (through [`Scene::update`]).
    pub fn set_skin(&mut self, skin: Option<SkinId>) {
        self.skin = skin;
    }

    /// Draws `mesh` with `material` (the Three.js `Mesh`).
    pub fn with_mesh(mut self, mesh: MeshId, material: MaterialId) -> Self {
        self.mesh = Some(mesh);
        self.material = Some(material);
        self
    }

    /// Makes the node a light, placed by its position and aimed along its -Z.
    pub fn with_light(mut self, light: Light) -> Self {
        self.light = Some(light);
        self
    }

    /// The mesh drawn, if any.
    pub fn mesh(&self) -> Option<MeshId> {
        self.mesh
    }

    /// The material of the mesh (`None`: the default material).
    pub fn material(&self) -> Option<MaterialId> {
        self.material
    }

    /// The light, if any.
    pub fn light(&self) -> Option<Light> {
        self.light
    }

    /// Replaces the mesh and material (through [`Scene::update`]).
    pub fn set_mesh(&mut self, mesh: Option<(MeshId, MaterialId)>) {
        self.mesh = mesh.map(|m| m.0);
        self.material = mesh.map(|m| m.1);
    }

    /// Replaces the light (through [`Scene::update`]).
    pub fn set_light(&mut self, light: Option<Light>) {
        self.light = light;
    }

    /// Sets the local transform.
    pub fn with_transform(mut self, transform: Transform) -> Self {
        self.transform = transform;
        self
    }

    /// Sets the local translation.
    pub fn with_translation(mut self, translation: Vec3) -> Self {
        self.transform.translation = translation;
        self
    }

    /// Hides the node and its subtree.
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Box in local space that clicks and framing use.
    pub fn with_bounds(mut self, bounds: Aabb) -> Self {
        self.bounds = Some(bounds);
        self
    }

    /// The name (not unique; see [`Scene::find_by_name`]).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The local transform.
    pub fn transform(&self) -> &Transform {
        &self.transform
    }

    /// `false` hides the node and its subtree.
    pub fn visible(&self) -> bool {
        self.visible
    }

    /// The local box, if any.
    pub fn bounds(&self) -> Option<Aabb> {
        self.bounds
    }

    /// Mutable transform (through [`Scene::update`]).
    pub fn transform_mut(&mut self) -> &mut Transform {
        &mut self.transform
    }

    /// Sets visibility (through [`Scene::update`]).
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Sets the local box (through [`Scene::update`]).
    pub fn set_bounds(&mut self, bounds: Option<Aabb>) {
        self.bounds = bounds;
    }

    /// Renames (through [`Scene::update`]).
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }
}

#[derive(Debug, Clone)]
struct Slot {
    generation: u32,
    entry: Option<Entry>,
}

#[derive(Debug, Clone)]
struct Entry {
    node: Node,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

/// What [`Scene::raycast`] hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaycastHit {
    /// The node hit.
    pub node: NodeId,
    /// Distance along the ray, in world units.
    pub distance: f32,
    /// The world point hit.
    pub point: Vec3,
    /// Which instance, for a node drawn with
    /// [`Node::with_instances`].
    pub instance: Option<usize>,
}

/// One mesh of the scene and the revision it was last replaced at.
#[derive(Debug, Clone)]
struct MeshSlot {
    mesh: Arc<Mesh>,
    version: u64,
}

/// A tree of [`Node`]s plus the meshes and materials they use.
#[derive(Debug)]
pub struct Scene {
    uid: u64,
    slots: Vec<Slot>,
    free: Vec<u32>,
    roots: Vec<NodeId>,
    len: usize,
    revision: u64,
    meshes: Vec<MeshSlot>,
    materials: Vec<Material>,
    images: Vec<Arc<Image>>,
    skins: Vec<Skin>,
    ambient: [f32; 3],
    environment: Option<Environment>,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for Scene {
    /// A clone is a new scene: it gets its own [`uid`](Scene::uid), so the
    /// renderer's cache keeps the GPU data of the original and of the copy
    /// apart.
    fn clone(&self) -> Self {
        Self {
            uid: NEXT_SCENE.fetch_add(1, Ordering::Relaxed),
            slots: self.slots.clone(),
            free: self.free.clone(),
            roots: self.roots.clone(),
            len: self.len,
            revision: self.revision,
            meshes: self.meshes.clone(),
            materials: self.materials.clone(),
            images: self.images.clone(),
            skins: self.skins.clone(),
            ambient: self.ambient,
            environment: self.environment,
        }
    }
}

impl Scene {
    /// An empty scene with a dim ambient light.
    pub fn new() -> Self {
        Self {
            uid: NEXT_SCENE.fetch_add(1, Ordering::Relaxed),
            slots: Vec::new(),
            free: Vec::new(),
            roots: Vec::new(),
            len: 0,
            revision: 0,
            meshes: Vec::new(),
            materials: Vec::new(),
            images: Vec::new(),
            skins: Vec::new(),
            environment: None,
            ambient: [0.03; 3],
        }
    }

    /// Process-unique id of this scene. A clone has its own id, so a
    /// renderer never mixes up the GPU data of two scenes.
    pub fn uid(&self) -> u64 {
        self.uid
    }

    /// Adds a mesh; nodes draw it with [`Node::with_mesh`].
    pub fn add_mesh(&mut self, mesh: Mesh) -> MeshId {
        let id = MeshId(u32::try_from(self.meshes.len()).unwrap_or(u32::MAX));
        self.touch();
        self.meshes.push(MeshSlot {
            mesh: Arc::new(mesh),
            version: self.revision,
        });
        id
    }

    /// Replaces a mesh (every node using it changes). `false` when unknown.
    pub fn set_mesh(&mut self, id: MeshId, mesh: Mesh) -> bool {
        if self.meshes.get(id.0 as usize).is_none() {
            return false;
        }
        self.touch();
        let version = self.revision;
        if let Some(slot) = self.meshes.get_mut(id.0 as usize) {
            *slot = MeshSlot {
                mesh: Arc::new(mesh),
                version,
            };
        }
        true
    }

    /// The mesh.
    pub fn mesh(&self, id: MeshId) -> Option<&Arc<Mesh>> {
        self.meshes.get(id.0 as usize).map(|s| &s.mesh)
    }

    /// Revision at which the mesh was last set (renderers re-upload when
    /// it changes).
    pub fn mesh_version(&self, id: MeshId) -> Option<u64> {
        self.meshes.get(id.0 as usize).map(|s| s.version)
    }

    /// Number of meshes.
    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// Adds a material.
    pub fn add_material(&mut self, material: Material) -> MaterialId {
        let id = MaterialId(u32::try_from(self.materials.len()).unwrap_or(u32::MAX));
        self.materials.push(material);
        self.touch();
        id
    }

    /// Replaces a material. `false` when unknown.
    pub fn set_material(&mut self, id: MaterialId, material: Material) -> bool {
        let Some(m) = self.materials.get_mut(id.0 as usize) else {
            return false;
        };
        *m = material;
        self.touch();
        true
    }

    /// The material.
    pub fn material(&self, id: MaterialId) -> Option<&Material> {
        self.materials.get(id.0 as usize)
    }

    /// Every material, by index.
    pub fn materials(&self) -> &[Material] {
        &self.materials
    }

    /// Adds an image for materials to sample ([`TextureRef`](crate::TextureRef)).
    pub fn add_image(&mut self, image: Image) -> ImageId {
        let id = ImageId(u32::try_from(self.images.len()).unwrap_or(u32::MAX));
        self.images.push(Arc::new(image));
        self.touch();
        id
    }

    /// The image.
    pub fn image(&self, id: ImageId) -> Option<&Arc<Image>> {
        self.images.get(id.0 as usize)
    }

    /// Number of images.
    pub fn image_count(&self) -> usize {
        self.images.len()
    }

    /// Adds a skeleton for skinned meshes ([`Node::with_skin`]).
    pub fn add_skin(&mut self, skin: Skin) -> SkinId {
        let id = SkinId(u32::try_from(self.skins.len()).unwrap_or(u32::MAX));
        self.skins.push(skin);
        self.touch();
        id
    }

    /// The skin.
    pub fn skin(&self, id: SkinId) -> Option<&Skin> {
        self.skins.get(id.0 as usize)
    }

    /// Joint matrices of `skin` now: world of each joint times its inverse
    /// bind matrix (what the GPU multiplies skinned vertices by).
    pub fn joint_matrices(&self, id: SkinId) -> Option<Vec<Mat4>> {
        let skin = self.skin(id)?;
        Some(
            skin.joints
                .iter()
                .enumerate()
                .map(|(i, j)| {
                    let world = self.world_matrix(*j).unwrap_or(Mat4::IDENTITY);
                    world * skin.inverse_bind.get(i).copied().unwrap_or(Mat4::IDENTITY)
                })
                .collect(),
        )
    }

    /// The joint matrices `node` is drawn with when it is skinned (a skin
    /// on the node, joint weights on its mesh), padded with the identity
    /// up to the mesh's highest joint index so no vertex reads past them.
    /// `None` when the node is drawn with its own transform.
    pub(crate) fn skinning_matrices(&self, node: &Node) -> Option<Vec<Mat4>> {
        let mesh = self.mesh(node.mesh?)?;
        mesh.skin()?;
        let mut mats = self.joint_matrices(node.skin?)?;
        if mats.is_empty() {
            return None;
        }
        let need = usize::from(mesh.max_joint()) + 1;
        if mats.len() < need {
            mats.resize(need, Mat4::IDENTITY);
        }
        Some(mats)
    }

    /// World positions of a skinned node's vertices in the current pose
    /// (the same blend of joint matrices the GPU draws), with the box
    /// around them. `None` when the node is not drawn skinned.
    fn skinned_pose(&self, node: &Node) -> Option<(Vec<Vec3>, Aabb)> {
        let mats = self.skinning_matrices(node)?;
        let mesh = self.mesh(node.mesh?)?;
        let skin = mesh.skin()?;
        let positions: Vec<Vec3> = mesh
            .vertices()
            .iter()
            .zip(skin)
            .map(|(v, s)| {
                let p = Vec3::from_array(v.position);
                s.joints
                    .iter()
                    .zip(s.weights)
                    .fold(Vec3::ZERO, |acc, (j, w)| match mats.get(usize::from(*j)) {
                        Some(m) if w != 0.0 => acc + m.transform_point3(p) * w,
                        _ => acc,
                    })
            })
            .collect();
        let bounds = Aabb::from_points(positions.iter().copied())?;
        Some((positions, bounds))
    }

    /// World box of one node: its skinned pose when it is drawn skinned
    /// (and has no explicit bounds), else its local box placed by `world`.
    fn node_world_box(&self, node: &Node, world: &Mat4) -> Option<Aabb> {
        if node.bounds.is_none() {
            if let Some((_, b)) = self.skinned_pose(node) {
                return Some(b);
            }
        }
        self.local_bounds(node).map(|b| b.transformed(world))
    }

    /// Light reaching every surface from all around (linear RGB; the
    /// Three.js `AmbientLight`). Default `0.03` gray.
    pub fn ambient(&self) -> [f32; 3] {
        self.ambient
    }

    /// The sky that lights the scene, if any.
    pub fn environment(&self) -> Option<Environment> {
        self.environment
    }

    /// Lights the scene with a sky (`None`: only the lights and ambient).
    pub fn set_environment(&mut self, environment: Option<Environment>) {
        self.environment = environment;
        self.touch();
    }

    /// Replaces the ambient light.
    pub fn set_ambient(&mut self, ambient: [f32; 3]) {
        self.ambient = ambient;
        self.touch();
    }

    /// The local box of a node: its own bounds, or its mesh's.
    pub fn local_bounds(&self, node: &Node) -> Option<Aabb> {
        node.bounds.or_else(|| {
            node.mesh
                .and_then(|m| self.mesh(m))
                .and_then(|m| m.bounds())
        })
    }

    /// Number of live nodes.
    pub fn len(&self) -> usize {
        self.len
    }

    /// `true` with no nodes.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Bumped by every change; compare with the value of the last frame
    /// to know whether to draw again.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    fn entry(&self, id: NodeId) -> Option<&Entry> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.entry.as_ref()
    }

    fn entry_mut(&mut self, id: NodeId) -> Option<&mut Entry> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.entry.as_mut()
    }

    fn insert(&mut self, node: Node, parent: Option<NodeId>) -> NodeId {
        let entry = Entry {
            node,
            parent,
            children: Vec::new(),
        };
        let id = if let Some(index) = self.free.pop() {
            let generation = match self.slots.get_mut(index as usize) {
                Some(slot) => {
                    slot.generation = slot.generation.wrapping_add(1);
                    slot.entry = Some(entry);
                    slot.generation
                }
                None => 0,
            };
            NodeId { index, generation }
        } else {
            let index = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
            self.slots.push(Slot {
                generation: 0,
                entry: Some(entry),
            });
            NodeId {
                index,
                generation: 0,
            }
        };
        self.len += 1;
        self.touch();
        id
    }

    /// Adds a node at the root.
    pub fn add(&mut self, node: Node) -> NodeId {
        let id = self.insert(node, None);
        self.roots.push(id);
        id
    }

    /// Adds a node under `parent`; `None` when `parent` is gone.
    pub fn add_child(&mut self, parent: NodeId, node: Node) -> Option<NodeId> {
        self.entry(parent)?;
        let id = self.insert(node, Some(parent));
        if let Some(p) = self.entry_mut(parent) {
            p.children.push(id);
        }
        Some(id)
    }

    /// `true` while `id` lives.
    pub fn contains(&self, id: NodeId) -> bool {
        self.entry(id).is_some()
    }

    /// The node.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.entry(id).map(|e| &e.node)
    }

    /// Changes a node in place (bumps the revision). `false` when gone.
    pub fn update(&mut self, id: NodeId, f: impl FnOnce(&mut Node)) -> bool {
        let Some(e) = self.entry_mut(id) else {
            return false;
        };
        f(&mut e.node);
        self.touch();
        true
    }

    /// Replaces a node's local transform. `false` when gone.
    pub fn set_transform(&mut self, id: NodeId, transform: Transform) -> bool {
        self.update(id, |n| n.transform = transform)
    }

    /// Replaces the local transforms of several nodes as one change: the
    /// revision is bumped once, and not at all when no node was found.
    /// Ids that are gone are skipped. Returns how many nodes were changed.
    pub fn set_transforms(
        &mut self,
        changes: impl IntoIterator<Item = (NodeId, Transform)>,
    ) -> usize {
        let mut changed = 0;
        for (id, transform) in changes {
            if let Some(e) = self.entry_mut(id) {
                e.node.transform = transform;
                changed += 1;
            }
        }
        if changed > 0 {
            self.touch();
        }
        changed
    }

    /// The parent (`None` for roots and removed nodes).
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.entry(id).and_then(|e| e.parent)
    }

    /// The children, in insertion order.
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        self.entry(id).map_or(&[], |e| e.children.as_slice())
    }

    /// The root nodes, in insertion order.
    pub fn roots(&self) -> &[NodeId] {
        &self.roots
    }

    /// `true` when `ancestor` is `id` or above it.
    pub fn is_ancestor(&self, ancestor: NodeId, id: NodeId) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            if c == ancestor {
                return true;
            }
            cur = self.parent(c);
        }
        false
    }

    fn detach(&mut self, id: NodeId) {
        match self.parent(id) {
            Some(p) => {
                if let Some(pe) = self.entry_mut(p) {
                    pe.children.retain(|c| *c != id);
                }
            }
            None => self.roots.retain(|r| *r != id),
        }
    }

    /// Moves `id` under `parent` (`None`: to the root), keeping its local
    /// transform. `false` when either is gone or the move makes a cycle.
    pub fn set_parent(&mut self, id: NodeId, parent: Option<NodeId>) -> bool {
        if !self.contains(id) {
            return false;
        }
        if let Some(p) = parent {
            if !self.contains(p) || self.is_ancestor(id, p) {
                return false;
            }
        }
        self.detach(id);
        if let Some(e) = self.entry_mut(id) {
            e.parent = parent;
        }
        match parent {
            Some(p) => {
                if let Some(pe) = self.entry_mut(p) {
                    pe.children.push(id);
                }
            }
            None => self.roots.push(id),
        }
        self.touch();
        true
    }

    /// Removes `id` and its subtree. `false` when gone.
    pub fn remove(&mut self, id: NodeId) -> bool {
        if !self.contains(id) {
            return false;
        }
        self.detach(id);
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            let Some(slot) = self.slots.get_mut(cur.index as usize) else {
                continue;
            };
            if slot.generation != cur.generation {
                continue;
            }
            if let Some(e) = slot.entry.take() {
                stack.extend(e.children);
                self.free.push(cur.index);
                self.len -= 1;
            }
        }
        self.touch();
        true
    }

    /// The first node named `name`, depth first from the roots.
    pub fn find_by_name(&self, name: &str) -> Option<NodeId> {
        let mut found = None;
        self.visit(|id, node, _| {
            if found.is_none() && node.name == name {
                found = Some(id);
            }
        });
        found
    }

    /// Local to world matrix of `id`.
    pub fn world_matrix(&self, id: NodeId) -> Option<Mat4> {
        let mut m = self.entry(id)?.node.transform.matrix();
        let mut cur = self.parent(id);
        while let Some(p) = cur {
            m = self.entry(p)?.node.transform.matrix() * m;
            cur = self.parent(p);
        }
        Some(m)
    }

    /// `true` when `id` and all its ancestors are visible.
    pub fn is_visible(&self, id: NodeId) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            match self.entry(c) {
                Some(e) if e.node.visible => cur = e.parent,
                _ => return false,
            }
        }
        true
    }

    /// Calls `f(id, node, world)` for every node, depth first, parents
    /// before children, including hidden ones.
    pub fn visit(&self, mut f: impl FnMut(NodeId, &Node, &Mat4)) {
        self.walk(&mut |id, node, world, _| f(id, node, world));
    }

    /// Like [`visit`](Self::visit), but skips hidden subtrees.
    pub fn visit_visible(&self, mut f: impl FnMut(NodeId, &Node, &Mat4)) {
        self.walk(&mut |id, node, world, visible| {
            if visible {
                f(id, node, world);
            }
        });
    }

    /// Every node with its world matrix and whether it is shown.
    pub(crate) fn walk(&self, f: &mut dyn FnMut(NodeId, &Node, &Mat4, bool)) {
        let mut stack: Vec<(NodeId, Mat4, bool)> = self
            .roots
            .iter()
            .rev()
            .map(|r| (*r, Mat4::IDENTITY, true))
            .collect();
        while let Some((id, parent_world, parent_visible)) = stack.pop() {
            let Some(e) = self.entry(id) else {
                continue;
            };
            let world = parent_world * e.node.transform.matrix();
            let visible = parent_visible && e.node.visible;
            f(id, &e.node, &world, visible);
            for c in e.children.iter().rev() {
                stack.push((*c, world, visible));
            }
        }
    }

    /// World box of `id`'s subtree (visible nodes with bounds).
    pub fn world_bounds(&self, id: NodeId) -> Option<Aabb> {
        self.entry(id)?;
        let parent_world = match self.parent(id) {
            Some(p) => self.world_matrix(p)?,
            None => Mat4::IDENTITY,
        };
        let mut out: Option<Aabb> = None;
        let mut stack = vec![(id, parent_world)];
        while let Some((cur, pw)) = stack.pop() {
            let Some(e) = self.entry(cur) else { continue };
            if !e.node.visible {
                continue;
            }
            let world = pw * e.node.transform.matrix();
            if let Some(wb) = self.node_world_box(&e.node, &world) {
                out = Some(out.map_or(wb, |o| o.union(wb)));
            }
            for c in &e.children {
                stack.push((*c, world));
            }
        }
        out
    }

    /// World box of every visible node with bounds (a skinned mesh in its
    /// current pose).
    pub fn bounds(&self) -> Option<Aabb> {
        let mut out: Option<Aabb> = None;
        self.visit_visible(|_, node, world| {
            if let Some(wb) = self.node_world_box(node, world) {
                out = Some(out.map_or(wb, |o| o.union(wb)));
            }
        });
        out
    }

    /// The nearest visible node the ray hits (the Three.js
    /// `Raycaster.intersectObjects`, first hit): the mesh's triangles when
    /// the node draws one and has no explicit bounds, else its bounds. A
    /// skinned mesh is hit where it is drawn, in its current pose.
    pub fn raycast(&self, ray: &Ray) -> Option<RaycastHit> {
        let mut best: Option<RaycastHit> = None;
        let mut offer = |hit: RaycastHit| {
            if best.is_none_or(|b| hit.distance < b.distance) {
                best = Some(hit);
            }
        };
        self.visit_visible(|id, node, world| {
            if self.local_bounds(node).is_none() {
                return;
            }
            if node.bounds.is_none() {
                if let Some(hit) = self.raycast_skinned(node, ray) {
                    if let Some(t) = hit {
                        let point = ray.at(t);
                        offer(RaycastHit {
                            node: id,
                            distance: point.distance(ray.origin),
                            point,
                            instance: None,
                        });
                    }
                    return;
                }
            }
            let placements: Vec<(Option<usize>, Mat4)> = match node.instances() {
                Some(list) => list
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (Some(i), *world * t.matrix()))
                    .collect(),
                None => vec![(None, *world)],
            };
            for (instance, world) in placements {
                let Some(inv) = world.inverse() else { continue };
                let local = ray.transformed(&inv);
                let t = match (node.bounds, node.mesh.and_then(|m| self.mesh(m))) {
                    (None, Some(mesh)) => mesh.raycast(&local),
                    (Some(bounds), _) => local.intersect_aabb(&bounds),
                    (None, None) => None,
                };
                if let Some(t) = t {
                    let point = world.transform_point3(local.at(t));
                    offer(RaycastHit {
                        node: id,
                        distance: point.distance(ray.origin),
                        point,
                        instance,
                    });
                }
            }
        });
        best
    }

    /// For a skinned node, `Some` with the ray parameter of the nearest hit
    /// on its current pose (`ray` in world space); `None` when the node is
    /// not drawn skinned. Skins on the CPU only when the ray crosses the
    /// box every joint's placement of the bind-pose box spans (each skinned
    /// vertex, a weighted mean of those placements, lies inside it).
    fn raycast_skinned(&self, node: &Node, ray: &Ray) -> Option<Option<f32>> {
        let mats = self.skinning_matrices(node)?;
        let mesh = self.mesh(node.mesh?)?;
        let reach = mesh.bounds().and_then(|b| {
            mats.iter()
                .map(|m| b.transformed(m))
                .reduce(|a, c| a.union(c))
        });
        if reach.is_none_or(|r| ray.intersect_aabb(&r).is_none()) {
            return Some(None);
        }
        Some(
            self.skinned_pose(node)
                .and_then(|(positions, _)| mesh.raycast_positions(ray, &positions)),
        )
    }
}
