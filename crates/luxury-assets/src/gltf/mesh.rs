//! glTF 2.0 geometry, tangent generation, skinning, animation, and node graph builders.
use super::parse::{
    read_floats, read_indices, read_joints, read_mat4, read_vec2, read_vec3, read_vec4,
};
use super::schema::{JsonIndex, malformed};
use super::{
    Animation, Channel, ChannelValues, GltfError, MAX_DEPTH, MAX_INDICES, MAX_JOINTS, MAX_KEYS,
    MAX_VERTICES, Mesh, Node, Primitive, Skin, SkinWeights, TrsPath,
};
use glam::{Mat4, Quat, Vec3};

// --------------------------------------------------------------------- meshes

pub(super) fn build_meshes(index: &JsonIndex, views: &[&[u8]]) -> Result<Vec<Mesh>, GltfError> {
    let mut total_vertices = 0usize;
    let mut total_indices = 0usize;
    let mut out = Vec::with_capacity(index.meshes.len());
    for mesh in &index.meshes {
        if !mesh.weights.is_empty() {
            return Err(GltfError::Unsupported("meshes[].weights (morph targets)"));
        }
        if mesh.primitives.is_empty() {
            return Err(malformed("meshes[].primitives is empty"));
        }
        let mut primitives = Vec::with_capacity(mesh.primitives.len());
        for prim in &mesh.primitives {
            if !prim.extensions.is_empty() {
                return Err(GltfError::Unsupported("meshes[].primitives[].extensions"));
            }
            if !prim.targets.is_empty() {
                return Err(GltfError::Unsupported(
                    "meshes[].primitives[].targets (morph targets)",
                ));
            }
            if prim.mode.unwrap_or(4) != 4 {
                return Err(GltfError::Unsupported(
                    "meshes[].primitives[].mode (only 4 = triangles)",
                ));
            }
            for name in prim.attributes.keys() {
                if !matches!(
                    name.as_str(),
                    "POSITION" | "NORMAL" | "TANGENT" | "TEXCOORD_0" | "JOINTS_0" | "WEIGHTS_0"
                ) {
                    return Err(GltfError::Unsupported(
                        "meshes[].primitives[].attributes (only POSITION, NORMAL, TANGENT, TEXCOORD_0, JOINTS_0, WEIGHTS_0)",
                    ));
                }
            }
            let attribute = |name: &str| {
                prim.attributes.get(name).copied().ok_or_else(|| {
                    malformed("primitives[].attributes lacks POSITION/NORMAL/TEXCOORD_0")
                })
            };
            let positions = read_vec3(&index.accessors, views, attribute("POSITION")?)?;
            let normals = read_vec3(&index.accessors, views, attribute("NORMAL")?)?;
            let uvs = read_vec2(&index.accessors, views, attribute("TEXCOORD_0")?)?;
            let count = positions.len();
            if normals.len() != count || uvs.len() != count {
                return Err(malformed("primitive attribute counts differ"));
            }
            if positions.iter().chain(&normals).any(|v| !v.is_finite())
                || uvs.iter().flatten().any(|v| !v.is_finite())
            {
                return Err(malformed("primitive attribute contains NaN"));
            }
            // Skinning data: either both attributes or neither, on every
            // vertex, with each vertex's weights summing to one.
            let skin = match (
                prim.attributes.get("JOINTS_0"),
                prim.attributes.get("WEIGHTS_0"),
            ) {
                (None, None) => None,
                (Some(joints), Some(weights)) => {
                    let joints = read_joints(&index.accessors, views, *joints)?;
                    let weights = read_vec4(&index.accessors, views, *weights)?;
                    if joints.len() != count || weights.len() != count {
                        return Err(malformed("primitive skin attribute counts differ"));
                    }
                    if weights.iter().flatten().any(|w| !w.is_finite() || *w < 0.0) {
                        return Err(malformed(
                            "WEIGHTS_0 contains a negative or non-finite weight",
                        ));
                    }
                    let sums: Vec<f32> = weights.iter().map(|w| w.iter().sum()).collect();
                    if sums.iter().any(|sum| (sum - 1.0).abs() > 1e-3) {
                        return Err(malformed("WEIGHTS_0 do not sum to one per vertex"));
                    }
                    #[cfg(test)]
                    eprintln!("skin weights {weights:?}");
                    Some(SkinWeights { joints, weights })
                }
                _ => {
                    return Err(malformed(
                        "primitives[].attributes: JOINTS_0 and WEIGHTS_0 come together",
                    ));
                }
            };
            let indices = match prim.indices {
                Some(accessor) => read_indices(&index.accessors, views, accessor)?,
                None => (0..u32::try_from(count).map_err(|_| GltfError::TooLarge("vertices"))?)
                    .collect(),
            };
            if indices.len() % 3 != 0 {
                return Err(malformed("primitive indices are not a triangle list"));
            }
            if indices.iter().any(|&i| i as usize >= count) {
                return Err(malformed("primitive index out of range"));
            }
            let tangents = match prim.attributes.get("TANGENT") {
                Some(&accessor) => {
                    let t = read_vec4(&index.accessors, views, accessor)?;
                    if t.len() != count {
                        return Err(malformed("primitive TANGENT count differs from POSITION"));
                    }
                    if t.iter().flatten().any(|v| !v.is_finite()) {
                        return Err(malformed("primitive TANGENT contains NaN"));
                    }
                    t
                }
                None => generate_tangents(&positions, &normals, &uvs, &indices),
            };
            total_vertices += count;
            total_indices += indices.len();
            if total_vertices > MAX_VERTICES {
                return Err(GltfError::TooLarge("vertices"));
            }
            if total_indices > MAX_INDICES {
                return Err(GltfError::TooLarge("indices"));
            }
            let resolve_tex = |tex_idx: usize| -> Result<usize, GltfError> {
                let texture = index
                    .textures
                    .get(tex_idx)
                    .ok_or_else(|| malformed("materials texture.index out of range"))?;
                if !texture.extensions.is_empty() {
                    return Err(GltfError::Unsupported("textures[].extensions"));
                }
                let src = texture
                    .source
                    .ok_or_else(|| malformed("textures[].source"))?;
                if src >= index.images.len() {
                    return Err(malformed("textures[].source image index"));
                }
                Ok(src)
            };
            let (
                base_color,
                normal_texture,
                normal_scale,
                metallic_roughness_texture,
                occlusion_texture,
                occlusion_strength,
                emissive_texture,
                emissive_factor,
                base_color_factor,
                metallic,
                roughness,
            ) =
                match prim.material {
                    Some(material) => {
                        let material = index
                            .materials
                            .get(material)
                            .ok_or_else(|| malformed("primitives[].material"))?;
                        let pbr = material.pbr_metallic_roughness.as_ref().ok_or(
                            GltfError::Unsupported("materials without pbrMetallicRoughness"),
                        )?;
                        let texture = pbr
                            .base_color_texture
                            .as_ref()
                            .map(|info| resolve_tex(info.index))
                            .transpose()?;
                        let mr_texture = pbr
                            .metallic_roughness_texture
                            .as_ref()
                            .map(|info| resolve_tex(info.index))
                            .transpose()?;
                        let normal_tex = material
                            .normal_texture
                            .as_ref()
                            .map(|info| resolve_tex(info.index))
                            .transpose()?;
                        let normal_scale = material
                            .normal_texture
                            .as_ref()
                            .and_then(|info| info.scale)
                            .unwrap_or(1.0);
                        if !normal_scale.is_finite() {
                            return Err(malformed("materials.normalTexture.scale"));
                        }
                        let occlusion_tex = material
                            .occlusion_texture
                            .as_ref()
                            .map(|info| resolve_tex(info.index))
                            .transpose()?;
                        let occlusion_strength = material
                            .occlusion_texture
                            .as_ref()
                            .and_then(|info| info.strength)
                            .unwrap_or(1.0);
                        if !occlusion_strength.is_finite()
                            || !(0.0..=1.0).contains(&occlusion_strength)
                        {
                            return Err(malformed("materials.occlusionTexture.strength"));
                        }
                        let emissive_tex = material
                            .emissive_texture
                            .as_ref()
                            .map(|info| resolve_tex(info.index))
                            .transpose()?;
                        let emissive_factor = material.emissive_factor.unwrap_or([0.0; 3]);
                        if !emissive_factor.iter().all(|v| v.is_finite() && *v >= 0.0) {
                            return Err(malformed("materials.emissiveFactor"));
                        }
                        // glTF defaults: 1.0 when unspecified.
                        let (metallic, roughness) = (
                            pbr.metallic_factor.unwrap_or(1.0),
                            pbr.roughness_factor.unwrap_or(1.0),
                        );
                        if !(0.0..=1.0).contains(&metallic) || !metallic.is_finite() {
                            return Err(malformed("materials.metallicFactor"));
                        }
                        if !(0.0..=1.0).contains(&roughness) || !roughness.is_finite() {
                            return Err(malformed("materials.roughnessFactor"));
                        }
                        (
                            texture,
                            normal_tex,
                            normal_scale,
                            mr_texture,
                            occlusion_tex,
                            occlusion_strength,
                            emissive_tex,
                            emissive_factor,
                            pbr.base_color_factor.unwrap_or([1.0; 4]),
                            metallic,
                            roughness,
                        )
                    }
                    None => (
                        None, None, 1.0, None, None, 1.0, None, [0.0; 3], [1.0; 4], 1.0, 1.0,
                    ),
                };
            if !base_color_factor.iter().all(|v| v.is_finite()) {
                return Err(malformed("materials.baseColorFactor contains NaN"));
            }
            primitives.push(Primitive {
                positions,
                normals,
                tangents,
                uvs,
                indices,
                base_color,
                normal_texture,
                normal_scale,
                metallic_roughness_texture,
                occlusion_texture,
                occlusion_strength,
                emissive_texture,
                emissive_factor,
                base_color_factor,
                metallic,
                roughness,
                skin,
            });
        }
        out.push(Mesh {
            name: mesh.name.clone(),
            primitives,
        });
    }
    Ok(out)
}

// --------------------------------------------------------------------- nodes

pub(super) type NodeTree = (Vec<Node>, Vec<Mat4>, Vec<usize>);

/// The animations table: every channel's sampler validated (node in range,
/// a TRS path, LINEAR interpolation, key times strictly increasing, finite,
/// starting at zero or later, as many values as times, rotations unit
/// length), and no node property driven twice by one clip.
pub(super) fn build_animations(
    index: &JsonIndex,
    views: &[&[u8]],
) -> Result<Vec<Animation>, GltfError> {
    let mut animations = Vec::with_capacity(index.animations.len());
    for animation in &index.animations {
        let mut channels = Vec::with_capacity(animation.channels.len());
        let mut driven: Vec<(usize, TrsPath)> = Vec::new();
        for channel in &animation.channels {
            let sampler = animation
                .samplers
                .get(channel.sampler)
                .ok_or_else(|| malformed("animations[].channels[].sampler out of range"))?;
            if channel.target.node >= index.nodes.len() {
                return Err(malformed(
                    "animations[].channels[].target.node out of range",
                ));
            }
            let path = match channel.target.path.as_str() {
                "translation" => TrsPath::Translation,
                "rotation" => TrsPath::Rotation,
                "scale" => TrsPath::Scale,
                "weights" => {
                    return Err(GltfError::Unsupported(
                        "animations[].channels[].target.path weights (morph targets)",
                    ));
                }
                _ => return Err(malformed("animations[].channels[].target.path")),
            };
            let interpolation = match sampler.interpolation.as_deref() {
                None | Some("LINEAR") => super::Interpolation::Linear,
                Some("STEP") => super::Interpolation::Step,
                Some("CUBICSPLINE") => super::Interpolation::CubicSpline,
                _ => {
                    return Err(GltfError::Unsupported(
                        "animations[].samplers[].interpolation",
                    ));
                }
            };
            if driven
                .iter()
                .any(|&(node, driven_path)| node == channel.target.node && driven_path == path)
            {
                return Err(malformed(
                    "animations[].channels drive one node property twice",
                ));
            }
            driven.push((channel.target.node, path));
            let times = read_floats(&index.accessors, views, sampler.input, 1)?;
            if times.len() < 2 {
                return Err(malformed(
                    "animations[].samplers[].input needs at least two keys",
                ));
            }
            if times.len() > MAX_KEYS {
                return Err(GltfError::TooLarge("animations[].samplers[].input"));
            }
            if times[0] < 0.0 || times.windows(2).any(|w| w[1] <= w[0]) {
                return Err(malformed(
                    "animations[].samplers[].input times must increase from zero",
                ));
            }
            let values = match path {
                TrsPath::Translation => {
                    let values = read_vec3(&index.accessors, views, sampler.output)?;
                    if values.iter().any(|v| !v.is_finite()) {
                        return Err(malformed("animations[].samplers[].output contains NaN"));
                    }
                    ChannelValues::Translations(values)
                }
                TrsPath::Rotation => {
                    let flat = read_floats(&index.accessors, views, sampler.output, 4)?;
                    let (chunks, _) = flat.as_chunks::<4>();
                    let mut rotations = Vec::with_capacity(chunks.len());
                    for raw in chunks {
                        let q = Quat::from_xyzw(raw[0], raw[1], raw[2], raw[3]);
                        if !q.is_finite() {
                            return Err(malformed("animations[].samplers[].output contains NaN"));
                        }
                        if interpolation == super::Interpolation::CubicSpline {
                            // Keep spline tangents unnormalized; normalize quaternion value slot below.
                            rotations.push(q);
                        } else {
                            let length = q.length();
                            if length < 1e-6 {
                                return Err(malformed(
                                    "animations[].samplers[].output rotation is not unit length",
                                ));
                            }
                            rotations.push(q / length);
                        }
                    }
                    if interpolation == super::Interpolation::CubicSpline {
                        for (idx, q) in rotations.iter_mut().enumerate() {
                            if idx % 3 == 1 {
                                let length = q.length();
                                if length < 1e-6 {
                                    return Err(malformed(
                                        "animations[].samplers[].output rotation is not unit length",
                                    ));
                                }
                                *q /= length;
                            }
                        }
                    }
                    ChannelValues::Rotations(rotations)
                }
                TrsPath::Scale => {
                    let values = read_vec3(&index.accessors, views, sampler.output)?;
                    if values.iter().any(|v| !v.is_finite()) {
                        return Err(malformed("animations[].samplers[].output contains NaN"));
                    }
                    ChannelValues::Scales(values)
                }
            };
            let count = match &values {
                ChannelValues::Translations(v) | ChannelValues::Scales(v) => v.len(),
                ChannelValues::Rotations(v) => v.len(),
            };
            let expected = if interpolation == super::Interpolation::CubicSpline {
                times.len() * 3
            } else {
                times.len()
            };
            if count != expected {
                return Err(malformed(
                    "animations[].samplers output count differs from input",
                ));
            }
            channels.push(Channel {
                node: channel.target.node,
                path,
                interpolation,
                times,
                values,
            });
        }
        animations.push(Animation {
            name: animation.name.clone(),
            channels,
        });
    }
    Ok(animations)
}

/// The skins table: joints validated as node indices, inverse bind matrices
/// read (identity when the skin omits them, as glTF specifies), and the
/// joints within the palette budget.
pub(super) fn build_skins(index: &JsonIndex, views: &[&[u8]]) -> Result<Vec<Skin>, GltfError> {
    let mut skins = Vec::with_capacity(index.skins.len());
    for skin in &index.skins {
        if skin.joints.is_empty() {
            return Err(malformed("skins[].joints is empty"));
        }
        if skin.joints.len() > MAX_JOINTS {
            return Err(GltfError::Unsupported(
                "skins[].joints (more than 64 joints)",
            ));
        }
        for joint in &skin.joints {
            if *joint >= index.nodes.len() {
                return Err(malformed("skins[].joints out of range"));
            }
        }
        let inverse_bind = match skin.inverse_bind_matrices {
            Some(accessor) => {
                let matrices = read_mat4(&index.accessors, views, accessor)?;
                if matrices.len() != skin.joints.len() {
                    return Err(malformed(
                        "skins[].inverseBindMatrices count differs from joints",
                    ));
                }
                if matrices
                    .iter()
                    .any(|m| m.to_cols_array().iter().any(|v| !v.is_finite()))
                {
                    return Err(malformed("skins[].inverseBindMatrices contains NaN"));
                }
                matrices
            }
            None => vec![Mat4::IDENTITY; skin.joints.len()],
        };
        skins.push(Skin {
            name: skin.name.clone(),
            joints: skin.joints.clone(),
            inverse_bind,
        });
    }
    Ok(skins)
}

pub(super) fn build_nodes(
    index: &JsonIndex,
    skins: &[Skin],
    meshes: &[Mesh],
) -> Result<NodeTree, GltfError> {
    let mut nodes = Vec::with_capacity(index.nodes.len());
    for json in &index.nodes {
        // A skinned node names a skin; its mesh must then carry joint data
        // (checked per primitive below). A skin on a node without a mesh
        // names nothing to skin.
        if let Some(skin) = json.skin {
            if skin >= skins.len() {
                return Err(malformed("nodes[].skin out of range"));
            }
            if json.mesh.is_none() {
                return Err(malformed("nodes[].skin on a node without a mesh"));
            }
        }
        if !json.extensions.is_empty() {
            return Err(GltfError::Unsupported("nodes[].extensions"));
        }
        if json.mesh.is_some_and(|m| m >= index.meshes.len()) {
            return Err(malformed("nodes[].mesh out of range"));
        }
        let local = match (json.matrix, json.translation, json.rotation, json.scale) {
            (Some(m), None, None, None) => Mat4::from_cols_array(&m),
            (None, t, r, s) => Mat4::from_scale_rotation_translation(
                Vec3::from(s.unwrap_or([1.0; 3])),
                {
                    let q = r.unwrap_or([0.0, 0.0, 0.0, 1.0]);
                    Quat::from_xyzw(q[0], q[1], q[2], q[3])
                },
                Vec3::from(t.unwrap_or([0.0; 3])),
            ),
            _ => return Err(malformed("nodes[] mixes matrix with TRS")),
        };
        for child in &json.children {
            if *child >= index.nodes.len() {
                return Err(malformed("nodes[].children out of range"));
            }
        }
        nodes.push(Node {
            name: json.name.clone(),
            mesh: json.mesh,
            local,
            children: json.children.clone(),
        });
    }
    // Every primitive of a skinned node's mesh carries joint data, and no
    // unskinned mesh does: a vertex without weights would collapse to the
    // origin under the skinning formula, and weights on a rigid mesh name
    // joints nobody evaluates.
    for (node, json) in nodes.iter().zip(&index.nodes) {
        let Some(mesh) = node.mesh else {
            continue;
        };
        let skinned = json.skin.is_some();
        for primitive in &meshes[mesh].primitives {
            if primitive.skin.is_some() != skinned {
                return Err(malformed(
                    "nodes[].skin and JOINTS_0/WEIGHTS_0 must come together on the node's mesh",
                ));
            }
            // Every vertex joint names a joint of this skin's palette.
            if let (Some(skin), Some(weights)) = (json.skin, &primitive.skin) {
                let palette = skins[skin].joints.len();
                if weights
                    .joints
                    .iter()
                    .flatten()
                    .any(|&joint| joint as usize >= palette)
                {
                    return Err(malformed("JOINTS_0 index out of range"));
                }
            }
        }
    }
    let roots = match index.scene {
        Some(i) => index
            .scenes
            .get(i)
            .ok_or_else(|| malformed("scene out of range"))?
            .nodes
            .clone(),
        None => index
            .scenes
            .first()
            .map(|s| s.nodes.clone())
            .unwrap_or_default(),
    };
    for root in &roots {
        if *root >= nodes.len() {
            return Err(malformed("scenes[].nodes out of range"));
        }
    }
    let mut world = vec![Mat4::IDENTITY; nodes.len()];
    let mut state = vec![0u8; nodes.len()];
    for root in &roots {
        resolve(*root, Mat4::IDENTITY, &nodes, &mut world, &mut state, 0)?;
    }
    Ok((nodes, world, roots))
}

/// Depth-first world transform resolution. `state` is 0 = unvisited, 1 = on
/// the current path (a cycle is invalid glTF), 2 = resolved.
fn resolve(
    node: usize,
    parent: Mat4,
    nodes: &[Node],
    world: &mut [Mat4],
    state: &mut [u8],
    depth: usize,
) -> Result<(), GltfError> {
    if depth > MAX_DEPTH {
        return Err(malformed("node hierarchy is too deep"));
    }
    match state[node] {
        1 => return Err(malformed("node hierarchy contains a cycle")),
        // A node under several parents has no single world transform without
        // instancing; diagnosed rather than silently merged.
        2 => return Err(GltfError::Unsupported("nodes shared by several parents")),
        _ => {}
    }
    state[node] = 1;
    let transform = parent * nodes[node].local;
    world[node] = transform;
    for child in nodes[node].children.clone() {
        resolve(child, transform, nodes, world, state, depth + 1)?;
    }
    state[node] = 2;
    Ok(())
}

/// Deterministically builds orthogonal vertex tangents `[tx, ty, tz, sign]`
/// from triangle positions, normals, and UVs when `TANGENT` is absent.
fn generate_tangents(
    positions: &[Vec3],
    normals: &[Vec3],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    let count = positions.len();
    let mut tan1 = vec![Vec3::ZERO; count];
    let mut tan2 = vec![Vec3::ZERO; count];
    for tri in indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let e1 = positions[i1] - positions[i0];
        let e2 = positions[i2] - positions[i0];
        let du1 = uvs[i1][0] - uvs[i0][0];
        let dv1 = uvs[i1][1] - uvs[i0][1];
        let du2 = uvs[i2][0] - uvs[i0][0];
        let dv2 = uvs[i2][1] - uvs[i0][1];
        let denom = du1 * dv2 - du2 * dv1;
        if denom.abs() <= 1e-12 || !denom.is_finite() {
            continue;
        }
        let r = 1.0 / denom;
        let sdir = (e1 * dv2 - e2 * dv1) * r;
        let tdir = (e2 * du1 - e1 * du2) * r;
        tan1[i0] += sdir;
        tan1[i1] += sdir;
        tan1[i2] += sdir;
        tan2[i0] += tdir;
        tan2[i1] += tdir;
        tan2[i2] += tdir;
    }
    (0..count)
        .map(|i| {
            let n = normals[i].normalize_or_zero();
            let t_raw = tan1[i];
            let ortho = (t_raw - n * n.dot(t_raw))
                .try_normalize()
                .unwrap_or_else(|| {
                    let fallback = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
                    n.cross(fallback).normalize_or_zero()
                });
            let handedness = if n.cross(ortho).dot(tan2[i]) < 0.0 {
                -1.0
            } else {
                1.0
            };
            [ortho.x, ortho.y, ortho.z, handedness]
        })
        .collect()
}
