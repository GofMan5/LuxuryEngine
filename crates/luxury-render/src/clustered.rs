//! Clustered Forward+ GPU light binning (`16 x 9 x 24 = 3,456` 3D froxels).
//!
//! Replaces the fixed 16-light uniform cap with up to [`MAX_LOCAL_LIGHTS`]
//! (`1,024`) analytical point/spot lights binned per-froxel via compute.

use crate::mesh::{MAX_LOCAL_LIGHTS, MeshLighting, compute_view_frame_bounds, invert_4x4};

pub const CLUSTER_GRID_X: u32 = 16;
pub const CLUSTER_GRID_Y: u32 = 9;
pub const CLUSTER_GRID_Z: u32 = 24;
pub const TOTAL_CLUSTERS: u32 = CLUSTER_GRID_X * CLUSTER_GRID_Y * CLUSTER_GRID_Z;
pub const MAX_LIGHTS_PER_CLUSTER: u32 = 128;
pub const CLUSTER_GRID_BYTES: u64 = (TOTAL_CLUSTERS as u64) * 8;
pub const CLUSTER_INDICES_BYTES: u64 =
    (TOTAL_CLUSTERS as u64) * (MAX_LIGHTS_PER_CLUSTER as u64) * 4;
pub(crate) const LOCAL_LIGHTS_STORAGE_BYTES: u64 = 16 + (MAX_LOCAL_LIGHTS as u64) * 64;
const CLUSTER_PARAMS_BYTES: u64 = 128;

pub(crate) struct ClusteredLightState {
    params_buffer: wgpu::Buffer,
    pub(crate) cluster_grid_buffer: wgpu::Buffer,
    pub(crate) cluster_indices_buffer: wgpu::Buffer,
    counter_buffer: wgpu::Buffer,
    cull_pipeline: wgpu::ComputePipeline,
    cull_bind_group: wgpu::BindGroup,
}

impl ClusteredLightState {
    pub(crate) fn new(device: &wgpu::Device, local_lights_buffer: &wgpu::Buffer) -> Self {
        let params_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Clustered Forward+ params uniform"),
            size: CLUSTER_PARAMS_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cluster_grid_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Clustered Forward+ froxel grid (offset, count)"),
            size: CLUSTER_GRID_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cluster_indices_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Clustered Forward+ light index list"),
            size: CLUSTER_INDICES_BYTES,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let counter_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Clustered Forward+ atomic list counter"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Clustered light cull layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(CLUSTER_PARAMS_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(80),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(CLUSTER_GRID_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(4),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(16),
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Clustered light cull pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Clustered light cull shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("cluster_cull.wgsl").into()),
        });
        let cull_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Clustered light cull compute pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });

        let cull_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Clustered light cull bind group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: local_lights_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: cluster_grid_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: cluster_indices_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: counter_buffer.as_entire_binding(),
                },
            ],
        });

        Self {
            params_buffer,
            cluster_grid_buffer,
            cluster_indices_buffer,
            counter_buffer,
            cull_pipeline,
            cull_bind_group,
        }
    }

    pub(crate) fn dispatch_cluster_cull(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        lighting: &MeshLighting,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let inv_vp = invert_4x4(&lighting.view_projection);
        let (fwd, z_near, z_far) = compute_view_frame_bounds(&inv_vp, lighting.camera_position);
        let mut bytes = [0u8; CLUSTER_PARAMS_BYTES as usize];
        let mut off = 0usize;
        for col in &inv_vp {
            for f in col {
                bytes[off..off + 4].copy_from_slice(&f.to_ne_bytes());
                off += 4;
            }
        }
        for f in [
            lighting.camera_position[0],
            lighting.camera_position[1],
            lighting.camera_position[2],
            1.0,
            fwd[0],
            fwd[1],
            fwd[2],
            0.0,
            z_near,
            z_far,
            CLUSTER_GRID_X as f32,
            CLUSTER_GRID_Y as f32,
        ] {
            bytes[off..off + 4].copy_from_slice(&f.to_ne_bytes());
            off += 4;
        }
        for u in [CLUSTER_GRID_Z, MAX_LIGHTS_PER_CLUSTER, TOTAL_CLUSTERS, 0u32] {
            bytes[off..off + 4].copy_from_slice(&u.to_ne_bytes());
            off += 4;
        }
        debug_assert_eq!(off, CLUSTER_PARAMS_BYTES as usize);
        queue.write_buffer(&self.params_buffer, 0, &bytes);
        encoder.clear_buffer(&self.counter_buffer, 0, None);

        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Clustered Forward+ light cull"),
            timestamp_writes,
        });
        pass.set_pipeline(&self.cull_pipeline);
        pass.set_bind_group(0, &self.cull_bind_group, &[]);
        // 16/4 = 4, 9/3 = 3, 24/4 = 6
        pass.dispatch_workgroups(4, 3, 6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cluster_cull_wgsl_validates_without_gpu() {
        let module = wgpu::naga::front::wgsl::parse_str(include_str!("cluster_cull.wgsl")).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }

    #[test]
    fn cluster_grid_constants_match_froxel_dispatch() {
        assert_eq!(CLUSTER_GRID_X % 4, 0);
        assert_eq!(CLUSTER_GRID_Y % 3, 0);
        assert_eq!(CLUSTER_GRID_Z % 4, 0);
        assert_eq!(TOTAL_CLUSTERS, 3456);
    }
}
