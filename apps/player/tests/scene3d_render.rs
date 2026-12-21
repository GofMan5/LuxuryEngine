//! End-to-end slice: an authored 3D document is simulated by the runtime,
//! projected through its own camera, drawn by the renderer and — on a real
//! GPU, without any window — read back and checked pixel by pixel.
//!
//! The binding lives in this test because the windowed player has no 3D
//! viewport yet (GPU/viewport gate, see STATUS); production code carries no
//! dead path for it.
use luxury_render::{Backfaces, Box3, SpriteQuad, scene3d_quads_clipped};
use luxury_runtime::{Vec3, World3D, project_clip};

/// Colour of a body in the debug 3D view: the character is red, static
/// obstacles gray, other dynamic bodies amber. Straight alpha, sRGB-ish
/// values that the sprite pass treats as linear tint.
fn tint_for(world: &World3D, id: luxury_scene::Uuid, dynamic: bool) -> [f32; 4] {
    if world.character_id() == Some(id) {
        [1.0, 0.25, 0.1, 1.0]
    } else if dynamic {
        [1.0, 0.75, 0.1, 1.0]
    } else {
        [0.55, 0.6, 0.7, 1.0]
    }
}

/// Projects every body of `world` through its camera into quads for
/// [`luxury_render::NDC_CAMERA`] at `aspect`, clipping faces to the frustum in
/// clip space so a body that straddles the near plane is cut, not dropped.
/// `None` when the world has no camera or the camera pose is invalid; bodies
/// entirely outside produce no quads.
pub fn scene3d_frame(world: &World3D, aspect: f32) -> Option<Vec<SpriteQuad>> {
    let view = world.camera_view()?;
    let view_projection = view.view_projection(aspect).ok()?;
    let boxes: Vec<Box3> = world
        .bodies()
        .map(|(id, body)| Box3 {
            min: body.aabb.min,
            max: body.aabb.max,
            tint: tint_for(world, id, body.dynamic),
        })
        .collect();
    Some(scene3d_quads_clipped(
        &boxes,
        aspect,
        |point| project_clip(view_projection, Vec3::new(point[0], point[1], point[2])),
        Backfaces::Cull {
            eye: [view.pose.eye.x, view.pose.eye.y, view.pose.eye.z],
        },
    ))
}

mod bind_tests {
    use super::*;
    use luxury_runtime::{Move3D, World3D};
    use luxury_scene::{Body3DDocument, Scene3D, Uuid};

    /// An authored 3D document with a camera looking down -Z from +Z, the
    /// same way a player-authored scene reaches the runtime.
    fn scene_with(bodies: Vec<Body3DDocument>, character: Uuid) -> Scene3D {
        Scene3D {
            bodies,
            triggers: Vec::new(),
            character,
            speed: 5.0,
            gravity: 9.81,
            camera: Some(luxury_scene::Camera3DDocument {
                fov_y: 60.0,
                near: 0.1,
                far: 100.0,
                eye: [0.0, 0.0, 8.0],
                forward: [0.0, 0.0, -1.0],
                up: [0.0, 1.0, 0.0],
            }),
            light: None,
            lights: Vec::new(),
            atmosphere: None,
            audio_emitters: Vec::new(),
            particle_emitters: Vec::new(),
            air_density: None,
            world_origin: None,
            terrain: None,
            waters: Vec::new(),
        }
    }

    #[test]
    fn frame_projects_every_body_through_the_authored_camera() {
        let character = Uuid::from_u128(1);
        let wall = Uuid::from_u128(2);
        let scene = scene_with(
            vec![
                Body3DDocument {
                    id: character,
                    name: "Player".into(),
                    half_extents: [0.5; 3],
                    center: [0.0, 0.0, 2.0],
                    dynamic: true,
                    asset: None,
                    rotation_xyzw: luxury_scene::default_identity_quat(),
                    scale: luxury_scene::default_unit_scale(),
                    shape: luxury_scene::ColliderShape3D::Box,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                },
                Body3DDocument {
                    id: wall,
                    name: "Wall".into(),
                    half_extents: [2.0, 1.0, 0.5],
                    center: [0.0, 0.0, -3.0],
                    dynamic: false,
                    asset: None,
                    rotation_xyzw: luxury_scene::default_identity_quat(),
                    scale: luxury_scene::default_unit_scale(),
                    shape: luxury_scene::ColliderShape3D::Box,
                    active: true,
                    tags: Vec::new(),
                    mover: None,
                    material: None,
                    mass_kg: None,
                    restitution: None,
                    friction: None,
                },
            ],
            character,
        );
        let world = World3D::from_scene(&scene).unwrap();
        let quads = scene3d_frame(&world, 1.0).expect("camera present");
        // The camera sits on each body's axis, so of its six faces only the
        // -Z face points at the eye; backface culling keeps that one, and the
        // clipped path emits one quad per fan triangle (two per face).
        assert_eq!(
            quads.len(),
            4,
            "2 bodies x 1 front-facing face x 2 fan triangles"
        );
        // Shading scales all colour channels equally, so classify by ratios.
        let character_red = |q: &SpriteQuad| q.tint[0] > 0.2 && q.tint[1] < 0.4 * q.tint[0];
        let wall_gray = |q: &SpriteQuad| {
            q.tint[2] > 0.05
                && (q.tint[0] / q.tint[2] - 0.55 / 0.7).abs() < 0.02
                && (q.tint[1] / q.tint[2] - 0.6 / 0.7).abs() < 0.02
        };
        assert_eq!(quads.iter().filter(|q| character_red(q)).count(), 2);
        assert_eq!(quads.iter().filter(|q| wall_gray(q)).count(), 2);
        // The wall is farther from the camera, so all of it is painted first.
        let last_gray = quads.iter().rposition(wall_gray).unwrap();
        let first_red = quads.iter().position(character_red).unwrap();
        assert!(last_gray < first_red, "far wall before near character");
    }

    #[test]
    fn frame_is_none_without_a_camera_and_follows_the_character() {
        let character = Uuid::from_u128(1);
        let mut scene = scene_with(
            vec![Body3DDocument {
                id: character,
                name: "Player".into(),
                half_extents: [0.5; 3],
                center: [0.0, 0.0, 2.0],
                dynamic: true,
                asset: None,
                rotation_xyzw: luxury_scene::default_identity_quat(),
                scale: luxury_scene::default_unit_scale(),
                shape: luxury_scene::ColliderShape3D::Box,
                active: true,
                tags: Vec::new(),
                mover: None,
                material: None,
                mass_kg: None,
                restitution: None,
                friction: None,
            }],
            character,
        );
        let without_camera = Scene3D {
            camera: None,
            light: None,
            ..scene.clone()
        };
        let world = World3D::from_scene(&without_camera).unwrap();
        assert!(scene3d_frame(&world, 1.0).is_none(), "no camera, no frame");

        // A body with the character flag moved by the controller is followed.
        let mut world = World3D::from_scene(&scene).unwrap();
        let before = scene3d_frame(&world, 1.0).unwrap();
        for _ in 0..25 {
            world
                .step(
                    std::time::Duration::from_millis(16),
                    Move3D {
                        right: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
        }
        let after = scene3d_frame(&world, 1.0).unwrap();
        // With backface culling the face count follows the pose: on the
        // camera axis the character shows only its -Z face; moved to the
        // right it also shows its -X face, so the count can only grow here.
        assert!(
            after.len() >= before.len(),
            "moving right never hides a visible face: {} -> {}",
            before.len(),
            after.len()
        );
        assert_eq!(
            before.len(),
            2,
            "on-axis character: one face, two fan triangles"
        );
        assert_eq!(after.len(), 4, "off-axis character: -Z and -X faces");
        let x_of = |quads: &[SpriteQuad]| -> f32 {
            quads
                .iter()
                .map(|q| q.corners.iter().map(|c| c[0]).sum::<f32>())
                .sum()
        };
        assert!(
            x_of(&after) > x_of(&before),
            "character moved right on screen: {} -> {}",
            x_of(&before),
            x_of(&after)
        );
        // Sanity: the unused document camera field is still the authored one.
        scene.camera = None;
        assert!(World3D::from_scene(&scene).is_ok());
    }
}

/// Explicit opt-in end-to-end slice on the real GPU without a window: an
/// authored document is simulated by the runtime, projected through its own
/// camera, drawn by the renderer and read back. Moving the character to the
/// right must move its red silhouette on screen.
mod gpu_test {
    use super::*;
    use luxury_render::{
        FrameRequest, FrameSize, NDC_CAMERA, SpriteScene, SpriteTexture, render_to_buffer,
    };
    use luxury_runtime::{Move3D, World3D};
    use luxury_scene::{Body3DDocument, Camera3DDocument, Scene3D, Uuid};

    fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
        let i = (y * 64 + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    }

    #[test]
    #[ignore = "requires a real GPU; run explicitly on each available backend"]
    fn authored_scene3d_renders_and_follows_the_character_on_gpu() {
        pollster::block_on(async {
            let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
                Ok("dx12") => wgpu::Backends::DX12,
                Ok("vulkan") => wgpu::Backends::VULKAN,
                _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
            };
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = backend;
            let instance = wgpu::Instance::new(desc);
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .unwrap();
            eprintln!("player scene3d GPU: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .unwrap();

            let character = Uuid::from_u128(1);
            let scene = Scene3D {
                bodies: vec![
                    Body3DDocument {
                        id: character,
                        name: "Player".into(),
                        half_extents: [0.5; 3],
                        center: [0.0, 0.0, 2.0],
                        dynamic: true,
                        asset: None,
                        rotation_xyzw: luxury_scene::default_identity_quat(),
                        scale: luxury_scene::default_unit_scale(),
                        shape: luxury_scene::ColliderShape3D::Box,
                        active: true,
                        tags: Vec::new(),
                        mover: None,
                        material: None,
                        mass_kg: None,
                        restitution: None,
                        friction: None,
                    },
                    Body3DDocument {
                        id: Uuid::from_u128(2),
                        name: "Wall".into(),
                        half_extents: [3.0, 1.5, 0.5],
                        center: [0.0, 0.0, -4.0],
                        dynamic: false,
                        asset: None,
                        rotation_xyzw: luxury_scene::default_identity_quat(),
                        scale: luxury_scene::default_unit_scale(),
                        shape: luxury_scene::ColliderShape3D::Box,
                        active: true,
                        tags: Vec::new(),
                        mover: None,
                        material: None,
                        mass_kg: None,
                        restitution: None,
                        friction: None,
                    },
                ],
                triggers: Vec::new(),
                character,
                speed: 5.0,
                gravity: 9.81,
                camera: Some(Camera3DDocument {
                    fov_y: 60.0,
                    near: 0.1,
                    far: 100.0,
                    eye: [0.0, 0.0, 8.0],
                    forward: [0.0, 0.0, -1.0],
                    up: [0.0, 1.0, 0.0],
                }),
                light: None,
                lights: Vec::new(),
                atmosphere: None,
                audio_emitters: Vec::new(),
                particle_emitters: Vec::new(),
                air_density: None,
                world_origin: None,
                terrain: None,
                waters: Vec::new(),
            };
            let mut world = World3D::from_scene(&scene).unwrap();
            let size = FrameSize::new(64, 64).unwrap();
            let render = |world: &World3D| -> Vec<u8> {
                let quads = scene3d_frame(world, 1.0).expect("authored camera");
                let scene = SpriteScene {
                    textures: vec![SpriteTexture {
                        width: 1,
                        height: 1,
                        rgba: vec![255; 4],
                    }],
                    quads,
                };
                render_to_buffer(
                    &device,
                    &queue,
                    FrameRequest::new(&scene, NDC_CAMERA, size)
                        .with_depth(luxury_render::Depth::Test),
                )
                .unwrap()
            };
            let is_red = |p: [u8; 4]| p[0] > 150 && p[2] < 80;
            let red_right = |pixels: &[u8]| -> Option<usize> {
                (0..64).rev().find(|&x| is_red(pixel(pixels, x, 32)))
            };

            let before = render(&world);
            let centre = pixel(&before, 32, 32);
            assert!(
                is_red(centre),
                "character red in the centre of the authored view: {centre:?}"
            );
            let r0 = red_right(&before).expect("red silhouette before");

            for _ in 0..20 {
                world
                    .step(
                        std::time::Duration::from_millis(16),
                        Move3D {
                            right: true,
                            ..Move3D::default()
                        },
                    )
                    .unwrap();
            }
            let after = render(&world);
            let centre_after = pixel(&after, 32, 32);
            let r1 = red_right(&after).expect("red silhouette after");
            eprintln!("centre before={centre:?} after={centre_after:?}; red right {r0} -> {r1}");
            assert!(r1 > r0 + 4, "red moved right on screen: {r0} -> {r1}");
            // 20 ticks x 16 ms x 5 m/s = 1.6 m: the character has left the
            // exact centre, which now shows the wall (blue-gray, not red).
            assert!(
                !is_red(centre_after),
                "centre no longer the character: {centre_after:?}"
            );
            assert!(
                centre_after[2] > centre_after[0],
                "the far wall is what remains in the centre: {centre_after:?}"
            );
        });
    }
}
