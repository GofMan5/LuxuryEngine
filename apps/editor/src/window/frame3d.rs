//! 3D editor viewport frame assembly and Play-mode keyboard state.
use crate::picking3d::{GizmoDrag, GizmoMode, append_gizmo_boxes_for_mode, gizmo_handle_length};
use luxury_render::{
    AtmosphereParams, Backfaces, Box3, DirectionalShadow, FoliageDrawData, LocalLight,
    MeshInstance, MeshLighting, OrientedBox3, ParticleInstance, ShadowCascade, SpriteScene,
    SpriteTexture, TerrainDrawData, WaterDrawData, scene3d_oriented_quads_clipped,
    scene3d_quads_clipped,
};
use luxury_runtime::{
    CameraView3D, Move3D, TriggerKind3D, Vec3, World3D, build_foliage_draw_data,
    build_terrain_draw_data, build_water_draw_data, play3d::PlayFrame3D, project_clip,
    scene3d_meshes,
};
use luxury_scene::{
    ModelAsset, ParticleEmitter3DDocument, TerrainDocument, Uuid, WaterVolumeDocument,
};
use winit::{
    event::ElementState,
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
};

/// Projected 3D boxes/triggers plus lit glTF meshes, gizmos, particles, atmosphere, and CSM shadows.
#[cfg_attr(test, allow(dead_code))]
pub struct EditorFrame3D {
    pub boxes: SpriteScene,
    pub meshes: Vec<MeshInstance>,
    pub particles: Vec<ParticleInstance>,
    pub lighting: Option<MeshLighting>,
    pub atmosphere: Option<AtmosphereParams>,
    pub shadow: Option<DirectionalShadow>,
    pub shadow_cascade: Option<ShadowCascade>,
    pub local_lights: Vec<LocalLight>,
    pub terrain: Option<TerrainDrawData>,
    pub foliage: Option<FoliageDrawData>,
    pub water: Option<WaterDrawData>,
}

#[cfg_attr(test, allow(dead_code))]
impl EditorFrame3D {
    pub fn from_play(frame: PlayFrame3D) -> Self {
        let has_world_surface =
            !frame.meshes.is_empty() || frame.terrain.is_some() || frame.water.is_some();
        let lighting = has_world_surface.then_some(frame.lighting);
        Self {
            boxes: frame.boxes,
            meshes: frame.meshes,
            particles: frame.particles,
            lighting,
            atmosphere: frame.atmosphere,
            shadow: frame.shadow,
            shadow_cascade: frame.shadow_cascade,
            local_lights: frame.local_lights,
            terrain: frame.terrain,
            foliage: frame.foliage,
            water: frame.water,
        }
    }
}

/// Sampled 3D Play-mode keyboard state in the editor (`WASD`/arrows + `Space` jump edge).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EditorPlayKeys {
    left: bool,
    right: bool,
    forward: bool,
    back: bool,
    jump_pending: bool,
    interact_pending: bool,
}

impl EditorPlayKeys {
    pub fn handle_key(
        &mut self,
        physical: PhysicalKey,
        logical: &Key,
        state: ElementState,
        repeat: bool,
    ) -> bool {
        let pressed = state == ElementState::Pressed;
        let direction = match physical {
            PhysicalKey::Code(KeyCode::KeyA | KeyCode::ArrowLeft) => Some(&mut self.left),
            PhysicalKey::Code(KeyCode::KeyD | KeyCode::ArrowRight) => Some(&mut self.right),
            PhysicalKey::Code(KeyCode::KeyW | KeyCode::ArrowUp) => Some(&mut self.forward),
            PhysicalKey::Code(KeyCode::KeyS | KeyCode::ArrowDown) => Some(&mut self.back),
            _ => None,
        };
        if let Some(slot) = direction {
            *slot = pressed;
            return true;
        }
        if matches!(physical, PhysicalKey::Code(KeyCode::Space))
            || matches!(logical, Key::Named(NamedKey::Space))
        {
            if pressed && !repeat {
                self.jump_pending = true;
            }
            return true;
        }
        if matches!(physical, PhysicalKey::Code(KeyCode::KeyE)) {
            if pressed && !repeat {
                self.interact_pending = true;
            }
            return true;
        }
        false
    }

    pub fn take_move3d(&mut self) -> Move3D {
        Move3D {
            left: self.left,
            right: self.right,
            forward: self.forward,
            back: self.back,
            jump: std::mem::take(&mut self.jump_pending),
            interact: std::mem::take(&mut self.interact_pending),
            ..Move3D::default()
        }
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Projects `World3D` non-mesh bodies, active trigger volumes, bound glTF
/// meshes, selected body X/Y/Z axis gizmos, lighting, and CSM shadows.
#[cfg_attr(not(test), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub fn build_3d_editor_frame(
    cache: &mut scene3d_meshes::ModelRenderCache,
    world: &World3D,
    models: &[ModelAsset],
    aspect: f32,
    selected_body3d: Option<Uuid>,
    drag: Option<GizmoDrag>,
) -> Option<EditorFrame3D> {
    build_3d_editor_frame_with_mode(
        cache,
        world,
        models,
        aspect,
        selected_body3d,
        GizmoMode::Translate,
        drag,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_3d_editor_frame_with_mode(
    cache: &mut scene3d_meshes::ModelRenderCache,
    world: &World3D,
    models: &[ModelAsset],
    aspect: f32,
    selected_body3d: Option<Uuid>,
    mode: GizmoMode,
    drag: Option<GizmoDrag>,
) -> Option<EditorFrame3D> {
    build_3d_editor_frame_with_camera(
        cache,
        world,
        models,
        aspect,
        selected_body3d,
        mode,
        drag,
        None,
        &[],
        &[],
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_3d_editor_frame_with_camera(
    cache: &mut scene3d_meshes::ModelRenderCache,
    world: &World3D,
    models: &[ModelAsset],
    aspect: f32,
    selected_body3d: Option<Uuid>,
    mode: GizmoMode,
    drag: Option<GizmoDrag>,
    camera_override: Option<CameraView3D>,
    particle_emitters: &[ParticleEmitter3DDocument],
    patrol_waypoints: &[[f32; 3]],
    show_debug_visuals: bool,
) -> Option<EditorFrame3D> {
    build_3d_editor_frame_with_world(
        cache,
        world,
        models,
        aspect,
        selected_body3d,
        mode,
        drag,
        camera_override,
        particle_emitters,
        patrol_waypoints,
        show_debug_visuals,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_3d_editor_frame_with_world(
    cache: &mut scene3d_meshes::ModelRenderCache,
    world: &World3D,
    models: &[ModelAsset],
    aspect: f32,
    selected_body3d: Option<Uuid>,
    mode: GizmoMode,
    drag: Option<GizmoDrag>,
    camera_override: Option<CameraView3D>,
    particle_emitters: &[ParticleEmitter3DDocument],
    patrol_waypoints: &[[f32; 3]],
    show_debug_visuals: bool,
    terrain_doc: Option<&TerrainDocument>,
    water_doc: Option<&WaterVolumeDocument>,
) -> Option<EditorFrame3D> {
    if !aspect.is_finite() || aspect <= 0.0 {
        return None;
    }
    let view = camera_override.or_else(|| world.camera_view())?;
    let lighting = scene3d_meshes::mesh_lighting(world, &view, aspect).ok()?;
    let view_proj = view.view_projection(aspect).ok()?;
    let project = |point| project_clip(view_proj, Vec3::from_array(point));
    let character_id = world.character_id();
    let mut box_list: Vec<OrientedBox3> = world
        .bodies()
        .filter(|(_, body)| body.active && (body.asset.is_none() || show_debug_visuals))
        .map(|(id, body)| OrientedBox3 {
            center: body.position,
            half_extents: body.effective_half_extents(),
            rotation_xyzw: body.rotation.to_array(),
            tint: if Some(id) == selected_body3d {
                [1.0, 0.72, 0.15, 0.85]
            } else if Some(id) == character_id {
                [1.0, 0.25, 0.1, 0.85]
            } else if body.asset.is_some() {
                [0.25, 0.85, 0.95, 0.28]
            } else {
                [0.55, 0.6, 0.7, 1.0]
            },
        })
        .collect();
    if show_debug_visuals {
        for light in world.scene_lights() {
            let p = light.position;
            box_list.push(OrientedBox3::from(Box3 {
                min: [p[0] - 0.18, p[1] - 0.18, p[2] - 0.18],
                max: [p[0] + 0.18, p[1] + 0.18, p[2] + 0.18],
                tint: [light.color[0], light.color[1], light.color[2], 0.9],
            }));
        }
        for audio in world.audio_emitters() {
            let p = audio.center;
            box_list.push(OrientedBox3::from(Box3 {
                min: [p[0] - 0.2, p[1] - 0.2, p[2] - 0.2],
                max: [p[0] + 0.2, p[1] + 0.2, p[2] + 0.2],
                tint: [0.2, 0.95, 0.45, 0.85],
            }));
        }
        for emitter in particle_emitters {
            let p = emitter.center;
            box_list.push(OrientedBox3::from(Box3 {
                min: [p[0] - 0.16, p[1] - 0.16, p[2] - 0.16],
                max: [p[0] + 0.16, p[1] + 0.16, p[2] + 0.16],
                tint: [0.95, 0.3, 0.95, 0.85],
            }));
        }
        for &p in patrol_waypoints {
            box_list.push(OrientedBox3::from(Box3 {
                min: [p[0] - 0.14, p[1] - 0.14, p[2] - 0.14],
                max: [p[0] + 0.14, p[1] + 0.14, p[2] + 0.14],
                tint: [0.15, 0.85, 1.0, 0.85],
            }));
        }
    }
    let volumes: Vec<_> = world
        .triggers()
        .filter(|(_, trigger)| trigger.active)
        .map(|(_, trigger)| Box3 {
            min: trigger.aabb.min,
            max: trigger.aabb.max,
            tint: match trigger.kind {
                TriggerKind3D::Goal => [1.0, 0.85, 0.0, 0.65],
                TriggerKind3D::Hazard => [1.0, 0.0, 0.7, 0.65],
                TriggerKind3D::Interactive => [0.15, 0.85, 1.0, 0.65],
                TriggerKind3D::Zone => [0.45, 0.85, 0.35, 0.35],
            },
        })
        .collect();
    if let Some(sel_id) = selected_body3d
        && let Some(body) = world.body(sel_id)
    {
        let center = if let Some(d) = drag.filter(|d| d.body_id == sel_id) {
            Vec3::from_array(d.current_center)
        } else {
            Vec3::from_array(body.aabb.center())
        };
        let len = gizmo_handle_length(&body);
        let mut gizmo_boxes = Vec::new();
        append_gizmo_boxes_for_mode(&mut gizmo_boxes, center, len, mode, drag.map(|d| d.axis));
        box_list.extend(gizmo_boxes.into_iter().map(OrientedBox3::from));
    }
    let mut quads = scene3d_oriented_quads_clipped(
        &box_list,
        aspect,
        project,
        Backfaces::Cull {
            eye: view.pose.eye.to_array(),
        },
    );
    quads.extend(scene3d_quads_clipped(
        &volumes,
        aspect,
        project,
        Backfaces::Draw,
    ));
    let boxes = SpriteScene {
        textures: vec![SpriteTexture {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        }],
        quads,
    };
    boxes.validate().ok()?;
    let meshes =
        scene3d_meshes::mesh_instances_turned(cache, world, models, &view, aspect, None).ok()?;
    let (shadow, shadow_cascade) = if !meshes.is_empty() && world.light().is_some() {
        match scene3d_meshes::fit_instance_shadow_cascades(
            &meshes,
            Vec3::from_array(lighting.light_direction),
            view.pose.eye,
            view.pose.forward,
        ) {
            Some((near, cascade)) => (Some(near), Some(cascade)),
            None => (None, None),
        }
    } else {
        (None, None)
    };
    let active_triggers: Vec<_> = world
        .triggers()
        .filter(|(_, t)| t.active)
        .map(|(_, t)| (t.aabb, t.kind))
        .collect();
    let local_lights = scene3d_meshes::derive_local_lights_with_scene(
        world.scene_lights(),
        &meshes,
        &active_triggers,
        view.pose.eye + view.pose.forward * 6.0,
    );
    let atmosphere = world.atmosphere().map(|a| AtmosphereParams {
        sky_zenith: a.sky_zenith,
        fog_density: a.fog_density,
        sky_horizon: a.sky_horizon,
        fog_height_falloff: a.fog_height_falloff,
        sky_ground: a.sky_ground,
        fog_color: a.fog_color,
        fog_start: a.fog_start,
    });
    let terrain = terrain_doc
        .map(|doc| build_terrain_draw_data(doc, world.terrain(), view.pose.eye.to_array()));
    let foliage = terrain_doc.map(|doc| {
        build_foliage_draw_data(
            doc,
            [view.pose.eye.x, view.pose.eye.z],
            world.water_time_secs(),
            Vec::new(),
        )
    });
    let water = water_doc.map(|w| build_water_draw_data(w, world.water_time_secs()));
    let lighting = (!meshes.is_empty() || terrain.is_some() || water.is_some()).then_some(lighting);
    Some(EditorFrame3D {
        boxes,
        meshes,
        particles: Vec::new(),
        lighting,
        atmosphere,
        shadow,
        shadow_cascade,
        local_lights,
        terrain,
        foliage,
        water,
    })
}
