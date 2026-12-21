//! Cascaded directional shadow configuration, validation, uniform packing,
//! and camera/matrix projection utilities shared across render passes.

use crate::mesh::IDENTITY_MODEL_MATRIX;
use std::io;

pub const MAX_SHADOW_CASCADES: usize = 4;
pub(crate) const SHADOW_UNIFORM_BYTES: u64 = 72 * 4;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Cascaded directional shadow maps paired with primary near [`DirectionalShadow`].
/// Supports 2-cascade (legacy) or 4-cascade texel-snapped CSM (`0..16..60..200..700m`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowCascade {
    /// Cascade 1 orthographic world-to-light transform (`[0, 1]` WebGPU depth).
    pub light_view_projection: [[f32; 4]; 4],
    /// Distance in metres from the camera beyond which fragments blend into cascade 1.
    pub split_distance: f32,
    /// Optional cascade 2 and cascade 3 transforms for 4-cascade CSM.
    pub extra_transforms: [[[f32; 4]; 4]; 2],
    /// Optional split distances `(split_1_to_2, split_2_to_3)` in metres.
    pub extra_splits: [f32; 2],
}

impl ShadowCascade {
    /// Constructs a 2-cascade descriptor (`0`: near `DirectionalShadow`, `1`: far).
    pub fn new(light_view_projection: [[f32; 4]; 4], split_distance: f32) -> Self {
        Self {
            light_view_projection,
            split_distance,
            extra_transforms: [IDENTITY_MODEL_MATRIX; 2],
            extra_splits: [0.0; 2],
        }
    }

    /// Constructs a 4-cascade descriptor (`0`: primary near `DirectionalShadow`, `1..=3`: extra).
    pub fn four_cascades(
        cascade1_vp: [[f32; 4]; 4],
        split0: f32,
        cascade2_vp: [[f32; 4]; 4],
        split1: f32,
        cascade3_vp: [[f32; 4]; 4],
        split2: f32,
    ) -> Self {
        Self {
            light_view_projection: cascade1_vp,
            split_distance: split0,
            extra_transforms: [cascade2_vp, cascade3_vp],
            extra_splits: [split1, split2],
        }
    }

    /// Active cascade layer count (`2` or `4`).
    pub fn active_count(&self) -> usize {
        if self.extra_splits[0] > self.split_distance && self.extra_splits[1] > self.extra_splits[0]
        {
            4
        } else {
            2
        }
    }

    pub(crate) fn validate(&self) -> io::Result<()> {
        validate_affine_light_matrix(&self.light_view_projection)?;
        if !self.split_distance.is_finite() || self.split_distance <= 0.0 {
            return Err(invalid("Shadow cascade split distance must be positive"));
        }
        if self.active_count() == 4 {
            for mat in &self.extra_transforms {
                validate_affine_light_matrix(mat)?;
            }
            if !self.extra_splits[0].is_finite() || !self.extra_splits[1].is_finite() {
                return Err(invalid(
                    "Extra shadow cascade split distances must be finite",
                ));
            }
        }
        Ok(())
    }
}

/// One square directional shadow map (primary cascade 0) for the lit mesh pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirectionalShadow {
    /// Column-major orthographic world-to-light clip transform (`[0, 1]` depth).
    pub light_view_projection: [[f32; 4]; 4],
    /// Width and height of the map in texels (`1..=2048` and within device limits).
    pub resolution: u32,
    /// Receiver offset subtracted before depth comparison in `[0, 1]`.
    pub depth_bias: f32,
}

impl DirectionalShadow {
    pub const MAX_RESOLUTION: u32 = 2048;

    pub(crate) fn validate(&self, max_texture_dimension: u32) -> io::Result<()> {
        if !(1..=Self::MAX_RESOLUTION.min(max_texture_dimension)).contains(&self.resolution) {
            return Err(invalid(
                "Shadow resolution must be nonzero and within 2048 and device limits",
            ));
        }
        if !(0.0..=1.0).contains(&self.depth_bias) {
            return Err(invalid("Shadow depth bias must be finite and in 0..=1"));
        }
        validate_affine_light_matrix(&self.light_view_projection)
    }

    #[cfg(test)]
    pub(crate) fn uniform_bytes(&self) -> Vec<u8> {
        self.light_view_projection
            .iter()
            .flatten()
            .copied()
            .chain([self.depth_bias, 0.0, 0.0, 0.0])
            .flat_map(f32::to_ne_bytes)
            .collect()
    }

    pub(crate) fn pass_uniform_bytes(
        &self,
        cascade: Option<&ShadowCascade>,
    ) -> [u8; SHADOW_UNIFORM_BYTES as usize] {
        let m = self.light_view_projection;
        let col0_len = (m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2]).sqrt();
        let col1_len = (m[1][0] * m[1][0] + m[1][1] * m[1][1] + m[1][2] * m[1][2]).sqrt();
        let min_scale = col0_len.min(col1_len).max(1e-6);
        let world_texel = (2.0 / min_scale) / (self.resolution.max(1) as f32);
        let base_bias = self.depth_bias;
        let slope_bias = self.depth_bias * 1.5;
        let normal_bias = (world_texel * 0.85).clamp(0.0005, 0.05);
        let texel_size = 1.0 / (self.resolution.max(1) as f32);
        let (mats, splits, count) = match cascade {
            Some(c) => (
                [
                    self.light_view_projection,
                    c.light_view_projection,
                    c.extra_transforms[0],
                    c.extra_transforms[1],
                ],
                [c.split_distance, c.extra_splits[0], c.extra_splits[1]],
                c.active_count() as f32,
            ),
            None => (
                [
                    self.light_view_projection,
                    IDENTITY_MODEL_MATRIX,
                    IDENTITY_MODEL_MATRIX,
                    IDENTITY_MODEL_MATRIX,
                ],
                [0.0, 0.0, 0.0],
                1.0f32,
            ),
        };
        let mut out = [0u8; SHADOW_UNIFORM_BYTES as usize];
        let mut off = 0usize;
        for mat in &mats {
            for col in mat {
                for &v in col {
                    out[off..off + 4].copy_from_slice(&v.to_ne_bytes());
                    off += 4;
                }
            }
        }
        for v in [
            base_bias,
            slope_bias,
            normal_bias,
            texel_size,
            splits[0],
            splits[1],
            splits[2],
            count,
        ] {
            out[off..off + 4].copy_from_slice(&v.to_ne_bytes());
            off += 4;
        }
        debug_assert_eq!(off, SHADOW_UNIFORM_BYTES as usize);
        out
    }
}

pub(crate) fn compute_view_frame_bounds(
    inv_vp: &[[f32; 4]; 4],
    camera_pos: [f32; 3],
) -> ([f32; 3], f32, f32) {
    let unproj = |z: f32| -> [f32; 3] {
        let x = inv_vp[2][0] * z + inv_vp[3][0];
        let y = inv_vp[2][1] * z + inv_vp[3][1];
        let pz = inv_vp[2][2] * z + inv_vp[3][2];
        let w = inv_vp[2][3] * z + inv_vp[3][3];
        let inv_w = if w.abs() > 1e-8 && w.is_finite() {
            1.0 / w
        } else {
            1.0
        };
        [x * inv_w, y * inv_w, pz * inv_w]
    };
    let p_near = unproj(0.0);
    let p_far = unproj(1.0);
    let dx = p_far[0] - p_near[0];
    let dy = p_far[1] - p_near[1];
    let dz = p_far[2] - p_near[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    let fwd = if len > 1e-6 && len.is_finite() {
        [dx / len, dy / len, dz / len]
    } else {
        [0.0, 0.0, -1.0]
    };
    let dot_near = (p_near[0] - camera_pos[0]) * fwd[0]
        + (p_near[1] - camera_pos[1]) * fwd[1]
        + (p_near[2] - camera_pos[2]) * fwd[2];
    let dot_far = (p_far[0] - camera_pos[0]) * fwd[0]
        + (p_far[1] - camera_pos[1]) * fwd[1]
        + (p_far[2] - camera_pos[2]) * fwd[2];
    let z_near = if dot_near.is_finite() {
        dot_near.max(0.05)
    } else {
        0.05
    };
    let z_far = if dot_far.is_finite() {
        dot_far.max(z_near + 1.0)
    } else {
        z_near + 100.0
    };
    (fwd, z_near, z_far)
}

fn validate_affine_light_matrix(matrix: &[[f32; 4]; 4]) -> io::Result<()> {
    if !matrix.iter().flatten().all(|value| value.is_finite())
        || matrix[0][3] != 0.0
        || matrix[1][3] != 0.0
        || matrix[2][3] != 0.0
        || matrix[3][3] != 1.0
    {
        return Err(invalid("Shadow light transform must be finite and affine"));
    }
    let [a, b, c, _] = matrix.map(|column| column.map(f64::from));
    let determinant = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0]);
    if determinant == 0.0 {
        return Err(invalid("Shadow light transform must be nondegenerate"));
    }
    Ok(())
}

pub(crate) fn invert_4x4(m: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let a = [
        f64::from(m[0][0]),
        f64::from(m[0][1]),
        f64::from(m[0][2]),
        f64::from(m[0][3]),
        f64::from(m[1][0]),
        f64::from(m[1][1]),
        f64::from(m[1][2]),
        f64::from(m[1][3]),
        f64::from(m[2][0]),
        f64::from(m[2][1]),
        f64::from(m[2][2]),
        f64::from(m[2][3]),
        f64::from(m[3][0]),
        f64::from(m[3][1]),
        f64::from(m[3][2]),
        f64::from(m[3][3]),
    ];
    let mut inv = [0.0f64; 16];
    inv[0] = a[5] * a[10] * a[15] - a[5] * a[11] * a[14] - a[9] * a[6] * a[15]
        + a[9] * a[7] * a[14]
        + a[13] * a[6] * a[11]
        - a[13] * a[7] * a[10];
    inv[4] = -a[4] * a[10] * a[15] + a[4] * a[11] * a[14] + a[8] * a[6] * a[15]
        - a[8] * a[7] * a[14]
        - a[12] * a[6] * a[11]
        + a[12] * a[7] * a[10];
    inv[8] = a[4] * a[9] * a[15] - a[4] * a[11] * a[13] - a[8] * a[5] * a[15]
        + a[8] * a[7] * a[13]
        + a[12] * a[5] * a[11]
        - a[12] * a[7] * a[9];
    inv[12] = -a[4] * a[9] * a[14] + a[4] * a[10] * a[13] + a[8] * a[5] * a[14]
        - a[8] * a[6] * a[13]
        - a[12] * a[5] * a[10]
        + a[12] * a[6] * a[9];
    inv[1] = -a[1] * a[10] * a[15] + a[1] * a[11] * a[14] + a[9] * a[2] * a[15]
        - a[9] * a[3] * a[14]
        - a[13] * a[2] * a[11]
        + a[13] * a[3] * a[10];
    inv[5] = a[0] * a[10] * a[15] - a[0] * a[11] * a[14] - a[8] * a[2] * a[15]
        + a[8] * a[3] * a[14]
        + a[12] * a[2] * a[11]
        - a[12] * a[3] * a[10];
    inv[9] = -a[0] * a[9] * a[15] + a[0] * a[11] * a[13] + a[8] * a[1] * a[15]
        - a[8] * a[3] * a[13]
        - a[12] * a[1] * a[11]
        + a[12] * a[3] * a[9];
    inv[13] = a[0] * a[9] * a[14] - a[0] * a[10] * a[13] - a[8] * a[1] * a[14]
        + a[8] * a[2] * a[13]
        + a[12] * a[1] * a[10]
        - a[12] * a[2] * a[9];
    inv[2] = a[1] * a[6] * a[15] - a[1] * a[7] * a[14] - a[5] * a[2] * a[15]
        + a[5] * a[3] * a[14]
        + a[13] * a[2] * a[7]
        - a[13] * a[3] * a[6];
    inv[6] = -a[0] * a[6] * a[15] + a[0] * a[7] * a[14] + a[4] * a[2] * a[15]
        - a[4] * a[3] * a[14]
        - a[12] * a[2] * a[7]
        + a[12] * a[3] * a[6];
    inv[10] = a[0] * a[5] * a[15] - a[0] * a[7] * a[13] - a[4] * a[1] * a[15]
        + a[4] * a[3] * a[13]
        + a[12] * a[1] * a[7]
        - a[12] * a[3] * a[5];
    inv[14] = -a[0] * a[5] * a[14] + a[0] * a[6] * a[13] + a[4] * a[1] * a[14]
        - a[4] * a[2] * a[13]
        - a[12] * a[1] * a[6]
        + a[12] * a[2] * a[5];
    inv[3] = -a[1] * a[6] * a[11] + a[1] * a[7] * a[10] + a[5] * a[2] * a[11]
        - a[5] * a[3] * a[10]
        - a[9] * a[2] * a[7]
        + a[9] * a[3] * a[6];
    inv[7] = a[0] * a[6] * a[11] - a[0] * a[7] * a[10] - a[4] * a[2] * a[11]
        + a[4] * a[3] * a[10]
        + a[8] * a[2] * a[7]
        - a[8] * a[3] * a[6];
    inv[11] = -a[0] * a[5] * a[11] + a[0] * a[7] * a[9] + a[4] * a[1] * a[11]
        - a[4] * a[3] * a[9]
        - a[8] * a[1] * a[7]
        + a[8] * a[3] * a[5];
    inv[15] = a[0] * a[5] * a[10] - a[0] * a[6] * a[9] - a[4] * a[1] * a[10]
        + a[4] * a[2] * a[9]
        + a[8] * a[1] * a[6]
        - a[8] * a[2] * a[5];
    let det = a[0] * inv[0] + a[1] * inv[4] + a[2] * inv[8] + a[3] * inv[12];
    if det.abs() < 1e-18 || !det.is_finite() {
        return IDENTITY_MODEL_MATRIX;
    }
    let idet = 1.0 / det;
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = (inv[c * 4 + r] * idet) as f32;
        }
    }
    out
}
