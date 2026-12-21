//! Froxel Volumetric Fog (`80 x 45 x 32`) with CSM shadows and local light shafts.

use crate::mesh::{
    MeshLighting, RenderQuality, SHADOW_UNIFORM_BYTES, compute_view_frame_bounds, invert_4x4,
};
use std::collections::HashMap;

pub const FROXEL_X: u32 = 80;
pub const FROXEL_Y: u32 = 45;
pub const FROXEL_Z: u32 = 32;
pub const FROXEL_COUNT: usize = (FROXEL_X * FROXEL_Y * FROXEL_Z) as usize;
const FOG_UNIFORM_BYTES: u64 = 208;

/// Computes linear froxel storage buffer index `(z * 45 + y) * 80 + x`.
#[inline]
pub const fn froxel_index(x: u32, y: u32, z: u32) -> usize {
    ((z * FROXEL_Y + y) * FROXEL_X + x) as usize
}

/// Maps normalized slice `slice_f` in `[0, 32]` onto exponential view depth `[z_near, z_far]`.
#[inline]
pub fn froxel_slice_depth(slice_f: f32, z_near: f32, z_far: f32) -> f32 {
    let zn = z_near.max(0.05);
    let zf = z_far.max(zn + 1.0);
    zn * (zf / zn).powf((slice_f / FROXEL_Z as f32).clamp(0.0, 1.0))
}

pub(crate) struct VolumetricFogGpuState {
    uniform_buffer: wgpu::Buffer,
    scatter_buffer: wgpu::Buffer,
    integrated_buffer: wgpu::Buffer,
    compute_layout: wgpu::BindGroupLayout,
    composite_layout: wgpu::BindGroupLayout,
    scatter_pipeline: wgpu::ComputePipeline,
    integrate_pipeline: wgpu::ComputePipeline,
    composite_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    composite_shader: wgpu::ShaderModule,
    composite_pipeline_layout: wgpu::PipelineLayout,
    fallback_shadow_uniform: wgpu::Buffer,
    fallback_shadow_view: wgpu::TextureView,
    depth_copy: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
    cached_compute_bg: Option<(
        wgpu::Buffer,
        wgpu::Buffer,
        wgpu::TextureView,
        wgpu::BindGroup,
    )>,
    cached_comp_bg: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

impl VolumetricFogGpuState {
    pub fn new(device: &wgpu::Device) -> Self {
        let compute_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Froxel volumetric fog compute"),
            source: wgpu::ShaderSource::Wgsl(include_str!("volumetric_fog.wgsl").into()),
        });
        let composite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Froxel volumetric fog composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("volumetric_composite.wgsl").into()),
        });

        let froxel_buf_bytes = (FROXEL_COUNT * 16) as u64;
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Froxel fog uniform"),
            size: FOG_UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let scatter_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Froxel scatter storage"),
            size: froxel_buf_bytes,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let integrated_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Froxel integrated storage"),
            size: froxel_buf_bytes,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let fallback_shadow_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Froxel fallback shadow uniform"),
            size: SHADOW_UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let fallback_shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Froxel fallback 1x1x4 shadow array"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 4,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let fallback_shadow_view = fallback_shadow_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        let compute_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Froxel compute layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(FOG_UNIFORM_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(SHADOW_UNIFORM_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });

        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Froxel composite layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(FOG_UNIFORM_BYTES),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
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
            ],
        });

        let compute_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Froxel compute pipeline layout"),
            bind_group_layouts: &[Some(&compute_layout)],
            immediate_size: 0,
        });
        let scatter_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Froxel scatter pipeline"),
            layout: Some(&compute_pl),
            module: &compute_shader,
            entry_point: Some("cs_scatter"),
            compilation_options: Default::default(),
            cache: None,
        });
        let integrate_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Froxel integrate pipeline"),
            layout: Some(&compute_pl),
            module: &compute_shader,
            entry_point: Some("cs_integrate"),
            compilation_options: Default::default(),
            cache: None,
        });
        let composite_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Froxel composite pipeline layout"),
                bind_group_layouts: &[Some(&composite_layout)],
                immediate_size: 0,
            });

        Self {
            uniform_buffer,
            scatter_buffer,
            integrated_buffer,
            compute_layout,
            composite_layout,
            scatter_pipeline,
            integrate_pipeline,
            composite_pipelines: HashMap::new(),
            composite_shader,
            composite_pipeline_layout,
            fallback_shadow_uniform,
            fallback_shadow_view,
            depth_copy: None,
            cached_compute_bg: None,
            cached_comp_bg: None,
        }
    }

    pub(crate) fn vram_bytes(&self) -> u64 {
        let froxels = self.scatter_buffer.size() + self.integrated_buffer.size();
        let depth_copy = match self.depth_copy {
            Some((w, h, _, _)) => u64::from(w) * u64::from(h) * 4,
            None => 0,
        };
        froxels + depth_copy
    }

    pub(crate) fn ensure_depth_copy(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> (&wgpu::Texture, &wgpu::TextureView) {
        let recreate = !matches!(self.depth_copy, Some((w, h, _, _)) if w == width && h == height);
        if recreate {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Post depth copy (cached)"),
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
            self.depth_copy = Some((width, height, tex, view));
        }
        let (_, _, tex, view) = self.depth_copy.as_ref().expect("just created");
        (tex, view)
    }

    fn ensure_composite_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self.composite_pipelines.contains_key(&format) {
            return;
        }
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Froxel volumetric composite pipeline"),
            layout: Some(&self.composite_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.composite_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.composite_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::SrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Zero,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        self.composite_pipelines.insert(format, pipeline);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_pass(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        lighting: &MeshLighting,
        quality: RenderQuality,
        local_lights_buffer: &wgpu::Buffer,
        shadow_resources: Option<(&wgpu::Buffer, &wgpu::TextureView)>,
        shadow_sampler: &wgpu::Sampler,
        depth_view: &wgpu::TextureView,
        hdr_view: &wgpu::TextureView,
    ) {
        let inv_vp = invert_4x4(&lighting.view_projection);
        let (_, z_near, z_far) = compute_view_frame_bounds(&inv_vp, lighting.camera_position);
        let sun_len = (lighting.light_direction[0].powi(2)
            + lighting.light_direction[1].powi(2)
            + lighting.light_direction[2].powi(2))
        .sqrt()
        .max(1e-5);
        let sun_dir = [
            lighting.light_direction[0] / sun_len,
            lighting.light_direction[1] / sun_len,
            lighting.light_direction[2] / sun_len,
        ];
        let mut bytes = [0u8; FOG_UNIFORM_BYTES as usize];
        let mut off = 0usize;
        let mut push_f = |v: f32| {
            bytes[off..off + 4].copy_from_slice(&v.to_ne_bytes());
            off += 4;
        };
        for c in &inv_vp {
            for &v in c {
                push_f(v);
            }
        }
        for c in &lighting.view_projection {
            for &v in c {
                push_f(v);
            }
        }
        for v in [
            lighting.camera_position[0],
            lighting.camera_position[1],
            lighting.camera_position[2],
            quality.volumetric_density.max(0.002),
            sun_dir[0],
            sun_dir[1],
            sun_dir[2],
            0.65,
            lighting.light_color[0],
            lighting.light_color[1],
            lighting.light_color[2],
            z_near,
            quality.atmosphere.fog_color[0],
            quality.atmosphere.fog_color[1],
            quality.atmosphere.fog_color[2],
            z_far.min(400.0).max(z_near + 8.0),
            quality.atmosphere.fog_height_falloff.max(0.0),
            if shadow_resources.is_some() { 1.0 } else { 0.0 },
            lighting.ambient * 0.5,
            0.0,
        ] {
            push_f(v);
        }
        debug_assert_eq!(off, FOG_UNIFORM_BYTES as usize);
        queue.write_buffer(&self.uniform_buffer, 0, &bytes);

        let (shadow_buf, shadow_view) = match shadow_resources {
            Some((b, v)) => (b, v),
            None => (&self.fallback_shadow_uniform, &self.fallback_shadow_view),
        };
        let compute_valid = matches!(
            self.cached_compute_bg,
            Some((ref ll, ref sb, ref sv, _))
                if ll == local_lights_buffer && sb == shadow_buf && sv == shadow_view
        );
        if !compute_valid {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Froxel compute group"),
                layout: &self.compute_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.scatter_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.integrated_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: local_lights_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: shadow_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(shadow_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::Sampler(shadow_sampler),
                    },
                ],
            });
            self.cached_compute_bg = Some((
                local_lights_buffer.clone(),
                shadow_buf.clone(),
                shadow_view.clone(),
                bg,
            ));
        }
        let Some((_, _, _, ref compute_bg)) = self.cached_compute_bg else {
            return;
        };
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Froxel volumetric fog scatter & integrate"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.scatter_pipeline);
            cpass.set_bind_group(0, compute_bg, &[]);
            cpass.dispatch_workgroups(
                FROXEL_X.div_ceil(8),
                FROXEL_Y.div_ceil(4),
                FROXEL_Z.div_ceil(4),
            );
            cpass.set_pipeline(&self.integrate_pipeline);
            cpass.set_bind_group(0, compute_bg, &[]);
            cpass.dispatch_workgroups(FROXEL_X.div_ceil(8), FROXEL_Y.div_ceil(8), 1);
        }

        self.ensure_composite_pipeline(device, wgpu::TextureFormat::Rgba16Float);
        let comp_valid = matches!(
            self.cached_comp_bg,
            Some((ref dv, _)) if dv == depth_view
        );
        if !comp_valid {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Froxel composite group"),
                layout: &self.composite_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.integrated_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(depth_view),
                    },
                ],
            });
            self.cached_comp_bg = Some((depth_view.clone(), bg));
        }
        let Some((_, ref comp_bg)) = self.cached_comp_bg else {
            return;
        };
        let Some(comp_pipe) = self
            .composite_pipelines
            .get(&wgpu::TextureFormat::Rgba16Float)
        else {
            return;
        };
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Froxel volumetric fog composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr_view,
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
        rpass.set_pipeline(comp_pipe);
        rpass.set_bind_group(0, comp_bg, &[]);
        rpass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn froxel_indexing_and_exponential_depth_mapping_are_strictly_monotonic() {
        assert_eq!(froxel_index(0, 0, 0), 0);
        assert_eq!(froxel_index(79, 44, 31), FROXEL_COUNT - 1);
        let d0 = froxel_slice_depth(0.0, 0.1, 400.0);
        let d16 = froxel_slice_depth(16.0, 0.1, 400.0);
        let d32 = froxel_slice_depth(32.0, 0.1, 400.0);
        assert!((d0 - 0.1).abs() < 1e-4);
        assert!(d16 > d0 && d16 < d32);
        assert!((d32 - 400.0).abs() < 1e-3);
    }
}
