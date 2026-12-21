//! Surface impact, scorch, and footstep ring buffer emitting oriented 3D decals.

use glam::{Quat, Vec3};
use luxury_render::OrientedBox3;
use std::collections::VecDeque;

pub const MAX_DECALS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecalKind {
    BulletImpact,
    Footstep,
    Scorch,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decal3D {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub half_size: f32,
    pub kind: DecalKind,
    pub age_secs: f32,
    pub lifetime_secs: f32,
}

/// Fixed-capacity FIFO decal ring buffer with fade-out and surface-normal alignment.
#[derive(Debug, Default, Clone)]
pub struct DecalRing3D {
    decals: VecDeque<Decal3D>,
}

impl DecalRing3D {
    pub fn spawn(
        &mut self,
        position: [f32; 3],
        normal: [f32; 3],
        half_size: f32,
        kind: DecalKind,
        lifetime_secs: f32,
    ) {
        if self.decals.len() >= MAX_DECALS {
            self.decals.pop_front();
        }
        let n = Vec3::from_array(normal).normalize_or(Vec3::Y);
        // Offset 8mm along normal to avoid z-fighting on planar colliders.
        let p = Vec3::from_array(position) + n * 0.008;
        self.decals.push_back(Decal3D {
            position: p.to_array(),
            normal: n.to_array(),
            half_size: half_size.clamp(0.03, 2.0),
            kind,
            age_secs: 0.0,
            lifetime_secs: lifetime_secs.max(0.25),
        });
    }

    pub fn step(&mut self, dt_secs: f32) {
        if dt_secs <= 0.0 {
            return;
        }
        for d in &mut self.decals {
            d.age_secs += dt_secs;
        }
        self.decals.retain(|d| d.age_secs < d.lifetime_secs);
    }

    pub fn clear(&mut self) {
        self.decals.clear();
    }

    pub fn len(&self) -> usize {
        self.decals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.decals.is_empty()
    }

    pub fn emit_boxes(&self) -> Vec<OrientedBox3> {
        self.decals
            .iter()
            .map(|d| {
                let n = Vec3::from_array(d.normal).normalize_or(Vec3::Y);
                let rot = Quat::from_rotation_arc(Vec3::Y, n);
                let fade = (1.0 - d.age_secs / d.lifetime_secs).clamp(0.0, 1.0);
                let rgb = match d.kind {
                    DecalKind::BulletImpact => [0.18, 0.16, 0.14],
                    DecalKind::Footstep => [0.22, 0.20, 0.18],
                    DecalKind::Scorch => [0.09, 0.08, 0.07],
                };
                OrientedBox3 {
                    center: d.position,
                    half_extents: [d.half_size, 0.006, d.half_size],
                    rotation_xyzw: rot.to_array(),
                    tint: [rgb[0], rgb[1], rgb[2], 0.85 * fade],
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decal_ring_spawns_fades_and_orients_to_surface_normal() {
        let mut ring = DecalRing3D::default();
        ring.spawn(
            [1.0, 2.0, 3.0],
            [1.0, 0.0, 0.0],
            0.2,
            DecalKind::BulletImpact,
            2.0,
        );
        assert_eq!(ring.len(), 1);
        let boxes = ring.emit_boxes();
        assert_eq!(boxes.len(), 1);
        assert!(boxes[0].center[0] > 1.0);

        ring.step(1.0);
        assert_eq!(ring.len(), 1);
        ring.step(1.5);
        assert!(ring.is_empty());
    }
}
