use super::*;
use pose::{fit_body_transform, fit_transform, subtree, turn_to_facing, vertex_matrix, yaw_about};

/// Mesh frames for every body of `world` that carries an asset binding, in
/// body-id order. Bodies without a binding are not the caller's concern here
/// (they are drawn as boxes by the sprite path). Shading uses
/// [`effective_light`]. The character's mesh is turned instantly to the
/// runtime's facing; see [`mesh_frames_turned`] for the smoothed variant.
pub fn mesh_frames(
    world: &World3D,
    models: &[ModelAsset],
    view: &CameraView3D,
    aspect: f32,
) -> Result<Vec<MeshFrame>, MeshBindError> {
    mesh_frames_turned(world, models, view, aspect, None)
}

/// Cached instanced equivalent of [`mesh_frames_turned`], keeping rigid meshes
/// in local space with per-instance `model_matrix` / `normal_matrix`.
pub fn mesh_instances_turned(
    cache: &mut ModelRenderCache,
    world: &World3D,
    models: &[ModelAsset],
    view: &CameraView3D,
    aspect: f32,
    yaw: Option<f32>,
) -> Result<Vec<MeshInstance>, MeshBindError> {
    build_instances(cache, world, models, view, aspect, yaw, None)
}

/// Cached instanced equivalent of [`mesh_frames_posed`].
pub fn mesh_instances_posed(
    cache: &mut ModelRenderCache,
    world: &World3D,
    models: &[ModelAsset],
    view: &CameraView3D,
    aspect: f32,
    yaw: Option<f32>,
    pose: &MeshPose,
) -> Result<Vec<MeshInstance>, MeshBindError> {
    build_instances(cache, world, models, view, aspect, yaw, Some(pose))
}

fn normal_matrix_from(model: Mat4) -> [[f32; 3]; 3] {
    let m3 = Mat3::from_mat4(model);
    let det = m3.determinant();
    if det.is_finite() && det.abs() > 1e-12 {
        m3.inverse().transpose().to_cols_array_2d()
    } else {
        IDENTITY_NORMAL_MATRIX
    }
}

fn cull_instances_in_frustum(instances: &mut [MeshInstance], view_projection: [[f32; 4]; 4]) {
    if instances.is_empty() {
        return;
    }
    let frustum = FrustumPlanes::from_view_projection(view_projection);
    if instances.len() < 16 {
        for inst in instances {
            inst.visible_in_camera = inst.intersects_frustum(&frustum);
        }
    } else {
        let visibility =
            parallel_scope_map(instances, 8, |_, inst| inst.intersects_frustum(&frustum));
        for (inst, visible) in instances.iter_mut().zip(visibility) {
            inst.visible_in_camera = visible;
        }
    }
}

fn build_instances(
    cache: &mut ModelRenderCache,
    world: &World3D,
    models: &[ModelAsset],
    view: &CameraView3D,
    aspect: f32,
    yaw: Option<f32>,
    pose: Option<&MeshPose>,
) -> Result<Vec<MeshInstance>, MeshBindError> {
    build_instances_for_bodies(
        cache,
        world.character_id(),
        world.character_facing(),
        world.bodies(),
        models,
        view,
        aspect,
        yaw,
        pose,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_instances_for_bodies(
    cache: &mut ModelRenderCache,
    char_id: Option<Uuid>,
    char_facing: Vec3,
    bodies: impl IntoIterator<Item = (Uuid, Body3D)>,
    models: &[ModelAsset],
    view: &CameraView3D,
    aspect: f32,
    yaw: Option<f32>,
    pose: Option<&MeshPose>,
) -> Result<Vec<MeshInstance>, MeshBindError> {
    let view_projection = view
        .view_projection(aspect)
        .map_err(MeshBindError::Camera)?;
    let mut instances = Vec::new();
    for (id, body) in bodies {
        let Some(binding) = body.asset else {
            continue;
        };
        let model_asset = models
            .iter()
            .find(|asset| asset.id == binding.asset_id)
            .ok_or(MeshBindError::MissingAsset(binding.asset_id))?;
        let model = &model_asset.model;
        if !model.node_has_geometry(binding.node) {
            return Err(MeshBindError::NodeWithoutMesh {
                asset: binding.asset_id,
                node: binding.node,
            });
        }
        let [bmin, bmax] = cache
            .cached_bounds(binding.asset_id, model, binding.node)
            .ok_or(MeshBindError::NodeWithoutMesh {
                asset: binding.asset_id,
                node: binding.node,
            })?;
        let to_body = fit_body_transform(bmin, bmax, &body);

        let posed = match pose {
            Some(pose) if pose.asset == binding.asset_id => {
                if pose.worlds.len() != model.nodes.len() {
                    return Err(MeshBindError::PoseLength {
                        asset: binding.asset_id,
                        expected: model.nodes.len(),
                        got: pose.worlds.len(),
                    });
                }
                Some(pose.worlds.as_slice())
            }
            _ => None,
        };

        let (turn, _) = if char_id == Some(id) {
            match yaw {
                Some(yaw) => yaw_about(yaw, body.aabb.center()),
                None => turn_to_facing(char_facing, body.aabb.center()),
            }
        } else {
            turn_to_facing(Vec3::new(0.0, 0.0, 1.0), body.aabb.center())
        };
        let body_world = turn * to_body;

        let order = cache.cached_subtree(binding.asset_id, model, binding.node);
        for current in order {
            let Some(mesh_index) = model.nodes[current].mesh else {
                continue;
            };
            let is_skinned = model.node_skins[current].is_some();
            let prim_count = model.meshes[mesh_index].primitives.len();
            for prim_index in 0..prim_count {
                let cached = cache.cached_primitive(
                    binding.asset_id,
                    model,
                    current,
                    mesh_index,
                    prim_index,
                )?;
                if let (Some(skin_idx), Some(skin_verts), Some(worlds)) = (
                    model.node_skins[current],
                    cached.skin_vertices.as_ref(),
                    posed,
                ) {
                    let mut palette = IDENTITY_SKIN_PALETTE;
                    let skin = &model.skins[skin_idx];
                    for (slot, &joint_node) in skin.joints.iter().enumerate().take(MAX_SKIN_JOINTS)
                    {
                        palette[slot] = model
                            .skin_matrix(skin_idx, slot, &worlds[joint_node])
                            .to_cols_array_2d();
                    }
                    // Pad rest-pose bounds conservatively so swinging animated limbs
                    // stay inside camera frustum and shadow volume bounds.
                    let pad = 0.25f32;
                    let padded_bounds = [
                        [
                            cached.local_bounds[0][0] - pad,
                            cached.local_bounds[0][1] - pad,
                            cached.local_bounds[0][2] - pad,
                        ],
                        [
                            cached.local_bounds[1][0] + pad,
                            cached.local_bounds[1][1] + pad,
                            cached.local_bounds[1][2] + pad,
                        ],
                    ];
                    instances.push(MeshInstance {
                        geometry_id: cached.geometry_id,
                        texture_id: cached.texture_id,
                        mesh: cached.local_mesh,
                        texture: cached.texture,
                        texture_mips: cached.texture_mips,
                        model_matrix: body_world.to_cols_array_2d(),
                        normal_matrix: normal_matrix_from(body_world),
                        dynamic_geometry: false,
                        local_bounds: Some(padded_bounds),
                        visible_in_camera: true,
                        skin_vertices: Some(Arc::clone(skin_verts)),
                        skin_matrices: Some(Arc::new(palette)),
                        material: cached.material,
                    });
                } else {
                    let to_model = match posed {
                        Some(worlds) if !is_skinned => worlds[current],
                        _ => model.node_to_model(current),
                    };
                    let model_matrix = body_world * to_model;
                    instances.push(MeshInstance {
                        geometry_id: cached.geometry_id,
                        texture_id: cached.texture_id,
                        mesh: cached.local_mesh,
                        texture: cached.texture,
                        texture_mips: cached.texture_mips,
                        model_matrix: model_matrix.to_cols_array_2d(),
                        normal_matrix: normal_matrix_from(model_matrix),
                        dynamic_geometry: false,
                        local_bounds: Some(cached.local_bounds),
                        visible_in_camera: true,
                        skin_vertices: None,
                        skin_matrices: None,
                        material: cached.material,
                    });
                }
            }
        }
    }
    cull_instances_in_frustum(&mut instances, view_projection);
    Ok(instances)
}

/// [`mesh_frames`] with the character's yaw taken from `yaw` (a
/// [`FacingYaw`] advanced by the caller) instead of the runtime's facing.
/// `None` turns instantly; props never turn either way.
pub fn mesh_frames_turned(
    world: &World3D,
    models: &[ModelAsset],
    view: &CameraView3D,
    aspect: f32,
    yaw: Option<f32>,
) -> Result<Vec<MeshFrame>, MeshBindError> {
    build_frames(world, models, view, aspect, yaw, None)
}

/// [`mesh_frames_turned`] with every body bound to `pose.asset` drawn in
/// that sampled pose (M7-29): a skinned node's vertices go through the
/// skinning sum under the posed joint transforms, a rigid node's through
/// its posed transform. The fit stays the rest-pose one, so an animated
/// mesh moves inside its box.
pub fn mesh_frames_posed(
    world: &World3D,
    models: &[ModelAsset],
    view: &CameraView3D,
    aspect: f32,
    yaw: Option<f32>,
    pose: &MeshPose,
) -> Result<Vec<MeshFrame>, MeshBindError> {
    build_frames(world, models, view, aspect, yaw, Some(pose))
}

fn build_frames(
    world: &World3D,
    models: &[ModelAsset],
    view: &CameraView3D,
    aspect: f32,
    yaw: Option<f32>,
    pose: Option<&MeshPose>,
) -> Result<Vec<MeshFrame>, MeshBindError> {
    // The frames are world-space; the camera projects them on the GPU. A
    // degenerate camera is still refused here by name, before any frame is
    // built, so a caller that never renders sees the same error.
    view.view_projection(aspect)
        .map_err(MeshBindError::Camera)?;
    let char_id = world.character_id();
    let char_facing = world.character_facing();
    let mesh_bodies: Vec<(Uuid, Body3D)> = world
        .bodies()
        .filter(|(_, body)| body.asset.is_some())
        .collect();
    let per_body = parallel_scope_map(&mesh_bodies, 1, |_, &(id, body)| {
        let Some(binding) = body.asset else {
            return Ok(Vec::new());
        };
        let model = models
            .iter()
            .find(|asset| asset.id == binding.asset_id)
            .ok_or(MeshBindError::MissingAsset(binding.asset_id))?;
        let model = &model.model;
        // Refused by name when the node does not exist or its subtree has
        // no geometry at all (a node may be a pure transform container). The
        // gateway and the project loader refuse the same bindings; this is
        // the last line for a world built without them.
        if !model.node_has_geometry(binding.node) {
            return Err(MeshBindError::NodeWithoutMesh {
                asset: binding.asset_id,
                node: binding.node,
            });
        }
        let to_body =
            fit_transform(model, binding.node, &body).ok_or(MeshBindError::NodeWithoutMesh {
                asset: binding.asset_id,
                node: binding.node,
            })?;
        // The pose of this asset, when the caller sampled one for it; a
        // pose table shorter than the node count is refused by name rather
        // than indexed.
        let posed = match pose {
            Some(pose) if pose.asset == binding.asset_id => {
                if pose.worlds.len() != model.nodes.len() {
                    return Err(MeshBindError::PoseLength {
                        asset: binding.asset_id,
                        expected: model.nodes.len(),
                        got: pose.worlds.len(),
                    });
                }
                Some(pose.worlds.as_slice())
            }
            _ => None,
        };
        // The character's mesh turns to face its last move direction: a yaw
        // about the body's centre from +Z (the model's forward) to the
        // facing - the smoothed yaw when the caller keeps one. Static props
        // never turn.
        let (turn, turn_normal) = if char_id == Some(id) {
            match yaw {
                Some(yaw) => yaw_about(yaw, body.aabb.center()),
                None => turn_to_facing(char_facing, body.aabb.center()),
            }
        } else {
            turn_to_facing(Vec3::new(0.0, 0.0, 1.0), body.aabb.center())
        };
        let mut body_frames = Vec::new();
        // Every mesh of the bound node's subtree, parents first.
        for current in subtree(model, binding.node) {
            let Some(mesh_index) = model.nodes[current].mesh else {
                continue;
            };
            for primitive in &model.meshes[mesh_index].primitives {
                let texture = match primitive.base_color {
                    Some(index) => {
                        let image = model.images.get(index).ok_or(MeshBindError::MissingImage {
                            asset: binding.asset_id,
                            image: index,
                        })?;
                        SpriteTexture {
                            width: image.width,
                            height: image.height,
                            rgba: image.rgba.clone(),
                        }
                    }
                    // Untextured material: a white texture, the tint carries
                    // the colour.
                    None => SpriteTexture {
                        width: 1,
                        height: 1,
                        rgba: vec![255; 4],
                    },
                };
                let vertices = primitive
                    .positions
                    .iter()
                    .zip(&primitive.normals)
                    .zip(&primitive.tangents)
                    .zip(&primitive.uvs)
                    .enumerate()
                    .map(|(vertex, (((position, normal), tangent), uv))| {
                        // A skinned node's vertices go through the skinning
                        // sum (the identity in the bind pose, so the vertices
                        // are in the parent's space; the posed joints
                        // otherwise); a rigid node applies its own transform.
                        let to_model = match posed {
                            Some(worlds) => {
                                vertex_matrix(model, current, worlds, primitive, vertex)
                            }
                            None => model.node_to_model(current),
                        };
                        let world_position = turn.transform_point3(
                            to_body.transform_point3(to_model.transform_point3(*position)),
                        );
                        // Uniform scale keeps directions; the node's own world
                        // rotation and the character's turn apply to the normal.
                        let normal =
                            (turn_normal * to_model.transform_vector3(*normal)).normalize_or_zero();
                        let t_vec = (turn_normal
                            * to_model
                                .transform_vector3(Vec3::new(tangent[0], tangent[1], tangent[2])))
                        .normalize_or_zero();
                        // The glTF factors are linear by spec; the lit mesh
                        // pass shades them on the GPU and the sRGB attachment
                        // encodes the result.
                        let base_color = primitive.base_color_factor;
                        MeshVertex {
                            world: world_position.to_array(),
                            normal: normal.to_array(),
                            tangent: [t_vec.x, t_vec.y, t_vec.z, tangent[3]],
                            uv: *uv,
                            base_color,
                            metallic: primitive.metallic,
                            roughness: primitive.roughness,
                        }
                    })
                    .collect();
                let mesh = MeshDraw {
                    vertices,
                    indices: primitive.indices.clone(),
                };
                mesh.validate()
                    .map_err(|_| MeshBindError::NodeWithoutMesh {
                        asset: binding.asset_id,
                        node: binding.node,
                    })?;
                body_frames.push(MeshFrame { mesh, texture });
            }
        }
        Ok(body_frames)
    });
    let mut frames = Vec::new();
    for chunk in per_body {
        frames.extend(chunk?);
    }
    Ok(frames)
}
