//! Overload cliff tests (`16 385` draws, `1 025`/`2 048` lights, oversized RT,
//! invalid `NaN` payloads) verifying deterministic refusal and clean recovery.

use crate::geom::{box_mesh, mat4_look_at_rh, mat4_mul, mat4_perspective_rh, solid_texture};
use luxury_render::{
    Depth, FrameRequest, FrameSize, IDENTITY_MODEL_MATRIX, IDENTITY_NORMAL_MATRIX, LocalLight,
    LocalLightKind, MAX_LOCAL_LIGHTS, MAX_SURFACE_3D_DRAWS, MeshInstance, MeshLighting,
    MsaaSamples, OffscreenRenderer, RenderQuality, SpriteCamera, SpriteScene,
};
use std::sync::Arc;

pub fn run_overload_cliffs(renderer: &mut OffscreenRenderer, backend_name: &str) {
    let mut passed = 0u32;
    let mut failed = 0u32;
    let size = FrameSize::new(640, 360).expect("valid size");
    let view = mat4_look_at_rh([0.0, 2.0, 8.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let proj = mat4_perspective_rh(60.0f32.to_radians(), 16.0 / 9.0, 0.1, 200.0);
    let lighting = MeshLighting {
        view_projection: mat4_mul(proj, view),
        camera_position: [0.0, 2.0, 8.0],
        light_direction: [0.4, 0.8, 0.3],
        light_color: [1.0, 0.98, 0.95],
        ambient: 0.2,
    };
    let mesh = Arc::new(box_mesh(0.5, 0.5, 0.5, [0.7, 0.7, 0.7, 1.0], 0.5, 0.1));
    let tex = solid_texture([200, 200, 200, 255]);
    let base_inst = MeshInstance {
        geometry_id: 1,
        texture_id: 1,
        mesh,
        texture: tex,
        texture_mips: None,
        model_matrix: IDENTITY_MODEL_MATRIX,
        normal_matrix: IDENTITY_NORMAL_MATRIX,
        dynamic_geometry: false,
        local_bounds: Some([[-0.5; 3], [0.5; 3]]),
        visible_in_camera: true,
        skin_vertices: None,
        skin_matrices: None,
        material: None,
    };
    let empty_scene = SpriteScene {
        textures: Vec::new(),
        quads: Vec::new(),
    };
    let cam = SpriteCamera {
        center: [0.0, 0.0],
        vertical_span: 10.0,
    };

    let mut check = |name: &str, res: Result<(), std::io::Error>, expected_substr: &str| match res {
        Err(e) if e.to_string().contains(expected_substr) => {
            passed += 1;
            println!("CLIFF={name} backend={backend_name} status=PASS err=\"{e}\"");
        }
        Err(e) => {
            failed += 1;
            println!("CLIFF={name} backend={backend_name} status=FAIL unexpected_err=\"{e}\"");
        }
        Ok(()) => {
            failed += 1;
            println!("CLIFF={name} backend={backend_name} status=FAIL unexpected_ok");
        }
    };

    // 1. Draw count overflow: MAX_SURFACE_3D_DRAWS + 1
    let too_many_draws = vec![base_inst.clone(); MAX_SURFACE_3D_DRAWS + 1];
    let r1 = renderer.render_benchmark_frame(
        FrameRequest::new(&empty_scene, cam, size)
            .with_depth(Depth::Test)
            .with_mesh_instances(&too_many_draws)
            .with_mesh_lighting(lighting),
        None,
    );
    check("draws_16385", r1, "16384");

    // 2. Light count overflow: 1025 and 2048
    let make_lights = |n: usize| -> Vec<LocalLight> {
        (0..n)
            .map(|i| LocalLight {
                position: [i as f32 * 0.1, 1.0, 0.0],
                radius: 5.0,
                color: [1.0, 1.0, 1.0],
                intensity: 1.0,
                kind: LocalLightKind::Point,
            })
            .collect()
    };
    let l1025 = make_lights(MAX_LOCAL_LIGHTS + 1);
    let r2 = renderer.render_benchmark_frame(
        FrameRequest::new(&empty_scene, cam, size)
            .with_depth(Depth::Test)
            .with_mesh_instances(std::slice::from_ref(&base_inst))
            .with_mesh_lighting(lighting)
            .with_local_lights(&l1025),
        None,
    );
    check("lights_1025", r2, "1024");

    let l2048 = make_lights(2048);
    let r3 = renderer.render_benchmark_frame(
        FrameRequest::new(&empty_scene, cam, size)
            .with_depth(Depth::Test)
            .with_mesh_instances(std::slice::from_ref(&base_inst))
            .with_mesh_lighting(lighting)
            .with_local_lights(&l2048),
        None,
    );
    check("lights_2048", r3, "1024");

    // 3. Oversized RT (> 4096x4096 pixel budget)
    let huge_size = FrameSize::new(4097, 4097).expect("FrameSize permits up to 8192");
    let r4 = renderer.render_benchmark_frame(
        FrameRequest::new(&empty_scene, cam, huge_size)
            .with_depth(Depth::Test)
            .with_mesh_instances(std::slice::from_ref(&base_inst))
            .with_mesh_lighting(lighting),
        None,
    );
    check("rt_4097x4097", r4, "pixel budget");

    // 4. NaN transform rejection
    let mut nan_inst = base_inst.clone();
    nan_inst.model_matrix[3][0] = f32::NAN;
    let r5 = renderer.render_benchmark_frame(
        FrameRequest::new(&empty_scene, cam, size)
            .with_depth(Depth::Test)
            .with_mesh_instances(&[nan_inst])
            .with_mesh_lighting(lighting),
        None,
    );
    check("nan_transform", r5, "non-finite");

    // 5. NaN light rejection
    let bad_light = [LocalLight {
        position: [0.0, f32::INFINITY, 0.0],
        radius: 5.0,
        color: [1.0, 1.0, 1.0],
        intensity: 1.0,
        kind: LocalLightKind::Point,
    }];
    let r6 = renderer.render_benchmark_frame(
        FrameRequest::new(&empty_scene, cam, size)
            .with_depth(Depth::Test)
            .with_mesh_instances(std::slice::from_ref(&base_inst))
            .with_mesh_lighting(lighting)
            .with_local_lights(&bad_light),
        None,
    );
    check("inf_light", r6, "invalid");

    // 6. Deterministic prioritization for 2048 lights -> 1024 kept + 1024 dropped.
    let (kept, dropped) =
        luxury_render::prioritize_local_lights(&l2048, lighting.camera_position, MAX_LOCAL_LIGHTS);
    if kept.len() == MAX_LOCAL_LIGHTS && dropped == 1024 {
        passed += 1;
        println!(
            "CLIFF=lights_2048_prioritize backend={backend_name} status=PASS kept={} dropped={dropped}",
            kept.len()
        );
    } else {
        failed += 1;
        println!(
            "CLIFF=lights_2048_prioritize backend={backend_name} status=FAIL kept={} dropped={dropped}",
            kept.len()
        );
    }

    // 7. Recovery frame must succeed cleanly after every refusal.
    let recovery = renderer.render_benchmark_frame(
        FrameRequest::new(&empty_scene, cam, size)
            .with_depth(Depth::Test)
            .with_msaa(MsaaSamples::X4)
            .with_mesh_instances(&[base_inst])
            .with_mesh_lighting(lighting)
            .with_quality(RenderQuality::ultra()),
        None,
    );
    match recovery {
        Ok(()) => {
            passed += 1;
            println!("CLIFF=recovery_after_cliffs backend={backend_name} status=PASS");
        }
        Err(e) => {
            failed += 1;
            println!("CLIFF=recovery_after_cliffs backend={backend_name} status=FAIL err=\"{e}\"");
        }
    }
    println!("OVERLOAD_SUMMARY backend={backend_name} passed={passed} failed={failed}");
}
