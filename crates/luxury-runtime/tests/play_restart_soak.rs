//! Regression test: `PlaySession3D` 20x consecutive start/stop/restart cycles
//! confirming stable body counts, particle resets, initial pose, and zero panics.

use luxury_runtime::{
    Move3D,
    play3d::{PlaySession3D, STEP},
};
use luxury_scene::load_project;
use std::path::Path;

#[test]
fn play_session_3d_survives_20_consecutive_restarts_without_drift_or_leaks() {
    let project_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/polygon3d-project");
    let loaded = load_project(&project_path).expect("load polygon3d-project");
    let scene3d = loaded
        .scene
        .scene3d
        .as_ref()
        .expect("polygon3d-project must contain scene3d");

    let baseline_session = PlaySession3D::new(scene3d).expect("initial session");
    let baseline_bodies = baseline_session.world().bodies().count();
    let baseline_triggers = baseline_session.world().triggers().count();
    let baseline_char_pos = baseline_session
        .world()
        .body(scene3d.character)
        .expect("character body")
        .position;
    let baseline_meshes = baseline_session
        .frame(&loaded.models, 16.0 / 9.0)
        .expect("baseline frame")
        .meshes
        .len();
    drop(baseline_session);

    // 20x full create -> simulate -> drop cycles (start/stop).
    for cycle in 0..20 {
        let mut session = PlaySession3D::new(scene3d).expect("spawn session");
        for step in 0..15 {
            let input = Move3D {
                forward: step % 2 == 0,
                right: cycle % 2 == 1 && step < 5,
                jump: step == 3,
                ..Move3D::default()
            };
            session
                .advance(STEP, input)
                .expect("advance session during start/stop cycle");
        }
        assert_eq!(session.world().bodies().count(), baseline_bodies);
        assert_eq!(session.world().triggers().count(), baseline_triggers);

        // Also exercise in-place restart on every cycle before dropping.
        session.restart().expect("restart session");
        assert_eq!(session.world().bodies().count(), baseline_bodies);
        assert_eq!(session.world().triggers().count(), baseline_triggers);
        let reset_pos = session
            .world()
            .body(scene3d.character)
            .expect("character after restart")
            .position;
        for axis in 0..3 {
            assert!(
                (reset_pos[axis] - baseline_char_pos[axis]).abs() < 1e-4,
                "cycle={cycle} axis={axis} pos drift: {reset_pos:?} vs {baseline_char_pos:?}"
            );
        }
        let frame = session
            .frame(&loaded.models, 16.0 / 9.0)
            .expect("frame after restart");
        assert_eq!(frame.meshes.len(), baseline_meshes);
        assert_eq!(frame.particles.len(), 0);
    }
}
