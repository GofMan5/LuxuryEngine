//! GPU 6-plane frustum + Hi-Z occlusion culling and indirect draw compaction.
//!
//! Renders top largest static occluders into a 1x `Depth32Float` buffer,
//! constructs a conservative max-depth `R32Float` Hi-Z mip pyramid, and dispatches
//! `gpu_cull.wgsl` to compact surviving instance transforms and atomic
//! `DrawIndexedIndirectArgs` without stalling the CPU.

use crate::mesh::{MESH_INSTANCE_BYTES, MeshLighting};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

const CULL_SLOT_IDLE: u8 = 0;
const CULL_SLOT_PENDING: u8 = 1;
const CULL_SLOT_OK: u8 = 2;
const CULL_SLOT_ERR: u8 = 3;

pub const MAX_OCCLUDER_PREZ_INSTANCES: usize = 64;
pub(crate) const CULL_PARAMS_BYTES: u64 = 96;
pub(crate) const CULL_ITEM_BYTES: usize = 48;
pub(crate) const INDIRECT_ARGS_BYTES: usize = 20;
const INITIAL_CULL_INSTANCE_CAPACITY: usize = 1024;
const INITIAL_INDIRECT_GROUP_CAPACITY: usize = 256;
const MAX_READBACK_GROUPS: usize = 2048;
const READBACK_RING_SLOTS: usize = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CullingStats {
    pub submitted_instances: u32,
    pub surviving_instances: u32,
    pub culled_instances: u32,
    pub occluder_instances: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CullItemInput {
    pub(crate) aabb_min: [f32; 3],
    pub(crate) has_bounds: bool,
    pub(crate) aabb_max: [f32; 3],
    pub(crate) group_id: u32,
    pub(crate) in_instance_idx: u32,
    pub(crate) out_base_instance: u32,
    pub(crate) material_idx: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct IndirectGroupInit {
    pub(crate) index_count: u32,
}

struct CullReadbackSlot {
    buffer: wgpu::Buffer,
    ready: Arc<AtomicU8>,
    mapped: bool,
    group_count: u32,
    submitted_instances: u32,
    occluder_instances: u32,
}

struct HizPyramid {
    width: u32,
    height: u32,
    mip_count: u32,
    depth_view: wgpu::TextureView,
    full_hiz_view: wgpu::TextureView,
    copy_bind_group: wgpu::BindGroup,
    downsample_groups: Vec<wgpu::BindGroup>,
    mip_dims: Vec<(u32, u32)>,
}

pub(crate) struct GpuCullingState {
    params_buffer: wgpu::Buffer,
    cull_items_buffer: wgpu::Buffer,
    cull_items_capacity: usize,
    pub(crate) culled_instance_buffer: wgpu::Buffer,
    culled_instance_capacity: usize,
    pub(crate) culled_mat_indices_buffer: wgpu::Buffer,
    pub(crate) indirect_args_buffer: wgpu::Buffer,
    indirect_capacity: usize,

    copy_layout: wgpu::BindGroupLayout,
    copy_pipeline: wgpu::ComputePipeline,
    downsample_layout: wgpu::BindGroupLayout,
    downsample_pipeline: wgpu::ComputePipeline,
    cull_layout: wgpu::BindGroupLayout,
    cull_pipeline: wgpu::ComputePipeline,
    cull_bind_group: Option<wgpu::BindGroup>,
    cull_bind_group_dirty: bool,
    last_in_buffer_size: u64,

    hiz: Option<HizPyramid>,
    items_scratch: Vec<u8>,
    prev_items_scratch: Vec<u8>,
    cull_items_uploaded: bool,
    indirect_scratch: Vec<u8>,

    readback_slots: Vec<CullReadbackSlot>,
    readback_cursor: usize,
    frame_armed: bool,
    last_group_count: u32,
    last_submitted_instances: u32,
    last_occluder_instances: u32,
    last_stats: CullingStats,
}

impl GpuCullingState {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let params_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GPU cull params uniform"),
            size: CULL_PARAMS_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cull_items_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GPU cull instance bounds"),
            size: (INITIAL_CULL_INSTANCE_CAPACITY * CULL_ITEM_BYTES) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let culled_instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GPU culled static mesh instances"),
            size: (INITIAL_CULL_INSTANCE_CAPACITY * MESH_INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let culled_mat_indices_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GPU culled bindless material indices"),
            size: (INITIAL_CULL_INSTANCE_CAPACITY * 4) as u64,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let indirect_args_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GPU draw_indexed_indirect args"),
            size: (INITIAL_INDIRECT_GROUP_CAPACITY * INDIRECT_ARGS_BYTES) as u64,
            usage: wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let copy_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Hi-Z depth copy layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let copy_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Hi-Z depth copy pipeline layout"),
            bind_group_layouts: &[Some(&copy_layout)],
            immediate_size: 0,
        });
        let copy_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Hi-Z depth copy shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("hiz_copy.wgsl").into()),
        });
        let copy_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Hi-Z depth copy compute pipeline"),
            layout: Some(&copy_pipeline_layout),
            module: &copy_shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });

        let downsample_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Hi-Z mip downsample layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let downsample_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Hi-Z mip downsample pipeline layout"),
                bind_group_layouts: &[Some(&downsample_layout)],
                immediate_size: 0,
            });
        let downsample_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Hi-Z mip downsample shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("hiz_downsample.wgsl").into()),
        });
        let downsample_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Hi-Z mip downsample compute pipeline"),
                layout: Some(&downsample_pipeline_layout),
                module: &downsample_shader,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });

        let cull_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("GPU frustum + Hi-Z cull layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(CULL_PARAMS_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(CULL_ITEM_BYTES as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(MESH_INSTANCE_BYTES as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(MESH_INSTANCE_BYTES as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(INDIRECT_ARGS_BYTES as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(4),
                    },
                    count: None,
                },
            ],
        });
        let cull_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("GPU frustum + Hi-Z cull pipeline layout"),
            bind_group_layouts: &[Some(&cull_layout)],
            immediate_size: 0,
        });
        let cull_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("GPU frustum + Hi-Z cull shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("gpu_cull.wgsl").into()),
        });
        let cull_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("GPU frustum + Hi-Z cull compute pipeline"),
            layout: Some(&cull_pipeline_layout),
            module: &cull_shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });

        let readback_size = (MAX_READBACK_GROUPS * INDIRECT_ARGS_BYTES) as u64;
        let readback_slots = (0..READBACK_RING_SLOTS)
            .map(|idx| CullReadbackSlot {
                buffer: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(if idx == 0 {
                        "GPU cull stats readback 0"
                    } else {
                        "GPU cull stats readback"
                    }),
                    size: readback_size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                ready: Arc::new(AtomicU8::new(CULL_SLOT_IDLE)),
                mapped: false,
                group_count: 0,
                submitted_instances: 0,
                occluder_instances: 0,
            })
            .collect();

        Self {
            params_buffer,
            cull_items_buffer,
            cull_items_capacity: INITIAL_CULL_INSTANCE_CAPACITY,
            culled_instance_buffer,
            culled_instance_capacity: INITIAL_CULL_INSTANCE_CAPACITY,
            culled_mat_indices_buffer,
            indirect_args_buffer,
            indirect_capacity: INITIAL_INDIRECT_GROUP_CAPACITY,
            copy_layout,
            copy_pipeline,
            downsample_layout,
            downsample_pipeline,
            cull_layout,
            cull_pipeline,
            cull_bind_group: None,
            cull_bind_group_dirty: true,
            last_in_buffer_size: 0,
            hiz: None,
            items_scratch: Vec::new(),
            prev_items_scratch: Vec::new(),
            cull_items_uploaded: false,
            indirect_scratch: Vec::new(),
            readback_slots,
            readback_cursor: 0,
            frame_armed: false,
            last_group_count: 0,
            last_submitted_instances: 0,
            last_occluder_instances: 0,
            last_stats: CullingStats::default(),
        }
    }

    pub(crate) fn poll_completed_readbacks(&mut self) {
        for slot in &mut self.readback_slots {
            let state = slot.ready.load(Ordering::Acquire);
            if state == CULL_SLOT_IDLE || state == CULL_SLOT_PENDING {
                continue;
            }
            slot.ready.store(CULL_SLOT_IDLE, Ordering::Release);
            let surviving = if state == CULL_SLOT_OK {
                let count = (slot.group_count as usize).min(MAX_READBACK_GROUPS);
                if count > 0 {
                    let slice = slot.buffer.slice(0..(count * INDIRECT_ARGS_BYTES) as u64);
                    if let Ok(view) = slice.get_mapped_range() {
                        let mut total = 0u32;
                        let (chunks, _) = view.as_chunks::<INDIRECT_ARGS_BYTES>();
                        for chunk in chunks {
                            let inst_count =
                                u32::from_ne_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                            total = total.saturating_add(inst_count);
                        }
                        drop(view);
                        total
                    } else {
                        0
                    }
                } else {
                    0
                }
            } else {
                0
            };
            slot.buffer.unmap();
            slot.mapped = false;
            if state == CULL_SLOT_OK {
                self.last_stats = CullingStats {
                    submitted_instances: slot.submitted_instances,
                    surviving_instances: surviving,
                    culled_instances: slot.submitted_instances.saturating_sub(surviving),
                    occluder_instances: slot.occluder_instances,
                };
            }
        }
    }

    pub(crate) fn arm_readback_after_submit(&mut self) {
        if !self.frame_armed {
            return;
        }
        self.frame_armed = false;
        let idx = self.readback_cursor;
        let slot = &mut self.readback_slots[idx];
        if slot.mapped || slot.ready.load(Ordering::Acquire) != CULL_SLOT_IDLE {
            return;
        }
        let copy_bytes =
            ((slot.group_count as usize).min(MAX_READBACK_GROUPS) * INDIRECT_ARGS_BYTES) as u64;
        if copy_bytes == 0 {
            self.last_stats = CullingStats {
                submitted_instances: slot.submitted_instances,
                surviving_instances: 0,
                culled_instances: slot.submitted_instances,
                occluder_instances: slot.occluder_instances,
            };
            return;
        }
        slot.mapped = true;
        slot.ready.store(CULL_SLOT_PENDING, Ordering::Release);
        let ready = Arc::clone(&slot.ready);
        slot.buffer
            .slice(0..copy_bytes)
            .map_async(wgpu::MapMode::Read, move |res| {
                ready.store(
                    if res.is_ok() {
                        CULL_SLOT_OK
                    } else {
                        CULL_SLOT_ERR
                    },
                    Ordering::Release,
                );
            });
        self.readback_cursor = (self.readback_cursor + 1) % READBACK_RING_SLOTS;
    }

    pub(crate) fn last_stats(&self) -> CullingStats {
        self.last_stats
    }

    pub(crate) fn clear_stats(&mut self) {
        self.last_stats = CullingStats::default();
    }

    pub(crate) fn vram_bytes(&self) -> u64 {
        let mut total = self.params_buffer.size()
            + self.cull_items_buffer.size()
            + self.culled_instance_buffer.size()
            + self.indirect_args_buffer.size();
        if let Some(ref pyr) = self.hiz {
            let px = u64::from(pyr.width) * u64::from(pyr.height);
            total += px * 4 + (px * 4 * 4) / 3;
        }
        total
    }

    pub(crate) fn ensure_hiz_target(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> &wgpu::TextureView {
        let w = width.max(1);
        let h = height.max(1);
        let copy_layout = &self.copy_layout;
        let downsample_layout = &self.downsample_layout;
        let needs_recreate =
            !matches!(self.hiz, Some(ref pyr) if pyr.width == w && pyr.height == h);
        if needs_recreate {
            self.cull_bind_group_dirty = true;
            let pyr = build_hiz_pyramid(copy_layout, downsample_layout, device, w, h);
            return &self.hiz.insert(pyr).depth_view;
        }
        let pyr = self
            .hiz
            .get_or_insert_with(|| build_hiz_pyramid(copy_layout, downsample_layout, device, w, h));
        &pyr.depth_view
    }

    pub(crate) fn encode_hiz_pyramid(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let Some(pyr) = self.hiz.as_ref() else {
            return;
        };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Hi-Z depth pyramid downsample"),
            timestamp_writes,
        });
        pass.set_pipeline(&self.copy_pipeline);
        pass.set_bind_group(0, &pyr.copy_bind_group, &[]);
        pass.dispatch_workgroups(pyr.width.div_ceil(8), pyr.height.div_ceil(8), 1);

        pass.set_pipeline(&self.downsample_pipeline);
        for (idx, group) in pyr.downsample_groups.iter().enumerate() {
            let (mw, mh) = pyr.mip_dims[idx + 1];
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(mw.div_ceil(8), mh.div_ceil(8), 1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_gpu_cull(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        in_instance_buffer: &wgpu::Buffer,
        lighting: &MeshLighting,
        items: &[CullItemInput],
        groups: &[IndirectGroupInit],
        occluder_count: u32,
        hiz_enabled: bool,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) -> (u32, u64) {
        self.poll_completed_readbacks();
        self.frame_armed = false;
        self.last_group_count = groups.len() as u32;
        self.last_submitted_instances = items.len() as u32;
        self.last_occluder_instances = occluder_count;
        if items.is_empty() || groups.is_empty() {
            self.last_stats = CullingStats::default();
            return (0, 0);
        }

        if items.len() > self.cull_items_capacity {
            let new_cap = items.len().next_power_of_two();
            self.cull_items_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU cull instance bounds (resized)"),
                size: (new_cap * CULL_ITEM_BYTES) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.cull_items_capacity = new_cap;
            self.cull_bind_group_dirty = true;
            self.cull_items_uploaded = false;
        }
        if items.len() > self.culled_instance_capacity {
            let new_cap = items.len().next_power_of_two();
            self.culled_instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU culled static mesh instances (resized)"),
                size: (new_cap * MESH_INSTANCE_BYTES) as u64,
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.culled_mat_indices_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU culled bindless material indices (resized)"),
                size: (new_cap * 4) as u64,
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.culled_instance_capacity = new_cap;
            self.cull_bind_group_dirty = true;
        }
        if groups.len() > self.indirect_capacity {
            let new_cap = groups.len().next_power_of_two();
            self.indirect_args_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU draw_indexed_indirect args (resized)"),
                size: (new_cap * INDIRECT_ARGS_BYTES) as u64,
                usage: wgpu::BufferUsages::INDIRECT
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            self.indirect_capacity = new_cap;
            self.cull_bind_group_dirty = true;
        }

        self.items_scratch.clear();
        self.items_scratch.reserve(items.len() * CULL_ITEM_BYTES);
        for item in items {
            let mut buf = [0u8; CULL_ITEM_BYTES];
            let has_bounds = if item.has_bounds { 1.0f32 } else { 0.0f32 };
            buf[0..4].copy_from_slice(&item.aabb_min[0].to_ne_bytes());
            buf[4..8].copy_from_slice(&item.aabb_min[1].to_ne_bytes());
            buf[8..12].copy_from_slice(&item.aabb_min[2].to_ne_bytes());
            buf[12..16].copy_from_slice(&has_bounds.to_ne_bytes());
            buf[16..20].copy_from_slice(&item.aabb_max[0].to_ne_bytes());
            buf[20..24].copy_from_slice(&item.aabb_max[1].to_ne_bytes());
            buf[24..28].copy_from_slice(&item.aabb_max[2].to_ne_bytes());
            buf[32..36].copy_from_slice(&item.group_id.to_ne_bytes());
            buf[36..40].copy_from_slice(&item.in_instance_idx.to_ne_bytes());
            buf[40..44].copy_from_slice(&item.out_base_instance.to_ne_bytes());
            buf[44..48].copy_from_slice(&item.material_idx.to_ne_bytes());
            self.items_scratch.extend_from_slice(&buf);
        }
        let mut upload_calls = 0u32;
        let mut upload_bytes = 0u64;
        if !self.cull_items_uploaded || self.prev_items_scratch != self.items_scratch {
            queue.write_buffer(&self.cull_items_buffer, 0, &self.items_scratch);
            upload_calls += 1;
            upload_bytes += self.items_scratch.len() as u64;
            std::mem::swap(&mut self.prev_items_scratch, &mut self.items_scratch);
            self.cull_items_uploaded = true;
        }

        self.indirect_scratch.clear();
        self.indirect_scratch
            .reserve(groups.len() * INDIRECT_ARGS_BYTES);
        for grp in groups {
            let mut buf = [0u8; INDIRECT_ARGS_BYTES];
            buf[0..4].copy_from_slice(&grp.index_count.to_ne_bytes());
            self.indirect_scratch.extend_from_slice(&buf);
        }
        queue.write_buffer(&self.indirect_args_buffer, 0, &self.indirect_scratch);
        upload_calls += 1;
        upload_bytes += self.indirect_scratch.len() as u64;

        let Some(pyr) = self.hiz.as_ref() else {
            return (upload_calls, upload_bytes);
        };
        let params_bytes = pack_cull_params(
            &lighting.view_projection,
            pyr.width,
            pyr.height,
            pyr.mip_count,
            hiz_enabled,
            items.len() as u32,
            groups.len() as u32,
        );
        queue.write_buffer(&self.params_buffer, 0, &params_bytes);
        upload_calls += 1;
        upload_bytes += params_bytes.len() as u64;

        let in_buf_size = in_instance_buffer.size();
        let needs_bg = self.cull_bind_group_dirty
            || self.cull_bind_group.is_none()
            || self.last_in_buffer_size != in_buf_size;
        let cull_bg = if needs_bg {
            self.cull_bind_group_dirty = false;
            self.last_in_buffer_size = in_buf_size;
            self.cull_bind_group
                .insert(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("GPU frustum + Hi-Z cull bind group"),
                    layout: &self.cull_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.params_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.cull_items_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: in_instance_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: self.culled_instance_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: self.indirect_args_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wgpu::BindingResource::TextureView(&pyr.full_hiz_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: self.culled_mat_indices_buffer.as_entire_binding(),
                        },
                    ],
                }))
        } else if let Some(ref bg) = self.cull_bind_group {
            bg
        } else {
            return (upload_calls, upload_bytes);
        };

        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("GPU frustum + Hi-Z occlusion cull"),
                timestamp_writes,
            });
            pass.set_pipeline(&self.cull_pipeline);
            pass.set_bind_group(0, cull_bg, &[]);
            pass.dispatch_workgroups((items.len() as u32).div_ceil(64), 1, 1);
        }

        let slot = &mut self.readback_slots[self.readback_cursor];
        if slot.ready.load(Ordering::Acquire) == CULL_SLOT_IDLE && !slot.mapped {
            let copy_bytes = (groups.len().min(MAX_READBACK_GROUPS) * INDIRECT_ARGS_BYTES) as u64;
            if copy_bytes > 0 {
                encoder.copy_buffer_to_buffer(
                    &self.indirect_args_buffer,
                    0,
                    &slot.buffer,
                    0,
                    copy_bytes,
                );
                slot.group_count = groups.len() as u32;
                slot.submitted_instances = items.len() as u32;
                slot.occluder_instances = occluder_count;
                self.frame_armed = true;
            }
        }
        (upload_calls, upload_bytes)
    }
}

fn pack_cull_params(
    view_projection: &[[f32; 4]; 4],
    width: u32,
    height: u32,
    mip_count: u32,
    hiz_enabled: bool,
    item_count: u32,
    group_count: u32,
) -> [u8; CULL_PARAMS_BYTES as usize] {
    let mut out = [0u8; CULL_PARAMS_BYTES as usize];
    let mut off = 0usize;
    for col in view_projection {
        for &f in col {
            out[off..off + 4].copy_from_slice(&f.to_ne_bytes());
            off += 4;
        }
    }
    for f in [
        width as f32,
        height as f32,
        mip_count.saturating_sub(1) as f32,
        if hiz_enabled { 1.0 } else { 0.0 },
    ] {
        out[off..off + 4].copy_from_slice(&f.to_ne_bytes());
        off += 4;
    }
    for u in [item_count, group_count, 0u32, 0u32] {
        out[off..off + 4].copy_from_slice(&u.to_ne_bytes());
        off += 4;
    }
    debug_assert_eq!(off, CULL_PARAMS_BYTES as usize);
    out
}

fn build_hiz_pyramid(
    copy_layout: &wgpu::BindGroupLayout,
    downsample_layout: &wgpu::BindGroupLayout,
    device: &wgpu::Device,
    w: u32,
    h: u32,
) -> HizPyramid {
    let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Hi-Z occluder depth prepass (1x Depth32Float)"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let depth_view = depth_tex.create_view(&Default::default());

    let mip_count = w.max(h).ilog2() + 1;
    let hiz_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Hi-Z depth pyramid (R32Float)"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: mip_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
    });
    let full_hiz_view = hiz_tex.create_view(&Default::default());
    let mut mip_views = Vec::with_capacity(mip_count as usize);
    let mut mip_dims = Vec::with_capacity(mip_count as usize);
    let mut mw = w;
    let mut mh = h;
    for mip in 0..mip_count {
        mip_views.push(hiz_tex.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Hi-Z pyramid mip"),
            base_mip_level: mip,
            mip_level_count: Some(1),
            ..Default::default()
        }));
        mip_dims.push((mw, mh));
        mw = (mw / 2).max(1);
        mh = (mh / 2).max(1);
    }

    let copy_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Hi-Z depth copy bind group"),
        layout: copy_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&depth_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&mip_views[0]),
            },
        ],
    });
    let mut downsample_groups = Vec::with_capacity(mip_count.saturating_sub(1) as usize);
    for mip in 1..mip_count as usize {
        downsample_groups.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Hi-Z downsample mip bind group"),
            layout: downsample_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&mip_views[mip - 1]),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&mip_views[mip]),
                },
            ],
        }));
    }
    HizPyramid {
        width: w,
        height: h,
        mip_count,
        depth_view,
        full_hiz_view,
        copy_bind_group,
        downsample_groups,
        mip_dims,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hiz_and_gpu_cull_wgsl_validate_without_gpu() {
        for source in [
            include_str!("hiz_copy.wgsl"),
            include_str!("hiz_downsample.wgsl"),
            include_str!("gpu_cull.wgsl"),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(source).unwrap();
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .unwrap();
        }
    }
}
