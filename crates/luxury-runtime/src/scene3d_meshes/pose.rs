use super::*;

/// A binding that cannot be drawn, named so the host can report it instead
/// of silently drawing a box (or nothing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeshBindError {
    /// The body's `asset_id` is not among the loaded models.
    MissingAsset(luxury_scene::Uuid),
    /// The binding's `node` index is outside the model, or the node carries
    /// no mesh.
    NodeWithoutMesh {
        asset: luxury_scene::Uuid,
        node: usize,
    },
    /// The mesh's texture index is not in the model's images.
    MissingImage {
        asset: luxury_scene::Uuid,
        image: usize,
    },
    /// No authored camera was available for presentation.
    MissingCamera,
    /// The camera cannot build its projection (degenerate parameters).
    Camera(crate::Camera3DError),
    /// A sampled pose has one transform per node; this one does not match
    /// the model it was built for.
    PoseLength {
        asset: luxury_scene::Uuid,
        expected: usize,
        got: usize,
    },
}

impl std::fmt::Display for MeshBindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingAsset(id) => write!(f, "body asset {id} is not a loaded model"),
            Self::NodeWithoutMesh { asset, node } => {
                write!(f, "body asset {asset} node {node} carries no mesh")
            }
            Self::MissingImage { asset, image } => {
                write!(
                    f,
                    "body asset {asset} references image {image}, which the model lacks"
                )
            }
            Self::PoseLength {
                asset,
                expected,
                got,
            } => write!(
                f,
                "pose for asset {asset} has {got} node transforms, the model has {expected}"
            ),
            Self::MissingCamera => f.write_str("3D presentation requires an authored camera"),
            Self::Camera(error) => write!(f, "3D camera is invalid: {error}"),
        }
    }
}

impl std::error::Error for MeshBindError {}

/// The matrix that maps one vertex of a primitive into model space under
/// `worlds` (the model's rest transforms, or a posed table): the weighted
/// sum of joint matrices for a skinned node â€” `Î£ wáµ¢ Â· global(jointáµ¢) Â·
/// inverse_bindáµ¢`, the identity in a consistent bind pose â€” and the node's
/// own transform for a rigid one. Normals take the same matrix (the fit's
/// scale is uniform and applied later).
pub(super) fn vertex_matrix(
    model: &luxury_scene::StaticModel,
    current: usize,
    worlds: &[Mat4],
    primitive: &luxury_scene::Primitive,
    vertex: usize,
) -> Mat4 {
    let Some(skin) = model.node_skins[current] else {
        return worlds[current];
    };
    let weights = primitive
        .skin
        .as_ref()
        .expect("a skinned node's mesh carries joint data");
    let mut sum = Mat4::ZERO;
    for (slot, &joint) in weights.joints[vertex].iter().enumerate() {
        let joint_node = model.skins[skin].joints[joint as usize];
        sum += model.skin_matrix(skin, joint as usize, &worlds[joint_node])
            * weights.weights[vertex][slot];
    }
    sum
}

/// Model-space bounds of a node's geometry (min, max); `None` when the node
/// has no vertices at all. Always the rest pose: a body's fit is fixed by
/// its bind pose, so an animated mesh moves inside its box instead of
/// rescaling the box with every frame.
pub(super) fn node_bounds(model: &luxury_scene::StaticModel, node: usize) -> Option<[Vec3; 2]> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut any = false;
    for &current in &subtree(model, node) {
        let Some(mesh_index) = model.nodes[current].mesh else {
            continue;
        };
        for primitive in &model.meshes[mesh_index].primitives {
            for (vertex, position) in primitive.positions.iter().enumerate() {
                let world = vertex_matrix(model, current, &model.world, primitive, vertex)
                    .transform_point3(*position);
                min = min.min(world);
                max = max.max(world);
                any = true;
            }
        }
    }
    any.then_some([min, max])
}

/// A binding's node and all of its descendants, parents before children:
/// a bound node shows its whole subtree, the glTF meaning of a node. The
/// importer guarantees a tree (no cycle, at most one parent per node), so
/// the walk terminates.
pub(super) fn subtree(model: &luxury_scene::StaticModel, node: usize) -> Vec<usize> {
    let mut order = Vec::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        order.push(current);
        for &child in model.nodes[current].children.iter().rev() {
            stack.push(child);
        }
    }
    order
}

/// Model-space -> world-space transform for bounds `[bmin, bmax]` fitted into
/// `body.half_extents` and transformed by Schema 7 `scale` and `rotation` around `body.center()`.
pub(super) fn fit_body_transform(bmin: Vec3, bmax: Vec3, body: &crate::Body3D) -> crate::Mat4 {
    let size = bmax - bmin;
    let largest = size.max_element().max(f32::MIN_POSITIVE);
    // Uniformly scale so the model fits cleanly inside `2 * body.half_extents`
    // without shrinking tall meshes (like humanoid characters) down to the
    // narrowest horizontal collider axis.
    let full_ext = Vec3::from(body.half_extents) * 2.0;
    let mut fit_scale = f32::INFINITY;
    for axis in 0..3 {
        if size[axis] > 1e-6 {
            fit_scale = fit_scale.min(full_ext[axis] / size[axis]);
        }
    }
    if !fit_scale.is_finite() {
        fit_scale = full_ext.min_element() / largest;
    }
    let model_mid = (bmin + bmax) * 0.5;
    let target = Vec3::from(body.aabb.center());
    let body_world =
        crate::Mat4::from_scale_rotation_translation(Vec3::from(body.scale), body.rotation, target);
    // Ground meshes shorter than their collider box onto `-half_extents[1]`
    // so asymmetric upright bounds (e.g. characters) never hover above the floor.
    let fit_y = if body.scale[1] > 0.0 && size.y * fit_scale + 1e-4 < full_ext.y {
        -body.half_extents[1] - bmin.y * fit_scale
    } else {
        -model_mid.y * fit_scale
    };
    let fit = crate::Mat4::from_translation(Vec3::new(
        -model_mid.x * fit_scale,
        fit_y,
        -model_mid.z * fit_scale,
    )) * crate::Mat4::from_scale(Vec3::splat(fit_scale));
    body_world * fit
}

/// Model-space -> body-space transform for a node fitted into `half_extents`,
/// `scale`, and `rotation` around the body's current `center`.
pub(super) fn fit_transform(
    model: &luxury_scene::StaticModel,
    node: usize,
    body: &crate::Body3D,
) -> Option<crate::Mat4> {
    let [min, max] = node_bounds(model, node)?;
    Some(fit_body_transform(min, max, body))
}

/// The character mesh's presented yaw: where the model's +Z points, in
/// radians about +Y. The runtime's `facing` is a fact that changes the
/// instant the player presses a direction; a mesh that snaps 180Â° on that
/// tick reads as a glitch, so the presentation turns towards the fact at a
/// bounded angular rate (shortest arc) and only reaches it after a few
/// frames. This is host presentation state: it is never saved, never
/// affects collision, and a fresh value starts turned (no swing-in on the
/// first frame).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FacingYaw {
    yaw: f32,
}

impl FacingYaw {
    /// A fresh state already turned to `facing` (no swing-in on frame one).
    pub fn facing(facing: Vec3) -> Self {
        Self {
            yaw: yaw_of(facing),
        }
    }

    /// The yaw to draw with right now, without advancing.
    pub fn get(&self) -> f32 {
        self.yaw
    }

    /// Advance towards `facing` by at most `rate * dt` radians along the
    /// shortest arc, and return the yaw to draw with. A non-positive rate,
    /// a non-finite `dt`, or a zero facing snaps (the yaw is the target).
    pub fn advance(&mut self, facing: Vec3, dt: f32, rate: f32) -> f32 {
        let target = yaw_of(facing);
        let step = if rate.is_finite() && rate > 0.0 && dt.is_finite() && dt > 0.0 {
            rate * dt
        } else {
            self.yaw = target;
            return self.yaw;
        };
        // Signed shortest angular difference, in (-Ï€, Ï€].
        let mut difference = (target - self.yaw) % std::f32::consts::TAU;
        if difference > std::f32::consts::PI {
            difference -= std::f32::consts::TAU;
        } else if difference <= -std::f32::consts::PI {
            difference += std::f32::consts::TAU;
        }
        let difference = if difference.abs() <= step {
            difference
        } else {
            difference.signum() * step
        };
        self.yaw = (self.yaw + difference).rem_euclid(std::f32::consts::TAU);
        self.yaw
    }
}

/// Yaw (about +Y, from +Z towards +X) that turns the model's +Z into the
/// horizontal projection of `facing`; a zero or non-finite facing is +Z.
fn yaw_of(facing: Vec3) -> f32 {
    let facing = Vec3::new(facing.x, 0.0, facing.z);
    if facing.is_finite() && facing.length_squared() > 0.0 {
        let facing = facing.normalize();
        facing.x.atan2(facing.z).rem_euclid(std::f32::consts::TAU)
    } else {
        0.0
    }
}

/// A yaw about `centre` (as a point transform and the matching rotation
/// for normals).
pub(super) fn yaw_about(yaw: f32, centre: [f32; 3]) -> (Mat4, Quat) {
    let rotation = Quat::from_rotation_y(yaw);
    let centre = Vec3::from(centre);
    (
        Mat4::from_translation(centre)
            * Mat4::from_quat(rotation)
            * Mat4::from_translation(-centre),
        rotation,
    )
}

/// A yaw about `centre` that turns +Z into `facing` (both horizontal), as
/// a point transform and the matching rotation for normals. A zero or
/// non-finite facing leaves the body unturned.
pub(super) fn turn_to_facing(facing: Vec3, centre: [f32; 3]) -> (Mat4, Quat) {
    yaw_about(yaw_of(facing), centre)
}

/// Idle/walk locomotion of the character's mesh (ROADMAP M7 Ð¿.6â€“7, no
/// root-motion graph): a walk weight that moves linearly towards 1 while
/// the character moves and towards 0 while it stands, at a bounded rate so
/// a direction change never pops the pose. The idle pose may be a clip or
/// the bind pose (rest). Host presentation state like [`FacingYaw`]: never
/// saved, never affects collision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Locomotion {
    walk_weight: f32,
    /// Weight per second the blend moves by (`fade_seconds = 1 / rate`).
    fade_rate: f32,
}

impl Locomotion {
    /// A fresh locomotion standing still (`walk_weight = 0`).
    pub fn idle(fade_seconds: f32) -> Self {
        Self {
            walk_weight: 0.0,
            fade_rate: if fade_seconds.is_finite() && fade_seconds > 0.0 {
                1.0 / fade_seconds
            } else {
                f32::INFINITY
            },
        }
    }

    /// The current walk weight in `0..=1`.
    pub fn walk_weight(&self) -> f32 {
        self.walk_weight
    }

    /// Whether the character reads as walking (weight past the middle).
    pub fn is_walking(&self) -> bool {
        self.walk_weight > 0.5
    }

    /// Move the weight towards `moving` (1) or idle (0) by at most
    /// `dt / fade_seconds`; a non-positive or non-finite `dt` leaves it.
    pub fn advance(&mut self, moving: bool, dt: f32) -> f32 {
        let target = if moving { 1.0 } else { 0.0 };
        if !(dt.is_finite() && dt > 0.0) {
            return self.walk_weight;
        }
        let step = (dt * self.fade_rate).min(1.0);
        let difference = target - self.walk_weight;
        self.walk_weight = if difference.abs() <= step {
            target
        } else {
            self.walk_weight + difference.signum() * step
        };
        self.walk_weight
    }

    /// The pose to draw with: the walk clip sampled at `time` (the caller
    /// loops it) weighted by the walk weight against the idle pose â€” the
    /// `idle` clip sampled at the same time when the asset has one, the
    /// bind pose otherwise.
    pub fn pose(
        &self,
        model: &luxury_scene::StaticModel,
        asset: Uuid,
        idle: Option<&luxury_scene::Animation>,
        walk: &luxury_scene::Animation,
        time: f32,
    ) -> MeshPose {
        let nodes = model.nodes.len();
        let walk_pose = model.sample_clip(walk, time % walk.duration());
        let idle_pose = match idle {
            Some(idle) => model.sample_clip(idle, time % idle.duration().max(f32::MIN_POSITIVE)),
            None => vec![None; nodes],
        };
        MeshPose {
            asset,
            worlds: model.posed_worlds(&model.blend_poses(
                &idle_pose,
                &walk_pose,
                self.walk_weight,
            )),
        }
    }
}

/// A sampled clip applied to one asset's model: the posed model-space
/// transform of every node, as [`luxury_scene::StaticModel::posed_worlds`]
/// returns from a sample. The host samples (`clip.sample(time % duration,
/// node_count)`), the mesh path only places vertices.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshPose {
    /// The asset whose model the pose belongs to.
    pub asset: Uuid,
    /// `worlds[node]`: the node's model-space transform under the pose.
    pub worlds: Vec<Mat4>,
}
