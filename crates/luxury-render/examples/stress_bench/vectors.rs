//! Vector configurations and procedural scene builders for `stress_bench`.

use crate::geom::{box_mesh, procedural_texture, solid_texture, sphere_mesh};
use luxury_render::{
    IDENTITY_MODEL_MATRIX, IDENTITY_NORMAL_MATRIX, LocalLight, LocalLightKind, MAX_SKIN_JOINTS,
    MeshDraw, MeshInstance, MsaaSamples, PbrMaterialTextures, SkinVertex, SpriteTexture,
};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorKind {
    StaticGrid,
    DynStorm,
    HighPoly,
    MaterialVariety,
    SkinningCrowd,
    OverdrawLights,
}

#[derive(Debug, Clone, Copy)]
pub struct VectorConfig {
    pub name: &'static str,
    pub kind: VectorKind,
    pub static_instances: usize,
    pub dynamic_instances: usize,
    pub skinned_instances: usize,
    pub lights: usize,
    pub materials: usize,
    pub particles: usize,
    pub width: u32,
    pub height: u32,
    pub msaa: MsaaSamples,
    pub ultra: bool,
    pub half_res_ssao: bool,
    pub heavy_frames: Option<usize>,
    pub shadow_res: u32,
}

pub fn all_vectors() -> Vec<VectorConfig> {
    vec![
        // Baseline suite (preserved)
        VectorConfig {
            name: "tier1_50",
            kind: VectorKind::StaticGrid,
            static_instances: 46,
            dynamic_instances: 2,
            skinned_instances: 2,
            lights: 4,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: false,
            half_res_ssao: false,
            heavy_frames: None,
            shadow_res: 2048,
        },
        VectorConfig {
            name: "tier2_1k",
            kind: VectorKind::StaticGrid,
            static_instances: 980,
            dynamic_instances: 16,
            skinned_instances: 4,
            lights: 128,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: false,
            half_res_ssao: false,
            heavy_frames: None,
            shadow_res: 2048,
        },
        VectorConfig {
            name: "tier3_5k_720p",
            kind: VectorKind::StaticGrid,
            static_instances: 4980,
            dynamic_instances: 16,
            skinned_instances: 4,
            lights: 512,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: None,
            shadow_res: 2048,
        },
        VectorConfig {
            name: "tier3_5k_1080p",
            kind: VectorKind::StaticGrid,
            static_instances: 4980,
            dynamic_instances: 16,
            skinned_instances: 4,
            lights: 512,
            materials: 4,
            particles: 0,
            width: 1920,
            height: 1080,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: None,
            shadow_res: 2048,
        },
        VectorConfig {
            name: "tier4_10k_720p",
            kind: VectorKind::StaticGrid,
            static_instances: 9980,
            dynamic_instances: 16,
            skinned_instances: 4,
            lights: 1024,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: None,
            shadow_res: 2048,
        },
        // 1. dyn_storm: 100% moving objects + fast camera orbit
        VectorConfig {
            name: "dyn_storm_10k",
            kind: VectorKind::DynStorm,
            static_instances: 10_000,
            dynamic_instances: 0,
            skinned_instances: 0,
            lights: 512,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(300),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "dyn_storm_16k",
            kind: VectorKind::DynStorm,
            static_instances: 16_384,
            dynamic_instances: 0,
            skinned_instances: 0,
            lights: 512,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(180),
            shadow_res: 2048,
        },
        // 2. highpoly_geo: 1M -> 5M -> 10M instanced triangles (2048 tris/sphere)
        VectorConfig {
            name: "highpoly_1m",
            kind: VectorKind::HighPoly,
            static_instances: 488,
            dynamic_instances: 0,
            skinned_instances: 0,
            lights: 64,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(180),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "highpoly_5m",
            kind: VectorKind::HighPoly,
            static_instances: 2442,
            dynamic_instances: 0,
            skinned_instances: 0,
            lights: 64,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(90),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "highpoly_10m",
            kind: VectorKind::HighPoly,
            static_instances: 4883,
            dynamic_instances: 0,
            skinned_instances: 0,
            lights: 64,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(60),
            shadow_res: 2048,
        },
        // 3. resolution_4k: 1440p and 4K (1x and 4x MSAA)
        VectorConfig {
            name: "res_1440p_4x",
            kind: VectorKind::StaticGrid,
            static_instances: 4980,
            dynamic_instances: 16,
            skinned_instances: 4,
            lights: 512,
            materials: 4,
            particles: 0,
            width: 2560,
            height: 1440,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(180),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "res_1440p_1x",
            kind: VectorKind::StaticGrid,
            static_instances: 4980,
            dynamic_instances: 16,
            skinned_instances: 4,
            lights: 512,
            materials: 4,
            particles: 0,
            width: 2560,
            height: 1440,
            msaa: MsaaSamples::X1,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(180),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "res_4k_4x",
            kind: VectorKind::StaticGrid,
            static_instances: 4980,
            dynamic_instances: 16,
            skinned_instances: 4,
            lights: 512,
            materials: 4,
            particles: 0,
            width: 3840,
            height: 2160,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(90),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "res_4k_4x_half_ssao",
            kind: VectorKind::StaticGrid,
            static_instances: 4980,
            dynamic_instances: 16,
            skinned_instances: 4,
            lights: 512,
            materials: 4,
            particles: 0,
            width: 3840,
            height: 2160,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: true,
            heavy_frames: Some(90),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "res_4k_1x",
            kind: VectorKind::StaticGrid,
            static_instances: 4980,
            dynamic_instances: 16,
            skinned_instances: 4,
            lights: 512,
            materials: 4,
            particles: 0,
            width: 3840,
            height: 2160,
            msaa: MsaaSamples::X1,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(120),
            shadow_res: 2048,
        },
        // 4. material_variety: 64 and 256 unique textures/PBR materials
        VectorConfig {
            name: "mat_64",
            kind: VectorKind::MaterialVariety,
            static_instances: 5000,
            dynamic_instances: 0,
            skinned_instances: 0,
            lights: 256,
            materials: 64,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(300),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "mat_256",
            kind: VectorKind::MaterialVariety,
            static_instances: 5000,
            dynamic_instances: 0,
            skinned_instances: 0,
            lights: 256,
            materials: 256,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(180),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "mat_1024",
            kind: VectorKind::MaterialVariety,
            static_instances: 5000,
            dynamic_instances: 0,
            skinned_instances: 0,
            lights: 256,
            materials: 1024,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(120),
            shadow_res: 2048,
        },
        // 5. skinning_crowd: 100 and 500 animated 64-bone skinned meshes
        VectorConfig {
            name: "skin_100",
            kind: VectorKind::SkinningCrowd,
            static_instances: 0,
            dynamic_instances: 0,
            skinned_instances: 100,
            lights: 128,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(300),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "skin_500",
            kind: VectorKind::SkinningCrowd,
            static_instances: 0,
            dynamic_instances: 0,
            skinned_instances: 500,
            lights: 128,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(120),
            shadow_res: 2048,
        },
        VectorConfig {
            name: "skin_1000",
            kind: VectorKind::SkinningCrowd,
            static_instances: 0,
            dynamic_instances: 0,
            skinned_instances: 1000,
            lights: 128,
            materials: 4,
            particles: 0,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(120),
            shadow_res: 2048,
        },
        // 6. overdraw_lights_worstcase: all 1024 lights inside frustum + dense particle layers
        VectorConfig {
            name: "overdraw_1024",
            kind: VectorKind::OverdrawLights,
            static_instances: 2000,
            dynamic_instances: 0,
            skinned_instances: 0,
            lights: 1024,
            materials: 8,
            particles: 4096,
            width: 1280,
            height: 720,
            msaa: MsaaSamples::X4,
            ultra: true,
            half_res_ssao: false,
            heavy_frames: Some(180),
            shadow_res: 2048,
        },
    ]
}

pub fn build_instances(cfg: &VectorConfig) -> (Vec<MeshInstance>, u64) {
    let box_meshes: Vec<Arc<MeshDraw>> = vec![
        Arc::new(box_mesh(0.5, 0.5, 0.5, [0.75, 0.72, 0.68, 1.0], 0.65, 0.05)),
        Arc::new(box_mesh(
            0.45,
            1.1,
            0.45,
            [0.55, 0.60, 0.66, 1.0],
            0.35,
            0.75,
        )),
        Arc::new(box_mesh(0.7, 0.35, 0.7, [0.70, 0.50, 0.32, 1.0], 0.80, 0.0)),
        Arc::new(box_mesh(
            0.35,
            0.75,
            0.35,
            [0.35, 0.58, 0.42, 1.0],
            0.55,
            0.1,
        )),
    ];
    let hi_sphere = if cfg.kind == VectorKind::HighPoly {
        // 32 x 32 * 2 = 2048 triangles per instance (1089 verts <= MAX_MESH_VERTICES).
        Some(Arc::new(sphere_mesh(
            0.85,
            32,
            32,
            [0.72, 0.74, 0.78, 1.0],
            0.35,
            0.65,
        )))
    } else if cfg.kind == VectorKind::SkinningCrowd {
        // 16 x 16 * 2 = 512 triangles per skinned character.
        Some(Arc::new(sphere_mesh(
            0.6,
            16,
            16,
            [0.80, 0.62, 0.48, 1.0],
            0.45,
            0.1,
        )))
    } else {
        None
    };

    let occluder_mesh = Arc::new(box_mesh(4.5, 2.5, 0.4, [0.45, 0.46, 0.50, 1.0], 0.85, 0.0));
    let base_textures = [
        solid_texture([210, 200, 188, 255]),
        solid_texture([140, 165, 190, 255]),
        solid_texture([190, 130, 85, 255]),
        solid_texture([95, 155, 110, 255]),
    ];

    let variety_textures: Vec<Arc<SpriteTexture>> = if cfg.kind == VectorKind::MaterialVariety {
        (0..cfg.materials)
            .map(|i| procedural_texture(i, 64, i % 5 == 0))
            .collect()
    } else {
        Vec::new()
    };
    let variety_mats: Vec<Option<Arc<PbrMaterialTextures>>> =
        if cfg.kind == VectorKind::MaterialVariety {
            (0..cfg.materials)
                .map(|i| {
                    if i % 3 == 0 {
                        Some(Arc::new(PbrMaterialTextures {
                            normal_id: 0,
                            normal: None,
                            normal_scale: 1.0,
                            metallic_roughness_id: 0,
                            metallic_roughness: None,
                            occlusion_id: 0,
                            occlusion: None,
                            occlusion_strength: 1.0,
                            emissive_id: 0,
                            emissive: None,
                            emissive_factor: [
                                0.35 * ((i % 4) as f32),
                                0.25 * (((i + 1) % 4) as f32),
                                0.15 * (((i + 2) % 4) as f32),
                            ],
                        }))
                    } else {
                        None
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

    let mut total_tris = 0u64;
    let total = cfg.static_instances + cfg.dynamic_instances + cfg.skinned_instances;
    let mut out = Vec::with_capacity(total);

    let occluders = match cfg.kind {
        VectorKind::StaticGrid | VectorKind::HighPoly => cfg.static_instances.min(16),
        VectorKind::DynStorm => cfg.static_instances.min(16),
        _ => 0,
    };
    for i in 0..occluders {
        let x = -22.0 + ((i % 8) as f32) * 6.2;
        let z = -10.0 - ((i / 8) as f32) * 6.0;
        let mut model = IDENTITY_MODEL_MATRIX;
        model[3] = [x, 2.5, z, 1.0];
        total_tris += (occluder_mesh.indices.len() / 3) as u64;
        out.push(MeshInstance {
            geometry_id: 900,
            texture_id: 1,
            mesh: occluder_mesh.clone(),
            texture: base_textures[0].clone(),
            texture_mips: None,
            model_matrix: model,
            normal_matrix: IDENTITY_NORMAL_MATRIX,
            dynamic_geometry: false,
            local_bounds: Some([[-4.5, -2.5, -0.4], [4.5, 2.5, 0.4]]),
            visible_in_camera: true,
            skin_vertices: None,
            skin_matrices: None,
            material: None,
        });
    }

    let rem = cfg.static_instances.saturating_sub(occluders);
    let side = (rem as f32).sqrt().ceil().max(1.0) as usize;
    for i in 0..rem {
        let gx = (i % side) as f32 - side as f32 * 0.5;
        let gz = (i / side) as f32;
        let bucket = i % 4;
        let mut model = IDENTITY_MODEL_MATRIX;
        if cfg.kind == VectorKind::OverdrawLights {
            // Stack tightly inside the view frustum to maximize overdraw + light cluster overlap.
            let layer = i / 100;
            let lx = (i % 10) as f32 - 4.5;
            let ly = ((i / 10) % 10) as f32 - 1.5;
            model[3] = [lx * 1.4, ly * 0.9, -8.0 - (layer as f32) * 0.9, 1.0];
        } else {
            let spacing = if cfg.kind == VectorKind::HighPoly {
                2.0
            } else {
                1.4
            };
            model[3] = [
                gx * spacing,
                0.6 + ((i % 3) as f32) * 0.4,
                -14.0 - gz * spacing,
                1.0,
            ];
        }
        let mesh = if let Some(ref sp) = hi_sphere {
            sp.clone()
        } else {
            box_meshes[bucket].clone()
        };
        let (tex_id, tex, mat) = if cfg.kind == VectorKind::MaterialVariety {
            let m = i % cfg.materials;
            (
                1000 + m as u64,
                variety_textures[m].clone(),
                variety_mats[m].clone(),
            )
        } else {
            let tex_bucket = (i / 4) % 2;
            (
                10 + (bucket * 2 + tex_bucket) as u64,
                base_textures[bucket].clone(),
                None,
            )
        };
        let geom_id = if cfg.kind == VectorKind::HighPoly {
            2000 + bucket as u64
        } else {
            10 + bucket as u64
        };
        total_tris += (mesh.indices.len() / 3) as u64;
        out.push(MeshInstance {
            geometry_id: geom_id,
            texture_id: tex_id,
            mesh,
            texture: tex,
            texture_mips: None,
            model_matrix: model,
            normal_matrix: IDENTITY_NORMAL_MATRIX,
            dynamic_geometry: false,
            local_bounds: Some([[-0.9, -1.1, -0.9], [0.9, 1.1, 0.9]]),
            visible_in_camera: true,
            skin_vertices: None,
            skin_matrices: None,
            material: mat,
        });
    }

    for i in 0..cfg.dynamic_instances {
        let bucket = i % 4;
        let mut model = IDENTITY_MODEL_MATRIX;
        model[3] = [
            -8.0 + (i as f32) * 1.2,
            1.5,
            -4.0 - (bucket as f32) * 1.5,
            1.0,
        ];
        total_tris += (box_meshes[bucket].indices.len() / 3) as u64;
        out.push(MeshInstance {
            geometry_id: 100 + i as u64,
            texture_id: 10 + bucket as u64,
            mesh: box_meshes[bucket].clone(),
            texture: base_textures[bucket].clone(),
            texture_mips: None,
            model_matrix: model,
            normal_matrix: IDENTITY_NORMAL_MATRIX,
            dynamic_geometry: true,
            local_bounds: Some([[-0.75, -1.1, -0.75], [0.75, 1.1, 0.75]]),
            visible_in_camera: true,
            skin_vertices: None,
            skin_matrices: None,
            material: None,
        });
    }

    if cfg.skinned_instances > 0 {
        let smesh = hi_sphere.unwrap_or_else(|| box_meshes[0].clone());
        let sv = Arc::new(
            (0..smesh.vertices.len())
                .map(|vi| {
                    let j0 = (vi % MAX_SKIN_JOINTS) as u8;
                    let j1 = ((vi + 1) % MAX_SKIN_JOINTS) as u8;
                    SkinVertex {
                        joints: [j0, j1, 0, 0],
                        weights: [0.65, 0.35, 0.0, 0.0],
                    }
                })
                .collect::<Vec<_>>(),
        );
        let skin_side = (cfg.skinned_instances as f32).sqrt().ceil().max(1.0) as usize;
        let base_mats = Arc::new([IDENTITY_MODEL_MATRIX; MAX_SKIN_JOINTS]);
        for i in 0..cfg.skinned_instances {
            let sx = (i % skin_side) as f32 - skin_side as f32 * 0.5;
            let sz = (i / skin_side) as f32;
            let mut model = IDENTITY_MODEL_MATRIX;
            model[3] = [sx * 1.8, 1.0, -5.0 - sz * 1.8, 1.0];
            total_tris += (smesh.indices.len() / 3) as u64;
            let skin_geom_id = if cfg.kind == VectorKind::SkinningCrowd {
                3000
            } else {
                200
            };
            out.push(MeshInstance {
                geometry_id: skin_geom_id,
                texture_id: 12 + (i % 4) as u64,
                mesh: smesh.clone(),
                texture: base_textures[i % 4].clone(),
                texture_mips: None,
                model_matrix: model,
                normal_matrix: IDENTITY_NORMAL_MATRIX,
                dynamic_geometry: false,
                local_bounds: Some([[-0.7, -0.7, -0.7], [0.7, 0.7, 0.7]]),
                visible_in_camera: true,
                skin_vertices: Some(sv.clone()),
                skin_matrices: Some(base_mats.clone()),
                material: None,
            });
        }
    }

    (out, total_tris)
}

pub fn build_lights(cfg: &VectorConfig, t: f32) -> Vec<LocalLight> {
    let mut lights = Vec::with_capacity(cfg.lights);
    let side = (cfg.lights as f32).sqrt().ceil().max(1.0) as usize;
    for i in 0..cfg.lights {
        let wobble = (t + i as f32 * 0.17).sin() * 0.8;
        let pos = if cfg.kind == VectorKind::OverdrawLights {
            // Pack ALL lights inside the primary frustum volume for true worst-case clustering.
            let lx = ((i % side) as f32 - side as f32 * 0.5) * 0.55;
            let ly = ((i / side) as f32 - side as f32 * 0.5) * 0.35 + 1.5;
            [lx + wobble * 0.3, ly, -10.0 - (i % 12) as f32 * 0.8]
        } else {
            let gx = (i % side) as f32 - side as f32 * 0.5;
            let gz = (i / side) as f32;
            [gx * 2.6 + wobble, 2.2 + ((i % 3) as f32), -6.0 - gz * 2.6]
        };
        lights.push(LocalLight {
            position: pos,
            radius: if cfg.kind == VectorKind::OverdrawLights {
                12.0
            } else {
                9.0
            },
            color: [
                0.5 + 0.5 * ((i as f32) * 0.7).sin(),
                0.5 + 0.5 * ((i as f32) * 1.1).cos(),
                0.5 + 0.5 * ((i as f32) * 1.9).sin(),
            ],
            intensity: 6.0,
            kind: LocalLightKind::Point,
        });
    }
    lights
}
