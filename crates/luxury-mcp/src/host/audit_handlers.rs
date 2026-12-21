use super::*;
use crate::audit::{audit_playtest_waypoints, audit_scene_budgets, sample_terrain_height};
use crate::tools::{PlaytestAuditArgs, SceneAuditArgs, TerrainSampleHeightArgs};
use crate::wire::ErrorCode;

const MAX_COORD_M: f32 = 1_000_000.0;

#[derive(Serialize)]
struct SceneAuditData {
    revision: String,
    body_count: usize,
    dynamic_count: usize,
    light_count: usize,
    has_terrain: bool,
    water_count: usize,
    passed: bool,
    warnings: Vec<String>,
}

#[derive(Serialize)]
struct TerrainSampleHeightData {
    revision: String,
    has_terrain: bool,
    height_m: Option<f32>,
}

#[derive(Serialize)]
struct PlaytestAuditData {
    revision: String,
    waypoints_tested: usize,
    reachable_count: usize,
    stuck_locations: Vec<[f32; 3]>,
}

impl McpHost {
    pub(super) fn scene_audit(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.scene_audit_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn scene_audit_inner(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<SceneAuditData, ToolError> {
        let args = wire::decode::<SceneAuditArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        let gateway = self.gateway()?;
        let revision = gateway.revision().to_string();
        let scene3d =
            gateway.scene().scene3d.as_ref().ok_or_else(|| {
                ToolError::new(ErrorCode::Unsupported, "scene has no scene3d world")
            })?;
        let audit = audit_scene_budgets(scene3d);
        Ok(SceneAuditData {
            revision,
            body_count: audit.body_count,
            dynamic_count: audit.dynamic_count,
            light_count: audit.light_count,
            has_terrain: audit.has_terrain,
            water_count: audit.water_count,
            passed: audit.passed,
            warnings: audit.warnings,
        })
    }

    pub(super) fn terrain_sample_height(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.terrain_sample_height_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn terrain_sample_height_inner(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<TerrainSampleHeightData, ToolError> {
        let args = wire::decode::<TerrainSampleHeightArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        if !args.x.is_finite()
            || !args.z.is_finite()
            || args.x.abs() > MAX_COORD_M
            || args.z.abs() > MAX_COORD_M
        {
            return Err(ToolError::validation(
                "x and z must be finite coordinates in [-1000000, 1000000]",
            ));
        }
        let gateway = self.gateway()?;
        let revision = gateway.revision().to_string();
        let scene3d =
            gateway.scene().scene3d.as_ref().ok_or_else(|| {
                ToolError::new(ErrorCode::Unsupported, "scene has no scene3d world")
            })?;
        let height_m = scene3d
            .terrain
            .as_ref()
            .and_then(|t| sample_terrain_height(t, args.x, args.z));
        Ok(TerrainSampleHeightData {
            revision,
            has_terrain: scene3d.terrain.is_some(),
            height_m,
        })
    }

    pub(super) fn playtest_audit(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.playtest_audit_inner(arguments) {
            Ok(data) => wire::success(self.session_id, &data),
            Err(error) => wire::failure(self.session_id, &error),
        }
    }

    fn playtest_audit_inner(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<PlaytestAuditData, ToolError> {
        let args = wire::decode::<PlaytestAuditArgs>(arguments)?;
        self.check_scope(&args.session_id, &args.scene_id)?;
        if args.waypoints.is_empty() || args.waypoints.len() > 64 {
            return Err(ToolError::validation(
                "waypoints must contain 1..=64 positions",
            ));
        }
        for wp in &args.waypoints {
            if wp.iter().any(|&v| !v.is_finite() || v.abs() > MAX_COORD_M) {
                return Err(ToolError::validation(
                    "waypoint coordinates must be finite in [-1000000, 1000000]",
                ));
            }
        }
        let gateway = self.gateway()?;
        let revision = gateway.revision().to_string();
        let scene3d =
            gateway.scene().scene3d.as_ref().ok_or_else(|| {
                ToolError::new(ErrorCode::Unsupported, "scene has no scene3d world")
            })?;
        let report = audit_playtest_waypoints(scene3d, &args.waypoints);
        Ok(PlaytestAuditData {
            revision,
            waypoints_tested: report.waypoints_tested,
            reachable_count: report.reachable_count,
            stuck_locations: report.stuck_locations,
        })
    }
}
