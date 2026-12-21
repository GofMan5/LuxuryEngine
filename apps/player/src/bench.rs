//! Preallocated benchmark frame recorder and phase/GPU-pass reporter for `--benchmark-frames`.

use luxury_render::{GpuFrameProfile, RenderFrameMetrics};

const MAX_GPU_PASS_ACCUMS: usize = 16;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct BenchFrameSample {
    pub(crate) frame_index: u32,
    pub(crate) wall_ms: f64,
    pub(crate) cpu_ms: f64,
    pub(crate) render_ms: f64,
    pub(crate) metrics: RenderFrameMetrics,
}

#[derive(Debug, Clone, Copy)]
struct PassAccum {
    name: &'static str,
    sum_ms: f64,
    max_ms: f64,
    samples: u32,
}

pub(crate) struct BenchRecorder {
    samples: Vec<BenchFrameSample>,
    pass_accums: Vec<PassAccum>,
    timestamps_supported: bool,
    gpu_profile_samples: u32,
}

impl BenchRecorder {
    pub(crate) fn new(expected_frames: Option<u32>) -> Self {
        let cap = expected_frames.unwrap_or(0) as usize;
        Self {
            samples: Vec::with_capacity(cap),
            pass_accums: Vec::with_capacity(MAX_GPU_PASS_ACCUMS),
            timestamps_supported: false,
            gpu_profile_samples: 0,
        }
    }

    pub(crate) fn record(
        &mut self,
        frame_index: u32,
        wall_ns: u64,
        cpu_ns: u64,
        render_ns: u64,
        metrics: RenderFrameMetrics,
        gpu: Option<&GpuFrameProfile>,
    ) {
        if self.samples.len() < self.samples.capacity() {
            self.samples.push(BenchFrameSample {
                frame_index,
                wall_ms: wall_ns as f64 * 1e-6,
                cpu_ms: cpu_ns as f64 * 1e-6,
                render_ms: render_ns as f64 * 1e-6,
                metrics,
            });
        }
        if frame_index > 16
            && let Some(profile) = gpu
        {
            self.timestamps_supported |= profile.timestamps_supported;
            if profile.timestamps_supported && !profile.passes.is_empty() {
                self.gpu_profile_samples = self.gpu_profile_samples.saturating_add(1);
                for pass in &profile.passes {
                    if let Some(acc) = self.pass_accums.iter_mut().find(|a| a.name == pass.name) {
                        acc.sum_ms += pass.gpu_ms;
                        if pass.gpu_ms > acc.max_ms {
                            acc.max_ms = pass.gpu_ms;
                        }
                        acc.samples = acc.samples.saturating_add(1);
                    } else if self.pass_accums.len() < self.pass_accums.capacity() {
                        self.pass_accums.push(PassAccum {
                            name: pass.name,
                            sum_ms: pass.gpu_ms,
                            max_ms: pass.gpu_ms,
                            samples: 1,
                        });
                    }
                }
            }
        }
    }

    pub(crate) fn report(&self) {
        if self.samples.is_empty() {
            return;
        }
        // Drop initial warmup frames (resize/first-present churn) for steady-state stats.
        let skip = if self.samples.len() > 24 {
            16
        } else {
            2.min(self.samples.len() / 2)
        };
        let steady = &self.samples[skip..];
        if steady.is_empty() {
            return;
        }
        let n = steady.len() as f64;
        let mut walls: Vec<f64> = steady.iter().map(|s| s.wall_ms).collect();
        walls.sort_by(f64::total_cmp);
        let sum_wall: f64 = walls.iter().sum();
        let avg_wall = sum_wall / n;
        let p50 = percentile(&walls, 0.50);
        let p95 = percentile(&walls, 0.95);
        let p99 = percentile(&walls, 0.99);
        let max_wall = walls.last().copied().unwrap_or(0.0);
        let tail1_count = (steady.len() / 100).max(1);
        let tail1_avg: f64 =
            walls[walls.len() - tail1_count..].iter().sum::<f64>() / (tail1_count as f64);
        let fps_avg = if avg_wall > 0.0 {
            1000.0 / avg_wall
        } else {
            0.0
        };
        let fps_1pct_low = if tail1_avg > 0.0 {
            1000.0 / tail1_avg
        } else {
            0.0
        };

        let avg =
            |f: fn(&BenchFrameSample) -> f64| -> f64 { steady.iter().map(f).sum::<f64>() / n };
        let avg_cpu = avg(|s| s.cpu_ms);
        let avg_render = avg(|s| s.render_ms);
        let avg_val = avg(|s| s.metrics.validate_ms);
        let avg_acq = avg(|s| s.metrics.acquire_ms);
        let avg_prep = avg(|s| s.metrics.prepare_ms);
        let avg_enc = avg(|s| s.metrics.encode_ms);
        let avg_sub = avg(|s| s.metrics.submit_ms);
        let avg_pres = avg(|s| s.metrics.present_ms);
        let avg_poll = avg(|s| s.metrics.poll_ms);
        let avg_draws = steady
            .iter()
            .map(|s| f64::from(s.metrics.draw_calls))
            .sum::<f64>()
            / n;
        let avg_ind = steady
            .iter()
            .map(|s| f64::from(s.metrics.indirect_draws))
            .sum::<f64>()
            / n;
        let avg_pipe = steady
            .iter()
            .map(|s| f64::from(s.metrics.pipeline_switches))
            .sum::<f64>()
            / n;
        let avg_bg = steady
            .iter()
            .map(|s| f64::from(s.metrics.bind_group_switches))
            .sum::<f64>()
            / n;
        let avg_bytes = steady
            .iter()
            .map(|s| s.metrics.cpu_to_gpu_bytes as f64)
            .sum::<f64>()
            / n;
        let avg_writes = steady
            .iter()
            .map(|s| f64::from(s.metrics.write_buffer_calls))
            .sum::<f64>()
            / n;
        let avg_sval = steady
            .iter()
            .map(|s| f64::from(s.metrics.surface_validates))
            .sum::<f64>()
            / n;
        let last = steady[steady.len() - 1].metrics;

        eprintln!(
            "event=live_bench frames={} skip_warmup={} wall_avg_ms={avg_wall:.3} fps_avg={fps_avg:.1} fps_1pct_low={fps_1pct_low:.1} p50_ms={p50:.3} p95_ms={p95:.3} p99_ms={p99:.3} max_ms={max_wall:.3} cpu_avg_ms={avg_cpu:.3} render_avg_ms={avg_render:.3}",
            steady.len(),
            skip
        );
        if steady.len() >= 16 {
            let mid = steady.len() / 2;
            let mut early: Vec<f64> = steady[..mid].iter().map(|s| s.wall_ms).collect();
            let mut late: Vec<f64> = steady[mid..].iter().map(|s| s.wall_ms).collect();
            early.sort_by(f64::total_cmp);
            late.sort_by(f64::total_cmp);
            eprintln!(
                "event=bench_drift early_p50_ms={:.3} early_p95_ms={:.3} early_p99_ms={:.3} late_p50_ms={:.3} late_p95_ms={:.3} late_p99_ms={:.3}",
                percentile(&early, 0.50),
                percentile(&early, 0.95),
                percentile(&early, 0.99),
                percentile(&late, 0.50),
                percentile(&late, 0.95),
                percentile(&late, 0.99)
            );
        }
        eprintln!(
            "event=bench_phases validate_ms={avg_val:.3} acquire_ms={avg_acq:.3} prepare_ms={avg_prep:.3} encode_ms={avg_enc:.3} submit_ms={avg_sub:.3} present_ms={avg_pres:.3} poll_ms={avg_poll:.3}"
        );
        eprintln!(
            "event=bench_counters draw_calls={avg_draws:.1} indirect_draws={avg_ind:.1} pipeline_switches={avg_pipe:.1} bind_group_switches={avg_bg:.1} write_buffer_calls={avg_writes:.1} cpu_to_gpu_bytes={avg_bytes:.0} surface_validates={avg_sval:.1} submitted_instances={} culled_instances={}",
            last.submitted_instances, last.culled_instances
        );
        if !self.timestamps_supported {
            eprintln!("event=bench_gpu_passes status=unsupported");
        } else if self.gpu_profile_samples == 0 {
            eprintln!("event=bench_gpu_passes status=no_samples");
        } else {
            let profiled_frames = f64::from(self.gpu_profile_samples.max(1));
            let mut total_sample_avg = 0.0;
            let mut total_frame_avg = 0.0;
            let mut summary = String::new();
            for acc in &self.pass_accums {
                let p_sample_avg = acc.sum_ms / f64::from(acc.samples.max(1));
                let p_frame_avg = acc.sum_ms / profiled_frames;
                total_sample_avg += p_sample_avg;
                total_frame_avg += p_frame_avg;
                if !summary.is_empty() {
                    summary.push(' ');
                }
                summary.push_str(&format!(
                    "{}:{p_sample_avg:.3}/{p_frame_avg:.3}/{:.3}",
                    acc.name, acc.max_ms
                ));
            }
            eprintln!(
                "event=bench_gpu_passes status=ok format=name:ms_per_sample/ms_per_frame/max_ms profiled_frames={} total_sample_ms={total_sample_avg:.3} total_frame_ms={total_frame_avg:.3} {summary}",
                self.gpu_profile_samples
            );
        }

        let mut ranked: Vec<&BenchFrameSample> = steady.iter().collect();
        ranked.sort_by(|a, b| b.wall_ms.total_cmp(&a.wall_ms));
        for (rank, s) in ranked.into_iter().take(5).enumerate() {
            let m = s.metrics;
            eprintln!(
                "event=bench_spike rank={} frame={} wall_ms={:.3} cpu_ms={:.3} render_ms={:.3} validate_ms={:.3} acquire_ms={:.3} prepare_ms={:.3} encode_ms={:.3} submit_ms={:.3} present_ms={:.3} poll_ms={:.3}",
                rank + 1,
                s.frame_index,
                s.wall_ms,
                s.cpu_ms,
                s.render_ms,
                m.validate_ms,
                m.acquire_ms,
                m.prepare_ms,
                m.encode_ms,
                m.submit_ms,
                m.present_ms,
                m.poll_ms
            );
        }
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}
