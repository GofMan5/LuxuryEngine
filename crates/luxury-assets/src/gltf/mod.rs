//! glTF 2.0 static subset: JSON index + binary buffers → typed mesh data.
//!
//! Supported: `asset.version = "2.0"`; `buffers[].uri` pointing at a `.bin`
//! next to the document; `bufferViews`; dense `accessors` of FLOAT,
//! UNSIGNED_SHORT and UNSIGNED_INT; `meshes[].primitives` with `mode = 4`
//! (triangles) and attributes `POSITION`, `NORMAL`, `TEXCOORD_0` plus
//! `indices`; `nodes` with `translation`, `rotation` (quaternion), `scale`,
//! `matrix` and `children`; `scenes[].nodes`; and the base-color chain
//! `materials[].pbrMetallicRoughness.baseColorTexture` →
//! `textures[].source` → `images[].uri` (a PNG next to the document), plus
//! the `baseColorFactor`, `metallicFactor` and `roughnessFactor` scalars
//! (defaults `1`); a `metallicRoughnessTexture` is refused;
//! `skins[]` with `JOINTS_0`/`WEIGHTS_0` (bind pose, ≤ 64 joints);
//! `animations[]` with LINEAR samplers over node translation/rotation/scale.
//!
//! Everything else is an error naming the field, never a silent drop.
use glam::{Mat4, Quat, Vec3};
use std::path::Path;

pub mod compress;
mod mesh;
mod parse;
mod schema;
#[cfg(test)]
mod tests;

pub use compress::{CompressedChannel, CompressedClip, CompressedQuat16, CompressedValues};

/// Upper bound on the decoded model, so a hostile or broken file cannot make
/// the importer allocate without limit: 1 000 000 vertices and 3 000 000
/// indices across the whole model.
pub const MAX_VERTICES: usize = 1_000_000;
pub const MAX_INDICES: usize = 3_000_000;
/// Largest single buffer or image the importer reads (64 MiB).
pub const MAX_BUFFER_BYTES: usize = 64 * 1024 * 1024;
/// Largest JSON document (16 MiB).
pub const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;
/// Deepest node hierarchy (a guard against cycles, which are invalid glTF).
pub const MAX_DEPTH: usize = 256;
/// Most joints one skin may name (the GPU budget of a skinning palette).
pub const MAX_JOINTS: usize = 64;
/// Most skins one document may declare.
pub const MAX_SKINS: usize = 16;

/// Per-vertex skinning data of a primitive whose node has a skin: for each
/// vertex, up to four joints (indices into [`Skin::joints`]) and their
/// weights, which sum to one (glTF renormalises otherwise; this subset
/// requires it, so a host never has to).
#[derive(Debug, Clone, PartialEq)]
pub struct SkinWeights {
    pub joints: Vec<[u8; 4]>,
    pub weights: Vec<[f32; 4]>,
}

/// A skin: the joint nodes of one skeleton and, for each, the inverse bind
/// matrix that takes model-space coordinates into the joint's bind-pose
/// space. A skinned vertex is `Σ wᵢ · (global(jointᵢ) · inverse_bindᵢ) · v`
/// in the joint nodes' own coordinate space — which, for a node with a
/// skin, is its parent's space (glTF ignores the skinned node's transform).
#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    pub name: Option<String>,
    /// Node indices of the joints, in `JOINTS_n` order.
    pub joints: Vec<usize>,
    /// `inverse_bind[i]`: the inverse bind matrix of `joints[i]`.
    pub inverse_bind: Vec<Mat4>,
}

/// One triangle-list primitive: per-vertex data and indices.
#[derive(Debug, Clone, PartialEq)]
pub struct Primitive {
    /// Object-space positions, `positions.len()` entries.
    pub positions: Vec<Vec3>,
    /// Object-space normals, same length as `positions`.
    pub normals: Vec<Vec3>,
    /// Object-space tangents (`xyz` unit tangent, `w` bitangent sign `±1.0`),
    /// loaded from `TANGENT` or deterministically generated from UV/normals.
    pub tangents: Vec<[f32; 4]>,
    /// First UV set, same length as `positions`. `TEXCOORD_0` is required in
    /// this subset: the material samples it.
    pub uvs: Vec<[f32; 2]>,
    /// Triangle indices into the per-vertex vectors, a multiple of three.
    pub indices: Vec<u32>,
    /// Index into [`StaticModel::images`] when the material has a base-color
    /// texture.
    pub base_color: Option<usize>,
    /// Optional tangent-space normal map (`normalTexture`).
    pub normal_texture: Option<usize>,
    /// Normal map scale factor (`1.0` when absent).
    pub normal_scale: f32,
    /// Optional linear metallic/roughness texture (`G` = roughness, `B` = metallic).
    pub metallic_roughness_texture: Option<usize>,
    /// Optional linear ambient occlusion texture (`R` = occlusion).
    pub occlusion_texture: Option<usize>,
    /// Occlusion strength factor (`1.0` when absent).
    pub occlusion_strength: f32,
    /// Optional sRGB emissive texture.
    pub emissive_texture: Option<usize>,
    /// Linear emissive multiplier factor (`[0, 0, 0]` when absent).
    pub emissive_factor: [f32; 3],
    /// Linear base-color multiplier of the material, `[1, 1, 1, 1]` when
    /// absent.
    pub base_color_factor: [f32; 4],
    /// `metallicFactor` of the material in `0..=1` (`1.0` when absent, the
    /// glTF default).
    pub metallic: f32,
    /// `roughnessFactor` of the material in `0..=1` (`1.0` when absent).
    pub roughness: f32,
    /// `JOINTS_0`/`WEIGHTS_0` when the primitive carries them (every vertex
    /// of a skinned mesh must; an unskinned mesh must not).
    pub skin: Option<SkinWeights>,
}

/// A named mesh: its primitives side by side.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub name: Option<String>,
    pub primitives: Vec<Primitive>,
}

/// A node in the transform hierarchy: a mesh or a pure transform.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: Option<String>,
    pub mesh: Option<usize>,
    /// Local transform: the explicit `matrix`, or T · R · S.
    pub local: Mat4,
    pub children: Vec<usize>,
}

/// A decoded PNG referenced by a material, in document order.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A static glTF model: nodes with their world transforms already resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct StaticModel {
    pub meshes: Vec<Mesh>,
    pub nodes: Vec<Node>,
    /// `world[node]`: the node's transform in model space, parents applied.
    pub world: Vec<Mat4>,
    /// Indices of the default scene's root nodes (or scene 0's).
    pub roots: Vec<usize>,
    pub images: Vec<Image>,
    /// Skins in document order (empty for a rigid model).
    pub skins: Vec<Skin>,
    /// `node_skins[node]`: the skin a node's mesh is skinned with, if any.
    pub node_skins: Vec<Option<usize>>,
    /// `parents[node]`: the node's parent in the hierarchy, `None` for a root.
    pub parents: Vec<Option<usize>>,
    /// Animation clips in document order (empty for a static model).
    pub animations: Vec<Animation>,
}

/// Most animation clips one document may declare.
pub const MAX_ANIMATIONS: usize = 16;
/// Most keys one channel may hold.
pub const MAX_KEYS: usize = 100_000;

/// The node property an animation channel drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrsPath {
    Translation,
    Rotation,
    Scale,
}

impl TrsPath {
    /// The glTF `path` string of this property.
    pub fn as_str(self) -> &'static str {
        match self {
            TrsPath::Translation => "translation",
            TrsPath::Rotation => "rotation",
            TrsPath::Scale => "scale",
        }
    }
}

/// The values of one channel, matching its [`TrsPath`].
#[derive(Debug, Clone, PartialEq)]
pub enum ChannelValues {
    /// Translations, unit quaternions (normalised on import).
    Translations(Vec<Vec3>),
    Rotations(Vec<Quat>),
    Scales(Vec<Vec3>),
}

/// glTF 2.0 sampler interpolation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Interpolation {
    #[default]
    Linear,
    Step,
    CubicSpline,
}

pub(super) fn hermite_vec3(p0: Vec3, b0: Vec3, p1: Vec3, a1: Vec3, dt: f32, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    p0 * (2.0 * t3 - 3.0 * t2 + 1.0)
        + b0 * (dt * (t3 - 2.0 * t2 + t))
        + p1 * (-2.0 * t3 + 3.0 * t2)
        + a1 * (dt * (t3 - t2))
}

/// One channel: a node property keyed by time (`LINEAR`, `STEP`, or `CUBICSPLINE`).
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// The animated node.
    pub node: usize,
    pub path: TrsPath,
    pub interpolation: Interpolation,
    /// Key times, strictly increasing, starting at zero or later.
    pub times: Vec<f32>,
    pub values: ChannelValues,
}

impl Channel {
    /// The channel's duration (last key time).
    pub fn duration(&self) -> f32 {
        self.times.last().copied().unwrap_or(0.0)
    }

    fn bracket_with_cursor(&self, time: f32, cursor: &mut usize) -> (usize, usize, f32, f32) {
        let n = self.times.len();
        if n <= 1 || time <= self.times[0] {
            *cursor = 0;
            return (0, 0, 0.0, 0.0);
        }
        if time >= self.times[n - 1] {
            *cursor = n - 1;
            return (n - 1, n - 1, 0.0, 0.0);
        }
        if *cursor >= n - 1 || self.times[*cursor] > time {
            *cursor = self.times.partition_point(|&t| t <= time).saturating_sub(1);
        }
        while *cursor + 1 < n && self.times[*cursor + 1] <= time {
            *cursor += 1;
        }
        let i = *cursor;
        let j = (i + 1).min(n - 1);
        let dt = (self.times[j] - self.times[i]).max(1e-6);
        let alpha = ((time - self.times[i]) / dt).clamp(0.0, 1.0);
        (i, j, alpha, dt)
    }

    /// Samples at `time` in O(1) amortized forward playback using a persistent `cursor`.
    pub fn sample_with_cursor(&self, time: f32, cursor: &mut usize) -> Option<NodeTrs> {
        if self.times.is_empty() {
            return None;
        }
        let (i, j, alpha, dt) = self.bracket_with_cursor(time, cursor);
        let mut trs = NodeTrs::default();
        let val_idx = |k: usize| {
            if self.interpolation == Interpolation::CubicSpline {
                k * 3 + 1
            } else {
                k
            }
        };
        match (&self.values, self.path) {
            (ChannelValues::Translations(values), TrsPath::Translation) => {
                let a = values[val_idx(i)];
                let b = values[val_idx(j)];
                trs.translation = match self.interpolation {
                    Interpolation::Step => a,
                    Interpolation::Linear => a.lerp(b, alpha),
                    Interpolation::CubicSpline if i == j => a,
                    Interpolation::CubicSpline => {
                        hermite_vec3(a, values[i * 3 + 2], b, values[j * 3], dt, alpha)
                    }
                };
            }
            (ChannelValues::Rotations(values), TrsPath::Rotation) => {
                let a = values[val_idx(i)];
                let raw_b = values[val_idx(j)];
                let b = if a.dot(raw_b) < 0.0 { -raw_b } else { raw_b };
                let mut q = match self.interpolation {
                    Interpolation::Step => a,
                    Interpolation::Linear => {
                        if alpha <= 0.0 {
                            a
                        } else if alpha >= 1.0 {
                            b
                        } else {
                            a.slerp(b, alpha)
                        }
                    }
                    Interpolation::CubicSpline if i == j => a,
                    Interpolation::CubicSpline => {
                        let t = alpha;
                        let t2 = t * t;
                        let t3 = t2 * t;
                        let m0 = values[i * 3 + 2] * dt;
                        let m1 = values[j * 3] * dt;
                        let av = glam::Vec4::new(a.x, a.y, a.z, a.w);
                        let bv = glam::Vec4::new(b.x, b.y, b.z, b.w);
                        let m0v = glam::Vec4::new(m0.x, m0.y, m0.z, m0.w);
                        let m1v = glam::Vec4::new(m1.x, m1.y, m1.z, m1.w);
                        Quat::from_vec4(
                            av * (2.0 * t3 - 3.0 * t2 + 1.0)
                                + m0v * (t3 - 2.0 * t2 + t)
                                + bv * (-2.0 * t3 + 3.0 * t2)
                                + m1v * (t3 - t2),
                        )
                    }
                };
                if q.length_squared() > 0.0 {
                    q = q.normalize();
                }
                trs.rotation = q;
            }
            (ChannelValues::Scales(values), TrsPath::Scale) => {
                let a = values[val_idx(i)];
                let b = values[val_idx(j)];
                trs.scale = match self.interpolation {
                    Interpolation::Step => a,
                    Interpolation::Linear => a.lerp(b, alpha),
                    Interpolation::CubicSpline if i == j => a,
                    Interpolation::CubicSpline => {
                        hermite_vec3(a, values[i * 3 + 2], b, values[j * 3], dt, alpha)
                    }
                };
            }
            _ => {}
        }
        Some(trs)
    }

    /// The property value at `time`, clamped to the first/last key.
    pub fn sample(&self, time: f32) -> Option<NodeTrs> {
        let mut cursor = 0usize;
        self.sample_with_cursor(time, &mut cursor)
    }
}

/// A named animation: channels over node properties.
#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    pub name: Option<String>,
    pub channels: Vec<Channel>,
}

impl Animation {
    /// The clip's duration (the latest key over its channels).
    pub fn duration(&self) -> f32 {
        self.channels
            .iter()
            .map(Channel::duration)
            .fold(0.0, f32::max)
    }

    /// Sample every channel at `time` (the caller owns looping: pass
    /// `time % duration` for a looping clip). Returns `pose[node]`: `None`
    /// for a node no channel of this clip drives, otherwise the node's TRS
    /// with every driven property set and the others at rest. Channels of
    /// one clip driving one node property twice is invalid glTF and
    /// refused on import; channels driving different properties of one node
    /// are merged.
    pub fn sample(&self, time: f32, node_count: usize) -> Vec<Option<NodeTrs>> {
        let mut pose: Vec<Option<NodeTrs>> = vec![None; node_count];
        for channel in &self.channels {
            if channel.node >= node_count {
                continue;
            }
            let sampled = channel.sample(time).expect("a channel samples its path");
            let trs = pose[channel.node].get_or_insert_with(NodeTrs::default);
            match channel.path {
                TrsPath::Translation => trs.translation = sampled.translation,
                TrsPath::Rotation => trs.rotation = sampled.rotation,
                TrsPath::Scale => trs.scale = sampled.scale,
            }
        }
        pose
    }
}

/// A node's local transform decomposition, the unit a pose is made of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeTrs {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for NodeTrs {
    fn default() -> Self {
        NodeTrs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl NodeTrs {
    /// The local matrix of this decomposition.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    /// `self` towards `other` by `weight` (0 = `self`, 1 = `other`):
    /// translation and scale lerp, rotation takes the shortest arc (nlerp).
    pub fn blend(&self, other: &NodeTrs, weight: f32) -> NodeTrs {
        let weight = if weight.is_finite() {
            weight.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // The ends are the inputs exactly (no renormalisation drift).
        if weight == 0.0 {
            return *self;
        }
        if weight == 1.0 {
            return *other;
        }
        let (a, b) = (self.rotation, other.rotation);
        let b = if a.dot(b) < 0.0 { -b } else { b };
        let mut rotation = a.slerp(b, weight);
        if rotation.length_squared() > 0.0 {
            rotation = rotation.normalize();
        }
        NodeTrs {
            translation: self.translation.lerp(other.translation, weight),
            rotation,
            scale: self.scale.lerp(other.scale, weight),
        }
    }
}

/// Two sampled poses cross-faded by `weight` (0 = `from`, 1 = `to`), node
/// by node; a node either pose leaves at rest blends from/to its rest
/// decomposition. Poses of different lengths are an error named by the
/// caller: the shorter one is treated as rest for the missing nodes.
pub fn blend_poses(
    from: &[Option<NodeTrs>],
    to: &[Option<NodeTrs>],
    weight: f32,
) -> Vec<Option<NodeTrs>> {
    let count = from.len().max(to.len());
    (0..count)
        .map(|node| {
            let a = from.get(node).copied().flatten();
            let b = to.get(node).copied().flatten();
            match (a, b) {
                (None, None) => None,
                (Some(a), Some(b)) => Some(a.blend(&b, weight)),
                // Only one pose drives the node: blend against rest.
                (Some(a), None) => Some(a.blend(&NodeTrs::default(), weight)),
                (None, Some(b)) => Some(NodeTrs::default().blend(&b, weight)),
            }
        })
        .collect()
}

impl StaticModel {
    /// Whether `node` exists and its subtree (the node and every
    /// descendant) carries at least one vertex. A binding to such a node
    /// draws something; a binding to anything else draws nothing, so
    /// authors and hosts refuse it by name. The hierarchy is a tree (the
    /// importer rejects cycles and shared parents), so the walk ends.
    pub fn node_has_geometry(&self, node: usize) -> bool {
        let mut stack = vec![node];
        while let Some(current) = stack.pop() {
            let Some(entry) = self.nodes.get(current) else {
                return false;
            };
            if let Some(mesh) = entry.mesh
                && self.meshes[mesh]
                    .primitives
                    .iter()
                    .any(|primitive| !primitive.positions.is_empty())
            {
                return true;
            }
            stack.extend(entry.children.iter().copied().rev());
        }
        false
    }

    /// The transform that maps a node's mesh vertices into model space. A
    /// rigid node applies its own world transform; a skinned node does not:
    /// glTF ignores the TRS of a node with a skin, and its vertices are
    /// already in the space of that node's parent (bind pose: `Σ wᵢ ·
    /// world(jointᵢ) · inverse_bindᵢ` is the identity by construction), so
    /// the parent's world transform is what places them.
    pub fn node_to_model(&self, node: usize) -> Mat4 {
        let skinned = self.node_skins.get(node).is_some_and(|skin| skin.is_some());
        if skinned {
            self.parents
                .get(node)
                .copied()
                .flatten()
                .and_then(|parent| self.world.get(parent).copied())
                .unwrap_or(Mat4::IDENTITY)
        } else {
            self.world.get(node).copied().unwrap_or(Mat4::IDENTITY)
        }
    }

    /// Decompose a node's rest `local` matrix into TRS components (`scale`,
    /// `rotation`, `translation`), falling back to translation-only if any axis
    /// is degenerate.
    pub fn rest_trs(&self, node: usize) -> NodeTrs {
        let Some(entry) = self.nodes.get(node) else {
            return NodeTrs::default();
        };
        let x = entry.local.x_axis.truncate();
        let y = entry.local.y_axis.truncate();
        let z = entry.local.z_axis.truncate();
        if x.length_squared() > 1e-12 && y.length_squared() > 1e-12 && z.length_squared() > 1e-12 {
            let (scale, rotation, translation) = entry.local.to_scale_rotation_translation();
            NodeTrs {
                translation,
                rotation,
                scale,
            }
        } else {
            NodeTrs {
                translation: entry.local.w_axis.truncate(),
                ..NodeTrs::default()
            }
        }
    }

    /// Sample `clip` at `time`, initializing each driven node from its rest
    /// transform (`rest_trs`) so channels animating only rotation/scale preserve
    /// the bone's bind-pose offset instead of snapping to `(0, 0, 0)`.
    pub fn sample_clip(&self, clip: &Animation, time: f32) -> Vec<Option<NodeTrs>> {
        let node_count = self.nodes.len();
        let mut pose: Vec<Option<NodeTrs>> = vec![None; node_count];
        for channel in &clip.channels {
            if channel.node >= node_count {
                continue;
            }
            let Some(sampled) = channel.sample(time) else {
                continue;
            };
            let trs = pose[channel.node].get_or_insert_with(|| self.rest_trs(channel.node));
            match channel.path {
                TrsPath::Translation => trs.translation = sampled.translation,
                TrsPath::Rotation => trs.rotation = sampled.rotation,
                TrsPath::Scale => trs.scale = sampled.scale,
            }
        }
        pose
    }

    /// Cross-fade two sampled poses for this model by `weight`, using each
    /// node's rest transform (`rest_trs`) whenever only one pose drives it.
    pub fn blend_poses(
        &self,
        from: &[Option<NodeTrs>],
        to: &[Option<NodeTrs>],
        weight: f32,
    ) -> Vec<Option<NodeTrs>> {
        let count = from.len().max(to.len());
        (0..count)
            .map(|node| {
                let a = from.get(node).copied().flatten();
                let b = to.get(node).copied().flatten();
                match (a, b) {
                    (None, None) => None,
                    (Some(a), Some(b)) => Some(a.blend(&b, weight)),
                    (Some(a), None) => Some(a.blend(&self.rest_trs(node), weight)),
                    (None, Some(b)) => Some(self.rest_trs(node).blend(&b, weight)),
                }
            })
            .collect()
    }

    /// The skinning matrix of `joint` (an index into the skin's `joints`)
    /// for a pose given as per-joint model-space transforms `global`:
    /// `global[joint] · inverse_bind[joint]`. In the bind pose (`global` =
    /// the joints' world transforms) this is the identity.
    pub fn skin_matrix(&self, skin: usize, joint: usize, global: &Mat4) -> Mat4 {
        let skin = &self.skins[skin];
        *global * skin.inverse_bind[joint]
    }

    /// Model-space transforms of every node under `pose` (as
    /// [`Animation::sample`] returns, one entry per node or shorter): a
    /// driven node uses the pose's TRS instead of its own local transform,
    /// and its whole subtree moves with it. A pose shorter than the node
    /// count leaves the remaining nodes at rest. The rest pose
    /// (`&[]`) reproduces [`StaticModel::world`].
    pub fn posed_worlds(&self, pose: &[Option<NodeTrs>]) -> Vec<Mat4> {
        let local: Vec<Mat4> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(node, entry)| {
                pose.get(node)
                    .and_then(|trs| trs.map(|trs| trs.matrix()))
                    .unwrap_or(entry.local)
            })
            .collect();
        let mut world = vec![Mat4::IDENTITY; self.nodes.len()];
        let roots: Vec<usize> = (0..self.nodes.len())
            .filter(|node| self.parents.get(*node) == Some(&None))
            .collect();
        let roots = if roots.is_empty() {
            self.roots.clone()
        } else {
            roots
        };
        let mut stack: Vec<(usize, Mat4)> = roots
            .iter()
            .rev()
            .map(|&root| (root, Mat4::IDENTITY))
            .collect();
        while let Some((node, parent)) = stack.pop() {
            let transform = parent * local[node];
            world[node] = transform;
            for &child in self.nodes[node].children.iter().rev() {
                stack.push((child, transform));
            }
        }
        world
    }
}

/// Recoverable import error. `Unsupported` names the field so the author
/// learns exactly what the importer refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GltfError {
    Io(String),
    Json(String),
    /// The document uses something outside the static subset.
    Unsupported(&'static str),
    /// Structurally invalid data (bad index, short buffer, NaN transform).
    Malformed(&'static str),
    /// A document, buffer or model exceeds the importer's size limits.
    TooLarge(&'static str),
}

impl std::fmt::Display for GltfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(what) => write!(f, "GLTF_IO {what}"),
            Self::Json(what) => write!(f, "GLTF_JSON {what}"),
            Self::Unsupported(what) => write!(f, "GLTF_UNSUPPORTED {what}"),
            Self::Malformed(what) => write!(f, "GLTF_MALFORMED {what}"),
            Self::TooLarge(what) => write!(f, "GLTF_TOO_LARGE {what}"),
        }
    }
}

impl std::error::Error for GltfError {}

// -------------------------------------------------------------------- public

/// Loads a glTF 2.0 document (`json`) with its buffers and images resolved
/// relative to `base_dir`. Returns the static model or a [`GltfError`]
/// naming what the importer cannot handle.
///
/// Hosts that confine file access (capability handles, a project root that
/// must not be escaped) call [`load_gltf_with`] and supply their own reader.
pub fn load_gltf(json: &[u8], base_dir: &Path) -> Result<StaticModel, GltfError> {
    load_gltf_with(json, |uri| {
        parse::read_bounded(&base_dir.join(uri), MAX_BUFFER_BYTES)
            .map_err(|e| GltfError::Io(format!("{uri}: {e}")))
    })
}

/// [`load_gltf`] with a host-supplied reader: `read(uri)` returns the bytes
/// of a buffer or image `uri` exactly as written in the document (relative
/// to the glTF file, never absolute in this subset). The importer performs
/// no file access of its own, so a host's path and size policy is the only
/// one that applies.
pub fn load_gltf_with(
    json: &[u8],
    read: impl Fn(&str) -> Result<Vec<u8>, GltfError>,
) -> Result<StaticModel, GltfError> {
    if json.len() > MAX_JSON_BYTES {
        return Err(GltfError::TooLarge("JSON document"));
    }
    let index: schema::JsonIndex =
        serde_json::from_slice(json).map_err(|e| GltfError::Json(e.to_string()))?;
    if index.asset.version != "2.0" {
        return Err(GltfError::Unsupported("asset.version (only 2.0)"));
    }
    schema::diagnose(&index)?;

    let buffers = parse::load_buffers(&index, &read)?;
    let views: Vec<&[u8]> = index
        .buffer_views
        .iter()
        .map(|view| parse::slice_of(&buffers, view))
        .collect::<Result<_, _>>()?;
    let images = parse::load_images(&index, &views, &read)?;
    let meshes = mesh::build_meshes(&index, &views)?;
    let skins = mesh::build_skins(&index, &views)?;
    let animations = mesh::build_animations(&index, &views)?;
    let (nodes, world, roots) = mesh::build_nodes(&index, &skins, &meshes)?;
    let node_skins = index.nodes.iter().map(|node| node.skin).collect();
    // The parent of every node, for the skinned-node placement rule.
    let mut parents: Vec<Option<usize>> = vec![None; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        for child in &node.children {
            parents[*child] = Some(index);
        }
    }
    Ok(StaticModel {
        meshes,
        nodes,
        world,
        roots,
        images,
        skins,
        node_skins,
        parents,
        animations,
    })
}
