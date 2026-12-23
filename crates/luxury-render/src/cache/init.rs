use super::*;

impl GpuRenderCache {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury lit mesh shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../mesh.wgsl").into()),
        });
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Directional shadow caster shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shadow.wgsl").into()),
        });
        let sprite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury sprite shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../sprite.wgsl").into()),
        });
        let skybox_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury procedural skybox shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../skybox.wgsl").into()),
        });
        let particle_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury 3D billboard particles shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../particles.wgsl").into()),
        });
        let ssao_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury SSAO shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../ssao.wgsl").into()),
        });
        let ssao_upsample_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury SSAO cross-bilateral upsample shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../ssao_upsample.wgsl").into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Luxury HDR post shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../post.wgsl").into()),
        });

        let lighting_layout = create_lighting_bind_group_layout(device, false);

        let mesh_texture_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Mesh PBR material layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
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
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: std::num::NonZeroU64::new(32),
                        },
                        count: None,
                    },
                ],
            });

        let shadow_sample_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Directional CSM shadow sampling layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: std::num::NonZeroU64::new(SHADOW_UNIFORM_BYTES),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2Array,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                        count: None,
                    },
                ],
            });

        let shadow_caster_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Directional shadow caster layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(20 * 4),
                    },
                    count: None,
                }],
            });

        let sprite_camera_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Sprite camera layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(16),
                    },
                    count: None,
                }],
            });

        let sprite_texture_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Sprite texture layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let skinned_lighting_layout = create_lighting_bind_group_layout(device, true);
        let skinned_shadow_caster_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Skinned shadow caster layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: std::num::NonZeroU64::new(20 * 4),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: std::num::NonZeroU64::new(SKIN_PALETTE_BYTES),
                        },
                        count: None,
                    },
                ],
            });

        let skybox_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Skybox lighting layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(LIGHTING_UNIFORM_BYTES),
                },
                count: None,
            }],
        });

        let ssao_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("SSAO pass layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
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
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let ssao_upsample_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("SSAO bilateral upsample layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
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
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });

        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("HDR post pass layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(32),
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let mesh_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Mesh pipeline layout"),
            bind_group_layouts: &[Some(&lighting_layout), Some(&mesh_texture_layout)],
            immediate_size: 0,
        });
        let mesh_shadowed_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Mesh shadowed pipeline layout"),
                bind_group_layouts: &[
                    Some(&lighting_layout),
                    Some(&mesh_texture_layout),
                    Some(&shadow_sample_layout),
                ],
                immediate_size: 0,
            });
        let skinned_mesh_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Skinned mesh pipeline layout"),
                bind_group_layouts: &[Some(&skinned_lighting_layout), Some(&mesh_texture_layout)],
                immediate_size: 0,
            });
        let skinned_mesh_shadowed_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Skinned mesh shadowed pipeline layout"),
                bind_group_layouts: &[
                    Some(&skinned_lighting_layout),
                    Some(&mesh_texture_layout),
                    Some(&shadow_sample_layout),
                ],
                immediate_size: 0,
            });
        let sprite_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Sprite pipeline layout"),
                bind_group_layouts: &[Some(&sprite_camera_layout), Some(&sprite_texture_layout)],
                immediate_size: 0,
            });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Directional shadow pipeline layout"),
                bind_group_layouts: &[Some(&shadow_caster_layout)],
                immediate_size: 0,
            });
        let skinned_shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Skinned directional shadow pipeline layout"),
                bind_group_layouts: &[Some(&skinned_shadow_caster_layout)],
                immediate_size: 0,
            });
        let skybox_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Skybox pipeline layout"),
                bind_group_layouts: &[Some(&skybox_layout)],
                immediate_size: 0,
            });
        let ssao_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("SSAO pipeline layout"),
            bind_group_layouts: &[Some(&ssao_layout)],
            immediate_size: 0,
        });
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("HDR post pipeline layout"),
            bind_group_layouts: &[Some(&post_layout)],
            immediate_size: 0,
        });

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Directional shadow depth pipeline"),
            layout: Some(&shadow_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(shadow_vertex_layout()), Some(mesh_instance_layout())],
            },
            fragment: None,
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let skinned_shadow_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Skinned directional shadow depth pipeline"),
                layout: Some(&skinned_shadow_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shadow_shader,
                    entry_point: Some("vs_skinned"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(shadow_vertex_layout()),
                        Some(mesh_instance_layout()),
                        Some(skin_vertex_layout()),
                    ],
                },
                fragment: None,
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        let ssao_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Screen-space AO pipeline"),
            layout: Some(&ssao_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &ssao_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &ssao_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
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
        let ssao_upsample_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("SSAO bilateral upsample pipeline layout"),
                bind_group_layouts: &[Some(&ssao_upsample_layout)],
                immediate_size: 0,
            });
        let ssao_upsample_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Screen-space AO bilateral upsample pipeline"),
                layout: Some(&ssao_upsample_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &ssao_upsample_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &ssao_upsample_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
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
        let make_hdr_post_pipeline = |label: &str, entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&post_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &post_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &post_shader,
                    entry_point: Some(entry),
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
            })
        };
        let post_bright_pipeline = make_hdr_post_pipeline("Bloom bright extract", "fs_bright");
        let post_blur_h_pipeline = make_hdr_post_pipeline("Bloom blur H", "fs_blur_h");
        let post_blur_v_pipeline = make_hdr_post_pipeline("Bloom blur V", "fs_blur_v");

        let mesh_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Trilinear anisotropic mesh sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        let linear_clamp_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Linear clamp post/SSAO sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let sprite_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Nearest clamp sprite sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Directional shadow linear PCF comparison"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let lighting_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Mesh lighting uniform"),
            size: LIGHTING_UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let local_lights_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Local lights storage"),
            size: LOCAL_LIGHTS_STORAGE_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let clustered = ClusteredLightState::new(device, &local_lights_buffer);
        let culling = GpuCullingState::new(device);
        let default_white_linear_view = create_solid_1x1_texture(
            device,
            queue,
            "Default white linear 1x1",
            wgpu::TextureFormat::Rgba8Unorm,
            &[255, 255, 255, 255],
        );
        let default_normal_view = create_solid_1x1_texture(
            device,
            queue,
            "Default flat normal 1x1",
            wgpu::TextureFormat::Rgba8Unorm,
            &[128, 128, 255, 255],
        );
        let default_emissive_view = create_solid_1x1_texture(
            device,
            queue,
            "Default white sRGB emissive 1x1",
            wgpu::TextureFormat::Rgba8UnormSrgb,
            &[255, 255, 255, 255],
        );
        let bindless = bindless::BindlessMaterialTable::new(
            device,
            default_white_linear_view.clone(),
            default_normal_view.clone(),
            default_emissive_view.clone(),
        );
        let (mesh_bindless_shader, bindless_pipeline_layout, bindless_shadowed_pipeline_layout) =
            if let Some(bl_layout) = bindless.layout() {
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Luxury bindless lit mesh shader"),
                    source: wgpu::ShaderSource::Wgsl(include_str!("../mesh_bindless.wgsl").into()),
                });
                let plain = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Bindless mesh pipeline layout"),
                    bind_group_layouts: &[Some(&lighting_layout), Some(bl_layout)],
                    immediate_size: 0,
                });
                let shadowed = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Bindless shadowed mesh pipeline layout"),
                    bind_group_layouts: &[
                        Some(&lighting_layout),
                        Some(bl_layout),
                        Some(&shadow_sample_layout),
                    ],
                    immediate_size: 0,
                });
                (Some(shader), Some(plain), Some(shadowed))
            } else {
                (None, None, None)
            };
        let default_black_hdr_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Default black HDR 1x1"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            default_black_hdr_tex.as_image_copy(),
            &[0u8; 8],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let default_black_hdr_view = default_black_hdr_tex.create_view(&Default::default());
        let default_material_params_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Default PBR material params"),
                contents: &[0u8; 32],
                usage: wgpu::BufferUsages::UNIFORM,
            });

        let lighting_group_flat = create_lighting_group(
            device,
            &lighting_layout,
            &lighting_buffer,
            &local_lights_buffer,
            &default_white_linear_view,
            &linear_clamp_sampler,
            &clustered.cluster_grid_buffer,
            &clustered.cluster_indices_buffer,
        );
        let skybox_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Skybox lighting group"),
            layout: &skybox_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: lighting_buffer.as_entire_binding(),
            }],
        });

        let shadow_caster_buffers = std::array::from_fn(|layer| {
            let label = match layer {
                0 => "Directional shadow cascade 0 caster uniform",
                1 => "Directional shadow cascade 1 caster uniform",
                2 => "Directional shadow cascade 2 caster uniform",
                _ => "Directional shadow cascade 3 caster uniform",
            };
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (20 * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let shadow_sample_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Directional shadow sample uniform"),
            size: SHADOW_UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_caster_groups = std::array::from_fn(|layer| {
            create_caster_group(
                device,
                &shadow_caster_layout,
                "Directional shadow cascade caster group",
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &shadow_caster_buffers[layer],
                    offset: 0,
                    size: std::num::NonZeroU64::new(80),
                }),
            )
        });
        let camera_depth_caster_group = create_caster_group(
            device,
            &shadow_caster_layout,
            "Camera depth prepass caster group",
            wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &lighting_buffer,
                offset: 0,
                size: std::num::NonZeroU64::new(80),
            }),
        );

        let max_skin_palettes_per_binding =
            (device.limits().max_storage_buffer_binding_size / SKIN_PALETTE_BYTES).max(1) as usize;
        let skin_palette_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skin bone palettes (SSBO mat3x4)"),
            size: (INITIAL_SKIN_PALETTES as u64) * SKIN_PALETTE_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let skinned_instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Skinned instance transforms"),
            size: (INITIAL_SKIN_PALETTES * MESH_INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let skinned_lighting_group_flat = create_skinned_lighting_group(
            device,
            &skinned_lighting_layout,
            &lighting_buffer,
            &local_lights_buffer,
            &default_white_linear_view,
            &linear_clamp_sampler,
            &clustered.cluster_grid_buffer,
            &clustered.cluster_indices_buffer,
            &skin_palette_buffer,
        );
        let skinned_shadow_caster_groups = std::array::from_fn(|layer| {
            create_skinned_shadow_caster_group(
                device,
                &skinned_shadow_caster_layout,
                wgpu::BufferBinding {
                    buffer: &shadow_caster_buffers[layer],
                    offset: 0,
                    size: std::num::NonZeroU64::new(80),
                },
                &skin_palette_buffer,
            )
        });
        let skinned_camera_depth_caster_group = create_skinned_shadow_caster_group(
            device,
            &skinned_shadow_caster_layout,
            wgpu::BufferBinding {
                buffer: &lighting_buffer,
                offset: 0,
                size: std::num::NonZeroU64::new(80),
            },
            &skin_palette_buffer,
        );

        let post_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("HDR post uniform"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Mesh instance transforms"),
            size: (INITIAL_INSTANCE_CAPACITY * MESH_INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let dynamic_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Mesh dynamic vertices"),
            size: (INITIAL_DYNAMIC_VERTICES * MESH_VERTEX_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let particle_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Billboard particle instances"),
            size: (INITIAL_PARTICLE_CAPACITY * PARTICLE_INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sprite_camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Sprite 3D camera"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sprite_camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sprite 3D camera"),
            layout: &sprite_camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: sprite_camera_buffer.as_entire_binding(),
            }],
        });
        let sprite_vertex_capacity = MAX_QUADS * VERTEX_BYTES;
        let sprite_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Sprite 3D vertices"),
            size: sprite_vertex_capacity as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let overlay_camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Overlay camera"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let overlay_camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Overlay camera"),
            layout: &sprite_camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: overlay_camera_buffer.as_entire_binding(),
            }],
        });
        let overlay_vertex_capacity = MAX_OVERLAY_QUADS * VERTEX_BYTES;
        let overlay_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Overlay vertices"),
            size: overlay_vertex_capacity as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let terrain_gpu = TerrainGpuState::new(device, &lighting_layout, &shadow_sample_layout);
        let foliage_gpu = FoliageGpuState::new(device, &lighting_layout);
        let water_gpu = WaterGpuState::new(device);
        let volumetric_fog_gpu = VolumetricFogGpuState::new(device);
        let taa_gpu = TaaGpuState::new(device);
        let auto_exposure = AutoExposureState::default();

        Self {
            mesh_shader,
            mesh_bindless_shader,
            sprite_shader,
            skybox_shader,
            particle_shader,
            post_shader,
            lighting_layout,
            mesh_texture_layout,
            shadow_sample_layout,
            sprite_texture_layout,
            skinned_lighting_layout,
            skinned_shadow_caster_layout,
            ssao_layout,
            ssao_upsample_layout,
            post_layout,
            mesh_pipeline_layout,
            mesh_shadowed_pipeline_layout,
            bindless_pipeline_layout,
            bindless_shadowed_pipeline_layout,
            skinned_mesh_pipeline_layout,
            skinned_mesh_shadowed_pipeline_layout,
            sprite_pipeline_layout,
            skybox_pipeline_layout,
            post_pipeline_layout,
            shadow_pipeline,
            skinned_shadow_pipeline,
            ssao_pipeline,
            ssao_upsample_pipeline,
            post_bright_pipeline,
            post_blur_h_pipeline,
            post_blur_v_pipeline,
            post_tonemap_pipelines: HashMap::new(),
            mesh_sampler,
            linear_clamp_sampler,
            sprite_sampler,
            shadow_sampler,
            mesh_pipelines: HashMap::new(),
            bindless_pipelines: HashMap::new(),
            skybox_pipelines: HashMap::new(),
            particle_pipelines: HashMap::new(),
            sprite_pipelines: HashMap::new(),
            lighting_buffer,
            local_lights_buffer,
            lighting_group_flat,
            lighting_group_ssao: None,
            skybox_group,
            shadow_caster_buffers,
            shadow_sample_buffer,
            shadow_caster_groups,
            camera_depth_caster_group,
            skin_palette_buffer,
            skin_palette_capacity: INITIAL_SKIN_PALETTES,
            max_skin_palettes_per_binding,
            skinned_instance_buffer,
            skinned_instance_capacity: INITIAL_SKIN_PALETTES,
            skinned_lighting_group_flat,
            skinned_lighting_group_ssao: None,
            skinned_shadow_caster_groups,
            skinned_camera_depth_caster_group,
            post_uniform_buffer,
            default_white_linear_view,
            default_normal_view,
            default_emissive_view,
            default_black_hdr_view,
            default_material_params_buffer,
            instance_buffer,
            instance_capacity: INITIAL_INSTANCE_CAPACITY,
            dynamic_vertex_buffer,
            dynamic_vertex_capacity: INITIAL_DYNAMIC_VERTICES,
            particle_buffer,
            particle_capacity: INITIAL_PARTICLE_CAPACITY,
            sprite_camera_buffer,
            sprite_camera_group,
            sprite_vertex_buffer,
            sprite_vertex_capacity,
            overlay_camera_buffer,
            overlay_camera_group,
            overlay_vertex_buffer,
            overlay_vertex_capacity,
            mesh_texture_views: FastMap::default(),
            mesh_textures: FastMap::default(),
            placeholder_view: None,
            mesh_geometries: FastMap::default(),
            geometry_lru: std::collections::VecDeque::new(),
            skin_vertex_buffers: FastMap::default(),
            dynamic_indices: FastMap::default(),
            sprite_textures: FastMap::default(),
            geometry_arena: GpuBufferArena::new(
                "Geometry Mega-Buffer",
                DEFAULT_GEOMETRY_POOL_BYTES,
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::INDEX,
            ),
            vram_governor: VramBudgetGovernor::default(),
            bindless,
            gpu_profiler: GpuTimestampProfiler::new(device),
            clustered,
            culling,
            terrain_gpu,
            foliage_gpu,
            water_gpu,
            volumetric_fog_gpu,
            taa_gpu,
            auto_exposure,
            frame_index: 0,
            depth_target: None,
            msaa_color_target: None,
            shadow_map: None,
            ssao_target: None,
            hdr_targets: None,
            offscreen_target: None,
            readback_buffer: None,
            instance_scratch: Vec::with_capacity(INITIAL_INSTANCE_CAPACITY * MESH_INSTANCE_BYTES),
            dynamic_vertex_scratch: Vec::new(),
            skin_vertex_scratch: Vec::new(),
            skin_palette_scratch: Vec::with_capacity(
                INITIAL_SKIN_PALETTES * SKIN_PALETTE_BYTES as usize,
            ),
            skinned_instance_scratch: Vec::with_capacity(
                INITIAL_SKIN_PALETTES * MESH_INSTANCE_BYTES,
            ),
            skinned_sort_scratch: Vec::new(),
            vertex_scratch: Vec::new(),
            index_scratch: Vec::new(),
            sprite_vertex_scratch: Vec::new(),
            overlay_vertex_scratch: Vec::new(),
            sprite_draws_scratch: Vec::new(),
            overlay_draws_scratch: Vec::new(),
            particle_scratch: Vec::new(),
            local_lights_scratch: Vec::new(),
            ephemeral_keepalive: Vec::new(),
            group_lookup_scratch: FastMap::default(),
            group_meta_scratch: Vec::new(),
            group_order_scratch: Vec::new(),
            group_buckets_scratch: Vec::new(),
            dynamic_idx_scratch: Vec::new(),
            skinned_idx_scratch: Vec::new(),
            occluder_candidates_scratch: Vec::new(),
            prepared_mesh_scratch: PreparedMeshPass::default(),
            metrics_enabled: false,
            frame_metrics: RenderFrameMetrics::default(),
            skip_instance_validation: false,
        }
    }
}
