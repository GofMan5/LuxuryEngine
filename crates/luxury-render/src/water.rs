//! AAA Gerstner Water Renderer: depth-based Beer-Lambert absorption, scene refraction,
//! Schlick Fresnel reflection, GGX sun specular, shoreline/crest foam, and underwater tint.

use std::collections::HashMap;
use wgpu::util::DeviceExt as _;

const WATER_DEFAULT_SUBDIV: u32 = 48;

/// Open-world water volume or ocean surface submitted to [`crate::FrameRequest`].
#[derive(Clone, Debug, PartialEq)]
pub struct WaterDrawData {
    pub is_ocean: bool,
    pub level_y: f32,
    pub center_xz: [f32; 2],
    pub half_extents_xz: [f32; 2],
    pub time_secs: f32,
    pub wave_amplitude: f32,
    pub wave_wavelength: f32,
    pub wave_speed: f32,
    pub deep_color: [f32; 3],
    pub shallow_color: [f32; 3],
    pub absorption: [f32; 3],
    pub foam_depth_m: f32,
    pub grid_subdiv: u32,
}

impl Default for WaterDrawData {
    fn default() -> Self {
        Self {
            is_ocean: true,
            level_y: 0.0,
            center_xz: [0.0, 0.0],
            half_extents_xz: [256.0, 256.0],
            time_secs: 0.0,
            wave_amplitude: 0.35,
            wave_wavelength: 14.0,
            wave_speed: 2.2,
            deep_color: [0.02, 0.14, 0.24],
            shallow_color: [0.08, 0.42, 0.48],
            absorption: [0.45, 0.16, 0.10],
            foam_depth_m: 1.2,
            grid_subdiv: WATER_DEFAULT_SUBDIV,
        }
    }
}

pub struct WaterGpuState {
    shader: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    uniform_buffer: wgpu::Buffer,
    sampler: wgpu::Sampler,
    mesh_verts: wgpu::Buffer,
    mesh_indices: wgpu::Buffer,
    index_count: u32,
    color_copy_tex: Option<(
        u32,
        u32,
        wgpu::TextureFormat,
        wgpu::Texture,
        wgpu::TextureView,
    )>,
    depth_copy_tex: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
    scene_render_tex: Option<(
        u32,
        u32,
        wgpu::TextureFormat,
        wgpu::Texture,
        wgpu::TextureView,
    )>,
    bind_group: Option<wgpu::BindGroup>,
}

impl WaterGpuState {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Gerstner water shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("water.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Water refraction & depth layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(208),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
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
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Water pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Water uniform buffer"),
            size: 208,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Water scene refract sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let (v_bytes, i_bytes, index_count) = build_water_grid_mesh(WATER_DEFAULT_SUBDIV);
        let mesh_verts = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Water mesh grid vertices"),
            contents: &v_bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mesh_indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Water mesh grid indices"),
            contents: &i_bytes,
            usage: wgpu::BufferUsages::INDEX,
        });

        Self {
            shader,
            layout,
            pipeline_layout,
            pipelines: HashMap::new(),
            uniform_buffer,
            sampler,
            mesh_verts,
            mesh_indices,
            index_count,
            color_copy_tex: None,
            depth_copy_tex: None,
            scene_render_tex: None,
            bind_group: None,
        }
    }

    pub fn ensure_scene_target(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> &wgpu::TextureView {
        if self
            .scene_render_tex
            .as_ref()
            .is_none_or(|(w, h, f, _, _)| *w != width || *h != height || *f != format)
        {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Water intermediate opaque color"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            self.scene_render_tex = Some((width, height, format, tex, view));
        }
        &self.scene_render_tex.as_ref().expect("just created").4
    }

    pub fn scene_target_pair(&self) -> Option<(&wgpu::Texture, &wgpu::TextureView)> {
        self.scene_render_tex.as_ref().map(|(_, _, _, t, v)| (t, v))
    }

    pub fn ensure_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self.pipelines.contains_key(&format) {
            return;
        }
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("AAA Gerstner water pipeline"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_water"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fs_water"),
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
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert(format, pipeline);
    }

    pub fn prepare_targets_and_uniform(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        color_format: wgpu::TextureFormat,
        water: &WaterDrawData,
        lighting: &crate::mesh::MeshLighting,
    ) {
        let [width, height] = size;
        self.ensure_pipeline(device, color_format);

        let mut recreate_bg = self.bind_group.is_none();
        if self
            .color_copy_tex
            .as_ref()
            .is_none_or(|(w, h, f, _, _)| *w != width || *h != height || *f != color_format)
        {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Water scene color copy"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: color_format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            self.color_copy_tex = Some((width, height, color_format, tex, view));
            recreate_bg = true;
        }
        if self
            .depth_copy_tex
            .as_ref()
            .is_none_or(|(w, h, _, _)| *w != width || *h != height)
        {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Water scene depth copy"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            self.depth_copy_tex = Some((width, height, tex, view));
            recreate_bg = true;
        }

        if recreate_bg {
            let color_view = &self.color_copy_tex.as_ref().expect("just created").4;
            let depth_view = &self.depth_copy_tex.as_ref().expect("just created").3;
            self.bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Water scene bind group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(color_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(depth_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            }));
        }

        let mut bytes = Vec::with_capacity(208);
        for col in lighting.view_projection {
            for f in col {
                bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        let sun = normalize3(lighting.light_direction);
        let scalars = [
            lighting.camera_position[0],
            lighting.camera_position[1],
            lighting.camera_position[2],
            water.time_secs,
            water.center_xz[0],
            water.center_xz[1],
            water.half_extents_xz[0].max(1.0),
            water.half_extents_xz[1].max(1.0),
            water.level_y,
            water.wave_amplitude,
            water.wave_wavelength.max(0.5),
            water.wave_speed,
            water.deep_color[0],
            water.deep_color[1],
            water.deep_color[2],
            water.foam_depth_m.max(0.05),
            water.shallow_color[0],
            water.shallow_color[1],
            water.shallow_color[2],
            if water.is_ocean { 1.0 } else { 0.0 },
            water.absorption[0],
            water.absorption[1],
            water.absorption[2],
            water.level_y - 12.0,
            sun[0],
            sun[1],
            sun[2],
            0.1_f32,
            lighting.light_color[0],
            lighting.light_color[1],
            lighting.light_color[2],
            4096.0_f32,
            width as f32,
            height as f32,
            water.grid_subdiv as f32,
            0.0_f32,
        ];
        for f in scalars {
            bytes.extend_from_slice(&f.to_le_bytes());
        }
        queue.write_buffer(&self.uniform_buffer, 0, &bytes);
    }

    pub fn encode_water_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color_src: &wgpu::Texture,
        color_dst_view: &wgpu::TextureView,
        depth_src: Option<&wgpu::Texture>,
        format: wgpu::TextureFormat,
        size: [u32; 2],
    ) {
        let [width, height] = size;
        let Some(pipeline) = self.pipelines.get(&format) else {
            return;
        };
        let (Some(bg), Some((_, _, _, color_copy, _)), Some((_, _, depth_copy, depth_copy_view))) = (
            self.bind_group.as_ref(),
            self.color_copy_tex.as_ref(),
            self.depth_copy_tex.as_ref(),
        ) else {
            return;
        };
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        encoder.copy_texture_to_texture(
            color_src.as_image_copy(),
            color_copy.as_image_copy(),
            extent,
        );
        if let Some(d_src) = depth_src {
            encoder.copy_texture_to_texture(
                d_src.as_image_copy(),
                depth_copy.as_image_copy(),
                extent,
            );
        } else {
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Water fallback clear depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_copy_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("AAA Gerstner water pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.set_vertex_buffer(0, self.mesh_verts.slice(..));
        pass.set_index_buffer(self.mesh_indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

fn build_water_grid_mesh(subdiv: u32) -> (Vec<u8>, Vec<u8>, u32) {
    let n = subdiv.clamp(4, 128);
    let stride = n + 1;
    let mut v_bytes = Vec::with_capacity((stride * stride) as usize * 8);
    for z in 0..stride {
        for x in 0..stride {
            v_bytes.extend_from_slice(&(x as f32 / n as f32).to_le_bytes());
            v_bytes.extend_from_slice(&(z as f32 / n as f32).to_le_bytes());
        }
    }
    let idx_count = n * n * 6;
    let mut i_bytes = Vec::with_capacity(idx_count as usize * 4);
    for z in 0..n {
        for x in 0..n {
            let i00 = z * stride + x;
            let i10 = i00 + 1;
            let i01 = i00 + stride;
            let i11 = i01 + 1;
            for idx in [i00, i01, i10, i11, i10, i01] {
                i_bytes.extend_from_slice(&idx.to_le_bytes());
            }
        }
    }
    (v_bytes, i_bytes, idx_count)
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let l2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if l2 > 1e-12 {
        let inv = l2.sqrt().recip();
        [v[0] * inv, v[1] * inv, v[2] * inv]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn water_wgsl_validates_without_gpu() {
        let src = include_str!("water.wgsl");
        let module = wgpu::naga::front::wgsl::parse_str(src).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}
