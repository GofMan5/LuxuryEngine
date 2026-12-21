//! Smallest-3 `i16` quaternion animation compression (`[-1/sqrt(2), +1/sqrt(2)]`)
//! reducing rotation keyframe footprint while preserving `< 0.0005` rad accuracy.

use super::{Animation, Channel, ChannelValues, Interpolation, NodeTrs, TrsPath};
use glam::{Quat, Vec3};

const INV_SQRT2: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Smallest-3 quantized unit quaternion (`1` index byte + `3 x i16` = 8 bytes struct).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressedQuat16 {
    pub largest_idx: u8,
    pub components: [i16; 3],
}

impl CompressedQuat16 {
    pub fn encode(mut q: Quat) -> Self {
        q = if q.length_squared() > 1e-12 {
            q.normalize()
        } else {
            Quat::IDENTITY
        };
        let raw = [q.x, q.y, q.z, q.w];
        let mut largest_idx = 0usize;
        let mut best_abs = raw[0].abs();
        for (i, &v) in raw.iter().enumerate().skip(1) {
            if v.abs() > best_abs {
                best_abs = v.abs();
                largest_idx = i;
            }
        }
        let sign = if raw[largest_idx] < 0.0 { -1.0 } else { 1.0 };
        let mut components = [0i16; 3];
        let mut slot = 0usize;
        for (i, &val) in raw.iter().enumerate() {
            if i == largest_idx {
                continue;
            }
            let norm = ((val * sign) / INV_SQRT2).clamp(-1.0, 1.0);
            components[slot] = (norm * 32767.0).round() as i16;
            slot += 1;
        }
        Self {
            largest_idx: largest_idx as u8,
            components,
        }
    }

    pub fn decode(self) -> Quat {
        let mut vals = [0.0f32; 4];
        let mut sum_sq = 0.0f32;
        let mut slot = 0usize;
        for (i, out) in vals.iter_mut().enumerate() {
            if i == usize::from(self.largest_idx) {
                continue;
            }
            let f = (f32::from(self.components[slot]) / 32767.0) * INV_SQRT2;
            *out = f;
            sum_sq += f * f;
            slot += 1;
        }
        vals[usize::from(self.largest_idx) & 3] = (1.0 - sum_sq).max(0.0).sqrt();
        Quat::from_xyzw(vals[0], vals[1], vals[2], vals[3]).normalize()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CompressedValues {
    Translations(Vec<[f32; 3]>),
    Rotations(Vec<CompressedQuat16>),
    Scales(Vec<[f32; 3]>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompressedChannel {
    pub node: usize,
    pub path: TrsPath,
    pub interpolation: Interpolation,
    pub times: Vec<f32>,
    pub values: CompressedValues,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompressedClip {
    pub name: Option<String>,
    pub duration: f32,
    pub channels: Vec<CompressedChannel>,
}

impl CompressedClip {
    pub fn from_animation(anim: &Animation) -> Self {
        let channels = anim.channels.iter().map(compress_channel).collect();
        Self {
            name: anim.name.clone(),
            duration: anim.duration(),
            channels,
        }
    }

    /// Samples every compressed channel into `node_trs` using per-channel monotonic cursors.
    pub fn sample_with_cursors(
        &self,
        time: f32,
        cursors: &mut [usize],
        node_count: usize,
    ) -> Vec<Option<NodeTrs>> {
        let mut out: Vec<Option<NodeTrs>> = vec![None; node_count];
        for (idx, ch) in self.channels.iter().enumerate() {
            if ch.node >= node_count || ch.times.is_empty() {
                continue;
            }
            let cursor = cursors.get_mut(idx);
            let mut local_cursor = cursor.as_deref().copied().unwrap_or(0);
            let trs = sample_compressed_channel(ch, time, &mut local_cursor);
            if let Some(c) = cursor {
                *c = local_cursor;
            }
            let dst = out[ch.node].get_or_insert_with(NodeTrs::default);
            match ch.path {
                TrsPath::Translation => dst.translation = trs.translation,
                TrsPath::Rotation => dst.rotation = trs.rotation,
                TrsPath::Scale => dst.scale = trs.scale,
            }
        }
        out
    }
}

fn compress_channel(ch: &Channel) -> CompressedChannel {
    let values = match &ch.values {
        ChannelValues::Translations(v) => {
            CompressedValues::Translations(v.iter().map(|x| x.to_array()).collect())
        }
        ChannelValues::Rotations(q) => {
            CompressedValues::Rotations(q.iter().copied().map(CompressedQuat16::encode).collect())
        }
        ChannelValues::Scales(v) => {
            CompressedValues::Scales(v.iter().map(|x| x.to_array()).collect())
        }
    };
    CompressedChannel {
        node: ch.node,
        path: ch.path,
        interpolation: ch.interpolation,
        times: ch.times.clone(),
        values,
    }
}

fn find_bracket_with_cursor(
    times: &[f32],
    time: f32,
    cursor: &mut usize,
) -> (usize, usize, f32, f32) {
    let n = times.len();
    if n <= 1 || time <= times[0] {
        *cursor = 0;
        return (0, 0, 0.0, 0.0);
    }
    if time >= times[n - 1] {
        *cursor = n - 1;
        return (n - 1, n - 1, 0.0, 0.0);
    }
    if *cursor >= n - 1 || times[*cursor] > time {
        *cursor = times.partition_point(|&t| t <= time).saturating_sub(1);
    }
    while *cursor + 1 < n && times[*cursor + 1] <= time {
        *cursor += 1;
    }
    let i = *cursor;
    let j = (i + 1).min(n - 1);
    let dt = (times[j] - times[i]).max(1e-6);
    let alpha = ((time - times[i]) / dt).clamp(0.0, 1.0);
    (i, j, alpha, dt)
}

fn sample_compressed_channel(ch: &CompressedChannel, time: f32, cursor: &mut usize) -> NodeTrs {
    let (i, j, alpha, _dt) = find_bracket_with_cursor(&ch.times, time, cursor);
    let mut trs = NodeTrs::default();
    let val_idx = |k: usize| {
        if ch.interpolation == Interpolation::CubicSpline {
            k * 3 + 1
        } else {
            k
        }
    };
    match (&ch.values, ch.path) {
        (CompressedValues::Translations(v), TrsPath::Translation) => {
            let a = Vec3::from(v[val_idx(i)]);
            let b = Vec3::from(v[val_idx(j)]);
            trs.translation = match ch.interpolation {
                Interpolation::Step => a,
                Interpolation::Linear => a.lerp(b, alpha),
                Interpolation::CubicSpline if i == j => a,
                Interpolation::CubicSpline => super::hermite_vec3(
                    a,
                    Vec3::from(v[i * 3 + 2]),
                    b,
                    Vec3::from(v[j * 3]),
                    _dt,
                    alpha,
                ),
            };
        }
        (CompressedValues::Rotations(q), TrsPath::Rotation) => {
            let a = q[val_idx(i)].decode();
            let raw_b = q[val_idx(j)].decode();
            let b = if a.dot(raw_b) < 0.0 { -raw_b } else { raw_b };
            trs.rotation = match ch.interpolation {
                Interpolation::Step => a,
                Interpolation::Linear => a.slerp(b, alpha).normalize(),
                Interpolation::CubicSpline if i == j => a,
                Interpolation::CubicSpline => {
                    let t = alpha;
                    let t2 = t * t;
                    let t3 = t2 * t;
                    let out_tan = q[i * 3 + 2].decode();
                    let in_tan = q[j * 3].decode();
                    let av = glam::Vec4::new(a.x, a.y, a.z, a.w);
                    let bv = glam::Vec4::new(b.x, b.y, b.z, b.w);
                    let m0 = glam::Vec4::new(out_tan.x, out_tan.y, out_tan.z, out_tan.w) * _dt;
                    let m1 = glam::Vec4::new(in_tan.x, in_tan.y, in_tan.z, in_tan.w) * _dt;
                    let p = av * (2.0 * t3 - 3.0 * t2 + 1.0)
                        + m0 * (t3 - 2.0 * t2 + t)
                        + bv * (-2.0 * t3 + 3.0 * t2)
                        + m1 * (t3 - t2);
                    Quat::from_vec4(p).normalize()
                }
            };
        }
        (CompressedValues::Scales(v), TrsPath::Scale) => {
            let a = Vec3::from(v[val_idx(i)]);
            let b = Vec3::from(v[val_idx(j)]);
            trs.scale = match ch.interpolation {
                Interpolation::Step => a,
                Interpolation::Linear => a.lerp(b, alpha),
                Interpolation::CubicSpline if i == j => a,
                Interpolation::CubicSpline => super::hermite_vec3(
                    a,
                    Vec3::from(v[i * 3 + 2]),
                    b,
                    Vec3::from(v[j * 3]),
                    _dt,
                    alpha,
                ),
            };
        }
        _ => {}
    }
    trs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_3;

    #[test]
    fn cubicspline_and_step_clips_import_sample_and_compress_smallest3() {
        let orig = Quat::from_euler(glam::EulerRot::YXZ, 0.7, -0.4, FRAC_PI_3);
        let c = CompressedQuat16::encode(orig);
        let decoded = c.decode();
        let err = orig.angle_between(decoded);
        assert!(
            err < 1e-3,
            "smallest-3 rotation error {err} rad exceeded 0.001 rad"
        );

        let step_ch = Channel {
            node: 0,
            path: TrsPath::Translation,
            interpolation: Interpolation::Step,
            times: vec![0.0, 1.0, 2.0],
            values: ChannelValues::Translations(vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(5.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
            ]),
        };
        let mut cursor = 0;
        assert_eq!(
            step_ch
                .sample_with_cursor(0.95, &mut cursor)
                .unwrap()
                .translation
                .x,
            0.0
        );
        assert_eq!(
            step_ch
                .sample_with_cursor(1.05, &mut cursor)
                .unwrap()
                .translation
                .x,
            5.0
        );

        let spline_ch = Channel {
            node: 0,
            path: TrsPath::Translation,
            interpolation: Interpolation::CubicSpline,
            times: vec![0.0, 1.0],
            values: ChannelValues::Translations(vec![
                Vec3::ZERO,
                Vec3::ZERO,
                Vec3::new(0.0, 4.0, 0.0), // key 0: in=0, v=0, out=(0,4,0)
                Vec3::new(0.0, -4.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::ZERO, // key 1: in=(0,-4,0), v=(10,0,0), out=0
            ]),
        };
        let mid = spline_ch.sample(0.5).unwrap().translation;
        assert!(
            (mid.x - 5.0).abs() < 1e-4 && mid.y > 0.5,
            "unexpected hermite midpoint {mid:?}"
        );

        let anim = Animation {
            name: Some("test_clip".into()),
            channels: vec![spline_ch],
        };
        let clip = CompressedClip::from_animation(&anim);
        let mut cursors = vec![0];
        let pose = clip.sample_with_cursors(0.5, &mut cursors, 1);
        assert!((pose[0].unwrap().translation.y - mid.y).abs() < 1e-4);
    }
}
