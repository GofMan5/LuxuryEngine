//! Motion-Reprojected Temporal Anti-Aliasing (Halton 2,3 + YCoCg 3x3 clamp) & Auto-Exposure.

use crate::mesh::invert_4x4;

fn mul_4x4(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] =
                a[0][r] * b[0][c] + a[1][r] * b[1][c] + a[2][r] * b[2][c] + a[3][r] * b[3][c];
        }
    }
    out
}

const TAA_UNIFORM_BYTES: u64 = 80;

/// Radical-inverse Halton sequence element for base `b` (`2` or `3`).
fn halton(mut index: u64, base: u64) -> f32 {
    let mut f = 1.0f32;
    let mut r = 0.0f32;
    let bf = base as f32;
    while index > 0 {
        f /= bf;
        r += f * ((index % base) as f32);
        index /= base;
    }
    r
}

/// 16-sample Halton `(2, 3)` subpixel jitter scaled to NDC (`[-1/w, +1/w]`, `[-1/h, +1/h]`).
#[inline]
pub fn halton_jitter_ndc(frame_index: u64, width: u32, height: u32) -> [f32; 2] {
    let idx = (frame_index % 16) + 1;
    let jx = halton(idx, 2) - 0.5;
    let jy = halton(idx, 3) - 0.5;
    [
        (2.0 * jx) / (width.max(1) as f32),
        (2.0 * jy) / (height.max(1) as f32),
    ]
}

/// Applies post-projection NDC XY translation jitter to a column-major `view_projection` matrix.
pub fn apply_projection_jitter(mut vp: [[f32; 4]; 4], jitter_ndc: [f32; 2]) -> [[f32; 4]; 4] {
    // Row 0 and Row 1 gain `jitter * Row 3` so clip.xy += jitter * clip.w.
    for col in &mut vp {
        let w = col[3];
        col[0] += jitter_ndc[0] * w;
        col[1] += jitter_ndc[1] * w;
    }
    vp
}

/// Temporal luminance adaptation (eye adaptation / Auto-Exposure).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoExposureState {
    pub current_exposure: f32,
    pub adapt_speed_up: f32,
    pub adapt_speed_down: f32,
    pub min_exposure: f32,
    pub max_exposure: f32,
    pub target_middle_gray: f32,
}

impl Default for AutoExposureState {
    fn default() -> Self {
        Self {
            current_exposure: 1.0,
            adapt_speed_up: 3.0,
            adapt_speed_down: 1.5,
            min_exposure: 0.25,
            max_exposure: 4.5,
            target_middle_gray: 0.18,
        }
    }
}

impl AutoExposureState {
    pub fn update(&mut self, avg_scene_luminance: f32, dt_secs: f32) -> f32 {
        let luma = avg_scene_luminance.max(1e-3);
        let desired = (self.target_middle_gray / luma).clamp(self.min_exposure, self.max_exposure);
        let rate = if desired > self.current_exposure {
            self.adapt_speed_up
        } else {
            self.adapt_speed_down
        };
        let alpha = 1.0 - (-dt_secs.max(0.0) * rate).exp();
        self.current_exposure += (desired - self.current_exposure) * alpha;
        self.current_exposure
    }
}

struct TaaHistoryPair {
    width: u32,
    height: u32,
    pair: [(wgpu::Texture, wgpu::TextureView); 2],
}

pub(crate) struct TaaGpuState {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    history_textures: Option<TaaHistoryPair>,
    cached_bgs: Option<(wgpu::TextureView, wgpu::TextureView, [wgpu::BindGroup; 2])>,
    history_idx: usize,
    prev_vp: Option<[[f32; 4]; 4]>,
}

impl TaaGpuState {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("TAA reprojection resolve shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("taa.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("TAA bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(TAA_UNIFORM_BYTES),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("TAA pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("TAA resolve pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_taa"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("TAA uniform"),
            size: TAA_UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            layout,
            pipeline,
            uniform_buffer,
            history_textures: None,
            cached_bgs: None,
            history_idx: 0,
            prev_vp: None,
        }
    }

    pub(crate) fn vram_bytes(&self) -> u64 {
        match self.history_textures {
            Some(ref h) => u64::from(h.width) * u64::from(h.height) * 8 * 2,
            None => 0,
        }
    }

    fn ensure_history_pair(&mut self, device: &wgpu::Device, width: u32, height: u32) -> bool {
        let recreate = !matches!(
            self.history_textures,
            Some(ref h) if h.width == width && h.height == height
        );
        if recreate {
            let make = |label: &str| {
                let tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                let view = tex.create_view(&Default::default());
                (tex, view)
            };
            self.history_textures = Some(TaaHistoryPair {
                width,
                height,
                pair: [make("TAA history A"), make("TAA history B")],
            });
            self.cached_bgs = None;
            self.history_idx = 0;
            self.prev_vp = None;
            return false;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_resolve_and_copy(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        width: u32,
        height: u32,
        unjittered_vp: [[f32; 4]; 4],
        hdr_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        linear_sampler: &wgpu::Sampler,
    ) {
        let had_pair = self.ensure_history_pair(device, width, height);
        let history_valid = had_pair && self.prev_vp.is_some();
        let prev_vp = self.prev_vp.unwrap_or(unjittered_vp);
        let inv_curr_vp = invert_4x4(&unjittered_vp);
        let reproject = mul_4x4(&prev_vp, &inv_curr_vp);

        let mut bytes = [0u8; TAA_UNIFORM_BYTES as usize];
        let mut idx = 0usize;
        for c in &reproject {
            for v in c {
                bytes[idx..idx + 4].copy_from_slice(&v.to_ne_bytes());
                idx += 4;
            }
        }
        let flags = [
            1.0 / (width.max(1) as f32),
            1.0 / (height.max(1) as f32),
            if history_valid { 1.0 } else { 0.0 },
            0.14,
        ];
        for v in flags {
            bytes[idx..idx + 4].copy_from_slice(&v.to_ne_bytes());
            idx += 4;
        }
        queue.write_buffer(&self.uniform_buffer, 0, &bytes);

        let src_hist_idx = self.history_idx;
        let dst_hist_idx = 1 - self.history_idx;
        let Some(hist) = self.history_textures.as_ref() else {
            return;
        };
        let pair = &hist.pair;
        let bg_valid = matches!(
            self.cached_bgs,
            Some((ref h, ref d, _)) if h == hdr_view && d == depth_view
        );
        if !bg_valid {
            let make_bg = |label: &str, src_idx: usize| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.uniform_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(hdr_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&pair[src_idx].1),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(depth_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(linear_sampler),
                        },
                    ],
                })
            };
            self.cached_bgs = Some((
                hdr_view.clone(),
                depth_view.clone(),
                [
                    make_bg("TAA resolve bind group A", 0),
                    make_bg("TAA resolve bind group B", 1),
                ],
            ));
        }
        let Some((_, _, ref bgs)) = self.cached_bgs else {
            return;
        };
        let bg = &bgs[src_hist_idx];
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("TAA temporal resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &pair[dst_hist_idx].1,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_texture(
            pair[dst_hist_idx].0.as_image_copy(),
            hdr_view.texture().as_image_copy(),
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.history_idx = dst_hist_idx;
        self.prev_vp = Some(unjittered_vp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halton_jitter_spans_subpixel_quadrants_and_auto_exposure_adapts() {
        let j1 = halton_jitter_ndc(0, 100, 100);
        let j2 = halton_jitter_ndc(1, 100, 100);
        assert_ne!(j1, j2);
        assert!(j1[0].abs() <= 0.01 && j1[1].abs() <= 0.01);

        let mut ae = AutoExposureState::default();
        let bright = ae.update(2.0, 0.5);
        assert!(bright < 1.0, "bright scene lowers exposure: {bright}");
        let dark = ae.update(0.03, 1.0);
        assert!(dark > bright, "dark scene raises exposure: {dark}");
    }
}
