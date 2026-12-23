//! GPU compute grass/foliage scatter (`0..120m`) with terrain alignment, frustum culling,
//! wind sway, up to 32 interactive bending spheres, and `draw_indexed_indirect` rendering.

use crate::mesh::FrustumPlanes;
use crate::terrain::TerrainDrawData;
use std::collections::HashMap;
use wgpu::util::DeviceExt as _;

pub const MAX_FOLIAGE_INSTANCES: u32 = 65_536;
pub const MAX_FOLIAGE_BENDERS: usize = 32;
const BLADE_INDEX_COUNT: u32 = 15; // 5 triangles forming a 3-segment curved blade

/// Interactive CPU description for GPU-scattered foliage around a focus point.
#[derive(Clone, Debug, PartialEq)]
pub struct FoliageDrawData {
    pub center_xz: [f32; 2],
    pub radius_m: f32,
    pub grid_dim: u32,
    pub ground_y: f32,
    pub time_secs: f32,
    pub wind_dir_xz: [f32; 2],
    pub wind_strength: f32,
    pub blade_width: f32,
    pub blade_height: f32,
    pub base_color: [f32; 3],
    pub tip_color: [f32; 3],
    pub density: f32,
    /// Dynamic spheres `[x, y, z, radius]` (players, vehicles, explosions) bending grass.
    pub benders: Vec<[f32; 4]>,
}

impl Default for FoliageDrawData {
    fn default() -> Self {
        Self {
            center_xz: [0.0, 0.0],
            radius_m: 120.0,
            grid_dim: 96,
            ground_y: 0.0,
            time_secs: 0.0,
            wind_dir_xz: [0.8, 0.6],
            wind_strength: 0.45,
            blade_width: 0.14,
            blade_height: 0.65,
            base_color: [0.10, 0.30, 0.08],
            tip_color: [0.34, 0.66, 0.18],
            density: 0.92,
            benders: Vec::new(),
        }
    }
}

pub struct FoliageGpuState {
    scatter_pipeline: wgpu::ComputePipeline,
    render_shader: wgpu::ShaderModule,
    render_pipeline_layout: wgpu::PipelineLayout,
    pub render_pipelines: HashMap<(wgpu::TextureFormat, u32), wgpu::RenderPipeline>,
    scatter_uniform_buffer: wgpu::Buffer,
    dummy_heights_buffer: wgpu::Buffer,
    dummy_holes_buffer: wgpu::Buffer,
    instances_buffer: wgpu::Buffer,
    pub indirect_buffer: wgpu::Buffer,
    scatter_layout: wgpu::BindGroupLayout,
    scatter_bind_group: Option<wgpu::BindGroup>,
    render_uniform_buffer: wgpu::Buffer,
    render_bind_group: wgpu::BindGroup,
    blade_vertices: wgpu::Buffer,
    blade_indices: wgpu::Buffer,
    pub active_grid_dim: u32,
}

impl FoliageGpuState {
    pub fn new(device: &wgpu::Device, lighting_layout: &wgpu::BindGroupLayout) -> Self {
        let scatter_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("GPU foliage scatter shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("foliage_scatter.wgsl").into()),
        });
        let render_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("GPU foliage render shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("foliage.wgsl").into()),
        });

        let scatter_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Foliage scatter layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(160),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(4),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(4),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(32),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(20),
                    },
                    count: None,
                },
            ],
        });
        let scatter_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Foliage scatter pipeline layout"),
                bind_group_layouts: &[Some(&scatter_layout)],
                immediate_size: 0,
            });
        let scatter_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Foliage compute scatter"),
            layout: Some(&scatter_pipeline_layout),
            module: &scatter_shader,
            entry_point: Some("cs_scatter"),
            compilation_options: Default::default(),
            cache: None,
        });

        let render_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Foliage render data layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(
                            48 + MAX_FOLIAGE_BENDERS as u64 * 16,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(32),
                    },
                    count: None,
                },
            ],
        });
        let render_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Foliage render pipeline layout"),
                bind_group_layouts: &[Some(lighting_layout), Some(&render_layout)],
                immediate_size: 0,
            });

        let scatter_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Foliage scatter uniform"),
            size: 160,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let dummy_heights_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Foliage dummy heights"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let dummy_holes_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Foliage dummy holes"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let instances_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Foliage scattered instances"),
            size: u64::from(MAX_FOLIAGE_INSTANCES) * 32,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let indirect_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Foliage indirect draw args"),
            size: 20,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let render_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Foliage render uniform"),
            size: (48 + MAX_FOLIAGE_BENDERS * 16) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let render_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Foliage render bind group"),
            layout: &render_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: render_uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instances_buffer.as_entire_binding(),
                },
            ],
        });

        let (blade_verts, blade_idxs) = build_blade_mesh();
        let blade_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Foliage 3-segment blade vertices"),
            contents: &blade_verts,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let blade_indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Foliage 3-segment blade indices"),
            contents: &blade_idxs,
            usage: wgpu::BufferUsages::INDEX,
        });

        Self {
            scatter_pipeline,
            render_shader,
            render_pipeline_layout,
            render_pipelines: HashMap::new(),
            scatter_uniform_buffer,
            dummy_heights_buffer,
            dummy_holes_buffer,
            instances_buffer,
            indirect_buffer,
            scatter_layout,
            scatter_bind_group: None,
            render_uniform_buffer,
            render_bind_group,
            blade_vertices,
            blade_indices,
            active_grid_dim: 0,
        }
    }

    pub fn ensure_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
    ) {
        let key = (format, sample_count);
        if self.render_pipelines.contains_key(&key) {
            return;
        }
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("GPU foliage pipeline"),
            layout: Some(&self.render_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.render_shader,
                entry_point: Some("vs_foliage"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.render_shader,
                entry_point: Some("fs_foliage"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        self.render_pipelines.insert(key, pipeline);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_and_dispatch(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        data: &FoliageDrawData,
        view_projection: [[f32; 4]; 4],
        terrain_opt: Option<&TerrainDrawData>,
        terrain_buffers: Option<(&wgpu::Buffer, &wgpu::Buffer)>,
    ) {
        let dim = data.grid_dim.clamp(8, 256);
        self.active_grid_dim = dim;
        let radius = data.radius_m.clamp(4.0, 200.0);
        let spacing = (radius * 2.0) / (dim as f32);
        let snap_x = (data.center_xz[0] / spacing).round() * spacing;
        let snap_z = (data.center_xz[1] / spacing).round() * spacing;

        let (t_origin, t_cell, t_w, t_d, has_terrain) = match (terrain_opt, terrain_buffers) {
            (Some(t), Some(_)) => (
                t.origin,
                t.cell_size_m,
                t.grid_width as f32,
                t.grid_depth as f32,
                1.0_f32,
            ),
            _ => ([0.0, data.ground_y, 0.0], 1.0, 2.0, 2.0, 0.0_f32),
        };
        let frustum = FrustumPlanes::from_view_projection(view_projection);

        let mut s_bytes = Vec::with_capacity(160);
        for v in [
            snap_x,
            snap_z,
            radius,
            spacing,
            dim as f32,
            data.time_secs,
            data.density.clamp(0.0, 1.0),
            has_terrain,
            t_origin[0],
            t_origin[1],
            t_origin[2],
            t_cell,
            t_w,
            t_d,
            data.blade_width,
            data.blade_height,
        ] {
            s_bytes.extend_from_slice(&v.to_le_bytes());
        }
        for plane in frustum.planes {
            for f in plane {
                s_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        queue.write_buffer(&self.scatter_uniform_buffer, 0, &s_bytes);

        let mut args = [0_u8; 20];
        args[0..4].copy_from_slice(&BLADE_INDEX_COUNT.to_le_bytes());
        queue.write_buffer(&self.indirect_buffer, 0, &args);

        let mut r_bytes = Vec::with_capacity(48 + MAX_FOLIAGE_BENDERS * 16);
        let bender_count = data.benders.len().min(MAX_FOLIAGE_BENDERS);
        for v in [
            data.wind_dir_xz[0],
            data.wind_dir_xz[1],
            data.wind_strength,
            data.time_secs,
            data.base_color[0],
            data.base_color[1],
            data.base_color[2],
            bender_count as f32,
            data.tip_color[0],
            data.tip_color[1],
            data.tip_color[2],
            0.55_f32,
        ] {
            r_bytes.extend_from_slice(&v.to_le_bytes());
        }
        for i in 0..MAX_FOLIAGE_BENDERS {
            let b = data.benders.get(i).copied().unwrap_or([0.0; 4]);
            for f in b {
                r_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        queue.write_buffer(&self.render_uniform_buffer, 0, &r_bytes);

        let (heights_buf, holes_buf) =
            terrain_buffers.unwrap_or((&self.dummy_heights_buffer, &self.dummy_holes_buffer));
        // Rebuild scatter bind group cleanly each frame when terrain buffers might swap or resize.
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Foliage scatter bind group"),
            layout: &self.scatter_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.scatter_uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: heights_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: holes_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.instances_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.indirect_buffer.as_entire_binding(),
                },
            ],
        });
        let _ = self.scatter_bind_group.insert(bg);

        let groups = dim.div_ceil(8);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("GPU foliage scatter compute"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.scatter_pipeline);
        pass.set_bind_group(0, self.scatter_bind_group.as_ref().expect("just set"), &[]);
        pass.dispatch_workgroups(groups, groups, 1);
    }

    pub fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        format: wgpu::TextureFormat,
        sample_count: u32,
        lighting_group: &'a wgpu::BindGroup,
    ) {
        let Some(pipe) = self.render_pipelines.get(&(format, sample_count)) else {
            return;
        };
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, lighting_group, &[]);
        pass.set_bind_group(1, &self.render_bind_group, &[]);
        pass.set_vertex_buffer(0, self.blade_vertices.slice(..));
        pass.set_index_buffer(self.blade_indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed_indirect(&self.indirect_buffer, 0);
    }
}

fn build_blade_mesh() -> (Vec<u8>, Vec<u8>) {
    // 7 vertices: base pair, lower-mid pair, upper-mid pair, apex tip.
    let verts: [[f32; 2]; 7] = [
        [-0.5, 0.0],
        [0.5, 0.0],
        [-0.4, 0.35],
        [0.4, 0.35],
        [-0.25, 0.7],
        [0.25, 0.7],
        [0.0, 1.0],
    ];
    let idxs: [u32; 15] = [0, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4, 4, 5, 6];
    let mut v_bytes = Vec::with_capacity(verts.len() * 8);
    for [x, y] in verts {
        v_bytes.extend_from_slice(&x.to_le_bytes());
        v_bytes.extend_from_slice(&y.to_le_bytes());
    }
    let mut i_bytes = Vec::with_capacity(idxs.len() * 4);
    for i in idxs {
        i_bytes.extend_from_slice(&i.to_le_bytes());
    }
    (v_bytes, i_bytes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn foliage_wgsl_shaders_validate_without_gpu() {
        for (name, src) in [
            ("foliage_scatter.wgsl", include_str!("foliage_scatter.wgsl")),
            ("foliage.wgsl", include_str!("foliage.wgsl")),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("{name} parse error: {e:?}"));
            let mut validator = wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::empty(),
            );
            validator
                .validate(&module)
                .unwrap_or_else(|e| panic!("{name} validation error: {e:?}"));
        }
    }
}
