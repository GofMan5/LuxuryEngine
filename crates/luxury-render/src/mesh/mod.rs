//! Lit indexed triangle meshes through a dedicated pipeline (M7-31).
//!
//! The host provides **world-space** vertices — position, normal, UV and a
//! metallic-roughness material — and [`MeshLighting`]: the camera's
//! view-projection and position, and one directional light. The GPU
//! projects and shades ([mesh.wgsl](../mesh.wgsl), Cook-Torrance
//! GGX/Smith/Schlick plus ambient) in linear light; the sRGB attachment
//! encodes on write and an sRGB texture decodes on read, so the glTF
//! factors (linear by spec) need no hand conversion.
//!
//! This module knows nothing about glTF: the format lives in
//! `luxury-assets`, the binding (world transform, material) in the host.
//! Depth is always tested and written; a mesh pass without depth would be
//! painter-ordered triangles.

mod frustum;
mod lighting;
mod material;

pub use frustum::{FrustumPlanes, transform_local_aabb};
pub(crate) use lighting::write_local_lights_bytes_into;
pub use lighting::{LocalLight, LocalLightKind, MAX_LOCAL_LIGHTS, prioritize_local_lights};
pub(crate) use material::LIGHTING_UNIFORM_BYTES;
pub use material::{AtmosphereParams, MeshLighting, PbrMaterialTextures, RenderQuality};

pub use crate::shadow::{DirectionalShadow, MAX_SHADOW_CASCADES, ShadowCascade};
pub(crate) use crate::shadow::{SHADOW_UNIFORM_BYTES, compute_view_frame_bounds, invert_4x4};

use crate::cache::MipLevel;
use crate::sprite::SpriteTexture;
use std::{io, sync::Arc};

/// One world-space or local-space vertex of a mesh: position and normal in
/// metres (the normal unit length), tangent (`xyz` unit tangent + `w` handedness
/// sign `±1`), UV, linear base colour and metallic/roughness factors in `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshVertex {
    pub world: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
}

/// Bytes per [`MeshVertex`] on the GPU: 18 floats.
pub const MESH_VERTEX_BYTES: usize = 18 * 4;

/// Bytes per per-instance transform on the GPU: `mat4x4<f32>` + `mat3x3<f32>` = 25 floats.
pub(crate) const MESH_INSTANCE_BYTES: usize = 25 * 4;

pub const IDENTITY_MODEL_MATRIX: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

pub const IDENTITY_NORMAL_MATRIX: [[f32; 3]; 3] =
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub const MAX_SKIN_JOINTS: usize = 64;
pub const SKIN_VERTEX_BYTES: usize = 4 + 4 * 4;
/// Bytes per bone in the compact affine `3x4` SSBO layout (`3 x vec4<f32>`, `std430` 16-byte aligned).
pub(crate) const SKIN_BONE_BYTES: usize = std::mem::size_of::<GpuBoneMat3x4>();
pub(crate) const SKIN_PALETTE_BYTES: u64 = (MAX_SKIN_JOINTS * SKIN_BONE_BYTES) as u64;

/// Compact affine bone matrix (`3` transposed rows, `48` bytes, 16-byte aligned for WGSL `std430`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GpuBoneMat3x4 {
    pub row0: [f32; 4],
    pub row1: [f32; 4],
    pub row2: [f32; 4],
}

const _: () = {
    assert!(std::mem::size_of::<GpuBoneMat3x4>() == 48);
    assert!(std::mem::align_of::<GpuBoneMat3x4>() == 4);
    assert!(std::mem::offset_of!(GpuBoneMat3x4, row0) == 0);
    assert!(std::mem::offset_of!(GpuBoneMat3x4, row1) == 16);
    assert!(std::mem::offset_of!(GpuBoneMat3x4, row2) == 32);
};

pub const IDENTITY_SKIN_PALETTE: [[[f32; 4]; 4]; MAX_SKIN_JOINTS] =
    [IDENTITY_MODEL_MATRIX; MAX_SKIN_JOINTS];

/// Per-vertex skinning attributes for GPU-skinned meshes: 4 joint indices
/// into the 64-bone skin palette and 4 weights summing to ~1.0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinVertex {
    pub joints: [u8; 4],
    pub weights: [f32; 4],
}

/// Largest indexed mesh the pipeline accepts: 65 536 vertices and three
/// times as many indices.
pub const MAX_MESH_VERTICES: usize = 65_536;
pub const MAX_MESH_INDICES: usize = 3 * MAX_MESH_VERTICES;

/// One renderable mesh instance referencing shared geometry & texture buffers
/// by stable keys, plus a per-instance model and normal transform.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshInstance {
    pub geometry_id: u64,
    pub texture_id: u64,
    pub mesh: Arc<MeshDraw>,
    pub texture: Arc<SpriteTexture>,
    pub texture_mips: Option<Arc<Vec<MipLevel>>>,
    pub model_matrix: [[f32; 4]; 4],
    pub normal_matrix: [[f32; 3]; 3],
    pub dynamic_geometry: bool,
    pub local_bounds: Option<[[f32; 3]; 2]>,
    pub visible_in_camera: bool,
    pub skin_vertices: Option<Arc<Vec<SkinVertex>>>,
    pub skin_matrices: Option<Arc<[[[f32; 4]; 4]; MAX_SKIN_JOINTS]>>,
    pub material: Option<Arc<PbrMaterialTextures>>,
}

impl MeshInstance {
    pub fn validate(&self) -> io::Result<()> {
        self.mesh.validate()?;
        if !self
            .model_matrix
            .iter()
            .flatten()
            .chain(self.normal_matrix.iter().flatten())
            .all(|f| f.is_finite())
        {
            return Err(invalid(
                "Mesh instance transform contains non-finite values",
            ));
        }
        let tex = &self.texture;
        if !(1..=2048).contains(&tex.width)
            || !(1..=2048).contains(&tex.height)
            || (tex.width * tex.height * 4) as usize != tex.rgba.len()
        {
            return Err(invalid("Mesh instance texture has invalid RGBA dimensions"));
        }
        match (&self.skin_vertices, &self.skin_matrices) {
            (Some(verts), Some(mats)) => {
                if verts.len() != self.mesh.vertices.len() {
                    return Err(invalid(
                        "Mesh instance skin vertices length mismatches mesh vertices",
                    ));
                }
                for sv in verts.iter() {
                    if sv.joints.iter().any(|&j| usize::from(j) >= MAX_SKIN_JOINTS)
                        || sv.weights.iter().any(|w| !w.is_finite() || *w < 0.0)
                    {
                        return Err(invalid("Mesh instance skin vertex out of range"));
                    }
                }
                if !mats.iter().flatten().flatten().all(|f| f.is_finite()) {
                    return Err(invalid(
                        "Mesh instance skin palette contains non-finite values",
                    ));
                }
            }
            (None, None) => {}
            _ => {
                return Err(invalid(
                    "Mesh instance skin vertices and matrices must both be present or absent",
                ));
            }
        }
        if let Some(mat) = &self.material {
            mat.validate()?;
        }
        Ok(())
    }

    pub(crate) fn write_instance_bytes(&self, out: &mut Vec<u8>) {
        write_transform_bytes(&self.model_matrix, &self.normal_matrix, out);
    }

    /// Returns `true` when this instance's world bounds intersect `frustum`
    /// (conservatively `true` when `local_bounds` is absent).
    pub fn intersects_frustum(&self, frustum: &FrustumPlanes) -> bool {
        let Some(local) = self.local_bounds else {
            return true;
        };
        let (wmin, wmax) = transform_local_aabb(local, &self.model_matrix);
        frustum.intersects_aabb(wmin, wmax)
    }
}

pub(crate) fn write_transform_bytes(
    model_matrix: &[[f32; 4]; 4],
    normal_matrix: &[[f32; 3]; 3],
    out: &mut Vec<u8>,
) {
    let mut buf = [0u8; MESH_INSTANCE_BYTES];
    let mut off = 0usize;
    for col in model_matrix {
        for &value in col {
            buf[off..off + 4].copy_from_slice(&value.to_ne_bytes());
            off += 4;
        }
    }
    for col in normal_matrix {
        for &value in col {
            buf[off..off + 4].copy_from_slice(&value.to_ne_bytes());
            off += 4;
        }
    }
    debug_assert_eq!(off, MESH_INSTANCE_BYTES);
    out.extend_from_slice(&buf);
}

/// A single-textured indexed triangle list ready for the GPU.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshDraw {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
}

impl MeshDraw {
    pub fn validate(&self) -> io::Result<()> {
        if self.vertices.is_empty() || self.vertices.len() > MAX_MESH_VERTICES {
            return Err(invalid("Mesh needs 1..=65536 vertices"));
        }
        if self.indices.is_empty()
            || !self.indices.len().is_multiple_of(3)
            || self.indices.len() > MAX_MESH_INDICES
        {
            return Err(invalid(
                "Mesh indices must be a triangle list of at most 196608",
            ));
        }
        if self.vertices.iter().any(|v| {
            v.world
                .iter()
                .chain(&v.normal)
                .chain(&v.tangent)
                .chain(&v.uv)
                .chain(&v.base_color)
                .any(|f| !f.is_finite())
                || !v.metallic.is_finite()
                || !v.roughness.is_finite()
        }) {
            return Err(invalid("Mesh vertex contains NaN"));
        }
        if self
            .indices
            .iter()
            .any(|&i| i as usize >= self.vertices.len())
        {
            return Err(invalid("Mesh index out of range"));
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn vertex_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.vertices.len() * MESH_VERTEX_BYTES);
        self.write_vertex_bytes(&mut bytes);
        bytes
    }

    pub(crate) fn write_vertex_bytes(&self, bytes: &mut Vec<u8>) {
        bytes.reserve(self.vertices.len() * MESH_VERTEX_BYTES);
        for vertex in &self.vertices {
            for value in vertex
                .world
                .into_iter()
                .chain(vertex.normal)
                .chain(vertex.uv)
                .chain(vertex.base_color)
                .chain([vertex.metallic, vertex.roughness])
                .chain(vertex.tangent)
            {
                bytes.extend_from_slice(&value.to_ne_bytes());
            }
        }
    }

    pub(crate) fn write_index_bytes(&self, bytes: &mut Vec<u8>) {
        bytes.reserve(self.indices.len() * 4);
        for index in &self.indices {
            bytes.extend_from_slice(&index.to_ne_bytes());
        }
    }
}

pub(crate) const MESH_VERTEX_ATTRS: [wgpu::VertexAttribute; 6] = [
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 12,
        shader_location: 1,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x2,
        offset: 24,
        shader_location: 2,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x4,
        offset: 32,
        shader_location: 3,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x2,
        offset: 48,
        shader_location: 4,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x4,
        offset: 56,
        shader_location: 14,
    },
];

pub(crate) const MESH_INSTANCE_ATTRS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
    5 => Float32x4,
    6 => Float32x4,
    7 => Float32x4,
    8 => Float32x4,
    9 => Float32x3,
    10 => Float32x3,
    11 => Float32x3
];

pub(crate) fn mesh_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: MESH_VERTEX_BYTES as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &MESH_VERTEX_ATTRS,
    }
}

pub(crate) fn mesh_instance_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: MESH_INSTANCE_BYTES as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &MESH_INSTANCE_ATTRS,
    }
}

pub(crate) const SHADOW_VERTEX_ATTRS: [wgpu::VertexAttribute; 1] =
    wgpu::vertex_attr_array![0 => Float32x3];

pub(crate) fn shadow_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: MESH_VERTEX_BYTES as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &SHADOW_VERTEX_ATTRS,
    }
}

pub(crate) const SKIN_VERTEX_ATTRS: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![12 => Uint8x4, 13 => Float32x4];

pub(crate) fn skin_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: SKIN_VERTEX_BYTES as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &SKIN_VERTEX_ATTRS,
    }
}

pub(crate) fn write_skin_vertex_bytes(verts: &[SkinVertex], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(verts.len() * SKIN_VERTEX_BYTES);
    for sv in verts {
        out.extend_from_slice(&sv.joints);
        for w in &sv.weights {
            out.extend_from_slice(&w.to_ne_bytes());
        }
    }
}

pub(crate) fn write_skin_palette_bytes(mats: &[[[f32; 4]; 4]; MAX_SKIN_JOINTS], out: &mut Vec<u8>) {
    let base = out.len();
    out.resize(base + SKIN_PALETTE_BYTES as usize, 0);
    let dst = &mut out[base..base + SKIN_PALETTE_BYTES as usize];
    for (m_idx, mat) in mats.iter().enumerate() {
        // Transpose column-major 4x4 affine bone matrix into 3 vec4 rows (48 B/bone).
        let off = m_idx * SKIN_BONE_BYTES;
        let vals = [
            mat[0][0], mat[1][0], mat[2][0], mat[3][0], mat[0][1], mat[1][1], mat[2][1], mat[3][1],
            mat[0][2], mat[1][2], mat[2][2], mat[3][2],
        ];
        for (i, v) in vals.into_iter().enumerate() {
            let p = off + i * 4;
            dst[p..p + 4].copy_from_slice(&v.to_ne_bytes());
        }
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
#[path = "../mesh_tests.rs"]
mod tests;
