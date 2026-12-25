//! Vector execution loop with timeout guard, early/late drift stats, and telemetry output.

use crate::geom::{mat4_look_at_rh, mat4_mul, mat4_ortho_rh, mat4_perspective_rh};
use crate::vectors::{VectorConfig, VectorKind, build_instances, build_lights};
use crate::vram_guard::check_vector_limits;
use luxury_render::{
    Depth, DirectionalShadow, FrameRequest, FrameSize, GpuFrameProfile, IDENTITY_MODEL_MATRIX,
    MAX_SKIN_JOINTS, MeshLighting, OffscreenRenderer, ParticleInstance, RenderQuality,
    ShadowCascade, SpriteCamera, SpriteScene,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn one_pct_low_fps(sorted_ms: &[f64]) -> f64 {
    if sorted_ms.is_empty() {
        return 0.0;
    }
    let worst_n = ((sorted_ms.len() as f64) * 0.01).ceil().max(1.0) as usize;
    let worst_n = worst_n.min(sorted_ms.len());
    let sum: f64 = sorted_ms[sorted_ms.len() - worst_n..].iter().sum();
    let avg_worst_ms = sum / worst_n as f64;
    if avg_worst_ms > 0.0 {
        1000.0 / avg_worst_ms
    } else {
        0.0
    }
}

fn build_particles(count: usize, t: f32) -> Vec<ParticleInstance> {
    (0..count)
        .map(|i| {
            let fi = i as f32;
            ParticleInstance {
                position: [
                    ((fi * 0.37 + t).sin()) * 10.0,
                    ((fi * 0.53 + t * 0.5).cos()) * 4.0 + 2.0,
                    -6.0 - (i % 32) as f32 * 0.5,
                ],
                size: 0.9,
                color: [
                    0.8,
                    0.45 + 0.4 * (fi * 0.1).sin(),
                    0.2 + 0.4 * (fi * 0.17).cos(),
                    0.35,
                ],
            }
        })
        .collect()
}

struct GpuSampleAccum {
    pass_sums: BTreeMap<&'static str, (f64, u32, f64)>,
    frame_totals_ms: Vec<f64>,
    unique_profiles: u32,
    last_sample_seq: u64,
}

impl GpuSampleAccum {
    fn new(capacity: usize) -> Self {
        Self {
            pass_sums: BTreeMap::new(),
            frame_totals_ms: Vec::with_capacity(capacity),
            unique_profiles: 0,
            last_sample_seq: 0,
        }
    }

    fn record(&mut self, gp: &GpuFrameProfile) -> bool {
        if !gp.timestamps_supported
            || gp.passes.is_empty()
            || gp.sample_seq == 0
            || gp.sample_seq == self.last_sample_seq
        {
            return false;
        }
        self.last_sample_seq = gp.sample_seq;
        self.unique_profiles += 1;
        let mut frame_total = 0.0;
        for p in &gp.passes {
            frame_total += p.gpu_ms;
            let e = self.pass_sums.entry(p.name).or_insert((0.0, 0, 0.0));
            e.0 += p.gpu_ms;
            e.1 += 1;
            if p.gpu_ms > e.2 {
                e.2 = p.gpu_ms;
            }
        }
        self.frame_totals_ms.push(frame_total);
        true
    }

    fn format_report(
        &self,
        name: &str,
        sync_gpu: bool,
        measured_frames: usize,
    ) -> (String, String, String) {
        let mode = if sync_gpu { "sync" } else { "unthrottled" };
        let unique = self.unique_profiles;
        let coverage_pct = if measured_frames > 0 {
            100.0 * f64::from(unique) / measured_frames as f64
        } else {
            0.0
        };
        let is_limited = measured_frames == 0 || (unique as usize) < measured_frames;
        let status = if is_limited { "LIMITED" } else { "FULL" };
        let (mut sum_pass_means, mut total_gpu_frame) = (0.0, 0.0);
        let mut gpu_line = String::new();
        let mut periodic_parts = String::new();
        for (pass, (sum, cnt, max_ms)) in &self.pass_sums {
            let ps = sum / f64::from((*cnt).max(1));
            sum_pass_means += ps;
            if is_limited {
                gpu_line.push_str(&format!(" {pass}:{ps:.3}/N/A/{max_ms:.3}"));
                if *cnt < unique {
                    periodic_parts.push_str(&format!(
                        " {pass}:samples={cnt}/{unique}:ms_per_sample={ps:.3}:ms_per_frame=N/A:LIMITED"
                    ));
                }
            } else {
                let pf = sum / f64::from(unique.max(1));
                total_gpu_frame += pf;
                gpu_line.push_str(&format!(" {pass}:{ps:.3}/{pf:.3}/{max_ms:.3}"));
                if *cnt < unique {
                    periodic_parts.push_str(&format!(
                        " {pass}:samples={cnt}/{unique}:ms_per_sample={ps:.3}:ms_per_frame={pf:.3}"
                    ));
                }
            }
        }
        let main_line = if is_limited {
            format!(
                "GPU={name} mode={mode} unique_profiles={unique}/{measured_frames} coverage_pct={coverage_pct:.1} status={status} sum_pass_means_ms={sum_pass_means:.3} total_frame_ms=N/A gpu_cap_fps=N/A{gpu_line}"
            )
        } else {
            let gpu_cap_fps = if total_gpu_frame > 0.0 {
                1000.0 / total_gpu_frame
            } else {
                0.0
            };
            format!(
                "GPU={name} mode={mode} unique_profiles={unique}/{measured_frames} coverage_pct={coverage_pct:.1} status={status} sum_pass_means_ms={sum_pass_means:.3} total_frame_ms={total_gpu_frame:.3} gpu_cap_fps={gpu_cap_fps:.1}{gpu_line}"
            )
        };
        let periodic_line = if periodic_parts.is_empty() {
            format!("PERIODIC={name} mode={mode} none")
        } else {
            format!("PERIODIC={name} mode={mode}{periodic_parts}")
        };
        let mut sorted = self.frame_totals_ms.clone();
        sorted.sort_by(f64::total_cmp);
        let avg = if sorted.is_empty() {
            0.0
        } else {
            sorted.iter().sum::<f64>() / sorted.len() as f64
        };
        let dist_line = format!(
            "GPU_DIST={name} mode={mode} n={} avg={avg:.3} p50={:.3} p95={:.3} p99={:.3} max={:.3} low1pct_fps={:.1}",
            sorted.len(),
            pct(&sorted, 0.50),
            pct(&sorted, 0.95),
            pct(&sorted, 0.99),
            sorted.last().copied().unwrap_or(0.0),
            one_pct_low_fps(&sorted),
        );
        (main_line, periodic_line, dist_line)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RunOpts {
    pub base_frames: usize,
    pub base_warmup: usize,
    pub timeout_s: u64,
    pub max_vram_mib: u64,
    pub sync_gpu: bool,
    pub no_heavy_cap: bool,
}

pub fn run_vector(
    renderer: &mut OffscreenRenderer,
    limits: &wgpu::Limits,
    backend_name: &str,
    cfg: &VectorConfig,
    opts: RunOpts,
) {
    let est = match check_vector_limits(
        limits,
        cfg.width,
        cfg.height,
        cfg.msaa.count(),
        cfg.shadow_res,
        cfg.ultra,
        opts.max_vram_mib,
    ) {
        Ok(e) => e,
        Err(msg) => {
            println!("SKIP={} backend={backend_name} reason={msg}", cfg.name);
            return;
        }
    };

    let frames = if opts.no_heavy_cap {
        opts.base_frames
    } else {
        cfg.heavy_frames
            .unwrap_or(opts.base_frames)
            .min(opts.base_frames)
    };
    let mode_str = if opts.sync_gpu { "sync" } else { "unthrottled" };
    let warmup = opts.base_warmup.min(frames / 4).max(4);
    let total_iters = frames + warmup;
    let deadline = Instant::now() + Duration::from_secs(opts.timeout_s);

    let (mut instances, total_tris) = build_instances(cfg);
    let base_y: Vec<f32> = instances.iter().map(|i| i.model_matrix[3][1]).collect();
    let mut lights = build_lights(cfg, 0.0);
    let mut particles = build_particles(cfg.particles, 0.0);
    let empty_scene = SpriteScene {
        textures: Vec::new(),
        quads: Vec::new(),
    };
    let cam = SpriteCamera {
        center: [0.0, 0.0],
        vertical_span: 10.0,
    };
    let size = FrameSize::new(cfg.width, cfg.height).expect("validated size");
    let aspect = cfg.width as f32 / cfg.height as f32;
    let proj = mat4_perspective_rh(60.0f32.to_radians(), aspect, 0.1, 450.0);
    let light_dir = [0.45f32, 0.85, 0.35];
    let shadow_view = mat4_look_at_rh([18.0, 34.0, 14.0], [0.0, 0.0, -25.0], [0.0, 1.0, 0.0]);
    let quality = if cfg.ultra {
        RenderQuality::ultra()
    } else {
        RenderQuality::cinematic()
    }
    .with_half_res_ssao(cfg.half_res_ssao);

    // Reusable skin palette buffer for animated skinning crowd.
    let mut skin_palettes: Vec<[[[f32; 4]; 4]; MAX_SKIN_JOINTS]> =
        if cfg.kind == VectorKind::SkinningCrowd {
            vec![[IDENTITY_MODEL_MATRIX; MAX_SKIN_JOINTS]; cfg.skinned_instances]
        } else {
            Vec::new()
        };

    let mut cpu_eng = Vec::with_capacity(frames);
    let mut gpu_accum = GpuSampleAccum::new(frames);
    let (mut sum_val, mut sum_prep, mut sum_enc, mut sum_sub, mut sum_poll) =
        (0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut sum_draw, mut sum_ind, mut sum_pipe, mut sum_bg, mut sum_wb, mut sum_bytes) =
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut timed_out = false;
    let t_start = Instant::now();

    for f in 0..total_iters {
        if f > warmup && Instant::now() >= deadline {
            timed_out = true;
            break;
        }
        let t = f as f32 * 0.03;

        // Mutate lights in place (zero alloc).
        for (i, l) in lights.iter_mut().enumerate() {
            l.position[1] = 2.2 + ((i % 3) as f32) + (t + i as f32 * 0.13).sin() * 0.4;
        }

        // Camera sweep for dyn_storm breaks Hi-Z / CSM far cascade caches every frame.
        let eye = if cfg.kind == VectorKind::DynStorm {
            let ang = t * 1.1;
            [
                ang.sin() * 14.0,
                6.5 + (ang * 0.5).cos() * 2.0,
                8.0 + ang.cos() * 6.0,
            ]
        } else {
            [(t * 0.25).sin() * 3.0, 6.5, 8.0]
        };
        let target = if cfg.kind == VectorKind::DynStorm {
            [(t * 0.7).cos() * 10.0, 1.5, -30.0]
        } else {
            [0.0, 1.5, -24.0]
        };
        let view = mat4_look_at_rh(eye, target, [0.0, 1.0, 0.0]);
        let lighting = MeshLighting {
            view_projection: mat4_mul(proj, view),
            camera_position: eye,
            light_direction: light_dir,
            light_color: [1.0, 0.96, 0.90],
            ambient: 0.18,
        };
        let shift = if cfg.kind == VectorKind::DynStorm {
            (t * 2.0).sin() * 3.0
        } else {
            0.0
        };
        let shadow = DirectionalShadow {
            light_view_projection: mat4_mul(
                mat4_ortho_rh(-30.0 + shift, 30.0 + shift, -30.0, 30.0, 1.0, 120.0),
                shadow_view,
            ),
            resolution: cfg.shadow_res,
            depth_bias: 0.0025,
        };
        let cascade = ShadowCascade {
            light_view_projection: mat4_mul(
                mat4_ortho_rh(-60.0 + shift, 60.0 + shift, -60.0, 60.0, 1.0, 180.0),
                shadow_view,
            ),
            split_distance: 28.0,
            extra_transforms: [
                mat4_mul(
                    mat4_ortho_rh(-110.0 + shift, 110.0 + shift, -110.0, 110.0, 1.0, 240.0),
                    shadow_view,
                ),
                mat4_mul(
                    mat4_ortho_rh(-190.0 + shift, 190.0 + shift, -190.0, 190.0, 1.0, 340.0),
                    shadow_view,
                ),
            ],
            extra_splits: [65.0, 140.0],
        };

        // Per-frame mutation for dyn_storm & skinning_crowd.
        if cfg.kind == VectorKind::DynStorm {
            for (i, inst) in instances.iter_mut().enumerate() {
                let phase = t * 2.3 + (i as f32) * 0.07;
                inst.model_matrix[3][1] = base_y[i] + phase.sin() * 0.85;
            }
        } else if cfg.kind == VectorKind::SkinningCrowd {
            for (i, (inst, pal)) in instances
                .iter_mut()
                .zip(skin_palettes.iter_mut())
                .enumerate()
            {
                let angle = t * 3.0 + i as f32 * 0.1;
                let (sa, ca) = angle.sin_cos();
                for (b, mat) in pal.iter_mut().enumerate() {
                    let s = sa * ((b % 3 + 1) as f32 * 0.08);
                    let c = (1.0 - s * s).max(0.0).sqrt();
                    *mat = [
                        [c, s, 0.0, 0.0],
                        [-s, c, 0.0, 0.0],
                        [0.0, 0.0, 1.0, 0.0],
                        [0.0, ca * 0.05, 0.0, 1.0],
                    ];
                }
                inst.skin_matrices = Some(Arc::new(*pal));
            }
        }
        if cfg.particles > 0 {
            for (i, p) in particles.iter_mut().enumerate() {
                p.position[1] = 2.0 + ((i as f32) * 0.53 + t * 0.5).cos() * 4.0;
            }
        }

        let req = FrameRequest::new(&empty_scene, cam, size)
            .with_depth(Depth::Test)
            .with_msaa(cfg.msaa)
            .with_mesh_instances(&instances)
            .with_mesh_lighting(lighting)
            .with_local_lights(&lights)
            .with_particles(&particles)
            .with_quality(quality)
            .with_shadow_cascade(Some(cascade));
        if let Err(e) = renderer.render_benchmark_frame(req, Some(shadow)) {
            println!("ERROR={} backend={backend_name} err=\"{e}\"", cfg.name);
            return;
        }
        if opts.sync_gpu {
            let _ = renderer.device().poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            });
        }
        if f >= warmup {
            let m = renderer.last_frame_metrics();
            cpu_eng.push(m.validate_ms + m.prepare_ms + m.encode_ms + m.submit_ms);
            sum_val += m.validate_ms;
            sum_prep += m.prepare_ms;
            sum_enc += m.encode_ms;
            sum_sub += m.submit_ms;
            sum_poll += m.poll_ms;
            sum_draw += f64::from(m.draw_calls);
            sum_ind += f64::from(m.indirect_draws);
            sum_pipe += f64::from(m.pipeline_switches);
            sum_bg += f64::from(m.bind_group_switches);
            sum_wb += f64::from(m.write_buffer_calls);
            sum_bytes += m.cpu_to_gpu_bytes as f64;
            let gp = renderer.gpu_profile();
            gpu_accum.record(&gp);
        }
    }

    let _ = renderer.device().poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(10)),
    });
    let elapsed_s = t_start.elapsed().as_secs_f64();
    let n = cpu_eng.len().max(1) as f64;
    let mid = cpu_eng.len() / 2;
    let mut early = cpu_eng[..mid].to_vec();
    let mut late = cpu_eng[mid..].to_vec();
    early.sort_by(f64::total_cmp);
    late.sort_by(f64::total_cmp);
    cpu_eng.sort_by(f64::total_cmp);

    let cs = renderer.culling_stats();
    let vs = renderer.vram_stats();
    let measured_frames = cpu_eng.len();
    let (gpu_main_line, periodic_line, gpu_dist_line) =
        gpu_accum.format_report(cfg.name, opts.sync_gpu, measured_frames);
    println!(
        "TIER={} mode={mode_str} backend={backend_name} res={}x{} msaa={} inst={} tris={} lights={} mats={} steady={measured_frames} timeout={timed_out} elapsed_s={elapsed_s:.2} cpu_eng_avg_ms={:.3} cpu_p50={:.3} cpu_p95={:.3} cpu_p99={:.3} cpu_max={:.3} cpu_1pct_low_fps={:.1} acq_ms=0.000 val_ms={:.3} prep_ms={:.3} enc_ms={:.3} sub_ms={:.3} poll_ms={:.3}",
        cfg.name,
        cfg.width,
        cfg.height,
        cfg.msaa.count(),
        instances.len(),
        total_tris,
        cfg.lights,
        cfg.materials,
        cpu_eng.iter().sum::<f64>() / n,
        pct(&cpu_eng, 0.50),
        pct(&cpu_eng, 0.95),
        pct(&cpu_eng, 0.99),
        cpu_eng.last().copied().unwrap_or(0.0),
        one_pct_low_fps(&cpu_eng),
        sum_val / n,
        sum_prep / n,
        sum_enc / n,
        sum_sub / n,
        sum_poll / n
    );
    println!(
        "DRIFT={} mode={mode_str} early_p50={:.3} early_p95={:.3} early_p99={:.3} late_p50={:.3} late_p95={:.3} late_p99={:.3}",
        cfg.name,
        pct(&early, 0.50),
        pct(&early, 0.95),
        pct(&early, 0.99),
        pct(&late, 0.50),
        pct(&late, 0.95),
        pct(&late, 0.99)
    );
    println!(
        "COUNTERS={} mode={mode_str} draws={:.1} indirect={:.1} pipes={:.1} bgs={:.1} write_calls={:.1} upload_bytes={:.0} submitted={} culled={} culled_pct={:.1}",
        cfg.name,
        sum_draw / n,
        sum_ind / n,
        sum_pipe / n,
        sum_bg / n,
        sum_wb / n,
        sum_bytes / n,
        cs.submitted_instances,
        cs.culled_instances,
        if cs.submitted_instances > 0 {
            100.0 * cs.culled_instances as f64 / cs.submitted_instances as f64
        } else {
            0.0
        }
    );
    println!("{gpu_main_line}");
    println!("{periodic_line}");
    println!("{gpu_dist_line}");
    println!(
        "VRAM={} est_rt_total_mib={:.2} est_accounted_mib={:.2} est_unaccounted_mib={:.2} rt_mib={:.2} arena_cap_mib={:.2} arena_used_mib={:.2} tex_mib={:.2} total_tracked_mib={:.2}",
        cfg.name,
        est.total_mib,
        est.accounted_rt_mib,
        est.unaccounted_rt_mib,
        vs.render_target_vram_bytes as f64 / (1024.0 * 1024.0),
        vs.buffer_capacity_bytes as f64 / (1024.0 * 1024.0),
        vs.buffer_used_bytes as f64 / (1024.0 * 1024.0),
        vs.texture_vram_bytes as f64 / (1024.0 * 1024.0),
        vs.total_vram_bytes() as f64 / (1024.0 * 1024.0)
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxury_render::PassTiming;

    #[test]
    fn repeated_reads_of_same_profile_count_as_one_sample() {
        let profile = GpuFrameProfile {
            sample_seq: 7,
            total_gpu_ms: 10.0,
            passes: vec![PassTiming {
                name: "SceneMain",
                gpu_ms: 10.0,
            }],
            timestamps_supported: true,
        };
        let mut accum = GpuSampleAccum::new(8);
        for _ in 0..5 {
            accum.record(&profile);
        }
        assert_eq!(accum.unique_profiles, 1);
        assert_eq!(accum.pass_sums["SceneMain"].1, 1);
        assert_eq!(accum.frame_totals_ms.len(), 1);
    }

    #[test]
    fn zero_sample_seq_is_ignored_and_distinct_seqs_accumulate() {
        let mut accum = GpuSampleAccum::new(8);
        let unharvested = GpuFrameProfile {
            sample_seq: 0,
            total_gpu_ms: 5.0,
            passes: vec![PassTiming {
                name: "SceneMain",
                gpu_ms: 5.0,
            }],
            timestamps_supported: true,
        };
        let s1 = GpuFrameProfile {
            sample_seq: 1,
            ..unharvested.clone()
        };
        let s2 = GpuFrameProfile {
            sample_seq: 2,
            ..unharvested
        };
        assert!(!accum.record(&GpuFrameProfile {
            sample_seq: 0,
            ..s1.clone()
        }));
        assert!(accum.record(&s1));
        assert!(!accum.record(&s1));
        assert!(accum.record(&s2));
        assert_eq!(accum.unique_profiles, 2);
        assert_eq!(accum.frame_totals_ms.len(), 2);
    }

    #[test]
    fn unthrottled_incomplete_coverage_marks_limited_and_reports_periodic_passes() {
        let mut accum = GpuSampleAccum::new(4);
        let p1 = GpuFrameProfile {
            sample_seq: 1,
            total_gpu_ms: 5.0,
            passes: vec![PassTiming {
                name: "SceneMain",
                gpu_ms: 5.0,
            }],
            timestamps_supported: true,
        };
        let p2 = GpuFrameProfile {
            sample_seq: 2,
            total_gpu_ms: 7.0,
            passes: vec![
                PassTiming {
                    name: "SceneMain",
                    gpu_ms: 5.0,
                },
                PassTiming {
                    name: "ShadowC2",
                    gpu_ms: 2.0,
                },
            ],
            timestamps_supported: true,
        };
        assert!(accum.record(&p1));
        assert!(accum.record(&p2));
        let (gpu_line, periodic_line, dist_line) = accum.format_report("test_tier", false, 10);
        assert!(gpu_line.contains("mode=unthrottled"));
        assert!(gpu_line.contains("unique_profiles=2/10"));
        assert!(gpu_line.contains("status=LIMITED"));
        assert!(gpu_line.contains("sum_pass_means_ms=7.000"));
        assert!(gpu_line.contains("total_frame_ms=N/A"));
        assert!(
            periodic_line
                .contains("ShadowC2:samples=1/2:ms_per_sample=2.000:ms_per_frame=N/A:LIMITED")
        );
        assert!(dist_line.contains("mode=unthrottled"));

        let (sync_gpu_line, sync_periodic_line, sync_dist_line) =
            accum.format_report("test_tier", true, 2);
        assert!(sync_gpu_line.contains("mode=sync"));
        assert!(sync_gpu_line.contains("unique_profiles=2/2"));
        assert!(sync_gpu_line.contains("status=FULL"));
        assert!(sync_gpu_line.contains("sum_pass_means_ms=7.000"));
        assert!(sync_gpu_line.contains("total_frame_ms=6.000"));
        assert!(
            sync_periodic_line
                .contains("ShadowC2:samples=1/2:ms_per_sample=2.000:ms_per_frame=1.000")
        );
        assert!(sync_dist_line.contains("mode=sync"));
    }

    #[test]
    fn limited_report_omits_numeric_ms_per_frame() {
        let mut accum = GpuSampleAccum::new(4);
        let p1 = GpuFrameProfile {
            sample_seq: 1,
            total_gpu_ms: 5.0,
            passes: vec![PassTiming {
                name: "SceneMain",
                gpu_ms: 5.0,
            }],
            timestamps_supported: true,
        };
        let p2 = GpuFrameProfile {
            sample_seq: 2,
            total_gpu_ms: 7.0,
            passes: vec![
                PassTiming {
                    name: "SceneMain",
                    gpu_ms: 5.0,
                },
                PassTiming {
                    name: "ShadowC2",
                    gpu_ms: 2.0,
                },
            ],
            timestamps_supported: true,
        };
        assert!(accum.record(&p1));
        assert!(accum.record(&p2));
        let (gpu_line, periodic_line, _) = accum.format_report("test_tier", false, 10);
        assert!(gpu_line.contains("status=LIMITED"));
        assert!(gpu_line.contains("total_frame_ms=N/A"));
        assert!(gpu_line.contains("SceneMain:5.000/N/A/5.000"));
        assert!(gpu_line.contains("ShadowC2:2.000/N/A/2.000"));
        assert!(
            periodic_line
                .contains("ShadowC2:samples=1/2:ms_per_sample=2.000:ms_per_frame=N/A:LIMITED")
        );
    }

    #[test]
    fn periodic_pass_does_not_inflate_per_frame_total() {
        let mut accum = GpuSampleAccum::new(4);
        for seq in 1..=4 {
            let mut passes = vec![PassTiming {
                name: "SceneMain",
                gpu_ms: 5.0,
            }];
            if seq == 1 {
                passes.push(PassTiming {
                    name: "ShadowC2",
                    gpu_ms: 4.0,
                });
            }
            let total_gpu_ms = passes.iter().map(|p| p.gpu_ms).sum();
            assert!(accum.record(&GpuFrameProfile {
                sample_seq: seq,
                total_gpu_ms,
                passes,
                timestamps_supported: true,
            }));
        }
        let (gpu_line, periodic_line, _) = accum.format_report("test_tier", true, 4);
        assert!(gpu_line.contains("sum_pass_means_ms=9.000"));
        assert!(gpu_line.contains("total_frame_ms=6.000"));
        assert!(
            periodic_line.contains("ShadowC2:samples=1/4:ms_per_sample=4.000:ms_per_frame=1.000")
        );
    }
}
