//! Zero-allocation per-frame timing, draw/state-switch telemetry, and ABA-safe
//! validation memoization for immutable `Arc` mesh/texture payloads.

use crate::mesh::{MeshDraw, MeshInstance, PbrMaterialTextures, SkinVertex};
use crate::sprite::SpriteTexture;
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    io,
    sync::{Arc, Weak},
};

/// Fast non-cryptographic hasher for internal engine-generated `u64`/`(u64, u64)`
/// cache keys (avoids `SipHash` overhead on per-frame 5k-10k instance passes).
#[derive(Default)]
pub(crate) struct FastKeyHasher(u64);

impl Hasher for FastKeyHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = h.rotate_left(5) ^ u64::from(b);
            h = h.wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

pub(crate) type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastKeyHasher>>;

/// Per-frame CPU phase timings and GPU submission counters populated only when
/// metrics collection is enabled (`Renderer::set_metrics_enabled(true)`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RenderFrameMetrics {
    pub validate_ms: f64,
    pub acquire_ms: f64,
    pub prepare_ms: f64,
    pub encode_ms: f64,
    pub submit_ms: f64,
    pub present_ms: f64,
    pub poll_ms: f64,
    pub draw_calls: u32,
    pub indirect_draws: u32,
    pub pipeline_switches: u32,
    pub bind_group_switches: u32,
    pub cpu_to_gpu_bytes: u64,
    pub write_buffer_calls: u32,
    pub surface_validates: u32,
    pub submitted_instances: u32,
    pub culled_instances: u32,
}

impl RenderFrameMetrics {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    #[inline]
    pub(crate) fn add_draw(&mut self, indirect: bool) {
        if indirect {
            self.indirect_draws = self.indirect_draws.saturating_add(1);
        } else {
            self.draw_calls = self.draw_calls.saturating_add(1);
        }
    }

    #[inline]
    pub(crate) fn add_pipeline(&mut self) {
        self.pipeline_switches = self.pipeline_switches.saturating_add(1);
    }

    #[inline]
    pub(crate) fn add_bind_group(&mut self) {
        self.bind_group_switches = self.bind_group_switches.saturating_add(1);
    }

    #[inline]
    pub(crate) fn add_upload(&mut self, bytes: u64) {
        self.cpu_to_gpu_bytes = self.cpu_to_gpu_bytes.saturating_add(bytes);
        self.write_buffer_calls = self.write_buffer_calls.saturating_add(1);
    }

    #[inline]
    pub(crate) fn add_write_buffer_call(&mut self, count: u32) {
        self.write_buffer_calls = self.write_buffer_calls.saturating_add(count);
    }
}

/// Reusable scratch + `Weak`-keyed validation cache for `MeshInstance` payloads.
/// Prevents ABA address reuse because `Weak` keeps the allocation slot live while
/// the caller's `Arc` exists; any newly allocated replacement triggers full re-validation.
#[derive(Default)]
pub(crate) struct ValidatedSurfaceCache {
    frame_stamp: u64,
    geoms: FastMap<u64, (Weak<MeshDraw>, usize, usize, u64)>,
    textures: FastMap<u64, (Weak<SpriteTexture>, usize, u64)>,
    skins: FastMap<u64, (Weak<Vec<SkinVertex>>, usize)>,
    materials: FastMap<u64, Weak<PbrMaterialTextures>>,
    last_geom: Option<(u64, *const MeshDraw, usize, usize, u64)>,
    last_tex: Option<(u64, *const SpriteTexture, usize, u64)>,
    #[cfg(test)]
    pub(crate) full_mesh_validations: usize,
}

#[inline]
fn f32_all_finite_mat4_mat3(model: &[[f32; 4]; 4], normal: &[[f32; 3]; 3]) -> bool {
    let mut bad = 0u32;
    for col in model {
        for &v in col {
            bad |= u32::from((v.to_bits() & 0x7f80_0000) == 0x7f80_0000);
        }
    }
    for col in normal {
        for &v in col {
            bad |= u32::from((v.to_bits() & 0x7f80_0000) == 0x7f80_0000);
        }
    }
    bad == 0
}

impl ValidatedSurfaceCache {
    pub(crate) fn begin_frame(&mut self) {
        self.frame_stamp = self.frame_stamp.wrapping_add(1);
        if self.frame_stamp == 0 {
            self.frame_stamp = 1;
            self.last_geom = None;
            self.last_tex = None;
            for entry in self.geoms.values_mut() {
                entry.3 = 0;
            }
            for entry in self.textures.values_mut() {
                entry.2 = 0;
            }
        }
        if self.geoms.len() > 4096 {
            self.last_geom = None;
            self.geoms.retain(|_, (w, _, _, _)| w.strong_count() > 0);
        }
        if self.textures.len() > 4096 {
            self.last_tex = None;
            self.textures.retain(|_, (w, _, _)| w.strong_count() > 0);
        }
        if self.skins.len() > 2048 {
            self.skins.retain(|_, (w, _)| w.strong_count() > 0);
        }
        if self.materials.len() > 2048 {
            self.materials.retain(|_, w| w.strong_count() > 0);
        }
    }

    pub(crate) fn validate_instance(
        &mut self,
        inst: &MeshInstance,
    ) -> io::Result<(bool, usize, usize, bool, usize)> {
        if !f32_all_finite_mat4_mat3(&inst.model_matrix, &inst.normal_matrix) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Mesh instance transform contains non-finite values",
            ));
        }

        let stamp = self.frame_stamp;
        let inst_mesh_ptr = Arc::as_ptr(&inst.mesh);
        let (verts, indices, new_geom) = if !inst.dynamic_geometry
            && let Some((id, ptr, v, i, last_s)) = self.last_geom
            && id == inst.geometry_id
            && ptr == inst_mesh_ptr
            && last_s == stamp
        {
            (v, i, false)
        } else {
            // While `Weak` stays in `self.geoms`, the `ArcInner` allocation cannot be freed/reused,
            // so pointer equality against the caller's live `Arc` guarantees the exact same object.
            match self.geoms.get_mut(&inst.geometry_id) {
                Some((w, v, i, last_stamp))
                    if !inst.dynamic_geometry && w.as_ptr() == inst_mesh_ptr =>
                {
                    let first_this_frame = *last_stamp != stamp;
                    *last_stamp = stamp;
                    self.last_geom = Some((inst.geometry_id, inst_mesh_ptr, *v, *i, stamp));
                    (*v, *i, first_this_frame)
                }
                _ => {
                    #[cfg(test)]
                    {
                        self.full_mesh_validations += 1;
                    }
                    inst.mesh.validate()?;
                    let v = inst.mesh.vertices.len();
                    let i = inst.mesh.indices.len();
                    if !inst.dynamic_geometry {
                        self.geoms
                            .insert(inst.geometry_id, (Arc::downgrade(&inst.mesh), v, i, stamp));
                        self.last_geom = Some((inst.geometry_id, inst_mesh_ptr, v, i, stamp));
                    }
                    (v, i, true)
                }
            }
        };

        let inst_tex_ptr = Arc::as_ptr(&inst.texture);
        let (tex_bytes, new_tex) = if let Some((id, ptr, b, last_s)) = self.last_tex
            && id == inst.texture_id
            && ptr == inst_tex_ptr
            && last_s == stamp
        {
            (b, false)
        } else {
            match self.textures.get_mut(&inst.texture_id) {
                Some((w, b, last_stamp)) if w.as_ptr() == inst_tex_ptr => {
                    let first_this_frame = *last_stamp != stamp;
                    *last_stamp = stamp;
                    self.last_tex = Some((inst.texture_id, inst_tex_ptr, *b, stamp));
                    (*b, first_this_frame)
                }
                _ => {
                    let tex = &inst.texture;
                    if !(1..=2048).contains(&tex.width)
                        || !(1..=2048).contains(&tex.height)
                        || (tex.width * tex.height * 4) as usize != tex.rgba.len()
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "Mesh instance texture has invalid RGBA dimensions",
                        ));
                    }
                    let b = tex.rgba.len();
                    self.textures
                        .insert(inst.texture_id, (Arc::downgrade(&inst.texture), b, stamp));
                    self.last_tex = Some((inst.texture_id, inst_tex_ptr, b, stamp));
                    (b, true)
                }
            }
        };

        match (&inst.skin_vertices, &inst.skin_matrices) {
            (Some(sverts), Some(mats)) => {
                if sverts.len() != verts {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Mesh instance skin vertices length mismatches mesh vertices",
                    ));
                }
                let skin_hit = self.skins.get(&inst.geometry_id).is_some_and(|(w, len)| {
                    w.as_ptr() == Arc::as_ptr(sverts) && *len == verts && w.strong_count() > 0
                });
                if !skin_hit {
                    for sv in sverts.iter() {
                        if sv
                            .joints
                            .iter()
                            .any(|&j| usize::from(j) >= crate::mesh::MAX_SKIN_JOINTS)
                            || sv.weights.iter().any(|w| !w.is_finite() || *w < 0.0)
                        {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidInput,
                                "Mesh instance skin vertex out of range",
                            ));
                        }
                    }
                    self.skins
                        .insert(inst.geometry_id, (Arc::downgrade(sverts), verts));
                }
                let mut bad = 0u32;
                for mat in mats.iter() {
                    for col in mat {
                        for &v in col {
                            bad |= u32::from((v.to_bits() & 0x7f80_0000) == 0x7f80_0000);
                        }
                    }
                }
                if bad != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Mesh instance skin palette contains non-finite values",
                    ));
                }
            }
            (None, None) => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Mesh instance skin vertices and matrices must both be present or absent",
                ));
            }
        }

        if let Some(mat) = &inst.material {
            let mat_key = mat.cache_key(inst.texture_id);
            let mat_hit = self
                .materials
                .get(&mat_key)
                .is_some_and(|w| w.as_ptr() == Arc::as_ptr(mat) && w.strong_count() > 0);
            if !mat_hit {
                mat.validate()?;
                self.materials.insert(mat_key, Arc::downgrade(mat));
            }
        }

        Ok((new_geom, verts, indices, new_tex, tex_bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        IDENTITY_MODEL_MATRIX, IDENTITY_NORMAL_MATRIX, MeshVertex, offscreen::FrameSize,
        validate_surface_3d_budget_cached,
    };

    fn sample_instance(geometry_id: u64, bad_vertex: bool) -> MeshInstance {
        let v0 = MeshVertex {
            world: [if bad_vertex { f32::NAN } else { 0.0 }, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: [0.0, 0.0],
            base_color: [1.0; 4],
            metallic: 0.0,
            roughness: 0.5,
        };
        let mut v1 = v0;
        v1.world = [1.0, 0.0, 0.0];
        let mut v2 = v0;
        v2.world = [0.0, 1.0, 0.0];
        MeshInstance {
            geometry_id,
            texture_id: 10,
            mesh: Arc::new(MeshDraw {
                vertices: vec![v0, v1, v2],
                indices: vec![0, 1, 2],
            }),
            texture: Arc::new(SpriteTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }),
            texture_mips: None,
            model_matrix: IDENTITY_MODEL_MATRIX,
            normal_matrix: IDENTITY_NORMAL_MATRIX,
            dynamic_geometry: false,
            local_bounds: None,
            visible_in_camera: true,
            skin_vertices: None,
            skin_matrices: None,
            material: None,
        }
    }

    #[test]
    fn validated_surface_cache_skips_unchanged_arc_and_revalidates_replacement() {
        let mut cache = ValidatedSurfaceCache::default();
        let size = FrameSize::new(1280, 720).unwrap();
        let inst = sample_instance(42, false);

        validate_surface_3d_budget_cached(&mut cache, size, &[], std::slice::from_ref(&inst))
            .unwrap();
        assert_eq!(cache.full_mesh_validations, 1);

        // Second frame with same Arc skips full mesh validation.
        validate_surface_3d_budget_cached(&mut cache, size, &[], std::slice::from_ref(&inst))
            .unwrap();
        assert_eq!(cache.full_mesh_validations, 1);

        // Replacing Arc under the same geometry_id forces full re-validation and rejects NaN.
        let bad = sample_instance(42, true);
        let err = validate_surface_3d_budget_cached(&mut cache, size, &[], &[bad]).unwrap_err();
        assert!(err.to_string().contains("NaN"));
        assert_eq!(cache.full_mesh_validations, 2);

        // Oversized draw budget still fails even when cached.
        let many = vec![inst; crate::MAX_SURFACE_3D_DRAWS + 1];
        assert!(validate_surface_3d_budget_cached(&mut cache, size, &[], &many).is_err());
    }
}
