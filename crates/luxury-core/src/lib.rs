//! Headless timing, work-stealing DAG scheduling, and data-oriented memory
//! primitives. No window, GPU, ECS or MCP dependency.
pub mod crash;
pub mod jobs;
pub mod memory;
pub mod profiler;
pub mod stats;
pub mod task_graph;
pub use crash::{
    CrashContext, CrashEventRing, format_crash_report, redact_pii, write_crash_minidump,
};
pub use jobs::{JobPool, TaskHandle, parallel_scope_map};
pub use memory::{ByteArena, ScratchGuard, ScratchPool, SlotArena, SlotHandle};
pub use profiler::{
    MAX_MEMORY_SNAPSHOTS, MAX_PROFILE_SPANS, MemorySnapshot, ProfileCategory, ProfileSpan,
    ProfilerTimeline,
};
pub use stats::FrameStats;
pub use task_graph::{
    CompiledTaskGraph, ResourceAccess, ResourceId, TaskGraph, TaskGraphError, TaskGraphReport,
    TaskNodeId, TaskProfileSample,
};

use std::num::NonZeroU32;
use std::time::Duration;

/// Work to perform this frame. The caller owns and advances the simulation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepPlan {
    pub steps: u32,
    /// Presentation interpolation factor in [0, 1).
    pub alpha: f64,
    /// Time deliberately discarded by the input clamp and catch-up limit.
    pub dropped: Duration,
}

/// A bounded fixed-timestep accumulator; not a deterministic physics engine.
#[derive(Debug)]
pub struct FixedClock {
    step: Duration,
    max_frame: Duration,
    max_steps: NonZeroU32,
    remainder: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidClockConfig;

impl std::fmt::Display for InvalidClockConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("step must be nonzero and max_frame must be at least one step")
    }
}

impl std::error::Error for InvalidClockConfig {}

impl FixedClock {
    pub fn new(
        step: Duration,
        max_frame: Duration,
        max_steps: NonZeroU32,
    ) -> Result<Self, InvalidClockConfig> {
        if step.is_zero() || max_frame < step {
            return Err(InvalidClockConfig);
        }
        Ok(Self {
            step,
            max_frame,
            max_steps,
            remainder: Duration::ZERO,
        })
    }

    pub fn step(&self) -> Duration {
        self.step
    }

    /// Reset on pause/resume to avoid carrying wall-clock debt into gameplay.
    pub fn reset(&mut self) {
        self.remainder = Duration::ZERO;
    }

    pub fn advance(&mut self, elapsed: Duration) -> StepPlan {
        let accepted = elapsed.min(self.max_frame);
        // u128 nanoseconds can hold the sum of two maximum Durations.
        let total = self.remainder.as_nanos() + accepted.as_nanos();
        let step = self.step.as_nanos();
        let available = total / step;
        let steps = available.min(u128::from(self.max_steps.get())) as u32;
        self.remainder = from_nanos(total % step);
        let discarded =
            elapsed.as_nanos() - accepted.as_nanos() + (available - u128::from(steps)) * step;
        StepPlan {
            steps,
            // Very large durations can round a ratio below one up to 1.0.
            alpha: (self.remainder.as_secs_f64() / self.step.as_secs_f64())
                .min(1.0 - f64::EPSILON / 2.0),
            dropped: from_nanos(discarded),
        }
    }
}

// All callers pass either a remainder < step or discarded time <= elapsed.
fn from_nanos(nanos: u128) -> Duration {
    Duration::new(
        (nanos / 1_000_000_000) as u64,
        (nanos % 1_000_000_000) as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> FixedClock {
        FixedClock::new(
            Duration::from_millis(10),
            Duration::from_millis(100),
            NonZeroU32::new(4).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn rejects_invalid_config() {
        let cap = NonZeroU32::new(1).unwrap();
        assert!(FixedClock::new(Duration::ZERO, Duration::from_secs(1), cap).is_err());
        assert!(FixedClock::new(Duration::from_secs(2), Duration::from_secs(1), cap).is_err());
    }

    #[test]
    fn accumulates_fraction_and_exact_step() {
        let mut c = clock();
        assert_eq!(c.advance(Duration::ZERO).steps, 0);
        let partial = c.advance(Duration::from_millis(6));
        assert_eq!(partial.steps, 0);
        assert!((partial.alpha - 0.6).abs() < 1e-12);
        assert_eq!(
            c.advance(Duration::from_millis(4)),
            StepPlan {
                steps: 1,
                alpha: 0.0,
                dropped: Duration::ZERO,
            }
        );
    }

    #[test]
    fn bounds_catchup_and_reports_all_lost_time() {
        let mut c = clock();
        c.advance(Duration::from_millis(7));
        let result = c.advance(Duration::from_millis(257));
        assert_eq!(result.steps, 4);
        assert_eq!(result.dropped, Duration::from_millis(217));
        assert!((result.alpha - 0.7).abs() < 1e-12);
        assert_eq!(c.advance(Duration::ZERO).steps, 0);
    }

    #[test]
    fn reset_discards_pause_debt() {
        let mut c = clock();
        c.advance(Duration::from_millis(9));
        c.reset();
        assert_eq!(c.advance(Duration::from_millis(1)).steps, 0);
    }

    #[test]
    fn duration_extremes_do_not_overflow() {
        let mut c =
            FixedClock::new(Duration::MAX, Duration::MAX, NonZeroU32::new(1).unwrap()).unwrap();
        c.advance(Duration::MAX - Duration::from_nanos(1));
        let extreme = c.advance(Duration::MAX);
        assert_eq!(extreme.steps, 1);
        assert!((0.0..1.0).contains(&extreme.alpha));
        let mut small = clock();
        let result = small.advance(Duration::MAX);
        assert_eq!(result.steps, 4);
        assert_eq!(result.dropped, Duration::MAX - Duration::from_millis(40));
    }

    #[test]
    fn elapsed_time_is_accounted_for_over_many_frames() {
        let mut c = clock();
        let mut total = Duration::ZERO;
        let mut simulated = Duration::ZERO;
        let mut dropped = Duration::ZERO;
        for i in 0..2000 {
            let elapsed = Duration::from_micros((i * 7919) % 300_000);
            total += elapsed;
            let result = c.advance(elapsed);
            simulated += c.step() * result.steps;
            dropped += result.dropped;
            assert!(result.steps <= 4);
            assert!((0.0..1.0).contains(&result.alpha));
            assert_eq!(total, simulated + dropped + c.remainder);
        }
    }
}
