//! Flagship modular roofline & overload stress benchmark for `LuxuryEngine`.
//!
//! Runs zero-DWM-noise offscreen benchmarks across baseline tiers (`50..10k`),
//! dynamic storms (`10k/16k`), high-poly clusters (`1M..10M` tris), `1440p/4K`
//! (`1x/4x MSAA`), material variety (`64/256`), skinning crowds (`100/500`),
//! worst-case `1 024`-light overdraw, and deterministic overload cliffs.

mod geom;
mod overload;
mod runner;
mod vectors;
mod vram_guard;

use luxury_render::OffscreenRenderer;
use overload::run_overload_cliffs;
use runner::{RunOpts, run_vector};
use vectors::all_vectors;
use vram_guard::DEFAULT_VRAM_GUARD_MIB;

fn arg_val<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let backend_name = arg_val(&args, "--backend").unwrap_or("vulkan");
    let tier_filter = arg_val(&args, "--tier").unwrap_or("baseline");
    let frames: usize = arg_val(&args, "--frames")
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    let warmup: usize = arg_val(&args, "--warmup")
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let timeout_s: u64 = arg_val(&args, "--timeout-s")
        .and_then(|v| v.parse().ok())
        .unwrap_or(45);
    let max_vram_mib: u64 = arg_val(&args, "--max-vram-mib")
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_VRAM_GUARD_MIB);
    let sync_gpu = args.iter().any(|a| a == "--sync-gpu");
    let no_heavy_cap = args.iter().any(|a| a == "--no-heavy-cap");
    let mode_str = if sync_gpu { "sync" } else { "unthrottled" };

    let backends = match backend_name {
        "dx12" => wgpu::Backends::DX12,
        _ => wgpu::Backends::VULKAN,
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::empty(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        backend_options: wgpu::BackendOptions::default(),
        display: None,
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("no GPU adapter");
    let info = adapter.get_info();
    let limits = adapter.limits();
    let mut features = wgpu::Features::empty();
    let af = adapter.features();
    if af.contains(wgpu::Features::TIMESTAMP_QUERY) {
        features |= wgpu::Features::TIMESTAMP_QUERY;
    }
    let no_bindless = args.iter().any(|a| a == "--no-bindless");
    let bindless_req = wgpu::Features::TEXTURE_BINDING_ARRAY
        | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
    if !no_bindless
        && af.contains(bindless_req)
        && limits.max_sampled_textures_per_shader_stage >= 2048
    {
        features |= bindless_req;
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("stress_bench device"),
        required_features: features,
        required_limits: limits.clone(),
        ..Default::default()
    }))
    .expect("request_device failed");

    println!(
        "ADAPTER name=\"{}\" backend={:?} driver=\"{}\" mode={mode_str} no_heavy_cap={no_heavy_cap} timestamps={} bindless_active={} max_sampled_tex={} max_tex_2d={} max_buf_mib={} max_storage_mib={}",
        info.name,
        info.backend,
        info.driver_info,
        features.contains(wgpu::Features::TIMESTAMP_QUERY),
        features.contains(bindless_req),
        limits.max_sampled_textures_per_shader_stage,
        limits.max_texture_dimension_2d,
        limits.max_buffer_size / (1024 * 1024),
        limits.max_storage_buffer_binding_size / (1024 * 1024)
    );
    println!("NOTE mode={mode_str}: sync and unthrottled timings are NOT directly comparable.");

    let mut renderer = OffscreenRenderer::new(device, queue);
    renderer.set_metrics_enabled(true);

    if tier_filter == "overload" || tier_filter == "all" || tier_filter == "roofline" {
        run_overload_cliffs(&mut renderer, backend_name);
        if tier_filter == "overload" {
            return;
        }
    }

    let baseline_names = [
        "tier1_50",
        "tier2_1k",
        "tier3_5k_720p",
        "tier3_5k_1080p",
        "tier4_10k_720p",
    ];
    for cfg in all_vectors() {
        let selected = match tier_filter {
            "all" => true,
            "baseline" => baseline_names.contains(&cfg.name),
            "roofline" => !baseline_names.contains(&cfg.name),
            name => cfg.name == name,
        };
        if selected {
            run_vector(
                &mut renderer,
                &limits,
                backend_name,
                &cfg,
                RunOpts {
                    base_frames: frames,
                    base_warmup: warmup,
                    timeout_s,
                    max_vram_mib,
                    sync_gpu,
                    no_heavy_cap,
                },
            );
        }
    }
}
