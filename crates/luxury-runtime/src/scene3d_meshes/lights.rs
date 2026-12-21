use super::*;
use pose::MeshBindError;

/// Fits one hard-shadow map around the current posed mesh vertices. Input is
/// the same world-space geometry consumed by the color pass. Empty geometry,
/// nonfinite bounds, and degenerate light directions have no valid fit.
/// The fit tracks geometry per frame; it does not stabilize texels over time.
pub fn fit_mesh_shadow(meshes: &[MeshFrame], toward_light: Vec3) -> Option<DirectionalShadow> {
    let light = toward_light.try_normalize()?;
    let up = if light.y.abs() > 0.99 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let view = Mat4::look_to_rh(Vec3::ZERO, -light, up);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for vertex in meshes.iter().flat_map(|frame| &frame.mesh.vertices) {
        let p = view.transform_point3(Vec3::from_array(vertex.world));
        if !p.is_finite() {
            return None;
        }
        min = min.min(p);
        max = max.max(p);
    }
    finalize_shadow_bounds(view, min, max)
}

/// Fits a directional shadow map around [`MeshInstance`]s using each instance's
/// local bounds + `model_matrix` (8 corners per rigid instance instead of scanning
/// every vertex on CPU), texel-snapped to prevent edge swimming.
pub fn fit_instance_shadow(
    instances: &[MeshInstance],
    toward_light: Vec3,
) -> Option<DirectionalShadow> {
    let (view, min, max) = compute_instance_light_bounds(instances, toward_light)?;
    finalize_shadow_bounds(view, min, max)
}

/// Fits a 4-cascade world-space texel-snapped directional CSM around the camera
/// (`0..16..60..200..700m`, smoothly bounded to scene extents on compact arenas).
pub fn fit_instance_shadow_cascades(
    instances: &[MeshInstance],
    toward_light: Vec3,
    camera_position: Vec3,
    camera_forward: Vec3,
) -> Option<(DirectionalShadow, ShadowCascade)> {
    let (view, scene_min, scene_max) = compute_instance_light_bounds(instances, toward_light)?;
    let far = finalize_shadow_bounds(view, scene_min, scene_max)?;
    let max_xy = ((scene_max.x - scene_min.x).max(scene_max.y - scene_min.y) * 0.5 + 0.5).max(8.0);
    let c0_half = max_xy.min(16.0);
    let c1_half = max_xy.clamp((c0_half * 2.2).min(60.0), 60.0);
    let c2_half = max_xy.clamp((c1_half * 2.4).min(200.0), 200.0);
    let c3_half = max_xy.clamp((c2_half * 2.5).min(700.0), 700.0);
    let res = DirectionalShadow::MAX_RESOLUTION;
    let scene_center_x = (scene_min.x + scene_max.x) * 0.5;
    let scene_center_y = (scene_min.y + scene_max.y) * 0.5;
    let near_z = scene_min.z - 5.0;
    let far_z = scene_max.z + 5.0;
    let fwd = camera_forward.normalize_or_zero();

    let build_cascade = |half: f32| -> Option<[[f32; 4]; 4]> {
        let texel = (half * 2.0) / (res as f32);
        let focus_world = camera_position + fwd * (half * 0.65);
        let focus_ls = view.transform_point3(focus_world);
        let max_offset_x = ((scene_max.x - scene_min.x) * 0.5 - half).max(0.0);
        let max_offset_y = ((scene_max.y - scene_min.y) * 0.5 - half).max(0.0);
        let clamped_x = focus_ls
            .x
            .clamp(scene_center_x - max_offset_x, scene_center_x + max_offset_x);
        let clamped_y = focus_ls
            .y
            .clamp(scene_center_y - max_offset_y, scene_center_y + max_offset_y);
        let snapped_x = (clamped_x / texel).floor() * texel;
        let snapped_y = (clamped_y / texel).floor() * texel;
        let proj = Mat4::orthographic_rh(
            snapped_x - half,
            snapped_x + half,
            snapped_y - half,
            snapped_y + half,
            -far_z,
            -near_z,
        );
        let mat = proj * view;
        mat.is_finite().then(|| mat.to_cols_array_2d())
    };

    let c0_mat = build_cascade(c0_half)?;
    let c1_mat = build_cascade(c1_half)?;
    let c2_mat = if c2_half > max_xy {
        far.light_view_projection
    } else {
        build_cascade(c2_half)?
    };
    let c3_mat = if c3_half > max_xy {
        far.light_view_projection
    } else {
        build_cascade(c3_half)?
    };

    let near = DirectionalShadow {
        light_view_projection: c0_mat,
        resolution: res,
        depth_bias: 0.00022,
    };
    let cascade = ShadowCascade::four_cascades(
        c1_mat,
        c0_half * 1.35,
        c2_mat,
        c1_half * 1.35,
        c3_mat,
        c2_half * 1.35,
    );
    Some((near, cascade))
}

fn compute_instance_light_bounds(
    instances: &[MeshInstance],
    toward_light: Vec3,
) -> Option<(Mat4, Vec3, Vec3)> {
    let light = toward_light.try_normalize()?;
    let up = if light.y.abs() > 0.99 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let view = Mat4::look_to_rh(Vec3::ZERO, -light, up);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for inst in instances {
        let model = Mat4::from_cols_array_2d(&inst.model_matrix);
        let lv = view * model;
        if let Some([bmin, bmax]) = inst.local_bounds {
            for ix in [bmin[0], bmax[0]] {
                for iy in [bmin[1], bmax[1]] {
                    for iz in [bmin[2], bmax[2]] {
                        let p = lv.transform_point3(Vec3::new(ix, iy, iz));
                        if !p.is_finite() {
                            return None;
                        }
                        min = min.min(p);
                        max = max.max(p);
                    }
                }
            }
        } else {
            for vertex in &inst.mesh.vertices {
                let p = lv.transform_point3(Vec3::from_array(vertex.world));
                if !p.is_finite() {
                    return None;
                }
                min = min.min(p);
                max = max.max(p);
            }
        }
    }
    Some((view, min, max))
}

fn finalize_shadow_bounds(view: Mat4, mut min: Vec3, mut max: Vec3) -> Option<DirectionalShadow> {
    // Include at least 5 cm per side for planar meshes; proportional padding
    // keeps edge vertices away from the light clip planes at larger scales.
    let span = max - min;
    if !span.is_finite() {
        return None;
    }
    let padding = (span * 0.05).max(Vec3::splat(0.05));
    min -= padding;
    max += padding;
    if !min.is_finite() || !max.is_finite() || !min.cmplt(max).all() {
        return None;
    }
    let resolution = DirectionalShadow::MAX_RESOLUTION;
    let width = max.x - min.x;
    let height = max.y - min.y;
    let texel_x = (width / resolution as f32).max(1e-6);
    let texel_y = (height / resolution as f32).max(1e-6);
    let cx = ((min.x + max.x) * 0.5 / texel_x).floor() * texel_x;
    let cy = ((min.y + max.y) * 0.5 / texel_y).floor() * texel_y;
    min.x = cx - width * 0.5;
    max.x = cx + width * 0.5;
    min.y = cy - height * 0.5;
    max.y = cy + height * 0.5;

    let projection = Mat4::orthographic_rh(min.x, max.x, min.y, max.y, -max.z, -min.z);
    let matrix = projection * view;
    matrix.is_finite().then(|| DirectionalShadow {
        light_view_projection: matrix.to_cols_array_2d(),
        resolution,
        depth_bias: 0.0004,
    })
}

/// Derives analytical local point/spot lights from explicit scene lights,
/// emissive mesh materials, and active triggers (capped at `MAX_LOCAL_LIGHTS`).
pub fn derive_local_lights(
    instances: &[MeshInstance],
    triggers: &[(crate::Aabb3, crate::TriggerKind3D)],
    focus: Vec3,
) -> Vec<LocalLight> {
    derive_local_lights_with_scene(&[], instances, triggers, focus)
}

/// Derives analytical local point/spot lights placing authored `scene_lights`
/// first, then filling remaining slots with active triggers and emissive meshes.
pub fn derive_local_lights_with_scene(
    scene_lights: &[luxury_scene::SceneLight3DDocument],
    instances: &[MeshInstance],
    triggers: &[(crate::Aabb3, crate::TriggerKind3D)],
    focus: Vec3,
) -> Vec<LocalLight> {
    let mut explicit: Vec<(f32, LocalLight)> = scene_lights
        .iter()
        .map(|lt| {
            let dist_sq = (Vec3::from_array(lt.position) - focus).length_squared();
            let kind = match lt.kind {
                luxury_scene::SceneLightKind3D::Point => LocalLightKind::Point,
                luxury_scene::SceneLightKind3D::Spot => LocalLightKind::Spot {
                    direction: lt.direction,
                    inner_cos: lt.inner_cone_deg.to_radians().cos(),
                    outer_cos: lt.outer_cone_deg.to_radians().cos(),
                },
            };
            (
                dist_sq,
                LocalLight {
                    position: lt.position,
                    radius: lt.radius,
                    color: lt.color,
                    intensity: lt.intensity,
                    kind,
                },
            )
        })
        .collect();
    explicit.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut out: Vec<LocalLight> = explicit
        .into_iter()
        .take(MAX_LOCAL_LIGHTS)
        .map(|(_, light)| light)
        .collect();
    if out.len() >= MAX_LOCAL_LIGHTS {
        return out;
    }

    let mut candidates: Vec<(f32, LocalLight)> = Vec::new();
    for (aabb, kind) in triggers {
        let center = Vec3::from_array(aabb.center());
        let pos = [center.x, aabb.max[1] + 0.65, center.z];
        let (color, intensity, radius) = match kind {
            crate::TriggerKind3D::Goal => ([1.0, 0.72, 0.24], 4.5, 8.0),
            crate::TriggerKind3D::Hazard => ([1.0, 0.16, 0.42], 3.8, 6.5),
            crate::TriggerKind3D::Interactive => ([0.18, 0.85, 1.0], 3.2, 5.5),
            crate::TriggerKind3D::Zone => ([0.35, 0.88, 0.42], 1.6, 5.0),
        };
        let dist_sq = (Vec3::from_array(pos) - focus).length_squared();
        candidates.push((
            dist_sq,
            LocalLight {
                position: pos,
                radius,
                color,
                intensity,
                kind: LocalLightKind::Point,
            },
        ));
    }
    for inst in instances {
        let Some(mat) = inst.material.as_deref() else {
            continue;
        };
        let ef = mat.emissive_factor;
        let max_c = ef[0].max(ef[1]).max(ef[2]);
        if max_c <= 0.1 {
            continue;
        }
        let center = inst
            .local_bounds
            .map(|[bmin, bmax]| {
                let local_mid = Vec3::from_array([
                    (bmin[0] + bmax[0]) * 0.5,
                    (bmin[1] + bmax[1]) * 0.5,
                    (bmin[2] + bmax[2]) * 0.5,
                ]);
                Mat4::from_cols_array_2d(&inst.model_matrix).transform_point3(local_mid)
            })
            .unwrap_or_else(|| {
                Vec3::new(
                    inst.model_matrix[3][0],
                    inst.model_matrix[3][1],
                    inst.model_matrix[3][2],
                )
            });
        let inv = 1.0 / max_c.max(1e-4);
        let dist_sq = (center - focus).length_squared();
        candidates.push((
            dist_sq,
            LocalLight {
                position: center.to_array(),
                radius: 6.0,
                color: [
                    (ef[0] * inv).clamp(0.0, 1.0),
                    (ef[1] * inv).clamp(0.0, 1.0),
                    (ef[2] * inv).clamp(0.0, 1.0),
                ],
                intensity: (max_c * 2.2).clamp(0.8, 8.0),
                kind: LocalLightKind::Point,
            },
        ));
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.extend(
        candidates
            .into_iter()
            .take(MAX_LOCAL_LIGHTS - out.len())
            .map(|(_, light)| light),
    );
    out
}

/// The light a mesh is shaded with: the scene's authored light when it has
/// one, otherwise a headlight â€” the camera's own forward direction â€” so an
/// unlit scene still reads as a lit surface instead of flat ambient.
pub fn effective_light(world: &World3D, view: &CameraView3D) -> Vec3 {
    world
        .light()
        .unwrap_or_else(|| view.pose.forward.normalize_or_zero())
}

/// What the lit mesh pass needs for `world` through `view` at `aspect`
/// (M7-31): the view-projection, the camera position and [`effective_light`]
/// â€” a unit direction **towards** the light (the scene's direction points
/// down the light, so it is negated), radiance 1 and ambient
/// [`MESH_AMBIENT`]. A degenerate camera is refused by name.
pub fn mesh_lighting(
    world: &World3D,
    view: &CameraView3D,
    aspect: f32,
) -> Result<MeshLighting, MeshBindError> {
    let view_projection = view
        .view_projection(aspect)
        .map_err(MeshBindError::Camera)?;
    let direction = effective_light(world, view).normalize_or_zero();
    Ok(MeshLighting {
        view_projection,
        camera_position: view.pose.eye.to_array(),
        light_direction: (-direction).to_array(),
        light_color: [1.0; 3],
        ambient: MESH_AMBIENT,
    })
}

/// Ambient fraction of the base colour the lit mesh pass shows where the
/// directional light does not reach â€” the same floor the CPU path used.
pub const MESH_AMBIENT: f32 = 0.4;
