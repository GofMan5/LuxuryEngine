//! External Game SDK template demonstrating how a standalone 3D game drives
//! `luxury-scene` + `luxury-runtime` using [`GameHooks3D`] and fixed-step simulation.
use luxury_runtime::{
    Move3D, TriggerEvent3D, TriggerEventKind3D, World3D,
    play3d::{GameHooks3D, PlaySession3D, STEP},
};
use luxury_scene::load_project;
use std::{path::PathBuf, time::Duration};

/// Example gameplay state machine plugged into [`PlaySession3D::advance_with_hooks`].
#[derive(Debug, Default)]
struct TemplateGameHooks {
    ticks: u64,
    elapsed_secs: f32,
    zones_entered: u32,
    interactions: u32,
    restarts: u32,
}

impl GameHooks3D for TemplateGameHooks {
    fn on_trigger(&mut self, _world: &mut World3D, event: TriggerEvent3D) {
        match event.event {
            TriggerEventKind3D::OnEnter => self.zones_entered += 1,
            TriggerEventKind3D::OnInteract => self.interactions += 1,
            TriggerEventKind3D::OnStay | TriggerEventKind3D::OnExit => {}
        }
    }

    fn on_tick(&mut self, world: &mut World3D, _events: &[TriggerEvent3D], dt_secs: f32) {
        self.ticks += 1;
        self.elapsed_secs += dt_secs;
        let _active_movers = world.bodies_with_tag("mover").len();
    }

    fn on_restart(&mut self, _world: &mut World3D) {
        self.ticks = 0;
        self.elapsed_secs = 0.0;
        self.zones_entered = 0;
        self.interactions = 0;
        self.restarts += 1;
    }
}

fn run_sdk_simulation(
    project_dir: &std::path::Path,
    ticks: u32,
) -> Result<TemplateGameHooks, String> {
    let loaded = load_project(project_dir).map_err(|e| format!("project load failed: {e}"))?;
    let scene3d = loaded
        .scene
        .scene3d
        .as_ref()
        .ok_or_else(|| "project has no 3D scene".to_owned())?;

    let mut session =
        PlaySession3D::new(scene3d).map_err(|e| format!("play session init failed: {e}"))?;
    let mut hooks = TemplateGameHooks::default();

    for step in 0..ticks {
        let input = Move3D {
            forward: step < 40,
            jump: step == 10,
            interact: step == 45,
            ..Move3D::default()
        };
        session
            .advance_with_hooks(STEP, input, &mut hooks)
            .map_err(|e| format!("simulation step failed: {e}"))?;
    }

    let frame = session
        .frame(&loaded.models, 16.0 / 9.0)
        .map_err(|e| format!("frame build failed: {e}"))?;
    assert!(!frame.meshes.is_empty(), "expected 3D meshes in frame");
    Ok(hooks)
}

#[cfg_attr(test, allow(dead_code))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("samples/polygon3d-project"));
    let hooks = run_sdk_simulation(&root, 60)?;
    let _elapsed = Duration::from_secs_f32(hooks.elapsed_secs);
    println!(
        "game-sdk-template ok: ticks={} elapsed={:.2}s zones={} interactions={}",
        hooks.ticks, hooks.elapsed_secs, hooks.zones_entered, hooks.interactions
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_template_drives_hooks_and_simulates_polygon3d() {
        let project =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/polygon3d-project");
        let mut hooks = run_sdk_simulation(&project, 60).expect("simulate polygon3d via SDK");
        assert_eq!(hooks.ticks, 60);
        assert!(hooks.elapsed_secs > 0.5);

        let loaded = load_project(&project).unwrap();
        let mut session = PlaySession3D::new(loaded.scene.scene3d.as_ref().unwrap()).unwrap();
        session.restart_with_hooks(&mut hooks).unwrap();
        assert_eq!(hooks.restarts, 1);
        assert_eq!(hooks.ticks, 0);
    }
}
