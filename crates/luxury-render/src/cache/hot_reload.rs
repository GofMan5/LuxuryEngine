//! Safe WGSL shader hot-reload and GPU asset cache invalidation on `wgpu 30.0.2`.
//!
//! Uses `device.push_error_scope(ErrorFilter::Validation)` around both shader compilation
//! and pipeline creation. Any syntax/type/layout validation error rejects the swap and
//! leaves the Last-Known-Good `ShaderModule` and `RenderPipeline`s completely intact.

use super::*;
use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll, Waker},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadableShader {
    Mesh,
    MeshBindless,
    Post,
}

impl ReloadableShader {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mesh => "mesh.wgsl",
            Self::MeshBindless => "mesh_bindless.wgsl",
            Self::Post => "post.wgsl",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderReloadError {
    pub shader: ReloadableShader,
    pub message: String,
}

impl std::fmt::Display for ShaderReloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "shader hot-reload failed for {}: {}",
            self.shader.label(),
            self.message
        )
    }
}

impl std::error::Error for ShaderReloadError {}

/// Synchronously resolves `wgpu`'s error-scope pop future using `Waker::noop()`
/// (100% Safe Rust, zero external async executor dependencies).
fn pop_validation_error(
    device: &wgpu::Device,
    guard: wgpu::ErrorScopeGuard,
) -> Option<wgpu::Error> {
    let mut fut = std::pin::pin!(guard.pop());
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    for _ in 0..16 {
        if let Poll::Ready(err) = Pin::as_mut(&mut fut).poll(&mut cx) {
            return err;
        }
        let _ = device.poll(wgpu::PollType::Poll);
    }
    Some(wgpu::Error::Internal {
        source: Box::new(io::Error::new(
            io::ErrorKind::TimedOut,
            "timed out waiting for wgpu validation error scope",
        )),
        description: "validation error scope did not resolve promptly".to_owned(),
    })
}

fn build_mesh_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    sample_count: u32,
    shadowed: bool,
    skinned: bool,
) -> wgpu::RenderPipeline {
    let rigid_buffers = [Some(mesh_vertex_layout()), Some(mesh_instance_layout())];
    let skinned_buffers = [
        Some(mesh_vertex_layout()),
        Some(mesh_instance_layout()),
        Some(skin_vertex_layout()),
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(if skinned {
            "Luxury lit skinned mesh pipeline (hot-reloaded)"
        } else {
            "Luxury lit mesh pipeline (hot-reloaded)"
        }),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(if skinned { "vs_skinned" } else { "vs_main" }),
            compilation_options: Default::default(),
            buffers: if skinned {
                &skinned_buffers
            } else {
                &rigid_buffers
            },
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(if shadowed { "fs_shadowed" } else { "fs_main" }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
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
    })
}

fn build_bindless_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    sample_count: u32,
    shadowed: bool,
) -> wgpu::RenderPipeline {
    let buffers = [
        Some(mesh_vertex_layout()),
        Some(mesh_instance_layout()),
        Some(bindless::bindless_mat_index_layout()),
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Luxury bindless lit mesh pipeline (hot-reloaded)"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(if shadowed { "fs_shadowed" } else { "fs_main" }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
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
    })
}

fn build_post_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    label: &str,
    entry: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl GpuRenderCache {
    /// Atomically compiles `wgsl` and rebuilds all cached pipelines for `shader` inside a
    /// `wgpu` validation error scope. Preserves the Last-Known-Good state on any error.
    pub(crate) fn reload_shader(
        &mut self,
        device: &wgpu::Device,
        shader: ReloadableShader,
        wgsl: &str,
    ) -> Result<(), ShaderReloadError> {
        if wgsl.trim().is_empty() || wgsl.contains('\0') {
            return Err(ShaderReloadError {
                shader,
                message: "WGSL source is empty or contains NUL bytes".to_owned(),
            });
        }
        match shader {
            ReloadableShader::Mesh => self.reload_mesh_shader(device, wgsl),
            ReloadableShader::MeshBindless => self.reload_bindless_shader(device, wgsl),
            ReloadableShader::Post => self.reload_post_shader(device, wgsl),
        }
    }

    fn reload_mesh_shader(
        &mut self,
        device: &wgpu::Device,
        wgsl: &str,
    ) -> Result<(), ShaderReloadError> {
        let keys: Vec<(wgpu::TextureFormat, u32, bool, bool)> =
            self.mesh_pipelines.keys().copied().collect();
        let guard = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury lit mesh shader (hot-reload)"),
            source: wgpu::ShaderSource::Wgsl(wgsl.into()),
        });
        let mut rebuilt = HashMap::with_capacity(keys.len());
        if keys.is_empty() {
            // Still validate entry points even if no pipeline was cached yet.
            let _ = build_mesh_pipeline(
                device,
                &module,
                &self.mesh_pipeline_layout,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                1,
                false,
                false,
            );
        } else {
            for key @ (format, sample_count, shadowed, skinned) in keys {
                let layout = match (shadowed, skinned) {
                    (false, false) => &self.mesh_pipeline_layout,
                    (true, false) => &self.mesh_shadowed_pipeline_layout,
                    (false, true) => &self.skinned_mesh_pipeline_layout,
                    (true, true) => &self.skinned_mesh_shadowed_pipeline_layout,
                };
                rebuilt.insert(
                    key,
                    build_mesh_pipeline(
                        device,
                        &module,
                        layout,
                        format,
                        sample_count,
                        shadowed,
                        skinned,
                    ),
                );
            }
        }
        if let Some(err) = pop_validation_error(device, guard) {
            return Err(ShaderReloadError {
                shader: ReloadableShader::Mesh,
                message: err.to_string(),
            });
        }
        self.mesh_shader = module;
        self.mesh_pipelines = rebuilt;
        Ok(())
    }

    fn reload_bindless_shader(
        &mut self,
        device: &wgpu::Device,
        wgsl: &str,
    ) -> Result<(), ShaderReloadError> {
        if self.mesh_bindless_shader.is_none() {
            return Err(ShaderReloadError {
                shader: ReloadableShader::MeshBindless,
                message: "bindless mesh pipeline is not enabled on this GPU adapter".to_owned(),
            });
        }
        let (Some(flat_layout), Some(shadow_layout)) = (
            self.bindless_pipeline_layout.as_ref(),
            self.bindless_shadowed_pipeline_layout.as_ref(),
        ) else {
            return Err(ShaderReloadError {
                shader: ReloadableShader::MeshBindless,
                message: "bindless pipeline layouts are unavailable".to_owned(),
            });
        };
        let keys: Vec<(wgpu::TextureFormat, u32, bool)> =
            self.bindless_pipelines.keys().copied().collect();
        let guard = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury bindless lit mesh shader (hot-reload)"),
            source: wgpu::ShaderSource::Wgsl(wgsl.into()),
        });
        let mut rebuilt = HashMap::with_capacity(keys.len());
        if keys.is_empty() {
            let _ = build_bindless_pipeline(
                device,
                &module,
                flat_layout,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                1,
                false,
            );
        } else {
            for key @ (format, sample_count, shadowed) in keys {
                let layout = if shadowed { shadow_layout } else { flat_layout };
                rebuilt.insert(
                    key,
                    build_bindless_pipeline(
                        device,
                        &module,
                        layout,
                        format,
                        sample_count,
                        shadowed,
                    ),
                );
            }
        }
        if let Some(err) = pop_validation_error(device, guard) {
            return Err(ShaderReloadError {
                shader: ReloadableShader::MeshBindless,
                message: err.to_string(),
            });
        }
        self.mesh_bindless_shader = Some(module);
        self.bindless_pipelines = rebuilt;
        Ok(())
    }

    fn reload_post_shader(
        &mut self,
        device: &wgpu::Device,
        wgsl: &str,
    ) -> Result<(), ShaderReloadError> {
        let tonemap_formats: Vec<wgpu::TextureFormat> =
            self.post_tonemap_pipelines.keys().copied().collect();
        let guard = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury HDR post shader (hot-reload)"),
            source: wgpu::ShaderSource::Wgsl(wgsl.into()),
        });
        let bright = build_post_pipeline(
            device,
            &module,
            &self.post_pipeline_layout,
            wgpu::TextureFormat::Rgba16Float,
            "Bloom bright extract (hot-reloaded)",
            "fs_bright",
        );
        let blur_h = build_post_pipeline(
            device,
            &module,
            &self.post_pipeline_layout,
            wgpu::TextureFormat::Rgba16Float,
            "Bloom blur H (hot-reloaded)",
            "fs_blur_h",
        );
        let blur_v = build_post_pipeline(
            device,
            &module,
            &self.post_pipeline_layout,
            wgpu::TextureFormat::Rgba16Float,
            "Bloom blur V (hot-reloaded)",
            "fs_blur_v",
        );
        let mut rebuilt_tonemap = HashMap::with_capacity(tonemap_formats.len());
        for fmt in tonemap_formats {
            rebuilt_tonemap.insert(
                fmt,
                build_post_pipeline(
                    device,
                    &module,
                    &self.post_pipeline_layout,
                    fmt,
                    "ACES tonemap post pipeline (hot-reloaded)",
                    "fs_tonemap",
                ),
            );
        }
        if let Some(err) = pop_validation_error(device, guard) {
            return Err(ShaderReloadError {
                shader: ReloadableShader::Post,
                message: err.to_string(),
            });
        }
        self.post_shader = module;
        self.post_bright_pipeline = bright;
        self.post_blur_h_pipeline = blur_h;
        self.post_blur_v_pipeline = blur_v;
        self.post_tonemap_pipelines = rebuilt_tonemap;
        Ok(())
    }

    /// Evicts updated geometry/texture IDs so the next frame uploads fresh bytes
    /// under their existing stable IDs without leaking VRAM.
    pub(crate) fn invalidate_cached_assets(&mut self, geometry_ids: &[u64], texture_ids: &[u64]) {
        for &gid in geometry_ids {
            self.mesh_geometries.remove(&gid);
        }
        if !texture_ids.is_empty() {
            for &tid in texture_ids {
                self.mesh_texture_views.remove(&(tid, true));
                self.mesh_texture_views.remove(&(tid, false));
            }
            self.mesh_textures.clear();
            self.bindless.clear_after_eviction();
        }
    }
}
