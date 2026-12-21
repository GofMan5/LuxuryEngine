//! Pre-flight `adapter.limits()` and RT VRAM budget guard against TDR/OOM.

pub const DEFAULT_VRAM_GUARD_MIB: u64 = 4096;

#[derive(Debug, Clone, Copy)]
pub struct VramEstimate {
    pub total_mib: f64,
    pub accounted_rt_mib: f64,
    pub unaccounted_rt_mib: f64,
}

/// Estimates total RT VRAM including targets currently omitted by `vram_stats()`
/// (TAA history pair, Hi-Z pyramid, volumetric fog depth copy + froxel buffers).
pub fn estimate_rt_vram(
    width: u32,
    height: u32,
    msaa_count: u32,
    shadow_res: u32,
    ultra: bool,
) -> VramEstimate {
    let px = u64::from(width) * u64::from(height);
    let samples = u64::from(msaa_count.max(1));
    let depth = px * samples * 4;
    let msaa_color = if samples > 1 { px * samples * 8 } else { 0 };
    let hdr = px * 8 + (u64::from((width / 2).max(1)) * u64::from((height / 2).max(1)) * 8 * 2);
    let ssao = px * 5;
    let shadow = u64::from(shadow_res) * u64::from(shadow_res) * 4 * 4;
    let offscreen = px * 4;
    let accounted = depth + msaa_color + hdr + ssao + shadow + offscreen;

    // TAA A+B (2x Rgba16Float), Hi-Z (Depth32 + R32 mip chain ~1.33x), Fog depth copy + froxels.
    let taa = if ultra { px * 8 * 2 } else { 0 };
    let hiz = px * 4 + (px * 4 * 4) / 3;
    let fog = if ultra {
        px * 4 + 80 * 45 * 32 * 16 * 2
    } else {
        0
    };
    let unaccounted = taa + hiz + fog;

    const MIB: f64 = 1024.0 * 1024.0;
    VramEstimate {
        total_mib: (accounted + unaccounted) as f64 / MIB,
        accounted_rt_mib: accounted as f64 / MIB,
        unaccounted_rt_mib: unaccounted as f64 / MIB,
    }
}

pub fn check_vector_limits(
    limits: &wgpu::Limits,
    width: u32,
    height: u32,
    msaa_count: u32,
    shadow_res: u32,
    ultra: bool,
    max_vram_mib: u64,
) -> Result<VramEstimate, String> {
    let max_dim = limits.max_texture_dimension_2d;
    if width > max_dim || height > max_dim || shadow_res > max_dim {
        return Err(format!(
            "LIMIT_EXCEEDED res={width}x{height} shadow={shadow_res} max_tex_dim={max_dim}"
        ));
    }
    let est = estimate_rt_vram(width, height, msaa_count, shadow_res, ultra);
    if est.total_mib > max_vram_mib as f64 {
        return Err(format!(
            "VRAM_BUDGET_GUARD est_rt_mib={:.1} max_vram_mib={max_vram_mib}",
            est.total_mib
        ));
    }
    Ok(est)
}
