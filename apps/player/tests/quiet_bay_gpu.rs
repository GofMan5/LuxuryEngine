//! Offscreen GPU verification & visual capture for `games/quiet-bay-beacon`:
//! - Loads Schema 11 island scene + `story.json` sidecar + Terrain + Water + SSAO
//! - Verifies 4x MSAA terrain depth prepass under Vulkan / DX12 (`LUXURY_TEST_BACKEND`)
//! - Optional `LUXURY_BAY_SHOT=<path.ppm>` dumps a 1280x720 RGB P6 screenshot

use luxury_player::{
    hud,
    play3d::PlaySession3D,
    story::{StoryDocument, StoryRuntime},
};
use luxury_render::{
    Backends, Depth, FrameRequest, FrameSize, MsaaSamples, NDC_CAMERA, OffscreenRenderer,
    RenderQuality, create_offscreen_device,
};
use luxury_runtime::{Camera3D, CameraPose3D, CameraView3D, OrbitCamera3D, Vec3};
use std::path::PathBuf;

fn backend_from_env() -> (Backends, &'static str) {
    match std::env::var("LUXURY_TEST_BACKEND")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "dx12" => (Backends::DX12, "dx12"),
        _ => (Backends::VULKAN, "vulkan"),
    }
}

#[test]
#[ignore = "requires GPU adapter; run with --ignored --test-threads=1"]
fn quiet_bay_beacon_renders_terrain_water_and_story_hud_offscreen() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../games/quiet-bay-beacon");
    let project = luxury_scene::load_project(&root).expect("load quiet-bay-beacon");
    let scene3d = project.scene.scene3d.as_ref().expect("scene3d");
    let doc = StoryDocument::load_optional(&root)
        .expect("load story.json")
        .expect("story.json present");
    let story = StoryRuntime::new(doc);

    let mut session = PlaySession3D::new(scene3d).expect("play session");
    session.set_hide_trigger_boxes(true);
    session.prewarm(&project.models);

    let size = FrameSize::new(1280, 720).expect("1280x720");
    let (backends, backend_name) = backend_from_env();
    let (_adapter, device, queue) =
        pollster::block_on(create_offscreen_device(backends)).expect("offscreen GPU");
    let mut renderer = OffscreenRenderer::new(device, queue);

    // Optional framing override for showcase capture: slightly elevated harbor/lighthouse view.
    if std::env::var_os("LUXURY_BAY_SHOT").is_some() {
        let target = Vec3::new(0.0, 6.0, 0.0);
        let eye = Vec3::new(18.0, 14.0, 42.0);
        let view = CameraView3D {
            pose: CameraPose3D {
                eye,
                forward: (target - eye).normalize(),
                up: Vec3::Y,
            },
            camera: Camera3D::new(52.0, 0.2, 400.0).expect("camera"),
        };
        session.set_orbit_camera(Some(OrbitCamera3D::from_authored(&view, target, true)));
    }

    let frame = session
        .frame(&project.models, size.width as f32 / size.height as f32)
        .expect("frame");
    assert!(frame.terrain.is_some(), "expected CDLOD terrain draw data");
    assert!(frame.water.is_some(), "expected Gerstner water draw data");

    let snapshot = hud::from_3d(&session.world().hud(), luxury_player::play::STEP, false);
    let story_view = story.hud_view();
    let mut hud_scene = hud::initial_scene();
    hud_scene.quads = hud::build_quads_with_menu_and_story(
        &snapshot,
        false,
        None,
        Some(&story_view),
        size.width,
        size.height,
        1.0,
    );

    let mut quality = RenderQuality::cinematic();
    quality.taa = false;
    quality.atmosphere = frame.atmosphere.unwrap_or_default();

    let req = FrameRequest::new(&frame.boxes, NDC_CAMERA, size)
        .with_depth(Depth::Test)
        .with_msaa(MsaaSamples::X4)
        .with_quality(quality)
        .with_mesh_instances(&frame.meshes)
        .with_mesh_lighting(frame.lighting)
        .with_shadow_cascade(frame.shadow_cascade)
        .with_local_lights(&frame.local_lights)
        .with_particles(&frame.particles)
        .with_terrain(frame.terrain.as_ref())
        .with_water(frame.water.as_ref())
        .with_overlay(&hud_scene);

    let pixels = renderer
        .render_to_buffer_with_overlay(req, frame.shadow, |_| Ok(()))
        .expect("offscreen render");
    assert_eq!(pixels.len(), (size.width * size.height * 4) as usize);

    let mut distinct = std::collections::HashSet::new();
    let mut non_black = 0usize;
    for px in pixels.as_chunks::<4>().0.iter().step_by(23) {
        if px[0] > 8 || px[1] > 8 || px[2] > 8 {
            non_black += 1;
        }
        distinct.insert((px[0] / 8, px[1] / 8, px[2] / 8));
    }
    assert!(
        non_black > 20_000,
        "quiet-bay-beacon frame looks dark/black ({backend_name}): {non_black}"
    );
    assert!(
        distinct.len() >= 12,
        "quiet-bay-beacon frame lacks color variety ({backend_name}): {}",
        distinct.len()
    );
    eprintln!(
        "event=quiet_bay_gpu_ok backend={backend_name} meshes={} non_black_samples={non_black} color_buckets={}",
        frame.meshes.len(),
        distinct.len()
    );

    if let Some(out_path) = std::env::var_os("LUXURY_BAY_SHOT") {
        let mut ppm = Vec::with_capacity(32 + (size.width * size.height * 3) as usize);
        ppm.extend_from_slice(format!("P6\n{} {}\n255\n", size.width, size.height).as_bytes());
        for px in pixels.as_chunks::<4>().0 {
            ppm.extend_from_slice(&px[..3]);
        }
        std::fs::write(&out_path, ppm).expect("write ppm");
        eprintln!(
            "event=quiet_bay_shot_saved path={}",
            out_path.to_string_lossy()
        );
    }
}
