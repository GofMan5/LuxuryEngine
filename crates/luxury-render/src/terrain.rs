//! GPU CDLOD terrain mesh instancer, heightfield/splat/hole uploader, and bind-group cache.

use std::collections::HashMap;
use wgpu::util::DeviceExt as _;

pub const TERRAIN_PATCH_DIM: u32 = 32;
pub const TERRAIN_PATCH_INDEX_COUNT: u32 = TERRAIN_PATCH_DIM * TERRAIN_PATCH_DIM * 6;
const MAX_TERRAIN_NODES: usize = 4096;

/// Single terrain PBR layer descriptor consumed by [`TerrainDrawData`].
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainLayerGpu {
    pub albedo: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
    pub uv_scale: f32,
    pub height_contrast: f32,
    pub slope_rock_weight: f32,
}

/// Selected CDLOD quadtree node submitted to the GPU instancer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainNodeGpu {
    pub origin_x: f32,
    pub origin_z: f32,
    pub size_m: f32,
    pub lod_level: u32,
    pub morph_start_m: f32,
    pub morph_end_m: f32,
}

/// Frame payload describing an open-world terrain surface to render.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainDrawData {
    pub origin: [f32; 3],
    pub grid_width: u32,
    pub grid_depth: u32,
    pub cell_size_m: f32,
    pub height_scale_m: f32,
    pub heights_u16: Vec<u16>,
    pub splat_weights: Vec<[u8; 8]>,
    pub hole_mask: Vec<u8>,
    pub layers: Vec<TerrainLayerGpu>,
    pub nodes: Vec<TerrainNodeGpu>,
}

impl TerrainDrawData {
    /// Generates fallback CDLOD nodes from the heightfield extent when `nodes` is empty.
    pub fn resolve_nodes(&self, camera_pos: [f32; 3]) -> Vec<TerrainNodeGpu> {
        if !self.nodes.is_empty() {
            return self.nodes.iter().take(MAX_TERRAIN_NODES).copied().collect();
        }
        let span_x = (self.grid_width.saturating_sub(1) as f32) * self.cell_size_m;
        let span_z = (self.grid_depth.saturating_sub(1) as f32) * self.cell_size_m;
        let span = span_x.max(span_z).max(self.cell_size_m * 16.0);
        let leaf_size = (self.cell_size_m * 16.0).max(8.0);
        let mut lod_count = 0_u32;
        let mut size = leaf_size;
        while size < span && lod_count < 4 {
            size *= 2.0;
            lod_count += 1;
        }
        let mut ranges = [0.0_f32; 6];
        let mut r = leaf_size * 2.5;
        for slot in ranges.iter_mut().take((lod_count + 1) as usize) {
            *slot = r;
            r *= 2.15;
        }
        let mut out = Vec::new();
        visit_default_node(
            self.origin,
            span_x,
            span_z,
            self.origin[0],
            self.origin[2],
            size,
            lod_count,
            camera_pos,
            &ranges,
            &mut out,
        );
        out
    }
}

#[allow(clippy::too_many_arguments)]
fn visit_default_node(
    origin: [f32; 3],
    span_x: f32,
    span_z: f32,
    ox: f32,
    oz: f32,
    size: f32,
    lod: u32,
    cam: [f32; 3],
    ranges: &[f32; 6],
    out: &mut Vec<TerrainNodeGpu>,
) {
    if out.len() >= MAX_TERRAIN_NODES || ox >= origin[0] + span_x || oz >= origin[2] + span_z {
        return;
    }
    let dx = cam[0].clamp(ox, ox + size) - cam[0];
    let dz = cam[2].clamp(oz, oz + size) - cam[2];
    let dist = (dx * dx + dz * dz).sqrt();
    let range = ranges[lod as usize];
    if lod == 0 || dist > ranges[(lod - 1) as usize] || out.len() + 4 > MAX_TERRAIN_NODES {
        out.push(TerrainNodeGpu {
            origin_x: ox,
            origin_z: oz,
            size_m: size,
            lod_level: lod,
            morph_start_m: range * 0.65,
            morph_end_m: range,
        });
        return;
    }
    let half = size * 0.5;
    for (cx, cz) in [(0.0, 0.0), (half, 0.0), (0.0, half), (half, half)] {
        visit_default_node(
            origin,
            span_x,
            span_z,
            ox + cx,
            oz + cz,
            half,
            lod - 1,
            cam,
            ranges,
            out,
        );
    }
}

/// GPU buffers, patch mesh, and cached pipelines for CDLOD terrain rendering.
pub struct TerrainGpuState {
    pub shader: wgpu::ShaderModule,
    pub terrain_layout: wgpu::BindGroupLayout,
    pub pipeline_layout: wgpu::PipelineLayout,
    pub shadowed_pipeline_layout: wgpu::PipelineLayout,
    pub pipelines: HashMap<(wgpu::TextureFormat, u32, bool), wgpu::RenderPipeline>,
    depth_pipeline: wgpu::RenderPipeline,
    pub patch_vertices: wgpu::Buffer,
    pub patch_indices: wgpu::Buffer,
    uniform_buffer: wgpu::Buffer,
    nodes_buffer: wgpu::Buffer,
    heights_buffer: wgpu::Buffer,
    splats_buffer: wgpu::Buffer,
    holes_buffer: wgpu::Buffer,
    layers_buffer: wgpu::Buffer,
    nodes_cap: usize,
    heights_cap: usize,
    splats_cap: usize,
    holes_cap: usize,
    bind_group: Option<wgpu::BindGroup>,
    last_data_signature: u64,
    pub active_node_count: u32,
}

impl TerrainGpuState {
    pub fn new(
        device: &wgpu::Device,
        lighting_layout: &wgpu::BindGroupLayout,
        shadow_sample_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("CDLOD terrain shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("terrain.wgsl").into()),
        });
        let terrain_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Terrain GPU resources layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(48),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(4),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(8),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(4),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(32),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Terrain pipeline layout"),
            bind_group_layouts: &[Some(lighting_layout), Some(&terrain_layout)],
            immediate_size: 0,
        });
        let shadowed_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Terrain shadowed pipeline layout"),
                bind_group_layouts: &[
                    Some(lighting_layout),
                    Some(&terrain_layout),
                    Some(shadow_sample_layout),
                ],
                immediate_size: 0,
            });

        let (patch_verts, patch_idxs) = build_patch_mesh();
        let patch_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CDLOD 33x33 patch vertices"),
            contents: &patch_verts,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let patch_indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CDLOD 33x33 patch indices"),
            contents: &patch_idxs,
            usage: wgpu::BufferUsages::INDEX,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Terrain uniform"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let nodes_cap = 256;
        let heights_cap = 4096;
        let splats_cap = 4096;
        let holes_cap = 1024;
        let nodes_buffer = create_storage(device, "Terrain nodes", nodes_cap * 32);
        let heights_buffer = create_storage(device, "Terrain heights", heights_cap * 4);
        let splats_buffer = create_storage(device, "Terrain splats", splats_cap * 8);
        let holes_buffer = create_storage(device, "Terrain holes", holes_cap * 4);
        let layers_buffer = create_storage(device, "Terrain layers", 8 * 32);

        let depth_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("CDLOD terrain depth prepass pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_terrain"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                })],
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            shader,
            terrain_layout,
            pipeline_layout,
            shadowed_pipeline_layout,
            pipelines: HashMap::new(),
            depth_pipeline,
            patch_vertices,
            patch_indices,
            uniform_buffer,
            nodes_buffer,
            heights_buffer,
            splats_buffer,
            holes_buffer,
            layers_buffer,
            nodes_cap,
            heights_cap,
            splats_cap,
            holes_cap,
            bind_group: None,
            last_data_signature: 0,
            active_node_count: 0,
        }
    }

    pub fn ensure_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
        shadowed: bool,
    ) {
        let key = (format, sample_count, shadowed);
        if self.pipelines.contains_key(&key) {
            return;
        }
        let layout = if shadowed {
            &self.shadowed_pipeline_layout
        } else {
            &self.pipeline_layout
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("CDLOD terrain pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_terrain"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(if shadowed {
                    "fs_terrain_shadowed"
                } else {
                    "fs_terrain"
                }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                front_face: wgpu::FrontFace::Ccw,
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
        self.pipelines.insert(key, pipeline);
    }

    /// Uploads terrain arrays when geometry/splats change and updates CDLOD patch nodes every frame.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &TerrainDrawData,
        camera_pos: [f32; 3],
    ) {
        let mut resized = self.bind_group.is_none();
        let nodes = data.resolve_nodes(camera_pos);
        self.active_node_count = nodes.len() as u32;
        if nodes.len() > self.nodes_cap {
            self.nodes_cap = nodes.len().next_power_of_two();
            self.nodes_buffer = create_storage(device, "Terrain nodes", self.nodes_cap * 32);
            resized = true;
        }
        let mut node_bytes = Vec::with_capacity(nodes.len() * 32);
        for n in &nodes {
            node_bytes.extend_from_slice(&n.origin_x.to_le_bytes());
            node_bytes.extend_from_slice(&n.origin_z.to_le_bytes());
            node_bytes.extend_from_slice(&n.size_m.to_le_bytes());
            node_bytes.extend_from_slice(&(n.lod_level as f32).to_le_bytes());
            node_bytes.extend_from_slice(&n.morph_start_m.to_le_bytes());
            node_bytes.extend_from_slice(&n.morph_end_m.to_le_bytes());
            node_bytes.extend_from_slice(&0.0_f32.to_le_bytes());
            node_bytes.extend_from_slice(&0.0_f32.to_le_bytes());
        }
        if !node_bytes.is_empty() {
            queue.write_buffer(&self.nodes_buffer, 0, &node_bytes);
        }

        let mut u_bytes = Vec::with_capacity(48);
        for v in [
            data.origin[0],
            data.origin[1],
            data.origin[2],
            data.cell_size_m,
            data.grid_width as f32,
            data.grid_depth as f32,
            data.height_scale_m,
            data.layers.len().min(8) as f32,
        ] {
            u_bytes.extend_from_slice(&v.to_le_bytes());
        }
        let has_holes = u32::from(!data.hole_mask.is_empty());
        for flag in [has_holes, 0_u32, 0_u32, 0_u32] {
            u_bytes.extend_from_slice(&flag.to_le_bytes());
        }
        queue.write_buffer(&self.uniform_buffer, 0, &u_bytes);

        let sig = hash_terrain_data(data);
        if sig != self.last_data_signature || resized {
            self.last_data_signature = sig;
            let h_len = data.heights_u16.len().max(1);
            if h_len > self.heights_cap {
                self.heights_cap = h_len.next_power_of_two();
                self.heights_buffer =
                    create_storage(device, "Terrain heights", self.heights_cap * 4);
                resized = true;
            }
            let mut h_bytes = Vec::with_capacity(h_len * 4);
            for &h in &data.heights_u16 {
                let m = (f32::from(h) / 65535.0) * data.height_scale_m;
                h_bytes.extend_from_slice(&m.to_le_bytes());
            }
            if !h_bytes.is_empty() {
                queue.write_buffer(&self.heights_buffer, 0, &h_bytes);
            }

            let s_len = data.splat_weights.len().max(1);
            if s_len > self.splats_cap {
                self.splats_cap = s_len.next_power_of_two();
                self.splats_buffer = create_storage(device, "Terrain splats", self.splats_cap * 8);
                resized = true;
            }
            let mut s_bytes = Vec::with_capacity(s_len * 8);
            if data.splat_weights.is_empty() {
                s_bytes.resize(8, 0);
                s_bytes[0] = 255;
            } else {
                for w in &data.splat_weights {
                    s_bytes.extend_from_slice(w);
                }
            }
            queue.write_buffer(&self.splats_buffer, 0, &s_bytes);

            let hole_word_count = data.hole_mask.len().div_ceil(4).max(1);
            if hole_word_count > self.holes_cap {
                self.holes_cap = hole_word_count.next_power_of_two();
                self.holes_buffer = create_storage(device, "Terrain holes", self.holes_cap * 4);
                resized = true;
            }
            let mut hole_bytes = vec![0_u8; hole_word_count * 4];
            if !data.hole_mask.is_empty() {
                hole_bytes[..data.hole_mask.len()].copy_from_slice(&data.hole_mask);
            }
            queue.write_buffer(&self.holes_buffer, 0, &hole_bytes);

            let mut l_bytes = Vec::with_capacity(8 * 32);
            for i in 0..8 {
                if let Some(l) = data.layers.get(i) {
                    for f in [
                        l.albedo[0],
                        l.albedo[1],
                        l.albedo[2],
                        l.roughness,
                        l.metallic,
                        l.uv_scale,
                        l.height_contrast,
                        l.slope_rock_weight,
                    ] {
                        l_bytes.extend_from_slice(&f.to_le_bytes());
                    }
                } else {
                    l_bytes.extend_from_slice(&[0_u8; 32]);
                }
            }
            queue.write_buffer(&self.layers_buffer, 0, &l_bytes);
        }

        if resized {
            self.bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Terrain bind group"),
                layout: &self.terrain_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.nodes_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.heights_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.splats_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: self.holes_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.layers_buffer.as_entire_binding(),
                    },
                ],
            }));
        }
    }

    pub fn bind_group(&self) -> Option<&wgpu::BindGroup> {
        self.bind_group.as_ref()
    }

    pub fn height_and_hole_buffers(&self) -> (&wgpu::Buffer, &wgpu::Buffer) {
        (&self.heights_buffer, &self.holes_buffer)
    }

    /// Writes terrain depth into the 1x camera depth prepass target so SSAO and
    /// water refraction/depth-test see the actual island surface under MSAA.
    pub fn draw_depth_only(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        lighting_group: &wgpu::BindGroup,
    ) {
        let Some(terrain_group) = self.bind_group.as_ref() else {
            return;
        };
        if self.active_node_count == 0 {
            return;
        }
        pass.set_pipeline(&self.depth_pipeline);
        pass.set_bind_group(0, lighting_group, &[]);
        pass.set_bind_group(1, terrain_group, &[]);
        pass.set_vertex_buffer(0, self.patch_vertices.slice(..));
        pass.set_index_buffer(self.patch_indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..TERRAIN_PATCH_INDEX_COUNT, 0, 0..self.active_node_count);
    }
}

fn create_storage(device: &wgpu::Device, label: &str, size_bytes: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size_bytes.max(32) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn build_patch_mesh() -> (Vec<u8>, Vec<u8>) {
    let verts_per_side = TERRAIN_PATCH_DIM + 1;
    let mut v_bytes = Vec::with_capacity((verts_per_side * verts_per_side) as usize * 8);
    for z in 0..verts_per_side {
        for x in 0..verts_per_side {
            v_bytes.extend_from_slice(&(x as f32).to_le_bytes());
            v_bytes.extend_from_slice(&(z as f32).to_le_bytes());
        }
    }
    let mut i_bytes = Vec::with_capacity(TERRAIN_PATCH_INDEX_COUNT as usize * 4);
    for z in 0..TERRAIN_PATCH_DIM {
        for x in 0..TERRAIN_PATCH_DIM {
            let i00 = z * verts_per_side + x;
            let i10 = i00 + 1;
            let i01 = i00 + verts_per_side;
            let i11 = i01 + 1;
            // CCW triangles facing +Y: (i00, i01, i10) and (i11, i10, i01).
            for idx in [i00, i01, i10, i11, i10, i01] {
                i_bytes.extend_from_slice(&idx.to_le_bytes());
            }
        }
    }
    (v_bytes, i_bytes)
}

fn hash_terrain_data(data: &TerrainDrawData) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(&data.grid_width.to_le_bytes());
    mix(&data.grid_depth.to_le_bytes());
    mix(&data.height_scale_m.to_le_bytes());
    mix(&(data.heights_u16.len() as u64).to_le_bytes());
    if !data.heights_u16.is_empty() {
        mix(&data.heights_u16[0].to_le_bytes());
        mix(&data.heights_u16[data.heights_u16.len() / 2].to_le_bytes());
        mix(&data.heights_u16[data.heights_u16.len() - 1].to_le_bytes());
    }
    mix(&(data.hole_mask.len() as u64).to_le_bytes());
    for l in &data.layers {
        mix(&l.albedo[0].to_le_bytes());
        mix(&l.roughness.to_le_bytes());
        mix(&l.slope_rock_weight.to_le_bytes());
    }
    h
}
