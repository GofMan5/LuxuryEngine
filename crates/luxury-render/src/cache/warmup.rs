use super::*;

impl GpuRenderCache {
    pub(crate) fn warmup_3d(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        request: FrameRequest<'_>,
        shadow: Option<&DirectionalShadow>,
    ) -> io::Result<()> {
        if !format.is_srgb() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Scene rendering requires an sRGB surface",
            ));
        }
        let depth_tested = request.depth == Depth::Test;
        let sample_count = if depth_tested {
            request.msaa.count()
        } else {
            1
        };
        let msaa_active = sample_count > 1;
        let hdr_active = depth_tested && request.quality.hdr_aces;
        let scene_format = if hdr_active {
            wgpu::TextureFormat::Rgba16Float
        } else {
            format
        };
        let _ = self.prepare_meshes(device, queue, &request)?;
        if request.terrain.is_some() {
            self.terrain_gpu
                .ensure_pipeline(device, scene_format, sample_count, shadow.is_some());
        }
        if request.foliage.is_some() {
            self.foliage_gpu
                .ensure_pipeline(device, scene_format, sample_count);
        }
        if request.water.is_some() {
            self.water_gpu.ensure_pipeline(device, scene_format);
            if !hdr_active {
                let _ = self.water_gpu.ensure_scene_target(
                    device,
                    request.size.width,
                    request.size.height,
                    scene_format,
                );
            }
        }
        self.ensure_sprite_pipeline(
            device,
            scene_format,
            sample_count,
            if depth_tested {
                DepthMode::Test
            } else {
                DepthMode::None
            },
        );
        self.ensure_sprite_pipeline(
            device,
            format,
            1,
            if depth_tested && !msaa_active && !hdr_active {
                DepthMode::Overlay
            } else {
                DepthMode::None
            },
        );
        self.ensure_mesh_pipeline(device, scene_format, sample_count, false, false);
        self.ensure_mesh_pipeline(device, scene_format, sample_count, true, false);
        self.ensure_mesh_pipeline(device, scene_format, sample_count, false, true);
        self.ensure_mesh_pipeline(device, scene_format, sample_count, true, true);
        self.ensure_particle_pipeline(device, scene_format, sample_count, depth_tested);
        if request.quality.skybox {
            self.ensure_skybox_pipeline(device, scene_format, sample_count);
        }
        if hdr_active {
            self.ensure_tonemap_pipeline(device, format);
        }
        if let Some(shadow_cfg) = shadow {
            self.ensure_shadow_map(device, shadow_cfg.resolution);
        }
        let warmup_size = FrameSize::new(64, 64)?;
        let (_, warmup_view) = self.ensure_offscreen_target(device, warmup_size, format);
        let warmup_view = warmup_view.clone();
        let mut encoder = device.create_command_encoder(&Default::default());
        let warmup_req = FrameRequest {
            size: warmup_size,
            ..request
        };
        self.encode_scene(
            EncodeTarget {
                device,
                queue,
                format,
                encoder: &mut encoder,
                view: &warmup_view,
            },
            warmup_req,
            shadow.copied(),
        )?;
        // Restore target size attachments so the first real frame matches `request.size`.
        let _ = self.ensure_offscreen_target(device, request.size, format);
        if depth_tested {
            let _ = self.ensure_depth_target(
                device,
                request.size.width,
                request.size.height,
                sample_count,
            );
        }
        if msaa_active {
            let _ = self.ensure_msaa_color_target(
                device,
                request.size.width,
                request.size.height,
                scene_format,
                sample_count,
            );
        }
        if hdr_active {
            self.ensure_hdr_targets(device, request.size.width, request.size.height);
        }
        if depth_tested && request.quality.ssao {
            self.ensure_ssao_target(
                device,
                request.size.width,
                request.size.height,
                request.quality.half_res_ssao,
            );
        }
        queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(5)),
            })
            .map_err(|_| io::Error::other("3D warmup did not finish within five seconds"))?;
        Ok(())
    }
}
