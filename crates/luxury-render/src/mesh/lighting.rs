//! Analytical local point/spot lights, byte packing, and deterministic prioritization.

use std::io;

use super::invalid;

pub const MAX_LOCAL_LIGHTS: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LocalLightKind {
    Point,
    Spot {
        direction: [f32; 3],
        inner_cos: f32,
        outer_cos: f32,
    },
}

/// Analytical local point or spot light shaded in linear HDR space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalLight {
    pub position: [f32; 3],
    pub radius: f32,
    pub color: [f32; 3],
    pub intensity: f32,
    pub kind: LocalLightKind,
}

impl LocalLight {
    pub fn validate(&self) -> io::Result<()> {
        if !self
            .position
            .iter()
            .chain(&self.color)
            .all(|v| v.is_finite())
            || !self.radius.is_finite()
            || self.radius <= 0.0
            || !self.intensity.is_finite()
            || self.intensity < 0.0
        {
            return Err(invalid("Local light parameters invalid"));
        }
        if let LocalLightKind::Spot {
            direction,
            inner_cos,
            outer_cos,
        } = self.kind
            && (!direction.iter().all(|v| v.is_finite())
                || direction.iter().map(|v| v * v).sum::<f32>() <= 1e-12
                || !inner_cos.is_finite()
                || !outer_cos.is_finite()
                || inner_cos < outer_cos)
        {
            return Err(invalid("Spot light direction/angles invalid"));
        }
        Ok(())
    }
}

pub(crate) fn write_local_lights_bytes_into(
    lights: &[LocalLight],
    out: &mut Vec<u8>,
) -> io::Result<()> {
    if lights.len() > MAX_LOCAL_LIGHTS {
        return Err(invalid("Too many local lights (max 1024)"));
    }
    let slots = lights.len().max(1);
    out.clear();
    out.reserve(16 + slots * 64);
    let count = lights.len() as u32;
    for v in [count, 0, 0, 0] {
        out.extend_from_slice(&v.to_ne_bytes());
    }
    if lights.is_empty() {
        out.extend_from_slice(&[0u8; 64]);
        return Ok(());
    }
    for light in lights {
        light.validate()?;
        let (dir, inner_cos, outer_cos, is_spot) = match light.kind {
            LocalLightKind::Point => ([0.0, -1.0, 0.0], -1.0f32, -1.0f32, 0.0f32),
            LocalLightKind::Spot {
                direction,
                inner_cos,
                outer_cos,
            } => {
                let len = (direction[0] * direction[0]
                    + direction[1] * direction[1]
                    + direction[2] * direction[2])
                    .sqrt()
                    .max(1e-6);
                (
                    [direction[0] / len, direction[1] / len, direction[2] / len],
                    inner_cos,
                    outer_cos,
                    1.0f32,
                )
            }
        };
        let floats = [
            light.position[0],
            light.position[1],
            light.position[2],
            light.radius,
            light.color[0],
            light.color[1],
            light.color[2],
            light.intensity,
            dir[0],
            dir[1],
            dir[2],
            is_spot,
            inner_cos,
            outer_cos,
            0.0,
            0.0,
        ];
        for v in floats {
            out.extend_from_slice(&v.to_ne_bytes());
        }
    }
    Ok(())
}

/// Deterministically prioritizes up to `max_count` finite local lights ranked
/// by `intensity / (dist_sq + 1.0)` relative to `camera_pos` (ties broken by input
/// order), returning `(kept, dropped_count)` for scenes exceeding `MAX_LOCAL_LIGHTS`.
pub fn prioritize_local_lights(
    lights: &[LocalLight],
    camera_pos: [f32; 3],
    max_count: usize,
) -> (Vec<LocalLight>, usize) {
    if lights.len() <= max_count {
        return (lights.to_vec(), 0);
    }
    let mut ranked: Vec<(f32, usize)> = lights
        .iter()
        .enumerate()
        .filter_map(|(idx, l)| {
            let valid = l.validate().is_ok();
            if !valid {
                return None;
            }
            let dx = l.position[0] - camera_pos[0];
            let dy = l.position[1] - camera_pos[1];
            let dz = l.position[2] - camera_pos[2];
            let dist_sq = dx * dx + dy * dy + dz * dz;
            let score = l.intensity / (dist_sq + 1.0);
            Some((score, idx))
        })
        .collect();
    ranked.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let keep = max_count.min(ranked.len());
    let kept = ranked[..keep].iter().map(|&(_, idx)| lights[idx]).collect();
    let dropped = lights.len().saturating_sub(keep);
    (kept, dropped)
}
