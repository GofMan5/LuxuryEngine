//! Self-contained Open-World GPU integration suite (`RenderQuality::ultra()`):
//! CDLOD Terrain + GPU Foliage + Gerstner Water + Day/Night Sky + Volumetric Fog
//! rendered across 3 consecutive 1280×720 frames on Vulkan and DX12.

use luxury_player::play3d::PlaySession3D;
use luxury_render::{
    Backends, DayNightParams, Depth, FrameRequest, FrameSize, NDC_CAMERA, OffscreenRenderer,
    RenderQuality, create_offscreen_device,
};
use luxury_runtime::Move3D;
use luxury_scene::{
    Atmosphere3DDocument, Body3DDocument, Camera3DDocument, ColliderShape3D, LightDocument,
    Scene3D, TerrainDocument, TerrainLayerMaterial, Uuid, WaterVolumeDocument,
    WorldOrigin3DDocument,
};
use std::collections::HashSet;
use std::time::Duration;

fn build_openworld_scene() -> Scene3D {
    let char_id = Uuid::from_u128(0xAA00_0001);
    let terrain_id = Uuid::from_u128(0xAA00_0002);
    let ocean_id = Uuid::from_u128(0xAA00_0003);

    let gw = 65u32;
    let gd = 65u32;
    let mut heights_u16 = Vec::with_capacity((gw * gd) as usize);
    let mut splat_weights = Vec::with_capacity((gw * gd) as usize);
    for z in 0..gd {
        for x in 0..gw {
            let fx = (x as f32) / (gw as f32) * std::f32::consts::TAU * 2.0;
            let fz = (z as f32) / (gd as f32) * std::f32::consts::TAU * 2.0;
            let h_m = 4.0 + 3.2 * (fx.sin() * fz.cos()) + if z > 42 { -5.0 } else { 0.0 };
            let norm = (h_m.clamp(0.0, 24.0) / 24.0 * 65_535.0).round() as u16;
            heights_u16.push(norm);
            if h_m < 1.2 {
                splat_weights.push([220, 35, 0, 0, 0, 0, 0, 0]);
            } else {
                splat_weights.push([20, 215, 20, 0, 0, 0, 0, 0]);
            }
        }
    }

    Scene3D {
        bodies: vec![Body3DDocument {
            id: char_id,
            name: "Explorer".into(),
            half_extents: [0.4, 0.9, 0.4],
            center: [0.0, 8.0, 0.0],
            dynamic: true,
            asset: None,
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            shape: ColliderShape3D::Capsule,
            active: true,
            tags: Vec::new(),
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        }],
        triggers: Vec::new(),
        character: char_id,
        speed: 6.5,
        gravity: 9.80665,
        camera: Some(Camera3DDocument {
            fov_y: 60.0,
            near: 0.1,
            far: 600.0,
            eye: [0.0, 14.0, 18.0],
            forward: [0.0, -0.35, -0.94],
            up: [0.0, 1.0, 0.0],
        }),
        light: Some(LightDocument {
            direction: [0.4, 0.85, 0.3],
        }),
        lights: Vec::new(),
        atmosphere: Some(Atmosphere3DDocument {
            fog_density: 0.002,
            fog_height_falloff: 0.04,
            ..Atmosphere3DDocument::default()
        }),
        audio_emitters: Vec::new(),
        particle_emitters: Vec::new(),
        air_density: Some(1.225),
        world_origin: Some(WorldOrigin3DDocument::default()),
        terrain: Some(TerrainDocument {
            id: terrain_id,
            name: "RollingCoast".into(),
            origin: [-64.0, 0.0, -64.0],
            grid_width: gw,
            grid_depth: gd,
            cell_size_m: 2.0,
            height_scale_m: 24.0,
            heights_u16,
            splat_weights,
            hole_mask: Vec::new(),
            layers: vec![
                TerrainLayerMaterial {
                    name: "Sand".into(),
                    albedo: [0.76, 0.70, 0.50],
                    roughness: 0.9,
                    metallic: 0.0,
                    uv_scale: 0.25,
                    height_contrast: 1.5,
                    slope_rock_weight: 0.1,
                },
                TerrainLayerMaterial {
                    name: "MeadowGrass".into(),
                    albedo: [0.18, 0.48, 0.16],
                    roughness: 0.85,
                    metallic: 0.0,
                    uv_scale: 0.25,
                    height_contrast: 2.5,
                    slope_rock_weight: 0.3,
                },
                TerrainLayerMaterial {
                    name: "CliffRock".into(),
                    albedo: [0.38, 0.36, 0.35],
                    roughness: 0.92,
                    metallic: 0.0,
                    uv_scale: 0.15,
                    height_contrast: 3.0,
                    slope_rock_weight: 0.8,
                },
            ],
        }),
        waters: vec![WaterVolumeDocument {
            id: ocean_id,
            name: "Ocean".into(),
            is_ocean: true,
            level_y: 1.0,
            center_xz: [0.0, 0.0],
            half_extents_xz: [512.0, 512.0],
            absorption: [0.55, 0.18, 0.09],
            deep_color: [0.02, 0.12, 0.28],
            shallow_color: [0.08, 0.45, 0.52],
            wave_amplitude: 0.35,
            wave_wavelength: 14.0,
            wave_speed: 2.0,
            foam_depth_m: 1.2,
        }],
    }
}

fn target_backends() -> Vec<(&'static str, Backends)> {
    match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
        Ok("vulkan") => vec![("vulkan", Backends::VULKAN)],
        Ok("dx12") => vec![("dx12", Backends::DX12)],
        _ => vec![("vulkan", Backends::VULKAN), ("dx12", Backends::DX12)],
    }
}

#[test]
fn openworld_session_emits_terrain_foliage_water_and_day_night_frame() {
    let scene = build_openworld_scene();
    let mut session = PlaySession3D::new(&scene).unwrap();
    session.set_day_night_cycle(Some(DayNightParams {
        time_of_day_hours: 10.5,
        cloud_coverage: 0.45,
        ..Default::default()
    }));
    session
        .advance(
            Duration::from_millis(32),
            Move3D {
                forward: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    session.advance_time_of_day(1.5);
    let frame = session.frame(&[], 16.0 / 9.0).unwrap();
    assert!(!frame.terrain.as_ref().unwrap().nodes.is_empty());
    let foliage = frame.foliage.as_ref().expect("live GPU foliage emitted");
    assert!(foliage.grid_dim >= 8);
    assert!(!foliage.benders.is_empty());
    assert!(frame.water.is_some());
    assert!(frame.atmosphere.is_some());
}

#[test]
#[ignore = "requires GPU device"]
fn openworld_render_quality_ultra_renders_terrain_foliage_water_and_sky_on_vulkan_and_dx12() {
    let scene = build_openworld_scene();
    let width = 1280u32;
    let height = 720u32;

    for (name, backend) in target_backends() {
        let (_adapter, device, queue) =
            pollster::block_on(create_offscreen_device(backend)).expect("GPU offscreen device");
        let mut renderer = OffscreenRenderer::new(device, queue);
        let mut session = PlaySession3D::new(&scene).unwrap();
        session.set_day_night_cycle(Some(DayNightParams {
            time_of_day_hours: 15.0,
            cloud_coverage: 0.5,
            ..Default::default()
        }));

        let mut last_pixels = Vec::new();
        for _step in 0..3 {
            session
                .advance(
                    Duration::from_millis(16),
                    Move3D {
                        forward: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
            session.advance_time_of_day(0.25);

            let frame = session
                .frame(&[], (width as f32) / (height as f32))
                .unwrap();
            assert!(frame.terrain.is_some(), "{name}: missing terrain");
            assert!(frame.foliage.is_some(), "{name}: missing foliage");
            assert!(frame.water.is_some(), "{name}: missing water");

            let mut quality = RenderQuality::ultra();
            if let Some(atmo) = frame.atmosphere {
                quality.atmosphere = atmo;
            }
            let req = FrameRequest::new(&frame.boxes, NDC_CAMERA, FrameSize { width, height })
                .with_depth(Depth::Test)
                .with_quality(quality)
                .with_mesh_instances(&frame.meshes)
                .with_mesh_lighting(frame.lighting)
                .with_shadow_cascade(frame.shadow_cascade)
                .with_local_lights(&frame.local_lights)
                .with_particles(&frame.particles)
                .with_terrain(frame.terrain.as_ref())
                .with_foliage(frame.foliage.as_ref())
                .with_water(frame.water.as_ref());

            last_pixels = renderer
                .render_to_buffer_with_overlay(req, frame.shadow, |_| Ok(()))
                .expect("openworld ultra offscreen frame");
            assert_eq!(last_pixels.len(), (width * height * 4) as usize);
        }

        let mut unique_rgb = HashSet::new();
        let mut lit_count = 0usize;
        for px in last_pixels.as_chunks::<4>().0.iter().step_by(17) {
            if u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2]) > 60 {
                lit_count += 1;
            }
            unique_rgb.insert((px[0] >> 4, px[1] >> 4, px[2] >> 4));
        }
        let top_px = &last_pixels[(((height / 6) * width + width / 2) * 4) as usize..][..4];
        let mid_px = &last_pixels[(((height / 2) * width + width / 2) * 4) as usize..][..4];
        let bot_px = &last_pixels[(((height * 5 / 6) * width + width / 2) * 4) as usize..][..4];
        println!(
            "openworld_gpu sample backend={name} top={top_px:?} mid={mid_px:?} bot={bot_px:?} lit={lit_count} buckets={}",
            unique_rgb.len()
        );
        assert!(
            lit_count > 500,
            "{name}: expected non-blank lit pixels at 1280x720, got {lit_count}"
        );
        assert!(
            unique_rgb.len() >= 12,
            "{name}: expected rich shaded color variance, got {} buckets",
            unique_rgb.len()
        );
        let vram = renderer.vram_stats();
        assert!(
            vram.total_vram_bytes() > 0,
            "{name}: expected non-zero resident GPU VRAM bytes after 1280x720 Ultra frames"
        );
        let total_mb = (vram.total_vram_bytes() as f64) / (1024.0 * 1024.0);
        println!(
            "openworld_gpu backend={name} unique_buckets={} lit_samples={} vram_mb={total_mb:.2}",
            unique_rgb.len(),
            lit_count,
        );
    }
}
