//! Explicit opt-in: a 3D playable scene whose static body is bound to the
//! imported glTF sample (`scene3d` body `asset`, scene schema 6), simulated
//! by the runtime from disk and rendered on the real GPU without a window.
//! This is the evidence that an asset reaches a *playable* frame — not a
//! lone mesh test — and that boxes and meshes share one depth buffer: the
//! character (a box) behind the mesh is hidden by it and reappears when it
//! jumps above it.
use luxury_player::scene3d_meshes;
use luxury_render::{
    Backends, Backfaces, Box3, Depth, FrameRequest, FrameSize, NDC_CAMERA, SpriteQuad, SpriteScene,
    SpriteTexture, scene3d_quads_clipped,
};
use luxury_runtime::{
    CameraView3D, FollowCamera3D, GameStatus, Move3D, Vec3, World3D, project_clip,
};
use luxury_scene::{
    AssetBinding, Body3DDocument, Camera3DDocument, ProjectManifest, SCENE_SCHEMA_VERSION, Scene,
    Scene3D, Uuid,
};
use std::{path::Path, time::Duration};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const STEP: Duration = Duration::from_millis(10);
const CHARACTER: Uuid = Uuid::from_u128(101);
const FLOOR: Uuid = Uuid::from_u128(102);
const PROP: Uuid = Uuid::from_u128(103);

fn character_tint() -> [f32; 4] {
    [1.0, 0.25, 0.1, 1.0]
}

fn is_character(p: [u8; 4], character_rgb: [u8; 3]) -> bool {
    // Exact tint match (±2 per channel) against the character's own colour
    // sampled from the plain frame: the mesh's texture (200,100,50) is red
    // too, so a hue threshold cannot tell them apart.
    (0..3)
        .into_iter()
        .all(|c| p[c].abs_diff(character_rgb[c]) <= 2)
        && p[3] == 255
}

fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * WIDTH as usize + x) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn count(pixels: &[u8], character_rgb: [u8; 3]) -> usize {
    (0..WIDTH as usize * HEIGHT as usize)
        .filter(|&i| {
            is_character(
                pixel(pixels, i % WIDTH as usize, i / WIDTH as usize),
                character_rgb,
            )
        })
        .count()
}

fn diff_bbox(a: &[u8], b: &[u8]) -> (usize, Option<(usize, usize, usize, usize)>) {
    let mut changed = 0usize;
    let mut bbox: Option<(usize, usize, usize, usize)> = None;
    for i in 0..WIDTH as usize * HEIGHT as usize {
        if a[i * 4..i * 4 + 4] != b[i * 4..i * 4 + 4] {
            changed += 1;
            let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
            bbox = Some(match bbox {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        }
    }
    (changed, bbox)
}

/// Floor, the character at the origin and a one-metre cube "prop" one metre
/// in front of the character (towards the camera it is nearer), optionally
/// drawn with the imported triangle mesh.
fn scene(with_asset: Option<AssetBinding>) -> Scene3D {
    scene_with_character_mesh(with_asset, None)
}

fn scene_with_character_mesh(
    prop_asset: Option<AssetBinding>,
    character_asset: Option<AssetBinding>,
) -> Scene3D {
    Scene3D {
        bodies: vec![
            Body3DDocument {
                id: CHARACTER,
                name: "Player".into(),
                half_extents: [0.5, 1.0, 0.5],
                center: [0.0, 1.0, 0.0],
                dynamic: true,
                asset: character_asset,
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
                id: FLOOR,
                name: "Floor".into(),
                half_extents: [50.0, 0.5, 50.0],
                center: [0.0, -0.5, 0.0],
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
            Body3DDocument {
                id: PROP,
                name: "Prop".into(),
                half_extents: [0.5, 0.5, 0.5],
                center: [0.0, 1.0, 1.6],
                dynamic: false,
                asset: prop_asset,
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
        character: CHARACTER,
        speed: 0.0 + 3.0,
        gravity: 9.81,
        camera: Some(Camera3DDocument {
            fov_y: 60.0,
            near: 0.1,
            far: 100.0,
            eye: [0.0, 1.0, 6.0],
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

fn box_quads(world: &World3D, aspect: f32, skip: &[Uuid]) -> Vec<SpriteQuad> {
    let view = world.camera_view().expect("authored camera");
    let view_projection = view.view_projection(aspect).expect("valid camera pose");
    let project =
        |point: [f32; 3]| project_clip(view_projection, Vec3::new(point[0], point[1], point[2]));
    let eye = [view.pose.eye.x, view.pose.eye.y, view.pose.eye.z];
    let boxes: Vec<Box3> = world
        .bodies()
        .filter(|(id, _)| !skip.contains(id))
        .map(|(id, body)| Box3 {
            min: body.aabb.min,
            max: body.aabb.max,
            tint: if world.character_id() == Some(id) {
                character_tint()
            } else {
                [0.55, 0.6, 0.7, 1.0]
            },
        })
        .collect();
    scene3d_quads_clipped(&boxes, aspect, project, Backfaces::Cull { eye })
}

#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn bound_mesh_reaches_a_playable_frame_and_shares_depth_with_boxes_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("mesh playable GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;

        // The shipped glTF sample through the real project loader, then the
        // binding validated the way a document from disk would be.
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let asset_id = project.models[0].id;
        let binding = AssetBinding { asset_id, node: 0 };
        let manifest =
            ProjectManifest::parse(&std::fs::read(root.join("luxury.project.json")).unwrap())
                .unwrap();
        let document = Scene {
            schema_version: SCENE_SCHEMA_VERSION,
            id: Uuid::from_u128(7),
            name: "MeshPlay".into(),
            entities: Vec::new(),
            gameplay: None,
            scene3d: Some(scene(Some(binding))),
        };
        document
            .validate(&manifest)
            .expect("binding is a declared glTF");
        // Same scene without the binding: the prop is a plain box.
        let plain_manifest = manifest.clone();
        let mut plain = document.clone();
        plain.scene3d = Some(scene(None));
        plain.validate(&plain_manifest).unwrap();

        let mut world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
        assert_eq!(
            world.body(PROP).unwrap().asset,
            Some(binding),
            "binding reaches the runtime"
        );
        let plain_world = World3D::from_scene(plain.scene3d.as_ref().unwrap()).unwrap();
        let view: CameraView3D = world.camera_view().expect("authored camera");
        // No authored light: the headlight (camera forward, −Z) lights the
        // sample's +Z-facing triangle fully, exactly as before.
        assert_eq!(
            scene3d_meshes::effective_light(&world, &view),
            Vec3::new(0.0, 0.0, -1.0)
        );

        let render = |world: &World3D, meshes: &[luxury_render::MeshFrame], skip: &[Uuid]| {
            let quads = box_quads(world, aspect, skip);
            let scene = SpriteScene {
                textures: vec![SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                }],
                quads,
            };
            luxury_render::render_to_buffer(
                &device,
                &queue,
                FrameRequest::new(&scene, NDC_CAMERA, size)
                    .with_depth(Depth::Test)
                    .with_mesh_lighting(
                        scene3d_meshes::mesh_lighting(world, &view, aspect).unwrap(),
                    )
                    .with_meshes(meshes),
            )
            .unwrap()
        };

        // 1. The binding resolves to a mesh frame, and the prop's box is
        //    not drawn under it (the mesh is the prop's visual).
        let meshes = scene3d_meshes::mesh_frames(&world, &project.models, &view, aspect)
            .expect("binding resolves");
        assert_eq!(meshes.len(), 1, "one primitive in the sample");
        assert_eq!(meshes[0].mesh.indices.len(), 3);
        let mesh_frame = render(&world, &meshes, &[PROP]);
        let plain_frame = render(&plain_world, &[], &[]);
        // The character's exact on-screen colour: in the plain frame (the
        // prop is a grey box there) the only reddish colour is the
        // character's tint, (1, 0.25, 0.1) linear.
        let character_rgb = {
            let mut samples: std::collections::BTreeMap<[u8; 3], usize> =
                std::collections::BTreeMap::new();
            for i in 0..WIDTH as usize * HEIGHT as usize {
                let p = pixel(&plain_frame, i % WIDTH as usize, i / WIDTH as usize);
                if p[0] > 120 && p[0] > p[1] + 40 {
                    *samples.entry([p[0], p[1], p[2]]).or_default() += 1;
                }
            }
            eprintln!("plain reddish samples={samples:?}");
            assert_eq!(samples.len(), 1, "one reddish colour: the character");
            *samples.keys().next().unwrap()
        };
        // (1, 0.25, 0.1) linear is (196, 104, 66) after sRGB encoding.
        assert!(
            character_rgb[0] > 180 && character_rgb[2] < 120,
            "the character's tint: {character_rgb:?}"
        );
        let (changed, bbox) = diff_bbox(&plain_frame, &mesh_frame);
        eprintln!("box prop vs mesh prop: changed={changed} bbox={bbox:?}");
        assert!(changed > 50, "the prop's visual differs from its box");
        // The mesh frame still shows the character (behind the prop) around
        // the prop, and the floor.
        assert!(count(&mesh_frame, character_rgb) > 50, "character visible");

        // 2. Depth is shared. The mesh is a triangle inside the prop's
        //    one-metre square, so it hides *different* pixels of the
        //    character than the grey box did — counts against the plain
        //    frame prove nothing. The exact test: render the same frame
        //    without the character; every pixel where the mesh alone shows
        //    must still show the mesh with the character present, because
        //    the character (z -0.5..0.5) is behind the prop (z 1.1..2.1).
        let occluder = render(&world, &meshes, &[PROP, CHARACTER]);
        // Same frame without the mesh: the pixels that differ are exactly
        // the ones the mesh paints.
        let no_mesh = render(&world, &[], &[PROP, CHARACTER]);
        let mut mesh_only = 0usize;
        let mut leaked = 0usize;
        for i in 0..WIDTH as usize * HEIGHT as usize {
            let p = pixel(&occluder, i % WIDTH as usize, i / WIDTH as usize);
            let background = pixel(&no_mesh, i % WIDTH as usize, i / WIDTH as usize);
            if p != background {
                mesh_only += 1;
                let q = pixel(&mesh_frame, i % WIDTH as usize, i / WIDTH as usize);
                if q != p {
                    leaked += 1;
                }
            }
        }
        eprintln!("mesh-only pixels={mesh_only} leaked={leaked}");
        assert!(mesh_only > 300, "the mesh covers a solid area");
        assert_eq!(leaked, 0, "the character never shows through the mesh");
        // And the character is still drawn where the mesh does not cover
        // it: more of it is visible than if the prop were an opaque box.
        let red_plain = count(&plain_frame, character_rgb);
        let red_mesh = count(&mesh_frame, character_rgb);
        eprintln!("character: behind box={red_plain} behind mesh={red_mesh}");
        // The triangle is half the prop's square: the box hid 630 character
        // pixels (1078 − 448), the triangle hides exactly the other half
        // and leaves the half it does not cover visible again. Measured:
        // 1078 − 448 == 630 == mesh-only pixels.
        assert!(red_mesh > red_plain, "the triangle hides less than the box");
        assert!(
            red_mesh - red_plain <= mesh_only,
            "it cannot reveal more of the character than the mesh covers"
        );

        // 3. A jump raises the character above the prop (apex ~1.27 m with
        //    jump speed 5 m/s); the hidden part reappears, then lands back.
        world.step(STEP, Move3D::default()).unwrap();
        world
            .step(
                STEP,
                Move3D {
                    jump: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        let mut apex_red = 0usize;
        for _ in 0..60 {
            world.step(STEP, Move3D::default()).unwrap();
            let frame = render(
                &world,
                &scene3d_meshes::mesh_frames(&world, &project.models, &view, aspect).unwrap(),
                &[PROP],
            );
            let red = count(&frame, character_rgb);
            if red > apex_red {
                apex_red = red;
            }
        }
        eprintln!("apex red={apex_red}");
        assert!(
            apex_red > red_mesh + 20,
            "above the prop the character's hidden part reappears"
        );
        // And it came back down: keep stepping until the character rests on
        // the floor again (a 5 m/s jump is airborne for ~1.02 s), then the
        // frame is pixel-identical to the start.
        assert_eq!(world.game_status(), GameStatus::Playing);
        for _ in 0..200 {
            if world.is_grounded() {
                break;
            }
            world.step(STEP, Move3D::default()).unwrap();
        }
        assert!(world.is_grounded(), "landed within 2 s");
        let landed = render(
            &world,
            &scene3d_meshes::mesh_frames(&world, &project.models, &view, aspect).unwrap(),
            &[PROP],
        );
        assert_eq!(
            count(&landed, character_rgb),
            red_mesh,
            "landed where it started"
        );
    });
}

/// The *dynamic* body carries its mesh: the character's box is replaced by
/// the bound node, and the node moves with the character — up on a jump by
/// the physics apex, back down on landing — without changing size.
#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn dynamic_body_carries_its_mesh_through_a_jump_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("character mesh GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;

        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let asset_id = project.models[0].id;
        let binding = AssetBinding { asset_id, node: 0 };
        let manifest =
            ProjectManifest::parse(&std::fs::read(root.join("luxury.project.json")).unwrap())
                .unwrap();
        let document = Scene {
            schema_version: SCENE_SCHEMA_VERSION,
            id: Uuid::from_u128(8),
            name: "CharacterMesh".into(),
            entities: Vec::new(),
            gameplay: None,
            scene3d: Some(scene_with_character_mesh(None, Some(binding))),
        };
        document
            .validate(&manifest)
            .expect("the character's binding is a declared glTF");
        let mut world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
        assert_eq!(world.body(CHARACTER).unwrap().asset, Some(binding));
        let view: CameraView3D = world.camera_view().expect("authored camera");

        let render = |world: &World3D, meshes: &[luxury_render::MeshFrame]| {
            // The character's box gives way to its mesh; the prop (kept in
            // the scene as the second body) is not drawn so nothing occludes
            // the character.
            let quads = box_quads(world, aspect, &[CHARACTER, PROP]);
            let scene = SpriteScene {
                textures: vec![SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                }],
                quads,
            };
            luxury_render::render_to_buffer(
                &device,
                &queue,
                FrameRequest::new(&scene, NDC_CAMERA, size)
                    .with_depth(Depth::Test)
                    .with_mesh_lighting(
                        scene3d_meshes::mesh_lighting(world, &view, aspect).unwrap(),
                    )
                    .with_meshes(meshes),
            )
            .unwrap()
        };
        let meshes = scene3d_meshes::mesh_frames(&world, &project.models, &view, aspect).unwrap();
        assert_eq!(meshes.len(), 1, "one frame: the character's node");

        // The character's pixels are exactly those the mesh paints.
        let rest = render(&world, &meshes);
        let no_mesh = render(&world, &[]);
        let (rest_count, rest_bbox) = diff_bbox(&no_mesh, &rest);
        eprintln!("character mesh at rest: {rest_count} px bbox={rest_bbox:?}");
        let rest_bbox = rest_bbox.expect("the character mesh is on screen");
        assert!(rest_count > 300, "a solid area");

        // Jump: 5 m/s, apex 5²/(2·9.81) ≈ 1.27 m after ~51 ticks of 10 ms.
        // The first tick settles the character on the floor; until then it
        // is not grounded and a jump is ignored (as in the first test).
        world.step(STEP, Move3D::default()).unwrap();
        assert!(world.is_grounded());
        world
            .step(
                STEP,
                Move3D {
                    jump: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        let mut apex_bbox = rest_bbox;
        let mut apex_count = 0usize;
        let mut apex_y = f32::NEG_INFINITY;
        for _ in 0..80 {
            world.step(STEP, Move3D::default()).unwrap();
            let centre = world.body(CHARACTER).unwrap().aabb.center()[1];
            if centre > apex_y {
                apex_y = centre;
                let frame = render(
                    &world,
                    &scene3d_meshes::mesh_frames(&world, &project.models, &view, aspect).unwrap(),
                );
                let (count, bbox) = diff_bbox(&no_mesh, &frame);
                apex_count = count;
                apex_bbox = bbox.expect("still on screen at the apex");
            }
        }
        let rest_top = rest_bbox.1 as f32;
        let apex_top = apex_bbox.1 as f32;
        // Perspective: a rise of `rise` metres at `distance` from the eye
        // is rise / distance · (H/2) / tan(fov/2) pixels on screen.
        let rise = apex_y - 1.0;
        let expected_px = rise / 6.0 * (HEIGHT as f32 / 2.0) / (60.0_f32.to_radians() / 2.0).tan();
        eprintln!(
            "apex: centre_y={apex_y:.3} rise={rise:.3} m expected={expected_px:.1} px {apex_count} px bbox={apex_bbox:?} rose={}",
            rest_top - apex_top
        );
        let rose = rest_top - apex_top;
        assert!(
            (rose - expected_px).abs() <= 3.0,
            "the mesh rose with the body: {rose} px, expected {expected_px:.1}"
        );
        // Same node, same fit: the silhouette keeps its size. The triangle is
        // not in a plane parallel to the image (its node is turned 90° about
        // Y, so its vertices span z −0.5..0.5), so perspective changes the
        // outline by about a pixel per metre of rise; a fit change would
        // move it by tens.
        let (rw, rh) = (rest_bbox.2 - rest_bbox.0 + 1, rest_bbox.3 - rest_bbox.1 + 1);
        let (aw, ah) = (apex_bbox.2 - apex_bbox.0 + 1, apex_bbox.3 - apex_bbox.1 + 1);
        let (rest_size, apex_size) = ((rw, rh), (aw, ah));
        assert!(
            (rw as i64 - aw as i64).abs() <= 2 && (rh as i64 - ah as i64).abs() <= 2,
            "the fit does not change in flight: {rest_size:?} → {apex_size:?}"
        );
        // Area within the same perspective tolerance (26² / 25² ≈ 8%).
        let area_change = (apex_count as f32 / rest_count as f32 - 1.0).abs();
        assert!(
            area_change < 0.15,
            "the silhouette keeps its area: {rest_count} → {apex_count} px"
        );

        // And it lands where it started: pixel-identical frame.
        for _ in 0..200 {
            if world.is_grounded() {
                break;
            }
            world.step(STEP, Move3D::default()).unwrap();
        }
        assert!(world.is_grounded());
        let landed = render(
            &world,
            &scene3d_meshes::mesh_frames(&world, &project.models, &view, aspect).unwrap(),
        );
        assert_eq!(landed, rest, "landed where it started");
    });
}

/// The follow camera carries the character's mesh through a jump: with
/// `reduced_motion` the camera snaps, so the mesh keeps its exact screen
/// place while the floor slides down by the perspective shift — the frame
/// is not frozen, the camera really moved.
#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn follow_camera_keeps_the_character_mesh_in_place_through_a_jump_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("follow mesh GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;

        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let binding = AssetBinding {
            asset_id: project.models[0].id,
            node: 0,
        };
        let manifest =
            ProjectManifest::parse(&std::fs::read(root.join("luxury.project.json")).unwrap())
                .unwrap();
        let document = Scene {
            schema_version: SCENE_SCHEMA_VERSION,
            id: Uuid::from_u128(9),
            name: "FollowMesh".into(),
            entities: Vec::new(),
            gameplay: None,
            scene3d: Some(scene_with_character_mesh(None, Some(binding))),
        };
        document
            .validate(&manifest)
            .expect("the character's binding is a declared glTF");
        let mut world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
        let authored: CameraView3D = world.camera_view().expect("authored camera");
        fn target(world: &World3D) -> Vec3 {
            Vec3::from(world.body(CHARACTER).unwrap().aabb.center())
        }
        let mut follow = FollowCamera3D::new(&authored, target(&world), true);

        // World quads and meshes share one camera: the follow camera's.
        let render = |world: &World3D, view: &CameraView3D, with_meshes: bool| {
            let view_projection = view.view_projection(aspect).expect("valid camera pose");
            let project_point = |point: [f32; 3]| {
                project_clip(view_projection, Vec3::new(point[0], point[1], point[2]))
            };
            let eye = [view.pose.eye.x, view.pose.eye.y, view.pose.eye.z];
            // The character's box gives way to its mesh; the prop is not drawn.
            let boxes: Vec<luxury_render::Box3> = world
                .bodies()
                .filter(|(id, _)| *id != CHARACTER && *id != PROP)
                .map(|(_, body)| luxury_render::Box3 {
                    min: body.aabb.min,
                    max: body.aabb.max,
                    tint: [0.55, 0.6, 0.7, 1.0],
                })
                .collect();
            let scene = SpriteScene {
                textures: vec![SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                }],
                quads: scene3d_quads_clipped(
                    &boxes,
                    aspect,
                    project_point,
                    Backfaces::Cull { eye },
                ),
            };
            let request = FrameRequest::new(&scene, NDC_CAMERA, size).with_depth(Depth::Test);
            if with_meshes {
                let meshes =
                    scene3d_meshes::mesh_frames(world, &project.models, view, aspect).unwrap();
                luxury_render::render_to_buffer(
                    &device,
                    &queue,
                    request
                        .with_mesh_lighting(
                            scene3d_meshes::mesh_lighting(world, view, aspect).unwrap(),
                        )
                        .with_meshes(&meshes),
                )
                .unwrap()
            } else {
                luxury_render::render_to_buffer(&device, &queue, request).unwrap()
            }
        };
        // The character's pixels: with the mesh minus without it.
        let mask = |world: &World3D, view: &CameraView3D| {
            let with = render(world, view, true);
            let without = render(world, view, false);
            diff_bbox(&without, &with)
        };

        // Settle, then the rest frame from the authored camera (the follow
        // camera starts exactly there).
        world.step(STEP, Move3D::default()).unwrap();
        follow.update(target(&world), STEP);
        let rest = render(&world, &follow.view(), true);
        let (rest_count, rest_bbox) = mask(&world, &follow.view());
        let rest_bbox = rest_bbox.expect("the mesh is on screen");
        eprintln!("rest: {rest_count} px bbox={rest_bbox:?}");
        assert!(rest_count > 300);

        // Jump to the apex; the camera follows every tick.
        world
            .step(
                STEP,
                Move3D {
                    jump: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        let mut apex_y = f32::NEG_INFINITY;
        for _ in 0..43 {
            world.step(STEP, Move3D::default()).unwrap();
            follow.update(target(&world), STEP);
            let centre = world.body(CHARACTER).unwrap().aabb.center()[1];
            if centre > apex_y {
                apex_y = centre;
            }
        }
        // Step once more at the apex height is not possible; re-run to it
        // instead: we track the last frame where the centre was highest.
        // (Simpler: the loop above kept the camera in step, so render now
        // — on the way down the mesh is slightly below the apex but the
        // snap still holds the *current* target exactly.)
        let apex = render(&world, &follow.view(), true);
        let (apex_count, apex_bbox) = mask(&world, &follow.view());
        let apex_bbox = apex_bbox.expect("still on screen");
        eprintln!(
            "airborne: {apex_count} px bbox={apex_bbox:?} centre_y={:.3}",
            world.body(CHARACTER).unwrap().aabb.center()[1]
        );
        // Snap: the mesh keeps its screen place, pixel for pixel in bbox.
        assert_eq!(
            (apex_bbox.0, apex_bbox.1, apex_bbox.2, apex_bbox.3),
            (rest_bbox.0, rest_bbox.1, rest_bbox.2, rest_bbox.3),
            "the follow camera keeps the mesh where it was on screen"
        );
        // The frame is not frozen: the floor's far edge (z = −50, 56 m from
        // the eye at z = 6) does not move in the world, so on screen it slides
        // down by f·rise/56 with the camera's rise — a thin band, the floor
        // being one flat colour. The rest horizon sits at H/2 + f·1/56.
        let (changed, band) = diff_bbox(&rest, &apex);
        eprintln!("frame diff vs rest: {changed} px bbox={band:?}");
        assert!(changed > 500, "the floor moved on screen: {changed}");
        let (_, _, _, y1) = band.expect("a diff band");
        let f = (HEIGHT as f32 / 2.0) / (60.0_f32.to_radians() / 2.0).tan();
        let rise = world.body(CHARACTER).unwrap().aabb.center()[1] - 1.0;
        let far_edge = 56.0;
        let rest_horizon = HEIGHT as f32 / 2.0 + f / far_edge;
        let expected = rest_horizon + f * rise / far_edge;
        // Two rasterised edges, each rounded to a pixel.
        assert!(
            (y1 as f32 - expected).abs() <= 1.5,
            "the far edge slid by the perspective shift: y1={y1}, expected {expected:.1}"
        );
    });
}

/// Walking turns the character's mesh: the sample node faces +Z (towards
/// the camera, a full triangle 25 px wide); walking right makes the runtime
/// report facing +X, the mesh yaws 90° about the body's centre and shows
/// the camera its edge — a sliver. The follow camera keeps it on screen.
#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn walking_turns_the_character_mesh_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("walking mesh GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;

        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let binding = AssetBinding {
            asset_id: project.models[0].id,
            node: 0,
        };
        let manifest =
            ProjectManifest::parse(&std::fs::read(root.join("luxury.project.json")).unwrap())
                .unwrap();
        let document = Scene {
            schema_version: SCENE_SCHEMA_VERSION,
            id: Uuid::from_u128(10),
            name: "WalkingMesh".into(),
            entities: Vec::new(),
            gameplay: None,
            scene3d: Some(scene_with_character_mesh(None, Some(binding))),
        };
        document
            .validate(&manifest)
            .expect("the character's binding is a declared glTF");
        let mut world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
        let authored: CameraView3D = world.camera_view().expect("authored camera");
        fn target(world: &World3D) -> Vec3 {
            Vec3::from(world.body(CHARACTER).unwrap().aabb.center())
        }
        let mut follow = FollowCamera3D::new(&authored, target(&world), true);

        // Only the mesh matters here: no boxes at all, so the character's
        // pixels are every non-black pixel of the frame.
        let render = |world: &World3D, view: &CameraView3D| {
            let scene = SpriteScene {
                textures: vec![SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                }],
                quads: Vec::new(),
            };
            let meshes = scene3d_meshes::mesh_frames(world, &project.models, view, aspect).unwrap();
            luxury_render::render_to_buffer(
                &device,
                &queue,
                FrameRequest::new(&scene, NDC_CAMERA, size)
                    .with_depth(Depth::Test)
                    .with_mesh_lighting(scene3d_meshes::mesh_lighting(world, view, aspect).unwrap())
                    .with_meshes(&meshes),
            )
            .unwrap()
        };
        let silhouette = |frame: &[u8]| {
            let mut bbox: Option<(usize, usize, usize, usize)> = None;
            let mut count = 0usize;
            for i in 0..WIDTH as usize * HEIGHT as usize {
                let p = pixel(frame, i % WIDTH as usize, i / WIDTH as usize);
                if p[3] == 255 && (p[0], p[1], p[2]) != (0, 0, 0) {
                    count += 1;
                    let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
                    bbox = Some(match bbox {
                        None => (x, y, x, y),
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    });
                }
            }
            (count, bbox)
        };

        // Facing forward (+Z): the full triangle, seen face on.
        world.step(STEP, Move3D::default()).unwrap();
        follow.update(target(&world), STEP);
        let rest = render(&world, &follow.view());
        let (rest_count, rest_bbox) = silhouette(&rest);
        let rest_bbox = rest_bbox.expect("the mesh is on screen");
        let rest_width = rest_bbox.2 - rest_bbox.0 + 1;
        eprintln!("facing +Z: {rest_count} px bbox={rest_bbox:?} width={rest_width}");
        assert_eq!(world.character_facing(), Vec3::new(0.0, 0.0, 1.0));
        assert!(
            rest_count > 300 && rest_width >= 20,
            "face on: {rest_bbox:?}"
        );

        // Walk right for 20 ticks: the runtime reports +X, the mesh turns.
        for _ in 0..20 {
            world
                .step(
                    STEP,
                    Move3D {
                        right: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
            follow.update(target(&world), STEP);
        }
        assert_eq!(world.character_facing(), Vec3::new(1.0, 0.0, 0.0));
        let turned = render(&world, &follow.view());
        let (turned_count, turned_bbox) = silhouette(&turned);
        eprintln!("facing +X: {turned_count} px bbox={turned_bbox:?}");
        // The triangle's plane is exactly along the view ray: the camera
        // sees its edge, so the silhouette collapses to nothing or a
        // rasterised sliver — never a face.
        let turned_width = turned_bbox.map_or(0, |b| b.2 - b.0 + 1);
        assert!(
            turned_width <= 2,
            "the camera sees the triangle's edge: {turned_width} px vs {rest_width}"
        );
        assert!(
            turned_count < rest_count / 8,
            "area collapses too: {turned_count} vs {rest_count}"
        );
        // Turning back: walking forward returns the face — and the runtime
        // keeps reporting the last direction when the input stops.
        world
            .step(
                STEP,
                Move3D {
                    forward: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        follow.update(target(&world), STEP);
        assert_eq!(world.character_facing(), Vec3::new(0.0, 0.0, 1.0));
        let back = render(&world, &follow.view());
        let (back_count, back_bbox) = silhouette(&back);
        let back_bbox = back_bbox.expect("on screen");
        let back_width = back_bbox.2 - back_bbox.0 + 1;
        assert!(
            (back_width as i64 - rest_width as i64).abs() <= 2,
            "{back_width} vs {rest_width}"
        );
        assert!(
            (back_count as i64 - rest_count as i64).abs() <= rest_count as i64 / 10,
            "{back_count} vs {rest_count}"
        );
    });
}

/// A binding to a container node shows its whole subtree on the GPU: the
/// sample's `twin.gltf` is a mesh-less node with two triangle children
/// 1.5 m apart; a body bound to the container draws **two** silhouettes
/// with the floor visible in the gap between them.
#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn a_container_node_draws_every_child_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("container mesh GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;

        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let twin = project
            .models
            .iter()
            .find(|asset| asset.path.ends_with("twin.gltf"))
            .expect("the twin asset is declared");
        assert_eq!(twin.model.nodes[0].mesh, None, "a container node");
        assert_eq!(twin.model.nodes[0].children, vec![1, 2]);
        let binding = AssetBinding {
            asset_id: twin.id,
            node: 0,
        };
        let manifest =
            ProjectManifest::parse(&std::fs::read(root.join("luxury.project.json")).unwrap())
                .unwrap();
        let document = Scene {
            schema_version: SCENE_SCHEMA_VERSION,
            id: Uuid::from_u128(11),
            name: "Twin".into(),
            entities: Vec::new(),
            gameplay: None,
            scene3d: Some(scene_with_character_mesh(None, Some(binding))),
        };
        document
            .validate(&manifest)
            .expect("the container's binding is a declared glTF");

        // Not moved, so the character's facing stays +Z and its turn is the
        // identity: the authored camera, no follow.
        let world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
        let view: CameraView3D = world.camera_view().expect("authored camera");
        let frames = scene3d_meshes::mesh_frames(&world, &project.models, &view, aspect).unwrap();
        assert_eq!(frames.len(), 2, "one batch per child");

        let render = |with_meshes: bool| {
            let scene = SpriteScene {
                textures: vec![SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                }],
                quads: Vec::new(),
            };
            let request = FrameRequest::new(&scene, NDC_CAMERA, size).with_depth(Depth::Test);
            if with_meshes {
                luxury_render::render_to_buffer(
                    &device,
                    &queue,
                    request
                        .with_mesh_lighting(
                            scene3d_meshes::mesh_lighting(&world, &view, aspect).unwrap(),
                        )
                        .with_meshes(&frames),
                )
                .unwrap()
            } else {
                luxury_render::render_to_buffer(&device, &queue, request).unwrap()
            }
        };
        let without = render(false);
        let with = render(true);
        let (count, bbox) = diff_bbox(&without, &with);
        let bbox = bbox.expect("the children are on screen");
        eprintln!("container: {count} px bbox={bbox:?}");
        // Column histogram of the mesh's pixels: two runs separated by a
        // gap where the floor shows through.
        let mut columns = [0usize; WIDTH as usize];
        for y in bbox.1..=bbox.3 {
            for (x, column) in columns.iter_mut().enumerate() {
                if pixel(&with, x, y) != pixel(&without, x, y) {
                    *column += 1;
                }
            }
        }
        let runs: Vec<(usize, usize)> = {
            let mut runs = Vec::new();
            let mut start: Option<usize> = None;
            for (x, &n) in columns.iter().enumerate() {
                if n > 0 && start.is_none() {
                    start = Some(x);
                }
                if n == 0
                    && let Some(s) = start.take()
                {
                    runs.push((s, x - 1));
                }
            }
            if let Some(s) = start {
                runs.push((s, columns.len() - 1));
            }
            runs
        };
        eprintln!("column runs: {runs:?}");
        assert_eq!(runs.len(), 2, "two separate silhouettes");
        let gap = runs[1].0 - runs[0].1 - 1;
        let width = runs[0].1 - runs[0].0 + 1;
        // Each child is the unit triangle fitted with the whole subtree: the
        // children span 1.75 m, the box is 1 m, so the scale is 1/1.75 and a
        // triangle is 0.57 m tall — 15 px at 6 m (f = 155.9), half filled:
        // ≈ 50 px each. The gap between them: 0.86 m of air minus the
        // triangles' own width (0.57 m) ≈ 7 px.
        assert!((8..=20).contains(&width), "child width {width}");
        assert!(gap >= 4, "the floor shows between the children: gap {gap}");
        assert!(count > 60, "both children drawn: {count}");
    });
}

/// The presented yaw reaches the GPU: the runtime's facing snaps to +X on
/// the first tick of a walk, but a mesh drawn through `FacingYaw` is
/// half-turned after half the turn time (its silhouette is foreshortened
/// by cos 45° ≈ 1/√2 of the face-on width, with area between the two) and
/// edge-on only once the turn completes — never a 180° jump on one frame.
#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn a_presented_yaw_draws_a_half_turned_mesh_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("presented yaw GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;

        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let binding = AssetBinding {
            asset_id: project.models[0].id,
            node: 0,
        };
        let manifest =
            ProjectManifest::parse(&std::fs::read(root.join("luxury.project.json")).unwrap())
                .unwrap();
        let document = Scene {
            schema_version: SCENE_SCHEMA_VERSION,
            id: Uuid::from_u128(12),
            name: "TurnedMesh".into(),
            entities: Vec::new(),
            gameplay: None,
            scene3d: Some(scene_with_character_mesh(None, Some(binding))),
        };
        document
            .validate(&manifest)
            .expect("the character's binding is a declared glTF");
        let mut world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
        let authored: CameraView3D = world.camera_view().expect("authored camera");
        fn target(world: &World3D) -> Vec3 {
            Vec3::from(world.body(CHARACTER).unwrap().aabb.center())
        }
        let mut follow = FollowCamera3D::new(&authored, target(&world), true);
        const RATE: f32 = std::f32::consts::FRAC_PI_2;

        let render = |world: &World3D, view: &CameraView3D, yaw: Option<f32>| {
            let scene = SpriteScene {
                textures: vec![SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                }],
                quads: Vec::new(),
            };
            let meshes =
                scene3d_meshes::mesh_frames_turned(world, &project.models, view, aspect, yaw)
                    .unwrap();
            luxury_render::render_to_buffer(
                &device,
                &queue,
                FrameRequest::new(&scene, NDC_CAMERA, size)
                    .with_depth(Depth::Test)
                    .with_mesh_lighting(scene3d_meshes::mesh_lighting(world, view, aspect).unwrap())
                    .with_meshes(&meshes),
            )
            .unwrap()
        };
        let silhouette = |frame: &[u8]| {
            let mut bbox: Option<(usize, usize, usize, usize)> = None;
            let mut count = 0usize;
            for i in 0..WIDTH as usize * HEIGHT as usize {
                let p = pixel(frame, i % WIDTH as usize, i / WIDTH as usize);
                if p[3] == 255 && (p[0], p[1], p[2]) != (0, 0, 0) {
                    count += 1;
                    let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
                    bbox = Some(match bbox {
                        None => (x, y, x, y),
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    });
                }
            }
            (count, bbox)
        };

        // Face on: the full triangle.
        world.step(STEP, Move3D::default()).unwrap();
        follow.update(target(&world), STEP);
        let rest = render(&world, &follow.view(), None);
        let (rest_count, rest_bbox) = silhouette(&rest);
        let rest_bbox = rest_bbox.expect("the mesh is on screen");
        let rest_width = rest_bbox.2 - rest_bbox.0 + 1;
        eprintln!("face on: {rest_count} px width={rest_width}");
        assert!(rest_count > 300 && rest_width >= 20, "{rest_bbox:?}");

        // Walk right for one tick: the runtime's facing is already +X (the
        // snap the presentation is smoothing), the presented yaw is not.
        world
            .step(
                STEP,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        follow.update(target(&world), STEP);
        assert_eq!(world.character_facing(), Vec3::new(1.0, 0.0, 0.0));
        let mut yaw = scene3d_meshes::FacingYaw::facing(Vec3::new(0.0, 0.0, 1.0));
        // Half a quarter turn (50 ticks of 100 at π/2 rad/s): 45°, the
        // silhouette is foreshortened to 1/√2 of the face-on width, and
        // the follow camera keeps it centred where the rest frame was.
        for _ in 0..50 {
            yaw.advance(world.character_facing(), STEP.as_secs_f32(), RATE);
        }
        let half_yaw = yaw.get();
        assert!(
            (half_yaw - std::f32::consts::FRAC_PI_4).abs() < 1e-3,
            "{half_yaw}"
        );
        let half = render(&world, &follow.view(), Some(half_yaw));
        let (half_count, half_bbox) = silhouette(&half);
        let half_bbox = half_bbox.expect("half-turned and on screen");
        let half_width = half_bbox.2 - half_bbox.0 + 1;
        eprintln!("45°: {half_count} px width={half_width}");
        let expected = rest_width as f32 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (half_width as f32 - expected).abs() <= 2.0,
            "45° foreshortens by 1/√2: {half_width} px vs {expected} (rest {rest_width})"
        );
        assert!(
            // Strictly less area than face on (foreshortened), strictly
            // more than the edge-on sliver: a visible, half-turned face.
            half_count < rest_count && half_count > 100,
            "the half-turned triangle still shows a face: {half_count} vs {rest_count}"
        );
        // The snap would already be edge-on here: the presented yaw is not.
        let snapped = silhouette(&render(&world, &follow.view(), None));
        let snapped_width = snapped.1.map_or(0, |b| b.2 - b.0 + 1);
        assert!(snapped_width <= 2, "the snap is edge-on: {snapped_width}");
        assert!(
            half_width > snapped_width * 5,
            "{half_width} vs {snapped_width}"
        );

        // The other half of the turn: edge-on, within a sliver of the snap.
        for _ in 0..50 {
            yaw.advance(world.character_facing(), STEP.as_secs_f32(), RATE);
        }
        let full_yaw = yaw.get();
        assert!(
            (full_yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
            "{full_yaw}"
        );
        let full = silhouette(&render(&world, &follow.view(), Some(full_yaw)));
        let full_width = full.1.map_or(0, |b| b.2 - b.0 + 1);
        eprintln!("90°: {} px width={full_width}", full.0);
        assert!(full_width <= 2, "edge-on once turned: {full_width}");
        assert!(
            (full.0 as i64 - snapped.0 as i64).abs() <= 4,
            "{full:?} vs {snapped:?}"
        );
    });
}

/// A rotated parent reaches the screen: the turner sample has a plain
/// container (two triangles left and right) and the same container turned
/// 90° about Y (the same two children now behind and in front of each
/// other). Bound to the plain node the body shows two face-on silhouettes
/// side by side; bound to the turned node the triangles are edge-on — a
/// sliver on one column — because the parent's rotation reached the GPU.
#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn a_rotated_parent_subtree_is_edge_on_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("turned container GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-turner-project");
        let project = luxury_scene::load_project(&root).unwrap();
        assert_eq!(project.models.len(), 1);
        let turner = &project.models[0];
        assert_eq!(turner.model.nodes[3].name.as_deref(), Some("Turned"));
        assert_eq!(turner.model.nodes[0].name.as_deref(), Some("Plain"));
        let manifest =
            ProjectManifest::parse(&std::fs::read(root.join("luxury.project.json")).unwrap())
                .unwrap();

        let silhouette = |frame: &[u8], without: &[u8]| {
            let mut bbox: Option<(usize, usize, usize, usize)> = None;
            let mut count = 0usize;
            for i in 0..WIDTH as usize * HEIGHT as usize {
                let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
                if pixel(frame, x, y) != pixel(without, x, y) {
                    count += 1;
                    bbox = Some(match bbox {
                        None => (x, y, x, y),
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    });
                }
            }
            (count, bbox)
        };
        let render_for = |node: usize| {
            let document = Scene {
                schema_version: SCENE_SCHEMA_VERSION,
                id: Uuid::from_u128(13 + node as u128),
                name: "Turner".into(),
                entities: Vec::new(),
                gameplay: None,
                scene3d: Some(scene_with_character_mesh(
                    None,
                    Some(AssetBinding {
                        asset_id: turner.id,
                        node,
                    }),
                )),
            };
            document
                .validate(&manifest)
                .expect("the container's binding is a declared glTF");
            let world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
            let view: CameraView3D = world.camera_view().expect("authored camera");
            let frames =
                scene3d_meshes::mesh_frames(&world, &project.models, &view, aspect).unwrap();
            assert_eq!(frames.len(), 2, "node {node}: one batch per child");
            let scene = SpriteScene {
                textures: vec![SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                }],
                quads: Vec::new(),
            };
            let request = FrameRequest::new(&scene, NDC_CAMERA, size).with_depth(Depth::Test);
            let without =
                luxury_render::render_to_buffer(&device, &queue, request.clone()).unwrap();
            let with = luxury_render::render_to_buffer(
                &device,
                &queue,
                request
                    .with_mesh_lighting(
                        scene3d_meshes::mesh_lighting(&world, &view, aspect).unwrap(),
                    )
                    .with_meshes(&frames),
            )
            .unwrap();
            silhouette(&with, &without)
        };

        // Plain: two face-on triangles side by side, a wide silhouette.
        let (plain_count, plain_bbox) = render_for(0);
        let plain_bbox = plain_bbox.expect("the plain children are on screen");
        let plain_width = plain_bbox.2 - plain_bbox.0 + 1;
        eprintln!("plain: {plain_count} px bbox={plain_bbox:?} width={plain_width}");
        assert!(plain_count > 60 && plain_width > 15, "{plain_bbox:?}");

        // Turned: both children edge-on on one column — the parent's
        // quarter turn swung them from left/right to behind/in front.
        let (turned_count, turned_bbox) = render_for(3);
        let turned_width = turned_bbox.map_or(0, |b| b.2 - b.0 + 1);
        eprintln!("turned: {turned_count} px bbox={turned_bbox:?} width={turned_width}");
        assert!(
            turned_width <= 3,
            "edge-on after the parent's turn: {turned_width} px vs {plain_width}"
        );
        assert!(
            turned_count < plain_count / 4,
            "area collapses too: {turned_count} vs {plain_count}"
        );
    });
}

/// A skinned mesh reaches a real GPU frame in its bind pose (M7-28): the
/// triangle bound through a skinned node is drawn face-on with the plain
/// silhouette, and the skinned node's own TRS — a 100-unit translation and
/// a quarter turn — changes nothing on screen: the two frames are pixel
/// identical. (A rigid node with that turn would be edge-on; the CPU test
/// covers the geometry, this one the pixels.)
#[test]
#[ignore = "needs a real GPU; set LUXURY_TEST_BACKEND=dx12 or vulkan"]
fn a_skinned_mesh_draws_its_bind_pose_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("skinned bind pose GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;
        let quarter = std::f32::consts::FRAC_1_SQRT_2;

        // The skinned document of the CPU test: a rig with a body (mesh +
        // skin) and one joint, bind pose = identity.
        let skinned_model = |own_turn: bool| {
            let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
            let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
            let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
            let mut bin = Vec::new();
            for v in positions {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            for v in normals {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            for v in uvs {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            bin.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
            bin.extend_from_slice(&[0u8; 12]);
            bin.extend_from_slice(&[0u8; 2]);
            for _ in 0..3 {
                for v in [1.0f32, 0.0, 0.0, 0.0] {
                    bin.extend_from_slice(&v.to_le_bytes());
                }
            }
            let identity: [f32; 16] = [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ];
            for v in identity {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            let document = serde_json::json!({
                "asset": { "version": "2.0" },
                "scene": 0,
                "scenes": [{ "nodes": [0] }],
                "nodes": [
                    { "name": "Rig", "children": [1, 2], "translation": [0.0, 0.5, 0.0] },
                    {
                        "name": "Body", "mesh": 0, "skin": 0,
                        "translation": [100.0, 0.0, 0.0],
                        "rotation": if own_turn { [0.0, quarter, 0.0, quarter] }
                                    else { [0.0, 0.0, 0.0, 1.0] }
                    },
                    { "name": "Hip" }
                ],
                "skins": [{ "name": "Arm", "joints": [2], "inverseBindMatrices": 6 }],
                "meshes": [{ "primitives": [{
                    "mode": 4,
                    "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2,
                                    "JOINTS_0": 4, "WEIGHTS_0": 5 },
                    "indices": 3, "material": 0
                }]}],
                "materials": [
                    { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }
                ],
                "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
                "bufferViews": [
                    { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
                    { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
                    { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
                    { "buffer": 0, "byteOffset": 96, "byteLength": 6 },
                    { "buffer": 0, "byteOffset": 102, "byteLength": 12 },
                    { "buffer": 0, "byteOffset": 116, "byteLength": 48 },
                    { "buffer": 0, "byteOffset": 164, "byteLength": 64 }
                ],
                "accessors": [
                    { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                    { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
                    { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
                    { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" },
                    { "bufferView": 4, "componentType": 5121, "count": 3, "type": "VEC4" },
                    { "bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4" },
                    { "bufferView": 6, "componentType": 5126, "count": 1, "type": "MAT4" }
                ]
            });
            luxury_scene::load_gltf_with(&serde_json::to_vec(&document).unwrap(), |uri| {
                assert_eq!(uri, "tri.bin");
                Ok::<Vec<u8>, luxury_scene::GltfError>(bin.clone())
            })
            .unwrap()
        };
        let render_for = |own_turn: bool| {
            let model = skinned_model(own_turn);
            assert_eq!(model.node_skins, vec![None, Some(0), None]);
            let models = vec![luxury_scene::ModelAsset {
                id: Uuid::from_u128(77),
                path: "assets/skinned.gltf".into(),
                model,
            }];
            let document = Scene {
                schema_version: SCENE_SCHEMA_VERSION,
                id: Uuid::from_u128(77),
                name: "Skinned".into(),
                entities: Vec::new(),
                gameplay: None,
                scene3d: Some(scene_with_character_mesh(
                    None,
                    Some(AssetBinding {
                        asset_id: Uuid::from_u128(77),
                        node: 1,
                    }),
                )),
            };
            let world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
            let view: CameraView3D = world.camera_view().expect("authored camera");
            let frames = scene3d_meshes::mesh_frames(&world, &models, &view, aspect).unwrap();
            assert_eq!(frames.len(), 1, "one skinned batch");
            let scene = SpriteScene {
                textures: vec![SpriteTexture {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                }],
                quads: Vec::new(),
            };
            let request = FrameRequest::new(&scene, NDC_CAMERA, size).with_depth(Depth::Test);
            let without =
                luxury_render::render_to_buffer(&device, &queue, request.clone()).unwrap();
            let with = luxury_render::render_to_buffer(
                &device,
                &queue,
                request
                    .with_mesh_lighting(
                        scene3d_meshes::mesh_lighting(&world, &view, aspect).unwrap(),
                    )
                    .with_meshes(&frames),
            )
            .unwrap();
            let silhouette = {
                let mut bbox: Option<(usize, usize, usize, usize)> = None;
                let mut count = 0usize;
                for i in 0..WIDTH as usize * HEIGHT as usize {
                    let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
                    if pixel(&with, x, y) != pixel(&without, x, y) {
                        count += 1;
                        bbox = Some(match bbox {
                            None => (x, y, x, y),
                            Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                        });
                    }
                }
                (count, bbox)
            };
            (with, silhouette)
        };

        // Bind pose: face-on, the plain triangle's silhouette.
        let (plain, (plain_count, plain_bbox)) = render_for(false);
        let plain_bbox = plain_bbox.expect("the skinned triangle is on screen");
        let plain_width = plain_bbox.2 - plain_bbox.0 + 1;
        eprintln!("skinned bind pose: {plain_count} px bbox={plain_bbox:?} width={plain_width}");
        assert!(plain_count > 60 && plain_width > 15, "{plain_bbox:?}");

        // The skinned node's own quarter turn is ignored: identical pixels.
        let (turned, (turned_count, _)) = render_for(true);
        assert_eq!(turned_count, plain_count);
        assert!(
            plain == turned,
            "the skinned node's own TRS must not reach the frame"
        );
    });
}

/// A sampled clip reaches real pixels (M7-29): the skinned triangle drawn
/// in the clip's first key is pixel-identical to the unposed bind-pose
/// frame, the last key's joint turn leaves it edge-on, and the half key
/// sits between — the same widths the CPU path predicts.
#[test]
#[ignore = "needs a real GPU; set LUXURY_TEST_BACKEND=dx12 or vulkan"]
fn a_sampled_clip_poses_the_skinned_mesh_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("skinned clip GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;
        let quarter = std::f32::consts::FRAC_1_SQRT_2;

        // The CPU test's skinned document plus a one-channel clip: the Hip
        // joint turns from identity to a quarter turn over one second.
        let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
        let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
        let mut bin = Vec::new();
        for v in positions {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in normals {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in uvs {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        bin.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
        bin.extend_from_slice(&[0u8; 12]);
        bin.extend_from_slice(&[0u8; 2]);
        for _ in 0..3 {
            for v in [1.0f32, 0.0, 0.0, 0.0] {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let identity: [f32; 16] = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        for v in identity {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0.0f32, 1.0] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, quarter, 0.0, quarter] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let document = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [
                { "name": "Rig", "children": [1, 2], "translation": [0.0, 0.5, 0.0] },
                { "name": "Body", "mesh": 0, "skin": 0 },
                { "name": "Hip" }
            ],
            "skins": [{ "name": "Arm", "joints": [2], "inverseBindMatrices": 6 }],
            "animations": [{
                "name": "Swing",
                "samplers": [{ "input": 7, "output": 8, "interpolation": "LINEAR" }],
                "channels": [{ "sampler": 0, "target": { "node": 2, "path": "rotation" } }]
            }],
            "meshes": [{ "primitives": [{
                "mode": 4,
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2,
                                "JOINTS_0": 4, "WEIGHTS_0": 5 },
                "indices": 3, "material": 0
            }]}],
            "materials": [
                { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }
            ],
            "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
                { "buffer": 0, "byteOffset": 96, "byteLength": 6 },
                { "buffer": 0, "byteOffset": 102, "byteLength": 12 },
                { "buffer": 0, "byteOffset": 116, "byteLength": 48 },
                { "buffer": 0, "byteOffset": 164, "byteLength": 64 },
                { "buffer": 0, "byteOffset": 228, "byteLength": 8 },
                { "buffer": 0, "byteOffset": 236, "byteLength": 32 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
                { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" },
                { "bufferView": 4, "componentType": 5121, "count": 3, "type": "VEC4" },
                { "bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4" },
                { "bufferView": 6, "componentType": 5126, "count": 1, "type": "MAT4" },
                { "bufferView": 7, "componentType": 5126, "count": 2, "type": "SCALAR" },
                { "bufferView": 8, "componentType": 5126, "count": 2, "type": "VEC4" }
            ]
        });
        let model = luxury_scene::load_gltf_with(&serde_json::to_vec(&document).unwrap(), |uri| {
            assert_eq!(uri, "tri.bin");
            Ok::<Vec<u8>, luxury_scene::GltfError>(bin.clone())
        })
        .unwrap();
        let models = vec![luxury_scene::ModelAsset {
            id: Uuid::from_u128(78),
            path: "assets/swing.gltf".into(),
            model,
        }];
        let clip = &models[0].model.animations[0];
        assert_eq!(clip.duration(), 1.0);
        let document = Scene {
            schema_version: SCENE_SCHEMA_VERSION,
            id: Uuid::from_u128(78),
            name: "Swing".into(),
            entities: Vec::new(),
            gameplay: None,
            scene3d: Some(scene_with_character_mesh(
                None,
                Some(AssetBinding {
                    asset_id: Uuid::from_u128(78),
                    node: 1,
                }),
            )),
        };
        let world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
        let view: CameraView3D = world.camera_view().expect("authored camera");
        let scene = SpriteScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }],
            quads: Vec::new(),
        };
        let request = FrameRequest::new(&scene, NDC_CAMERA, size).with_depth(Depth::Test);
        let without = luxury_render::render_to_buffer(&device, &queue, request.clone()).unwrap();
        let render = |frames: Vec<luxury_render::MeshFrame>| {
            let with = luxury_render::render_to_buffer(
                &device,
                &queue,
                request
                    .clone()
                    .with_mesh_lighting(
                        scene3d_meshes::mesh_lighting(&world, &view, aspect).unwrap(),
                    )
                    .with_meshes(&frames),
            )
            .unwrap();
            let mut bbox: Option<(usize, usize, usize, usize)> = None;
            let mut count = 0usize;
            for i in 0..WIDTH as usize * HEIGHT as usize {
                let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
                if pixel(&with, x, y) != pixel(&without, x, y) {
                    count += 1;
                    bbox = Some(match bbox {
                        None => (x, y, x, y),
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    });
                }
            }
            (with, count, bbox.map_or(0, |b| b.2 - b.0 + 1))
        };
        let rest = render(scene3d_meshes::mesh_frames(&world, &models, &view, aspect).unwrap());
        let pose_at = |time: f32| scene3d_meshes::MeshPose {
            asset: Uuid::from_u128(78),
            worlds: models[0]
                .model
                .posed_worlds(&clip.sample(time, models[0].model.nodes.len())),
        };
        let first = render(
            scene3d_meshes::mesh_frames_posed(&world, &models, &view, aspect, None, &pose_at(0.0))
                .unwrap(),
        );
        let half = render(
            scene3d_meshes::mesh_frames_posed(&world, &models, &view, aspect, None, &pose_at(0.5))
                .unwrap(),
        );
        let turned = render(
            scene3d_meshes::mesh_frames_posed(&world, &models, &view, aspect, None, &pose_at(1.0))
                .unwrap(),
        );
        eprintln!(
            "clip GPU: rest {} px w={} | t0 {} px w={} | t0.5 {} px w={} | t1 {} px w={}",
            rest.1, rest.2, first.1, first.2, half.1, half.2, turned.1, turned.2
        );
        assert!(
            rest.1 > 60 && rest.2 > 15,
            "bind pose on screen: {} {:?}",
            rest.1,
            rest.2
        );
        assert_eq!(first.1, rest.1, "the first key is the bind pose");
        assert!(first.0 == rest.0, "first key == rest, pixel for pixel");
        assert!(turned.2 <= 3, "edge-on at the last key: {} px", turned.2);
        assert!(
            turned.2 < half.2 && half.2 < rest.2,
            "the half key sits between: {} {} {}",
            turned.2,
            half.2,
            rest.2
        );
    });
}

/// Idle/walk locomotion reaches real pixels (M7-30): the standing pose is
/// the bind-pose frame pixel for pixel, the walking pose is the clip's, and
/// the half weight's silhouette sits between them at cos(half the angle).
#[test]
#[ignore = "needs a real GPU; set LUXURY_TEST_BACKEND=dx12 or vulkan"]
fn locomotion_blends_idle_and_walk_on_gpu() {
    pollster::block_on(async {
        let backend = match std::env::var("LUXURY_TEST_BACKEND").as_deref() {
            Ok("dx12") => Backends::DX12,
            Ok("vulkan") => Backends::VULKAN,
            _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("locomotion GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
        let aspect = WIDTH as f32 / HEIGHT as f32;
        let quarter = std::f32::consts::FRAC_1_SQRT_2;

        // The skinned swing document (Hip: identity → quarter turn in 1 s).
        let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
        let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
        let mut bin = Vec::new();
        for v in positions {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in normals {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in uvs {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        bin.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
        bin.extend_from_slice(&[0u8; 12]);
        bin.extend_from_slice(&[0u8; 2]);
        for _ in 0..3 {
            for v in [1.0f32, 0.0, 0.0, 0.0] {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let identity: [f32; 16] = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        for v in identity {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0.0f32, 1.0] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, quarter, 0.0, quarter] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let document = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [
                { "name": "Rig", "children": [1, 2], "translation": [0.0, 0.5, 0.0] },
                { "name": "Body", "mesh": 0, "skin": 0 },
                { "name": "Hip" }
            ],
            "skins": [{ "name": "Arm", "joints": [2], "inverseBindMatrices": 6 }],
            "animations": [{
                "name": "Swing",
                "samplers": [{ "input": 7, "output": 8, "interpolation": "LINEAR" }],
                "channels": [{ "sampler": 0, "target": { "node": 2, "path": "rotation" } }]
            }],
            "meshes": [{ "primitives": [{
                "mode": 4,
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2,
                                "JOINTS_0": 4, "WEIGHTS_0": 5 },
                "indices": 3, "material": 0
            }]}],
            "materials": [
                { "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] } }
            ],
            "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 72, "byteLength": 24 },
                { "buffer": 0, "byteOffset": 96, "byteLength": 6 },
                { "buffer": 0, "byteOffset": 102, "byteLength": 12 },
                { "buffer": 0, "byteOffset": 116, "byteLength": 48 },
                { "buffer": 0, "byteOffset": 164, "byteLength": 64 },
                { "buffer": 0, "byteOffset": 228, "byteLength": 8 },
                { "buffer": 0, "byteOffset": 236, "byteLength": 32 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
                { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" },
                { "bufferView": 4, "componentType": 5121, "count": 3, "type": "VEC4" },
                { "bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4" },
                { "bufferView": 6, "componentType": 5126, "count": 1, "type": "MAT4" },
                { "bufferView": 7, "componentType": 5126, "count": 2, "type": "SCALAR" },
                { "bufferView": 8, "componentType": 5126, "count": 2, "type": "VEC4" }
            ]
        });
        let models = vec![luxury_scene::ModelAsset {
            id: Uuid::from_u128(79),
            path: "assets/swing.gltf".into(),
            model: luxury_scene::load_gltf_with(&serde_json::to_vec(&document).unwrap(), |uri| {
                assert_eq!(uri, "tri.bin");
                Ok::<Vec<u8>, luxury_scene::GltfError>(bin.clone())
            })
            .unwrap(),
        }];
        let clip = &models[0].model.animations[0];
        let document = Scene {
            schema_version: SCENE_SCHEMA_VERSION,
            id: Uuid::from_u128(79),
            name: "Swing".into(),
            entities: Vec::new(),
            gameplay: None,
            scene3d: Some(scene_with_character_mesh(
                None,
                Some(AssetBinding {
                    asset_id: Uuid::from_u128(79),
                    node: 1,
                }),
            )),
        };
        let world = World3D::from_scene(document.scene3d.as_ref().unwrap()).unwrap();
        let view: CameraView3D = world.camera_view().expect("authored camera");
        let scene = SpriteScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }],
            quads: Vec::new(),
        };
        let request = FrameRequest::new(&scene, NDC_CAMERA, size).with_depth(Depth::Test);
        let without = luxury_render::render_to_buffer(&device, &queue, request.clone()).unwrap();
        let render = |frames: Vec<luxury_render::MeshFrame>| {
            let with = luxury_render::render_to_buffer(
                &device,
                &queue,
                request
                    .clone()
                    .with_mesh_lighting(
                        scene3d_meshes::mesh_lighting(&world, &view, aspect).unwrap(),
                    )
                    .with_meshes(&frames),
            )
            .unwrap();
            let mut bbox: Option<(usize, usize, usize, usize)> = None;
            let mut count = 0usize;
            for i in 0..WIDTH as usize * HEIGHT as usize {
                let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
                if pixel(&with, x, y) != pixel(&without, x, y) {
                    count += 1;
                    bbox = Some(match bbox {
                        None => (x, y, x, y),
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    });
                }
            }
            (with, count, bbox.map_or(0, |b| b.2 - b.0 + 1))
        };
        // The locomotion advances by ticks like the standalone does: 0.2 s
        // fade, 10 ms steps — 20 ticks to the full walk, 20 back to idle.
        let mut locomotion = scene3d_meshes::Locomotion::idle(0.2);
        let render_at = |locomotion: &scene3d_meshes::Locomotion| {
            // 0.75 s into the clip: a 67.5° turn at full weight.
            let pose = locomotion.pose(&models[0].model, Uuid::from_u128(79), None, clip, 0.75);
            render(
                scene3d_meshes::mesh_frames_posed(&world, &models, &view, aspect, None, &pose)
                    .unwrap(),
            )
        };
        let rest = render(scene3d_meshes::mesh_frames(&world, &models, &view, aspect).unwrap());
        let idle = render_at(&locomotion);
        assert!(
            rest.1 > 60 && rest.2 > 15,
            "bind pose on screen: {} {:?}",
            rest.1,
            rest.2
        );
        assert!(
            idle.0 == rest.0,
            "standing == the bind pose, pixel for pixel"
        );
        // Walk: 20 ticks of 10 ms at a 0.2 s fade reach weight 1.
        let mut samples = Vec::new();
        for tick in 0..20 {
            let weight = locomotion.advance(true, STEP.as_secs_f32());
            if tick % 5 == 4 {
                samples.push((weight, render_at(&locomotion).2));
            }
        }
        assert!((locomotion.walk_weight() - 1.0).abs() < 1e-6);
        let walking = render_at(&locomotion);
        eprintln!(
            "locomotion GPU: rest w={} | idle w={} | samples {:?} | walking {} px w={}",
            rest.2, idle.2, samples, walking.1, walking.2
        );
        // Weight 1 at 0.75 s: the clip's 67.5° turn, width ≈ 25·cos 67.5°
        // (perspective within a pixel or two).
        let full_angle = 0.75 * std::f32::consts::FRAC_PI_2;
        assert!(
            (walking.2 as f32 - rest.2 as f32 * full_angle.cos()).abs() <= 2.0,
            "the walk clip's turn at weight 1: {} px vs {}",
            walking.2,
            rest.2 as f32 * full_angle.cos()
        );
        // Every sample is between the previous one and the end: monotone,
        // no pop; the half weight (tick 10) is ≈ cos 33.75° of the rest.
        assert!(
            samples.windows(2).all(|w| w[1].1 <= w[0].1),
            "monotone: {samples:?}"
        );
        let half_angle = 0.5 * full_angle;
        assert!(
            (samples[1].1 as f32 - rest.2 as f32 * half_angle.cos()).abs() <= 2.0,
            "half weight ≈ cos {:?}°: {} px",
            half_angle.to_degrees(),
            samples[1].1
        );
        assert!(
            samples[0].1 < rest.2 && samples[0].1 > walking.2,
            "{samples:?}"
        );
        // Back to idle in 20 ticks, and the frame is the rest frame again.
        for _ in 0..20 {
            locomotion.advance(false, STEP.as_secs_f32());
        }
        assert_eq!(locomotion.walk_weight(), 0.0);
        let back = render_at(&locomotion);
        assert!(
            back.0 == rest.0,
            "idle again == the bind pose, pixel for pixel"
        );
    });
}
