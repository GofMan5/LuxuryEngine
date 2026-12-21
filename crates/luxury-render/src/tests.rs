use super::{
    FrameSize, MeshDraw, MeshFrame, PresentModePreference, SpriteTexture, select_present_mode,
    surface_size, validate_surface_3d_budget,
};

#[test]
fn depth_budget_does_not_change_the_2d_surface_limit() {
    let size = FrameSize::new(4096, 4096).unwrap();
    assert!(validate_surface_3d_budget(size, &[], &[]).is_ok());
    let oversized = FrameSize::new(4097, 4096).unwrap();
    assert_eq!(surface_size(4097, 4096, 8192).unwrap(), Some((4097, 4096)));
    assert!(
        validate_surface_3d_budget(oversized, &[], &[])
            .unwrap_err()
            .to_string()
            .contains("pixel budget")
    );
    let empty_mesh = MeshFrame {
        mesh: MeshDraw {
            vertices: Vec::new(),
            indices: Vec::new(),
        },
        texture: SpriteTexture {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        },
    };
    let tri_vert = crate::MeshVertex {
        world: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv: [0.0, 0.0],
        base_color: [1.0; 4],
        metallic: 0.0,
        roughness: 1.0,
    };
    let valid_tex = SpriteTexture {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
    };
    let valid_mesh = MeshFrame {
        mesh: MeshDraw {
            vertices: vec![tri_vert; 3],
            indices: vec![0, 1, 2],
        },
        texture: valid_tex,
    };
    assert!(validate_surface_3d_budget(size, &vec![valid_mesh; 128], &[]).is_ok());
    assert!(
        validate_surface_3d_budget(size, &vec![empty_mesh; 16_385], &[])
            .unwrap_err()
            .to_string()
            .contains("16384 mesh draws")
    );
}

#[test]
fn zero_dimension_suspends_and_restore_keeps_physical_size() {
    for size in [(0, 0), (0, 1080), (1920, 0), (0, u32::MAX)] {
        assert_eq!(surface_size(size.0, size.1, 8192).unwrap(), None);
    }
    assert_eq!(surface_size(1920, 1080, 8192).unwrap(), Some((1920, 1080)));
}

#[test]
fn dimension_limit_is_inclusive_and_does_not_overflow() {
    assert_eq!(surface_size(8192, 8192, 8192).unwrap(), Some((8192, 8192)));
    for size in [(8193, 1), (1, 8193), (u32::MAX, u32::MAX), (1, 1)] {
        let limit = if size == (1, 1) { 0 } else { 8192 };
        assert!(surface_size(size.0, size.1, limit).is_err());
    }
}

#[test]
fn present_mode_selection_falls_back_gracefully() {
    let fifo_only = [wgpu::PresentMode::Fifo];
    assert_eq!(
        select_present_mode(&fifo_only, PresentModePreference::Mailbox),
        wgpu::PresentMode::Fifo
    );
    assert_eq!(
        select_present_mode(&fifo_only, PresentModePreference::Immediate),
        wgpu::PresentMode::Fifo
    );
    let all = [
        wgpu::PresentMode::Fifo,
        wgpu::PresentMode::Mailbox,
        wgpu::PresentMode::Immediate,
    ];
    assert_eq!(
        select_present_mode(&all, PresentModePreference::Fifo),
        wgpu::PresentMode::Fifo
    );
    assert_eq!(
        select_present_mode(&all, PresentModePreference::Mailbox),
        wgpu::PresentMode::Mailbox
    );
    assert_eq!(
        select_present_mode(&all, PresentModePreference::Immediate),
        wgpu::PresentMode::Immediate
    );
}

#[test]
fn backend_candidates_prioritize_vulkan_over_dx12() {
    assert_eq!(
        super::backend_candidates(super::Backends::DX12 | super::Backends::VULKAN),
        vec![super::Backends::VULKAN, super::Backends::DX12]
    );
    assert_eq!(
        super::backend_candidates(super::Backends::VULKAN),
        vec![super::Backends::VULKAN]
    );
    assert_eq!(
        super::backend_candidates(super::Backends::DX12),
        vec![super::Backends::DX12]
    );
    assert!(super::backend_candidates(super::Backends::empty()).is_empty());
}

#[test]
#[ignore = "requires GPU device with Vulkan and DX12 drivers"]
fn auto_backend_prefers_vulkan_and_supports_explicit_dx12() {
    let (auto_adapter, _, _) = pollster::block_on(super::create_offscreen_device(
        super::Backends::VULKAN | super::Backends::DX12,
    ))
    .expect("auto backend selects GPU adapter");
    assert_eq!(auto_adapter.get_info().backend, wgpu::Backend::Vulkan);

    let (dx12_adapter, _, _) =
        pollster::block_on(super::create_offscreen_device(super::Backends::DX12))
            .expect("dx12 adapter");
    assert_eq!(dx12_adapter.get_info().backend, wgpu::Backend::Dx12);
}

fn gpu_test_box_mesh(half: [f32; 3], color: [f32; 4]) -> (crate::MeshDraw, [[f32; 3]; 2]) {
    let [hx, hy, hz] = half;
    let corners = [
        [-hx, -hy, hz],
        [hx, -hy, hz],
        [hx, hy, hz],
        [-hx, hy, hz],
        [hx, -hy, -hz],
        [-hx, -hy, -hz],
        [-hx, hy, -hz],
        [hx, hy, -hz],
    ];
    let faces = [
        ([0, 1, 2, 3], [0.0, 0.0, 1.0]),
        ([4, 5, 6, 7], [0.0, 0.0, -1.0]),
        ([5, 0, 3, 6], [-1.0, 0.0, 0.0]),
        ([1, 4, 7, 2], [1.0, 0.0, 0.0]),
        ([3, 2, 7, 6], [0.0, 1.0, 0.0]),
        ([5, 4, 1, 0], [0.0, -1.0, 0.0]),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (quad, n) in faces {
        let base = vertices.len() as u32;
        let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        for (k, &vi) in quad.iter().enumerate() {
            vertices.push(crate::MeshVertex {
                world: corners[vi],
                normal: n,
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: uvs[k],
                base_color: color,
                metallic: 0.0,
                roughness: 0.85,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (
        crate::MeshDraw { vertices, indices },
        [[-hx, -hy, -hz], [hx, hy, hz]],
    )
}

fn gpu_test_perspective_vp(eye: [f32; 3], target: [f32; 3], aspect: f32) -> [[f32; 4]; 4] {
    let normalize3 = |v: [f32; 3]| -> [f32; 3] {
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / len, v[1] / len, v[2] / len]
    };
    let cross3 = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot3 = |a: [f32; 3], b: [f32; 3]| -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] };
    let f = normalize3([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let r = normalize3(cross3(f, [0.0, 1.0, 0.0]));
    let u = cross3(r, f);
    let view = [
        [r[0], u[0], -f[0], 0.0],
        [r[1], u[1], -f[1], 0.0],
        [r[2], u[2], -f[2], 0.0],
        [-dot3(r, eye), -dot3(u, eye), dot3(f, eye), 1.0],
    ];
    let near = 0.2f32;
    let far = 100.0f32;
    let h = 1.0 / (60.0f32.to_radians() * 0.5).tan();
    let proj = [
        [h / aspect, 0.0, 0.0, 0.0],
        [0.0, h, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, (near * far) / (near - far), 0.0],
    ];
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for row in 0..4 {
            out[c][row] = (0..4).map(|k| proj[k][row] * view[c][k]).sum();
        }
    }
    out
}

#[test]
#[ignore = "requires GPU device"]
fn clustered_forward_plus_300_lights_on_gpu() {
    for backend in [super::Backends::VULKAN, super::Backends::DX12] {
        let (_adapter, device, queue) =
            pollster::block_on(crate::create_offscreen_device(backend)).expect("offscreen device");
        let mut renderer = crate::OffscreenRenderer::new(device, queue);
        let (floor_mesh, bounds) = gpu_test_box_mesh([12.0, 0.1, 12.0], [0.9, 0.9, 0.9, 1.0]);
        let tex = std::sync::Arc::new(crate::sprite::SpriteTexture {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        });
        let instances = vec![crate::MeshInstance {
            geometry_id: 1,
            texture_id: 1,
            mesh: std::sync::Arc::new(floor_mesh),
            texture: tex,
            texture_mips: None,
            model_matrix: crate::IDENTITY_MODEL_MATRIX,
            normal_matrix: crate::IDENTITY_NORMAL_MATRIX,
            dynamic_geometry: false,
            local_bounds: Some(bounds),
            visible_in_camera: true,
            skin_vertices: None,
            skin_matrices: None,
            material: None,
        }];
        let mut lights = Vec::with_capacity(300);
        for i in 0..300u32 {
            let gx = (i % 20) as f32 - 9.5;
            let gz = (i / 20) as f32 - 7.0;
            lights.push(crate::LocalLight {
                position: [gx, 1.1, gz],
                radius: 3.5,
                color: [1.0, 0.45, 0.15],
                intensity: 8.0,
                kind: crate::LocalLightKind::Point,
            });
        }
        let eye = [0.0, 6.0, 10.0];
        let mut quality = crate::RenderQuality::standard();
        quality.hdr_aces = false;
        quality.ssao = false;
        let scene = crate::sprite::SpriteScene::default();
        let req = crate::FrameRequest::new(
            &scene,
            crate::SpriteCamera::default(),
            crate::FrameSize {
                width: 160,
                height: 90,
            },
        )
        .with_depth(crate::Depth::Test)
        .with_mesh_instances(&instances)
        .with_local_lights(&lights)
        .with_mesh_lighting(crate::MeshLighting {
            view_projection: gpu_test_perspective_vp(eye, [0.0, 0.0, 0.0], 160.0 / 90.0),
            camera_position: eye,
            light_direction: [0.0, 1.0, 0.0],
            light_color: [0.0, 0.0, 0.0],
            ambient: 0.0,
        })
        .with_quality(quality);
        let pixels = renderer
            .render_to_buffer_with_overlay(req, None, |_| Ok(()))
            .expect("render 300 clustered lights");
        let lit_pixels = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 20 || px[1] > 10)
            .count();
        assert!(
            lit_pixels > 500,
            "expected Clustered Forward+ 300 lights to illuminate floor on {backend:?}, got {lit_pixels} lit pixels"
        );
    }
}

#[test]
#[ignore = "requires GPU device"]
fn hiz_occlusion_culling_drops_5000_hidden_meshes_on_gpu() {
    for backend in [super::Backends::VULKAN, super::Backends::DX12] {
        let (_adapter, device, queue) =
            pollster::block_on(crate::create_offscreen_device(backend)).expect("offscreen device");
        let mut renderer = crate::OffscreenRenderer::new(device, queue);
        let tex = std::sync::Arc::new(crate::sprite::SpriteTexture {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        });
        let (wall_mesh, wall_bounds) = gpu_test_box_mesh([12.0, 12.0, 0.5], [0.4, 0.4, 0.4, 1.0]);
        let (cube_mesh, cube_bounds) = gpu_test_box_mesh([0.25, 0.25, 0.25], [0.1, 1.0, 0.1, 1.0]);
        let cube_arc = std::sync::Arc::new(cube_mesh);
        let mut instances = Vec::with_capacity(5001);
        instances.push(crate::MeshInstance {
            geometry_id: 10,
            texture_id: 1,
            mesh: std::sync::Arc::new(wall_mesh),
            texture: tex.clone(),
            texture_mips: None,
            model_matrix: crate::IDENTITY_MODEL_MATRIX,
            normal_matrix: crate::IDENTITY_NORMAL_MATRIX,
            dynamic_geometry: false,
            local_bounds: Some(wall_bounds),
            visible_in_camera: true,
            skin_vertices: None,
            skin_matrices: None,
            material: None,
        });
        for i in 0..5000u32 {
            let x = ((i % 50) as f32 - 24.5) * 0.25;
            let y = (((i / 50) % 20) as f32 - 9.5) * 0.25;
            let z = -3.0 - (i / 1000) as f32 * 2.0;
            let mut m = crate::IDENTITY_MODEL_MATRIX;
            m[3] = [x, y, z, 1.0];
            instances.push(crate::MeshInstance {
                geometry_id: 11,
                texture_id: 1,
                mesh: cube_arc.clone(),
                texture: tex.clone(),
                texture_mips: None,
                model_matrix: m,
                normal_matrix: crate::IDENTITY_NORMAL_MATRIX,
                dynamic_geometry: false,
                local_bounds: Some(cube_bounds),
                visible_in_camera: true,
                skin_vertices: None,
                skin_matrices: None,
                material: None,
            });
        }
        let eye = [0.0, 0.0, 5.0];
        let scene = crate::sprite::SpriteScene::default();
        let req = crate::FrameRequest::new(
            &scene,
            crate::SpriteCamera::default(),
            crate::FrameSize {
                width: 160,
                height: 90,
            },
        )
        .with_depth(crate::Depth::Test)
        .with_mesh_instances(&instances)
        .with_mesh_lighting(crate::MeshLighting {
            view_projection: gpu_test_perspective_vp(eye, [0.0, 0.0, 0.0], 160.0 / 90.0),
            camera_position: eye,
            light_direction: [0.2, 0.8, 0.4],
            light_color: [1.0; 3],
            ambient: 0.3,
        });
        let _pixels = renderer
            .render_to_buffer_with_overlay(req, None, |_| Ok(()))
            .expect("render Hi-Z occluded scene");
        let stats = renderer.culling_stats();
        assert_eq!(stats.submitted_instances, 5001, "{backend:?}: {stats:?}");
        assert_eq!(stats.occluder_instances, 1, "{backend:?}: {stats:?}");
        assert_eq!(stats.surviving_instances, 1, "{backend:?}: {stats:?}");
        assert_eq!(stats.culled_instances, 5000, "{backend:?}: {stats:?}");
    }
}

#[test]
#[ignore = "requires GPU device"]
fn cdlod_terrain_height_splat_and_cave_hole_on_gpu() {
    for backend in [super::Backends::VULKAN, super::Backends::DX12] {
        let (_adapter, device, queue) =
            pollster::block_on(crate::create_offscreen_device(backend)).expect("offscreen device");
        let mut renderer = crate::OffscreenRenderer::new(device, queue);
        let w = 33_u32;
        let d = 33_u32;
        let mut heights_u16 = Vec::with_capacity((w * d) as usize);
        let mut splats = Vec::with_capacity((w * d) as usize);
        for z in 0..d {
            for x in 0..w {
                let nx = (x as f32 / (w - 1) as f32) - 0.5;
                let nz = (z as f32 / (d - 1) as f32) - 0.5;
                let ridge = (1.0 - (nx * nx + nz * nz).sqrt() * 1.4).max(0.0);
                heights_u16.push((ridge * 0.5 * 65535.0) as u16);
                let g_w = ((1.0 - ridge) * 255.0).round() as u8;
                let r_w = 255_u8.saturating_sub(g_w);
                splats.push([g_w, r_w, 0, 0, 0, 0, 0, 0]);
            }
        }
        let mut hole_mask = vec![0_u8; ((w - 1) * (d - 1)) as usize];
        for iz in 14..=17 {
            for ix in 14..=17 {
                hole_mask[(iz * (w - 1) + ix) as usize] = 255;
            }
        }
        let terrain = crate::TerrainDrawData {
            origin: [-32.0, 0.0, -32.0],
            grid_width: w,
            grid_depth: d,
            cell_size_m: 2.0,
            height_scale_m: 20.0,
            heights_u16,
            splat_weights: splats,
            hole_mask,
            layers: vec![
                crate::TerrainLayerGpu {
                    albedo: [0.15, 0.72, 0.22],
                    roughness: 0.85,
                    metallic: 0.0,
                    uv_scale: 0.5,
                    height_contrast: 2.0,
                    slope_rock_weight: 0.0,
                },
                crate::TerrainLayerGpu {
                    albedo: [0.75, 0.28, 0.18],
                    roughness: 0.90,
                    metallic: 0.0,
                    uv_scale: 0.5,
                    height_contrast: 2.5,
                    slope_rock_weight: 1.5,
                },
            ],
            nodes: Vec::new(),
        };
        let eye = [0.0, 28.0, 0.01];
        let scene = crate::sprite::SpriteScene::default();
        let mut req = crate::FrameRequest::new(
            &scene,
            crate::SpriteCamera::default(),
            crate::FrameSize {
                width: 128,
                height: 128,
            },
        )
        .with_depth(crate::Depth::Test)
        .with_terrain(Some(&terrain))
        .with_mesh_lighting(crate::MeshLighting {
            view_projection: gpu_test_perspective_vp(eye, [0.0, 0.0, 0.0], 1.0),
            camera_position: eye,
            light_direction: [0.3, 0.9, 0.2],
            light_color: [1.0; 3],
            ambient: 0.35,
        });
        req.clear = wgpu::Color {
            r: 0.02,
            g: 0.15,
            b: 0.95,
            a: 1.0,
        };
        req.quality.skybox = false;
        let pixels = renderer
            .render_to_buffer_with_overlay(req, None, |_| Ok(()))
            .expect("render CDLOD terrain");
        let center_idx = ((64 * 128) + 64) * 4;
        let hole_b = pixels[center_idx + 2];
        let hole_g = pixels[center_idx + 1];
        assert!(
            hole_b > hole_g && hole_b > 150,
            "{backend:?}: center cave hole should reveal bright blue clear color, got {:?}",
            &pixels[center_idx..center_idx + 4]
        );
        let corner_idx = ((20 * 128) + 20) * 4;
        let terrain_r = pixels[corner_idx];
        let terrain_g = pixels[corner_idx + 1];
        let terrain_b = pixels[corner_idx + 2];
        assert!(
            terrain_r.max(terrain_g) > terrain_b,
            "{backend:?}: solid terrain around hole should shade non-blue, got {:?}",
            &pixels[corner_idx..corner_idx + 4]
        );
    }
}

#[test]
#[ignore = "requires GPU device"]
fn gpu_foliage_scatter_and_octahedral_impostor_on_gpu() {
    for backend in [super::Backends::VULKAN, super::Backends::DX12] {
        let (_adapter, device, queue) =
            pollster::block_on(crate::create_offscreen_device(backend)).expect("offscreen device");
        let mut renderer = crate::OffscreenRenderer::new(device, queue);

        let (tree_mesh, _bounds) = gpu_test_box_mesh([1.0, 2.0, 1.0], [0.15, 0.72, 0.22, 1.0]);
        let atlas = crate::bake_octahedral_impostor_atlas(&tree_mesh, None, 4, 16);
        let impostor_mesh = crate::build_impostor_billboard_mesh(
            &atlas,
            &[[0.0, 0.0, -35.0, 3.0]],
            [0.0, 3.0, 8.0],
        );
        let impostor_frame = crate::MeshFrame {
            mesh: impostor_mesh,
            texture: atlas.albedo,
        };

        let foliage = crate::FoliageDrawData {
            center_xz: [0.0, 0.0],
            radius_m: 120.0,
            grid_dim: 64,
            ground_y: 0.0,
            time_secs: 1.5,
            wind_dir_xz: [1.0, 0.3],
            wind_strength: 0.6,
            blade_width: 0.22,
            blade_height: 1.1,
            base_color: [0.12, 0.55, 0.14],
            tip_color: [0.42, 0.88, 0.26],
            density: 1.0,
            benders: vec![[0.0, 0.0, 2.0, 2.5]],
        };

        let eye = [0.0, 2.5, 8.0];
        let scene = crate::sprite::SpriteScene::default();
        let req = crate::FrameRequest::new(
            &scene,
            crate::SpriteCamera::default(),
            crate::FrameSize {
                width: 128,
                height: 128,
            },
        )
        .with_depth(crate::Depth::Test)
        .with_meshes(std::slice::from_ref(&impostor_frame))
        .with_foliage(Some(&foliage))
        .with_mesh_lighting(crate::MeshLighting {
            view_projection: gpu_test_perspective_vp(eye, [0.0, 0.6, -5.0], 1.0),
            camera_position: eye,
            light_direction: [0.25, 0.9, 0.3],
            light_color: [1.0; 3],
            ambient: 0.35,
        });
        let pixels = renderer
            .render_to_buffer_with_overlay(req, None, |_| Ok(()))
            .expect("render foliage + octahedral impostor");
        let green_dominant_pixels = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[1] > px[0].saturating_add(15) && px[1] > px[2].saturating_add(15))
            .count();
        assert!(
            green_dominant_pixels > 250,
            "{backend:?}: expected dense green foliage + impostor pixels, got {green_dominant_pixels}"
        );
    }
}

#[test]
#[ignore = "requires GPU device"]
fn gerstner_water_refraction_foam_and_buoyancy_on_gpu() {
    for backend in [super::Backends::VULKAN, super::Backends::DX12] {
        let (_adapter, device, queue) =
            pollster::block_on(crate::create_offscreen_device(backend)).expect("offscreen device");
        let mut renderer = crate::OffscreenRenderer::new(device, queue);

        let tex = crate::sprite::SpriteTexture {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        };
        let (seabed_mesh, _) = gpu_test_box_mesh([25.0, 0.2, 25.0], [0.85, 0.78, 0.55, 1.0]);
        let seabed = crate::MeshFrame {
            mesh: crate::MeshDraw {
                vertices: seabed_mesh
                    .vertices
                    .into_iter()
                    .map(|mut v| {
                        v.world[1] -= 1.8;
                        v
                    })
                    .collect(),
                indices: seabed_mesh.indices,
            },
            texture: tex,
        };
        let water = crate::WaterDrawData {
            is_ocean: false,
            level_y: 0.0,
            center_xz: [0.0, 0.0],
            half_extents_xz: [30.0, 30.0],
            time_secs: 1.2,
            wave_amplitude: 0.25,
            wave_wavelength: 10.0,
            wave_speed: 2.0,
            deep_color: [0.02, 0.14, 0.30],
            shallow_color: [0.08, 0.48, 0.55],
            absorption: [0.65, 0.22, 0.08],
            foam_depth_m: 1.0,
            grid_subdiv: 32,
        };

        let eye = [0.0, 5.0, 14.0];
        let scene = crate::sprite::SpriteScene::default();
        let req = crate::FrameRequest::new(
            &scene,
            crate::SpriteCamera::default(),
            crate::FrameSize {
                width: 128,
                height: 128,
            },
        )
        .with_depth(crate::Depth::Test)
        .with_meshes(std::slice::from_ref(&seabed))
        .with_water(Some(&water))
        .with_mesh_lighting(crate::MeshLighting {
            view_projection: gpu_test_perspective_vp(eye, [0.0, 0.0, 0.0], 1.0),
            camera_position: eye,
            light_direction: [0.3, 0.9, 0.4],
            light_color: [1.0; 3],
            ambient: 0.35,
        });
        let pixels = renderer
            .render_to_buffer_with_overlay(req, None, |_| Ok(()))
            .expect("render Gerstner water");
        let ocean_pixels = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[2] > px[0] + 10)
            .count();
        assert!(
            ocean_pixels > 400,
            "{backend:?}: expected blue/cyan Beer-Lambert Gerstner water pixels, got {ocean_pixels}"
        );
    }
}

#[test]
#[ignore = "requires GPU device"]
fn day_night_atmosphere_clouds_and_volumetric_fog_shafts_on_gpu() {
    for backend in [super::Backends::VULKAN, super::Backends::DX12] {
        let (_adapter, device, queue) =
            pollster::block_on(crate::create_offscreen_device(backend)).expect("offscreen device");
        let mut renderer = crate::OffscreenRenderer::new(device, queue);
        let sky = crate::evaluate_day_night_sky(&crate::DayNightParams {
            time_of_day_hours: 17.5,
            cloud_coverage: 0.65,
            ..Default::default()
        });
        let (box_mesh, _bounds) = gpu_test_box_mesh([1.0, 4.0, 1.0], [0.25, 0.25, 0.28, 1.0]);
        let occluder = crate::MeshFrame {
            mesh: box_mesh,
            texture: SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            },
        };
        let eye = [0.0, 2.0, 10.0];
        let mut quality = crate::RenderQuality::ultra();
        quality.taa = false;
        quality.cloud_coverage = 0.65;
        quality.sky_time_secs = 4.2;
        quality.volumetric_density = 0.04;
        quality.atmosphere = crate::AtmosphereParams {
            sky_zenith: sky.sky_zenith,
            sky_horizon: sky.sky_horizon,
            sky_ground: sky.sky_ground,
            fog_color: sky.fog_color,
            fog_density: 0.008,
            fog_start: 2.0,
            fog_height_falloff: 0.02,
        };
        let scene = crate::sprite::SpriteScene::default();
        let req = crate::FrameRequest::new(
            &scene,
            crate::SpriteCamera::default(),
            crate::FrameSize {
                width: 128,
                height: 128,
            },
        )
        .with_depth(crate::Depth::Test)
        .with_quality(quality)
        .with_meshes(std::slice::from_ref(&occluder))
        .with_mesh_lighting(crate::MeshLighting {
            view_projection: gpu_test_perspective_vp(eye, [0.0, 2.5, 0.0], 1.0),
            camera_position: eye,
            light_direction: sky.sun_direction,
            light_color: sky.sun_color,
            ambient: sky.ambient,
        });
        let pixels = renderer
            .render_to_buffer_with_overlay(req, None, |_| Ok(()))
            .expect("render sunset clouds + froxel volumetric fog");
        let lit_pixels = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2]) > 80)
            .count();
        assert!(
            lit_pixels > 2000,
            "{backend:?}: expected lit sunset sky/clouds + volumetric fog, got {lit_pixels}"
        );
    }
}

#[test]
#[ignore = "requires GPU device"]
fn taa_halton_jitter_and_rcas_sharpening_on_gpu() {
    for backend in [super::Backends::VULKAN, super::Backends::DX12] {
        let (_adapter, device, queue) =
            pollster::block_on(crate::create_offscreen_device(backend)).expect("offscreen device");
        let mut renderer = crate::OffscreenRenderer::new(device, queue);
        let (cube, _bounds) = gpu_test_box_mesh([1.5, 1.5, 1.5], [0.85, 0.35, 0.25, 1.0]);
        let mesh_frame = crate::MeshFrame {
            mesh: cube,
            texture: SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            },
        };
        let eye = [2.5, 2.5, 5.0];
        let vp = gpu_test_perspective_vp(eye, [0.0, 0.0, 0.0], 1.0);
        let quality = crate::RenderQuality::ultra();
        let scene = crate::sprite::SpriteScene::default();
        let mut last_pixels = Vec::new();
        for _ in 0..3 {
            let req = crate::FrameRequest::new(
                &scene,
                crate::SpriteCamera::default(),
                crate::FrameSize {
                    width: 128,
                    height: 128,
                },
            )
            .with_depth(crate::Depth::Test)
            .with_quality(quality)
            .with_meshes(std::slice::from_ref(&mesh_frame))
            .with_mesh_lighting(crate::MeshLighting {
                view_projection: vp,
                camera_position: eye,
                light_direction: [0.4, 0.85, 0.35],
                light_color: [1.0; 3],
                ambient: 0.3,
            });
            last_pixels = renderer
                .render_to_buffer_with_overlay(req, None, |_| Ok(()))
                .expect("render multi-frame TAA + RCAS ultra frame");
        }
        let warm_center_pixels = last_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > px[2] + 15)
            .count();
        assert!(
            warm_center_pixels > 400,
            "{backend:?}: expected TAA+RCAS converged cube render, got {warm_center_pixels}"
        );
    }
}
