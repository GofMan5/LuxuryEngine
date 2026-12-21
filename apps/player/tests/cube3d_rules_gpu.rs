//! Explicit opt-in: the two rules of the 3D playable the win path does not
//! exercise — a wall stops the character, a hazard loses the run — driven by
//! the runtime from in-memory authored documents and checked on the real GPU
//! without a window, together with the shared HUD overlay.
//!
//! The documents are built here rather than shipped as samples: the shipped
//! `cube3d-project` is the authored win scene; these are rule probes.
use luxury_player::hud;
use luxury_render::{
    Backends, Backfaces, Box3, Depth, FrameRequest, FrameSize, NDC_CAMERA, OverlayScene,
    SpriteQuad, SpriteScene, SpriteTexture, scene3d_quads_clipped,
};
use luxury_runtime::{GameStatus, Move3D, Vec3, World3D, project_clip};
use luxury_scene::{
    Body3DDocument, Camera3DDocument, Scene3D, Trigger3DDocument, TriggerKind, Uuid,
};
use std::time::Duration;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const STEP: Duration = Duration::from_millis(10);
const CHARACTER: u128 = 1;
const FLOOR: u128 = 2;
const WALL: u128 = 3;
const HAZARD: u128 = 4;

fn id(value: u128) -> Uuid {
    Uuid::from_u128(value)
}

fn body(
    id_value: u128,
    name: &str,
    half: [f32; 3],
    center: [f32; 3],
    dynamic: bool,
) -> Body3DDocument {
    Body3DDocument {
        id: id(id_value),
        name: name.into(),
        half_extents: half,
        center,
        dynamic,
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
    }
}

/// Floor, the character standing on it at the origin, and a wall at `x = 3`
/// (its near face is at `x = 2.5`). No triggers: the run cannot end.
fn wall_scene() -> Scene3D {
    Scene3D {
        bodies: vec![
            body(CHARACTER, "Player", [0.5, 1.0, 0.5], [0.0, 1.0, 0.0], true),
            body(FLOOR, "Floor", [50.0, 0.5, 50.0], [0.0, -0.5, 0.0], false),
            body(WALL, "Wall", [0.5, 2.0, 10.0], [3.0, 2.0, 0.0], false),
        ],
        triggers: Vec::new(),
        character: id(CHARACTER),
        speed: 4.0,
        gravity: 9.81,
        camera: Some(authored_camera()),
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

/// The wall scene with a hazard volume in front of the character instead of
/// the goal: walking right must lose the run before reaching the wall.
fn hazard_scene() -> Scene3D {
    let mut scene = wall_scene();
    scene.triggers.push(Trigger3DDocument {
        id: id(HAZARD),
        name: "Hazard".into(),
        kind: TriggerKind::Hazard,
        half_extents: [0.5, 1.0, 0.5],
        center: [2.0, 1.0, 0.0],
        tags: Vec::new(),
        action: None,
    });
    scene
}

fn authored_camera() -> Camera3DDocument {
    Camera3DDocument {
        fov_y: 60.0,
        near: 0.1,
        far: 100.0,
        eye: [0.0, 3.0, 8.0],
        forward: [0.0, -0.2, -1.0],
        up: [0.0, 1.0, 0.0],
    }
}

fn tint_for(world: &World3D, id_value: Uuid, dynamic: bool) -> [f32; 4] {
    if world.character_id() == Some(id_value) {
        [1.0, 0.25, 0.1, 1.0]
    } else if dynamic {
        [1.0, 0.75, 0.1, 1.0]
    } else {
        [0.55, 0.6, 0.7, 1.0]
    }
}

/// Translucent trigger volumes, after the opaque bodies so alpha blending
/// composites them over the drawn world (the playable test uses the same
/// colours).
fn trigger_tint(kind: luxury_runtime::TriggerKind3D) -> [f32; 4] {
    match kind {
        luxury_runtime::TriggerKind3D::Goal => [1.0, 0.9, 0.15, 0.5],
        luxury_runtime::TriggerKind3D::Hazard => [0.85, 0.1, 0.6, 0.5],
        luxury_runtime::TriggerKind3D::Interactive => [0.15, 0.85, 1.0, 0.5],
        luxury_runtime::TriggerKind3D::Zone => [0.45, 0.85, 0.35, 0.35],
    }
}

fn frame_quads(world: &World3D, aspect: f32) -> Vec<SpriteQuad> {
    let view = world.camera_view().expect("authored camera");
    let view_projection = view.view_projection(aspect).expect("valid camera pose");
    let project =
        |point: [f32; 3]| project_clip(view_projection, Vec3::new(point[0], point[1], point[2]));
    let eye = [view.pose.eye.x, view.pose.eye.y, view.pose.eye.z];
    let boxes: Vec<Box3> = world
        .bodies()
        .map(|(id_value, body)| Box3 {
            min: body.aabb.min,
            max: body.aabb.max,
            tint: tint_for(world, id_value, body.dynamic),
        })
        .collect();
    let mut quads = scene3d_quads_clipped(&boxes, aspect, project, Backfaces::Cull { eye });
    let volumes: Vec<Box3> = world
        .triggers()
        .filter(|(_, trigger)| trigger.active)
        .map(|(_, trigger)| Box3 {
            min: trigger.aabb.min,
            max: trigger.aabb.max,
            tint: trigger_tint(trigger.kind),
        })
        .collect();
    quads.extend(scene3d_quads_clipped(
        &volumes,
        aspect,
        project,
        Backfaces::Draw,
    ));
    quads
}

struct Harness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    aspect: f32,
    size: FrameSize,
}

impl Harness {
    /// The world and its trigger volumes without any HUD.
    fn render_bare(&self, world: &World3D) -> Vec<u8> {
        let scene = SpriteScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }],
            quads: frame_quads(world, self.aspect),
        };
        luxury_render::render_to_buffer(
            &self.device,
            &self.queue,
            FrameRequest::new(&scene, NDC_CAMERA, self.size).with_depth(Depth::Test),
        )
        .unwrap()
    }

    /// World frame with the shared HUD overlay built from the run snapshot.
    fn render(&self, world: &World3D) -> Vec<u8> {
        let run = hud::from_3d(&world.hud(), STEP, false);
        let mut overlay = hud::initial_scene();
        overlay.quads = hud::build_quads(&run, false, WIDTH, HEIGHT, 1.0);
        let scene = SpriteScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }],
            quads: frame_quads(world, self.aspect),
        };
        let overlay: Option<OverlayScene> = Some(overlay);
        luxury_render::render_to_buffer(
            &self.device,
            &self.queue,
            FrameRequest::new(&scene, NDC_CAMERA, self.size)
                .with_depth(Depth::Test)
                .with_overlay(overlay.as_ref().expect("overlay")),
        )
        .unwrap()
    }
}

async fn harness(backend_name: &str) -> Harness {
    let backend = match backend_name {
        "dx12" => Backends::DX12,
        "vulkan" => Backends::VULKAN,
        _ => panic!("Set LUXURY_TEST_BACKEND=dx12 or vulkan"),
    };
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backend;
    let instance = wgpu::Instance::new(desc);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .unwrap();
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor::default())
        .await
        .unwrap();
    Harness {
        device,
        queue,
        aspect: WIDTH as f32 / HEIGHT as f32,
        size: FrameSize::new(WIDTH, HEIGHT).unwrap(),
    }
}

fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * WIDTH as usize + x) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

/// The character's tint is `[1.0, 0.25, 0.1]` (linear), roughly `[196, 110, 75]`
/// after the sRGB encode: recognised by channel ratios, which the bluish
/// floor (`[0.55, 0.6, 0.7]`) and the white HUD text do not match.
fn is_red(p: [u8; 4]) -> bool {
    let (r, g, b) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
    r > 120 && r * 10 > g * 14 && g > b
}

/// Horizontal span of the character's pixels in the middle band of the frame.
fn red_span(pixels: &[u8]) -> Option<(usize, usize)> {
    let mut span: Option<(usize, usize)> = None;
    for y in HEIGHT as usize / 3..HEIGHT as usize * 2 / 3 {
        for x in 0..WIDTH as usize {
            if is_red(pixel(pixels, x, y)) {
                span = Some(match span {
                    Some((x0, x1)) => (x0.min(x), x1.max(x)),
                    None => (x, x),
                });
            }
        }
    }
    span
}

/// Pixels that differ between two frames and their bounding box.
fn diff(a: &[u8], b: &[u8]) -> (usize, Option<(usize, usize, usize, usize)>) {
    let (mut n, mut bbox) = (0usize, None::<(usize, usize, usize, usize)>);
    for i in 0..WIDTH as usize * HEIGHT as usize {
        if a[i * 4..i * 4 + 4] != b[i * 4..i * 4 + 4] {
            let (x, y) = (i % WIDTH as usize, i / WIDTH as usize);
            n += 1;
            bbox = Some(match bbox {
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                None => (x, y, x, y),
            });
        }
    }
    (n, bbox)
}

/// The lost banner is `[0.30, 0.08, 0.08]` at 0.88 alpha: red dominates.
fn is_banner_red(p: [u8; 4]) -> bool {
    let (r, g, b) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
    r > g + 40 && r > b + 40
}

/// Walking into the wall stops the character exactly at its face, the
/// silhouette stops moving on screen, and the frozen frame is stable.
#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn wall_stops_the_character_on_screen_on_gpu() {
    pollster::block_on(async {
        let harness = harness(&std::env::var("LUXURY_TEST_BACKEND").unwrap()).await;
        let mut world = World3D::from_scene(&wall_scene()).unwrap();
        let character = id(CHARACTER);
        let bounds = |world: &World3D| world.body(character).expect("character").aabb;

        world.step(STEP, Move3D::default()).unwrap();
        let start = harness.render(&world);
        let start_span = red_span(&start).expect("character visible at the start");

        // Walk right for far longer than the walk needs: the sweep must stop
        // the box at the wall's near face x = 2.5 and keep it there.
        for _ in 0..150 {
            world
                .step(
                    STEP,
                    Move3D {
                        right: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
        }
        let stopped = bounds(&world);
        assert!(
            (stopped.max[0] - 2.5).abs() < 1e-4,
            "stopped at the wall face: x_max={}",
            stopped.max[0]
        );
        assert_eq!(
            world.game_status(),
            GameStatus::Playing,
            "a wall never ends the run"
        );
        let at_wall = harness.render(&world);
        let at_wall_span = red_span(&at_wall).expect("character visible at the wall");
        eprintln!(
            "wall: start x={start_span:?} -> at wall x={at_wall_span:?}, x_max={:.4}",
            stopped.max[0]
        );
        assert!(
            at_wall_span.1 > start_span.1 + 20,
            "the character moved right on screen before stopping"
        );
        // Still pressing into the wall: no pixel changes any more.
        for _ in 0..30 {
            world
                .step(
                    STEP,
                    Move3D {
                        right: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
        }
        // Still pressing into the wall: the world is frozen, so with the HUD
        // on only the ticking timer in the top panel may differ — nothing
        // below it (the character, the wall, the floor).
        assert!(
            (bounds(&world).max[0] - stopped.max[0]).abs() < 1e-6,
            "still at the wall face"
        );
        let still = harness.render(&world);
        let (changed, bbox) = diff(&still, &at_wall);
        eprintln!("wall: pressed 30 more ticks: changed px={changed} bbox={bbox:?}");
        let (_, _, _, y1) = bbox.expect("the timer ticks while pressed");
        assert!(
            y1 < HEIGHT as usize / 4,
            "only the top panel (the timer) changes: {bbox:?}"
        );
        // Walking away frees the character again.
        for _ in 0..150 {
            world
                .step(
                    STEP,
                    Move3D {
                        left: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
        }
        let back = bounds(&world);
        assert!(
            back.max[0] < stopped.max[0] - 1.0,
            "walks away from the wall: x_max={}",
            back.max[0]
        );
        let away = harness.render(&world);
        let (away_changed, away_bbox) = diff(&away, &still);
        let (_, _, _, y1) = away_bbox.expect("leaving the wall changes the frame");
        assert!(
            away_changed > 100 && y1 > HEIGHT as usize / 2,
            "the world itself changed"
        );
    });
}

/// Walking into the hazard loses the run: the red GAME OVER banner appears
/// over the same world, the run freezes, and restart restores the start frame
/// with the HUD.
#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn hazard_loses_the_run_with_a_banner_on_gpu() {
    pollster::block_on(async {
        let harness = harness(&std::env::var("LUXURY_TEST_BACKEND").unwrap()).await;
        let mut world = World3D::from_scene(&hazard_scene()).unwrap();
        let character = id(CHARACTER);
        let x_max = |world: &World3D| world.body(character).expect("character").aabb.max[0];

        world.step(STEP, Move3D::default()).unwrap();
        let start = harness.render(&world);
        assert_eq!(
            world.hud().goals_total,
            0,
            "a hazard-only scene has no goals"
        );
        // The hazard is a magenta volume in front of the character: red and
        // blue well above green. Nothing else in the scene or the HUD is
        // magenta (the character is red-orange with low blue).
        let magenta = |p: [u8; 4]| {
            let (r, g, b) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
            r > 150 && b > 110 && g + 50 < b
        };
        let count = |pixels: &[u8], test: fn([u8; 4]) -> bool| {
            (0..WIDTH as usize * HEIGHT as usize)
                .filter(|&i| test(pixel(pixels, i % WIDTH as usize, i / WIDTH as usize)))
                .count()
        };
        let start_magenta = count(&start, magenta);
        eprintln!("hazard volume: start magenta px={start_magenta}");
        assert!(
            start_magenta > 150,
            "the hazard volume is visible at the start"
        );

        let mut ticks = 0u32;
        while world.game_status() == GameStatus::Playing && ticks < 300 {
            world
                .step(
                    STEP,
                    Move3D {
                        right: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
            ticks += 1;
        }
        assert_eq!(
            world.game_status(),
            GameStatus::Lost,
            "the hazard loses the run"
        );
        let lost_x = x_max(&world);
        assert!(lost_x < 2.5, "lost before the wall: x_max={lost_x}");
        let lost = harness.render(&world);
        let (changed, bbox) = diff(&lost, &start);
        let red_banner = (0..WIDTH as usize * HEIGHT as usize)
            .filter(|&i| is_banner_red(pixel(&lost, i % WIDTH as usize, i / WIDTH as usize)))
            .count();
        let start_banner_red = (0..WIDTH as usize * HEIGHT as usize)
            .filter(|&i| is_banner_red(pixel(&start, i % WIDTH as usize, i / WIDTH as usize)))
            .count();
        eprintln!(
            "hazard: lost after {ticks} ticks at x_max={lost_x:.3}; changed px={changed} bbox={bbox:?}; red banner px={red_banner} (start {start_banner_red})"
        );
        // The banner sits in the centre; the character also moved, so the
        // changed region spans from its start position to the centre.
        let (x0, y0, x1, y1) = bbox.expect("the lost frame differs from the start");
        let (w, h) = (WIDTH as usize, HEIGHT as usize);
        assert!(
            x0 < w / 2 && x1 > w / 2 && y0 < h / 2 && y1 > h / 2,
            "changed region covers the centre: {bbox:?}"
        );
        assert!(
            red_banner > 150,
            "the GAME OVER banner is drawn: {red_banner}"
        );

        // Frozen: input after the loss changes nothing.
        let frozen_x = x_max(&world);
        for _ in 0..30 {
            world
                .step(
                    STEP,
                    Move3D {
                        left: true,
                        jump: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
        }
        assert!(
            (x_max(&world) - frozen_x).abs() < 1e-6,
            "a lost run is frozen"
        );
        assert_eq!(
            harness.render(&world),
            lost,
            "a lost run does not change the frame"
        );

        // A hazard is not consumed: it stays drawn after the loss. With the
        // HUD on, the opaque GAME OVER banner covers most of the volume (it
        // sits in the centre where the hazard is), so the check uses the
        // bare world frame: the volume must still be there, with the red
        // character now inside it.
        let lost_bare = harness.render_bare(&world);
        let lost_magenta = count(&lost_bare, magenta);
        eprintln!(
            "hazard volume: after the loss magenta px={lost_magenta} (bare), {} with HUD",
            count(&harness.render(&world), magenta)
        );
        assert!(lost_magenta > 150, "the hazard volume stays after the loss");
        assert!(
            world.triggers().all(|(_, t)| t.active),
            "a hazard is never deactivated"
        );
        world.restart_game().unwrap();
        assert_eq!(world.game_status(), GameStatus::Playing);
        assert!((x_max(&world) - 0.5).abs() < 1e-6, "back at the authored x");
        assert_eq!(
            harness.render(&world),
            start,
            "restart reproduces the start frame"
        );
    });
}
