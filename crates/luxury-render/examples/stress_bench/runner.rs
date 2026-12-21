//! Vector execution loop with timeout guard, early/late drift stats, and telemetry output.

use crate::geom::{mat4_look_at_rh, mat4_mul, mat4_ortho_rh, mat4_perspective_rh};
use crate::vectors::{VectorConfig, VectorKind, build_instances, build_lights};
use crate::vram_guard::check_vector_limits;
use luxury_render::{
    Depth, DirectionalShadow, FrameRequest, FrameSize, IDENTITY_MODEL_MATRIX, MAX_SKIN_JOINTS,
    MeshLighting, OffscreenRenderer, ParticleInstance, RenderQuality, ShadowCascade, SpriteCamera,
    SpriteScene,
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

#[derive(Debug, Clone, Copy)]
pub struct RunOpts {
    pub base_frames: usize,
    pub base_warmup: usize,
    pub timeout_s: u64,
    pub max_vram_mib: u64,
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

    let frames = cfg
        .heavy_frames
        .unwrap_or(opts.base_frames)
        .min(opts.base_frames);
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
    let mut gpu_pass_sums: BTreeMap<&'static str, (f64, u32, f64)> = BTreeMap::new();
    let mut gpu_frames = 0u32;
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
            if gp.timestamps_supported && !gp.passes.is_empty() {
                gpu_frames += 1;
                for p in &gp.passes {
                    let e = gpu_pass_sums.entry(p.name).or_insert((0.0, 0, 0.0));
                    e.0 += p.gpu_ms;
                    e.1 += 1;
                    if p.gpu_ms > e.2 {
                        e.2 = p.gpu_ms;
                    }
                }
            }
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
    let (mut total_gpu_sample, mut total_gpu_frame) = (0.0, 0.0);
    let mut gpu_line = String::new();
    for (name, (sum, cnt, max_ms)) in &gpu_pass_sums {
        let ps = sum / f64::from((*cnt).max(1));
        let pf = sum / f64::from(gpu_frames.max(1));
        total_gpu_sample += ps;
        total_gpu_frame += pf;
        gpu_line.push_str(&format!(" {name}:{ps:.3}/{pf:.3}/{max_ms:.3}"));
    }
    let gpu_cap_fps = if total_gpu_frame > 0.0 {
        1000.0 / total_gpu_frame
    } else {
        0.0
    };
    println!(
        "TIER={} backend={backend_name} res={}x{} msaa={} inst={} tris={} lights={} mats={} steady={} timeout={timed_out} elapsed_s={elapsed_s:.2} cpu_eng_avg_ms={:.3} cpu_p50={:.3} cpu_p95={:.3} cpu_p99={:.3} cpu_max={:.3} val_ms={:.3} prep_ms={:.3} enc_ms={:.3} sub_ms={:.3} poll_ms={:.3}",
        cfg.name,
        cfg.width,
        cfg.height,
        cfg.msaa.count(),
        instances.len(),
        total_tris,
        cfg.lights,
        cfg.materials,
        cpu_eng.len(),
        cpu_eng.iter().sum::<f64>() / n,
        pct(&cpu_eng, 0.50),
        pct(&cpu_eng, 0.95),
        pct(&cpu_eng, 0.99),
        cpu_eng.last().copied().unwrap_or(0.0),
        sum_val / n,
        sum_prep / n,
        sum_enc / n,
        sum_sub / n,
        sum_poll / n
    );
    println!(
        "DRIFT={} early_p50={:.3} early_p95={:.3} early_p99={:.3} late_p50={:.3} late_p95={:.3} late_p99={:.3}",
        cfg.name,
        pct(&early, 0.50),
        pct(&early, 0.95),
        pct(&early, 0.99),
        pct(&late, 0.50),
        pct(&late, 0.95),
        pct(&late, 0.99)
    );
    println!(
        "COUNTERS={} draws={:.1} indirect={:.1} pipes={:.1} bgs={:.1} write_calls={:.1} upload_bytes={:.0} submitted={} culled={} culled_pct={:.1}",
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
    println!(
        "GPU={} profiled={} total_sample_ms={total_gpu_sample:.3} total_frame_ms={total_gpu_frame:.3} gpu_cap_fps={gpu_cap_fps:.1}{gpu_line}",
        cfg.name, gpu_frames
    );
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
