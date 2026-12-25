//! GPU Last-Known-Good WGSL shader hot-reload verification (Vulkan & DX12).

use luxury_render::{
    Backends, Depth, FrameRequest, FrameSize, IDENTITY_MODEL_MATRIX, IDENTITY_NORMAL_MATRIX,
    MeshDraw, MeshInstance, MeshLighting, MeshVertex, NDC_CAMERA, OffscreenRenderer,
    ReloadableShader, SpriteScene, SpriteTexture, create_offscreen_device,
};
use std::sync::Arc;

fn quad_instance() -> MeshInstance {
    let draw = MeshDraw {
        vertices: vec![
            MeshVertex {
                world: [-0.8, -0.8, 0.0],
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [0.0, 1.0],
                base_color: [0.2, 0.7, 0.3, 1.0],
                metallic: 0.1,
                roughness: 0.6,
            },
            MeshVertex {
                world: [0.8, -0.8, 0.0],
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [1.0, 1.0],
                base_color: [0.2, 0.7, 0.3, 1.0],
                metallic: 0.1,
                roughness: 0.6,
            },
            MeshVertex {
                world: [0.8, 0.8, 0.0],
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [1.0, 0.0],
                base_color: [0.2, 0.7, 0.3, 1.0],
                metallic: 0.1,
                roughness: 0.6,
            },
            MeshVertex {
                world: [-0.8, 0.8, 0.0],
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [0.0, 0.0],
                base_color: [0.2, 0.7, 0.3, 1.0],
                metallic: 0.1,
                roughness: 0.6,
            },
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    MeshInstance {
        geometry_id: 1001,
        texture_id: 1,
        mesh: Arc::new(draw),
        texture: Arc::new(SpriteTexture {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        }),
        texture_mips: None,
        model_matrix: IDENTITY_MODEL_MATRIX,
        normal_matrix: IDENTITY_NORMAL_MATRIX,
        dynamic_geometry: false,
        local_bounds: Some([[-0.8, -0.8, -0.1], [0.8, 0.8, 0.1]]),
        visible_in_camera: true,
        skin_vertices: None,
        skin_matrices: None,
        material: None,
    }
}

fn render_once(renderer: &mut OffscreenRenderer, instances: &[MeshInstance]) -> Vec<u8> {
    let scene = SpriteScene::default();
    let req = FrameRequest::new(
        &scene,
        NDC_CAMERA,
        FrameSize::new(128, 128).expect("valid frame size"),
    )
    .with_depth(Depth::Test)
    .with_mesh_instances(instances)
    .with_mesh_lighting(MeshLighting {
        view_projection: IDENTITY_MODEL_MATRIX,
        camera_position: [0.0, 0.0, 2.0],
        light_direction: [0.0, 0.2, 1.0],
        light_color: [1.0, 1.0, 1.0],
        ambient: 0.35,
    });
    renderer
        .render_to_buffer_with_overlay(req, None, |_| Ok(()))
        .expect("offscreen render")
}

#[test]
#[ignore = "requires GPU device (run with --ignored --test-threads=1)"]
fn shader_hot_reload_recovers_on_invalid_wgsl_and_applies_valid_update() {
    let backends = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
        Ok("dx12") => Backends::DX12,
        Ok("vulkan") => Backends::VULKAN,
        _ => Backends::VULKAN | Backends::DX12,
    };
    let (_adapter, device, queue) =
        pollster::block_on(create_offscreen_device(backends)).expect("GPU device");
    let mut renderer = OffscreenRenderer::new(device, queue);
    let inst = [quad_instance()];

    // 1. Baseline valid frame.
    let base_pixels = render_once(&mut renderer, &inst);

    // 2. Intentionally broken WGSL must return Err without panicking AND preserve pixel-identical LKG output.
    let err = renderer
        .reload_shader(ReloadableShader::Mesh, "fn vs_main(INVALID_SYNTAX @@@")
        .expect_err("broken WGSL must be rejected");
    assert_eq!(err.shader, ReloadableShader::Mesh);
    assert!(!err.message.is_empty());

    let after_err_pixels = render_once(&mut renderer, &inst);
    assert_eq!(
        base_pixels, after_err_pixels,
        "Last-Known-Good pipeline must render pixel-identically after rejected WGSL reload"
    );

    // 3. Valid modified WGSL must apply cleanly and visibly alter rendered pixels.
    let base_wgsl = include_str!("../src/mesh.wgsl");
    let clean_wgsl = base_wgsl.replace(
        "return shade_with_visibility(in, n, 1.0);",
        "return vec4<f32>(1.0, 0.0, 1.0, 1.0);",
    );
    assert_ne!(clean_wgsl, base_wgsl, "patch anchor missing in mesh.wgsl");

    renderer
        .reload_shader(ReloadableShader::Mesh, &clean_wgsl)
        .expect("valid patched WGSL must reload");
    let updated_pixels = render_once(&mut renderer, &inst);
    let changed = base_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(updated_pixels.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed > 2000,
        "expected hot-reloaded shader to change quad pixels, changed={changed}"
    );
}
