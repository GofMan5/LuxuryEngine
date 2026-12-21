//! Headless classical-mechanics & SI Earth physics verification tests.

use super::*;
use luxury_scene::ColliderShape3D;
use std::time::Duration;

const DT: Duration = Duration::from_millis(10);

fn uid(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

#[test]
fn free_fall_vacuum_and_air_drag_match_analytical_earth_physics() {
    let default_world = World3D::default();
    assert!((default_world.gravity() - EARTH_GRAVITY).abs() < 1e-6);
    assert!((default_world.air_density() - AIR_DENSITY_SEA_LEVEL).abs() < 1e-6);

    // 1. Vacuum free fall over 2.0 s from y = 100 m: y(t) = y0 - 0.5*g*t^2, v(t) = -g*t.
    let mut vacuum = World3D::default().with_air_density(0.0).unwrap();
    let ball = uid(1);
    vacuum
        .insert(
            ball,
            Body3D::dynamic_box([0.0, 100.0, 0.0], [0.25, 0.25, 0.25])
                .with_shape(ColliderShape3D::Sphere)
                .with_mass_kg(10.0),
        )
        .unwrap();
    for _ in 0..200 {
        vacuum.step(DT, Move3D::default()).unwrap();
    }
    let b = vacuum.body(ball).unwrap();
    let expected_v = -EARTH_GRAVITY * 2.0;
    let expected_y = 100.0 - 0.5 * EARTH_GRAVITY * 4.0;
    assert!(
        (b.velocity[1] - expected_v).abs() < 1e-3,
        "vacuum velocity expected {expected_v}, got {}",
        b.velocity[1]
    );
    assert!(
        (b.position[1] - expected_y).abs() < 2e-3,
        "vacuum height expected {expected_y}, got {}",
        b.position[1]
    );

    // 2. Earth atmosphere quadratic air drag: light 0.5 kg vs dense 50 kg sphere (same r = 0.25 m).
    let mut air = World3D::default();
    let light = uid(2);
    let dense = uid(3);
    air.insert(
        light,
        Body3D::dynamic_box([-5.0, 5000.0, 0.0], [0.25, 0.25, 0.25])
            .with_shape(ColliderShape3D::Sphere)
            .with_mass_kg(0.5),
    )
    .unwrap();
    air.insert(
        dense,
        Body3D::dynamic_box([5.0, 5000.0, 0.0], [0.25, 0.25, 0.25])
            .with_shape(ColliderShape3D::Sphere)
            .with_mass_kg(50.0),
    )
    .unwrap();

    // Analytical v_t = sqrt(2 m g / (rho * Cd * A))
    let area = std::f32::consts::PI * 0.25 * 0.25;
    let cd = earth::CD_SPHERE;
    let vt_light = ((2.0 * 0.5 * EARTH_GRAVITY) / (AIR_DENSITY_SEA_LEVEL * cd * area)).sqrt();
    let vt_dense = ((2.0 * 50.0 * EARTH_GRAVITY) / (AIR_DENSITY_SEA_LEVEL * cd * area)).sqrt();

    // After 1.5 s (t = 1.5), verify light sphere matches v(t) = -v_t * tanh(g t / v_t).
    for _ in 0..150 {
        air.step(DT, Move3D::default()).unwrap();
    }
    let v_light_15 = -air.body(light).unwrap().velocity[1];
    let analytical_15 = vt_light * (EARTH_GRAVITY * 1.5 / vt_light).tanh();
    assert!(
        (v_light_15 - analytical_15).abs() < 0.05,
        "1.5s drag velocity expected {analytical_15:.4}, got {v_light_15:.4}"
    );

    // Continue until 25 s total: both converge near distinct terminal velocities (dense >> light).
    for _ in 0..2350 {
        air.step(DT, Move3D::default()).unwrap();
    }
    let v_light_term = -air.body(light).unwrap().velocity[1];
    let v_dense_term = -air.body(dense).unwrap().velocity[1];
    assert!(
        (v_light_term - vt_light).abs() < 0.05,
        "light terminal expected {vt_light:.3}, got {v_light_term:.3}"
    );
    assert!(
        (v_dense_term - vt_dense).abs() < 1.5,
        "dense terminal expected {vt_dense:.3}, got {v_dense_term:.3}"
    );
    assert!(v_dense_term > v_light_term * 8.0);
}

#[test]
fn elastic_unequal_mass_collision_conserves_momentum_and_energy() {
    let mut world = World3D::with_gravity(0.0)
        .unwrap()
        .with_air_density(0.0)
        .unwrap();
    let light = uid(1);
    let heavy = uid(2);

    let mut b_light = Body3D::dynamic_box([-2.0, 0.0, 0.0], [0.5, 0.5, 0.5])
        .with_shape(ColliderShape3D::Sphere)
        .with_mass_kg(1.0)
        .with_friction_coefficients(0.0, 0.0)
        .with_restitution(1.0)
        .with_restitution_threshold(0.0);
    b_light.velocity = [10.0, 0.0, 0.0];

    let b_heavy = Body3D::dynamic_box([0.0, 0.0, 0.0], [0.5, 0.5, 0.5])
        .with_shape(ColliderShape3D::Sphere)
        .with_mass_kg(100.0)
        .with_friction_coefficients(0.0, 0.0)
        .with_restitution(1.0)
        .with_restitution_threshold(0.0);

    world.insert(light, b_light).unwrap();
    world.insert(heavy, b_heavy).unwrap();

    // Advance past collision (~0.1 s -> run 0.35 s total).
    for _ in 0..35 {
        world.step(DT, Move3D::default()).unwrap();
    }

    let v1 = world.body(light).unwrap().velocity[0];
    let v2 = world.body(heavy).unwrap().velocity[0];
    let expected_v1 = (1.0 - 100.0) / 101.0 * 10.0;
    let expected_v2 = (2.0 * 1.0) / 101.0 * 10.0;

    assert!(
        (v1 - expected_v1).abs() < 0.05,
        "light sphere post-impact vx expected {expected_v1:.4}, got {v1:.4}"
    );
    assert!(
        (v2 - expected_v2).abs() < 0.02,
        "heavy sphere post-impact vx expected {expected_v2:.4}, got {v2:.4}"
    );

    let p_after = 1.0 * v1 + 100.0 * v2;
    let ke_before = 0.5 * 1.0 * 100.0;
    let ke_after = 0.5 * 1.0 * v1 * v1 + 0.5 * 100.0 * v2 * v2;
    assert!(
        (p_after - 10.0).abs() < 0.05,
        "momentum conserved: expected 10.0, got {p_after}"
    );
    assert!(
        (ke_after - ke_before).abs() < 0.6,
        "kinetic energy conserved: expected {ke_before}, got {ke_after}"
    );
}

#[test]
fn inclined_plane_coulomb_static_hold_and_kinetic_slide() {
    let angle_deg = 25.0_f32;
    let theta = angle_deg.to_radians();
    // Ramp rotated around Z by -25 deg slopes downward toward +X.
    let ramp_rot = Quat::from_rotation_z(-theta);
    let n_ramp = ramp_rot * Vec3::Y;

    let setup_ramp = |mu_s: f32, mu_k: f32| -> (World3D, Uuid) {
        let mut w = World3D::default().with_air_density(0.0).unwrap();
        let ramp = uid(1);
        let blk = uid(2);
        w.insert(
            ramp,
            Body3D::static_box([0.0, 0.0, 0.0], [15.0, 0.5, 4.0])
                .with_rotation(ramp_rot)
                .with_material(Material3D::CONCRETE),
        )
        .unwrap();
        let start_center = n_ramp * (0.5 + 0.35 + 1e-4);
        w.insert(
            blk,
            Body3D::dynamic_box(start_center.to_array(), [0.35, 0.35, 0.35])
                .with_rotation(ramp_rot)
                .with_mass_kg(10.0)
                .with_friction_coefficients(mu_s, mu_k)
                .with_restitution(0.0),
        )
        .unwrap();
        (w, blk)
    };

    // Case A: tan(25 deg) ~= 0.4663 < mu_s = 0.60 -> static friction must hold block still.
    let (mut hold_world, hold_id) = setup_ramp(0.60, 0.50);
    let pos0 = Vec3::from(hold_world.body(hold_id).unwrap().position);
    for _ in 0..150 {
        hold_world.step(DT, Move3D::default()).unwrap();
    }
    let pos1 = Vec3::from(hold_world.body(hold_id).unwrap().position);
    let speed1 = Vec3::from(hold_world.body(hold_id).unwrap().velocity).length();
    assert!(
        (pos1 - pos0).length() < 0.015,
        "block below critical angle must not slide: delta={}",
        (pos1 - pos0).length()
    );
    assert!(
        speed1 < 0.02,
        "idle block speed must stay near zero: {speed1}"
    );

    // Case B: mu_s = 0.30 < tan(25 deg), mu_k = 0.20 -> must slide with a = g*(sin - mu_k*cos).
    let (mut slide_world, slide_id) = setup_ramp(0.30, 0.20);
    let slope_dir = Vec3::new(theta.cos(), -theta.sin(), 0.0);
    let s0 = Vec3::from(slide_world.body(slide_id).unwrap().position);
    for _ in 0..100 {
        slide_world.step(DT, Move3D::default()).unwrap();
    }
    let b_end = slide_world.body(slide_id).unwrap();
    let v_down = Vec3::from(b_end.velocity).dot(slope_dir);
    let d_down = (Vec3::from(b_end.position) - s0).dot(slope_dir);
    let expected_accel = EARTH_GRAVITY * (theta.sin() - 0.20 * theta.cos());
    let expected_v = expected_accel * 1.0;
    let expected_d = 0.5 * expected_accel * 1.0 * 1.0;

    assert!(
        (v_down - expected_v).abs() < 0.25,
        "slide speed expected {expected_v:.3}, got {v_down:.3}"
    );
    assert!(
        (d_down - expected_d).abs() < 0.15,
        "slide dist expected {expected_d:.3}, got {d_down:.3}"
    );
}

#[test]
fn rolling_sphere_torque_and_off_center_box_tipping() {
    // 1. Sliding sphere spins up to pure rolling: v' = (5/7)*v0, omega_z' = -v'/r.
    let mut roll_world = World3D::default().with_air_density(0.0).unwrap();
    let floor = uid(1);
    let sphere = uid(2);
    roll_world
        .insert(
            floor,
            Body3D::static_box([0.0, -0.5, 0.0], [100.0, 0.5, 10.0]),
        )
        .unwrap();
    let mut sp = Body3D::dynamic_box([0.0, 0.5, 0.0], [0.5, 0.5, 0.5])
        .with_shape(ColliderShape3D::Sphere)
        .with_material(Material3D::RUBBER)
        .with_restitution(0.0);
    sp.velocity = [7.0, 0.0, 0.0];
    roll_world.insert(sphere, sp).unwrap();

    for _ in 0..120 {
        roll_world.step(DT, Move3D::default()).unwrap();
    }
    let sp_end = roll_world.body(sphere).unwrap();
    assert!(
        (sp_end.velocity[0] - 5.0).abs() < 0.15,
        "pure rolling speed expected 5.0 (5/7 * 7.0), got {}",
        sp_end.velocity[0]
    );
    assert!(
        (sp_end.angular_velocity[2] - (-10.0)).abs() < 0.35,
        "pure rolling omega_z expected -10.0 (-v/r), got {}",
        sp_end.angular_velocity[2]
    );

    // 2. Box overhanging ledge tips over via 6-DOF contact lever torque.
    let mut tip_world = World3D::default();
    let table = uid(10);
    let crate_id = uid(11);
    tip_world
        .insert(
            table,
            Body3D::static_box([-5.0, -2.5, 0.0], [5.0, 2.5, 5.0]),
        )
        .unwrap();
    // Table right edge is at x = 0.0, y_top = 0.0.
    // Box center at x = +0.22, half_x = 0.5 -> spans [-0.28, +0.72], COM beyond ledge!
    tip_world
        .insert(
            crate_id,
            Body3D::dynamic_box([0.22, 0.5, 0.0], [0.5, 0.5, 0.5])
                .with_friction_coefficients(0.8, 0.7)
                .with_restitution(0.0),
        )
        .unwrap();

    for _ in 0..100 {
        tip_world.step(DT, Move3D::default()).unwrap();
    }
    let tipped = tip_world.body(crate_id).unwrap();
    let tilt_angle = tipped.rotation.angle_between(Quat::IDENTITY).to_degrees();
    assert!(
        tilt_angle > 20.0 && tipped.position[1] < 0.3,
        "overhanging box must tip off ledge: angle={tilt_angle:.1}deg pos={:?}",
        tipped.position
    );
}

#[test]
fn five_box_stack_stable_for_400_ticks() {
    let mut world = World3D::default();
    let floor = uid(1);
    world
        .insert(
            floor,
            Body3D::static_box([0.0, -0.5, 0.0], [20.0, 0.5, 20.0]),
        )
        .unwrap();

    for i in 0..5_u128 {
        let y = 0.5 + i as f32;
        world
            .insert(
                uid(10 + i),
                Body3D::dynamic_box([0.0, y, 0.0], [0.5, 0.5, 0.5]).with_restitution(0.0),
            )
            .unwrap();
    }

    for _ in 0..400 {
        world.step(DT, Move3D::default()).unwrap();
    }

    for i in 0..5_u128 {
        let b = world.body(uid(10 + i)).unwrap();
        let expected_y = 0.5 + i as f32;
        assert!(
            (b.position[1] - expected_y).abs() < 0.02,
            "stack box {i} drifted/sank: expected y={expected_y}, got {}",
            b.position[1]
        );
        assert!(
            b.position[0].abs() < 0.02 && b.position[2].abs() < 0.02,
            "stack box {i} toppled laterally: {:?}",
            b.position
        );
        assert!(
            Vec3::from(b.velocity).length() < 0.03,
            "stack box {i} jittering: vel={:?}",
            b.velocity
        );
    }
}

#[test]
fn high_speed_bullet_does_not_tunnel_through_thin_wall() {
    let mut world = World3D::with_gravity(0.0)
        .unwrap()
        .with_air_density(0.0)
        .unwrap();
    let wall = uid(1);
    let sphere = uid(2);
    let fast_box = uid(3);

    // Wall thickness = 0.05 m (half_x = 0.025) spanning x in [0.975, 1.025].
    world
        .insert(
            wall,
            Body3D::static_box([1.0, 2.0, 0.0], [0.025, 5.0, 10.0]),
        )
        .unwrap();

    // 100 m/s sphere -> 1.0 m per 10 ms tick (20x wall thickness).
    let mut b_sph = Body3D::dynamic_box([-0.5, 2.0, -1.5], [0.15, 0.15, 0.15])
        .with_shape(ColliderShape3D::Sphere)
        .with_restitution(0.4);
    b_sph.velocity = [100.0, 0.0, 0.0];
    world.insert(sphere, b_sph).unwrap();

    // 80 m/s box -> 0.8 m per 10 ms tick.
    let mut b_box = Body3D::dynamic_box([-0.5, 2.0, 1.5], [0.15, 0.15, 0.15]).with_restitution(0.0);
    b_box.velocity = [80.0, 0.0, 0.0];
    world.insert(fast_box, b_box).unwrap();

    for _ in 0..8 {
        world.step(DT, Move3D::default()).unwrap();
        let sx = world.body(sphere).unwrap().position[0];
        let bx = world.body(fast_box).unwrap().position[0];
        assert!(
            sx < 0.975,
            "100 m/s sphere tunneled across x=0.975 wall: sx={sx}"
        );
        assert!(
            bx < 0.975,
            "80 m/s box tunneled across x=0.975 wall: bx={bx}"
        );
    }
}

#[test]
fn moving_platform_preserves_jump_inertia_and_character_pushes_by_mass() {
    use luxury_scene::{Body3DDocument, Mover3DDocument, Scene3D};

    // 1. Platform momentum preserved on jump without directional input.
    let player_id = uid(1);
    let plat_id = uid(2);
    let mut plat =
        Body3DDocument::box_body(plat_id, "Train", [3.0, 0.25, 3.0], [0.0, 0.25, 0.0], false);
    plat.mover = Some(Mover3DDocument::Linear {
        delta: [40.0, 0.0, 0.0],
        speed: 4.0,
        ping_pong: false,
    });
    let scene = Scene3D {
        bodies: vec![
            Body3DDocument::box_body(player_id, "Player", [0.4, 0.9, 0.4], [0.0, 1.4, 0.0], true),
            plat,
        ],
        triggers: Vec::new(),
        character: player_id,
        speed: 5.0,
        gravity: EARTH_GRAVITY,
        camera: None,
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
    let mut pworld = World3D::from_scene(&scene).unwrap();
    for _ in 0..30 {
        pworld.step(DT, Move3D::default()).unwrap();
    }
    assert!(pworld.is_grounded());
    // Jump straight up with NO horizontal key held: must carry +4 m/s platform inertia!
    pworld
        .step(
            DT,
            Move3D {
                jump: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    let x_at_jump = pworld.body(player_id).unwrap().position[0];
    for _ in 0..25 {
        pworld.step(DT, Move3D::default()).unwrap();
    }
    let after_jump = pworld.body(player_id).unwrap();
    assert!(
        after_jump.velocity[0] > 3.5 && after_jump.position[0] > x_at_jump + 0.85,
        "airborne player must retain moving-platform inertia: vx={}, dx={}",
        after_jump.velocity[0],
        after_jump.position[0] - x_at_jump
    );

    // 2. Character (75 kg) pushes light 20 kg wooden crate easily, cannot move 5000 kg concrete slab.
    let mut push_light = World3D::default();
    push_light
        .insert(
            uid(10),
            Body3D::static_box([0.0, -0.5, 0.0], [50.0, 0.5, 50.0]),
        )
        .unwrap();
    push_light
        .insert(
            uid(11),
            Body3D::dynamic_box([0.0, 0.9, 0.0], [0.4, 0.9, 0.4]),
        )
        .unwrap();
    let light_crate = uid(12);
    push_light
        .insert(
            light_crate,
            Body3D::dynamic_box([1.8, 0.5, 0.0], [0.5, 0.5, 0.5]).with_mass_kg(20.0),
        )
        .unwrap();
    push_light.set_character(uid(11), 5.0).unwrap();

    for _ in 0..150 {
        push_light
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    let light_x = push_light.body(light_crate).unwrap().position[0];
    assert!(
        light_x > 3.2,
        "75 kg character must easily push 20 kg crate: x={light_x}"
    );

    let mut push_heavy = World3D::default();
    push_heavy
        .insert(
            uid(20),
            Body3D::static_box([0.0, -0.5, 0.0], [50.0, 0.5, 50.0]),
        )
        .unwrap();
    push_heavy
        .insert(
            uid(21),
            Body3D::dynamic_box([0.0, 0.9, 0.0], [0.4, 0.9, 0.4]),
        )
        .unwrap();
    let heavy_block = uid(22);
    push_heavy
        .insert(
            heavy_block,
            Body3D::dynamic_box([2.0, 0.8, 0.0], [0.8, 0.8, 0.8])
                .with_material(Material3D::CONCRETE)
                .with_mass_kg(5000.0),
        )
        .unwrap();
    push_heavy.set_character(uid(21), 5.0).unwrap();

    for _ in 0..150 {
        push_heavy
            .step(
                DT,
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
    }
    let heavy_x = push_heavy.body(heavy_block).unwrap().position[0];
    let char_after = push_heavy.body(uid(21)).unwrap().aabb;
    assert!(
        (heavy_x - 2.0).abs() < 0.02,
        "75 kg character must NOT push 5000 kg concrete block: moved to x={heavy_x}"
    );
    assert!(
        char_after.max[0] <= heavy_x - 0.8 + 1e-3,
        "character must stop outside heavy concrete block"
    );
}

#[test]
fn sprint_camera_direction_and_impact_events_work_with_si_physics() {
    let mut world = World3D::new();
    let floor = uid(101);
    let char_id = uid(102);
    let dropped = uid(103);
    world
        .insert(
            floor,
            Body3D::static_box([0.0, -0.5, 0.0], [30.0, 0.5, 30.0]),
        )
        .unwrap();
    world
        .insert(
            char_id,
            Body3D::dynamic_box([0.0, 0.9, 0.0], [0.4, 0.9, 0.4]),
        )
        .unwrap();
    world
        .insert(
            dropped,
            Body3D::dynamic_box([4.0, 3.0, 0.0], [0.5, 0.5, 0.5]),
        )
        .unwrap();
    world.set_character(char_id, 5.0).unwrap();

    // Let character settle on floor, and dropped crate fall onto floor to emit ContactEvent3D.
    let mut saw_crate_impact = false;
    for _ in 0..90 {
        world.step(DT, Move3D::default()).unwrap();
        if world
            .contact_events()
            .iter()
            .any(|e| (e.body_a == dropped || e.body_b == dropped) && e.impact_speed >= 3.0)
        {
            saw_crate_impact = true;
        }
    }
    assert!(
        saw_crate_impact,
        "dropped crate hitting floor must emit a physical ContactEvent3D"
    );

    // Sprint along a 45-degree diagonal camera vector using fixed-point `move_xz_milli`.
    let sprint_input = Move3D::with_world_dir([1.0, 1.0], true, false, false);
    for _ in 0..120 {
        world.step(DT, sprint_input).unwrap();
    }
    let char_body = world.body(char_id).unwrap();
    let speed = (char_body.velocity[0].powi(2) + char_body.velocity[2].powi(2)).sqrt();
    assert!(
        speed > 6.5 && (char_body.position[0] - char_body.position[2]).abs() < 1e-2,
        "sprint must exceed base 5.0 m/s along 45-degree XZ vector: speed={speed}, pos={:?}",
        char_body.position
    );

    // Jump and land on floor to verify character landing ContactEvent3D.
    world
        .step(
            DT,
            Move3D {
                jump: true,
                ..Move3D::default()
            },
        )
        .unwrap();
    let mut saw_char_land = false;
    for _ in 0..110 {
        world.step(DT, Move3D::default()).unwrap();
        if world.last_landing_impact_speed() > 3.0
            && world
                .contact_events()
                .iter()
                .any(|e| e.body_a == char_id && e.body_b == floor)
        {
            saw_char_land = true;
            break;
        }
    }
    assert!(
        saw_char_land,
        "character landing from jump must record landing speed and emit ContactEvent3D"
    );
}

#[test]
fn capsule_climbs_low_staircase_and_stops_at_high_curb() {
    let mut world = World3D::new();
    let floor = uid(110);
    let char_id = uid(111);
    world
        .insert(
            floor,
            Body3D::static_box([0.0, -0.5, 0.0], [30.0, 0.5, 30.0]),
        )
        .unwrap();
    let mut capsule = Body3D::dynamic_box([0.0, 1.0, 0.0], [0.65, 1.0, 0.65]);
    capsule.shape = luxury_scene::ColliderShape3D::Capsule;
    world.insert(char_id, capsule).unwrap();
    world.set_character(char_id, 4.8).unwrap();

    // 4 steps rising 0.28 m per step along +X.
    for i in 1..=4 {
        let top_y = (i as f32) * 0.28;
        world
            .insert(
                uid(111 + i),
                Body3D::static_box(
                    [1.2 + (i as f32) * 1.0, top_y * 0.5, 0.0],
                    [0.5, top_y * 0.5, 1.5],
                ),
            )
            .unwrap();
    }
    // Tall 0.70 m wall behind the stairs (> STEP_HEIGHT = 0.42 m) must block horizontal entry.
    world
        .insert(
            uid(120),
            Body3D::static_box([6.7, 1.12 + 0.35, 0.0], [0.5, 0.35, 1.5]),
        )
        .unwrap();

    let mut max_y = 0.0_f32;
    let mut max_x = 0.0_f32;
    for _ in 0..160 {
        world
            .step(
                Duration::from_millis(10),
                Move3D {
                    right: true,
                    ..Move3D::default()
                },
            )
            .unwrap();
        let pos = world.body(char_id).unwrap().position;
        max_y = max_y.max(pos[1]);
        max_x = max_x.max(pos[0]);
    }
    assert!(
        (1.95..=2.15).contains(&max_y),
        "capsule must climb 4x0.28 m stairs without climbing 0.70 m wall: max_y={max_y}"
    );
    assert!(
        max_x <= 5.60,
        "tall 0.70 m wall (> STEP_HEIGHT) must stop capsule cleanly: max_x={max_x}"
    );
}

#[test]
fn parallel_multi_island_bvh_stacks_and_collision_filter_sphere_cast() {
    let mut world = World3D::new();
    // Large floor plus 100 static boundary tiles (>128 total bodies) to engage DynamicBvh broadphase.
    world
        .insert(
            uid(1000),
            Body3D::static_box([0.0, -0.5, 0.0], [200.0, 0.5, 200.0]),
        )
        .unwrap();
    for t in 0..100u128 {
        world
            .insert(
                uid(1100 + t),
                Body3D::static_box([(t as f32) * 3.0 - 150.0, -2.0, -100.0], [1.0, 0.5, 1.0]),
            )
            .unwrap();
    }

    // 20 disjoint 2-box stacks (40 dynamic bodies) -> 20 parallel physics islands.
    let mut top_ids = Vec::new();
    for s in 0..20u128 {
        let x = (s as f32) * 4.0 - 40.0;
        let b0 = uid(2000 + s * 2);
        let b1 = uid(2001 + s * 2);
        world
            .insert(b0, Body3D::dynamic_box([x, 0.55, 0.0], [0.45, 0.45, 0.45]))
            .unwrap();
        world
            .insert(b1, Body3D::dynamic_box([x, 1.50, 0.0], [0.45, 0.45, 0.45]))
            .unwrap();
        top_ids.push(b1);
    }

    // Filtered ghost body on LAYER_DEBRIS; projectile cast filtering only LAYER_WORLD ignores it.
    let ghost = uid(3000);
    world
        .insert(
            ghost,
            Body3D::static_box([0.0, 1.0, 10.0], [0.5, 0.5, 0.5]).with_collision_filter(
                super::CollisionFilter {
                    layer: super::CollisionFilter::LAYER_DEBRIS,
                    mask: super::CollisionFilter::LAYER_DEBRIS,
                },
            ),
        )
        .unwrap();
    let solid = uid(3001);
    world
        .insert(
            solid,
            Body3D::static_box([0.0, 1.0, 15.0], [0.5, 0.5, 0.5]).with_collision_filter(
                super::CollisionFilter {
                    layer: super::CollisionFilter::LAYER_WORLD,
                    mask: u32::MAX,
                },
            ),
        )
        .unwrap();

    for _ in 0..120 {
        world.step(DT, Move3D::default()).unwrap();
    }

    for (idx, id) in top_ids.into_iter().enumerate() {
        let b = world.body(id).unwrap();
        assert!(
            (b.position[1] - 1.35).abs() < 0.06,
            "stack {idx} top box must rest stably on lower box via parallel island PGS: y={}",
            b.position[1]
        );
    }

    let world_hit = world
        .sphere_cast(
            [0.0, 1.0, 5.0],
            [0.0, 0.0, 1.0],
            0.25,
            25.0,
            super::CollisionFilter::LAYER_WORLD,
            None,
        )
        .expect("sphere_cast must skip LAYER_DEBRIS ghost and hit LAYER_WORLD solid");
    assert_eq!(world_hit.body_id, solid);
    assert!((world_hit.distance - 9.25).abs() < 0.05);
}
