//! Vector 8 (`cpu_scaling_runtime`): measures real multi-core speedup and
//! Amdahl ceiling across `1 -> 4 -> 8 -> max` threads using `JobPool::with_threads`,
//! plus end-to-end `World3D` physics ticks and BVH `query_aabb` throughput.

use luxury_core::JobPool;
use luxury_render::FrustumPlanes;
use luxury_runtime::{Aabb3, Body3D, Move3D, World3D};
use std::num::NonZeroUsize;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

fn mat4_perspective(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fov_y_rad * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far * nf, -1.0],
        [0.0, 0.0, far * near * nf, 0.0],
    ]
}

/// Benchmarks real parallel frustum culling + matrix transform work on `JobPool::parallel_for`
/// with zero per-item mutex contention (pure per-chunk reduction into an `AtomicUsize`).
fn bench_parallel_cull_and_xform(pool: &JobPool, count: usize, iters: usize) -> (f64, usize) {
    let frustum = FrustumPlanes::from_view_projection(mat4_perspective(
        60.0f32.to_radians(),
        16.0 / 9.0,
        0.1,
        250.0,
    ));
    let side = (count as f32).sqrt().ceil().max(1.0) as usize;
    let positions: Arc<Vec<[f32; 3]>> = Arc::new(
        (0..count)
            .map(|i| {
                let x = (i % side) as f32 - side as f32 * 0.5;
                let z = -10.0 - (i / side) as f32 * 1.5;
                [x * 1.5, ((i % 5) as f32) * 0.4, z]
            })
            .collect(),
    );
    let chunk = 64usize;
    let num_chunks = count.div_ceil(chunk);
    let visible_total = Arc::new(AtomicUsize::new(0));

    // Warmup
    pool.parallel_for(num_chunks, 1, {
        let pos = Arc::clone(&positions);
        let vis = Arc::clone(&visible_total);
        move |c| {
            let start = c * chunk;
            let end = (start + chunk).min(count);
            let mut local = 0usize;
            for p in &pos[start..end] {
                if frustum.intersects_aabb(
                    [p[0] - 1.0, p[1] - 1.2, p[2] - 1.0],
                    [p[0] + 1.0, p[1] + 1.2, p[2] + 1.0],
                ) {
                    local += 1;
                }
            }
            vis.fetch_add(local, Ordering::Relaxed);
        }
    });

    visible_total.store(0, Ordering::Relaxed);
    let t0 = Instant::now();
    for iter in 0..iters {
        let phase = iter as f32 * 0.05;
        let pos = Arc::clone(&positions);
        let vis = Arc::clone(&visible_total);
        pool.parallel_for(num_chunks, 1, move |c| {
            let start = c * chunk;
            let end = (start + chunk).min(count);
            let mut local = 0usize;
            for (offset, p) in pos[start..end].iter().enumerate() {
                let i = start + offset;
                let (sy, cy) = (phase + i as f32 * 0.01).sin_cos();
                let y = p[1] + sy;
                // Simulate 3x4 affine rotation/translation pack work per object.
                let _m00 = cy;
                let _m02 = sy;
                let _tx = p[0] * cy - p[2] * sy;
                let _tz = p[0] * sy + p[2] * cy;
                if frustum.intersects_aabb(
                    [p[0] - 1.0, y - 1.2, p[2] - 1.0],
                    [p[0] + 1.0, y + 1.2, p[2] + 1.0],
                ) {
                    local += 1;
                }
            }
            vis.fetch_add(local, Ordering::Relaxed);
        });
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;
    (ms, visible_total.load(Ordering::Relaxed))
}

fn bench_parallel_map_variants(pool: &JobPool, count: usize, iters: usize) -> (f64, f64, f64) {
    let frustum = FrustumPlanes::from_view_projection(mat4_perspective(
        60.0f32.to_radians(),
        16.0 / 9.0,
        0.1,
        250.0,
    ));
    let side = (count as f32).sqrt().ceil().max(1.0) as usize;
    let items: Vec<[f32; 3]> = (0..count)
        .map(|i| {
            let x = (i % side) as f32 - side as f32 * 0.5;
            let z = -10.0 - (i / side) as f32 * 1.5;
            [x * 1.5, ((i % 5) as f32) * 0.4, z]
        })
        .collect();
    let items_arc: Arc<[[f32; 3]]> = Arc::from(items.clone());
    let mut out_buf = vec![false; count];
    let mut sink = 0usize;

    let t_alloc = Instant::now();
    for _ in 0..iters {
        let out = pool.parallel_map(items.clone(), 64, move |p| {
            frustum.intersects_aabb(
                [p[0] - 1.0, p[1] - 1.2, p[2] - 1.0],
                [p[0] + 1.0, p[1] + 1.2, p[2] + 1.0],
            )
        });
        sink += out.iter().filter(|&&v| v).count();
    }
    let alloc_ms = t_alloc.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    let t_arc = Instant::now();
    for _ in 0..iters {
        let out = pool.parallel_map_arc(Arc::clone(&items_arc), 64, move |p| {
            frustum.intersects_aabb(
                [p[0] - 1.0, p[1] - 1.2, p[2] - 1.0],
                [p[0] + 1.0, p[1] + 1.2, p[2] + 1.0],
            )
        });
        sink += out.iter().filter(|&&v| v).count();
    }
    let arc_ms = t_arc.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    let t_into = Instant::now();
    for _ in 0..iters {
        pool.parallel_map_into(&items, &mut out_buf, 64, move |p| {
            frustum.intersects_aabb(
                [p[0] - 1.0, p[1] - 1.2, p[2] - 1.0],
                [p[0] + 1.0, p[1] + 1.2, p[2] + 1.0],
            )
        });
        sink += out_buf.iter().filter(|&&v| v).count();
    }
    let into_ms = t_into.elapsed().as_secs_f64() * 1000.0 / iters as f64;
    std::hint::black_box(sink);
    (alloc_ms, arc_ms, into_ms)
}

fn bench_world3d_ticks(body_count: usize, ticks: usize) -> (f64, f64, usize) {
    let mut world = World3D::with_gravity(9.81).expect("valid gravity");
    let _ = world.spawn_body(Body3D::static_box([0.0, -1.0, 0.0], [180.0, 1.0, 180.0]));
    let side = (body_count as f32).sqrt().ceil().max(1.0) as usize;
    for i in 0..body_count {
        let x = ((i % side) as f32 - side as f32 * 0.5) * 2.2;
        let z = ((i / side) as f32 - side as f32 * 0.5) * 2.2;
        let _ = world.spawn_body(Body3D::dynamic_box(
            [x, 2.0 + (i % 4) as f32 * 1.4, z],
            [0.45, 0.45, 0.45],
        ));
    }
    let dt = Duration::from_micros(16_667);
    for _ in 0..5 {
        let _ = world.step(dt, Move3D::default());
    }
    let t0 = Instant::now();
    for _ in 0..ticks {
        let _ = world.step(dt, Move3D::default());
    }
    let tick_ms = t0.elapsed().as_secs_f64() * 1000.0 / ticks as f64;

    let q_iters = 50usize;
    let tq = Instant::now();
    let mut hits = 0usize;
    for q in 0..q_iters {
        let ox = ((q % 7) as f32 - 3.0) * 6.0;
        let region = Aabb3::centered([ox, 2.0, 0.0], [10.0, 8.0, 10.0]);
        hits += world.query_aabb(region, None).len();
    }
    let query_ms = tq.elapsed().as_secs_f64() * 1000.0 / q_iters as f64;
    (tick_ms, query_ms, hits)
}

fn main() {
    let max_threads = std::thread::available_parallelism()
        .map(NonZeroUsize::get)
        .unwrap_or(1);
    println!("CPU_SCALING max_hw_threads={max_threads}");

    let mut thread_counts = vec![1usize, 4, 8, max_threads];
    thread_counts.sort_unstable();
    thread_counts.dedup();
    thread_counts.retain(|&t| t <= max_threads);

    for &count in &[16_384usize, 65_536usize] {
        let label = if count == 16_384 { "16k" } else { "64k" };
        let iters = if count == 16_384 { 400 } else { 150 };
        let map_iters = if count == 16_384 { 150 } else { 60 };
        let mut base_for_ms = 0.0;
        let mut base_alloc_ms = 0.0;
        let mut base_arc_ms = 0.0;
        let mut base_into_ms = 0.0;
        for &t in &thread_counts {
            let pool = JobPool::with_threads(NonZeroUsize::new(t).unwrap_or(NonZeroUsize::MIN));
            let (for_ms, vis) = bench_parallel_cull_and_xform(&pool, count, iters);
            let (alloc_ms, arc_ms, into_ms) = bench_parallel_map_variants(&pool, count, map_iters);
            if t == 1 {
                base_for_ms = for_ms;
                base_alloc_ms = alloc_ms;
                base_arc_ms = arc_ms;
                base_into_ms = into_ms;
            }
            println!(
                "CPU_KERNEL=parallel_for_cull_{label} threads={t} ms_per_iter={for_ms:.3} speedup={:.2}x eff_pct={:.1} visible={vis}",
                base_for_ms / for_ms.max(1e-6),
                100.0 * (base_for_ms / for_ms.max(1e-6)) / t as f64
            );
            println!(
                "CPU_KERNEL=parallel_map_alloc_{label} threads={t} ms_per_iter={alloc_ms:.3} speedup={:.2}x eff_pct={:.1}",
                base_alloc_ms / alloc_ms.max(1e-6),
                100.0 * (base_alloc_ms / alloc_ms.max(1e-6)) / t as f64
            );
            println!(
                "CPU_KERNEL=parallel_map_arc_{label} threads={t} ms_per_iter={arc_ms:.3} speedup={:.2}x eff_pct={:.1}",
                base_arc_ms / arc_ms.max(1e-6),
                100.0 * (base_arc_ms / arc_ms.max(1e-6)) / t as f64
            );
            println!(
                "CPU_KERNEL=parallel_map_into_{label} threads={t} ms_per_iter={into_ms:.3} speedup={:.2}x eff_pct={:.1}",
                base_into_ms / into_ms.max(1e-6),
                100.0 * (base_into_ms / into_ms.max(1e-6)) / t as f64
            );
        }
    }

    for &bodies in &[200usize, 500, 1000, 2000, 5000, 10_000] {
        let ticks = if bodies >= 10_000 {
            20
        } else if bodies >= 2000 {
            30
        } else {
            60
        };
        let (tick_ms, query_ms, hits) = bench_world3d_ticks(bodies, ticks);
        println!(
            "CPU_KERNEL=world3d_tick bodies={bodies} ticks={ticks} ms_per_tick={tick_ms:.3} query_aabb_ms={query_ms:.3} hits={hits}"
        );
    }
}
