//! Automated GPU image-diff comparing full-res SSAO vs opt-in `half_res_ssao`.
//!
//! Run with:
//! `LUXURY_TEST_BACKEND=vulkan|dx12 cargo test --offline --locked -p luxury-render --test ssao_diff_gpu -- --ignored --test-threads=1`

use luxury_render::{
    Depth, FrameRequest, FrameSize, IDENTITY_MODEL_MATRIX, IDENTITY_NORMAL_MATRIX, MeshDraw,
    MeshInstance, MeshLighting, MeshVertex, MsaaSamples, OffscreenRenderer, RenderQuality,
    SpriteCamera, SpriteScene, SpriteTexture,
};
use std::sync::Arc;

fn mat4_perspective(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fov_y_rad * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far * nf, -1.0],
        [0.0, 0.0, far * near * nf, 0.0],
    ]
}

fn mat4_look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let norm = |v: [f32; 3]| {
        let l = dot(v, v).sqrt().max(1e-8);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let f = norm(sub(target, eye));
    let s = norm(cross(f, up));
    let u = cross(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot(s, eye), -dot(u, eye), dot(f, eye), 1.0],
    ]
}

fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] =
                a[0][r] * b[c][0] + a[1][r] * b[c][1] + a[2][r] * b[c][2] + a[3][r] * b[c][3];
        }
    }
    out
}

fn box_mesh(hx: f32, hy: f32, hz: f32, color: [f32; 4]) -> MeshDraw {
    type BoxFace = ([f32; 3], [f32; 4], [[f32; 3]; 4]);
    let faces: [BoxFace; 6] = [
        (
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
        ),
        (
            [0.0, 0.0, -1.0],
            [-1.0, 0.0, 0.0, 1.0],
            [
                [hx, -hy, -hz],
                [-hx, -hy, -hz],
                [-hx, hy, -hz],
                [hx, hy, -hz],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 1.0],
            [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
        ),
        (
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 1.0],
            [
                [-hx, -hy, -hz],
                [-hx, -hy, hz],
                [-hx, hy, hz],
                [-hx, hy, -hz],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
        ),
        (
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [
                [-hx, -hy, -hz],
                [hx, -hy, -hz],
                [hx, -hy, hz],
                [-hx, -hy, hz],
            ],
        ),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (n, tan, corners) in faces {
        let base = vertices.len() as u32;
        let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        for (p, uv) in corners.into_iter().zip(uvs) {
            vertices.push(MeshVertex {
                world: p,
                normal: n,
                tangent: tan,
                uv,
                base_color: color,
                metallic: 0.05,
                roughness: 0.72,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshDraw { vertices, indices }
}

fn build_crevice_scene() -> Vec<MeshInstance> {
    let white = Arc::new(SpriteTexture {
        width: 1,
        height: 1,
        rgba: vec![235, 232, 224, 255],
    });
    let floor = Arc::new(box_mesh(12.0, 0.25, 12.0, [0.85, 0.83, 0.80, 1.0]));
    let wall = Arc::new(box_mesh(12.0, 4.0, 0.3, [0.88, 0.85, 0.82, 1.0]));
    let pillar = Arc::new(box_mesh(0.55, 2.2, 0.55, [0.76, 0.72, 0.66, 1.0]));
    let crate_m = Arc::new(box_mesh(0.65, 0.65, 0.65, [0.72, 0.62, 0.50, 1.0]));

    let mut insts = Vec::new();
    let mut push = |gid, mesh, pos: [f32; 3], he: [f32; 3]| {
        let mut model = IDENTITY_MODEL_MATRIX;
        model[3] = [pos[0], pos[1], pos[2], 1.0];
        insts.push(MeshInstance {
            geometry_id: gid,
            texture_id: 1,
            mesh,
            texture: Arc::clone(&white),
            texture_mips: None,
            model_matrix: model,
            normal_matrix: IDENTITY_NORMAL_MATRIX,
            dynamic_geometry: false,
            local_bounds: Some([[-he[0], -he[1], -he[2]], he]),
            visible_in_camera: true,
            skin_vertices: None,
            skin_matrices: None,
            material: None,
        });
    };

    push(1, floor, [0.0, -0.25, 0.0], [12.0, 0.25, 12.0]);
    push(2, wall, [0.0, 3.75, -4.2], [12.0, 4.0, 0.3]);
    for i in -3..=3 {
        let x = i as f32 * 2.2;
        push(3, Arc::clone(&pillar), [x, 2.2, -3.1], [0.55, 2.2, 0.55]);
    }
    for (x, y, z) in [
        (-1.4, 0.65, -2.1),
        (0.0, 0.65, -2.1),
        (1.4, 0.65, -2.1),
        (-0.7, 1.95, -2.1),
        (0.7, 1.95, -2.1),
        (0.0, 0.65, -0.5),
    ] {
        push(4, Arc::clone(&crate_m), [x, y, z], [0.65, 0.65, 0.65]);
    }
    insts
}

#[test]
#[ignore = "requires a real GPU; run explicitly on vulkan/dx12"]
fn half_res_ssao_image_diff_preserves_crevices_and_edges() {
    let width = 1280u32;
    let height = 720u32;
    let size = FrameSize::new(width, height).expect("valid frame size");
    let backend = match std::env::var("LUXURY_TEST_BACKEND")
        .unwrap_or_else(|_| "vulkan".into())
        .to_ascii_lowercase()
        .as_str()
    {
        "dx12" => wgpu::Backends::DX12,
        _ => wgpu::Backends::VULKAN,
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: backend,
        flags: wgpu::InstanceFlags::empty(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        backend_options: wgpu::BackendOptions::default(),
        display: None,
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("no GPU adapter");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("luxury-ssao-diff"),
        required_features: wgpu::Features::empty(),
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .expect("request_device failed");
    let mut renderer = OffscreenRenderer::new(device, queue);
    let empty_scene = SpriteScene {
        textures: Vec::new(),
        quads: Vec::new(),
    };
    let cam = SpriteCamera {
        center: [0.0, 0.0],
        vertical_span: 10.0,
    };
    let eye = [5.5, 4.2, 7.2];
    let target = [0.0, 1.1, -2.2];
    let proj = mat4_perspective(
        50.0f32.to_radians(),
        width as f32 / height as f32,
        0.1,
        80.0,
    );
    let view = mat4_look_at(eye, target, [0.0, 1.0, 0.0]);
    let lighting = MeshLighting {
        view_projection: mat4_mul(proj, view),
        camera_position: eye,
        light_direction: [0.42, 0.78, 0.46],
        light_color: [1.0, 0.96, 0.90],
        ambient: 0.28,
    };
    let instances = build_crevice_scene();

    let render_mode = |renderer: &mut OffscreenRenderer, half_res: bool| -> Vec<u8> {
        let q = RenderQuality::cinematic().with_half_res_ssao(half_res);
        let mut req = FrameRequest::new(&empty_scene, cam, size)
            .with_depth(Depth::Test)
            .with_msaa(MsaaSamples::X4)
            .with_quality(q)
            .with_mesh_lighting(lighting)
            .with_mesh_instances(&instances);
        req.clear = wgpu::Color {
            r: 0.12,
            g: 0.18,
            b: 0.28,
            a: 1.0,
        };
        let mut out = Vec::new();
        for _ in 0..2 {
            out = renderer
                .render_to_buffer_with_overlay(req.clone(), None, |_| Ok(()))
                .expect("render crevice scene");
        }
        out
    };

    let full = render_mode(&mut renderer, false);
    let half = render_mode(&mut renderer, true);
    assert_eq!(full.len(), half.len());

    let luma = |buf: &[u8], x: u32, y: u32| -> f64 {
        let idx = ((y * width + x) * 4) as usize;
        0.2126 * f64::from(buf[idx])
            + 0.7152 * f64::from(buf[idx + 1])
            + 0.0722 * f64::from(buf[idx + 2])
    };
    let mut sum_abs = 0.0f64;
    let mut sum_signed = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut max_diff = 0u8;
    let mut max_xy = (0u32, 0u32);
    let mut edge_sum_abs = 0.0f64;
    let mut edge_count = 0u64;
    let mut non_edge_sum_abs = 0.0f64;
    let mut non_edge_count = 0u64;
    let channels = (width as usize) * (height as usize) * 3;

    for y in 0..height {
        for x in 0..width {
            let idx = ((y * width + x) * 4) as usize;
            let mut px_err = 0.0f64;
            for c in 0..3 {
                let d = full[idx + c].abs_diff(half[idx + c]);
                if d > max_diff {
                    max_diff = d;
                    max_xy = (x, y);
                }
                let df = f64::from(d);
                sum_abs += df;
                sum_signed += f64::from(half[idx + c]) - f64::from(full[idx + c]);
                sum_sq += df * df;
                px_err += df;
            }
            if x > 0 && x + 1 < width && y > 0 && y + 1 < height {
                let gx = (luma(&full, x + 1, y) - luma(&full, x - 1, y)).abs();
                let gy = (luma(&full, x, y + 1) - luma(&full, x, y - 1)).abs();
                if gx + gy > 18.0 {
                    edge_sum_abs += px_err / 3.0;
                    edge_count += 1;
                } else {
                    non_edge_sum_abs += px_err / 3.0;
                    non_edge_count += 1;
                }
            }
        }
    }

    let mae = sum_abs / channels as f64;
    let bias = sum_signed / channels as f64;
    let mse = sum_sq / channels as f64;
    let psnr = if mse <= 1e-12 {
        99.0
    } else {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    };
    let edge_mae = if edge_count > 0 {
        edge_sum_abs / edge_count as f64
    } else {
        0.0
    };
    let non_edge_mae = if non_edge_count > 0 {
        non_edge_sum_abs / non_edge_count as f64
    } else {
        0.0
    };
    println!(
        "SSAO_DIFF backend={:?} res={}x{} mae={mae:.4} bias={bias:+.4} non_edge_mae={non_edge_mae:.4} psnr_db={psnr:.2} max_diff={max_diff}@{max_xy:?} edge_mae={edge_mae:.4} edge_pixels={edge_count}",
        backend, width, height
    );
    // Exact `(2p+1, 2p+1)` center reuse + inverse-depth Laplacian (`rel_lap > 0.015`)
    // and AO spread (`> 0.14`) refinement cut MAE 0.1873 -> ~0.033, raised PSNR
    // 44.32 -> ~52.8 dB, and lowered `edge_mae` 5.08 -> ~0.83 on both Vulkan & DX12.
    // `half_res_ssao` remains opt-in (`false`) because on the edge-dense 5 000-box
    // `res_4k_4x` stress scene the divergent edge refinement reduces SSAO savings
    // below the 40% auto-enable gate (`6.449 ms` vs `6.906 ms` full-res).
    assert!(mae < 0.08, "half_res_ssao MAE {mae:.4} exceeded 0.08");
    assert!(psnr > 50.0, "half_res_ssao PSNR {psnr:.2} dB below 50.0");
    assert!(
        edge_mae < 1.5,
        "half_res_ssao edge_mae {edge_mae:.4} exceeded 1.5"
    );
}
