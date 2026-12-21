//! LuxuryEngine MCP adapter over the engine-owned authoring command gateway.
//!
//! The session gateway retains the project lock. Public stdio is read-only;
//! write-side adapter tests use explicit in-process grants. stdout is reserved
//! for MCP framing; diagnostics go to stderr.
//! Only MCP `2025-11-25` is accepted.
mod admission;
pub mod audit;
mod host;
mod jobs;
mod stdio;
mod tools;
mod wire;

pub use audit::{
    AiPlaytestReport, SceneBudgetAudit, audit_playtest_waypoints, audit_scene_budgets,
    sample_terrain_height,
};
pub use host::HostError;
pub use stdio::{McpWriteGrants, serve_stdio, serve_stdio_on_gateway, serve_stdio_with_grants};
