//! Capability-gated bindless material table (`binding_array<texture_2d<f32>, 2048>` + Material SSBO).
//!
//! Automatically falls back to classic per-draw `Group 1` binding on adapters/devices
//! that do not expose non-uniform texture binding arrays or sufficient sampled texture limits.

use super::*;
use crate::metrics::FastMap;
use std::mem::{offset_of, size_of};

pub(super) const MAX_BINDLESS_TEXTURES: usize = 2048;
const INITIAL_MATERIAL_CAPACITY: usize = 64;
const DEFAULT_WHITE_SLOT: u32 = 0;
const DEFAULT_NORMAL_SLOT: u32 = 1;
const DEFAULT_EMISSIVE_SLOT: u32 = 2;

/// WGSL `std430`-aligned material table entry (64 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct GpuBindlessMaterial {
    pub(super) factors: [f32; 4],
    pub(super) emissive_factor: [f32; 4],
    pub(super) tex0: [u32; 4],
    pub(super) tex1: [u32; 4],
}

const _: () = {
    assert!(size_of::<GpuBindlessMaterial>() == 64);
    assert!(offset_of!(GpuBindlessMaterial, factors) == 0);
    assert!(offset_of!(GpuBindlessMaterial, emissive_factor) == 16);
    assert!(offset_of!(GpuBindlessMaterial, tex0) == 32);
    assert!(offset_of!(GpuBindlessMaterial, tex1) == 48);
};

impl GpuBindlessMaterial {
    pub(super) fn write_bytes(&self, out: &mut Vec<u8>) {
        for v in self.factors.into_iter().chain(self.emissive_factor) {
            out.extend_from_slice(&v.to_ne_bytes());
        }
        for v in self.tex0.into_iter().chain(self.tex1) {
            out.extend_from_slice(&v.to_ne_bytes());
        }
    }
}

pub(super) struct BindlessMaterialTable {
    supported: bool,
    layout: Option<wgpu::BindGroupLayout>,
    material_buffer: Option<wgpu::Buffer>,
    material_capacity: usize,
    bind_group: Option<wgpu::BindGroup>,
    default_white: wgpu::TextureView,
    default_normal: wgpu::TextureView,
    default_emissive: wgpu::TextureView,
    texture_views: Vec<wgpu::TextureView>,
    tex_key_to_slot: FastMap<(u64, bool), u32>,
    mat_key_to_slot: FastMap<u64, u32>,
    materials_cpu: Vec<GpuBindlessMaterial>,
    upload_scratch: Vec<u8>,
    materials_dirty: bool,
    textures_dirty: bool,
    mat_index_scratch: Vec<u8>,
    in_mat_index_buffer: Option<wgpu::Buffer>,
    in_mat_index_capacity: usize,
}

impl BindlessMaterialTable {
    pub(super) fn new(
        device: &wgpu::Device,
        default_white: wgpu::TextureView,
        default_normal: wgpu::TextureView,
        default_emissive: wgpu::TextureView,
    ) -> Self {
        let supported = Self::device_supports_bindless(device);
        if !supported {
            return Self {
                supported: false,
                layout: None,
                material_buffer: None,
                material_capacity: 0,
                bind_group: None,
                default_white,
                default_normal,
                default_emissive,
                texture_views: Vec::new(),
                tex_key_to_slot: FastMap::default(),
                mat_key_to_slot: FastMap::default(),
                materials_cpu: Vec::new(),
                upload_scratch: Vec::new(),
                materials_dirty: false,
                textures_dirty: false,
                mat_index_scratch: Vec::new(),
                in_mat_index_buffer: None,
                in_mat_index_capacity: 0,
            };
        }

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Bindless PBR material table layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: std::num::NonZeroU32::new(MAX_BINDLESS_TEXTURES as u32),
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(
                            size_of::<GpuBindlessMaterial>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let material_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Bindless material SSBO table"),
            size: (INITIAL_MATERIAL_CAPACITY * size_of::<GpuBindlessMaterial>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let texture_views = vec![
            default_white.clone(),
            default_normal.clone(),
            default_emissive.clone(),
        ];
        Self {
            supported: true,
            layout: Some(layout),
            material_buffer: Some(material_buffer),
            material_capacity: INITIAL_MATERIAL_CAPACITY,
            bind_group: None,
            default_white,
            default_normal,
            default_emissive,
            texture_views,
            tex_key_to_slot: FastMap::default(),
            mat_key_to_slot: FastMap::default(),
            materials_cpu: Vec::new(),
            upload_scratch: Vec::new(),
            materials_dirty: true,
            textures_dirty: true,
            mat_index_scratch: Vec::new(),
            in_mat_index_buffer: None,
            in_mat_index_capacity: 0,
        }
    }

    pub(super) fn device_supports_bindless(device: &wgpu::Device) -> bool {
        let f = device.features();
        let l = device.limits();
        f.contains(wgpu::Features::TEXTURE_BINDING_ARRAY)
            && f.contains(
                wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
            )
            && l.max_sampled_textures_per_shader_stage >= MAX_BINDLESS_TEXTURES as u32
            && l.max_storage_buffers_per_shader_stage >= 6
    }

    #[inline]
    pub(super) fn is_supported(&self) -> bool {
        self.supported
    }

    #[inline]
    pub(super) fn layout(&self) -> Option<&wgpu::BindGroupLayout> {
        self.layout.as_ref()
    }

    #[inline]
    pub(super) fn bind_group(&self) -> Option<&wgpu::BindGroup> {
        self.bind_group.as_ref()
    }

    #[inline]
    pub(super) fn in_mat_index_buffer(&self) -> Option<&wgpu::Buffer> {
        self.in_mat_index_buffer.as_ref()
    }

    #[inline]
    pub(super) fn mat_slot_cached(&self, mat_key: u64) -> Option<u32> {
        self.mat_key_to_slot.get(&mat_key).copied()
    }

    pub(super) fn clear_after_eviction(&mut self) {
        if !self.supported {
            return;
        }
        self.texture_views.clear();
        self.texture_views.push(self.default_white.clone());
        self.texture_views.push(self.default_normal.clone());
        self.texture_views.push(self.default_emissive.clone());
        self.tex_key_to_slot.clear();
        self.mat_key_to_slot.clear();
        self.materials_cpu.clear();
        self.textures_dirty = true;
        self.materials_dirty = true;
    }

    pub(super) fn register_texture(&mut self, key: (u64, bool), view: &wgpu::TextureView) -> u32 {
        if let Some(&slot) = self.tex_key_to_slot.get(&key) {
            return slot;
        }
        if self.texture_views.len() >= MAX_BINDLESS_TEXTURES {
            return DEFAULT_WHITE_SLOT;
        }
        let slot = self.texture_views.len() as u32;
        self.texture_views.push(view.clone());
        self.tex_key_to_slot.insert(key, slot);
        self.textures_dirty = true;
        slot
    }

    pub(super) fn register_material(
        &mut self,
        mat_key: u64,
        params: GpuBindlessMaterial,
    ) -> Option<u32> {
        if let Some(&slot) = self.mat_key_to_slot.get(&mat_key) {
            return Some(slot);
        }
        if !self.supported || self.materials_cpu.len() >= MAX_BINDLESS_TEXTURES * 2 {
            return None;
        }
        let slot = self.materials_cpu.len() as u32;
        self.materials_cpu.push(params);
        self.mat_key_to_slot.insert(mat_key, slot);
        self.materials_dirty = true;
        Some(slot)
    }

    pub(super) fn begin_mat_indices(&mut self, expected: usize) {
        self.mat_index_scratch.clear();
        self.mat_index_scratch.reserve(expected * 4);
    }

    pub(super) fn push_mat_index(&mut self, mat_idx: u32) {
        self.mat_index_scratch
            .extend_from_slice(&mat_idx.to_ne_bytes());
    }

    pub(super) fn upload_mat_indices(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> (u32, u64) {
        if !self.supported || self.mat_index_scratch.is_empty() {
            return (0, 0);
        }
        let count = self.mat_index_scratch.len() / 4;
        if self.in_mat_index_buffer.is_none() || count > self.in_mat_index_capacity {
            let cap = count.next_power_of_two().max(256);
            self.in_mat_index_buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Bindless per-instance material indices"),
                size: (cap * 4) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.in_mat_index_capacity = cap;
        }
        if let Some(buf) = self.in_mat_index_buffer.as_ref() {
            queue.write_buffer(buf, 0, &self.mat_index_scratch);
            return (1, self.mat_index_scratch.len() as u64);
        }
        (0, 0)
    }

    pub(super) fn flush(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sampler: &wgpu::Sampler,
    ) -> (u32, u64) {
        if !self.supported {
            return (0, 0);
        }
        let mut upload_calls = 0u32;
        let mut upload_bytes = 0u64;
        let mut need_bg = self.textures_dirty || self.bind_group.is_none();

        if self.materials_dirty {
            let count = self.materials_cpu.len().max(1);
            if count > self.material_capacity {
                let cap = count.next_power_of_two().max(INITIAL_MATERIAL_CAPACITY);
                self.material_buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Bindless material SSBO table (resized)"),
                    size: (cap * size_of::<GpuBindlessMaterial>()) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                self.material_capacity = cap;
                need_bg = true;
            }
            self.upload_scratch.clear();
            if self.materials_cpu.is_empty() {
                GpuBindlessMaterial::default().write_bytes(&mut self.upload_scratch);
            } else {
                self.upload_scratch
                    .reserve(self.materials_cpu.len() * size_of::<GpuBindlessMaterial>());
                for m in &self.materials_cpu {
                    m.write_bytes(&mut self.upload_scratch);
                }
            }
            if let Some(buf) = self.material_buffer.as_ref() {
                queue.write_buffer(buf, 0, &self.upload_scratch);
                upload_calls += 1;
                upload_bytes += self.upload_scratch.len() as u64;
            }
            self.materials_dirty = false;
        }

        if need_bg
            && let (Some(layout), Some(mat_buf)) =
                (self.layout.as_ref(), self.material_buffer.as_ref())
        {
            let mut refs: Vec<&wgpu::TextureView> = Vec::with_capacity(MAX_BINDLESS_TEXTURES);
            for view in &self.texture_views {
                refs.push(view);
            }
            while refs.len() < MAX_BINDLESS_TEXTURES {
                refs.push(&self.default_white);
            }
            self.bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Bindless PBR material table bind group"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureViewArray(&refs),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: mat_buf.as_entire_binding(),
                    },
                ],
            }));
            self.textures_dirty = false;
        }
        (upload_calls, upload_bytes)
    }
}

pub(super) fn bindless_mat_index_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: 4,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32,
            offset: 0,
            shader_location: 15,
        }],
    }
}

impl GpuRenderCache {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_bindless_material_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        base_tex_id: u64,
        base_tex: &SpriteTexture,
        precomputed_mips: Option<&[MipLevel]>,
        material: Option<&PbrMaterialTextures>,
        remaining_budget: &mut Option<usize>,
        uploaded_any: &mut bool,
    ) -> Option<u32> {
        if !self.bindless.is_supported() {
            return None;
        }
        let mat_key = match material {
            Some(pbr) => pbr.cache_key(base_tex_id),
            None => base_tex_id.wrapping_mul(0x9e37_79b9_7f4a_7c15),
        };
        if let Some(slot) = self.bindless.mat_slot_cached(mat_key) {
            return Some(slot);
        }
        let (base_view, base_ok) = self.get_or_upload_texture_view(
            device,
            queue,
            base_tex_id,
            base_tex,
            true,
            precomputed_mips,
            remaining_budget,
            uploaded_any,
        );
        let base_slot = if base_ok {
            self.bindless
                .register_texture((base_tex_id, true), &base_view)
        } else {
            DEFAULT_WHITE_SLOT
        };
        let (normal_slot, normal_ok) =
            match material.and_then(|m| m.normal.as_deref().map(|tex| (m.normal_id, tex))) {
                Some((id, tex)) => {
                    let (v, ok) = self.get_or_upload_texture_view(
                        device,
                        queue,
                        id,
                        tex,
                        false,
                        None,
                        remaining_budget,
                        uploaded_any,
                    );
                    let s = if ok {
                        self.bindless.register_texture((id, false), &v)
                    } else {
                        DEFAULT_NORMAL_SLOT
                    };
                    (s, ok)
                }
                None => (DEFAULT_NORMAL_SLOT, true),
            };
        let (mr_slot, mr_ok) = match material.and_then(|m| {
            m.metallic_roughness
                .as_deref()
                .map(|tex| (m.metallic_roughness_id, tex))
        }) {
            Some((id, tex)) => {
                let (v, ok) = self.get_or_upload_texture_view(
                    device,
                    queue,
                    id,
                    tex,
                    false,
                    None,
                    remaining_budget,
                    uploaded_any,
                );
                let s = if ok {
                    self.bindless.register_texture((id, false), &v)
                } else {
                    DEFAULT_WHITE_SLOT
                };
                (s, ok)
            }
            None => (DEFAULT_WHITE_SLOT, true),
        };
        let (ao_slot, ao_ok) =
            match material.and_then(|m| m.occlusion.as_deref().map(|tex| (m.occlusion_id, tex))) {
                Some((id, tex)) => {
                    let (v, ok) = self.get_or_upload_texture_view(
                        device,
                        queue,
                        id,
                        tex,
                        false,
                        None,
                        remaining_budget,
                        uploaded_any,
                    );
                    let s = if ok {
                        self.bindless.register_texture((id, false), &v)
                    } else {
                        DEFAULT_WHITE_SLOT
                    };
                    (s, ok)
                }
                None => (DEFAULT_WHITE_SLOT, true),
            };
        let (emissive_slot, emissive_ok) =
            match material.and_then(|m| m.emissive.as_deref().map(|tex| (m.emissive_id, tex))) {
                Some((id, tex)) => {
                    let (v, ok) = self.get_or_upload_texture_view(
                        device,
                        queue,
                        id,
                        tex,
                        true,
                        None,
                        remaining_budget,
                        uploaded_any,
                    );
                    let s = if ok {
                        self.bindless.register_texture((id, true), &v)
                    } else {
                        DEFAULT_EMISSIVE_SLOT
                    };
                    (s, ok)
                }
                None => (DEFAULT_EMISSIVE_SLOT, true),
            };
        let params = match material {
            Some(pbr) => GpuBindlessMaterial {
                factors: [
                    if pbr.normal.is_some() {
                        pbr.normal_scale
                    } else {
                        0.0
                    },
                    if pbr.occlusion.is_some() {
                        pbr.occlusion_strength
                    } else {
                        0.0
                    },
                    0.0,
                    0.0,
                ],
                emissive_factor: [
                    pbr.emissive_factor[0],
                    pbr.emissive_factor[1],
                    pbr.emissive_factor[2],
                    0.0,
                ],
                tex0: [base_slot, normal_slot, mr_slot, ao_slot],
                tex1: [emissive_slot, 0, 0, 0],
            },
            None => GpuBindlessMaterial {
                factors: [0.0, 0.0, 0.0, 0.0],
                emissive_factor: [0.0, 0.0, 0.0, 0.0],
                tex0: [base_slot, normal_slot, mr_slot, ao_slot],
                tex1: [emissive_slot, 0, 0, 0],
            },
        };
        if !(base_ok && normal_ok && mr_ok && ao_ok && emissive_ok) {
            return None;
        }
        self.bindless.register_material(mat_key, params)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_static_groups_bindless(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        request: &FrameRequest<'_>,
        out_instance_cursor: &mut u32,
        static_groups: &mut Vec<PreparedStaticGroup>,
        cull_items: &mut Vec<CullItemInput>,
        indirect_groups: &mut Vec<IndirectGroupInit>,
        occluder_candidates: &mut Vec<(f32, usize, u64)>,
        remaining_budget: &mut Option<usize>,
        uploaded_any: &mut bool,
    ) {
        let group_count = self.group_meta_scratch.len();
        self.group_order_scratch.clear();
        self.group_order_scratch.extend(0..group_count);
        if group_count > 1 {
            let meta = &self.group_meta_scratch;
            let buckets = &self.group_buckets_scratch;
            let instances = request.mesh_instances;
            self.group_order_scratch.sort_unstable_by_key(|&slot| {
                let first_inst = &instances[buckets[slot][0]];
                let bounds = first_inst.local_bounds.unwrap_or([[0.0; 3]; 2]);
                let (wmin, wmax) = transform_local_aabb(bounds, &first_inst.model_matrix);
                let ex = (wmax[0] - wmin[0]).max(0.0);
                let ey = (wmax[1] - wmin[1]).max(0.0);
                let ez = (wmax[2] - wmin[2]).max(0.0);
                let is_occluder = ex * ey * ez >= 2.0 || ex.max(ey).max(ez) >= 3.0;
                (!is_occluder, meta[slot].0)
            });
        }
        let total_static: usize = (0..group_count)
            .map(|s| self.group_buckets_scratch[s].len())
            .sum();
        self.bindless.begin_mat_indices(total_static);
        let fallback_tex = self.default_bindless_fallback_cached(device, queue);
        for order_pos in 0..group_count {
            let slot = self.group_order_scratch[order_pos];
            let (geom_id, _) = self.group_meta_scratch[slot];
            let first_idx = self.group_buckets_scratch[slot][0];
            let first = &request.mesh_instances[first_idx];
            let geometry = self.get_or_upload_static_geometry(device, queue, geom_id, &first.mesh);
            let in_offset_bytes = self.instance_scratch.len() as u64;
            let group_id = static_groups.len() as u32;
            let out_base_instance = *out_instance_cursor;
            let culled_offset_bytes = (out_base_instance as usize * MESH_INSTANCE_BYTES) as u64;
            let mat_idx_offset_bytes = (out_base_instance as usize * 4) as u64;
            let indirect_offset_bytes = (group_id as usize * 20) as u64;
            let bucket_len = self.group_buckets_scratch[slot].len();
            for bi in 0..bucket_len {
                let idx = self.group_buckets_scratch[slot][bi];
                let inst = &request.mesh_instances[idx];
                let mat_slot = self
                    .resolve_bindless_material_slot(
                        device,
                        queue,
                        inst.texture_id,
                        &inst.texture,
                        inst.texture_mips.as_deref().map(Vec::as_slice),
                        inst.material.as_deref(),
                        remaining_budget,
                        uploaded_any,
                    )
                    .unwrap_or(0);
                let in_instance_idx = (self.instance_scratch.len() / MESH_INSTANCE_BYTES) as u32;
                let inst_offset_bytes = self.instance_scratch.len() as u64;
                inst.write_instance_bytes(&mut self.instance_scratch);
                self.bindless.push_mat_index(mat_slot);
                let bounds = inst.local_bounds.unwrap_or(geometry.local_bounds);
                cull_items.push(CullItemInput {
                    aabb_min: bounds[0],
                    has_bounds: true,
                    aabb_max: bounds[1],
                    group_id,
                    in_instance_idx,
                    out_base_instance,
                    material_idx: mat_slot,
                });
                if inst.visible_in_camera {
                    let (wmin, wmax) = transform_local_aabb(bounds, &inst.model_matrix);
                    let ex = (wmax[0] - wmin[0]).max(0.0);
                    let ey = (wmax[1] - wmin[1]).max(0.0);
                    let ez = (wmax[2] - wmin[2]).max(0.0);
                    let vol = ex * ey * ez;
                    let max_dim = ex.max(ey).max(ez);
                    if vol >= 2.0 || max_dim >= 3.0 {
                        occluder_candidates.push((vol, group_id as usize, inst_offset_bytes));
                    }
                }
            }
            *out_instance_cursor += bucket_len as u32;
            indirect_groups.push(IndirectGroupInit {
                index_count: geometry.index_count,
            });
            static_groups.push(PreparedStaticGroup {
                geometry_id: geom_id,
                mat_key: 0,
                geometry,
                texture: fallback_tex.clone(),
                in_instance_offset_bytes: in_offset_bytes,
                culled_instance_offset_bytes: culled_offset_bytes,
                mat_idx_offset_bytes,
                indirect_offset_bytes,
                total_instance_count: bucket_len as u32,
            });
        }
        let (mi_calls, mi_bytes) = self.bindless.upload_mat_indices(device, queue);
        let (bl_calls, bl_bytes) = self.bindless.flush(device, queue, &self.mesh_sampler);
        if self.metrics_enabled {
            self.frame_metrics
                .add_write_buffer_call(mi_calls + bl_calls);
            self.frame_metrics.add_upload(mi_bytes + bl_bytes);
        }
    }

    fn default_bindless_fallback_cached(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> CachedTexture {
        if let Some(bg) = self.mesh_textures.values().next() {
            return bg.clone();
        }
        let dummy = SpriteTexture {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        };
        let mut no_budget = None;
        let mut uploaded = false;
        self.get_or_upload_pbr_material_budgeted(
            device,
            queue,
            u64::MAX - 1,
            &dummy,
            None,
            None,
            &mut no_budget,
            &mut uploaded,
        )
    }
}
