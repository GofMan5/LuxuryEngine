use super::*;

impl GpuRenderCache {
    pub(super) fn ensure_msaa_color_target(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> &wgpu::TextureView {
        let needs_recreate = !matches!(
            self.msaa_color_target,
            Some((w, h, fmt, s, _))
                if w == width && h == height && fmt == format && s == sample_count
        );
        if needs_recreate {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Luxury scene MSAA color (cached)"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            self.msaa_color_target = Some((width, height, format, sample_count, view));
        }
        &self.msaa_color_target.as_ref().expect("just created").4
    }

    pub(super) fn ensure_depth_target(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        sample_count: u32,
    ) -> &wgpu::TextureView {
        let needs_recreate = !matches!(
            self.depth_target,
            Some((w, h, s, _)) if w == width && h == height && s == sample_count
        );
        if needs_recreate {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Luxury scene depth (cached)"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Depth32Float,
                    usage: if sample_count == 1 {
                        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC
                    } else {
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                    },
                    view_formats: &[],
                })
                .create_view(&Default::default());
            self.depth_target = Some((width, height, sample_count, view));
        }
        &self.depth_target.as_ref().expect("just created").3
    }

    pub(super) fn ensure_shadow_map(&mut self, device: &wgpu::Device, resolution: u32) {
        let needs_recreate = !matches!(
            self.shadow_map,
            Some(ref sm) if sm.resolution == resolution
        );
        if needs_recreate {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Directional 4-cascade CSM shadow map (cached)"),
                size: wgpu::Extent3d {
                    width: resolution,
                    height: resolution,
                    depth_or_array_layers: MAX_SHADOW_CASCADES as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let cascade_views = std::array::from_fn(|layer| {
                tex.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("Shadow cascade layer view"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer as u32,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            });
            let array_view = tex.create_view(&wgpu::TextureViewDescriptor {
                label: Some("Shadow cascade array sample view"),
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                base_array_layer: 0,
                array_layer_count: Some(MAX_SHADOW_CASCADES as u32),
                ..Default::default()
            });
            let sample_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Directional CSM sampling group (cached)"),
                layout: &self.shadow_sample_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.shadow_sample_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&array_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                    },
                ],
            });
            self.shadow_map = Some(ShadowMapTarget {
                resolution,
                cascade_views,
                array_view,
                last_cascade_vp: [IDENTITY_MODEL_MATRIX; MAX_SHADOW_CASCADES],
                last_rendered_frame: [0; MAX_SHADOW_CASCADES],
                cascade_initialized: [false; MAX_SHADOW_CASCADES],
                sample_group,
            });
        }
    }

    pub(super) fn ensure_ssao_target(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        half_res: bool,
    ) {
        let needs_recreate = !matches!(
            self.ssao_target,
            Some(ref s) if s.width == width && s.height == height && s.half_res == half_res
        );
        if needs_recreate {
            let ao_w = if half_res { (width / 2).max(1) } else { width };
            let ao_h = if half_res {
                (height / 2).max(1)
            } else {
                height
            };
            let camera_depth_view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Camera 1x depth prepass for SSAO"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Depth32Float,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let ssao_view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("SSAO occlusion buffer"),
                    size: wgpu::Extent3d {
                        width: ao_w,
                        height: ao_h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let sample_depth_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("SSAO sample depth group"),
                layout: &self.ssao_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.lighting_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&camera_depth_view),
                    },
                ],
            });
            let (ssao_resolved_view, upsample_group) = if half_res {
                let resolved_view = device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("SSAO bilateral upsampled buffer"),
                        size: wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default());
                let up_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("SSAO bilateral upsample group"),
                    layout: &self.ssao_upsample_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.lighting_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&camera_depth_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&ssao_view),
                        },
                    ],
                });
                (Some(resolved_view), Some(up_group))
            } else {
                (None, None)
            };
            let active_ao_view = ssao_resolved_view.as_ref().unwrap_or(&ssao_view);
            self.lighting_group_ssao = Some(create_lighting_group(
                device,
                &self.lighting_layout,
                &self.lighting_buffer,
                &self.local_lights_buffer,
                active_ao_view,
                &self.linear_clamp_sampler,
                &self.clustered.cluster_grid_buffer,
                &self.clustered.cluster_indices_buffer,
            ));
            self.skinned_lighting_group_ssao = Some(create_skinned_lighting_group(
                device,
                &self.skinned_lighting_layout,
                &self.lighting_buffer,
                &self.local_lights_buffer,
                active_ao_view,
                &self.linear_clamp_sampler,
                &self.clustered.cluster_grid_buffer,
                &self.clustered.cluster_indices_buffer,
                &self.skin_palette_buffer,
            ));
            self.ssao_target = Some(SsaoTarget {
                width,
                height,
                half_res,
                camera_depth_view,
                ssao_view,
                ssao_resolved_view,
                sample_depth_group,
                upsample_group,
            });
        }
    }

    pub(super) fn ensure_hdr_targets(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let needs_recreate = !matches!(
            self.hdr_targets,
            Some(ref h) if h.width == width && h.height == height
        );
        if needs_recreate {
            let bloom_width = (width / 2).max(1);
            let bloom_height = (height / 2).max(1);
            let make_hdr_tex = |label: &str, w: u32, h: u32| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba16Float,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::COPY_SRC
                            | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            let hdr_view = make_hdr_tex("HDR scene color (Rgba16Float)", width, height);
            let bloom_a_view = make_hdr_tex("HDR bloom ping", bloom_width, bloom_height);
            let bloom_b_view = make_hdr_tex("HDR bloom pong", bloom_width, bloom_height);
            let make_post_group = |label: &str,
                                   src: &wgpu::TextureView,
                                   bloom: &wgpu::TextureView| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout: &self.post_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.post_uniform_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(src),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(bloom),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(&self.linear_clamp_sampler),
                        },
                    ],
                })
            };
            let bright_group = make_post_group(
                "HDR bloom bright group",
                &hdr_view,
                &self.default_black_hdr_view,
            );
            let blur_h_group = make_post_group(
                "HDR bloom blur H group",
                &bloom_a_view,
                &self.default_black_hdr_view,
            );
            let blur_v_group = make_post_group(
                "HDR bloom blur V group",
                &bloom_b_view,
                &self.default_black_hdr_view,
            );
            let tonemap_bloom_group =
                make_post_group("HDR tonemap + bloom group", &hdr_view, &bloom_a_view);
            let tonemap_flat_group = make_post_group(
                "HDR tonemap flat group",
                &hdr_view,
                &self.default_black_hdr_view,
            );
            self.hdr_targets = Some(HdrTargets {
                width,
                height,
                bloom_width,
                bloom_height,
                hdr_view,
                bloom_a_view,
                bloom_b_view,
                bright_group,
                blur_h_group,
                blur_v_group,
                tonemap_bloom_group,
                tonemap_flat_group,
            });
        }
    }

    pub(crate) fn ensure_offscreen_target(
        &mut self,
        device: &wgpu::Device,
        size: FrameSize,
        format: wgpu::TextureFormat,
    ) -> (&wgpu::Texture, &wgpu::TextureView) {
        let needs_recreate = !matches!(
            self.offscreen_target,
            Some((w, h, fmt, _, _)) if w == size.width && h == size.height && fmt == format
        );
        if needs_recreate {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("luxury offscreen frame (cached)"),
                size: wgpu::Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.offscreen_target = Some((size.width, size.height, format, texture, view));
        }
        let (_, _, _, tex, view) = self.offscreen_target.as_ref().expect("just created");
        (tex, view)
    }

    pub(crate) fn ensure_readback_buffer(
        &mut self,
        device: &wgpu::Device,
        bytes: u64,
    ) -> &wgpu::Buffer {
        let needs_recreate = !matches!(
            self.readback_buffer,
            Some((cap, _)) if cap >= bytes
        );
        if needs_recreate {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("luxury offscreen readback (cached)"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.readback_buffer = Some((bytes, buffer));
        }
        &self.readback_buffer.as_ref().expect("just created").1
    }
}
