//! Normalized 6-plane camera frustum and affine AABB projection helpers.

/// Normalized 6-plane camera frustum extracted from a column-major WebGPU
/// `view_projection` matrix (`z` in `0..=w`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrustumPlanes {
    pub planes: [[f32; 4]; 6],
}

impl FrustumPlanes {
    /// Extracts normalized left/right/bottom/top/near/far planes from a
    /// column-major WebGPU `view_projection` matrix.
    pub fn from_view_projection(vp: [[f32; 4]; 4]) -> Self {
        let row = |r: usize| [vp[0][r], vp[1][r], vp[2][r], vp[3][r]];
        let r0 = row(0);
        let r1 = row(1);
        let r2 = row(2);
        let r3 = row(3);
        let raw = [
            [r3[0] + r0[0], r3[1] + r0[1], r3[2] + r0[2], r3[3] + r0[3]],
            [r3[0] - r0[0], r3[1] - r0[1], r3[2] - r0[2], r3[3] - r0[3]],
            [r3[0] + r1[0], r3[1] + r1[1], r3[2] + r1[2], r3[3] + r1[3]],
            [r3[0] - r1[0], r3[1] - r1[1], r3[2] - r1[2], r3[3] - r1[3]],
            [r2[0], r2[1], r2[2], r2[3]],
            [r3[0] - r2[0], r3[1] - r2[1], r3[2] - r2[2], r3[3] - r2[3]],
        ];
        let mut planes = [[0.0f32; 4]; 6];
        for (dst, p) in planes.iter_mut().zip(raw) {
            let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            if len > 1e-12 && len.is_finite() {
                *dst = [p[0] / len, p[1] / len, p[2] / len, p[3] / len];
            } else {
                *dst = [0.0, 0.0, 0.0, 1.0];
            }
        }
        Self { planes }
    }

    /// Returns `true` when the world-space AABB `[min, max]` touches or lies
    /// inside all 6 frustum planes.
    pub fn intersects_aabb(&self, min: [f32; 3], max: [f32; 3]) -> bool {
        for &[a, b, c, d] in &self.planes {
            let px = if a >= 0.0 { max[0] } else { min[0] };
            let py = if b >= 0.0 { max[1] } else { min[1] };
            let pz = if c >= 0.0 { max[2] } else { min[2] };
            if a * px + b * py + c * pz + d < 0.0 {
                return false;
            }
        }
        true
    }
}

/// Transforms a local-space AABB `[min, max]` by a column-major affine matrix
/// into a tight conservative world-space AABB.
pub fn transform_local_aabb(
    local_bounds: [[f32; 3]; 2],
    model: &[[f32; 4]; 4],
) -> ([f32; 3], [f32; 3]) {
    let min = local_bounds[0];
    let max = local_bounds[1];
    let lc = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    let lh = [
        (max[0] - min[0]) * 0.5,
        (max[1] - min[1]) * 0.5,
        (max[2] - min[2]) * 0.5,
    ];
    let mut wc = [0.0f32; 3];
    let mut wh = [0.0f32; 3];
    for r in 0..3 {
        wc[r] = model[0][r] * lc[0] + model[1][r] * lc[1] + model[2][r] * lc[2] + model[3][r];
        wh[r] = model[0][r].abs() * lh[0] + model[1][r].abs() * lh[1] + model[2][r].abs() * lh[2];
    }
    (
        [wc[0] - wh[0], wc[1] - wh[1], wc[2] - wh[2]],
        [wc[0] + wh[0], wc[1] + wh[1], wc[2] + wh[2]],
    )
}
