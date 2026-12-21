//! MCP 2.0 Scene Budget Auditing, Terrain Height Sampling & AI Playtest Waypoint Bot (Phase 9.4).

use luxury_scene::{Body3DDocument, Scene3D, TerrainDocument};

#[derive(Debug, Clone, PartialEq)]
pub struct SceneBudgetAudit {
    pub body_count: usize,
    pub dynamic_count: usize,
    pub light_count: usize,
    pub has_terrain: bool,
    pub water_count: usize,
    pub warnings: Vec<String>,
    pub passed: bool,
}

/// Audits a [`Scene3D`] against production runtime budgets (bodies, dynamic count, lights, bounds).
pub fn audit_scene_budgets(scene: &Scene3D) -> SceneBudgetAudit {
    let body_count = scene.bodies.len();
    let dynamic_count = scene.bodies.iter().filter(|b| b.dynamic).count();
    let light_count = scene.lights.len();
    let has_terrain = scene.terrain.is_some();
    let water_count = scene.waters.len();
    let mut warnings = Vec::new();

    if body_count > 10_000 {
        warnings.push(format!("High body count ({body_count} > 10_000)"));
    }
    if dynamic_count > 1_024 {
        warnings.push(format!("High dynamic body count ({dynamic_count} > 1_024)"));
    }
    if light_count > 64 {
        warnings.push(format!(
            "Scene light count exceeds budget ({light_count} > 64)"
        ));
    }
    if scene.light.is_none() && light_count == 0 {
        warnings.push("Scene has no directional sun or local lights".to_owned());
    }
    for b in &scene.bodies {
        if b.half_extents.iter().any(|&v| !v.is_finite() || v <= 0.0) {
            warnings.push(format!("Body '{}' has degenerate half_extents", b.name));
        }
    }

    SceneBudgetAudit {
        body_count,
        dynamic_count,
        light_count,
        has_terrain,
        water_count,
        passed: warnings.is_empty(),
        warnings,
    }
}

/// Samples bilinear terrain height in meters at world `(world_x, world_z)` if inside terrain bounds.
pub fn sample_terrain_height(terrain: &TerrainDocument, world_x: f32, world_z: f32) -> Option<f32> {
    let w = terrain.grid_width as usize;
    let d = terrain.grid_depth as usize;
    if w < 2 || d < 2 || terrain.heights_u16.len() < w * d {
        return None;
    }
    let min_x = terrain.origin[0];
    let min_z = terrain.origin[2];
    let u = (world_x - min_x) / terrain.cell_size_m.max(1e-3);
    let v = (world_z - min_z) / terrain.cell_size_m.max(1e-3);
    if u < 0.0 || v < 0.0 || u > ((w - 1) as f32) || v > ((d - 1) as f32) {
        return None;
    }
    let x0 = (u.floor() as usize).min(w - 2);
    let z0 = (v.floor() as usize).min(d - 2);
    let fx = u - (x0 as f32);
    let fz = v - (z0 as f32);
    let to_m = |h: u16| (f32::from(h) / 65_535.0) * terrain.height_scale_m;
    let h00 = to_m(terrain.heights_u16[z0 * w + x0]);
    let h10 = to_m(terrain.heights_u16[z0 * w + x0 + 1]);
    let h01 = to_m(terrain.heights_u16[(z0 + 1) * w + x0]);
    let h11 = to_m(terrain.heights_u16[(z0 + 1) * w + x0 + 1]);
    let hx0 = h00 + (h10 - h00) * fx;
    let hx1 = h01 + (h11 - h01) * fx;
    Some(hx0 + (hx1 - hx0) * fz + terrain.origin[1])
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiPlaytestReport {
    pub waypoints_tested: usize,
    pub reachable_count: usize,
    pub stuck_locations: Vec<[f32; 3]>,
}

fn body_blocks_capsule(body: &Body3DDocument, p: [f32; 3], char_r: f32) -> bool {
    if !body.active || body.dynamic {
        return false;
    }
    let min_x = body.center[0] - body.half_extents[0];
    let min_y = body.center[1] - body.half_extents[1];
    let min_z = body.center[2] - body.half_extents[2];
    let max_x = body.center[0] + body.half_extents[0];
    let max_y = body.center[1] + body.half_extents[1];
    let max_z = body.center[2] + body.half_extents[2];
    // Walkable top ground surface below character center is fine; reject embedding inside body volume.
    p[0] + char_r > min_x + 0.05
        && p[0] - char_r < max_x - 0.05
        && p[2] + char_r > min_z + 0.05
        && p[2] - char_r < max_z - 0.05
        && p[1] + 1.5 > min_y + 0.1
        && p[1] + 0.2 < max_y - 0.1
}

/// Simulates an automated AI Playtest Bot verifying waypoints aren't embedded inside static geometry.
pub fn audit_playtest_waypoints(scene: &Scene3D, waypoints: &[[f32; 3]]) -> AiPlaytestReport {
    let mut stuck = Vec::new();
    for &wp in waypoints {
        if scene
            .bodies
            .iter()
            .any(|b| body_blocks_capsule(b, wp, 0.35))
        {
            stuck.push(wp);
        }
    }
    let reachable_count = waypoints.len().saturating_sub(stuck.len());
    AiPlaytestReport {
        waypoints_tested: waypoints.len(),
        reachable_count,
        stuck_locations: stuck,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxury_scene::{ColliderShape3D, LightDocument, TerrainLayerMaterial, Uuid};

    #[test]
    fn mcp_audit_validates_scene_budgets_terrain_height_and_playtest_stuck_detection() {
        let wall_id = Uuid::from_u128(1);
        let wall = Body3DDocument {
            id: wall_id,
            name: "BlockingWall".into(),
            half_extents: [2.0, 2.0, 2.0],
            center: [10.0, 1.0, 0.0],
            dynamic: false,
            asset: None,
            rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            shape: ColliderShape3D::Box,
            active: true,
            tags: vec![],
            mover: None,
            material: None,
            mass_kg: None,
            restitution: None,
            friction: None,
        };
        let scene = Scene3D {
            character: wall_id,
            speed: 5.0,
            gravity: 9.80665,
            camera: None,
            light: Some(LightDocument {
                direction: [0.3, 0.9, 0.3],
            }),
            bodies: vec![wall],
            triggers: vec![],
            lights: vec![],
            atmosphere: None,
            audio_emitters: vec![],
            particle_emitters: vec![],
            air_density: None,
            world_origin: None,
            terrain: Some(TerrainDocument {
                id: Uuid::from_u128(2),
                name: "TestTerrain".into(),
                origin: [0.0, 0.0, 0.0],
                grid_width: 3,
                grid_depth: 3,
                cell_size_m: 10.0,
                height_scale_m: 65.535,
                heights_u16: vec![0, 2_000, 4_000, 0, 2_000, 4_000, 0, 2_000, 4_000],
                splat_weights: vec![[255, 0, 0, 0, 0, 0, 0, 0]; 9],
                hole_mask: vec![],
                layers: vec![TerrainLayerMaterial {
                    name: "Grass".into(),
                    albedo: [0.2, 0.5, 0.2],
                    roughness: 0.85,
                    metallic: 0.0,
                    uv_scale: 1.0,
                    height_contrast: 1.0,
                    slope_rock_weight: 0.0,
                }],
            }),
            waters: vec![],
        };

        let audit = audit_scene_budgets(&scene);
        assert!(audit.passed);
        assert!(audit.has_terrain);

        let h = sample_terrain_height(scene.terrain.as_ref().unwrap(), 5.0, 5.0).unwrap();
        assert!((h - 1.0).abs() < 1e-3);

        let report = audit_playtest_waypoints(&scene, &[[0.0, 0.0, 0.0], [10.0, 0.5, 0.0]]);
        assert_eq!(report.waypoints_tested, 2);
        assert_eq!(report.reachable_count, 1);
        assert_eq!(report.stuck_locations, vec![[10.0, 0.5, 0.0]]);
    }
}
