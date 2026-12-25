//! Resident GPU resource cache for 3D meshes, textures, shaders, pipelines,
//! and reusable render targets/buffers across frames.

mod bindless;
mod encode;
mod hot_reload;
mod init;
mod mipmaps;
mod passes;
mod pipelines;
mod post_encode;
mod prepass_encode;
mod resources;
mod targets;
mod warmup;

use passes::{
    draw_grouped_quads, encode_depth_only_pass, encode_fullscreen_pass, encode_occluder_depth_pass,
};

pub use hot_reload::{ReloadableShader, ShaderReloadError};
use mipmaps::hash_texture_content;
pub use mipmaps::{MipLevel, generate_linear_mipmaps, generate_srgb_mipmaps};

use crate::allocator::{
    BufferSlice, DEFAULT_GEOMETRY_POOL_BYTES, GpuBufferArena, VramBudgetGovernor, VramStats,
};
use crate::clustered::{CLUSTER_GRID_BYTES, ClusteredLightState, LOCAL_LIGHTS_STORAGE_BYTES};
use crate::culling::{
    CullItemInput, CullingStats, GpuCullingState, IndirectGroupInit, MAX_OCCLUDER_PREZ_INSTANCES,
};
use crate::foliage::FoliageGpuState;
use crate::graph::{GpuFrameProfile, GpuTimestampProfiler};
use crate::mesh::{
    DirectionalShadow, IDENTITY_MODEL_MATRIX, IDENTITY_NORMAL_MATRIX, LIGHTING_UNIFORM_BYTES,
    MAX_SHADOW_CASCADES, MESH_INSTANCE_BYTES, MESH_VERTEX_BYTES, MeshDraw, PbrMaterialTextures,
    SHADOW_UNIFORM_BYTES, SKIN_PALETTE_BYTES, SkinVertex, mesh_instance_layout, mesh_vertex_layout,
    shadow_vertex_layout, skin_vertex_layout, transform_local_aabb, write_local_lights_bytes_into,
    write_skin_palette_bytes, write_skin_vertex_bytes, write_transform_bytes,
};
use crate::metrics::{FastMap, RenderFrameMetrics};
use crate::offscreen::{Depth, FrameRequest, FrameSize};
use crate::particles::{
    INITIAL_PARTICLE_CAPACITY, PARTICLE_INSTANCE_BYTES, particle_instance_layout,
    write_particle_bytes,
};
use crate::sprite::{
    DepthMode, MAX_OVERLAY_QUADS, MAX_QUADS, SpriteTexture, VERTEX_BYTES, camera_bytes,
    overlay_camera_bytes, write_overlay_vertex_bytes, write_vertex_bytes,
};
use crate::taa::{AutoExposureState, TaaGpuState, apply_projection_jitter, halton_jitter_ndc};
use crate::terrain::{TERRAIN_PATCH_INDEX_COUNT, TerrainGpuState};
use crate::volumetric_fog::VolumetricFogGpuState;
use crate::water::WaterGpuState;
use std::{collections::HashMap, io};
use wgpu::util::DeviceExt as _;

const MAX_CACHED_TEXTURES: usize = 2048;
const MAX_CACHED_GEOMETRIES: usize = 2048;
const INITIAL_INSTANCE_CAPACITY: usize = 256;
const INITIAL_DYNAMIC_VERTICES: usize = 4096;
const INITIAL_SKIN_PALETTES: usize = 16;

#[derive(Clone)]
struct CachedGeometry {
    vertices: BufferSlice,
    indices: BufferSlice,
    index_count: u32,
    local_bounds: [[f32; 3]; 2],
}

#[derive(Clone)]
struct CachedIndices {
    indices: BufferSlice,
    index_count: u32,
}

#[derive(Clone)]
struct CachedTexture {
    bind_group: wgpu::BindGroup,
}

struct PreparedStaticGroup {
    geometry_id: u64,
    mat_key: u64,
    geometry: CachedGeometry,
    texture: CachedTexture,
    in_instance_offset_bytes: u64,
    culled_instance_offset_bytes: u64,
    mat_idx_offset_bytes: u64,
    indirect_offset_bytes: u64,
    total_instance_count: u32,
}

struct PreparedDynamicDraw {
    sort_key: (u64, u64),
    vertex_offset_bytes: u64,
    vertex_size_bytes: u64,
    indices: CachedIndices,
    texture: CachedTexture,
    instance_offset_bytes: u64,
    visible_in_camera: bool,
}

struct PreparedSkinnedBatch {
    sort_key: (u64, u64),
    geometry: CachedGeometry,
    skin_vertices: BufferSlice,
    texture: CachedTexture,
    first_instance: u32,
    total_count: u32,
    visible_count: u32,
}

#[derive(Default)]
struct PreparedMeshPass {
    static_groups: Vec<PreparedStaticGroup>,
    dynamic_draws: Vec<PreparedDynamicDraw>,
    skinned_batches: Vec<PreparedSkinnedBatch>,
    cull_items: Vec<CullItemInput>,
    indirect_groups: Vec<IndirectGroupInit>,
    occluders: Vec<(usize, u64)>,
    ephemeral_buffers: Vec<(wgpu::Buffer, wgpu::Buffer)>,
    bindless_active: bool,
}

impl PreparedMeshPass {
    fn clear(&mut self) {
        self.static_groups.clear();
        self.dynamic_draws.clear();
        self.skinned_batches.clear();
        self.cull_items.clear();
        self.indirect_groups.clear();
        self.occluders.clear();
        self.ephemeral_buffers.clear();
        self.bindless_active = false;
    }
    fn from_ephemeral(
        vertices: wgpu::Buffer,
        indices: wgpu::Buffer,
        index_count: u32,
    ) -> CachedGeometry {
        let v_size = vertices.size();
        let i_size = indices.size();
        CachedGeometry {
            vertices: BufferSlice {
                buffer: vertices,
                pool_index: u32::MAX,
                offset: 0,
                size: v_size,
            },
            indices: BufferSlice {
                buffer: indices,
                pool_index: u32::MAX,
                offset: 0,
                size: i_size,
            },
            index_count,
            local_bounds: [[0.0; 3]; 2],
        }
    }
}

pub(crate) struct EncodeTarget<'a> {
    pub(crate) device: &'a wgpu::Device,
    pub(crate) queue: &'a wgpu::Queue,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) encoder: &'a mut wgpu::CommandEncoder,
    pub(crate) view: &'a wgpu::TextureView,
}

struct HdrTargets {
    width: u32,
    height: u32,
    bloom_width: u32,
    bloom_height: u32,
    hdr_view: wgpu::TextureView,
    bloom_a_view: wgpu::TextureView,
    bloom_b_view: wgpu::TextureView,
    bright_group: wgpu::BindGroup,
    blur_h_group: wgpu::BindGroup,
    blur_v_group: wgpu::BindGroup,
    tonemap_bloom_group: wgpu::BindGroup,
    tonemap_flat_group: wgpu::BindGroup,
}

struct SsaoTarget {
    width: u32,
    height: u32,
    half_res: bool,
    camera_depth_view: wgpu::TextureView,
    ssao_view: wgpu::TextureView,
    ssao_resolved_view: Option<wgpu::TextureView>,
    sample_depth_group: wgpu::BindGroup,
    upsample_group: Option<wgpu::BindGroup>,
}

struct ShadowMapTarget {
    resolution: u32,
    cascade_views: [wgpu::TextureView; MAX_SHADOW_CASCADES],
    array_view: wgpu::TextureView,
    last_cascade_vp: [[[f32; 4]; 4]; MAX_SHADOW_CASCADES],
    last_rendered_frame: [u64; MAX_SHADOW_CASCADES],
    cascade_initialized: [bool; MAX_SHADOW_CASCADES],
    sample_group: wgpu::BindGroup,
}

pub(crate) struct GpuRenderCache {
    mesh_shader: wgpu::ShaderModule,
    mesh_bindless_shader: Option<wgpu::ShaderModule>,
    sprite_shader: wgpu::ShaderModule,
    skybox_shader: wgpu::ShaderModule,
    particle_shader: wgpu::ShaderModule,
    post_shader: wgpu::ShaderModule,

    lighting_layout: wgpu::BindGroupLayout,
    mesh_texture_layout: wgpu::BindGroupLayout,
    shadow_sample_layout: wgpu::BindGroupLayout,
    sprite_texture_layout: wgpu::BindGroupLayout,
    skinned_lighting_layout: wgpu::BindGroupLayout,
    skinned_shadow_caster_layout: wgpu::BindGroupLayout,
    ssao_layout: wgpu::BindGroupLayout,
    ssao_upsample_layout: wgpu::BindGroupLayout,
    post_layout: wgpu::BindGroupLayout,

    mesh_pipeline_layout: wgpu::PipelineLayout,
    mesh_shadowed_pipeline_layout: wgpu::PipelineLayout,
    bindless_pipeline_layout: Option<wgpu::PipelineLayout>,
    bindless_shadowed_pipeline_layout: Option<wgpu::PipelineLayout>,
    skinned_mesh_pipeline_layout: wgpu::PipelineLayout,
    skinned_mesh_shadowed_pipeline_layout: wgpu::PipelineLayout,
    sprite_pipeline_layout: wgpu::PipelineLayout,
    skybox_pipeline_layout: wgpu::PipelineLayout,
    post_pipeline_layout: wgpu::PipelineLayout,

    shadow_pipeline: wgpu::RenderPipeline,
    skinned_shadow_pipeline: wgpu::RenderPipeline,
    ssao_pipeline: wgpu::RenderPipeline,
    ssao_upsample_pipeline: wgpu::RenderPipeline,
    post_bright_pipeline: wgpu::RenderPipeline,
    post_blur_h_pipeline: wgpu::RenderPipeline,
    post_blur_v_pipeline: wgpu::RenderPipeline,
    post_tonemap_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,

    mesh_sampler: wgpu::Sampler,
    linear_clamp_sampler: wgpu::Sampler,
    sprite_sampler: wgpu::Sampler,
    shadow_sampler: wgpu::Sampler,

    mesh_pipelines: HashMap<(wgpu::TextureFormat, u32, bool, bool), wgpu::RenderPipeline>,
    bindless_pipelines: HashMap<(wgpu::TextureFormat, u32, bool), wgpu::RenderPipeline>,
    skybox_pipelines: HashMap<(wgpu::TextureFormat, u32), wgpu::RenderPipeline>,
    particle_pipelines: HashMap<(wgpu::TextureFormat, u32), wgpu::RenderPipeline>,
    sprite_pipelines: HashMap<(wgpu::TextureFormat, u32, DepthModeKey), wgpu::RenderPipeline>,

    lighting_buffer: wgpu::Buffer,
    local_lights_buffer: wgpu::Buffer,
    lighting_group_flat: wgpu::BindGroup,
    lighting_group_ssao: Option<wgpu::BindGroup>,
    skybox_group: wgpu::BindGroup,

    shadow_caster_buffers: [wgpu::Buffer; MAX_SHADOW_CASCADES],
    shadow_sample_buffer: wgpu::Buffer,
    shadow_caster_groups: [wgpu::BindGroup; MAX_SHADOW_CASCADES],
    camera_depth_caster_group: wgpu::BindGroup,

    skin_palette_buffer: wgpu::Buffer,
    skin_palette_capacity: usize,
    max_skin_palettes_per_binding: usize,
    skinned_instance_buffer: wgpu::Buffer,
    skinned_instance_capacity: usize,
    skinned_lighting_group_flat: wgpu::BindGroup,
    skinned_lighting_group_ssao: Option<wgpu::BindGroup>,
    skinned_shadow_caster_groups: [wgpu::BindGroup; MAX_SHADOW_CASCADES],
    skinned_camera_depth_caster_group: wgpu::BindGroup,

    post_uniform_buffer: wgpu::Buffer,
    default_white_linear_view: wgpu::TextureView,
    default_normal_view: wgpu::TextureView,
    default_emissive_view: wgpu::TextureView,
    default_black_hdr_view: wgpu::TextureView,
    default_material_params_buffer: wgpu::Buffer,

    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    dynamic_vertex_buffer: wgpu::Buffer,
    dynamic_vertex_capacity: usize,
    particle_buffer: wgpu::Buffer,
    particle_capacity: usize,

    sprite_camera_buffer: wgpu::Buffer,
    sprite_camera_group: wgpu::BindGroup,
    sprite_vertex_buffer: wgpu::Buffer,
    sprite_vertex_capacity: usize,

    overlay_camera_buffer: wgpu::Buffer,
    overlay_camera_group: wgpu::BindGroup,
    overlay_vertex_buffer: wgpu::Buffer,
    overlay_vertex_capacity: usize,

    mesh_texture_views: FastMap<(u64, bool), wgpu::TextureView>,
    mesh_textures: FastMap<u64, CachedTexture>,
    placeholder_view: Option<wgpu::TextureView>,
    mesh_geometries: FastMap<u64, CachedGeometry>,
    geometry_lru: std::collections::VecDeque<u64>,
    skin_vertex_buffers: FastMap<u64, BufferSlice>,
    dynamic_indices: FastMap<u64, CachedIndices>,
    sprite_textures: FastMap<u64, wgpu::BindGroup>,
    geometry_arena: GpuBufferArena,
    vram_governor: VramBudgetGovernor,
    bindless: bindless::BindlessMaterialTable,
    gpu_profiler: GpuTimestampProfiler,
    clustered: ClusteredLightState,
    culling: GpuCullingState,
    terrain_gpu: TerrainGpuState,
    foliage_gpu: FoliageGpuState,
    water_gpu: WaterGpuState,
    volumetric_fog_gpu: VolumetricFogGpuState,
    taa_gpu: TaaGpuState,
    auto_exposure: AutoExposureState,
    frame_index: u64,

    depth_target: Option<(u32, u32, u32, wgpu::TextureView)>,
    msaa_color_target: Option<(u32, u32, wgpu::TextureFormat, u32, wgpu::TextureView)>,
    shadow_map: Option<ShadowMapTarget>,
    ssao_target: Option<SsaoTarget>,
    hdr_targets: Option<HdrTargets>,
    offscreen_target: Option<(
        u32,
        u32,
        wgpu::TextureFormat,
        wgpu::Texture,
        wgpu::TextureView,
    )>,
    readback_buffer: Option<(u64, wgpu::Buffer)>,

    // Reusable CPU scratch buffers to avoid per-frame allocations.
    instance_scratch: Vec<u8>,
    dynamic_vertex_scratch: Vec<u8>,
    skin_vertex_scratch: Vec<u8>,
    skin_palette_scratch: Vec<u8>,
    skinned_instance_scratch: Vec<u8>,
    skinned_sort_scratch: Vec<(u64, u64, bool, usize)>,
    vertex_scratch: Vec<u8>,
    index_scratch: Vec<u8>,
    sprite_vertex_scratch: Vec<u8>,
    overlay_vertex_scratch: Vec<u8>,
    sprite_draws_scratch: Vec<usize>,
    overlay_draws_scratch: Vec<usize>,
    particle_scratch: Vec<u8>,
    local_lights_scratch: Vec<u8>,
    ephemeral_keepalive: Vec<(wgpu::Buffer, wgpu::Buffer)>,
    group_lookup_scratch: FastMap<(u64, u64), usize>,
    group_meta_scratch: Vec<(u64, u64)>,
    group_order_scratch: Vec<usize>,
    group_buckets_scratch: Vec<Vec<usize>>,
    dynamic_idx_scratch: Vec<usize>,
    skinned_idx_scratch: Vec<usize>,
    occluder_candidates_scratch: Vec<(f32, usize, u64)>,
    prepared_mesh_scratch: PreparedMeshPass,
    pub(crate) metrics_enabled: bool,
    pub(crate) frame_metrics: RenderFrameMetrics,
    pub(crate) skip_instance_validation: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum DepthModeKey {
    None,
    Test,
    Overlay,
}

impl From<DepthMode> for DepthModeKey {
    fn from(mode: DepthMode) -> Self {
        match mode {
            DepthMode::None => Self::None,
            DepthMode::Test => Self::Test,
            DepthMode::Overlay => Self::Overlay,
        }
    }
}

fn caster_uniform_bytes(matrix: &[[f32; 4]; 4]) -> [u8; 80] {
    let mut out = [0u8; 80];
    let mut off = 0usize;
    for col in matrix {
        for &v in col {
            out[off..off + 4].copy_from_slice(&v.to_ne_bytes());
            off += 4;
        }
    }
    debug_assert_eq!(off, 64);
    out
}

fn create_solid_1x1_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    format: wgpu::TextureFormat,
    rgba: &[u8; 4],
) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        tex.as_image_copy(),
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    tex.create_view(&Default::default())
}

pub(super) fn create_lighting_bind_group_layout(
    device: &wgpu::Device,
    skinned: bool,
) -> wgpu::BindGroupLayout {
    let mut entries = vec![
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(LIGHTING_UNIFORM_BYTES),
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(80),
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(CLUSTER_GRID_BYTES),
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 5,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(4),
            },
            count: None,
        },
    ];
    if skinned {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 6,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(SKIN_PALETTE_BYTES),
            },
            count: None,
        });
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(if skinned {
            "Skinned clustered mesh lighting layout"
        } else {
            "Clustered mesh lighting layout"
        }),
        entries: &entries,
    })
}

#[allow(clippy::too_many_arguments)]
fn create_lighting_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    lighting_buffer: &wgpu::Buffer,
    local_lights_buffer: &wgpu::Buffer,
    ssao_view: &wgpu::TextureView,
    ssao_sampler: &wgpu::Sampler,
    cluster_grid_buffer: &wgpu::Buffer,
    cluster_indices_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Mesh lighting group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: lighting_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: local_lights_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(ssao_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(ssao_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: cluster_grid_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: cluster_indices_buffer.as_entire_binding(),
            },
        ],
    })
}

fn create_caster_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    label: &str,
    binding: wgpu::BindingResource<'_>,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: binding,
        }],
    })
}

impl GpuRenderCache {
    pub(crate) fn vram_stats(&self) -> VramStats {
        let mut rt_bytes = 0u64;
        if let Some((w, h, samples, _)) = self.depth_target.as_ref() {
            rt_bytes += u64::from(*w) * u64::from(*h) * u64::from(*samples) * 4;
        }
        if let Some((w, h, fmt, samples, _)) = self.msaa_color_target.as_ref() {
            let bpp = fmt
                .block_copy_size(Some(wgpu::TextureAspect::All))
                .map_or(4, u64::from);
            rt_bytes += u64::from(*w) * u64::from(*h) * u64::from(*samples) * bpp;
        }
        if let Some(hdr) = self.hdr_targets.as_ref() {
            let full = u64::from(hdr.width) * u64::from(hdr.height) * 8;
            let bloom = u64::from(hdr.bloom_width) * u64::from(hdr.bloom_height) * 8 * 2;
            rt_bytes += full + bloom;
        }
        if let Some(ssao) = self.ssao_target.as_ref() {
            let ao_w = if ssao.half_res {
                (ssao.width / 2).max(1)
            } else {
                ssao.width
            };
            let ao_h = if ssao.half_res {
                (ssao.height / 2).max(1)
            } else {
                ssao.height
            };
            rt_bytes += u64::from(ssao.width) * u64::from(ssao.height) * 4
                + u64::from(ao_w) * u64::from(ao_h) * 4;
        }
        rt_bytes += self.culling.vram_bytes();
        rt_bytes += self.taa_gpu.vram_bytes();
        rt_bytes += self.volumetric_fog_gpu.vram_bytes();
        if let Some(sm) = self.shadow_map.as_ref() {
            rt_bytes += u64::from(sm.resolution)
                * u64::from(sm.resolution)
                * (MAX_SHADOW_CASCADES as u64)
                * 4;
        }
        if let Some((w, h, fmt, _, _)) = self.offscreen_target.as_ref() {
            let bpp = fmt
                .block_copy_size(Some(wgpu::TextureAspect::All))
                .map_or(4, u64::from);
            rt_bytes += u64::from(*w) * u64::from(*h) * bpp;
        }
        VramStats {
            buffer_pool_count: self.geometry_arena.pool_count(),
            buffer_capacity_bytes: self.geometry_arena.capacity_bytes(),
            buffer_used_bytes: self.geometry_arena.used_bytes(),
            deferred_frees: self.geometry_arena.deferred_count(),
            texture_vram_bytes: self.vram_governor.used_bytes(),
            texture_budget_bytes: self.vram_governor.budget_bytes(),
            evicted_textures_total: self.vram_governor.evicted_total(),
            render_target_vram_bytes: rt_bytes,
        }
    }

    pub(crate) fn gpu_profile(&self) -> GpuFrameProfile {
        self.gpu_profiler.last_profile().clone()
    }

    pub(crate) fn last_gpu_profile(&self) -> &GpuFrameProfile {
        self.gpu_profiler.last_profile()
    }

    pub(crate) fn arm_profiler_readback(&mut self) {
        self.gpu_profiler.arm_readback_after_submit();
        self.culling.arm_readback_after_submit();
    }

    pub(crate) fn poll_async_readbacks(&mut self) {
        self.culling.poll_completed_readbacks();
    }

    pub(crate) fn culling_stats(&self) -> CullingStats {
        self.culling.last_stats()
    }
}

#[allow(clippy::too_many_arguments)]
fn create_skinned_lighting_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    lighting_buffer: &wgpu::Buffer,
    local_lights_buffer: &wgpu::Buffer,
    ssao_view: &wgpu::TextureView,
    ssao_sampler: &wgpu::Sampler,
    cluster_grid_buffer: &wgpu::Buffer,
    cluster_indices_buffer: &wgpu::Buffer,
    skin_palette_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Skinned mesh lighting group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: lighting_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: local_lights_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(ssao_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(ssao_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: cluster_grid_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: cluster_indices_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: skin_palette_buffer.as_entire_binding(),
            },
        ],
    })
}

fn create_skinned_shadow_caster_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    caster_binding: wgpu::BufferBinding<'_>,
    skin_palette_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Skinned directional shadow caster group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(caster_binding),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: skin_palette_buffer.as_entire_binding(),
            },
        ],
    })
}
