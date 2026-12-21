//! Real-GPU regression for one directional shadow, without a window.
use luxury_player::scene3d_meshes::fit_mesh_shadow;
use luxury_render::{
    Backends, Depth, FrameRequest, FrameSize, MeshDraw, MeshFrame, MeshLighting, MeshVertex,
    SpriteCamera, SpriteScene, SpriteTexture, render_shadowed_to_buffer, render_to_buffer,
};
use luxury_runtime::{Camera3D, CameraPose3D, CameraView3D, Vec3, project_clip};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn quad(x: f32, y: f32, z: f32, half: f32) -> MeshDraw {
    MeshDraw {
        vertices: [(-half, -half), (half, -half), (half, half), (-half, half)]
            .map(|(dx, dy)| MeshVertex {
                world: [x + dx, y + dy, z],
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [0.0; 2],
                base_color: [0.8, 0.8, 0.8, 1.0],
                metallic: 0.0,
                roughness: 1.0,
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

fn pixel(frame: &[u8], x: usize, y: usize) -> [u8; 4] {
    let offset = (y * WIDTH as usize + x) * 4;
    frame[offset..offset + 4].try_into().unwrap()
}

fn fixture_lighting() -> MeshLighting {
    let view = CameraView3D {
        camera: Camera3D::new(60.0, 0.1, 100.0).unwrap(),
        pose: CameraPose3D::new(Vec3::Z * 3.0, -Vec3::Z, Vec3::Y).unwrap(),
    };
    MeshLighting {
        view_projection: view.view_projection(WIDTH as f32 / HEIGHT as f32).unwrap(),
        camera_position: view.pose.eye.to_array(),
        light_direction: (Vec3::X + Vec3::Z).normalize().to_array(),
        light_color: [1.0; 3],
        ambient: 0.15,
    }
}

fn white() -> SpriteTexture {
    SpriteTexture {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
    }
}

#[test]
fn light_fit_contains_translated_geometry_and_handles_vertical_light() {
    let frames = [MeshFrame {
        mesh: quad(15.0, 7.0, -12.0, 0.5),
        texture: white(),
    }];
    for direction in [Vec3::Y, -Vec3::Y, Vec3::X + Vec3::Z] {
        let shadow = fit_mesh_shadow(&frames, direction).unwrap();
        for vertex in &frames[0].mesh.vertices {
            let [x, y, z, w] =
                project_clip(shadow.light_view_projection, Vec3::from_array(vertex.world));
            assert_eq!(w, 1.0);
            assert!(x.abs() < 1.0 && y.abs() < 1.0 && z > 0.0 && z < 1.0);
        }
    }
    assert!(fit_mesh_shadow(&[], Vec3::Z).is_none());
    assert!(fit_mesh_shadow(&frames, Vec3::ZERO).is_none());
    let mut bad = frames;
    bad[0].mesh.vertices[0].world[0] = f32::NAN;
    assert!(fit_mesh_shadow(&bad, Vec3::Z).is_none());
}

#[test]
#[ignore = "requires a real GPU; set LUXURY_TEST_BACKEND=dx12 or vulkan"]
fn directional_shadow_follows_the_caster_and_preserves_ambient() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backend;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("shadow GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
        let scene = SpriteScene::default();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let lighting = fixture_lighting();
        let frame = |caster_y: f32, with_shadow: bool| {
            let meshes = [
                MeshFrame {
                    mesh: quad(0.0, 0.0, 0.0, 1.1),
                    texture: white(),
                },
                MeshFrame {
                    mesh: quad(0.0, caster_y, 0.5, 0.16),
                    texture: white(),
                },
            ];
            let request = FrameRequest::new(&scene, SpriteCamera::default(), size)
                .with_depth(Depth::Test)
                .with_meshes(&meshes)
                .with_mesh_lighting(lighting);
            if with_shadow {
                let shadow = fit_mesh_shadow(&meshes, Vec3::from_array(lighting.light_direction))
                    .expect("fit a shadow around the posed meshes");
                render_shadowed_to_buffer(&device, &queue, request, shadow).unwrap()
            } else {
                render_to_buffer(&device, &queue, request).unwrap()
            }
        };
        let unshadowed = frame(0.0, false);
        let stationary = frame(0.0, true);
        let moved = frame(0.45, true);
        let old_shadow = (134, 90);
        let new_shadow = (134, 66);
        let unaffected = (186, 90);
        let sample = |f: &[u8], (x, y)| pixel(f, x, y);
        let old_lit = sample(&unshadowed, old_shadow);
        let old_dark = sample(&stationary, old_shadow);
        let new_lit = sample(&stationary, new_shadow);
        let new_dark = sample(&moved, new_shadow);
        eprintln!("shadow old: {old_lit:?}->{old_dark:?}; moved: {new_lit:?}->{new_dark:?}");
        assert!(old_lit[0].saturating_sub(old_dark[0]) > 25);
        assert!(new_lit[0].saturating_sub(new_dark[0]) > 25);
        // Linear ambient = 0.8 * 0.15; sRGB(0.12) is approximately 97.
        assert!(old_dark[0].abs_diff(97) <= 2);
        assert!(new_dark[0].abs_diff(97) <= 2);
        assert_eq!(sample(&moved, old_shadow), old_lit);
        assert_eq!(
            sample(&stationary, unaffected),
            sample(&unshadowed, unaffected)
        );
        assert_eq!(sample(&moved, unaffected), sample(&unshadowed, unaffected));

        // Exercise the authoring/import path too: two bindings to the shipped
        // triangle asset, arranged in a test copy of the scene on disk's DTO.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/gltf-triangle-project");
        let mut project = luxury_scene::load_project(&root).unwrap();
        let authored = project.scene.scene3d.as_mut().unwrap();
        let receiver = authored
            .bodies
            .iter_mut()
            .find(|b| b.name == "Sign")
            .unwrap();
        receiver.center = [0.0, 1.0, 0.0];
        receiver.half_extents = [1.5, 1.0, 0.45];
        let binding = receiver.asset;
        let caster = authored.bodies.iter_mut().find(|b| b.dynamic).unwrap();
        caster.center = [0.6, 1.0, 0.8];
        caster.half_extents = [0.24, 0.24, 0.1];
        caster.asset = binding;
        let camera = authored.camera.as_mut().unwrap();
        camera.eye = [0.0, 1.0, 4.0];
        camera.forward = [0.0, 0.0, -1.0];
        authored.light = Some(luxury_scene::LightDocument {
            direction: [-1.0, 0.0, -1.0],
        });
        project.scene.validate(&project.manifest).unwrap();
        let world =
            luxury_runtime::World3D::from_scene(project.scene.scene3d.as_ref().unwrap()).unwrap();
        let camera = world.camera_view().unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;
        let meshes =
            luxury_player::scene3d_meshes::mesh_frames(&world, &project.models, &camera, aspect)
                .unwrap();
        assert_eq!(meshes.len(), 2);
        let lighting =
            luxury_player::scene3d_meshes::mesh_lighting(&world, &camera, aspect).unwrap();
        let shadow = fit_mesh_shadow(&meshes, Vec3::from_array(lighting.light_direction)).unwrap();
        let request = FrameRequest::new(&scene, SpriteCamera::default(), size)
            .with_depth(Depth::Test)
            .with_meshes(&meshes)
            .with_mesh_lighting(lighting);
        let control = render_to_buffer(&device, &queue, request.clone()).unwrap();
        let shaded = render_shadowed_to_buffer(&device, &queue, request, shadow).unwrap();
        let (control_pixels, control_tail) = control.as_chunks::<4>();
        let (shaded_pixels, shaded_tail) = shaded.as_chunks::<4>();
        assert!(control_tail.is_empty() && shaded_tail.is_empty());
        assert_eq!(control_pixels.len(), (WIDTH * HEIGHT) as usize);
        assert_eq!(shaded_pixels.len(), control_pixels.len());
        let darkened = control_pixels
            .iter()
            .zip(shaded_pixels)
            .filter(|(before, after)| before[0].saturating_sub(after[0]) >= 8)
            .count();
        eprintln!("authored glTF shadow darkened pixels={darkened}");
        assert!(
            darkened >= 20,
            "the imported receiver must show a visible shadow"
        );
    });
}
