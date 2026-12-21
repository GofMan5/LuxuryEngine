//! Explicit opt-in: the standalone 3D playable (samples/cube3d-project)
//! simulated by the runtime from disk and rendered frame by frame on the
//! real GPU without a window. This is the M7 evidence that the 3D loop —
//! jump and land, walk, reach the goal, freeze on a win, pause, restart to
//! the authored pose — reaches pixels together with the shared HUD overlay,
//! not only the CPU `--simulate-game3d` harness.
use luxury_player::hud;
use luxury_render::{
    Backends, Backfaces, Box3, Depth, FrameRequest, FrameSize, NDC_CAMERA, OverlayScene,
    SpriteQuad, SpriteScene, SpriteTexture, scene3d_quads_clipped,
};
use luxury_runtime::{
    CameraView3D, FollowCamera3D, GameStatus, Move3D, Vec3, World3D, project_clip,
};
use std::{path::Path, time::Duration};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const STEP: Duration = Duration::from_millis(10);

fn tint_for(world: &World3D, id: luxury_scene::Uuid, dynamic: bool) -> [f32; 4] {
    if world.character_id() == Some(id) {
        [1.0, 0.25, 0.1, 1.0]
    } else if dynamic {
        [1.0, 0.75, 0.1, 1.0]
    } else {
        [0.55, 0.6, 0.7, 1.0]
    }
}

/// Colours of trigger volumes: translucent so the world shows through, and
/// distinct from every body tint (red character, amber dynamics, blue-gray
/// statics) and from the HUD (white, green, slate, banner red at 0.88).
fn trigger_tint(kind: luxury_runtime::TriggerKind3D) -> [f32; 4] {
    match kind {
        luxury_runtime::TriggerKind3D::Goal => [1.0, 0.9, 0.15, 0.5],
        luxury_runtime::TriggerKind3D::Hazard => [0.85, 0.1, 0.6, 0.5],
        luxury_runtime::TriggerKind3D::Interactive => [0.15, 0.85, 1.0, 0.5],
        luxury_runtime::TriggerKind3D::Zone => [0.45, 0.85, 0.35, 0.35],
    }
}

/// Authored camera → clip space → clipped, backface-culled quads for
/// `NDC_CAMERA`. Opaque bodies come first; active trigger volumes follow,
/// translucent and double-sided, so alpha blending composites them over the
/// already-drawn world. The camera is a parameter so a follow camera can
/// replace the authored one without the world knowing.
fn frame_quads_from(world: &World3D, aspect: f32, view: CameraView3D) -> Vec<SpriteQuad> {
    let view_projection = view.view_projection(aspect).expect("valid camera pose");
    let project =
        |point: [f32; 3]| project_clip(view_projection, Vec3::new(point[0], point[1], point[2]));
    let eye = [view.pose.eye.x, view.pose.eye.y, view.pose.eye.z];
    let boxes: Vec<Box3> = world
        .bodies()
        .map(|(id, body)| Box3 {
            min: body.aabb.min,
            max: body.aabb.max,
            tint: tint_for(world, id, body.dynamic),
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
    fn render(&self, world: &World3D) -> (Vec<u8>, usize) {
        self.render_with(world, None)
    }

    /// World frame plus, when `paused` is given, the shared HUD overlay built
    /// exactly as the windowed player builds it from a run snapshot.
    fn render_with_hud(&self, world: &World3D, paused: bool) -> (Vec<u8>, usize) {
        let run = hud::from_3d(&world.hud(), STEP, paused);
        let quads = hud::build_quads(&run, false, WIDTH, HEIGHT, 1.0);
        let mut overlay = hud::initial_scene();
        overlay.quads = quads;
        self.render_with(world, Some(&overlay))
    }

    fn render_with(&self, world: &World3D, overlay: Option<&OverlayScene>) -> (Vec<u8>, usize) {
        let view = world.camera_view().expect("authored camera");
        self.render_from(world, view, overlay)
    }

    /// The world seen through an explicit camera (a follow camera instead of
    /// the authored one), optionally with the HUD.
    fn render_from(
        &self,
        world: &World3D,
        view: CameraView3D,
        overlay: Option<&OverlayScene>,
    ) -> (Vec<u8>, usize) {
        let quads = frame_quads_from(world, self.aspect, view);
        let scene = SpriteScene {
            textures: vec![SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }],
            quads: quads.clone(),
        };
        let mut request = FrameRequest::new(&scene, NDC_CAMERA, self.size).with_depth(Depth::Test);
        if let Some(overlay) = overlay {
            request = request.with_overlay(overlay);
        }
        let pixels = luxury_render::render_to_buffer(&self.device, &self.queue, request).unwrap();
        (pixels, quads.len())
    }
}

fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * WIDTH as usize + x) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

/// The character's tint is `[1.0, 0.25, 0.1]` (linear): after the pipeline's
/// sRGB encode that is roughly `[196, 110, 75]`, so red is recognised by the
/// channel ratios rather than by a low green — gray floors and walls have
/// equal channels.
fn is_red(p: [u8; 4]) -> bool {
    let (r, g, b) = (p[0] as u32, p[1] as u32, p[2] as u32);
    r > 120 && r * 10 > g * 14 && g > b
}

/// Horizontal span of red (character) pixels on the middle row band.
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

fn centre_x(span: (usize, usize)) -> f32 {
    (span.0 + span.1) as f32 / 2.0
}

#[test]
#[ignore = "requires a real GPU; run explicitly on each available backend"]
fn cube3d_playable_lands_walks_wins_freezes_and_restarts_on_gpu() {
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
        eprintln!("cube3d GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let harness = Harness {
            device,
            queue,
            aspect: WIDTH as f32 / HEIGHT as f32,
            size: FrameSize::new(WIDTH, HEIGHT).unwrap(),
        };

        // Standalone project from disk, exactly as --simulate-game3d loads it.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
        let project = luxury_scene::load_project(&root).unwrap();
        let scene3d = project.scene.scene3d.clone().expect("schema 5 scene3d");
        let character = scene3d.character;
        let mut world = World3D::from_scene(&scene3d).unwrap();
        let x_of =
            |world: &World3D| world.body(character).expect("character body").aabb.center()[0];

        // Start: the character is authored standing on the floor (AABB
        // bottom y = 0 on the floor top, centre y = 1) at x = 0.
        assert_eq!(world.game_status(), GameStatus::Playing);
        assert!((x_of(&world) - 0.0).abs() < 1e-6);
        let (start, start_quads) = harness.render(&world);
        let start_span = red_span(&start).expect("character visible at the start");
        eprintln!(
            "start: quads={start_quads} red x={start_span:?} centre={:.1}",
            centre_x(start_span)
        );

        // Jump: the only vertical move the authored scene allows. `grounded`
        // is a result of a step (a fresh world resolves resting contact on
        // its first tick), so settle for one idle tick, then jump
        // (JUMP_SPEED 5 m/s, g 9.81 -> apex ~1.27 m after ~0.5 s); the
        // silhouette rises on screen, then it lands with the start frame.
        world.step(STEP, Move3D::default()).unwrap();
        assert!(
            world.is_grounded(),
            "standing on the floor after the first tick"
        );
        assert!((x_of(&world) - 0.0).abs() < 1e-6, "idle tick does not move");
        world
            .step(
                STEP,
                Move3D {
                    jump: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        let y_of =
            |world: &World3D| world.body(character).expect("character body").aabb.center()[1];
        assert!(!world.is_grounded(), "airborne after the jump");
        assert!(
            y_of(&world) > 1.0,
            "the jump tick already lifts the character"
        );
        let mut apex_y = y_of(&world);
        let mut apex_frame: Option<(Vec<u8>, usize, (usize, usize))> = None;
        let mut ticks = 0u32;
        while ticks < 200 && (y_of(&world) >= apex_y || !world.is_grounded()) {
            world.step(STEP, Move3D::default()).unwrap();
            ticks += 1;
            if y_of(&world) > apex_y {
                apex_y = y_of(&world);
                let (frame, quads) = harness.render(&world);
                let span = red_span(&frame).expect("character visible mid-air");
                apex_frame = Some((frame, quads, span));
            }
        }
        assert!(world.is_grounded(), "lands after {ticks} ticks");
        let (apex, apex_quads, apex_span) = apex_frame.expect("an apex frame was captured");
        eprintln!(
            "jump: apex y={apex_y:.3} after {ticks} ticks total, apex quads={apex_quads} red x={apex_span:?} vs start y-top={}",
            start_span.0
        );
        assert!(
            apex_y > 1.8,
            "the jump lifts the character well off the floor: {apex_y}"
        );
        // Same screen x (no horizontal input), different frame: the
        // silhouette has risen.
        assert!(
            (centre_x(apex_span) - centre_x(start_span)).abs() < 1.5,
            "a vertical jump keeps the screen x"
        );
        assert_ne!(apex, start, "the airborne frame differs from the start");
        // Back on the floor the frame is the start frame again.
        assert!(
            (y_of(&world) - 1.0).abs() < 1e-3,
            "lands at the authored height"
        );
        let (landed, _) = harness.render(&world);
        assert_eq!(landed, start, "landing restores the start frame");

        // Walk right into the goal: the character's silhouette moves right.
        let mut frames = 0u32;
        while world.game_status() == GameStatus::Playing && frames < 600 {
            world
                .step(
                    STEP,
                    Move3D {
                        right: true,
                        ..Move3D::default()
                    },
                )
                .unwrap();
            frames += 1;
        }
        assert_eq!(world.game_status(), GameStatus::Won, "reaches the goal");
        assert_eq!(world.hud().goals_collected, 1);
        let won_x = x_of(&world);
        let (won, won_quads) = harness.render(&world);
        let won_span = red_span(&won).expect("character visible after the win");
        eprintln!(
            "won after {frames} ticks: x={won_x:.3} quads={won_quads} red x={won_span:?} centre={:.1}",
            centre_x(won_span)
        );
        assert!(won_x > 2.5, "walked to the goal: x={won_x}");
        assert!(
            centre_x(won_span) > centre_x(start_span) + 20.0,
            "character moved right on screen: {} -> {}",
            centre_x(start_span),
            centre_x(won_span)
        );

        // Freeze: after the win further ticks do not move the character and
        // the frame stays byte-identical.
        let (frozen, _) = harness.render(&world);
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
        let (after_freeze, _) = harness.render(&world);
        assert_eq!(frozen, after_freeze, "a won run does not change the frame");
        assert!(
            (x_of(&world) - won_x).abs() < 1e-6,
            "a won run does not move"
        );

        // Restart restores the authored pose and the start frame byte for byte.
        world.restart_game().unwrap();
        assert_eq!(world.game_status(), GameStatus::Playing);
        assert_eq!(world.hud().goals_collected, 0);
        assert_eq!(world.hud().tick, 0);
        assert!((x_of(&world) - 0.0).abs() < 1e-6);
        let (restarted, restarted_quads) = harness.render(&world);
        eprintln!("restarted: quads={restarted_quads}");
        assert_eq!(restarted, start, "restart reproduces the start frame");

        // --- Shared HUD overlay over the 3D frame -------------------------
        let count = |pixels: &[u8], test: fn([u8; 4]) -> bool| {
            (0..WIDTH as usize * HEIGHT as usize)
                .filter(|&i| test(pixel(pixels, i % WIDTH as usize, i / WIDTH as usize)))
                .count()
        };
        fn white(p: [u8; 4]) -> bool {
            p[0] >= 200 && p[1] >= 200 && p[2] >= 200
        }
        // Banners are recognised by differencing frames of the same world
        // state rather than by colour thresholds: the floor's own tint is
        // bluish and the wall gray, so "bluish" pixels also occur with no HUD
        // at all (found in round 47 — a colour test passed on the bare frame).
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
        // The win banner is the one saturated colour the HUD uses: green
        // dominates both other channels.
        fn green(p: [u8; 4]) -> bool {
            let (r, g, b) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
            g > r + 30 && g > b + 30
        }

        // Playing, not paused: a white "GOALS 0/1  TIME 00:00.0" line in the
        // top panel. The bare 3D frame has no white pixels at all.
        let (start_hud, _) = harness.render_with_hud(&world, false);
        let plain_white = count(&restarted, white);
        let hud_white = count(&start_hud, white);
        eprintln!(
            "hud start: white text px={hud_white} (bare frame {plain_white}), green={}",
            count(&start_hud, green)
        );
        assert_eq!(plain_white, 0, "the bare 3D frame has no white pixels");
        assert!(hud_white > 40, "the goal counter is drawn: {hud_white}");
        assert_eq!(count(&start_hud, green), 0, "no win banner while playing");

        // Pause is a session state over the frozen runtime: exactly the
        // banner changes (a centred box on top of the same world), and
        // unpausing restores the exact playing frame.
        let (paused, _) = harness.render_with_hud(&world, true);
        let (paused_diff, paused_bbox) = diff(&paused, &start_hud);
        eprintln!("hud paused: changed px={paused_diff} bbox={paused_bbox:?}");
        assert!(
            paused_diff > 300,
            "the PAUSED banner is drawn: {paused_diff}"
        );
        let (x0, y0, x1, y1) = paused_bbox.expect("a changed region");
        let (w, h) = (WIDTH as usize, HEIGHT as usize);
        assert!(
            x0 > w / 4 && x1 < w * 3 / 4 && y0 > h / 4 && y1 < h * 3 / 4,
            "the banner is a centred box, not an edge artifact: {paused_bbox:?}"
        );
        let (resumed, _) = harness.render_with_hud(&world, false);
        assert_eq!(resumed, start_hud, "unpausing restores the playing frame");

        // Play to the win with the HUD on: the green YOU WIN banner is
        // drawn and the bare won frame (same world, no HUD) has no green.
        let mut ticks = 0u32;
        while world.game_status() == GameStatus::Playing && ticks < 600 {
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
        assert_eq!(world.game_status(), GameStatus::Won);
        let (won_bare, _) = harness.render(&world);
        let (won_hud, _) = harness.render_with_hud(&world, false);
        let won_green = count(&won_hud, green);
        let bare_green = count(&won_bare, green);
        eprintln!(
            "hud won: green banner px={won_green} (bare {bare_green}), white={}",
            count(&won_hud, white)
        );
        assert_eq!(bare_green, 0, "the bare won frame has no green");
        // The banner is `[0.07, 0.24, 0.12]` at 0.88 alpha over a dark floor:
        // a mid-saturation green after the sRGB encode, so the pixel count is
        // modest; the bare frame has none, and the difference from the bare
        // frame reaches the centre of the screen where the banner sits.
        assert!(won_green > 150, "the YOU WIN banner is drawn: {won_green}");
        let (won_diff, won_bbox) = diff(&won_hud, &won_bare);
        let (x0, y0, x1, y1) = won_bbox.expect("the HUD changes pixels");
        assert!(won_diff > won_green, "the banner has text over its colour");
        assert!(
            x0 < w / 2 && x1 > w / 2 && y0 < h / 2 && y1 > h / 2,
            "the HUD covers the centre of the screen: {won_bbox:?}"
        );
        assert!(
            count(&won_hud, white) > hud_white,
            "the win banner adds its text"
        );
        // A win while the session is paused still shows the win, not PAUSED.
        let (won_paused, _) = harness.render_with_hud(&world, true);
        assert_eq!(won_paused, won_hud, "the terminal banner wins over pause");

        // Restart brings the HUD back to the start overlay byte for byte.
        world.restart_game().unwrap();
        let (restarted_hud, _) = harness.render_with_hud(&world, false);
        assert_eq!(
            restarted_hud, start_hud,
            "restart reproduces the start HUD frame"
        );

        // --- The goal is a visible, consumable volume ----------------------
        // Yellow with both red and green above blue: no body tint (red
        // character, amber, blue-gray) and no HUD colour matches it.
        fn yellow(p: [u8; 4]) -> bool {
            let (r, g, b) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
            r > 120 && g > 100 && b + 60 < r.min(g)
        }
        let (start_all, start_quads) = harness.render(&world);
        let start_yellow = count(&start_all, yellow);
        let goal_x = scene3d
            .triggers
            .iter()
            .find(|t| t.kind == luxury_scene::TriggerKind::Goal)
            .map(|t| t.center[0])
            .expect("the authored goal");
        assert!(goal_x > 0.0, "the goal is to the right of the start");
        eprintln!("goal: start yellow px={start_yellow}, quads={start_quads}");
        assert!(
            start_yellow > 150,
            "the goal volume is visible at the start"
        );
        // Walking into it collects it: the volume disappears from the frame.
        let mut ticks = 0u32;
        while world.game_status() == GameStatus::Playing && ticks < 600 {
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
        assert_eq!(world.game_status(), GameStatus::Won);
        let (won_all, won_quads) = harness.render(&world);
        let won_yellow = count(&won_all, yellow);
        eprintln!("goal: after the win yellow px={won_yellow}, quads={won_quads}");
        assert_eq!(won_yellow, 0, "a collected goal is no longer drawn");
        assert!(
            won_quads < start_quads,
            "the collected volume's quads are gone"
        );
        // Restart restores the authored, uncollected goal.
        world.restart_game().unwrap();
        let (again, _) = harness.render(&world);
        assert_eq!(
            again, start_all,
            "restart restores the goal volume and the frame"
        );

        // --- Follow camera: the character stays on screen -------------------
        // Control, established above: with the authored static camera the
        // walk to the goal moves the silhouette from x=159.5 to x=217.5.
        let centre = |world: &World3D| world.body(character).expect("character").aabb.center();
        let walk = |world: &mut World3D, follow: &mut Option<&mut FollowCamera3D>, ticks: u32| {
            for _ in 0..ticks {
                world
                    .step(
                        STEP,
                        Move3D {
                            right: true,
                            ..Move3D::default()
                        },
                    )
                    .unwrap();
                if let Some(follow) = follow.as_deref_mut() {
                    let target = world.body(character).expect("character").aabb.center();
                    follow.update(Vec3::new(target[0], target[1], target[2]), STEP);
                }
            }
        };

        // Reduced motion: the camera snaps after every tick, so the character
        // holds its screen position while the world slides left underneath.
        world.restart_game().unwrap();
        let authored = world.camera_view().expect("authored camera");
        let start_target = centre(&world);
        let mut snap = FollowCamera3D::new(
            &authored,
            Vec3::new(start_target[0], start_target[1], start_target[2]),
            true,
        );
        assert_eq!(
            harness.render_from(&world, snap.view(), None).0,
            start_all,
            "a follow camera starts on the authored frame"
        );
        walk(&mut world, &mut Some(&mut snap), 60);
        let (snapped, _) = harness.render_from(&world, snap.view(), None);
        let snapped_span = red_span(&snapped).expect("character visible with the follow camera");
        eprintln!(
            "follow snap: after 60 ticks x={:.3} red x={snapped_span:?} centre={:.1} (start {:.1})",
            centre(&world)[0],
            centre_x(snapped_span),
            centre_x(start_span)
        );
        assert!(
            (centre_x(snapped_span) - centre_x(start_span)).abs() <= 2.0,
            "reduced motion: the character keeps its screen x"
        );
        assert_ne!(snapped, start_all, "the world moved underneath");
        assert!(
            diff_pixels(&snapped, &start_all) > 2000,
            "most of the frame slid"
        );

        // Eased follow: after a single tick the camera has covered only part
        // of the distance, so the character drifts right of its resting x
        // but far less than with the static camera; after the walk it has
        // converged, so the frame is the snapped one.
        world.restart_game().unwrap();
        let start_target = centre(&world);
        let mut eased = FollowCamera3D::new(
            &authored,
            Vec3::new(start_target[0], start_target[1], start_target[2]),
            false,
        );
        walk(&mut world, &mut Some(&mut eased), 20);
        let (early_tick, _) = harness.render_from(&world, eased.view(), None);
        let early_span = red_span(&early_tick).expect("character visible after early ticks");
        eprintln!(
            "follow eased: after 20 ticks red centre={:.1} (rest {:.1}, static end 217.5)",
            centre_x(early_span),
            centre_x(start_span)
        );
        assert!(
            centre_x(early_span) > centre_x(start_span) + 0.5
                && centre_x(early_span) < centre_x(start_span) + 25.0,
            "eased: early ticks drift partway, not the whole way"
        );
        walk(&mut world, &mut Some(&mut eased), 100);
        let target = centre(&world);
        let lag_fn = Vec3::new(target[0], target[1], target[2]);
        eprintln!(
            "follow eased: after the walk status={:?} lag={:.4}",
            world.game_status(),
            eased.lag(lag_fn)
        );
        // While the character walks, an easing camera trails it by a fixed
        // distance (speed / response = 4 / 8 = 0.5 m in steady state) — that
        // is the intended lag, not an error. Once the run is won and the
        // character stops, the camera closes the remaining distance within
        // the frame-rate independent response.
        assert!(
            eased.lag(lag_fn) <= 0.5 + 1e-3,
            "an eased camera never trails further than speed / response"
        );
        for _ in 0..120 {
            eased.update(lag_fn, STEP);
        }
        assert!(
            eased.lag(lag_fn) < 1e-3,
            "eased camera converges once the character stops: {}",
            eased.lag(lag_fn)
        );
        let (eased_end, _) = harness.render_from(&world, eased.view(), None);
        let eased_span = red_span(&eased_end).expect("character visible at the end");
        assert!(
            (centre_x(eased_span) - centre_x(snapped_span)).abs() <= 2.0,
            "eased and snapped follow end on the same screen x"
        );
    });
}

/// Count of differing pixels between two frames.
fn diff_pixels(a: &[u8], b: &[u8]) -> usize {
    (0..WIDTH as usize * HEIGHT as usize)
        .filter(|&i| a[i * 4..i * 4 + 4] != b[i * 4..i * 4 + 4])
        .count()
}
