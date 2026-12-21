//! Frame-time summary statistics (`avg`, `min`, `max`, percentiles, `1%` / `0.1%` low).
use std::time::Duration;

/// Aggregated timing and throughput statistics over a sequence of frame samples.
///
/// `worst_1pct_ms` / `fps_1pct_low` average the slowest `ceil(1% * N)` frames
/// (never fewer than 1 frame), and `worst_0_1pct_ms` / `fps_0_1pct_low` do the
/// same for the slowest `ceil(0.1% * N)` frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameStats {
    pub frames: usize,
    pub total_ms: f64,
    pub min_ms: f64,
    pub max_ms: f64,
    pub avg_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub worst_1pct_ms: f64,
    pub worst_0_1pct_ms: f64,
    pub stddev_ms: f64,
    pub fps_avg: f64,
    pub fps_1pct_low: f64,
    pub fps_0_1pct_low: f64,
    pub fps_min: f64,
    pub fps_max: f64,
}

impl FrameStats {
    /// Computes statistics from frame durations in nanoseconds.
    /// Returns `None` if `samples_ns` is empty.
    pub fn from_nanos(samples_ns: &[u64]) -> Option<Self> {
        if samples_ns.is_empty() {
            return None;
        }
        let mut sorted_ms: Vec<f64> = samples_ns
            .iter()
            .map(|&ns| ns as f64 / 1_000_000.0)
            .collect();
        sorted_ms.sort_by(f64::total_cmp);

        let n = sorted_ms.len();
        let total_ms: f64 = sorted_ms.iter().sum();
        let avg_ms = total_ms / n as f64;
        let min_ms = sorted_ms[0];
        let max_ms = sorted_ms[n - 1];
        let p50_ms = percentile_sorted(&sorted_ms, 0.50);
        let p95_ms = percentile_sorted(&sorted_ms, 0.95);
        let p99_ms = percentile_sorted(&sorted_ms, 0.99);
        let worst_1pct_ms = worst_fraction_mean(&sorted_ms, 0.01);
        let worst_0_1pct_ms = worst_fraction_mean(&sorted_ms, 0.001);

        let variance = sorted_ms
            .iter()
            .map(|&ms| {
                let d = ms - avg_ms;
                d * d
            })
            .sum::<f64>()
            / n as f64;
        let stddev_ms = variance.sqrt();

        Some(Self {
            frames: n,
            total_ms,
            min_ms,
            max_ms,
            avg_ms,
            p50_ms,
            p95_ms,
            p99_ms,
            worst_1pct_ms,
            worst_0_1pct_ms,
            stddev_ms,
            fps_avg: ms_to_fps(avg_ms),
            fps_1pct_low: ms_to_fps(worst_1pct_ms),
            fps_0_1pct_low: ms_to_fps(worst_0_1pct_ms),
            fps_min: ms_to_fps(max_ms),
            fps_max: ms_to_fps(min_ms),
        })
    }

    /// Computes statistics from [`Duration`] samples. Returns `None` if empty.
    pub fn from_durations(samples: &[Duration]) -> Option<Self> {
        let nanos: Vec<u64> = samples
            .iter()
            .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
            .collect();
        Self::from_nanos(&nanos)
    }

    /// Formats the metrics as a JSON object without external serialization crates.
    pub fn to_json_object(&self) -> String {
        format!(
            concat!(
                "{{",
                "\"frames\":{},",
                "\"total_ms\":{:.4},",
                "\"min_ms\":{:.4},",
                "\"max_ms\":{:.4},",
                "\"avg_ms\":{:.4},",
                "\"p50_ms\":{:.4},",
                "\"p95_ms\":{:.4},",
                "\"p99_ms\":{:.4},",
                "\"worst_1pct_ms\":{:.4},",
                "\"worst_0_1pct_ms\":{:.4},",
                "\"stddev_ms\":{:.4},",
                "\"fps_avg\":{:.2},",
                "\"fps_1pct_low\":{:.2},",
                "\"fps_0_1pct_low\":{:.2},",
                "\"fps_min\":{:.2},",
                "\"fps_max\":{:.2}",
                "}}"
            ),
            self.frames,
            self.total_ms,
            self.min_ms,
            self.max_ms,
            self.avg_ms,
            self.p50_ms,
            self.p95_ms,
            self.p99_ms,
            self.worst_1pct_ms,
            self.worst_0_1pct_ms,
            self.stddev_ms,
            self.fps_avg,
            self.fps_1pct_low,
            self.fps_0_1pct_low,
            self.fps_min,
            self.fps_max,
        )
    }
}

fn percentile_sorted(sorted: &[f64], fraction: f64) -> f64 {
    let n = sorted.len();
    let rank = ((fraction * n as f64).ceil() as usize)
        .saturating_sub(1)
        .min(n - 1);
    sorted[rank]
}

fn worst_fraction_mean(sorted: &[f64], fraction: f64) -> f64 {
    let n = sorted.len();
    let count = ((n as f64 * fraction).ceil() as usize).clamp(1, n);
    let tail = &sorted[n - count..];
    tail.iter().sum::<f64>() / count as f64
}

fn ms_to_fps(ms: f64) -> f64 {
    if ms > 0.0 && ms.is_finite() {
        1000.0 / ms
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_samples_return_none() {
        assert!(FrameStats::from_nanos(&[]).is_none());
        assert!(FrameStats::from_durations(&[]).is_none());
    }

    #[test]
    fn single_frame_populates_all_fields_consistently() {
        let stats = FrameStats::from_durations(&[Duration::from_millis(10)]).unwrap();
        assert_eq!(stats.frames, 1);
        assert!((stats.avg_ms - 10.0).abs() < 1e-6);
        assert!((stats.min_ms - 10.0).abs() < 1e-6);
        assert!((stats.max_ms - 10.0).abs() < 1e-6);
        assert!((stats.worst_1pct_ms - 10.0).abs() < 1e-6);
        assert!((stats.fps_avg - 100.0).abs() < 1e-6);
        assert!((stats.fps_1pct_low - 100.0).abs() < 1e-6);
        assert_eq!(stats.stddev_ms, 0.0);
    }

    #[test]
    fn computes_avg_max_percentiles_and_one_percent_low_accurately() {
        // 200 frames: 196 frames at 10ms (100 FPS), 2 frames at 20ms, 2 slowest frames at 50ms.
        // Worst 1% (2 frames) = (50 + 50) / 2 = 50ms -> 20.0 FPS 1% low.
        let mut samples = vec![10_000_000u64; 196];
        samples.extend([20_000_000, 20_000_000, 50_000_000, 50_000_000]);
        let stats = FrameStats::from_nanos(&samples).unwrap();

        assert_eq!(stats.frames, 200);
        assert!((stats.min_ms - 10.0).abs() < 1e-6);
        assert!((stats.max_ms - 50.0).abs() < 1e-6);
        assert!((stats.avg_ms - 10.5).abs() < 1e-6);
        assert!((stats.p50_ms - 10.0).abs() < 1e-6);
        assert!((stats.p95_ms - 10.0).abs() < 1e-6);
        assert!((stats.p99_ms - 20.0).abs() < 1e-6);
        assert!((stats.worst_1pct_ms - 50.0).abs() < 1e-6);
        assert!((stats.worst_0_1pct_ms - 50.0).abs() < 1e-6);
        assert!((stats.fps_avg - (1000.0 / 10.5)).abs() < 1e-3);
        assert!((stats.fps_1pct_low - 20.0).abs() < 1e-6);
        assert!((stats.fps_min - 20.0).abs() < 1e-6);
        assert!((stats.fps_max - 100.0).abs() < 1e-6);
        assert!(stats.stddev_ms > 0.0);

        let json = stats.to_json_object();
        assert!(json.contains("\"fps_1pct_low\":20.00"));
        assert!(json.contains("\"max_ms\":50.0000"));
    }

    #[test]
    fn zero_duration_does_not_produce_infinity_or_nan() {
        let stats = FrameStats::from_nanos(&[0, 0]).unwrap();
        assert_eq!(stats.fps_avg, 0.0);
        assert_eq!(stats.fps_1pct_low, 0.0);
        assert_eq!(stats.fps_min, 0.0);
        assert_eq!(stats.fps_max, 0.0);
    }
}
