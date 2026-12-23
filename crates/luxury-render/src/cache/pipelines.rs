use super::*;

impl GpuRenderCache {
    pub(super) fn ensure_mesh_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
        shadowed: bool,
        skinned: bool,
    ) {
        let key = (format, sample_count, shadowed, skinned);
        if self.mesh_pipelines.contains_key(&key) {
            return;
        }
        let layout = match (shadowed, skinned) {
            (false, false) => &self.mesh_pipeline_layout,
            (true, false) => &self.mesh_shadowed_pipeline_layout,
            (false, true) => &self.skinned_mesh_pipeline_layout,
            (true, true) => &self.skinned_mesh_shadowed_pipeline_layout,
        };
        let rigid_buffers = [Some(mesh_vertex_layout()), Some(mesh_instance_layout())];
        let skinned_buffers = [
            Some(mesh_vertex_layout()),
            Some(mesh_instance_layout()),
            Some(skin_vertex_layout()),
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if skinned {
                "Luxury lit skinned mesh pipeline (cached)"
            } else {
                "Luxury lit mesh pipeline (cached)"
            }),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &self.mesh_shader,
                entry_point: Some(if skinned { "vs_skinned" } else { "vs_main" }),
                compilation_options: Default::default(),
                buffers: if skinned {
                    &skinned_buffers
                } else {
                    &rigid_buffers
                },
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.mesh_shader,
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
        });
        self.mesh_pipelines.insert(key, pipeline);
    }

    pub(super) fn ensure_bindless_mesh_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
        shadowed: bool,
    ) {
        let key = (format, sample_count, shadowed);
        if self.bindless_pipelines.contains_key(&key) {
            return;
        }
        let Some(shader) = self.mesh_bindless_shader.as_ref() else {
            return;
        };
        let Some(layout) = (if shadowed {
            self.bindless_shadowed_pipeline_layout.as_ref()
        } else {
            self.bindless_pipeline_layout.as_ref()
        }) else {
            return;
        };
        let buffers = [
            Some(mesh_vertex_layout()),
            Some(mesh_instance_layout()),
            Some(bindless::bindless_mat_index_layout()),
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Luxury bindless lit mesh pipeline (cached)"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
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
        });
        self.bindless_pipelines.insert(key, pipeline);
    }

    pub(super) fn ensure_sprite_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
        depth: DepthMode,
    ) {
        let key = (format, sample_count, DepthModeKey::from(depth));
        if self.sprite_pipelines.contains_key(&key) {
            return;
        }
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Luxury sprite pipeline (cached)"),
            layout: Some(&self.sprite_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.sprite_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 36,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.sprite_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: (depth != DepthMode::None).then(|| wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(depth == DepthMode::Test),
                depth_compare: Some(if depth == DepthMode::Test {
                    wgpu::CompareFunction::Less
                } else {
                    wgpu::CompareFunction::Always
                }),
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
        self.sprite_pipelines.insert(key, pipeline);
    }

    pub(super) fn ensure_skybox_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
    ) {
        let key = (format, sample_count);
        if self.skybox_pipelines.contains_key(&key) {
            return;
        }
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Luxury skybox pipeline (cached)"),
            layout: Some(&self.skybox_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.skybox_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.skybox_shader,
                entry_point: Some("fs_main"),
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
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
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
        self.skybox_pipelines.insert(key, pipeline);
    }

    pub(super) fn ensure_particle_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
        depth_tested: bool,
    ) {
        let key = (format, sample_count);
        if self.particle_pipelines.contains_key(&key) {
            return;
        }
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Luxury billboard particles pipeline (cached)"),
            layout: Some(&self.skybox_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.particle_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(particle_instance_layout())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.particle_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth_tested.then(|| wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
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
        self.particle_pipelines.insert(key, pipeline);
    }

    pub(super) fn ensure_tonemap_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) {
        if self.post_tonemap_pipelines.contains_key(&format) {
            return;
        }
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ACES tonemap post pipeline (cached)"),
            layout: Some(&self.post_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.post_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.post_shader,
                entry_point: Some("fs_tonemap"),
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
        });
        self.post_tonemap_pipelines.insert(format, pipeline);
    }
}
